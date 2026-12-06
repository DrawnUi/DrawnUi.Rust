//! What the gallery's product viewer, globe, list and loading screens need from SkiaModel3D: points of
//! the scene on screen (anchored labels, pins hidden on the far side), pinch and wheel zoom, going
//! back to the home view, drags left to a scroll, no time and no frames off screen, loading from a
//! url, and hearing when the view moved.

use drawnui::PointerKind;
use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui_add3d::prelude::*;

const DRAGON: &[u8] = include_bytes!("../../examples/model3d/assets/dragon.glb");

fn ball() -> Model3D {
    Model3D::new().part("ball", Mesh3D::sphere(1.0), Color::WHITE)
}

#[derive(Default)]
struct App {
    model: Handle<SkiaModel3D>,
    scroll: Handle<SkiaScroll>,
    views: u32,
    loads: Vec<LoadState3D>,
}

/// One 200 x 200 model at the top left of a 400 x 400 window, seen straight from the front.
fn single(model: Build<SkiaModel3D>) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new().fill().children((model
            .width_request(200)
            .height_request(200)
            .assign(&mut app.model)
            .on_view_changed(|_me, app: &mut App, _cx| app.views += 1)
            .on_load_state(|_me, app: &mut App, _cx, state| app.loads.push(state)),))
    });
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.settle();
    host
}

fn model(host: &Headless<App>) -> &SkiaModel3D {
    host.ui
        .tree
        .find::<SkiaModel3D>(host.ui.state.model)
        .unwrap()
}

#[test]
fn a_point_of_the_scene_lands_where_it_is_drawn_and_the_far_side_is_occluded() {
    let host = single(SkiaModel3D::from_model(&ball()).view_angles(0.0, 0.0));
    let model = model(&host);
    let front = model
        .screen_position([0.0, 0.0, 1.0])
        .expect("a laid out model");
    assert!(
        (front.x - 100.0).abs() < 0.5 && (front.y - 100.0).abs() < 0.5,
        "the middle: {front:?}"
    );
    assert!(!front.occluded, "the near side shows");
    let back = model.screen_position([0.0, 0.0, -1.0]).unwrap();
    assert!(back.occluded, "the far side is behind the ball");
    // Up in the scene is up on screen; right is right.
    let top = model.screen_position([0.0, 1.0, 0.0]).unwrap();
    let right = model.screen_position([1.0, 0.0, 0.0]).unwrap();
    assert!(top.y < 100.0 && right.x > 100.0, "{top:?} {right:?}");
}

#[test]
fn pinch_and_wheel_zoom_only_when_asked_and_stay_in_range() {
    let mut host = single(SkiaModel3D::from_model(&ball()).view_angles(0.0, 0.0));
    assert!(
        !host.wheel(100.0, 100.0, 3.0),
        "the wheel is the scroll's while pinch zoom is off"
    );
    assert_eq!(model(&host).view().2, 1.0);

    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .pinch_zoom(true)
            .min_zoom(0.6)
            .max_zoom(2.0),
    );
    // A plain wheel is the page's: a model in a page never stops it scrolling.
    assert!(
        !host.wheel(100.0, 100.0, 1.0),
        "a plain wheel goes to the scroll"
    );
    assert_eq!(model(&host).view().2, 1.0);
    // A browser's Ctrl / Cmd + wheel, or a touchpad pinch: the host flags the wheel.
    drawnui::App::wheel_zoom(&mut host.ui);
    assert!(host.wheel(100.0, 100.0, 1.0));
    assert!(
        model(&host).view().2 < 1.0,
        "the wheel away from the user brings it closer"
    );
    // Ctrl held on the keyboard.
    let ctrl = drawnui::Modifiers {
        ctrl: true,
        ..Default::default()
    };
    host.key_down("Control", ctrl);
    for _ in 0..20 {
        host.wheel(100.0, 100.0, 1.0);
    }
    host.key_up("Control", drawnui::Modifiers::default());
    assert_eq!(model(&host).view().2, 0.6, "no closer than min_zoom");
    assert!(
        !host.wheel(100.0, 100.0, 1.0),
        "Ctrl let go: the wheel is the scroll's again"
    );
    host.pinch((100.0, 100.0), 40.0, 10.0, 160.0, 8);
    assert!(model(&host).view().2 > 0.6, "fingers together move it away");
    host.pinch((100.0, 100.0), 10.0, 160.0, 160.0, 8);
    host.pinch((100.0, 100.0), 160.0, 10.0, 160.0, 8);
    host.pinch((100.0, 100.0), 160.0, 10.0, 160.0, 8);
    assert_eq!(model(&host).view().2, 2.0, "no farther than max_zoom");
}

#[test]
fn reset_view_glides_back_to_the_view_the_app_set_and_two_taps_do_it_too() {
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(30.0, 10.0)
            .pinch_zoom(true)
            .reset_on_double_tap(true),
    );
    let views = host.ui.state.views;
    host.pan((60.0, 100.0), (140.0, 140.0), 160.0, 8);
    drawnui::App::wheel_zoom(&mut host.ui);
    host.wheel(100.0, 100.0, 2.0);
    host.settle();
    let moved = model(&host).view();
    assert!(moved != (30.0, 10.0, 1.0), "{moved:?}");
    assert!(host.ui.state.views > views, "the app heard the view move");

    host.ui
        .tree
        .get_mut(host.ui.state.model)
        .unwrap()
        .reset_view();
    host.settle();
    let (yaw, pitch, zoom) = model(&host).view();
    assert!(
        (yaw.rem_euclid(360.0) - 30.0).abs() < 0.01
            && (pitch - 10.0).abs() < 0.01
            && (zoom - 1.0).abs() < 1e-4,
        "home: {yaw} {pitch} {zoom}"
    );

    host.pan((60.0, 100.0), (140.0, 100.0), 160.0, 8);
    host.settle();
    host.tap(100.0, 100.0);
    host.tap(100.0, 100.0);
    host.settle();
    let (yaw, _, _) = model(&host).view();
    assert!(
        (yaw.rem_euclid(360.0) - 30.0).abs() < 0.01,
        "two taps went home: {yaw}"
    );
}

#[test]
fn a_set_view_becomes_home_and_the_app_hears_it() {
    let mut host = single(SkiaModel3D::from_model(&ball()));
    let views = host.ui.state.views;
    assert_eq!(
        views, 1,
        "heard once at the first layout, to place anchored labels"
    );
    host.ui
        .tree
        .get_mut(host.ui.state.model)
        .unwrap()
        .set_view_angles(90.0, 0.0);
    host.settle();
    assert_eq!(host.ui.state.views, views + 1, "one change, heard once");
    host.pan((60.0, 100.0), (140.0, 100.0), 160.0, 8);
    host.ui
        .tree
        .get_mut(host.ui.state.model)
        .unwrap()
        .reset_view();
    host.settle();
    assert!((model(&host).view().0.rem_euclid(360.0) - 90.0).abs() < 0.01);
}

/// A column of 3D rows in a 400 x 400 scroll, each row 150 tall; the model is the first row's
/// and turns by itself.
fn list(lock: bool) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaLayout::column().fill_x().children(
                (0..8)
                    .map(|i| {
                        let row = SkiaModel3D::from_model(&ball())
                            .fill_x()
                            .height_request(150)
                            .lock_pitch(lock);
                        if i == 0 {
                            row.auto_rotate(90.0).assign(&mut app.model)
                        } else {
                            row
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
        )
    });
    Headless::new(ui, 400, 400, 1.0)
}

/// How far the list scrolled, points (positive = down the list).
fn offset(host: &Headless<App>) -> f32 {
    -host
        .ui
        .tree
        .find::<SkiaScroll>(host.ui.state.scroll)
        .unwrap()
        .viewport_offset_y()
}

#[test]
fn with_lock_pitch_a_vertical_drag_scrolls_the_list_and_a_sideways_one_turns_the_model() {
    let mut host = list(true);
    for _ in 0..3 {
        host.frame_after(16.0);
    }
    let pitch = model(&host).view().1;
    host.pan((200.0, 120.0), (204.0, 40.0), 160.0, 8);
    for _ in 0..40 {
        host.frame_after(16.0);
    }
    assert!(offset(&host) > 30.0, "the list scrolled: {}", offset(&host));
    assert_eq!(model(&host).view().1, pitch, "no tilt");

    let mut host = list(true);
    host.frame_after(16.0);
    let before = model(&host).view().0;
    host.pan((200.0, 75.0), (300.0, 80.0), 160.0, 8);
    assert!(
        offset(&host).abs() < 1.0,
        "the list stayed: {}",
        offset(&host)
    );
    assert!(
        (model(&host).view().0 - before).abs() > 20.0,
        "the model turned: {before} -> {:?}",
        model(&host).view()
    );
}

#[test]
fn a_vertical_drag_on_a_model_scrolls_the_page_and_a_sideways_one_turns_and_tilts_it() {
    // Mostly vertical: the scroll around takes it, the model does not move (web model viewer,
    // touch-action pan-y).
    let mut host = list(false);
    for _ in 0..3 {
        host.frame_after(16.0);
    }
    let pitch = model(&host).view().1;
    host.pan((200.0, 120.0), (204.0, 40.0), 160.0, 8);
    for _ in 0..40 {
        host.frame_after(16.0);
    }
    assert!(offset(&host) > 30.0, "the page scrolled: {}", offset(&host));
    assert_eq!(model(&host).view().1, pitch, "no tilt");

    // Mostly sideways: the model turns, and the drag's vertical part tilts it; the page stays.
    let mut host = list(false);
    host.frame_after(16.0);
    let (yaw, pitch) = (model(&host).view().0, model(&host).view().1);
    host.pan((200.0, 75.0), (300.0, 115.0), 160.0, 8);
    assert!(
        offset(&host).abs() < 1.0,
        "the page stayed: {}",
        offset(&host)
    );
    let now = model(&host).view();
    assert!(
        (now.0 - yaw).abs() > 20.0,
        "the model turned: {yaw} -> {now:?}"
    );
    assert!(
        (now.1 - pitch).abs() > 1.0,
        "and tilted: {pitch} -> {now:?}"
    );
}

#[test]
fn a_model_scrolled_out_of_view_stands_still_and_asks_for_no_frames() {
    let mut host = list(true);
    for _ in 0..3 {
        host.frame_after(16.0);
    }
    let turning = model(&host).view().0;
    host.frame_after(100.0);
    assert!(model(&host).view().0 != turning, "it turns while on screen");

    // Scroll it out of view.
    host.pan((200.0, 380.0), (200.0, 20.0), 120.0, 6);
    for _ in 0..80 {
        host.frame_after(16.0);
    }
    assert!(
        offset(&host) > 160.0,
        "scrolled past the first row: {}",
        offset(&host)
    );
    assert!(!host.ui.needs_frame(), "nothing asks for frames");
    let stopped = model(&host).view().0;
    host.frame_after(1000.0);
    assert_eq!(
        model(&host).view().0,
        stopped,
        "time stands still off screen"
    );

    // Back into view: it turns again.
    host.pan((200.0, 20.0), (200.0, 380.0), 120.0, 6);
    for _ in 0..80 {
        host.frame_after(16.0);
    }
    assert!(offset(&host) < 140.0, "{}", offset(&host));
    assert!(host.ui.needs_frame(), "it asks for frames again");
    let back = model(&host).view().0;
    host.frame_after(100.0);
    assert!(model(&host).view().0 != back, "it turns again");
}

#[test]
fn a_model_from_a_url_tells_loading_then_ready_or_failed() {
    let mut host = single(SkiaModel3D::from_url("models/dragon.glb"));
    assert_eq!(model(&host).load_state(), LoadState3D::Loading);
    assert!(
        model(&host).screen_position([0.0, 0.0, 0.0]).is_none(),
        "nothing to place before it is here"
    );
    let asked = host.deliver_assets(|url| (url == "models/dragon.glb").then(|| DRAGON.to_vec()));
    assert_eq!(asked, ["models/dragon.glb"]);
    host.frame_after(16.0);
    host.frame_after(16.0);
    assert_eq!(model(&host).load_state(), LoadState3D::Ready);
    assert!(
        model(&host).animations().len() == 8,
        "the file's moves are there"
    );
    assert_eq!(
        host.ui.state.loads,
        [LoadState3D::Loading, LoadState3D::Ready]
    );

    let mut host = single(SkiaModel3D::from_url("models/missing.glb"));
    host.deliver_assets(|_| None);
    host.settle();
    assert_eq!(model(&host).load_state(), LoadState3D::Failed);
    assert_eq!(
        host.ui.state.loads,
        [LoadState3D::Loading, LoadState3D::Failed]
    );

    // Another url later, from code.
    host.ui
        .tree
        .get_mut(host.ui.state.model)
        .unwrap()
        .set_source("models/dragon.glb");
    host.frame_after(16.0);
    host.deliver_assets(|_| Some(DRAGON.to_vec()));
    host.frame_after(16.0);
    host.frame_after(16.0);
    assert_eq!(model(&host).load_state(), LoadState3D::Ready);
    assert_eq!(host.ui.state.loads.last(), Some(&LoadState3D::Ready));
}

#[test]
fn tilt_to_pointer_turns_toward_the_mouse_and_back_home_when_it_leaves() {
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .tilt_to_pointer(20.0),
    );
    host.hover(190.0, 100.0);
    let (yaw, pitch, _) = model(&host).view();
    assert!(
        yaw < -15.0 && pitch.abs() < 1.0,
        "the face turns right toward the mouse: {yaw} {pitch}"
    );
    host.hover(100.0, 10.0);
    let (yaw, pitch, _) = model(&host).view();
    assert!(yaw.abs() < 1.0 && pitch < -15.0, "and up: {yaw} {pitch}");
    host.leave();
    host.settle();
    let (yaw, pitch, _) = model(&host).view();
    assert!(
        yaw.abs() < 0.01 && pitch.abs() < 0.01,
        "home again: {yaw} {pitch}"
    );
    // A drag does not spin it round: it only leans toward where the pointer is (x 140 of 200 =
    // 40% right of the middle, y 140 = 40% down).
    host.pan((60.0, 100.0), (140.0, 140.0), 160.0, 8);
    host.settle();
    let (yaw, pitch, _) = model(&host).view();
    assert!(
        (yaw + 8.0).abs() < 0.01 && (pitch - 8.0).abs() < 0.01,
        "{yaw} {pitch}"
    );
}

#[test]
fn a_drag_moves_the_surface_with_the_finger() {
    // A point on the near side of the ball, a little off its middle so both axes show.
    let point = [0.2, 0.2, 0.96];
    let mut host = single(SkiaModel3D::from_model(&ball()).view_angles(0.0, 0.0));
    let before = model(&host).screen_position(point).unwrap();
    host.pan((60.0, 100.0), (100.0, 100.0), 160.0, 8);
    host.settle();
    let after = model(&host).screen_position(point).unwrap();
    assert!(
        after.x > before.x + 5.0,
        "a drag to the right moves the surface right: {before:?} -> {after:?}"
    );

    // With no scroll around, a vertical drag is the model's: it tilts (the Boss fight dragon).
    let mut host = single(SkiaModel3D::from_model(&ball()).view_angles(0.0, 0.0));
    host.pan((100.0, 60.0), (100.0, 100.0), 160.0, 8);
    host.settle();
    let after = model(&host).screen_position(point).unwrap();
    assert!(
        after.y > before.y + 5.0,
        "a drag down moves the surface down: {before:?} -> {after:?}"
    );

    // In a scroll, the vertical part of a mostly sideways drag tilts it.
    let mut host = single(SkiaModel3D::from_model(&ball()).view_angles(0.0, 0.0));
    host.pan((60.0, 60.0), (100.0, 90.0), 160.0, 8);
    host.settle();
    let after = model(&host).screen_position(point).unwrap();
    assert!(
        after.y > before.y + 3.0,
        "a slanted drag tilts it too: {before:?} -> {after:?}"
    );
}

#[test]
fn a_vertical_drag_on_a_card_that_leans_toward_the_finger_scrolls_the_page() {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaLayout::column().fill_x().children(
                (0..4)
                    .map(|i| {
                        let card = SkiaModel3D::from_model(&ball())
                            .orbit(false)
                            .tilt_to_pointer(14.0)
                            .fill_x()
                            .height_request(300);
                        if i == 0 {
                            card.assign(&mut app.model)
                        } else {
                            card
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
        )
    });
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.settle();
    host.pan((200.0, 300.0), (204.0, 120.0), 160.0, 8);
    for _ in 0..40 {
        host.frame_after(16.0);
    }
    assert!(offset(&host) > 50.0, "the page scrolled: {}", offset(&host));
}

/// Two fingers apart through `spreads` (pixels between them) in one gesture, a frame per step.
fn pinch_through(host: &mut Headless<App>, spreads: &[f32]) {
    let (x, y) = (100.0, 100.0);
    let first = spreads[0];
    host.ui
        .pointer_touch(PointerKind::Down, x - first / 2.0, y, host.time_ms());
    host.ui
        .pointer_finger(1, PointerKind::Down, x + first / 2.0, y, host.time_ms());
    host.frame_after(16.0);
    for spread in &spreads[1..] {
        host.ui
            .pointer_touch(PointerKind::Move, x - spread / 2.0, y, host.time_ms());
        host.ui
            .pointer_finger(1, PointerKind::Move, x + spread / 2.0, y, host.time_ms());
        host.frame_after(16.0);
    }
    let last = spreads[spreads.len() - 1];
    host.ui
        .pointer_finger(1, PointerKind::Up, x + last / 2.0, y, host.time_ms());
    host.ui
        .pointer_touch(PointerKind::Up, x - last / 2.0, y, host.time_ms());
    host.frame_after(16.0);
}

#[test]
fn a_pinch_in_and_back_out_returns_to_the_start() {
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .pinch_zoom(true)
            .min_zoom(0.6)
            .max_zoom(2.0),
    );
    let out_and_back: Vec<f32> = (0..=8)
        .map(|i| 40.0 + 2.5 * i as f32)
        .chain((0..=8).rev().map(|i| 40.0 + 2.5 * i as f32))
        .collect();
    pinch_through(&mut host, &out_and_back);
    assert!(
        (model(&host).view().2 - 1.0).abs() < 1e-3,
        "1.5x and back: {}",
        model(&host).view().2
    );
    // Past the limit and back, in one gesture: the start again, not the limit's leftover.
    let far: Vec<f32> = (0..=12)
        .map(|i| 40.0 + 10.0 * i as f32)
        .chain((0..=12).rev().map(|i| 40.0 + 10.0 * i as f32))
        .collect();
    pinch_through(&mut host, &far);
    assert!(
        (model(&host).view().2 - 1.0).abs() < 1e-3,
        "4x past min_zoom and back: {}",
        model(&host).view().2
    );
    // 4x out stays at the limit.
    pinch_through(
        &mut host,
        &(0..=12).map(|i| 40.0 + 10.0 * i as f32).collect::<Vec<_>>(),
    );
    assert_eq!(model(&host).view().2, 0.6);
}

#[test]
fn a_pinch_does_not_turn_the_model() {
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .pinch_zoom(true)
            .min_zoom(0.6)
            .max_zoom(2.0),
    );
    let (x, y) = (100.0, 100.0);
    host.ui
        .pointer_touch(PointerKind::Down, x - 20.0, y, host.time_ms());
    host.ui
        .pointer_finger(1, PointerKind::Down, x + 20.0, y + 10.0, host.time_ms());
    host.frame_after(16.0);
    for i in 1..=8 {
        let d = 20.0 + 6.0 * i as f32;
        host.ui
            .pointer_touch(PointerKind::Move, x - d, y - i as f32, host.time_ms());
        host.ui.pointer_finger(
            1,
            PointerKind::Move,
            x + d,
            y + 10.0 + i as f32,
            host.time_ms(),
        );
        host.frame_after(16.0);
    }
    // One finger lifts first, the other moves on a little and lifts.
    host.ui
        .pointer_finger(1, PointerKind::Up, x + 68.0, y + 18.0, host.time_ms());
    host.frame_after(16.0);
    for i in 1..=4 {
        host.ui.pointer_touch(
            PointerKind::Move,
            x - 68.0 + 3.0 * i as f32,
            y - 8.0,
            host.time_ms(),
        );
        host.frame_after(16.0);
    }
    host.ui
        .pointer_touch(PointerKind::Up, x - 56.0, y - 8.0, host.time_ms());
    host.settle();
    let (yaw, pitch, zoom) = model(&host).view();
    assert!(zoom < 1.0, "it zoomed: {zoom}");
    assert!(
        yaw.abs() < 0.01 && pitch.abs() < 0.01,
        "no turn from a pinch: yaw {yaw}, pitch {pitch}"
    );
    // A one-finger drag afterwards turns it as before.
    host.pan((100.0, 100.0), (160.0, 100.0), 160.0, 8);
    assert!(model(&host).view().0.abs() > 1.0, "a drag turns it");
}

#[test]
fn two_taps_go_home_also_in_a_page_with_markers_over_the_model() {
    // The gallery's product viewer: a clipped stage in a scrolling page, the model in a slot, a
    // layer of tappable markers over it.
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaLayout::column().fill_x().spacing(20).children((
                SkiaShape::new()
                    .width_request(300)
                    .height_request(240)
                    .is_clipped_to_bounds(true)
                    .children((
                        SkiaLayout::new()
                            .fill()
                            .children((SkiaModel3D::from_model(&ball())
                                .view_angles(30.0, 10.0)
                                .pinch_zoom(true)
                                .reset_on_double_tap(true)
                                .fill()
                                .assign(&mut app.model),)),
                        SkiaLayout::new().fill().children((SkiaShape::new()
                            .width_request(26)
                            .height_request(26)
                            .left(10)
                            .top(10)
                            .on_tapped(|_me, _app: &mut App, _cx| {}),)),
                    )),
                SkiaShape::new().height_request(900),
            )),
        )
    });
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.settle();
    host.pan((100.0, 120.0), (200.0, 122.0), 160.0, 8);
    host.settle();
    assert!(
        (model(&host).view().0.rem_euclid(360.0) - 30.0).abs() > 5.0,
        "turned: {:?}",
        model(&host).view()
    );
    // A mouse double click: down, up, and again 120 ms later, a frame after each event.
    for at in [0.0, 30.0, 150.0, 180.0] {
        let kind = if at == 0.0 || at == 150.0 {
            PointerKind::Down
        } else {
            PointerKind::Up
        };
        host.ui.pointer(kind, 150.0, 120.0, host.time_ms());
        host.frame_after(30.0);
    }
    host.settle();
    assert!(
        (model(&host).view().0.rem_euclid(360.0) - 30.0).abs() < 0.01,
        "home: {:?}",
        model(&host).view()
    );
}

/// Controls asking for the same url share one fetch and one copy of the scene, also one asking
/// after it arrived; a scene layer takes models from urls the same way.
#[test]
fn controls_of_one_url_share_one_fetch_and_one_copy() {
    #[derive(Default)]
    struct Two {
        a: Handle<SkiaModel3D>,
        b: Handle<SkiaModel3D>,
        c: Handle<SkiaModel3D>,
        layer: Handle<SkiaScene3D>,
    }
    let ui = Ui::new(Two::default(), |app: &mut Two| {
        SkiaLayout::column().children((
            SkiaModel3D::from_url("models/dragon.glb")
                .width_request(100)
                .height_request(100)
                .assign(&mut app.a),
            SkiaModel3D::from_url("models/dragon.glb")
                .width_request(100)
                .height_request(100)
                .assign(&mut app.b),
            SkiaScene3D::new()
                .model_url("dragon", "models/dragon.glb")
                .width_request(100)
                .height_request(100)
                .assign(&mut app.layer),
        ))
    });
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.settle();
    let asked = host.deliver_assets(|url| (url == "models/dragon.glb").then(|| DRAGON.to_vec()));
    assert_eq!(asked, ["models/dragon.glb"], "one fetch");
    host.frame_after(16.0);
    host.frame_after(16.0);
    let (a, b) = (host.ui.state.a, host.ui.state.b);
    assert_eq!(
        host.ui.tree.find::<SkiaModel3D>(a).unwrap().load_state(),
        LoadState3D::Ready
    );
    assert_eq!(
        host.ui.tree.find::<SkiaModel3D>(b).unwrap().load_state(),
        LoadState3D::Ready
    );
    let layer = host.ui.state.layer;
    assert!(
        host.ui
            .tree
            .get_mut(layer)
            .unwrap()
            .add("one", "dragon", 50.0, 50.0, 40.0),
        "the layer has the model"
    );

    // One more control later: the copy is there, no fetch.
    let c = &mut host.ui.state.c;
    let mut late = SkiaModel3D::from_url("models/dragon.glb")
        .width_request(100)
        .height_request(100);
    late = late.assign(c);
    let root = host.ui.tree.root().expect("a root");
    host.ui.tree.add_child(root, late);
    host.frame_after(16.0);
    host.frame_after(16.0);
    assert!(host.deliver_assets(|_| None).is_empty(), "no second fetch");
    assert_eq!(
        host.ui
            .tree
            .find::<SkiaModel3D>(host.ui.state.c)
            .unwrap()
            .load_state(),
        LoadState3D::Ready
    );
}

/// What the app set on a model from a url before it arrived holds once it is there: the animation
/// to start with, not playing, the speed.
#[test]
fn a_url_model_keeps_its_start_animation_and_playing() {
    let mut host = single(
        SkiaModel3D::from_url("models/dragon.glb")
            .animation("CharacterArmature|Death")
            .playing(false)
            .speed(0.5),
    );
    host.deliver_assets(|_| Some(DRAGON.to_vec()));
    host.frame_after(16.0);
    host.frame_after(16.0);
    assert_eq!(model(&host).load_state(), LoadState3D::Ready);
    assert_eq!(
        model(&host).current_animation(),
        Some("CharacterArmature|Death")
    );
    // Not playing: it stands still and asks for no frames (it would play the first animation).
    host.frame_after(16.0);
    assert!(
        !host.ui.needs_frame(),
        "it plays although the app said not to"
    );
}

/// A fast drag to the right across the model, let go.
fn swipe(host: &mut Headless<App>) {
    host.pan((40.0, 100.0), (160.0, 100.0), 80.0, 6);
}

fn yaw(host: &Headless<App>) -> f32 {
    model(host).view().0
}

#[test]
fn a_flung_model_keeps_turning_slows_and_stops_and_a_press_catches_it() {
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .fling(true),
    );
    swipe(&mut host);
    let released = yaw(&host);
    host.frame_after(100.0);
    let first = yaw(&host) - released;
    assert!(first.abs() > 1.0, "it turns on after the release: {first}");
    host.frame_after(100.0);
    let second = yaw(&host) - released - first;
    assert!(
        second.abs() < first.abs() && second * first > 0.0,
        "the same way, slower: {first} then {second}"
    );
    for _ in 0..120 {
        host.frame_after(50.0);
    }
    let stopped = yaw(&host);
    host.frame_after(500.0);
    assert!((yaw(&host) - stopped).abs() < 0.01, "it stopped");
    // A press catches a new fling at once.
    swipe(&mut host);
    host.frame_after(16.0);
    host.ui
        .pointer(PointerKind::Down, 100.0, 100.0, host.time_ms());
    host.frame_after(16.0);
    let caught = yaw(&host);
    host.frame_after(200.0);
    assert!(
        (yaw(&host) - caught).abs() < 0.01,
        "held still under the press"
    );
}

#[test]
fn without_fling_a_released_model_stands_still() {
    let mut host = single(SkiaModel3D::from_model(&ball()).view_angles(0.0, 0.0));
    swipe(&mut host);
    let released = yaw(&host);
    host.frame_after(200.0);
    assert!((yaw(&host) - released).abs() < 0.01);
}

/// Turned away from home by a drag, then left to rest.
fn turned(host: &mut Headless<App>) -> f32 {
    let t = host.time_ms();
    host.ui.pointer_touch(PointerKind::Down, 100.0, 100.0, t);
    for i in 1..=6 {
        host.ui.pointer_touch(
            PointerKind::Move,
            100.0 + i as f32 * 15.0,
            100.0,
            t + i as f64 * 16.0,
        );
        host.frame_after(16.0);
    }
    let t = host.time_ms();
    host.ui.pointer_touch(PointerKind::Up, 190.0, 100.0, t);
    for _ in 0..120 {
        host.frame_after(16.0);
    }
    model(host).view().0
}

/// One tap (down and up 40 ms apart) at `at` ms, queued, not processed yet.
fn tap_at(host: &mut Headless<App>, at: f64) {
    host.ui.pointer_touch(PointerKind::Down, 100.0, 100.0, at);
    host.ui
        .pointer_touch(PointerKind::Up, 100.0, 100.0, at + 40.0);
}

/// A double tap is two taps close in the time they HAPPENED (the input's time), not in the time
/// the app got to them: on a slow frame (iOS Safari) both arrive in one late frame, or the second
/// one a long frame after the first (DrawnUi.Net ae6bd9ef).
#[test]
fn a_double_tap_counts_by_when_the_taps_happened() {
    // Close together when they happened, handled a second apart: a double tap, the view goes home.
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .reset_on_double_tap(true),
    );
    let yaw = turned(&mut host);
    assert!(yaw.abs() > 5.0, "the drag turned it: {yaw}");
    let t = host.time_ms() + 16.0;
    tap_at(&mut host, t);
    host.frame_after(16.0);
    tap_at(&mut host, t + 150.0);
    host.frame_after(1000.0);
    for _ in 0..120 {
        host.frame_after(16.0);
    }
    assert!(
        model(&host).view().0.abs() < 0.5,
        "back home after a double tap handled late: {}",
        model(&host).view().0
    );

    // A second apart when they happened, handled in the same frame: two single taps, it stays.
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .view_angles(0.0, 0.0)
            .reset_on_double_tap(true),
    );
    let yaw = turned(&mut host);
    let t = host.time_ms() + 16.0;
    tap_at(&mut host, t);
    tap_at(&mut host, t + 1000.0);
    host.frame_after(1100.0);
    for _ in 0..120 {
        host.frame_after(16.0);
    }
    assert!(
        (model(&host).view().0 - yaw).abs() < 0.5,
        "two slow taps do not reset: {yaw} -> {}",
        model(&host).view().0
    );
}

#[test]
fn an_app_camera_replaces_the_framed_view_and_a_follow_catches_up() {
    // From the right of the ball, looking at its middle: its right side faces the viewer.
    let camera = Camera3D::new([6.0, 0.0, 0.0], [0.0, 0.0, 0.0], 40.0, 0.1, 100.0);
    let mut host = single(
        SkiaModel3D::from_model(&ball())
            .camera(camera)
            .pinch_zoom(true)
            .reset_on_double_tap(true),
    );
    let middle = model(&host).screen_position([0.0, 0.0, 0.0]).unwrap();
    assert!(
        (middle.x - 100.0).abs() < 0.5 && (middle.y - 100.0).abs() < 0.5,
        "{middle:?}"
    );
    assert!(
        !model(&host)
            .screen_position([1.0, 0.0, 0.0])
            .unwrap()
            .occluded,
        "the side toward the camera shows"
    );
    assert!(
        model(&host)
            .screen_position([-1.0, 0.0, 0.0])
            .unwrap()
            .occluded,
        "the far side is hidden"
    );
    assert_eq!(model(&host).node_position("ball"), Some([0.0, 0.0, 0.0]));

    // A follow glides there in about a second, whatever the frame rate.
    let target = [3.0, 0.0, 0.0];
    let (mut a, mut b) = (camera, camera);
    for _ in 0..60 {
        a = a.follow(target, [0.0, 2.0, 6.0], 1.0 / 60.0, 5.0);
    }
    for _ in 0..30 {
        b = b.follow(target, [0.0, 2.0, 6.0], 1.0 / 30.0, 5.0);
    }
    for k in 0..3 {
        assert!(
            (a.position[k] - b.position[k]).abs() < 1e-3
                && (a.look_at[k] - b.look_at[k]).abs() < 1e-3,
            "{a:?} {b:?}"
        );
    }
    assert!((a.look_at[0] - 3.0).abs() < 0.05, "{a:?}");

    // Drags, the wheel and double taps leave the app's view alone (no orbit(false) needed).
    let view = model(&host).view();
    host.pan((60.0, 100.0), (140.0, 140.0), 160.0, 8);
    drawnui::App::wheel_zoom(&mut host.ui);
    host.wheel(100.0, 100.0, 2.0);
    host.tap(100.0, 100.0);
    host.tap(100.0, 100.0);
    host.settle();
    assert_eq!(
        model(&host).view(),
        view,
        "the hidden framed view did not move"
    );
    let middle = model(&host).screen_position([0.0, 0.0, 0.0]).unwrap();
    assert!((middle.x - 100.0).abs() < 0.5, "{middle:?}");

    // Back to the framed view: the front of the ball faces the viewer again.
    let handle = host.ui.state.model;
    host.ui.tree.get_mut(handle).unwrap().set_camera(None);
    host.settle();
    assert!(
        !model(&host)
            .screen_position([0.0, 0.0, 1.0])
            .unwrap()
            .occluded
    );
}
