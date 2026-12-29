//! `is_parent_independent` (DrawnUI IsParentIndependent): a control whose size changes is
//! measured and arranged again on its own, in the box it had; the layout around it stays and only
//! draws again.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    row: Handle<SkiaLayout>,
    label: Handle<SkiaLabel>,
}

type Host = Headless<App>;

/// A row sized by its content: a label, then a 40 point box.
fn scene(independent: bool) -> Host {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let label = SkiaLabel::new("1").font_size(20.0).text_color(Color::WHITE).is_parent_independent(independent).assign(&mut app.label);
        let row = SkiaLayout::row().spacing(0).assign(&mut app.row).children((label, SkiaShape::new().width_request(40).height_request(40)));
        SkiaLayout::new().fill().children((row,))
    });
    let mut host = Headless::new(ui.font_bytes("Default", FONT).background(Color::BLACK), 400, 200, 1.0);
    host.settle();
    host
}

fn widths(host: &Host) -> (f32, f32) {
    let width = |id: ControlId| host.ui.tree.base(id).unwrap().rect.width();
    (width(host.ui.state.row.into()), width(host.ui.state.label.into()))
}

fn set_text(host: &mut Host, text: &str) {
    let id = host.ui.state.label;
    host.ui.tree.get_mut(id).unwrap().set_text(text);
    host.settle();
}

#[test]
fn a_dependent_label_that_grows_widens_its_row() {
    let mut host = scene(false);
    let (row, label) = widths(&host);
    set_text(&mut host, "1234567");
    let (row_after, label_after) = widths(&host);
    assert!(label_after > label, "{label} -> {label_after}");
    assert!(row_after > row, "{row} -> {row_after}");
}

/// A 300 point layer sized by its content's height, holding a label at its start: the layer
/// gives the label its whole width, as the overlay of an FPS label.
fn layer_scene() -> Host {
    let ui = Ui::new(App::default(), |app: &mut App| {
        let label = SkiaLabel::new("1").font_size(20.0).text_color(Color::WHITE).is_parent_independent(true).assign(&mut app.label);
        let layer = SkiaLayout::new().width_request(300).assign(&mut app.row).children((label,));
        SkiaLayout::new().fill().children((layer,))
    });
    let mut host = Headless::new(ui.font_bytes("Default", FONT).background(Color::BLACK), 400, 200, 1.0);
    host.settle();
    host
}

#[test]
fn an_independent_label_is_measured_and_arranged_again_on_its_own() {
    let mut host = layer_scene();
    let layer: ControlId = host.ui.state.row.into();
    let (layer_rect, label) = (host.ui.tree.base(layer).unwrap().rect, widths(&host).1);
    set_text(&mut host, "1234567");
    let label_after = widths(&host).1;
    assert!(label_after > label, "the label was measured again: {label} -> {label_after}");
    assert_eq!(host.ui.tree.base(layer).unwrap().rect, layer_rect);
    // The new text is drawn past the old width.
    let lit = (label as i32 + 2..label_after as i32).filter(|x| (0..30).any(|y| host.pixel(*x, y).r() > 128)).count();
    assert!(lit > 0, "nothing drawn past {label}");
}

/// As DrawnUI: arranged in the box its parent gave it, so a content-sized row keeps the old box.
#[test]
fn an_independent_label_keeps_the_box_its_row_gave_it() {
    let mut host = scene(true);
    let (row, label) = widths(&host);
    set_text(&mut host, "1234567");
    let id = host.ui.state.label;
    assert!(host.ui.tree.base(id).unwrap().measured.width > label, "measured again");
    assert_eq!(widths(&host), (row, label));
}

#[test]
fn the_fps_label_is_parent_independent() {
    let host = Headless::new(Ui::new(App::default(), |_| SkiaLabelFps::new()), 100, 100, 1.0);
    let root = host.ui.tree.root().unwrap();
    assert!(host.ui.tree.base(root).unwrap().p.is_parent_independent);
}
