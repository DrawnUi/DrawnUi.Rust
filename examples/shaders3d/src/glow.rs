//! The Glow screen: bloom on a night square. Lanterns and a ring give off light brighter than white
//! (emissive over 1), a brazier burns; bloom spreads their glow, ACES tone mapping rolls it off. The
//! switch shows the same scene without bloom, with a tight glow and with a wide one.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption};

const STONE: Color = Color::from_rgb(92, 88, 96);
const IRON: Color = Color::from_rgb(40, 38, 44);
const WARM: Color = Color::from_rgb(255, 176, 92);
const COOL: Color = Color::from_rgb(110, 200, 255);

/// The lanterns' places on the square (x, z); their glass balls hang at `LAMP_Y`.
const LAMPS: [(f32, f32); 5] = [(-5.0, -3.5), (5.0, -3.5), (-5.0, 3.5), (5.0, 3.5), (0.0, -4.2)];
const LAMP_Y: f32 = 2.55;
const BRAZIER: (f32, f32) = (2.8, 2.4);

/// A point of the square in the lights' space: the model framed in a sphere of radius 1 around its
/// middle, x right, y toward its front, z up (the square's box: 14 x 3.3 x 10, its middle 1.35 up).
fn light_at(x: f32, y: f32, z: f32) -> [f32; 3] {
    const RADIUS: f32 = 8.76;
    [x / RADIUS, z / RADIUS, (y - 1.35) / RADIUS]
}

/// The night: a dim moon, the sky, a warm light in each lantern and the brazier's fire.
fn lights() -> Vec<Light> {
    let mut l = vec![
        Light::Sky { top: Color::from_rgb(34, 40, 70), bottom: Color::from_rgb(20, 18, 24) },
        Light::Directional { direction: [-0.4, -0.3, -0.8], color: Color::from_rgb(150, 170, 230), intensity: 0.35 },
    ];
    l.extend(LAMPS.iter().map(|&(x, z)| Light::Point { position: light_at(x, LAMP_Y, z), color: WARM, intensity: 3.0, range: 0.6 }));
    l.push(Light::Point { position: light_at(BRAZIER.0, 1.3, BRAZIER.1), color: Color::from_rgb(255, 120, 40), intensity: 2.2, range: 0.5 });
    l
}

/// The bloom of each choice of the switch: off, a tight glow, a wide haze.
fn bloom(index: usize) -> Option<Bloom> {
    match index {
        1 => Some(Bloom { strength: 1.0, radius: 0.2, threshold: 1.0 }),
        2 => Some(Bloom { strength: 1.4, radius: 0.85, threshold: 0.8 }),
        _ => None,
    }
}

fn square() -> Model3D {
    let mut m = Model3D::new().part("ground", Mesh3D::rounded_cuboid(14.0, 0.3, 10.0, 0.08, false), STONE).at(0.0, -0.15, 0.0);
    // Lanterns around the square: an iron post, a glowing glass ball.
    for (i, &(x, z)) in LAMPS.iter().enumerate() {
        m = m
            .part(format!("post{i}"), Mesh3D::cylinder(0.09, 2.4), IRON)
            .at(x, 1.2, z)
            .part(format!("lamp{i}"), Mesh3D::sphere(0.26), WARM)
            .emissive(WARM, 6.0)
            .at(x, LAMP_Y, z);
    }
    // The ring standing in the middle, on a plinth.
    m = m
        .part("plinth", Mesh3D::rounded_cuboid(1.6, 0.5, 1.6, 0.06, false), STONE)
        .at(0.0, 0.25, 0.0)
        .part("ring", Mesh3D::torus(1.1, 0.07), COOL)
        .emissive(COOL, 4.0)
        .turned(90.0, 0.0, 0.0)
        .at(0.0, 1.75, 0.0);
    // Crates catching the light, never glowing themselves.
    for (i, (x, z, a)) in [(-2.6, 2.2, 15.0), (-3.4, 1.4, -10.0), (3.0, -1.8, 30.0)].into_iter().enumerate() {
        m = m.part(format!("crate{i}"), Mesh3D::rounded_cuboid(0.8, 0.8, 0.8, 0.05, false), Color::from_rgb(120, 86, 58)).turned(0.0, a, 0.0).at(x, 0.4, z);
    }
    // The brazier's bowl; its fire is particles.
    let (bx, bz) = BRAZIER;
    m.part("bowl", Mesh3D::cylinder(0.45, 0.35), IRON).at(bx, 0.55, bz).part("leg", Mesh3D::cylinder(0.08, 0.4), IRON).at(bx, 0.2, bz)
}

fn camera(time_ms: f64) -> Camera3D {
    let a = 0.6 + (time_ms / 1000.0) as f32 * 0.08;
    let (s, c) = a.sin_cos();
    Camera3D::new([c * 11.0, 5.2, s * 11.0], [0.0, 1.2, 0.0], 45.0, 0.1, 100.0)
}

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(10).padding(20).children((
        SkiaLabel::new("Glow").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        SkiaModel3D::from_model(&square())
            .camera(camera(0.0))
            .lights(&lights())
            .tone_mapping(ToneMapping::AcesFilmic)
            .particles(
                // The flames, and their smoke rising over them: two kinds on one control.
                Particles3D::fire(300)
                    .area([BRAZIER.0 - 0.35, 0.7, BRAZIER.1 - 0.35], [BRAZIER.0 + 0.35, 1.9, BRAZIER.1 + 0.35])
                    .size(0.22)
                    .and(Particles3D::smoke(90).area([BRAZIER.0 - 0.3, 1.6, BRAZIER.1 - 0.3], [BRAZIER.0 + 0.3, 3.6, BRAZIER.1 + 0.3]).size(0.5).speed(0.5).wind(0.15, 0.0)),
            )
            .fill_x()
            .height_request(560)
            .observe(|me, app: &App| me.set_height_request(if app.width <= 0.0 { 560.0 } else { ((app.width - 40.0) * 0.6).clamp(380.0, 560.0) }))
            .fill_gradient(SkiaGradient::new(GradientType::Linear, [Color::from_rgb(10, 12, 28), Color::from_rgb(28, 30, 54)]).angle(0.0))
            .accessibility_role(Aria::IMG)
            .accessibility_label("A night square with glowing lanterns, a glowing ring and a burning brazier")
            .assign(&mut app.glow_square),
        SkiaLayout::row().spacing(8).horizontal_options(LayoutOptions::Center).children((bloom_button("No bloom", 0), bloom_button("Tight", 1), bloom_button("Wide", 2))),
        caption("Emissive parts brighter than white and fire, drawn in half float; bloom adds their glow before ACES tone mapping."),
    ))
}

/// One choice of the bloom switch: filled while it is on.
fn bloom_button(caption: &str, index: usize) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .width_request(104)
        .accessibility_role(Aria::BUTTON)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.glow_bloom == index { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.glow_bloom == index));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.glow_bloom = index;
            if let Some(mut m) = cx.get_mut(app.glow_square) {
                m.set_bloom(bloom(index));
            }
        })
}

/// The bloom the example opened with (S3D_BLOOM), and the camera turning slowly.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    let square = app.glow_square;
    if let Some(mut m) = cx.get_mut(square) {
        m.set_bloom(bloom(app.glow_bloom));
    }
    let _ = cx.action_on_tick(square, move |time_ms, cx| {
        if let Some(mut m) = cx.get_mut(square) {
            m.set_camera(Some(camera(time_ms)));
        }
    });
}
