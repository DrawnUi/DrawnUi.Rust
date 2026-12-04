//! One SkSL text, two worlds: the same DrawnUI shader drawn as a 2D effect on a control (left) and
//! as the glow slot of a 3D box (right). Run from the repository root:
//! `cargo run -p drawnui-add3d --example sksl_glow`.

use drawnui::prelude::*;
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

const DARK: Color = Color::from_rgb(28, 26, 34);
const MUTED: Color = Color::from_rgb(190, 180, 200);

#[derive(Default)]
struct App {
    effect: Handle<SkiaLayout>,
    cube: Handle<SkiaModel3D>,
    glow: bool,
}

fn caption(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(13).text_color(MUTED).horizontal_options(LayoutOptions::Center)
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    app.glow = true;
    SkiaLayout::column().fill().spacing(16).padding(24).children((
        SkiaLabel::new("One SkSL text: 2D effect and 3D glow").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        SkiaLayout::row().spacing(32).horizontal_options(LayoutOptions::Center).children((
            SkiaLayout::column().spacing(8).children((
                SkiaLayout::new()
                    .width_request(300)
                    .height_request(300)
                    .background_color(Color::BLACK)
                    .visual_effect(SkiaShaderEffect::new().shader_code(GLOW).use_background(UseBackground::Never).auto_create_input_texture(false))
                    .assign(&mut app.effect),
                caption("SkiaShaderEffect (2D)"),
            )),
            SkiaLayout::column().spacing(8).children((
                SkiaModel3D::from_model(&Model3D::new().part("box", Mesh3D::cuboid(1.0, 1.0, 1.0), DARK))
                    .glow_shader(GLOW)
                    .view_angles(30.0, 20.0)
                    .auto_rotate(20.0)
                    .width_request(300)
                    .height_request(300)
                    .assign(&mut app.cube),
                caption("SkiaModel3D glow slot (3D)"),
            )),
        )),
        SkiaButton::new("Glow: on")
            .width_request(140)
            .horizontal_options(LayoutOptions::Center)
            .observe(|me, app: &App| me.set_text(if app.glow { "Glow: on" } else { "Glow: off" }))
            .on_tapped(|_me, app: &mut App, cx| {
                app.glow = !app.glow;
                if let Some(mut cube) = cx.get_mut(app.cube) {
                    cube.set_glow_shader(app.glow.then_some(GLOW));
                }
            }),
    ))
}

fn main() {
    drawnui::run("SkSL glow", || {
        let mut effect = Handle::default();
        let mut ui = Ui::new(App::default(), |app| {
            let root = build(app);
            effect = app.effect;
            root
        });
        let _ = ui.tree.cx().animate_shaders(effect);
        let font = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/model3d/assets/OpenSans-Regular.ttf");
        Box::new(ui.font("Default", font).background(Color::from_rgb(18, 14, 22)).show_fps(true))
    });
}
