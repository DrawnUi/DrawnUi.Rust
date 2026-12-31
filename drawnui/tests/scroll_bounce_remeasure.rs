//! A list pulled past its edge comes back also when it is measured again on the way: a text beside it
//! changes while it scrolls, rows come or go (C# ScrollBounceRemeasureTests, drawnui-cross 6n-5).

use drawnui::prelude::*;
use drawnui::testing::Headless;

struct App {
    scroll: Handle<SkiaScroll>,
    status: Handle<SkiaLabel>,
    rows: usize,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App { scroll: Handle::default(), status: Handle::default(), rows: 40 }, |app: &mut App| {
        let rows = SkiaLayout::column().spacing(6).fill_x().items(
            |app: &App| app.rows,
            || {
                let mut row = Handle::default();
                (SkiaShape::new().fill_x().height_request(44).background_color(Color::from_rgb(40, 90, 200)).assign(&mut row), row)
            },
            |_: &Handle<SkiaShape>, _: &App, _, _| {},
        );
        let scroll = SkiaScroll::new()
            .fill()
            .on_scrolled(|_, app: &mut App, cx, offset| {
                if let Some(mut status) = cx.get_mut(app.status) {
                    status.set_text(format!("offset {:.1}", offset.y));
                }
            })
            .assign(&mut app.scroll)
            .content(rows);
        SkiaLayout::grid()
            .row_spacing(0)
            .fill()
            .row_definitions(vec![GridLength::Auto, GridLength::Star(1.0)])
            .children((SkiaLabel::new("status").font_size(12).max_lines(1).fill_x().assign(&mut app.status), scroll.row(1)))
    });
    let mut h = Headless::new(ui, 390, 700, 1.0);
    for _ in 0..30 {
        h.frame_after(16.0);
    }
    h
}

fn offset(h: &Headless<App>) -> f32 {
    h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().viewport_offset_y()
}

fn frames(h: &mut Headless<App>, n: usize) {
    for _ in 0..n {
        h.frame_after(16.0);
    }
}

#[test]
fn pulled_past_the_top_it_comes_back() {
    let mut h = host();
    h.pan((200.0, 200.0), (200.0, 420.0), 300.0, 18);
    let pulled = offset(&h);
    assert!(pulled.abs() > 20.0, "pulled to {pulled}");
    frames(&mut h, 200);
    assert!(offset(&h).abs() < 0.5, "back at the top: {}", offset(&h));
}

fn pulled_past_the_bottom(rows_change: i32) {
    let mut h = host();
    for _ in 0..30 {
        h.wheel(200.0, 400.0, -2000.0);
        h.frame_after(16.0);
    }
    frames(&mut h, 60);
    let end = offset(&h);
    h.pan((200.0, 420.0), (200.0, 200.0), 300.0, 18);
    let pulled = offset(&h);
    assert!((pulled - end).abs() > 20.0, "pulled to {pulled}, end {end}");
    frames(&mut h, 3);
    h.ui.state.rows = (40 + rows_change) as usize;
    h.ui.state_changed();
    frames(&mut h, 200);
    // Offsets are negative down the content: the end moves by the rows' 50 points each.
    let new_end = end - rows_change as f32 * 50.0;
    let now = offset(&h);
    if rows_change <= 0 {
        assert!((now - new_end).abs() <= 1.0, "rows {rows_change:+}: comes back to the new end {new_end}, is at {now} (old end {end})");
    } else {
        let (lo, hi) = (new_end, end);
        assert!(now >= lo - 1.0 && now <= hi + 1.0, "rows {rows_change:+}: ends inside the content, between {end} and {new_end}, is at {now}");
    }
}

#[test]
fn pulled_past_the_bottom_it_comes_back() {
    pulled_past_the_bottom(0);
}

#[test]
fn pulled_past_the_bottom_with_fewer_rows_it_comes_back_to_the_new_end() {
    pulled_past_the_bottom(-10);
}

#[test]
fn pulled_past_the_bottom_with_more_rows_it_ends_inside_the_content() {
    pulled_past_the_bottom(10);
}
