# drawnui-maps TODO (found while building; not done yet)

- Fling (inertia) after a pan; .NET MapsUi has it.
- Smooth animated fly-to for `set_center` / `set_zoom` (today it jumps).
- Pin icons (.NET IMapPinIcon): custom image / control as a pin.
- Layers beyond tiles + pins (.NET MapLayer: polylines, polygons, circles).
- Keyboard: arrows pan, +/- zoom, Tab to pins (desktop a11y norm).
- Tile requests during a fast fling still go out (the engine's fling lock is per scroll).
- Retry policy for failed tiles: today asked again on the next view change only.
- HTTP expiry headers: tiles expire after a fixed 7 days (OSM serves max-age around 7 days), Cache-Control not read.
- `Images::set_user_agent` is process-wide: two sources with different agents share the last one.
- Android / iOS runs not checked yet (same code path as desktop: ureq + disk cache).
- Sample panel spans the window width (SkiaShape with Start alignment still stretches); should hug its buttons.
- City buttons in a row overflow on phone widths; wrap needs the panel width fix first.
