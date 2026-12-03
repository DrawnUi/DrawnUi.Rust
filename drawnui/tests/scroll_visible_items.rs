//! SkiaScroll `visible_items` and `on_visible_items_changed` (DrawnUI FirstVisibleIndex and
//! LastVisibleIndex): the rows of a list in the viewport, reported after the first layout with no
//! scroll needed, a header above the list included, and again when a scroll shows other rows.

use drawnui::controls::layout::MeasureBudget;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    reports: Vec<Option<(usize, usize)>>,
    scroll: Handle<SkiaScroll>,
}

#[test]
fn the_rows_in_the_viewport_are_reported_from_the_first_layout() {
    let ui = Ui::new(App::default(), |app| {
        let list = SkiaLayout::column().spacing(0).measure_budget(MeasureBudget::Items(0)).items(
            |_: &App| 100,
            || {
                let mut row = Handle::default();
                (SkiaShape::new().fill_x().height_request(50).assign(&mut row), row)
            },
            |_: &Handle<SkiaShape>, _: &App, _, _| {},
        );
        SkiaScroll::new()
            .fill()
            .header(SkiaShape::new().fill_x().height_request(60))
            .assign(&mut app.scroll)
            .on_visible_items_changed(|_, app: &mut App, _, range| app.reports.push(range))
            .content(list)
    });
    let mut host = Headless::new(ui, 200, 300, 1.0);
    host.settle();
    // 300 points: the header takes 60, rows 0 to 4 fill 240 of the rest.
    assert_eq!(host.ui.state.reports, vec![Some((0, 4))]);
    assert_eq!(host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().visible_items(), Some((0, 4)));

    // 85 points down: the header gone past, rows 0 (partly) to 6 (partly).
    let scroll = host.ui.state.scroll;
    host.ui.tree.cx().scroll_by(scroll, 0.0, 85.0);
    host.settle();
    assert_eq!(host.ui.state.reports.last(), Some(&Some((0, 6))));
}
