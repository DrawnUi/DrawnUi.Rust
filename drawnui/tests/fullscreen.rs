//! App-driven fullscreen: `Cx::set_fullscreen` goes to the host after the frame, the host reports
//! every change (asked, or the user's F11 / the browser's Esc) and `on_fullscreen_changed` runs
//! once per change.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    changes: Vec<bool>,
    seen: Vec<bool>,
}

#[test]
fn a_tap_asks_for_fullscreen_and_every_change_is_heard_once() {
    let ui = Ui::new(App::default(), |_| {
        SkiaLayer::new().fill().on_tapped(|_me, _: &mut App, cx| {
            let on = !cx.is_fullscreen();
            cx.set_fullscreen(on);
        })
    })
    .on_fullscreen_changed(|app: &mut App, on, cx| {
        app.changes.push(on);
        app.seen.push(cx.is_fullscreen());
    });
    let mut host = Headless::new(ui, 200, 200, 1.0);
    host.settle();
    assert_eq!(host.take_fullscreen_request(), None);

    host.tap(100.0, 100.0);
    host.settle();
    assert_eq!(host.take_fullscreen_request(), Some(true), "the tap asks the host");
    assert!(host.ui.state.changes.is_empty(), "nothing changes before the host says so");

    host.fullscreen(true);
    host.fullscreen(true); // a resize in fullscreen reports the same state again
    assert_eq!(host.ui.state.changes, [true]);
    assert_eq!(host.ui.state.seen, [true], "is_fullscreen already true in the handler");

    host.fullscreen(false); // the user left with Esc
    assert_eq!(host.ui.state.changes, [true, false]);

    host.tap(100.0, 100.0);
    host.settle();
    assert_eq!(host.take_fullscreen_request(), Some(true), "the next tap asks again");
}
