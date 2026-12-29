//! Back in a SkiaShell with the keyboard returns the focus to the control that opened the page, as
//! a closed popup window returns it, and the list under it stays where it was. A focus the app sets
//! itself wins.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    shell: Handle<SkiaShell>,
    scroll: Handle<SkiaScroll>,
    rows: Vec<Handle<SkiaButton>>,
    other: Handle<SkiaButton>,
    app_focus: bool,
}

fn host(app_focus: bool) -> Headless<App> {
    let ui = Ui::new(App { app_focus, ..Default::default() }, |a: &mut App| {
        a.rows = vec![Handle::default(); 30];
        let rows: Vec<_> = (0..30)
            .map(|i| SkiaButton::new(format!("Trip {i}")).fill_x().height_request(56).on_tapped(|_m, a: &mut App, cx| cx.go_to(a.shell, "trip", true)).assign(&mut a.rows[i]))
            .collect();
        SkiaShell::new()
            .show_nav_bar(false)
            .fill()
            .assign(&mut a.shell)
            .root(SkiaLayout::column().fill().children((
                SkiaButton::new("Other").height_request(40).assign(&mut a.other),
                SkiaScroll::new().fill().assign(&mut a.scroll).content(SkiaLayout::column().spacing(8).children(rows)),
            )))
            .route("trip", |_a: &mut App, _| SkiaLayout::column().children((SkiaButton::new("Back to trips").on_tapped(|_m, a: &mut App, cx| cx.go_back(a.shell, true)),)))
            .on_navigated(|_m, a: &mut App, cx, e| {
                if a.app_focus && e.source == NavigationSource::Pop {
                    cx.set_accessibility_focus(a.other);
                }
            })
    })
    .font_bytes("Default", FONT)
    .default_accessibility_role::<SkiaButton>(Aria::BUTTON);
    let mut h = Headless::new(ui, 390, 600, 1.0);
    h.ui.set_accessibility_enabled(true);
    h.ui.set_keyboard_navigation(true);
    h.settle();
    h
}

fn y(h: &Headless<App>) -> f32 {
    h.ui.tree.find::<SkiaScroll>(h.ui.state.scroll).unwrap().viewport_offset_y()
}

/// Tab to "Trip 12", Enter opens the page, the keyboard on its Back button, Enter goes back.
fn open_and_back(h: &mut Headless<App>) -> f32 {
    let row = h.ui.state.rows[12];
    for _ in 0..20 {
        if h.ui.accessibility_focused() == Some(row.into()) {
            break;
        }
        h.press_key("Tab");
        h.settle();
    }
    assert_eq!(h.ui.accessibility_focused(), Some(row.into()));
    let before = y(h);
    h.press_key("Enter");
    h.settle();
    let back = h.ui.accessibility_nodes().iter().find(|n| n.label == "Back to trips").map(|n| n.id).expect("the page is read");
    h.ui.accessibility_focus(back, true);
    h.settle();
    h.press_key("Enter");
    h.settle();
    before
}

#[test]
fn back_returns_the_focus_to_the_opener_and_the_list_stays() {
    let mut h = host(false);
    let before = open_and_back(&mut h);
    assert_eq!(h.ui.accessibility_focused(), Some(h.ui.state.rows[12].into()));
    assert_eq!(y(&h), before);
}

#[test]
fn a_focus_the_app_sets_wins() {
    let mut h = host(true);
    open_and_back(&mut h);
    assert_eq!(h.ui.accessibility_focused(), Some(h.ui.state.other.into()));
}
