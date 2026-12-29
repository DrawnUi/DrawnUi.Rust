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
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use drawnui::skia::{Canvas, Color, Font, Image, Paint, PaintStyle, PathBuilder, Point, Rect, SamplingOptions};
use drawnui::{Build, Container, Control, ControlId, Cx, Dirty, FrameTick, Gesture, GestureCx, GestureKind, Handled, Images, KeyEvent, KeyKind, LayoutCx, Mut, PaintCx, Thickness, VelocityAccumulator, downcast_state};

pub use tiles::{Placed, TileKey};

pub mod prelude {
    pub use crate::{MapBuild, MapLayer, MapPin, MapSet, PinIcon, SkiaMap, TileSource};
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

/// A picture drawn for a pin instead of the dot (.NET `MapPin.Icon`): an image source (file of the
/// app or web address), its size in points and the point of it that sits on the location (0..1 of
/// its width and height; 0.5, 1 = bottom middle, a marker's tip).
#[derive(Clone, Debug, PartialEq)]
pub struct PinIcon {
    pub source: String,
    pub size: (f32, f32),
    pub anchor: (f32, f32),
}

impl PinIcon {
    pub fn new(source: impl Into<String>, width: f32, height: f32) -> PinIcon {
        PinIcon { source: source.into(), size: (width, height), anchor: (0.5, 1.0) }
    }

    pub fn anchor(mut self, x: f32, y: f32) -> Self {
        self.anchor = (x, y);
        self
    }
}

/// A pin on the map (.NET `MapPin`): a dot on a stem or an icon, with an optional label.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPin {
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    pub label: Option<String>,
    pub address: Option<String>,
    pub color: Color,
    pub icon: Option<PinIcon>,
    /// A control drawn for the pin (.NET `MapPin.Icon`): one of the map's children, placed with
    /// its `anchor` point on the location. Wins over `icon`.
    pub view: Option<ControlId>,
    /// The point of `view` on the location, 0..1 of its size (0.5, 1 = bottom middle).
    pub view_anchor: (f32, f32),
    /// Pins with a higher z-index are drawn over the others and tapped first.
    pub z_index: i32,
    pub is_visible: bool,
}

impl MapPin {
    pub fn new(lat: f64, lon: f64) -> MapPin {
        MapPin { id: String::new(), lat, lon, label: None, address: None, color: Color::from_rgb(0xE5, 0x39, 0x35), icon: None, view: None, view_anchor: (0.5, 1.0), z_index: 0, is_visible: true }
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn address(mut self, text: impl Into<String>) -> Self {
        self.address = Some(text.into());
        self
    }

    pub fn icon(mut self, icon: PinIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Shows `control` (a child of the map: `SkiaMap::new(..).children(..)`) for the pin, its
    /// bottom middle on the location; any DrawnUI control, as .NET `MapPin.Icon`.
    pub fn view(mut self, control: impl Into<ControlId>) -> Self {
        self.view = Some(control.into());
        self
    }

    pub fn view_anchor(mut self, x: f32, y: f32) -> Self {
        self.view_anchor = (x, y);
        self
    }

    pub fn z_index(mut self, z: i32) -> Self {
        self.z_index = z;
        self
    }

    pub fn visible(mut self, on: bool) -> Self {
        self.is_visible = on;
        self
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

/// Shapes drawn over the tiles, under the pins (.NET map layers): latitude, longitude points.
#[derive(Clone, Debug, PartialEq)]
pub enum MapLayer {
    Polyline { points: Vec<(f64, f64)>, color: Color, width: f32 },
    Polygon { points: Vec<(f64, f64)>, fill: Color, stroke: Color, stroke_width: f32 },
}

impl MapLayer {
    pub fn polyline(points: Vec<(f64, f64)>, color: Color, width: f32) -> MapLayer {
        MapLayer::Polyline { points, color, width }
    }

    pub fn polygon(points: Vec<(f64, f64)>, fill: Color, stroke: Color, stroke_width: f32) -> MapLayer {
        MapLayer::Polygon { points, fill, stroke, stroke_width }
    }
}

/// The view moving by itself.
enum Motion {
    /// Points per second, slowing down.
    Fling { speed: (f64, f64), last_ms: Option<f64> },
    /// From one view to another over `ms`, easing out.
    Fly { from: ((f64, f64), f64), to: ((f64, f64), f64), start_ms: Option<f64>, ms: f64 },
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
const FLY_MS: f64 = 700.0;
/// Arrow keys move the view this many points.
const KEY_STEP: f64 = 80.0;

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
    layers: Vec<MapLayer>,
    /// Loaded pin icons by source.
    icons: HashMap<String, Image>,
    motion: Option<Motion>,
    fling: bool,
    credit_margin: Thickness,
    velocity: VelocityAccumulator,
    dragged: bool,
    focused: bool,
    /// Measured sizes of pin views, points.
    view_sizes: HashMap<ControlId, (f64, f64)>,
    size: (f64, f64),
    /// Pixels per point: a dense screen loads the level whose pixels match its own.
    scale: f64,
    shown: Vec<Shown>,
    wanted: HashSet<String>,
    /// Tiles that failed: attempts and the frame time of the next try.
    failed: HashMap<String, (u32, f64)>,
    /// When the retry timer already set wakes the map.
    wake_at: f64,
    pinch: bool,
    last_tap_ms: Option<f64>,
    events: Vec<Event>,
    ticking: bool,
    on_moved: Option<Moved>,
    on_pin_tapped: Option<PinTapped>,
}

impl SkiaMap {
    /// A map of `source`, centered on 0, 0 at zoom 2. Downloads from the source's server send its
    /// User-Agent (`Images::set_user_agent_for`; the app's own stays for other addresses), and its
    /// tiles expire on disk after the server's Cache-Control max-age, else `source.max_age`.
    pub fn new(source: TileSource) -> Build<SkiaMap> {
        Images::set_user_agent_for(source.prefix(), &source.user_agent);
        Images::set_disk_cache_max_age_for(source.prefix(), source.max_age);
        Build::new(SkiaMap {
            id: None,
            center: (0.5, 0.5),
            zoom: 2.0,
            min_zoom: source.min_zoom as f64,
            max_zoom: source.max_zoom as f64 + 2.0,
            source,
            pins: Vec::new(),
            layers: Vec::new(),
            icons: HashMap::new(),
            motion: None,
            fling: true,
            credit_margin: Thickness::default(),
            velocity: VelocityAccumulator::default(),
            dragged: false,
            focused: false,
            view_sizes: HashMap::new(),
            size: (0.0, 0.0),
            scale: 1.0,
            shown: Vec::new(),
            wanted: HashSet::new(),
            failed: HashMap::new(),
            wake_at: 0.0,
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
    fn refresh(&mut self, cx: &mut Cx) {
        let Some(id) = self.id else { return };
        self.place_views(cx);
        self.shown.clear();
        if self.size.0 <= 0.0 || self.size.1 <= 0.0 {
            return;
        }
        let level = tiles::level(self.zoom + self.scale.log2(), self.source.min_zoom, self.source.max_zoom);
        let now = cx.time_ms();
        let mut wanted = HashSet::new();
        let mut retry_ms: Option<f64> = None;
        let mut seen = HashSet::new();
        let images = cx.images();
        for placed in tiles::visible(self.center, self.zoom, level, self.size.0, self.size.1) {
            let url = self.source.url(placed.key);
            seen.insert(url.clone());
            let dest = (placed.left, placed.top, placed.size);
            // Asked before, not loading, nothing loaded: it failed. Asked again later, 1 s doubling
            // up to a minute.
            if self.wanted.contains(&url) && !images.is_loading(&url) && images.get(&url).is_none() {
                let tries = self.failed.get(&url).map_or(1, |f| f.0 + 1);
                self.failed.insert(url.clone(), (tries, now + retry_delay_ms(tries)));
            }
            let waiting = self.failed.get(&url).filter(|f| now < f.1).map(|f| f.1 - now);
            if let Some(wait) = waiting {
                retry_ms = Some(retry_ms.map_or(wait, |r| r.min(wait)));
            } else if let Some(image) = images.want(&url, id) {
                self.failed.remove(&url);
                let src = Rect::from_wh(image.width() as f32, image.height() as f32);
                self.shown.push(Shown { image, src, dest });
                continue;
            }
            if waiting.is_none() {
                wanted.insert(url);
            }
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
        // Pin icons: loaded once each, kept while a pin shows them.
        let sources: HashSet<&str> = self.pins.iter().filter_map(|p| p.icon.as_ref()).map(|i| i.source.as_str()).collect();
        self.icons.retain(|source, _| sources.contains(source.as_str()));
        for source in sources {
            if !self.icons.contains_key(source)
                && let Some(image) = images.want(source, id)
            {
                self.icons.insert(source.to_owned(), image);
            }
        }
        // Failures out of view are forgotten; the soonest retry wakes the map.
        self.failed.retain(|url, _| seen.contains(url));
        if let Some(ms) = retry_ms
            && !(self.wake_at > now && self.wake_at <= now + ms)
        {
            self.wake_at = now + ms;
            cx.invalidate_after(id, ms as f32 + 1.0, Dirty::DRAW_APPLY);
        }
    }

    /// Pin views follow their pins: moved by translation (no new layout), hidden with their pin.
    fn place_views(&self, cx: &mut Cx) {
        for pin in &self.pins {
            let Some(view) = pin.view else { continue };
            let (x, y) = self.to_view(pin.lat, pin.lon);
            let Some(mut me) = cx.any_mut(view) else { continue };
            me.set_translation_x(x as f32);
            me.set_translation_y(y as f32);
            if me.base().p.is_visible != pin.is_visible {
                me.set_is_visible(pin.is_visible);
            }
        }
    }

    /// Pin indices in drawing order: z-index, then list order.
    fn pin_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.pins.len()).filter(|i| self.pins[*i].is_visible).collect();
        order.sort_by_key(|i| self.pins[*i].z_index);
        order
    }

    fn pin_at(&self, x: f64, y: f64) -> Option<usize> {
        self.pin_order().into_iter().rev().find(|i| {
            let pin = &self.pins[*i];
            let (px, py) = self.to_view(pin.lat, pin.lon);
            if let Some(view) = pin.view {
                let Some((w, h)) = self.view_sizes.get(&view).copied() else { return false };
                let (left, top) = (px - w * pin.view_anchor.0 as f64, py - h * pin.view_anchor.1 as f64);
                return x >= left && x <= left + w && y >= top && y <= top + h;
            }
            match &pin.icon {
                Some(icon) => {
                    let (w, h) = (icon.size.0 as f64, icon.size.1 as f64);
                    let (left, top) = (px - w * icon.anchor.0 as f64, py - h * icon.anchor.1 as f64);
                    x >= left && x <= left + w && y >= top && y <= top + h
                }
                None => {
                    // The dot sits above the point.
                    let (dx, dy) = (x - px, y - (py - 18.0));
                    dx * dx + dy * dy <= (PIN_HIT * PIN_HIT) as f64
                }
            }
        })
    }

    /// Moves the view to a place and zoom over `FLY_MS`, easing out (any motion is replaced).
    pub(crate) fn fly(&mut self, center: (f64, f64), zoom: f64) {
        let zoom = zoom.clamp(self.min_zoom, self.max_zoom);
        // The short way around the date line.
        let mut to = center;
        to.0 += (self.center.0 - to.0).round();
        self.motion = Some(Motion::Fly { from: (self.center, self.zoom), to: (to, zoom), start_ms: None, ms: FLY_MS });
    }

    /// One frame of motion; false when it ended.
    fn advance(&mut self, time_ms: f64) -> bool {
        match &mut self.motion {
            None => false,
            Some(Motion::Fling { speed, last_ms }) => {
                let dt = last_ms.map_or(0.0, |last| ((time_ms - last) / 1000.0).clamp(0.0, 0.1));
                *last_ms = Some(time_ms);
                let world = tiles::world_size(self.zoom);
                let (sx, sy) = *speed;
                let center = (self.center.0 - sx * dt / world, self.center.1 - sy * dt / world);
                // Friction: speed falls by 95% a second.
                let keep = 0.05f64.powf(dt);
                let speed2 = (sx * keep, sy * keep);
                let zoom = self.zoom;
                self.set_view(center, zoom);
                if let Some(Motion::Fling { speed, .. }) = &mut self.motion {
                    *speed = speed2;
                }
                let going = speed2.0.hypot(speed2.1) > 15.0;
                if !going {
                    self.motion = None;
                }
                going
            }
            Some(Motion::Fly { from, to, start_ms, ms }) => {
                let start = *start_ms.get_or_insert(time_ms);
                let t = ((time_ms - start) / *ms).clamp(0.0, 1.0);
                let e = 1.0 - (1.0 - t).powi(3);
                let (from, to) = (*from, *to);
                let center = (from.0.0 + (to.0.0 - from.0.0) * e, from.0.1 + (to.0.1 - from.0.1) * e);
                let zoom = from.1 + (to.1 - from.1) * e;
                self.set_view(center, zoom);
                if t >= 1.0 {
                    self.motion = None;
                }
                t < 1.0
            }
        }
    }

    fn view_px(&self, lat: f64, lon: f64, rect: Rect, scale: f32) -> Point {
        let (x, y) = self.to_view(lat, lon);
        Point::new(rect.left + x as f32 * scale, rect.top + y as f32 * scale)
    }

    fn start_events(&mut self, cx: &mut Cx) {
        let Some(id) = self.id else { return };
        if (!self.events.is_empty() || self.motion.is_some()) && !std::mem::replace(&mut self.ticking, true) {
            cx.start_frame_loop(id, tick);
        }
    }
}

fn tick(id: ControlId, time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let result = cx
        .with_control::<SkiaMap, _>(id, state, |me, state, cx| {
            let moving = me.control_mut().advance(time_ms);
            if moving || me.control_mut().motion.is_none() {
                me.mark(Dirty::DRAW_APPLY);
            }
            me.control_mut().ticking = moving;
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
            (touched, moving)
        })
        .unwrap_or((false, false));
    FrameTick { keep: result.1, state_touched: result.0 }
}

impl Control for SkiaMap {
    fn on_props_changed(&mut self, cx: &mut Cx) {
        // A tile arrived (`Images::want`), or the app moved the view.
        self.refresh(cx);
        self.start_events(cx);
    }

    fn arrange(&mut self, cx: &mut LayoutCx) {
        self.id = Some(cx.id);
        let rect = cx.base().rect;
        let scale = cx.scale.max(0.01) as f64;
        self.scale = scale;
        let size = (rect.width() as f64 / scale, rect.height() as f64 / scale);
        if size != self.size {
            self.size = size;
            let (center, zoom) = (self.center, self.zoom);
            self.set_view(center, zoom);
        }
        // Children: a pin's view at its natural size, its anchor on the map's top left (the pin's
        // place comes as a translation); any other child covers the map.
        for i in 0..cx.child_count() {
            let child = cx.child(i);
            let anchor = self.pins.iter().find(|p| p.view == Some(child)).map(|p| p.view_anchor);
            match anchor {
                Some((ax, ay)) => {
                    let size = cx.measure_child(child, f32::INFINITY, f32::INFINITY);
                    let (w, h) = (size.width, size.height);
                    self.view_sizes.insert(child, (w as f64 / scale, h as f64 / scale));
                    cx.arrange_child(child, Rect::from_xywh(rect.left - w * ax, rect.top - h * ay, w, h));
                }
                None => {
                    cx.measure_child(child, rect.width(), rect.height());
                    cx.arrange_child(child, rect);
                }
            }
        }
        self.refresh(&mut cx.cx());
    }

    fn on_gesture(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        let scale = cx.base().scale.max(0.01) as f64;
        let rect = cx.base().rect;
        let at = ((cx.point.x - rect.left) as f64 / scale, (cx.point.y - rect.top) as f64 / scale);
        let handled = match gesture.kind {
            GestureKind::Down => {
                // A finger put down catches a moving map.
                (self.pinch, self.dragged, self.motion) = (false, false, None);
                self.velocity.clear();
                Handled::Yes
            }
            GestureKind::Up => {
                if self.fling && std::mem::take(&mut self.dragged) && !self.pinch {
                    let v = self.velocity.final_velocity(gesture.time_ms, 8000.0 * scale as f32);
                    let speed = (v.x as f64 / scale, v.y as f64 / scale);
                    if speed.0.hypot(speed.1) > 100.0 {
                        self.motion = Some(Motion::Fling { speed, last_ms: None });
                    }
                }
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
                    self.dragged = true;
                    self.velocity.capture(gesture.velocity, gesture.time_ms);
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
                    let before = (self.center, self.zoom);
                    self.zoom_at(2.0, at);
                    let after = (self.center, self.zoom);
                    (self.center, self.zoom) = before;
                    self.fly(after.0, after.1);
                } else {
                    self.last_tap_ms = Some(gesture.time_ms);
                }
                Handled::Tapped
            }
            _ => Handled::No,
        };
        if handled != Handled::No {
            let mut cx = cx.cx();
            self.refresh(&mut cx);
            self.start_events(&mut cx);
        }
        if !self.events.is_empty() || handled != Handled::No {
            cx.invalidate(Dirty::DRAW);
        }
        handled
    }

    /// Arrows move the view, + and - zoom, while the map has the keyboard.
    fn on_key(&mut self, cx: &mut GestureCx, event: &KeyEvent) -> bool {
        if event.kind != KeyKind::Down {
            return false;
        }
        let world = tiles::world_size(self.zoom);
        let step = KEY_STEP / world;
        let (c, z) = (self.center, self.zoom);
        match event.key {
            "ArrowLeft" => self.set_view((c.0 - step, c.1), z),
            "ArrowRight" => self.set_view((c.0 + step, c.1), z),
            "ArrowUp" => self.set_view((c.0, c.1 - step), z),
            "ArrowDown" => self.set_view((c.0, c.1 + step), z),
            "Equal" | "NumpadAdd" => self.fly(c, z + 1.0),
            "Minus" | "NumpadSubtract" => self.fly(c, z - 1.0),
            _ => return false,
        }
        let mut cx2 = cx.cx();
        self.refresh(&mut cx2);
        self.start_events(&mut cx2);
        cx.invalidate(Dirty::DRAW);
        true
    }

    fn on_focus_changed(&mut self, cx: &mut GestureCx, focused: bool) {
        self.focused = focused;
        cx.invalidate(Dirty::DRAW);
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
        for layer in &self.layers {
            // Each step goes the short way round (across the date line when shorter); the shape is
            // drawn again one world to the left and right, so every copy in view shows.
            let world = tiles::world_size(self.zoom);
            let path = |points: &[(f64, f64)], close: bool| {
                let mut b = PathBuilder::new();
                let mut prev: Option<f64> = None;
                for (i, (lat, lon)) in points.iter().enumerate() {
                    let (mut ux, uy) = tiles::to_unit(*lat, *lon);
                    if let Some(p) = prev {
                        ux += (p - ux).round();
                    } else {
                        ux += (self.center.0 - ux).round();
                    }
                    prev = Some(ux);
                    let at = Point::new(
                        rect.left + (((ux - self.center.0) * world + self.size.0 / 2.0) as f32) * scale,
                        rect.top + (((uy - self.center.1) * world + self.size.1 / 2.0) as f32) * scale,
                    );
                    if i == 0 { b.move_to(at); } else { b.line_to(at); }
                }
                if close {
                    b.close();
                }
                b.detach()
            };
            let shift = (world as f32) * scale;
            match layer {
                MapLayer::Polyline { points, color, width } => {
                    let mut p = fill(*color);
                    p.set_style(PaintStyle::Stroke);
                    p.set_stroke_width(width * scale);
                    p.set_stroke_cap(drawnui::skia::PaintCap::Round);
                    p.set_stroke_join(drawnui::skia::PaintJoin::Round);
                    let line = path(points, false);
                    for k in [-1.0f32, 0.0, 1.0] {
                        canvas.save();
                        canvas.translate((k * shift, 0.0));
                        canvas.draw_path(&line, &p);
                        canvas.restore();
                    }
                }
                MapLayer::Polygon { points, fill: inside, stroke, stroke_width } => {
                    let shape = path(points, true);
                    for k in [-1.0f32, 0.0, 1.0] {
                        canvas.save();
                        canvas.translate((k * shift, 0.0));
                        canvas.draw_path(&shape, &fill(*inside));
                        if *stroke_width > 0.0 {
                            let mut p = fill(*stroke);
                            p.set_style(PaintStyle::Stroke);
                            p.set_stroke_width(stroke_width * scale);
                            canvas.draw_path(&shape, &p);
                        }
                        canvas.restore();
                    }
                }
            }
        }
        cx.paint_children();
        let font = cx.fonts.default_alias().and_then(|a| cx.fonts.font(a, 11.0 * scale)).unwrap_or_else(|| Font::default().with_size(11.0 * scale).unwrap_or_default());
        for pin in self.pin_order().into_iter().map(|i| &self.pins[i]) {
            if pin.view.is_some() {
                continue;
            }
            let Point { x: px, y: py } = self.view_px(pin.lat, pin.lon, rect, scale);
            if let Some(icon) = &pin.icon {
                if let Some(image) = self.icons.get(&icon.source) {
                    let (w, h) = (icon.size.0 * scale, icon.size.1 * scale);
                    let dest = Rect::from_xywh(px - w * icon.anchor.0, py - h * icon.anchor.1, w, h);
                    canvas.draw_image_rect_with_sampling_options(image, None, dest, sampling, &paint);
                }
                if let Some(label) = &pin.label {
                    let top = py - icon.size.1 * scale * icon.anchor.1;
                    draw_label(canvas, &font, label, px + icon.size.0 * scale * (1.0 - icon.anchor.0) + 4.0 * scale, top + 18.0 * scale, scale);
                }
                continue;
            }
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
                draw_label(canvas, &font, label, px + 12.0 * scale, py - 10.0 * scale, scale);
            }
        }
        // Attribution, as the tile servers ask: bottom right, on a light band.
        let text = &self.source.attribution;
        if !text.is_empty() {
            let (w, _) = font.measure_str(text, None);
            let pad = 4.0 * scale;
            let (right, bottom) = (rect.right - self.credit_margin.right * scale, rect.bottom - self.credit_margin.bottom * scale);
            let band = Rect::from_xywh(right - w - 2.0 * pad, bottom - 11.0 * scale - 2.0 * pad, w + 2.0 * pad, 11.0 * scale + 2.0 * pad);
            canvas.draw_rect(band, &fill(Color::from_argb(200, 255, 255, 255)));
            canvas.draw_str(text, Point::new(band.left + pad, band.bottom - pad - 1.0 * scale), &font, &fill(Color::from_rgb(0x33, 0x33, 0x33)));
        }
        // The keyboard is on the map: a ring inside its edge.
        if self.focused {
            let mut ring = fill(Color::from_rgb(0x3D, 0x8B, 0xFD));
            ring.set_style(PaintStyle::Stroke);
            ring.set_stroke_width(3.0 * scale);
            canvas.draw_rect(rect.with_inset((1.5 * scale, 1.5 * scale)), &ring);
        }
        canvas.restore();
    }
}

/// A pin's label: dark text on a light rounded band, its bottom at `bottom`.
fn draw_label(canvas: &Canvas, font: &Font, label: &str, left: f32, bottom: f32, scale: f32) {
    let (w, _) = font.measure_str(label, None);
    let back = Rect::from_xywh(left, bottom - 18.0 * scale, w + 10.0 * scale, 18.0 * scale);
    canvas.draw_round_rect(back, 4.0 * scale, 4.0 * scale, &fill(Color::from_argb(230, 255, 255, 255)));
    canvas.draw_str(label, Point::new(back.left + 5.0 * scale, back.bottom - 5.0 * scale), font, &fill(Color::from_rgb(0x21, 0x21, 0x21)));
}

impl Container for SkiaMap {}

/// Building a `SkiaMap` (`use drawnui_maps::prelude::*`).
pub trait MapBuild: Sized {
    /// The view's center, latitude and longitude.
    fn map_center(self, lat: f64, lon: f64) -> Self;
    /// Zoom level: 0 = whole world in one 256-point tile, each level doubles; fractional allowed.
    fn map_zoom(self, zoom: f64) -> Self;
    /// The zoom range the user can reach (default: the source's levels, plus 2 of enlarged tiles).
    fn zoom_range(self, min: f64, max: f64) -> Self;
    fn pins(self, pins: Vec<MapPin>) -> Self;
    /// Lines and areas over the tiles, under the pins.
    fn layers(self, layers: Vec<MapLayer>) -> Self;
    /// A drag let go keeps the map gliding, slowing down (on by default).
    fn fling(self, on: bool) -> Self;
    /// Room in points between the attribution line and the map's right and bottom edges (.NET
    /// `CreditMargin`), 0 by default: a map that runs under a phone's cutout or rounded corners
    /// passes its safe area here, so the line stays readable while the tiles reach the edges.
    fn credit_margin(self, margin: Thickness) -> Self;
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

    fn layers(mut self, layers: Vec<MapLayer>) -> Self {
        self.control_mut().layers = layers;
        self
    }

    fn fling(mut self, on: bool) -> Self {
        self.control_mut().fling = on;
        self
    }

    fn credit_margin(mut self, margin: Thickness) -> Self {
        self.control_mut().credit_margin = margin;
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
    fn set_layers(&mut self, layers: Vec<MapLayer>);
    /// Room around the attribution line (see `MapBuild::credit_margin`), when the phone turns.
    fn set_credit_margin(&mut self, margin: Thickness);
    /// Glides to a place and zoom (700 ms, easing out).
    fn fly_to(&mut self, lat: f64, lon: f64, zoom: f64);
}

impl MapSet for Mut<'_, SkiaMap> {
    fn set_center(&mut self, lat: f64, lon: f64) {
        let map = self.control_mut();
        map.motion = None;
        let zoom = map.zoom;
        map.set_view(tiles::to_unit(lat, lon), zoom);
        self.mark(Dirty::DRAW_APPLY);
    }

    fn set_zoom(&mut self, zoom: f64) {
        let map = self.control_mut();
        map.motion = None;
        let center = map.center;
        map.set_view(center, zoom);
        self.mark(Dirty::DRAW_APPLY);
    }

    fn set_pins(&mut self, pins: Vec<MapPin>) {
        self.control_mut().pins = pins;
        self.mark(Dirty::DRAW_APPLY);
    }

    fn set_layers(&mut self, layers: Vec<MapLayer>) {
        self.control_mut().layers = layers;
        self.mark(Dirty::DRAW);
    }

    fn set_credit_margin(&mut self, margin: Thickness) {
        self.control_mut().credit_margin = margin;
        self.mark(Dirty::DRAW_APPLY);
    }

    fn fly_to(&mut self, lat: f64, lon: f64, zoom: f64) {
        self.control_mut().fly(tiles::to_unit(lat, lon), zoom);
        self.mark(Dirty::DRAW_APPLY);
    }
}

fn fill(color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.set_anti_alias(true);
    paint
}

/// Wait before try `tries` of a failed tile: 1 s, 2 s, 4 s... up to a minute.
fn retry_delay_ms(tries: u32) -> f64 {
    (1000.0 * 2f64.powi(tries.saturating_sub(1).min(6) as i32)).min(60_000.0)
}
