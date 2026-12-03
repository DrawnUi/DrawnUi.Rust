//! DrawnUI VelocityImageLoaderLock: while a scroll flings faster than its
//! `velocity_image_loader_lock` (2500 points per second), new picture loads wait, so the cells
//! that fly by start no downloads; when the fling slows below it or stops, the pictures shown then
//! load. A finger drag never holds them, and an app's own lock is left alone.

use drawnui::App as _;
use drawnui::PointerKind;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
}

fn list() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        let rows: Vec<_> = (0..400).map(|i| SkiaImage::new(format!("{i}.png")).fill_x().height_request(50)).collect();
        SkiaScroll::new().fill().assign(&mut app.scroll).content(SkiaLayout::column().spacing(0).children(rows))
    });
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    host
}

#[test]
fn a_fast_fling_starts_no_loads_until_it_slows() {
    let mut host = list();
    let first = host.ui.tree.images.take_requests();
    assert!(!first.is_empty(), "the first rows load at once");
    // A hard flick up: the fling runs far faster than 2500 points per second at first.
    let (x, y) = (100.0, 350.0);
    host.ui.pointer_touch(PointerKind::Down, x, y, host.time_ms());
    for step in 1..=5 {
        host.frame_after(10.0);
        host.ui.pointer_touch(PointerKind::Move, x, y - step as f32 * 60.0, host.time_ms());
    }
    host.ui.pointer_touch(PointerKind::Up, x, y - 300.0, host.time_ms());
    let (mut locked, mut started_while_locked) = (0, 0);
    for _ in 0..600 {
        host.frame_after(16.0);
        let held = host.ui.tree.images.is_loading_locked();
        let requests = host.ui.tree.images.take_requests();
        if held {
            locked += 1;
            started_while_locked += requests.len();
        }
    }
    assert!(locked > 5, "the fast part of the fling held loads back ({locked} frames)");
    assert_eq!(started_while_locked, 0, "no load starts while held");
    assert!(!host.ui.tree.images.is_loading_locked(), "released when the fling slowed and stopped");
    // The rows where it stopped asked for their pictures; they go out now or were sent once released.
    assert!(host.ui.tree.images.in_flight() > 0, "the pictures where it stopped load");
}

#[test]
fn a_finger_drag_and_an_app_lock() {
    let mut host = list();
    // The first rows' loads answer (as failures: the slots are what matters here).
    for request in host.ui.tree.images.take_requests() {
        host.ui.image(request.id, None);
    }
    // A slow drag: nothing held.
    host.pan((100.0, 350.0), (100.0, 150.0), 1500.0, 60);
    assert!(!host.ui.tree.images.is_loading_locked());
    // The app's own lock holds everything until the app lifts it.
    host.ui.tree.images.set_loading_locked(true);
    host.pan((100.0, 350.0), (100.0, 150.0), 1500.0, 60);
    host.settle();
    assert!(host.ui.tree.images.take_requests().is_empty());
    host.ui.tree.images.set_loading_locked(false);
    assert!(!host.ui.tree.images.take_requests().is_empty());
}

/// A wheel or a touchpad moving the content faster than the limit holds new loads too; when it
/// slows or stops the pictures shown then load.
#[test]
fn a_fast_wheel_starts_no_loads_until_it_stops() {
    let mut host = list();
    for request in host.ui.tree.images.take_requests() {
        host.ui.image(request.id, None);
    }
    let (mut held_frames, mut started_while_held) = (0, 0);
    for _ in 0..40 {
        host.wheel(100.0, 200.0, -5.0);
        host.frame_after(16.0);
        let held = host.ui.tree.images.is_loading_locked();
        let requests = host.ui.tree.images.take_requests();
        if held {
            held_frames += 1;
            started_while_held += requests.len();
        }
        for request in requests {
            host.ui.image(request.id, None);
        }
    }
    assert!(held_frames > 20, "a fast wheel holds loads back ({held_frames} of 40 frames)");
    assert_eq!(started_while_held, 0);
    // The wheel stops: released within the speed window, the rows shown now load.
    for _ in 0..20 {
        host.frame_after(16.0);
    }
    assert!(!host.ui.tree.images.is_loading_locked());
    assert!(!host.ui.tree.images.take_requests().is_empty(), "the rows where it stopped load");
}
