//! Cx::ensure_visible scrolls a control into view, just far enough, with 8 points to spare
//! (DrawnUI SkiaScroll.EnsureVisible); a control already on screen does not move the scroll.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    rows: Vec<Handle<SkiaLayout>>,
    show: usize,
}

/// A 40-point button that shows row `show`, over a 200-point scroll of 20 rows of 50.
fn host(show: usize) -> Headless<App> {
    let ui = Ui::new(App { show, ..Default::default() }, |a: &mut App| {
        a.rows = vec![Handle::default(); 20];
        let rows: Vec<_> = (0..20).map(|i| SkiaLayout::new().fill_x().height_request(50).assign(&mut a.rows[i])).collect();
        SkiaLayout::column().spacing(0).fill().children((
            SkiaButton::new("Show").fill_x().height_request(40).on_tapped(|_m, a: &mut App, cx| cx.ensure_visible(a.rows[a.show])),
            SkiaScroll::new().fill_x().height_request(200).assign(&mut a.scroll).content(SkiaLayout::column().spacing(0).fill_x().children(rows)),
        ))
    });
    let mut h = Headless::new(ui, 300, 240, 1.0);
    h.settle();
    h.tap(150.0, 20.0);
    h.settle();
    h
}

fn y(h: &Headless<App>) -> f32 {
    h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().viewport_offset_y()
}

#[test]
fn a_row_below_the_screen_scrolls_in_with_8_points_to_spare() {
    // Row 10 ends 550 into the content; the scroll is 200 tall: 550 - 200 + 8.
    let h = host(10);
    assert!((y(&h) + 358.0).abs() < 0.5, "offset {}", y(&h));
}

#[test]
fn a_row_on_screen_leaves_the_scroll() {
    assert_eq!(y(&host(1)), 0.0);
}
