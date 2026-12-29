//! Height-dependent aerial perspective for World3D. All colors use linear RGB.
use super::{Vec3, Vec4};

#[derive(Clone, Copy, Debug)]
pub struct Atmosphere {
    /// Extinction per world unit at base_height.
    pub density: f32,
    pub base_height: f32,
    /// Inverse scale height. Zero gives homogeneous air.
    pub height_falloff: f32,
    /// Skip first part of each view ray, measured in world units.
    pub start: f32,
    pub color: Vec3,
    /// Additional haze radiance in direction of world sun.
    pub sun_color: Vec3,
    /// Higher values narrow forward scattering.
    pub sun_power: f32,
    /// Fade entire effect, including shafts, in 0..1. Zero leaves clear air.
    pub strength: f32,
    /// Additional forward scattering along sunlit segments.
    pub shaft_strength: f32,
    /// Maximum shadow comparisons per pixel, clamped to 12. Zero disables shafts.
    pub shaft_samples: u8,
    /// Limit sampled segment measured from eye in world units.
    pub shaft_distance: f32,
}
impl Default for Atmosphere {
    fn default() -> Self {
        Self {
            density: 0.002,
            base_height: 0.,
            height_falloff: 0.018,
            start: 0.,
            color: Vec3::new(0.34, 0.46, 0.62),
            sun_color: Vec3::new(0.6, 0.4, 0.22),
            sun_power: 12.,
            strength: 1.,
            shaft_strength: 0.,
            shaft_samples: 0,
            shaft_distance: 60.,
        }
    }
}
impl Atmosphere {
    pub(super) fn uniforms(self, shadow: bool) -> [Vec4; 4] {
        fn finite(x: f32) -> f32 {
            if x.is_finite() { x } else { 0. }
        }
        fn positive(x: f32) -> f32 {
            finite(x).max(0.)
        }
        fn rgb(v: Vec3) -> Vec3 {
            if v.is_finite() {
                v.max(Vec3::ZERO)
            } else {
                Vec3::ZERO
            }
        }
        let start = positive(self.start);
        let distance = positive(self.shaft_distance);
        let strength = positive(self.strength).min(1.);
        let scatter = positive(self.shaft_strength);
        let density = positive(self.density);
        let steps = if shadow && strength > 0. && density > 0. && scatter > 0. && distance > start {
            self.shaft_samples.min(12) as f32
        } else {
            0.
        };
        [
            Vec4::new(1., strength, start, steps),
            Vec4::new(
                density,
                finite(self.base_height),
                positive(self.height_falloff),
                distance,
            ),
            rgb(self.color).extend(finite(self.sun_power).clamp(1., 256.)),
            rgb(self.sun_color).extend(scatter),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_kernel_compiles_as_sksl() {
        let program = concat!(
            "uniform float4 airControl, airTint, airSun, airMedium;\n",
            "float worldAirVisibility(float3 p) { return 1.; }\n",
            include_str!("atmosphere.sksl"),
            "half4 main(float2 p) { return half4(worldAtmosphere(float3(0.),float3(0.),float3(p,1.),float3(0.,0.,1.)),1.); }",
        );
        drawnui::skia::RuntimeEffect::make_for_shader(program, None).unwrap();
    }

    #[test]
    fn air_budget_obeys_shadow_availability_and_fade() {
        let mut air = Atmosphere {
            start: 5.,
            shaft_distance: 50.,
            shaft_samples: 255,
            shaft_strength: 0.4,
            ..Default::default()
        };
        assert_eq!(air.uniforms(true)[0], Vec4::new(1., 1., 5., 12.));
        assert_eq!(air.uniforms(false)[0].w, 0.);
        air.shaft_samples = 3;
        assert_eq!(air.uniforms(true)[0].w, 3.);
        air.strength = 0.;
        assert_eq!(air.uniforms(true)[0], Vec4::new(1., 0., 5., 0.));
        air.strength = 1.;
        air.shaft_distance = air.start;
        assert_eq!(air.uniforms(true)[0].w, 0.);
    }

    #[test]
    fn invalid_atmosphere_does_not_send_nan_or_negative_density() {
        let air = Atmosphere {
            strength: f32::INFINITY,
            density: -1.,
            sun_color: Vec3::NAN,
            height_falloff: f32::NAN,
            sun_power: -3.,
            ..Default::default()
        };
        let packed = air.uniforms(true);
        assert!(packed.iter().all(|v| v.is_finite()));
        assert_eq!(packed[1].x, 0.);
        assert_eq!(packed[2].w, 1.);
    }
}
