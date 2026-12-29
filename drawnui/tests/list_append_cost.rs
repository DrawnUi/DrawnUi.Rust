//! An append to a MeasureVisible list costs the same at 1,000 and at 100,000 rows: the row sizes
//! grow by the new rows, the rows already there are not copied or summed again.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use drawnui::prelude::*;
use drawnui::testing::Headless;

struct Counting;
thread_local! {
    static BYTES: Cell<usize> = const { Cell::new(0) };
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = BYTES.try_with(|a| a.set(a.get() + layout.size()));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

#[derive(Default)]
struct App {
    list: Handle<SkiaLayout>,
    rows: usize,
}

/// Bytes allocated by each of 20 appends of 10 rows, sorted.
fn appends(rows: usize) -> Vec<usize> {
    let ui = Ui::new(App { rows, ..App::default() }, |app: &mut App| {
        let list = SkiaLayout::column().spacing(0).fill_x().measure_items_strategy(MeasuringStrategy::MeasureVisible).assign(&mut app.list).items(
            |app: &App| app.rows,
            || {
                let mut row = Handle::default();
                (SkiaShape::new().fill_x().height_request(50).assign(&mut row), row)
            },
            |row: &Handle<SkiaShape>, _: &App, index, cx| {
                if let Some(mut r) = cx.get_mut(*row) {
                    r.set_height_request(30.0 + (index % 7) as f32 * 10.0);
                }
            },
        );
        SkiaScroll::new().fill().content(list)
    });
    let mut host = Headless::new(ui, 400, 800, 1.0);
    for _ in 0..3 {
        host.frame_after(16.0);
    }
    let list = host.ui.state.list;
    let mut bytes: Vec<usize> = (0..20)
        .map(|_| {
            let before = BYTES.with(|a| a.get());
            host.ui.state.rows += 10;
            let n = host.ui.state.rows;
            host.ui.tree.cx().items_inserted(list, n - 10, 10);
            host.frame_after(16.0);
            BYTES.with(|a| a.get()) - before
        })
        .collect();
    bytes.sort();
    bytes
}

#[test]
fn an_append_costs_the_same_at_100_000_rows_as_at_1_000() {
    let (small, large) = (appends(1_000), appends(100_000));
    // The median: a Vec that doubles its room now and then copies once, not on every append.
    let (small, large) = (small[10], large[10]);
    assert!(large <= small + 1024, "an append allocates {large} B at 100,000 rows, {small} B at 1,000");
}
