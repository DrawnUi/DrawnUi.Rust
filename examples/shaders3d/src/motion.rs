//! Motion blur: six balls racing around a track and a fan spinning in the middle. With the switch
//! on, what moves fast between two frames is smeared along its path, as a camera with an open
//! shutter sees it; the still floor stays sharp.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption};

const FLOOR: Color = Color::from_rgb(70, 74, 84);
const STEEL: Color = Color::from_rgb(180, 184, 196);
const BALLS: [Color; 6] = [
    Color::from_rgb(240, 90, 80),
    Color::from_rgb(250, 170, 60),
    Color::from_rgb(240, 220, 80),
    Color::from_rgb(90, 200, 120),
    Color::from_rgb(80, 160, 240),
    Color::from_rgb(170, 110, 230),
];
/// The track's radius and the balls' size, meters.
const TRACK: f32 = 3.2;
const BALL: f32 = 0.35;
/// One lap of the balls and one turn of the fan, seconds.
const LAP: f64 = 1.4;
const TURN: f64 = 0.35;

fn scene() -> Model3D {
    let mut m = Model3D::new().part("floor", Mesh3D::rounded_cuboid(9.0, 0.2, 9.0, 0.05, false), FLOOR).at(0.0, -0.1, 0.0);
    m = m.part("post", Mesh3D::cylinder(0.08, 1.4), STEEL).at(0.0, 0.7, 0.0);
    // The fan: two blades crossed on a hub that turns.
    m = m.part("hub", Mesh3D::cylinder(0.16, 0.12), STEEL).at(0.0, 1.45, 0.0);
    for (k, angle) in [0.0f32, 90.0].into_iter().enumerate() {
        m = m.part(format!("blade{k}"), Mesh3D::rounded_cuboid(2.6, 0.06, 0.32, 0.03, false), STEEL).turned(0.0, angle, 0.0).inside("hub");
    }
    for (i, color) in BALLS.iter().enumerate() {
        let (x, z) = at(i, 0.0);
        m = m.part(format!("ball{i}"), Mesh3D::sphere(BALL), *color).at(x, BALL, z);
    }
    m
}

/// Where ball `i` is on the track at `time_ms`.
fn at(i: usize, time_ms: f64) -> (f32, f32) {
    let a = (time_ms / 1000.0 / LAP + i as f64 / BALLS.len() as f64) * std::f64::consts::TAU;
    ((a.cos() as f32) * TRACK, (a.sin() as f32) * TRACK)
}

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(14).padding(20).children((
        SkiaLabel::new("Motion blur").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        SkiaModel3D::from_model(&scene())
            .camera(Camera3D::new([0.0, 6.5, 8.5], [0.0, 0.4, 0.0], 45.0, 0.1, 100.0))
            .tone_mapping(ToneMapping::AcesFilmic)
            .shadows(true)
            .fill_x()
            .height_request(460)
            .observe(|me, app: &App| me.set_height_request(if app.width <= 0.0 { 460.0 } else { ((app.width - 40.0) * 0.5).clamp(320.0, 460.0) }))
            .fill_gradient(SkiaGradient::new(GradientType::Linear, [Color::from_rgb(30, 34, 52), Color::from_rgb(64, 70, 96)]).angle(0.0))
            .accessibility_role(Aria::IMG)
            .accessibility_label("Six colored balls racing around a track and a spinning fan, with motion blur on or off")
            .assign(&mut app.motion),
        SkiaLayout::row().spacing(8).horizontal_options(LayoutOptions::Center).children((blur_button("Blur off", false), blur_button("Blur on", true))),
        caption("Moving parts are smeared along their path between frames; the floor stays sharp."),
    ))
}

/// One choice of the switch: filled while it is on.
fn blur_button(caption: &str, on: bool) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .width_request(140)
        .accessibility_role(Aria::BUTTON)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.motion_blur == on { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.motion_blur == on));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.motion_blur = on;
            if let Some(mut m) = cx.get_mut(app.motion) {
                m.set_motion_blur(on.then(MotionBlur::default));
            }
        })
}

/// The blur the example opened with (S3D_BLUR 0 = off) and the race.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    let motion = app.motion;
    if let Some(mut m) = cx.get_mut(motion) {
        m.set_motion_blur(app.motion_blur.then(MotionBlur::default));
    }
    let _ = cx.action_on_tick(motion, move |time_ms, cx| {
        if let Some(mut m) = cx.get_mut(motion) {
            for i in 0..BALLS.len() {
                let (x, z) = at(i, time_ms);
                m.set_node_translation(&format!("ball{i}"), [x, BALL, z]);
            }
            let turn = (time_ms / 1000.0 / TURN * 360.0 % 360.0) as f32;
            m.set_node_rotation("hub", [0.0, turn, 0.0]);
        }
    });
}
