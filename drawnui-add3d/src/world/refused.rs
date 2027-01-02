//! Shaders the GPU driver does not take. What such a shader belongs to is not drawn: the objects
//! of a material, or the effect a pass makes. The rest of the world stays on screen.
use super::{WorldFeatures3D, features, gpu::{self, Key, ProgramId}, World3D};
use std::{cell::{Cell, RefCell}, collections::HashSet};

/// Shared by a world and the copies it prepares states from.
#[derive(Default)]
pub(crate) struct Refused {
    /// With whether the program reads the reflection probe.
    programs: RefCell<HashSet<(ProgramId, bool)>>,
    features: Cell<WorldFeatures3D>,
}

impl Refused {
    pub(crate) fn features(&self) -> WorldFeatures3D {
        self.features.get()
    }
    pub(crate) fn has(&self, key: Key, receive: bool) -> bool {
        self.programs.borrow().contains(&(key.into(), receive))
    }
    pub(crate) fn any(&self) -> bool {
        !self.programs.borrow().is_empty()
    }
    /// A new GPU context or device answers again.
    pub(crate) fn clear(&self) {
        self.programs.borrow_mut().clear();
        self.features.set(WorldFeatures3D::NONE);
    }
    /// Notes `key` with one log line. `Ok`: a material's program, its objects are left out.
    /// `Err`: an effect's pass; the effect is off from here on and the frame is drawn again.
    pub(crate) fn add(&self, key: Key, receive: bool, reason: &str) -> Result<(), String> {
        let effect = pass_features(key);
        if self.programs.borrow_mut().insert((key.into(), receive)) {
            let what = if effect == WorldFeatures3D::NONE { "what it belongs to is not drawn" } else { "its effect is off" };
            // Always written, in release builds too: without it an object is missing for no visible reason.
            crate::log_failure(&format!("Add3D World3D: the GPU driver refused a shader, {what}: {reason}"));
        }
        if effect == WorldFeatures3D::NONE {
            return Ok(());
        }
        self.features.set(self.features.get() | effect);
        Err(reason.to_string())
    }
}

/// The effects that cannot be drawn without the pass `key`; `NONE` for a material's program.
fn pass_features(key: Key) -> WorldFeatures3D {
    use WorldFeatures3D as F;
    let is = |k: Key| key.1 == k.1;
    let text = |marker: &str| key.1.contains(marker);
    if is(gpu::MOTION) {
        // Vulkan and Metal start the reflections' and the moving objects' pass with it.
        features::CAMERA_BLUR | F::SSR | F::OBJECT_MOTION
    } else if is(gpu::object_motion::KEY) {
        F::OBJECT_MOTION
    } else if text("sampler2D selectedMirror") || [gpu::ssr::MASK, gpu::ssr::DEPTH_MASK].iter().any(|k| is(*k)) {
        F::SSR
    } else if is(gpu::ambient::shade()) || is(gpu::ambient::BLUR) {
        F::AMBIENT_OCCLUSION
    } else if is(gpu::smaa::EDGE_DEPTH) || gpu::smaa::STAGES.iter().any(|k| is(*k)) {
        F::SMAA
    } else if is(gpu::finish::SHARPEN) {
        features::SHARPEN
    } else if text("sampler2D sceneDepth,noiseField") {
        F::VOLUMETRIC_FOG
    } else if text("sampler2D imageColor,imageDepth,imageBloom") {
        // The pass that mixes in the fog and gives an HDR frame its tone curve.
        F::POST_PROCESSING | F::HDR | F::VOLUMETRIC_FOG
    } else {
        F::NONE
    }
}

impl World3D {
    /// Leaves out of `draws` the objects whose material the driver refused, their shadow too.
    pub(crate) fn leave_out_refused(&self, draws: &mut Vec<gpu::Draw>) {
        if !self.refused.any() {
            return;
        }
        draws.retain(|d| {
            let key = gpu::skinned(gpu::material_key(self, &self.materials[d.mat.0], false), d.skin > 0);
            !self.refused.has(key, false) && !self.refused.has(key, true)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Camera3D, Mat4, Material3D, PostProcessing3D};

    #[test]
    fn a_pass_takes_its_own_effect_and_a_material_none() {
        use WorldFeatures3D as F;
        let mut w = World3D::new(Camera3D::perspective(45., 0.1, 100.));
        w.hdr = true;
        w.post_processing = Some(PostProcessing3D { bloom: 0.3, ..Default::default() });
        for (key, effect) in [
            (gpu::MOTION, F::SSR),
            (gpu::object_motion::KEY, F::OBJECT_MOTION),
            (gpu::skinned(gpu::object_motion::KEY, true), F::OBJECT_MOTION),
            (gpu::ssr::KEY, F::SSR),
            (gpu::ssr::key(&w), F::SSR),
            (gpu::ssr::MASK, F::SSR),
            (gpu::ssr::DEPTH_MASK, F::SSR),
            (gpu::ambient::shade(), F::AMBIENT_OCCLUSION),
            (gpu::ambient::BLUR, F::AMBIENT_OCCLUSION),
            (gpu::smaa::EDGE_DEPTH, F::SMAA),
            (gpu::smaa::STAGES[2], F::SMAA),
            (gpu::finish::SHARPEN, features::SHARPEN),
            (gpu::ray_key(&w), F::VOLUMETRIC_FOG),
            (gpu::finish::key(&w), F::HDR),
        ] {
            assert!(pass_features(key).intersects(effect), "{}", &key.1[..key.1.len().min(200)]);
        }
        for depth in [false, true] {
            assert_eq!(pass_features(gpu::material_key(&w, &Material3D::default(), depth)), F::NONE);
        }
        assert!(w.active_hdr());
        assert!(w.refused.add(gpu::finish::key(&w), false, "test").is_err());
        assert!(!w.active_hdr() && w.finishing().is_none(), "no finishing pass, no HDR frame");
        w.refused.clear();
        assert!(w.active_hdr());
    }

    #[test]
    fn only_the_objects_of_a_refused_material_are_left_out() {
        let mut w = World3D::new(Camera3D::perspective(45., 0.1, 100.));
        let mesh = w.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let good = w.material(Material3D::default());
        let bad = w.material(Material3D { fragment: Some("#version 330 core\nbroken"), ..Default::default() });
        for m in [good, bad, good] {
            w.add(None, mesh, m, Mat4::IDENTITY);
        }
        let seen = |w: &World3D| {
            let light = w.sun_direction;
            let light = crate::world::ShadowMap3D { resolution: 64, span: 20., center: Default::default(), bias: 0., normal_bias: 0. }.matrix(light);
            let (main, casters, _) = gpu::collect_scene(w, Mat4::from_scale(glam::Vec3::splat(0.1)), Some(light), &mut Default::default(), None);
            (main.len(), casters.len())
        };
        assert_eq!(seen(&w), (3, 3));
        let key = gpu::material_key(&w, &w.materials[bad.0], false);
        assert!(w.refused.add(key, false, "test").is_ok());
        assert_eq!(seen(&w), (2, 2), "the object and its shadow");
        // Its shader repaired, the object is back.
        w.material_mut(bad).fragment = None;
        assert_eq!(seen(&w), (3, 3));
    }
}
