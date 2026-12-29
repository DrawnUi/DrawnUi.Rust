//! `on_taps` (DrawnUI OnTapped(numberOfTaps, ...)): runs on the last tap of a quick series, then
//! counting starts over; the taps must follow each other within the gap, land within 40 points and,
//! in a recycled cell, on the same item; `on_tapped` still runs on every tap.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    taps: u32,
    doubles: u32,
    triples: u32,
    /// Items of the recycled cells that saw a double tap.
    items: Vec<usize>,
}

/// A 200 x 200 point shape at scale 1 with a double, a triple and a plain tap handler.
fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |_: &mut App| {
        SkiaShape::new()
            .width_request(200)
            .height_request(200)
            .background_color(Color::GRAY)
            .on_tapped(|_, app: &mut App, _| app.taps += 1)
            .on_taps(2, |_, app: &mut App, _| app.doubles += 1)
            .on_taps_within(3, 600.0, |_, app: &mut App, _| app.triples += 1)
    });
    let mut host = Headless::new(ui, 300, 300, 1.0);
    host.settle();
    host
}

#[test]
fn a_double_tap_runs_once_and_counting_starts_over() {
    let mut host = host();
    host.tap_quick(100.0, 100.0, 100.0);
    assert_eq!((host.ui.state.taps, host.ui.state.doubles), (1, 0), "one tap is not a double");
    host.tap_quick(105.0, 100.0, 100.0);
    assert_eq!((host.ui.state.taps, host.ui.state.doubles), (2, 1), "the second tap completes the double");
    host.tap_quick(100.0, 100.0, 100.0);
    host.tap_quick(100.0, 100.0, 100.0);
    assert_eq!((host.ui.state.taps, host.ui.state.doubles, host.ui.state.triples), (4, 2, 1), "four quick taps are two doubles; the triple has its own count");
}

#[test]
fn slow_or_far_taps_start_a_new_series() {
    let mut host = host();
    host.tap_quick(100.0, 100.0, 500.0);
    host.tap_quick(100.0, 100.0, 100.0);
    assert_eq!(host.ui.state.doubles, 0, "a pause over 350 ms starts again");
    host.tap_quick(150.0, 150.0, 100.0);
    assert_eq!(host.ui.state.doubles, 0, "71 points away starts again");
    host.tap_quick(150.0, 150.0, 100.0);
    assert_eq!(host.ui.state.doubles, 1, "then a double where it was tapped");
}

#[test]
fn the_app_wide_gap_applies_to_series_without_their_own() {
    drawnui::set_multi_tap_gap_ms_default(800.0);
    let mut host = host();
    host.tap_quick(100.0, 100.0, 500.0);
    host.tap_quick(100.0, 100.0, 100.0);
    drawnui::set_multi_tap_gap_ms_default(350.0);
    assert_eq!(host.ui.state.doubles, 1, "500 ms is within an 800 ms gap");
}

#[test]
#[should_panic(expected = "1 or more")]
fn zero_taps_is_refused() {
    let _ = SkiaShape::new().on_taps(0, |_, _: &mut App, _| {});
}

#[test]
fn in_a_recycled_list_both_taps_hit_the_same_item() {
    let ui = Ui::new(App::default(), |_: &mut App| {
        SkiaScroll::new().fill().content(
            SkiaStack::new().fill_x().spacing(0).recycling_template(RecyclingTemplate::Enabled).measure_items_strategy(MeasuringStrategy::MeasureFirst).items(
                |_: &App| 50,
                || {
                    let mut cell = Handle::default();
                    let shape = SkiaShape::new().fill_x().height_request(20).background_color(Color::GRAY).on_taps(2, |me: &mut Mut<'_, SkiaShape>, app: &mut App, _| {
                        app.items.push(me.base().context_index.unwrap_or(usize::MAX));
                    });
                    (shape.assign(&mut cell), cell)
                },
                |_: &Handle<SkiaShape>, _: &App, _, _| {},
            ),
        )
    });
    let mut host = Headless::new(ui, 200, 300, 1.0);
    host.settle();
    // Rows of 20 points: 15 and 25 land 10 points apart on items 0 and 1.
    host.tap_quick(50.0, 15.0, 100.0);
    host.tap_quick(50.0, 25.0, 100.0);
    assert!(host.ui.state.items.is_empty(), "two items: no double tap, {:?}", host.ui.state.items);
    host.tap_quick(50.0, 25.0, 100.0);
    assert_eq!(host.ui.state.items, vec![1], "two taps on item 1");
}

#[test]
fn two_quick_keyboard_activations_run_the_double() {
    let ui = Ui::new(App::default(), |_: &mut App| {
        SkiaShape::new()
            .width_request(200)
            .height_request(200)
            .background_color(Color::GRAY)
            .accessibility_role(Aria::BUTTON)
            .accessibility_label("Zoom")
            .on_tapped(|_, app: &mut App, _| app.taps += 1)
            .on_taps(2, |_, app: &mut App, _| app.doubles += 1)
    });
    let mut host = Headless::new(ui, 300, 300, 1.0);
    host.ui.set_keyboard_navigation(true);
    host.settle();
    host.press_key("Tab");
    host.frame_after(16.0);
    host.press_key("Enter");
    host.frame_after(100.0);
    assert_eq!(host.ui.state.doubles, 0, "one activation is not a double");
    host.press_key("Enter");
    host.frame_after(16.0);
    assert_eq!(host.ui.state.taps, 2, "on_tapped runs on every activation");
    assert_eq!(host.ui.state.doubles, 1, "the second Enter within the gap completes the double");
    host.frame_after(500.0);
    host.press_key("Enter");
    host.frame_after(500.0);
    host.press_key("Enter");
    assert_eq!(host.ui.state.doubles, 1, "activations 500 ms apart are no double");
}
