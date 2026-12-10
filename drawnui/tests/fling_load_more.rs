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
