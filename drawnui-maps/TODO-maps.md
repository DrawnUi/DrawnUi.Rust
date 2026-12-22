# drawnui-maps TODO

Done on branch `maps`: tile retry with backoff, fling, animated fly-to, pin icons, polyline and
polygon layers, keyboard pan and zoom, Cache-Control expiry, per-map User-Agent, density-aware
tile level.

Done after: any control as a pin (`MapPin::view`, the map's child), lines and areas across the
date line.

Left:
- Fly-to moves in a straight line; a zoom-out-then-in arc for long jumps (skipped for now).
- iOS run.
