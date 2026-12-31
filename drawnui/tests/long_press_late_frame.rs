//! A short tap stays a tap when a frame comes late: the frame that finds the long press due long
//! after its time waits one frame, so a release that happened in time arrives first. A finger
//! still held then is a long press, one frame later. A long press the platform asks for (a touch
//! context menu) is not held back.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::PointerKind;

#[derive(Default)]
struct App {
    taps: u32,
    long_presses: u32,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |_| {
        SkiaShape::new()
            .fill()
            .background_color(Color::RED)
            .on_tapped(|_me, app: &mut App, _cx| app.taps += 1)
            .on_long_pressing(|_me, app: &mut App, _cx| app.long_presses += 1)
    });
    let mut host = Headless::new(ui, 200, 200, 1.0);
    host.settle();
    host
}

/// Pressed at `t`, its first frame at `t` + 16, then a busy page: the next frame at `t` + 801
/// (the long press was due at `t` + 750).
fn pressed_then_late_frame(host: &mut Headless<App>) -> f64 {
    let t = host.time_ms();
    host.ui.pointer_touch(PointerKind::Down, 100.0, 100.0, t);
    host.frame_after(16.0);
    host.frame_after(785.0);
    t
}

#[test]
fn a_release_in_time_behind_a_late_frame_is_a_tap() {
    let mut host = host();
    let t = pressed_then_late_frame(&mut host);
    // The release happened 289 ms after the press; it arrives after the late frame.
    host.ui.pointer_touch(PointerKind::Up, 100.0, 100.0, t + 289.0);
    host.frame_after(16.0);
    host.settle();
    assert_eq!((host.ui.state.taps, host.ui.state.long_presses), (1, 0));
}

#[test]
fn a_finger_still_held_after_the_late_frame_is_one_long_press() {
    let mut host = host();
    let t = pressed_then_late_frame(&mut host);
    assert_eq!(host.ui.state.long_presses, 0, "the late frame waits");
    host.frame_after(16.0);
    assert_eq!(host.ui.state.long_presses, 1, "the next frame has it");
    host.ui.pointer_touch(PointerKind::Up, 100.0, 100.0, t + 900.0);
    host.frame_after(16.0);
    host.settle();
    assert_eq!((host.ui.state.taps, host.ui.state.long_presses), (0, 1));
}

#[test]
fn a_release_past_the_long_press_time_behind_a_late_frame_is_a_long_press() {
    let mut host = host();
    let t = pressed_then_late_frame(&mut host);
    host.ui.pointer_touch(PointerKind::Up, 100.0, 100.0, t + 780.0);
    host.frame_after(16.0);
    host.settle();
    assert_eq!((host.ui.state.taps, host.ui.state.long_presses), (0, 1));
}

#[test]
fn a_frame_on_time_fires_the_long_press_at_once() {
    let mut host = host();
    let t = host.time_ms();
    host.ui.pointer_touch(PointerKind::Down, 100.0, 100.0, t);
    host.frame_after(16.0);
    host.frame_after(740.0);
    assert_eq!(host.ui.state.long_presses, 1);
}

#[test]
fn a_release_far_from_the_press_behind_a_late_frame_is_no_long_press() {
    // The moves never came (a batch the platform dropped): only the release, 40 points away,
    // tells that the finger moved. That cancels the long press that waited behind the late frame.
    let mut host = host();
    let t = pressed_then_late_frame(&mut host);
    host.ui.pointer_touch(PointerKind::Up, 100.0, 60.0, t + 780.0);
    host.frame_after(16.0);
    host.settle();
    assert_eq!((host.ui.state.taps, host.ui.state.long_presses), (0, 0));
}
