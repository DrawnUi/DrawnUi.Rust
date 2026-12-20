//! A pan the scroll takes cancels the tap of the child under the finger (DrawnUI: the scroll
//! owns the gesture once it moves); a tap without moving still reaches the child.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    taps: Vec<usize>,
    scroll: Handle<SkiaScroll>,
}

fn host(lock: bool, catcher: bool) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let strip = SkiaScroll::new()
            .orientation(ScrollOrientation::Horizontal)
            .height_request(92.0)
            .fill_x()
            .vertical_options(LayoutOptions::Start)
            .assign(&mut app.scroll)
            .content(SkiaLayout::row().spacing(8).children(
                (0..20)
                    .map(|i| {
                        SkiaShape::new()
                            .width_request(62.0)
                            .height_request(62.0)
                            .background_color(Color::GRAY)
                            .use_cache(CacheType::Image)
                            .animation_tapped(SkiaTouchAnimation::Ripple)
                            .on_hovered(|_me, _app: &mut App, _cx, _on| {})
                            .on_tapped(move |_me, app: &mut App, _cx| app.taps.push(i))
                    })
                    .collect::<Vec<_>>(),
            ));
        let mut layer = SkiaLayout::new().fill();
        if catcher {
            layer = layer.children((SkiaLayout::new().fill().on_tapped(|_me, _app: &mut App, _cx| {}), strip));
        } else {
            layer = layer.children((strip,));
        }
        layer
    });
    let ui = if lock { ui.gestures(GesturesMode::Lock) } else { ui };
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.settle();
    host
}

fn check(lock: bool, catcher: bool) {
    check_with(lock, catcher, false, 150.0, 8);
    check_with(lock, catcher, true, 150.0, 8);
    check_with(lock, catcher, true, 900.0, 60);
    check_with(lock, catcher, false, 900.0, 60);
}

fn check_with(lock: bool, catcher: bool, touch: bool, ms: f64, steps: u32) {
    let mut host = host(lock, catcher);
    host.use_touch(touch);
    host.pan((200.0, 40.0), (60.0, 40.0), ms, steps);
    host.settle();
    let offset = host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().viewport_offset_x();
    assert!(offset.abs() > 50.0, "scrolled: {offset}");
    assert!(host.ui.state.taps.is_empty(), "pan tapped {:?} (lock {lock}, catcher {catcher}, touch {touch}, {ms} ms)", host.ui.state.taps);
    host.tap(30.0, 40.0);
    host.settle();
    assert_eq!(host.ui.state.taps.len(), 1, "a still tap reaches the cell");
}

#[test]
fn pan_on_scroll_never_taps_the_cell() {
    check(false, false);
}

#[test]
fn pan_on_scroll_never_taps_the_cell_locked() {
    check(true, false);
}

#[test]
fn pan_on_scroll_never_taps_the_cell_over_a_catcher() {
    check(true, true);
}

/// A full-screen swipe catcher under the strip, as DrawnUI apps write it: it arms on Down without
/// taking it and takes a pan only past its own threshold.
#[derive(Default)]
struct Catcher {
    armed: bool,
}
impl Control for Catcher {
    fn on_gesture(&mut self, _cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        match gesture.kind {
            GestureKind::Down => {
                self.armed = true;
                Handled::No
            }
            GestureKind::Up => {
                self.armed = false;
                Handled::No
            }
            GestureKind::Panning if self.armed && (gesture.location.x - 250.0).abs() >= 60.0 => Handled::Yes,
            _ => Handled::No,
        }
    }
}

fn band_host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        let strip = SkiaScroll::new()
            .orientation(ScrollOrientation::Horizontal)
            .z_index(50)
            .fill_x()
            .vertical_options(LayoutOptions::End)
            .height_request(92.0)
            .assign(&mut app.scroll)
            .content(SkiaRow::new().spacing(8).padding((10.0, 8.0, 10.0, 8.0)).children(
                (0..20)
                    .map(|i| {
                        SkiaShape::new()
                            .width_request(62.0)
                            .height_request(62.0)
                            .corner_radius(10)
                            .background_color(Color::GRAY)
                            .use_cache(CacheType::Image)
                            .vertical_options(LayoutOptions::Center)
                            .animation_tapped(SkiaTouchAnimation::Ripple)
                            .on_hovered(|me, _app: &mut App, _cx, on| me.set_scale(if on { 1.04 } else { 1.0 }))
                            .children((SkiaShape::new().fill().background_color(Color::DARK_GRAY), SkiaLabel::new("CELL").fill_x().vertical_options(LayoutOptions::End)))
                            .on_tapped(move |_me, app: &mut App, _cx| app.taps.push(i))
                    })
                    .collect::<Vec<_>>(),
            ));
        SkiaLayer::new().fill().children((
            Build::new(Catcher::default()).fill(),
            SkiaLayout::new().z_index(50).is_clipped_to_bounds(true).fill_x().vertical_options(LayoutOptions::End).height_request(100.0).margin((40.0, 0.0, -4.0, 20.0)).children((strip,)),
        ))
    });
    let mut host = Headless::new(ui.gestures(GesturesMode::Lock), 400, 400, 1.0);
    host.settle();
    host
}

#[test]
fn pan_on_a_strip_band_over_a_swipe_catcher_never_taps() {
    for (touch, ms, steps) in [(false, 150.0, 8), (true, 150.0, 8), (true, 900.0, 60), (false, 900.0, 60), (false, 300.0, 3)] {
        let mut host = band_host();
        host.use_touch(touch);
        // Rows sit in the band's bottom 100 pt, above its 20 pt margin.
        let y = 400.0 - 20.0 - 46.0;
        host.pan((250.0, y), (90.0, y), ms, steps);
        host.settle();
        let offset = host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().viewport_offset_x();
        assert!(offset.abs() > 50.0, "scrolled: {offset}");
        assert!(host.ui.state.taps.is_empty(), "pan tapped {:?} (touch {touch}, {ms} ms)", host.ui.state.taps);
    }
}
