//! A fling running to the end of the content keeps going when a load-more makes the content
//! longer on the way (the edge it was cut at is gone): it is planned again for the new content
//! and ends where its speed takes it, not at the old end.

use drawnui::controls::layout::MeasureBudget;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    rows: usize,
    loads: u32,
    scroll: Handle<SkiaScroll>,
    list: Handle<SkiaLayout>,
}

fn offset_after_fling(loads_more: bool) -> (f32, u32) {
    let ui = Ui::new(App { rows: 30, ..Default::default() }, move |app| {
        SkiaScroll::new()
            .fill()
            .bounces(false)
            .assign(&mut app.scroll)
            .load_more_offset(300)
            .on_load_more(move |_, app: &mut App, cx| {
                if loads_more && app.loads == 0 {
                    app.loads += 1;
                    let at = app.rows;
                    app.rows += 200;
                    cx.items_inserted(app.list, at, 200);
                }
            })
            .content(
                SkiaLayout::column().spacing(0).measure_budget(MeasureBudget::Items(0)).assign(&mut app.list).items(
                    |app: &App| app.rows,
                    || {
                        let mut row = Handle::default();
                        (SkiaShape::new().fill_x().height_request(50).assign(&mut row), row)
                    },
                    |_: &Handle<SkiaShape>, _: &App, _, _| {},
                ),
            )
    });
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    host.fling((100.0, 350.0), (100.0, 50.0), 50.0, 5);
    host.settle();
    let offset = host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().viewport_offset_y();
    (offset, host.ui.state.loads)
}

#[test]
fn a_fling_goes_on_into_rows_a_load_more_added() {
    // 30 rows of 50 in 400: the end is 1100 points down.
    let (stopped, _) = offset_after_fling(false);
    assert!((stopped + 1100.0).abs() < 1.0, "without new rows the fling stops at the end: {stopped}");
    let (went_on, loads) = offset_after_fling(true);
    assert_eq!(loads, 1);
    assert!(went_on < -1150.0, "with rows added on the way the fling goes past the old end: {went_on}");
}

/// A fling that will stop within `load_more_offset` of the end asks for the next page as it
/// starts, not when the viewport reaches the zone: the page is on its way during the glide.
#[test]
fn a_fling_toward_the_end_loads_more_when_it_starts() {
    #[derive(Default)]
    struct Probe {
        fired_at: Vec<f32>,
    }
    let ui = Ui::new(Probe::default(), |_| {
        SkiaScroll::new().fill().bounces(false).load_more_offset(300).on_load_more(|me, app: &mut Probe, _| app.fired_at.push(me.viewport_offset_y())).content(
            SkiaLayout::column().spacing(0).children((0..30).map(|_| SkiaShape::new().fill_x().height_request(50)).collect::<Vec<_>>()),
        )
    });
    // 30 rows of 50 in 400: the end is 1100 points down, the zone starts at 800.
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    host.fling((100.0, 350.0), (100.0, 50.0), 50.0, 5);
    host.settle();
    let fired = &host.ui.state.fired_at;
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert!(fired[0] > -700.0, "asked for at the fling's start, far before the zone: {fired:?}");

    // A slow drag that stops short of the zone asks for nothing.
    let ui = Ui::new(Probe::default(), |_| {
        SkiaScroll::new().fill().bounces(false).load_more_offset(300).on_load_more(|me, app: &mut Probe, _| app.fired_at.push(me.viewport_offset_y())).content(
            SkiaLayout::column().spacing(0).children((0..30).map(|_| SkiaShape::new().fill_x().height_request(50)).collect::<Vec<_>>()),
        )
    });
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    host.pan((100.0, 350.0), (100.0, 150.0), 600.0, 20);
    host.settle();
    assert!(host.ui.state.fired_at.is_empty(), "{:?}", host.ui.state.fired_at);
}

#[derive(Default)]
struct Timed {
    rows: usize,
    calls: Vec<f32>,
    list: Handle<SkiaLayout>,
}

/// A list of `rows` rows of 50 in 400 with a 300 point end zone; its load-more handler only
/// records the offset: the test adds the page, as a network answer would.
fn timed(rows: usize, latency_ms: f32) -> Headless<Timed> {
    let ui = Ui::new(Timed { rows, ..Default::default() }, move |app| {
        SkiaScroll::new()
            .fill()
            .bounces(false)
            .load_more_offset(300)
            .load_more_latency_ms(latency_ms)
            .on_load_more(|me, app: &mut Timed, _| app.calls.push(me.viewport_offset_y()))
            .content(
                SkiaLayout::column().spacing(0).measure_budget(MeasureBudget::Items(0)).assign(&mut app.list).items(
                    |app: &Timed| app.rows,
                    || {
                        let mut row = Handle::default();
                        (SkiaShape::new().fill_x().height_request(50).assign(&mut row), row)
                    },
                    |_: &Handle<SkiaShape>, _: &Timed, _, _| {},
                ),
            )
    });
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    host
}

/// The page arrives `after_ms` after the call.
fn answer(host: &mut Headless<Timed>, after_ms: f64, rows: usize) {
    host.frame_after(after_ms);
    let at = host.ui.state.rows;
    host.ui.state.rows = rows;
    let list = host.ui.state.list;
    host.ui.tree.cx().items_inserted(list, at, rows - at);
    host.settle();
}

/// With a page that takes time, a fling asks for it while a fling as fast would still reach the end
/// zone before the page is there: from the stop of this fling plus the way a fling as fast goes in
/// that time. Pages that come at once ask nothing earlier than the stop rule.
#[test]
fn a_fling_asks_for_a_slow_page_early_enough() {
    // 100 rows: the zone starts at 4300; this fling stops at about 3240, short of it.
    let mut host = timed(100, 0.0);
    host.fling((100.0, 350.0), (100.0, 50.0), 50.0, 5);
    host.settle();
    assert!(host.ui.state.calls.is_empty(), "no latency: the stop rule only: {:?}", host.ui.state.calls);

    let mut host = timed(100, 800.0);
    host.fling((100.0, 350.0), (100.0, 50.0), 50.0, 5);
    host.settle();
    assert_eq!(host.ui.state.calls.len(), 1, "800 ms given: asked during the fling");

    // Measured: 8 rows fill the viewport and ask at once; the page comes 800 ms later.
    for (after_ms, early) in [(0.0, false), (800.0, true)] {
        let mut host = timed(8, 0.0);
        assert_eq!(host.ui.state.calls.len(), 1);
        answer(&mut host, after_ms, 100);
        host.fling((100.0, 350.0), (100.0, 50.0), 50.0, 5);
        host.settle();
        assert_eq!(host.ui.state.calls.len() == 2, early, "a page that took {after_ms} ms: {:?}", host.ui.state.calls);
    }
}
