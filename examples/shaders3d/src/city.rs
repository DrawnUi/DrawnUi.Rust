//! The City screen: a daylight downtown seen from above, one glTF in a SkiaModel3D. A warm sun with
//! shadows, a cool sky fill, ACES tone mapping, distance haze toward a pale horizon, and an app camera
//! drifting slowly around the towers.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{App, caption};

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
        SkiaModel3D::from_url("assets/city.glb")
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
            .accessibility_label("A city from above in daylight, the camera drifting around downtown")
            .assign(&mut app.city),
        caption("Sun shadows, sky reflections, ACES tone mapping, distance haze. 118k triangles, 50 materials."),
        caption("Textures: ambientCG (CC0). Cars: Riverside '88, Negotiator '80, Illinois '90, Fairheaven LT '80 and SW '84 by DanielZhabotinsky (CC BY 4.0)."),
    ))
}

// PROBE branch only (add3d-city-probe), never merged: GPU cost per setting on a phone. Six s after
// the City tab shows, it switches the setting every 15 s and logs fps for each (logcat tag drawnui,
// lines "probe ...").
#[cfg(target_os = "android")]
fn plog(s: &str) {
    unsafe extern "C" {
        fn __android_log_write(p: i32, t: *const std::ffi::c_char, x: *const std::ffi::c_char) -> i32;
    }
    let t = std::ffi::CString::new(s).unwrap_or_default();
    unsafe { __android_log_write(4, c"drawnui".as_ptr(), t.as_ptr()) };
}
#[cfg(not(target_os = "android"))]
fn plog(s: &str) {
    eprintln!("{s}");
}
const PHASES: [&str; 7] = ["full", "aa-off", "shadows-off", "aa-off+shadows-off", "full-half-height", "aa-off+shadows-off+half-height", "full-again"];

/// Moves the camera every frame.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    let city = app.city;
    let mut probe: Option<(f64, usize, u32)> = None; // phase start ms, phase, frames
    let _ = cx.action_on_tick(city, move |time_ms, cx| {
        if let Some(mut model) = cx.get_mut(city) {
            model.set_camera(Some(camera(time_ms)));
            let (start, phase, frames) = probe.get_or_insert((time_ms + 6000.0, usize::MAX, 0));
            if *phase == usize::MAX {
                if time_ms < *start {
                    return;
                }
                (*start, *phase, *frames) = (time_ms, 0, 0);
                plog("probe start 0 full");
            }
            *frames += 1;
            let secs = (time_ms - *start) / 1000.0;
            if secs >= 15.0 && *phase < PHASES.len() {
                plog(&format!("probe {} {}: {} frames in {:.1} s = {:.2} fps, mean {:.1} ms", *phase, PHASES[*phase], *frames, secs, *frames as f64 / secs, secs * 1000.0 / *frames as f64));
                *phase += 1;
                (*start, *frames) = (time_ms, 0);
                if *phase < PHASES.len() {
                    let name = PHASES[*phase];
                    model.set_antialias(!name.contains("aa-off"));
                    model.set_shadows(!name.contains("shadows-off"));
                    model.set_height_request(if name.contains("half") { 210.0 } else { 420.0 });
                    plog(&format!("probe start {} {}", *phase, name));
                }
            }
        }
    });
}
