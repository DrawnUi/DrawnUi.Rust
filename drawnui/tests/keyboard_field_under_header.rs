//! A field in a scroll under a page header, with little room left above the keyboard (a phone in
//! landscape): only the gap gives way. The field's bottom never goes behind the keyboard; while
//! the field fits, its top never goes under the header.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    field: Handle<SkiaEditor>,
}

/// 400 x 400 points at scale 2: a 100 point header (200 px), then the scroll; the field 200
/// points down in it, `height` points tall.
fn scene(height: f32, multiline: bool) -> Headless<App> {
    let build = move |app: &mut App| {
        SkiaLayout::column().fill().spacing(0).children((
            SkiaLayout::new().fill_x().height_request(100).background_color(Color::new(0xFF202020)),
            SkiaScroll::new().fill().adapt_to_keyboard_auto(true).adapt_to_keyboard_gap(16).assign(&mut app.scroll).content(SkiaLayout::column().fill_x().spacing(0).children((
                SkiaLayout::new().fill_x().height_request(200),
                SkiaEditor::new().fill_x().height_request(height).font_size(16).max_lines(if multiline { -1 } else { 1 }).text("one\ntwo\nthree\nfour").assign(&mut app.field),
                SkiaLayout::new().fill_x().height_request(600),
            ))),
        ))
    };
    let ui = Ui::new(App::default(), build).font_bytes("FontText", FONT).background(Color::BLACK);
    let mut host = Headless::new(ui, 800, 800, 2.0);
    host.settle();
    host
}

fn settle(host: &mut Headless<App>) {
    for _ in 0..30 {
        host.frame_after(16.0);
    }
}

/// Focus the field, open the keyboard down to `keyboard` px; the field's top and bottom on screen, px.
fn follow(host: &mut Headless<App>, keyboard: f32) -> (f32, f32) {
    let (scroll, field) = (host.ui.state.scroll, host.ui.state.field);
    host.ui.focus(Some(field.id()));
    settle(host);
    host.ui.keyboard_cover(0.0, keyboard);
    settle(host);
    let offset = host.ui.tree.find::<SkiaScroll>(scroll).unwrap().viewport_offset_y() * 2.0;
    let r = host.rect(field);
    (r.top + offset, r.bottom + offset)
}

#[test]
fn a_field_that_fits_only_without_its_whole_gap_stops_at_the_viewport_top() {
    // Viewport from 200 px, keyboard at 310: 110 px of room, the field 88 px, the gap 32 px.
    let (top, bottom) = follow(&mut scene(44.0, false), 310.0);
    assert!((top - 200.0).abs() < 2.0 && bottom < 310.0, "top level with the viewport, bottom above the keyboard: {top}..{bottom}");
}

#[test]
fn a_tall_editor_keeps_its_caret_line_above_the_keyboard() {
    // A multi-line editor of 160 px, caret at the end of its text, in 100 px of room.
    let (top, bottom) = follow(&mut scene(80.0, true), 300.0);
    assert!((bottom - 300.0).abs() < 2.0, "the bottom (caret line) sits on the keyboard's top, the top is cut: {top}..{bottom}");
}
