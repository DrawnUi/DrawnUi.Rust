//! An OpenStreetMap map with pins (drawnui-maps): drag to pan, pinch, the wheel or a double tap to
//! zoom, tap a pin or a city button to fly there.

use drawnui::prelude::*;
use drawnui_maps::prelude::*;

/// Name, latitude, longitude.
const CITIES: [(&str, f64, f64); 5] = [
    ("Belgrade", 44.8125, 20.4612),
    ("Paris", 48.8566, 2.3522),
    ("London", 51.5074, -0.1278),
    ("New York", 40.7128, -74.0060),
    ("Tokyo", 35.6762, 139.6503),
];

const PANEL: Color = Color::from_argb(235, 24, 26, 34);
const ACCENT: Color = Color::from_rgb(0x3D, 0x8B, 0xFD);

#[derive(Default)]
struct App {
    map: Handle<SkiaMap>,
    status: Handle<SkiaLabel>,
    tokyo: Handle<SkiaShape>,
}

fn status_text(lat: f64, lon: f64, zoom: f64) -> String {
    format!("{lat:.4}, {lon:.4}  ·  zoom {zoom:.1}")
}

fn city_button(index: usize) -> Build<SkiaButton> {
    let (name, lat, lon) = CITIES[index];
    SkiaButton::new(name)
        .background_color(ACCENT)
        .text_color(Color::WHITE)
        .accessibility_role(Aria::BUTTON)
        .accessibility_hint("Centers the map on the city")
        .on_hovered(|me, _app: &mut App, _cx, on| me.set_background_color(if on { Color::from_rgb(0x5B, 0x9E, 0xFF) } else { ACCENT }))
        .on_tapped(move |_me, app: &mut App, cx| {
            if let Some(mut map) = cx.get_mut(app.map) {
                map.fly_to(lat, lon, 12.0);
            }
        })
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    // Tokyo's pin is a control of its own (any DrawnUI control can be a pin).
    let tokyo = SkiaShape::new()
        .corner_radius(8.0)
        .background_color(ACCENT)
        .padding((8.0, 4.0))
        .children((SkiaLabel::new("Tokyo").font_size(12.0).text_color(Color::WHITE),))
        .assign(&mut app.tokyo);
    let pins = CITIES
        .iter()
        .map(|(name, lat, lon)| if *name == "Tokyo" { MapPin::new(*lat, *lon).view(app.tokyo) } else { MapPin::new(*lat, *lon).label(*name) })
        .collect();
    let (_, lat, lon) = CITIES[0];
    SkiaLayout::new().fill().children((
        SkiaMap::new(TileSource::open_street_map("DrawnUiMapsSample/0.1 (+https://github.com/DrawnUi/DrawnUi.Rust)"))
            .map_center(lat, lon)
            .map_zoom(5.0)
            .pins(pins)
            .children((tokyo,))
            // A route through the European cities.
            .layers(vec![MapLayer::polyline(CITIES[..3].iter().map(|(_, lat, lon)| (*lat, *lon)).collect(), ACCENT, 4.0)])
            .fill()
            .accessibility_role(Aria::IMG)
            .accessibility_label("Map")
            .accessibility_hint("Arrow keys move the map, plus and minus zoom")
            .accessibility_can_interact(true)
            .on_moved(|_me, app: &mut App, cx, lat, lon, zoom| {
                if let Some(mut label) = cx.get_mut(app.status) {
                    label.set_text(status_text(lat, lon, zoom));
                }
            })
            .on_pin_tapped(|me, _app: &mut App, _cx, index| {
                let pin = me.control_mut().pins()[index].clone();
                let zoom = me.control_mut().zoom().max(12.0);
                me.fly_to(pin.lat, pin.lon, zoom);
            })
            .assign(&mut app.map),
        SkiaShape::new()
            .corner_radius(12.0)
            .background_color(PANEL)
            .margin(12.0)
            .padding(12.0)
            .horizontal_options(LayoutOptions::Start)
            .vertical_options(LayoutOptions::Start)
            .children((SkiaLayout::column().spacing(10.0).horizontal_options(LayoutOptions::Start).children((
                SkiaLabel::new("Maps").font_size(20.0).text_color(Color::WHITE).accessibility_role(Aria::HEADING),
                SkiaLabel::new(status_text(lat, lon, 5.0)).font_size(13.0).text_color(Color::from_rgb(0xB8, 0xBE, 0xCC)).assign(&mut app.status),
                SkiaLayout::wrap().spacing(8.0).accessibility_role(Aria::TOOLBAR).children((0..CITIES.len()).map(city_button).collect::<Vec<_>>()),
            )),)),
    ))
}

/// Runs the sample (desktop, browser, Android).
pub fn run() {
    drawnui::run("DrawnUI maps", || {
        let ui = Ui::new(App::default(), build).font("Default", "assets/OpenSans-Regular.ttf");
        Box::new(ui.background(Color::from_rgb(18, 18, 24)))
    });
}
