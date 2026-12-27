//! Analytic reflections for built-in metallic-roughness materials. No scene capture.
use super::{Vec3, Vec4, World3D};

/// Two-sided luminous rectangle. Tangent vectors point from center to edge midpoints.
#[derive(Clone, Copy, Debug)]
pub struct ReflectedStrip {
    center: Vec3,
    u: Vec3,
    v: Vec3,
    radiance: Vec3,
}

impl ReflectedStrip {
    /// Axes must be perpendicular and nonzero. Radiance is linear and may exceed 1.
    pub fn new(
        center: Vec3,
        half_u: Vec3,
        half_v: Vec3,
        radiance: Vec3,
    ) -> Result<Self, &'static str> {
        let Some(u) = half_u.try_normalize() else {
            return Err("invalid strip U axis");
        };
        let Some(v) = half_v.try_normalize() else {
            return Err("invalid strip V axis");
        };
        if !center.is_finite()
            || !radiance.is_finite()
            || radiance.min_element() < 0.0
            || u.dot(v).abs() > 0.0001
            || half_u.length().min(half_v.length()) < 0.0001
        {
            return Err("expected finite strip, perpendicular axes and nonnegative radiance");
        }
        Ok(Self {
            center,
            u: half_u,
            v: half_v,
            radiance,
        })
    }
    fn packed(&self) -> [Vec4; 4] {
        [
            self.center.extend(1.),
            self.u.normalize().extend(self.u.length()),
            self.v.normalize().extend(self.v.length()),
            self.radiance.extend(0.),
        ]
    }
}

/// One axis-aligned reflection volume. Fade measures distance inside each face in world units.
/// Ground and sky are linear reflected radiances, independent of diffuse and direct lighting.
#[derive(Clone, Copy, Debug)]
pub struct LocalEnvironment {
    center: Vec3,
    half_size: Vec3,
    fade: f32,
    ground: Vec3,
    sky: Vec3,
    strips: [Option<ReflectedStrip>; 2],
}

impl LocalEnvironment {
    pub fn new(
        center: Vec3,
        half_size: Vec3,
        fade: f32,
        ground: Vec3,
        sky: Vec3,
    ) -> Result<Self, &'static str> {
        if !center.is_finite()
            || !half_size.is_finite()
            || !fade.is_finite()
            || fade <= 0.
            || half_size.min_element() < fade
            || !ground.is_finite()
            || !sky.is_finite()
            || ground.min(sky).min_element() < 0.
        {
            return Err("expected positive fade within box and finite nonnegative radiance");
        }
        Ok(Self {
            center,
            half_size,
            fade,
            ground,
            sky,
            strips: [None; 2],
        })
    }

    /// Replace or remove either reflected emitter without changing shader variant.
    pub fn set_strip(
        &mut self,
        index: usize,
        strip: Option<ReflectedStrip>,
    ) -> Result<(), &'static str> {
        *self
            .strips
            .get_mut(index)
            .ok_or("strip index must be 0 or 1")? = strip;
        Ok(())
    }

    pub(super) fn uniforms(&self, mut set: impl FnMut(&'static str, Vec4)) {
        set("zoneCenter", self.center.extend(self.fade));
        set("zoneExtent", self.half_size.extend(0.));
        set("zoneGround", self.ground.extend(0.));
        set("zoneSky", self.sky.extend(0.));
        for (names, strip) in [
            ["strip0Center", "strip0U", "strip0V", "strip0Color"],
            ["strip1Center", "strip1U", "strip1V", "strip1Color"],
        ]
        .into_iter()
        .zip(&self.strips)
        {
            let data = strip
                .as_ref()
                .map(ReflectedStrip::packed)
                .unwrap_or([Vec4::ZERO; 4]);
            for (name, value) in names.into_iter().zip(data) {
                set(name, value);
            }
        }
    }
}

impl World3D {
    /// Enable local reflections on built-in MetallicRoughness materials, or None for original shader.
    /// Set material reflectivity above zero. Custom fragments own their lighting.
    pub fn set_local_environment(&mut self, environment: Option<LocalEnvironment>) {
        self.local_environment = environment;
    }
}
