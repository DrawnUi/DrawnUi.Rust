//! The Lights screen: one set of lights on 3D models and 2D sprites. The same light math
//! (`LIGHTS_SKSL`) shades a 3D orb and a 2D effect, and a point light moving over a field lights 3D
//! orbs and normal-mapped 2D stones alike.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{App, caption, fitted, tiles};

/// A ball drawn in 2D: its normal worked out per pixel, shaded by the light library. The 3D orb
/// next to it is the same ball in the same light.
const BALL: &str = "
uniform float2 iResolution;
uniform float2 iOffset;
uniform float3 uAlbedo;

half4 main(float2 fragCoord) {
    float2 q = ((fragCoord - iOffset) / iResolution * 2.0 - 1.0) / 0.8;
    float rr = dot(q, q);
    if (rr >= 1.0) { return half4(0.0); }
    float3 n = normalFromMap(half4(half3(float3(q.x, -q.y, sqrt(1.0 - rr)) * 0.5 + 0.5), 1.0));
    float3 lit = lightSurface(float3(0.0), n, fieldToEye(), toLinear(uAlbedo), 1.0);
    return half4(half3(fromLinear(lit)), 1.0);
}";

/// A sprite and its normal map (`iImage1`, `iImage2`), lying on the field at its place.
const STONE: &str = "
uniform shader iImage1;
uniform shader iImage2;
uniform float2 iResolution;
uniform float2 iImageResolution;
uniform float2 iOffset;
uniform float2 uSize;
uniform float uHeight;

half4 main(float2 fragCoord) {
    float2 uv = (fragCoord - iOffset) / iResolution;
    half4 albedo = iImage1.eval(uv * iImageResolution);
    if (albedo.a <= 0.0) { return half4(0.0); }
    float3 n = normalFromMap(iImage2.eval(uv * iImageResolution));
    float3 at = fieldFromScreen(uv * uSize, uHeight);
    float3 lit = lightSurface(at, n, fieldToEye(), toLinear(float3(albedo.rgb) / albedo.a), 0.55);
    return half4(half3(fromLinear(lit)) * albedo.a, albedo.a);
}";

/// What the Lights screen draws with, for `prepare_shaders`: no slots, the app's lights on, which
/// is a program of its own.
pub(crate) fn warmup_sets() -> Vec<ShaderSet> {
    vec![ShaderSet::new().lit(true)]
}

const TILE: f32 = 220.0;
const ALBEDO: Color = Color::from_rgb(200, 120, 80);
const PROOF_TILT: f32 = 45.0;
const FIELD: (f32, f32) = (780.0, 320.0);
const FIELD_TILT: f32 = 60.0;
const STONE_SIZE: f32 = 120.0;
const STONES: [(f32, f32); 3] = [(70.0, 40.0), (330.0, 170.0), (590.0, 40.0)];
const ORBS: [(f32, f32); 3] = [(110.0, 250.0), (390.0, 95.0), (670.0, 250.0)];
use crate::MUTED;

fn proof_lights() -> [Light; 2] {
    [
        Light::Sky { top: Color::from_rgb(70, 80, 110), bottom: Color::from_rgb(25, 20, 30) },
        Light::Directional { direction: [0.6, 0.5, -0.7], color: Color::WHITE, intensity: 1.0 },
    ]
}

/// The moving light at `time_ms`: a warm bulb circling the field above the orbs (their tops stand
/// 90 points high), reaching across the whole field, plus a dim sky.
fn field_lights(time_ms: f64) -> [Light; 2] {
    let a = (time_ms / 1000.0 * 0.8) as f32;
    let position = [FIELD.0 * (0.5 + 0.42 * a.cos()), FIELD.1 * (0.55 + 0.33 * a.sin()), 120.0];
    [
        Light::Sky { top: Color::from_rgb(30, 34, 52), bottom: Color::from_rgb(10, 8, 14) },
        Light::Point { position, color: Color::from_rgb(255, 210, 150), intensity: 2.4, range: 800.0 },
    ]
}


/// A caption placed on the field, centered under the point (x, y).
fn field_caption(text: &str, x: f32, y: f32) -> Build<SkiaLabel> {
    const W: f32 = 140.0;
    SkiaLabel::new(text).font_size(11).text_color(MUTED).width_request(W).horizontal_text_alignment(TextAlignment::Center).margin((x - W / 2.0, y, 0.0, 0.0))
}

/// Width of the moving light's marker with its caption.
const BULB_W: f32 = 60.0;

fn lit_effect(code: &str, lights: &[Light], origin: (f32, f32), tilt: f32) -> SkiaShaderEffect {
    let mut effect = SkiaShaderEffect::new().shader_code(format!("{LIGHTS_SKSL}{code}")).use_background(UseBackground::Never).auto_create_input_texture(false);
    effect.set_lights(lights, origin, 1.0, tilt);
    effect
}

/// The screen's content; `start` sets up what needs the built tree.
pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    let ball = Model3D::new().part("ball", Mesh3D::sphere(0.6), ALBEDO);
    let (r, g, b) = (ALBEDO.r() as f32 / 255.0, ALBEDO.g() as f32 / 255.0, ALBEDO.b() as f32 / 255.0);
    let assets = "assets/";
    let stones: Vec<_> = STONES
        .iter()
        .map(|&(x, y)| {
            let mut handle = Handle::default();
            let mut effect = lit_effect(STONE, &field_lights(0.0), (-x, -y), FIELD_TILT)
                .primary_source(format!("{assets}stone.png"))
                .secondary_source(format!("{assets}stone_normal.png"));
            effect.set_uniform("uSize", &[STONE_SIZE, STONE_SIZE]);
            effect.set_uniform("uHeight", &[6.0]);
            let built = SkiaLayout::new().width_request(STONE_SIZE).height_request(STONE_SIZE).margin((x, y, 0.0, 0.0)).visual_effect(effect).assign(&mut handle);
            app.lights_stones.push(handle);
            built
        })
        .collect();
    SkiaLayout::column().fill_x().spacing(14).padding(20).children((
        SkiaLabel::new("One light for 3D and 2D").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        tiles(TILE * 2.0 + 18.0).children((
            SkiaLayout::column().width_request(TILE).spacing(6).children((
                SkiaScene3D::new().model_from("ball", &ball).tilt(PROOF_TILT).lights(&proof_lights()).width_request(TILE).height_request(TILE).assign(&mut app.lights_proof),
                caption("3D orb: sky + sun"))),
            SkiaLayout::column().width_request(TILE).spacing(6).children((
                SkiaLayout::new()
                    .width_request(TILE)
                    .height_request(TILE)
                    .visual_effect(lit_effect(BALL, &proof_lights(), (0.0, 0.0), PROOF_TILT).uniform("uAlbedo", &[r, g, b])),
                caption("2D effect, same lights: same pixels"),
            )),
        )),
        fitted(FIELD.0, FIELD.1, (SkiaLayout::new()
            .fill()
            .background_color(Color::from_rgb(14, 12, 18))
            .children((
                SkiaLayout::new().fill().children(stones),
                SkiaScene3D::new().model_from("orb", &ball).tilt(FIELD_TILT).lights(&field_lights(0.0)).fill().assign(&mut app.lights_field),
                SkiaLayout::new().fill().children(
                    STONES.iter().map(|&(x, y)| field_caption("2D stone (normal map)", x + STONE_SIZE / 2.0, y + STONE_SIZE + 2.0)).chain(ORBS.iter().map(|&(x, y)| field_caption("3D orb", x, y + 48.0))).collect::<Vec<_>>(),
                ),
                SkiaLayout::column().width_request(BULB_W).spacing(2).assign(&mut app.lights_bulb).children((
                    SkiaShape::new().shape_type(ShapeType::Circle).width_request(14).height_request(14).horizontal_options(LayoutOptions::Center).background_color(Color::from_rgb(255, 230, 170)),
                    SkiaLabel::new("light").font_size(11).text_color(MUTED).horizontal_options(LayoutOptions::Center),
                )),
            )),)),
        tiles(600.0).children((
            caption("A point light over 3D orbs (SkiaScene3D) and 2D stones (sprite + normal map)"),
            SkiaButton::new("Look: Lit")
                .width_request(130)
                .observe(|me, app: &App| me.set_text(if app.lights_toon { "Look: Toon" } else { "Look: Lit" }))
                .on_tapped(|_me, app: &mut App, cx| {
                    app.lights_toon = !app.lights_toon;
                    if let Some(mut field) = cx.get_mut(app.lights_field) {
                        field.set_look(if app.lights_toon { Look::Toon } else { Look::Lit });
                    }
                }),
        )),
    ))
}

/// Places the balls and orbs and moves the light every frame.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    let (proof, field, stones, bulb) = (app.lights_proof, app.lights_field, app.lights_stones.clone(), app.lights_bulb);
    if let Some(mut layer) = cx.get_mut(proof) {
        let radius = TILE * 0.4;
        layer.add("ball", "ball", TILE / 2.0, TILE / 2.0 + radius * PROOF_TILT.to_radians().cos(), radius * 2.0);
    }
    if let Some(mut layer) = cx.get_mut(field) {
        for (i, &(x, y)) in ORBS.iter().enumerate() {
            layer.add(&format!("orb{i}"), "orb", x, y, 90.0);
        }
    }
    let _ = cx.action_on_tick(field, move |time_ms, cx| {
        let lights = field_lights(time_ms);
        if let Some(mut layer) = cx.get_mut(field) {
            layer.set_lights(&lights);
        }
        for (&stone, &(x, y)) in stones.iter().zip(&STONES) {
            if let Some(mut layout) = cx.get_mut(stone)
                && let Some(effect) = layout.effect_mut::<SkiaShaderEffect>()
            {
                effect.set_lights(&lights, (-x, -y), 1.0, FIELD_TILT);
            }
        }
        if let (Some(mut marker), Light::Point { position: [x, y, z], .. }) = (cx.get_mut(bulb), lights[1]) {
            marker.set_translation_x(x - BULB_W / 2.0);
            marker.set_translation_y(y - z * FIELD_TILT.to_radians().cos() - 7.0);
        }
    });
}
