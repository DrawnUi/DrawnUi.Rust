//! The Slots screen: the same DrawnUI shader text drawn as a 2D effect on a control and as a slot
//! of a 3D model, one demo per slot.

use drawnui::prelude::*;
use drawnui::skia;
use drawnui_add3d::prelude::*;

use crate::{App, caption, fitted, tiles};

/// Rings running out from the middle and a frame at the edge, in the control's own terms
/// ((fragCoord - iOffset) / iResolution), so any size and place shows the same picture.
const GLOW: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float2 iOffset;

half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution - 0.5;
    float r = length(p);
    float wave = 0.5 + 0.5 * sin(r * 40.0 - iTime * 4.0);
    float rings = pow(wave, 8.0) * smoothstep(0.5, 0.1, r);
    float edge = smoothstep(0.42, 0.5, max(abs(p.x), abs(p.y)));
    half3 c = half3(0.1, 0.9, 1.0) * rings + half3(1.0, 0.35, 0.8) * edge;
    return half4(c, max(max(c.r, c.g), c.b));
}";

/// A glow the app drives: its level and tint are custom uniforms.
const LEVEL: &str = "
uniform float2 iResolution;
uniform float2 iOffset;
uniform float uLevel;
uniform float3 uTint;

half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution;
    float bars = step(0.5, fract(p.x * 6.0)) * step(1.0 - uLevel, p.y);
    half3 c = half3(uTint) * bars;
    return half4(c, bars);
}";

/// An image child, waved sideways: `iImage1` is the control's own output in 2D and the given image
/// on the 3D surface (as its color, lit).
const IMAGE: &str = "
uniform shader iImage1;
uniform float iTime;
uniform float2 iResolution;
uniform float2 iImageResolution;
uniform float2 iOffset;

half4 main(float2 fragCoord) {
    float2 uv = (fragCoord - iOffset) / iResolution;
    uv.x += 0.03 * sin(uv.y * 18.0 + iTime * 3.0);
    return iImage1.eval(uv * iImageResolution);
}";

/// A checker for the color slot, lit by the model's light.
const CHECKER: &str = "
uniform float2 iResolution;
uniform float2 iOffset;

half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution;
    float c = mod(floor(p.x * 8.0) + floor(p.y * 4.0), 2.0);
    return half4(mix(half3(0.95, 0.72, 0.2), half3(0.18, 0.36, 0.9), c), 1.0);
}";

/// Round bumps as a normal map (rgb = n * 0.5 + 0.5, green up).
const BUMPS: &str = "
uniform float2 iResolution;
uniform float2 iOffset;

half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution * 6.2831853 * float2(8.0, 3.0);
    float2 slope = float2(cos(p.x) * sin(p.y), sin(p.x) * cos(p.y)) * 0.8;
    float3 n = normalize(float3(-slope.x, slope.y, 1.0));
    return half4(n * 0.5 + 0.5, 1.0);
}";

/// Bands running around the ball, moving the vertices up and down.
const WAVE: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float2 iOffset;

half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution;
    return half4(0.0, 0.07 * sin(p.x * 6.2831853 * 4.0 + iTime * 3.0), 0.0, 1.0);
}";

/// Stripes cut out, and half see-through between them.
const STRIPES: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float2 iOffset;

half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution;
    float s = fract(p.y * 8.0 + iTime * 0.3);
    return half4(s < 0.35 ? 0.0 : (s < 0.6 ? 0.45 : 1.0));
}";

/// A rim of light where the surface turns away from the viewer (3D inputs: iNormal, iViewDirection).
const RIM: &str = "
uniform float3 iNormal;
uniform float3 iViewDirection;

half4 main(float2 fragCoord) {
    float rim = pow(1.0 - saturate(dot(iNormal, iViewDirection)), 3.0);
    return half4(half3(0.3, 0.8, 1.0) * rim, 1.0);
}";

/// Colors by height (3D input iPosition: z up, the model framed in radius 1): bands stay level
/// while the ball turns.
const HEIGHT: &str = "
uniform float3 iPosition;

half4 main(float2 fragCoord) {
    float h = saturate(iPosition.z + 0.5);
    float3 c = mix(float3(0.15, 0.3, 0.9), float3(0.95, 0.75, 0.2), h);
    return half4(c * (0.8 + 0.2 * step(0.5, fract(h * 6.0))), 1.0);
}";

const DARK: Color = Color::from_rgb(28, 26, 34);
const WHITE3D: Color = Color::from_rgb(220, 220, 225);
/// A smaller ball bouncing inside the big one's place (model units, y up; `iPosition` = the
/// vertex): taps land where it is drawn.
const BOUNCE: &str = "
uniform float iTime;
uniform float3 iPosition;
half4 main(float2 fragCoord) {
    float h = abs(sin(iTime * 2.5));
    return half4(iPosition * -0.42 + float3(0.0, -0.25 + 0.5 * h, 0.0), 0.0);
}";

/// Checker colors with a spot under the pointer (`iMouse.xy`): red while pressed (`iMouse.zw`, the
/// press point, is 0 once released), dark red where it was let go.
const TAP_SPOT: &str = "
uniform float2 iResolution;
uniform float2 iOffset;
uniform float4 iMouse;
half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution;
    float c = mod(floor(p.x * 8.0) + floor(p.y * 4.0), 2.0);
    half3 color = mix(half3(0.95, 0.72, 0.2), half3(0.18, 0.36, 0.9), c);
    if (iMouse.x + iMouse.y > 0.0) {
        float2 d = p - iMouse.xy / iResolution;
        d.x = (fract(d.x + 0.5) - 0.5) * 2.0;
        half3 spot = iMouse.z + iMouse.w > 0.0 ? half3(0.9, 0.1, 0.2) : half3(0.45, 0.05, 0.1);
        color = mix(color, spot, 1.0 - smoothstep(0.05, 0.06, length(d)));
    }
    return half4(color, 1.0);
}";

/// One text, a color per part: `iMaterialIndex` is the surface's material index.
const PER_PART: &str = "
uniform int iMaterialIndex;
half4 main(float2 fragCoord) {
    return iMaterialIndex == 0 ? half4(0.95, 0.45, 0.2, 1.0) : half4(0.25, 0.75, 0.55, 1.0);
}";

/// Stripes tinting the material's own image (`iMaterialImage`) instead of replacing it.
const TINT: &str = "
uniform shader iMaterialImage;
uniform float2 iMaterialImageResolution;
uniform float2 iResolution;
uniform float2 iOffset;
half4 main(float2 fragCoord) {
    float2 uv = (fragCoord - iOffset) / iResolution;
    half4 own = iMaterialImage.eval(uv * iMaterialImageResolution);
    half stripe = step(0.5, fract(uv.y * 10.0));
    return half4(own.rgb * mix(half3(1.0), half3(0.3, 0.7, 1.0), stripe), own.a);
}";

const TILE: f32 = 180.0;
const LEVELS: [(f32, [f32; 3]); 3] = [(0.3, [0.2, 1.0, 0.5]), (0.6, [1.0, 0.8, 0.2]), (0.9, [1.0, 0.3, 0.6])];


fn tile<C: Control>(control: Build<C>, text: &str) -> Build<SkiaLayout> {
    SkiaLayout::column().width_request(TILE).spacing(6).horizontal_options(LayoutOptions::Center).children((control.width_request(TILE).height_request(TILE), caption(text)))
}

/// A 2D control drawing `effect`, animated with the app's shader time.
fn effect(app: &mut App, effect: SkiaShaderEffect) -> Build<SkiaLayout> {
    let mut handle = Handle::default();
    let built = SkiaLayout::new().background_color(Color::BLACK).visual_effect(effect.use_background(UseBackground::Never).auto_create_input_texture(false)).assign(&mut handle);
    app.effects.push(handle);
    built
}

fn turning(model: &Model3D) -> Build<SkiaModel3D> {
    SkiaModel3D::from_model(model).view_angles(30.0, 20.0).auto_rotate(20.0)
}

/// The picture of the image demo: an F, a red dot at the top right and a line at the bottom, so a
/// flip shows at once. Points of a tile: 2D draws them as shapes, 3D as `picture_texture`.
const PICTURE: [(f32, f32, f32, f32, Color); 5] = [
    (40.0, 30.0, 22.0, 120.0, Color::from_rgb(250, 200, 40)),
    (40.0, 30.0, 80.0, 22.0, Color::from_rgb(250, 200, 40)),
    (40.0, 80.0, 60.0, 20.0, Color::from_rgb(250, 200, 40)),
    (135.0, 25.0, 25.0, 25.0, Color::from_rgb(240, 60, 60)),
    (20.0, 160.0, 140.0, 6.0, Color::from_rgb(120, 220, 255)),
];
const PICTURE_BACK: Color = Color::from_rgb(30, 50, 110);

fn picture_texture() -> Texture3D {
    let scale = 2.0;
    let mut surface = skia::surfaces::raster_n32_premul(((TILE * scale) as i32, (TILE * scale) as i32)).expect("a raster surface");
    let canvas = surface.canvas();
    canvas.clear(PICTURE_BACK);
    for (x, y, w, h, color) in PICTURE {
        canvas.draw_rect(skia::Rect::from_xywh(x * scale, y * scale, w * scale, h * scale), &skia::Paint::new(skia::Color4f::from(color), None));
    }
    Texture3D::from_image(&surface.image_snapshot()).expect("pixels")
}

fn image_2d(app: &mut App) -> Build<SkiaLayout> {
    let mut handle = Handle::default();
    let built = SkiaLayout::new()
        .background_color(PICTURE_BACK)
        .children(PICTURE.iter().map(|&(x, y, w, h, color)| SkiaShape::new().width_request(w).height_request(h).margin((x, y, 0.0, 0.0)).background_color(color)).collect::<Vec<_>>())
        .visual_effect(SkiaShaderEffect::new().shader_code(IMAGE))
        .assign(&mut handle);
    app.effects.push(handle);
    built
}

/// The screen's content; `start` sets up what needs the built tree.
pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    app.glow = true;
    let cube = Model3D::new().part("box", Mesh3D::cuboid(1.0, 1.0, 1.0), DARK);
    let ball = Model3D::new().part("ball", Mesh3D::sphere(0.6), WHITE3D);
    let ring = Model3D::new().part("ring", Mesh3D::torus(0.55, 0.25), WHITE3D);
    let two = Model3D::new().part("left", Mesh3D::sphere(0.4), WHITE3D).at(-0.5, 0.0, 0.0).part("right", Mesh3D::sphere(0.4), WHITE3D).at(0.5, 0.0, 0.0);
    let (level, tint) = LEVELS[0];
    SkiaLayout::column().fill_x().spacing(14).padding(20).children((
        SkiaLabel::new("One SkSL text: 2D effects and 3D slots").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        tiles(TILE * 4.0 + 130.0 + 18.0 * 4.0).children((
            tile(effect(app, SkiaShaderEffect::new().shader_code(GLOW)), "Glow, 2D effect"),
            tile(turning(&cube).glow_shader(GLOW).assign(&mut app.glow_cube), "Same glow on 3D cube"),
            tile(effect(app, SkiaShaderEffect::new().shader_code(LEVEL).uniform("uLevel", &[level]).uniform("uTint", &tint)).assign(&mut app.level_2d), "Bars set by the app, 2D"),
            tile(turning(&cube).glow_shader(LEVEL).shader_uniform("uLevel", &[level]).shader_uniform("uTint", &tint).assign(&mut app.level_3d), "Same bars on 3D cube"),
            SkiaLayout::column().spacing(10).vertical_options(LayoutOptions::Center).children((
                SkiaButton::new("Glow: on")
                    .width_request(130)
                    .observe(|me, app: &App| me.set_text(if app.glow { "Glow: on" } else { "Glow: off" }))
                    .on_tapped(|_me, app: &mut App, cx| {
                        app.glow = !app.glow;
                        if let Some(mut cube) = cx.get_mut(app.glow_cube) {
                            cube.set_glow_shader(app.glow.then_some(GLOW));
                        }
                    }),
                SkiaButton::new("Level").width_request(130).on_tapped(|_me, app: &mut App, cx| {
                    app.level = (app.level + 1) % LEVELS.len();
                    let (level, tint) = LEVELS[app.level];
                    if let Some(mut model) = cx.get_mut(app.level_3d) {
                        model.set_shader_uniform("uLevel", &[level]);
                        model.set_shader_uniform("uTint", &tint);
                    }
                    if let Some(mut layout) = cx.get_mut(app.level_2d)
                        && let Some(effect) = layout.effect_mut::<SkiaShaderEffect>()
                    {
                        effect.set_uniform("uLevel", &[level]);
                        effect.set_uniform("uTint", &tint);
                    }
                }),
            )),
        )),
        tiles(TILE * 5.0 + 18.0 * 4.0).children((
            tile(image_2d(app), "Waving image, 2D"),
            tile(turning(&cube).color_shader(IMAGE).shader_image("iImage1", picture_texture()).view_angles(15.0, 10.0), "Same image on 3D cube"),
            tile(turning(&ball).color_shader(CHECKER), "Checker colors 3D ball"),
            tile(turning(&ring).normal_shader(BUMPS), "Bumps on 3D ring"),
            tile(turning(&ball).movement_shader(WAVE), "Waves move 3D ball"),
        )),
        tiles(TILE * 4.0 + 18.0 * 3.0).children((
            tile(turning(&ball).color_shader(CHECKER).alpha_shader(STRIPES), "See-through stripes"),
            tile(turning(&two).color_shader(CHECKER).assign(&mut app.parts), "Glow on one part (right ball)"),
            SkiaLayout::column().spacing(6).horizontal_options(LayoutOptions::Center).children((
                fitted(TILE * 2.0 + 18.0, TILE, (SkiaScene3D::new().model_from("orb", &ball).tilt(25.0).normal_shader(BUMPS).fill().assign(&mut app.slots_field),)),
                caption("3D field: bumps on all, glow on one"),
            )),
        )),
        tiles(TILE * 4.0 + 18.0 * 3.0).children((
            tile(turning(&ball).color_shader(CHECKER).glow_shader(RIM), "Rim light, 3D ball"),
            tile(turning(&ball).color_shader(HEIGHT), "Colors by height, 3D ball"),
            tile(turning(&ball).movement_shader(BOUNCE).color_shader(TAP_SPOT), "Press and drag on the bouncing ball"),
            tile(turning(&two).color_shader(PER_PART), "One shader, a color per part"),
        )),
        SkiaLayout::row().spacing(18).horizontal_options(LayoutOptions::Center).children((
            tile(turning(&cube).material_image("box", picture_texture()).color_shader(TINT).view_angles(15.0, 10.0), "Stripes tint the cube's own image"),
        )),
    ))
}

/// Every combination of slots the Slots screen draws with, for `prepare_shaders`: each one is a
/// program of its own, and building them while the first screen lays out keeps the compile off the
/// first frames. Kept beside the page above: a tile with a new combination belongs here too.
pub(crate) fn warmup_sets() -> Vec<ShaderSet> {
    let set = ShaderSet::new;
    vec![
        set().glow(GLOW),
        set().glow(LEVEL),
        set().color(IMAGE),
        set().color(CHECKER),
        set().normal(BUMPS),
        set().movement(WAVE),
        set().color(CHECKER).alpha(STRIPES),
        set().color(CHECKER).glow(RIM),
        set().color(HEIGHT),
        set().movement(BOUNCE).color(TAP_SPOT),
        set().color(PER_PART),
        set().color(TINT),
        // The per-material glows of `start`, over the control's own slots.
        set().color(CHECKER).glow(GLOW),
        set().normal(BUMPS).glow(GLOW),
    ]
}

/// Starts the 2D effects' time and puts the per-material glow and the field's objects in place.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    for &effect in &app.effects {
        let _ = cx.animate_shaders(effect);
    }
    if let Some(mut model) = cx.get_mut(app.parts) {
        model.set_material_glow_shader("right", Some(GLOW));
    }
    if let Some(mut layer) = cx.get_mut(app.slots_field) {
        for (i, name) in ["a", "b", "c"].into_iter().enumerate() {
            layer.add(name, "orb", 70.0 + i as f32 * 120.0, 130.0, 90.0);
        }
        layer.set_material_glow_shader("b", "ball", Some(GLOW));
    }
}
