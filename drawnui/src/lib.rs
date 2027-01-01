//! DrawnUI for Rust: a Skia-drawn UI engine. A tree of controls is measured, arranged and painted
//! each frame; hosts supply the window or canvas, the GPU surface, input and assets.

pub use skia_safe as skia;

/// The version of this crate (an app's "about" line).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

mod animated_frames;
mod animators;
mod assets;
mod bakes;
mod control;
pub mod effects;
pub mod controls;
pub mod lights;
mod fiddle;
mod fonts;
mod gestures;
mod gpu;
mod images;
mod keyboard;
mod layout;
mod lottie;
mod paint;
mod popups;
mod shaping;
pub mod testing;
mod tree;
mod types;
mod ui;
#[cfg(test)]
mod leak_tests;
mod waker;

pub use animated_frames::{FramePlayer, FramesBuild, FramesSet};
pub use animators::{AnimationId, Easing, FrameFn, FrameTick, ValueAnimator, easing};
pub use bakes::BakeRequest;
pub use control::{Control, FRAME_BUDGET_MS, GestureCx, Handled, Has, IdleGpu, IdleGpuCx, LayoutCx, PaintCx};
pub use fiddle::{EMIT_MAX_BYTES, Fiddle, FiddleError, FiddleQuery, LOAD_MAX_BYTES, LOADS_MAX};
pub use fonts::Fonts;
pub use serde_json;
pub use gestures::{ContextMenuSource, Gesture, GestureKind, LONG_PRESS_MS, Manipulation, MouseButton, TouchEffect, VelocityAccumulator};
pub use gpu::{GlLoad, GlTarget, GlTicket, GlWorker, Gpu, GpuApi, VulkanHandles};
pub use images::{Frames, ImageRequest, Images};
pub use keyboard::{Cursor, InputKey, KEY_CODES, KeyEvent, KeyKind, Keyboard, Modifiers, key_name};
pub use popups::{PopupAnchor, PopupId, PopupWindowOptions, PopupWindowRequest, TooltipPlacement, place_popup, place_popup_beside, place_tooltip};
pub use tree::{Base, Build, Container, ControlId, ControlProps, Cx, Detached, Handle, IntoChildren, Mut, Tree, downcast_state, modal_registered};
pub use ui::{ACCESSIBILITY_INTERVAL_MS, AccessibilityNode, AccessibilityTextLine, AccessibilityValue, Aria, ContextMenu, FrameStats, HistoryOp, Screenshot};
pub use types::{
    CacheType, CornerRadius, Dirty, GesturesMode, GpuBackend, GradientType, IntoProp, LayoutOptions, LockTouch, RenderingModeType, SkiaGradient, SkiaShadow,
    Thickness,
};
pub use ui::{SystemTheme, TooltipStyle, Ui, multi_tap_gap_ms_default, set_multi_tap_gap_ms_default};
pub use waker::Waker;

/// Everything an app needs: `use drawnui::prelude::*;`
pub mod prelude {
    pub use crate::lights::{LIGHT_SHADOW_SKSL, LIGHTS_SKSL, Light, ShaderLights};
    pub use crate::controls::backdrop::{BackdropBuild, BackdropSet, SkiaBackdrop};
    pub use crate::controls::shader_carousel::{CarouselTransition, ShaderCarouselBuild, ShaderCarouselSet, SkiaShaderCarousel};
    pub use crate::controls::button::{ButtonBuild, ButtonLook, ButtonSet, SkiaButton, SkiaTouchAnimation};
    pub use crate::paint::{CompositeRecord, MAX_COMPOSITE_AREAS, MAX_COMPOSITE_SHARE};
    pub use crate::effects::{
        CachedTexture, MultiRippleWithTouchEffect, SkiaEffect, SkiaShaderEffect, UseBackground, Uniforms,
        register_shader_source,
    };
    #[cfg(feature = "svg")]
    pub use crate::controls::checkbox::{CheckboxBuild, CheckboxSet, SkiaCheckbox};
    pub use crate::controls::control_style::PrebuiltControlStyle;
    pub use crate::controls::progress::{ProgressBuild, ProgressLook, ProgressSet, SkiaProgress};
    pub use crate::controls::radio_button::{RadioBuild, RadioSet, SkiaRadioButton};
    pub use crate::controls::slider::{RangeZone, SkiaSlider, SliderBuild, SliderLook, SliderSet};
    pub use crate::controls::switch::SkiaSwitch;
    pub use crate::controls::toggle::{SkiaToggle, ToggleBuild, ToggleSet};
    pub use crate::controls::gif::{GifBuild, GifSet, SkiaGif};
    pub use crate::controls::game::{DrawnGame, InBackground};
    pub use crate::controls::lottie::{LottieBuild, LottieSet, SkiaLottie};
    pub use crate::controls::rescaling_layout::{RescalingBuild, RescalingLayout, RescalingSet};
    pub use crate::controls::image::{
        DrawImageAlignment, FilterQuality, ImageBuild, ImageSet, SkiaImage, SkiaImageEffect, SkiaImageTiles, TilesBuild,
        TilesSet, TransformAspect,
    };
    pub use crate::controls::label::{
        AutoSizeType, FontAttributes, LabelBuild, LabelSet, LineBreakMode, SkiaLabel, TextAlignment, TextTransform,
    };
    pub use crate::controls::label_fps::SkiaLabelFps;
    pub use crate::controls::rich_label::{RichLabelBuild, RichLabelSet, SkiaRichLabel};
    pub use crate::controls::editor::{EditorBuild, EditorLook, EditorSet, KeyboardType, ReturnType, SkiaEditor};
    pub use crate::controls::text_span::{IntoSpans, TextSpan};
    pub use crate::controls::layout::{
        DecoratedGridBuild, DecoratedGridSet, GridLength, LayoutBuild, LayoutSet, LayoutType, MeasureBudget,
        MeasuringStrategy, RecyclingTemplate, SkiaDecoratedGrid, SkiaGrid, SkiaLayer, SkiaLayout, SkiaMasonry, SkiaRow,
        SkiaStack, SkiaWrap,
    };
    pub use crate::controls::scroll::{
        RelativePositionType, ScrollBarVisibility, ScrollBuild, ScrollOrientation, ScrollSet, SkiaScroll, SnapToChildrenType,
    };
    pub use crate::controls::scroll_bar::{ScrollBarBuild, ScrollBarDock, ScrollBarSet, SkiaScrollBar};
    pub use crate::controls::carousel::{CarouselBuild, CarouselSet, SkiaCarousel};
    pub use crate::controls::drawer::{DrawerBuild, DrawerDirection, DrawerSet, SkiaDrawer};
    pub use crate::controls::snapping_layout::{SnappingBuild, SnappingSet};
    pub use crate::controls::shape::{BevelType, ShapeBuild, ShapeSet, ShapeType, SkiaBevel, SkiaShape};
    pub use crate::controls::shell::{
        ModalOptions, NavigationSource, PopupOptions, ShellArguments, ShellBuild, ShellNavBarInfo, ShellNavigatedArgs, ShellNavigatingArgs, ShellTabBarInfo,
        ShellDefaults, ShellSet, SkiaShell, build_route, split_route,
    };
    pub use crate::controls::sprite::{SkiaSprite, SkiaSpriteSet, SpriteBuild, SpriteSet, SpriteSetBuild, SpriteSetSet};
    #[cfg(feature = "svg")]
    pub use crate::controls::svg::{SkiaSvg, SvgBuild, SvgSet};
    pub use crate::skia::{BlendMode, Color, PaintCap, Point, Rect, Size, TileMode};
    pub use crate::{
        AccessibilityNode, AnimationId, Aria, Build, CacheType, Fiddle, FiddleQuery, FramesBuild, FramesSet, Container, ContextMenu, ContextMenuSource, Control, PageMeta, Screenshot,
        ControlId, CornerRadius, Cursor, Cx, Dirty, Easing, Gesture, GestureCx, GestureKind, GradientType, Handle, Handled,
        Has, InputKey, IntoChildren, KeyEvent, KeyKind, Keyboard, LayoutCx, LayoutOptions, LockTouch, Modifiers,
        MouseButton, Mut, PaintCx, PopupAnchor, PopupId, PopupWindowOptions, SystemTheme, TooltipStyle, GesturesMode, GpuBackend, RenderingModeType, SkiaGradient, SkiaShadow, Thickness, Ui, ValueAnimator, Waker, easing, props,
    };
}

/// A line for the developer: logcat (tag `drawnui`) on Android, the browser console on the web,
/// stderr elsewhere.
pub(crate) fn engine_log(text: &str) {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn __android_log_write(prio: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let text = std::ffi::CString::new(text.replace('\0', " ")).unwrap_or_default();
        // SAFETY: two NUL-terminated strings that live through the call; 4 = ANDROID_LOG_INFO.
        unsafe { __android_log_write(4, c"drawnui".as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("drawnui: {text}");
}

#[cfg(not(target_os = "emscripten"))]
mod host_access;
#[cfg(not(target_os = "emscripten"))]
mod host_desktop;
/// Pictures downloaded from the web are kept on disk between app starts (feature `http`); the
/// settings are on `Images` (`use_disk_cache`, `disk_cache_max_bytes`, ...).
#[cfg(all(feature = "http", not(target_os = "emscripten")))]
mod image_disk_cache;
#[cfg(target_os = "ios")]
mod ios_scene;
#[cfg(target_os = "emscripten")]
mod host_web;
mod web_tz;
#[cfg(feature = "hot-reload")]
#[doc(hidden)]
pub mod hot;
#[cfg(not(any(target_os = "emscripten", target_os = "android", target_os = "ios")))]
mod prerender;
thread_local! {
    /// Set while a static pre-render runs: the accessibility snapshot keeps the whole page, not
    /// only what is near the screen. Per thread: tests run side by side.
    pub(crate) static PRERENDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(feature = "designer")]
pub mod designer;

/// What a pre-rendered web page (`DRAWNUI_PRERENDER`) tells search engines and link previews
/// (`SkiaShell::page_meta`). Every part is optional; an empty one takes its default.
#[derive(Clone, Debug, PartialEq)]
pub struct PageMeta {
    /// The page's folder; default: made from the nav bar title ("Tooltips & Menus": `tooltips-menus`).
    pub address: String,
    /// The title search results and link previews show; default: the nav bar title.
    pub title: String,
    /// Search result and link preview text; default: the page's first long text.
    pub description: String,
    /// The link preview picture (og:image), absolute or relative to the site; default: the web
    /// page's own og:image.
    pub image: String,
    /// The picture's text for screen readers (og:image:alt, twitter:image:alt); default: the title.
    pub image_alt: String,
    /// Whether the route gets a page at all; `false` leaves it out of the pages, links and sitemap
    /// (routes that need an argument, private or transient screens).
    pub export: bool,
}

impl Default for PageMeta {
    fn default() -> Self {
        Self { address: String::new(), title: String::new(), description: String::new(), image: String::new(), image_alt: String::new(), export: true }
    }
}

impl PageMeta {
    pub fn new(address: &str) -> Self {
        Self { address: address.to_owned(), ..Self::default() }
    }
    pub fn title(mut self, title: &str) -> Self {
        title.clone_into(&mut self.title);
        self
    }
    pub fn description(mut self, description: &str) -> Self {
        description.clone_into(&mut self.description);
        self
    }
    pub fn image(mut self, image: &str) -> Self {
        image.clone_into(&mut self.image);
        self
    }
    pub fn image_alt(mut self, alt: &str) -> Self {
        alt.clone_into(&mut self.image_alt);
        self
    }
    /// `false`: no page for this route.
    pub fn export(mut self, export: bool) -> Self {
        self.export = export;
        self
    }
}

/// A page a static pre-render writes: a shell route ("" = the home page), its nav bar title and
/// what the app set for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageRoute {
    pub route: String,
    pub title: String,
    pub meta: PageMeta,
}

/// Everything an app may touch while drawing one frame.
pub struct Frame<'a> {
    pub surface: &'a mut skia::Surface,
    pub gpu: &'a mut Gpu,
    /// Size in pixels.
    pub width: f32,
    pub height: f32,
    /// Pixels per point.
    pub scale: f32,
    /// Vsync-aligned time in milliseconds.
    pub time_ms: f64,
    pub host: &'a mut Host,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PointerKind {
    Down,
    Move,
    Up,
    /// The press was taken away without a release: the browser took the touch for the page, the
    /// window lost the pointer. It ends the gesture; it is not a tap and starts no fling.
    Cancel,
    /// The mouse moved with no button down (a touch never hovers). Only the last one before a
    /// frame is looked at.
    Hover,
    /// The mouse left the window or the canvas: nothing is hovered anymore.
    Leave,
}

/// Requests from the app to the host.
#[derive(Default)]
pub struct Host {
    requests: Vec<(u32, String)>,
    images: Vec<ImageRequest>,
    /// Image requests to drop: no control waits for them anymore.
    pub(crate) image_cancels: Vec<u32>,
    /// Frame time the app wants a frame at when it asked for none (a timer, a sleeping animator).
    wake_ms: Option<f64>,
    /// The mouse cursor changed.
    cursor: Option<Cursor>,
    /// The text input changed: `Some(rect)` = a control that takes typed text is focused, the
    /// host opens its keyboard / IME there (rect in points); `None` = nobody takes text.
    text_input: Option<Option<skia::Rect>>,
    /// The accessibility snapshot changed: the host renders it (the web overlay).
    accessibility: Option<Vec<AccessibilityNode>>,
    /// Set by a host that renders the accessibility snapshot: the app builds it only then.
    pub(crate) accessibility_on: bool,
    /// Set by a host with no keyboard navigation of its own (the desktop; the browser's overlay
    /// has the page's): Tab, arrows in a group, Enter / Space, Escape and the focus ring.
    pub(crate) keyboard_navigation: bool,
    /// The node of the control that takes typed text (`text_input`), the snapshot `id`.
    pub(crate) text_input_node: Option<u32>,
    /// A tap on the focused text field: the soft keyboard shows again (it may have been closed
    /// with Back, or by the app going to the background).
    pub(crate) text_input_reshow: bool,
    /// The label of a soft keyboard's return key for that control (DOM `enterkeyhint`).
    pub(crate) text_input_hint: &'static str,
    /// The engine moved the keyboard to this node (an arrow in a group, a popup that opened), and
    /// whether it draws its ring there (no ring after a click or a touch): an overlay host moves its
    /// focus there and shows its outline only with the ring.
    pub(crate) keyboard_moved: Option<(u32, bool)>,
    /// Text for the system clipboard.
    clipboard: Option<String>,
    /// The app wants the clipboard's text as a `KeyKind::Char`.
    paste: bool,
    /// Links to open in the system browser.
    urls: Vec<String>,
    /// Changes to the browser's history, in order.
    pub(crate) history: Vec<HistoryOp>,
    /// The app drew a frame with its fonts in: what it shows is the app, not a blank canvas (a
    /// page's loading screen goes then).
    pub(crate) drawn: bool,
    /// Set by a host with a browser history (the web).
    pub(crate) history_on: bool,
    /// The app's title (`run`'s), for page titles: "page - app".
    pub(crate) app_title: String,
    /// The screen changed: the browser tab's title, and whether it is the home screen (which keeps
    /// the site's own title unless the app gave it one).
    pub(crate) page_title: Option<(bool, String)>,
    /// Set by a host that draws ImageDoubleBuffered caches on worker threads (the desktop).
    pub(crate) bake_workers: bool,
    /// Pictures of ImageDoubleBuffered caches for the workers; the bitmaps come back through
    /// [`App::baked`].
    pub(crate) bakes: Vec<BakeRequest>,
    /// `Host::on_frame_requested`: installed into the app's [`Waker`] by `App::init`.
    pub(crate) frame_requested: Option<Box<dyn Fn() + Send + Sync>>,
    /// `Host::request_window_focus`.
    #[cfg(feature = "designer")]
    pub(crate) window_focus_requested: bool,
    /// `Cx::close_app`: the app ends itself (the desktop host closes its window after the frame).
    pub(crate) close_app: bool,
    /// `Cx::set_fullscreen`: the app fills the screen or goes back to its window.
    pub(crate) fullscreen: Option<bool>,
    /// Set by a host that shows popup windows in windows of their own (the desktop, not Wayland):
    /// without it the app draws them on its canvas.
    pub(crate) popup_windows_on: bool,
    /// The popup windows the app shows, after every frame (`Cx::open_popup_window`). A host with
    /// `popup_windows_on` makes a window for each new one, closes the windows of the ones gone,
    /// and draws them with [`App::popup_frame`].
    pub popup_windows: Vec<PopupWindowRequest>,
}

/// A picture the host decoded, ready to draw.
pub struct Decoded {
    /// A raster image: its pixels are in memory, nothing is left to decode and it is no texture.
    /// For an animation, its first frame.
    pub image: skia::Image,
    /// Pixel size of the file; `image` is smaller when the request asked for less.
    pub source_size: skia::ISize,
    /// Every frame, when the request asked for them and the file has more than one.
    pub frames: Option<std::sync::Arc<Frames>>,
}

impl Host {
    /// For a host that draws on demand (an event loop that sleeps): `f` asks it for a frame when
    /// something changed from another thread ([`Waker::invalidate`]: a camera frame, a download, a
    /// sensor). DrawnUI .NET `DrawnView.FrameRequested`. Set it before `App::init`, once.
    ///
    /// The rule: `f` runs once, on the first change after a frame took the changes, then not again
    /// until the next frame starts and takes them; a burst of changes asks for one frame. It runs on
    /// the thread that made the change: the host takes it to its UI thread itself (winit: an
    /// `EventLoopProxy` event). Input the host hands the app, animations (`App::frame` returning
    /// true) and timers (the wake time after each frame) do not call it: the host already draws
    /// for those.
    pub fn on_frame_requested(&mut self, f: impl Fn() + Send + Sync + 'static) {
        self.frame_requested = Some(Box::new(f));
    }

    /// Feature `designer`: brings the app's window back from the taskbar and to the front, after
    /// the frame (a tool that shows the app it inspects). The desktop host does it; the browser
    /// and phones ignore it. The system may refuse to take the keyboard from another app.
    #[cfg(feature = "designer")]
    pub fn request_window_focus(&mut self) {
        self.window_focus_requested = true;
    }

    /// Asks for the bytes of `url`; they arrive later through [`App::asset`] with the same `id`.
    /// Desktop reads the path relative to the working directory, web fetches it.
    pub fn fetch(&mut self, id: u32, url: &str) {
        self.requests.push((id, url.to_owned()));
    }

    /// Asks for a picture, decoded off the frame thread (see [`ImageRequest`]). It arrives
    /// through [`App::image`].
    pub fn fetch_image(&mut self, request: ImageRequest) {
        self.images.push(request);
    }

    /// Drops an image request no control waits for anymore (DrawnUI CancelLoading): its download
    /// and decode can stop; an answer to it is ignored.
    pub fn cancel_image(&mut self, id: u32) {
        // Not sent yet: it never goes out.
        if let Some(at) = self.images.iter().position(|r| r.id == id) {
            self.images.remove(at);
        } else {
            self.image_cancels.push(id);
        }
    }

    /// Asks for a mouse cursor; the host keeps it until the next request.
    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.cursor = Some(cursor);
    }

    /// Tells the host whether a control takes typed text, and where (points): the browser focuses
    /// its hidden input there (soft keyboard, IME, paste), the desktop allows the IME. `None` closes it.
    pub fn set_text_input(&mut self, area: Option<skia::Rect>) {
        self.text_input = Some(area);
    }

    /// Hands the host a new accessibility snapshot to render (the web overlay); an empty one
    /// removes every node.
    pub fn set_accessibility(&mut self, nodes: Vec<AccessibilityNode>) {
        self.accessibility = Some(nodes);
    }

    /// Puts text on the system clipboard (browser: `navigator.clipboard.writeText`).
    pub fn set_clipboard(&mut self, text: String) {
        self.clipboard = Some(text);
    }

    /// Opens a link in the system browser (web: a new tab). Only http, https and mailto links:
    /// anything else could start a program on the desktop.
    pub fn open_url(&mut self, url: &str) {
        let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
        match scheme.as_deref() {
            Some("http" | "https" | "mailto") => self.urls.push(url.to_owned()),
            _ => eprintln!("drawnui: not opening {url}: only http, https and mailto links"),
        }
    }

    /// Asks for the clipboard's text, delivered through [`App::key`] as `KeyKind::Char`.
    pub fn request_paste(&mut self) {
        self.paste = true;
    }
}

pub trait App {
    fn init(&mut self, _host: &mut Host) {}
    /// A font the web page hands in (`DrawnUi.start({ fonts })`), after `init`, before the first
    /// frame: loaded like `Ui::font` and waited for, but never the default font.
    fn page_font(&mut self, _alias: &str, _url: &str, _weight: i32, _host: &mut Host) {}
    /// What the next `frame` at `time_ms` does that does not draw (input, animators, layout),
    /// ahead of it: a host that must wait for its drawing target runs it before waiting.
    fn prepare(&mut self, _width: f32, _height: f32, _scale: f32, _time_ms: f64) {}
    /// The window cannot show a frame (hidden, minimized, fully covered, the app in the
    /// background): the app's timers and animators that came due run at `time_ms` all the same,
    /// nothing is laid out or drawn. Returns when something is due next (frame clock, ms).
    fn run_due(&mut self, _time_ms: f64) -> Option<f64> {
        None
    }
    /// After a frame that asked for no other: layout waits that draws nothing (a list measuring
    /// rows ahead). The host calls `layout_tick` at its next display tick, never while hidden.
    fn layout_due(&self) -> bool {
        false
    }
    /// Lays out at `time_ms` without drawing. True: something to see changed, the host draws a
    /// frame now (it takes this layout).
    fn layout_tick(&mut self, _width: f32, _height: f32, _scale: f32, _time_ms: f64) -> bool {
        true
    }
    /// GPU or CPU; the host asks once, before the first frame.
    fn rendering_mode(&self) -> RenderingModeType {
        RenderingModeType::Accelerated
    }
    /// The GPU API; the host asks once, before its window has a surface.
    fn gpu_backend(&self) -> GpuBackend {
        GpuBackend::Auto
    }
    /// Desktop OpenGL: let Skia reorder the frame's GPU work (`Ui::gpu_reorder`); the host asks
    /// once, before it makes its GPU context.
    fn gpu_reorder(&self) -> bool {
        false
    }
    /// The canvas background (`Ui::background`): a host that owns a native window paints the
    /// surface behind the canvas with it, so nothing of another color shows before the first frame.
    fn background(&self) -> skia::Color {
        skia::Color::TRANSPARENT
    }
    /// What the canvas does with gestures the page could take (browser); asked once at start.
    fn gestures(&self) -> GesturesMode {
        GesturesMode::Enabled
    }
    /// Draws one frame. Returns true when another frame is needed.
    fn frame(&mut self, frame: &mut Frame) -> bool;
    /// Coordinates in pixels. `time_ms` is when the event arrived, on the clock of `Frame::time_ms`.
    fn pointer(&mut self, _kind: PointerKind, _x: f32, _y: f32, _time_ms: f64) {}
    /// Pointer input of any mouse button; `pointer` is the left one. Default: only the left
    /// button is delivered.
    fn pointer_button(&mut self, kind: PointerKind, button: MouseButton, x: f32, y: f32, time_ms: f64) {
        if button == MouseButton::Left {
            self.pointer(kind, x, y, time_ms);
        }
    }
    /// Pointer input of a finger. Default: delivered as the left button.
    fn pointer_touch(&mut self, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        self.pointer_button(kind, MouseButton::Left, x, y, time_ms);
    }
    /// A finger other than the one `pointer_touch` delivers (multi-touch), told apart by `finger`:
    /// pinch and turn. Default: ignored.
    fn pointer_finger(&mut self, _finger: u64, _kind: PointerKind, _x: f32, _y: f32, _time_ms: f64) {}
    /// A context menu was asked for over the pixel (x, y) (a right click, a long press on touch,
    /// the Menu key). Answered at once: true when a control took it, the browser then keeps its own
    /// menu away.
    fn context_menu(&mut self, _x: f32, _y: f32, _source: ContextMenuSource, _time_ms: f64) -> bool {
        false
    }
    /// A key went down or up (`key` is its DOM `code` name), or text was typed (`KeyKind::Char`,
    /// `text`). Answered at once: true when the app used it (the browser then keeps its default
    /// action away, the page does not scroll on Space).
    fn key(&mut self, _kind: KeyKind, _key: InputKey, _text: &str, _modifiers: Modifiers, _repeat: bool) -> bool {
        false
    }
    /// A phone's soft keyboard return key (not a physical Enter). By default it is Enter.
    fn soft_return(&mut self) -> bool {
        let down = self.key(KeyKind::Down, "Enter", "", Modifiers::default(), false);
        self.key(KeyKind::Up, "Enter", "", Modifiers::default(), false) || down
    }
    /// The host used the key it is about to hand over (the browser overlay activated its element):
    /// `Ui::mark_key_handled`.
    fn mark_key_handled(&mut self, _key: InputKey) {}
    /// The window lost the keyboard: no key counts as held anymore.
    fn blur(&mut self) {}
    /// The app's window got the keyboard (`true`) or lost it to another app (`false`); moving to a
    /// popup window of the app changes nothing. A desktop host calls it at once, before the input
    /// that follows (the click that activated the window); the browser on window focus / blur;
    /// phones with the app shown / hidden.
    fn window_focus(&mut self, _focused: bool) {}
    /// The system's light or dark appearance: once as soon as the host knows it, then on every
    /// change (`Ui::on_system_theme_changed`). Hosts that cannot tell never call it.
    fn system_theme(&mut self, _theme: SystemTheme) {}
    /// The app fills the screen (`true`) or is back in its window: after `Cx::set_fullscreen`, or
    /// changed by the user (F11, the browser's Esc). Runs `Ui::on_fullscreen_changed`.
    fn fullscreen(&mut self, _on: bool) {}
    /// A screen reader started or stopped reading the app (the desktop host: an AccessKit client
    /// connected or left); `Ui::set_screen_reader_running`.
    fn screen_reader_running(&mut self, _running: bool) {}
    /// The page's focus went to an element outside the canvas (a field of the page): no drawn
    /// control keeps the keyboard (the browser host).
    fn focus_out(&mut self) {}
    /// The system's Back (Android's back button or gesture) that no key handler used. True when
    /// the app went back (a shell closed a popup, a modal or a page); false lets the system have it.
    fn back(&mut self) -> bool {
        false
    }
    /// Desktop: the user asked to close the app's window (its close button, Alt+F4, Cmd+Q). True: it
    /// closes; false: it stays open (the app asks "save first?" and ends later with `Cx::close_app`).
    /// Phones and the browser never ask: the system pauses or ends those apps.
    fn app_closing(&mut self) -> bool {
        true
    }
    /// The accessibility overlay activated a control (a click on its node, Enter or Space on it):
    /// the control gets a Tapped at its center. `id` is `AccessibilityNode::id`.
    fn accessibility_activate(&mut self, _id: u32) {}
    /// A screen reader's "show menu" on a node (AccessKit ShowContextMenu, VoiceOver VO+Shift+M):
    /// `Ui::keyboard_context_menu` from that control. True when a menu request was routed.
    fn accessibility_context_menu(&mut self, _id: u32) -> bool {
        false
    }
    /// The node the keyboard (or a screen reader) is on, `None` = none.
    fn accessibility_focused_id(&self) -> Option<u32> {
        None
    }
    /// The accessibility overlay moved its keyboard focus onto (`focused`) or off a control.
    fn accessibility_focus(&mut self, _id: u32, _focused: bool) {}
    /// A screen reader's Increment (`up`) or Decrement on a range control (a slider).
    fn accessibility_adjust(&mut self, _id: u32, _up: bool) {}
    /// A screen reader set a range control's value.
    fn accessibility_set_value(&mut self, _id: u32, _value: f64) {}
    /// A screen reader paged a scroll's node: `x` / `y` 1 forward (right, down), -1 back.
    fn accessibility_scroll(&mut self, _id: u32, _x: f32, _y: f32) {}
    /// A screen reader asked to scroll a node into view.
    fn accessibility_scroll_into_view(&mut self, _id: u32) {}
    /// A phone's soft keyboard (browser visual viewport) leaves the canvas visible from `top` to
    /// `bottom`, pixels from the canvas top: the scroll around the focused text field moves it there.
    fn keyboard_cover(&mut self, _top: f32, _bottom: f32) {}
    /// The page or window became hidden (`false`: a background tab, a minimized or covered
    /// window) or visible again (browser `visibilitychange`, winit `Occluded`).
    fn visibility(&mut self, _visible: bool) {}
    /// The network is back (browser `online` event): images whose load failed load again.
    fn network_restored(&mut self) {}
    /// The safe area of the screen in points (browser `env(safe-area-inset-*)`), at start and
    /// when it changes. The desktop never calls it.
    fn safe_insets(&mut self, _insets: Thickness) {}
    /// The device turned to another quarter: `degrees` clockwise from its natural position,
    /// snapped to 0, 90, 180 or 270 (C# `Super.DeviceRotationSnap`). Mobile hosts call it only
    /// while `wants_device_rotation` and only when the value changed.
    fn device_rotation(&mut self, _degrees: i32) {}
    /// The host reads the motion sensor only while this is true.
    fn wants_device_rotation(&self) -> bool {
        false
    }
    /// The browser's URL hash: at start (`popped` None), and after the browser moved in its
    /// history (`popped` = the depth its entry was pushed with, 0 for one the app did not push).
    fn location(&mut self, _hash: &str, _popped: Option<u32>) {}
    /// Mouse wheel or touchpad scroll over the pixel (x, y). `delta` is the dominant axis in
    /// notches (a touchpad sends fractions), `horizontal` says which axis that is; positive =
    /// toward the start (up, or left). The host needs the answer at once: true when the app used
    /// the wheel (the browser then keeps the page from scrolling with it).
    /// The next `wheel` asks to zoom (Ctrl or Cmd with it, a touchpad pinch): `Gesture::wheel_zoom`.
    fn wheel_zoom(&mut self) {}

    /// The next `wheel` came in pixels from a touchpad that follows the fingers: `Gesture::wheel_pixels`.
    fn wheel_pixels(&mut self) {}

    fn wheel(&mut self, _x: f32, _y: f32, _delta: f32, _horizontal: bool, _time_ms: f64) -> bool {
        false
    }
    /// The routes the app's shells can show, with their titles: the pages a static pre-render
    /// writes (`DRAWNUI_PRERENDER`).
    fn page_routes(&self) -> Vec<PageRoute> {
        Vec::new()
    }
    /// For a static pre-render: how many shells are mounted, and the route the first one shows
    /// (`None`: its root page).
    #[doc(hidden)]
    fn page_shell(&self) -> (usize, Option<String>) {
        (0, None)
    }
    /// The bytes of a fetched asset; empty when it could not be loaded.
    fn asset(&mut self, _id: u32, _bytes: Vec<u8>) {}
    /// The picture of a `Host::fetch_image` request; `None` when it could not be loaded or decoded.
    fn image(&mut self, _id: u32, _decoded: Option<Decoded>) {}
    /// The bitmap a worker made of a [`BakeRequest`]; `None` when none could be made.
    fn baked(&mut self, _id: u32, _image: Option<skia::Image>) {}
    /// The host placed the popup window `id` (`Host::popup_windows`): its size in pixels, its
    /// scale, and its top-left corner relative to the app window's canvas, in the canvas's pixels.
    /// Told again when any of them changes.
    fn popup_window_placed(&mut self, _id: u32, _width: f32, _height: f32, _scale: f32, _offset: skia::Point) {}
    /// Draws the popup window `id` into its own surface, after the frame of the app's window laid
    /// it out. `frame.width` / `height` / `scale` are the popup window's.
    fn popup_frame(&mut self, _id: u32, _frame: &mut Frame) {}
    /// After a frame of the app's window: whether the popup window `id` shows something else than
    /// when it was last drawn. A host draws it only then (and when its surface is new).
    fn popup_needs_frame(&self, _id: u32) -> bool {
        true
    }
    /// Pointer input over the popup window `id`, in its pixels; as [`App::pointer_button`].
    fn popup_pointer(&mut self, _id: u32, _kind: PointerKind, _button: MouseButton, _x: f32, _y: f32, _time_ms: f64) {}
    /// The mouse wheel over the popup window `id`, in its pixels; as [`App::wheel`].
    fn popup_wheel(&mut self, _id: u32, _x: f32, _y: f32, _delta: f32, _horizontal: bool, _time_ms: f64) -> bool {
        false
    }
    /// The app's windows lost the keyboard to another app: every popup window closes, as native
    /// menus do.
    fn close_popup_windows(&mut self) {}
    /// A host with popup windows hands the app a way to hide one at once, by its id: a popup the
    /// app closes leaves the screen before the code that closed it goes on (which may block, as a
    /// file dialog does). The host still destroys the window after the frame.
    fn popup_window_hider(&mut self, _hide: Box<dyn FnMut(u32)>) {}
    /// The app as `Any`, so code that knows its type can reach it ([`Ui`] returns itself; hot
    /// reload reads the state through it).
    /// Feature `designer`: a frame was asked for while the window shows none
    /// (`Waker::request_hidden_frame`); the host draws it off screen. Answered once.
    #[cfg(feature = "designer")]
    fn take_hidden_frame_request(&mut self) -> bool {
        false
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

static IMAGE_UPLOAD_BUDGET_US: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(2000);

/// GPU upload time a frame spends on pictures that just arrived, milliseconds (DrawnUI
/// `Super.ImageUploadBudgetMs`); default 2, 0 = no budget. Pictures loaded together (a list slowing
/// down after a fling) are handed to their controls over the next frames, nearest to the screen
/// first, at least one per frame, so their first draw (a copy to the GPU) never makes a frame late.
/// A picture already loaded (shown before, cached) is never delayed. Estimated from the pictures'
/// decoded bytes.
pub fn set_image_upload_budget_ms(ms: f32) {
    IMAGE_UPLOAD_BUDGET_US.store((ms.max(0.0) * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
}

/// The budget set with [`set_image_upload_budget_ms`].
pub fn image_upload_budget_ms() -> f32 {
    IMAGE_UPLOAD_BUDGET_US.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0
}

static GPU_RESOURCE_CACHE_BYTES: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);
/// Pixels of the screen the app shows on, as the host last saw it; 0 = not known yet.
static SCREEN_PIXELS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// GPU memory Skia may keep for uploaded pictures, caches and other GPU resources (its resource
/// cache budget; DrawnUI `Super.GpuResourceCacheBytes`). -1, the default: 12 screens of 4-byte
/// pixels (screen area x 48, the budget Android's own UI renderer uses; as DrawnUI for .NET) on
/// native platforms, Skia's own default in the
/// browser; 0: Skia's own default
/// (256 MB); above 0: that many bytes. The screen is the largest area the app can draw in: the
/// monitor the window is on, the browser's screen, a phone's screen without its system bars. Every
/// GPU host applies it at its next frame, and again when that changes (another monitor).
pub fn set_gpu_resource_cache_bytes(bytes: i64) {
    GPU_RESOURCE_CACHE_BYTES.store(bytes.max(-1), std::sync::atomic::Ordering::Relaxed);
}

/// The setting made with [`set_gpu_resource_cache_bytes`].
pub fn gpu_resource_cache_bytes() -> i64 {
    GPU_RESOURCE_CACHE_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

/// The budget [`set_gpu_resource_cache_bytes`] asks for on a screen of this many pixels; 0 =
/// leave Skia's default (DrawnUI `Super.ResolveGpuResourceCacheBytes`).
pub fn resolve_gpu_resource_cache_bytes(screen_pixels: u64) -> u64 {
    match gpu_resource_cache_bytes() {
        setting if setting >= 0 => setting as u64,
        _ => screen_pixels * 4 * auto_budget_screens(cfg!(target_os = "emscripten")),
    }
}

/// Screens of 4-byte pixels the automatic budget gives: 12 on every native platform (Android's
/// HWUI budget: a smaller one made Skia upload every Image cache again each frame once a scene
/// went past it); 0 in the browser, which keeps Skia's own default (256 MB, larger still).
#[doc(hidden)]
pub fn auto_budget_screens(browser: bool) -> u64 {
    if browser { 0 } else { 12 }
}

/// The host tells the largest area the app can draw in, pixels: the monitor on the desktop, the
/// browser's screen, a phone's screen without its system bars (as DrawnUI .NET counts it from
/// Android DisplayMetrics).
pub(crate) fn set_screen_pixels(width: u32, height: u32) {
    SCREEN_PIXELS.store(width as u64 * height as u64, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn screen_pixels() -> u64 {
    SCREEN_PIXELS.load(std::sync::atomic::Ordering::Relaxed)
}

static MAX_FPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The frame-rate cap (DrawnUI `Super.MaxFps`). 0, the default: the display's own rate, 120 Hz
/// on a ProMotion iPhone. 60 keeps such a phone at 60. A cap the display cannot present is
/// snapped to a whole divisor of its rate (120 Hz: 120, 60, 40, 30...). Can change at any time.
/// Every host follows it: iOS and macOS pace their display link with it, Windows and Linux hold
/// frames on the refresh grid, Android skips Choreographer vsyncs, the web skips animation frames.
pub fn set_max_fps(fps: u32) {
    MAX_FPS.store(fps, std::sync::atomic::Ordering::Relaxed);
}

/// The frame-rate cap set with [`set_max_fps`]; 0 = none.
pub fn max_fps() -> u32 {
    MAX_FPS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Display refreshes per frame under the [`set_max_fps`] cap, a whole number (C#
/// SnapMaxFpsToDisplay): 1 without a cap or with one at or above the display's rate.
#[cfg_attr(any(target_os = "ios", target_os = "macos"), allow(dead_code))]
pub(crate) fn refreshes_per_frame() -> u32 {
    let display = display_refresh_rate().round().max(1.0) as u32;
    match max_fps() {
        0 => 1,
        cap if cap >= display => 1,
        cap => display.div_ceil(cap),
    }
}

/// The display's refresh rate, millihertz; 0 = not known yet.
static REFRESH_MILLIHERTZ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The refresh rate of the display the app shows on, in Hz (DrawnUI
/// `Super.GetDisplayRefreshRate`): what a frame budget is judged against (90 on a 90 Hz phone,
/// 120 on ProMotion). Known before the first frame where the system tells it: the desktop host
/// reads the monitor's rate, Android the display's rate (and its changes from Choreographer, API
/// 30+), iOS and macOS the screen's highest rate. The web has no such API: the measured period of
/// its animation frames, 60 until then.
pub fn display_refresh_rate() -> f32 {
    match REFRESH_MILLIHERTZ.load(std::sync::atomic::Ordering::Relaxed) {
        0 => 60.0,
        millihertz => millihertz as f32 / 1000.0,
    }
}

/// A measured rate (Hz) as the display rate it is within 3% of (90 for 92.1), else as measured.
#[cfg_attr(not(any(target_os = "android", target_os = "emscripten")), allow(dead_code))]
pub(crate) fn snap_refresh_rate(measured: f64) -> f64 {
    const RATES: [f64; 13] = [24.0, 30.0, 48.0, 50.0, 60.0, 72.0, 75.0, 90.0, 100.0, 120.0, 144.0, 165.0, 240.0];
    RATES.into_iter().find(|rate| (measured - rate).abs() <= rate * 0.03).unwrap_or(measured)
}

/// A host tells the display's refresh rate (Hz); a rate outside 20..=1000 Hz is ignored.
pub(crate) fn set_display_refresh_rate(hz: f64) {
    if (20.0..=1000.0).contains(&hz) {
        REFRESH_MILLIHERTZ.store((hz * 1000.0).round() as u32, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Starts the app. Desktop: runs the window loop until close. Web: registers the app and returns;
/// `drawnui_host.js` drives it from there.
/// The Android activity (winit's NativeActivity), what an app's `android_main` receives.
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

/// Android: hands the activity to the host. An app's `android_main` calls it before `run`, for
/// every activity: Android may destroy one and start another in the same process.
#[cfg(target_os = "android")]
pub fn set_android_app(app: AndroidApp) {
    host_desktop::set_android_app(app);
}

pub fn run(title: &str, make: fn() -> Box<dyn App>) {
    run_sized(title, 1000.0, 700.0, make);
}

/// `run` with the desktop window's first size in points; the web canvas keeps the page's size.
pub fn run_sized(title: &str, width: f64, height: f64, make: fn() -> Box<dyn App>) {
    #[cfg(not(any(target_os = "emscripten", target_os = "android", target_os = "ios")))]
    if let Some(out) = std::env::var_os("DRAWNUI_PRERENDER") {
        // A page the run cannot write correctly stops it with an error that names the route.
        if let Err(e) = prerender::run(title, (width, height), make, out.into()) {
            eprintln!("drawnui prerender: error: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(not(target_os = "emscripten"))]
    host_desktop::run(title, (width, height), make);
    #[cfg(target_os = "emscripten")]
    {
        let _ = (width, height);
        host_web::run(title, make);
    }
}

#[cfg(test)]
mod refresh_rate_tests {
    #[test]
    fn the_refresh_rate_is_60_until_a_host_tells_it_and_ignores_nonsense() {
        // One test: the rate is process-wide.
        assert_eq!(crate::display_refresh_rate(), 60.0, "unknown: 60 Hz");
        crate::set_display_refresh_rate(1e9 / 11_111_111.0);
        assert!((crate::display_refresh_rate() - 90.0).abs() < 0.01, "a 90 Hz vsync period: {}", crate::display_refresh_rate());
        crate::set_display_refresh_rate(5.0);
        crate::set_display_refresh_rate(f64::NAN);
        crate::set_display_refresh_rate(5000.0);
        assert!((crate::display_refresh_rate() - 90.0).abs() < 0.01, "nonsense is ignored");
        crate::set_display_refresh_rate(119.88);
        assert!((crate::display_refresh_rate() - 119.88).abs() < 0.01);
    }

    #[test]
    fn a_measured_rate_snaps_to_the_display_rate_near_it() {
        assert_eq!(crate::snap_refresh_rate(1e9 / 10_900_000.0), 90.0, "the BV8800's callbacks");
        assert_eq!(crate::snap_refresh_rate(59.88), 60.0);
        assert_eq!(crate::snap_refresh_rate(119.6), 120.0);
        assert_eq!(crate::snap_refresh_rate(83.0), 83.0, "nothing near: as measured");
    }
}
