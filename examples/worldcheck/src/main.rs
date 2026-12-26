//! WorldCheck on the desktop and iOS: shows the 8 check pictures one after the other by itself and
//! saves each as a PNG, then quits. Folder: `$HOME/Documents/worldcheck` (the app's own Documents on
//! iOS), `%USERPROFILE%\Documents\worldcheck` on Windows. PostScene's pictures are 512 x 512 pixels on
//! any screen scale. Every saved file is logged as
//! `WorldCheck saved <path>`, the end as `WorldCheck done`.
use drawnui::prelude::*;

mod scenes;

/// The pictures, in order: the zone check, then PostScene 1 to 6 (DrawnUi.Net's file names).
const STEPS: [&str; 8] = ["zone-off", "zone-on", "1-model-plain", "2-model-lens", "3-model-passes", "4-model-lens-passes", "5-model-lens-passes-bloom", "6-scene-lens-passes"];

/// How long each picture shows before it is saved: shaders built, the still frame reached.
const SETTLE_MS: f32 = 6000.;

#[derive(Default)]
struct App {
    holder: Handle<SkiaLayout>,
    started: bool,
    /// Pixels per point, read from a first screenshot: PostScene draws at exactly 512 pixels.
    scale: f32,
}

fn folder() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    std::path::PathBuf::from(home).join("Documents").join("worldcheck")
}

/// Shows picture `step`, saves it after `SETTLE_MS`, then the next one.
fn show(app: &mut App, step: usize, cx: &mut Cx) {
    let holder = app.holder;
    cx.clear_children(holder);
    if step == STEPS.len() {
        eprintln!("WorldCheck done");
        std::process::exit(0);
    }
    eprintln!("WorldCheck show {}", STEPS[step]);
    match step {
        0 | 1 => cx.add_child(holder, scenes::world(Some(step == 1))),
        n => cx.add_child(holder, scenes::post_picture::<App>(n as u8 - 1, 512. / app.scale)),
    };
    cx.after(holder, SETTLE_MS, move |_app: &mut App, cx: &mut Cx| {
        cx.take_screenshot(move |app: &mut App, shot, cx| {
            let path = folder().join(format!("{}.png", STEPS[step]));
            // PostScene's pictures: their 512 x 512 pixels at the centre (the root covers the whole
            // screen, `mobile_fullscreen`).
            let shot = if step >= 2 { crop(shot, 512) } else { shot };
            let written = std::fs::create_dir_all(folder()).ok().and(shot.encode_png()).map(|png| std::fs::write(&path, png));
            match written {
                Some(Ok(())) => eprintln!("WorldCheck saved {}", path.display()),
                _ => eprintln!("WorldCheck NOT saved {}", path.display()),
            }
            show(app, step + 1, cx);
        });
    });
}

/// The `side` x `side` pixels at the centre of `shot` (all of it when smaller).
fn crop(shot: Screenshot, side: u32) -> Screenshot {
    let (w, h) = (side.min(shot.width), side.min(shot.height));
    let (x0, y0) = ((shot.width - w) / 2, (shot.height - h) / 2);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y0 + h {
        let start = ((y * shot.width + x0) * 4) as usize;
        rgba.extend_from_slice(&shot.rgba[start..start + (w * 4) as usize]);
    }
    Screenshot { width: w, height: h, rgba }
}

fn main() {
    // A post shader that does not build shows why, in release builds too.
    drawnui_add3d::set_log_enabled(true);
    // The desktop window holds a 512-pixel picture at up to 1.5x.
    drawnui::run_sized("WorldCheck", 800., 900., || {
        Box::new(
            Ui::new(App::default(), |app| SkiaLayout::new().fill().background_color(drawnui::skia::Color::BLACK).assign(&mut app.holder))
                .mobile_fullscreen(true)
                .on_canvas_resized(|app, _, cx| {
                    if !std::mem::replace(&mut app.started, true) {
                        cx.take_screenshot(|app: &mut App, shot, cx| {
                            app.scale = shot.width as f32 / cx.canvas_size().width.max(1.);
                            eprintln!("WorldCheck scale {}", app.scale);
                            show(app, 0, cx);
                        });
                    }
                }),
        )
    });
}
