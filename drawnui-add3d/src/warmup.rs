//! Building the 3D programs an app will use ahead, while its loading screen shows
//! (`prepare_shaders`), as games compile their shaders while loading: a model or a mob that shows
//! up later finds its program built and draws in its first frame.

use std::cell::RefCell;
use std::rc::Rc;

use drawnui::{Cx, Gpu, IdleGpu};

use super::render;
use super::shaders::{Slot, Slots};

/// One program to build ahead: the SkSL texts of the slots a surface will draw with, as the app
/// gives them to `glow_shader`, `color_shader`, `normal_shader`, `movement_shader` and
/// `alpha_shader` (a material's slots over its control's: name the combination), and whether the
/// app's lights shine on it (`set_lights`). Each different set is a program of its own.
#[derive(Clone, Debug, Default)]
pub struct ShaderSet(Slots, bool);

impl ShaderSet {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot(mut self, slot: Slot, sksl: &str) -> Self {
        self.0.0[slot as usize] = Some(Rc::from(sksl));
        self
    }

    pub fn glow(self, sksl: &str) -> Self {
        self.slot(Slot::Glow, sksl)
    }

    pub fn color(self, sksl: &str) -> Self {
        self.slot(Slot::Color, sksl)
    }

    pub fn normal(self, sksl: &str) -> Self {
        self.slot(Slot::Normal, sksl)
    }

    pub fn movement(self, sksl: &str) -> Self {
        self.slot(Slot::Movement, sksl)
    }

    pub fn alpha(self, sksl: &str) -> Self {
        self.slot(Slot::Alpha, sksl)
    }

    /// Lit by the app's lights (`set_lights` with any light).
    pub fn lit(mut self, on: bool) -> Self {
        self.0.1 = on;
        self
    }

    /// Also the bloom passes (`bloom`): the first control with bloom then starts without building them.
    pub fn bloom(mut self, on: bool) -> Self {
        self.1 = on;
        self
    }
}

/// How far `prepare_shaders` got: a loading screen shows `built` of `total` and goes on once
/// `is_done`.
#[derive(Clone)]
pub struct ShaderWarmup(Rc<Vec<Slots>>);

impl ShaderWarmup {
    /// The programs asked for.
    pub fn total(&self) -> usize {
        self.0.len()
    }

    /// The programs built so far (failed ones included: see `errors`).
    pub fn built(&self) -> usize {
        self.0.iter().filter(|s| render::slots_state(s).is_some()).count()
    }

    pub fn is_done(&self) -> bool {
        self.built() == self.total()
    }

    /// Why programs did not compile, one line each.
    pub fn errors(&self) -> Vec<String> {
        self.0.iter().filter_map(|s| render::slots_state(s)?.err()).map(|log| log.trim().to_string()).collect()
    }
}

thread_local! {
    /// Programs asked for and not built yet.
    static PENDING: RefCell<Vec<Slots>> = const { RefCell::new(Vec::new()) };
    /// The bloom passes are asked for and not built yet.
    static BLOOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Builds the programs of `sets` after the next frames, off the UI thread where the GPU allows it
/// (see the 3D skill). Opt-in: call it while the loading screen shows, then wait for
/// `is_done` (or go on: a surface whose program is not built yet shows once it is).
/// Covers models without shadows and without a skeleton; with either of them the first frame
/// still builds its programs.
pub fn prepare_shaders(cx: &mut Cx, sets: &[ShaderSet]) -> ShaderWarmup {
    let slots: Vec<Slots> = sets.iter().map(|s| s.0.clone()).filter(|s| !s.is_empty()).collect();
    let bloom = sets.iter().any(|s| s.1);
    let idle = PENDING.with_borrow_mut(|pending| {
        let idle = pending.is_empty() && !BLOOM.get();
        BLOOM.set(BLOOM.get() || bloom);
        for s in &slots {
            if !pending.contains(s) {
                pending.push(s.clone());
            }
        }
        idle && (!pending.is_empty() || bloom)
    });
    // One task drains the queue (no 3D control needs to exist yet); it ends once all are built.
    if idle {
        cx.queue_gpu_task(|cx| if drain(cx.gpu) { IdleGpu::Later } else { IdleGpu::Done });
    }
    render::start_program();
    ShaderWarmup(Rc::new(slots))
}

/// After a frame, with the GPU: asks for every pending program; true while some are not built.
fn drain(gpu: &mut Gpu) -> bool {
    if BLOOM.get() {
        BLOOM.set(!render::prepare_bloom(gpu));
    }
    PENDING.with_borrow_mut(|pending| {
        for s in pending.iter() {
            render::prepare_slots(gpu, s);
        }
        pending.retain(|s| render::slots_state(s).is_none());
        !pending.is_empty() || BLOOM.get()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders::ShaderState;
    use drawnui::prelude::Color;

    const GLOW: &str = "half4 main(float2 p) { return half4(1.0); }";

    /// The GPU context keeps one program per `Slots` key: a model draws without building a new
    /// program when the key it asks for at the draw (no skin, no shadow maps) is the one
    /// `prepare_shaders` built. Shadows and skeletons ask for other keys (see the doc comment).
    #[test]
    fn a_prepared_set_is_the_program_a_model_with_its_shader_draws_with() {
        let sun = crate::Light::Directional { direction: [0.0, 1.0, -1.0], color: Color::WHITE, intensity: 1.0 };
        for lit in [false, true] {
            let mut state = ShaderState::default();
            state.set_slot(Slot::Glow, Some(GLOW));
            state.set_lights(if lit { std::slice::from_ref(&sun) } else { &[] });
            let prepared = ShaderSet::new().glow(GLOW).lit(lit).0;
            assert_eq!(state.slots.variant(false, 0), prepared, "lit {lit}: drawn key = prepared key");
            assert_ne!(state.slots.variant(true, 0), prepared, "lit {lit}: a skinned mesh asks for another program");
            assert_ne!(state.slots.variant(false, 1), prepared, "lit {lit}: shadow maps ask for another program");
        }
    }
}
