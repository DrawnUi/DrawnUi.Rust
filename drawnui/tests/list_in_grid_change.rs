//! A list in a SkiaGrid: items_changed on a row on screen leaves the rows on screen where they are,
//! whether the row keeps its height or takes another one (DrawnUi.Net). The grid's Auto column
//! measures the list at an unbounded width first; the row sizes of the real width come back after.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    rows: Vec<u32>,
    list: Handle<SkiaLayout>,
    scroll: Handle<SkiaScroll>,
    how: MeasuringStrategy,
    /// The row the button changes, and its new id (odd ids are 72 tall, even 52).
    change: (usize, u32),
}

fn row() -> (Build<SkiaLayout>, Handle<SkiaLayout>) {
    let mut h = Handle::default();
    (SkiaLayer::new().fill_x().accessibility_role(Aria::OPTION).assign(&mut h), h)
}

fn bind(h: &Handle<SkiaLayout>, a: &App, i: usize, cx: &mut Cx) {
    let id = a.rows[i];
    if let Some(mut m) = cx.get_mut(*h) {
        m.set_height_request(if id % 2 == 1 { 72 } else { 52 });
        m.set_accessibility_label(id.to_string());
    }
}

fn host(how: MeasuringStrategy, change: (usize, u32)) -> Headless<App> {
    let ui = Ui::new(App { how, change, ..Default::default() }, |a: &mut App| {
        a.rows = (100..200).collect();
        let list = SkiaStack::new().fill_x().spacing(4).measure_items_strategy(a.how).items(|a: &App| a.rows.len(), row, bind).assign(&mut a.list);
        let button = SkiaButton::new("Change").fill_x().on_tapped(|_m, a: &mut App, cx| {
            let (i, id) = a.change;
            a.rows[i] = id;
            cx.items_changed(a.list, i);
        });
        SkiaGrid::new().fill().row_definitions("44,*").children((button, SkiaScroll::new().fill().row(1).content(list).assign(&mut a.scroll)))
    });
    let mut h = Headless::new(ui, 390, 500, 1.0);
    h.ui.set_accessibility_enabled(true);
    h.settle();
    h
}

/// The labels of the rows on screen, top first, with their tops.
fn shown(h: &Headless<App>) -> Vec<(String, i32)> {
    let mut rows: Vec<_> = h.ui.accessibility_nodes().iter().filter(|n| n.role == "option" && n.rect.bottom > 45.0).map(|n| (n.label.to_string(), n.rect.top.round() as i32)).collect();
    rows.sort_by_key(|r| r.1);
    rows
}

fn y(h: &Headless<App>) -> f32 {
    h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().viewport_offset_y()
}

fn scrolled_then_changed(how: MeasuringStrategy, change: (usize, u32)) -> (Vec<(String, i32)>, Vec<(String, i32)>, f32, f32) {
    let mut h = host(how, change);
    for _ in 0..10 {
        h.wheel(195.0, 300.0, -0.5);
        h.settle();
    }
    let (before, y0) = (shown(&h), y(&h));
    h.tap(195.0, 22.0);
    h.settle();
    (before, shown(&h), y0, y(&h))
}

#[test]
fn a_visible_row_changed_to_the_same_height_leaves_the_list() {
    for how in [MeasuringStrategy::MeasureAll, MeasuringStrategy::MeasureFirst, MeasuringStrategy::MeasureVisible] {
        let mut h = host(how, (0, 0));
        for _ in 0..10 {
            h.wheel(195.0, 300.0, -0.5);
            h.settle();
        }
        let first = shown(&h)[1].0.parse::<usize>().unwrap() - 100;
        drop(h);
        // The second row on screen gets another id of the same height.
        let (before, after, y0, y1) = scrolled_then_changed(how, (first, 100 + first as u32 + 2));
        assert_eq!(y1, y0, "{how:?}: the scroll moved");
        assert_eq!(before.iter().map(|r| r.1).collect::<Vec<_>>(), after.iter().map(|r| r.1).collect::<Vec<_>>(), "{how:?}");
    }
}

#[test]
fn a_visible_row_that_changes_height_keeps_the_rows_above() {
    for how in [MeasuringStrategy::MeasureAll, MeasuringStrategy::MeasureVisible] {
        let mut h = host(how, (0, 0));
        for _ in 0..10 {
            h.wheel(195.0, 300.0, -0.5);
            h.settle();
        }
        let second = shown(&h)[1].0.parse::<usize>().unwrap() - 100;
        drop(h);
        let (before, after, y0, y1) = scrolled_then_changed(how, (second, 100 + second as u32 + 1));
        assert_eq!(y1, y0, "{how:?}: the scroll moved");
        // The rows down to the changed one stay; the changed one takes its new height.
        assert_eq!((&before[0], before[1].1), (&after[0], after[1].1), "{how:?}");
    }
}
