//! A MeasureVisible list binds the rows ahead of its viewport and makes their caches before they
//! show (DrawnUI UsePreparedViews; Flutter cacheExtent): a row comes on screen without a bind or a
//! cache record in the frame it enters.

use std::cell::Cell;
use std::rc::Rc;

use drawnui::controls::layout::{MeasuringStrategy, RecyclingTemplate};
use drawnui::prelude::*;
use drawnui::testing::Headless;

const VIEW: i32 = 400;

#[derive(Default)]
struct App {
    colors: Vec<Color>,
    scroll: Handle<SkiaScroll>,
    list: Handle<SkiaLayout>,
    binds: Rc<Cell<u32>>,
    bound: Rc<std::cell::RefCell<Vec<usize>>>,
}

struct Row {
    shape: Handle<SkiaShape>,
}

fn height(index: usize) -> f32 {
    30.0 + (index * 37 % 50) as f32
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    app.colors = (0..1_000).map(|i| Color::from_rgb((i * 53 % 256) as u8, (i * 97 % 256) as u8, 128)).collect();
    let binds = app.binds.clone();
    let bound = app.bound.clone();
    SkiaLayout::new().fill().children((SkiaScroll::new().width_request(200).height_request(VIEW).assign(&mut app.scroll).content(
        SkiaLayout::column()
            .spacing(2)
            .measure_items_strategy(MeasuringStrategy::MeasureVisible)
            .recycling_template(RecyclingTemplate::Enabled)
            .assign(&mut app.list)
            .items(
                |app: &App| app.colors.len(),
                || {
                    let mut shape = Handle::default();
                    (SkiaShape::new().fill_x().use_cache(CacheType::Image).assign(&mut shape), Row { shape })
                },
                move |row: &Row, app: &App, index, cx| {
                    binds.set(binds.get() + 1);
                    bound.borrow_mut().push(index);
                    if let Some(mut s) = cx.get_mut(row.shape) {
                        s.set_background_color(Some(app.colors[index]));
                        s.set_height_request(height(index));
                    }
                },
            ),
    ),))
}

fn host() -> Headless<App> {
    let mut host = Headless::new(Ui::new(App::default(), build).background(Color::BLACK), 300, 500, 1.0);
    host.settle();
    host
}

/// The cell node of item `index` and whether it is inside the viewport.
fn cell(host: &Headless<App>, index: usize) -> Option<(ControlId, bool)> {
    let tree = &host.ui.tree;
    let scroll = tree.base(host.ui.state.scroll)?;
    let view = scroll.rect;
    tree.children(host.ui.state.list).iter().find_map(|c| {
        let b = tree.base(*c)?;
        (b.p.is_visible && b.context_index == Some(index)).then(|| {
            let top = b.rect.top + scroll.content_offset.y;
            (*c, top + b.rect.height() > view.top && top < view.bottom)
        })
    })
}

fn last_on_screen(host: &Headless<App>) -> usize {
    host.ui.tree.find::<SkiaLayout>(host.ui.state.list).and_then(|l| l.visible_items()).unwrap().1
}

#[test]
fn rows_ahead_have_their_cell_and_cache_before_they_show() {
    let mut host = host();
    let next = last_on_screen(&host) + 1;
    // At rest a quarter screen below is bound ahead: the next row has a cell, out of view, with
    // its cache made.
    let (id, inside) = cell(&host, next).expect("the next row is bound ahead");
    assert!(!inside);
    assert_eq!(host.cache_records(id), 1, "its cache was made ahead");
    let binds = host.ui.state.binds.get();
    // It comes on screen: no bind, no record.
    let scroll = host.ui.state.scroll;
    let mut y = 0.0;
    while last_on_screen(&host) < next {
        y += 10.0;
        host.ui.tree.cx().scroll_to(scroll, 0.0, -y, 0);
        host.frame();
    }
    assert_eq!(cell(&host, next).unwrap().0, id, "the same cell shows it");
    assert_eq!(host.cache_records(id), 1, "not recorded again when it shows");
    assert!(host.ui.state.binds.get() <= binds + 2, "rows entering were bound ahead");
}

#[test]
fn a_row_bound_ahead_whose_item_changes_is_bound_and_recorded_again() {
    let mut host = host();
    let next = last_on_screen(&host) + 1;
    let (id, _) = cell(&host, next).unwrap();
    assert_eq!(host.cache_records(id), 1);
    let binds = host.ui.state.binds.get();
    host.ui.state.colors[next] = Color::WHITE;
    let list = host.ui.state.list;
    host.ui.tree.cx().items_changed(list, next);
    host.settle();
    assert_eq!(host.ui.state.binds.get(), binds + 1, "bound again");
    let (id, _) = cell(&host, next).unwrap();
    assert_eq!(host.cache_records(id), 2, "its cache made again, ahead");
}

#[test]
fn a_jump_into_rows_not_measured_yet_shows_them_and_keeps_few_cells() {
    let mut host = host();
    let scroll = host.ui.state.scroll;
    host.ui.tree.cx().scroll_to_index(scroll, 700, RelativePositionType::Start, 0);
    host.settle();
    let (first, last) = host.ui.tree.find::<SkiaLayout>(host.ui.state.list).and_then(|l| l.visible_items()).unwrap();
    assert_eq!(first, 700);
    // The rows on screen show their own items.
    let (_, inside) = cell(&host, 700).unwrap();
    assert!(inside);
    let r = host.rect(scroll);
    assert_eq!(host.pixel(r.left as i32 + 10, r.top as i32 + 5), host.ui.state.colors[700]);
    // Cells: the rows on screen and at most a screen around them, nothing left from row 0.
    let cells = host.ui.tree.children(host.ui.state.list).len();
    assert!(cells <= (last - first + 1) * 3 + 2, "{cells} cells for rows {first}..{last}");
    assert!(cell(&host, 0).is_none());
}

#[test]
fn turning_back_binds_nothing_again() {
    let mut host = host();
    let scroll = host.ui.state.scroll;
    for y in (0..=20).map(|i| i as f32 * 15.0) {
        host.ui.tree.cx().scroll_to(scroll, 0.0, -y, 0);
        host.frame();
    }
    host.settle();
    assert!(host.ui.tree.base(scroll).unwrap().content_offset.y <= -299.0, "it scrolled");
    let binds = host.ui.state.binds.get();
    // Back up by a third of a screen: the rows that come back still have their cells.
    host.ui.state.bound.borrow_mut().clear();
    host.ui.tree.cx().scroll_to(scroll, 0.0, -(300.0 - 130.0), 0);
    host.frame();
    assert_eq!(host.ui.state.binds.get(), binds, "bound: {:?}, on screen {:?}", host.ui.state.bound.borrow(), host.ui.tree.find::<SkiaLayout>(host.ui.state.list).and_then(|l| l.visible_items()));
}
