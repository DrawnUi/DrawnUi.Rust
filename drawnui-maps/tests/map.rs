//! SkiaMap on the headless host: the tiles it asks for, what it draws, pan / zoom, failures.

use drawnui::prelude::*;
use drawnui::skia::{EncodedImageFormat, surfaces};
use drawnui::testing::Headless;
use drawnui::{Images, Ui};
use drawnui_maps::prelude::*;

#[derive(Default)]
struct App {
    map: Handle<SkiaMap>,
}

fn png(color: Color) -> Vec<u8> {
    let mut surface = surfaces::raster_n32_premul((256, 256)).unwrap();
    surface.canvas().clear(color);
    surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None).unwrap().as_bytes().to_vec()
}

fn host(zoom: f64) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaMap::new(TileSource::open_street_map("DrawnUiMapsTest/1.0"))
            .map_center(0.0, 0.0)
            .map_zoom(zoom)
            .fill()
            .assign(&mut app.map),))
    });
    let mut host = Headless::new(ui, 512, 512, 1.0);
    host.settle();
    host
}

#[test]
fn asks_osm_for_the_visible_tiles_and_draws_them() {
    let mut host = host(1.0);
    let asked = host.deliver_images(|_| Some(png(Color::RED)));
    let mut urls: Vec<String> = asked.iter().map(|r| r.source.clone()).collect();
    urls.sort();
    assert_eq!(urls, [
        "https://tile.openstreetmap.org/1/0/0.png",
        "https://tile.openstreetmap.org/1/0/1.png",
        "https://tile.openstreetmap.org/1/1/0.png",
        "https://tile.openstreetmap.org/1/1/1.png",
    ]);
    assert_eq!(Images::user_agent_for("https://tile.openstreetmap.org/1/0/0.png").as_deref(), Some("DrawnUiMapsTest/1.0"));
    assert_eq!(Images::user_agent_for("https://example.com/a.png"), Images::user_agent(), "other addresses keep the app's");
    host.settle();
    assert_eq!(host.pixel(100, 100), Color::RED);
    assert_eq!(host.pixel(400, 300), Color::RED);
}

#[test]
fn never_asks_past_level_19_and_a_failed_tile_is_skipped() {
    let mut host = host(21.0);
    let asked = host.deliver_images(|_| None);
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|r| r.source.starts_with("https://tile.openstreetmap.org/19/")), "{:?}", asked[0].source);
    host.settle();
    // Nothing drawn but the sea color, no panic.
    let _ = host.pixel(256, 256);
}

#[test]
fn pan_and_wheel_move_the_view() {
    let mut host = host(3.0);
    host.deliver_images(|_| Some(png(Color::GREEN)));
    host.settle();
    let map = host.ui.state.map;
    let before = host.ui.tree.cx().get_mut(map).unwrap().control_mut().center();
    host.pan((300.0, 256.0), (100.0, 256.0), 200.0, 10);
    host.settle();
    let after = host.ui.tree.cx().get_mut(map).unwrap().control_mut().center();
    assert!(after.1 > before.1 + 10.0, "dragging left moves east: {before:?} -> {after:?}");
    let zoom = host.ui.tree.cx().get_mut(map).unwrap().control_mut().zoom();
    host.wheel(256.0, 256.0, -2.0);
    host.settle();
    let zoomed = host.ui.tree.cx().get_mut(map).unwrap().control_mut().zoom();
    assert!(zoomed > zoom, "{zoom} -> {zoomed}");
    // New level: the tiles of it are asked for.
    let asked = host.deliver_images(|_| Some(png(Color::GREEN)));
    assert!(!asked.is_empty());
}

#[test]
fn a_failed_tile_is_asked_again_with_growing_waits() {
    let mut host = host(1.0);
    let t0 = host.time_ms();
    assert_eq!(host.deliver_images(|_| None).len(), 4);
    host.frame();
    // Right after the failure nothing is asked.
    assert!(host.deliver_images(|_| None).is_empty());
    host.frame_after(1100.0);
    host.frame();
    assert_eq!(host.deliver_images(|_| None).len(), 4, "asked again after 1 s");
    host.frame();
    host.frame_after(1100.0);
    host.frame();
    assert!(host.deliver_images(|_| None).is_empty(), "second wait is 2 s");
    host.frame_after(1100.0);
    host.frame();
    assert_eq!(host.deliver_images(|_| Some(png(Color::BLUE))).len(), 4, "asked again after 2 s");
    host.settle();
    assert_eq!(host.pixel(256, 256), Color::BLUE);
    assert!(host.time_ms() - t0 < 10_000.0);
}

#[test]
fn a_dense_screen_loads_the_sharper_level() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaMap::new(TileSource::open_street_map("DrawnUiMapsTest/1.0")).map_zoom(1.0).fill().assign(&mut app.map),))
    });
    let mut host = Headless::new(ui, 1024, 1024, 2.0);
    host.settle();
    let asked = host.deliver_images(|_| None);
    assert!(!asked.is_empty() && asked.iter().all(|r| r.source.starts_with("https://tile.openstreetmap.org/2/")), "{:?}", asked[0].source);
}

fn map_state(host: &mut Headless<App>) -> ((f64, f64), f64) {
    let map = host.ui.state.map;
    let mut cx = host.ui.tree.cx();
    let mut me = cx.get_mut(map).unwrap();
    let c = me.control_mut();
    (c.center(), c.zoom())
}

#[test]
fn a_flung_map_keeps_gliding_then_stops() {
    let mut host = host(4.0);
    host.deliver_images(|_| Some(png(Color::GREEN)));
    host.settle();
    host.pan((400.0, 256.0), (200.0, 256.0), 80.0, 6);
    let let_go = map_state(&mut host).0;
    host.frame_after(16.0);
    host.frame_after(100.0);
    host.frame_after(100.0);
    let gliding = map_state(&mut host).0;
    assert!(gliding.1 > let_go.1, "keeps moving east: {let_go:?} -> {gliding:?}");
    host.settle();
    let stopped = map_state(&mut host).0;
    host.frame_after(500.0);
    assert_eq!(map_state(&mut host).0, stopped, "comes to rest");
}

#[test]
fn fly_to_glides_to_the_place_and_zoom() {
    let mut host = host(3.0);
    let map = host.ui.state.map;
    host.ui.tree.cx().get_mut(map).unwrap().fly_to(48.8566, 2.3522, 10.0);
    host.frame_after(16.0);
    host.frame_after(16.0);
    host.frame_after(200.0);
    let midway = map_state(&mut host);
    assert!(midway.1 > 3.0 && midway.1 < 10.0, "midway {midway:?}");
    host.settle();
    let ((lat, lon), zoom) = map_state(&mut host);
    assert!((lat - 48.8566).abs() < 1e-6 && (lon - 2.3522).abs() < 1e-6 && (zoom - 10.0).abs() < 1e-9, "{lat} {lon} {zoom}");
}

#[test]
fn keys_pan_and_zoom_while_focused() {
    let mut host = host(3.0);
    let map = host.ui.state.map;
    host.ui.focus(Some(map.into()));
    host.settle();
    let before = map_state(&mut host);
    assert!(host.press_key("ArrowRight"));
    host.settle();
    assert!(map_state(&mut host).0.1 > before.0.1);
    host.press_key("Equal");
    host.settle();
    assert!((map_state(&mut host).1 - 4.0).abs() < 1e-9);
}

#[test]
fn layers_and_icon_pins_are_drawn() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaMap::new(TileSource::open_street_map("DrawnUiMapsTest/1.0"))
            .map_center(0.0, 0.0)
            .map_zoom(3.0)
            .fling(false)
            .layers(vec![MapLayer::polygon(vec![(10.0, -10.0), (10.0, 10.0), (-10.0, 10.0), (-10.0, -10.0)], Color::from_rgb(255, 0, 255), Color::TRANSPARENT, 0.0)])
            .pins(vec![MapPin::new(20.0, 30.0).icon(PinIcon::new("assets/icon.png", 32.0, 32.0))])
            .fill()
            .assign(&mut app.map),))
    });
    let mut host = Headless::new(ui, 512, 512, 1.0);
    host.settle();
    let asked = host.deliver_images(|url| Some(png(if url.starts_with("assets/") { Color::YELLOW } else { Color::WHITE })));
    assert!(asked.iter().any(|r| r.source == "assets/icon.png"));
    host.settle();
    assert_eq!(host.pixel(256, 256), Color::from_rgb(255, 0, 255), "polygon over the center");
    let map = host.ui.state.map;
    let (x, y) = host.ui.tree.cx().get_mut(map).unwrap().control_mut().to_view(20.0, 30.0);
    assert_eq!(host.pixel(x as i32, y as i32 - 16), Color::YELLOW, "icon above its point");
}

#[derive(Default)]
struct ViewApp {
    map: Handle<SkiaMap>,
    badge: Handle<SkiaShape>,
    tapped: Option<usize>,
}

#[test]
fn a_control_as_pin_icon_sits_on_its_point_and_follows_the_map() {
    let ui = Ui::new(ViewApp::default(), |app: &mut ViewApp| {
        let badge = SkiaShape::new().width_request(20.0).height_request(20.0).background_color(Color::from_rgb(0, 200, 0)).assign(&mut app.badge);
        let pin = MapPin::new(20.0, 30.0).view(app.badge);
        SkiaLayout::new().fill().children((SkiaMap::new(TileSource::open_street_map("DrawnUiMapsTest/1.0"))
            .map_center(0.0, 0.0)
            .map_zoom(3.0)
            .fling(false)
            .pins(vec![pin])
            .on_pin_tapped(|_me, app: &mut ViewApp, _cx, i| app.tapped = Some(i))
            .children((badge,))
            .fill()
            .assign(&mut app.map),))
    });
    let mut host = Headless::new(ui, 512, 512, 1.0);
    host.settle();
    host.deliver_images(|_| Some(png(Color::WHITE)));
    host.settle();
    let map = host.ui.state.map;
    let (x, y) = host.ui.tree.cx().get_mut(map).unwrap().control_mut().to_view(20.0, 30.0);
    // Bottom middle on the point: the badge is just above it.
    assert_eq!(host.pixel(x as i32, y as i32 - 10), Color::from_rgb(0, 200, 0), "at {x},{y}");
    assert_eq!(host.pixel(x as i32, y as i32 + 5), Color::WHITE);
    host.tap(x as f32, y as f32 - 10.0);
    host.settle();
    assert_eq!(host.ui.state.tapped, Some(0));
    // The map moves: the badge goes with it.
    host.pan((300.0, 300.0), (250.0, 300.0), 100.0, 5);
    host.settle();
    let (x2, y2) = host.ui.tree.cx().get_mut(map).unwrap().control_mut().to_view(20.0, 30.0);
    assert!((x2 - (x - 50.0)).abs() < 2.0, "{x} -> {x2}");
    assert_eq!(host.pixel(x2 as i32, y2 as i32 - 10), Color::from_rgb(0, 200, 0));
}

#[test]
fn a_line_across_the_date_line_takes_the_short_way() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaMap::new(TileSource::open_street_map("DrawnUiMapsTest/1.0"))
            .map_center(0.0, 180.0)
            .map_zoom(3.0)
            .layers(vec![MapLayer::polyline(vec![(0.0, 170.0), (0.0, -170.0)], Color::from_rgb(255, 0, 255), 6.0)])
            .fill()
            .assign(&mut app.map),))
    });
    let mut host = Headless::new(ui, 512, 512, 1.0);
    host.settle();
    host.deliver_images(|_| Some(png(Color::WHITE)));
    host.settle();
    assert_eq!(host.pixel(256, 256), Color::from_rgb(255, 0, 255), "crosses the view's middle at 180°");
    assert_eq!(host.pixel(256, 200), Color::WHITE);
}

#[test]
fn the_credit_keeps_its_margin_and_the_tiles_run_to_the_edges() {
    let mut host = host(1.0);
    host.deliver_images(|_| Some(png(Color::RED)));
    host.settle();
    assert_ne!(host.pixel(510, 510), Color::RED, "the line starts in the corner");
    let map = host.ui.state.map;
    host.ui.tree.cx().get_mut(map).unwrap().set_credit_margin(Thickness { right: 40.0, bottom: 20.0, ..Thickness::ZERO });
    host.settle();
    assert_eq!(host.pixel(510, 510), Color::RED);
    assert_eq!(host.pixel(480, 494), Color::RED, "under the line");
    assert_eq!(host.pixel(474, 485), host.pixel(474, 475), "the band around the text");
    assert_ne!(host.pixel(471, 491), Color::RED, "the line, 40 from the right and 20 from the bottom");
}
