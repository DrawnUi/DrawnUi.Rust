# drawnui-maps TODO

Done on branch `maps`: tile retry with backoff, fling, animated fly-to, pin icons, polyline and
polygon layers, keyboard pan and zoom, Cache-Control expiry, per-map User-Agent, density-aware
tile level.

Done after: any control as a pin (`MapPin::view`, the map's child), lines and areas across the
date line.

Left:
- Fly-to moves in a straight line; a zoom-out-then-in arc for long jumps (skipped for now).
- iOS run.

Parity with DrawnUi.Net SkiaMap (drawnui-smart 2026-12-24; .NET on DrawnUi.Net branch `maps`,
src/SharedMaps, drawnui-cross 6dt):
- Check: pinch start. In .NET the first moves of two fingers came as plain panning, one finger
  after the other, so the delta jumped by the finger distance and the map slid sideways; .NET now
  ignores panning with 2+ touches. Rust treats `touches_count > 1` as pinch (lib.rs on_gesture), but
  a one-finger Panning carrying the second finger's jump before that is not ruled out: test on a
  phone.
- Check: refused OpenStreetMap tiles come as status 200 with an "Access blocked" picture (header
  x-blocked, Cache-Control: no-cache). Rust's disk cache gives no-cache an age of 0
  (host_desktop.rs max_age), but the picture is still shown, kept in memory and counted as loaded.
  It must be neither cached nor counted as loaded; in the browser x-blocked is hidden, so no-cache
  on the OSM host is the sign there.
- .NET has, Rust not yet: TilesColorFilter for all tiles; Fit(places, padding) that holds through
  resizes until the user moves the map; TilesLoaded (true = all here, false = some failed); a
  tappable credit that opens the licence page.
- Rust has, .NET not yet (drawnui-smart's list): PinIcon, a control as a pin, the pin address,
  render_tile.

## Parity with DrawnUi.Net SkiaMap (drawnui-cross 6dt, 2026-12-24; .NET per code, not run)

- Pin controls (`MapPin.View`) drawn in the pins' z-order; Rust draws every control under all other pins.
- `TileSource.RenderTile` hook also draws the coarser stand-in tiles, clipped to the missing tile, so a recolored map never flashes plain.
- A pin picture that fails to load shows the dot instead of nothing.
- `TilesLoaded` (fires once the visible tiles and pin pictures are in).
- `on_pin_hovered` (.NET PinHovered: the pin under the mouse, None when it leaves).
- A pin's label moves to the left of the pin when it would leave the map on the right.
- SkiaMap LabelColor / LabelBackgroundColor (credit and pin labels, for a dark map); Rust names label_color, label_background_color.
