use super::*;
/// Optional display-space finish for World3D GL/WebGL2 and Android Vulkan. Distances in world units.
/// Bloom threshold is normalized display brightness. Exposure in stops, blur in render pixels.
#[derive(Clone, Copy, Debug)]
pub struct PostProcessing3D {
    pub balance: Vec3,
    pub bloom: f32,
    pub threshold: f32,
    pub focus_distance: f32,
    pub focus_range: f32,
    pub blur_pixels: f32,
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
}
impl Default for PostProcessing3D {
    fn default() -> Self {
        Self {
            balance: Vec3::ONE,
            bloom: 0.,
            threshold: 0.8,
            focus_distance: 10.,
            focus_range: 4.,
            blur_pixels: 0.,
            exposure: 0.,
            contrast: 1.,
            saturation: 1.,
        }
    }
}
impl PostProcessing3D {
    pub(crate) fn active(self) -> Option<Self> {
        let Self {
            balance,
            bloom,
            threshold,
            focus_distance,
            focus_range,
            blur_pixels,
            exposure,
            contrast,
            saturation,
        } = self;
        if !balance.is_finite()
            || ![
                bloom,
                threshold,
                focus_distance,
                focus_range,
                blur_pixels,
                exposure,
                contrast,
                saturation,
            ]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        if balance == Vec3::ONE
            && bloom <= 0.
            && blur_pixels <= 0.
            && exposure == 0.
            && contrast == 1.
            && saturation == 1.
        {
            return None;
        }
        Some(Self {
            balance: balance.clamp(Vec3::ZERO, Vec3::splat(4.)),
            bloom: bloom.clamp(0., 4.),
            threshold: threshold.clamp(0., 0.999),
            focus_distance: focus_distance.max(0.),
            focus_range: focus_range.max(0.001),
            blur_pixels: blur_pixels.clamp(0., 16.),
            exposure: exposure.clamp(-6., 6.),
            contrast: contrast.clamp(0., 3.),
            saturation: saturation.clamp(0., 3.),
        })
    }
}
#[test]
fn finish_is_opt_in() {
    let mut fx = PostProcessing3D::default();
    assert!(fx.active().is_none());
    fx.blur_pixels = 100.;
    assert_eq!(fx.active().unwrap().blur_pixels, 16.);
    fx.contrast = f32::NAN;
    assert!(fx.active().is_none());
}
