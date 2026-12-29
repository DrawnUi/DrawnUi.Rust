//! The City screen: a daylight downtown seen from above, one glTF in a SkiaModel3D. A warm sun with
//! shadows, a cool sky fill, ACES tone mapping, distance haze toward a pale horizon, and an app camera
//! drifting slowly around the towers.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption};

/// The horizon's haze: the fog color and the bottom of the sky.
const HAZE: Color = Color::from_rgb(205, 216, 228);

/// The drift: a slow circle around downtown, high over the low blocks at the edge, looking in past
/// the middle so streets, roofs and glass all show.
const RADIUS: f32 = 310.0;
const HEIGHT: f32 = 100.0;
const LOOK_RADIUS: f32 = 60.0;
/// Radians per second: a full turn in about seven minutes.
const SPEED: f32 = 0.015;

fn camera(time_ms: f64) -> Camera3D {
    let a = 0.8 + (time_ms / 1000.0) as f32 * SPEED;
    let (s, c) = a.sin_cos();
    Camera3D::new([c * RADIUS, HEIGHT, s * RADIUS], [c * LOOK_RADIUS, 0.0, s * LOOK_RADIUS], 45.0, 5.0, 3000.0)
}

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(10).padding(20).children((
        SkiaLabel::new("Daylight city").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        crate::loading(SkiaModel3D::from_url("assets/city.glb")
            .camera(camera(0.0))
            .lights(&[
                Light::Sky { top: Color::from_rgb(110, 155, 225), bottom: Color::from_rgb(128, 122, 112) },
                Light::Directional { direction: [0.7, -0.42, -0.55], color: Color::from_rgb(255, 232, 200), intensity: 2.6 },
            ])
            .shadows(true)
            .shadow_softness(0.2)
            .ground_shadow(0.0)
            .tone_mapping(ToneMapping::AcesFilmic)
            .exposure(1.1)
            .fog(Fog::Exp2 { color: HAZE, density: 0.0009 })
            .fill_x()
            .height_request(620)
            // Landscape on a desktop, taller than wide on a phone so the towers still fill the view.
            .observe(|me, app: &App| me.set_height_request(if app.width <= 0.0 { 620.0 } else { ((app.width - 40.0) * 0.6).clamp(420.0, 620.0) }))
            .fill_gradient(
                SkiaGradient::new(GradientType::Linear, [Color::from_rgb(58, 110, 190), Color::from_rgb(120, 162, 215), HAZE, HAZE])
                    .color_positions(vec![0.0, 0.22, 0.42, 1.0])
                    .angle(0.0),
            )
            .accessibility_role(Aria::IMG)
            .accessibility_label("A city from above in daylight, the camera drifting around downtown")
            .assign(&mut app.city), "Loading the city…", &mut app.city_loading),
        SkiaLayout::row()
            .spacing(8)
            .horizontal_options(LayoutOptions::Center)
            .children((weather_button("Clear", 0), weather_button("Snow", 1), weather_button("Rain", 2), crate::ao_button(apply_ao))),
        caption("Sun shadows, sky reflections, ACES tone mapping, distance haze. 118k triangles, 50 materials."),
        caption("Textures: ambientCG (CC0). Cars: Riverside '88, Negotiator '80, Illinois '90, Fairheaven LT '80 and SW '84 by DanielZhabotinsky (CC BY 4.0)."),
    ))
}

/// The weather over downtown: falling through the box the camera drifts in, sized in meters.
fn weather(index: usize) -> Option<Particles3D> {
    let area = ([-450.0, 0.0, -450.0], [450.0, 220.0, 450.0]);
    match index {
        1 => Some(Particles3D::snow(20000).area(area.0, area.1).size(1.2).speed(12.0).wind(4.0, 0.0)),
        2 => Some(Particles3D::rain(30000).area(area.0, area.1).size(6.0).speed(90.0).wind(15.0, 0.0)),
        _ => None,
    }
}

/// One choice of the weather switch: filled while it is on.
fn weather_button(caption: &str, index: usize) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .width_request(96)
        .accessibility_role(Aria::BUTTON)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.city_weather == index { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.city_weather == index));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.city_weather = index;
            if let Some(mut city) = cx.get_mut(app.city) {
                city.set_particles(weather(index));
            }
        })
}

/// The City's ambient occlusion: the shade between the towers and in the streets, about 15 m.
fn apply_ao(app: &App, cx: &mut Cx) {
    if let Some(mut city) = cx.get_mut(app.city) {
        city.set_ambient_occlusion(app.ao.then_some(AmbientOcclusion { radius: 0.02, intensity: 1.5 }));
    }
}

/// Moves the camera every frame.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    apply_ao(app, cx);
    let city = app.city;
    // The weather the example opened with (S3D_WEATHER): the buttons set it from here on.
    if app.city_weather > 0 {
        if let Some(mut model) = cx.get_mut(city) {
            model.set_particles(weather(app.city_weather));
        }
    }
    let _ = cx.action_on_tick(city, move |time_ms, cx| {
        if let Some(mut model) = cx.get_mut(city) {
            model.set_camera(Some(camera(time_ms)));
        }
    });
}
