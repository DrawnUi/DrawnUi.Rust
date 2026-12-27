//! Ambient occlusion of a world: soft shade in corners, under and between objects. The opaque
//! scene's depth is drawn at half size before the frame, so the materials can dim their fill light
//! with it and leave sun, lamps and reflections alone.
use super::*;

/// Shade in creases, corners and under objects ([`World3D::ambient_occlusion`]). It dims the light
/// from all around (`sky_light`, `ground_light`, `set_sky`), never sun, lamps or reflections. For
/// desktop quality levels: it draws the opaque scene once more, at half size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientOcclusion3D {
    /// How far a surface shades the surfaces around it, world units (0.6 by default).
    pub radius: f32,
    /// How dark the shade gets (1 by default, 0 = none, up to about 3).
    pub intensity: f32,
}

impl Default for AmbientOcclusion3D {
    fn default() -> Self {
        Self { radius: 0.6, intensity: 1. }
    }
}

impl World3D {
    /// The settings in use; `None` = off, and nothing is drawn or built for it.
    pub(crate) fn active_ambient(&self) -> Option<AmbientOcclusion3D> {
        // Drawn on OpenGL and WebGL2.
        if cfg!(any(world_metal, target_os = "android")) {
            return None;
        }
        self.ambient_occlusion.filter(|a| {
            self.feature_enabled(WorldFeatures3D::AMBIENT_OCCLUSION)
                && a.radius > 0. && a.radius.is_finite() && a.intensity > 0. && a.intensity.is_finite()
        })
    }
}
