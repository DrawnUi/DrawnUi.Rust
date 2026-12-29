//! A gallery of 3D inside DrawnUI screens (the drawnui-add3d add-on), in the order an app reaches
//! for it: the reasons an app adds 3D first, the fun after, games last. The same sections,
//! strings and behavior as the .NET gallery (DrawnUi.Blazor.Add3d, Add3dGallery).
//! - Product viewer: a model from the app or from a url (loading and error states), drag, pinch or
//!   wheel, double tap to reset, hotspots anchored to the model, color swatches.
//! - 3D in a scrolling list: thumbnails that turn only while on screen, sideways drags turn them,
//!   up and down drags scroll.
//! - Card flip: a card drawn in code that leans toward the pointer and flips.
//! - Globe with pins: the Earth with city pins that hide on the far side.
//! - 3D next to normal UI: a sign-up form with a mascot that watches the field, covers its eyes for
//!   the password and waves on submit.
//! - Micro-interactions, images on 3D, model files and games (a field of walking mobs).
//!
//! A header with two tabs: the gallery and the boss fight (a glTF dragon with its animations,
//! driven by the app: moves, a tap that hits it, skin and eyes recolored by material name).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::f32::consts::TAU;
use std::rc::Rc;

use std::any::Any;

use drawnui::{Detached, FrameTick, downcast_state};
use drawnui::prelude::*;
use drawnui::skia::{
    self, Canvas, Color4f, Data, Font, FontMgr, Paint, Path, PathBuilder, Point, RRect, Rect, TileMode,
    gradient::{self, Gradient, Interpolation},
};
use drawnui_add3d::prelude::*;
use glam::{EulerRot, Quat};

mod dice;
mod dice_throw;
mod theme;
use theme::*;

// Model files and the Earth image: public domain, see assets/MODELS-LICENSE.txt. In the app: the
// Earth (the globe opens the page, whole as it appears) and the sofa with its fabrics (the product
// viewer's "In the app" model). Everything else is loaded from the app's files (the browser fetches
// them, desktop and Android read them), so the app itself stays small and starts sooner.
const SOFA_HQ: &[u8] = include_bytes!("../assets/sofa.glb");
const LEATHER: &[u8] = include_bytes!("../assets/leather.jpg");
const WOOL: &[u8] = include_bytes!("../assets/wool.jpg");
const VELVET: &[u8] = include_bytes!("../assets/velvet.jpg");
const LINEN: &[u8] = include_bytes!("../assets/linen.jpg");
const CHEST: &str = "assets/gift.glb";
const AVATAR: &str = "assets/avatar.glb";
const MOB: &str = "assets/mob.glb";
const DRAGON: &str = "assets/dragon.glb";
/// The globe opens the page: its picture is in the app, so the first screen is whole when it shows.
const EARTH: &[u8] = include_bytes!("../assets/earth.jpg");
/// What a cover waits for besides model files: the fonts of the drawn textures.
const FONTS: &str = "fonts";
/// The files below the first screen start in page order, this many at a time, so the next section
/// down is usually ready first.
const LOADS_AT_ONCE: usize = 2;
/// The fonts of the textures drawn in code (the card, the box labels), the UI's own files.
const FONT_FILE: &str = "assets/OpenSans-Regular.ttf";
const TITLE_FONT_FILE: &str = "assets/OpenSans-Semibold.ttf";

/// The header's second line: the framework and the platform this build runs on.
#[cfg(target_os = "emscripten")]
const FRAMEWORK: &str = "DrawnUI for Rust on Web";
#[cfg(target_os = "ios")]
const FRAMEWORK: &str = "DrawnUI for Rust on iOS";
#[cfg(target_os = "android")]
const FRAMEWORK: &str = "DrawnUI for Rust on Android";
#[cfg(target_os = "windows")]
const FRAMEWORK: &str = "DrawnUI for Rust on Windows";
#[cfg(target_os = "macos")]
const FRAMEWORK: &str = "DrawnUI for Rust on macOS";
#[cfg(target_os = "linux")]
const FRAMEWORK: &str = "DrawnUI for Rust on Linux";

/// The product viewer's model from a link: in the browser a file of the page's own site,
/// elsewhere the same file from the demo's site on the web; the broken one shows the error state.
#[cfg(target_os = "emscripten")]
const SOFA_URL: &str = "assets/sofa.glb";
#[cfg(not(target_os = "emscripten"))]
const SOFA_URL: &str = "https://add3d.drawnui.net/assets/sofa.glb";
#[cfg(target_os = "emscripten")]
const BROKEN_URL: &str = "assets/no-such-sofa.glb";
#[cfg(not(target_os = "emscripten"))]
const BROKEN_URL: &str = "https://add3d.drawnui.net/assets/no-such-sofa.glb";

/// Narrower canvases put the tabs under the app's name.
const HEADER_ONE_LINE: f32 = 560.0;
const GOLD_LIGHT: Color = Color::from_rgb(255, 222, 122);
const CONFETTI: [Color; 5] = [
    Color::from_rgb(255, 99, 132),
    Color::from_rgb(255, 196, 61),
    Color::from_rgb(76, 201, 140),
    Color::from_rgb(92, 140, 255),
    Color::from_rgb(178, 102, 255),
];

/// The confetti tile, a wide panel and its 3D stage, the mobs' field, in points.
const RAIN: (f32, f32) = (268.0, 190.0);
const PANEL: f32 = 1000.0;
const VIEW: (f32, f32) = (620.0, 420.0);
const FIELD: (f32, f32) = (1000.0, 280.0);

// ---------------------------------------------------------------- shapes made in code

fn star(points: usize, outer: f32, inner: f32) -> Path {
    let mut b = PathBuilder::new();
    for i in 0..points * 2 {
        let (r, a) = (if i % 2 == 0 { outer } else { inner }, i as f32 * TAU / (points * 2) as f32 - TAU / 4.0);
        let p = (r * a.cos(), r * a.sin());
        if i == 0 { b.move_to(p) } else { b.line_to(p) };
    }
    b.close();
    b.detach()
}

/// A strip of paper and a star for the confetti; the part to recolor is "piece".
fn paper() -> Model3D {
    Model3D::new().part("piece", Mesh3D::cuboid(1.0, 0.45, 0.06), Color::WHITE)
}

fn confetti_star() -> Model3D {
    Model3D::new().part("piece", Mesh3D::extrude(&star(5, 0.6, 0.26), 0.12), Color::WHITE)
}

/// A white box: its label shows as it is.
fn product_box() -> Model3D {
    Model3D::new().part("box", Mesh3D::cuboid(1.0, 1.0, 1.0), Color::WHITE)
}

/// A bank card's outline, 85.6 x 54 mm as 856 x 540 path units, round corners.
fn card_outline() -> Path {
    let mut b = PathBuilder::new();
    b.add_rrect(RRect::new_rect_xy(Rect::from_wh(1024.0, 646.0), 46.0, 46.0), None, None);
    b.detach()
}

/// A card: a front and a back half, each showing its own image, the back half turned round so its
/// image reads the right way from behind.
fn card() -> Model3D {
    // 8.56 x 5.4 units, as the .NET card.
    let s = 8.56 / 1024.0;
    Model3D::new()
        .part("front", Mesh3D::extrude(&card_outline(), 4.0), Color::WHITE)
        .scaled(s, s, s)
        .at(0.0, 0.0, 2.0 * s)
        .part("back", Mesh3D::extrude(&card_outline(), 4.0), Color::WHITE)
        .scaled(s, s, s)
        .turned(0.0, 180.0, 0.0)
        .at(0.0, 0.0, -2.0 * s)
}

fn globe() -> Model3D {
    Model3D::new().part("earth", Mesh3D::sphere(1.0), Color::WHITE)
}

// ---------------------------------------------------------------- images drawn in code

/// An image drawn with Skia, ready to put on a 3D surface.
fn painted(width: i32, height: i32, draw: impl FnOnce(&Canvas, f32, f32)) -> Texture3D {
    let mut surface = skia::surfaces::raster_n32_premul((width, height)).expect("a raster surface");
    draw(surface.canvas(), width as f32, height as f32);
    Texture3D::from_image(&surface.image_snapshot()).expect("a raster image has pixels")
}

fn fill(color: Color) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color);
    paint
}

fn linear(from: (f32, f32), to: (f32, f32), a: Color, b: Color) -> Paint {
    let colors = [Color4f::from(a), Color4f::from(b)];
    let gradient = Gradient::new(gradient::Colors::new(&colors, None, TileMode::Clamp, None), Interpolation::default());
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_shader(gradient::shaders::linear_gradient((Point::from(from), Point::from(to)), &gradient, None));
    paint
}

/// Text in `face` at `x` (left, or centered when `center`), its baseline at `y`.
#[allow(clippy::too_many_arguments)]
fn text(canvas: &Canvas, face: &[u8], text: &str, x: f32, y: f32, size: f32, color: Color, center: bool) {
    styled_text(canvas, face, text, x, y, size, color, center, false);
}

/// `text`, optionally slanted like italic. Subpixel-positioned and antialiased.
#[allow(clippy::too_many_arguments)]
fn styled_text(canvas: &Canvas, face: &[u8], text: &str, x: f32, y: f32, size: f32, color: Color, center: bool, italic: bool) {
    let Some(typeface) = FontMgr::new().new_from_data(Data::new_copy(face), None) else { return };
    let mut font = Font::from_typeface(typeface, size);
    font.set_subpixel(true).set_edging(skia::font::Edging::AntiAlias);
    if italic {
        font.set_skew_x(-0.22);
    }
    let paint = fill(color);
    let (width, _) = font.measure_str(text, Some(&paint));
    canvas.draw_str(text, (if center { x - width / 2.0 } else { x }, y), &font, &paint);
}

/// A product box's label: a fruit on a gradient, a frame and the flavor's name.
fn label(title_font: &[u8], name: &str, top: Color, bottom: Color, fruit: Color) -> Texture3D {
    painted(512, 512, |c, w, h| {
        c.draw_rect(Rect::from_wh(w, h), &linear((0.0, 0.0), (0.0, h), top, bottom));
        let mut frame = fill(Color::from_argb(200, 255, 255, 255));
        frame.set_style(skia::PaintStyle::Stroke).set_stroke_width(10.0);
        c.draw_round_rect(Rect::from_xywh(26.0, 26.0, w - 52.0, h - 52.0), 36.0, 36.0, &frame);
        c.draw_circle((w / 2.0, 214.0), 112.0, &fill(fruit));
        c.draw_circle((w / 2.0 - 38.0, 176.0), 30.0, &fill(Color::from_argb(90, 255, 255, 255)));
        c.draw_oval(Rect::from_xywh(w / 2.0 + 6.0, 70.0, 70.0, 34.0), &fill(Color::from_rgb(76, 201, 140)));
        styled_text(c, title_font, name, w / 2.0, 410.0, 76.0, Color::WHITE, true, false);
        styled_text(c, title_font, "made in code", w / 2.0, 456.0, 26.0, Color::from_argb(220, 255, 255, 255), true, false);
    })
}

fn labels(title_font: &[u8]) -> Vec<Texture3D> {
    vec![
        label(title_font, "BERRY", Color::from_rgb(255, 99, 132), Color::from_rgb(124, 58, 237), Color::from_rgb(190, 24, 93)),
        label(title_font, "MINT", Color::from_rgb(52, 211, 153), Color::from_rgb(13, 110, 253), Color::from_rgb(16, 185, 129)),
        label(title_font, "SUN", Color::from_rgb(255, 214, 10), Color::from_rgb(253, 126, 20), Color::from_rgb(255, 159, 28)),
    ]
}

/// The card's two faces, 1024 x 646, as the .NET card: "Drawn Rewards Gold".
fn card_faces(font: &[u8]) -> (Texture3D, Texture3D) {
    let hex = |rgb: u32| Color::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    let front = painted(1024, 646, |c, w, h| {
        let colors = [Color4f::from(hex(0x261E5C)), Color4f::from(hex(0x7C6CF2)), Color4f::from(hex(0xFF6384))];
        let gradient = Gradient::new(gradient::Colors::new(&colors, None, TileMode::Clamp, None), Interpolation::default());
        let mut paint = Paint::default();
        paint.set_shader(gradient::shaders::linear_gradient((Point::new(0.0, 0.0), Point::new(w, h)), &gradient, None));
        c.draw_rect(Rect::from_wh(w, h), &paint);
        // A soft white glow at the top right.
        let glow = [Color4f::from(Color::from_argb(90, 255, 255, 255)), Color4f::from(Color::from_argb(0, 255, 255, 255))];
        let glow = Gradient::new(gradient::Colors::new(&glow, None, TileMode::Clamp, None), Interpolation::default());
        let mut soft = Paint::default();
        soft.set_shader(gradient::shaders::radial_gradient((Point::new(w * 0.84, h * 0.1), 330.0), &glow, None));
        c.draw_rect(Rect::from_wh(w, h), &soft);
        // Two white rings and the name, top left; the tier, top right.
        let mut ring = fill(Color::WHITE);
        ring.set_style(skia::PaintStyle::Stroke).set_stroke_width(5.0);
        c.draw_circle((84.0, 92.0), 24.0, &ring);
        c.draw_circle((114.0, 92.0), 24.0, &ring);
        text(c, font, "DRAWN REWARDS", 158.0, 106.0, 38.0, Color::WHITE, false);
        let gold = hex(0xFFD678);
        let (gw, _) = Font::from_typeface(FontMgr::new().new_from_data(Data::new_copy(font), None).expect("the gallery font"), 44.0).measure_str("GOLD", None);
        text(c, font, "GOLD", w - 64.0 - gw, 108.0, 44.0, gold, false);
        // The chip.
        c.draw_round_rect(Rect::from_xywh(64.0, 196.0, 136.0, 104.0), 18.0, 18.0, &linear((64.0, 196.0), (200.0, 300.0), GOLD_LIGHT, GOLD));
        let mut lines = fill(Color::from_argb(130, 120, 80, 0));
        lines.set_style(skia::PaintStyle::Stroke).set_stroke_width(3.0);
        c.draw_round_rect(Rect::from_xywh(98.0, 220.0, 68.0, 56.0), 10.0, 10.0, &lines);
        c.draw_line((64.0, 248.0), (98.0, 248.0), &lines);
        c.draw_line((166.0, 248.0), (200.0, 248.0), &lines);
        text(c, font, "4821  0730  5512  9046", 64.0, 420.0, 60.0, Color::WHITE, false);
        let dim = Color::from_argb(190, 255, 255, 255);
        text(c, font, "MEMBER", 64.0, 520.0, 24.0, dim, false);
        text(c, font, "ALEX MORGAN", 64.0, 568.0, 40.0, Color::WHITE, false);
        text(c, font, "VALID THRU", 700.0, 520.0, 24.0, dim, false);
        text(c, font, "08/29", 700.0, 568.0, 40.0, Color::WHITE, false);
    });
    let back = painted(1024, 646, |c, w, h| {
        c.draw_rect(Rect::from_wh(w, h), &fill(hex(0x1E1A3E)));
        // The magnetic stripe.
        c.draw_rect(Rect::from_xywh(0.0, 60.0, w, 112.0), &fill(Color::from_rgb(10, 10, 14)));
        // The signature strip and the CVV.
        c.draw_round_rect(Rect::from_xywh(64.0, 226.0, 620.0, 84.0), 8.0, 8.0, &fill(Color::from_rgb(232, 228, 240)));
        styled_text(c, font, "Alex Morgan", 92.0, 282.0, 40.0, Color::from_rgb(52, 48, 84), false, true);
        c.draw_round_rect(Rect::from_xywh(708.0, 226.0, 140.0, 84.0), 8.0, 8.0, &fill(Color::WHITE));
        text(c, font, "123", 778.0, 282.0, 40.0, Color::from_rgb(30, 28, 52), true);
        text(c, font, "12,480 points", 64.0, 420.0, 52.0, Color::WHITE, false);
        text(c, font, "Show this card at checkout to collect points.", 64.0, 478.0, 30.0, Color::from_argb(200, 255, 255, 255), false);
        text(c, font, "drawnui.net", 64.0, h - 64.0, 34.0, hex(0xFFD678), false);
    });
    (front, back)
}

// ---------------------------------------------------------------- the app's data

/// A point to explain on the product, in the model's units.
struct Hotspot {
    point: [f32; 3],
    title: &'static str,
    text: &'static str,
}

/// On the sofa (assets/sofa.glb), a hair above its surface.
const SPOTS: [Hotspot; 3] = [
    Hotspot { point: [0.3, 0.386, 0.05], title: "Seat", text: "Feather-wrapped cushions" },
    Hotspot { point: [0.0, 0.65, -0.252], title: "Back", text: "Hand-sewn, deep buttoned" },
    Hotspot { point: [0.76, 0.5, 0.183], title: "Frame", text: "Carved walnut" },
];

/// The product viewer's model: from the app, from a url, from a url that fails.
#[derive(Clone, Copy, Default, PartialEq)]
enum Source {
    #[default]
    App,
    Url,
    Broken,
}

/// Upholstery swatches, cheapest first: name, the image on the "upholstery" material (CC0 textures
/// from Poly Haven), how matte it is (glTF roughness: leather shines a little), the swatch's color,
/// the sofa's price in it.
const SWATCHES: [(&str, &[u8], f32, Color, f32); 4] = [
    ("Linen", LINEN, 1.0, Color::from_rgb(140, 172, 206), 1190.0),
    ("Wool", WOOL, 0.95, Color::from_rgb(122, 120, 114), 1290.0),
    ("Velvet", VELVET, 0.7, Color::from_rgb(180, 40, 62), 1490.0),
    ("Leather", LEATHER, 0.42, Color::from_rgb(92, 52, 26), 1890.0),
];

/// "$1,290".
fn dollars(amount: f32) -> String {
    let n = amount.round() as u32;
    if n >= 1000 { format!("${},{:03}", n / 1000, n % 1000) } else { format!("${n}") }
}

/// A row of the list: model, name, kind, price.
/// The shop's furniture (Poly Haven, CC0): model, name, detail, price in its first finish.
const PRODUCTS: [(&str, &str, &str, u32); 6] = [
    (SOFA_URL, "Walnut sofa", "Three-seater, carved walnut frame", 1190),
    ("assets/lounge_chair.glb", "Lounge chair", "Leather on a bent plywood shell", 890),
    ("assets/armchair.glb", "Armchair", "Carved frame, linen seat", 640),
    ("assets/ottoman.glb", "Ottoman", "Soft leather on wooden feet", 290),
    ("assets/coffee_table.glb", "Coffee table", "Stone top on an oak frame", 420),
    ("assets/drawer_cabinet.glb", "Drawer cabinet", "Six drawers with brass pulls", 760),
];
const ROWS: usize = 30;
/// Finishes: name, the tint over the model's own colors (`None` = as it is), what it adds to the price.
const FINISHES: [(&str, Option<Color>, u32); 5] = [
    ("Natural", None, 0),
    ("Honey", Some(Color::from_rgb(255, 232, 196)), 20),
    ("Smoke", Some(Color::from_rgb(190, 196, 210)), 40),
    ("Sage", Some(Color::from_rgb(204, 232, 210)), 60),
    ("Espresso", Some(Color::from_rgb(150, 134, 122)), 80),
];

/// Cities on the globe: name, latitude, longitude.
const CITIES: [(&str, &str, f32, f32); 6] = [
    ("Tokyo", "Japan", 35.7, 139.7),
    ("Sydney", "Australia", -33.9, 151.2),
    ("Cape Town", "South Africa", -33.9, 18.4),
    ("London", "United Kingdom", 51.5, -0.1),
    ("New York", "United States", 40.7, -74.0),
    ("Rio de Janeiro", "Brazil", -22.9, -43.2),
];

/// A point on the globe (radius 1) for a latitude and longitude: the sphere wraps its image once
/// around (the image's left edge, longitude -180, at angle 360) from the north pole down.
fn on_globe(lat: f32, lon: f32) -> [f32; 3] {
    let (lat, angle) = (lat.to_radians(), (1.0 - (lon + 180.0) / 360.0) * TAU);
    // A hair above the surface: the pin stands on it, not in it.
    let r = 1.002;
    [r * lat.cos() * angle.cos(), r * lat.sin(), r * lat.cos() * angle.sin()]
}

/// A small random number generator: the same confetti and crowd every run.
#[derive(Default, Clone, Copy)]
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

#[derive(Clone, Copy, Default)]
struct Piece {
    x: f32,
    y: f32,
    fall: f32,
    sway: f32,
    spin: f32,
    facing: f32,
}

#[derive(Clone, Copy, Default)]
struct Walker {
    x: f32,
    y: f32,
    speed: f32,
    /// Seconds into a hop after a tap (`HOP` long), 0 = on the ground.
    hop: f32,
}

/// A tapped mob's hop: how long and how high, points.
const HOP: (f32, f32) = (0.5, 34.0);

/// Which field of the sign-up form has the keyboard.
#[derive(Clone, Copy, PartialEq)]
enum Field {
    Name,
    Email,
    Password,
}

#[derive(Default)]
struct App {
    /// The clocks of what moves only while it is in view (`game_loop`), and of the spinners.
    pulse_time: f32,
    rain_time: f32,
    spin_time: f32,
    /// The screen shown: 0 the gallery, 1 the boss fight.
    tab: usize,
    /// The canvas width, points: cards and the header follow it.
    width: f32,
    game: Handle<DrawnGame>,
    // Boss fight.
    boss: Handle<SkiaModel3D>,
    /// The page, its top texts, its buttons: what `fit_arena` measures; the arena it sizes.
    boss_parts: [Handle<SkiaLayout>; 3],
    boss_news_label: Handle<SkiaLabel>,
    boss_arena: Handle<SkiaLayout>,
    /// The looping move, by caption.
    boss_looping: &'static str,
    /// The move whose button is lit: a one-shot move while it plays, else the looping one (or Death,
    /// which holds its last frame).
    boss_lit: &'static str,
    boss_skin: &'static str,
    boss_rage: bool,
    boss_turning: bool,
    /// What just happened, for the status line.
    boss_news: String,
    // Product viewer.
    viewer_slot: Handle<SkiaLayout>,
    spinner: Handle<SkiaShape>,
    load_error: String,
    viewer: Handle<SkiaModel3D>,
    source: Source,
    load: LoadState3D,
    swatch: usize,
    spots: [Handle<SkiaShape>; 3],
    notes: [Handle<SkiaShape>; 3],
    open_spot: Option<usize>,
    /// The upholstery images, in swatch order.
    fabrics: Vec<Texture3D>,
    /// The viewer's model wears the chosen swatch.
    dressed: bool,
    /// The price on the label: it counts to the chosen fabric's.
    price_shown: f32,
    // List.
    added: Vec<bool>,
    thumbs: Vec<Handle<SkiaModel3D>>,
    /// Rows whose finish tint is on.
    tinted: Vec<usize>,
    /// Thumbnails on screen now.
    thumbs_drawn: usize,
    // Card.
    card: Handle<SkiaModel3D>,
    back_shown: bool,
    /// The flip, 0 to 1 while it turns.
    flip: f32,
    // Globe.
    globe: Handle<SkiaModel3D>,
    pins: [Handle<SkiaLayout>; 6],
    /// Each pin's pulse, grown and faded by the frame loop.
    pulses: [Handle<SkiaLayout>; 6],
    pin_names: [Handle<SkiaShape>; 6],
    open_pin: Option<usize>,
    spin_paused: bool,
    /// The sofa casting shadows on itself and the floor.
    shadows: bool,
    /// The sofa standing on a polished floor that mirrors it.
    mirror: bool,
    /// The sun rising behind the Earth, its light streaming past the rim (light shafts).
    sunrise: bool,
    /// The city picked in the list (its button lit).
    city: Option<usize>,
    /// Turning the globe to a city: from (yaw, pitch), to, seconds into it.
    globe_glide: Option<((f32, f32), (f32, f32), f32)>,
    // Sign-up form.
    mascot: Handle<SkiaModel3D>,
    focused: Option<Field>,
    name: String,
    email: String,
    password_len: usize,
    signed_up: bool,
    problem: Option<&'static str>,
    // Micro-interactions.
    rain: Handle<SkiaScene3D>,
    pieces: Vec<Piece>,
    // Images on 3D.
    product: Handle<SkiaModel3D>,
    /// The box labels, drawn once the gallery's fonts are here (`fetch_pictures`).
    labels: Rc<RefCell<Vec<Texture3D>>>,
    label: usize,
    /// The views still loading a file or a picture (`cover`), and what has arrived, by key: a
    /// model's url, `FONTS`, `EARTH_KEY`. Fetches mark `arrived` and raise `news`; the game loop
    /// then fades those covers out.
    covers: Vec<Cover>,
    arrived: Rc<RefCell<HashSet<&'static str>>>,
    news: Rc<Cell<bool>>,
    /// The files below the first screen in page order, and which of them were started.
    loads: Vec<(&'static str, bool)>,
    /// The covers' spinners turn.
    spinning: bool,
    /// The small menu of selected text, while it is open.
    text_menu: Option<PopupId>,
    dice: dice::DiceState,
    // Model files.
    chest: Handle<SkiaModel3D>,
    open: bool,
    // Games.
    field: Handle<SkiaScene3D>,
    /// The side-scroller's moving layers, far to near, and how far it has panned.
    scenery: [Handle<SkiaLayout>; 4],
    pan: f32,
    walkers: Vec<Walker>,
    mobs: usize,
    /// The mobs drawn like an illustration (`DRAWN_MOBS`) instead of shaded.
    mobs_drawn: bool,
    /// The weather over the mobs: 0 clear, 1 snow, 2 rain.
    mobs_weather: usize,
    /// Ambient occlusion on the mobs' field.
    mobs_ao: bool,
    random: Random,
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

// ---------------------------------------------------------------- building blocks

/// A small card raised from the page: its title and caption, the 3D piece on its sunk stage, the
/// button that drives it.
fn tile(title: &str, caption: &str, model: impl IntoChildren, button: Build<Button3D>) -> Build<SkiaShape> {
    raised(SkiaShape::new().width_request(300).corner_radius(16).padding(16)).children((SkiaLayout::column().fill_x().spacing(10).children((
        SkiaLayout::column().fill_x().spacing(4).use_cache(CacheType::Image).children((
            copyable(title).font_size(18).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
            copyable(caption).font_size(13).text_color(MUTED).height_request(36),
        )),
        sunk(SkiaShape::new().corner_radius(14).background_color(STAGE).fill_x().height_request(RAIN.1)).children(model),
        button.horizontal_options(LayoutOptions::Center),
    )),))
}

/// A wide card raised from the page for one screen: a title, a caption, and what it shows.
fn panel(title: &str, caption: &str, content: impl IntoChildren) -> Build<SkiaShape> {
    raised(SkiaShape::new().corner_radius(16).padding(20).horizontal_options(LayoutOptions::Center).maximum_width_request(PANEL + 42.0)).children((SkiaLayout::column()
        .spacing(10)
        .fill_x()
        .children((
            SkiaLayout::column().fill_x().spacing(10).use_cache(CacheType::Image).children((
                copyable(title).font_size(20).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
                copyable(caption).font_size(14).text_color(MUTED),
            )),
            SkiaLayout::column().fill_x().margin((0.0, 6.0, 0.0, 0.0)).children(content),
        )),))
}

/// The width a card's content has on a canvas `width` points wide: the page and card paddings
/// taken off, at most the desktop card.
fn card_inner(width: f32) -> f32 {
    (width - 2.0 * 24.0 - 2.0 * 21.0).min(PANEL)
}

/// Two-column cards stay side by side while their content is at least this wide; under it the
/// 3D view goes on top and the panel below, at full width.
const TWO_COLUMNS: f32 = 720.0;

/// A height for the mascot's view when the form and the mascot stack.
const STACKED_VIEW: f32 = 320.0;

/// A list row keeps its button beside the text while the card's content is at least this wide;
/// narrower, the button goes under the text.
const ROW_BESIDE: f32 = 420.0;

fn two_columns(app: &App) -> bool {
    app.width <= 0.0 || card_inner(app.width) >= TWO_COLUMNS
}

/// A two-column card body: a 3D view and its panel side by side, stacked when narrow.
fn split(view: impl IntoChildren) -> Build<SkiaLayout> {
    SkiaLayout::row().spacing(24).fill_x().observe(|me, app: &App| me.set_layout_type(if two_columns(app) { LayoutType::Row } else { LayoutType::Column })).children(view)
}

/// The 3D view of a split card: `width` x `height` beside the panel; when the card stacks, the
/// full width at the same proportions, so the model is framed as on a desktop.
fn left_column<T: Control>(b: Build<T>, width: f32, height: f32) -> Build<T> {
    b.width_request(width).height_request(height).observe(move |me, app: &App| {
        let wide = two_columns(app);
        me.set_width_request(if wide { width } else { -1.0 });
        me.set_horizontal_options(if wide { LayoutOptions::Start } else { LayoutOptions::Fill });
        me.set_height_request(if wide { height } else { (card_inner(app.width) * height / width).round() });
    })
}

/// A labelled switch over a flag of the app (the switch says the label; the text is decoration),
/// the sofa dressed again when it turns.
fn toggle(label: &'static str, hint: &'static str, flag: fn(&mut App) -> &mut bool) -> Build<SkiaLayout> {
    SkiaLayout::row().spacing(10).children((
        SkiaLabel::new(label).font_size(14).font_family(TITLE).text_color(INK).vertical_options(LayoutOptions::Center).accessibility_role(Aria::PRESENTATION),
        Switch3D::new(false, label).vertical_options(LayoutOptions::Center).accessibility_hint(hint).on_tapped(move |me, app: &mut App, cx| {
            let on = flag(app);
            *on = !*on;
            me.set_on(*on);
            apply_swatch(app, cx);
        }),
    ))
}

/// A choice among others (a radio): the accent when chosen (`chosen` reads the app state), quiet
/// otherwise; `width` `None` = as wide as its caption.
fn choice(caption: &str, width: Option<f32>, chosen: impl Fn(&App) -> bool + 'static) -> Build<Button3D> {
    Button3D::new(caption, QUIET, width).accessibility_role(Aria::RADIO).observe(move |me, app: &App| {
        let on = chosen(app);
        me.set_fill(if on { ACCENT } else { QUIET });
        me.set_accessibility_is_pressed(Some(on));
    })
}

/// A piece made in code in real 3D (the default Lit look: shaded by a light, in perspective), turned
/// so its depth shows; still unless the app moves it.
fn shaded(model: &Model3D, yaw: f32, pitch: f32) -> Build<SkiaModel3D> {
    SkiaModel3D::from_model(model).orbit(false).view_angles(yaw, pitch).fill()
}

/// A round marker anchored to a 3D point: a hotspot or a pin, with an optional number. Starts
/// hidden until placed.
fn marker(size: f32, color: Color, name: &str, number: Option<usize>) -> Build<SkiaShape> {
    SkiaShape::new()
        .children(
            number
                .map(|n| SkiaLabel::new(n.to_string()).font_size(12).font_family(TITLE).text_color(darker(color, 0.4)).horizontal_options(LayoutOptions::Center).vertical_options(LayoutOptions::Center))
                .into_iter()
                .collect::<Vec<_>>(),
        )
        .shape_type(ShapeType::Circle)
        .width_request(size)
        .height_request(size)
        .background_color(Color::WHITE)
        .stroke_color(color)
        .stroke_width(3)
        .shadows(vec![SkiaShadow::new(Color::BLACK).y(2).blur(4).opacity(0.35)])
        .is_visible(false)
        .accessibility_role(Aria::BUTTON)
        .accessibility_label(format!("{name}, hotspot"))
        .accessibility_hint("Shows a note about this part")
        .on_hovered(|me, _app: &mut App, _cx, on| {
            me.set_scale_x(if on { 1.2 } else { 1.0 });
            me.set_scale_y(if on { 1.2 } else { 1.0 });
        })
}

/// A note's width: notes are centered over their marker before their first layout.
const NOTE_WIDTH: f32 = 210.0;

/// A small label over a marker. Starts hidden.
fn note(title: &str, text: &str) -> Build<SkiaShape> {
    SkiaShape::new()
        .width_request(NOTE_WIDTH)
        .corner_radius(10)
        .background_color(Color::from_argb(235, 18, 20, 30))
        .stroke_color(LINE)
        .stroke_width(1)
        .padding((12.0, 8.0))
        .is_visible(false)
        .children((SkiaLayout::column().spacing(2).children((
            SkiaLabel::new(title).font_size(14).font_family(TITLE).text_color(INK),
            SkiaLabel::new(text).font_size(12).text_color(MUTED),
        )),))
}

/// Where points of a model are on screen now (`None` while it is not there).
fn positions(model: Option<&SkiaModel3D>, points: &[[f32; 3]]) -> Vec<Option<PointOnScreen>> {
    match model {
        Some(m) if m.load_state() == LoadState3D::Ready => points.iter().map(|p| m.screen_position(*p)).collect(),
        _ => vec![None; points.len()],
    }
}

/// Places markers and their labels over a model: on the point when it shows, hidden behind it.
/// Places markers and their notes over a model: a marker's `anchor` (its point, from its top left)
/// on the 3D point when that shows, hidden behind it; a note `rise` points above the point.
#[allow(clippy::too_many_arguments)]
fn place<T: Control>(cx: &mut Cx, on_screen: Vec<Option<PointOnScreen>>, markers: &[Handle<T>], notes: &[Handle<SkiaShape>], open: Option<usize>, anchor: (f32, f32), note_width: f32, rise: f32) {
    for (i, at) in on_screen.into_iter().enumerate() {
        let shown = at.filter(|p| !p.occluded);
        if let Some(mut m) = cx.get_mut(markers[i]) {
            m.set_is_visible(shown.is_some());
            if let Some(p) = shown {
                m.set_left(p.x - anchor.0);
                m.set_top(p.y - anchor.1);
            }
        }
        if let Some(mut n) = cx.get_mut(notes[i]) {
            n.set_is_visible(shown.is_some() && open == Some(i));
            if let Some(p) = shown {
                n.set_left(p.x - note_width / 2.0);
                n.set_top(p.y - rise);
            }
        }
    }
}

// ---------------------------------------------------------------- 1. product viewer

fn spots(source: Source) -> &'static [Hotspot] {
    if source == Source::Broken { &[] } else { &SPOTS }
}

/// Places the hotspots; `model` is the viewer when the call comes from its own handler (it cannot
/// be looked up then), else it is found by its handle.
fn place_spots(app: &App, cx: &mut Cx, model: Option<&SkiaModel3D>) {
    let points: Vec<[f32; 3]> = spots(app.source).iter().map(|s| s.point).collect();
    let n = points.len();
    let on_screen = match model {
        Some(m) => positions(Some(m), &points),
        None => positions(cx.find(app.viewer), &points),
    };
    place(cx, on_screen, &app.spots[..n], &app.notes[..n], app.open_spot, (13.0, 13.0), NOTE_WIDTH, 71.0);
    for i in n..3 {
        for h in [app.spots[i], app.notes[i]] {
            if let Some(mut m) = cx.get_mut(h) {
                m.set_is_visible(false);
            }
        }
    }
}

/// The upholstery's image and shine for the chosen swatch.
fn dress(viewer: &mut Mut<'_, SkiaModel3D>, app: &App) {
    viewer.set_material_image("upholstery", app.fabrics.get(app.swatch).cloned());
    viewer.set_material_color("upholstery", Some(Color::WHITE));
    viewer.set_material_roughness("upholstery", Some(SWATCHES[app.swatch].2));
    viewer.set_shadows(app.shadows);
    viewer.set_mirror_floor(app.mirror.then(MirrorFloor::default));
}

fn apply_swatch(app: &App, cx: &mut Cx) {
    if let Some(mut viewer) = cx.get_mut(app.viewer) {
        dress(&mut viewer, app);
    }
}

fn viewer(source: Source, handle: &mut Handle<SkiaModel3D>) -> Build<SkiaModel3D> {
    let model = match source {
        Source::App => SkiaModel3D::new(SOFA_HQ),
        Source::Url => SkiaModel3D::from_url(SOFA_URL),
        Source::Broken => SkiaModel3D::from_url(BROKEN_URL),
    };
    model
        .accessibility_role(Aria::IMG).accessibility_label("Walnut sofa, 3D view")
        .view_angles(28.0, 14.0)
        .pinch_zoom(true)
        .min_zoom(0.55)
        .max_zoom(1.8)
        .reset_on_double_tap(true)
        .fill()
        .assign(handle)
        .on_view_changed(|me, app: &mut App, cx| {
            // The first layout of a model given as bytes: dress it (a url's dresses when it loads).
            if !app.dressed && me.control_mut().load_state() == LoadState3D::Ready {
                app.dressed = true;
                dress(me, app);
            }
            place_spots(app, cx, Some(me.control_mut()));
        })
        .on_load_state(|me, app: &mut App, cx, state| {
            app.load = state;
            app.load_error = me.control_mut().error().unwrap_or("not found").to_owned();
            if state == LoadState3D::Ready {
                app.dressed = true;
                dress(me, app);
            }
            place_spots(app, cx, Some(me.control_mut()));
        })
}

fn set_source(app: &mut App, cx: &mut Cx, source: Source) {
    app.source = source;
    app.open_spot = None;
    app.dressed = false;
    app.load = if source == Source::App { LoadState3D::Ready } else { LoadState3D::Loading };
    let old: ControlId = app.viewer.into();
    let new = viewer(source, &mut app.viewer);
    cx.replace_child(old, new);
    apply_swatch(app, cx);
}

/// A small caps heading in the viewer's side panel.
/// It says the name of the group below it, which a screen reader reads: no node of its own.
fn panel_label(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).accessibility_role(Aria::PRESENTATION).font_size(12).font_family(TITLE).text_color(MUTED).character_spacing(1.5).margin((0.0, 8.0, 0.0, 0.0))
}

fn product_viewer(app: &mut App) -> Build<SkiaShape> {
    let stage = sunk(left_column(SkiaShape::new(), VIEW.0, VIEW.1).corner_radius(14).background_color(STAGE).is_clipped_to_bounds(true))
        .children((
            // Narrow, the hint below wraps to two lines: the model keeps clear of it.
            SkiaLayout::new()
                .fill()
                .observe(|me, app: &App| me.set_margin((0.0, 0.0, 0.0, if two_columns(app) { 0.0 } else { 44.0 })))
                .assign(&mut app.viewer_slot)
                .children((viewer(Source::App, &mut app.viewer),)),
            // Loading: a turning arc.
            SkiaLayout::column()
                .spacing(12)
                .horizontal_options(LayoutOptions::Center)
                .vertical_options(LayoutOptions::Center)
                .is_visible(false)
                .observe(|me, app: &App| me.set_is_visible(app.load == LoadState3D::Loading))
                .children((
                    SkiaShape::new()
                        .shape_type(ShapeType::Arc)
                        .width_request(40)
                        .height_request(40)
                        .stroke_color(ACCENT)
                        .stroke_width(4)
                        .value2(270.0)
                        .horizontal_options(LayoutOptions::Center)
                        .assign(&mut app.spinner),
                    SkiaLabel::new("Loading the sofa…").font_size(16).font_family(TITLE).text_color(INK).horizontal_options(LayoutOptions::Center),
                )),
            // Failed.
            SkiaShape::new()
                .corner_radius(12)
                .background_color(CARD)
                .stroke_color(BAD)
                .stroke_width(1)
                .padding(18)
                .horizontal_options(LayoutOptions::Center)
                .vertical_options(LayoutOptions::Center)
                .is_visible(false)
                .observe(|me, app: &App| me.set_is_visible(app.load == LoadState3D::Failed))
                // The reason wraps inside the viewer on a narrow screen: a grid gives it the width left.
                .margin(12)
                .children((SkiaGrid::new().column_definitions("Auto,*").column_spacing(14).children((
                    SkiaShape::new().shape_type(ShapeType::Circle).width_request(36).height_request(36).background_color(BAD).children((SkiaLabel::new("!").font_family(TITLE)
                        .font_size(22)
                        .text_color(Color::WHITE)
                        .horizontal_options(LayoutOptions::Center)
                        .vertical_options(LayoutOptions::Center),)),
                    SkiaLayout::column().spacing(8).fill_x().column(1).children((
                        SkiaLabel::new("The model could not be loaded").font_size(16).font_family(TITLE).text_color(INK),
                        SkiaLabel::new("").font_size(12).text_color(MUTED).observe(|me, app: &App| me.set_text(format!("{BROKEN_URL}: {}", app.load_error))),
                        Button3D::new("Use the app's copy", ACCENT, Some(180.0)).on_tapped(|_me, app: &mut App, cx| set_source(app, cx, Source::App)),
                    )),
                )),)),
            // Hotspots and their notes.
            SkiaLayout::new().fill().children(
                (0..3)
                    .flat_map(|i| {
                        [
                            marker(26.0, ACCENT, SPOTS[i].title, Some(i + 1)).assign(&mut app.spots[i]).on_tapped(move |_me, app: &mut App, cx| {
                                app.open_spot = if app.open_spot == Some(i) { None } else { Some(i) };
                                place_spots(app, cx, None);
                            }),
                            note(SPOTS[i].title, SPOTS[i].text).assign(&mut app.notes[i]),
                        ]
                    })
                    .collect::<Vec<_>>(),
            ),
            // How to handle the model: only while one shows (the loading and error cards take its place).
            copyable("Drag to turn  ·  pinch or Ctrl+scroll to zoom  ·  double-tap to reset")
                .observe(|me, app: &App| me.set_is_visible(app.load == LoadState3D::Ready))
                .font_size(12)
                .text_color(MUTED)
                .horizontal_text_alignment(TextAlignment::Center)
                .horizontal_options(LayoutOptions::Center)
                .vertical_options(LayoutOptions::End)
                .margin((0.0, 0.0, 0.0, 10.0)),
        ));
    let side = SkiaLayout::column().spacing(12).fill_x().children((
        copyable("Walnut sofa").font_size(24).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
        copyable("Three-seater, carved walnut frame").font_size(13).text_color(MUTED),
        copyable(&dollars(SWATCHES[0].4)).font_size(18).font_family(TITLE).text_color(GOLD).observe(|me, app: &App| me.set_text(dollars(app.price_shown))),
        panel_label("FABRIC"),
        SkiaLayout::wrap().spacing(14).accessibility_role(Aria::RADIO_GROUP).accessibility_label("Fabric").children(
            (0..SWATCHES.len())
                .map(|i| {
                    SkiaLayout::column().spacing(4).width_request(56).children((
                        SkiaShape::new()
                            .shape_type(ShapeType::Circle)
                            .width_request(40)
                            .height_request(40)
                            .horizontal_options(LayoutOptions::Center)
                            .background_color(SWATCHES[i].3)
                            .stroke_width(3)
                            .accessibility_role(Aria::RADIO)
                            .accessibility_label(SWATCHES[i].0)
                            .observe(move |me, app: &App| me.set_stroke_color(if app.swatch == i { Color::WHITE } else { LINE }))
                            .on_hovered(|me, _app: &mut App, _cx, on| {
                                me.set_scale_x(if on { 1.12 } else { 1.0 });
                                me.set_scale_y(if on { 1.12 } else { 1.0 });
                            })
                            .on_tapped(move |_me, app: &mut App, cx| {
                                app.swatch = i;
                                apply_swatch(app, cx);
                            }),
                        // The swatch's caption: its radio says the name already.
                        SkiaLabel::new(SWATCHES[i].0).font_size(12).text_color(MUTED).horizontal_options(LayoutOptions::Center).accessibility_role(Aria::PRESENTATION),
                    ))
                })
                .collect::<Vec<_>>(),
        ),
        panel_label("MODEL"),
        SkiaLayout::wrap().spacing(8).accessibility_role(Aria::RADIO_GROUP).accessibility_label("Load the model").children((
            choice("In the app", None, |app| app.source == Source::App).on_tapped(|_me, app: &mut App, cx| set_source(app, cx, Source::App)),
            choice("From a link", None, |app| app.source == Source::Url).on_tapped(|_me, app: &mut App, cx| set_source(app, cx, Source::Url)),
            choice("Broken link", None, |app| app.source == Source::Broken).on_tapped(|_me, app: &mut App, cx| set_source(app, cx, Source::Broken)),
        )),
        // Shadows and a polished floor under the sofa: off from the start.
        toggle("Shadows", "The sofa casts shadows on itself and the floor", |app| &mut app.shadows),
        toggle("Mirror floor", "The sofa stands on a polished floor", |app| &mut app.mirror),
        Button3D::new("Reset view", QUIET, Some(140.0)).accessibility_hint("Turns the sofa back to the front").on_tapped(|_me, app: &mut App, cx| {
            if let Some(mut viewer) = cx.get_mut(app.viewer) {
                viewer.reset_view();
            }
        }),
    ));
    panel(
        "Product viewer",
        "A real product model on a shop page: turn it, zoom in, tap the dots, pick a fabric.",
        (split((stage, side)),),
    )
}

// ---------------------------------------------------------------- 2. 3D in a scrolling list

fn product_list(app: &mut App) -> Build<SkiaShape> {
    app.added = vec![false; ROWS];
    app.thumbs = vec![Handle::default(); ROWS];
    let rows: Vec<Build<SkiaLayout>> = (0..ROWS)
        .map(|i| {
            let (model, name, detail, price) = PRODUCTS[i % PRODUCTS.len()];
            let (finish, tint, extra) = FINISHES[i / PRODUCTS.len()];
            let mut thumb = SkiaModel3D::from_url("")
                .view_angles(32.0, 14.0)
                .lock_pitch(true)
                .fill()
                .assign(&mut app.thumbs[i])
                .on_load_state(move |_me, app: &mut App, cx, state| loaded(app, cx, model, state));
            if let Some(tint) = tint {
                // Every piece is one material: the finish tints all of it.
                thumb = thumb.on_view_changed(move |me, app: &mut App, _cx| {
                    if !app.tinted.contains(&i) {
                        app.tinted.push(i);
                        if let Some(material) = me.control_mut().material_names().first().cloned() {
                            me.set_material_color(&material, Some(tint));
                        }
                    }
                });
            }
            SkiaLayout::row()
                // A list item named by its texts (name, detail, price), read in order.
                .accessibility_role(Aria::LIST_ITEM)
                .fill_x()
                .minimum_height_request(84)
                .spacing(16)
                .observe(|me, app: &App| me.set_layout_type(if app.width <= 0.0 || card_inner(app.width) >= ROW_BESIDE { LayoutType::Row } else { LayoutType::Wrap }))
                .padding((12.0, 8.0))
                .on_hovered(move |_me, app: &mut App, cx, on| {
                    // A row turns its piece while it is pointed at.
                    if let Some(mut thumb) = cx.get_mut(app.thumbs[i]) {
                        thumb.set_auto_rotate(if on { 40.0 } else { 0.0 });
                    }
                })
                .children((
                    SkiaShape::new()
                        .corner_radius(10)
                        .background_color(STAGE)
                        .width_request(68)
                        .height_request(68)
                        .vertical_options(LayoutOptions::Center)
                        .children((thumb, cover(app, model, STAGE, 10.0, true))),
                    SkiaLayout::column().spacing(2).vertical_options(LayoutOptions::Center).children((
                        copyable(&format!("{name}, {finish}")).font_size(15).text_color(INK),
                        copyable(&if i >= 15 { format!("{detail} · large") } else { detail.to_owned() }).font_size(12).text_color(MUTED),
                        copyable(&dollars((price + extra + if i >= 15 { 120 } else { 0 }) as f32)).font_size(14).text_color(GOLD),
                    )),
                    Button3D::new("+ Add", QUIET, Some(120.0))
                        .accessibility_label(format!("Add {name}, {finish} to the cart"))
                        .horizontal_options(LayoutOptions::End)
                        .vertical_options(LayoutOptions::Center)
                        .observe(move |me, app: &App| {
                            let added = app.added.get(i).copied().unwrap_or(false);
                            me.set_text(if added { "In the cart" } else { "+ Add" });
                            me.set_accessibility_label(if added { format!("Remove {name}, {finish} from the cart") } else { format!("Add {name}, {finish} to the cart") });
                            me.set_fill(if added { ACCENT } else { QUIET });
                        })
                        .on_tapped(move |_me, app: &mut App, _cx| {
                            if let Some(added) = app.added.get_mut(i) {
                                *added = !*added;
                            }
                        }),
                ))
        })
        .collect();
    panel(
        "3D in a scrolling list",
        "Thirty pieces of furniture, each with a live 3D thumbnail: point at a row to turn it, or drag a thumbnail sideways. Rows off screen draw nothing.",
        (
            SkiaLayout::wrap().spacing(8).fill_x().margin((0.0, 0.0, 0.0, 8.0)).children((
                copyable("Shop").font_size(18).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
                SkiaLabel::new("")
                    .font_size(13)
                    .text_color(MUTED)
                    .horizontal_options(LayoutOptions::End)
                    .vertical_options(LayoutOptions::Center)
                    .observe(|me, app: &App| me.set_text(format!("3D thumbnails drawn now: {} of {ROWS}", app.thumbs_drawn))),
            )),
            sunk(SkiaShape::new().corner_radius(12).background_color(PAGE).fill_x().height_request(440).is_clipped_to_bounds(true)).children((SkiaScroll::new()
                .fill()
                // A bar to drag through the thirty rows, as the .NET gallery's shop.
                .scroll_bar_thumb_color(MUTED)
                .scroll_bar_track_color(Color::from_argb(18, 255, 255, 255))
                // Shown at rest too, as the .NET shop (a bar that only shows while scrolling is easy
                // to miss on a phone).
                .keep_scroll_bars_visible(true)
                .scroll_bar(SkiaScrollBar::new().is_draggable(true).thickness(6))
                .content(SkiaLayout::column().fill_x().spacing(2).accessibility_role(Aria::LIST).accessibility_label("Products").children(rows)),)),
        ),
    )
}

// ---------------------------------------------------------------- 3. card flip

/// Starts a half turn to the other face, unless one is under way.
fn flip(app: &mut App) {
    if app.flip >= 1.0 {
        app.flip = 0.0;
    }
}

fn card_flip(app: &mut App) -> Build<SkiaShape> {
    app.flip = 1.0;
    panel(
        "Card flip",
        "A loyalty card in 3D: it leans toward the pointer and turns over to show its back.",
        (split((
            sunk(left_column(SkiaShape::new(), VIEW.0, VIEW.1).corner_radius(14).background_color(STAGE)).children((SkiaModel3D::from_model(&card())
                .accessibility_role(Aria::IMG).accessibility_label("Drawn Rewards Gold card, 3D view")
                .view_angles(0.0, 0.0)
                .tilt_to_pointer(14.0)
                .fill()
                .assign(&mut app.card)
                .on_tapped_3d(|_me, app: &mut App, _cx, _hit| flip(app)), cover(app, FONTS, STAGE, 14.0, false))),
            SkiaLayout::column().spacing(12).fill_x().children((
                SkiaLayout::column().fill_x().spacing(4).use_cache(CacheType::Image).children((
                    copyable("Drawn Rewards Gold").font_size(24).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
                    copyable("12,480 points · member since 2021").font_size(14).text_color(MUTED),
                    copyable("Both faces are images drawn in code with Skia and put on the card's two halves.").font_size(13).text_color(MUTED).margin((0.0, 10.0, 0.0, 0.0)),
                )),
                Button3D::new("Show the back", ACCENT, Some(160.0))
                    .accessibility_hint("Turns the card over")
                    .observe(|me, app: &App| me.set_text(if app.back_shown { "Show the front" } else { "Show the back" }))
                    .on_tapped(|_me, app: &mut App, _cx| flip(app)),
            )),
        )),),
    )
}

// ---------------------------------------------------------------- 4. globe with pins

/// Glides (0.6 s) the globe round until the city faces the viewer; a spinning globe goes on
/// spinning after.
fn turn_to_city(app: &mut App, cx: &mut Cx, city: usize) {
    let (_, _, lat, lon) = CITIES[city];
    let [x, _, z] = on_globe(lat, lon);
    // The camera's yaw puts it at (sin yaw, cos yaw) round the globe: right in front of the city.
    let to = (x.atan2(z).to_degrees(), lat.clamp(-50.0, 60.0));
    let from = cx.find::<SkiaModel3D>(app.globe).map_or(to, |g| (g.view().0, g.view().1));
    // The short way round.
    let to = (from.0 + ((to.0 - from.0 + 540.0).rem_euclid(360.0) - 180.0), to.1);
    app.globe_glide = Some((from, to, 0.0));
    place_pins(app, cx, None);
}

/// A flare's size, its center (the city's point) from its top left, the callout's size and how far
/// above the point its top sits.
const FLARE: f32 = 44.0;
const PIN_ANCHOR: (f32, f32) = (22.0, 22.0);
const CALLOUT: (f32, f32) = (168.0, 46.0);
const CALLOUT_RISE: f32 = 62.0;
const SPARK_GOLD: Color = Color::from_rgb(255, 200, 70);
const STAR_GOLD: Color = Color::from_rgb(246, 184, 32);

/// A ray of a flare, `length` x `thickness` points turned by `degrees`: bright in the middle,
/// fading to nothing at both ends, added to the light under it (screen blend).
fn ray(length: f32, thickness: f32, degrees: f32) -> Build<SkiaShape> {
    SkiaShape::new()
        .width_request(length)
        .height_request(thickness)
        .horizontal_options(LayoutOptions::Center)
        .vertical_options(LayoutOptions::Center)
        .rotation(degrees)
        .background_color(Color::WHITE)
        .fill_gradient(
            SkiaGradient::new(GradientType::Linear, [Color::from_argb(0, 255, 255, 255), Color::from_argb(240, 255, 248, 220), Color::from_argb(0, 255, 255, 255)])
                .color_positions(vec![0.0, 0.5, 1.0])
                .start_x_ratio(0.0)
                .start_y_ratio(0.5)
                .end_x_ratio(1.0)
                .end_y_ratio(0.5)
                .blend_mode(BlendMode::Screen),
        )
}

/// A city's pin: a flare of light on its point, a tight gold glow, four thin rays and a white-hot
/// core, every part in screen blend so it only brightens the Earth under it (a normal blend makes a
/// dark smudge on the ocean). The flare itself flashes (`flare` goes to the game loop, which scales
/// and turns it); it is never faded with opacity, which would break the blend. Shown while its city
/// faces the viewer; it is the tap target that opens the callout.
fn pin(name: &str, flare: &mut Handle<SkiaLayout>) -> Build<SkiaLayout> {
    let glow = SkiaGradient::new(GradientType::Circular, [Color::from_argb(255, 255, 250, 230), Color::from_argb(200, 255, 226, 150), Color::from_argb(0, 255, 200, 70), Color::from_argb(0, 255, 200, 70)])
        .color_positions(vec![0.0, 0.1, 0.28, 1.0])
        .start_x_ratio(0.5)
        .start_y_ratio(0.5)
        .blend_mode(BlendMode::Screen);
    let white = SkiaGradient::new(GradientType::Linear, [Color::WHITE, Color::WHITE]).blend_mode(BlendMode::Screen);
    SkiaLayout::new()
        .width_request(FLARE)
        .height_request(FLARE)
        .is_visible(false)
        .accessibility_role(Aria::BUTTON)
        .accessibility_label(name)
        .on_hovered(|me, _app: &mut App, _cx, on| {
            me.set_scale_x(if on { 1.15 } else { 1.0 });
            me.set_scale_y(if on { 1.15 } else { 1.0 });
        })
        .children((SkiaLayout::new().width_request(FLARE).height_request(FLARE).assign(flare).children((
            SkiaShape::new().shape_type(ShapeType::Circle).width_request(FLARE).height_request(FLARE).background_color(SPARK_GOLD).fill_gradient(glow),
            ray(FLARE, 2.0, 0.0),
            ray(FLARE, 2.0, 90.0),
            ray(FLARE * 0.55, 1.5, 45.0),
            ray(FLARE * 0.55, 1.5, 135.0),
            SkiaShape::new()
                .shape_type(ShapeType::Circle)
                .width_request(5)
                .height_request(5)
                .horizontal_options(LayoutOptions::Center)
                .vertical_options(LayoutOptions::Center)
                .background_color(Color::WHITE)
                .fill_gradient(white),
        )),))
}

/// A city's callout over its flare: a dark glass card with a hairline edge and a soft shadow, a
/// gold star, the city in semibold over its country. Cached as an image: the globe under it draws
/// every frame, the callout never changes.
fn callout(name: &str, country: &str) -> Build<SkiaShape> {
    SkiaShape::new()
        .use_cache(CacheType::Image)
        .width_request(CALLOUT.0)
        .height_request(CALLOUT.1)
        .corner_radius(12)
        .background_color(Color::from_argb(240, 30, 32, 46))
        .stroke_color(Color::from_argb(30, 255, 255, 255))
        .stroke_width(1)
        .shadows(SkiaShadow::new(Color::BLACK).x(0).y(4).blur(10).opacity(0.5))
        .input_transparent(true)
        .is_visible(false)
        .children((SkiaLayout::row().spacing(9).padding((12.0, 0.0)).vertical_options(LayoutOptions::Center).children((
            SkiaShape::new()
                .shape_type(ShapeType::Path)
                .path_data("M7.00 0.40 L8.70 5.05 L13.66 5.24 L9.76 8.30 L11.11 13.06 L7.00 10.30 L2.89 13.06 L4.24 8.30 L0.34 5.24 L5.30 5.05 Z")
                .width_request(14)
                .height_request(14)
                .vertical_options(LayoutOptions::Center)
                .background_color(STAR_GOLD),
            SkiaLayout::column().spacing(1).vertical_options(LayoutOptions::Center).children((
                SkiaLabel::new(name).font_size(14).font_family(TITLE).text_color(INK).max_lines(1),
                SkiaLabel::new(country).font_size(11).text_color(MUTED).max_lines(1),
            )),
        )),))
}

fn place_pins(app: &App, cx: &mut Cx, model: Option<&SkiaModel3D>) {
    let points: Vec<[f32; 3]> = CITIES.iter().map(|c| on_globe(c.2, c.3)).collect();
    let on_screen = match model {
        Some(m) => positions(Some(m), &points),
        None => positions(cx.find(app.globe), &points),
    };
    place(cx, on_screen, &app.pins, &app.pin_names, app.open_pin, PIN_ANCHOR, CALLOUT.0, CALLOUT_RISE);
}

/// The light shafts of the globe's sunrise.
const SUNRISE: LightShafts = LightShafts { strength: 0.6, length: 0.8, sun_size: 0.06 };

/// The sunrise's lights for a view (yaw, pitch in degrees): the sun stays just behind the Earth's
/// upper right rim as the globe turns, a dim sky lights the side facing the viewer.
fn sunrise_lights(yaw: f32, pitch: f32) -> [Light; 2] {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    // The lights' space: x right, y toward the model's front, z up. The camera is at `eye`.
    let eye = glam::Vec3::new(yaw.sin() * pitch.cos(), yaw.cos() * pitch.cos(), pitch.sin());
    let right = glam::Vec3::new(yaw.cos(), -yaw.sin(), 0.0);
    let up = (-eye).cross(right);
    let sun = (-eye + right * 0.19 + up * 0.16).normalize();
    [
        Light::Sky { top: Color::from_rgb(70, 80, 110), bottom: Color::from_rgb(10, 12, 24) },
        // The rays travel from the sun toward the viewer.
        Light::Directional { direction: (-sun).to_array(), color: Color::from_rgb(255, 222, 186), intensity: 2.6 },
    ]
}

fn globe_with_pins(app: &mut App) -> Build<SkiaShape> {
    let stage = sunk(left_column(SkiaShape::new(), VIEW.0, VIEW.1).corner_radius(14).background_color(Color::from_rgb(8, 10, 22)).is_clipped_to_bounds(true)).children((
        SkiaModel3D::from_model(&globe())
            .accessibility_role(Aria::IMG).accessibility_label("Globe with office pins, 3D view")
            .view_angles(-20.0, 15.0)
            // A little away from the tight fit: the globe sits in space with room around it.
            .zoom(1.15)
            .auto_rotate(10.0)
            // A swipe keeps the Earth turning, slowing as a scroll does.
            .fling(true)
            .pinch_zoom(true)
            .min_zoom(0.6)
            .max_zoom(2.2)
            .reset_on_double_tap(true)
            .material_image("earth", Texture3D::decode(EARTH).expect("the Earth picture"))
            .fill()
            .assign(&mut app.globe)
            .on_view_changed(|me, app: &mut App, cx| {
                if app.sunrise {
                    let (yaw, pitch, _) = me.control_mut().view();
                    me.set_lights(&sunrise_lights(yaw, pitch));
                }
                place_pins(app, cx, Some(me.control_mut()))
            }),
        // The pins, then their labels over every pin.
        SkiaLayout::new().fill().children((
            (0..CITIES.len())
                .map(|i| {
                    pin(CITIES[i].0, &mut app.pulses[i]).assign(&mut app.pins[i]).on_tapped(move |_me, app: &mut App, cx| {
                        app.open_pin = if app.open_pin == Some(i) { None } else { Some(i) };
                        place_pins(app, cx, None);
                    })
                })
                .collect::<Vec<_>>(),
            (0..CITIES.len()).map(|i| callout(CITIES[i].0, CITIES[i].1).assign(&mut app.pin_names[i])).collect::<Vec<_>>(),
        )),
    ));
    panel(
        "Globe with pins",
        "Drag the Earth to turn it. Pins stay on their cities and hide behind the globe; tap one for its name.",
        (split((
            stage,
            SkiaLayout::column().spacing(10).fill_x().children((
                SkiaLayout::column().fill_x().spacing(4).use_cache(CacheType::Image).children((
                    copyable("Our offices").font_size(24).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
                    copyable("Pick a city to turn the globe to it, or tap a pin.").font_size(13).text_color(MUTED),
                )),
                SkiaLayout::wrap().spacing(8).accessibility_role(Aria::RADIO_GROUP).accessibility_label("Cities").children(
                    (0..CITIES.len())
                        .map(|i| {
                            choice(CITIES[i].0, None, move |app| app.city == Some(i)).on_tapped(move |_me, app: &mut App, cx| {
                                (app.open_pin, app.city) = (Some(i), Some(i));
                                turn_to_city(app, cx, i);
                            })
                        })
                        .collect::<Vec<_>>(),
                ),
                // The globe turning by itself: on from the start, a turn to a city keeps it going.
                SkiaLayout::row().spacing(10).margin((0.0, 6.0, 0.0, 0.0)).children((
                    SkiaLabel::new("Spin").font_size(14).font_family(TITLE).text_color(INK).vertical_options(LayoutOptions::Center).accessibility_role(Aria::PRESENTATION),
                    Switch3D::new(true, "Spin").vertical_options(LayoutOptions::Center).accessibility_hint("The globe turns by itself").on_tapped(|me, app: &mut App, cx| {
                        app.spin_paused = !app.spin_paused;
                        me.set_on(!app.spin_paused);
                        if let Some(mut globe) = cx.get_mut(app.globe) {
                            globe.set_auto_rotate(if app.spin_paused { 0.0 } else { 10.0 });
                        }
                    }),
                )),
                // The sun rising behind the Earth: off from the start.
                SkiaLayout::row().spacing(10).children((
                    SkiaLabel::new("Sunrise").font_size(14).font_family(TITLE).text_color(INK).vertical_options(LayoutOptions::Center).accessibility_role(Aria::PRESENTATION),
                    Switch3D::new(false, "Sunrise").vertical_options(LayoutOptions::Center).accessibility_hint("The sun rises behind the Earth").on_tapped(|me, app: &mut App, cx| {
                        app.sunrise = !app.sunrise;
                        me.set_on(app.sunrise);
                        if let Some(mut globe) = cx.get_mut(app.globe) {
                            let (yaw, pitch, _) = globe.control_mut().view();
                            let lights = sunrise_lights(yaw, pitch);
                            globe.set_lights(if app.sunrise { &lights[..] } else { &[] });
                            globe.set_light_shafts(app.sunrise.then_some(SUNRISE));
                        }
                    }),
                )),
                copyable("Image: NASA Blue Marble").font_size(12).text_color(MUTED),
            )),
        )),),
    )
}

// ---------------------------------------------------------------- 5. 3D next to normal UI

/// A bone's rotation from its rest pose (the file's), turned by degrees around its own x, y and z,
/// as the euler angles `set_node_rotation` takes.
fn bone(rest: [f32; 4], x: f32, y: f32, z: f32) -> [f32; 3] {
    let q = Quat::from_array(rest) * Quat::from_euler(EulerRot::XYZ, x.to_radians(), y.to_radians(), z.to_radians());
    let (a, b, c) = q.to_euler(EulerRot::XYZ);
    [a.to_degrees(), b.to_degrees(), c.to_degrees()]
}

const HEAD_REST: [f32; 4] = [-0.056, 0.0, 0.0, 0.998];
const UPPER_L_REST: [f32; 4] = [0.527, 0.504, 0.474, -0.494];
const UPPER_R_REST: [f32; 4] = [0.527, -0.504, -0.474, -0.494];
const LOWER_L_REST: [f32; 4] = [-0.029, 0.262, -0.281, 0.923];
const LOWER_R_REST: [f32; 4] = [-0.029, -0.262, 0.281, 0.923];
const EAR1_L_REST: [f32; 4] = [0.095, -0.049, -0.194, 0.975];
const EAR1_R_REST: [f32; 4] = [0.095, 0.049, 0.193, 0.975];

/// The mascot watches the field that has the keyboard, and covers its eyes for the password.
fn pose_mascot(app: &App, cx: &mut Cx) {
    let Some(mut mascot) = cx.get_mut(app.mascot) else { return };
    match app.focused {
        Some(Field::Password) => {
            // The head tips down behind the hands over its eyes; the ears lie back, clear of the
            // face and the hands (as the .NET gallery, tuned by a probe sweep).
            mascot.set_node_rotation("Head", bone(HEAD_REST, 20.0, 0.0, 0.0));
            mascot.set_node_rotation("Ear1.L", bone(EAR1_L_REST, -25.0, 0.0, 0.0));
            mascot.set_node_rotation("Ear1.R", bone(EAR1_R_REST, -25.0, 0.0, 0.0));
            mascot.reset_node("Ear2.L");
            mascot.reset_node("Ear2.R");
            mascot.set_node_rotation("UpperArm.L", bone(UPPER_L_REST, -140.0, -150.0, 60.0));
            mascot.set_node_rotation("LowerArm.L", bone(LOWER_L_REST, 0.0, 0.0, 85.0));
            mascot.set_node_rotation("UpperArm.R", bone(UPPER_R_REST, 40.0, 30.0, 120.0));
            mascot.set_node_rotation("LowerArm.R", bone(LOWER_R_REST, 0.0, 0.0, -85.0));
        }
        focused => {
            for part in ["UpperArm.L", "UpperArm.R", "LowerArm.L", "LowerArm.R", "Ear1.L", "Ear1.R", "Ear2.L", "Ear2.R"] {
                mascot.reset_node(part);
            }
            match focused {
                // The form is to the mascot's right (the viewer's left): turn there, and down the fields.
                // Along the text: from the field's start (far left) toward its end as it grows.
                Some(Field::Name) => mascot.set_node_rotation("Head", bone(HEAD_REST, 10.0, along(app.name.chars().count()), 0.0)),
                Some(Field::Email) => mascot.set_node_rotation("Head", bone(HEAD_REST, 22.0, along(app.email.chars().count()), 0.0)),
                _ => mascot.reset_node("Head"),
            };
        }
    }
}

/// The mascot's view yaw: its body already faces the form.
const MASCOT_YAW: f32 = 32.0;

/// The head's turn toward the caret, on top of the body's: -30 degrees at the start of a field
/// (its left end, farther away), -10 at 30 letters.
fn along(letters: usize) -> f32 {
    -30.0 + 20.0 * (letters as f32 / 30.0).min(1.0)
}

/// What stops a sign-up, if anything.
fn sign_up_problem(app: &App) -> Option<&'static str> {
    if app.name.trim().is_empty() {
        Some("Please tell us your name.")
    } else if !app.email.contains('@') || !app.email.contains('.') {
        Some("That email does not look right.")
    } else if app.password_len < 8 {
        Some("Use at least 8 characters for the password.")
    } else {
        None
    }
}

fn form_field(placeholder: &str, which: Field) -> Build<SkiaEditor> {
    SkiaEditor::new()
        .placeholder_text(placeholder)
        .accessibility_label(placeholder)
        .fill_x()
        .height_request(44)
        .padding((12.0, 10.0))
        .font_size(15)
        .text_color(INK)
        .background_color(STAGE)
        .corner_radius(10)
        .on_focus_changed(move |_me, app: &mut App, cx, focused| {
            if focused {
                app.focused = Some(which);
            } else if app.focused == Some(which) {
                app.focused = None;
            }
            pose_mascot(app, cx);
        })
}

fn sign_up(app: &mut App) -> Build<SkiaShape> {
    let form = sunk(SkiaShape::new().corner_radius(14).background_color(PAGE).padding(24).width_request(420))
        // The form beside a mascot that moves every frame: blitted, drawn again when a field changes.
        .use_cache(CacheType::Image)
        .observe(|me, app: &App| {
            let wide = two_columns(app);
            me.set_width_request(if wide { 420.0 } else { -1.0 });
            me.set_horizontal_options(if wide { LayoutOptions::Start } else { LayoutOptions::Fill });
        })
        .children((SkiaLayout::column().spacing(12).fill_x().children((
        copyable("Create your account").font_size(22).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
        copyable("It takes a minute. Our mascot will not peek at your password.").font_size(13).text_color(MUTED),
        form_field("Name", Field::Name).on_text_changed(|_me, app: &mut App, cx, text| {
            app.name = text.to_owned();
            pose_mascot(app, cx);
        }),
        form_field("Email", Field::Email).on_text_changed(|_me, app: &mut App, cx, text| {
            app.email = text.to_owned();
            pose_mascot(app, cx);
        }),
        form_field("Password", Field::Password).is_password(true).on_text_changed(|_me, app: &mut App, _cx, text| app.password_len = text.chars().count()),
        Button3D::new("Sign up", ACCENT, Some(-1.0)).fill_x().on_tapped(|_me, app: &mut App, cx| {
            app.problem = sign_up_problem(app);
            app.signed_up = app.problem.is_none();
            app.focused = None;
            pose_mascot(app, cx);
            if let Some(mut mascot) = cx.get_mut(app.mascot) {
                mascot.play_once(if app.signed_up { "CharacterArmature|Wave" } else { "CharacterArmature|No" });
            }
        }),
        SkiaLabel::new("").font_size(14).text_color(GOLD).height_request(20).accessibility_live(Aria::LIVE_POLITE).observe(|me, app: &App| {
            me.set_text(match (app.signed_up, app.problem) {
                (true, _) => format!("Welcome aboard, {}!", app.name.trim()),
                (false, Some(problem)) => problem.to_owned(),
                _ => String::new(),
            });
            me.set_text_color(if app.signed_up { GOLD } else { BAD });
        }),
    )),));
    panel(
        "3D next to normal UI",
        "A plain sign-up form with a 3D mascot beside it: it watches what you type and looks away from your password.",
        (split((
            form,
            sunk(SkiaShape::new().corner_radius(14).background_color(STAGE).fill_x().height_request(VIEW.1))
                .observe(|me, app: &App| me.set_height_request(if two_columns(app) { VIEW.1 } else { STACKED_VIEW }))
                .children((SkiaModel3D::from_url("")
                .accessibility_role(Aria::IMG).accessibility_label("Mascot, 3D view")
                .on_load_state(|_me, app: &mut App, cx, state| loaded(app, cx, AVATAR, state))
                .animation("CharacterArmature|Idle")
                // Framed for what it does here, not for the file's jumps and falls it never plays.
                .frame_animations(&["CharacterArmature|Idle", "CharacterArmature|Wave", "CharacterArmature|No"])
                // Seen from its left: it faces the form, which is to the left on screen.
                .view_angles(MASCOT_YAW, 8.0)
                .orbit(false)
                .fill()
                .assign(&mut app.mascot), cover(app, AVATAR, STAGE, 14.0, false))),
        )),),
    )
}

// ---------------------------------------------------------------- the frame loop

/// One frame of the page. A section moves only while some of it is on screen, on a clock of its
/// own that stands still meanwhile, so it goes on where it was when it scrolls back in. When
/// nothing on screen moves, the loop stops and the page asks for no frames; scrolling, a resize,
/// the tab, a tap that starts something and a file that arrives start it again (`wake`).
fn game_loop(game: &mut Mut<'_, DrawnGame>, app: &mut App, cx: &mut Cx, delta: f32) {
    if !app.spinning {
        app.spinning = true;
        reveal(app, cx);
    }
    pump_loads(app, cx);
    if app.news.replace(false) {
        reveal(app, cx);
    }
    let seen = |cx: &Cx, id: ControlId| !cx.visible_rect(id).is_empty();
    // Something on screen moves, or an animation the app started runs.
    let mut moving = app.busy();

    // The product viewer's spinner and the covers of what still loads.
    app.spin_time += delta;
    let turn = (app.spin_time * 360.0) % 360.0;
    if app.load == LoadState3D::Loading
        && let Some(mut spinner) = cx.get_mut(app.spinner)
    {
        spinner.set_value1(turn);
    }
    for c in app.covers.iter().filter(|c| !c.gone) {
        if seen(cx, c.spinner.into()) {
            moving = true;
            if let Some(mut spinner) = cx.get_mut(c.spinner) {
                spinner.set_rotation(turn);
            }
        }
    }

    // The globe's pins pulse while it is in view.
    if seen(cx, app.globe.into()) {
        moving = true;
        app.pulse_time += delta;
        let t = app.pulse_time;
        for (i, flare) in app.pulses.iter().enumerate() {
            // Each city's flare flashes once every 2.6 s, the cities out of step: it swells and turns a
            // little at the flash, small between flashes.
            let phase = (t / 2.6 + i as f32 * 0.37).fract();
            let flash = (phase * std::f32::consts::PI).sin().max(0.0).powi(8);
            if let Some(mut flare) = cx.get_mut(*flare) {
                flare.set_scale_x(0.45 + 0.75 * flash);
                flare.set_scale_y(0.45 + 0.75 * flash);
                flare.set_rotation(20.0 * flash);
            }
        }
    }
    let drawn = app.thumbs.iter().filter(|h| !cx.visible_rect(**h).is_empty()).count();
    if drawn != app.thumbs_drawn {
        app.thumbs_drawn = drawn;
    }
    let price = SWATCHES[app.swatch].4;
    if app.price_shown != price {
        // Counts at 2,800 dollars a second: the largest jump (Linen to Leather) takes a quarter second.
        let step = (price - app.price_shown).signum() * (700.0 * 4.0 * delta).max(1.0);
        app.price_shown = if (price - app.price_shown).abs() <= step.abs() { price } else { app.price_shown + step };
    }
    if let Some((from, to, s)) = app.globe_glide {
        let s = (s + delta / 0.6).min(1.0);
        let v = ease_in_out(s);
        if let Some(mut globe) = cx.get_mut(app.globe) {
            globe.set_view_angles(from.0 + (to.0 - from.0) * v, from.1 + (to.1 - from.1) * v);
        }
        app.globe_glide = (s < 1.0).then_some((from, to, s));
    }
    if app.flip < 1.0 {
        app.flip = (app.flip + delta / 0.7).min(1.0);
        let from = if app.back_shown { 180.0 } else { 0.0 };
        let yaw = from + 180.0 * ease_in_out(app.flip);
        if let Some(mut card) = cx.get_mut(app.card) {
            card.set_view_angles(yaw, 0.0);
        }
        if app.flip >= 1.0 {
            app.back_shown = !app.back_shown;
        }
    }

    // The confetti falls while it is in view.
    if app.pieces.is_empty()
        && let Some(mut rain) = cx.get_mut(app.rain)
    {
        for i in 0..28 {
            let d = &mut app.random;
            let p = Piece { x: d.next() * RAIN.0, y: d.next() * RAIN.1, fall: 40.0 + d.next() * 50.0, sway: d.next() * TAU, spin: 120.0 + d.next() * 300.0, facing: d.next() * 360.0 };
            let name = format!("c{i}");
            rain.add(&name, if i % 4 == 0 { "star" } else { "paper" }, p.x, p.y, if i % 4 == 0 { 18.0 } else { 11.0 });
            rain.set_material_color(&name, "piece", Some(CONFETTI[i % CONFETTI.len()]));
            app.pieces.push(p);
        }
    }
    if seen(cx, app.rain.into()) {
        moving = true;
        app.rain_time += delta;
        let t = app.rain_time;
        if let Some(mut rain) = cx.get_mut(app.rain) {
            for (i, p) in app.pieces.iter_mut().enumerate() {
                (p.y, p.facing) = (p.y + p.fall * delta, p.facing + p.spin * delta);
                if p.y > RAIN.1 + 16.0 {
                    p.y = -12.0;
                }
                let name = format!("c{i}");
                rain.set_position(&name, p.x + (t * 2.0 + p.sway).sin() * 10.0, p.y);
                rain.set_facing(&name, p.facing);
            }
        }
    }

    // The mobs: placed once their model is here, walking and panning while the field is in view.
    if app.walkers.len() != app.mobs
        && let Some(mut field) = cx.get_mut(app.field)
    {
        field.clear();
        app.walkers.clear();
        for i in 0..app.mobs {
            let d = &mut app.random;
            let w = Walker { x: d.next() * FIELD.0, y: GROUND.0 + 10.0 + d.next() * (GROUND.1 - GROUND.0 - 10.0), speed: (if d.next() < 0.5 { -1.0 } else { 1.0 }) * (30.0 + d.next() * 50.0), hop: 0.0 };
            let name = format!("m{i}");
            // The model is still loading: placed in a later frame.
            if !field.add(&name, "slime", w.x, w.y, 46.0) {
                app.walkers.clear();
                break;
            }
            field.play(&name, "CharacterArmature|Walk");
            field.set_speed(&name, 0.8 + d.next() * 0.5);
            field.set_facing(&name, if w.speed > 0.0 { 90.0 } else { -90.0 });
            app.walkers.push(w);
        }
    }
    if !app.walkers.is_empty() && !app.arrived.borrow().contains(MOB) {
        arrive(app, cx, MOB);
    }
    if seen(cx, app.field.into()) {
        moving = true;
        // The scene pans: every layer slides by its share, the ground (and the mobs on it) the most.
        app.pan += PAN_SPEED * delta;
        for (layer, share) in app.scenery.iter().zip(PARALLAX) {
            // Every frame the exact share of the pan, a fraction of a pixel too: snapped to whole pixels
            // a slow layer stood still for frames and then jumped a pixel. A layer holds its scenery
            // twice over (2000 points) as continuous shapes, so it slides by up to 1000 points and
            // starts over with nothing joined anywhere.
            let shift = (app.pan * share).rem_euclid(FIELD.0);
            if let Some(mut layer) = cx.get_mut(*layer) {
                layer.set_translation_x(-shift);
            }
        }
        if let Some(mut field) = cx.get_mut(app.field) {
            for (i, w) in app.walkers.iter_mut().enumerate() {
                // Walking on the ground, which moves with the pan; off one side, back in at the other.
                w.x += (w.speed - PAN_SPEED) * delta;
                if w.x < -40.0 {
                    w.x += FIELD.0 + 80.0;
                } else if w.x > FIELD.0 + 40.0 {
                    w.x -= FIELD.0 + 80.0;
                }
                // A tapped one hops: up and back down in an arc while its jump plays.
                let lift = if w.hop > 0.0 { (std::f32::consts::PI * w.hop / HOP.0).sin() * HOP.1 } else { 0.0 };
                w.hop = if w.hop > 0.0 && w.hop + delta < HOP.0 { w.hop + delta } else { 0.0 };
                field.set_position(&format!("m{i}"), w.x, w.y - lift);
            }
        }
    }
    if !moving {
        game.stop_loop();
    }
}

/// Starts the page's loop again (it stopped when nothing on screen moved): the next frame looks
/// at what is in view now.
fn wake(app: &App, cx: &mut Cx) {
    if let Some(mut game) = cx.get_mut(app.game) {
        game.start_loop(0.0);
    }
}

impl App {
    /// An animation the app started runs: a flip, a glide to a city, the price counting, the sofa
    /// loading, mobs to place.
    fn busy(&self) -> bool {
        self.flip < 1.0
            || self.globe_glide.is_some()
            || self.price_shown != SWATCHES[self.swatch].4
            || self.load == LoadState3D::Loading
            || self.walkers.len() != self.mobs
    }
}

// ---------------------------------------------------------------- the mobs' side-scroller

/// Where the mobs walk: the top and bottom of the ground band, field points.
const GROUND: (f32, f32) = (196.0, 262.0);
/// How fast the scene pans, points per second, and each layer's share of it (far ones move less).
const PAN_SPEED: f32 = 33.0;
/// "Drawn" mobs: the flat-shaded trick of the made-in-code pieces, a toon look with an ink outline.
const DRAWN_MOBS: (Look, f32, Color) = (Look::Toon, 2.0, Color::from_rgb(43, 37, 64));
/// No outline (the 3D look).
fn ink_none() -> Color {
    Color::TRANSPARENT
}

const PARALLAX: [f32; 4] = [0.08, 0.2, 0.45, 1.0];

/// A ridge line across two fields (2000 points) down to `bottom`, as one shape: its waves repeat every
/// 1000 points, so a layer slid back by 1000 looks the same. A shape stretches its path's own box over
/// its rect, so the rect is set to exactly that box.
fn ridge(base: f32, waves: &[(f32, f32, f32)], bottom: f32, colors: (Color, Color)) -> Build<SkiaShape> {
    let y = |x: f32| base - waves.iter().map(|(amp, period, phase)| amp * (x / period * TAU + phase).sin()).sum::<f32>();
    let points: Vec<(f32, f32)> = (0..=200).map(|i| (i as f32 * 10.0, y(i as f32 * 10.0))).collect();
    let top = points.iter().map(|p| p.1).fold(bottom, f32::min);
    let mut d = format!("M0 {bottom}");
    for (x, y) in &points {
        d.push_str(&format!(" L{x:.0} {y:.1}"));
    }
    d.push_str(&format!(" L2000 {bottom} Z"));
    SkiaShape::new()
        .shape_type(ShapeType::Path)
        .path_data(d)
        .width_request(2.0 * FIELD.0)
        .height_request(bottom - top)
        .top(top)
        .background_color(colors.0)
        .fill_gradient(gradient(colors.0, colors.1))
}

/// A moving layer: its scenery twice over (2000 points), cached as one picture; the frame loop only
/// slides it. Two separate copies met in a line: the second copy's grass, drawn after the first
/// copy's dirt, showed through the second copy's edge. A child gets no more than the room its parent
/// gives it, so the negative right margin gives the layer the second 1000 points.
fn layer(children: impl IntoChildren) -> Build<SkiaLayout> {
    SkiaLayout::new()
        .width_request(2.0 * FIELD.0)
        .height_request(FIELD.1)
        .margin((0.0, 0.0, -FIELD.0, 0.0))
        .use_cache(CacheType::Operations)
        .children(children)
}

fn gradient(from: Color, to: Color) -> SkiaGradient {
    SkiaGradient::new(GradientType::Linear, [from, to]).start_x_ratio(0.5).start_y_ratio(0.0).end_x_ratio(0.5).end_y_ratio(1.0)
}

/// One copy of each moving layer, far to near: clouds, far hills, near hills, the ground and its path.
fn scenery_layers() -> [Build<SkiaLayout>; 4] {
    let h = FIELD.1;
    let cloud = |x: f32, y: f32, k: f32| {
        SkiaLayout::new().left(x).top(y).children((
            SkiaShape::new().shape_type(ShapeType::Ellipse).width_request(90.0 * k).height_request(30.0 * k).top(14.0 * k).background_color(Color::from_argb(220, 255, 255, 255)),
            SkiaShape::new().shape_type(ShapeType::Circle).width_request(44.0 * k).height_request(44.0 * k).left(18.0 * k).background_color(Color::from_argb(230, 255, 255, 255)),
            SkiaShape::new().shape_type(ShapeType::Circle).width_request(32.0 * k).height_request(32.0 * k).left(46.0 * k).top(8.0 * k).background_color(Color::from_argb(230, 255, 255, 255)),
        ))
    };
    [
        layer(
            [(60.0, 26.0, 1.0), (340.0, 52.0, 0.7), (610.0, 18.0, 1.2), (860.0, 60.0, 0.8)]
                .into_iter()
                .flat_map(|(x, y, k)| [cloud(x, y, k), cloud(x + FIELD.0, y, k)])
                .collect::<Vec<_>>(),
        ),
        layer((ridge(150.0, &[(22.0, 1000.0, 0.3), (12.0, 500.0, 1.7), (5.0, 250.0, 0.4)], h, (Color::from_rgb(150, 190, 196), Color::from_rgb(176, 210, 210))),)),
        layer((ridge(190.0, &[(26.0, 1000.0, 2.1), (14.0, 333.33, 0.9), (6.0, 200.0, 2.5)], h, (Color::from_rgb(98, 160, 104), Color::from_rgb(70, 128, 80))),)),
        layer((
            // Grass, a lighter rim along its top, and the dirt path the mobs walk on.
            ridge(GROUND.0 - 6.0, &[(3.0, 500.0, 0.0), (2.0, 125.0, 1.3)], h, (Color::from_rgb(112, 178, 72), Color::from_rgb(64, 120, 48))),
            ridge(GROUND.0 + 22.0, &[(4.0, 1000.0, 0.8), (3.0, 250.0, 2.2)], GROUND.1 + 4.0, (Color::from_rgb(214, 182, 128), Color::from_rgb(190, 152, 98))),
        )),
    ]
}

/// Sky and sun standing still, then each moving layer twice, side by side (their handles go to
/// `layers`), painted with gradients and smooth outlines.
fn side_scroller(layers: &mut [Handle<SkiaLayout>; 4]) -> Vec<Detached> {
    let mut children: Vec<Detached> = vec![
        SkiaShape::new().fill().background_color(Color::from_rgb(120, 190, 240)).fill_gradient(gradient(Color::from_rgb(92, 164, 232), Color::from_rgb(214, 238, 250))).into(),
        SkiaShape::new()
            .shape_type(ShapeType::Circle)
            .width_request(70)
            .height_request(70)
            .left(760)
            .top(34)
            .background_color(Color::from_rgb(255, 236, 170))
            .shadows(SkiaShadow::new(Color::from_rgb(255, 230, 150)).x(0).y(0).blur(26).opacity(0.9))
            .into(),
    ];
    // Far layers first.
    for (handle, layer) in layers.iter_mut().zip(scenery_layers()) {
        children.push(layer.assign(handle).into());
    }
    children
}

/// A view still loading its file or picture.
struct Cover {
    key: &'static str,
    root: Handle<SkiaShape>,
    spinner: Handle<SkiaShape>,
    gone: bool,
}

/// What a 3D view shows until its file or picture is there: its own surface (`color`, corners of
/// `radius`), a small spinner and "Loading…" (the spinner alone when `small`). It fades out when
/// `key` has arrived (`reveal`).
fn cover(app: &mut App, key: &'static str, color: Color, radius: f32, small: bool) -> Build<SkiaShape> {
    let mut c = Cover { key, root: Handle::default(), spinner: Handle::default(), gone: false };
    let size = if small { 20.0 } else { 30.0 };
    let spinner = SkiaShape::new()
        .shape_type(ShapeType::Arc)
        .width_request(size)
        .height_request(size)
        .stroke_color(ACCENT)
        .stroke_width(3)
        .value2(270.0)
        .horizontal_options(LayoutOptions::Center)
        .assign(&mut c.spinner);
    let content = SkiaLayout::column().spacing(10).horizontal_options(LayoutOptions::Center).vertical_options(LayoutOptions::Center);
    let content = match small {
        true => content.children((spinner,)),
        false => content.children((spinner, SkiaLabel::new("Loading…").font_size(13).text_color(MUTED).horizontal_options(LayoutOptions::Center))),
    };
    let built = SkiaShape::new()
        .fill()
        .corner_radius(radius)
        .background_color(color)
        .input_transparent(true)
        .children((content,))
        .assign(&mut c.root);
    app.covers.push(c);
    built
}

/// A model view's file loaded (or failed): the covers of `key` go.
fn loaded(app: &mut App, cx: &mut Cx, key: &'static str, state: LoadState3D) {
    if state != LoadState3D::Loading {
        arrive(app, cx, key);
    }
}

/// `key` is here: its covers fade out, and the page's loop starts the next files.
fn arrive(app: &mut App, cx: &mut Cx, key: &'static str) {
    app.arrived.borrow_mut().insert(key);
    reveal(app, cx);
    wake(app, cx);
}

/// Fades out the covers of what arrived (their spinners turn in `game_loop` while in view).
fn reveal(app: &mut App, cx: &mut Cx) {
    let arrived = app.arrived.borrow();
    for c in app.covers.iter_mut().filter(|c| !c.gone) {
        if arrived.contains(c.key) {
            c.gone = true;
            cx.fade_to(c.root, 0.0, 300, easing::sin_out);
        }
    }
}

/// Starts the files below the first screen in page order, `LOADS_AT_ONCE` at a time.
fn pump_loads(app: &mut App, cx: &mut Cx) {
    let busy = {
        let arrived = app.arrived.borrow();
        app.loads.iter().filter(|(key, started)| *started && !arrived.contains(key)).count()
    };
    let mut free = LOADS_AT_ONCE.saturating_sub(busy);
    for i in 0..app.loads.len() {
        if free == 0 {
            break;
        }
        let (key, started) = app.loads[i];
        if started {
            continue;
        }
        app.loads[i].1 = true;
        free -= 1;
        match key {
            FONTS => fetch_fonts(app, cx),
            url => {
                for model in models_of(app, url) {
                    if let Some(mut model) = cx.get_mut(model) {
                        model.set_source(url);
                    }
                }
            }
        }
    }
}

/// The views showing the model at `url`, which wait for their file (`pump_loads`).
fn models_of(app: &App, url: &str) -> Vec<Handle<SkiaModel3D>> {
    let mut models: Vec<Handle<SkiaModel3D>> = (0..ROWS).filter(|i| PRODUCTS[i % PRODUCTS.len()].0 == url).map(|i| app.thumbs[i]).collect();
    if url == AVATAR {
        models.push(app.mascot);
    }
    if url == CHEST {
        models.push(app.chest);
    }
    models
}

/// The gallery's fonts, then the textures drawn with them: the card's faces and the box labels.
fn fetch_fonts(app: &App, cx: &mut Cx) {
    let fonts: Rc<RefCell<[Option<Vec<u8>>; 2]>> = Rc::default();
    let (card, product, game, labels, label) = (app.card, app.product, app.game, app.labels.clone(), app.label);
    for (i, file) in [FONT_FILE, TITLE_FONT_FILE].into_iter().enumerate() {
        let (fonts, labels, arrived, news) = (fonts.clone(), labels.clone(), app.arrived.clone(), app.news.clone());
        cx.fetch_bytes(file, move |cx, bytes| {
            let mut fonts = fonts.borrow_mut();
            fonts[i] = Some(bytes);
            let [Some(font), Some(title_font)] = &*fonts else { return };
            if !font.is_empty() && !title_font.is_empty() {
                let (front, back) = card_faces(font);
                *labels.borrow_mut() = self::labels(title_font);
                if let Some(mut card) = cx.get_mut(card) {
                    card.set_material_image("front", Some(front));
                    card.set_material_image("back", Some(back));
                }
                let first = labels.borrow()[label].clone();
                if let Some(mut product) = cx.get_mut(product) {
                    product.set_material_image("box", Some(first));
                }
            }
            arrived.borrow_mut().insert(FONTS);
            news.set(true);
            if let Some(mut game) = cx.get_mut(game) {
                game.start_loop(0.0);
            }
        });
    }
}

fn next_label(app: &mut App, cx: &mut Cx) {
    let labels = app.labels.borrow();
    if labels.is_empty() {
        return;
    }
    app.label = (app.label + 1) % labels.len();
    if let Some(mut product) = cx.get_mut(app.product) {
        product.set_material_image("box", Some(labels[app.label].clone()));
    }
}

// ---------------------------------------------------------------- the page

/// The boss fight's dragon: idle and hit animations.
const BOSS_IDLE: &str = "CharacterArmature|Flying_Idle";
const BOSS_HIT: &str = "CharacterArmature|HitReact";

/// How a move plays.
#[derive(Clone, Copy, PartialEq)]
enum MoveKind {
    /// Loops until another move.
    Loop,
    /// Plays once, then back to the loop.
    Once,
    /// Plays once and stays on its last frame.
    Hold,
}

/// The boss's moves: the caption, the glTF animation and how it plays, in the order of a fight.
const MOVES: [(&str, &str, MoveKind); 7] = [
    ("Idle", BOSS_IDLE, MoveKind::Loop),
    ("Fly", "CharacterArmature|Fast_Flying", MoveKind::Loop),
    ("Punch", "CharacterArmature|Punch", MoveKind::Once),
    ("Headbutt", "CharacterArmature|Headbutt", MoveKind::Once),
    ("Yes", "CharacterArmature|Yes", MoveKind::Once),
    ("No", "CharacterArmature|No", MoveKind::Once),
    ("Death", "CharacterArmature|Death", MoveKind::Hold),
];

/// Skin colors for the dragon's main material; `None` = the file's own.
const SKINS: [(&str, Option<Color>); 4] = [
    ("Ember", None),
    ("Frost", Some(Color::from_rgb(70, 150, 230))),
    ("Venom", Some(Color::from_rgb(90, 190, 80))),
    ("Shadow", Some(Color::from_rgb(70, 60, 90))),
];

const EMBER: Color = Color::from_rgb(190, 70, 30);
const BOSS_BUTTON: Color = Color::from_rgb(44, 40, 52);
const MOVES_ACCENT: Color = Color::from_rgb(255, 122, 69);
const BOSS_TOGGLE: Color = Color::from_rgb(60, 54, 72);
const RAGE: Color = Color::from_rgb(200, 30, 40);
const BOSS_MUTED: Color = Color::from_rgb(190, 180, 200);

fn move_caption(animation: &str) -> &'static str {
    MOVES.iter().find(|m| m.1 == animation).map_or(if animation == BOSS_HIT { "Hit" } else { "Move" }, |m| m.0)
}

fn boss_caption(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(13).text_color(BOSS_MUTED).horizontal_options(LayoutOptions::Center).accessibility_role(Aria::HEADING)
}

fn move_button((caption, animation, kind): (&'static str, &'static str, MoveKind)) -> Build<Button3D> {
    Button3D::new(caption, BOSS_BUTTON, Some(100.0))
        .observe(move |me, app: &App| {
            let lit = app.boss_lit == caption;
            me.set_fill(if lit { MOVES_ACCENT } else { BOSS_BUTTON });
            // The lit move reads as pressed to screen readers.
            me.set_accessibility_is_pressed(Some(lit));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            if let Some(mut boss) = cx.get_mut(app.boss) {
                match kind {
                    MoveKind::Loop => {
                        boss.play(animation);
                        app.boss_looping = caption;
                    }
                    MoveKind::Once => {
                        boss.play_once(animation);
                    }
                    MoveKind::Hold => {
                        boss.hold(animation);
                        app.boss_looping = caption;
                    }
                }
                app.boss_lit = caption;
            }
            app.boss_news = format!("{caption}…");
        })
}

fn skin_button((caption, color): (&'static str, Option<Color>)) -> Build<Button3D> {
    let swatch = color.unwrap_or(EMBER);
    Button3D::outlined(caption, BOSS_BUTTON, Some(100.0), swatch, 2.0)
        .accessibility_role(Aria::RADIO)
        .observe(move |me, app: &App| {
            let on = app.boss_skin == caption;
            me.set_fill(if on { swatch } else { BOSS_BUTTON });
            me.set_accessibility_is_pressed(Some(on));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            if let Some(mut boss) = cx.get_mut(app.boss) {
                boss.set_material_color("Dragon_Main", color);
            }
            app.boss_skin = caption;
        })
}

/// The boss fight: a 3D dragon in a DrawnUI screen, driven by the app (the .NET gallery's BossPage).
fn boss_page(app: &mut App) -> Build<SkiaLayout> {
    (app.boss_looping, app.boss_lit, app.boss_skin) = ("Idle", "Idle", "Ember");
    app.boss_news = "Tap the dragon to hit it.".into();
    SkiaLayout::new().fill().assign(&mut app.boss_parts[0]).children((
        // The arena: a warm light behind the boss, drawn on the GPU once and kept there.
        SkiaShape::new().fill().background_color(Color::from_rgb(18, 14, 22)).use_cache(CacheType::GPU).fill_gradient(SkiaGradient {
            start_x_ratio: 0.5,
            start_y_ratio: 0.42,
            ..SkiaGradient::new(GradientType::Circular, vec![Color::from_rgb(92, 38, 30), Color::from_rgb(18, 14, 22)])
        }),
        // A short window (a small phone): the arena keeps the dragon at a usable size and the page
        // scrolls (`fit_arena`).
        SkiaScroll::new().fill().content(SkiaGrid::new().fill_x().height_request(700).padding(BOSS_PAD).row_spacing(BOSS_GAP).row_definitions("Auto,*,Auto,Auto").assign(&mut app.boss_arena).children((
            SkiaLayout::column().spacing(8).fill_x().use_cache(CacheType::Image).row(0).assign(&mut app.boss_parts[1]).children((
                copyable("BOSS FIGHT").font_size(30).font_family(TITLE).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center).accessibility_role(Aria::HEADING),
                copyable("A glTF model drawn in 3D inside DrawnUI, driven by the app. Drag it to turn it, tap it to hit it.")
                    .font_size(15)
                    .text_color(BOSS_MUTED)
                    .horizontal_text_alignment(TextAlignment::Center)
                    .horizontal_options(LayoutOptions::Center),
            )),
            SkiaModel3D::from_url(DRAGON)
                .accessibility_role(Aria::IMG).accessibility_label("Boss dragon, 3D view")
                .animation(BOSS_IDLE)
                .view_angles(30.0, 8.0)
                .fill()
                .row(1)
                .assign(&mut app.boss)
                .on_tapped_3d(|me, app: &mut App, _cx, hit| {
                    // A hit plays once and goes back to the loop; a dead dragon does not react.
                    if app.boss_looping != "Death" {
                        me.play_once(BOSS_HIT);
                    }
                    app.boss_news = format!("Hit on {}", hit.material.replace('_', " "));
                })
                .on_animation_ended(|_me, app: &mut App, _cx, name| {
                    let caption = move_caption(name);
                    app.boss_news = format!("{caption} finished");
                    // A one-shot move ended: the looping move's button lights again.
                    if app.boss_lit == caption {
                        app.boss_lit = app.boss_looping;
                    }
                })
                .on_load_state(|_me, app: &mut App, cx, state| loaded(app, cx, DRAGON, state)),
            cover(app, DRAGON, Color::TRANSPARENT, 0.0, false).row(1),
            copyable("")
                .font_size(15)
                .text_color(Color::WHITE)
                .horizontal_options(LayoutOptions::Center)
                .accessibility_live(Aria::LIVE_POLITE)
                .row(2)
                .assign(&mut app.boss_news_label)
                .observe(|me, app: &App| me.set_text(app.boss_news.clone())),
            SkiaLayout::column().spacing(10).fill_x().use_cache(CacheType::Image).row(3).assign(&mut app.boss_parts[2]).children((
                boss_caption("MOVES"),
                SkiaLayout::wrap()
                    .spacing(8)
                    .horizontal_options(LayoutOptions::Center)
                    .accessibility_role(Aria::TOOLBAR)
                    .accessibility_label("Moves")
                    .children(MOVES.iter().copied().map(move_button).collect::<Vec<_>>()),
                boss_caption("SKIN AND EYES (materials by name)"),
                SkiaLayout::wrap().spacing(8).horizontal_options(LayoutOptions::Center).accessibility_role(Aria::TOOLBAR).accessibility_label("Skin and eyes").children((
                    SKINS.iter().copied().map(skin_button).collect::<Vec<_>>(),
                    Button3D::new("Rage: off", BOSS_TOGGLE, Some(124.0))
                        .observe(|me, app: &App| {
                            me.set_text(if app.boss_rage { "Rage: on" } else { "Rage: off" });
                            me.set_fill(if app.boss_rage { RAGE } else { BOSS_TOGGLE });
                            me.set_accessibility_is_pressed(Some(app.boss_rage));
                        })
                        .on_tapped(|_me, app: &mut App, cx| {
                            app.boss_rage = !app.boss_rage;
                            if let Some(mut boss) = cx.get_mut(app.boss) {
                                boss.set_material_color("Eye_White", app.boss_rage.then_some(Color::from_rgb(255, 40, 30)));
                            }
                        }),
                    Button3D::new("Turn: off", BOSS_TOGGLE, Some(124.0))
                        .observe(|me, app: &App| {
                            me.set_text(if app.boss_turning { "Turn: on" } else { "Turn: off" });
                            me.set_accessibility_is_pressed(Some(app.boss_turning));
                        })
                        .on_tapped(|_me, app: &mut App, cx| {
                            app.boss_turning = !app.boss_turning;
                            if let Some(mut boss) = cx.get_mut(app.boss) {
                                boss.set_auto_rotate(if app.boss_turning { 30.0 } else { 0.0 });
                            }
                        }),
                )),
            )),
        ))),
    ))
}

const BOSS_PAD: f32 = 20.0;
const BOSS_GAP: f32 = 10.0;
/// The dragon never gets less than this, points: on a shorter window the page scrolls.
const MIN_DRAGON: f32 = 180.0;

/// Starts fitting the Boss arena to the page (after a resize, or when its tab shows).
fn fit_boss(app: &App, cx: &mut Cx) {
    cx.start_frame_loop(app.boss_arena, fit_arena);
}

/// The arena fills the page and the dragon takes what the texts and buttons leave; when that is
/// less than `MIN_DRAGON` (a short window) the arena grows past the page and the page scrolls.
/// Runs a few frames after a resize, until the measured parts stand still.
fn fit_arena(_id: ControlId, _time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let app = downcast_state::<App>(state);
    let points = |cx: &Cx, id: ControlId| cx.base(id).map_or(0.0, |b| b.rect.height() / b.scale.max(0.1));
    let page = points(cx, app.boss_parts[0].into());
    if page <= 0.0 || app.tab != 1 {
        return FrameTick::default();
    }
    let fixed = points(cx, app.boss_parts[1].into()) + points(cx, app.boss_news_label.into()) + points(cx, app.boss_parts[2].into()) + 2.0 * BOSS_PAD + 3.0 * BOSS_GAP;
    let height = page.max(fixed + MIN_DRAGON).round();
    let Some(mut arena) = cx.get_mut(app.boss_arena) else { return FrameTick::default() };
    if (arena.base().p.height_request - height).abs() > 0.5 {
        arena.set_height_request(height);
        // Again once laid out at this height.
        return FrameTick { keep: true, state_touched: false };
    }
    FrameTick::default()
}

/// A header tab: filled when its screen shows; the hidden screen asks for no frames.
fn tab(caption: &str, index: usize) -> Build<Button3D> {
    Button3D::new(caption, if index == 0 { ACCENT } else { QUIET }, Some(120.0))
        .accessibility_role(Aria::TAB)
        .observe(move |me, app: &App| {
            me.set_fill(if app.tab == index { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.tab == index));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.tab = index;
            if let Some(mut game) = cx.get_mut(app.game) {
                if index == 0 { game.start_loop(0.0) } else { game.stop_loop() }
            }
            if index == 1 {
                fit_boss(app, cx);
            }
        })
}

/// The whole app: a header with the two screens' tabs over one drawing surface, the frame rate in
/// a corner (the .NET gallery's GalleryRoot).
fn build(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::new().fill().background_color(PAGE).children((
        SkiaGrid::new().fill().row_spacing(0).row_definitions("Auto,*").children((
            // Static chrome over screens that draw every frame: blitted, not drawn again.
            SkiaLayout::new()
                .fill_x()
                .height_request(64)
                .padding((24, 0))
                .background_color(HEADER)
                .use_cache(CacheType::Image)
                .row(0)
                .observe(|me, app: &App| {
                    let one_line = app.width <= 0.0 || app.width >= HEADER_ONE_LINE;
                    me.set_layout_type(if one_line { LayoutType::Absolute } else { LayoutType::Column });
                    me.set_height_request(if one_line { 64.0 } else { -1.0 });
                    me.set_padding(if one_line { Thickness::new(24.0, 0.0, 24.0, 0.0) } else { Thickness::new(16.0, 12.0, 16.0, 12.0) });
                    me.set_spacing(10.0);
                })
                .children((
                SkiaLayout::row().spacing(12).vertical_options(LayoutOptions::Center).children((
                    SkiaShape::new()
                        .corner_radius(8)
                        .width_request(32)
                        .height_request(32)
                        .vertical_options(LayoutOptions::Center)
                        .fill_gradient(SkiaGradient {
                            start_x_ratio: 0.0,
                            start_y_ratio: 0.0,
                            end_x_ratio: 1.0,
                            end_y_ratio: 1.0,
                            ..SkiaGradient::new(GradientType::Linear, vec![ACCENT, Color::from_rgb(255, 99, 132)])
                        })
                        // The logo's letters: the title next to it names the app.
                        .children(SkiaLabel::new("3D").font_size(13).font_family(TITLE).text_color(Color::WHITE).center().accessibility_role(Aria::PRESENTATION)),
                    SkiaLayout::column().spacing(0).vertical_options(LayoutOptions::Center).children((
                        copyable("DrawnUI 3D Demo").font_size(17).font_family(TITLE).text_color(INK).accessibility_role(Aria::HEADING),
                        copyable(FRAMEWORK).font_size(12).text_color(MUTED),
                    )),
                )),
                SkiaLayout::row()
                    .spacing(8)
                    .horizontal_options(LayoutOptions::End)
                    .vertical_options(LayoutOptions::Center)
                    .accessibility_role(Aria::TAB_LIST)
                    .accessibility_label("Screens")
                    .children((tab("Gallery", 0), tab("Boss fight", 1))),
            )),
            SkiaLayout::new().fill().row(1).children((
                gallery(app).assign(&mut app.game).observe(|me, app: &App| me.set_is_visible(app.tab == 0)),
                boss_page(app).is_visible(false).observe(|me, app: &App| me.set_is_visible(app.tab == 1)),
            )),
        )),
        // In every build, as the .NET gallery: above everything, its text redrawn every frame.
        SkiaLabelFps::new()
            .vertical_options(LayoutOptions::End)
            .horizontal_options(LayoutOptions::End)
            .margin((0, 0, 8, 8))
            .font_size(12)
            .background_color(Color::from_rgb(139, 0, 0))
            .text_color(Color::WHITE)
            .z_index(110)
            .use_cache(CacheType::Operations),
    ))
}

/// The gallery screen.
fn gallery(app: &mut App) -> Build<DrawnGame> {
    (app.mobs, app.random) = (40, Random(7));
    app.fabrics = SWATCHES.iter().filter_map(|s| Texture3D::decode(s.1)).collect();
    // Page order: the card (its fonts), the shop, the chest, the form's mascot.
    app.loads = [FONTS].into_iter().chain(PRODUCTS.iter().map(|p| p.0)).chain([CHEST, AVATAR]).map(|key| (key, false)).collect();
    app.price_shown = SWATCHES[0].4;
    let touches = SkiaLayout::wrap().spacing(16).horizontal_options(LayoutOptions::Center).children((
        tile(
            "Celebration",
            "Confetti and stars falling: one 3D layer, many pieces.",
            SkiaScene3D::new()
                .model_from("paper", &paper())
                .model_from("star", &confetti_star())
                .accessibility_role(Aria::IMG).accessibility_label("Confetti and stars, 3D view")
                .tilt(20.0)
                .fill()
                .assign(&mut app.rain),
            Button3D::new("Hooray", ACCENT, Some(150.0)).on_tapped(|_me, app: &mut App, _cx| {
                // A fresh shower: every piece starts again above the tile.
                for p in &mut app.pieces {
                    p.y = -12.0 - app.random.next() * RAIN.1;
                }
            }),
        ),
        tile(
            "Product box",
            "Any image applied as texture. Tap to switch design.",
            (
                shaded(&product_box(), 28.0, 18.0)
                    .accessibility_role(Aria::IMG).accessibility_label("Product box, 3D view")
                    .auto_rotate(40.0)
                    .assign(&mut app.product)
                    .on_tapped_3d(|_me, app: &mut App, cx, _hit| next_label(app, cx)),
                cover(app, FONTS, STAGE, 12.0, false),
            ),
            Button3D::new("Next design", ACCENT, Some(124.0)).on_tapped(|_me, app: &mut App, cx| next_label(app, cx)),
        ),
        tile(
            "Reward",
            "A chest that opens and closes.",
            (
                SkiaModel3D::from_url("")
                    .accessibility_role(Aria::IMG).accessibility_label("Reward chest, 3D view")
                    .animation("Chest_Open")
                    .playing(false)
                    .view_angles(30.0, 20.0)
                    .orbit(false)
                    .fill()
                    .assign(&mut app.chest)
                    .on_load_state(|_me, app: &mut App, cx, state| loaded(app, cx, CHEST, state)),
                cover(app, CHEST, STAGE, 12.0, false),
            ),
            Button3D::new("Open", ACCENT, Some(150.0)).observe(|me, app: &App| me.set_text(if app.open { "Close" } else { "Open" })).on_tapped(|_me, app: &mut App, cx| {
                app.open = !app.open;
                if let Some(mut chest) = cx.get_mut(app.chest) {
                    chest.hold(if app.open { "Chest_Open" } else { "Chest_Close" });
                }
            }),
        ),
    ));
    let mobs = panel(
        "3D mobs on a 2D field",
        "Many 3D monsters from one model, moved like sprites and drawn by one layer in one pass. Tap one to make it jump.",
        (
            // The whole field scaled down to the card when the card is narrower than it.
            SkiaShape::new()
                .fill_x()
                .maximum_width_request(FIELD.0)
                .height_request(FIELD.1)
                .observe(|me, app: &App| me.set_height_request(if app.width <= 0.0 { FIELD.1 } else { (FIELD.1 * card_inner(app.width).min(FIELD.0) / FIELD.0).round() }))
                .corner_radius(10)
                .is_clipped_to_bounds(true)
                .background_color(Color::from_rgb(120, 190, 240))
                .children((RescalingLayout::new(FIELD.0, FIELD.1).children((
                SkiaLayout::new().fill().children(side_scroller(&mut app.scenery)),
                SkiaScene3D::new()
                    .accessibility_role(Aria::IMG).accessibility_label("3D mobs on a 2D field, 3D view")
                    .model_url("slime", MOB)
                    .tilt(30.0)
                    // Shadows on the ground: map shadows on desktop, round blob shadows on phones.
                    .shadows(true)
                    .fill()
                    .assign(&mut app.field)
                    .on_tapped_3d(|me, app: &mut App, _cx, hit| {
                        me.play_once(&hit.object, "CharacterArmature|Jump");
                        if let Some(w) = hit.object.strip_prefix('m').and_then(|i| i.parse::<usize>().ok()).and_then(|i| app.walkers.get_mut(i)).filter(|w| w.hop == 0.0) {
                            w.hop = f32::EPSILON;
                        }
                    }),
                cover(app, MOB, STAGE, 0.0, false),
            )),)),
            SkiaLayout::wrap().spacing(8).margin((0.0, 10.0, 0.0, 0.0)).children((
                // How many: one radio group, its own Tab stop walked with the arrows.
                SkiaLayout::wrap().spacing(8).horizontal_options(LayoutOptions::Start).accessibility_role(Aria::RADIO_GROUP).accessibility_label("Mobs on the field").children(
                    [10usize, 40, 100].into_iter().map(|n| choice(&format!("{n} mobs"), Some(110.0), move |app| app.mobs == n).on_tapped(move |_me, app: &mut App, _cx| app.mobs = n)).collect::<Vec<_>>(),
                ),
                // How they look, switched in place: lit 3D, or drawn as a cartoon. A Tab stop of its own.
                SkiaLayout::row().spacing(10).margin((8.0, 0.0, 0.0, 0.0)).vertical_options(LayoutOptions::Center).children((
                    SkiaLabel::new("Drawn").font_size(14).font_family(TITLE).text_color(INK).vertical_options(LayoutOptions::Center).accessibility_role(Aria::PRESENTATION),
                    Switch3D::new(false, "Drawn look").vertical_options(LayoutOptions::Center).on_tapped(|me, app: &mut App, cx| {
                        app.mobs_drawn = !app.mobs_drawn;
                        me.set_on(app.mobs_drawn);
                        if let Some(mut field) = cx.get_mut(app.field) {
                            let (look, width, ink) = if app.mobs_drawn { DRAWN_MOBS } else { (Look::Lit, 0.0, ink_none()) };
                            field.set_look(look);
                            field.set_outline(width, ink);
                        }
                    }),
                )),
                // The weather over the field: one radio group of its own.
                SkiaLayout::wrap().spacing(8).horizontal_options(LayoutOptions::Start).accessibility_role(Aria::RADIO_GROUP).accessibility_label("Over the field").children(
                    ["Clear", "Snow", "Rain", "Confetti", "Campfire"].into_iter().enumerate().map(|(i, caption)| {
                        choice(caption, Some(90.0), move |app| app.mobs_weather == i).on_tapped(move |_me, app: &mut App, cx| {
                            app.mobs_weather = i;
                            if let Some(mut field) = cx.get_mut(app.field) {
                                field.set_particles(match i {
                                    1 => Some(Particles3D::snow(1500).wind(-12.0, 0.0)),
                                    2 => Some(Particles3D::rain(2500).wind(-60.0, 0.0)),
                                    3 => Some(Particles3D::confetti(700).wind(-8.0, 0.0)),
                                    // on the middle of the ground band, the mobs walking through it
                                    4 => Some(
                                        Particles3D::fire(700)
                                            .area([478.0, 0.0, 218.0], [522.0, 300.0, 242.0])
                                            .wind(-24.0, 0.0)
                                            // its smoke rising over it
                                            .and(Particles3D::smoke(120).area([470.0, 240.0, 212.0], [530.0, 560.0, 248.0]).wind(-30.0, 0.0)),
                                    ),
                                    _ => None,
                                });
                            }
                        })
                    }).collect::<Vec<_>>(),
                ),
                // Ambient occlusion on or off: a toggle button, filled while on (same in DrawnUI for .NET).
                Button3D::new("Ambient occlusion", QUIET, None)
                    .accessibility_role(Aria::BUTTON)
                    .observe(|me, app: &App| {
                        me.set_fill(if app.mobs_ao { ACCENT } else { QUIET });
                        me.set_accessibility_is_pressed(Some(app.mobs_ao));
                    })
                    .on_tapped(|_me, app: &mut App, cx| {
                        app.mobs_ao = !app.mobs_ao;
                        if let Some(mut field) = cx.get_mut(app.field) {
                            field.set_ambient_occlusion(app.mobs_ao.then_some(AmbientOcclusion { radius: 0.02, intensity: 1.2 }));
                        }
                    }),
            )),
        ),
    );
    DrawnGame::new().fill().start_loop(0.0)
        .on_game_loop(|me, app: &mut App, cx, delta| game_loop(me, app, cx, delta))
        // A tap that starts an animation (a flip, a spin, a glide, a new price, more mobs).
        .observe(|me, app: &App| {
            if app.busy() {
                me.start_loop(0.0);
            }
        }).children((
        SkiaScroll::new()
            .fill()
            // An overlay bar, as on phones and the Mac: it shows while the page moves and fades out
            // after; it can be dragged; nothing holds it on hover (the mouse is always over the page).
            .scroll_bar(SkiaScrollBar::new().is_draggable(true).thickness(6))
            .scroll_bar_thumb_color(MUTED)
            .scroll_bar_track_color(Color::from_argb(18, 255, 255, 255))
            // A phone's soft keyboard: the focused form field rises 16 points above it.
            .adapt_to_keyboard_auto(true)
            .adapt_to_keyboard_gap(16)
            .on_scrolled(|_me, app: &mut App, cx, _offset| wake(app, cx))
            .content(
            SkiaLayout::column().fill_x().padding(24).spacing(20).children((
                SkiaLayout::column().fill_x().spacing(20).use_cache(CacheType::Image).children((
                    copyable("3D, made in the app").font_size(30).font_family(TITLE).text_color(INK).horizontal_options(LayoutOptions::Center).accessibility_role(Aria::HEADING),
                    copyable("Where 3D earns its place in an app: products, lists, cards, maps and forms first, then the fun.")
                        .font_size(15)
                        .text_color(MUTED)
                        .horizontal_text_alignment(TextAlignment::Center)
                        .horizontal_options(LayoutOptions::Center),
                    SkiaLayout::row().spacing(20).horizontal_options(LayoutOptions::Center).children((
                        link("Read the 3D article", ARTICLE_URL).tooltip("DrawnUI official site"),
                        link("Source on GitHub", SOURCE_URL).tooltip("Please star if you like it"),
                    )),
                )),
                globe_with_pins(app),
                card_flip(app),
                product_viewer(app),
                product_list(app),
                SkiaLayout::column().fill_x().spacing(20).children((section("Small 3D touches", "Little 3D moments that answer a tap."), touches)),
                sign_up(app),
                SkiaLayout::column().fill_x().spacing(20).children((
                    section("Games", "Many 3D characters on one field, moved like sprites, and dice made in code."),
                    mobs,
                    dice::card(app),
                )),
                footer(),
            )),
        ),
    ))
}

const ARTICLE_URL: &str = "https://drawnui.net/articles/add3d.html";
const SOURCE_URL: &str = "https://github.com/DrawnUi/DrawnUi.Rust/tree/main/examples/gallery3d";

/// The end of the page: a line, the links to the article, the docs, the source and the same demo
/// on the other engines, and what drew it.
fn footer() -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(14).margin((0.0, 24.0, 0.0, 8.0)).use_cache(CacheType::Image).children((
        SkiaShape::new().fill_x().height_request(1).background_color(LINE),
        SkiaLayout::wrap().spacing(24).horizontal_options(LayoutOptions::Center).children((
            link("3D article", ARTICLE_URL),
            link("DrawnUI docs", "https://drawnui.net/"),
            link("Source on GitHub", SOURCE_URL),
            link("Same demo in .NET", "https://add3dnet.drawnui.net/"),
            link("Same demo in React", "https://add3dreact.drawnui.net/"),
        )),
        copyable("Drawn with DrawnUI: every pixel of this page, 3D and context menus included.")
            .font_size(12)
            .text_color(MUTED)
            .horizontal_text_alignment(TextAlignment::Center)
            .horizontal_options(LayoutOptions::Center),
    ))
}

/// Starts the gallery: a window on the desktop, the page in the browser, the activity on Android.
pub fn run() {
    // Titles and descriptions can be selected and copied: their selection in the gallery's gold.
    SkiaLabel::set_selection_color(ACCENT.with_a(102));
    drawnui::run("DrawnUI 3D Demo (Rust)", || {
        Box::new(
            Ui::new(App::default(), build)
                .font("Default", "assets/OpenSans-Regular.ttf")
                .font(TITLE, "assets/OpenSans-Semibold.ttf")
                // Screen readers read every text and reach every button (Tab, Enter).
                .default_accessibility_role::<SkiaLabel>(Aria::TEXT)
                .default_accessibility_role::<SkiaButton>(Aria::BUTTON)
                // Tooltips in the look of the active button: the gold with its dark text, in the
                // buttons' font, no border (as the .NET gallery).
                .tooltip_style(TooltipStyle {
                    background_color: ACCENT,
                    border_color: Color::TRANSPARENT,
                    text_color: Color::from_rgb(40, 28, 6),
                    font_family: TITLE.into(),
                    ..TooltipStyle::default()
                })
                .background(PAGE)
                .on_canvas_resized(|app: &mut App, size, cx| {
                    app.width = size.width;
                    wake(app, cx);
                    fit_boss(app, cx);
                }),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use drawnui::testing::Headless;

    /// A screen reader reads each name once: no text repeats the control or group it is in, the
    /// captions that a control or group says already and the logo letters are no nodes, the shop
    /// rows are list items named by their texts (.NET / React galleries, drawnui-3d 2026-11-16).
    #[test]
    fn each_name_is_read_once() {
        let ui = Ui::new(App::default(), build).default_accessibility_role::<SkiaLabel>(Aria::TEXT).default_accessibility_role::<SkiaButton>(Aria::BUTTON);
        // Tall enough for every section to be in the snapshot.
        let mut host = Headless::new(ui, 1280, 16000, 1.0);
        host.ui.set_accessibility_enabled(true);
        for _ in 0..6 {
            host.frame_after(16.0);
        }
        host.frame_after(1100.0);
        let nodes = host.ui.accessibility_nodes();
        let by_id = |id: u32| nodes.iter().find(|n| n.id == id);
        let repeats: Vec<String> = nodes
            .iter()
            .filter(|n| !n.label.is_empty())
            .filter_map(|n| n.parent.and_then(by_id).filter(|p| p.label == n.label).map(|p| format!("{} {:?} in {} {:?}", n.role, n.label, p.role, p.label)))
            .collect();
        assert!(repeats.is_empty(), "names read twice: {repeats:?}");
        for caption in ["3D", "FABRIC", "MODEL", "Spin", "Drawn"] {
            let found: Vec<_> = nodes.iter().filter(|n| n.label == caption).map(|n| n.role.to_string()).collect();
            assert!(found.iter().all(|r| r != Aria::TEXT), "{caption} is read as a text: {found:?}");
        }
        for swatch in ["Linen", "Wool", "Velvet", "Leather"] {
            let found: Vec<_> = nodes.iter().filter(|n| n.label == swatch).map(|n| n.role.to_string()).collect();
            assert_eq!(found, [Aria::RADIO], "{swatch}: only its radio");
        }
        // Every 3D view is an image named "<name>, 3D view" (the dice "Two dice"); the shop's
        // thumbnails are none. The pins and hotspots on a view stay buttons (an image's content is
        // its look: they are its siblings).
        let mut views: Vec<String> = nodes.iter().filter(|n| n.role == Aria::IMG).map(|n| n.label.clone()).collect();
        views.sort();
        let mut expected = [
            "3D mobs on a 2D field, 3D view", "Boss dragon, 3D view", "Confetti and stars, 3D view", "Drawn Rewards Gold card, 3D view",
            "Globe with office pins, 3D view", "Mascot, 3D view", "Product box, 3D view", "Reward chest, 3D view", "Two dice", "Walnut sofa, 3D view",
        ]
        .map(String::from)
        .to_vec();
        expected.sort();
        // The Boss page is a page of its own: its dragon is not on the gallery page.
        expected.retain(|v| views.contains(v) || v != "Boss dragon, 3D view");
        assert_eq!(views, expected, "the 3D views");
        assert!(nodes.iter().any(|n| n.role == Aria::BUTTON && n.label.ends_with(", hotspot")), "the viewer's hotspots stay buttons");
        assert!(nodes.iter().any(|n| n.role == Aria::BUTTON && n.label == "Tokyo"), "the globe's pins stay buttons");
        // Heading "Shop", then the list "Products" (every engine).
        assert!(nodes.iter().any(|n| n.role == Aria::LIST && n.label == "Products"), "the list is named Products");
        let items: Vec<_> = nodes.iter().filter(|n| n.role == Aria::LIST_ITEM).collect();
        assert!(!items.is_empty() && items.iter().all(|n| n.label.is_empty()), "shop rows: unnamed list items");
    }

    /// The mobs' Ambient occlusion button: a button, not pressed at start; a tap turns it on and
    /// says so to a screen reader, a second tap turns it off (same in the .NET gallery).
    #[test]
    fn the_ambient_occlusion_button_toggles() {
        let ui = Ui::new(App::default(), build).default_accessibility_role::<SkiaLabel>(Aria::TEXT).default_accessibility_role::<SkiaButton>(Aria::BUTTON);
        let mut host = Headless::new(ui, 1280, 16000, 1.0);
        host.ui.set_accessibility_enabled(true);
        for _ in 0..6 {
            host.frame_after(16.0);
        }
        fn button(host: &mut Headless<App>) -> drawnui::AccessibilityNode {
            host.ui.accessibility_nodes().into_iter().find(|n| n.label == "Ambient occlusion").expect("the Ambient occlusion button").clone()
        }
        let node = button(&mut host);
        assert_eq!(node.role, Aria::BUTTON);
        assert_eq!(node.is_pressed, Some(false));
        let (x, y) = (node.rect.center_x(), node.rect.center_y());
        // Down and up by hand: the gallery's animations never settle, as Headless::tap waits for.
        for on in [true, false] {
            let t = host.time_ms();
            host.ui.pointer(drawnui::PointerKind::Down, x, y, t);
            host.frame_after(16.0);
            let t = host.time_ms();
            host.ui.pointer(drawnui::PointerKind::Up, x, y, t);
            // the screen reader's snapshot follows within a second
            host.frame_after(1100.0);
            assert_eq!(host.ui.state.mobs_ao, on);
            assert_eq!(button(&mut host).is_pressed, Some(on));
        }
    }

    /// The confetti falls whenever some of its tile is on screen, at any window width (the tiles in
    /// one row or wrapped) and scroll position, scrolled the way a touchpad does (Nick, 2026-11-17:
    /// frozen in a narrow Safari window).
    #[test]
    fn the_confetti_falls_whenever_its_tile_is_on_screen() {
        let (mut frozen, mut checked) = (Vec::new(), Vec::new());
        for (width, scale) in [(760, 1), (880, 1), (900, 1), (900, 2), (1000, 1), (1300, 1), (1300, 2)] {
            let height = 640;
            let mut host = Headless::new(Ui::new(App::default(), build), width * scale, height * scale, scale as f32);
            let (width, height, k) = (width * scale, height * scale, scale as f32);
            let rain = host.ui.state.rain.id();
            let mut seen = 0;
            for _ in 0..6 {
                host.frame_after(16.0);
            }
            for _ in 0..400 {
                // A touchpad's small event: the page moves at once (67 points), no glide.
                // In the page margin, outside every inner scroll and 3D view.
                host.wheel(8.0 * k, 400.0 * k, -0.45);
                host.frame_after(16.0);
                // Where the tile is on screen, in pixels.
                let r = host.ui.tree.screen_rect(rain);
                if r.bottom < 0.0 {
                    break;
                }
                let (before, spin) = (host.ui.state.rain_time, host.ui.state.spin_time);
                for _ in 0..3 {
                    host.frame_after(16.0);
                }
                // Below the page's 64-point header and above the bottom edge, by 8 points or more.
                let on_screen = r.bottom > 72.0 * k && r.top < height as f32 - 8.0 * k;
                seen += on_screen as u32;
                if on_screen && host.ui.state.rain_time == before {
                    frozen.push(format!("{width} px wide, tile at {:.0}..{:.0}, loop ran {}, visible_rect {:?}", r.top, r.bottom, host.ui.state.spin_time != spin, host.ui.tree.visible_rect(rain)));
                }
            }
            checked.push((width, seen));
        }
        assert!(checked.iter().all(|c| c.1 >= 3), "the tile came on screen at every width: {checked:?}");
        assert!(frozen.is_empty(), "the confetti stood still on screen: {frozen:?}");
    }
}
