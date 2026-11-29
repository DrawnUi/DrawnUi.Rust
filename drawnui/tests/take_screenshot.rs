//! `Cx::take_screenshot` (DrawnUI TakeScreenShot): the next drawn frame's pixels go to the app,
//! once per request, and encode to a PNG.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    shots: Vec<Screenshot>,
}

#[test]
fn the_next_frame_is_handed_to_the_app_once() {
    let ui = Ui::new(App::default(), |_| {
        SkiaLayout::new().fill().children((SkiaShape::new().width_request(20).height_request(10).background_color(Color::RED),))
    })
    .background(Color::BLUE);
    let mut host = Headless::new(ui, 40, 30, 2.0);
    host.settle();
    host.ui.tree.cx().take_screenshot(|app: &mut App, shot, _cx| app.shots.push(shot));
    host.frame();
    host.frame();
    assert_eq!(host.ui.state.shots.len(), 1, "one request, one picture");
    let shot = &host.ui.state.shots[0];
    assert_eq!((shot.width, shot.height), (40, 30), "the canvas in pixels");
    let at = |x: usize, y: usize| &shot.rgba[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
    assert_eq!(at(5, 5), [255, 0, 0, 255], "the red shape, 40 x 20 px at scale 2");
    assert_eq!(at(39, 29), [0, 0, 255, 255], "the blue background");
    let png = shot.encode_png().expect("png");
    assert_eq!(&png[1..4], b"PNG");
}
