//! A font registered by path (`Ui::font`) loads in the headless host as on the desktop: the file is
//! read relative to the working folder (a test's: its package folder), and texts lay out and draw.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[test]
fn a_font_registered_by_path_draws_text_in_the_headless_host() {
    let label = SkiaLabel::new("Hello").font_size(32).text_color(Color::WHITE);
    let id = label.id();
    let ui = Ui::new((), move |_| SkiaLayout::new().fill().background_color(Color::BLACK).children(label))
        .font("Default", "tests/fonts/Inter-Regular.ttf");
    let mut host = Headless::new(ui, 200, 80, 1.0);
    host.settle();
    let rect = host.rect(id);
    assert!(rect.width() > 40.0, "the label is laid out: {rect:?}");
    let lit = (0..rect.width() as i32).flat_map(|x| (0..rect.height() as i32).map(move |y| (x, y)))
        .filter(|&(x, y)| host.pixel(rect.left as i32 + x, rect.top as i32 + y).r() > 128)
        .count();
    assert!(lit > 50, "the text draws: {lit} light pixels");
}
