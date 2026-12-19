# drawnui-maps TODO

Done on branch `maps`: tile retry with backoff, fling, animated fly-to, pin icons, polyline and
polygon layers, keyboard pan and zoom, Cache-Control expiry, per-map User-Agent, density-aware
tile level.

Left:
- Pin icons are pictures (`PinIcon`); .NET `MapPin.Icon` takes any SkiaControl.
- Lines and areas crossing the date line are drawn the long way around.
- Fly-to moves in a straight line; a zoom-out-then-in arc (as big map apps do) for long jumps.
- iOS run not done yet; web and Android checked after the first version only.
