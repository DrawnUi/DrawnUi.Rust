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
