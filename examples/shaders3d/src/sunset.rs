//! The Sunset screen: the same downtown from a rooftop, facing a low sun. Light shafts stream
//! between the towers and across the street; the camera drifts sideways so they sweep past.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption};

/// The low sun's glow at the horizon: the fog color and the bottom of the sky.
const GLOW: Color = Color::from_rgb(236, 170, 110);

/// The drift: sideways at rooftop height outside downtown, looking in at the towers with the sun
/// low behind them.
fn camera(time_ms: f64) -> Camera3D {
    let x = (time_ms / 1000.0 * 0.12).sin() as f32 * 70.0;
    Camera3D::new([x, 60.0, 340.0], [x * 0.5, 70.0, 0.0], 50.0, 2.0, 3000.0)
}

/// The light shafts the screen draws while its button is on.
const SHAFTS: LightShafts = LightShafts { strength: 0.8, length: 0.85, sun_size: 0.1 };

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(10).padding(20).children((
        SkiaLabel::new("Sunset").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        crate::loading(SkiaModel3D::from_url("assets/city.glb")
            .camera(camera(0.0))
            .lights(&[
                Light::Sky { top: Color::from_rgb(70, 80, 120), bottom: Color::from_rgb(90, 60, 50) },
                // Low in front of the camera: the rays travel toward it (the lights' z is up).
                Light::Directional { direction: [-0.05, 0.99, -0.08], color: Color::from_rgb(255, 196, 140), intensity: 2.4 },
            ])
            .shadows(true)
            .tone_mapping(ToneMapping::AcesFilmic)
            .exposure(1.0)
            .fog(Fog::Exp2 { color: GLOW, density: 0.0012 })
            .fill_x()
            .height_request(620)
            .observe(|me, app: &App| me.set_height_request(if app.width <= 0.0 { 620.0 } else { ((app.width - 40.0) * 0.6).clamp(420.0, 620.0) }))
            .fill_gradient(
                SkiaGradient::new(GradientType::Linear, [Color::from_rgb(40, 44, 92), Color::from_rgb(150, 96, 120), GLOW, GLOW])
                    .color_positions(vec![0.0, 0.3, 0.5, 1.0])
                    .angle(0.0),
            )
            .accessibility_role(Aria::IMG)
            .accessibility_label("A street at sunset, the low sun shining between the towers")
            .assign(&mut app.sunset), "Loading the city…", &mut app.sunset_loading),
        SkiaLayout::row().spacing(8).horizontal_options(LayoutOptions::Center).children((SkiaButton::new("Light shafts")
            .accessibility_role(Aria::BUTTON)
            .observe(|me, app: &App| {
                me.set_background_color(if app.shafts { ACCENT } else { QUIET });
                me.set_accessibility_is_pressed(Some(app.shafts));
            })
            .on_tapped(|_me, app: &mut App, cx| {
                app.shafts = !app.shafts;
                apply(app, cx);
            }),)),
        caption("The sun's light through the gaps between the towers, drawn from the scene's depth at a quarter of the size."),
    ))
}

fn apply(app: &App, cx: &mut Cx) {
    if let Some(mut model) = cx.get_mut(app.sunset) {
        model.set_light_shafts(app.shafts.then_some(SHAFTS));
    }
}

/// Moves the camera every frame.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    apply(app, cx);
    let sunset = app.sunset;
    let _ = cx.action_on_tick(sunset, move |time_ms, cx| {
        if let Some(mut model) = cx.get_mut(sunset) {
            model.set_camera(Some(camera(time_ms)));
        }
    });
}
