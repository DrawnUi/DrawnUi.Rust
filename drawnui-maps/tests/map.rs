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
    assert_eq!(Images::user_agent().as_deref(), Some("DrawnUiMapsTest/1.0"));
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
