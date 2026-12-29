//! `track_index_position`, `current_index`, `visible_items` and `snap_to_children` of SkiaScroll
//! over a templated, recycled list: 100 rows of 50 points in a 400 point viewport. As DrawnUI
//! (SkiaScroll CalculateVisibleIndexes / GetVisibleIndexes over the list's structure), the indexes
//! are item indexes, not cell indexes.

use drawnui::PointerKind;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    list: Handle<SkiaLayout>,
}

type Host = Headless<App>;

fn scene(snap: SnapToChildrenType) -> Host {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let list = SkiaLayout::column().spacing(0).fill_x().assign(&mut app.list).items(
            |_: &App| 100,
            || {
                let mut row = Handle::default();
                (SkiaShape::new().fill_x().height_request(50).assign(&mut row), row)
            },
            |_: &Handle<SkiaShape>, _: &App, _, _| {},
        );
        let scroll = SkiaScroll::new()
            .fill_x()
            .height_request(400)
            .track_index_position(RelativePositionType::Start)
            .track_index_position_offset(0.0)
            .snap_to_children(snap)
            .assign(&mut app.scroll)
            .content(list);
        SkiaLayout::new().fill().children((scroll,))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 300, 500, 1.0);
    host.settle();
    host
}

fn scroll(host: &Host) -> &SkiaScroll {
    host.ui.tree.find(host.ui.state.scroll).unwrap()
}

fn scroll_to(host: &mut Host, y: f32) {
    let id = host.ui.state.scroll;
    host.ui.tree.cx().scroll_to(id, 0.0, y, 0);
    host.settle();
}

#[test]
fn the_current_and_visible_items_follow_the_offset_in_a_recycled_list() {
    let mut host = scene(SnapToChildrenType::Disabled);
    assert_eq!(scroll(&host).visible_items(), Some((0, 7)));
    scroll_to(&mut host, -2010.0);
    // Row 40 starts at 2000: the point 0 of the viewport is 10 points into it; rows 40 to 48 show.
    assert_eq!((scroll(&host).current_index(), scroll(&host).visible_items()), (Some(40), Some((40, 48))));
    scroll_to(&mut host, -4600.0);
    assert_eq!((scroll(&host).current_index(), scroll(&host).visible_items()), (Some(92), Some((92, 99))));
}

#[test]
fn a_pan_over_a_recycled_list_snaps_to_the_row_under_the_start() {
    let mut host = scene(SnapToChildrenType::Side);
    scroll_to(&mut host, -2000.0);
    let time = host.time_ms();
    host.ui.pointer(PointerKind::Down, 150.0, 300.0, time);
    host.frame_after(16.0);
    for step in 1..=4 {
        let time = host.time_ms();
        host.ui.pointer(PointerKind::Move, 150.0, 300.0 - step as f32 * 5.0, time);
        host.frame_after(200.0);
    }
    let time = host.time_ms();
    host.ui.pointer(PointerKind::Up, 150.0, 280.0, time);
    host.frame_after(16.0);
    host.settle();
    let y = scroll(&host).viewport_offset_y();
    assert_eq!(y, -2000.0, "snapped to row 40, not left at {y}");
    assert_eq!(scroll(&host).current_index(), Some(40));
}
