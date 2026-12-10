//! `lightSurface` with a `metal` argument: metal 0 draws the same pixels as the 5-argument call and
//! as the library before it had one; metal 1 has no diffuse light and a highlight in its own color.

use drawnui::lights::{LIGHTS_SKSL, Light, light_uniforms};
use drawnui::skia::{Color, Data, Paint, RuntimeEffect, surfaces};

/// The Lit look before `metal` (drawnui 1.7.1), for comparison.
const BEFORE: &str = "
float3 lightSurfaceBefore(float3 position, float3 normal, float3 toEye, float3 albedo, float roughness) {
    float3 lit = albedo * mix(iSkyBottom, iSkyTop, 0.5 + 0.5 * normal.z);
    float gloss = 1.0 - saturate(roughness);
    for (int i = 0; i < 8; i++) {
        if (float(i) >= iLightCount) { break; }
        float4 l = lightAt(iLightKind[i], iLightPosition[i], iLightDirection[i], iLightRange[i], iLightCone[i], position);
        float diffuse = max(dot(normal, l.xyz), 0.0);
        if (diffuse <= 0.0 || l.w <= 0.0) { continue; }
        float3 light = iLightColor[i] * l.w * lightShadow(i, position);
        lit += albedo * light * diffuse;
        if (gloss > 0.01) {
            float s = pow(max(dot(normal, normalize(l.xyz + toEye)), 0.0), mix(6.0, 90.0, gloss * gloss));
            lit += light * 0.55 * gloss * gloss * s;
        }
    }
    return lit;
}
";

/// A 4 x 64 strip per row: a dome of normals lit by a sun and a sky. Row 0 the old function, 1 the
/// 5-argument call, 2 metal 0, 3 metal 1 with a rough surface.
fn draw() -> Vec<Color> {
    let main = "
half4 main(float2 p) {
    float x = p.x / 64.0 * 2.0 - 1.0;
    float3 normal = normalize(float3(x, 0.3, sqrt(max(1.0 - x * x, 0.05))));
    float3 at = float3(p.x, 10.0, 0.0);
    float3 eye = float3(0.0, 0.0, 1.0);
    float3 albedo = float3(0.8, 0.45, 0.2);
    int row = int(p.y);
    float3 c = row == 0 ? lightSurfaceBefore(at, normal, eye, albedo, 0.3)
        : row == 1 ? lightSurface(at, normal, eye, albedo, 0.3)
        : row == 2 ? lightSurface(at, normal, eye, albedo, 0.3, 0.0)
        : lightSurface(at, normal, eye, albedo, 1.0, 1.0);
    return half4(half3(fromLinear(c)), 1.0);
}";
    let effect = RuntimeEffect::make_for_shader(format!("{LIGHTS_SKSL}{BEFORE}{main}"), None).unwrap_or_else(|e| panic!("{e}"));
    let lights = [
        Light::Directional { direction: [0.3, 0.2, -1.0], color: Color::WHITE, intensity: 1.2 },
        Light::Sky { top: Color::from_rgb(120, 140, 170), bottom: Color::from_rgb(40, 35, 30) },
    ];
    let mut bytes = vec![0u8; effect.uniform_size()];
    let uniforms = light_uniforms(&lights);
    for u in effect.uniforms() {
        if let Some((_, values)) = uniforms.iter().find(|(name, _)| *name == u.name()) {
            let raw: Vec<u8> = values.iter().take(u.size_in_bytes() / 4).flat_map(|v| v.to_le_bytes()).collect();
            bytes[u.offset()..u.offset() + raw.len()].copy_from_slice(&raw);
        }
    }
    let shader = effect.make_shader(Data::new_copy(&bytes), &[], None).expect("shader");
    let mut surface = surfaces::raster_n32_premul((64, 4)).expect("surface");
    surface.canvas().draw_paint(Paint::default().set_shader(shader));
    let pixmap = surface.peek_pixels().expect("pixels");
    (0..4).flat_map(|y| (0..64).map(move |x| (x, y))).map(|(x, y)| pixmap.get_color((x, y))).collect()
}

#[test]
fn metal_0_draws_as_before_and_metal_1_drops_the_diffuse_light() {
    let pixels = draw();
    let row = |r: usize| &pixels[r * 64..(r + 1) * 64];
    let close = |a: &Color, b: &Color| {
        [(a.r(), b.r()), (a.g(), b.g()), (a.b(), b.b())].iter().all(|(x, y)| (*x as i32 - *y as i32).abs() <= 1)
    };
    assert!(row(0).iter().any(|c| c.r() > 60), "the light reaches the dome: {:?}", &row(0)[30..34]);
    for r in [1, 2] {
        for (x, (a, b)) in row(0).iter().zip(row(r)).enumerate() {
            assert!(close(a, b), "row {r} x {x}: {a:?} vs before {b:?}");
        }
    }
    // Rough full metal: no diffuse light and no highlight, so black.
    assert!(row(3).iter().all(|c| c.r() <= 1 && c.g() <= 1 && c.b() <= 1), "rough metal shows only reflections: {:?}", &row(3)[30..34]);
}
