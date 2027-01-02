//! drawnui-add3d, an add-on for DrawnUI: glTF 2.0 scenes (`.glb`) drawn in real 3D with a
//! depth buffer, textures, a light and skeletal animation, through the GPU context Skia uses, into
//! a texture the control then shows as an image. Layout, gestures and everything drawn around it
//! work as for any control.
//! - `SkiaModel3D`: one scene, framed by its own camera; drag to turn it.
//! - `SkiaScene3D`: a 3D layer over a 2D game field: many objects placed in the layer's own points
//!   like sprites, each with its own animations, all drawn in one pass, each model loaded once.
//!
//! The app drives them: animations looped, played once and back, held, layered, blended into
//! each other; nodes and materials by name; taps that tell what was hit. Drawn with the GPU API the
//! host uses: OpenGL / WebGL2 (the browser, Windows, Linux), Vulkan (Android) and Metal (macOS, iOS).
// ponytail: one directional light + sky light, base color texture and factor only (no normal,
// metallic-roughness or emissive maps), no morph targets, 64 joints per skin, alpha blend drawn in
// tree order. Add them when a delivered model needs them.

// Lines for the developer go to stderr, or logcat (tag `drawnui`) on Android, where stderr goes
// nowhere. Three kinds; the text is formatted only when the line is written.

/// A detail (load times, a device ready): written only with `set_log_enabled(true)`.
macro_rules! log {
    ($($arg:tt)*) => { if $crate::log_enabled() { $crate::log_line(&format!($($arg)*)) } };
}

/// A failure (a shader that does not compile, a file that cannot be read, a GPU limit hit): written
/// once per cause, always in debug builds, in release builds only with `set_log_enabled(true)`.
macro_rules! fail {
    ($($arg:tt)*) => { if cfg!(debug_assertions) || $crate::log_enabled() { $crate::log_failure(&format!($($arg)*)) } };
}

/// A measurement asked for with a `DRAWNUI_3D_DEBUG` flag: the flag already decides, always written.
macro_rules! measure {
    ($($arg:tt)*) => { $crate::log_line(&format!($($arg)*)) };
}

static LOG_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turns the add-on's log on or off (off by default), as `Add3dSettings.LogEnabled` in DrawnUI for
/// .NET: details are written only while it is on, failures always in debug builds. Any thread,
/// any time, before the first control too.
pub fn set_log_enabled(on: bool) {
    LOG_ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the add-on's log is on (`set_log_enabled`).
pub fn log_enabled() -> bool {
    LOG_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// `set_log_enabled` for DrawnUI for .NET's bridge: `on` non-zero turns the log on.
#[cfg(feature = "net-world")]
#[unsafe(no_mangle)]
pub extern "C" fn dui_add3d_log_enabled_v1(on: i32) {
    set_log_enabled(on != 0);
}

/// Writes a failure the first time its text is seen.
pub(crate) fn log_failure(line: &str) {
    use std::hash::{Hash, Hasher};
    static SEEN: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    line.hash(&mut h);
    let key = h.finish();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&key) {
        seen.push(key);
        drop(seen);
        log_line(line);
    }
}

/// The .NET library: its lines go to the app's own log (`dui_world_log_v1`), at every level.
#[cfg(feature = "net-world")]
pub(crate) static APP_LOG: std::sync::OnceLock<unsafe extern "C" fn(text: *const u8, length: u32)> = std::sync::OnceLock::new();

pub(crate) fn log_line(line: &str) {
    #[cfg(feature = "net-world")]
    if let Some(log) = APP_LOG.get() {
        // SAFETY: the text lives through the call.
        return unsafe { log(line.as_ptr(), line.len() as u32) };
    }
    #[cfg(target_os = "android")]
    {
        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let text = std::ffi::CString::new(line.replace('\0', " ")).unwrap_or_default();
        // SAFETY: two NUL-terminated strings that live through the call; 4 = ANDROID_LOG_INFO.
        unsafe { __android_log_write(4, c"drawnui".as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("{line}");
}

mod env;
#[cfg(any(windows, target_os = "android", target_os = "emscripten", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub mod world;
mod layer;
mod lod;
mod particles;
mod pick;
mod player;
mod render;
mod meshopt;
mod codecs;
#[cfg(feature = "net-world")]
mod net_codecs;
mod morph;
mod post;
pub use post::{PostChain3D, PostPass3D};
mod basis;
mod asset;
mod finishes;
pub use asset::GltfAsset3D;
mod scene;
use drawnui::lights;
mod shaders;
mod shapes;
mod warmup;

pub use env::{Environment, EnvironmentImage, StudioPanel};
pub use layer::{Scene3DBuild, Scene3DSet, SceneHit, SkiaScene3D};
pub use particles::{ParticleKind, Particles3D};
pub use scene::Texture3D;

pub use shapes::{Mesh3D, Model3D};
pub use warmup::{ShaderSet, ShaderWarmup, prepare_shaders};

/// Everything an app uses: the controls, their build and set traits, the shapes and the looks.
pub mod prelude {
    #[cfg(any(windows, target_os = "android", target_os = "emscripten", target_os = "macos", target_os = "ios", target_os = "linux"))]
    pub use crate::world::{World3D,WorldFeatures3D,AdaptiveTiming3D,SkiaWorld3D,Material3D,Camera3D as WorldCamera3D,Quality3D,PreparedState,PREPARE_LIMIT};
    pub use crate::{PostChain3D, PostPass3D};
    pub use drawnui::lights::{LIGHTS_SKSL, Light, ShaderLights};
    pub use crate::{GltfAsset3D, Antialias3D, Camera3D, LoadState3D, Look, Mesh3D, Model3D, Model3DBuild, Model3DSet, ModelHit, Particles3D, PointOnScreen, Scene3DBuild, Scene3DSet, SceneHit, ShadowQuality3D, ShaderSet, ShaderWarmup, SkiaModel3D, SkiaScene3D, Texture3D, ToneMapping, Fog, Bloom, DepthOfField, MotionBlur, AmbientOcclusion, LightShafts, MirrorFloor, Environment, EnvironmentImage, StudioPanel, prepare_shaders, ParticleKind, set_log_enabled, log_enabled};
}

/// How 3D is drawn (`look` on `SkiaModel3D` and `SkiaScene3D`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Shaded by a light and the sky (the default).
    #[default]
    Lit,
    /// Two tones, lit and shade, like a cartoon.
    Toon,
    /// Each color as it is, no shading: an illustration (with `outline`).
    Flat,
}

/// How lit colors become screen colors (three.js `toneMapping`), after `exposure`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToneMapping {
    /// As they are, clipped at white (the default).
    #[default]
    None,
    /// The ACES filmic curve (three.js `ACESFilmicToneMapping`): a bright sun and deep shadows in
    /// one image, highlights rolling off instead of clipping.
    AcesFilmic,
}

/// Distance fog (three.js `Fog` / `FogExp2`): far surfaces fade toward the fog color, as air does
/// over a city or a landscape (aerial perspective). Distances in the units of the model and its
/// `camera`. Drawn with the app's camera (`camera`), where the eye has a position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fog {
    /// No fog (the default).
    #[default]
    None,
    /// Clear up to `near`, fully the fog color from `far` on, a straight blend between.
    Linear { color: Color, near: f32, far: f32 },
    /// Thicker with distance, never fully clear: `1 - exp(-(density * distance)^2)`.
    Exp2 { color: Color, density: f32 },
}

/// A glow around the bright parts of the image (three.js `UnrealBloomPass`): fire, lamps, lit
/// windows, emissive materials, the sun on water. The image is drawn with light brighter than
/// white kept (a half-float target), the parts brighter than `threshold` are blurred over a chain of
/// smaller copies and added back, then `tone_mapping` and `exposure` make screen colors of it all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// How much glow is added (1 = as bright as the parts it comes from).
    pub strength: f32,
    /// How far the glow spreads, 0 (tight around the bright parts) to 1 (wide haze).
    pub radius: f32,
    /// Linear brightness a part needs to glow: 1 = brighter than white only (emissive materials
    /// with a strength over 1, fire, lamps); 0 = everything glows a little.
    pub threshold: f32,
}

impl Default for Bloom {
    fn default() -> Self {
        Self { strength: 1.0, radius: 0.4, threshold: 1.0 }
    }
}

/// Motion blur: what moves on screen between two frames (the camera, a turning model, a running
/// mob) is smeared along its path, as a camera with an open shutter sees it. Each pixel knows how
/// far its surface moved since the frame before (a velocity image drawn with the scene), and the
/// image is blurred along that path in a last pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionBlur {
    /// How long the shutter stays open, as a part of the time between frames: 0.5 (the default)
    /// blurs over half of each move, 1 over all of it.
    pub shutter: f32,
    /// Reads along each pixel's path (4 to 16, 8 by default): more is smoother on fast moves.
    pub samples: u32,
}

impl Default for MotionBlur {
    fn default() -> Self {
        Self { shutter: 0.5, samples: 8 }
    }
}

/// Ambient occlusion (three.js `SAOPass` / `GTAOPass`): creases, corners and the ground under and
/// between objects get less of the light from all around, so the image gains contact and depth.
/// Drawn from the scene's depth at half size, after the scene, darkening it before the glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientOcclusion {
    /// How far a surface shades the surfaces around it, as a part of the scene's size (a model's
    /// size; a scene layer's size on screen): 0.05 by default.
    pub radius: f32,
    /// How dark the shade gets (1 by default, 0 = none, up to about 3).
    pub intensity: f32,
}

impl Default for AmbientOcclusion {
    fn default() -> Self {
        Self { radius: 0.05, intensity: 1.0 }
    }
}

/// Light shafts (three.js god rays): the sun's light streaming through the gaps between objects and
/// across the air in front of them. The sun is the scene's first `Directional` light, seen where
/// nothing is drawn; while it is behind the camera there are none. Drawn from the scene's depth at a
/// quarter of the size, after the scene, added before the glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightShafts {
    /// How bright the shafts are, times the sun's own light (0.6 by default).
    pub strength: f32,
    /// How far the shafts reach from the sun, as a part of the way to each pixel (0.8 by default; 1 =
    /// all the way).
    pub length: f32,
    /// The sun's size as a part of the control's height (0.06 by default).
    pub sun_size: f32,
}

impl Default for LightShafts {
    fn default() -> Self {
        Self { strength: 0.6, length: 0.8, sun_size: 0.06 }
    }
}

/// Depth of field (three.js `BokehPass`): surfaces nearer or farther than the focus blur as a
/// camera lens blurs them, so the eye goes to what is sharp. Rack focus = change `focus_distance`
/// over time (`set_depth_of_field` each frame). Drawn from the scene's depth at half size, after the
/// scene. Off unless set. The same on OpenGL, WebGL2, Vulkan and Metal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthOfField {
    /// How far from the camera the sharp plane is, in the scene's units (5 by default).
    pub focus_distance: f32,
    /// The depth around the focus that stays fully sharp, its whole width, in the scene's units (0.36 by
    /// default).
    pub focus_range: f32,
    /// The lens: the blur's width, as a part of the control's height, of a point infinitely far
    /// (0.087 by default; a thin lens: aperture x distance from the focus / distance).
    pub aperture: f32,
    /// The widest blur, as a part of the control's height (0.035 by default).
    pub max_blur: f32,
}

impl Default for DepthOfField {
    fn default() -> Self {
        Self { focus_distance: 5.0, focus_range: 0.36, aperture: 0.087, max_blur: 0.035 }
    }
}

/// A mirror floor (three.js `Reflector`): the model shows upside down in a glossy floor under it,
/// fading out with the height above the floor, as on a showroom floor or a product page. The floor
/// is the one the shadows fall on (the bottom of the model's box) and shows nothing but the
/// reflection: whatever is behind the control stays. Drawn as the model a second time, mirrored, in
/// the same frame: no image of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MirrorFloor {
    /// How much of the model the floor reflects where it touches it, 0 to 1 (0.35 by default).
    pub strength: f32,
    /// How high above the floor the reflection fades out, as a part of the model's height (0.5 by
    /// default; 1 = the whole model).
    pub fade: f32,
}

impl Default for MirrorFloor {
    fn default() -> Self {
        Self { strength: 0.35, fade: 0.5 }
    }
}

/// How smooth the edges of 3D controls are (multisampling): the app's level for every 3D control
/// that does not set its own (`antialias`). A setting for players too, as in a game's graphics
/// menu: `set_antialias` changes it while the app runs and every 3D control redraws at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Antialias3D {
    /// Hard edges; nothing extra drawn or kept.
    Off,
    /// 2 samples a pixel.
    X2,
    /// 4 samples a pixel (the default), or the most the device has.
    #[default]
    X4,
}

impl Antialias3D {
    /// Samples a pixel.
    fn samples(self) -> u32 {
        match self {
            Antialias3D::Off => 0,
            Antialias3D::X2 => 2,
            Antialias3D::X4 => 4,
        }
    }
}

static ANTIALIAS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(Antialias3D::X4 as u8);

thread_local! {
    /// The 3D controls alive, redrawn when the level changes.
    static SMOOTHED: RefCell<Vec<(ControlId, drawnui::Waker)>> = const { RefCell::new(Vec::new()) };
}

fn level_of(stored: u8) -> Antialias3D {
    match stored {
        0 => Antialias3D::Off,
        1 => Antialias3D::X2,
        _ => Antialias3D::X4,
    }
}

/// The smooth-edges level of every 3D control that does not set its own (`Antialias3D::X4` until
/// the app sets another).
pub fn antialias_level() -> Antialias3D {
    level_of(ANTIALIAS.load(std::sync::atomic::Ordering::Relaxed))
}

/// The most samples a 3D control draws with while it is in HDR (bloom or motion blur on): 2 on
/// phones (Android, iOS), 4 elsewhere. Phone GPUs keep a pixel's samples on chip while they fit:
/// 4 half-float samples do not, and cost a mid phone about 2 ms a frame more than 2 do, with no
/// visible difference at phone pixel densities.
#[cfg(any(target_os = "android", target_os = "ios"))]
const HDR_ANTIALIAS_DEFAULT: Antialias3D = Antialias3D::X2;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const HDR_ANTIALIAS_DEFAULT: Antialias3D = Antialias3D::X4;

static HDR_ANTIALIAS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(HDR_ANTIALIAS_DEFAULT as u8);

/// The most smoothing a 3D control gets while it draws in HDR (bloom or motion blur): `X2` on
/// phones, `X4` on desktops and in browsers, until the app sets another.
pub fn hdr_antialias_level() -> Antialias3D {
    level_of(HDR_ANTIALIAS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Sets the most smoothing 3D controls get while they draw in HDR (`X4` = as without HDR); they
/// all redraw at the new level.
pub fn set_hdr_antialias(level: Antialias3D) {
    if HDR_ANTIALIAS.swap(level as u8, std::sync::atomic::Ordering::Relaxed) == level as u8 {
        return;
    }
    SMOOTHED.with_borrow(|controls| {
        for (id, waker) in controls {
            waker.invalidate(*id, Dirty::DRAW);
        }
    });
}

/// The resolution 3D controls without their own `pixel_ratio` draw at, as a share of their size
/// in pixels, scaled up to fill it: 0.8 on Android, 1 elsewhere until the app sets another.
#[cfg(target_os = "android")]
const RENDER_SCALE_DEFAULT: f32 = 0.8;
#[cfg(not(target_os = "android"))]
const RENDER_SCALE_DEFAULT: f32 = 1.0;

static RENDER_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(RENDER_SCALE_DEFAULT.to_bits());

/// The resolution every 3D control without its own `pixel_ratio` draws at, as a share of its
/// size in pixels (0.25 to 1), then scaled up to fill it: 0.8 on Android, 1 elsewhere. Fewer
/// pixels to shade keep heavy scenes fluid on phones; 1 draws every pixel.
pub fn render_scale() -> f32 {
    f32::from_bits(RENDER_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// Sets `render_scale` (clamped to 0.25 to 1); every 3D control redraws at it.
pub fn set_render_scale(scale: f32) {
    let scale = scale.clamp(0.25, 1.0);
    if RENDER_SCALE.swap(scale.to_bits(), std::sync::atomic::Ordering::Relaxed) == scale.to_bits() {
        return;
    }
    SMOOTHED.with_borrow(|controls| {
        for (id, waker) in controls {
            waker.invalidate(*id, Dirty::DRAW);
        }
    });
}

/// Sets the smooth-edges level of every 3D control that does not set its own; they all redraw at
/// the new level.
pub fn set_antialias(level: Antialias3D) {
    if ANTIALIAS.swap(level as u8, std::sync::atomic::Ordering::Relaxed) == level as u8 {
        return;
    }
    SMOOTHED.with_borrow(|controls| {
        for (id, waker) in controls {
            waker.invalidate(*id, Dirty::DRAW);
        }
    });
}

/// The kind of shadows a `SkiaScene3D` with `shadows(true)` draws: the app's level for every
/// layer that does not set its own (`shadow_quality`). A setting for players too, as in a game's
/// graphics menu: `set_shadow_quality` changes it while the app runs and every layer redraws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowQuality3D {
    /// No shadows.
    Off,
    /// A soft dark disc on the ground under each object: about as fast as no shadows (a mid
    /// phone: 500 objects at 59 fps, 25 with shadow maps).
    Blob,
    /// Each object casts its real shape from the lights (shadow maps).
    Maps,
}

/// Phones (Android, iOS) draw blob shadows, desktops and browsers shadow maps, until the app sets
/// another.
#[cfg(any(target_os = "android", target_os = "ios"))]
const SHADOW_QUALITY_DEFAULT: ShadowQuality3D = ShadowQuality3D::Blob;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const SHADOW_QUALITY_DEFAULT: ShadowQuality3D = ShadowQuality3D::Maps;

static SHADOW_QUALITY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(SHADOW_QUALITY_DEFAULT as u8);

/// The kind of shadows of every `SkiaScene3D` that does not set its own: `Blob` on phones, `Maps`
/// on desktops and in browsers until the app sets another.
pub fn shadow_quality() -> ShadowQuality3D {
    match SHADOW_QUALITY.load(std::sync::atomic::Ordering::Relaxed) {
        0 => ShadowQuality3D::Off,
        1 => ShadowQuality3D::Blob,
        _ => ShadowQuality3D::Maps,
    }
}

/// Sets the kind of shadows of every `SkiaScene3D` that does not set its own; they all redraw.
pub fn set_shadow_quality(level: ShadowQuality3D) {
    if SHADOW_QUALITY.swap(level as u8, std::sync::atomic::Ordering::Relaxed) == level as u8 {
        return;
    }
    SMOOTHED.with_borrow(|controls| {
        for (id, waker) in controls {
            waker.invalidate(*id, Dirty::DRAW_APPLY);
        }
    });
}

/// 0 = none set: each view's platform default.
static SHADOW_SAMPLES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Taps of the soft shadow filter per pixel of every 3D view that does not set its own
/// (`shadow_samples(n)`, `World3D::shadow_samples`); `None` until the app sets one: the views'
/// defaults (SkiaModel3D / SkiaScene3D 16, 4 on Android, iPhone, iPad and Mac; World3D 4).
pub fn shadow_samples() -> Option<u32> {
    match SHADOW_SAMPLES.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        n => Some(n as u32),
    }
}

/// Sets the taps of the soft shadow filter of every 3D view that does not set its own: 1 (hard
/// edge), 4 (fast), 9 (smoother edge at more GPU cost) or 16 (softest); other numbers take the
/// nearest; `None` = the views' defaults again (4 on Android, iPhone, iPad and Mac, 16 elsewhere). The views redraw; the same value again does
/// nothing, so a slider can call it every frame. The 4 and 9 shaders are built ahead with the
/// default ones, so switching between them never builds a shader in a frame.
pub fn set_shadow_samples(samples: Option<u32>) {
    let n = samples.map_or(0, |s| shadow_samples_of(s.min(255) as u8));
    if SHADOW_SAMPLES.swap(n, std::sync::atomic::Ordering::Relaxed) == n {
        return;
    }
    SMOOTHED.with_borrow(|controls| {
        for (id, waker) in controls {
            waker.invalidate(*id, Dirty::DRAW_APPLY);
        }
    });
}

/// A 3D control follows the level from its first props on (`set_antialias` redraws it).
fn follow_antialias(id: ControlId, waker: &drawnui::Waker) {
    SMOOTHED.with_borrow_mut(|controls| controls.push((id, waker.clone())));
}

/// A 3D control went.
fn unfollow_antialias(id: ControlId) {
    let _ = SMOOTHED.try_with(|controls| controls.borrow_mut().retain(|(c, _)| *c != id));
}

/// Samples a pixel for a control: its own choice (`antialias`: on = 4) or the app's level, at
/// most the HDR level while it draws in HDR (`hdr`).
fn antialias_samples(own: Option<bool>, hdr: bool) -> u32 {
    antialias(own, hdr).0
}

/// The same, and whether the HDR level lowered it: a GPU without that count then takes fewer
/// samples, never more (Mali has 1 and 4, no 2: the HDR cap of 2 gives 1 there).
fn antialias(own: Option<bool>, hdr: bool) -> (u32, bool) {
    let samples = match own {
        Some(true) => 4,
        Some(false) => 0,
        None => antialias_level().samples(),
    };
    let cap = hdr_antialias_level().samples();
    if hdr && cap < samples { (cap, true) } else { (samples, false) }
}

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use glam::{Mat4, Quat, Vec3};
use drawnui::skia::{Color, ISize, Paint, Rect, SamplingOptions};

use drawnui::{
    Build, Control, ControlId, Cx, Dirty, FrameTick, Gesture, GestureCx, GestureKind, Gpu, Handled, IdleGpu, IdleGpuCx, LayoutCx, Mut, PaintCx, VelocityAccumulator,
    downcast_state,
};
use pick::{PickKind, Picker};
use player::Player;
use scene::{MaterialOverride, Scene};
use shaders::{ShaderState, Slot};
use lights::Light;

/// The lights' axes from a model's (x right, y toward the front, z up); see `light_space`.
const MODEL_LIGHT_SPACE: Mat4 = Mat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

/// Where a point of the scene is on screen (`screen_position`): in the control's points from its
/// top left, and whether the model's own surface lies in front of it (a pin on the far side of a
/// globe, a hotspot behind the model).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointOnScreen {
    pub x: f32,
    pub y: f32,
    pub occluded: bool,
}

/// Where loading a model from a url stands (`source`, `load_state`, `on_load_state`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadState3D {
    /// Asked for, not here yet.
    Loading,
    /// Read and shown.
    #[default]
    Ready,
    /// Missing or not a model; `error()` says why.
    Failed,
}

/// What a tap on the scene hit (`on_tapped_3d`): the node and the material under the finger, and
/// the point in the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelHit {
    /// The glTF node's name ("" when it has none).
    pub node: String,
    /// The material's name ("" when it has none).
    pub material: String,
    /// Where the ray met the surface, in scene units.
    pub point: [f32; 3],
    /// The surface's direction there, facing the viewer.
    pub normal: [f32; 3],
    /// The texture coordinate there (glTF: 0..1, v down); slots see the tap as `iMouse` there.
    pub uv: [f32; 2],
}

type EndedHandler = Box<dyn FnMut(&mut Mut<'_, SkiaModel3D>, &mut dyn Any, &mut Cx<'_>, &str)>;
type TappedHandler = Box<dyn FnMut(&mut Mut<'_, SkiaModel3D>, &mut dyn Any, &mut Cx<'_>, &ModelHit)>;
type ViewHandler = Box<dyn FnMut(&mut Mut<'_, SkiaModel3D>, &mut dyn Any, &mut Cx<'_>)>;
type LoadHandler = Box<dyn FnMut(&mut Mut<'_, SkiaModel3D>, &mut dyn Any, &mut Cx<'_>, LoadState3D)>;

/// A node's own transform set from code (`set_node_translation` and the rest): it replaces what
/// the file and the animations give that part.
#[derive(Clone, Copy, Default)]
struct NodeOverride {
    translation: Option<Vec3>,
    rotation: Option<Quat>,
    scale: Option<Vec3>,
    hidden: bool,
}

enum Event {
    Ended(String),
    Tapped(ModelHit),
}

/// A view: yaw, pitch (degrees) and zoom.
type View = (f32, f32, f32);

/// Two taps on the control closer than this reset the view (`reset_on_double_tap`).
const DOUBLE_TAP_MS: f64 = 300.0;

/// The item key of the particles (`particles`) in a draw: never a hit.
const PARTICLES: u32 = u32::MAX;
/// `reset_view` glides back home in this long, seconds.
const GLIDE_S: f32 = 0.3;
/// The scroll's deceleration after a fling: the speed keeps this share of itself each millisecond.
const FLING_DECELERATION: f32 = 0.998;

/// An outline color for the shader: sRGB, as given.
/// A camera the app places (`camera`, `set_camera` on `SkiaModel3D`), in the scene's own units
/// (as `ModelHit::point`, y up as in glTF): where it is, the point it looks at, its vertical field
/// of view in degrees, and how near and far it sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera3D {
    pub position: [f32; 3],
    pub look_at: [f32; 3],
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera3D {
    pub fn new(position: [f32; 3], look_at: [f32; 3], fov_deg: f32, near: f32, far: f32) -> Camera3D {
        Camera3D { position, look_at, fov_deg, near, far }
    }

    /// One frame of a camera trailing `target`: it glides toward `target + offset` and turns toward
    /// `target`, `stiffness` per second (about 5: catches up in under a second; large = locked on),
    /// the same on any frame rate. Call it each frame with the frame's seconds, then `set_camera`.
    pub fn follow(self, target: [f32; 3], offset: [f32; 3], seconds: f32, stiffness: f32) -> Camera3D {
        let k = 1.0 - (-stiffness.max(0.0) * seconds.max(0.0)).exp();
        let target = Vec3::from(target);
        Camera3D {
            position: Vec3::from(self.position).lerp(target + Vec3::from(offset), k).to_array(),
            look_at: Vec3::from(self.look_at).lerp(target, k).to_array(),
            ..self
        }
    }

    /// The scene seen through it at this width / height.
    fn view_proj(&self, aspect: f32) -> Mat4 {
        let (eye, at) = (Vec3::from(self.position), Vec3::from(self.look_at));
        let toward = (at - eye).normalize_or(Vec3::NEG_Z);
        // Looking straight up or down: z is up on screen instead of y.
        let up = if toward.cross(Vec3::Y).length_squared() < 1e-6 { Vec3::NEG_Z * toward.y.signum() } else { Vec3::Y };
        let near = self.near.max(1e-4);
        let proj = Mat4::perspective_rh_gl(self.fov_deg.clamp(1.0, 179.0).to_radians(), aspect, near, self.far.max(near * 1.001));
        proj * Mat4::look_at_rh(eye, eye + toward, up)
    }
}

/// Shadow maps in 16-bit depth instead of 24: the browsers of iPhone and iPad, where the phones up to
/// A16 compare a finer map without smoothing (small steps along shadow edges). 16 bits are smooth on all.
#[cfg(not(world_metal))]
pub(crate) fn coarse_shadows() -> bool {
    #[cfg(target_os = "emscripten")]
    {
        unsafe extern "C" {
            // src/web.c
            fn dui_add3d_ios() -> i32;
        }
        static IOS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // SAFETY: no arguments, reads the browser's name.
        *IOS.get_or_init(|| unsafe { dui_add3d_ios() } != 0)
    }
    // `DRAWNUI_TEST_SHADOW16`: the tests draw as an iPhone's browser does.
    #[cfg(not(target_os = "emscripten"))]
    {
        cfg!(test) && std::env::var_os("DRAWNUI_TEST_SHADOW16").is_some()
    }
}

/// The soft shadow filter's taps (`shadow_samples`) nearest to `n`: 1, 4, 9 or 16.
pub(crate) fn shadow_samples_of(n: u8) -> u8 {
    match n {
        0..=2 => 1,
        3..=6 => 4,
        7..=12 => 9,
        _ => 16,
    }
}

/// A control's shadows (`shadows`, `ground_shadow`, `shadow_softness`, `shadow_reach`,
/// `shadow_samples`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShadowSettings {
    pub(crate) on: bool,
    /// How dark the floor's shadows are, 0 = no floor.
    pub(crate) ground: f32,
    /// 0 = hard edges, 1 = very soft.
    pub(crate) soft: f32,
    /// How far from the camera the sun's shadows go, model units; 0 = the whole model.
    pub(crate) reach: f32,
    /// Taps of the soft shadow filter (`shadow_samples`), `None` = the platform's.
    pub(crate) samples: Option<u8>,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        ShadowSettings { on: false, ground: 0.35, soft: 0.5, reach: 0.0, samples: None }
    }
}

/// The box around `bounds` (lo, hi) moved by `m`.
pub(crate) fn moved_bounds(m: Mat4, (lo, hi): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let (mut a, mut b) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for i in 0..8 {
        let p = m.transform_point3(Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z }));
        a = a.min(p);
        b = b.max(p);
    }
    (a, b)
}

fn outline_color(c: Color) -> [f32; 4] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0]
}

/// A UI color (sRGB) as a glTF material color (linear).
fn linear(c: Color) -> [f32; 4] {
    let l = |v: u8| (v as f32 / 255.0).powf(2.2);
    [l(c.r()), l(c.g()), l(c.b()), c.a() as f32 / 255.0]
}

/// A glTF scene drawn in 3D (see the module docs).
pub struct SkiaModel3D {
    ortho: Option<f64>,
    fragment: Option<&'static str>,
    params: [f32; 4],
    transform: Option<Mat4>,
    id: ControlId,
    scene: Option<Rc<Scene>>,
    /// The file could not be read: why.
    error: Option<String>,
    /// The texture it draws into, made at the first paint on a GL context.
    target: RefCell<Option<render::Target>>,
    /// It rendered once (on screen or ahead, `prefetch_near`): its model and images are on the GPU.
    gpu_ready: Cell<bool>,
    /// The last frame left objects out: their programs were still being built off the UI thread.
    left_out: Cell<bool>,
    /// Its environment is still being read: drawn again once it is.
    env_waiting: Cell<bool>,
    /// The last environment that was read: shown until the one set after it is.
    env_read: RefCell<Option<Environment>>,
    /// Its last render, shown again while nothing it draws changed.
    last: LastImage,
    /// Redraws it once those programs are built.
    waker: Option<drawnui::Waker>,
    /// Follows the app's lights (`app_lights`): the `Cx::lights_revision` taken last.
    app_lights: Option<u64>,
    /// Waiting to render ahead (`LayoutCx::request_idle_gpu`).
    prefetch_queued: bool,
    /// The animation asked for by name before the first frame (`Build::animation`).
    start_animation: Option<String>,
    player: Player,
    last_ms: Option<f64>,
    ticking: bool,
    nodes: Vec<NodeOverride>,
    materials: scene::Looks,
    events: Vec<Event>,
    /// What taps and the pointer met, asked and answered in order (`pick`).
    picks: Picker<ModelHit>,
    /// `iMouse` of the slots (`fragCoord` units), and whether a press on the surfaces holds it.
    mouse: [f32; 4],
    pressed: bool,
    on_ended: Option<EndedHandler>,
    on_tapped: Option<TappedHandler>,
    /// Turn around the vertical axis, degrees; tilt, degrees.
    yaw: f32,
    pitch: f32,
    /// Degrees per second the scene turns by itself (0 = still).
    auto_rotate: f32,
    /// The way the automatic turn goes: 1 as the app set it, -1 after a fling the other way (it
    /// follows the last swipe, so a fling slows into the turn instead of stopping and turning back).
    auto_direction: f32,
    /// A drag that is let go keeps the model turning (`fling`).
    fling: bool,
    /// The turn a fling left, degrees per second (yaw, pitch), slowing as a scroll does.
    fling_speed: (f32, f32),
    /// The drag's speeds, for the fling when it is let go; whether it turned the model.
    velocity: VelocityAccumulator,
    dragged: bool,
    /// Drags turn the scene.
    orbit: bool,
    /// Distance to the scene, as a factor of the distance that fits it (1 = fits).
    zoom: f32,
    /// Room kept around the model's box, in its own units, for parts that move past it.
    frame_margin: f32,
    /// The animations the view keeps in frame besides the rest (`None`: all of them).
    frame_animations: Option<Vec<String>>,
    /// What the view fits, worked out once per scene and framing (`camera`).
    framing: RefCell<Option<Framing>>,
    look: Look,
    /// Tone mapping and exposure (`tone_mapping`, `exposure`).
    tone: (ToneMapping, f32),
    /// Distance fog (`fog`).
    fog: Fog,
    /// Glow around the bright parts (`bloom`), `None` = none.
    bloom: Option<Bloom>,
    /// Motion blur (`motion_blur`), `None` = none.
    motion_blur: Option<MotionBlur>,
    /// Ambient occlusion (`ambient_occlusion`), `None` = none.
    ambient_occlusion: Option<AmbientOcclusion>,
    /// Light shafts from the sun (`light_shafts`), `None` = none.
    light_shafts: Option<LightShafts>,
    /// Depth of field (`depth_of_field`), `None` = none.
    depth_of_field: Option<DepthOfField>,
    /// The app's post shader (`post_shader`), `None` = none.
    post_chain: Option<crate::PostChain3D>,
    post_shader: Option<Rc<str>>,
    /// A mirror floor under the model (`mirror_floor`), `None` = none.
    mirror_floor: Option<MirrorFloor>,
    /// Light and reflections from an HDR panorama (`environment`).
    environment: Option<Environment>,
    /// The camera and the pose of the frame before, for motion blur.
    before: RefCell<Option<(Mat4, Vec<Mat4>)>>,
    /// Outline width in points (0 = none) and color.
    outline: (f32, Color),
    /// Smooth edges: its own choice (multisampling at 4 or none), `None` = the app's level.
    antialias: Option<bool>,
    shadows: ShadowSettings,
    lod: bool,
    /// Pixels per point the frame is drawn at (`pixel_ratio`), `None` = the device density.
    pixel_ratio: Option<f32>,
    /// The app's own camera (`camera`): in place of the framed view, drags and zoom.
    app_camera: Option<Camera3D>,
    /// The view the app set last (build, `set_view_angles`, `set_zoom`): `reset_view` goes back
    /// to it; drags and pinches never change it.
    home: View,
    /// A glide back home (`reset_view`): where it started, seconds into it.
    glide: Option<(View, f32)>,
    pinch_zoom: bool,
    /// The pinch going on: the zoom when it started and the product of its steps, so a pinch
    /// past a zoom limit and back ends where it started. Until the next press, drags do not turn.
    pinch: Option<(f32, f32)>,
    zoom_range: (f32, f32),
    reset_on_double_tap: bool,
    last_tap_ms: Option<f64>,
    lock_pitch: bool,
    /// Degrees the model turns toward the pointer or finger at the control's edge (0 = off).
    tilt_to_pointer: f32,
    /// The drag under way: `None` until its first move decides, then whether it turns the model.
    drag: Option<bool>,
    /// The view the app heard last (`on_view_changed`).
    reported_view: View,
    on_view_changed: Option<ViewHandler>,
    /// Size in pixels and pixels per point at the last layout (`screen_position`).
    laid_out: (f32, f32, f32),
    /// Nothing of it is on screen: time stands still and no frames are asked for, until a scroll
    /// brings it back.
    off_screen: bool,
    /// A url asked for (`source`), loaded at the next props change.
    source: Option<String>,
    /// The url being read (`scene::take_url`).
    waiting_url: Option<String>,
    load_state: LoadState3D,
    on_load_state: Option<LoadHandler>,
    /// Hands a load state to `on_load_state`, for the app state the handler takes.
    report_load: Option<fn(ControlId, LoadState3D, &mut Cx<'_>)>,
    /// The SkSL slots (`glow_shader`, `color_shader`, ...) and their inputs.
    shaders: ShaderState,
    /// Snow or rain over the scene (`particles`), its material and, once drawn, its mesh, and the
    /// slots' inputs with the particles' box added.
    particles: Option<Particles3D>,
    particle_materials: Vec<MaterialOverride>,
    built_particles: RefCell<Vec<particles::BuiltParticles>>,
    particle_uniforms: RefCell<Vec<(String, Vec<f32>)>>,
}

impl Drop for SkiaModel3D {
    fn drop(&mut self) {
        if self.waker.is_some() {
            unfollow_antialias(self.id);
        }
    }
}

impl SkiaModel3D {
    /// A model made in code (`Model3D`): smooth shapes, flat colors. Same as `new` otherwise.
    pub fn from_model(model: &Model3D) -> Build<SkiaModel3D> {
        SkiaModel3D::with_scene(Ok(Rc::new(model.to_scene())))
    }

    /// Share a decoded glTF asset without loading its files again.
    pub fn from_asset(asset: &GltfAsset3D) -> Build<SkiaModel3D> {
        SkiaModel3D::with_scene(Ok(asset.0.clone()))
    }

    /// A scene from the bytes of a `.glb` (or a `.gltf` with its buffers embedded). It plays its
    /// first animation in a loop; drags turn it. Controls showing the same bytes share one copy.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(glb: &[u8]) -> Build<SkiaModel3D> {
        SkiaModel3D::with_scene(scene::shared(glb))
    }

    /// A scene loaded from a url (the browser fetches it; desktop reads it as a file path): nothing
    /// is drawn while it loads, `load_state` and `on_load_state` tell how it went. Controls asking
    /// for the same url share one load and one copy. An empty url loads nothing until `set_source`.
    pub fn from_url(url: impl Into<String>) -> Build<SkiaModel3D> {
        let mut build = SkiaModel3D::with_scene(Err(String::new()));
        let model = build.control_mut();
        (model.error, model.source, model.load_state) = (None, Some(url.into()), LoadState3D::Loading);
        build
    }

    fn with_scene(read: Result<Rc<Scene>, String>) -> Build<SkiaModel3D> {
        let (scene, error) = match read {
            Ok(scene) => (Some(scene), None),
            Err(why) => (None, Some(why)),
        };
        let (nodes, materials) = scene.as_ref().map_or((0, 0), |s| (s.nodes.len(), s.materials.len()));
        let model = SkiaModel3D {
            id: ControlId::from_bits(0),
            player: Player::new(scene.as_deref()),
            scene,
            error,
            target: RefCell::new(None),
            gpu_ready: Cell::new(false),
            left_out: Cell::new(false),
            env_waiting: Cell::new(false),
            env_read: RefCell::default(),
            last: LastImage::default(),
            waker: None,
            app_lights: None,
            prefetch_queued: false,
            start_animation: None,
            last_ms: None,
            ticking: false,
            nodes: vec![NodeOverride::default(); nodes],
            materials: scene::Looks::new(materials),
            events: Vec::new(),
            picks: Picker::default(),
            mouse: [0.0; 4],
            pressed: false,
            on_ended: None,
            on_tapped: None,
            yaw: 20.0,
            pitch: 10.0,
            auto_rotate: 0.0,
            auto_direction: 1.0,
            fling: false,
            fling_speed: (0.0, 0.0),
            velocity: VelocityAccumulator::default(),
            dragged: false,
            orbit: true,
            zoom: 1.0,
            ortho: None, fragment: None, params: [0.; 4], transform: None,
            frame_margin: 0.0,
            frame_animations: None,
            framing: RefCell::new(None),
            look: Look::Lit,
            tone: (ToneMapping::None, 1.0),
            fog: Fog::None,
            bloom: None,
            motion_blur: None,
            ambient_occlusion: None,
            light_shafts: None,
            depth_of_field: None,
            post_chain: None,
            post_shader: None,
            mirror_floor: None,
            environment: None,
            before: RefCell::new(None),
            outline: (0.0, Color::BLACK),
            antialias: None,
            shadows: ShadowSettings::default(),
            lod: true,
            pixel_ratio: None,
            app_camera: None,
            home: (20.0, 10.0, 1.0),
            glide: None,
            pinch_zoom: false,
            pinch: None,
            zoom_range: (0.5, 2.5),
            reset_on_double_tap: false,
            last_tap_ms: None,
            lock_pitch: false,
            tilt_to_pointer: 0.0,
            drag: None,
            reported_view: (20.0, 10.0, 1.0),
            on_view_changed: None,
            laid_out: (0.0, 0.0, 1.0),
            off_screen: false,
            source: None,
            waiting_url: None,
            load_state: LoadState3D::Ready,
            on_load_state: None,
            report_load: None,
            shaders: ShaderState::default(),
            particles: None,
            particle_materials: Vec::new(),
            built_particles: RefCell::new(Vec::new()),
            particle_uniforms: RefCell::new(Vec::new()),
        };
        let mut build = Build::new(model);
        let id = build.id();
        build.control_mut().id = id;
        build
    }

    /// The names of the scene's animations, in file order.
    pub fn animations(&self) -> Vec<String> {
        self.scene.as_ref().map_or(Vec::new(), |s| s.animations.iter().map(|a| a.name.clone()).collect())
    }

    /// The names of the scene's nodes (objects, bones, cameras), in file order.
    pub fn node_names(&self) -> Vec<String> {
        self.scene.as_ref().map_or(Vec::new(), |s| s.nodes.iter().map(|n| n.name.clone()).collect())
    }

    /// Smooth edges on: its own choice (`antialias`), else the app's level (`set_antialias`).
    pub fn antialias(&self) -> bool {
        antialias_samples(self.antialias, false) > 0
    }

    /// Where loading from a url stands (`Ready` for a model given as bytes or made in code).
    pub fn load_state(&self) -> LoadState3D {
        self.load_state
    }

    /// The view now: yaw, pitch (degrees) and zoom.
    pub fn view(&self) -> (f32, f32, f32) {
        (self.yaw, self.pitch, self.zoom)
    }

    /// Where a point of the scene (scene units, as `ModelHit::point`) is on screen now, in the
    /// control's points from its top left, and whether the model's surface lies in front of it.
    /// `None` before the model and the control's size are there, or for a point behind the camera.
    pub fn screen_position(&self, point: [f32; 3]) -> Option<PointOnScreen> {
        let scene = self.scene.as_ref()?;
        let (width, height, scale) = self.laid_out;
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let camera = self.camera(scene, (width, height));
        let p = Vec3::from(point);
        let clip = camera * p.extend(1.0);
        if clip.w <= 1e-6 {
            return None;
        }
        let (fx, fy) = ((clip.x / clip.w + 1.0) / 2.0, (1.0 - clip.y / clip.w) / 2.0);
        let (from, dir) = scene::ray(camera, fx, fy);
        let pose = self.world_pose(scene);
        let (lo, hi) = scene.bounds;
        // A hit closer than the point by more than a hair of the scene's size covers it.
        let epsilon = (hi - lo).length().max(1e-3) * 1e-3;
        let occluded = scene.ray_hit(&self.player.morphs(scene), &pose, &self.hidden(scene), &self.materials, from, dir).is_some_and(|h| h.t < (p - from).dot(dir) - epsilon);
        Some(PointOnScreen { x: fx * width / scale, y: fy * height / scale, occluded })
    }

    /// Where a node is now, posed by its animations and the app's changes, in the scene's units (as
    /// `Camera3D` and `ModelHit::point`): what a following camera aims at. `None` before the model
    /// is there or for a name it does not have.
    pub fn node_position(&self, name: &str) -> Option<[f32; 3]> {
        let scene = self.scene.as_ref()?;
        let i = self.node_named(name)?;
        Some(scene.world(&self.locals(scene)).get(i)?.w_axis.truncate().to_array())
    }

    /// The names of the scene's materials (its parts by look), in file order.
    pub fn material_names(&self) -> Vec<String> {
        self.scene.as_ref().map_or(Vec::new(), |s| s.materials.iter().map(|m| m.name.clone()).collect())
    }

    /// The main animation playing, by name.
    pub fn current_animation(&self) -> Option<&str> {
        Some(self.scene.as_ref()?.animations.get(self.player.main?.animation)?.name.as_str())
    }

    /// The file could not be read, or an SkSL slot did not compile: why (`None` when all is well).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref().or(self.shaders.error())
    }

    /// The lights' space: the model as framed (`camera`), its center at 0 and the sphere around it
    /// of radius 1, whatever units the file uses; x right, y toward its front, z up.
    fn light_space(&self) -> Mat4 {
        self.framing.borrow().as_ref().map_or(MODEL_LIGHT_SPACE, |f| {
            let radius = ((f.max - f.min).length() * 0.5).max(1e-6);
            MODEL_LIGHT_SPACE * Mat4::from_scale(Vec3::splat(1.0 / radius)) * Mat4::from_translation(-(f.min + f.max) * 0.5)
        })
    }

    /// The material overrides with their names from the file, for messages.
    fn labeled_materials(&self) -> impl Iterator<Item = (String, &MaterialOverride)> {
        self.scene
            .iter()
            .flat_map(|s| s.materials.iter())
            .map(|m| format!("material '{}'", m.name))
            .zip(self.materials.iter())
            .chain(self.particle_materials.iter().map(|m| ("particles".to_string(), m)))
    }

    fn set_particles(&mut self, particles: Option<Particles3D>) {
        if self.particles == particles {
            return;
        }
        self.particle_materials = particles.iter().flat_map(|p| p.sets().enumerate().flat_map(|(i, s)| particles::materials(s.kind(), i))).collect();
        if particles.is_none() {
            self.built_particles.get_mut().clear();
        }
        self.particles = particles;
        // Its programs are built and checked again.
        self.shaders.changed();
    }

    /// A slot moves with time: its SkSL reads `iTime` (falling particles do).
    fn shaders_animate(&self) -> bool {
        self.shaders.animates(self.materials.iter().chain(&self.particle_materials))
    }

    fn animation_named(&self, name: &str) -> Option<usize> {
        self.scene.as_ref()?.animation_named(name)
    }

    fn node_named(&self, name: &str) -> Option<usize> {
        self.scene.as_ref()?.nodes.iter().position(|n| n.name == name)
    }

    fn material_named(&self, name: &str) -> Option<usize> {
        self.scene.as_ref()?.materials.iter().position(|m| m.name == name)
    }

    /// Turns the model on by itself from these speeds (degrees per second) until it slows to a stop.
    fn start_fling(&mut self, yaw: f32, pitch: f32) {
        if self.auto_rotate != 0.0 && yaw.abs() > self.auto_rotate.abs() {
            self.auto_direction = yaw.signum() * self.auto_rotate.signum();
        }
        let yaw = yaw - self.auto_direction * self.auto_rotate;
        self.fling_speed = (yaw, if self.lock_pitch { 0.0 } else { pitch });
    }

    fn wants_frames(&self) -> bool {
        if self.picks.busy() {
            return true;
        }
        let flinging = self.fling_speed != (0.0, 0.0);
        // Under the app's camera the framed view's own motion shows nothing.
        let view_moves = self.app_camera.is_none() && (self.auto_rotate != 0.0 || self.glide.is_some() || flinging);
        let moving = !self.off_screen && (view_moves || self.shaders_animate() || self.player.busy());
        let unreported = self.on_view_changed.is_some() && self.view() != self.reported_view;
        !self.events.is_empty() || (self.scene.is_some() && (moving || unreported))
    }

    /// The scene of the url is read (or could not be).
    fn loaded(&mut self, cx: &mut Cx, read: Result<Rc<Scene>, String>) {
        match read {
            Ok(scene) => {
                // What the app set before the scene was there: play or not, speed, crossfade, and
                // the animation to start with.
                let (playing, speed, fade) = (self.player.playing, self.player.speed, self.player.fade);
                self.player = Player::new(Some(&scene));
                (self.player.playing, self.player.speed, self.player.fade) = (playing, speed, fade);
                self.nodes = vec![NodeOverride::default(); scene.nodes.len()];
                self.materials = scene::Looks::new(scene.materials.len());
                (self.scene, self.error, self.load_state) = (Some(scene), None, LoadState3D::Ready);
                self.start_named_animation();
            }
            Err(why) => (self.scene, self.error, self.load_state) = (None, Some(why), LoadState3D::Failed),
        }
        self.report_load(cx);
    }

    /// Tells the app how the load stands, at the start of the next frame: a hidden control has no
    /// frames of its own, and the app may wait for the model to show it.
    fn report_load(&self, cx: &mut Cx) {
        if let Some(report) = self.report_load {
            report(self.id, self.load_state, cx);
        }
    }

    /// The animation the app named to start with (`animation`), once the scene is there: the start
    /// pose, playing only when the app did not say otherwise.
    fn start_named_animation(&mut self) {
        if let Some(name) = &self.start_animation
            && let Some(animation) = self.animation_named(name)
        {
            self.start_animation = None;
            let playing = self.player.playing;
            self.player.play(animation);
            self.player.fade_now();
            self.player.playing = playing;
        }
    }

    /// Starts loading the url asked for, if any, and takes the scene once read.
    fn load_source(&mut self, cx: &mut Cx) {
        // An empty url waits for `set_source` (an app that starts its loads in an order of its own).
        if let Some(url) = self.source.take().filter(|url| !url.is_empty()) {
            self.waiting_url = None;
            match scene::load_url(cx, &url, self.id) {
                // Another control holds the scene of this url: shared at once.
                Some(read) => self.loaded(cx, read),
                None => {
                    self.waiting_url = Some(url);
                    self.load_state = LoadState3D::Loading;
                    self.report_load(cx);
                }
            }
        }
        // Read since (its thread woke this control).
        if let Some(read) = self.waiting_url.as_deref().and_then(|url| scene::take_url(url, self.id)) {
            self.waiting_url = None;
            self.last.stale();
            self.loaded(cx, read);
        }
    }

    /// Glides back to the home view.
    fn start_glide(&mut self) {
        self.glide = Some((self.view(), 0.0));
    }

    /// Turns toward a point of the control (pixels from its corner), from home.
    fn tilt_toward(&mut self, x: f32, y: f32, size: (f32, f32)) {
        let (nx, ny) = ((x / size.0.max(1.0)) * 2.0 - 1.0, (y / size.1.max(1.0)) * 2.0 - 1.0);
        let (nx, ny) = (nx.clamp(-1.0, 1.0), ny.clamp(-1.0, 1.0));
        // The face turns to the pointer: the camera goes the other way.
        self.yaw = self.home.0 - nx * self.tilt_to_pointer;
        self.pitch = self.home.1 + ny * self.tilt_to_pointer;
        self.glide = None;
    }

    fn set_zoom_clamped(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(self.zoom_range.0, self.zoom_range.1);
    }

    /// Follows `Cx::set_lights` (`app_lights`): watches them, and takes them when they changed.
    fn follow_lights(&mut self, cx: &mut Cx) {
        let Some(seen) = self.app_lights else { return };
        cx.watch_lights(self.id);
        let revision = cx.lights_revision();
        if seen != revision {
            self.app_lights = Some(revision);
            self.last.stale();
            self.shaders.set_lights(cx.lights());
        }
    }

    fn update_ticking(&mut self, cx: &mut Cx) {
        if self.wants_frames() {
            if !std::mem::replace(&mut self.ticking, true) {
                self.last_ms = None;
                cx.start_frame_loop(self.id, tick);
            }
        } else if std::mem::take(&mut self.ticking) {
            cx.stop_frame_loop(self.id);
        }
    }

    /// One frame of time: the animations advance, an animation played once that ended is reported.
    fn advance(&mut self, delta: f32) {
        let Some(scene) = self.scene.clone() else { return };
        self.yaw = (self.yaw + self.auto_rotate * self.auto_direction * delta) % 360.0;
        if self.fling_speed != (0.0, 0.0) {
            let (yaw, pitch) = self.fling_speed;
            self.yaw = (self.yaw + yaw * delta) % 360.0;
            if pitch != 0.0 {
                self.pitch = (self.pitch + pitch * delta).clamp(-60.0, 80.0);
            }
            // The scroll's deceleration: the speed keeps this share of itself each millisecond.
            let keep = FLING_DECELERATION.powf(delta * 1000.0);
            self.fling_speed = (yaw * keep, pitch * keep);
            // Under a degree and a half per second it no longer reads as moving.
            if yaw.abs() * keep < 1.5 && pitch.abs() * keep < 1.5 {
                self.fling_speed = (0.0, 0.0);
            }
        }
        if let Some((from, t)) = self.glide {
            let t = (t + delta / GLIDE_S).min(1.0);
            let v = 1.0 - (1.0 - t).powi(3);
            // The short way round to the home yaw.
            let turn = (self.home.0 - from.0 + 540.0).rem_euclid(360.0) - 180.0;
            self.yaw = from.0 + turn * v;
            self.pitch = from.1 + (self.home.1 - from.1) * v;
            self.zoom = from.2 + (self.home.2 - from.2) * v;
            self.glide = (t < 1.0).then_some((from, t));
        }
        if let Some(ended) = self.player.advance(&scene, delta) {
            self.events.push(Event::Ended(scene.animations[ended].name.clone()));
        }
    }

    /// The local transform of every node for this frame: the animations', then what code set.
    fn world_pose(&self, scene: &Scene) -> Vec<Mat4> {
        let mut pose = scene.world(&self.locals(scene));
        if let Some(root) = self.transform {
            for m in &mut pose { *m = root * *m; }
        }
        pose
    }

    fn locals(&self, scene: &Scene) -> Vec<(Vec3, Quat, Vec3)> {
        let mut local = self.player.locals(scene);
        for (l, o) in local.iter_mut().zip(&self.nodes) {
            if let Some(t) = o.translation {
                l.0 = t;
            }
            if let Some(r) = o.rotation {
                l.1 = r;
            }
            if let Some(s) = o.scale {
                l.2 = s;
            }
        }
        local
    }

    /// Hidden nodes, a hidden parent hiding its children.
    fn hidden(&self, scene: &Scene) -> Vec<bool> {
        scene.hidden_by(|n| self.nodes.get(n).is_some_and(|o| o.hidden))
    }

    /// The view fits the model at rest and through `frame_animations`, `frame_margin` around it,
    /// with a little air. A view nobody turns (no drag, no lean, no auto turn) fits its box exactly
    /// as seen; a turned one fits the model's outline turned around the vertical (a ball keeps its
    /// size at every tilt), a lean toward the pointer over its whole range so hovering never moves
    /// the camera.
    /// Drawn in a half-float frame with passes after it (bloom, motion blur, ambient occlusion,
    /// light shafts).
    fn hdr(&self) -> bool {
        self.bloom.is_some() || self.motion_blur.is_some() || self.ambient_occlusion.is_some() || self.light_shafts.is_some() || self.depth_of_field.is_some() || (self.post_shader.is_some() || self.post_chain.is_some())
    }

    fn camera(&self, scene: &Rc<Scene>, size: (f32, f32)) -> Mat4 {
        let aspect = size.0 / size.1.max(1.0);
        if let Some(half) = self.ortho {
            // Center at world origin. Keep shorter dimension constant across resizes.
            let step = half * self.zoom as f64 / size.0.min(size.1).max(1.) as f64;
            let (x,y) = (size.0 as f64 * step, size.1 as f64 * step);
            let proj = glam::DMat4::orthographic_rh_gl(-x, x, -y, y, 0.1, 30.);
            let rot = glam::DQuat::from_rotation_y((self.yaw as f64).to_radians())
                * glam::DQuat::from_rotation_x(-(self.pitch as f64).to_radians());
            let view = glam::DMat4::from_translation(glam::DVec3::new(0.,0.,-10.))
                * glam::DMat4::from_quat(rot.conjugate());
            return (proj * view).as_mat4();
        }
        let margin = self.frame_margin;
        let mut framing = self.framing.borrow_mut();
        if framing.as_ref().is_none_or(|f| !Rc::ptr_eq(&f.scene, scene)) {
            *framing = Some(Framing::new(scene, self.frame_animations.as_deref()));
        }
        let f = framing.as_mut().expect("just made");
        if let Some(camera) = &self.app_camera {
            return camera.view_proj(aspect);
        }
        if !self.orbit && self.tilt_to_pointer == 0.0 && self.auto_rotate == 0.0 {
            return Scene::camera_as_seen(f.min, f.max, self.yaw, self.pitch, self.zoom, aspect, margin);
        }
        let axis = scene.extent(None).profile.axis;
        let center = Vec3::new(axis.x, (f.min.y + f.max.y) / 2.0, axis.y);
        let tilt = self.tilt_to_pointer;
        let (from, to) = if tilt > 0.0 { (self.home.1 - tilt, self.home.1 + tilt) } else { (self.pitch, self.pitch) };
        let key = (aspect, from, to, margin);
        if f.fit.is_none_or(|(k, _)| k != key) {
            f.fit = Some((key, Scene::outline_fit(&f.outline, center.y, from, to, aspect, margin)));
        }
        let fit = f.fit.map_or(1.0, |(_, fit)| fit);
        Scene::camera_at(center, (f.max - f.min).length() * 0.5 + margin, fit * self.zoom, self.yaw, self.pitch, aspect)
    }

    /// A movement slot moves the surfaces and the control has drawn on a GPU: picks wait for it.
    fn picks_on_gpu(&self) -> bool {
        self.gpu_ready.get() && self.shaders.moves(self.materials.iter())
    }

    /// What is under this point (pixels from the corner): asked of the GPU (`picks_on_gpu`) or the CPU ray now.
    fn ask(&self, kind: PickKind, x: f32, y: f32, size: (f32, f32)) {
        let (fx, fy) = (x / size.0, y / size.1);
        if self.picks_on_gpu() {
            self.picks.ask(kind, fx, fy);
        } else {
            self.picks.answer(kind, if kind == PickKind::Release { None } else { self.hit(x, y, size) }, fx, fy);
        }
    }

    /// What the ray through this point of the control (pixels from its corner) meets first.
    fn hit(&self, x: f32, y: f32, size: (f32, f32)) -> Option<ModelHit> {
        let scene = self.scene.as_ref()?;
        let pose = self.world_pose(scene);
        let (from, dir) = scene::ray(self.camera(scene, size), x / size.0, y / size.1);
        let h = scene.ray_hit(&self.player.morphs(scene), &pose, &self.hidden(scene), &self.materials, from, dir)?;
        Some(ModelHit { node: scene.nodes[h.node].name.clone(), material: scene.material_of(h.node, h.primitive), point: (from + dir * h.t).to_array(), normal: h.normal.to_array(), uv: h.uv })
    }
}

/// What a viewer fits for one scene: the box at rest and through the framed animations, their
/// outline turned around the vertical, and the last fit (aspect, pitch range, margin: distance).
struct Framing {
    scene: Rc<Scene>,
    min: Vec3,
    max: Vec3,
    outline: Vec<glam::Vec2>,
    fit: Option<((f32, f32, f32, f32), f32)>,
}

impl Framing {
    fn new(scene: &Rc<Scene>, animations: Option<&[String]>) -> Framing {
        let rest = scene.extent(None);
        let (mut min, mut max, mut outline) = (rest.min, rest.max, Vec::new());
        rest.profile.points(&mut outline);
        for (a, animation) in scene.animations.iter().enumerate() {
            if animations.is_some_and(|names| !names.contains(&animation.name)) {
                continue;
            }
            let extent = scene.extent(Some(a));
            (min, max) = (min.min(extent.min), max.max(extent.max));
            extent.profile.points(&mut outline);
        }
        Framing { scene: scene.clone(), min, max, outline, fit: None }
    }
}

/// One frame: time moves on, then the app hears what happened (an animation ended, a tap).
fn tick(id: ControlId, time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let off_screen = cx.visible_rect(id).is_empty();
    cx.with_control::<SkiaModel3D, _>(id, state, |me, state, cx| {
        let model = me.control_mut();
        let delta = model.last_ms.map_or(0.0, |last| ((time_ms - last) / 1000.0) as f32);
        model.last_ms = Some(time_ms);
        model.off_screen = off_screen;
        if !off_screen {
            model.advance(delta);
            if model.shaders_animate() {
                // The app's shader time: 2D effects and the slots run in step.
                model.shaders.time = cx.shader_time(time_ms);
            }
        }
        for (kind, hit) in model.picks.take() {
            let at = hit.as_ref().map(|h| model.shaders.mouse_at(h.uv));
            match (kind, hit, at) {
                (PickKind::Tap, Some(hit), _) => model.events.push(Event::Tapped(hit)),
                (PickKind::Press, _, Some([x, y])) => (model.mouse, model.pressed) = ([x, y, x, y], true),
                (PickKind::Move, _, Some([x, y])) if model.pressed => model.mouse[..2].copy_from_slice(&[x, y]),
                (PickKind::Release, ..) if model.pressed => (model.mouse[2], model.mouse[3], model.pressed) = (0.0, 0.0, false),
                _ => {}
            }
        }
        let events = std::mem::take(&mut model.events);
        let mut touched = false;
        for event in events {
            match event {
                Event::Ended(name) => {
                    if let Some(mut handler) = me.control_mut().on_ended.take() {
                        handler(me, state, cx, &name);
                        me.control_mut().on_ended.get_or_insert(handler);
                        touched = true;
                    }
                }
                Event::Tapped(hit) => {
                    if let Some(mut handler) = me.control_mut().on_tapped.take() {
                        handler(me, state, cx, &hit);
                        me.control_mut().on_tapped.get_or_insert(handler);
                        touched = true;
                    }
                }
            }
        }
        let view = me.control_mut().view();
        if view != std::mem::replace(&mut me.control_mut().reported_view, view)
            && let Some(mut handler) = me.control_mut().on_view_changed.take()
        {
            handler(me, state, cx);
            me.control_mut().on_view_changed.get_or_insert(handler);
            touched = true;
        }
        let model = me.control_mut();
        let keep = model.wants_frames();
        model.ticking = keep;
        redraw(me, Dirty::DRAW);
        FrameTick { keep, state_touched: touched }
    })
    .unwrap_or_default()
}

/// Rendering ahead (`Control::idle_gpu`): within one canvas height above or below the screen, as
/// DrawnUi.Net's Prefetch3D. The first frame on screen then finds the model, its images, the
/// program and the target uploaded.
fn prefetch_near(cx: &IdleGpuCx) -> bool {
    let h = cx.canvas_height;
    cx.rect.height() > 0.0 && cx.rect.bottom > -h && cx.rect.top < 2.0 * h
}

/// What rendering ahead is expected to cost, milliseconds: the first render of a target on WebGL
/// (Chrome, Windows) measured about 1 ms plus 1 ms per 30 000 pixels (85 x 85: 0.2-1.7 ms,
/// 333 x 238: 0.2-3.6 ms, 775 x 525: 12.8-14.4 ms).
fn prefetch_cost_ms(size: ISize) -> f32 {
    1.0 + (size.width * size.height) as f32 / 30_000.0
}

/// A 3D control's last render. Without a cached ancestor every frame paints every visible control
/// (DrawnUI has no partial redraw), so a still model beside something that moves, or in a scroll,
/// shows this again instead of a new 3D pass. Every change of its own marks it stale.
#[derive(Default)]
struct LastImage {
    changed: Cell<bool>,
    /// The image and what it was made for: pixels, scale, the GPU context's epoch, the smoothing.
    kept: RefCell<Option<((ISize, u32, u32, u32), drawnui::skia::Image)>>,
    /// The objects in it (`render::Item::key`), for `render::keeps`.
    shown: RefCell<Vec<u32>>,
}

impl LastImage {
    fn stale(&self) {
        self.changed.set(true);
    }

    /// The kept image while nothing changed, else `render`'s, kept.
    fn get(&self, gpu: &mut Gpu, size: ISize, scale: f32, samples: u32, render: impl FnOnce(&mut Gpu) -> Option<drawnui::skia::Image>) -> Option<drawnui::skia::Image> {
        let made = (size, scale.to_bits(), gpu.epoch(), samples);
        if !self.changed.get()
            && let Some((at, image)) = &*self.kept.borrow()
            && *at == made
        {
            return Some(image.clone());
        }
        // Dropped first: a snapshot still held would make the next draw copy the target.
        let before = self.kept.take().filter(|(at, _)| *at == made);
        if before.is_none() {
            self.shown.borrow_mut().clear();
        }
        self.changed.set(false);
        let image = match render(gpu) {
            Some(image) => {
                render::take_shown(&mut self.shown.borrow_mut());
                image
            }
            None if render::kept() => before?.1,
            None => return None,
        };
        *self.kept.borrow_mut() = Some((made, image.clone()));
        Some(image)
    }
}

/// Marks the model for a new frame; a frame that draws it again renders it (`LastImage`).
fn redraw(me: &mut Mut<'_, SkiaModel3D>, dirty: Dirty) {
    if dirty.contains(Dirty::DRAW) {
        me.last.stale();
    }
    me.mark(dirty);
}

impl SkiaModel3D {
    /// The scene at `size` pixels: the last render again while nothing it draws changed (a still
    /// model under a parent that repaints), else a new one.
    fn image(&self, gpu: &mut Gpu, size: ISize, scale: f32) -> Option<drawnui::skia::Image> {
        // The environment read since the last render (its reader woke this control).
        if self.env_waiting.get() && self.environment.as_ref().is_some_and(|e| e.image.ready() || e.image.failed()) {
            self.last.stale();
        }
        self.last.get(gpu, size, scale, antialias_samples(self.antialias, self.hdr()), |gpu| self.render(gpu, size, scale))
    }

    /// The scene at `size` pixels, into its own target: on screen and ahead (`idle_gpu`).
    fn render(&self, gpu: &mut Gpu, size: ISize, scale: f32) -> Option<drawnui::skia::Image> {
        if size.width <= 0 || size.height <= 0 {
            return None;
        }
        let scene = self.scene.as_ref()?;
        let pose = self.world_pose(scene);
        let view_proj = self.camera(scene, (size.width as f32, size.height as f32));
        let hidden = self.hidden(scene);
        // Taps and the pointer on moved surfaces: picked on the GPU after this frame, where they were drawn.
        let (w, h) = (size.width as f32, size.height as f32);
        let pick = self.picks.next((w, h));
        let shown = self.last.shown.borrow();
        // The lights' space, also what the slots' 3D inputs (iPosition, ...) are in, lit or not.
        let field = self.light_space();
        let shadows = (self.shadows.on && !render::debug_flag("noshadow")).then(|| {
            let own = field.transform_vector3(Vec3::from(render::OWN_LIGHT));
            render::shadows(&self.shaders.lights, own, moved_bounds(field, scene.bounds), self.shadows.soft, self.shadows.samples, self.shadows.ground, field.inverse(), size, (self.shadows.reach > 0.0).then_some((view_proj, self.shadows.reach)))
        });
        let (environment, waiting) = render::Env::of(self.environment.as_ref(), &self.env_read, self.id, self.waker.as_ref());
        self.env_waiting.set(waiting);
        let mut style = render::Style { shown: &shown, fragment: self.fragment.map(|source| (source, self.params)), look: self.look, tone: self.tone, fog: self.fog, bloom: self.bloom, motion_blur: self.motion_blur, ambient_occlusion: self.ambient_occlusion.map(|a| (a, a.radius * (scene.bounds.1 - scene.bounds.0).length())), light_shafts: self.light_shafts.map(|s| render::shafts_of(s, &self.shaders.lights, field.inverse(), view_proj)), depth_of_field: self.depth_of_field, post_shader: self.post_shader.as_deref(), post_chain: self.post_chain.as_ref(), mirror: self.mirror_floor.map(|m| render::mirror_of(m, moved_bounds(field, scene.bounds), field.inverse())), environment, before: None, outline_target: None, outline: self.outline.0 * scale, outline_color: outline_color(self.outline.1), samples: antialias(self.antialias, self.hdr()), shaders: self.shaders.inputs(), pick, shadows, lod: self.lod, blobs: None };
        // An environment lights from all around in place of the lights' sky.
        let sky_off = style.environment.as_ref().map(|_| render::without_sky(&style.shaders));
        if let Some((uniforms, lights)) = &sky_off {
            (style.shaders.uniforms, style.shaders.lights) = (uniforms, lights);
        }
        // Motion blur: where the surfaces were the frame before (none yet = where they are).
        let before = self.motion_blur.and_then(|_| self.before.borrow().clone());
        let moved = before.as_ref().is_some_and(|(vp, p)| *vp != view_proj || *p != pose);
        style.before = before.as_ref().map(|b| b.0);
        let item = render::Item { scene, pose: &pose, before: before.as_ref().map(|b| &b.1[..]), hidden: &hidden, materials: &self.materials, field, mouse: self.mouse, key: 0, casts: true, morphs: self.player.morphs(scene), skinned: Default::default() };
        let mut built = self.built_particles.borrow_mut();
        let mut uniforms = self.particle_uniforms.borrow_mut();
        let looks = |key: u32| (key == 0).then_some(&self.materials);
        let (image, late) = match &self.particles {
            Some(p) => {
                // Snow, rain, fire...: one more object per kind over the scene, falling through the box around it.
                particles::build_sets(&mut built, p, |_| scene.bounds, |b| b.face(view_proj));
                style.shaders.uniforms = particles::merged_uniforms(&mut uniforms, &self.shaders.uniforms, &built);
                let mut items = vec![item];
                items.extend(built.iter().map(|b| render::Item { scene: &b.scene, pose: &b.pose, before: None, hidden: &b.hidden, materials: &b.materials, field, mouse: [0.0; 4], key: PARTICLES, casts: true, morphs: Default::default(), skinned: Default::default() }));
                render::draw_looks(&mut self.target.borrow_mut(), gpu, &mut items, looks, &style, view_proj, size)
            }
            None => render::draw_looks(&mut self.target.borrow_mut(), gpu, &mut [item], looks, &style, view_proj, size),
        };
        self.picks.after_draw(
            pick.is_some(),
            (w, h),
            // ponytail: a particle in front of the model answers a tap as nothing; skip particles in the
            // pick passes (render.rs) once the Metal move there has landed.
            |p| (p.item != PARTICLES).then(|| ModelHit { node: scene.nodes[p.node].name.clone(), material: scene.material_of(p.node, p.primitive), point: p.point, normal: p.normal, uv: p.uv }),
            // No GPU pick here: the CPU ray, where the surfaces were before moving.
            |fx, fy| self.hit(fx * w, fy * h, (w, h)),
        );
        self.shaders.drawn(self.labeled_materials());
        if self.motion_blur.is_some() {
            *self.before.borrow_mut() = Some((view_proj, pose.clone()));
            // A move blurred this frame: one more once it stops, so the still image is sharp.
            if moved {
                self.last.stale();
                if let Some(waker) = &self.waker {
                    waker.invalidate(self.id, Dirty::DRAW);
                }
            }
        } else {
            self.before.borrow_mut().take();
        }
        if image.is_none() && !render::kept() {
            if render::pending()
                && let Some(waker) = &self.waker
            {
                waker.invalidate(self.id, Dirty::DRAW);
            }
            return None;
        }
        self.left_out.set(late || render::waiting() || render::kept());
        // Left out with no idle pass queued (the program was asked for by a change that drew
        // without a layout, such as the mirror floor turned on): draw again next frame, until
        // the programs are in.
        if self.left_out.get()
            && !self.prefetch_queued
            && let Some(waker) = &self.waker
        {
            self.last.stale();
            waker.invalidate(self.id, Dirty::DRAW);
        }
        if image.is_some() {
            self.gpu_ready.set(true);
        }
        image
    }
}

impl Control for SkiaModel3D {
    fn on_props_changed(&mut self, cx: &mut Cx) {
        render::start_program();
        if self.waker.is_none() {
            let waker = cx.waker();
            follow_antialias(self.id, &waker);
            self.waker = Some(waker);
        }
        if self.scene.is_some() {
            self.start_named_animation();
        }
        self.load_source(cx);
        self.update_ticking(cx);
        self.follow_lights(cx);
    }

    fn on_lights_changed(&mut self, cx: &mut Cx) {
        self.follow_lights(cx);
    }

    fn arrange(&mut self, cx: &mut LayoutCx) {
        let rect = cx.base().rect;
        let laid_out = (rect.width(), rect.height(), cx.scale.max(0.01));
        if std::mem::replace(&mut self.laid_out, laid_out) != laid_out && self.on_view_changed.is_some() {
            // Points on screen moved with the size: the app hears it as a view change.
            self.reported_view = (f32::NAN, f32::NAN, f32::NAN);
            self.update_ticking(&mut cx.cx());
        }
        // A scroll moving it back into view starts its time again.
        cx.track_viewport();
        if self.off_screen && !cx.visible_rect().is_empty() {
            self.off_screen = false;
            self.update_ticking(&mut cx.cx());
        }
        // Laid out and not drawn yet: it renders ahead once it is near the screen.
        // Programs of slots or lights set since are built after a frame too (see `idle_gpu`).
        let maps = if self.shadows.on { render::shadow_variant(render::shadow_maps(&self.shaders.lights), render::shadow_grid(self.shadows.samples)) } else { 0 };
        self.shaders.set_variants(self.scene.as_ref().is_some_and(|s| !s.skins.is_empty()), maps, false, self.mirror_floor.is_some());
        if !self.prefetch_queued && (!self.gpu_ready.get() || self.shaders.in_use(self.materials.iter()) || self.environment.as_ref().is_some_and(|e| e.image.stepping()) || self.scene.as_ref().is_some_and(|s| s.lods.stepping())) {
            self.prefetch_queued = true;
            cx.request_idle_gpu();
        }
    }

    fn idle_gpu(&mut self, cx: &mut IdleGpuCx) -> IdleGpu {
        // An environment read between frames (the browser): a step in the time left of this one.
        if self.environment.as_ref().is_some_and(|e| e.image.step((drawnui::FRAME_BUDGET_MS - cx.frame_ms).max(2.0))) {
            return IdleGpu::Later;
        }
        // Levels of detail made between frames (the browser): a primitive at a time.
        if self.scene.as_ref().is_some_and(|s| s.lods.step(drawnui::FRAME_BUDGET_MS - cx.frame_ms)) {
            return IdleGpu::Later;
        }
        // The slots' programs are built after the first frames, wherever the model is, as games
        // build their shaders while loading: not in the frame that first shows the model (a cold
        // compile takes 70-230 ms on desktop GL, which compiles in the call).
        if self.shaders.prepare(cx.gpu, self.labeled_materials()) {
            return IdleGpu::Later;
        }
        // A frame that left objects out because their programs were still building is drawn
        // again once they are. The draw after the invalidation can find them building still â€” on
        // a phone a program takes longer than one frame â€” so the control stays in the idle loop
        // until a frame leaves nothing out. Without this a still model that was left out twice
        // was never asked for again, and stood empty until something else redrew it.
        if self.left_out.take() {
            self.last.stale();
            if let Some(waker) = &self.waker {
                waker.invalidate(self.id, Dirty::DRAW);
            }
            return IdleGpu::Later;
        }
        if self.gpu_ready.get() {
            // Slots or lights set later (an object added, a material given a slot) are built
            // after a frame too: such a control keeps being asked.
            if self.shaders.in_use(self.materials.iter()) {
                return IdleGpu::Wait;
            }
            self.prefetch_queued = false;
            return IdleGpu::Done;
        }
        if self.scene.is_none() || !prefetch_near(cx) {
            return IdleGpu::Wait;
        }
        let (size, scale) = drawn_at(ISize::new(cx.rect.width().round() as i32, cx.rect.height().round() as i32), cx.scale, self.pixel_ratio);
        if !cx.fits(prefetch_cost_ms(size)) {
            return IdleGpu::Later;
        }
        self.prefetch_queued = false;
        if self.image(cx.gpu, size, scale).is_some() { IdleGpu::Worked } else { IdleGpu::Done }
    }

    fn on_gesture(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        // Slots reading `iMouse` follow the press, the drag and the release on the surfaces.
        let pointer = match gesture.kind {
            GestureKind::Down => Some(PickKind::Press),
            GestureKind::Panning => Some(PickKind::Move),
            GestureKind::Up => Some(PickKind::Release),
            _ => None,
        };
        if let Some(kind) = pointer.filter(|_| self.shaders.reads_mouse(self.materials.iter())) {
            let rect = cx.base().rect;
            self.ask(kind, cx.point.x - rect.left, cx.point.y - rect.top, (rect.width(), rect.height()));
            self.last.stale();
            cx.invalidate(Dirty::DRAW);
            self.update_ticking(&mut cx.cx());
        }
        // The app's camera owns the view (as a three.js camera without OrbitControls): drags,
        // pinches, the wheel and double taps pass on to what is around; taps still hit.
        if self.app_camera.is_some() && gesture.kind != GestureKind::Tapped {
            return Handled::No;
        }
        let handled = match gesture.kind {
            GestureKind::Down => {
                (self.drag, self.pinch) = (None, None);
                // A finger put down catches a flung model.
                (self.fling_speed, self.dragged) = ((0.0, 0.0), false);
                self.velocity.clear();
                Handled::Yes
            }
            GestureKind::Up if self.fling && std::mem::take(&mut self.dragged) && self.pinch.is_none() => {
                // The drag's speed when let go, points per second, turned the way the drag turns it.
                let scale = cx.base().scale.max(0.1);
                let v = self.velocity.final_velocity(gesture.time_ms, 4000.0 * scale);
                self.start_fling(-v.x / scale * 0.5, v.y / scale * 0.3);
                Handled::Yes
            }
            GestureKind::Panning if self.pinch_zoom && gesture.manipulation.is_some() => {
                let step = (1.0 + gesture.manipulation.as_ref().map_or(0.0, |m| m.scale)).max(0.1);
                let (start, product) = self.pinch.get_or_insert((self.zoom, 1.0));
                *product *= step;
                let zoom = *start / *product;
                self.set_zoom_clamped(zoom);
                self.glide = None;
                Handled::Yes
            }
            // A gesture that pinched never turns the model: the fingers' own moves, and the finger
            // left after the other lifted, would jump the view.
            GestureKind::Panning if self.pinch.is_some() => Handled::Yes,
            // A drag on a card that leans toward the finger: mostly up or down is the scroll's around.
            GestureKind::Panning
                if self.tilt_to_pointer > 0.0 && !self.orbit && !*self.drag.get_or_insert(gesture.total.x.abs() >= gesture.total.y.abs() || !cx.scroll_around(true)) =>
            {
                return Handled::No;
            }
            GestureKind::Pointer | GestureKind::Panning if self.tilt_to_pointer > 0.0 && !self.orbit => {
                let rect = cx.base().rect;
                self.tilt_toward(cx.point.x - rect.left, cx.point.y - rect.top, (rect.width(), rect.height()));
                Handled::Yes
            }
            GestureKind::PointerExit if self.tilt_to_pointer > 0.0 => {
                self.start_glide();
                Handled::Yes
            }
            GestureKind::Up if self.tilt_to_pointer > 0.0 && gesture.touch => {
                self.start_glide();
                Handled::No
            }
            GestureKind::Panning if self.orbit => {
                // The direction is decided on the first move (past the slop) and kept for the whole
                // drag: mostly up or down is the scroll's around it (a model in a page never stops it,
                // as a web model viewer's touch-action pan-y), mostly sideways turns the model, its
                // vertical part tilting it too unless lock_pitch. With no scroll around to take it,
                // every drag is the model's.
                let turns = *self.drag.get_or_insert(gesture.total.x.abs() >= gesture.total.y.abs() || !cx.scroll_around(true));
                if !turns {
                    return Handled::No;
                }
                let scale = cx.base().scale.max(0.1);
                // The surface follows the finger: a drag to the right turns the front to the right.
                self.yaw -= gesture.delta.x / scale * 0.5;
                if self.fling {
                    self.dragged = true;
                    self.velocity.capture(gesture.velocity, gesture.time_ms);
                }
                if !self.lock_pitch {
                    self.pitch = (self.pitch + gesture.delta.y / scale * 0.3).clamp(-60.0, 80.0);
                }
                self.glide = None;
                Handled::Yes
            }
            // Only a wheel that asks to zoom (Ctrl / Cmd, a touchpad pinch): a plain wheel scrolls
            // the page around the model.
            GestureKind::Wheel if self.pinch_zoom && gesture.wheel_zoom && !gesture.wheel_horizontal => {
                self.set_zoom_clamped(self.zoom * 0.9f32.powf(gesture.wheel));
                self.glide = None;
                Handled::Yes
            }
            GestureKind::Tapped => {
                let double = self.reset_on_double_tap && self.app_camera.is_none() && self.last_tap_ms.is_some_and(|t| gesture.time_ms - t < DOUBLE_TAP_MS);
                self.last_tap_ms = if double { None } else { Some(gesture.time_ms) };
                if double {
                    self.start_glide();
                }
                let rect = cx.base().rect;
                let (x, y, size) = (cx.point.x - rect.left, cx.point.y - rect.top, (rect.width(), rect.height()));
                // Hit-tested for the app; picked on the GPU where a movement slot moves the surfaces
                // and the control has drawn on a GPU.
                let wanted = self.on_tapped.is_some();
                let gpu = wanted && self.picks_on_gpu();
                if gpu {
                    // Picked after the next frame, where the movement slot drew the surfaces.
                    self.picks.ask(PickKind::Tap, x / size.0, y / size.1);
                }
                let hit = if wanted && !gpu { self.hit(x, y, size) } else { None };
                match hit {
                    Some(hit) => {
                        self.events.push(Event::Tapped(hit));
                        Handled::Tapped
                    }
                    None if double || gpu => Handled::Tapped,
                    None => Handled::No,
                }
            }
            _ => Handled::No,
        };
        if handled != Handled::No || self.glide.is_some() {
            self.last.stale();
            cx.invalidate(Dirty::DRAW);
            self.update_ticking(&mut cx.cx());
        }
        handled
    }

    fn receives_hover(&self) -> bool {
        self.tilt_to_pointer > 0.0
    }

    fn paint(&self, cx: &mut PaintCx) {
        let rect = cx.rect;
        let size = ISize::new(rect.width().round() as i32, rect.height().round() as i32);
        let (canvas, scale) = (cx.canvas, cx.scale);
        let Some(gpu) = cx.gpu() else { return };
        let (drawn, drawn_scale) = drawn_at(size, scale, self.pixel_ratio);
        let Some(image) = self.image(gpu, drawn, drawn_scale) else { return };
        // At another pixel ratio the frame is scaled to the control, smoothly (as a browser scales a canvas).
        let sampling = if drawn == size { SamplingOptions::default() } else { SamplingOptions::new(drawnui::skia::FilterMode::Linear, drawnui::skia::MipmapMode::None) };
        canvas.draw_image_rect_with_sampling_options(&image, None, Rect::from_xywh(rect.left, rect.top, size.width as f32, size.height as f32), sampling, &Paint::default());
    }
}

/// The size a 3D control's frame is drawn at and its pixels per point: the control's `size` (device
/// pixels, `scale` per point) at `pixel_ratio` pixels per point (`None` = `scale` x `render_scale`).
pub(crate) fn drawn_at(size: ISize, scale: f32, pixel_ratio: Option<f32>) -> (ISize, f32) {
    // No ratio of its own: the app's render scale of the density.
    let pixel_ratio = pixel_ratio.or_else(|| Some(scale * render_scale()));
    let Some(ratio) = pixel_ratio.filter(|r| *r > 0.0 && (*r - scale).abs() > 1e-3) else { return (size, scale) };
    let k = ratio / scale;
    (ISize::new(((size.width as f32 * k).round() as i32).max(1), ((size.height as f32 * k).round() as i32).max(1)), ratio)
}

/// Building a `SkiaModel3D` (`use drawnui_add3d::prelude::*`).
pub trait Model3DBuild: Sized {
    /// The animation it loops from the start, by name (glTF animation name); the first one when
    /// not set.
    fn animation(self, name: impl Into<String>) -> Self;

    /// Plays the animations (on by default).
    fn playing(self, on: bool) -> Self;

    /// Animation speed, 1 = as authored.
    fn speed(self, speed: f32) -> Self;

    /// How long one animation blends into the next, milliseconds (250 by default, 0 = cut).
    fn crossfade_ms(self, ms: f32) -> Self;

    /// Turns the scene by itself, degrees per second.
    fn auto_rotate(self, degrees_per_second: f32) -> Self;

    /// Start angles: around the vertical axis and tilt, degrees.
    fn view_angles(self, yaw: f32, pitch: f32) -> Self;

    /// Distance as a factor of the one that fits the scene (below 1: closer).
    fn zoom(self, zoom: f32) -> Self;

    /// Orthographic half-span along shorter dimension, centered at origin.
    /// Camera distance 10, near 0.1, far 30. Zoom multiplies span.
    fn orthographic(self, half_span: f64) -> Self;
    /// Full GLSL ES 3.00 fragment stage on GL/WebGL2. Inputs v_nrm, v_pos, v_uv.
    /// Write premultiplied display RGB. Other backends retain built-in look.
    fn fragment_shader(self, source: &'static str) -> Self;

    /// Drags turn the scene (on by default).
    fn orbit(self, on: bool) -> Self;

    /// How it is drawn: `Look::Lit` (default), `Look::Toon` or `Look::Flat`.
    fn look(self, look: Look) -> Self;

    /// An outline around every shape, `width` points, like an illustration's stroke.
    fn outline(self, width: f32, color: Color) -> Self;

    /// Smooth edges for this control only, on (4x multisampling, or the most the device has) or
    /// off, whatever the app's level (`set_antialias`, 4x by default). Smoothing costs GPU memory
    /// on desktop and in the browser (about 28 more bytes per pixel of the control at 4x); the CPU
    /// time stays the same.
    fn antialias(self, on: bool) -> Self;

    /// The app's own camera in place of the framed view (see `Camera3D`): for a level or a room the
    /// app moves through. While it is set, drags, pinches, the wheel and double taps leave the view
    /// alone and go on to what is around (a scroll scrolls); taps still answer `on_tapped_3d`.
    fn camera(self, camera: Camera3D) -> Self;

    /// Shadows (off by default): the model shadows itself and, with `ground_shadow`, a floor under
    /// it, from the look's own light or, lit by the app (`lights`, `app_lights`), from the first
    /// directional light and the first spot. Costs a depth pass per casting light each frame.
    fn shadows(self, on: bool) -> Self;

    /// Levels of detail (on by default): far from the camera a surface draws a simpler version of
    /// itself, made when the model loads, whose difference stays under a pixel on screen; shadows
    /// draw a simpler one as long as it stays clear of the surface. Skinned meshes always draw in full. Off: every surface in full.
    fn lod(self, on: bool) -> Self;

    /// Pixels per point the 3D frame is drawn at (`None`, the default: every pixel the control
    /// covers on screen), as three.js's `setPixelRatio`: the frame and its glow and blur passes
    /// are drawn at the control's size in points times the ratio, then scaled to the control with
    /// a bilinear filter. Fewer pixels are the main saving of 3D on phones: cap it as three.js apps
    /// do, `Some(density.min(1.5))`. The ratio counts the control's own points, before any scale
    /// of its parents: inside a parent drawn at a third of its size on a 3x screen, `None` draws
    /// about one pixel per point and 2.0 four times the pixels that show.
    fn pixel_ratio(self, ratio: Option<f32>) -> Self;

    /// How dark the shadow on the floor under the model is where it is full, 0 (no floor) to 1;
    /// 0.35 by default. The floor shows nothing but shadows: whatever is behind the control stays.
    fn ground_shadow(self, darkness: f32) -> Self;

    /// Shadow edges, 0 (hard) to 1 (very soft); 0.5 by default.
    fn shadow_softness(self, softness: f32) -> Self;

    /// Taps of the soft shadow filter per pixel: 1 (hard edge), 4, 9 or 16 (softest); other numbers
    /// take the nearest. By default the platform's: 4 on Android, iPhone, iPad and Mac, 16 elsewhere.
    fn shadow_samples(self, samples: u8) -> Self;

    /// How far from the camera the sun's shadows go, in the model's units (0, the default = the
    /// whole model). For a big world seen from inside (a town, a landscape): the sun's shadow map
    /// covers only what the camera sees up to `distance`, so those shadows are sharper and the
    /// shadow pass skips the parts of the model past it. Farther surfaces show no sun shadow.
    fn shadow_reach(self, distance: f32) -> Self;

    /// How lit colors become screen colors (`ToneMapping::None` by default).
    fn tone_mapping(self, mapping: ToneMapping) -> Self;

    /// How bright the lit image is before tone mapping, 1 by default (three.js
    /// `toneMappingExposure`).
    fn exposure(self, exposure: f32) -> Self;

    /// Distance fog toward a color (`Fog::None` by default): pick the sky's color at the horizon
    /// and the city or landscape fades into it with distance.
    fn fog(self, fog: Fog) -> Self;

    /// A glow around the bright parts of the image (`None` by default): see `Bloom`. Pair it with
    /// `ToneMapping::AcesFilmic`, which rolls the glow off softly instead of clipping it.
    fn bloom(self, bloom: Bloom) -> Self;

    /// Motion blur on what moves between frames (`None` by default): see `MotionBlur`.
    fn motion_blur(self, blur: MotionBlur) -> Self;

    /// Shade in creases, corners and under objects (`None` by default): see `AmbientOcclusion`.
    fn ambient_occlusion(self, ao: AmbientOcclusion) -> Self;

    /// The sun's light streaming between objects (`None` by default): see `LightShafts`.
    fn light_shafts(self, shafts: LightShafts) -> Self;

    /// A lens blur in front of and behind the focus (`None` by default): see `DepthOfField`.
    fn depth_of_field(self, dof: DepthOfField) -> Self;

    /// The app's own effect over the finished scene, with its depth: SkSL
    /// `half4 post(float2 uv, half4 color)`, `uv` 0..1 over the control (y up), `color` the scene's
    /// linear light (premultiplied) after motion blur, depth of field and ambient occlusion, before
    /// the glow and tone mapping. Inside: `dui_scene(uv)` (the scene anywhere), `dui_depth(uv)` (the
    /// distance from the camera along that pixel's ray, scene units; 1e30 where nothing is drawn),
    /// `dui_world(uv)` (the surface's world position), `iTime`, `iResolution` and the text's own
    /// uniforms (`shader_uniform`). The same text runs on OpenGL, WebGL2, Vulkan and Metal; one that
    /// does not compile is logged and the scene draws without it.
    fn post_shader(self, sksl: &str) -> Self;
    /// Replace custom post shader with ordered SkSL passes (OpenGL, WebGL2, Vulkan and Metal).
    fn post_chain(self, chain: crate::PostChain3D) -> Self;

    /// The model reflected in a glossy floor under it (`None` by default): see `MirrorFloor`.
    fn mirror_floor(self, mirror: MirrorFloor) -> Self;

    /// Light and reflections from an HDR panorama (`None` by default): see `Environment`.
    fn environment(self, environment: Environment) -> Self;

    /// Snow or rain over the scene: see `Particles3D`. Drawn with the scene (behind what stands in
    /// front of it, in its fog), cast no shadows and are never tapped.
    fn particles(self, particles: Particles3D) -> Self;

    /// A glow over the model: a DrawnUI SkSL effect, the same text a `SkiaShaderEffect` takes
    /// (`half4 main(float2 fragCoord)`), its color (premultiplied) added to the lit surface, unshaded.
    ///
    /// Every SkSL slot (`glow_shader`, `color_shader`, `normal_shader`, `movement_shader`,
    /// `alpha_shader`) reads: `fragCoord` = the surface's texture coordinate times `shader_size`
    /// (y down, as in 2D); `iResolution` = `shader_size`; `iImageResolution` = the size of the image
    /// given as `iImage1`, else `shader_size`; `iTime` = the app's shader time in seconds, as 2D
    /// effects (the model asks for frames while a slot reads it); `iOffset` = 0; `iMouse` = where
    /// the last tap met the surface, `fragCoord` units in xy and zw (0 before a tap; a slot reading
    /// it makes taps hit-test, an `on_tapped_3d` or not); `iMaterial` (`float`) = the surface's
    /// material index in the file, -1 for none; `iPosition`, `iNormal`, `iViewDirection`
    /// (`float3`) = the surface point, its normal facing the viewer and the direction toward the
    /// viewer, in the lights' space (see `lights`; in `movement_shader`: the vertex and its normal
    /// in the model's own units, no view direction); the app's uniforms (`shader_uniform`) and
    /// `uniform shader` children (`shader_image`, sampled as in 2D: pixels of the image, clamped,
    /// linear). Taps on a model a `movement_shader` moves are picked on the GPU, where the surfaces
    /// were drawn. Write portable text as `(fragCoord - iOffset) /
    /// iResolution`; no names starting with `u_`, `v_`, `a_`, `o_` or `dui_`. A text that does not
    /// compile draws the model without its slots and is reported by `error`. The same text runs on
    /// OpenGL, WebGL2, Vulkan and Metal.
    fn glow_shader(self, sksl: impl Into<String>) -> Self;

    /// The surface's base color from SkSL in place of the material's color and image, lit by the
    /// model's light and look (see `glow_shader` for what a slot reads).
    fn color_shader(self, sksl: impl Into<String>) -> Self;

    /// The surface's normal from SkSL: its color is a tangent-space normal map (rgb = normal *
    /// 0.5 + 0.5, green up, as glTF normal textures), so the light shows bumps the mesh does not have.
    fn normal_shader(self, sksl: impl Into<String>) -> Self;

    /// Moves the vertices from SkSL: rgb = the offset in the model's own units, added before
    /// skinning, evaluated at each vertex's texture coordinate (a mesh with few vertices moves little).
    fn movement_shader(self, sksl: impl Into<String>) -> Self;

    /// The surface's opacity from SkSL: its alpha multiplies the material's. Surfaces with it are
    /// drawn with the blended ones (after the opaque, not writing depth).
    fn alpha_shader(self, sksl: impl Into<String>) -> Self;

    /// The virtual size of the SkSL slots: their `fragCoord` range over the texture and their
    /// `iResolution` (512 x 512 by default).
    fn shader_size(self, width: f32, height: f32) -> Self;

    /// Lit by the app's lights (`Light`, at most 8 plus a sky) in place of the look's own light, the
    /// same light math as lit 2D effects (`LIGHTS_SKSL`). Space: the model as framed, its center at
    /// 0 and radius 1 (a light at [1.5, 1.5, 2.0] is above, right and in front of any model, a range
    /// of 3 reaches past it), x right, y toward its front, z up. Lit: sky, diffuse and highlights;
    /// Toon: two tones from the strongest light; Flat ignores them. No lights = the look's own
    /// light. The same on OpenGL, WebGL2, Vulkan and Metal.
    fn lights(self, lights: &[Light]) -> Self;

    /// Lit by the app's lights set with `Cx::set_lights` (shared with lit 2D effects), followed
    /// whenever the app sets them again, in place of `lights`. Nothing runs per frame.
    fn app_lights(self, on: bool) -> Self;

    /// A custom uniform of the slots, as `SkiaShaderEffect::uniform`: 1 float for `float`, 2 for
    /// `float2`, n x 2 for `float2[n]`, 16 for `float4x4`. A name no slot declares is skipped.
    fn shader_uniform(self, name: &str, values: &[f32]) -> Self;

    /// The image a slot's `uniform shader <name>;` child reads (`iImage1`, `iImage2`, any name).
    fn shader_image(self, name: &str, image: Texture3D) -> Self;

    /// Two fingers pinch to zoom, and the wheel with Ctrl (Cmd) or a touchpad pinch zooms; a plain
    /// wheel always goes to the scroll around it. Off by default.
    fn pinch_zoom(self, on: bool) -> Self;

    /// The closest zoom a pinch or the wheel reaches (0.5 by default; 1 = the model fits).
    fn min_zoom(self, zoom: f32) -> Self;

    /// The farthest zoom a pinch or the wheel reaches (2.5 by default).
    fn max_zoom(self, zoom: f32) -> Self;

    /// Two taps glide back to the home view (`Model3DSet::reset_view`). Off by default.
    fn reset_on_double_tap(self, on: bool) -> Self;

    /// Drags turn the model around its vertical axis only, never tilting it (3D in a list). Off by
    /// default. A drag that starts up or down is left to a scroll around the model, when there is one.
    fn lock_pitch(self, on: bool) -> Self;

    /// A drag that is let go keeps the model turning, slowing down as a scroll does after a swipe;
    /// a finger put down stops it. Off by default. With `auto_rotate` the turn goes on afterwards
    /// the way of the last swipe.
    fn fling(self, on: bool) -> Self;

    /// Room kept around the model's resting box, in the model's own units, for parts that move
    /// past it (dice that tumble and hop, swinging arms): the view backs off so they stay in sight.
    /// 0 by default.
    fn frame_margin(self, margin: f32) -> Self;

    /// The animations the view keeps in frame besides the model at rest. By default every
    /// animation of the file, so playing any of them never cuts the model; name only the ones the
    /// app plays when the file has bigger ones it never uses (a jump, a fall): the model shows larger.
    fn frame_animations(self, names: &[&str]) -> Self;

    /// The model turns toward the mouse over it, or the finger on it, up to `degrees` at the
    /// control's edge, and glides back home when the pointer leaves or the finger lifts (a card
    /// that follows the hand). Drags no longer turn it. 0 = off (the default).
    fn tilt_to_pointer(self, degrees: f32) -> Self;

    /// Runs once per frame in which the view moved (a drag, a pinch, auto-rotate, a reset, code)
    /// or the control got a new size, the first layout included: move labels anchored with
    /// `screen_position` here.
    fn on_view_changed<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>) + 'static) -> Self;

    /// Runs when loading from a url (`SkiaModel3D::from_url`, `set_source`) starts, succeeds or
    /// fails.
    fn on_load_state<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>, LoadState3D) + 'static) -> Self;

    /// Starts with an image on a material (see `Model3DSet::set_material_image`).
    fn material_image(self, name: &str, image: Texture3D) -> Self;

    /// Runs when an animation played with `play_once` or `hold` ended, with its name.
    fn on_animation_ended<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>, &str) + 'static) -> Self;

    /// Runs when a tap lands on the scene's surface (not on empty space around it), with what it
    /// hit: the node, the material and the point.
    fn on_tapped_3d<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>, &ModelHit) + 'static) -> Self;
}

fn with_slot(mut build: Build<SkiaModel3D>, slot: Slot, sksl: String) -> Build<SkiaModel3D> {
    build.control_mut().shaders.set_slot(slot, Some(&sksl));
    build
}

impl Model3DBuild for Build<SkiaModel3D> {
    fn animation(mut self, name: impl Into<String>) -> Self {
        self.control_mut().start_animation = Some(name.into());
        self
    }

    fn playing(mut self, on: bool) -> Self {
        self.control_mut().player.playing = on;
        self
    }

    fn speed(mut self, speed: f32) -> Self {
        self.control_mut().player.speed = speed;
        self
    }

    fn crossfade_ms(mut self, ms: f32) -> Self {
        self.control_mut().player.fade = ms.max(0.0) / 1000.0;
        self
    }

    fn auto_rotate(mut self, degrees_per_second: f32) -> Self {
        self.control_mut().auto_rotate = degrees_per_second;
        self
    }

    fn view_angles(mut self, yaw: f32, pitch: f32) -> Self {
        let model = self.control_mut();
        (model.yaw, model.pitch) = (yaw, pitch);
        (model.home.0, model.home.1) = (yaw, pitch);
        model.reported_view = model.view();
        self
    }

    fn material_image(mut self, name: &str, image: Texture3D) -> Self {
        let model = self.control_mut();
        if let Some(i) = model.material_named(name) {
            model.materials[i].image = Some(image);
        }
        self
    }

    fn orthographic(mut self, half_span: f64) -> Self {
        assert!(half_span.is_finite() && half_span > 0.);
        self.control_mut().ortho = Some(half_span);
        self
    }
    fn fragment_shader(mut self, source: &'static str) -> Self {
        self.control_mut().fragment = Some(source);
        self
    }

    fn zoom(mut self, zoom: f32) -> Self {
        let model = self.control_mut();
        model.zoom = zoom.max(0.05);
        model.home.2 = model.zoom;
        model.reported_view = model.view();
        self
    }

    fn orbit(mut self, on: bool) -> Self {
        self.control_mut().orbit = on;
        self
    }

    fn look(mut self, look: Look) -> Self {
        self.control_mut().look = look;
        self
    }

    fn outline(mut self, width: f32, color: Color) -> Self {
        self.control_mut().outline = (width.max(0.0), color);
        self
    }

    fn antialias(mut self, on: bool) -> Self {
        self.control_mut().antialias = Some(on);
        self
    }

    fn camera(mut self, camera: Camera3D) -> Self {
        self.control_mut().app_camera = Some(camera);
        self
    }

    fn shadows(mut self, on: bool) -> Self {
        self.control_mut().shadows.on = on;
        self
    }

    fn lod(mut self, on: bool) -> Self {
        self.control_mut().lod = on;
        self
    }

    fn pixel_ratio(mut self, ratio: Option<f32>) -> Self {
        self.control_mut().pixel_ratio = ratio;
        self
    }

    fn ground_shadow(mut self, darkness: f32) -> Self {
        self.control_mut().shadows.ground = darkness.clamp(0.0, 1.0);
        self
    }

    fn shadow_softness(mut self, softness: f32) -> Self {
        self.control_mut().shadows.soft = softness.clamp(0.0, 1.0);
        self
    }

    fn shadow_samples(mut self, samples: u8) -> Self {
        self.control_mut().shadows.samples = Some(shadow_samples_of(samples));
        self
    }

    fn shadow_reach(mut self, distance: f32) -> Self {
        self.control_mut().shadows.reach = distance.max(0.0);
        self
    }

    fn tone_mapping(mut self, mapping: ToneMapping) -> Self {
        self.control_mut().tone.0 = mapping;
        self
    }

    fn exposure(mut self, exposure: f32) -> Self {
        self.control_mut().tone.1 = exposure.max(0.0);
        self
    }

    fn fog(mut self, fog: Fog) -> Self {
        self.control_mut().fog = fog;
        self
    }

    fn bloom(mut self, bloom: Bloom) -> Self {
        self.control_mut().bloom = Some(bloom);
        self
    }

    fn motion_blur(mut self, blur: MotionBlur) -> Self {
        self.control_mut().motion_blur = Some(blur);
        self
    }

    fn ambient_occlusion(mut self, ao: AmbientOcclusion) -> Self {
        self.control_mut().ambient_occlusion = Some(ao);
        self
    }

    fn light_shafts(mut self, shafts: LightShafts) -> Self {
        self.control_mut().light_shafts = Some(shafts);
        self
    }

    fn depth_of_field(mut self, dof: DepthOfField) -> Self {
        self.control_mut().depth_of_field = Some(dof);
        self
    }

    fn post_chain(mut self, chain: crate::PostChain3D) -> Self {
        self.control_mut().post_shader = None;
        self.control_mut().post_chain = Some(chain);
        self
    }

    fn post_shader(mut self, sksl: &str) -> Self {
        self.control_mut().post_chain = None;
        self.control_mut().post_shader = Some(sksl.into());
        self
    }

    fn mirror_floor(mut self, mirror: MirrorFloor) -> Self {
        self.control_mut().mirror_floor = Some(mirror);
        self
    }

    fn environment(mut self, environment: Environment) -> Self {
        self.control_mut().environment = Some(environment);
        self
    }

    fn particles(mut self, particles: Particles3D) -> Self {
        self.control_mut().set_particles(Some(particles));
        self
    }

    fn glow_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Glow, sksl.into())
    }

    fn color_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Color, sksl.into())
    }

    fn normal_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Normal, sksl.into())
    }

    fn movement_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Movement, sksl.into())
    }

    fn alpha_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Alpha, sksl.into())
    }

    fn shader_size(mut self, width: f32, height: f32) -> Self {
        self.control_mut().shaders.size = (width, height);
        self
    }

    fn lights(mut self, lights: &[Light]) -> Self {
        self.control_mut().shaders.set_lights(lights);
        self
    }

    fn app_lights(mut self, on: bool) -> Self {
        self.control_mut().app_lights = on.then_some(u64::MAX);
        self
    }

    fn shader_uniform(mut self, name: &str, values: &[f32]) -> Self {
        self.control_mut().shaders.set_uniform(name, values);
        self
    }

    fn shader_image(mut self, name: &str, image: Texture3D) -> Self {
        self.control_mut().shaders.set_image(name, Some(image));
        self
    }

    fn pinch_zoom(mut self, on: bool) -> Self {
        self.control_mut().pinch_zoom = on;
        self
    }

    fn min_zoom(mut self, zoom: f32) -> Self {
        self.control_mut().zoom_range.0 = zoom.max(0.05);
        self
    }

    fn max_zoom(mut self, zoom: f32) -> Self {
        self.control_mut().zoom_range.1 = zoom.max(0.05);
        self
    }

    fn reset_on_double_tap(mut self, on: bool) -> Self {
        self.control_mut().reset_on_double_tap = on;
        self
    }

    fn lock_pitch(mut self, on: bool) -> Self {
        self.control_mut().lock_pitch = on;
        self
    }

    fn fling(mut self, on: bool) -> Self {
        self.control_mut().fling = on;
        self
    }

    fn frame_margin(mut self, margin: f32) -> Self {
        self.control_mut().frame_margin = margin.max(0.0);
        self
    }

    fn frame_animations(mut self, names: &[&str]) -> Self {
        let model = self.control_mut();
        model.frame_animations = Some(names.iter().map(|n| (*n).to_owned()).collect());
        *model.framing.get_mut() = None;
        self
    }

    fn tilt_to_pointer(mut self, degrees: f32) -> Self {
        let model = self.control_mut();
        model.tilt_to_pointer = degrees.max(0.0);
        model.orbit &= degrees <= 0.0;
        self
    }

    fn on_view_changed<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.control_mut().on_view_changed = Some(Box::new(move |me, state, cx| f(me, downcast_state::<S>(state), cx)));
        self
    }

    fn on_load_state<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>, LoadState3D) + 'static) -> Self {
        let model = self.control_mut();
        model.on_load_state = Some(Box::new(move |me, state, cx, load| f(me, downcast_state::<S>(state), cx, load)));
        model.report_load = Some(|id, load, cx| {
            cx.postpone_before_draw::<S>(move |state, cx| {
                cx.with_control::<SkiaModel3D, _>(id, state, |me, state, cx| {
                    if let Some(mut handler) = me.control_mut().on_load_state.take() {
                        handler(me, state, cx, load);
                        me.control_mut().on_load_state.get_or_insert(handler);
                    }
                });
            });
        });
        self
    }

    fn on_animation_ended<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>, &str) + 'static) -> Self {
        self.control_mut().on_ended = Some(Box::new(move |me, state, cx, name| f(me, downcast_state::<S>(state), cx, name)));
        self
    }

    fn on_tapped_3d<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaModel3D>, &mut S, &mut Cx<'_>, &ModelHit) + 'static) -> Self {
        self.control_mut().on_tapped = Some(Box::new(move |me, state, cx, hit| f(me, downcast_state::<S>(state), cx, hit)));
        self
    }
}

/// Driving a `SkiaModel3D` from handlers (`cx.get_mut(handle)`), `use drawnui_add3d::prelude::*`.
pub trait Model3DSet {
    /// How it is drawn from now on (see `Model3DBuild::look`).
    fn set_look(&mut self, look: Look);

    /// An outline around every shape, `width` points (0 = none), from now on.
    fn set_outline(&mut self, width: f32, color: Color);

    /// Shadows on or off from now on (see `Model3DBuild::shadows`): for a graphics setting.
    fn set_shadows(&mut self, on: bool);

    /// How far from the camera the sun's shadows go from now on (see `Model3DBuild::shadow_reach`).
    fn set_shadow_reach(&mut self, distance: f32);

    /// Levels of detail on or off from now on (see `Model3DBuild::lod`).
    fn set_lod(&mut self, on: bool);

    /// The pixels per point the 3D frame is drawn at from now on (see `pixel_ratio`).
    fn set_pixel_ratio(&mut self, ratio: Option<f32>);

    /// The glow around bright parts from now on (`None` = none): see `Bloom`.
    fn set_bloom(&mut self, bloom: Option<Bloom>);

    /// Motion blur from now on (`None` = none): see `MotionBlur`.
    fn set_motion_blur(&mut self, blur: Option<MotionBlur>);

    /// Ambient occlusion from now on (`None` = none): see `AmbientOcclusion`.
    fn set_ambient_occlusion(&mut self, ao: Option<AmbientOcclusion>);

    /// Light shafts from now on (`None` = none): see `LightShafts`.
    fn set_light_shafts(&mut self, shafts: Option<LightShafts>);

    /// Depth of field from now on (`None` = none): see `DepthOfField`. Rack focus: call it each frame
    /// with the focus distance moving.
    fn set_depth_of_field(&mut self, dof: Option<DepthOfField>);

    /// The post shader from now on (`None` = none): see `post_shader`.
    fn set_post_shader(&mut self, sksl: Option<&str>);
    /// Replace custom post processing. None clears single shaders and chains.
    fn set_post_chain(&mut self, chain: Option<crate::PostChain3D>);

    /// The mirror floor from now on (`None` = none): see `MirrorFloor`.
    fn set_mirror_floor(&mut self, mirror: Option<MirrorFloor>);

    /// The environment from now on (`None` = the sky of the lights): see `Environment`.
    fn set_environment(&mut self, environment: Option<Environment>);

    /// Snow or rain over the scene (`None` = none): see `Particles3D`.
    fn set_particles(&mut self, particles: Option<Particles3D>);

    /// The app's camera from now on (see `Model3DBuild::camera`); `None` goes back to the framed view.
    fn set_camera(&mut self, camera: Option<Camera3D>);

    /// Loops the animation with this name, blending into it; false when the scene has none such.
    fn play(&mut self, name: &str) -> bool;

    /// Plays the animation with this name once, then blends back into the looping one that
    /// played before it (an attack, then idle again); `on_animation_ended` hears its end. With
    /// nothing looping before, it holds its last frame (a death). False when there is none such.
    fn play_once(&mut self, name: &str) -> bool;

    /// Plays the animation once and stays on its last frame; nothing goes back.
    fn hold(&mut self, name: &str) -> bool;
    /// Freeze main clip at seconds, clamped to clip range. Existing layers remain applied.
    fn pose_at(&mut self, name: &str, seconds: f32) -> bool;

    /// Loops another animation together with the main one (another object of the scene: a coin
    /// spinning while the boss attacks). False when the scene has none such.
    fn play_layer(&mut self, name: &str) -> bool;

    /// Stops an animation started with `play_layer`.
    fn stop_layer(&mut self, name: &str);

    /// Limits the layer playing this animation to these nodes (bones) and everything under them:
    /// a wing flap on the wings while the main animation walks. An empty list lifts the limit.
    /// Set before or while it plays. False when the scene has no such animation or a node is missing.
    fn set_layer_mask(&mut self, name: &str, nodes: &[&str]) -> bool;

    /// How much of the layer playing this animation shows over what plays below, 0 to 1 (1 = all).
    fn set_layer_weight(&mut self, name: &str, weight: f32) -> bool;

    /// Adds the layer playing this animation to what plays below: its change from its own first
    /// frame (a breath or a lean over any walk), as three.js' additive clips.
    fn set_layer_additive(&mut self, name: &str, additive: bool) -> bool;

    /// Stops or resumes all animations where they are.
    fn set_playing(&mut self, on: bool);

    /// Animation speed, 1 = as authored.
    fn set_speed(&mut self, speed: f32);

    /// The view's angles: around the vertical axis and tilt, degrees (a spin driven by the app).
    fn set_view_angles(&mut self, yaw: f32, pitch: f32);

    /// Turns the scene by itself, degrees per second (0 = still).
    fn set_auto_rotate(&mut self, degrees_per_second: f32);

    /// Shows or hides a node by name, with what hangs under it. False when there is none such.
    fn set_node_visible(&mut self, name: &str, visible: bool) -> bool;

    /// Moves a node by name: its own position, in its parent's units. It replaces what the file
    /// and the animations give it.
    fn set_node_translation(&mut self, name: &str, xyz: [f32; 3]) -> bool;

    /// Turns a node by name: rotations around x, y, z in degrees (applied in that order).
    fn set_node_rotation(&mut self, name: &str, degrees: [f32; 3]) -> bool;
    /// Turns a node by name with a quaternion `[x, y, z, w]` (a turn worked out in code, such as
    /// a physics step).
    fn set_node_rotation_quat(&mut self, name: &str, xyzw: [f32; 4]) -> bool;

    /// Scales a node by name.
    fn set_node_scale(&mut self, name: &str, xyz: [f32; 3]) -> bool;

    /// Gives a node back what the file and the animations say: position, turn, scale, shown.
    fn reset_node(&mut self, name: &str) -> bool;

    /// Recolors a material by name (a part of the model: skin, armor); `None` = the file's color.
    /// A texture is tinted by it. False when there is none such.
    fn set_material_color(&mut self, name: &str, color: Option<Color>) -> bool;

    /// Shows or hides every surface with this material. False when there is none such.
    fn set_material_visible(&mut self, name: &str, visible: bool) -> bool;

    /// How matte a material is, glTF roughness: 1 = no shine, lower = a brighter, tighter highlight
    /// (0.4 for leather); `None` = the file's. False when there is no such material.
    fn set_material_roughness(&mut self, name: &str, roughness: Option<f32>) -> bool;

    /// A clear lacquer over a material (glTF KHR_materials_clearcoat): `Some((strength, roughness))`,
    /// strength 0 to 1 (1 = a full coat that mirrors as glass, 4% head-on, more at grazing angles),
    /// roughness 0 (mirror) to 1; the coat sits over the color, metal and maps. `None` = the file's.
    /// Lit look only. False when there is no such material.
    fn set_material_clearcoat(&mut self, name: &str, coat: Option<(f32, f32)>) -> bool;

    /// Brushed metal (glTF KHR_materials_anisotropy): `Some((strength, rotation))`, strength 0 to 1
    /// (1 = highlights and reflections drawn out across the brushing), rotation in radians from the
    /// model's tangents. Models without tangents brush along the texture's u, and surfaces with no
    /// texture coordinates around the up axis (a turned case's rings). `None` = the file's.
    /// Lit look only. False when there is no such material.
    fn set_material_anisotropy(&mut self, name: &str, anisotropy: Option<(f32, f32)>) -> bool;

    /// Glass and other clear materials (glTF KHR_materials_transmission, ior, volume):
    /// `Some((amount, ior, thickness))`, amount 0 to 1 (1 = clear, tinted by the material's color),
    /// ior 1.5 for glass and 1.77 for sapphire, thickness in scene units (0 = no bend; a watch
    /// crystal a few tenths of a millimeter in its own units). What is behind shows through, bent
    /// where the surface curves and blurred as it is rough; the glass mirrors on top. Drawn with the
    /// blended surfaces. `None` = the file's. Lit look only. False when there is no such material.
    fn set_material_transmission(&mut self, name: &str, transmission: Option<(f32, f32, f32)>) -> bool;

    /// Puts an image on a material (a skin, a label, a photo, a pattern), in place of the file's
    /// own; `None` = the file's again. The image is multiplied by the material's color: a white
    /// material (or `set_material_color(name, Some(Color::WHITE))`) shows it as it is. False when
    /// there is no such material.
    fn set_material_image(&mut self, name: &str, image: Option<Texture3D>) -> bool;

    /// Smooth edges on or off for this control only (see `Model3DBuild::antialias`).
    fn set_antialias(&mut self, on: bool);

    /// See `Model3DBuild::glow_shader`; `None` = no glow, the plain shader.
    fn set_glow_shader(&mut self, sksl: Option<&str>);

    /// See `Model3DBuild::color_shader`; `None` = the material's color again.
    fn set_color_shader(&mut self, sksl: Option<&str>);

    /// See `Model3DBuild::normal_shader`; `None` = the mesh's normals again.
    fn set_normal_shader(&mut self, sksl: Option<&str>);

    /// See `Model3DBuild::movement_shader`; `None` = the vertices where they are.
    fn set_movement_shader(&mut self, sksl: Option<&str>);

    /// See `Model3DBuild::alpha_shader`; `None` = the material's opacity again.
    fn set_alpha_shader(&mut self, sksl: Option<&str>);

    /// A slot for one material only, over the model's (`set_glow_shader`); `None` = the model's
    /// slot again. False when there is no such material.
    fn set_material_glow_shader(&mut self, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_color_shader(&mut self, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_normal_shader(&mut self, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_movement_shader(&mut self, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_alpha_shader(&mut self, material: &str, sksl: Option<&str>) -> bool;

    /// See `Model3DBuild::shader_size`.
    fn set_shader_size(&mut self, width: f32, height: f32);

    /// See `Model3DBuild::lights`; an empty list = the look's own light again. Moving a light =
    /// setting the list again.
    fn set_lights(&mut self, lights: &[Light]);

    /// See `Model3DBuild::shader_uniform` (DrawnUI SetUniform).
    fn set_shader_uniform(&mut self, name: &str, values: &[f32]);

    /// See `Model3DBuild::shader_image`; `None` = no image for that child.
    fn set_shader_image(&mut self, name: &str, image: Option<Texture3D>);

    /// Distance to the model: 1 = it fits, less = closer. Becomes the home zoom.
    fn set_zoom(&mut self, zoom: f32);
    /// Change orthographic half-span. None restores perspective framing.
    fn set_orthographic(&mut self, half_span: Option<f64>);
    /// Set u_params for custom fragment stage.
    fn set_fragment_params(&mut self, values: [f32; 4]);
    /// World transform applied after animation, in column-major order.
    fn set_model_matrix(&mut self, matrix: [f32; 16]);

    /// Glides (300 ms) back to the home view: the angles and zoom the app set last.
    fn reset_view(&mut self);

    fn set_pinch_zoom(&mut self, on: bool);
    fn set_min_zoom(&mut self, zoom: f32);
    fn set_max_zoom(&mut self, zoom: f32);
    fn set_reset_on_double_tap(&mut self, on: bool);
    fn set_lock_pitch(&mut self, on: bool);
    /// See `Model3DBuild::fling`; off stops a fling under way.
    fn set_fling(&mut self, on: bool);
    /// See `Model3DBuild::frame_margin`.
    fn set_frame_margin(&mut self, margin: f32);
    /// See `Model3DBuild::frame_animations`; `None` keeps every animation in frame.
    fn set_frame_animations(&mut self, names: Option<&[&str]>);

    /// Loads the model from a url instead (see `SkiaModel3D::from_url`).
    fn set_source(&mut self, url: &str);
}

fn set_slot(me: &mut Mut<'_, SkiaModel3D>, slot: Slot, sksl: Option<&str>) {
    me.control_mut().shaders.set_slot(slot, sksl);
    // APPLY: the frame loop starts or stops with `iTime`.
    redraw(me, Dirty::DRAW_APPLY);
}

fn set_material_slot(me: &mut Mut<'_, SkiaModel3D>, material: &str, slot: Slot, sksl: Option<&str>) -> bool {
    let model = me.control_mut();
    let Some(i) = model.material_named(material) else { return false };
    model.materials[i].shaders.0[slot as usize] = sksl.map(Rc::from);
    model.shaders.changed();
    redraw(me, Dirty::DRAW_APPLY);
    true
}

impl Model3DSet for Mut<'_, SkiaModel3D> {
    fn set_look(&mut self, look: Look) {
        self.control_mut().look = look;
        redraw(self, Dirty::DRAW);
    }

    fn set_outline(&mut self, width: f32, color: Color) {
        self.control_mut().outline = (width.max(0.0), color);
        redraw(self, Dirty::DRAW);
    }

    fn set_shadows(&mut self, on: bool) {
        self.control_mut().shadows.on = on;
        redraw(self, Dirty::DRAW);
    }

    fn set_shadow_reach(&mut self, distance: f32) {
        self.control_mut().shadows.reach = distance.max(0.0);
        redraw(self, Dirty::DRAW);
    }

    fn set_lod(&mut self, on: bool) {
        self.control_mut().lod = on;
        redraw(self, Dirty::DRAW);
    }

    fn set_pixel_ratio(&mut self, ratio: Option<f32>) {
        self.control_mut().pixel_ratio = ratio;
        redraw(self, Dirty::DRAW);
    }

    fn set_bloom(&mut self, bloom: Option<Bloom>) {
        self.control_mut().bloom = bloom;
        redraw(self, Dirty::DRAW);
    }

    fn set_motion_blur(&mut self, blur: Option<MotionBlur>) {
        self.control_mut().motion_blur = blur;
        redraw(self, Dirty::DRAW);
    }

    fn set_ambient_occlusion(&mut self, ao: Option<AmbientOcclusion>) {
        self.control_mut().ambient_occlusion = ao;
        redraw(self, Dirty::DRAW);
    }

    fn set_light_shafts(&mut self, shafts: Option<LightShafts>) {
        self.control_mut().light_shafts = shafts;
        redraw(self, Dirty::DRAW);
    }

    fn set_depth_of_field(&mut self, dof: Option<DepthOfField>) {
        self.control_mut().depth_of_field = dof;
        redraw(self, Dirty::DRAW);
    }

    fn set_post_chain(&mut self, chain: Option<crate::PostChain3D>) {
        let control = self.control_mut();
        if control.post_shader.take().is_some() || control.post_chain != chain {
            self.control_mut().post_chain = chain;
            redraw(self, Dirty::DRAW);
        }
    }

    fn set_post_shader(&mut self, sksl: Option<&str>) {
        self.control_mut().post_chain = None;
        self.control_mut().post_shader = sksl.map(Into::into);
        redraw(self, Dirty::DRAW);
    }

    fn set_mirror_floor(&mut self, mirror: Option<MirrorFloor>) {
        self.control_mut().mirror_floor = mirror;
        redraw(self, Dirty::DRAW);
    }

    fn set_environment(&mut self, environment: Option<Environment>) {
        let me = self.control_mut();
        me.environment = environment;
        // One read between frames (the browser) asks for idle time from `arrange`.
        let mut dirty = Dirty::DRAW;
        if me.environment.as_ref().is_some_and(|e| e.image.stepping()) {
            dirty |= Dirty::MEASURE;
        }
        redraw(self, dirty);
    }

    fn set_particles(&mut self, particles: Option<Particles3D>) {
        self.control_mut().set_particles(particles);
        // APPLY: the frame loop starts or stops with their fall.
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn set_camera(&mut self, camera: Option<Camera3D>) {
        let model = self.control_mut();
        if model.app_camera != camera {
            if camera.is_some() {
                // A fling or glide under way stops: the framed view is where it was when it comes back.
                (model.fling_speed, model.glide) = ((0.0, 0.0), None);
            }
            model.app_camera = camera;
            redraw(self, Dirty::DRAW);
        }
    }

    fn play(&mut self, name: &str) -> bool {
        with_animation(self, name, Player::play)
    }

    fn play_once(&mut self, name: &str) -> bool {
        with_animation(self, name, Player::play_once)
    }

    fn hold(&mut self, name: &str) -> bool {
        with_animation(self, name, Player::hold)
    }

    fn pose_at(&mut self, name: &str, seconds: f32) -> bool {
        seconds.is_finite() && with_animation(self, name, |p,a| p.pose_at(a, seconds))
    }

    fn play_layer(&mut self, name: &str) -> bool {
        with_animation(self, name, Player::add_layer)
    }

    fn stop_layer(&mut self, name: &str) {
        with_animation(self, name, Player::remove_layer);
    }

    fn set_layer_mask(&mut self, name: &str, nodes: &[&str]) -> bool {
        let model = self.control_mut();
        let Some(scene) = model.scene.clone() else { return false };
        let Some(found) = nodes.iter().map(|n| model.node_named(n)).collect::<Option<Vec<usize>>>() else { return false };
        let mask = (!found.is_empty()).then(|| scene.hidden_by(|n| found.contains(&n)));
        with_animation(self, name, |p, a| p.mix(a).mask = mask)
    }

    fn set_layer_weight(&mut self, name: &str, weight: f32) -> bool {
        with_animation(self, name, |p, a| p.mix(a).weight = weight)
    }

    fn set_layer_additive(&mut self, name: &str, additive: bool) -> bool {
        with_animation(self, name, |p, a| p.mix(a).additive = additive)
    }

    fn set_playing(&mut self, on: bool) {
        self.control_mut().player.playing = on;
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn set_speed(&mut self, speed: f32) {
        self.control_mut().player.speed = speed;
    }

    fn set_view_angles(&mut self, yaw: f32, pitch: f32) {
        let model = self.control_mut();
        (model.yaw, model.pitch) = (yaw, pitch);
        (model.home.0, model.home.1) = (yaw, pitch);
        model.glide = None;
        // APPLY: a view-changed handler hears it.
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn set_auto_rotate(&mut self, degrees_per_second: f32) {
        self.control_mut().auto_rotate = degrees_per_second;
        redraw(self, Dirty::APPLY);
    }

    fn set_node_visible(&mut self, name: &str, visible: bool) -> bool {
        with_node(self, name, |n| n.hidden = !visible)
    }

    fn set_node_translation(&mut self, name: &str, xyz: [f32; 3]) -> bool {
        with_node(self, name, |n| n.translation = Some(Vec3::from(xyz)))
    }

    fn set_node_rotation(&mut self, name: &str, degrees: [f32; 3]) -> bool {
        let [x, y, z] = degrees.map(f32::to_radians);
        with_node(self, name, |n| n.rotation = Some(Quat::from_euler(glam::EulerRot::XYZ, x, y, z)))
    }

    fn set_node_rotation_quat(&mut self, name: &str, xyzw: [f32; 4]) -> bool {
        with_node(self, name, |n| n.rotation = Some(Quat::from_array(xyzw).normalize()))
    }

    fn set_node_scale(&mut self, name: &str, xyz: [f32; 3]) -> bool {
        with_node(self, name, |n| n.scale = Some(Vec3::from(xyz)))
    }

    fn reset_node(&mut self, name: &str) -> bool {
        with_node(self, name, |n| *n = NodeOverride::default())
    }

    fn set_material_color(&mut self, name: &str, color: Option<Color>) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].color = color.map(linear);
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_visible(&mut self, name: &str, visible: bool) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].hidden = !visible;
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_roughness(&mut self, name: &str, roughness: Option<f32>) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].roughness = roughness.map(|r| r.clamp(0.0, 1.0));
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_clearcoat(&mut self, name: &str, coat: Option<(f32, f32)>) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].clearcoat = coat.map(|(s, r)| [s.clamp(0.0, 1.0), r.clamp(0.0, 1.0)]);
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_anisotropy(&mut self, name: &str, anisotropy: Option<(f32, f32)>) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].anisotropy = anisotropy.map(|(s, r)| [s.clamp(0.0, 1.0), r]);
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_transmission(&mut self, name: &str, transmission: Option<(f32, f32, f32)>) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].transmission = transmission.map(|(a, ior, t)| [a.clamp(0.0, 1.0), ior.max(1.0), t.max(0.0)]);
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_image(&mut self, name: &str, image: Option<Texture3D>) -> bool {
        let model = self.control_mut();
        let Some(i) = model.material_named(name) else { return false };
        model.materials[i].image = image;
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_antialias(&mut self, on: bool) {
        self.control_mut().antialias = Some(on);
        redraw(self, Dirty::DRAW);
    }

    fn set_glow_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Glow, sksl)
    }

    fn set_color_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Color, sksl)
    }

    fn set_normal_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Normal, sksl)
    }

    fn set_movement_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Movement, sksl)
    }

    fn set_alpha_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Alpha, sksl)
    }

    fn set_material_glow_shader(&mut self, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, material, Slot::Glow, sksl)
    }

    fn set_material_color_shader(&mut self, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, material, Slot::Color, sksl)
    }

    fn set_material_normal_shader(&mut self, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, material, Slot::Normal, sksl)
    }

    fn set_material_movement_shader(&mut self, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, material, Slot::Movement, sksl)
    }

    fn set_material_alpha_shader(&mut self, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, material, Slot::Alpha, sksl)
    }

    fn set_shader_size(&mut self, width: f32, height: f32) {
        self.control_mut().shaders.size = (width, height);
        redraw(self, Dirty::DRAW);
    }

    fn set_lights(&mut self, lights: &[Light]) {
        self.control_mut().shaders.set_lights(lights);
        redraw(self, Dirty::DRAW);
    }

    fn set_shader_uniform(&mut self, name: &str, values: &[f32]) {
        self.control_mut().shaders.set_uniform(name, values);
        redraw(self, Dirty::DRAW);
    }

    fn set_shader_image(&mut self, name: &str, image: Option<Texture3D>) {
        self.control_mut().shaders.set_image(name, image);
        redraw(self, Dirty::DRAW);
    }

    fn set_orthographic(&mut self, half_span: Option<f64>) {
        assert!(half_span.is_none_or(|v| v.is_finite() && v > 0.));
        self.control_mut().ortho = half_span;
        self.mark(Dirty::DRAW_APPLY);
    }
    fn set_fragment_params(&mut self, values: [f32; 4]) {
        self.control_mut().params = values;
        self.mark(Dirty::DRAW);
    }
    fn set_model_matrix(&mut self, matrix: [f32; 16]) {
        self.control_mut().transform = Some(Mat4::from_cols_array(&matrix));
        self.mark(Dirty::DRAW);
    }

    fn set_zoom(&mut self, zoom: f32) {
        let model = self.control_mut();
        model.zoom = zoom.max(0.05);
        model.home.2 = model.zoom;
        model.glide = None;
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn reset_view(&mut self) {
        self.control_mut().start_glide();
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn set_pinch_zoom(&mut self, on: bool) {
        self.control_mut().pinch_zoom = on;
    }

    fn set_min_zoom(&mut self, zoom: f32) {
        self.control_mut().zoom_range.0 = zoom.max(0.05);
    }

    fn set_max_zoom(&mut self, zoom: f32) {
        self.control_mut().zoom_range.1 = zoom.max(0.05);
    }

    fn set_reset_on_double_tap(&mut self, on: bool) {
        self.control_mut().reset_on_double_tap = on;
    }

    fn set_lock_pitch(&mut self, on: bool) {
        self.control_mut().lock_pitch = on;
    }

    fn set_fling(&mut self, on: bool) {
        let model = self.control_mut();
        model.fling = on;
        if !on {
            model.fling_speed = (0.0, 0.0);
        }
    }

    fn set_frame_margin(&mut self, margin: f32) {
        self.control_mut().frame_margin = margin.max(0.0);
    }

    fn set_frame_animations(&mut self, names: Option<&[&str]>) {
        let model = self.control_mut();
        model.frame_animations = names.map(|n| n.iter().map(|n| (*n).to_owned()).collect());
        *model.framing.get_mut() = None;
    }

    fn set_source(&mut self, url: &str) {
        let model = self.control_mut();
        model.source = Some(url.to_owned());
        model.load_state = LoadState3D::Loading;
        redraw(self, Dirty::DRAW_APPLY);
    }
}

fn with_animation(me: &mut Mut<'_, SkiaModel3D>, name: &str, f: impl FnOnce(&mut Player, usize)) -> bool {
    let model = me.control_mut();
    let Some(animation) = model.animation_named(name) else { return false };
    f(&mut model.player, animation);
    redraw(me, Dirty::DRAW_APPLY);
    true
}

fn with_node(me: &mut Mut<'_, SkiaModel3D>, name: &str, f: impl FnOnce(&mut NodeOverride)) -> bool {
    let model = me.control_mut();
    let Some(i) = model.node_named(name) else { return false };
    f(&mut model.nodes[i]);
    redraw(me, Dirty::DRAW);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAGON: &[u8] = include_bytes!("../../examples/model3d/assets/dragon.glb");

    #[test]
    fn a_skinned_glb_loads_with_its_animations_and_moves_over_time() {
        let scene = Scene::load(DRAGON).expect("loads");
        assert_eq!(scene.animations.len(), 8);
        assert!(scene.animations.iter().any(|a| a.name == "CharacterArmature|Punch"));
        assert_eq!(scene.skins.len(), 1);
        let vertices: usize = scene.meshes.iter().flatten().map(|p| p.positions.len()).sum();
        assert_eq!(vertices, 4350);
        let (lo, hi) = scene.bounds;
        assert!((hi - lo).min_element() > 0.0, "a real box: {lo} {hi}");
        let punch = scene.animations.iter().position(|a| a.name == "CharacterArmature|Punch");
        let (a, b) = (scene.pose(punch, 0.0), scene.pose(punch, 0.4));
        assert!(a.iter().zip(&b).any(|(x, y)| !x.abs_diff_eq(*y, 1e-4)), "the bones move");
    }

    #[test]
    fn layers_take_a_mask_a_weight_and_additive_by_name() {
        use drawnui::prelude::*;
        use drawnui::testing::Headless;
        #[derive(Default)]
        struct App {
            dragon: Handle<SkiaModel3D>,
        }
        let ui = Ui::new(App::default(), |app: &mut App| SkiaModel3D::new(DRAGON).width_request(80).height_request(80).assign(&mut app.dragon));
        let mut host = Headless::new(ui, 100, 100, 1.0);
        // The dragon loops its first animation: a few frames, not settle().
        for _ in 0..3 {
            host.frame();
        }
        let h = host.ui.state.dragon;
        let mut cx = host.ui.tree.cx();
        let mut me = cx.get_mut(h).expect("there");
        let punch = "CharacterArmature|Punch";
        assert!(me.play_layer(punch));
        assert!(me.set_layer_mask(punch, &["UpperArm.R", "UpperArm.L"]));
        assert!(!me.set_layer_mask(punch, &["UpperArm.R", "no such bone"]), "a missing bone says so");
        assert!(!me.set_layer_mask("no such animation", &["UpperArm.R"]));
        assert!(me.set_layer_weight(punch, 0.5));
        assert!(me.set_layer_additive(punch, true));
        assert!(me.set_layer_mask(punch, &[]), "an empty list lifts the mask");
        let model = me.control_mut();
        let mask = model.player.mix(model.animation_named(punch).unwrap());
        assert!(mask.mask.is_none() && mask.weight == 0.5 && mask.additive);
    }

    #[test]
    fn a_model_on_app_lights_follows_cx_set_lights_and_an_other_does_not() {
        use drawnui::prelude::*;
        use drawnui::testing::Headless;
        #[derive(Default)]
        struct App {
            follows: Handle<SkiaModel3D>,
            own: Handle<SkiaModel3D>,
        }
        let ball = Model3D::new().part("ball", Mesh3D::sphere(0.5), Color::WHITE);
        let ui = Ui::new(App::default(), move |app: &mut App| {
            SkiaLayout::row().children((
                SkiaModel3D::from_model(&ball).app_lights(true).width_request(50).height_request(50).assign(&mut app.follows),
                SkiaModel3D::from_model(&ball).width_request(50).height_request(50).assign(&mut app.own),
            ))
        });
        let mut host = Headless::new(ui, 120, 60, 1.0);
        host.settle();
        let (follows, own) = (host.ui.state.follows, host.ui.state.own);
        let lit = |host: &mut Headless<App>, h: Handle<SkiaModel3D>| host.ui.tree.cx().get_mut(h).expect("there").control_mut().shaders.lit();
        assert!(!lit(&mut host, follows), "no app lights yet: the look's own light");
        let sun = Light::Directional { direction: [0.0, 1.0, -1.0], color: Color::WHITE, intensity: 1.0 };
        host.ui.tree.cx().set_lights(&[sun]);
        assert!(lit(&mut host, follows), "takes the app's lights");
        assert!(!lit(&mut host, own), "a model without app_lights keeps its own");
        host.ui.tree.cx().set_lights(&[]);
        assert!(!lit(&mut host, follows), "no lights again: the look's own light");
    }

    #[test]
    fn the_app_level_smooths_every_control_that_does_not_choose_its_own() {
        assert_eq!(antialias_level(), Antialias3D::X4, "4x by default");
        assert_eq!(antialias_samples(None, false), 4);
        set_antialias(Antialias3D::X2);
        assert_eq!(antialias_samples(None, false), 2);
        set_antialias(Antialias3D::Off);
        assert_eq!(antialias_samples(None, false), 0);
        assert_eq!(antialias_samples(Some(true), false), 4, "a control's own choice wins");
        set_antialias(Antialias3D::X4);
        assert_eq!(antialias_samples(Some(false), false), 0);
        // In HDR at most the HDR level (4 on desktops by default, 2 on phones).
        assert_eq!(antialias_samples(None, true), HDR_ANTIALIAS_DEFAULT.samples());
        set_hdr_antialias(Antialias3D::X2);
        assert_eq!(antialias_samples(Some(true), true), 2);
        assert_eq!(antialias_samples(Some(true), false), 4, "only in HDR");
        set_hdr_antialias(HDR_ANTIALIAS_DEFAULT);
    }

    #[test]
    fn a_broken_file_reports_why() {
        let Err(why) = Scene::load(b"not a model") else { panic!("loaded garbage") };
        assert!(!why.is_empty());
    }

    #[test]
    fn smooth_edges_take_the_level_asked_for_or_the_most_the_device_has() {
        assert_eq!(render::msaa_level(4, 16), 4);
        assert_eq!(render::msaa_level(4, 4), 4);
        assert_eq!(render::msaa_level(4, 2), 2, "a device with 2 gives 2 where 4 was asked");
        assert_eq!(render::msaa_level(2, 16), 2, "and never more than was asked");
        assert_eq!(render::msaa_level(0, 16), 0, "off stays off on any device");
        assert_eq!(render::msaa_level(4, 1), 0, "one sample is no smoothing: the plain path");
        assert_eq!(render::msaa_level(4, 0), 0);
    }

    #[test]
    fn the_same_bytes_are_read_once() {
        let (a, b) = (scene::shared(DRAGON).unwrap(), scene::shared(DRAGON).unwrap());
        assert!(Rc::ptr_eq(&a, &b));
    }
}

#[cfg(test)]
mod shadow_samples_tests {
    #[test]
    fn samples_take_the_nearest_filter_and_the_platform_default() {
        let got: Vec<u8> = [0, 1, 2, 3, 4, 6, 7, 9, 12, 13, 16, 255].map(super::shadow_samples_of).to_vec();
        assert_eq!(got, [1, 1, 1, 4, 4, 4, 9, 9, 9, 16, 16, 16]);
        assert_eq!([1, 4, 9, 16].map(|n| super::render::shadow_grid(Some(n))), [1, 2, 3, 4]);
        // None set: the released defaults (Model / Scene 16, 4 on Android, iPhone, iPad and Mac). Views without their own
        // follow `set_shadow_samples`; the same value again changes nothing (one test: the value is
        // app-wide).
        let platform = if cfg!(any(target_os = "android", target_vendor = "apple")) { 2 } else { 4 };
        assert_eq!((super::shadow_samples(), super::render::shadow_grid(None)), (None, platform));
        super::set_shadow_samples(Some(9));
        super::set_shadow_samples(Some(9));
        assert_eq!((super::shadow_samples(), super::render::shadow_grid(None), super::render::shadow_grid(Some(16))), (Some(9), 3, 4));
        super::set_shadow_samples(Some(5));
        assert_eq!((super::shadow_samples(), super::render::shadow_grid(None)), (Some(4), 2));
        super::set_shadow_samples(None);
        assert_eq!((super::shadow_samples(), super::render::shadow_grid(None)), (None, platform));
        // World3D follows the app-wide value until it sets its own.
        assert_eq!(super::world::World3D::new(super::world::Camera3D::perspective(60., 0.1, 100.)).shadow_samples, None);
        // The grid is built into the programs (a define, its loops unrolled), never a uniform.
        assert!(!include_str!("../shaders/shadow.glsl").contains("u_shadow_grid"));
        assert!(!include_str!("world/standard.frag").contains("shadowGrid"));
        // Model and Scene: each grid its own program variant; no shadow maps, no grid.
        assert_eq!(super::render::shadow_variant(0, 3), 0);
        let variants = [1, 2, 3, 4].map(|g| super::render::shadow_variant(1, g));
        assert_eq!(variants, [0x01, 0x11, 0x21, 0x31]);
        // World3D: the default 2 x 2 is the standard text itself; the others their own texts.
        {
            let fs: &'static str = include_str!("world/standard.frag");
            assert!(std::ptr::eq(super::world::gpu::variant(fs, 2, 0), fs));
            for g in [1u8, 3, 4] {
                let t = super::world::gpu::variant(fs, g, 0);
                assert!(t.contains(&format!("#define WORLD_SHADOW_GRID_{g}\n")), "grid {g}");
                assert!(std::ptr::eq(t, super::world::gpu::variant(fs, g, 0)), "made once");
            }
        }
    }
}
