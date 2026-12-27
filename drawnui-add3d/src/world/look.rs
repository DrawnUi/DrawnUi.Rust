use super::*;

/// Color look applied while materials draw, without a pass of its own: for phones and for worlds
/// with `post_processing` off. The same numbers look the same as in `PostProcessing3D`. While a
/// finishing pass runs (bloom, lens blur, volumetric fog) that pass applies the look instead, and
/// the look takes the place of `PostProcessing3D`'s own grading, so colors are graded once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorLook3D {
    /// White balance: a factor for red, green and blue.
    pub balance: Vec3,
    /// In stops.
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// Color table applied last: a strip of N tiles, N x N pixels each (256 x 16, 1024 x 32), red
    /// across a tile, green down, blue from tile to tile.
    pub table: Option<TextureId>,
}
impl Default for ColorLook3D {
    fn default() -> Self {
        Self { balance: Vec3::ONE, exposure: 0., contrast: 1., saturation: 1., table: None }
    }
}

impl World3D {
    /// Sets the look, `None` for none. Set one before the shaders warm up (the default one will do)
    /// when it comes later: its numbers then change freely, and so does the table when there was one.
    pub fn set_color_look(&mut self, look: Option<ColorLook3D>) -> Result<(), &'static str> {
        let Some(mut look) = look else {
            self.color_look = None;
            return Ok(());
        };
        if !look.balance.is_finite() || ![look.exposure, look.contrast, look.saturation].iter().all(|v| v.is_finite()) {
            return Err("A color look needs finite numbers");
        }
        if let Some(id) = look.table {
            let t = self.textures.get(id.0).ok_or("The color table is not a texture of this world")?;
            if t.packed.is_some() {
                return Err("A color table needs exact pixels: use PNG or raw RGBA");
            }
            if t.h < 2 || t.w != t.h * t.h {
                return Err("A color table is a strip of N tiles, N x N pixels each, such as 256 x 16");
            }
        }
        // The limits of PostProcessing3D.
        look.balance = look.balance.clamp(Vec3::ZERO, Vec3::splat(4.));
        look.exposure = look.exposure.clamp(-6., 6.);
        look.contrast = look.contrast.clamp(0., 3.);
        look.saturation = look.saturation.clamp(0., 3.);
        self.color_look = Some(look);
        Ok(())
    }

    pub fn color_look(&self) -> Option<ColorLook3D> {
        self.color_look
    }

    pub(crate) fn look_table(&self) -> Option<TextureId> {
        self.color_look.and_then(|l| l.table)
    }

    /// A pass over the finished picture runs: it applies the look, materials do not.
    fn finishes(&self) -> bool {
        self.volume_settings().is_some() || self.enabled_post().and_then(PostProcessing3D::active).is_some()
    }

    /// `lookGain` and `lookGrade` (look.glsl). `cover`: 0 additive, 1 opaque, 2 from alpha.
    fn look_values(&self, on: bool, cover: f32) -> (Vec3, Vec4) {
        match self.color_look.filter(|_| on && self.feature_enabled(WorldFeatures3D::GRADING)) {
            Some(l) => (
                l.balance * (l.exposure / 2.2).exp2() * l.contrast,
                Vec4::new(0.5 - 0.5 * l.contrast, l.saturation, cover, l.table.is_some() as u8 as f32),
            ),
            None => (Vec3::ONE, Vec4::new(0., 1., cover, 0.)),
        }
    }

    /// For a material. Off in pictures the scene samples again (sea mirror, reflection probe).
    pub(crate) fn material_look(&self, blend: Blend, resampled: bool) -> [(&'static str, Uniform); 2] {
        let cover = match blend { Blend::Opaque => 1., Blend::Alpha => 2., Blend::Additive => 0. };
        look_uniforms(self.look_values(!resampled && !self.finishes(), cover))
    }

    /// The grading of the finishing pass: the look's numbers when there is one.
    pub(crate) fn finish_grade(&self, fx: PostProcessing3D) -> PostProcessing3D {
        match self.color_look.filter(|_| self.feature_enabled(WorldFeatures3D::GRADING)) {
            Some(l) => PostProcessing3D { balance: l.balance, exposure: l.exposure, contrast: l.contrast, saturation: l.saturation, ..fx },
            None => fx,
        }
    }

    /// What is left for the finishing pass after `finish_grade`: the table. Its first stage, the
    /// bloom source, stays without.
    pub(crate) fn finish_look(&self, on: bool) -> [(&'static str, Uniform); 2] {
        let (_, grade) = self.look_values(on, 1.);
        look_uniforms((Vec3::ONE, Vec4::new(0., 1., 1., grade.w)))
    }

    /// `clear` as the main pass clears with it: with the look when materials draw it.
    pub(crate) fn clear_color(&self) -> Vec3 {
        let (gain, grade) = self.look_values(!self.finishes(), 1.);
        if self.color_look.is_none() || (gain == Vec3::ONE && grade == Vec4::new(0., 1., 1., 0.)) {
            return self.clear;
        }
        let c = self.clear.clamp(Vec3::ZERO, Vec3::ONE) * gain + grade.x;
        let c = Vec3::splat(c.dot(Vec3::new(0.2126, 0.7152, 0.0722))).lerp(c, grade.y).clamp(Vec3::ZERO, Vec3::ONE);
        let Some(t) = self.look_table().map(|id| &self.textures[id.0]).filter(|t| grade.w > 0. && !t.rgba.is_empty()) else {
            return c;
        };
        let n = t.h as usize;
        let p = c * (n - 1) as f32;
        let low = p.floor().min(Vec3::splat((n - 2) as f32));
        let share = p - low;
        let mut sum = Vec3::ZERO;
        for corner in 0..8 {
            let at = |axis: usize| low[axis] as usize + (corner >> axis & 1);
            let weight: f32 = (0..3).map(|a| if corner >> a & 1 == 1 { share[a] } else { 1. - share[a] }).product();
            let i = (at(1) * t.w as usize + at(2) * n + at(0)) * 4;
            sum += weight * Vec3::new(t.rgba[i] as f32, t.rgba[i + 1] as f32, t.rgba[i + 2] as f32) / 255.;
        }
        sum
    }
}

fn look_uniforms((gain, grade): (Vec3, Vec4)) -> [(&'static str, Uniform); 2] {
    [("lookGain", Uniform::Vec3(gain)), ("lookGrade", Uniform::Vec4(grade))]
}

/// The name of the color `fs` writes, when it has its own `main` the look can follow.
pub(crate) fn output(fs: &str) -> Option<&str> {
    if !fs.contains("void main(") {
        return None;
    }
    fs.match_indices("out vec4 ").find_map(|(i, t)| {
        let before = fs[..i].chars().next_back().is_none_or(|c| c.is_whitespace() || c == ';' || c == ')');
        let name = &fs[i + t.len()..];
        let name = &name[..name.find(|c: char| !c.is_alphanumeric() && c != '_')?];
        (before && fs[i + t.len() + name.len()..].trim_start().starts_with(';')).then_some(name)
    })
}

/// `fs` with the look after its own `main`.
pub(crate) fn wrap(fs: &str) -> String {
    let out = output(fs).expect("checked by variant");
    fs.replacen("void main(", "void worldMain(", 1) + &include_str!("look.glsl").replace("LOOK_OUT", out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World3D {
        World3D::new(Camera3D::perspective(45., 0.1, 10.))
    }

    #[test]
    fn a_look_is_checked_and_replaces_the_grading() {
        let mut w = world();
        w.clear = Vec3::new(0.2, 0.5, 0.8);
        assert_eq!(w.clear_color(), w.clear);
        assert!(w.set_color_look(Some(ColorLook3D { exposure: f32::NAN, ..Default::default() })).is_err());
        assert!(w.set_color_look(Some(ColorLook3D { table: Some(TextureId(7)), ..Default::default() })).is_err());
        let wrong = w.texture(Texture::rgba(8, 4, vec![0; 128], false));
        assert!(w.set_color_look(Some(ColorLook3D { table: Some(wrong), ..Default::default() })).is_err());
        // Exact for a table that swaps red and blue.
        let table = (0..8u8).flat_map(|i| [i % 4 / 2 * 255, i / 4 * 255, i % 2 * 255, 255]).collect();
        let table = w.texture(Texture::rgba(4, 2, table, false));
        w.set_color_look(Some(ColorLook3D { table: Some(table), ..Default::default() })).unwrap();
        assert!(w.clear_color().abs_diff_eq(Vec3::new(0.8, 0.5, 0.2), 1e-5), "{}", w.clear_color());
        // The look stands in for the grading of post_processing, which then has nothing left to do.
        w.post_processing = Some(PostProcessing3D { exposure: 1., ..Default::default() });
        assert!(!w.finishes());
        w.post_processing = Some(PostProcessing3D { exposure: 1., bloom: 0.5, ..Default::default() });
        assert!(w.finishes());
        assert_eq!(w.enabled_post().unwrap().exposure, 0.);
        assert_eq!(w.clear_color(), w.clear, "the finishing pass does it");
        w.set_color_look(None).unwrap();
        assert_eq!(w.enabled_post().unwrap().exposure, 1.);
    }

    #[test]
    fn the_look_follows_any_shader_with_a_color() {
        assert_eq!(output("in vec2 a; out vec4 color;\nvoid main() {}"), Some("color"));
        assert_eq!(output("layout(location=0) out vec4 c ;\nvoid main(void){}"), Some("c"));
        assert_eq!(output("void f(out vec4 x){}\nvoid main(){}"), None);
        assert_eq!(output("void main(){}"), None);
        assert!(wrap("out vec4 c;\nvoid main(){c=vec4(1.);}").contains("float cover=lookGrade.z>1.5?c.a"));
    }
}
