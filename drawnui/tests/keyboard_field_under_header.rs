//! A field in a scroll under a page header, with less room left above the keyboard than the field
//! and its gap need (a phone in landscape): the follow step stops with the field's top at the top
//! of the scroll's viewport, never under the header.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    field: Handle<SkiaEditor>,
}

/// 400 x 400 points at scale 2: a 100 point header, then the scroll; the field 300 points down.
fn scene() -> Headless<App> {
    let build = |app: &mut App| {
        SkiaLayout::column().fill().spacing(0).children((
            SkiaLayout::new().fill_x().height_request(100).background_color(Color::new(0xFF202020)),
            SkiaScroll::new().fill().adapt_to_keyboard_auto(true).adapt_to_keyboard_gap(16).assign(&mut app.scroll).content(SkiaLayout::column().fill_x().spacing(0).children((
                SkiaLayout::new().fill_x().height_request(200),
                SkiaEditor::new().fill_x().height_request(44).font_size(16).assign(&mut app.field),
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

#[test]
fn the_field_stops_at_the_top_of_its_viewport() {
    let mut host = scene();
    let (scroll, field) = (host.ui.state.scroll, host.ui.state.field);
    host.ui.focus(Some(field.id()));
    settle(&mut host);
    // The viewport starts at 200 px; the keyboard leaves it 70 px, the field is 88 px tall.
    host.ui.keyboard_cover(0.0, 270.0);
    settle(&mut host);
    let offset = host.ui.tree.find::<SkiaScroll>(scroll).unwrap().viewport_offset_y() * 2.0;
    let top = host.rect(field).top + offset;
    assert!((top - 200.0).abs() < 2.0, "the field's top sits at the viewport's top (200 px), not under the header: {top}");
}
