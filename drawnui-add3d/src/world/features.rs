use super::*;

/// Per-world render exclusions. Combine with |. Default NONE preserves scene settings.
/// No effect on app-owned update loops or custom shader logic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldFeatures3D(u32);
impl WorldFeatures3D {
    pub const NONE: Self = Self(0);
    pub const ATMOSPHERE: Self = Self(1 << 0);
    pub const SHAFTS: Self = Self(1 << 1);
    pub const VOLUMETRIC_FOG: Self = Self(1 << 2);
    pub const CLEARCOAT: Self = Self(1 << 3);
    pub const SSR: Self = Self(1 << 4);
    pub const PLANAR: Self = Self(1 << 5);
    pub const PROBES: Self = Self(1 << 6);
    pub const OBJECT_MOTION: Self = Self(1 << 7);
    pub const POST_PROCESSING: Self = Self(1 << 8);
    pub const BLOOM: Self = Self(1 << 9);
    pub const DEPTH_OF_FIELD: Self = Self(1 << 10);
    pub const GRADING: Self = Self(1 << 11);
    pub const POINT_LIGHTS: Self = Self(1 << 12);
    pub const GLOW: Self = Self(1 << 13);
    pub const PARTICLES: Self = Self(1 << 14);
    pub const RAIN: Self = Self(1 << 15);
    pub const WETNESS: Self = Self(1 << 16);
    pub const SMAA: Self = Self(1 << 17);
    /// Skip legacy mirror_y capture without disabling selective planar reflections.
    pub const SEA_MIRROR: Self = Self(1 << 18);
    pub const AMBIENT_OCCLUSION: Self = Self(1 << 19);
    pub const HDR: Self = Self(1 << 20);
    pub const NEAR_SHADOWS: Self = Self(1 << 21);
    pub const ALL: Self = Self((1 << 22) - 1);
    pub const fn bits(self) -> u32 {
        self.0
    }
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !Self::ALL.0 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}
impl std::ops::BitOr for WorldFeatures3D {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
// Two more bits a refused shader can switch off; apps have settings of their own for them.
/// The camera's motion blur and heat haze.
pub(super) const CAMERA_BLUR: WorldFeatures3D = WorldFeatures3D(1 << 22);
/// `World3D::sharpen`.
pub(super) const SHARPEN: WorldFeatures3D = WorldFeatures3D(1 << 23);

impl World3D {
    /// Replace excluded effects without changing materials, camera, LOD or authored state.
    pub fn set_disabled_features(&mut self, mask: WorldFeatures3D) {
        self.disabled_features = mask;
    }
    pub fn disabled_features(&self) -> WorldFeatures3D {
        self.disabled_features
    }
    pub fn feature_enabled(&self, mask: WorldFeatures3D) -> bool {
        !self.disabled_features.intersects(mask) && !self.refused.features().intersects(mask)
    }
    /// Effective legacy mirror plane. Configured height survives temporary occlusion.
    pub fn active_mirror(&self) -> Option<f32> {
        self.mirror_y
            .filter(|&y| self.camera.eye.y > y && self.feature_enabled(WorldFeatures3D::SEA_MIRROR))
    }
    pub(crate) fn active_probe(&self) -> Option<&ReflectionProbe> {
        self.reflection_probe
            .as_ref()
            .filter(|_| self.feature_enabled(WorldFeatures3D::PROBES))
    }
    pub(crate) fn active_air(&self) -> Option<Atmosphere> {
        let mut air = self
            .atmosphere
            .filter(|_| self.feature_enabled(WorldFeatures3D::ATMOSPHERE))?;
        if !self.feature_enabled(WorldFeatures3D::SHAFTS) {
            air.shaft_samples = 0;
            air.shaft_strength = 0.;
        }
        Some(air)
    }
    pub(crate) fn enabled_post(&self) -> Option<PostProcessing3D> {
        let mut p = self
            .post_processing
            .filter(|_| self.feature_enabled(WorldFeatures3D::POST_PROCESSING))?;
        if !self.feature_enabled(WorldFeatures3D::BLOOM) {
            p.bloom = 0.;
        }
        if !self.feature_enabled(WorldFeatures3D::DEPTH_OF_FIELD) {
            p.blur_pixels = 0.;
        }
        // A color look stands in for this grading.
        if !self.feature_enabled(WorldFeatures3D::GRADING) || self.color_look.is_some() {
            p.balance = Vec3::ONE;
            p.exposure = 0.;
            p.saturation = 1.;
            p.contrast = 1.;
        }
        Some(p)
    }
    /// The frame keeps light above white.
    pub(crate) fn active_hdr(&self) -> bool {
        self.hdr && self.feature_enabled(WorldFeatures3D::HDR)
    }

    /// What the finishing pass does besides fog, `None` when nothing asks for it. An HDR frame
    /// always needs it, for its tone curve.
    pub(crate) fn finishing(&self) -> Option<PostProcessing3D> {
        self.enabled_post().and_then(PostProcessing3D::active).or_else(|| self.active_hdr().then(Default::default))
    }

    /// How much the last pass sharpens, `None` when there is no such pass.
    pub(crate) fn sharpening(&self) -> Option<f32> {
        (self.sharpen.is_finite() && self.sharpen > 0. && self.feature_enabled(SHARPEN)).then(|| self.sharpen.min(1.))
    }

    /// The camera's motion blur or heat haze asks for its pass.
    pub(crate) fn blurs_camera(&self) -> bool {
        (self.shutter > 0. || self.heat_haze.iter().any(Option::is_some)) && self.feature_enabled(CAMERA_BLUR)
    }

    /// Hot air is drawn: its pass reads how far the scene is.
    pub(crate) fn hazes(&self) -> bool {
        self.heat_haze.iter().flatten().any(|h| h.strength > 0.) && self.blurs_camera() && self.camera.ortho_height.is_none()
    }

    pub(crate) fn active_wetness(&self, m: &Material3D) -> Vec4 {
        if self.feature_enabled(WorldFeatures3D::WETNESS) {
            m.wetness
        } else {
            Vec4::ZERO
        }
    }
    pub(super) fn active_lights(&self) -> &lights::Lighting {
        if self.feature_enabled(WorldFeatures3D::POINT_LIGHTS) {
            &self.lighting
        } else {
            static OFF: std::sync::LazyLock<lights::Lighting> =
                std::sync::LazyLock::new(Default::default);
            &OFF
        }
    }
    pub(crate) fn has_object_motion(&self) -> bool {
        self.feature_enabled(WorldFeatures3D::OBJECT_MOTION) && !self.motion_roots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorldFeatures3D as F;

    fn scene() -> World3D {
        World3D::new(Camera3D::perspective(45., 0.1, 800.))
    }

    #[test]
    fn mask_contract_and_reversible_effects() {
        let flags = [
            F::ATMOSPHERE,
            F::SHAFTS,
            F::VOLUMETRIC_FOG,
            F::CLEARCOAT,
            F::SSR,
            F::PLANAR,
            F::PROBES,
            F::OBJECT_MOTION,
            F::POST_PROCESSING,
            F::BLOOM,
            F::DEPTH_OF_FIELD,
            F::GRADING,
            F::POINT_LIGHTS,
            F::GLOW,
            F::PARTICLES,
            F::RAIN,
            F::WETNESS,
            F::SMAA,
            F::SEA_MIRROR,
            F::AMBIENT_OCCLUSION,
            F::HDR,
            F::NEAR_SHADOWS,
        ];
        for (i, flag) in flags.into_iter().enumerate() {
            assert_eq!(flag.bits(), 1 << i);
        }
        assert_eq!(F::from_bits((1 << flags.len()) - 1), Some(F::ALL));
        assert!(F::from_bits(1 << flags.len()).is_none());
        let mut w = scene();
        assert_eq!(w.disabled_features(), F::NONE);
        w.atmosphere = Some(Atmosphere {
            shaft_samples: 4,
            shaft_strength: 0.8,
            ..Default::default()
        });
        w.volumetric_fog = Some(Default::default());
        w.post_processing = Some(PostProcessing3D {
            bloom: 0.4,
            exposure: 1.,
            blur_pixels: 3.,
            ..Default::default()
        });
        w.set_point_lights(&[PointLight3D {
            position: Vec3::Y,
            color: Vec3::ONE,
            intensity: 1.,
            radius: 5.,
        }]);
        w.set_reflection_probe(Some(ReflectionProbe::new(Vec3::ZERO, 4., 64, 1).unwrap()));
        w.shutter = 0.01;
        w.mirror_y = Some(-2.);
        w.fog = Some((Vec3::ONE, 10., 200.));
        let mut m = Material3D::default();
        m.set_wetness(Some((1., 0.1, 0.4, 0.5)));
        w.set_disabled_features(F::SHAFTS | F::GRADING | F::BLOOM);
        assert_eq!(w.active_air().unwrap().shaft_samples, 0);
        let p = w.enabled_post().unwrap();
        assert_eq!((p.bloom, p.exposure, p.blur_pixels), (0., 0., 3.));
        w.set_disabled_features(F::DEPTH_OF_FIELD);
        let p = w.enabled_post().unwrap();
        assert_eq!((p.bloom, p.exposure, p.blur_pixels), (0.4, 1., 0.));
        w.set_disabled_features(F::ALL);
        assert!(w.active_air().is_none() && w.enabled_post().is_none());
        assert!(w.volume_settings().is_none() && w.active_probe().is_none());
        assert_eq!(w.active_wetness(&m), Vec4::ZERO);
        assert_eq!(w.active_lights().count, 0);
        assert_eq!(
            (w.mirror_y, w.shutter, w.fog.unwrap().2),
            (Some(-2.), 0.01, 200.)
        );
        w.set_disabled_features(F::NONE);
        assert_eq!(w.active_lights().count, 1);
        assert_eq!(w.active_air().unwrap().shaft_samples, 4);
        assert!(w.active_probe().is_some() && w.volume_settings().is_some());
        assert_eq!(w.active_wetness(&m).x, 1.);
        assert_eq!(w.enabled_post().unwrap().bloom, 0.4);
    }

    #[test]
    fn emitter_switches_filter_draws_without_hiding_children() {
        let mut w = scene();
        let glow = w.add_glow(None, Vec3::ZERO, Default::default());
        let particles = w
            .add_particles(Some(glow), Vec3::ZERO, Default::default())
            .unwrap();
        let rain = w
            .add_rain(
                Vec3::ZERO,
                Rain3D {
                    count: 4,
                    ..Default::default()
                },
            )
            .unwrap();
        for id in [glow, particles, rain] {
            w.node(id).cull = false;
        }
        for (mask, ids) in [
            (F::GLOW, vec![particles, rain]),
            (F::PARTICLES, vec![glow, rain]),
            (F::RAIN, vec![glow, particles]),
            (F::ALL, vec![]),
            (F::NONE, vec![glow, particles, rain]),
        ] {
            w.set_disabled_features(mask);
            let (draws, _) = gpu::collect(&w, Mat4::IDENTITY, None, &mut Stats::default());
            assert_eq!(ids.len(), draws.len());
            for id in ids {
                assert!(
                    draws
                        .iter()
                        .any(|d| d.mat == w.nodes[id.0].geometry.unwrap().1)
                );
            }
        }
    }
}

#[test]
fn sharpening_takes_zero_to_one() {
    let mut w = World3D::new(crate::world::Camera3D::perspective(45., 0.1, 10.));
    for (set, want) in [(0., None), (0.4, Some(0.4)), (3., Some(1.)), (-1., None), (f32::NAN, None), (f32::INFINITY, None), (f32::NEG_INFINITY, None)] {
        w.sharpen = set;
        assert_eq!(w.sharpening(), want, "{set}");
        assert_eq!(w.state_copy().sharpening(), want, "{set}");
    }
}
