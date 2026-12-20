//! Frame time of a recycled list of image banners scrolled fast (`SkiaImage::retry_loading`
//! proof): 400 cells over 60 banner files, 45 points a frame, 1500 frames per phase. Phases:
//! every banner loads, then every banner fails with `retry_loading` 0, 1 and -1. Each phase's
//! frame CPU times (avg, p95, p99) go to logcat, tag `retrybench`.

use drawnui::prelude::*;
use drawnui::{FrameTick, downcast_state};
use std::any::Any;

const CELLS: usize = 400;
const SOURCES: usize = 60;
const STEP: f32 = 45.0;
const FRAMES: usize = 1500;
/// Frames let go by before a phase is measured (the first pictures arrive).
const WARMUP: usize = 120;
const PHASES: [(&str, i32); 4] = [("loading", 1), ("failing retry 0", 0), ("failing retry 1", 1), ("failing retry -1", -1)];

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    feed: Handle<SkiaLayout>,
    phase: usize,
    frame: usize,
    offset: f32,
    times: Vec<f32>,
}

#[derive(Default, Clone)]
struct Cell {
    image: Handle<SkiaImage>,
}

fn source(phase: usize, index: usize) -> String {
    let n = index % SOURCES;
    if phase == 0 { format!("assets/images/b{n}.jpg") } else { format!("assets/missing/p{phase}-b{n}.jpg") }
}

fn cell() -> (Build<SkiaLayout>, Cell) {
    let mut c = Cell::default();
    let b = SkiaLayout::new()
        .fill_x()
        .height_request(120)
        .padding((12, 6))
        .background_color(Color::from_rgb(0x11, 0x18, 0x27))
        .children((SkiaImage::new("").fill().aspect(TransformAspect::AspectCover).assign(&mut c.image),));
    (b, c)
}

static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn bind(c: &Cell, app: &App, index: usize, cx: &mut Cx) {
    // The first bound cell starts the run, two seconds later (first pictures, frame rate settled).
    if !STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        log("start");
        cx.start_frame_loop(app.feed, tick);
    }
    if let Some(mut image) = cx.get_mut(c.image) {
        #[cfg(not(feature = "old"))]
        image.set_retry_loading(PHASES[app.phase.min(PHASES.len() - 1)].1);
        image.set_source(source(app.phase, index));
    }
}

fn log(text: &str) {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let text = std::ffi::CString::new(text).unwrap_or_default();
        unsafe { __android_log_write(4, c"retrybench".as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    println!("{text}");
}

fn tick(_id: ControlId, _time: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let app = downcast_state::<App>(state);
    if app.phase >= PHASES.len() {
        return FrameTick { keep: false, state_touched: false };
    }
    if app.frame == 0 {
        log(&format!("phase {}", PHASES[app.phase].0));
    }
    if app.frame >= WARMUP {
        app.times.push(cx.frame_stats().frame_time_ms);
    }
    app.frame += 1;
    // Down and back up the 400 cells (48 000 points), as a fling does: one move a frame.
    app.offset += STEP;
    let span = (CELLS as f32) * 120.0 - 2400.0;
    let down = (app.offset / span) as i64 % 2 == 0;
    cx.scroll_by(app.scroll, 0.0, if down { STEP } else { -STEP });
    if app.frame == WARMUP + FRAMES {
        let mut t = std::mem::take(&mut app.times);
        t.sort_by(f32::total_cmp);
        let avg = t.iter().sum::<f32>() / t.len() as f32;
        let at = |p: f32| t[((t.len() as f32 * p) as usize).min(t.len() - 1)];
        log(&format!("RESULT {} drawnui {}: avg {avg:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms, frames {}", PHASES[app.phase].0, option_env!("BENCH_TAG").unwrap_or("?"), at(0.95), at(0.99), t[t.len() - 1], t.len()));
        app.phase += 1;
        app.frame = 0;
        // drawnui 1.8.12 has no retry_loading: the loading phase only.
        if cfg!(feature = "old") {
            app.phase = PHASES.len();
        }
        if app.phase < PHASES.len() {
            // The next phase's sources: every cell bound again.
            let feed = app.feed;
            cx.items_reset(feed);
        } else {
            log("DONE");
        }
    }
    FrameTick { keep: true, state_touched: true }
}

pub fn run() {
    drawnui::run("Retry bench", || {
        let ui = Ui::new(App::default(), |app: &mut App| {
            SkiaScroll::new()
                .fill()
                .assign(&mut app.scroll)
                .content(
                    SkiaStack::new()
                        .recycling_template(RecyclingTemplate::Enabled)
                        .measure_items_strategy(MeasuringStrategy::MeasureFirst)
                        .assign(&mut app.feed)
                        .items(|_app: &App| CELLS, cell, bind),
                )
        });
        Box::new(ui.background(Color::BLACK))
    });
}
