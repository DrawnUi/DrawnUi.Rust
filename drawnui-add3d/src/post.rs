//! Ordered GPU post-processing. Only control-local images survive between draws.
use std::rc::Rc;

/// One shared SkSL function `half4 post(float2 uv, half4 color)`.
/// Intermediate passes receive previous output as color (scene for first).
/// Final pass receives built-in composite before bloom and tone mapping.
/// Read previous result via dui_previous(uv), optional named result via
/// dui_input(uv), raw scene via dui_scene(uv). Depth and world helpers always
/// refer to original geometry. Linear, premultiplied RGBA. UV starts bottom left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostPass3D {
    name: String,
    pub(crate) source: String,
    input: Option<String>,
    divisor: u8,
}

impl PostPass3D {
    pub fn new(name: &str, sksl: &str) -> Self {
        Self {
            name: name.into(),
            source: sksl.into(),
            input: None,
            divisor: 1,
        }
    }
    /// Optional earlier output. Without this, dui_input samples original scene.
    pub fn input(mut self, name: &str) -> Self {
        self.input = Some(name.into());
        self
    }
    /// Intermediate output size divisor (1, 2 or 4). iResolution tracks actual target.
    pub fn divisor(mut self, divisor: u8) -> Self {
        self.divisor = divisor;
        self
    }
}

/// Compiled routing for 1–16 passes. Each pass may read previous and any 1
/// earlier named result, allowing branches and merges. Outputs expire after
/// last consumer. No CPU readback or cross-frame feedback. GL/WebGL2 only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostChain3D(pub(crate) Rc<Plan>);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub passes: Vec<PostPass3D>,
    pub scales: Vec<u8>,
    pub outputs: Vec<usize>,
    pub inputs: Vec<Option<usize>>,
}

impl PostChain3D {
    /// Validate routing before mounting. Shader compilation requires active GPU context.
    pub fn new(passes: impl IntoIterator<Item = PostPass3D>) -> Result<Self, String> {
        let passes: Vec<_> = passes.into_iter().take(17).collect();
        if !(1..=16).contains(&passes.len()) {
            return Err("expected 1 to 16 post passes".into());
        }
        let last = passes.len() - 1;
        let mut until: Vec<_> = (1..=last).collect();
        let mut inputs = Vec::new();
        for (i, p) in passes.iter().enumerate() {
            if p.name.trim().is_empty()
                || p.source.trim().is_empty()
                || passes[..i].iter().any(|q| q.name == p.name)
            {
                return Err(format!("missing shader or invalid post name at {i}"));
            }
            if !matches!(p.divisor, 1 | 2 | 4) || (i == last && p.divisor != 1) {
                return Err(format!("invalid post divisor at {i}"));
            }
            inputs.push(if let Some(name) = &p.input {
                let from = passes[..i]
                    .iter()
                    .position(|q| &q.name == name)
                    .ok_or_else(|| format!("missing earlier output {name}"))?;
                until[from] = i;
                Some(from)
            } else {
                None
            });
        }
        let mut scales = Vec::new();
        let mut ends = Vec::new();
        let mut outputs = Vec::new();
        for (i, p) in passes[..last].iter().enumerate() {
            // Strictly before: sampling and writing same image is invalid even on last read.
            let slot = scales
                .iter()
                .enumerate()
                .position(|(j, s)| *s == p.divisor && ends[j] < i)
                .unwrap_or_else(|| {
                    scales.push(p.divisor);
                    ends.push(0);
                    ends.len() - 1
                });
            ends[slot] = until[i];
            outputs.push(slot);
        }
        for from in inputs.iter_mut().flatten() {
            *from = outputs[*from]
        }
        Ok(Self(Rc::new(Plan {
            passes,
            scales,
            outputs,
            inputs,
        })))
    }

    /// Number of reusable half-float intermediate images required by this chain.
    pub fn target_count(&self) -> usize {
        self.0.scales.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> PostPass3D {
        PostPass3D::new(s, "pass")
    }
    #[test]
    fn post_lifetimes() {
        let chain = PostChain3D::new([p("a"), p("b"), p("c"), p("d"), p("out")]).unwrap();
        assert_eq!(chain.0.outputs, [0, 1, 0, 1]);
        let chain =
            PostChain3D::new([p("a"), p("b"), p("c"), p("d"), p("out").input("a")]).unwrap();
        assert_eq!(chain.0.outputs, [0, 1, 2, 1]);
        assert_eq!(chain.0.inputs[4], Some(0));
        let chain = PostChain3D::new([p("a").divisor(2), p("b"), p("c"), p("out")]).unwrap();
        assert_eq!(chain.0.scales, [2, 1, 1]);
        assert_eq!(PostChain3D::new([p("out")]).unwrap().target_count(), 0);
    }
    #[test]
    fn post_bad_routes() {
        assert!(PostChain3D::new([]).is_err());
        assert!(PostChain3D::new([p("a"), p("a")]).is_err());
        assert!(PostChain3D::new([p("a").input("b"), p("b")]).is_err());
        assert!(PostChain3D::new([p("a").divisor(2)]).is_err());
        assert!(PostChain3D::new([p("a").divisor(3), p("b")]).is_err());
        assert!(PostChain3D::new((0..17).map(|i| p(&i.to_string()))).is_err());
    }
}
