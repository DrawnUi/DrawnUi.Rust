//! A radialGradient fill on an <ellipse> paints the gradient, as on a <circle>.

use drawnui::prelude::*;
use drawnui::testing::Headless;

fn svg(shape: &str) -> String {
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><radialGradient id="g" cx="50%" cy="50%" r="50%"><stop offset="0" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></radialGradient></defs>{shape}</svg>"##)
}

fn render(markup: &str) -> Headless<()> {
    let ui = Ui::new((), |_| SkiaLayout::new().fill().children(SkiaSvg::from_string(markup).width_request(100).height_request(100))).background(Color::WHITE);
    let mut host = Headless::new(ui, 100, 100, 1.0);
    host.settle();
    host
}

#[test]
#[ignore = "Skia SVG module: SkSVGEllipse has no object bounding box, so objectBoundingBox gradients on an ellipse paint black"]
fn a_radial_gradient_fills_an_ellipse_like_a_circle() {
    for shape in [r#"<circle cx="50" cy="50" r="40" fill="url(#g)"/>"#, r#"<ellipse cx="50" cy="50" rx="40" ry="30" fill="url(#g)"/>"#] {
        let mut host = render(&svg(shape));
        let (center, edge) = (host.pixel(50, 50), host.pixel(85, 50));
        assert!(center.r() > 200 && center.b() < 60, "{shape}: center {center:?}");
        assert!(edge.b() > center.b(), "{shape}: edge {edge:?}");
    }
}
