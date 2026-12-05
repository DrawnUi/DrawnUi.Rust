//! Lights shared by 3D surfaces and 2D effects: the app sets its `Light`s once (`Cx::set_lights`),
//! and every lit 2D effect (`ShaderLights::set_lights`) and 3D control that watches them
//! (`Cx::watch_lights`) follows. The light math is one SkSL text, `LIGHTS_SKSL`, which 3D programs
//! include and 2D effects prepend to their own text, so the same light on the same color gives the
//! same pixel in 2D and 3D.
//!
//! Field space, in points: x right, y down the field (toward the viewer: nearer), z = height above
//! the ground. A `SkiaScene3D` places its objects in its own points, so its field space is its
//! layer's points; 2D layers over the same field use the same numbers. A `SkiaModel3D` takes its
//! lights around the model as framed (center 0, radius 1) with the same axes: x right, y toward its
//! front, z up.

use skia_safe::Color;

use crate::effects::SkiaShaderEffect;

/// Lights at most, per control or effect.
pub const MAX_LIGHTS: usize = 8;

/// One light, in field space (see the module docs). Colors are sRGB; `intensity` multiplies them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    /// Parallel rays shining toward `direction` (a sun).
    Directional { direction: [f32; 3], color: Color, intensity: f32 },
    /// A bulb at `position`, fading out to nothing at `range` points (0 = no limit).
    Point { position: [f32; 3], color: Color, intensity: f32, range: f32 },
    /// A `Point` shining toward `direction` in a cone: full inside `inner` degrees from its axis,
    /// fading to nothing at `outer`.
    Spot { position: [f32; 3], direction: [f32; 3], color: Color, intensity: f32, range: f32, inner: f32, outer: f32 },
    /// Light from all around: `top` on surfaces facing up, `bottom` on those facing down.
    Sky { top: Color, bottom: Color },
}

/// The light library: uniforms and functions, valid SkSL (2D) and compiled into 3D programs.
/// `lightSurface` is the Lit look of add3d with these lights, with an optional last `metal`
/// argument (0..1, glTF metallic; without it 0); everything is linear color.
pub const LIGHTS_SKSL: &str = "
uniform float iLightCount;
uniform float iLightKind[8];
uniform float3 iLightPosition[8];
uniform float3 iLightDirection[8];
uniform float3 iLightColor[8];
uniform float iLightRange[8];
uniform float2 iLightCone[8];
uniform float3 iSkyTop;
uniform float3 iSkyBottom;
uniform float2 iFieldOrigin;
uniform float iFieldScale;
uniform float iFieldTilt;

float3 toLinear(float3 c) { return pow(max(c, float3(0.0)), float3(2.2)); }
float3 fromLinear(float3 c) { return pow(max(c, float3(0.0)), float3(1.0 / 2.2)); }

// A ground point from a 2D pixel: `coord` in the same pixels as iFieldOrigin, `height` in points.
float3 fieldFromScreen(float2 coord, float height) {
    float2 p = (coord - iFieldOrigin) / iFieldScale;
    return float3(p.x, p.y + height * cos(radians(iFieldTilt)), height);
}

// Toward the viewer from a 2D layer, in field space.
float3 fieldToEye() {
    float t = radians(iFieldTilt);
    return float3(0.0, cos(t), sin(t));
}

// A sprite's normal map as drawn (rgb = n * 0.5 + 0.5: red right, green up on screen, blue toward
// the viewer), as a field-space normal under iFieldTilt (90 = seen from straight above).
float3 normalFromMap(half4 map) {
    float3 m = float3(map.rgb) * 2.0 - 1.0;
    float t = radians(iFieldTilt);
    return normalize(float3(m.x, m.z * cos(t) - m.y * sin(t), m.y * cos(t) + m.z * sin(t)));
}

// A light at `position`: the direction toward it and how much of it arrives (fall-off and cone).
// Its values are passed in: portable SkSL indexes uniform arrays only with the loop's own index.
float4 lightAt(float kind, float3 at, float3 direction, float range, float2 cone, float3 position) {
    float3 toLight = -direction;
    float amount = 1.0;
    if (kind > 0.5) {
        float3 d = at - position;
        float dist = length(d);
        toLight = d / max(dist, 0.0001);
        if (range > 0.0) {
            float f = saturate(1.0 - dist / range);
            amount = f * f;
        }
        if (kind > 1.5) {
            amount *= smoothstep(cone.y, cone.x, dot(-toLight, direction));
        }
    }
    return float4(normalize(toLight), amount);
}

// How much of light i reaches `position` past what stands in its way: 1 here; a 3D surface with
// shadows swaps in its shadow maps.
float lightShadow(int i, float3 position) { return 1.0; }

// The Lit look: the sky, then each light's diffuse and a highlight as glossy as the surface is
// smooth (roughness 1 = none). `metal` 0..1 (glTF metallic): the diffuse part fades to nothing
// (albedo * (1 - metal)) and the highlight takes the surface's color and grows, as add3d's own
// light shades metal. Linear in, linear out.
float3 lightSurface(float3 position, float3 normal, float3 toEye, float3 albedo, float roughness, float metal) {
    metal = saturate(metal);
    float3 matte = albedo * (1.0 - metal);
    float3 lit = matte * mix(iSkyBottom, iSkyTop, 0.5 + 0.5 * normal.z);
    float gloss = 1.0 - saturate(roughness);
    float3 shine = mix(float3(1.0), albedo, metal) * ((0.55 + 0.45 * metal) * gloss * gloss);
    for (int i = 0; i < 8; i++) {
        if (float(i) >= iLightCount) { break; }
        float4 l = lightAt(iLightKind[i], iLightPosition[i], iLightDirection[i], iLightRange[i], iLightCone[i], position);
        float diffuse = max(dot(normal, l.xyz), 0.0);
        if (diffuse <= 0.0 || l.w <= 0.0) { continue; }
        float3 light = iLightColor[i] * l.w * lightShadow(i, position);
        lit += matte * light * diffuse;
        if (gloss > 0.01) {
            float s = pow(max(dot(normal, normalize(l.xyz + toEye)), 0.0), mix(6.0, 90.0, gloss * gloss));
            lit += light * shine * s;
        }
    }
    return lit;
}

// The Lit look of a surface that is not metal.
float3 lightSurface(float3 position, float3 normal, float3 toEye, float3 albedo, float roughness) {
    return lightSurface(position, normal, toEye, albedo, roughness, 0.0);
}

// The Toon look: two tones, lit and shade, from the sky plus the strongest light arriving here.
float3 lightToon(float3 position, float3 normal, float3 albedo) {
    float best = 0.0;
    float3 color = float3(0.0);
    float tone = 1.0;
    for (int i = 0; i < 8; i++) {
        if (float(i) >= iLightCount) { break; }
        float4 l = lightAt(iLightKind[i], iLightPosition[i], iLightDirection[i], iLightRange[i], iLightCone[i], position);
        float strength = l.w * dot(iLightColor[i], float3(0.2126, 0.7152, 0.0722));
        if (strength > best) {
            best = strength;
            color = iLightColor[i] * l.w;
            // A shadowed surface takes the shade tone.
            float shade = lightShadow(i, position);
            tone = max(dot(normal, l.xyz), 0.0) * shade > 0.35 ? 1.0 : 0.62;
        }
    }
    return albedo * (0.5 * (iSkyTop + iSkyBottom) + color) * tone;
}
";

/// The shadow hook's definition in `LIGHTS_SKSL`, exactly: a 3D program with shadow maps replaces
/// this line with its own `lightShadow`; everywhere else every light reaches every surface.
pub const LIGHT_SHADOW_SKSL: &str = "float lightShadow(int i, float3 position) { return 1.0; }";

fn srgb_linear(c: Color, intensity: f32) -> [f32; 3] {
    let f = |v: u8| (v as f32 / 255.0).powf(2.2) * intensity;
    [f(c.r()), f(c.g()), f(c.b())]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// The library's light uniforms for `lights` (the first `MAX_LIGHTS` that are not `Sky`; the last
/// `Sky` gives the sky, none = no sky light).
pub fn light_uniforms(lights: &[Light]) -> [(&'static str, Vec<f32>); 9] {
    let mut kind = vec![0.0; MAX_LIGHTS];
    let mut position = vec![0.0; MAX_LIGHTS * 3];
    let mut direction = vec![0.0; MAX_LIGHTS * 3];
    let mut color = vec![0.0; MAX_LIGHTS * 3];
    let mut range = vec![0.0; MAX_LIGHTS];
    let mut cone = vec![0.0; MAX_LIGHTS * 2];
    let (mut top, mut bottom) = (vec![0.0; 3], vec![0.0; 3]);
    let mut n = 0;
    for light in lights {
        let (k, pos, dir, col, rng, cone_deg) = match *light {
            Light::Sky { top: t, bottom: b } => {
                top = srgb_linear(t, 1.0).to_vec();
                bottom = srgb_linear(b, 1.0).to_vec();
                continue;
            }
            Light::Directional { direction, color, intensity } => (0.0, [0.0; 3], unit(direction), srgb_linear(color, intensity), 0.0, (0.0, 0.0)),
            Light::Point { position, color, intensity, range } => (1.0, position, [0.0, 0.0, -1.0], srgb_linear(color, intensity), range, (0.0, 0.0)),
            Light::Spot { position, direction, color, intensity, range, inner, outer } => (2.0, position, unit(direction), srgb_linear(color, intensity), range, (inner, outer)),
        };
        if n == MAX_LIGHTS {
            continue;
        }
        kind[n] = k;
        position[n * 3..n * 3 + 3].copy_from_slice(&pos);
        direction[n * 3..n * 3 + 3].copy_from_slice(&dir);
        color[n * 3..n * 3 + 3].copy_from_slice(&col);
        range[n] = rng;
        cone[n * 2] = cone_deg.0.to_radians().cos();
        cone[n * 2 + 1] = cone_deg.1.max(cone_deg.0 + 0.01).to_radians().cos();
        n += 1;
    }
    [
        ("iLightCount", vec![n as f32]),
        ("iLightKind", kind),
        ("iLightPosition", position),
        ("iLightDirection", direction),
        ("iLightColor", color),
        ("iLightRange", range),
        ("iLightCone", cone),
        ("iSkyTop", top),
        ("iSkyBottom", bottom),
    ]
}

/// Lights on a 2D effect whose text starts with `LIGHTS_SKSL`.
pub trait ShaderLights {
    /// Writes the lights and the field: `origin` = where field (0, 0) is, in the pixels the effect
    /// passes to `fieldFromScreen`; `scale` = those pixels per point; `tilt` = the field's tilt in
    /// degrees (as `SkiaScene3D::tilt`).
    fn set_lights(&mut self, lights: &[Light], origin: (f32, f32), scale: f32, tilt: f32);
}

impl ShaderLights for SkiaShaderEffect {
    fn set_lights(&mut self, lights: &[Light], origin: (f32, f32), scale: f32, tilt: f32) {
        for (name, values) in light_uniforms(lights) {
            self.set_uniform(name, &values);
        }
        self.set_uniform("iFieldOrigin", &[origin.0, origin.1]);
        self.set_uniform("iFieldScale", &[scale]);
        self.set_uniform("iFieldTilt", &[tilt]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shadow_hook_is_in_the_library_once() {
        assert_eq!(LIGHTS_SKSL.matches(LIGHT_SHADOW_SKSL).count(), 1);
    }

    #[test]
    fn packs_lights_and_sky() {
        let u = light_uniforms(&[
            Light::Sky { top: Color::WHITE, bottom: Color::BLACK },
            Light::Point { position: [1.0, 2.0, 3.0], color: Color::WHITE, intensity: 2.0, range: 50.0 },
            Light::Directional { direction: [0.0, 0.0, -2.0], color: Color::WHITE, intensity: 1.0 },
        ]);
        let get = |name: &str| &u.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(get("iLightCount"), &vec![2.0]);
        assert_eq!(&get("iLightKind")[..2], &[1.0, 0.0]);
        assert_eq!(&get("iLightPosition")[..3], &[1.0, 2.0, 3.0]);
        assert_eq!(&get("iLightDirection")[3..6], &[0.0, 0.0, -1.0]);
        assert_eq!(&get("iLightColor")[..3], &[2.0, 2.0, 2.0]);
        assert_eq!(get("iSkyTop"), &vec![1.0, 1.0, 1.0]);
        assert_eq!(get("iLightPosition").len(), MAX_LIGHTS * 3);
    }
}
