//! A crowd: hundreds to thousands of copies of one model on a field, the way a game fills a yard,
//! a forest or an army. The yard pans slowly, so every barrel moves every frame. Copies that share
//! a model and its materials are drawn together in one call each, whatever their place and tint.

use std::cell::Cell;
use std::rc::Rc;

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption, fitted};

/// The field, points.
const FIELD: (f32, f32) = (1000.0, 520.0);
/// How many barrels the buttons offer.
const COUNTS: [usize; 3] = [500, 2000, 5000];
/// How fast the yard pans, points per second.
const PAN: f32 = 24.0;
/// Barrel tints over the file's blue paint: as painted, faded, darker, rusty, sun-bleached.
const TINTS: [Color; 5] = [
    Color::WHITE,
    Color::from_rgb(226, 230, 236),
    Color::from_rgb(170, 176, 190),
    Color::from_rgb(236, 206, 180),
    Color::from_rgb(214, 234, 255),
];

/// How many barrels are asked for, shared by the buttons and the frame action.
#[derive(Default)]
pub(crate) struct Crowd {
    pub(crate) count: Cell<usize>,
}

/// S3D_BLOB, for measuring: 1 = blob shadows, 0 = shadow maps, unset = the platform's default.
fn shadow_choice(layer: Build<SkiaScene3D>) -> Build<SkiaScene3D> {
    match crate::setting("S3D_BLOB").as_deref() {
        Some("1") => layer.shadow_quality(ShadowQuality3D::Blob),
        Some("0") => layer.shadow_quality(ShadowQuality3D::Maps),
        _ => layer,
    }
}

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(14).padding(20).children((
        SkiaLabel::new("Crowd").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        fitted(
            FIELD.0,
            FIELD.1,
            (shadow_choice(SkiaScene3D::new()
                .model_url("barrel", "assets/barrel.glb")
                .tilt(52.0)
                .shadows(true)
                .tone_mapping(ToneMapping::AcesFilmic)
                .pixel_ratio(crate::setting("S3D_RATIO").and_then(|v| v.parse().ok())))
                .fill()
                .fill_gradient(SkiaGradient::new(GradientType::Linear, [Color::from_rgb(72, 74, 78), Color::from_rgb(112, 114, 116)]).angle(0.0))
                .accessibility_role(Aria::IMG)
                .accessibility_label("A yard full of steel barrels, panning slowly")
                .assign(&mut app.crowd),),
        ),
        SkiaLayout::wrap()
            .spacing(8)
            .horizontal_options(LayoutOptions::Center)
            .accessibility_role(Aria::RADIO_GROUP)
            .accessibility_label("Barrels in the yard")
            .children(COUNTS.into_iter().map(count_button).collect::<Vec<_>>()),
        crate::ao_button(apply_ao).horizontal_options(LayoutOptions::Center),
        caption("Steel barrel, Poly Haven (CC0). Copies of one model are drawn together, one call for all of them."),
    ))
}

/// One choice of how many barrels: filled while it is on.
fn count_button(count: usize) -> Build<SkiaButton> {
    SkiaButton::new(&format!("{count} barrels"))
        .width_request(150)
        .accessibility_role(Aria::RADIO)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.crowd_count.count.get() == count { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.crowd_count.count.get() == count));
        })
        .on_tapped(move |_me, app: &mut App, _cx| app.crowd_count.count.set(count))
}

/// The grid that fills the field with `count` barrels: barrels across, a cell's side (a barrel's
/// height), and the width they pan over: the field plus one cell, so a barrel goes back to the left
/// only once it is out of sight on the right, and comes in from out of sight.
fn grid(count: usize) -> (usize, f32, f32) {
    let across = ((count as f32 * FIELD.0 / FIELD.1).sqrt().ceil() as usize).max(1);
    let cell = FIELD.0 / across as f32;
    (across, cell, FIELD.0 + cell)
}

/// The Crowd's ambient occlusion: the shade where barrels stand close and on the ground around them.
pub(crate) fn apply_ao(app: &App, cx: &mut Cx) {
    if let Some(mut crowd) = cx.get_mut(app.crowd) {
        crowd.set_ambient_occlusion(app.ao.then_some(AmbientOcclusion { radius: 0.02, intensity: 1.2 }));
    }
}

/// Fills the yard with barrels once their model is here, then pans it every frame.
pub(crate) fn start(cx: &mut Cx, crowd: Handle<SkiaScene3D>, asked: Rc<Crowd>) {
    let mut placed: Vec<(String, f32, f32)> = Vec::new();
    let mut shown = 0;
    let mut last = None::<f64>;
    let mut seed = 0x9E37_79B9u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let _ = cx.action_on_tick(crowd, move |time_ms, cx| {
        let dt = last.map_or(0.0, |l| ((time_ms - l) / 1000.0) as f32).min(0.1);
        last = Some(time_ms);
        // TEMP bench log (never commit)
        {
            thread_local! { static B: std::cell::RefCell<(u32, Vec<f64>, f64)> = const { std::cell::RefCell::new((0, Vec::new(), 0.0)) }; }
            B.with_borrow_mut(|(n, iv, prev)| {
                *n += 1;
                if *n > 60 { iv.push(time_ms - *prev); }
                *prev = time_ms;
                if iv.len() == 300 {
                    let total: f64 = iv.iter().sum();
                    let mut s = iv.clone(); s.sort_by(f64::total_cmp);
                    let med = s[150];
                    let missed = iv.iter().filter(|&&d| d > 1.5 * med).count();
                    let b = |lo: f64, hi: f64| iv.iter().filter(|&&d| d >= lo && d < hi).count();
                    let line = format!("[rsbench] {:.2} fps, median {med:.3} ms ({:.2} Hz), over 1.5x {missed} of 300, max {:.1} ms | <12 {} | ~16.7 {} | ~33 {} | ~50 {} | >58 {}\n", 300.0 * 1000.0 / total, 1000.0 / med, s[299], b(0.0, 12.0), b(12.0, 25.0), b(25.0, 41.7), b(41.7, 58.3), b(58.3, 1e9));
                    #[cfg(target_os = "emscripten")]
                    {
                        unsafe extern "C" { fn emscripten_run_script(script: *const std::ffi::c_char); }
                        if let Ok(js) = std::ffi::CString::new(format!("console.log({0:?});fetch('/rsbench?'+encodeURIComponent({0:?})).catch(()=>{{}}).finally(()=>{{if(new URLSearchParams(location.search).get('S3D_EXIT'))location.replace('about:blank')}})", line.trim())) { unsafe { emscripten_run_script(js.as_ptr()) }; }
                    }
                    if let Some(p) = std::env::var_os("RSBENCH_LOG") { use std::io::Write; if let Ok(mut fl) = std::fs::OpenOptions::new().create(true).append(true).open(p) { let _ = fl.write_all(line.as_bytes()); } }
                    iv.clear();
                }
            });
        }
        let Some(mut field) = cx.get_mut(crowd) else { return };
        let count = asked.count.get();
        if shown != count {
            field.clear();
            placed.clear();
            let (across, cell, span) = grid(count);
            let step = span / across as f32;
            for i in 0..count {
                let name = format!("b{i}");
                let (x, y) = ((i % across) as f32 * step + step * ((random() - 0.5) * 0.3) - cell * 0.5, (i / across) as f32 * cell + cell * (0.7 + (random() - 0.5) * 0.3));
                // The model is still loading: placed in a later frame.
                if !field.add(&name, "barrel", x, y, cell * 0.95) {
                    field.clear();
                    placed.clear();
                    return;
                }
                field.set_facing(&name, random() * 360.0);
                field.set_material_color(&name, "barrel_03", Some(TINTS[(random() * TINTS.len() as f32) as usize % TINTS.len()]));
                placed.push((name, x, y));
            }
            shown = count;
        }
        let (_, cell, span) = grid(count);
        for (name, x, y) in placed.iter_mut() {
            *x += PAN * dt;
            if *x > FIELD.0 + cell * 0.5 {
                *x -= span;
            }
            field.set_position(name, *x, *y);
        }
    });
}
