//! A recycled split stack (slots, not a list) under MeasureFirst: every item takes the size of
//! the first one measured (C# SkiaLayout.ColumnRow firstCell), so items inserted below the screen
//! are neither bound nor measured until they come near it (the rows bound ahead). MeasureAll
//! measures each of them.

use std::cell::Cell;
use std::rc::Rc;

use drawnui::controls::layout::MeasuringStrategy;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    shown: usize,
    grid: Handle<SkiaLayout>,
}

fn binds_for_an_insert(strategy: MeasuringStrategy) -> (u32, f32) {
    let binds = Rc::new(Cell::new(0u32));
    let counted = binds.clone();
    let ui = Ui::new(App { shown: 20, ..Default::default() }, move |app| {
        let counted = counted.clone();
        SkiaScroll::new().fill().content(
            SkiaStack::new()
                .split(2)
                .spacing(10)
                .recycling_template(RecyclingTemplate::Enabled)
                .measure_items_strategy(strategy)
                .assign(&mut app.grid)
                .items(
                    |app: &App| app.shown,
                    || {
                        let mut label = Handle::default();
                        // A fixed height: the rows bound ahead must not depend on the platform's font metrics.
                        let cell = SkiaShape::new().fill_x().height_request(40).padding(8).children(SkiaLabel::new("").fill_x().assign(&mut label));
                        (cell, label)
                    },
                    move |label: &Handle<SkiaLabel>, _: &App, index, cx| {
                        counted.set(counted.get() + 1);
                        if let Some(mut label) = cx.get_mut(*label) {
                            label.set_text(format!("Item {index}"));
                        }
                    },
                ),
        )
    });
    let mut host = Headless::new(ui, 300, 400, 1.0);
    host.settle();
    binds.set(0);
    host.ui.state.shown = 80;
    let grid = host.ui.state.grid;
    host.ui.tree.cx().items_inserted(grid, 20, 60);
    host.settle();
    let height = host.ui.tree.base(grid).unwrap().rect.height();
    (binds.get(), height)
}

#[test]
fn measure_first_inserts_below_the_screen_bind_nothing() {
    let (first, first_height) = binds_for_an_insert(MeasuringStrategy::MeasureFirst);
    let (all, all_height) = binds_for_an_insert(MeasuringStrategy::MeasureAll);
    // Only the items in the rows bound ahead of the screen (their pictures load before they show):
    // a quarter screen below at rest, two rows of two here.
    assert!(first <= 4, "MeasureFirst binds only the items just below the screen: {first} binds");
    assert!(all >= 60, "MeasureAll measures every new item: {all} binds");
    // Same items, same size: the content is as tall either way.
    assert_eq!(first_height, all_height);
}

/// A child of a shown cell that becomes visible after the layout (a cover shown when a picture
/// fails) is laid out and drawn, under MeasureFirst too.
#[test]
fn a_child_shown_later_in_a_shown_cell_is_laid_out() {
    #[derive(Default)]
    struct Cards;
    let covers: Rc<std::cell::RefCell<Vec<Handle<SkiaShape>>>> = Rc::default();
    let bound = covers.clone();
    let ui = Ui::new(Cards, move |_app| {
        let bound = bound.clone();
        SkiaScroll::new().fill().content(
            SkiaStack::new()
                .split(2)
                .spacing(10)
                .recycling_template(RecyclingTemplate::Enabled)
                .measure_items_strategy(MeasuringStrategy::MeasureFirst)
                .items(
                    |_: &Cards| 40,
                    || {
                        let mut cover = Handle::default();
                        let cell = SkiaShape::new().fill_x().height_request(100).children(
                            SkiaLayer::new().fill().children((SkiaShape::new().fill().background_color(Color::RED).is_visible(false).assign(&mut cover),)),
                        );
                        (cell, cover)
                    },
                    move |cover: &Handle<SkiaShape>, _: &Cards, _, _| bound.borrow_mut().push(*cover),
                ),
        )
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 300, 400, 1.0);
    host.settle();
    // The first cell's cover is shown now, after the layout.
    let cover = covers.borrow()[0];
    host.ui.tree.cx().get_mut(cover).unwrap().set_is_visible(true);
    host.settle();
    let rect = host.ui.tree.base(cover).unwrap().rect;
    assert!(rect.width() > 0.0 && rect.height() > 0.0, "the cover is laid out: {rect:?}");
    let (x, y) = (rect.center_x() as i32, rect.center_y() as i32);
    assert_eq!(host.pixel(x, y), Color::RED, "and drawn");
}
