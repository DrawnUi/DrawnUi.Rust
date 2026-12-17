//! A snapshot the rate limit skipped is rebuilt once the limit allows, with no further input
//! (drawnui-cross 6dh): after Back the screen reader reads the page now shown, not the one that left.

use drawnui::App as _;
use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App;

fn label(text: &'static str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).accessibility_role(Aria::HEADING)
}

#[test]
fn back_with_no_input_rebuilds_the_skipped_snapshot() {
    let ui = Ui::new(App, |_: &mut App| {
        SkiaShell::new().route("page", |_: &mut App, _| SkiaLayout::column().children((label("Page text"),))).root(SkiaLayout::column().children((label("Catalog"),)))
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.ui.set_history_enabled(true);
    host.ui.location("#/page", None);
    host.settle();
    let read = |h: &Headless<App>| h.ui.accessibility_nodes().iter().map(|n| n.label.clone()).collect::<Vec<_>>().join("|");
    assert!(read(&host).contains("Page text"), "{}", read(&host));
    // Back inside the rate limit: the next frame skips the snapshot.
    host.ui.location("", Some(0));
    host.frame_after(16.0);
    assert!(read(&host).contains("Page text"), "the snapshot was not skipped: {}", read(&host));
    assert!(host.ui.wake_at().is_some(), "no frame asked for the skipped snapshot");
    // No input from here: only the frames the app itself asks for.
    host.settle();
    assert!(read(&host).contains("Catalog") && !read(&host).contains("Page text"), "{}", read(&host));
}
