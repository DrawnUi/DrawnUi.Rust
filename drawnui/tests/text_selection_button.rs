//! A selectable label keeps its text selection when a button is pressed (a "Copy" button reads it),
//! as DrawnUi.Net; a click on empty space still drops it.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::PointerKind;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    label: Handle<SkiaLabel>,
    button: Handle<SkiaButton>,
    tapped: u32,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |a: &mut App| {
        SkiaLayout::column().fill().padding(20).spacing(16).children((
            SkiaLabel::new("NX74QK").font_size(32).accessibility_text_selectable(true).assign(&mut a.label),
            SkiaButton::new("Copy reference").width_request(180).height_request(46).assign(&mut a.button).on_tapped(|_m, a: &mut App, _| a.tapped += 1),
        ))
    })
    .font_bytes("Default", FONT)
    .background(Color::WHITE);
    let mut h = Headless::new(ui, 390, 400, 1.0);
    h.settle();
    h
}

fn selected(h: &Headless<App>) -> String {
    h.ui.tree.find::<SkiaLabel>(h.ui.state.label).unwrap().selected_text()
}

fn click(h: &mut Headless<App>, x: f32, y: f32) {
    let t = h.time_ms();
    h.ui.pointer(PointerKind::Down, x, y, t);
    h.frame_after(16.0);
    let t = h.time_ms();
    h.ui.pointer(PointerKind::Up, x, y, t);
    h.settle();
}

fn select_all(h: &mut Headless<App>) {
    let l = h.rect(h.ui.state.label);
    h.pan((l.left + 1.0, l.center_y()), (l.right + 6.0, l.center_y()), 200.0, 8);
    assert_eq!(selected(h), "NX74QK");
}

#[test]
fn a_button_press_keeps_the_selection() {
    let mut h = host();
    select_all(&mut h);
    let b = h.rect(h.ui.state.button);
    click(&mut h, b.center_x(), b.center_y());
    assert_eq!(h.ui.state.tapped, 1);
    assert_eq!(selected(&h), "NX74QK");
}

#[test]
fn a_click_on_empty_space_drops_the_selection() {
    let mut h = host();
    select_all(&mut h);
    click(&mut h, 380.0, 380.0);
    assert_eq!(selected(&h), "");
}
