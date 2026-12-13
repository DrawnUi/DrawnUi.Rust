//! Until Skia's SVG module gives an <ellipse> its bounding box, a gradient on an ellipse paints with
//! gradientUnits="userSpaceOnUse" or as a <circle> scaled into the ellipse.

use drawnui::prelude::*;
use drawnui::testing::Headless;

fn render(markup: &str) -> Headless<()> {
    let ui = Ui::new((), |_| SkiaLayout::new().fill().children(SkiaSvg::from_string(markup).width_request(100).height_request(100))).background(Color::WHITE);
    let mut host = Headless::new(ui, 100, 100, 1.0);
    host.settle();
    host
}

#[test]
fn a_gradient_ellipse_paints_with_user_space_units_or_a_scaled_circle() {
    let user = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="50" cy="50" r="40"><stop offset="0" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></radialGradient></defs><ellipse cx="50" cy="50" rx="40" ry="30" fill="url(#g)"/></svg>"##;
    let scaled = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><radialGradient id="g" cx="50%" cy="50%" r="50%"><stop offset="0" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></radialGradient></defs><circle cx="50" cy="50" r="40" fill="url(#g)" transform="translate(0 50) scale(1 0.75) translate(0 -50)"/></svg>"##;
    for (name, m) in [("user", user), ("scaled", scaled)] {
        let mut h = render(m);
        let (center, edge) = (h.pixel(50, 50), h.pixel(85, 50));
        assert!(center.r() > 200 && center.b() < 60, "{name}: center {center:?}");
        assert!(edge.b() > 150, "{name}: edge {edge:?}");
        assert_eq!(h.pixel(50, 15), Color::WHITE, "{name}: outside the ellipse");
    }
}
