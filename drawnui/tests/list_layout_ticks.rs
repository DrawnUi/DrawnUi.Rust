//! A MeasureVisible list at rest measures the rows off screen without drawing: the host gets layout
//! ticks (`Ui::layout_due` / `layout_tick`), no frames, until every row is measured; the pixels on
//! screen stay as they are. A scroll still draws as before.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    list: Handle<SkiaLayout>,
    scroll: Handle<SkiaScroll>,
    rows: usize,
}

fn host(rows: usize) -> Headless<App> {
    let ui = Ui::new(App { rows, ..App::default() }, |app: &mut App| {
        let list = SkiaLayout::column().spacing(0).fill_x().measure_items_strategy(MeasuringStrategy::MeasureVisible).assign(&mut app.list).items(
            |app: &App| app.rows,
            || {
                let mut row = Handle::default();
                (SkiaShape::new().fill_x().height_request(50).background_color(Color::from_rgb(40, 90, 200)).assign(&mut row), row)
            },
            |row: &Handle<SkiaShape>, _: &App, index, cx| {
                if let Some(mut r) = cx.get_mut(*row) {
                    r.set_height_request(30.0 + (index % 7) as f32 * 10.0);
                }
            },
        );
        SkiaScroll::new().fill().assign(&mut app.scroll).content(list)
    });
    Headless::new(ui, 400, 800, 1.0)
}

/// Drives the host as a real one does: a frame while one is needed, a layout tick while only layout
/// waits. Returns (frames drawn, layout ticks) until nothing is due.
fn run(host: &mut Headless<App>, limit: usize) -> (usize, usize) {
    let (mut frames, mut ticks) = (0, 0);
    for _ in 0..limit {
        if host.ui.layout_due() {
            ticks += 1;
            if host.layout_tick_after(16.0) {
                host.frame();
                frames += 1;
            }
        } else if host.ui.needs_frame() {
            host.frame_after(16.0);
            frames += 1;
        } else {
            break;
        }
    }
    (frames, ticks)
}

#[test]
fn rows_measured_at_rest_need_layout_ticks_not_frames() {
    let mut h = host(3_000);
    // The first screen: drawn.
    for _ in 0..3 {
        h.frame_after(16.0);
    }
    let before = (h.pixel(200, 400), h.pixel(200, 790));
    let (frames, ticks) = run(&mut h, 5_000);
    assert!(ticks > 10, "rows ahead are measured in layout ticks: {ticks}");
    assert!(frames <= 2, "at rest nothing on screen changes, so (almost) nothing is drawn: {frames} frames for {ticks} ticks");
    assert!(!h.ui.layout_due() && !h.ui.needs_frame(), "every row measured: nothing due");
    h.frame();
    assert_eq!((h.pixel(200, 400), h.pixel(200, 790)), before, "the screen is as before");
}

#[test]
fn a_scroll_while_rows_are_measured_still_draws() {
    let mut h = host(3_000);
    for _ in 0..3 {
        h.frame_after(16.0);
    }
    assert!(h.ui.layout_due() || h.ui.needs_frame(), "rows still to measure");
    h.pan((200.0, 600.0), (200.0, 200.0), 120.0, 8);
    let (frames, _) = run(&mut h, 5_000);
    assert!(frames > 0, "the scroll draws");
    let scroll = h.ui.state.scroll;
    assert!(h.ui.tree.find::<SkiaScroll>(scroll).is_some_and(|s| s.viewport_offset_y() != 0.0), "content moved");
    assert!(!h.ui.layout_due() && !h.ui.needs_frame());
}

/// A host that knows only `needs_frame` (an older one, or a wrapper that does not forward
/// `layout_due`): it draws frames while one is asked for, and every row still gets measured.
#[test]
fn a_host_without_layout_ticks_still_measures_every_row() {
    let mut h = host(3_000);
    let mut frames = 0;
    while h.ui.needs_frame() {
        h.frame_after(16.0);
        frames += 1;
        assert!(frames < 5_000, "never settles");
    }
    assert!(!h.ui.layout_due(), "every row measured");
}
