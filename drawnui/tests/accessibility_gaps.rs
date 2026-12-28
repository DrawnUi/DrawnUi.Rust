//! What a screen reader and the Tab key meet, as DrawnUi.Net AccessibilityGapsTests: a row is read
//! left to right whatever the heights in it, a column beside a tall picture stays top to bottom, a
//! container comes before what it holds.

use drawnui::prelude::*;
use drawnui::testing::Headless;

fn rect(label: &str, role: &'static str, x: f32, y: f32, w: f32, h: f32) -> Build<SkiaShape> {
    SkiaShape::new()
        .margin((x, y, 0.0, 0.0))
        .width_request(w)
        .height_request(h)
        .background_color(Color::GRAY)
        .accessibility_role(role)
        .accessibility_label(label)
}

fn show(page: impl Fn() -> Build<SkiaLayout> + 'static) -> Headless<()> {
    let ui = Ui::new((), move |_| page());
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.settle();
    host
}

fn labels(host: &Headless<()>) -> Vec<String> {
    host.ui.accessibility_nodes().iter().map(|n| n.label.clone()).filter(|l| !l.is_empty()).collect()
}

#[test]
fn a_low_label_between_tall_buttons_is_read_in_its_place() {
    let host = show(|| {
        SkiaLayer::new().fill().children((
            rect("Minus", Aria::BUTTON, 0.0, 0.0, 60.0, 48.0),
            rect("Plus", Aria::BUTTON, 160.0, 0.0, 60.0, 48.0),
            rect("Amount", Aria::TEXT, 80.0, 16.0, 60.0, 16.0),
            rect("Below", Aria::TEXT, 0.0, 60.0, 60.0, 16.0),
        ))
    });
    assert_eq!(labels(&host), ["Minus", "Amount", "Plus", "Below"]);
}

#[test]
fn a_column_beside_a_tall_picture_stays_top_to_bottom() {
    let host = show(|| {
        SkiaLayer::new().fill().children((
            rect("Picture", Aria::IMG, 0.0, 0.0, 100.0, 200.0),
            rect("Title", Aria::TEXT, 120.0, 0.0, 200.0, 20.0),
            rect("Middle", Aria::TEXT, 110.0, 90.0, 200.0, 20.0),
            rect("End", Aria::TEXT, 105.0, 180.0, 200.0, 20.0),
        ))
    });
    assert_eq!(labels(&host), ["Picture", "Title", "Middle", "End"]);
}

#[test]
fn a_container_comes_before_what_it_holds_and_its_rows_keep_their_order() {
    let host = show(|| {
        // The last one first: the order never comes from the order of the children.
        SkiaLayer::new().fill().children((SkiaLayer::new()
            .width_request(300)
            .height_request(200)
            .horizontal_options(LayoutOptions::Start)
            .accessibility_role(Aria::RADIO_GROUP)
            .accessibility_label("Size")
            .children((
                rect("Large", Aria::RADIO, 0.0, 100.0, 100.0, 40.0),
                rect("Hint", Aria::TEXT, 110.0, 12.0, 60.0, 16.0),
                rect("Help", Aria::BUTTON, 180.0, 0.0, 60.0, 40.0),
                rect("Small", Aria::RADIO, 0.0, 0.0, 100.0, 40.0),
                rect("Medium", Aria::RADIO, 0.0, 50.0, 100.0, 40.0),
            )),))
    });
    assert_eq!(labels(&host), ["Size", "Small", "Hint", "Help", "Medium", "Large"]);
}
