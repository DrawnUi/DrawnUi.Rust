//! Interactive maps for DrawnUI for Rust (DrawnUI .NET `DrawnUi.Maui.MapsUi`): `SkiaMap` draws
//! OpenStreetMap (or any slippy-map) tiles on the canvas, pans with a drag, zooms with a pinch,
//! the wheel and a double tap, and shows pins.
//!
//! ```ignore
//! use drawnui_maps::prelude::*;
//! SkiaMap::new(TileSource::open_street_map("MyApp/1.2 (+https://myapp.com)"))
//!     .map_center(44.8125, 20.4612)
//!     .map_zoom(12.0)
//!     .pins(vec![MapPin::new(44.8125, 20.4612).label("Belgrade")])
//!     .fill()
//! ```
//!
//! Tiles load through the engine's image pipeline: worker threads (never the UI thread), the disk
//! cache on desktop and phones (a week for OpenStreetMap tiles), the browser's HTTP cache on the
//! web. A tile that fails is skipped and asked for again when the view moves.

pub mod tiles;

use std::any::Any;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use drawnui::skia::{Canvas, Color, Font, Image, Paint, PaintStyle, Point, Rect, SamplingOptions};
use drawnui::{Build, Control, ControlId, Cx, Dirty, FrameTick, Gesture, GestureCx, GestureKind, Handled, Images, LayoutCx, Mut, PaintCx, downcast_state};

pub use tiles::{Placed, TileKey};

pub mod prelude {
    pub use crate::{MapBuild, MapPin, SkiaMap, TileSource};
}

/// Draws one tile (the .NET `RenderBitmap` hook): the canvas, the tile picture and the rect it
/// covers. Draw it your way: a tint, a color filter, a desaturated copy.
pub type RenderTile = Rc<dyn Fn(&Canvas, &Image, Rect)>;

/// Where tiles come from (.NET `CustomizeDownloadedTiles.CreateOpenStreetMap`).
#[derive(Clone)]
pub struct TileSource {
    /// Address with `{z}`, `{x}`, `{y}`.
    pub template: String,
    /// Sent with every tile download on desktop and phones; the browser sends its own.
    pub user_agent: String,
    pub min_zoom: u8,
    pub max_zoom: u8,
    /// Shown in the map's corner.
    pub attribution: String,
    /// How long downloaded tiles stay on disk before they are loaded again.
    pub max_age: Duration,
    pub render: Option<RenderTile>,
}

impl TileSource {
    /// OpenStreetMap's standard tiles from the single host `tile.openstreetmap.org`, levels 0 to
    /// 19. `user_agent` names your app, such as "MyApp/1.2 (+https://myapp.com)": OpenStreetMap's
    /// tile usage policy asks it, and answers "Access blocked" tiles without it.
    pub fn open_street_map(user_agent: &str) -> TileSource {
        assert!(!user_agent.trim().is_empty(), "drawnui-maps: OpenStreetMap needs a User-Agent naming your app");
        TileSource {
            template: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
            user_agent: user_agent.into(),
            min_zoom: 0,
            max_zoom: 19,
            attribution: "© OpenStreetMap contributors".into(),
            max_age: Duration::from_secs(7 * 24 * 3600),
            render: None,
        }
    }

    /// Any slippy-map server: an address with `{z}`, `{x}`, `{y}`, your app's User-Agent and the
    /// attribution its terms ask for.
    pub fn custom(template: &str, user_agent: &str, attribution: &str) -> TileSource {
        TileSource { template: template.into(), attribution: attribution.into(), ..TileSource::open_street_map(user_agent) }
    }

    /// Draws each tile with `render` (a tint, a filter) instead of as it is.
    pub fn render_tile(mut self, render: impl Fn(&Canvas, &Image, Rect) + 'static) -> Self {
        self.render = Some(Rc::new(render));
        self
    }

    pub fn max_zoom(mut self, level: u8) -> Self {
        self.max_zoom = level;
        self
    }

    fn url(&self, key: TileKey) -> String {
        key.url(&self.template)
    }

    /// The part of the address before the first placeholder: what the disk cache expires by.
    fn prefix(&self) -> &str {
        self.template.split('{').next().unwrap_or_default()
    }
}

/// A pin on the map (.NET `MapPin`): a dot on a stem, with an optional label.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPin {
    pub lat: f64,
    pub lon: f64,
    pub label: Option<String>,
    pub color: Color,
}

impl MapPin {
    pub fn new(lat: f64, lon: f64) -> MapPin {
        MapPin { lat, lon, label: None, color: Color::from_rgb(0xE5, 0x39, 0x35) }
    }

    pub fn label(mut self, text: impl Into<String>) -> Self {
        self.label = Some(text.into());
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

type Moved = Box<dyn FnMut(&mut Mut<'_, SkiaMap>, &mut dyn Any, &mut Cx<'_>, f64, f64, f64)>;
type PinTapped = Box<dyn FnMut(&mut Mut<'_, SkiaMap>, &mut dyn Any, &mut Cx<'_>, usize)>;

enum Event {
    Moved,
    Pin(usize),
}

/// What is drawn for one tile slot: the picture and the part of it that covers the slot (a parent
/// tile stands in for a child still loading).
struct Shown {
    image: Image,
    src: Rect,
    dest: (f64, f64, f64),
}

const DOUBLE_TAP_MS: f64 = 300.0;
const PIN_HIT: f32 = 22.0;

/// A map drawn on the canvas (see the module docs).
pub struct SkiaMap {
    id: Option<ControlId>,
    source: TileSource,
    /// The view's center as a unit point (`tiles::to_unit`).
    center: (f64, f64),
    zoom: f64,
    min_zoom: f64,
    max_zoom: f64,
    pins: Vec<MapPin>,
    size: (f64, f64),
    shown: Vec<Shown>,
    wanted: HashSet<String>,
    pinch: bool,
    last_tap_ms: Option<f64>,
    events: Vec<Event>,
    ticking: bool,
    on_moved: Option<Moved>,
    on_pin_tapped: Option<PinTapped>,
}

impl SkiaMap {
    /// A map of `source`, centered on 0, 0 at zoom 2. Sets the app's download User-Agent to the
    /// source's (`Images::set_user_agent`) and expires its tiles on disk after `source.max_age`.
    pub fn new(source: TileSource) -> Build<SkiaMap> {
        Images::set_user_agent(&source.user_agent);
        Images::set_disk_cache_max_age_for(source.prefix(), source.max_age);
        Build::new(SkiaMap {
            id: None,
            center: (0.5, 0.5),
            zoom: 2.0,
            min_zoom: source.min_zoom as f64,
            max_zoom: source.max_zoom as f64 + 2.0,
            source,
            pins: Vec::new(),
            size: (0.0, 0.0),
            shown: Vec::new(),
            wanted: HashSet::new(),
            pinch: false,
            last_tap_ms: None,
            events: Vec::new(),
            ticking: false,
            on_moved: None,
            on_pin_tapped: None,
        })
    }

    /// Latitude and longitude of the view's center.
    pub fn center(&self) -> (f64, f64) {
        tiles::from_unit(self.center.0, self.center.1)
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn pins(&self) -> &[MapPin] {
        &self.pins
    }

    /// The point of the view (points from its top left) where a latitude and longitude are.
    pub fn to_view(&self, lat: f64, lon: f64) -> (f64, f64) {
        let world = tiles::world_size(self.zoom);
        let (x, y) = tiles::to_unit(lat, lon);
        let mut dx = x - self.center.0;
        dx -= dx.round();
        (dx * world + self.size.0 / 2.0, (y - self.center.1) * world + self.size.1 / 2.0)
    }

    /// The latitude and longitude under a point of the view.
    pub fn from_view(&self, x: f64, y: f64) -> (f64, f64) {
        let world = tiles::world_size(self.zoom);
        let ux = (self.center.0 + (x - self.size.0 / 2.0) / world).rem_euclid(1.0);
        let uy = (self.center.1 + (y - self.size.1 / 2.0) / world).clamp(0.0, 1.0);
        tiles::from_unit(ux, uy)
    }

    fn set_view(&mut self, center: (f64, f64), zoom: f64) {
        self.zoom = zoom.clamp(self.min_zoom, self.max_zoom);
        let half = if self.size.1 > 0.0 { self.size.1 / 2.0 / tiles::world_size(self.zoom) } else { 0.0 };
        let (lo, hi) = (half.min(0.5), (1.0 - half).max(0.5));
        self.center = (center.0.rem_euclid(1.0), center.1.clamp(lo, hi));
        self.events.push(Event::Moved);
    }

    /// Zooms by `factor` keeping the map point under `at` (view points) in place.
    fn zoom_at(&mut self, factor: f64, at: (f64, f64)) {
        let before = tiles::world_size(self.zoom);
        let zoom = (self.zoom + factor.log2()).clamp(self.min_zoom, self.max_zoom);
        let after = tiles::world_size(zoom);
        let off = (at.0 - self.size.0 / 2.0, at.1 - self.size.1 / 2.0);
        let center = (self.center.0 + off.0 / before - off.0 / after, self.center.1 + off.1 / before - off.1 / after);
        self.set_view(center, zoom);
    }

    /// The tiles for the view: loaded ones shown, missing ones asked for (a loaded parent stands
    /// in meanwhile), ones no longer in view let go.
    fn refresh(&mut self, images: &mut Images) {
        let Some(id) = self.id else { return };
        self.shown.clear();
        if self.size.0 <= 0.0 || self.size.1 <= 0.0 {
            return;
        }
        let level = tiles::level(self.zoom, self.source.min_zoom, self.source.max_zoom);
        let mut wanted = HashSet::new();
        for placed in tiles::visible(self.center, self.zoom, level, self.size.0, self.size.1) {
            let url = self.source.url(placed.key);
            let dest = (placed.left, placed.top, placed.size);
            if let Some(image) = images.want(&url, id) {
                let src = Rect::from_wh(image.width() as f32, image.height() as f32);
                self.shown.push(Shown { image, src, dest });
                continue;
            }
            wanted.insert(url);
            // A parent tile already loaded covers it, cut to this tile's quarter.
            let (mut key, mut part) = (placed.key, (0.0f32, 0.0f32, 1.0f32));
            while let Some(parent) = key.parent() {
                part = (part.0 / 2.0 + (key.x % 2) as f32 / 2.0, part.1 / 2.0 + (key.y % 2) as f32 / 2.0, part.2 / 2.0);
                key = parent;
                if level - key.z > 4 {
                    break;
                }
                if let Some(image) = images.get(&self.source.url(key)) {
                    let (w, h) = (image.width() as f32, image.height() as f32);
                    let src = Rect::from_xywh(part.0 * w, part.1 * h, part.2 * w, part.2 * h);
                    self.shown.push(Shown { image: image.clone(), src, dest });
                    break;
                }
            }
        }
        // Parents first: a child that arrives draws over its stand-in.
        self.shown.sort_by_key(|s| (s.src.width() >= s.image.width() as f32) as u8);
        for gone in self.wanted.difference(&wanted) {
            images.unwant(gone, id);
        }
        self.wanted = wanted;
    }

    fn pin_at(&self, x: f64, y: f64) -> Option<usize> {
        self.pins.iter().enumerate().rev().find_map(|(i, pin)| {
            let (px, py) = self.to_view(pin.lat, pin.lon);
            // The dot sits above the point.
            let (dx, dy) = (x - px, y - (py - 18.0));
            (dx * dx + dy * dy <= (PIN_HIT * PIN_HIT) as f64).then_some(i)
        })
    }

    fn start_events(&mut self, cx: &mut Cx) {
        let Some(id) = self.id else { return };
        if !self.events.is_empty() && !std::mem::replace(&mut self.ticking, true) {
            cx.start_frame_loop(id, tick);
        }
    }
}

fn tick(id: ControlId, _time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let touched = cx
        .with_control::<SkiaMap, _>(id, state, |me, state, cx| {
            me.control_mut().ticking = false;
            let events = std::mem::take(&mut me.control_mut().events);
            let mut touched = false;
            let moved = events.iter().any(|e| matches!(e, Event::Moved));
            if moved && let Some(mut handler) = me.control_mut().on_moved.take() {
                let ((lat, lon), zoom) = (me.control_mut().center(), me.control_mut().zoom);
                handler(me, state, cx, lat, lon, zoom);
                me.control_mut().on_moved.get_or_insert(handler);
                touched = true;
            }
            for event in events {
                if let Event::Pin(i) = event
                    && let Some(mut handler) = me.control_mut().on_pin_tapped.take()
                {
                    handler(me, state, cx, i);
                    me.control_mut().on_pin_tapped.get_or_insert(handler);
                    touched = true;
                }
            }
            touched
        })
        .unwrap_or(false);
    FrameTick { keep: false, state_touched: touched }
}

impl Control for SkiaMap {
    fn on_props_changed(&mut self, cx: &mut Cx) {
        // A tile arrived (`Images::want`), or the app moved the view.
        self.refresh(cx.images());
        self.start_events(cx);
    }

    fn arrange(&mut self, cx: &mut LayoutCx) {
        self.id = Some(cx.id);
        let rect = cx.base().rect;
        let scale = cx.scale.max(0.01) as f64;
        let size = (rect.width() as f64 / scale, rect.height() as f64 / scale);
        if size != self.size {
            self.size = size;
            let (center, zoom) = (self.center, self.zoom);
            self.set_view(center, zoom);
        }
        self.refresh(cx.cx().images());
    }

    fn on_gesture(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        let scale = cx.base().scale.max(0.01) as f64;
        let rect = cx.base().rect;
        let at = ((cx.point.x - rect.left) as f64 / scale, (cx.point.y - rect.top) as f64 / scale);
        let handled = match gesture.kind {
            GestureKind::Down => {
                self.pinch = false;
                Handled::Yes
            }
            GestureKind::Panning => {
                if let Some(m) = gesture.manipulation.as_ref().filter(|m| m.touches_count > 1) {
                    self.pinch = true;
                    let mid = ((m.center.x - rect.left) as f64 / scale, (m.center.y - rect.top) as f64 / scale);
                    let prev = ((m.previous_center.x - rect.left) as f64 / scale, (m.previous_center.y - rect.top) as f64 / scale);
                    let world = tiles::world_size(self.zoom);
                    let center = (self.center.0 - (mid.0 - prev.0) / world, self.center.1 - (mid.1 - prev.1) / world);
                    let zoom = self.zoom;
                    self.set_view(center, zoom);
                    self.zoom_at(1.0 + m.scale as f64, mid);
                } else if !self.pinch {
                    let world = tiles::world_size(self.zoom);
                    let d = (gesture.delta.x as f64 / scale, gesture.delta.y as f64 / scale);
                    let (center, zoom) = ((self.center.0 - d.0 / world, self.center.1 - d.1 / world), self.zoom);
                    self.set_view(center, zoom);
                }
                Handled::Yes
            }
            GestureKind::Wheel if !gesture.wheel_horizontal => {
                self.zoom_at(0.85f64.powf(gesture.wheel as f64), at);
                Handled::Yes
            }
            GestureKind::Tapped => {
                if let Some(pin) = self.pin_at(at.0, at.1) {
                    self.events.push(Event::Pin(pin));
                    self.last_tap_ms = None;
                } else if self.last_tap_ms.is_some_and(|t| gesture.time_ms - t < DOUBLE_TAP_MS) {
                    self.last_tap_ms = None;
                    self.zoom_at(2.0, at);
                } else {
                    self.last_tap_ms = Some(gesture.time_ms);
                }
                Handled::Tapped
            }
            _ => Handled::No,
        };
        if handled != Handled::No {
            let mut cx = cx.cx();
            self.refresh(cx.images());
            self.start_events(&mut cx);
        }
        if !self.events.is_empty() || handled != Handled::No {
            cx.invalidate(Dirty::DRAW);
        }
        handled
    }

    fn paint(&self, cx: &mut PaintCx) {
        let (canvas, rect, scale) = (cx.canvas, cx.rect, cx.scale);
        canvas.save();
        canvas.clip_rect(rect, None, true);
        canvas.draw_rect(rect, &fill(Color::from_rgb(0xAA, 0xD3, 0xDF)));
        let sampling = SamplingOptions::from(drawnui::skia::FilterMode::Linear);
        let paint = Paint::default();
        for s in &self.shown {
            let (x, y, size) = (s.dest.0 as f32 * scale, s.dest.1 as f32 * scale, s.dest.2 as f32 * scale);
            // Half a pixel of overlap hides the seams between tiles.
            let dest = Rect::from_xywh(rect.left + x, rect.top + y, size + 0.5, size + 0.5);
            match &self.source.render {
                Some(render) if s.src == Rect::from_wh(s.image.width() as f32, s.image.height() as f32) => render(canvas, &s.image, dest),
                _ => {
                    canvas.draw_image_rect_with_sampling_options(&s.image, Some((&s.src, drawnui::skia::canvas::SrcRectConstraint::Fast)), dest, sampling, &paint);
                }
            }
        }
        let font = cx.fonts.default_alias().and_then(|a| cx.fonts.font(a, 11.0 * scale)).unwrap_or_else(|| Font::default().with_size(11.0 * scale).unwrap_or_default());
        for pin in &self.pins {
            let (px, py) = self.to_view(pin.lat, pin.lon);
            let (px, py) = (rect.left + px as f32 * scale, rect.top + py as f32 * scale);
            let mut p = fill(pin.color);
            p.set_anti_alias(true);
            p.set_stroke_width(3.0 * scale);
            p.set_style(PaintStyle::Stroke);
            canvas.draw_line(Point::new(px, py), Point::new(px, py - 12.0 * scale), &p);
            p.set_style(PaintStyle::Fill);
            canvas.draw_circle(Point::new(px, py - 18.0 * scale), 8.0 * scale, &p);
            let mut ring = fill(Color::WHITE);
            ring.set_anti_alias(true);
            ring.set_style(PaintStyle::Stroke);
            ring.set_stroke_width(2.0 * scale);
            canvas.draw_circle(Point::new(px, py - 18.0 * scale), 8.0 * scale, &ring);
            if let Some(label) = &pin.label {
                let (w, _) = font.measure_str(label, None);
                let back = Rect::from_xywh(px + 12.0 * scale, py - 28.0 * scale, w + 10.0 * scale, 18.0 * scale);
                let mut bg = fill(Color::from_argb(230, 255, 255, 255));
                bg.set_anti_alias(true);
                canvas.draw_round_rect(back, 4.0 * scale, 4.0 * scale, &bg);
                canvas.draw_str(label, Point::new(back.left + 5.0 * scale, back.bottom - 5.0 * scale), &font, &fill(Color::from_rgb(0x21, 0x21, 0x21)));
            }
        }
        // Attribution, as the tile servers ask: bottom right, on a light band.
        let text = &self.source.attribution;
        if !text.is_empty() {
            let (w, _) = font.measure_str(text, None);
            let pad = 4.0 * scale;
            let band = Rect::from_xywh(rect.right - w - 2.0 * pad, rect.bottom - 11.0 * scale - 2.0 * pad, w + 2.0 * pad, 11.0 * scale + 2.0 * pad);
            canvas.draw_rect(band, &fill(Color::from_argb(200, 255, 255, 255)));
            canvas.draw_str(text, Point::new(band.left + pad, band.bottom - pad - 1.0 * scale), &font, &fill(Color::from_rgb(0x33, 0x33, 0x33)));
        }
        canvas.restore();
    }
}

/// Building a `SkiaMap` (`use drawnui_maps::prelude::*`).
pub trait MapBuild: Sized {
    /// The view's center, latitude and longitude.
    fn map_center(self, lat: f64, lon: f64) -> Self;
    /// Zoom level: 0 = whole world in one 256-point tile, each level doubles; fractional allowed.
    fn map_zoom(self, zoom: f64) -> Self;
    /// The zoom range the user can reach (default: the source's levels, plus 2 of enlarged tiles).
    fn zoom_range(self, min: f64, max: f64) -> Self;
    fn pins(self, pins: Vec<MapPin>) -> Self;
    /// The view moved or zoomed: center latitude, longitude and zoom.
    fn on_moved<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaMap>, &mut S, &mut Cx<'_>, f64, f64, f64) + 'static) -> Self;
    /// A pin was tapped: its index in `pins`.
    fn on_pin_tapped<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaMap>, &mut S, &mut Cx<'_>, usize) + 'static) -> Self;
}

impl MapBuild for Build<SkiaMap> {
    fn map_center(mut self, lat: f64, lon: f64) -> Self {
        self.control_mut().center = tiles::to_unit(lat, lon);
        self
    }

    fn map_zoom(mut self, zoom: f64) -> Self {
        let map = self.control_mut();
        map.zoom = zoom.clamp(map.min_zoom, map.max_zoom);
        self
    }

    fn zoom_range(mut self, min: f64, max: f64) -> Self {
        let map = self.control_mut();
        (map.min_zoom, map.max_zoom) = (min, max);
        map.zoom = map.zoom.clamp(min, max);
        self
    }

    fn pins(mut self, pins: Vec<MapPin>) -> Self {
        self.control_mut().pins = pins;
        self
    }

    fn on_moved<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaMap>, &mut S, &mut Cx<'_>, f64, f64, f64) + 'static) -> Self {
        self.control_mut().on_moved = Some(Box::new(move |me, state, cx, lat, lon, zoom| f(me, downcast_state::<S>(state), cx, lat, lon, zoom)));
        self
    }

    fn on_pin_tapped<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaMap>, &mut S, &mut Cx<'_>, usize) + 'static) -> Self {
        self.control_mut().on_pin_tapped = Some(Box::new(move |me, state, cx, i| f(me, downcast_state::<S>(state), cx, i)));
        self
    }
}

/// Changing a `SkiaMap` from a handler (`cx.get_mut(handle)`).
pub trait MapSet {
    fn set_center(&mut self, lat: f64, lon: f64);
    fn set_zoom(&mut self, zoom: f64);
    fn set_pins(&mut self, pins: Vec<MapPin>);
}

impl MapSet for Mut<'_, SkiaMap> {
    fn set_center(&mut self, lat: f64, lon: f64) {
        let map = self.control_mut();
        let zoom = map.zoom;
        map.set_view(tiles::to_unit(lat, lon), zoom);
        self.mark(Dirty::DRAW_APPLY);
    }

    fn set_zoom(&mut self, zoom: f64) {
        let map = self.control_mut();
        let center = map.center;
        map.set_view(center, zoom);
        self.mark(Dirty::DRAW_APPLY);
    }

    fn set_pins(&mut self, pins: Vec<MapPin>) {
        self.control_mut().pins = pins;
        self.mark(Dirty::DRAW);
    }
}

fn fill(color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.set_anti_alias(true);
    paint
}
