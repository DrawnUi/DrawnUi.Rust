//! Many lights: a night street with 24 colored lanterns, each with its own point light. A surface
//! reads at most 8 lights; with more, each surface takes the ones that light it most, so every
//! lantern lights the paving under it. The switch gives the street only its first 8 lights, as a
//! surface would see them without that choice.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption};

const ASPHALT: Color = Color::from_rgb(52, 52, 58);
const PAVING: Color = Color::from_rgb(98, 94, 100);
const IRON: Color = Color::from_rgb(36, 34, 40);
/// The lanterns' colors, in turn along each side.
const COLORS: [Color; 4] = [Color::from_rgb(255, 176, 92), Color::from_rgb(90, 200, 255), Color::from_rgb(255, 96, 200), Color::from_rgb(150, 255, 120)];

/// The street: tiles of 2 m, 14 along it, 4 across (two of paving each side of the road).
const TILE: f32 = 2.0;
const ALONG: usize = 14;
const ACROSS: usize = 4;
/// Lanterns per side, their distance from the middle, the height of their glass balls.
const PER_SIDE: usize = 12;
const SIDE_Z: f32 = 3.3;
const BULB_Y: f32 = 2.8;
const BULB_R: f32 = 0.22;

/// The street's box: x and z from the tiles, y from under the tiles to the top of the balls.
fn bounds() -> ([f32; 3], [f32; 3]) {
    let (x, z) = (ALONG as f32 * TILE / 2.0, ACROSS as f32 * TILE / 2.0);
    ([-x, -0.2, -z], [x, BULB_Y + BULB_R, z])
}

/// A point of the street in the lights' space: the model framed in a sphere of radius 1 around
/// its middle, x right, y toward its front, z up.
fn light_at(x: f32, y: f32, z: f32) -> [f32; 3] {
    let (lo, hi) = bounds();
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let radius = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt() / 2.0;
    [(x - mid[0]) / radius, (z - mid[2]) / radius, (y - mid[1]) / radius]
}

/// Where lantern `i` stands (x, z) and its color.
fn lantern(i: usize) -> (f32, f32, Color) {
    let side = i / PER_SIDE;
    let k = i % PER_SIDE;
    let x = -12.1 + k as f32 * 2.2 + side as f32 * 1.1;
    (x, if side == 0 { -SIDE_Z } else { SIDE_Z }, COLORS[(k + side) % COLORS.len()])
}

/// The night: sky, a dim moon and every lantern's light (`all`), or only the first 8 lights.
fn lights(all: bool) -> Vec<Light> {
    let (lo, hi) = bounds();
    let radius = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt() / 2.0;
    let mut l = vec![
        Light::Sky { top: Color::from_rgb(26, 30, 56), bottom: Color::from_rgb(16, 14, 20) },
        Light::Directional { direction: [-0.3, -0.4, -0.8], color: Color::from_rgb(140, 160, 220), intensity: 0.25 },
    ];
    l.extend((0..PER_SIDE * 2).map(|i| {
        let (x, z, color) = lantern(i);
        Light::Point { position: light_at(x, BULB_Y, z), color, intensity: 6.0, range: 5.0 / radius }
    }));
    if !all {
        l.truncate(1 + 8);
    }
    l
}

fn street() -> Model3D {
    let mut m = Model3D::new();
    // Many small tiles: each takes the lanterns nearest to it.
    for a in 0..ALONG {
        for c in 0..ACROSS {
            let x = (a as f32 + 0.5) * TILE - ALONG as f32 * TILE / 2.0;
            let z = (c as f32 + 0.5) * TILE - ACROSS as f32 * TILE / 2.0;
            let road = c == 1 || c == 2;
            m = m.part(format!("tile{a}_{c}"), Mesh3D::rounded_cuboid(TILE - 0.04, 0.2, TILE - 0.04, 0.03, false), if road { ASPHALT } else { PAVING }).at(x, -0.1, z);
        }
    }
    for i in 0..PER_SIDE * 2 {
        let (x, z, color) = lantern(i);
        m = m
            .part(format!("post{i}"), Mesh3D::cylinder(0.07, BULB_Y - 0.15), IRON)
            .at(x, (BULB_Y - 0.15) / 2.0, z)
            .part(format!("bulb{i}"), Mesh3D::sphere(BULB_R), color)
            .emissive(color, 5.0)
            .at(x, BULB_Y, z);
    }
    m
}

/// A slow drive along the street, a little above it.
fn camera(time_ms: f64) -> Camera3D {
    let x = (time_ms / 1000.0 * 0.12).sin() as f32 * 7.0;
    Camera3D::new([x - 6.0, 4.2, 9.5], [x + 2.0, 0.8, 0.0], 50.0, 0.1, 100.0)
}

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(14).padding(20).children((
        SkiaLabel::new("Many lights").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        SkiaModel3D::from_model(&street())
            .camera(camera(0.0))
            .lights(&lights(true))
            .tone_mapping(ToneMapping::AcesFilmic)
            .bloom(Bloom { strength: 0.9, radius: 0.3, threshold: 1.0 })
            .fill_x()
            .height_request(460)
            .observe(|me, app: &App| me.set_height_request(if app.width <= 0.0 { 460.0 } else { ((app.width - 40.0) * 0.5).clamp(320.0, 460.0) }))
            .fill_gradient(SkiaGradient::new(GradientType::Linear, [Color::from_rgb(8, 10, 24), Color::from_rgb(24, 26, 48)]).angle(0.0))
            .accessibility_role(Aria::IMG)
            .accessibility_label("A night street with 24 colored lanterns, each lighting the paving around it")
            .assign(&mut app.street),
        SkiaLayout::row().spacing(8).horizontal_options(LayoutOptions::Center).children((lights_button("All 24 lights", true), lights_button("First 8 only", false))),
        caption("Each surface is lit by the 8 lights nearest to it, out of any number."),
    ))
}

/// One choice of the switch: filled while it is on.
fn lights_button(caption: &str, all: bool) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .width_request(140)
        .accessibility_role(Aria::BUTTON)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.street_all == all { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.street_all == all));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.street_all = all;
            if let Some(mut m) = cx.get_mut(app.street) {
                m.set_lights(&lights(all));
            }
        })
}

/// The lights the example opened with (S3D_LIGHTS 8 = the first 8 only) and the drive.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    let street = app.street;
    if let Some(mut m) = cx.get_mut(street) {
        m.set_lights(&lights(app.street_all));
    }
    let _ = cx.action_on_tick(street, move |time_ms, cx| {
        if let Some(mut m) = cx.get_mut(street) {
            m.set_camera(Some(camera(time_ms)));
        }
    });
}
