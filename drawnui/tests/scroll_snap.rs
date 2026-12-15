//! `track_index_position`, `current_index` and `snap_to_children` of SkiaScroll, with the numbers
//! of a probe on the React engine (DrawnUi.React `dist` in node: its Canvas frame loop and pointer
//! handling copied, the robot of `Headless`, 16 ms frames) over the scenes of HelloMaui's
//! ScrollPage: a horizontal strip of 10 tiles and a column of 16 rows.
//!
//! React rules (GetIndexHit, Snap): the child under a point of the viewport, the point
//! `track_index_position_offset` into it for Start, its middle, or that far before its end; the
//! children as they are drawn, their padding included, a child that starts on the point counts,
//! one that ends there does not. A snap follows a pan, a fling, a bounce, the wheel and an animated
//! scroll from code, once per press, over 600 ms on the ScrollTo curve, and not for 2 points or
//! less. React reads the child under the point one scroll step late (the rects of the frame before);
//! here it is the child under the point where the content is.
//!
//! The fling numbers here are the React and C# reference curves, made with the earlier defaults:
//! every scroll sets them (friction 0.3, 3000 points per second); the defaults have their own test.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    indexes: Vec<Option<usize>>,
}

type Host = Headless<App>;

fn host_of(width: f32, height: f32, scale: f32, scroll: Build<SkiaScroll>) -> Host {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let scroll = scroll.on_index_changed(|_me, app: &mut App, _cx, index| app.indexes.push(index));
        SkiaLayout::new().fill().children((scroll.assign(&mut app.scroll),))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), (width * scale) as i32, (height * scale) as i32, scale);
    host.settle();
    host
}

/// ScrollPage card 6: a 400 x 120 horizontal scroll over 10 tiles of 200 x 100, 12 apart, in a
/// row with a padding of 8. The tiles stand at 8, 220, 432, ...; 1724 points of travel.
fn strip(snap: SnapToChildrenType, track: RelativePositionType, scale: f32) -> Host {
    let tiles: Vec<Build<SkiaShape>> = (0..10).map(|_| SkiaShape::new().width_request(200).height_request(100).background_color(Color::RED)).collect();
    let scroll = SkiaScroll::new().friction_scrolled(0.3).max_velocity(3000.0).orientation(ScrollOrientation::Horizontal).fill_x().height_request(120);
    host_of(400.0, 200.0, scale, scroll.snap_to_children(snap).track_index_position(track).content(SkiaLayout::row().spacing(12).padding(8).children(tiles)))
}

/// ScrollPage card 7: a 300 x 180 vertical scroll over 16 rows of 40, 6 apart, in a column with
/// a padding of 8. The rows stand at 8, 54, 100, ...; 566 points of travel.
fn column(snap: SnapToChildrenType, track: RelativePositionType, scale: f32) -> Host {
    let rows: Vec<Build<SkiaShape>> = (0..16).map(|_| SkiaShape::new().fill_x().height_request(40).background_color(Color::RED)).collect();
    let scroll = SkiaScroll::new().friction_scrolled(0.3).max_velocity(3000.0).fill_x().height_request(180);
    let content = SkiaLayout::column().spacing(6).padding(8).fill_x().children(rows);
    host_of(300.0, 300.0, scale, scroll.snap_to_children(snap).track_index_position(track).content(content))
}

fn scroll(host: &Host) -> &SkiaScroll {
    host.ui.tree.find(host.ui.state.scroll).unwrap()
}

/// The offset along the scroll axis.
fn at(host: &Host) -> f32 {
    let scroll = scroll(host);
    if scroll.p.orientation == ScrollOrientation::Horizontal { scroll.viewport_offset_x() } else { scroll.viewport_offset_y() }
}

fn jump(host: &mut Host, to: f32) {
    let (id, horizontal) = (host.ui.state.scroll, scroll(host).p.orientation == ScrollOrientation::Horizontal);
    let (x, y) = if horizontal { (to, 0.0) } else { (0.0, to) };
    host.ui.tree.cx().scroll_to(id, x, y, 0);
    host.settle();
}

/// Frames until nothing moves, 16 ms apart: the offset after every frame, up to its last change.
fn run(host: &mut Host) -> Vec<f32> {
    let mut trace = Vec::new();
    while host.ui.needs_frame() && trace.len() < 900 {
        host.frame_after(16.0);
        trace.push(at(host));
    }
    while trace.len() > 1 && trace[trace.len() - 1] == trace[trace.len() - 2] {
        trace.pop();
    }
    trace
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.01
}

/// The trace has this length and ends with these values, the last of them the rest.
fn assert_ends(trace: &[f32], length: usize, expected: &[f32]) {
    assert_eq!(trace.len(), length, "{trace:?}");
    let tail = &trace[trace.len() - expected.len()..];
    for (i, (actual, expected)) in tail.iter().zip(expected).enumerate() {
        assert!(close(*actual, *expected), "{i} from the start of the tail: {actual} instead of {expected}; tail {tail:?}");
    }
}

fn assert_indexes(host: &mut Host, expected: &[(f32, Option<usize>)]) {
    for &(offset, index) in expected {
        jump(host, offset);
        assert_eq!(scroll(host).current_index(), index, "at {offset}");
    }
}

/// The probe's slow pan: 80 points to the left in 640 ms.
fn slow_pan(host: &mut Host) {
    host.pan((300.0, 60.0), (220.0, 60.0), 640.0, 16);
}

// ---------------------------------------------------------------- the tracked child

#[test]
fn the_center_of_a_strip_tracks_the_tile_under_it() {
    let mut host = strip(SnapToChildrenType::Disabled, RelativePositionType::Center, 1.0);
    // As React: looked up when the content moved, nothing before.
    assert_eq!((at(&host), scroll(&host).current_index()), (0.0, None));
    // The point is 200 into the viewport; the tiles are drawn at 8..208, 220..420, 432..632.
    let expected = [(-10.0, None), (-13.0, None), (-112.0, Some(1)), (-126.0, Some(1)), (-224.0, None), (-225.0, None)];
    assert_indexes(&mut host, &expected);
    assert_indexes(&mut host, &[(-300.0, Some(2)), (-1000.0, Some(5)), (-1716.0, Some(9)), (0.0, Some(0))]);
    // The handler saw every change.
    assert_eq!(host.ui.state.indexes, [Some(1), None, Some(2), Some(5), Some(9), Some(0)]);
}

#[test]
fn the_start_the_end_and_the_center_of_a_column_track_a_row() {
    // The rows as drawn: 8..48, 54..94, 100..140, ... Start is 8 points into the viewport.
    let mut host = column(SnapToChildrenType::Disabled, RelativePositionType::Start, 1.0);
    assert_eq!(scroll(&host).current_index(), None);
    let expected = [(-9.0, Some(0)), (-47.0, Some(1)), (-55.0, Some(1)), (-100.0, Some(2)), (-300.0, Some(6)), (-570.0, Some(12))];
    assert_indexes(&mut host, &expected);
    assert_eq!(at(&host), -566.0);

    // End: 8 points before the end of the 180 of the viewport; a row that ends on it does not count.
    let mut host = column(SnapToChildrenType::Disabled, RelativePositionType::End, 1.0);
    assert_indexes(&mut host, &[(-10.0, Some(3)), (-20.0, Some(4)), (-40.0, Some(4)), (-100.0, Some(5)), (-566.0, None)]);

    // Center: 90 into the viewport.
    let mut host = column(SnapToChildrenType::Disabled, RelativePositionType::Center, 1.0);
    assert_indexes(&mut host, &[(-10.0, Some(2)), (-40.0, Some(2)), (-100.0, None), (-566.0, Some(14))]);

    // The same points at scale 2.
    let mut host = column(SnapToChildrenType::Disabled, RelativePositionType::Start, 2.0);
    assert_indexes(&mut host, &[(-9.0, Some(0)), (-48.0, Some(1)), (-54.0, Some(1)), (-100.0, Some(2))]);
}

#[test]
fn without_a_tracked_point_there_is_no_current_child() {
    let mut host = column(SnapToChildrenType::Side, RelativePositionType::None, 1.0);
    assert_indexes(&mut host, &[(0.0, None), (-30.0, None), (-100.0, None)]);
    assert!(host.ui.state.indexes.is_empty());
    // Turned on later, it is looked up at the next scroll, as React does.
    let id = host.ui.state.scroll;
    host.ui.tree.get_mut(id).unwrap().set_track_index_position(RelativePositionType::Start);
    host.settle();
    assert_eq!(scroll(&host).current_index(), None);
    jump(&mut host, -101.0);
    assert_eq!(scroll(&host).current_index(), Some(2));
}

#[test]
fn a_pan_reports_every_row_that_passes_the_tracked_point() {
    let mut host = column(SnapToChildrenType::Disabled, RelativePositionType::Start, 1.0);
    // The probe: 100 points up in 640 ms, then the fling.
    host.fling((150.0, 150.0), (150.0, 50.0), 640.0, 16);
    assert_eq!(host.ui.state.indexes, [Some(0), None, Some(1), None, Some(2), None, Some(3)]);
    assert_eq!(at(&host), -156.0);
    assert_eq!(scroll(&host).current_index(), Some(3));
}

// ---------------------------------------------------------------- snapping

#[test]
fn a_slow_pan_lets_its_fling_end_on_a_pixel_within_2_points_of_the_center() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    slow_pan(&mut host);
    assert!(close(at(&host), -79.118), "{}", at(&host));
    let trace = run(&mut host);
    // Below scale 1.5 the slow tail eases onto a whole pixel (C# ScrollFlingAnimator): at rest on
    // -122 after 38 frames, 2 points from the center of tile 1, which no snap moves (C# snaps only
    // past 2 pixels).
    assert_ends(&trace, 38, &[-116.855, -117.583, -118.255, -118.872, -119.433, -119.938, -120.389, -120.784, -121.123, -121.407, -121.636, -121.809, -121.927, -121.989, -122.0]);
    assert_eq!((at(&host), scroll(&host).current_index()), (-122.0, Some(1)));
    assert!(!host.ui.needs_frame());
}

#[test]
fn a_pan_released_without_a_fling_snaps_at_once() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    jump(&mut host, -150.0);
    // 8 points left in 640 ms, too slow to fling (the probe's 4 points are under the 5 a drag
    // needs to start: a click now).
    host.pan((300.0, 60.0), (292.0, 60.0), 640.0, 4);
    assert!(close(at(&host), -157.565), "{}", at(&host));
    assert!(!scroll(&host).is_user_panning());
    let trace = run(&mut host);
    assert!(close(trace[0], -155.454) && close(trace[1], -153.442), "{:?}", &trace[..3]);
    assert_eq!(trace.len(), 38);
    assert_eq!(trace[trace.len() - 1], -120.0, "snapped to the tile");
}

#[test]
fn a_fling_snaps_to_the_tile_it_ends_on() {
    // The probe: flicks of 100 ms; frames, where the strip rests, the tile there. Below scale 1.5
    // each fling ends on a whole pixel (C#), and the tile there is centered.
    for (distance, after, frames, rest, index) in [
        (60.0, -57.883, 109, -332.0, Some(2)),
        (90.0, -86.824, 118, -544.0, Some(3)),
        (120.0, -115.765, 124, -544.0, Some(3)),
        (150.0, -144.706, 128, -756.0, Some(4)),
        (180.0, -173.648, 132, -968.0, Some(5)),
    ] {
        let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
        host.pan((300.0, 60.0), (300.0 - distance, 60.0), 100.0, 5);
        assert!(close(at(&host), after), "flick {distance}: {}", at(&host));
        let trace = run(&mut host);
        assert!(trace.len() == frames && at(&host) == rest, "flick {distance}: {} frames, at {}", trace.len(), at(&host));
        assert_eq!(scroll(&host).current_index(), index, "flick {distance}");
    }
    // The flick of 200 in 60 ms from the rest at -122: to the center of tile 8.
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    host.fling((300.0, 60.0), (220.0, 60.0), 640.0, 16);
    assert_eq!(at(&host), -122.0);
    host.pan((300.0, 60.0), (100.0, 60.0), 60.0, 6);
    assert!(close(at(&host), -316.118), "{}", at(&host));
    let trace = run(&mut host);
    assert_ends(&trace, 143, &[-1609.049, -1608.553, -1608.08, -1607.629, -1607.199, -1606.79, -1606.399, -1606.027, -1605.673, -1605.335, -1605.013, -1604.706, -1604.413, -1604.134, -1604.0]);
    assert_eq!(scroll(&host).current_index(), Some(8));

    // The same flick from the start: every tile and gap that passes the center.
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    host.fling((300.0, 60.0), (100.0, 60.0), 60.0, 6);
    assert_eq!(at(&host), -1604.0);
    let seen = &host.ui.state.indexes;
    assert_eq!(seen.last(), Some(&Some(8)));
    assert!((1..=8).all(|i| seen.contains(&Some(i))), "{seen:?}");
}

#[test]
fn side_snaps_the_start_or_the_end_of_the_tile_to_the_tracked_point() {
    // Start: 8 points into the viewport. Tile 0 is there at the end of the fling; it goes back.
    let mut host = strip(SnapToChildrenType::Side, RelativePositionType::Start, 1.0);
    slow_pan(&mut host);
    let trace = run(&mut host);
    assert_ends(&trace, 77, &[-22.001, -19.838, -17.776, -15.812, -13.939, -12.155, -10.454, -8.833, -7.288, -5.816, -4.413, -3.075, -1.801, -0.586, 0.0]);
    assert_eq!(scroll(&host).current_index(), Some(0));
    // The flick of 200: tile 7 starts 8 points into the viewport.
    host.pan((300.0, 60.0), (100.0, 60.0), 60.0, 6);
    let trace = run(&mut host);
    assert_ends(&trace, 143, &[-1488.689, -1488.228, -1487.789, -1487.37, -1486.971, -1486.59, -1486.228, -1485.882, -1485.553, -1485.24, -1484.94, -1484.655, -1484.384, -1484.125, -1484.0]);
    assert_eq!(scroll(&host).current_index(), Some(7));

    // End: 392 into the viewport; the end of tile 2 goes there.
    let mut host = strip(SnapToChildrenType::Side, RelativePositionType::End, 1.0);
    slow_pan(&mut host);
    let trace = run(&mut host);
    assert_ends(&trace, 77, &[-218.721, -220.813, -222.806, -224.707, -226.518, -228.244, -229.889, -231.456, -232.951, -234.375, -235.732, -237.026, -238.258, -239.433, -240.0]);

    // Center with the point at the start: Center measures the middle of the tile from the middle,
    // and -122 is within 2 points of it.
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Start, 1.0);
    slow_pan(&mut host);
    let trace = run(&mut host);
    assert_ends(&trace, 38, &[-116.855, -117.583, -118.255, -118.872, -119.433, -119.938, -120.389, -120.784, -121.123, -121.407, -121.636, -121.809, -121.927, -121.989, -122.0]);
}

#[test]
fn the_snap_is_the_same_points_at_scale_2() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 2.0);
    host.pan((600.0, 120.0), (440.0, 120.0), 640.0, 16);
    assert!(close(at(&host), -79.118), "{}", at(&host));
    let trace = run(&mut host);
    assert_ends(&trace, 136, &[-122.512, -122.265, -122.03, -121.805, -121.591, -121.388, -121.194, -121.008, -120.832, -120.664, -120.504, -120.351, -120.206, -120.067, -120.0]);
    assert_eq!((at(&host), scroll(&host).current_index()), (-120.0, Some(1)));
}

#[test]
fn a_jump_does_not_snap_the_wheel_and_an_animated_scroll_do() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    for offset in [-30.0, -130.0, -260.0, -1000.0, 0.0] {
        jump(&mut host, offset);
        assert_eq!(at(&host), offset);
    }
    // A notch goes to -150, then the snap centers tile 1.
    assert!(host.wheel(200.0, 60.0, -1.0));
    host.settle();
    assert_eq!((at(&host), scroll(&host).current_index()), (-120.0, Some(1)));
    host.tap(200.0, 60.0);
    assert_eq!(at(&host), -120.0);
    jump(&mut host, 0.0);
    let id = host.ui.state.scroll;
    host.ui.tree.cx().scroll_to(id, -150.0, 0.0, 300);
    host.settle();
    assert_eq!((at(&host), scroll(&host).current_index()), (-120.0, Some(1)));
}

#[test]
fn a_pull_past_the_start_comes_back_to_the_start() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    host.pan((100.0, 60.0), (200.0, 60.0), 640.0, 16);
    assert!(close(at(&host), 47.882), "{}", at(&host));
    host.settle();
    assert_eq!((at(&host), scroll(&host).current_index()), (0.0, Some(0)));
}

#[test]
fn a_press_takes_the_content_from_a_snap() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    slow_pan(&mut host);
    // During the fling (it runs to frame 38): a press stops it where it is.
    for _ in 0..20 {
        host.frame_after(16.0);
    }
    let time = host.time_ms();
    host.ui.pointer(drawnui::PointerKind::Down, 200.0, 60.0, time);
    for _ in 0..20 {
        host.frame_after(16.0);
    }
    let held = at(&host);
    assert!(close(held, -113.295), "{held}");
    // Let go without a move: nothing snaps.
    let time = host.time_ms();
    host.ui.pointer(drawnui::PointerKind::Up, 200.0, 60.0, time);
    host.settle();
    assert_eq!(at(&host), held);
}

#[test]
fn a_column_snaps_by_the_same_rules() {
    // The probe's pan: 30 points up in 640 ms.
    let pan = |host: &mut Host| {
        host.pan((150.0, 150.0), (150.0, 120.0), 640.0, 16);
        assert!(close(at(host), -29.669), "{}", at(host));
        run(host)
    };
    // Side + Start: the fling ends on -38 (on a whole pixel, C#), row 0 under the point; its start
    // goes there.
    let mut host = column(SnapToChildrenType::Side, RelativePositionType::Start, 1.0);
    let trace = pan(&mut host);
    assert_ends(&trace, 56, &[-6.853, -6.179, -5.537, -4.925, -4.342, -3.786, -3.256, -2.751, -2.27, -1.812, -1.374, -0.958, -0.561, -0.182, 0.0]);
    assert_eq!(scroll(&host).current_index(), Some(0));

    // Side + End: 172 into the viewport; the end of row 4 goes there.
    let mut host = column(SnapToChildrenType::Side, RelativePositionType::End, 1.0);
    let trace = pan(&mut host);
    assert_ends(&trace, 56, &[-56.033, -56.423, -56.794, -57.149, -57.486, -57.808, -58.115, -58.407, -58.686, -58.951, -59.204, -59.445, -59.675, -59.894, -60.0]);

    // Center + Center: the fling ends on -30, row 2 in the middle of the viewport, within 2 points
    // of its center: no snap.
    let mut host = column(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    let trace = pan(&mut host);
    assert!(trace.len() == 56 && at(&host) == -30.0, "{} {}", trace.len(), at(&host));
    assert_eq!(scroll(&host).current_index(), Some(2));

    // A pull past the start ends at the start.
    let mut host = column(SnapToChildrenType::Side, RelativePositionType::Start, 1.0);
    host.pan((150.0, 50.0), (150.0, 150.0), 640.0, 16);
    host.settle();
    assert_eq!(at(&host), 0.0);
}

#[test]
fn the_wheel_takes_a_fling_over_and_its_step_snaps() {
    let mut host = strip(SnapToChildrenType::Center, RelativePositionType::Center, 1.0);
    host.pan((300.0, 60.0), (100.0, 60.0), 60.0, 6);
    for _ in 0..5 {
        host.frame_after(16.0);
    }
    assert!(close(at(&host), -477.854), "{}", at(&host));
    // One notch back: the C# step, 150 points from where the content is (React: from where the
    // fling was going, then tile 7 at -1392), then the snap to the tile there.
    assert!(host.wheel(200.0, 60.0, 1.0));
    host.settle();
    assert_eq!((at(&host), scroll(&host).current_index()), (-332.0, Some(2)));
}
