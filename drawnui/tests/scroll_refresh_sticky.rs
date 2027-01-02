//! Pull to refresh under a header (C# RefreshStickyHeaderTests): a sticky header drawn over the
//! content pushes the indicator's area down by its size, and the indicator never covers it; no
//! header, a header that moves with the content and a header behind it keep the indicator at the
//! start of the scroll.

use drawnui::PointerKind;
use drawnui::prelude::*;
use drawnui::testing::Headless;

const GREEN: Color = Color::from_rgb(0, 128, 0);
const RED: Color = Color::from_rgb(220, 0, 0);
const HEADER: f32 = 40.0;
const SCALE: f32 = 1.0;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    indicator: Handle<SkiaShape>,
}

type Host = Headless<App>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Header {
    None,
    Moving,
    Sticky,
    Behind,
}

fn scene(header: Header) -> Host {
    scene_with(header, false)
}

fn scene_with(header: Header, refreshing: bool) -> Host {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        let rows: Vec<Build<SkiaShape>> = (0..12).map(|_| SkiaShape::new().fill_x().height_request(40).background_color(Color::BLUE)).collect();
        let indicator = SkiaShape::new().fill_x().height_request(50).background_color(GREEN).assign(&mut app.indicator);
        let mut scroll = SkiaScroll::new().fill_x().height_request(220).background_color(Color::WHITE);
        scroll = scroll.refresh_enabled(true).refresh_distance_limit(60.0).refresh_indicator(indicator);
        scroll = scroll.on_refresh(|_me, _app: &mut App, _cx| {}).is_refreshing(refreshing);
        if header != Header::None {
            scroll = scroll
                .header(SkiaShape::new().fill_x().height_request(HEADER).background_color(RED))
                .header_sticky(header == Header::Sticky || header == Header::Behind)
                .header_behind(header == Header::Behind);
        }
        let scroll = scroll.assign(&mut app.scroll).content(SkiaLayout::column().spacing(0).fill_x().children(rows));
        SkiaLayout::new().fill().children((scroll,))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 300, 300, SCALE);
    host.settle();
    host
}

fn pointer(host: &mut Host, kind: PointerKind, x: f32, y: f32) {
    let time = host.time_ms();
    host.ui.pointer(kind, x, y, time);
    host.frame_after(16.0);
}

/// Where the indicator's top stands on the canvas (its area plus its slide), points.
fn indicator_top(host: &Host) -> f32 {
    let base = host.ui.tree.base(host.ui.state.indicator).unwrap();
    base.rect.top / SCALE + base.p.translation_y
}

/// Pulls down 10 points a move from y 100; after each move the indicator's top and, for a sticky
/// header, whether every pixel of the header column is still red.
fn pull(host: &mut Host, moves: usize) -> Vec<(f32, bool)> {
    pointer(host, PointerKind::Down, 150.0, 100.0);
    (1..=moves)
        .map(|step| {
            pointer(host, PointerKind::Move, 150.0, 100.0 + step as f32 * 10.0);
            let clean = (0..HEADER as i32).all(|y| {
                let c = host.pixel(150, y);
                c.r() > 180 && c.g() < 60 && c.b() < 60
            });
            (indicator_top(host), clean)
        })
        .collect()
}

#[test]
fn a_sticky_header_pushes_the_indicator_down_and_is_never_covered() {
    let plain = pull(&mut scene(Header::None), 12);
    let sticky = pull(&mut scene(Header::Sticky), 12);
    for (i, ((top, _), (sticky_top, clean))) in plain.iter().zip(&sticky).enumerate() {
        assert!((sticky_top - top - HEADER).abs() < 0.01, "move {i}: {sticky_top} instead of {}", top + HEADER);
        assert!(clean, "move {i}: the indicator covers the sticky header");
    }
    // The indicator did slide in: the test looked at frames where it shows.
    assert!(plain.last().unwrap().0 > -50.0 + 1.0);
}

#[test]
fn other_headers_keep_the_indicator_at_the_start() {
    let plain: Vec<f32> = pull(&mut scene(Header::None), 12).into_iter().map(|(top, _)| top).collect();
    for header in [Header::Moving, Header::Behind] {
        let tops: Vec<f32> = pull(&mut scene(header), 12).into_iter().map(|(top, _)| top).collect();
        for (i, (a, b)) in plain.iter().zip(&tops).enumerate() {
            assert!((a - b).abs() < 0.01, "{header:?} move {i}: {b} instead of {a}");
        }
    }
}

fn opacity(host: &Host) -> f32 {
    host.ui.tree.base(host.ui.state.indicator).unwrap().p.opacity
}

/// A refresh switched on while the page is built (before the scroll and its indicator were
/// measured) shows the indicator where one switched on later does (React f508fc7).
#[test]
fn a_refresh_set_before_the_first_frame_shows_the_indicator() {
    for header in [Header::None, Header::Sticky] {
        let early = scene_with(header, true);
        let mut late = scene(header);
        let id = late.ui.state.scroll;
        late.ui.tree.get_mut(id).unwrap().set_is_refreshing(true);
        late.settle();
        let (a, b) = (indicator_top(&early), indicator_top(&late));
        assert!((a - b).abs() < 0.01, "{header:?}: set early {a}, set late {b}");
        assert!((opacity(&early) - 1.0).abs() < 0.01 && (opacity(&late) - 1.0).abs() < 0.01, "{header:?}: opacity {} / {}", opacity(&early), opacity(&late));
        assert!(a > -50.0 + 1.0, "{header:?}: the indicator is hidden at {a}");
    }
}
