//! The recommended checkbox row: a row whose tap flips the box, holding a normal checkbox (with
//! its own accessibility label) and a label. A tap on the box or on the word, or Space on the
//! focused box, flips it once; the row is no Tab stop of its own.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::ControlId;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    check: Handle<SkiaCheckbox>,
    word: Handle<SkiaLabel>,
    row_taps: u32,
    toggles: u32,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::column().fill().padding(20).children(
            SkiaLayout::row()
                .spacing(12)
                .on_tapped(|_me, app: &mut App, cx| {
                    app.row_taps += 1;
                    if let Some(mut c) = cx.find_mut::<SkiaToggle>(ControlId::from(app.check)) {
                        let on = c.p.is_toggled;
                        c.set_is_toggled(!on);
                    }
                })
                .children((
                    SkiaCheckbox::new()
                        .width_request(30)
                        .height_request(30)
                        .accessibility_label("Remember me")
                        .on_toggled(|_me, app: &mut App, _cx, _on| app.toggles += 1)
                        .assign(&mut app.check),
                    SkiaLabel::new("Remember me").font_size(20).assign(&mut app.word),
                )),
        )
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 200, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.ui.set_keyboard_navigation(true);
    host.settle();
    host
}

fn on(host: &Headless<App>) -> bool {
    host.ui.tree.find::<SkiaToggle>(ControlId::from(host.ui.state.check)).unwrap().p.is_toggled
}

fn tap_on<T: 'static>(host: &mut Headless<App>, id: Handle<T>) {
    let r = host.rect(id);
    host.tap(r.center_x(), r.center_y());
    host.settle();
}

#[test]
fn a_tap_on_the_box_flips_it_once_and_the_row_does_not_run() {
    let mut host = host();
    let check = host.ui.state.check;
    tap_on(&mut host, check);
    assert!(on(&host));
    assert_eq!((host.ui.state.toggles, host.ui.state.row_taps), (1, 0));
}

#[test]
fn a_tap_on_the_word_flips_it_once() {
    let mut host = host();
    let word = host.ui.state.word;
    tap_on(&mut host, word);
    assert!(on(&host));
    assert_eq!((host.ui.state.toggles, host.ui.state.row_taps), (1, 1));
}

#[test]
fn space_on_the_focused_box_flips_it_once_and_the_row_is_one_tab_stop() {
    let mut host = host();
    let mut stops = Vec::new();
    for _ in 0..3 {
        host.press_key("Tab");
        host.settle();
        stops.push(host.ui.accessibility_focused());
    }
    let check = ControlId::from(host.ui.state.check);
    // The box is the only stop; Tab past it leaves the canvas (None), the next one comes back.
    assert_eq!(stops, vec![Some(check), None, Some(check)], "box {check:?}");
    host.press_key("Space");
    host.settle();
    assert!(on(&host));
    assert_eq!((host.ui.state.toggles, host.ui.state.row_taps), (1, 0));
}
