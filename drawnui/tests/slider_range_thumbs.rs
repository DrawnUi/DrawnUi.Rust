//! A range SkiaSlider as DrawnUi.Net 54bbc558e: thumbs at the same place part both ways (the
//! drag's direction picks the thumb), of two overlapping thumbs the nearer one is dragged, keys
//! and a screen reader's set value keep `range_min`.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    slider: Handle<SkiaSlider>,
}

fn host(start: f32, end: f32, step: f32, range_min: f32) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaSlider::new()
            .enable_range(true)
            .min(0.0)
            .max(400.0)
            .step(step)
            .range_min(range_min)
            .start(start)
            .end(end)
            .width_request(300)
            .height_request(52)
            .horizontal_options(LayoutOptions::Center)
            .vertical_options(LayoutOptions::Center)
            .assign(&mut app.slider),))
    });
    let mut host = Headless::new(ui, 400, 220, 1.0);
    host.settle();
    host
}

fn slider(host: &Headless<App>) -> &SkiaSlider {
    host.ui.tree.find(host.ui.state.slider).unwrap()
}

/// The canvas x of a value's thumb center and the slider's middle y.
fn thumb(host: &Headless<App>, value: f32) -> (f32, f32) {
    let s = slider(host);
    let rect = host.ui.tree.base(host.ui.state.slider).unwrap().rect;
    let h = s.slider_height();
    (rect.left + value / 400.0 * (rect.width() - h) + h / 2.0, rect.center_y())
}

fn values(host: &Headless<App>) -> (f32, f32) {
    (slider(host).p.start, slider(host).p.end)
}

#[test]
fn thumbs_at_the_same_place_part_both_ways() {
    for (at, drag) in [(200.0, 40.0), (200.0, -40.0), (400.0, -40.0), (0.0, 40.0)] {
        let mut h = host(at, at, 10.0, 0.0);
        let (x, y) = thumb(&h, at);
        h.pan((x, y), (x + drag, y), 300.0, 16);
        h.settle();
        let (start, end) = values(&h);
        if drag > 0.0 {
            assert!(start == at && end > at, "{at} {drag}: {start} - {end}");
        } else {
            assert!(end == at && start < at, "{at} {drag}: {start} - {end}");
        }
    }
}

#[test]
fn of_overlapping_thumbs_the_nearer_one_is_dragged() {
    for drag_end in [true, false] {
        let mut h = host(200.0, 216.0, 0.0, 0.0);
        let (x, y) = thumb(&h, if drag_end { 216.0 } else { 200.0 });
        // Pressed on its outer half, dragged away from the other one.
        let x = x + if drag_end { 6.0 } else { -6.0 };
        h.pan((x, y), (x + if drag_end { 40.0 } else { -40.0 }, y), 300.0, 16);
        h.settle();
        let (start, end) = values(&h);
        assert!(if drag_end { start == 200.0 && end > 216.0 } else { end == 216.0 && start < 200.0 }, "drag end {drag_end}: {start} - {end}");
    }
}

#[test]
fn keys_and_screen_readers_keep_range_min() {
    let mut h = host(80.0, 240.0, 10.0, 50.0);
    let id = h.ui.state.slider;
    h.ui.set_accessibility_enabled(true);
    h.settle();
    h.ui.focus(Some(id.id()));
    for _ in 0..30 {
        h.press_key("ArrowLeft");
    }
    assert_eq!(values(&h), (80.0, 130.0));
    let node = h.ui.accessibility_nodes().iter().find(|n| n.control == id.id()).unwrap().id;
    h.ui.accessibility_set_value(node, 0.0);
    h.settle();
    assert_eq!(values(&h), (80.0, 130.0));
    // Less than range_min left up to max: End stops at max.
    h.ui.tree.get_mut(id).unwrap().set_start(380.0);
    h.settle();
    h.press_key("Home");
    assert_eq!(values(&h).1, 400.0);
}
