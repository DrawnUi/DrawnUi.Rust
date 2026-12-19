# drawnui-maps

Interactive maps for [DrawnUI for Rust](https://github.com/DrawnUi/DrawnUi.Rust): OpenStreetMap (or any slippy-map) tiles drawn on the canvas, with drag to pan, pinch / wheel / double-tap zoom, pins and tinted tiles. Desktop, Android, iOS and the browser.

```rust
use drawnui_maps::prelude::*;

SkiaMap::new(TileSource::open_street_map("MyApp/1.2 (+https://myapp.com)"))
    .map_center(44.8125, 20.4612)
    .map_zoom(12.0)
    .pins(vec![MapPin::new(44.8125, 20.4612).label("Belgrade")])
    .on_moved(|_me, app: &mut App, _cx, lat, lon, zoom| { /* ... */ })
    .fill()
```

## OpenStreetMap tile policy

- `open_street_map(user_agent)` needs a User-Agent that names your app: OpenStreetMap blocks clients without one. The browser always sends its own.
- Tiles come from the single host `tile.openstreetmap.org`, levels 0 to 19.
- Downloaded tiles stay in the disk cache for a week on desktop and phones; the browser keeps them in its own HTTP cache.
- "© OpenStreetMap contributors" is drawn in the bottom-right corner.

Heavy use (many users, offline packs, bulk downloads) needs your own tile server or a commercial provider: `TileSource::custom(template, user_agent, attribution)`.

## License

MIT
