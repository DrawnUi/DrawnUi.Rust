//! SkiaSvg as DrawnUi.Net 8921fe3b4: an emptied source shows nothing, and a file that arrives
//! after the source was emptied is not shown.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const SQUARE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="red"/></svg>"#;

#[derive(Default)]
struct App {
    svg: Handle<SkiaSvg>,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| SkiaLayout::new().fill().children((SkiaSvg::new("square.svg").width_request(40).height_request(40).assign(&mut app.svg),)));
    let mut host = Headless::new(ui, 100, 100, 1.0);
    host.settle();
    host
}

fn shows(host: &Headless<App>) -> bool {
    host.ui.tree.find::<SkiaSvg>(host.ui.state.svg).unwrap().intrinsic_size().width > 0.0
}

#[test]
fn an_emptied_source_removes_the_picture() {
    let mut h = host();
    h.deliver_assets(|_| Some(SQUARE.as_bytes().to_vec()));
    h.settle();
    assert!(shows(&h));
    let svg = h.ui.state.svg;
    h.ui.tree.get_mut(svg).unwrap().set_source(String::new());
    h.settle();
    assert!(!shows(&h));
    h.ui.tree.get_mut(svg).unwrap().set_source("square.svg".to_owned());
    h.settle();
    h.deliver_assets(|_| Some(SQUARE.as_bytes().to_vec()));
    h.settle();
    assert!(shows(&h), "the same file again");
}

#[test]
fn a_file_that_arrives_after_the_source_was_emptied_is_not_shown() {
    let mut h = host();
    let svg = h.ui.state.svg;
    h.ui.tree.get_mut(svg).unwrap().set_source(String::new());
    h.settle();
    h.deliver_assets(|_| Some(SQUARE.as_bytes().to_vec()));
    h.settle();
    assert!(!shows(&h));
}
