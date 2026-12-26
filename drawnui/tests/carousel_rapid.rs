//! Swipes and index changes that arrive while a SkiaCarousel still animates (DrawnUi.Net): every
//! swipe moves one slide, counted from the slide the running animation goes to; none is lost and
//! none moves two.

use drawnui::PointerKind;
use drawnui::prelude::*;
use drawnui::testing::Headless;

const WIDTH: f32 = 400.0;
const Y: f32 = 125.0;

#[derive(Default)]
struct App {
    carousel: Handle<SkiaCarousel>,
}

type Host = Headless<App>;

fn create(looped: bool) -> Host {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let slides: Vec<_> = (0..6).map(|_| SkiaShape::new().fill().background_color(Color::from_rgb(72, 61, 139))).collect();
        SkiaLayer::new().fill().children((SkiaCarousel::new()
            .height_request(250)
            .fill_x()
            .bounces(false)
            .is_looped(looped)
            .linear_speed_ms(420)
            .assign(&mut app.carousel)
            .children(slides),))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), WIDTH as i32, 300, 1.0);
    host.settle();
    host
}

fn carousel(host: &Host) -> &SkiaCarousel {
    host.ui.tree.find(host.ui.state.carousel).unwrap()
}

/// A short fast swipe to the next slide (finger to the left): 3 moves of `step` points 8 ms apart.
fn swipe(host: &mut Host, step: f32) {
    let x = WIDTH - 40.0;
    host.ui.pointer(PointerKind::Down, x, Y, host.time_ms());
    for i in 1..=3 {
        host.frame_after(8.0);
        host.ui.pointer(PointerKind::Move, x - step * i as f32, Y, host.time_ms());
    }
    host.frame_after(8.0);
    host.ui.pointer(PointerKind::Up, x - step * 3.0, Y, host.time_ms());
}

fn assert_rests_on(host: &mut Host, index: usize, what: &str) {
    host.settle();
    let c = carousel(host);
    assert_eq!(c.selected_index(), index, "{what}: at {:?}", c.current_position());
    assert_eq!(c.current_position(), c.snap_points()[index], "{what}");
}

#[test]
fn swipes_during_the_animation_move_one_slide_each() {
    for looped in [false, true] {
        for gap in [2u32, 6, 12] {
            let mut host = create(looped);
            for _ in 0..3 {
                swipe(&mut host, 25.0);
                for _ in 0..gap {
                    host.frame_after(16.0);
                }
            }
            assert_rests_on(&mut host, 3, &format!("looped {looped}, {gap} frames apart"));
        }
    }
}

#[test]
fn a_long_fast_swipe_moves_one_slide() {
    for looped in [false, true] {
        let mut host = create(looped);
        swipe(&mut host, 120.0);
        assert_rests_on(&mut host, 1, &format!("looped {looped}"));
    }
}

#[test]
fn next_during_the_animation_is_kept() {
    for looped in [false, true] {
        let mut host = create(looped);
        for _ in 0..3 {
            host.ui.tree.get_mut(host.ui.state.carousel).unwrap().go_next();
            host.frame_after(16.0);
            host.frame_after(16.0);
        }
        assert_rests_on(&mut host, 3, &format!("go_next, looped {looped}"));
        // A swipe right after a code move counts from where that move goes.
        host.ui.tree.get_mut(host.ui.state.carousel).unwrap().go_next();
        host.frame_after(16.0);
        swipe(&mut host, 25.0);
        assert_rests_on(&mut host, 5, &format!("go_next then swipe, looped {looped}"));
    }
}

/// From slide 2 a slow drag past the middle toward slide 3, then a flick back without lifting:
/// the flick takes the drag back, the carousel stays on 2.
#[test]
fn a_flick_back_after_a_drag_past_the_middle_stays() {
    for looped in [false, true] {
        let mut host = create(looped);
        host.ui.tree.get_mut(host.ui.state.carousel).unwrap().scroll_to(2, false);
        host.settle();
        let mut x = 380.0;
        host.ui.pointer(PointerKind::Down, x, Y, host.time_ms());
        while x > 128.0 {
            x -= 12.0;
            host.frame_after(16.0);
            host.ui.pointer(PointerKind::Move, x, Y, host.time_ms());
        }
        for _ in 0..3 {
            x += 12.0;
            host.frame_after(8.0);
            host.ui.pointer(PointerKind::Move, x, Y, host.time_ms());
        }
        host.frame_after(8.0);
        host.ui.pointer(PointerKind::Up, x, Y, host.time_ms());
        assert_rests_on(&mut host, 2, &format!("looped {looped}"));
    }
}
