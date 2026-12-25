# drawnui-maps

Interactive maps for [DrawnUI for Rust](https://github.com/DrawnUi/DrawnUi.Rust): OpenStreetMap (or any slippy-map) tiles drawn on the canvas, with drag to pan, pinch / wheel / double-tap zoom, pins and tinted tiles. Desktop, Android, iOS and the browser.

```rust
use drawnui_maps::prelude::*;

SkiaMap::new(TileSource::open_street_map("MyApp/1.2 (+https://myapp.com)"))
    .map_center(44.8125, 20.4612)
    .map_zoom(12.0)
    .pins(vec![MapPin::new(44.8125, 20.4612).label("Belgrade")])
    .layers(vec![MapLayer::polyline(vec![(44.81, 20.46), (48.86, 2.35)], Color::BLUE, 4.0)])
    .on_moved(|_me, app: &mut App, _cx, lat, lon, zoom| { /* ... */ })
    .on_pin_tapped(|me, _app: &mut App, _cx, index| { /* me.fly_to(lat, lon, 14.0) */ })
    .fill()
```

- Drag pans and flings, pinch / wheel / double tap zoom, arrow keys pan and + / - zoom when the map
  has the keyboard (`accessibility_can_interact(true)` makes it a Tab stop).
- Pins: a dot with a label, a picture (`PinIcon`), or any control (`MapPin::view`: a child of the
  map, its bottom middle on the place), with z-index and visibility.
- Lines and areas take the short way across the date line.
- Layers: polylines and polygons in latitude, longitude.
- `fly_to(lat, lon, zoom)` glides there; `set_center` / `set_zoom` jump.
- A failed tile is asked for again after 1, 2, 4... seconds, up to a minute.

## OpenStreetMap tile policy

- `open_street_map(user_agent)` needs a User-Agent that names your app: OpenStreetMap blocks clients without one. The browser always sends its own.
- Tiles come from the single host `tile.openstreetmap.org`, levels 0 to 19.
- Downloaded tiles stay in the disk cache as long as the server's Cache-Control max-age says (a week when it says nothing), on desktop and phones; the browser keeps them in its own HTTP cache.
- The User-Agent goes only with downloads from the tile server; the app's own downloads keep theirs.
- "© OpenStreetMap contributors" is drawn in the bottom-right corner.
- A map that runs under a phone's cutout or rounded corners keeps that line readable with
  `credit_margin(Thickness)`: pass the safe area, and `set_credit_margin` when the phone turns.

Heavy use (many users, offline packs, bulk downloads) needs your own tile server or a commercial provider: `TileSource::custom(template, user_agent, attribution)`.

## License

MIT
