//! A row on screen that takes a new size (its picture loaded, its text opened) makes the list longer
//! or shorter by as much, also in MeasureVisible, and its end stays in reach (C# ListRowGrowthTests,
//! drawnui-cross 6n-5).

use std::cell::RefCell;
use std::collections::HashMap;

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    list: Handle<SkiaLayout>,
    scroll: Handle<SkiaScroll>,
}

thread_local! {
    /// Which item each row shows now (rows are recycled).
    static BOUND: RefCell<HashMap<ControlId, usize>> = RefCell::new(HashMap::new());
}

const ROWS: usize = 40;

fn height(index: usize) -> f32 {
    60.0 + (index % 7) as f32 * 25.0
}

fn host(strategy: MeasuringStrategy, recycling: RecyclingTemplate) -> Headless<App> {
    BOUND.with(|b| b.borrow_mut().clear());
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let list = SkiaLayout::column().spacing(0).fill_x().measure_items_strategy(strategy).recycling_template(recycling).assign(&mut app.list).items(
            |_: &App| ROWS,
            || {
                let mut row = Handle::default();
                (SkiaShape::new().fill_x().height_request(72).background_color(Color::from_rgb(40, 90, 200)).assign(&mut row), row)
            },
            |row: &Handle<SkiaShape>, _: &App, index, cx| {
                BOUND.with(|b| b.borrow_mut().insert((*row).into(), index));
                if let Some(mut r) = cx.get_mut(*row) {
                    r.set_height_request(height(index));
                }
            },
        );
        SkiaScroll::new().fill().track_index_position(RelativePositionType::End).assign(&mut app.scroll).content(list)
    });
    Headless::new(ui, 400, 700, 1.0)
}

fn settle(h: &mut Headless<App>, done: impl Fn(&Headless<App>) -> bool) {
    for _ in 0..600 {
        if done(h) {
            return;
        }
        if h.ui.layout_due() {
            h.layout_tick_after(16.0);
        }
        h.frame_after(16.0);
    }
}

fn content(h: &Headless<App>) -> f32 {
    h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().content_size().height
}

fn check(strategy: MeasuringStrategy, recycling: RecyclingTemplate, extra: f32) {
    let mut h = host(strategy, recycling);
    let full: f32 = (0..ROWS).map(height).sum();
    settle(&mut h, |h| (content(h) - full).abs() < 1.0);
    let before = content(&h);
    assert!((before - full).abs() < 1.0, "every row measured first: {before} vs {full}");
    // Item 3 is on screen; its row grows (or shrinks).
    let row = BOUND.with(|b| b.borrow().iter().find(|(_, i)| **i == 3).map(|(id, _)| *id)).expect("row of item 3");
    let new_height = height(3) + extra;
    h.ui.tree.find_mut::<SkiaShape>(row).unwrap().set_height_request(new_height as i32);
    settle(&mut h, |h| (content(h) - before - extra).abs() < 1.0);
    assert!((content(&h) - before - extra).abs() < 1.0, "{strategy:?} {recycling:?} {extra}: the list follows its row: {} vs {}", content(&h), before + extra);
    // To the end: the true end is reached.
    for _ in 0..40 {
        h.wheel(200.0, 350.0, -2000.0);
        h.frame_after(16.0);
    }
    settle(&mut h, |h| !h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().is_scrolling());
    let scroll = h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap();
    let last = scroll.visible_items().map(|v| v.1);
    let offset = scroll.viewport_offset_y();
    assert_eq!(last, Some(ROWS - 1), "{strategy:?} {recycling:?} {extra}: the last row is reached");
    assert!((offset.abs() - (before + extra - 700.0)).abs() < 1.0, "{strategy:?} {recycling:?} {extra}: scrolled to the true end: offset {offset}, content {}", before + extra);
}

#[test]
fn measure_visible_list_follows_a_row_that_grows() {
    check(MeasuringStrategy::MeasureVisible, RecyclingTemplate::Enabled, 300.0);
}

#[test]
fn measure_visible_list_follows_a_row_that_shrinks() {
    check(MeasuringStrategy::MeasureVisible, RecyclingTemplate::Enabled, -40.0);
}

#[test]
fn measure_visible_list_without_recycling_follows_its_row() {
    check(MeasuringStrategy::MeasureVisible, RecyclingTemplate::Disabled, 300.0);
}

#[test]
fn measure_all_list_follows_its_row() {
    check(MeasuringStrategy::MeasureAll, RecyclingTemplate::Enabled, 300.0);
}
