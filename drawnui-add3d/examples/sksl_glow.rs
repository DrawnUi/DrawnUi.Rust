//! SkSL slots on 3D surfaces: the same DrawnUI shader text drawn as a 2D effect on a control and
//! as a slot of a 3D model, one demo per slot. Run from the repository root:
//! `cargo run -p drawnui-add3d --example sksl_glow`.

use drawnui::prelude::*;
use drawnui::skia;
use drawnui_add3d::prelude::*;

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

const DARK: Color = Color::from_rgb(28, 26, 34);
const WHITE3D: Color = Color::from_rgb(220, 220, 225);
const MUTED: Color = Color::from_rgb(190, 180, 200);
const TILE: f32 = 180.0;
const LEVELS: [(f32, [f32; 3]); 3] = [(0.3, [0.2, 1.0, 0.5]), (0.6, [1.0, 0.8, 0.2]), (0.9, [1.0, 0.3, 0.6])];

#[derive(Default)]
struct App {
    effects: Vec<Handle<SkiaLayout>>,
    glow_cube: Handle<SkiaModel3D>,
    level_2d: Handle<SkiaLayout>,
    level_3d: Handle<SkiaModel3D>,
    parts: Handle<SkiaModel3D>,
    field: Handle<SkiaScene3D>,
    glow: bool,
    level: usize,
}

fn caption(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(12).text_color(MUTED).horizontal_options(LayoutOptions::Center)
}

fn tile<C: Control>(control: Build<C>, text: &str) -> Build<SkiaLayout> {
    SkiaLayout::column().spacing(6).children((control.width_request(TILE).height_request(TILE), caption(text)))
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

fn build(app: &mut App) -> Build<SkiaLayout> {
    app.glow = true;
    let cube = Model3D::new().part("box", Mesh3D::cuboid(1.0, 1.0, 1.0), DARK);
    let ball = Model3D::new().part("ball", Mesh3D::sphere(0.6), WHITE3D);
    let ring = Model3D::new().part("ring", Mesh3D::torus(0.55, 0.25), WHITE3D);
    let two = Model3D::new().part("left", Mesh3D::sphere(0.4), WHITE3D).at(-0.5, 0.0, 0.0).part("right", Mesh3D::sphere(0.4), WHITE3D).at(0.5, 0.0, 0.0);
    let (level, tint) = LEVELS[0];
    SkiaLayout::column().fill().spacing(14).padding(20).children((
        SkiaLabel::new("One SkSL text: 2D effects and 3D slots").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        SkiaLayout::row().spacing(18).horizontal_options(LayoutOptions::Center).children((
            tile(effect(app, SkiaShaderEffect::new().shader_code(GLOW)), "glow: 2D effect"),
            tile(turning(&cube).glow_shader(GLOW).assign(&mut app.glow_cube), "glow_shader (3D)"),
            tile(effect(app, SkiaShaderEffect::new().shader_code(LEVEL).uniform("uLevel", &[level]).uniform("uTint", &tint)).assign(&mut app.level_2d), "uniforms: 2D"),
            tile(turning(&cube).glow_shader(LEVEL).shader_uniform("uLevel", &[level]).shader_uniform("uTint", &tint).assign(&mut app.level_3d), "shader_uniform (3D)"),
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
        SkiaLayout::row().spacing(18).horizontal_options(LayoutOptions::Center).children((
            tile(image_2d(app), "uniform shader iImage1: 2D"),
            tile(turning(&cube).color_shader(IMAGE).shader_image("iImage1", picture_texture()).view_angles(15.0, 10.0), "shader_image (3D)"),
            tile(turning(&ball).color_shader(CHECKER), "color_shader"),
            tile(turning(&ring).normal_shader(BUMPS), "normal_shader"),
            tile(turning(&ball).movement_shader(WAVE), "movement_shader"),
        )),
        SkiaLayout::row().spacing(18).horizontal_options(LayoutOptions::Center).children((
            tile(turning(&ball).color_shader(CHECKER).alpha_shader(STRIPES), "alpha_shader"),
            tile(turning(&two).color_shader(CHECKER).assign(&mut app.parts), "set_material_glow_shader"),
            SkiaLayout::column().spacing(6).children((
                SkiaScene3D::new().model_from("orb", &ball).tilt(25.0).normal_shader(BUMPS).width_request(TILE * 2.0 + 18.0).height_request(TILE).assign(&mut app.field),
                caption("SkiaScene3D: layer normal_shader, one object's glow"),
            )),
        )),
    ))
}

fn main() {
    drawnui::run("SkSL slots", || {
        let mut handles = None;
        let mut ui = Ui::new(App::default(), |app| {
            let root = build(app);
            handles = Some((app.effects.clone(), app.parts, app.field));
            root
        });
        let (effects, parts, field) = handles.expect("built");
        let cx = &mut ui.tree.cx();
        for effect in effects {
            let _ = cx.animate_shaders(effect);
        }
        if let Some(mut model) = cx.get_mut(parts) {
            model.set_material_glow_shader("right", Some(GLOW));
        }
        if let Some(mut layer) = cx.get_mut(field) {
            for (i, name) in ["a", "b", "c"].into_iter().enumerate() {
                layer.add(name, "orb", 70.0 + i as f32 * 120.0, 130.0, 90.0);
            }
            layer.set_material_glow_shader("b", "ball", Some(GLOW));
        }
        let font = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/model3d/assets/OpenSans-Regular.ttf");
        Box::new(ui.font("Default", font).background(Color::from_rgb(18, 14, 22)).show_fps(true))
    });
}
