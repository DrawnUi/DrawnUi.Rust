//! A focused button at the end of a scroll hides or leaves the screen: the focus never goes to a
//! list group that holds nothing to focus, and nothing scrolls (DrawnUi.Net NextStopAfter: the
//! focus is empty when the button hid, and stays on it when it only left the screen).

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    n: usize,
    gone: bool,
    hide: bool,
    grow: bool,
    scroll: Handle<SkiaScroll>,
    more: Handle<SkiaButton>,
}

fn row() -> (Build<SkiaLabel>, Handle<SkiaLabel>) {
    let mut h = Handle::default();
    (SkiaLabel::new("").height_request(56).assign(&mut h), h)
}

fn bind(h: &Handle<SkiaLabel>, _a: &App, i: usize, cx: &mut Cx) {
    if let Some(mut m) = cx.get_mut(*h) {
        m.set_text(format!("Row {i}"));
    }
}

fn build(a: &mut App) -> Build<SkiaLayout> {
    a.n = 40;
    let rows = SkiaStack::new().spacing(2).items(|a: &App| a.n, row, bind).accessibility_role(Aria::LIST).accessibility_label("Rows");
    let more = SkiaButton::new("More")
        .height_request(44)
        .accessibility_role(Aria::BUTTON)
        .assign(&mut a.more)
        .observe(|m, a: &App| m.set_is_visible(!a.gone))
        .on_tapped(|_m, a: &mut App, _cx| {
            a.gone = a.hide;
            if a.grow {
                a.n += 40;
            }
        });
    SkiaLayer::new().fill().children(SkiaScroll::new().fill().content(SkiaStack::new().spacing(0).children((rows, more))).assign(&mut a.scroll))
}

fn run(hide: bool, grow: bool) -> (Option<ControlId>, f32, f32, Handle<SkiaButton>) {
    let mut h = Headless::new(Ui::new(App { hide, grow, ..Default::default() }, build).font_bytes("Default", FONT), 390, 620, 1.0);
    h.ui.set_accessibility_enabled(true);
    h.ui.set_keyboard_navigation(true);
    h.settle();
    for _ in 0..30 {
        h.wheel(195.0, 300.0, -2.0);
        h.settle();
    }
    let more = h.ui.state.more;
    for _ in 0..4 {
        if h.ui.accessibility_focused() == Some(more.into()) {
            break;
        }
        h.press_key("Tab");
        h.settle();
    }
    assert_eq!(h.ui.accessibility_focused(), Some(more.into()));
    let y = |h: &Headless<App>| h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().viewport_offset_y();
    let before = y(&h);
    h.press_key("Enter");
    h.settle();
    (h.ui.accessibility_focused(), before, y(&h), more)
}

#[test]
fn a_hidden_button_leaves_no_focus_and_the_list_stays() {
    let (focus, before, after, _) = run(true, false);
    assert_eq!(focus, None);
    // The content lost the button's height: the end of the list, not its start.
    assert!((after - before).abs() <= 44.5, "{before} -> {after}");
}

#[test]
fn a_button_pushed_off_screen_keeps_the_focus_and_the_list_stays() {
    let (focus, before, after, more) = run(false, true);
    assert_eq!(focus, Some(more.into()));
    assert_eq!(before, after);
}
