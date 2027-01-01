//! `Ui` ties a control tree to the app state and runs the frame: input, observers, invalidation,
//! layout, paint. It is an `App`, so any host can drive it. Input: the gesture router (with the
//! gesture owner, hover, long press, context menu), the keyboard with its focused control, and the
//! accessibility snapshot.

use std::any::Any;
use std::collections::VecDeque;

use skia_safe::{Canvas, Color, Matrix, Paint, Point, RRect, Rect, Size};

use crate::control::{GestureCx, Handled, IdleGpu, IdleGpuCx, PaintCx};
use crate::fonts::Fonts;
use crate::gestures::{ContextMenuSource, Gesture, GestureKind, MouseButton, Multitouch, Recognizer};
use crate::gpu::Gpu;
use crate::keyboard::{Cursor, InputKey, KeyEvent, KeyKind, Keyboard, Modifiers};
use crate::popups::PopupId;
use crate::tree::{Build, ControlId, Cx, Detached, Raw, Tree};

#[path = "tooltip.rs"]
mod tooltip;
#[path = "text_drag.rs"]
mod text_drag;
pub use tooltip::TooltipStyle;
use crate::types::{Dirty, GesturesMode, GpuBackend, LockTouch, RenderingModeType};
use crate::controls::label::LabelSet;
use crate::controls::label_fps::SkiaLabelFps;
use crate::{App, Control, Decoded, Frame, Host, PointerKind, animators, images, layout, paint};

/// How often the accessibility snapshot is rebuilt at most.
// Port: React MinUpdateIntervalMs
pub const ACCESSIBILITY_INTERVAL_MS: f64 = 1000.0;

// ---------------------------------------------------------------- handler types

pub(crate) type LongPressed = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>)>;
pub(crate) type ContextMenuHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &ContextMenu) -> bool>;
pub(crate) type KeyHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &KeyEvent<'_>) -> bool>;
pub(crate) type FocusHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, bool)>;
pub(crate) type GestureHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &Gesture) -> bool>;
pub(crate) type PressHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, Point)>;
pub(crate) type LifeHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>)>;

/// The navigation lifecycle a shell reports to the views it shows (DrawnUI IVisibilityAware).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Life {
    Appearing,
    Appeared,
    Disappearing,
    Disappeared,
    Removed,
}

/// The per-control input handlers besides `tapped`, boxed together on the node.
#[derive(Default)]
pub(crate) struct InputHandlers {
    pub long_pressing: Option<LongPressed>,
    pub context_menu: Option<ContextMenuHandler>,
    pub key_down: Option<KeyHandler>,
    pub key_up: Option<KeyHandler>,
    pub key_char: Option<KeyHandler>,
    pub focus_changed: Option<FocusHandler>,
    /// `Build::on_hovered`: the control's `is_hovered` changed.
    pub hovered: Option<FocusHandler>,
    /// Sees every gesture first (`Build::consume_gestures`).
    pub consume_gestures: Option<GestureHandler>,
    /// `Build::on_down` / `on_up`: a press and its release reached the control.
    pub down: Option<PressHandler>,
    pub up: Option<PressHandler>,
    /// `Build::on_appearing` ... `on_removed`, by `Life`: what a shell reports to the view.
    pub life: [Option<LifeHandler>; 5],
    /// Gets every key while mounted (`Build::listen_keys`).
    pub listen_keys: bool,
    /// Gets the browser's history moves while mounted (`Build::listen_history`).
    pub listen_history: bool,
    /// Gets the app's hide and show while mounted (`Build::listen_app_visibility`).
    pub listen_app_visibility: bool,
    /// Gets the device's turns while mounted (`Build::listen_device_rotation`).
    pub listen_device_rotation: bool,
    /// `Build::on_taps`: handlers that run on the last tap of a quick series.
    pub multi_taps: Vec<MultiTap>,
}

/// How far apart two taps of one series may land, points (DrawnUI MultiTapCounter).
const MULTI_TAP_DISTANCE: f32 = 40.0;

thread_local! {
    static MULTI_TAP_GAP_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(350.0) };
}

/// The longest pause between two taps of an `on_taps` series that sets no gap of its own,
/// milliseconds (DrawnUI TouchEffect.MultiTapGapMsDefault, 350).
pub fn multi_tap_gap_ms_default() -> f64 {
    MULTI_TAP_GAP_MS.with(|g| g.get())
}

/// Sets `multi_tap_gap_ms_default` for the app.
pub fn set_multi_tap_gap_ms_default(ms: f64) {
    MULTI_TAP_GAP_MS.with(|g| g.set(ms.max(0.0)));
}

/// One `on_taps` handler and the series it counts (DrawnUI MultiTapCounter).
pub(crate) struct MultiTap {
    taps: u32,
    /// Negative: `multi_tap_gap_ms_default`.
    max_gap_ms: f64,
    count: u32,
    last_ms: f64,
    last: Point,
    item: Option<usize>,
    handler: crate::tree::Tapped,
}

impl MultiTap {
    /// Adds a tap at `at` (canvas pixels, `scale` pixels per point) on `item`; true when it
    /// completes a series, the next tap starts a new one. Keyboard and screen reader activations
    /// come as taps with the frame time, so they count the same way. A tap without a time starts a
    /// series.
    fn add(&mut self, time_ms: Option<f64>, at: Point, scale: f32, item: Option<usize>) -> bool {
        let gap = if self.max_gap_ms < 0.0 { multi_tap_gap_ms_default() } else { self.max_gap_ms };
        let (dx, dy, distance) = (at.x - self.last.x, at.y - self.last.y, MULTI_TAP_DISTANCE * scale);
        let follows = self.count > 0
            && time_ms.is_some_and(|t| t - self.last_ms <= gap)
            && dx * dx + dy * dy <= distance * distance
            && item == self.item;
        self.count = if follows { self.count + 1 } else { 1 };
        (self.last_ms, self.last, self.item) = (time_ms.unwrap_or(f64::NEG_INFINITY), at, item);
        if self.count < self.taps {
            return false;
        }
        self.count = 0;
        true
    }
}

/// A context menu request.
// Port: React ContextMenuEventArgs
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextMenu {
    /// The point on the canvas, in points.
    pub location: Point,
    /// The same point in pixels.
    pub pixels: Point,
    pub source: ContextMenuSource,
    /// The deepest control under the point with a `on_context_menu` handler; `None` for the
    /// app-level fallback.
    pub control: Option<ControlId>,
    /// The point inside `control`, in pixels from its drawing rect's origin.
    pub local: Point,
}

/// A change to the browser's history; the desktop has none.
// Port: React SkiaShell UseBrowserHistory
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryOp {
    /// `history.pushState({ depth }, "", hash)`; `None` keeps the URL, an empty hash gives the
    /// URL without one (pathname + search).
    Push { depth: u32, hash: Option<String> },
    /// `history.replaceState({ depth }, "", hash)`.
    Replace { depth: u32, hash: Option<String> },
    /// `history.back()`: the browser answers with `Control::on_history`.
    Back,
}

/// Timing of the drawn frames, for an app's diagnostics.
// Port: React Canvas.FrameTime / FPS
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Milliseconds the last frame took on the CPU: input, animators, layout, paint; no GPU flush.
    pub frame_time_ms: f32,
    /// Frames drawn during the last second of the frame clock (the last value while idle).
    pub fps: u32,
}

/// The picture of a drawn frame of the app's window (`Cx::take_screenshot`, DrawnUI
/// `TakeScreenShot`): RGBA, 8 bits per channel, not premultiplied, rows `width * 4` bytes.
/// It can be sent to another thread: encode and write it there.
#[derive(Clone)]
pub struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Screenshot {
    /// The picture as a PNG file's bytes; `None` when it cannot be encoded. Encoding takes a
    /// while for a big window: call it off the UI thread.
    pub fn encode_png(&self) -> Option<Vec<u8>> {
        use skia_safe::{AlphaType, ColorType, Data, EncodedImageFormat, ImageInfo, images};
        let info = ImageInfo::new((self.width as i32, self.height as i32), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let image = images::raster_from_data(&info, Data::new_copy(&self.rgba), self.width as usize * 4)?;
        image.encode(None, EncodedImageFormat::PNG, None).map(|data| data.as_bytes().to_vec())
    }
}

/// ARIA role and live-region names for `accessibility_role` / `accessibility_live` (DrawnUI Aria).
pub struct Aria;
impl Aria {
    pub const BUTTON: &'static str = "button";
    pub const LINK: &'static str = "link";
    pub const CHECKBOX: &'static str = "checkbox";
    pub const RADIO: &'static str = "radio";
    pub const SWITCH: &'static str = "switch";
    pub const SLIDER: &'static str = "slider";
    pub const SPIN_BUTTON: &'static str = "spinbutton";
    pub const TEXT_BOX: &'static str = "textbox";
    pub const SEARCH_BOX: &'static str = "searchbox";
    pub const COMBO_BOX: &'static str = "combobox";
    pub const LIST_BOX: &'static str = "listbox";
    pub const OPTION: &'static str = "option";
    pub const TAB: &'static str = "tab";
    pub const TAB_PANEL: &'static str = "tabpanel";
    pub const TAB_LIST: &'static str = "tablist";
    pub const MENU: &'static str = "menu";
    pub const MENU_ITEM: &'static str = "menuitem";
    pub const MENU_ITEM_CHECKBOX: &'static str = "menuitemcheckbox";
    pub const MENU_ITEM_RADIO: &'static str = "menuitemradio";
    pub const SCROLL_BAR: &'static str = "scrollbar";
    pub const TEXT: &'static str = "text";
    pub const HEADING: &'static str = "heading";
    pub const IMG: &'static str = "img";
    pub const LIST: &'static str = "list";
    pub const LIST_ITEM: &'static str = "listitem";
    pub const SEPARATOR: &'static str = "separator";
    pub const PROGRESS_BAR: &'static str = "progressbar";
    pub const TOOLTIP: &'static str = "tooltip";
    pub const DIALOG: &'static str = "dialog";
    pub const ALERT_DIALOG: &'static str = "alertdialog";
    pub const STATUS: &'static str = "status";
    pub const ALERT: &'static str = "alert";
    pub const GROUP: &'static str = "group";
    pub const REGION: &'static str = "region";
    pub const NAVIGATION: &'static str = "navigation";
    pub const MAIN: &'static str = "main";
    pub const GRID: &'static str = "grid";
    pub const TOOLBAR: &'static str = "toolbar";
    pub const RADIO_GROUP: &'static str = "radiogroup";
    pub const MENU_BAR: &'static str = "menubar";
    /// Keeps the control out of the accessibility tree.
    pub const PRESENTATION: &'static str = "presentation";
    /// Not ARIA: a SkiaScroll's node in a screen reader's tree, which pages it (VoiceOver's
    /// three-finger swipe, TalkBack's scroll forward / back). The browser overlay leaves it out.
    pub const SCROLL_VIEW: &'static str = "scrollview";
    pub const LIVE_POLITE: &'static str = "polite";
    pub const LIVE_ASSERTIVE: &'static str = "assertive";
}

/// One laid-out text line of a control with `accessibility_text_selectable`, in points from
/// the node's top-left.
// Port: React AccessibilityTextLine
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibilityTextLine {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    /// The font alias and its fallbacks, comma-separated.
    pub font_family: String,
    pub font_weight: i32,
    /// Points.
    pub font_size: f32,
}

/// The value of a range control (a slider, a progress bar): what a screen reader reads and
/// adjusts. UI Automation RangeValue, NSAccessibility value, aria-valuenow / min / max / valuetext.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibilityValue {
    pub now: f64,
    pub min: f64,
    pub max: f64,
    /// One Increment / Decrement (an arrow key).
    pub step: f64,
    /// Spoken instead of the number when not empty: "65%", "20 – 80".
    pub text: String,
}

/// One control of the accessibility snapshot: what the host's overlay
/// renders as an ARIA element over the canvas.
// Port: React AccessibilityNode
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibilityNode {
    /// Stable identity for the overlay; `App::accessibility_activate` takes it.
    pub id: u32,
    pub control: ControlId,
    pub role: std::borrow::Cow<'static, str>,
    pub label: String,
    pub hint: String,
    /// On the canvas, in points.
    pub rect: Rect,
    /// A tab stop that Enter, Space or a click activates.
    pub can_interact: bool,
    pub is_pressed: Option<bool>,
    /// aria-expanded (`accessibility_is_expanded`).
    pub is_expanded: Option<bool>,
    /// A range control's value.
    pub value: Option<AccessibilityValue>,
    /// A text field's typed text, read as its value (its name is its label or placeholder).
    /// Empty for a password field.
    pub text_value: String,
    /// A scroll's node: the axes its content can move along (horizontal, vertical).
    pub scrolls: (bool, bool),
    pub live: std::borrow::Cow<'static, str>,
    /// Its text lines when the control has `accessibility_text_selectable`; empty otherwise.
    pub text_lines: Vec<AccessibilityTextLine>,
    /// The nearest node above it (`id`), `None` under the root: a screen reader's tree nests
    /// a card's items in it (the web overlay is flat).
    pub parent: Option<u32>,
    /// The arrow-key group it is in: the group's `id` and the control index of the group's item
    /// holding it. An overlay keeps a group one Tab stop with it (roving tabindex).
    pub group: Option<(u32, u32)>,
    /// The active modal (`accessibility_modal`): read as a modal dialog (aria-modal).
    pub modal: bool,
    /// The control has an `on_context_menu` handler: a screen reader offers "show menu" on it.
    pub has_context_menu: bool,
    /// A password field (`Control::accessibility_is_password`): its text is never given out.
    pub is_password: bool,
}

/// A role a user operates (a button, a field, a toggle...): one that takes no input is read as
/// unavailable (aria-disabled, UI Automation IsEnabled false).
/// Roles whose content is their look, not more nodes (ARIA "children presentational"): a screen
/// reader says the control's name once, never the texts inside it again. A link, a group, a list
/// keep their content (DrawnUi.Net Aria.ChildrenArePresentational).
pub(crate) fn children_presentational(role: &str) -> bool {
    matches!(
        role,
        Aria::BUTTON | Aria::CHECKBOX | Aria::RADIO | Aria::SWITCH | Aria::TAB | Aria::OPTION | Aria::SLIDER | Aria::PROGRESS_BAR | "meter" | "scrollbar" | Aria::SEPARATOR | Aria::IMG | Aria::MENU_ITEM_CHECKBOX | Aria::MENU_ITEM_RADIO
            // What a text field draws (typed text, placeholder, password dots) is the field itself.
            | Aria::TEXT_BOX | Aria::SEARCH_BOX
    )
}

pub(crate) fn is_control_role(role: &str) -> bool {
    matches!(
        role,
        Aria::BUTTON | Aria::LINK | Aria::CHECKBOX | Aria::RADIO | Aria::SWITCH | Aria::SLIDER | Aria::SPIN_BUTTON | Aria::TEXT_BOX | Aria::SEARCH_BOX | Aria::COMBO_BOX | Aria::OPTION | Aria::TAB | Aria::MENU_ITEM | Aria::MENU_ITEM_CHECKBOX | Aria::MENU_ITEM_RADIO
    )
}

/// A text or a heading inside the node says its name: the node is not named again (a card and
/// its title). A selectable text stays itself.
pub(crate) fn said_by_child(nodes: &[AccessibilityNode], node: &AccessibilityNode) -> bool {
    // A dialog keeps its name though its title says it too (aria-labelledby drawn): readers say
    // "Settings, dialog" as they enter it, then read the title.
    if node.role == Aria::DIALOG || node.role == Aria::ALERT_DIALOG {
        return false;
    }
    nodes.iter().any(|c| c.parent == Some(node.id) && (c.role == Aria::TEXT || c.role == Aria::HEADING) && c.text_lines.is_empty() && c.label == node.label)
}

/// The matrix a control is drawn with before its own (`build_accessibility` seeds a subtree with it):
/// every render matrix and scroll offset above it.
fn matrix_above(tree: &Tree, id: ControlId) -> Matrix {
    let mut path = Vec::new();
    let mut at = tree.parent(id);
    while let Some(p) = at {
        path.push(p);
        at = tree.parent(p);
    }
    let mut matrix = Matrix::new_identity();
    for &p in path.iter().rev() {
        if let Some(own) = tree.render.get(p.index as usize).and_then(|r| r.matrix) {
            matrix = Matrix::concat(&matrix, &own);
        }
        if let Some(base) = tree.base(p) {
            matrix.pre_translate(base.content_offset);
        }
    }
    matrix
}

/// `a` is drawn over `b`: deeper than it, or after it under their common parent (z_index, then
/// order).
fn drawn_over(tree: &Tree, a: ControlId, b: ControlId) -> bool {
    let path = |id: ControlId| {
        let mut out = vec![id];
        while let Some(p) = tree.parent(*out.last().unwrap()) {
            out.push(p);
        }
        out.reverse();
        out
    };
    let (pa, pb) = (path(a), path(b));
    let common = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
    match (pa.get(common), pb.get(common)) {
        (Some(_), None) => true,
        (None, _) => false,
        (Some(&ca), Some(&cb)) => {
            let siblings = tree.children(pa[common - 1]);
            let key = |c: ControlId| (tree.base(c).map_or(0, |b| b.p.z_index), siblings.iter().position(|s| *s == c).unwrap_or(0));
            key(ca) > key(cb)
        }
    }
}

/// Wheel events less than this apart are one gesture (DrawnUI WheelGestureGapMs): a spin stays on
/// the scroll it started on, also once that one reached its end; the next spin goes to what is
/// under the pointer again (the page).
const WHEEL_GESTURE_GAP_MS: f64 = 300.0;

/// How long the keyboard waits for a closed dialog's opener to take input again.
const FOCUS_RETURN_WAIT_MS: f64 = 1000.0;

/// Where the keyboard goes when the active modal changed (`Ui::modal_focus`).
enum ModalFocus {
    /// A modal became active: into it, when the keyboard is in use.
    Into(ControlId),
    /// The modals went (the first one opened first): back to this control, when the keyboard was
    /// in one of them or nowhere.
    Back { gone: Vec<ControlId>, to: Option<ControlId> },
}

/// The pointer's own finger among the fingers (`Ui::pointer_finger` ids are the host's).
const POINTER_FINGER: u64 = u64::MAX;

type UiKeyHandler<S> = Box<dyn FnMut(&mut S, &KeyEvent<'_>, &mut Cx<'_>) -> bool>;
type UiFullscreenHandler<S> = Box<dyn FnMut(&mut S, bool, &mut Cx<'_>)>;

/// Queued pointer input: kind, button, a finger, location, arrival time in ms, `Some(id)` for a
/// finger other than the one that drives the pointer, the popup window it came from.
type PointerInput = (PointerKind, MouseButton, bool, Point, f64, Option<u64>, Option<u32>);

/// The system's light or dark appearance (`Ui::on_system_theme_changed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemTheme {
    Light,
    Dark,
}

/// The GPU warm-up of the first screen (`Ui::draw`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Warm {
    Waiting,
    Due,
    Done,
}

pub struct Ui<S: 'static> {
    pub tree: Tree,
    pub state: S,
    pub fonts: Fonts,
    /// Painted under the root control.
    pub background: Color,
    /// GPU or CPU (DrawnUI `Canvas.RenderingMode`), read by the host before the first frame.
    rendering_mode: RenderingModeType,
    /// The GPU API, read by the host before its window has a surface.
    gpu_backend: GpuBackend,
    /// Desktop OpenGL: Skia may reorder the frame's GPU work (`gpu_reorder`).
    gpu_reorder: bool,
    /// DrawnUI `Canvas.Gestures`, read by the browser host at start.
    gestures: GesturesMode,
    input: VecDeque<PointerInput>,
    touch_filter: Option<Box<dyn FnMut(&mut S, Option<u64>, PointerKind, f32, f32) -> bool>>,
    gesture_finger: Option<u64>,
    recognizer: Recognizer,
    /// The touch press (its `Recognizer::last_press_ms`) whose long press raised the context menu,
    /// and whether it was taken: one menu per press, also where the browser raises its own.
    touch_menu: Option<(f64, bool)>,
    /// The fingers down, for pinch and turn (`Gesture::manipulation`).
    fingers: Multitouch,
    /// The control that consumed the current gesture keeps receiving it until it lets go.
    owner: Option<ControlId>,
    state_dirty: bool,
    /// Fonts the host loads: (alias, url, weight, the first layout waits for it).
    /// Alias, url, weight, whether the first layout waits for it, whether it came from the page.
    font_urls: Vec<(String, String, i32, bool, bool)>,
    /// Registered fonts the host has not delivered yet. Nothing is laid out before they arrive.
    fonts_pending: usize,
    /// The GPU warm-up of the first screen (see `draw`).
    warm: Warm,
    scale: f32,
    fps: Fps,
    /// DrawnUI `Super.InsetsChanged`: the host reported another safe area.
    insets_handler: Option<Box<dyn FnMut(&mut S, crate::types::Thickness, &mut Cx<'_>)>>,
    /// DrawnUI `AccessibilityManager.FocusChanged`, and the focus it last reported.
    focus_handler: Option<Box<dyn FnMut(&mut S, Option<ControlId>, &mut Cx<'_>)>>,
    focus_seen: Option<ControlId>,
    /// The modifiers and held keys.
    // Port: React KeyboardManager
    pub keyboard: Keyboard,
    /// The host said the next wheel asks to zoom (`App::wheel_zoom`).
    wheel_zoom_next: bool,
    wheel_pixels_next: bool,
    /// App-level key handlers (React KeyboardManager subscribers), run after the focused control.
    key_down: Vec<UiKeyHandler<S>>,
    key_up: Vec<UiKeyHandler<S>>,
    key_char: Vec<UiKeyHandler<S>>,
    /// The app-level context menu fallback (React Canvas.ContextMenu).
    context_menu: Option<Box<dyn FnMut(&mut S, &ContextMenu, &mut Cx<'_>) -> bool>>,
    /// Runs when the page or window is hidden or shown (`on_visibility_changed`).
    visibility: Option<Box<dyn FnMut(&mut S, bool, &mut Cx<'_>)>>,
    /// Runs when the canvas size changes (`on_canvas_resized`).
    resized: Option<Box<dyn FnMut(&mut S, Size, &mut Cx<'_>)>>,
    /// The host reported other safe-area insets: the resize handler runs again.
    insets_changed: bool,
    /// Frame clock times of the frames of the last second, oldest first (`FrameStats::fps`).
    frame_times: VecDeque<f64>,
    /// What `prepare` left for the paint of the same frame: its time, the content rect, when the
    /// frame's work started, whether a tree was laid out.
    prepared: Option<(f64, Rect, std::time::Instant, bool)>,
    /// `layout_tick` found something to draw: the next frame draws that layout.
    reuse_prepared: bool,
    /// When the frame being drawn finished its layout (`prepare`).
    laid_out_at: Option<std::time::Instant>,
    /// The controls under the mouse, root first (DrawnUI IsPointerOver), and the list being
    /// collected by the current hover route; swapped, never reallocated.
    over: Vec<ControlId>,
    over_next: Vec<ControlId>,
    /// The controls under the mouse that take hover (DrawnUI HoveredControls), root first, and
    /// the list being built; swapped, never reallocated.
    hovered: Vec<ControlId>,
    hovered_next: Vec<ControlId>,
    /// Where the mouse was last seen over the canvas (`None` = it left).
    last_pointer: Option<Point>,
    /// A scroll, carousel or drawer moved its content in the last frame: hover waits.
    hover_paused: bool,
    /// `Tree::visibility_epoch` as hover last looked for hidden hovered controls.
    hover_visibility: u64,
    cursor: Cursor,
    cursor_changed: bool,
    /// The last text input area told to the host (`None` = closed), and whether it changed.
    text_input: Option<Rect>,
    text_input_changed: bool,
    /// The soft keyboard as the host last told: the visible part of the canvas (top, bottom,
    /// pixels); the bottom is infinite when it closed.
    soft_keyboard: Option<(f32, f32)>,
    /// The canvas (width, height, pixels) and safe area the scroll was last adapted for.
    keyboard_canvas: (f32, f32, crate::types::Thickness),
    /// A tap on the focused text field asked its soft keyboard to show again.
    keyboard_reshow: bool,
    /// The scroll given room for the keyboard, and the field the keyboard was last adapted for.
    keyboard_scroll: Option<ControlId>,
    keyboard_field: Option<ControlId>,
    /// When the accessibility snapshot (`Tree::accessibility`) was built, and whether the host
    /// has not seen it yet.
    accessibility_built_ms: f64,
    accessibility_changed: bool,
    /// The host renders the snapshot (the web overlay); off, nothing is built.
    accessibility_on: bool,
    /// A frame was drawn inside the interval: the snapshot may be behind it.
    accessibility_stale: bool,
    /// The walk's stack and the next snapshot, kept for their allocations.
    /// The snapshot walk: control, matrix, nearest node above, inside a control whose children
    /// are presentational.
    accessibility_stack: Vec<(ControlId, Matrix, Option<u32>, bool, bool, Option<Rect>)>,
    /// The host has no keyboard navigation of its own (`Host::keyboard_navigation`).
    keyboard_navigation: bool,
    /// The focus ring shows: the keyboard moved the focus; a pointer press hides it.
    focus_ring: bool,
    /// Per arrow-key group, the item the keyboard was on (C# NoteFocus): Tab comes back to it.
    group_items: Vec<(ControlId, ControlId)>,
    /// The engine moved the keyboard to this node (an arrow in a group): the web overlay moves
    /// the page's focus there.
    keyboard_moved: Option<u32>,
    accessibility_next: Vec<AccessibilityNode>,
    /// Snapshots that differed from the one before (React AccessibilityManager.Changed).
    accessibility_revision: u32,
    /// Roles by control type (`default_accessibility_role`).
    accessibility_roles: Vec<(std::any::TypeId, &'static str)>,
    /// Children sorted by z order while the router walks them (`Routing::by_z`).
    by_z: Vec<ControlId>,
    /// The host shows popup windows in windows of their own (`Host::popup_windows_on`); else
    /// they are drawn on the canvas.
    popup_windows_on: bool,
    /// The screen the first shell showed at the last frame (`Some("")`: its root), for the tab title.
    shown_route: Option<String>,
    /// The newest popup that had its chance to take the keyboard (`focus_opened_popup`).
    popups_focused: u32,
    /// The tooltip under the mouse (`tooltip.rs`).
    tip: tooltip::Tip,
    /// The popup window the input being routed came from (`None`: the app's window).
    input_popup: Option<u32>,
    /// The popup window the press began in, and the one the mouse is over.
    press_popup: Option<u32>,
    hover_popup: Option<u32>,
    /// A press outside the popups closed them: the rest of that press goes nowhere (native menus).
    eating_press: bool,
    /// The control that used the last wheel event, its time and axis: the events of one spin stay
    /// on it (`WHEEL_GESTURE_GAP_MS`).
    wheel_latch: Option<(ControlId, f64, bool)>,
    /// When the mouse left the last window it was over (`close_on_pointer_leave`).
    left_all_at: Option<f64>,
    /// Runs when the app's window gets or loses the keyboard (`on_window_focus`).
    window_focus: Option<Box<dyn FnMut(&mut S, bool, &mut Cx<'_>)>>,
    /// Runs when the system's light / dark appearance is known and when it changes.
    system_theme: Option<Box<dyn FnMut(&mut S, SystemTheme, &mut Cx<'_>)>>,
    /// Runs when the app fills the screen or goes back to its window (`on_fullscreen_changed`).
    fullscreen: Option<UiFullscreenHandler<S>>,
    /// Runs for each popup window that closed (`on_popup_window_closed`).
    popup_closed: Option<Box<dyn FnMut(&mut S, PopupId, &mut Cx<'_>)>>,
    /// `on_app_closing`.
    app_closing: Option<Box<dyn FnMut(&mut S, &mut Cx<'_>) -> bool>>,
    /// Runs after each frame of the app's window (`on_after_frame`).
    #[cfg(feature = "designer")]
    after_frame: Option<Box<dyn FnMut(&mut Ui<S>, &mut Frame)>>,
    /// The active modal (`accessibility_modal`) the snapshot keeps to.
    active_modal: Option<ControlId>,
    /// An item of a recycled group a key asked for, not drawn yet: scrolled in, then focused.
    group_request: Option<GroupRequest>,
    /// A carousel the keyboard or a screen reader turned: the focus goes to the first control of
    /// its new slide once the snapshot has it.
    carousel_turned: Option<ControlId>,
    /// The recycled layout, item index and row the accessibility focus is in, when it is in one.
    focus_item: Option<(ControlId, usize, ControlId)>,
    /// A recycled layout and the item index the focus had when its row was given to another item:
    /// the next group key goes on from that item.
    parked_item: Option<(ControlId, usize)>,
    /// A main-button mouse press that may select text across labels (`text_drag`).
    text_drag: Option<text_drag::TextDrag>,
    /// `mark_key_handled`: the key a host used itself, for its next Down.
    key_marked: Option<InputKey>,
    /// A screen reader reads the app (`set_screen_reader_running`): true until a host says.
    screen_reader: bool,
    /// The last snapshot order (controls) that still held the control with the keyboard: when it
    /// goes away, the keyboard goes on from its place there.
    focus_order: Vec<(ControlId, Option<u32>)>,
    /// The modals that were active, oldest first, with where the keyboard was as each came.
    modal_stack: Vec<(ControlId, Option<ControlId>)>,
    /// A modal the keyboard goes into once something in it takes input, until this time (its
    /// buttons can show a moment after it).
    modal_into: Option<(ControlId, f64)>,
}

/// The FPS overlay: frames per second over the last half second of frames drawn one after the
/// other, whatever asked for them (an animation, a scroll, input, data from another thread
/// through the `Waker`, C# counts every canvas frame). Frames are drawn on demand: a frame after
/// a pause starts the count again, so an idle app keeps the last number measured.
#[derive(Default)]
struct Fps {
    on: bool,
    /// The last frame ended asking for the next one.
    chained: bool,
    /// When the last frame was drawn.
    last_ms: f64,
    since_ms: f64,
    frames: u32,
    value: f32,
    /// The value the SkiaLabelFps labels show.
    shown: f32,
}

impl Fps {
    /// A frame further than this from the previous one, which did not ask for it, follows a pause:
    /// slower than 10 frames per second is not a frame rate.
    const PAUSE_MS: f64 = 100.0;

    /// Counts the frame; the value changes every half second of frames in a row.
    fn measure(&mut self, time_ms: f64) {
        let paused = !self.chained && time_ms - self.last_ms > Self::PAUSE_MS;
        self.last_ms = time_ms;
        if paused {
            (self.since_ms, self.frames) = (time_ms, 0);
        }
        self.frames += 1;
        let span = time_ms - self.since_ms;
        if span >= 500.0 {
            self.value = ((self.frames - 1) as f64 * 1000.0 / span) as f32;
            (self.since_ms, self.frames) = (time_ms, 1);
        }
    }

    fn draw(&mut self, canvas: &Canvas, fonts: &Fonts, height: f32, scale: f32) {
        let Some(font) = fonts.font("", 16.0 * scale) else { return };
        let text = if self.value > 0.0 { format!("FPS {:.0}", self.value) } else { "FPS -".to_owned() };
        let (text_width, _) = font.measure_str(&text, None);
        // Bottom left, 8 points from the edges: the top corners belong to the shell's buttons.
        let pill = Rect::from_xywh(8.0 * scale, height - 34.0 * scale, text_width + 20.0 * scale, 26.0 * scale);
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(Color::from_argb(220, 0, 0, 0));
        canvas.draw_rrect(RRect::new_rect_xy(pill, 6.0 * scale, 6.0 * scale), &paint);
        paint.set_color(Color::from_argb(255, 80, 255, 120));
        canvas.draw_str(text, (pill.left + 10.0 * scale, pill.top + 19.0 * scale), &font, &paint);
    }
}

impl<S: 'static> Ui<S> {
    /// Builds the tree once. `build` gets the state so it can store handles with `assign`.
    pub fn new<B: Into<Detached>>(mut state: S, build: impl FnOnce(&mut S) -> B) -> Self {
        let mut tree = Tree::default();
        tree.mount(None, build(&mut state));
        Self {
            tree,
            state,
            fonts: Fonts::default(),
            background: Color::TRANSPARENT,
            rendering_mode: RenderingModeType::Accelerated,
            gpu_backend: GpuBackend::Auto,
            gpu_reorder: false,
            gestures: GesturesMode::Enabled,
            input: VecDeque::new(),
            touch_filter: None,
            gesture_finger: None,
            recognizer: Recognizer::default(),
            touch_menu: None,
            fingers: Multitouch::default(),
            owner: None,
            state_dirty: true,
            font_urls: Vec::new(),
            fonts_pending: 0,
            warm: Warm::Waiting,
            scale: 1.0,
            fps: Fps::default(),
            insets_handler: None,
            focus_handler: None,
            focus_seen: None,
            keyboard: Keyboard::default(),
            wheel_zoom_next: false,
            wheel_pixels_next: false,
            key_down: Vec::new(),
            key_up: Vec::new(),
            key_char: Vec::new(),
            context_menu: None,
            resized: None,
            visibility: None,
            insets_changed: false,
            frame_times: VecDeque::with_capacity(256),
            prepared: None,
            reuse_prepared: false,
            laid_out_at: None,
            over: Vec::with_capacity(32),
            over_next: Vec::with_capacity(32),
            hovered: Vec::with_capacity(8),
            hovered_next: Vec::with_capacity(8),
            last_pointer: None,
            hover_paused: false,
            hover_visibility: 0,
            cursor: Cursor::Default,
            cursor_changed: false,
            text_input: None,
            text_input_changed: false,
            soft_keyboard: None,
            keyboard_canvas: Default::default(),
            keyboard_reshow: false,
            keyboard_scroll: None,
            keyboard_field: None,
            accessibility_built_ms: f64::NEG_INFINITY,
            accessibility_changed: false,
            accessibility_on: false,
            accessibility_stale: false,
            accessibility_stack: Vec::new(),
            keyboard_navigation: false,
            focus_ring: false,
            group_items: Vec::new(),
            keyboard_moved: None,
            accessibility_next: Vec::new(),
            accessibility_revision: 0,
            accessibility_roles: Vec::new(),
            by_z: Vec::new(),
            popup_windows_on: false,
            shown_route: None,
            popups_focused: 0,
            tip: Default::default(),
            input_popup: None,
            press_popup: None,
            hover_popup: None,
            eating_press: false,
            wheel_latch: None,
            left_all_at: None,
            window_focus: None,
            system_theme: None,
            fullscreen: None,
            popup_closed: None,
            app_closing: None,
            #[cfg(feature = "designer")]
            after_frame: None,
            active_modal: None,
            group_request: None,
            carousel_turned: None,
            focus_item: None,
            parked_item: None,
            text_drag: None,
            key_marked: None,
            screen_reader: true,
            focus_order: Vec::new(),
            modal_stack: Vec::new(),
            modal_into: None,
        }
    }

    /// Registers a font the host loads (a file on the desktop, a fetch on the web), at the
    /// regular weight. The first font registered is the default one; nothing is laid out before
    /// it arrived.
    pub fn font(self, alias: &str, url: &str) -> Self {
        self.font_weight(alias, url, 400)
    }

    /// Registers a face of a family at a weight (100..900), loaded by the host like `font`:
    /// `font_weight` and bold on a label pick the nearest registered weight (DrawnUI
    /// `fonts.AddFont(source, alias, weight)`).
    pub fn font_weight(mut self, alias: &str, url: &str, weight: i32) -> Self {
        // Registration order decides the default font, not the order the files arrive in.
        self.fonts.register(alias);
        self.font_urls.push((alias.to_owned(), url.to_owned(), weight, true, false));
        self.fonts_pending += 1;
        self
    }

    /// Registers a font the first layout does not wait for (a large emoji or symbols font named
    /// in `font_family_fallback`): texts are measured again when it arrives. Register the fonts
    /// the first layout needs before it, or it could become the default font.
    pub fn font_fallback(mut self, alias: &str, url: &str) -> Self {
        self.font_urls.push((alias.to_owned(), url.to_owned(), 400, false, false));
        self
    }

    /// A host without a fetch of its own (the headless one): the fonts registered by path that
    /// `read` finds, handed over as a host does. One it does not find stays waiting (a test hands
    /// it over with `App::asset(index, bytes)`, the index being its registration order).
    pub(crate) fn load_font_files(&mut self, read: impl Fn(&str) -> Option<Vec<u8>>) {
        let urls: Vec<(usize, String)> = self.font_urls.iter().enumerate().filter(|(_, f)| !f.4).map(|(i, f)| (i, f.1.clone())).collect();
        for (index, url) in urls {
            if let Some(bytes) = read(&url) {
                App::asset(self, index as u32, bytes);
            }
        }
    }

    /// Registers a font from bytes already in memory.
    pub fn font_bytes(mut self, alias: &str, bytes: &[u8]) -> Self {
        self.fonts.add(alias, bytes);
        self
    }

    /// Registers text-symbol fonts that fill what most text fonts lack: arrows, math operators,
    /// geometric shapes, letterlike and technical symbols (Noto Sans Math subset, alias
    /// `FontSymbols`), misc symbols and dingbats (Noto Sans Symbols 2 subset, alias `FontSymbols2`);
    /// about 285 KB, built into the app only when it calls this. Name them in a label's
    /// `font_family_fallback("FontSymbols, FontSymbols2")` (DrawnUI `fonts.AddSymbols()`). The
    /// browser has no system fonts, so there they are the way to show such characters.
    pub fn add_symbols(self) -> Self {
        self.font_bytes("FontSymbols", include_bytes!("../fonts/NotoSansMathSymbols-Subset.ttf"))
            .font_bytes("FontSymbols2", include_bytes!("../fonts/NotoSansSymbols2-Subset.ttf"))
    }

    /// Registers a color emoji font (Noto Color Emoji subset: faces, hands and common symbols),
    /// alias `FontEmoji`, built into the app only when it calls this: about 990 KB in the browser
    /// (COLRv1), 185 KB elsewhere (COLRv0). Name it in a label's `font_family_fallback("FontEmoji")`
    /// (DrawnUI `fonts.AddEmojis()`).
    pub fn add_emojis(self) -> Self {
        #[cfg(target_os = "emscripten")]
        let bytes = include_bytes!("../fonts/NotoColorEmoji-Subset.ttf").as_slice();
        #[cfg(not(target_os = "emscripten"))]
        let bytes = include_bytes!("../fonts/NotoColorEmoji-Subset-COLRv0.ttf").as_slice();
        self.font_bytes("FontEmoji", bytes)
    }

    /// Loads image sources from the start, ahead of the page that shows them, so it opens with its
    /// pictures (DrawnUI `PreloadImages` at app start). They go to the host after everything a
    /// control waits for, and stay cached like any loaded picture.
    pub fn preload_images<I: AsRef<str>>(mut self, sources: impl IntoIterator<Item = I>) -> Self {
        self.tree.images.preload(sources);
        self
    }

    pub fn background(mut self, color: Color) -> Self {
        self.background = color;
        self
    }

    /// Where the canvas draws: Accelerated (the default) draws on the
    /// GPU; Default draws each frame on the CPU, caches as CPU bitmaps. Read once, before the
    /// first frame. A browser without WebGL2 draws on the CPU whatever is set.
    pub fn rendering_mode(mut self, mode: RenderingModeType) -> Self {
        self.rendering_mode = mode;
        self
    }

    /// The GPU API: Auto (the default) is Vulkan on Android with OpenGL ES where Vulkan cannot
    /// be made, the platform's own elsewhere. On Android the system property `debug.drawnui.gpu`
    /// (`gl` or `vulkan`, `adb shell setprop`) overrides it, for tests and benchmarks.
    pub fn gpu_backend(mut self, backend: GpuBackend) -> Self {
        self.gpu_backend = backend;
        self
    }

    /// Desktop OpenGL (Windows, Linux): lets Skia reorder the GPU work of a frame to draw it in
    /// fewer passes (Skia's `reduceOpsTaskSplitting`). Off by default: the work runs in the order
    /// it was drawn, as Chrome runs Skia, because some GL drivers then leave stale pixels in
    /// Image caches recorded again while their size changes. On, frames that record many Image
    /// caches at once take about 1 ms less (measured on a 1000-icon grid resized every frame).
    /// Other GPU APIs and the browser always use Skia's default. Read once, before the first frame.
    pub fn gpu_reorder(mut self, on: bool) -> Self {
        self.gpu_reorder = on;
        self
    }

    /// DrawnUI `Canvas.Gestures`. Enabled (the default) shares with the page what the app does not
    /// use; Lock makes the canvas own every touch in the browser (no page scroll, bounce, Safari's
    /// pull-down or text selection starting on it): for full-screen apps and games. Read once, at
    /// start; the native hosts ignore it.
    pub fn gestures(mut self, mode: GesturesMode) -> Self {
        self.gestures = mode;
        self
    }

    /// DrawnUI `MobileIsFullscreen`, every platform with a safe area (Android, iOS, a phone's
    /// browser). False, the default as in DrawnUI: the root is laid out inside the safe area and
    /// the strips under the system bars show the background. True: the root covers the whole
    /// screen, under the status and navigation bars; a `SkiaShell` keeps its bars and pages out
    /// of them, other content uses `Cx::safe_insets`. Either way `Cx::safe_insets` is the safe
    /// area the platform reports (DrawnUI `Super.Screen` insets). No effect without a safe area
    /// (the desktop).
    pub fn mobile_fullscreen(mut self, on: bool) -> Self {
        self.tree.mobile_fullscreen = on;
        self
    }

    /// DrawnUI `Super.InsetsChanged`: the platform reported another safe area (a phone turned, the
    /// navigation bar changed). Runs before the frame's layout; `Cx::safe_insets` has the new one.
    pub fn on_safe_insets_changed(mut self, f: impl FnMut(&mut S, crate::types::Thickness, &mut Cx<'_>) + 'static) -> Self {
        self.insets_handler = Some(Box::new(f));
        self
    }

    /// DrawnUI `AccessibilityManager.FocusChanged`: the keyboard focus (Tab, arrows) or a screen
    /// reader's cursor moved to another control, or off every control (`None`). Runs before the
    /// next frame's layout, once per change; `Cx::accessibility_focused` has the new one. A menu bar
    /// lets go here when the focus leaves it.
    pub fn on_accessibility_focus_changed(mut self, f: impl FnMut(&mut S, Option<ControlId>, &mut Cx<'_>) + 'static) -> Self {
        self.focus_handler = Some(Box::new(f));
        self
    }

    /// Shows the frames per second in the bottom left corner (8 points from the edges), above everything.
    pub fn show_fps(mut self, on: bool) -> Self {
        self.fps.on = on;
        self
    }

    /// A window-level key handler: every key down, after the
    /// focused control had it. True = used (the host keeps its default action away).
    // Port: React KeyboardManager.Subscribe
    pub fn on_key_down(mut self, f: impl FnMut(&mut S, &KeyEvent<'_>, &mut Cx<'_>) -> bool + 'static) -> Self {
        self.key_down.push(Box::new(f));
        self
    }

    /// A window-level key up handler.
    pub fn on_key_up(mut self, f: impl FnMut(&mut S, &KeyEvent<'_>, &mut Cx<'_>) -> bool + 'static) -> Self {
        self.key_up.push(Box::new(f));
        self
    }

    /// A window-level handler for typed text: `event.text`.
    // Port: React KeyChar
    pub fn on_key_char(mut self, f: impl FnMut(&mut S, &KeyEvent<'_>, &mut Cx<'_>) -> bool + 'static) -> Self {
        self.key_char.push(Box::new(f));
        self
    }

    /// The context menu fallback: runs when no control took the
    /// request. True = taken, the browser's own menu stays away.
    // Port: React Canvas.ContextMenu
    pub fn on_context_menu(mut self, f: impl FnMut(&mut S, &ContextMenu, &mut Cx<'_>) -> bool + 'static) -> Self {
        self.context_menu = Some(Box::new(f));
        self
    }

    /// Runs with the canvas size in points before the first layout and whenever it or the safe
    /// area (`Cx::safe_insets`) changes (a window resized, a phone turned), for a layout such as
    /// one column below 640 points; observers run after it. `Cx::canvas_size` gives the size in any handler.
    pub fn on_canvas_resized(mut self, f: impl FnMut(&mut S, Size, &mut Cx<'_>) + 'static) -> Self {
        self.resized = Some(Box::new(f));
        self
    }

    /// Runs when the page or window is hidden (`false`: a background tab, a minimized or covered
    /// window) or shown again. Observers run
    /// after it.
    /// How tooltips look and when they show (DrawnUI `TooltipStyle`).
    // Port: React Pong: `visibilitychange` pauses the game
    pub fn tooltip_style(mut self, style: TooltipStyle) -> Self {
        self.tree.tooltip_style = style;
        self
    }

    /// A control without a tooltip of its own shows its accessibility hint as its tooltip, else
    /// its accessibility label when it shows no text of its own (an icon button) (DrawnUI
    /// `Super.TooltipsFromAccessibility`). Off by default.
    pub fn tooltips_from_accessibility(mut self, on: bool) -> Self {
        self.tree.tooltips_from_accessibility = on;
        self
    }

    /// The app's closing step (desktop: Windows, macOS, Linux), before its window goes: the user
    /// clicked its close button, pressed Alt+F4 or Cmd+Q. Return true to let it close, false to keep
    /// it open: the app can ask "save first?" and end later with `Cx::close_app`. Without it the
    /// window closes at once. Phones and the browser have no such step: the system pauses or ends
    /// those apps (DrawnUI .NET `Super.OnNativeAppPaused` / `Destroyed`).
    pub fn on_app_closing(mut self, f: impl FnMut(&mut S, &mut Cx<'_>) -> bool + 'static) -> Self {
        self.app_closing = Some(Box::new(f));
        self
    }

    /// Runs for each popup window that closed, for any reason (an item picked, a press outside,
    /// Escape, the wheel, the window losing the keyboard, `Cx::close_popup_window`), before the
    /// next frame's observers: a menu bar unselects its title (DrawnUI `PopupWindowClosed`).
    /// Tooltips are not reported.
    pub fn on_popup_window_closed(mut self, f: impl FnMut(&mut S, PopupId, &mut Cx<'_>) + 'static) -> Self {
        self.popup_closed = Some(Box::new(f));
        self
    }

    /// Feature `designer`: runs after each frame of the app's window is drawn, before the host
    /// shows it, on the UI thread, with the app's `Ui`: a tool draws over the frame
    /// (`frame.surface.canvas()`), reads it (`frame.surface.image_snapshot()`), and applies the
    /// edits it queued (`ui.tree.set_prop`; the frame they ask for follows). Popup windows are drawn
    /// apart: `Ui::snapshot_popup`. While the window is minimized or covered the host draws no
    /// frame; `Waker::request_hidden_frame` asks for one off screen.
    #[cfg(feature = "designer")]
    pub fn on_after_frame(mut self, f: impl FnMut(&mut Ui<S>, &mut Frame) + 'static) -> Self {
        self.after_frame = Some(Box::new(f));
        self
    }

    /// DrawnUI `ArrowsStartKeyboardNavigation`: while nothing has the keyboard (or only a control
    /// behind the active modal), the first arrow key starts keyboard navigation, as Tab (Down,
    /// Right) or Shift+Tab (Up, Left) would. Off by default.
    pub fn arrows_start_keyboard_navigation(mut self, on: bool) -> Self {
        self.tree.arrows_start = on;
        self
    }

    /// Claim individual touches before gesture recognition, e.g. for simultaneous game controls.
    /// Coordinates are in canvas pixels. None identifies host primary contact. Return true for
    /// every event of a claimed contact through Up or Cancel. First unclaimed Down drives gestures.
    pub fn filter_touches(
        mut self,
        f: impl FnMut(&mut S, Option<u64>, PointerKind, f32, f32) -> bool + 'static,
    ) -> Self {
        self.touch_filter = Some(Box::new(f));
        self
    }

    /// Runs when the app's window gets the keyboard (`true`) or loses it to another app (`false`),
    /// once per change; opening or using a popup window of the app is not leaving it. Desktop: from
    /// the window's focus events, at once, so when a click on a background window activates it,
    /// this runs before that click's Down reaches any control (Windows and macOS give the focus
    /// before the click; an X11 window manager may give it after). Browser: window focus / blur.
    /// Phones: `true` when the app is shown, `false` when hidden. `Cx::window_focused` reads it.
    pub fn on_window_focus(mut self, f: impl FnMut(&mut S, bool, &mut Cx<'_>) + 'static) -> Self {
        self.window_focus = Some(Box::new(f));
        self
    }

    /// A named state the DrawnUI Designer can jump the app to (a level, a game state, a dialog):
    /// the designer lists it under the app's screens and runs it on a click; agents run it through
    /// the designer's MCP (`list_actions`, `run_action`). `path` names it with its groups,
    /// slash-separated: "Levels/Level 3" shows as "Level 3" under "Levels". The same path replaces
    /// an action where it is; the order is the order of declaration. It runs on the UI thread with
    /// the app state, as any handler. Only the names and closures are kept: nothing runs unless a
    /// designer asks (`Cx::add_designer_action` / `remove_designer_action` while the app runs).
    pub fn designer_action(mut self, path: impl Into<String>, run: impl FnMut(&mut S, &mut Cx<'_>) + 'static) -> Self {
        Cx { tree: &mut self.tree }.add_designer_action(path, run);
        self
    }

    /// The designer actions' paths, in the order declared (`designer_action`).
    pub fn designer_actions(&self) -> impl Iterator<Item = &str> {
        self.tree.designer_actions.iter().map(|(p, _)| p.as_str())
    }

    /// Changes with every action added, replaced or removed: a designer agent sends the list again
    /// when it differs from the one it sent.
    pub fn designer_actions_revision(&self) -> u32 {
        self.tree.designer_actions_revision
    }

    /// Runs the designer action with this path; false when there is none (or it is running).
    pub fn run_designer_action(&mut self, path: &str) -> bool {
        let Some(mut action) = self.tree.designer_actions.iter_mut().find(|(p, _)| p == path).and_then(|(_, a)| a.take()) else { return false };
        action(&mut self.state, &mut Cx { tree: &mut self.tree });
        // Back in its place, unless the action removed or replaced itself.
        if let Some(entry) = self.tree.designer_actions.iter_mut().find(|(p, a)| p == path && a.is_none()) {
            entry.1 = Some(action);
        }
        self.state_dirty = true;
        self.tree.needs_frame = true;
        self.apply_focus_request();
        true
    }

    /// Runs with the system's light or dark appearance: once when the host learns it (at start,
    /// before the first frame), then on every change (the user switched it in the system
    /// settings, or the system follows the time of day). `Cx::system_theme` reads it. Hosts:
    /// Windows, macOS (Metal window) and the browser (`prefers-color-scheme`); Linux where the
    /// desktop tells winit (Wayland, not X11); not iOS or Android yet. Without a handler nothing
    /// runs and nothing is drawn again.
    pub fn on_system_theme_changed(mut self, f: impl FnMut(&mut S, SystemTheme, &mut Cx<'_>) + 'static) -> Self {
        self.system_theme = Some(Box::new(f));
        self
    }

    /// Runs when the app fills the screen (true) or goes back to its window (false): after
    /// `Cx::set_fullscreen`, and when the user changes it (F11, the OS, the browser's Esc).
    /// `Cx::is_fullscreen` reads it. Hosts: Windows, macOS, Linux, the browser.
    pub fn on_fullscreen_changed(mut self, f: impl FnMut(&mut S, bool, &mut Cx<'_>) + 'static) -> Self {
        self.fullscreen = Some(Box::new(f));
        self
    }

    pub fn on_visibility_changed(mut self, f: impl FnMut(&mut S, bool, &mut Cx<'_>) + 'static) -> Self {
        self.visibility = Some(Box::new(f));
        self
    }

    /// Timing of the drawn frames.
    // Port: React Canvas.FrameTime / FPS
    pub fn frame_stats(&self) -> FrameStats {
        self.tree.frame_stats
    }

    /// Tells the app whether its host keeps a browser history (`Cx::has_history`); the web host
    /// turns it on, a test plays the browser with it and `Headless::take_history`.
    /// The browser tab's title when the first shell shows another screen than at the last call
    /// (C# SkiaShell.PageTitle): `(true, app title)` for a home screen without a title of its own
    /// (the page keeps the site's title), else `(false, "page - app")`.
    pub(crate) fn page_title_change(&mut self, app_title: &str) -> Option<(bool, String)> {
        let tree = &self.tree;
        let shell = tree.nodes.iter().flatten().find_map(|n| tree.find::<crate::controls::shell::SkiaShell>(n.id))?;
        let route = shell.navigation_stack().last().unwrap_or_default().to_owned();
        if self.shown_route.as_deref() == Some(route.as_str()) {
            return None;
        }
        let title = shell.page_title(&route, app_title);
        self.shown_route = Some(route);
        Some((title.is_none(), title.unwrap_or_else(|| app_title.to_owned())))
    }

    pub fn set_history_enabled(&mut self, on: bool) {
        self.tree.history_enabled = on;
    }

    /// The canvas in points, as of the last frame.
    pub fn canvas_size(&self) -> Size {
        self.tree.canvas_size
    }

    /// A handle another thread uses to mark controls dirty and wake the frame loop (`Cx::waker`).
    pub fn waker(&self) -> crate::Waker {
        self.tree.waker.clone()
    }

    /// Handlers and observers see this state; call after changing it from outside a handler.
    pub fn state_changed(&mut self) {
        self.state_dirty = true;
    }

    /// True when something changed since the last draw, an animator is running, or layout waits
    /// (`layout_due`): a host that knows `layout_due` runs a layout tick for that instead of a
    /// frame; a host that does not draws a frame, which does the same layout.
    pub fn needs_frame(&self) -> bool {
        self.needs_draw() || (self.tree.layout_due && self.fonts_pending == 0)
    }

    /// Something to draw: changed since the last draw, an animator running, input waiting.
    fn needs_draw(&self) -> bool {
        // Nothing is laid out, animated or routed before the fonts arrived: no frames while they
        // load (the host would draw empty frames back to back); the last one asks for the frame.
        if self.fonts_pending > 0 {
            return false;
        }
        let long_press = || self.recognizer.long_press_due().is_some_and(|due| due <= self.tree.time_ms);
        // A change under a hidden ancestor asks for no frame: nothing of it can be seen. Looked at
        // last, so nothing walks the tree while something else keeps the frames coming.
        let changed = || self.tree.queue.iter().any(|&id| !self.tree.hidden_above(id));
        self.state_dirty || self.tree.needs_frame || self.tree.waker.pending() || !self.input.is_empty() || animators::running(&self.tree) || long_press() || changed()
    }

    /// The frame time a sleeping animator, a timer, a pending long press or the accessibility
    /// snapshot wants the next frame at, when nothing else asks for one. The host draws a frame then.
    pub fn wake_at(&self) -> Option<f64> {
        // React OnFrameEnd: a frame inside the interval brings one more frame when it has passed.
        let accessibility = (self.accessibility_on && self.accessibility_stale).then(|| self.accessibility_built_ms + ACCESSIBILITY_INTERVAL_MS);
        let leave = self.left_all_at.filter(|_| self.tree.popups.iter().any(|p| p.options.close_on_pointer_leave));
        [animators::next_wake(&self.tree), self.recognizer.long_press_due(), accessibility, leave.map(|at| at + crate::popups::LEAVE_GRACE_MS), self.tooltip_due(), self.tree.images.next_retry()]
            .into_iter()
            .flatten()
            .filter(|t| *t > self.tree.time_ms)
            .min_by(f64::total_cmp)
    }

    /// `wake_at` without the wakes that only keep controls at rest alive (a caret blink): what the
    /// headless host's `settle` waits for.
    /// Only layout waits, nothing to draw (a MeasureVisible list measuring rows ahead at rest, as
    /// DrawnUI for .NET does on a thread): the host calls `layout_tick` at its next display tick instead
    /// of drawing a frame. A hidden window or tab runs none.
    pub fn layout_due(&self) -> bool {
        self.tree.layout_due && self.fonts_pending == 0 && !self.needs_draw()
    }

    /// Lays out at `time_ms` without drawing, inside the frame's budget. True when it changed
    /// something on screen: the host draws a frame then, which takes this layout.
    pub fn layout_tick(&mut self, width: f32, height: f32, scale: f32, time_ms: f64) -> bool {
        self.prepare(width, height, scale, time_ms);
        self.reuse_prepared = self.needs_draw();
        self.reuse_prepared
    }

    pub(crate) fn busy_wake_at(&self) -> Option<f64> {
        let accessibility = (self.accessibility_on && self.accessibility_stale).then(|| self.accessibility_built_ms + ACCESSIBILITY_INTERVAL_MS);
        let leave = self.left_all_at.filter(|_| self.tree.popups.iter().any(|p| p.options.close_on_pointer_leave));
        [animators::next_busy_wake(&self.tree), self.recognizer.long_press_due(), accessibility, leave.map(|at| at + crate::popups::LEAVE_GRACE_MS), self.tooltip_due(), self.tree.images.next_retry()]
            .into_iter()
            .flatten()
            .filter(|t| *t > self.tree.time_ms)
            .min_by(f64::total_cmp)
    }

    /// What `Cx::postpone_before_draw` queued; what those queue runs at the frame after.
    fn run_postponed(&mut self) {
        if self.tree.postponed.is_empty() {
            return;
        }
        let mut run = std::mem::take(&mut self.tree.postponed);
        for f in run.drain(..) {
            f(&mut self.state, &mut Cx { tree: &mut self.tree });
        }
        if self.tree.postponed.is_empty() {
            self.tree.postponed = run;
        }
        self.state_dirty = true;
    }

    /// The marks other threads made through the waker since the last frame.
    fn apply_woken(&mut self) {
        let waker = self.tree.waker.clone();
        if crate::fiddle::run(&mut self.state, &mut Cx { tree: &mut self.tree }, &waker) {
            self.state_dirty = true;
        }
        let mut woken = std::mem::take(&mut self.tree.woken);
        self.tree.waker.take(&mut woken);
        for (id, dirty) in woken.drain(..) {
            self.tree.invalidate(id, dirty);
        }
        self.tree.woken = woken;
    }

    /// Queues pointer input (pixels) of the left button; it is processed at the start of the next
    /// draw. `time_ms` is when it arrived, on the frame clock: velocities come from it, not from
    /// the frame it lands in.
    pub fn pointer(&mut self, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        self.pointer_button(kind, MouseButton::Left, x, y, time_ms);
    }

    /// Queues pointer input of any button. Hover moves are coalesced: only the last one before a
    /// frame is routed.
    pub fn pointer_button(&mut self, kind: PointerKind, button: MouseButton, x: f32, y: f32, time_ms: f64) {
        self.queue_pointer(kind, button, false, x, y, time_ms, None);
    }

    /// Queues the input of a finger (`Gesture::touch`), as `pointer`.
    pub fn pointer_touch(&mut self, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        self.queue_pointer(kind, MouseButton::Left, true, x, y, time_ms, None);
    }

    /// Queues pointer input over the popup window `id`, in its pixels, as `pointer_button`.
    /// Ignored for a popup that is closed.
    pub fn popup_pointer(&mut self, id: u32, kind: PointerKind, button: MouseButton, x: f32, y: f32, time_ms: f64) {
        if self.tree.popups.iter().any(|p| p.id == id) {
            self.queue_pointer(kind, button, false, x, y, time_ms, Some(id));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_pointer(&mut self, kind: PointerKind, button: MouseButton, touch: bool, x: f32, y: f32, time_ms: f64, popup: Option<u32>) {
        if kind == PointerKind::Down && std::mem::take(&mut self.focus_ring) {
            self.tree.needs_frame = true;
        }
        if kind == PointerKind::Down {
            self.parked_item = None;
        }
        // Tooltips follow the mouse over the canvas only: a finger never shows one, and any other
        // input closes the one shown.
        if popup.is_none() {
            match kind {
                PointerKind::Hover if !touch => (self.tip.pointer, self.tip.moved) = (Some(Point::new(x, y)), true),
                PointerKind::Leave => self.tip.pointer = None,
                _ => {
                    if touch {
                        self.tip.pointer = None;
                    }
                    self.close_tooltip(kind == PointerKind::Down);
                }
            }
        }
        let event = (kind, button, touch, Point::new(x, y), time_ms, None, popup);
        if kind == PointerKind::Hover
            && let Some(last) = self.input.back_mut().filter(|last| last.0 == PointerKind::Hover && last.6 == popup)
        {
            *last = event;
            return;
        }
        self.input.push_back(event);
    }

    /// Queues the input of a finger other than the one that drives the pointer (multi-touch,
    /// `finger` tells them apart): while the pointer is pressed, its moves make Panning gestures
    /// with `Gesture::manipulation` (pinch and turn), and the press is no tap any more.
    pub fn pointer_finger(&mut self, finger: u64, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        self.input.push_back((kind, MouseButton::Left, true, Point::new(x, y), time_ms, Some(finger), None));
    }

    /// Routes a vertical wheel event now, after the pointer input that is still queued: the host
    /// must know at once whether a control used it (DrawnUI LastInputUsed). `delta` is in notches,
    /// positive = up (toward the start).
    pub fn wheel(&mut self, x: f32, y: f32, delta: f32, time_ms: f64) -> bool {
        self.wheel_on_axis(x, y, delta, false, time_ms, None)
    }

    /// A wheel event over the popup window `id`, in its pixels, as `wheel` / `wheel_horizontal`.
    pub fn popup_wheel(&mut self, id: u32, x: f32, y: f32, delta: f32, horizontal: bool, time_ms: f64) -> bool {
        self.tree.popups.iter().any(|p| p.id == id) && self.wheel_on_axis(x, y, delta, horizontal, time_ms, Some(id))
    }

    /// A horizontal wheel event (a tilted wheel, the sideways part of a touchpad swipe), as
    /// `wheel`; positive = left (toward the start). A vertical scroll leaves it.
    pub fn wheel_horizontal(&mut self, x: f32, y: f32, delta: f32, time_ms: f64) -> bool {
        self.wheel_on_axis(x, y, delta, true, time_ms, None)
    }

    fn wheel_on_axis(&mut self, x: f32, y: f32, delta: f32, horizontal: bool, time_ms: f64, popup: Option<u32>) -> bool {
        if self.fonts_pending > 0 || delta == 0.0 {
            return false;
        }
        self.flush_input();
        self.input_popup = popup;
        self.close_tooltip(true);
        // Timers started by a wheel handler count from now, not from the last frame.
        self.tree.time_ms = self.tree.time_ms.max(time_ms);
        let mut gesture = plain_gesture(GestureKind::Wheel, Point::new(x, y), time_ms);
        (gesture.wheel, gesture.wheel_horizontal) = (delta, horizontal);
        // Zoom: the host said so for this wheel (a browser's Ctrl / Cmd, a touchpad pinch), or Ctrl
        // or Cmd is held on the keyboard.
        let keys = self.keyboard.modifiers;
        gesture.wheel_zoom = std::mem::take(&mut self.wheel_zoom_next) || keys.ctrl || keys.meta;
        gesture.wheel_pixels = std::mem::take(&mut self.wheel_pixels_next);
        // A layer that only keeps gestures from the controls below did not use the wheel.
        let consumed = self.process_gesture(gesture);
        self.used(consumed)
    }

    /// Routes a context menu request now (a right click, a long press on touch, the Menu key)
    /// over the pixel (x, y): the deepest control with a `on_context_menu` handler, then the
    /// `Ui::on_context_menu` fallback. True when one took it.
    pub fn context_menu(&mut self, x: f32, y: f32, source: ContextMenuSource, time_ms: f64) -> bool {
        if self.fonts_pending > 0 {
            return false;
        }
        self.flush_input();
        self.input_popup = None;
        self.tree.time_ms = self.tree.time_ms.max(time_ms);
        if source == ContextMenuSource::Touch {
            // The browser's own long press menu (Android Chrome), before the engine's long press
            // is due: the long press comes now, then its one menu.
            if let Some(gesture) = self.recognizer.long_press_now(self.tree.time_ms) {
                self.input_popup = self.press_popup;
                return self.long_press_menu(gesture);
            }
            if let Some((_, taken)) = self.touch_menu.filter(|(press, _)| *press == self.recognizer.last_press_ms()) {
                return taken;
            }
        }
        self.raise_context_menu(x, y, source, time_ms)
    }

    /// A touch long press, then the context menu of the press: over a selectable
    /// label, after it selected the word. A control that took the long press hears whether the menu
    /// was taken (a label then hides its Copy button). True when the menu was taken.
    fn long_press_menu(&mut self, gesture: Gesture) -> bool {
        let consumed = self.process_gesture(gesture);
        if !gesture.touch {
            return false;
        }
        let press = self.recognizer.last_press_ms();
        if let Some((_, taken)) = self.touch_menu.filter(|(at, _)| *at == press) {
            return taken;
        }
        let taken = self.raise_context_menu(gesture.location.x, gesture.location.y, ContextMenuSource::Touch, gesture.time_ms);
        self.touch_menu = Some((press, taken));
        if let Some(id) = consumed {
            with_kind(&mut self.tree, id, |kind, cx| kind.on_touch_context_menu(cx, taken));
        }
        taken
    }

    /// Routes a context menu request through the controls under (x, y), then the app's fallback.
    fn raise_context_menu(&mut self, x: f32, y: f32, source: ContextMenuSource, time_ms: f64) -> bool {
        let mut gesture = plain_gesture(GestureKind::ContextMenu, Point::new(x, y), time_ms);
        gesture.source = source;
        let consumed = self.process_gesture(gesture);
        // Over a popup the app's own fallback does not open another one.
        if self.used(consumed) || self.popup_on_canvas_at(Point::new(x, y)).is_some() {
            return consumed.is_some();
        }
        let Some(fallback) = self.context_menu.as_mut() else { return false };
        let pixels = Point::new(x, y);
        let scale = self.scale.max(0.1);
        let menu = ContextMenu { location: Point::new(x / scale, y / scale), pixels, source, control: None, local: Point::default() };
        let taken = fallback(&mut self.state, &menu, &mut Cx { tree: &mut self.tree });
        self.state_dirty = true;
        self.apply_focus_request();
        taken
    }

    /// The Menu key, Shift+F10 or a screen reader's "show menu" (DrawnUI KeyboardContextMenu): the
    /// context menu of the control in keyboard focus (`from`, else the focused control, else the
    /// one the keyboard navigation is on), as a right click at its center would open it: the first
    /// control up from it with an `on_context_menu` handler, else the `Ui::on_context_menu`
    /// fallback; the source is `ContextMenuSource::Keyboard`. True when one of them took it; false
    /// when none did or no control is in focus (the host then asks where the pointer is).
    pub fn keyboard_context_menu(&mut self, from: Option<ControlId>) -> bool {
        let keyboard = self.accessibility_focused().filter(|_| !self.has_no_keyboard_focus());
        let Some(focus) = from.filter(|id| self.tree.node(*id).is_some()).or(self.focused()).or(keyboard) else { return false };
        let has_menu = |tree: &Tree, id: ControlId| tree.node(id).is_some_and(|n| n.handlers.input.as_ref().is_some_and(|h| h.context_menu.is_some()));
        let target = std::iter::successors(Some(focus), |c| self.tree.parent(*c)).find(|c| has_menu(&self.tree, *c)).unwrap_or(focus);
        let Some(rect) = drawn_rect(&self.tree, target).or_else(|| self.tree.base(target).map(|b| b.rect)) else { return false };
        let location = Point::new(rect.center_x(), rect.center_y());
        let mut gesture = plain_gesture(GestureKind::ContextMenu, location, self.tree.time_ms);
        gesture.source = ContextMenuSource::Keyboard;
        let point = to_local(&self.tree, target, location);
        if has_menu(&self.tree, target) {
            self.tree.gesture = Some(gesture);
            let routing = Routing { state: &mut self.state, state_dirty: &mut self.state_dirty, over: &mut self.over_next, by_z: &mut self.by_z };
            let taken = Router { tree: &mut self.tree, r: routing, pressed: None }.fire_context_menu(target, &gesture, point);
            self.tree.gesture = None;
            if taken {
                self.apply_focus_request();
                return true;
            }
        }
        let Some(fallback) = self.context_menu.as_mut() else { return false };
        let scale = self.scale.max(0.1);
        let menu = ContextMenu {
            location: Point::new(location.x / scale, location.y / scale),
            pixels: location,
            source: ContextMenuSource::Keyboard,
            control: None,
            local: Point::default(),
        };
        let taken = fallback(&mut self.state, &menu, &mut Cx { tree: &mut self.tree });
        self.state_dirty = true;
        self.apply_focus_request();
        taken
    }

    /// A control used the gesture: it consumed it and is not only a `block_gestures_below` layer.
    fn used(&self, consumed: Option<ControlId>) -> bool {
        consumed.is_some_and(|id| self.tree.base(id).is_some_and(|b| !b.p.block_gestures_below))
    }

    /// Routes a key event now, after the queued pointer input: the focused control first
    /// (`Control::on_key`, then its `on_key_down` / `on_key_up` / `on_key_char` handler; true claims
    /// the key), then the canvas's keyboard navigation, then the controls that listen to every key
    /// (`Cx::listen_keys`, the same two) and the window-level handlers, which see
    /// `KeyEvent::handled` (DrawnUI: the canvas, then KeyboardManager). True when any of them used it.
    pub fn key(&mut self, kind: KeyKind, key: InputKey, text: &str, modifiers: Modifiers, repeat: bool) -> bool {
        if self.fonts_pending > 0 {
            return false;
        }
        self.flush_input();
        if kind == KeyKind::Down {
            self.close_tooltip(true);
        }
        self.keyboard.apply(kind, key, modifiers);
        let marked = self.key_marked.take().is_some_and(|k| k == key) && kind == KeyKind::Down;
        // The browser's overlay moves the focus with Tab and activates with Enter or Space itself:
        // the keyboard is in use all the same (a dialog opened now takes it).
        // Only our own navigation draws a ring, so nothing shows for it.
        if kind == KeyKind::Down && !self.keyboard_navigation && (key == "Tab" || marked) {
            self.focus_ring = true;
        }
        // Ctrl+C (Cmd+C) over a drag's selection across labels copies all of it.
        let copy = kind == KeyKind::Down && key == "KeyC" && (modifiers.ctrl || modifiers.meta) && !self.tree.text_selection.is_empty();
        if copy && self.focused().is_none_or(|f| self.tree.text_selection.contains(&f)) && self.copy_text_selection() {
            return true;
        }
        let Ui { tree, state, keyboard, state_dirty, .. } = self;
        let event = KeyEvent { kind, key, text, repeat, keyboard, handled: false };
        // A control no tap reaches takes no keys either (.NET CanReceiveGesture).
        let focused = tree.focused.filter(|f| tree.node(*f).is_some() && tap_reaches(tree, *f));
        let mut handled = focused.is_some_and(|f| key_to_control(tree, state, state_dirty, f, &event));
        // A key the focused control left goes to the control the accessibility overlay's focus
        // is on (C# SkiaAccessibilityManager: node.OnAccessibilityKey): a slider a keyboard user
        // tabbed to moves with the arrows.
        // It adjusts the control like a drag, so it needs what a drag needs (.NET Key: Panning).
        let overlay = tree.accessibility_focused.filter(|a| Some(*a) != focused && tree.node(*a).is_some() && drag_reaches(tree, *a));
        if let Some(overlay) = overlay.filter(|_| !handled) {
            handled = key_to_control(tree, state, state_dirty, overlay, &event);
        }
        self.apply_focus_request();
        // The canvas's keyboard navigation, before the window-level handlers (DrawnUI: the canvas
        // first, then KeyboardManager with IsKeyHandled). A host that used the key itself (the
        // browser overlay activating its element) marked it.
        let mut navigated = marked;
        let top_popup = self.tree.popups.iter().rev().find(|p| !p.options.passive).map(|p| p.id);
        let menu_key = key == "ContextMenu" || (key == "F10" && modifiers.shift && !modifiers.ctrl && !modifiers.alt && !modifiers.meta);
        if !handled && !marked && kind == KeyKind::Down && menu_key && self.keyboard_context_menu(None) {
            // The Menu key and Shift+F10: the context menu of the control in keyboard focus.
            navigated = true;
        } else if !handled && !marked && kind == KeyKind::Down && key == "Escape" && top_popup.is_some() {
            // Escape closes the top popup window (native menus).
            if let Some(top) = top_popup {
                self.tree.close_popup(top);
            }
            navigated = true;
        } else if !handled && !marked && kind == KeyKind::Down {
            if self.keyboard_navigation {
                navigated = self.navigate(key, modifiers.shift);
            } else if self.accessibility_on && GROUP_KEYS.contains(&key) {
                // The browser's overlay keeps Tab, Enter and Escape; the groups are the engine's.
                navigated = match self.arrow_starts_navigation(key) {
                    true => self.tab(matches!(key, "ArrowUp" | "ArrowLeft")),
                    false => self.move_in_group(key),
                };
            }
        }
        handled |= navigated;
        let Ui { tree, state, keyboard, key_down, key_up, key_char, state_dirty, .. } = self;
        let event = KeyEvent { kind, key, text, repeat, keyboard, handled: navigated };
        // The controls that listen to every key (a game), after navigation: they read `handled`.
        // Listeners removed from the tree drop out here; one added by a handler waits for the next key.
        tree.key_listeners.retain(|id| tree.nodes.get(id.index as usize).is_some_and(|n| n.as_ref().is_some_and(|n| n.id == *id)));
        for i in 0..tree.key_listeners.len() {
            let Some(&id) = tree.key_listeners.get(i) else { break };
            if Some(id) != focused {
                handled |= key_to_control(tree, state, state_dirty, id, &event);
            }
        }
        let handlers = match kind {
            KeyKind::Down => key_down,
            KeyKind::Up => key_up,
            KeyKind::Char => key_char,
        };
        for handler in handlers.iter_mut() {
            handled |= handler(&mut *state, &event, &mut Cx { tree: &mut *tree });
            *state_dirty = true;
        }
        self.apply_focus_request();
        handled
    }

    /// A host used this key itself before handing it over (the browser overlay activated its
    /// element on Enter or Space): the next Down of it reaches the window-level handlers with
    /// `KeyEvent::handled` set, and the canvas's keyboard navigation leaves it (DrawnUI
    /// `KeyboardManager.MarkKeyHandled`).
    pub fn mark_key_handled(&mut self, key: InputKey) {
        self.key_marked = Some(key);
    }

    /// Keyboard navigation for a host with none of its own (C# DrawnView.Windows OnCanvasKeyDown):
    /// Tab / Shift+Tab walk the tab stops in reading order, a group being one stop (its current
    /// item); arrows, Home and End walk a group; Enter and Space activate; Escape leaves.
    fn navigate(&mut self, key: InputKey, back: bool) -> bool {
        match key {
            "Tab" => self.tab(back),
            // A control behind the active modal is no focus: Enter never presses it.
            "Enter" | "NumpadEnter" | "Space" => match self.accessibility_focused().filter(|_| !self.has_no_keyboard_focus()) {
                Some(focused) => {
                    self.focus_ring = true;
                    self.accessibility_activate(focused.index);
                    true
                }
                None => false,
            },
            "Escape" => {
                let had = self.tree.accessibility_focused.take().is_some();
                self.focus_ring = false;
                self.tree.needs_frame = true;
                had
            }
            _ if self.arrow_starts_navigation(key) => self.tab(matches!(key, "ArrowUp" | "ArrowLeft")),
            _ if GROUP_KEYS.contains(&key) => self.move_in_group(key) || self.turn_carousel(key),
            _ => false,
        }
    }

    /// `arrows_start_keyboard_navigation` is on, `key` is an arrow and nothing has the keyboard.
    fn arrow_starts_navigation(&self, key: InputKey) -> bool {
        self.tree.arrows_start && matches!(key, "ArrowDown" | "ArrowRight" | "ArrowUp" | "ArrowLeft") && self.has_no_keyboard_focus()
    }

    /// Nothing has the keyboard (DrawnUI `HasNoKeyboardFocus`): no control, one that is gone, or
    /// one behind the active modal (taken with the mouse just before the dialog opened), which
    /// Enter and the arrows leave alone.
    pub fn has_no_keyboard_focus(&self) -> bool {
        let Some(focused) = self.accessibility_focused() else { return true };
        let Some(modal) = self.active_modal else { return false };
        let inside = |root: ControlId| std::iter::successors(Some(focused), |c| self.tree.parent(*c)).any(|c| c == root);
        !inside(modal) && !self.tree.popups.iter().any(|p| inside(p.root))
    }

    /// A host's screen-reader state (DrawnUI `IsScreenReaderRunning`): the desktop host follows
    /// AccessKit (a client connected); true until a host says. Without one, the keyboard focus
    /// clears when its control leaves the screen; with one, it follows the node the reader moves to.
    pub fn set_screen_reader_running(&mut self, running: bool) {
        self.screen_reader = running;
    }

    /// The snapshot as it is now, built here when the last one is older than the frame (C#
    /// `Tab_WalksTheNewContent_WhenTheSnapshotRebuildWasSkipped`).
    fn fresh_accessibility(&mut self) {
        if self.accessibility_stale || self.tree.accessibility.is_empty() {
            let scale = self.scale.max(0.1);
            let size = self.tree.canvas_size;
            self.build_accessibility(size.width * scale, size.height * scale, scale, self.tree.time_ms);
        }
    }

    /// An arrow along a carousel around the keyboard focus that neither the focused control nor
    /// its group used turns the carousel by one slide (C# TurnCarousel).
    fn turn_carousel(&mut self, key: InputKey) -> bool {
        use crate::controls::carousel::SkiaCarousel;
        let Some(focused) = self.accessibility_focused().filter(|_| !self.has_no_keyboard_focus()) else { return false };
        let tree = &self.tree;
        for c in std::iter::successors(tree.parent(focused), |c| tree.parent(*c)) {
            let Some(carousel) = tree.find::<SkiaCarousel>(c) else { continue };
            let forward = match (carousel.p.is_vertical, key) {
                (false, "ArrowRight") | (true, "ArrowDown") => true,
                (false, "ArrowLeft") | (true, "ArrowUp") => false,
                _ => continue,
            };
            return self.turn(c, forward);
        }
        false
    }

    /// Turns `carousel` by one slide for the keyboard or a screen reader; false when it cannot.
    fn turn(&mut self, carousel: ControlId, forward: bool) -> bool {
        use crate::controls::carousel::SkiaCarousel;
        let Some(index) = self.tree.find::<SkiaCarousel>(carousel).and_then(|c| c.accessibility_turn(forward)) else { return false };
        if let Some(mut me) = self.tree.find_mut::<SkiaCarousel>(carousel) {
            me.scroll_to(index, true);
        }
        self.carousel_turned = Some(carousel);
        self.accessibility_now();
        true
    }

    /// After a turn: the keyboard on the first control of the slide that came.
    fn focus_turned_carousel(&mut self) {
        let Some(carousel) = self.carousel_turned.take() else { return };
        let tree = &self.tree;
        let inside = |c: ControlId| std::iter::successors(tree.parent(c), |p| tree.parent(*p)).any(|p| p == carousel);
        if let Some(first) = tree.accessibility.iter().find(|n| n.can_interact && inside(n.control)).map(|n| n.control) {
            self.keyboard_focus(first);
        }
    }

    /// The nearest arrow-key group above a node of the snapshot (C# TryFindGroup).
    fn group_of(&self, control: ControlId) -> Option<ControlId> {
        let nodes = &self.tree.accessibility;
        let mut at = nodes.iter().find(|n| n.control == control)?.parent;
        while let Some(id) = at {
            let node = nodes.iter().find(|n| n.id == id)?;
            if GROUP_ROLES.contains(&&*node.role) {
                return Some(node.control);
            }
            at = node.parent;
        }
        None
    }

    /// The tab stops in reading order: every node that takes input, a group once (its current
    /// item, else its first one).
    fn tab_stops(&self) -> Vec<ControlId> {
        let mut stops = Vec::new();
        let mut groups = Vec::new();
        // While popup windows are open, Tab stays in the top one.
        let top = self.tree.popups.iter().rev().find(|p| !p.options.passive).map(|p| p.root);
        let in_scope = |control: ControlId| top.is_none_or(|top| self.tree.popup_of(control).is_some_and(|p| p.root == top));
        for n in self.tree.accessibility.iter().filter(|n| n.can_interact && in_scope(n.control)) {
            match self.group_of(n.control) {
                None => stops.push(n.control),
                Some(group) if !groups.contains(&group) => {
                    groups.push(group);
                    let current = self.group_items.iter().find(|(g, _)| *g == group).map(|(_, item)| *item);
                    let alive = current.filter(|c| self.tree.accessibility.iter().any(|m| m.control == *c && m.can_interact));
                    stops.push(alive.unwrap_or(n.control));
                }
                Some(_) => {}
            }
        }
        stops
    }

    fn tab(&mut self, back: bool) -> bool {
        // After the focused item's row went to another item, Tab starts on what is on screen.
        let released = self.parked_item.take().is_some();
        self.fresh_accessibility();
        let stops = self.tab_stops();
        // After a click into an editor the keyboard goes on from it.
        let focused = self.accessibility_focused().or_else(|| self.focused());
        let group = focused.and_then(|f| self.group_of(f));
        let current = focused.and_then(|f| stops.iter().position(|s| *s == f || (group.is_some() && self.group_of(*s) == group)));
        // In an open popup or an active modal Tab goes round its stops, as in a native menu or dialog.
        let round = (self.active_modal.is_some() || self.tree.popups.iter().any(|p| !p.options.passive)) && !stops.is_empty();
        // A focused control that is no stop any more (a button that disabled itself): Tab goes on
        // from its place in the page (C# TabStart from).
        let place = |c: ControlId| self.tree.accessibility.iter().position(|n| n.control == c);
        let from = focused.filter(|_| current.is_none()).and_then(place);
        let next = match (current, back, from) {
            (None, false, Some(at)) => stops.iter().position(|s| place(*s).is_some_and(|p| p > at)).or_else(|| round.then_some(0)),
            (None, true, Some(at)) => stops.iter().rposition(|s| place(*s).is_some_and(|p| p < at)).or_else(|| if round { stops.len().checked_sub(1) } else { None }),
            (None, false, None) => (!stops.is_empty()).then_some(0),
            (None, true, None) => stops.len().checked_sub(1),
            (Some(i), false, _) if round => Some((i + 1) % stops.len()),
            (Some(i), true, _) if round => Some((i + stops.len() - 1) % stops.len()),
            (Some(i), false, _) => (i + 1 < stops.len()).then_some(i + 1),
            (Some(i), true, _) => i.checked_sub(1),
        };
        // Leaving a recycled layout while it has items on that side that are not made yet: the
        // scroll brings the next one in, then it gets the keyboard (DrawnUi.Net ac70a1d9).
        if group.is_none()
            && !(released && focused.is_none())
            && let Some(request) = self.tab_to_unmade_item(focused, back, next.map(|i| stops[i]))
        {
            self.group_request = Some(request);
            self.tree.needs_frame = true;
            return true;
        }
        match next {
            Some(i) => self.keyboard_focus(stops[i]),
            // Past an end the focus leaves; the next Tab starts over.
            None => {
                self.tree.accessibility_focused = None;
                self.focus_ring = false;
                self.tree.needs_frame = true;
            }
        }
        true
    }

    /// Tab (Shift+Tab, `back`) from `focused` towards the stop `next` through a recycled layout,
    /// whose items not made yet have no stops: leaving its made cells while it has an item on
    /// that side, the request for that item; entering it from outside, the request for its first
    /// item (Shift+Tab: its last), when that is not the stop `next` already. Shift+Tab lands on
    /// the item's last stop (`GroupRequest::last`).
    fn tab_to_unmade_item(&self, focused: Option<ControlId>, back: bool, next: Option<ControlId>) -> Option<GroupRequest> {
        use crate::controls::layout::SkiaLayout;
        let tree = &self.tree;
        let recycled = |control: ControlId| {
            std::iter::successors(Some(control), |c| tree.parent(*c))
                .find_map(|cell| tree.parent(cell).filter(|l| tree.find::<crate::controls::carousel::SkiaCarousel>(*l).is_none()).and_then(|l| Some((l, tree.find::<SkiaLayout>(l)?.templated_index(cell)?))))
        };
        let inside = |control: ControlId, layout: ControlId| std::iter::successors(Some(control), |c| tree.parent(*c)).any(|c| c == layout);
        let count = |layout: ControlId| tree.find::<SkiaLayout>(layout).map_or(0, |l| l.items_count());
        let step = if back { -1 } else { 1 };
        let request = |group, index| GroupRequest { group, index, step, last: back, deadline: tree.time_ms + 3000.0, scrolled: false };
        if let Some((layout, index)) = focused.and_then(recycled)
            && !next.is_some_and(|n| inside(n, layout))
            && let Some(index) = index.checked_add_signed(step).filter(|i| *i < count(layout))
        {
            return Some(request(layout, index));
        }
        let (layout, index) = next.and_then(recycled)?;
        if focused.is_some_and(|f| inside(f, layout)) {
            return None;
        }
        let target = if back { count(layout).checked_sub(1)? } else { 0 };
        (index != target).then(|| request(layout, target))
    }

    /// Arrows, Home / End and PageUp / PageDown move between the items of a group by index (C#
    /// MoveInGroup): Down / Up in a column, Right / Left in a row, all four in a wrap, a grid or a
    /// split layout (Up / Down by one row), PageUp / PageDown by one viewport of the scroll around
    /// it. A masonry goes by what is on screen instead (`masonry_target`). No wrap: at an end the key still belongs to the group. The target is the item when it
    /// takes input, else its first node that does; items that take none are skipped. In a recycled
    /// list an item that is not realized yet is scrolled in, then it gets the keyboard.
    fn move_in_group(&mut self, key: InputKey) -> bool {
        use crate::controls::layout::{LayoutType, SkiaLayout};
        #[derive(PartialEq)]
        enum Axis {
            Vertical,
            Horizontal,
            Both,
        }
        let Some(focused) = self.accessibility_focused().filter(|_| !self.has_no_keyboard_focus()) else { return self.move_from_parked(key) };
        self.fresh_accessibility();
        let Some(role_holder) = self.group_of(focused) else { return false };
        let tree = &self.tree;
        // The items are the children of the control that holds them: the group itself, or the
        // layout a wrapper with the group role holds (a menu shape around a column of items),
        // through every wrapper with one child that is not an item itself.
        let mut chain = vec![focused];
        while let Some(parent) = tree.parent(*chain.last().unwrap()).filter(|p| *p != role_holder) {
            chain.push(parent);
        }
        let mut group = role_holder;
        while let [only] = tree.children(group) {
            let only = *only;
            let interactive = self.tree.accessibility.iter().any(|n| n.control == only && n.can_interact);
            if only == focused || interactive || !chain.contains(&only) {
                break;
            }
            group = only;
        }
        let mut item = focused;
        while let Some(parent) = tree.parent(item).filter(|p| *p != group) {
            item = parent;
        }
        // A menu, list or radio group whose items are not the children of one layout (a panel with
        // a title, a divider and columns of items): its items in reading order, one after another.
        let role = self.tree.accessibility.iter().find(|n| n.control == role_holder).map(|n| n.role.clone()).unwrap_or_default();
        // `keyboard_wrap` on the group: the arrows go round.
        let wrap = [role_holder, group].iter().any(|g| tree.base(*g).is_some_and(|b| b.p.keyboard_wrap));
        let linear = [Aria::MENU, Aria::MENU_BAR, Aria::LIST, Aria::LIST_BOX, Aria::RADIO_GROUP].contains(&&*role);
        let inside = |control: ControlId, ancestor: ControlId| std::iter::successors(Some(control), |c| tree.parent(*c)).any(|c| c == ancestor);
        let holds_many = |child: &ControlId| self.tree.accessibility.iter().filter(|n| n.can_interact && inside(n.control, *child)).count() > 1;
        if linear && item != focused && tree.children(group).iter().any(holds_many) {
            let items: Vec<ControlId> =
                self.tree.accessibility.iter().filter(|n| n.can_interact && self.group_of(n.control) == Some(role_holder)).map(|n| n.control).collect();
            let Some(current) = items.iter().position(|c| *c == focused) else { return false };
            let last = items.len() - 1;
            let target = match key {
                "ArrowDown" | "ArrowRight" if wrap && current == last => 0,
                "ArrowUp" | "ArrowLeft" if wrap && current == 0 => last,
                "ArrowDown" | "ArrowRight" => (current + 1).min(last),
                "ArrowUp" | "ArrowLeft" => current.saturating_sub(1),
                "Home" => 0,
                "End" => items.len() - 1,
                _ => return false,
            };
            if target != current {
                self.keyboard_focus(items[target]);
            }
            return true;
        }
        let items = tree.children(group).to_vec();
        // A recycled list or layout counts its items, realized or not; a key pressed again before
        // the item it asked for was drawn goes on from that item.
        let templated = tree.find::<SkiaLayout>(group).and_then(|l| l.templated_index(item).map(|at| (at, l.items_count())));
        let pending = self.group_request.filter(|r| r.group == group).map(|r| r.index);
        let (current, count) = match templated {
            Some((at, count)) => (pending.unwrap_or(at), count),
            None => match items.iter().position(|i| *i == item) {
                Some(at) => (at, items.len()),
                None => return false,
            },
        };
        if count == 0 {
            return false;
        }
        let layout = tree.find::<SkiaLayout>(group).map(|l| (l.p.layout_type, l.p.split));
        let axis = match layout {
            Some((LayoutType::Column, split)) if split <= 1 => Axis::Vertical,
            Some((LayoutType::Row, _)) => Axis::Horizontal,
            Some((LayoutType::Absolute, _)) | None => Axis::Vertical,
            Some(_) => Axis::Both,
        };
        // Items per row: the split, else the items on the first row. C# counts the row of the focused
        // item, which the last row of a wrap can leave short: Up from there skipped items.
        let row = match layout {
            _ if axis != Axis::Both => 1,
            Some((_, split)) if split > 1 => split as usize,
            _ => {
                let at = tree.base(items[0]).map(|b| b.rect).unwrap_or_default();
                let on_row = |i: &&ControlId| tree.base(**i).is_some_and(|b| b.p.is_visible && (b.rect.center_y() - at.center_y()).abs() < at.height() / 2.0);
                items.iter().filter(on_row).count().max(1)
            }
        };
        // Items in one viewport of the scroll around the group.
        let page = || {
            let mut scroll = tree.parent(group);
            while let Some(s) = scroll.filter(|s| tree.find::<crate::controls::scroll::SkiaScroll>(*s).is_none()) {
                scroll = tree.parent(s);
            }
            let (viewport, size) = (tree.base(scroll?)?.rect, tree.base(item)?.rect);
            let (viewport, size) = if axis == Axis::Horizontal { (viewport.width(), size.width()) } else { (viewport.height(), size.height()) };
            Some(if size > 0.0 { ((viewport / size) as usize).max(1) } else { 1 })
        };
        let last = count - 1;
        let viewport = || {
            let mut scroll = tree.parent(group);
            while let Some(s) = scroll.filter(|s| tree.find::<crate::controls::scroll::SkiaScroll>(*s).is_none()) {
                scroll = tree.parent(s);
            }
            Some(tree.base(scroll?)?.rect.height())
        };
        let masonry = match layout {
            Some((LayoutType::Masonry, _)) => masonry_target(tree, &items, current, key, viewport()),
            _ => None,
        };
        let forward = if matches!(key, "ArrowDown" | "ArrowRight" | "PageDown") { 1 } else { -1 };
        let (target, step) = match key {
            _ if masonry.is_some() => (masonry.unwrap_or(current), forward),
            "ArrowDown" if axis == Axis::Vertical => (current + 1, 1),
            "ArrowRight" if axis != Axis::Vertical => (current + 1, 1),
            "ArrowUp" if axis == Axis::Vertical => (current.wrapping_sub(1), -1),
            "ArrowLeft" if axis != Axis::Vertical => (current.wrapping_sub(1), -1),
            "ArrowDown" if axis == Axis::Both => ((current + row).min(last), 1),
            "ArrowUp" if axis == Axis::Both => (current.saturating_sub(row), -1),
            "Home" => (0, 1),
            "End" => (last, -1),
            "PageDown" => match page() {
                Some(page) => ((current + page * row).min(last), 1),
                None => return false,
            },
            "PageUp" => match page() {
                Some(page) => (current.saturating_sub(page * row), -1),
                None => return false,
            },
            _ => return false,
        };
        let arrow = matches!(key, "ArrowDown" | "ArrowUp" | "ArrowLeft" | "ArrowRight");
        let target = match (wrap && arrow && masonry.is_none() && target >= count, step) {
            (true, 1) => 0,
            (true, _) => last,
            _ => target,
        };
        if target >= count || target == current {
            return true;
        }
        if templated.is_some() {
            self.group_request = Some(GroupRequest { group, index: target, step, last: false, deadline: self.tree.time_ms + 3000.0, scrolled: false });
            self.tree.needs_frame = true;
            return true;
        }
        let mut at = target as isize;
        while let Some(&candidate) = usize::try_from(at).ok().and_then(|i| items.get(i)) {
            if let Some(node) = self.item_target(candidate) {
                self.keyboard_focus(node);
                return true;
            }
            at += step;
        }
        true
    }

    /// A group key while the focused item's row went to another item (`parked_item`): it goes on
    /// from that item, the scroll brings the target in, then it gets the keyboard.
    fn move_from_parked(&mut self, key: InputKey) -> bool {
        use crate::controls::layout::{LayoutType, SkiaLayout};
        let Some((group, index)) = self.parked_item.filter(|(g, _)| self.tree.node(*g).is_some()) else { return false };
        let Some(list) = self.tree.find::<SkiaLayout>(group) else { return false };
        let count = list.items_count();
        if count == 0 {
            return false;
        }
        let (layout, split) = (list.p.layout_type, list.p.split.max(1) as usize);
        let current = self.group_request.filter(|r| r.group == group).map_or(index, |r| r.index).min(count - 1);
        let horizontal = layout == LayoutType::Row;
        let row = if matches!(layout, LayoutType::Column | LayoutType::Row) { 1 } else { split };
        // Items in a viewport, from the size of a row on screen.
        let page = || {
            let mut scroll = self.tree.parent(group);
            while let Some(s) = scroll.filter(|s| self.tree.find::<crate::controls::scroll::SkiaScroll>(*s).is_none()) {
                scroll = self.tree.parent(s);
            }
            let viewport = self.tree.base(scroll?)?.rect;
            let size = self.tree.children(group).iter().filter_map(|c| self.tree.base(*c)).map(|b| b.rect).find(|r| r.height() > 0.0)?;
            let (viewport, size) = if horizontal { (viewport.width(), size.width()) } else { (viewport.height(), size.height()) };
            Some(((viewport / size) as usize).max(1))
        };
        let (target, step) = match key {
            "ArrowDown" if !horizontal => ((current + row).min(count - 1), 1),
            "ArrowUp" if !horizontal => (current.saturating_sub(row), -1),
            "ArrowRight" if horizontal || row > 1 => ((current + 1).min(count - 1), 1),
            "ArrowLeft" if horizontal || row > 1 => (current.saturating_sub(1), -1),
            "Home" => (0, 1),
            "End" => (count - 1, -1),
            "PageDown" => ((current + page().unwrap_or(1) * row).min(count - 1), 1),
            "PageUp" => (current.saturating_sub(page().unwrap_or(1) * row), -1),
            _ => return false,
        };
        // At an end the item itself comes back.
        self.group_request = Some(GroupRequest { group, index: target, step, last: false, deadline: self.tree.time_ms + 3000.0, scrolled: false });
        self.tree.needs_frame = true;
        true
    }

    /// After layout: the row the accessibility focus is in was given to another item (the list
    /// scrolled it away). The focus belongs to the item, so it leaves that row at once, before any
    /// key can act on it, and nothing else takes it; the item's index is kept for the next group key.
    fn release_recycled_focus(&mut self) {
        use crate::controls::layout::SkiaLayout;
        let Some((group, index, cell)) = self.focus_item else { return };
        let Some(focused) = self.tree.accessibility_focused else {
            self.focus_item = None;
            return;
        };
        let inside = |tree: &Tree, control: ControlId, ancestor: ControlId| std::iter::successors(Some(control), |c| tree.parent(*c)).any(|c| c == ancestor);
        // A recycled layout's slots stay with their items and the views move between them: a view
        // that went to another slot shows another item.
        let now = templated_row(&self.tree, focused).filter(|(g, i, _)| *g == group && *i != index);
        if !inside(&self.tree, focused, cell) && now.is_none() {
            self.focus_item = None;
            return;
        }
        if now.is_none() && self.tree.find::<SkiaLayout>(group).and_then(|l| l.templated_index(cell)) == Some(index) {
            return;
        }
        let cell = now.map_or(cell, |(_, _, c)| c);
        self.accessibility_focus(focused.index, false);
        if self.tree.focused.is_some_and(|f| inside(&self.tree, f, cell)) {
            self.focus(None);
        }
        let tree = &self.tree;
        self.group_items.retain(|(_, item)| !inside(tree, *item, cell));
        (self.focus_item, self.parked_item) = (None, Some((group, index)));
        // The page focus leaves the row too (no node has this id).
        self.keyboard_moved = Some(u32::MAX);
        self.accessibility_stale = true;
        self.accessibility_changed = true;
        self.tree.needs_frame = true;
    }

    /// The node of a group item the keyboard goes to: the item when it takes input, else the
    /// first node inside it that does (C# FindTarget).
    /// The last node inside a group item that takes input (Shift+Tab into it).
    fn item_last_target(&self, item: ControlId) -> Option<ControlId> {
        let inside = |control: ControlId| std::iter::successors(Some(control), |c| self.tree.parent(*c)).any(|c| c == item);
        self.tree.accessibility.iter().rev().find(|n| n.can_interact && inside(n.control)).map(|n| n.control)
    }

    fn item_target(&self, item: ControlId) -> Option<ControlId> {
        let inside = |mut at: ControlId| loop {
            if at == item {
                return true;
            }
            match self.tree.parent(at) {
                Some(parent) => at = parent,
                None => return false,
            }
        };
        let nodes = &self.tree.accessibility;
        let node = nodes.iter().find(|n| n.can_interact && n.control == item).or_else(|| nodes.iter().find(|n| n.can_interact && inside(n.control)));
        node.map(|n| n.control)
    }

    /// The keyboard puts the focus on a control: the scrolls above it bring it into view, a group
    /// remembers it, an editor takes the caret (and gives it up when the keyboard leaves), the ring
    /// shows.
    /// A popup that just opened with an arrow-key group in it (a menu, a list box, a radio group)
    /// takes the keyboard on its checked item, else its first one, as native menus and dropdowns
    /// do, however they were opened. The focus ring shows only if it showed already.
    fn focus_opened_popup(&mut self, root: ControlId) {
        self.accessibility_stale = true;
        self.fresh_accessibility();
        let in_popup = |tree: &Tree, control: ControlId| tree.popup_of(control).is_some_and(|p| p.root == root);
        // A current choice marks where the focus goes: a checked radio, option or tab, never an
        // item that is only switched on (a checkbox).
        let choice = |role: &str| [Aria::RADIO, Aria::MENU_ITEM_RADIO, Aria::OPTION, Aria::TAB].contains(&role);
        let items: Vec<(ControlId, bool)> = self
            .tree
            .accessibility
            .iter()
            .filter(|n| n.can_interact && in_popup(&self.tree, n.control))
            .map(|n| (n.control, n.is_pressed == Some(true) && choice(&n.role)))
            .filter(|(control, _)| self.group_of(*control).is_some())
            .collect();
        let target = items.iter().find(|(_, current)| *current).or(items.first()).map(|(control, _)| *control);
        if let Some(target) = target {
            let ring = self.focus_ring;
            self.keyboard_focus(target);
            self.focus_ring = ring;
        }
    }

    fn keyboard_focus(&mut self, control: ControlId) {
        self.group_request = None;
        if let Some(previous) = self.tree.accessibility_focused.filter(|p| *p != control) {
            self.accessibility_focus(previous.index, false);
        }
        self.accessibility_focus(control.index, true);
        if let Some(group) = self.group_of(control) {
            self.group_items.retain(|(g, _)| *g != group);
            self.group_items.push((group, control));
        }
        self.keyboard_moved = Some(control.index);
        self.focus_ring = true;
        self.tree.needs_frame = true;
    }

    /// The ring around the control the keyboard is on (C# DrawnView, 2 points of #6EA8FE, 2 points
    /// outside it, corners of 6), drawn over everything once the keyboard moved the focus.
    /// The ring around the control the keyboard is on, when it is drawn on this canvas: the app's
    /// window (`popup` None, popups on the canvas included) or the popup window with that root.
    fn draw_focus_ring(&self, canvas: &Canvas, scale: f32, popup: Option<ControlId>) {
        // The browser draws its own ring around the overlay element.
        let Some(focused) = self.accessibility_focused().filter(|_| self.focus_ring && self.keyboard_navigation) else { return };
        let window = self.tree.popup_of(focused).filter(|p| p.in_window(self.popup_windows_on)).map(|p| p.root);
        if window != popup {
            return;
        }
        // Not over a control that is not shown (C# draws it only where the control was drawn): a
        // page kept under the one pushed over it hides its controls.
        // No ring on a menu line either (C#: roles starting with "menuitem"): its lit look is the marker.
        let Some(node) = self.tree.accessibility.iter().find(|n| n.control == focused && n.can_interact) else { return };
        if !shown(&self.tree, focused) || node.role.starts_with("menuitem") {
            return;
        }
        let Some(rect) = drawn_rect(&self.tree, focused) else { return };
        let (out, radius) = (2.0 * scale, 6.0 * scale);
        let ring = Rect::new(rect.left - out, rect.top - out, rect.right + out, rect.bottom + out);
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_style(skia_safe::paint::Style::Stroke);
        paint.set_stroke_width(2.0 * scale);
        paint.set_color(Color::from_rgb(0x6E, 0xA8, 0xFE));
        canvas.draw_round_rect(ring, radius, radius, &paint);
    }

    /// The window lost the keyboard: no key is held anymore.
    pub fn blur(&mut self) {
        self.keyboard.reset();
    }

    /// The system's Back (Android): the top popup window closes (a context menu, a dropdown;
    /// tooltips do not count), else the innermost shown SkiaShell that can go back does (its top
    /// popup, else modal, else page). False when none can: the system has it.
    pub fn system_back(&mut self) -> bool {
        use crate::controls::shell::SkiaShell;
        if let Some(id) = self.tree.popups.iter().rev().find(|p| !p.options.passive).map(|p| p.id) {
            self.tree.close_popup(id);
            self.tree.needs_frame = true;
            return true;
        }
        let tree = &self.tree;
        let depth = |id: ControlId| std::iter::successors(tree.parent(id), |p| tree.parent(*p)).count();
        let shell = tree
            .nodes
            .iter()
            .flatten()
            .map(|n| n.id)
            .filter(|id| shown(tree, *id) && tree.find::<SkiaShell>(*id).is_some_and(|s| s.can_go_back()))
            .max_by_key(|id| depth(*id));
        let Some(shell) = shell else { return false };
        Cx { tree: &mut self.tree }.go_back(shell, true);
        self.tree.needs_frame = true;
        true
    }

    /// The host's focus went to something outside the canvas (a field of the page): no drawn
    /// control keeps the keyboard, so keys typed there never reach a drawn editor.
    pub fn focus_out(&mut self) {
        self.focus(None);
        self.tree.accessibility_focused = None;
        self.focus_ring = false;
        self.tree.needs_frame = true;
    }

    /// The control keys go to (DrawnUI FocusedChild).
    pub fn focused(&self) -> Option<ControlId> {
        self.tree.focused.filter(|f| self.tree.node(*f).is_some())
    }

    /// Moves the keyboard focus to a control (`None` clears it): the old and the new one get
    /// `on_focus_changed`, and the host's text input follows the new one.
    pub fn focus(&mut self, id: Option<ControlId>) {
        let id = id.filter(|id| self.tree.node(*id).is_some());
        let old = self.focused();
        if old == id {
            return;
        }
        self.tree.focused = id;
        if let Some(old) = old {
            self.fire_focus(old, false);
        }
        if let Some(new) = id {
            self.fire_focus(new, true);
        }
        self.update_text_input();
        self.tree.needs_frame = true;
    }

    fn fire_focus(&mut self, id: ControlId, focused: bool) {
        with_kind(&mut self.tree, id, |kind, cx| kind.on_focus_changed(cx, focused));
        if !self.tree.node(id).is_some_and(|n| n.handlers.input.as_ref().is_some_and(|h| h.focus_changed.is_some())) {
            return;
        }
        let Some(mut node) = self.tree.take(id) else { return };
        if let Some(control) = node.kind.as_deref_mut()
            && let Some(handler) = node.handlers.input.as_deref_mut().and_then(|h| h.focus_changed.as_mut())
        {
            let mut queue = Vec::new();
            let raw = Raw { id, control, base: &mut node.base, queue: &mut queue };
            handler(raw, &mut self.state, &mut Cx { tree: &mut self.tree }, focused);
            self.tree.queue.append(&mut queue);
            self.state_dirty = true;
        }
        self.tree.put_back(node);
    }

    /// Applies a focus claimed or given up by a control or a handler during routing.
    fn apply_focus_request(&mut self) {
        if let Some(request) = self.tree.focus_request.take() {
            self.focus(request);
            if let Some(control) = request {
                self.tree.app_focus_serial = self.tree.app_focus_serial.wrapping_add(1);
                self.tree.app_focused = Some(control);
            }
        }
    }

    /// The host's text input follows the focused control: open over it when it takes typed text.
    fn update_text_input(&mut self) {
        let area = self.focused().and_then(|f| {
            let node = self.tree.node(f)?;
            // Where the field is drawn (scrolls and transforms included), as the host places its input there.
            node.kind.as_deref().is_some_and(|k| k.wants_text_input()).then(|| {
                let (r, s) = (drawn_rect(&self.tree, f).unwrap_or(node.base.rect), node.base.scale.max(0.1));
                Rect::new(r.left / s, r.top / s, r.right / s, r.bottom / s)
            })
        });
        if area != self.text_input {
            self.text_input = area;
            self.text_input_changed = true;
        }
        // The focus moved to another field with the keyboard up: it follows that one. The canvas
        // or its safe area changed (a phone turned; the keyboard tells its new edge before or
        // after): the field moved with the layout.
        if self.soft_keyboard.is_some()
            && (self.keyboard_canvas != self.canvas_now() || (self.keyboard_covers() && area.is_some() && self.focused() != self.keyboard_field))
        {
            self.adapt_to_keyboard();
        }
    }

    /// A tap on the focused text field asked its soft keyboard to show again and no frame has
    /// handed that to the host yet.
    pub fn keyboard_reshow_requested(&self) -> bool {
        self.keyboard_reshow
    }

    /// The text input area the host was last told about (points), `None` = closed.
    pub fn text_input(&self) -> Option<Rect> {
        self.text_input
    }

    /// The mouse cursor the engine wants right now.
    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// The controls under the mouse, root first, as of the last hover (DrawnUI IsPointerOver).
    pub fn pointer_over(&self) -> &[ControlId] {
        &self.over
    }

    /// The controls under the mouse that take hover, root first (DrawnUI HoveredControls): each
    /// has `is_hovered`.
    pub fn hovered(&self) -> &[ControlId] {
        &self.hovered
    }

    /// The accessibility snapshot as last built.
    pub fn accessibility_nodes(&self) -> &[AccessibilityNode] {
        &self.tree.accessibility
    }

    /// The control the accessibility overlay's keyboard focus is on.
    pub fn accessibility_focused(&self) -> Option<ControlId> {
        self.tree.accessibility_focused.filter(|f| self.tree.node(*f).is_some())
    }

    /// Counts the snapshots that differed from the one before:
    /// a rebuild that finds nothing new does not move it.
    // Port: React AccessibilityManager.Changed
    pub fn accessibility_revision(&self) -> u32 {
        self.accessibility_revision
    }

    /// The role every control of type `T` gets in the accessibility tree when it sets none, such as `Aria::TEXT` for
    /// `SkiaLabel` so every label is read.
    // Port: React `SkiaLabel.DefaultAccessibilityRole = Aria.RoleText`: every label is read
    pub fn default_accessibility_role<T: Control>(mut self, role: &'static str) -> Self {
        let type_id = std::any::TypeId::of::<T>();
        self.accessibility_roles.retain(|(t, _)| *t != type_id);
        self.accessibility_roles.push((type_id, role));
        self
    }

    /// The overlay activated a control (a click on its node, Enter or Space): a Tapped at the
    /// center of its drawn bounds, to it and its subtree. The
    /// focus follows the tap as for a real one: an editor that takes the tap takes the focus.
    // Port: React OnAccessibilityActivated
    pub fn accessibility_activate(&mut self, id: u32) {
        let Some(control) = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id) else { return };
        // A control no tap reaches is not activated (.NET SkiaAccessibilityManager.Activate).
        if !tap_reaches(&self.tree, control) {
            return;
        }
        // A label whose whole text is a link follows it, wherever the text lies in its box.
        if crate::controls::label::activate_link_label(&mut self.tree, control) {
            self.accessibility_now();
            return;
        }
        let Some(rect) = self.tree.base(control).map(|b| b.rect) else { return };
        let scale = self.scale.max(0.1);
        let in_window = self.tree.popup_of(control).is_some_and(|p| p.in_window(self.popup_windows_on));
        let location = match self.tree.accessibility.iter().find(|n| n.control == control).filter(|_| !in_window) {
            Some(n) => Point::new(n.rect.center_x() * scale, n.rect.center_y() * scale),
            None => drawn_rect(&self.tree, control).map_or(Point::new(rect.center_x(), rect.center_y()), |r| Point::new(r.center_x(), r.center_y())),
        };
        let mut gesture = plain_gesture(GestureKind::Tapped, location, self.tree.time_ms);
        gesture.start = location;
        let point = to_local(&self.tree, control, location);
        let claimed_before = self.tree.focus_request.is_some();
        self.tree.gesture = Some(gesture);
        let routing = Routing { state: &mut self.state, state_dirty: &mut self.state_dirty, over: &mut self.over_next, by_z: &mut self.by_z };
        let consumed = Router { tree: &mut self.tree, r: routing, pressed: None }.route(control, &gesture, point);
        self.tree.gesture = None;
        self.tree.needs_frame = true;
        if !claimed_before && self.tree.focus_request.is_none() && consumed.is_some() {
            self.focus_after_tap(consumed);
        }
        self.apply_focus_request();
        self.accessibility_now();
    }

    /// The overlay's keyboard focus moved onto or off a control. Onto it: the scrolls above it
    /// bring it into view. Keys its focused control does not use
    /// go to it (`Control::on_key`).
    /// A text field takes the caret when the focus comes onto it and gives it up when the focus
    /// goes elsewhere, also after a click into it.
    // Port: C# SkiaEditor.OnAccessibilityFocused
    // Port: React SkiaScroll.EnsureVisible
    pub fn accessibility_focus(&mut self, id: u32, focused: bool) {
        let control = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id);
        let text_input = |ui: &Self, id: ControlId| ui.tree.node(id).and_then(|n| n.kind.as_deref()).is_some_and(|k| k.wants_text_input());
        if focused {
            self.tree.accessibility_focused = control;
            self.parked_item = None;
            self.focus_item = control.and_then(|c| templated_row(&self.tree, c));
            let Some(control) = control else { return };
            ensure_visible(&mut self.tree, control);
            if text_input(self, control) {
                self.focus(Some(control));
            } else if self.focused().is_some_and(|f| text_input(self, f)) {
                self.focus(None);
            }
        } else if self.tree.accessibility_focused == control {
            self.tree.accessibility_focused = None;
            if control.is_some() && self.focused() == control && control.is_some_and(|c| text_input(self, c)) {
                self.focus(None);
            }
        }
    }

    /// A screen reader's Increment (`up`) or Decrement on a range control: ArrowUp / ArrowDown to
    /// it, as from the keyboard (a slider moves one step, `Control::key`).
    pub fn accessibility_adjust(&mut self, id: u32, up: bool) {
        let Some(control) = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id) else { return };
        // A step like a drag: not where a drag cannot reach (.NET CanAdjust: Panning).
        if !drag_reaches(&self.tree, control) {
            return;
        }
        let Ui { tree, state, keyboard, state_dirty, .. } = self;
        let key = if up { "ArrowUp" } else { "ArrowDown" };
        let event = KeyEvent { kind: KeyKind::Down, key, text: "", repeat: false, keyboard, handled: false };
        key_to_control(tree, state, state_dirty, control, &event);
        self.accessibility_now();
    }

    /// Hands the frame just drawn on `surface` to the app's `Cx::take_screenshot` requests.
    pub(crate) fn deliver_screenshots(&mut self, surface: &mut skia_safe::Surface) {
        if self.tree.screenshots.is_empty() {
            return;
        }
        use skia_safe::{AlphaType, ColorType, ImageInfo};
        // A frame drawn turned (Android Vulkan in landscape) is turned back, so the screenshot
        // shows what the screen shows.
        let base = surface.canvas().local_to_device_as_3x3();
        let turned = base.scale_x() == 0.0 && base.scale_y() == 0.0;
        let (sw, sh) = (surface.width().max(0), surface.height().max(0));
        let (width, height) = if turned { (sh as u32, sw as u32) } else { (sw as u32, sh as u32) };
        let info = ImageInfo::new((width as i32, height as i32), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        let read = match (turned, base.invert()) {
            (true, Some(back)) => {
                let image = surface.image_snapshot();
                skia_safe::surfaces::raster(&info, None, None).is_some_and(|mut upright| {
                    upright.canvas().concat(&back).draw_image(&image, (0, 0), None);
                    upright.read_pixels(&info, &mut rgba, width as usize * 4, (0, 0))
                })
            }
            _ => surface.read_pixels(&info, &mut rgba, width as usize * 4, (0, 0)),
        };
        if !read {
            rgba.clear();
        }
        let shot = Screenshot { width, height, rgba };
        for f in std::mem::take(&mut self.tree.screenshots) {
            f(&mut self.state, shot.clone(), &mut Cx { tree: &mut self.tree });
        }
        self.state_dirty = true;
        self.apply_focus_request();
    }

    /// The snapshot is rebuilt at the end of the next frame, whatever the interval: a screen reader
    /// reads a value or a state back right after its action. (VoiceOver on macOS saw the old value
    /// for up to a second and fell back to SetValue in growing jumps, to the slider's ends.)
    fn accessibility_now(&mut self) {
        self.accessibility_built_ms = f64::NEG_INFINITY;
        self.tree.needs_frame = true;
    }

    /// A screen reader set a range control's value (`Control::accessibility_set_value`).
    pub fn accessibility_set_value(&mut self, id: u32, value: f64) {
        let Some(control) = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id) else { return };
        with_kind(&mut self.tree, control, |kind, cx| kind.accessibility_set_value(cx, value));
        self.accessibility_now();
    }

    /// A screen reader paged a scroll's node (VoiceOver's three-finger swipe, TalkBack's scroll
    /// forward / back): `x` / `y` 1 shows what is right / below, -1 what is left / above, by the
    /// viewport less a tenth, animated as the keyboard focus scrolls.
    pub fn accessibility_scroll(&mut self, id: u32, x: f32, y: f32) {
        use crate::controls::scroll::SkiaScroll;
        let Some(control) = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id) else { return };
        // Inside a carousel (and no scroll in between): the page turns it.
        if self.tree.find::<SkiaScroll>(control).is_none() {
            use crate::controls::carousel::SkiaCarousel;
            let tree = &self.tree;
            let found = std::iter::successors(Some(control), |c| tree.parent(*c)).find(|c| tree.find::<SkiaScroll>(*c).is_some() || tree.find::<SkiaCarousel>(*c).is_some());
            if let Some(carousel) = found.filter(|c| tree.find::<SkiaCarousel>(*c).is_some()) {
                let vertical = tree.find::<SkiaCarousel>(carousel).is_some_and(|c| c.p.is_vertical);
                let step = if vertical { y } else { x };
                if step != 0.0 {
                    self.turn(carousel, step > 0.0);
                }
                return;
            }
        }
        let (Some(scroll), Some(base)) = (self.tree.find::<SkiaScroll>(control), self.tree.base(control)) else { return };
        let page = base.rect.size() * (0.9 / base.scale.max(0.1));
        let (to_x, to_y) = (scroll.viewport_offset_x() - x * page.width, scroll.viewport_offset_y() - y * page.height);
        Cx { tree: &mut self.tree }.scroll_to(control, to_x, to_y, 250);
        self.tree.needs_frame = true;
    }

    /// A screen reader asked to bring a node on screen: the scrolls above it scroll to it.
    pub fn accessibility_scroll_into_view(&mut self, id: u32) {
        let Some(control) = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id) else { return };
        ensure_visible(&mut self.tree, control);
        self.tree.needs_frame = true;
    }

    /// A phone's soft keyboard return key (done / go / search / send), as MAUI: in a single-line
    /// field it submits and ends editing (the focus leaves, the keyboard closes); `Next` and a
    /// multiline field get Enter, as from a physical keyboard.
    pub fn soft_return(&mut self) -> bool {
        use crate::controls::editor::{ReturnType, SkiaEditor};
        let ends = self.focused().and_then(|f| self.tree.find::<SkiaEditor>(f)).is_some_and(|e| !e.is_multiline() && e.p.return_type != ReturnType::Next);
        let down = self.key(KeyKind::Down, "Enter", "", Modifiers::default(), false);
        let used = self.key(KeyKind::Up, "Enter", "", Modifiers::default(), false) || down;
        if ends {
            self.focus(None::<ControlId>);
        }
        used
    }

    /// A phone's soft keyboard leaves the canvas visible from `top` to `bottom` (pixels; the whole
    /// canvas when it closed). Scrolls with `adapt_to_keyboard_auto` follow it (`adapt_to_keyboard`).
    pub fn keyboard_cover(&mut self, top: f32, bottom: f32) {
        // The canvas' whole height is a closed keyboard, whatever size the canvas gets next. An edge
        // below the canvas belongs to a size it does not have yet.
        let closed = (bottom - self.canvas_now().1).abs() <= 1.0;
        self.soft_keyboard = Some((top, if closed { f32::INFINITY } else { bottom }));
        self.adapt_to_keyboard();
    }

    fn canvas_now(&self) -> (f32, f32, crate::types::Thickness) {
        let (width, height) = self.tree.root.and_then(|r| self.tree.base(r)).map_or((f32::MAX, f32::MAX), |b| (b.rect.right, b.rect.bottom));
        (width, height, self.tree.safe_insets)
    }

    /// The soft keyboard covers some of the canvas as it is laid out now.
    fn keyboard_covers(&self) -> bool {
        self.soft_keyboard.is_some_and(|(_, bottom)| bottom < self.canvas_now().1 - 1.0)
    }

    /// The soft keyboard and the focused text field: the field's nearest scroll
    /// with `adapt_to_keyboard_auto` gets the part of its viewport the keyboard covers, plus the
    /// gap, as room at its content end, and moves the field that gap above the keyboard (no move
    /// when it is there already). Between two fields the room stays; the keyboard closed, it goes.
    fn adapt_to_keyboard(&mut self) {
        use crate::controls::scroll::SkiaScroll;
        let Some((top, bottom)) = self.soft_keyboard else { return };
        let covered = self.keyboard_covers();
        self.keyboard_canvas = self.canvas_now();
        let bottom = bottom.min(self.keyboard_canvas.1);
        let tree = &self.tree;
        let field = self.focused().filter(|&f| tree.node(f).and_then(|n| n.kind.as_deref()).is_some_and(|k| k.wants_text_input()));
        self.keyboard_field = field;
        // Between two fields with the keyboard up: the room and the keyboard stay.
        if covered && field.is_none() {
            return;
        }
        let follows = |id: ControlId| tree.find::<SkiaScroll>(id).is_some_and(|s| s.p.adapt_to_keyboard_auto);
        let scroll = field.and_then(|f| std::iter::successors(tree.parent(f), |&p| tree.parent(p)).find(|&p| follows(p)));
        let roomed = if covered { scroll } else { None };
        if let Some(old) = self.keyboard_scroll.filter(|&old| Some(old) != roomed) {
            Cx { tree: &mut self.tree }.set_keyboard_room(old, 0.0);
            self.tree.needs_frame = true;
        }
        self.keyboard_scroll = roomed;
        let (Some(field), Some(scroll)) = (field, scroll) else { return };
        let Some(sc) = self.tree.find::<SkiaScroll>(scroll) else { return };
        let (x, gap) = (sc.viewport_offset_x(), sc.p.adapt_to_keyboard_gap.max(0.0));
        let scale = self.tree.base(scroll).map_or(1.0, |b| b.scale.max(0.1));
        let view = drawn_rect(&self.tree, scroll);
        if covered && let Some(view) = view {
            let room = if view.bottom > bottom { (view.bottom - bottom) / scale + gap } else { 0.0 };
            Cx { tree: &mut self.tree }.set_keyboard_room(scroll, room);
        }
        let y = self.tree.find::<SkiaScroll>(scroll).map_or(0.0, |s| s.viewport_offset_y());
        let Some(rect) = drawn_rect(&self.tree, field) else { return };
        // Only the gap gives way (as DrawnUi.Net): with less room between the scroll's viewport top
        // and the keyboard than the field and its gap, the gap shrinks so the top stays under a
        // header above the scroll; the bottom (a tall editor's caret line) never goes behind the
        // keyboard.
        let view_top = view.map_or(top, |v| v.top.max(top));
        let gap_px = (bottom - view_top - rect.height()).clamp(0.0, gap * scale);
        let dy = rect.bottom + gap_px - bottom;
        if dy > 0.5 {
            Cx { tree: &mut self.tree }.scroll_to(scroll, x, y - dy / scale, 250);
        }
        self.tree.needs_frame = true;
    }

    fn flush_input(&mut self) {
        while let Some((kind, button, touch, location, time_ms, finger, popup)) = self.input.pop_front() {
            self.input_popup = popup;
            let mut finger = finger;
            if touch && popup.is_none() && let Some(filter) = &mut self.touch_filter {
                if filter(&mut self.state, finger, kind, location.x, location.y) {
                    self.state_dirty = true;
                    continue;
                }
                let id = finger.unwrap_or(POINTER_FINGER);
                if kind == PointerKind::Down && self.gesture_finger.is_none() {
                    self.gesture_finger = Some(id);
                }
                if self.gesture_finger == Some(id) {
                    finger = None;
                    if matches!(kind, PointerKind::Up | PointerKind::Cancel) {
                        self.gesture_finger = None;
                    }
                } else {
                    finger = Some(if id == POINTER_FINGER { POINTER_FINGER - 1 } else { id });
                }
            }
            if let Some(finger) = finger {
                self.flush_finger(finger, kind, location, time_ms);
                continue;
            }
            if kind == PointerKind::Hover {
                self.left_all_at = None;
                self.hover_popup = popup;
            }
            match kind {
                // While content moves under the mouse, hover waits (one check when it stops).
                PointerKind::Hover if self.hover_paused => self.last_pointer = Some(location),
                PointerKind::Hover => self.hover(Some(location), time_ms),
                // Leaving the canvas ends hover at once, also while content moves. Leaving a
                // window the mouse already moved on from (into a popup window) changes nothing.
                PointerKind::Leave if popup == self.hover_popup => {
                    self.hover(None, time_ms);
                    self.left_all_at = Some(time_ms);
                }
                PointerKind::Leave => {}
                _ => {
                    if kind == PointerKind::Down {
                        self.press_popup = popup;
                    }
                    let scale = self.surface_scale(popup);
                    // The pointer is the first finger the fingers are measured from.
                    let manipulation = match kind {
                        PointerKind::Down if !self.recognizer.is_pressed() => {
                            self.fingers.restart(POINTER_FINGER, location);
                            None
                        }
                        PointerKind::Move => self.fingers.moved(POINTER_FINGER, location),
                        _ => None,
                    };
                    let touches = self.fingers.count().max(1) as u32;
                    if kind == PointerKind::Up {
                        self.recognizer.release_at(location, scale);
                    }
                    if kind == PointerKind::Up
                        && let Some(gesture) = self.recognizer.long_press_before_release(time_ms)
                    {
                        self.input_popup = self.press_popup;
                        self.long_press_menu(gesture);
                    }
                    for mut gesture in self.recognizer.feed(kind, button, touch, location, time_ms, scale).into_iter().flatten() {
                        gesture.touches = touches;
                        if gesture.kind == GestureKind::Panning {
                            gesture.manipulation = manipulation;
                        }
                        self.text_drag_before(&gesture);
                        let consumed = self.process_gesture(gesture);
                        self.text_drag_after(&gesture, consumed);
                    }
                    if matches!(kind, PointerKind::Up | PointerKind::Cancel) && !self.recognizer.is_pressed() {
                        self.fingers.reset();
                    }
                }
            }
        }
        // The press was held long enough: fires once, between the frames' input. A frame two
        // refresh periods late waits one more frame for the input behind it.
        let late_ms = 2000.0 / crate::display_refresh_rate().max(1.0) as f64;
        if let Some(gesture) = self.recognizer.long_press(self.tree.time_ms, late_ms) {
            self.input_popup = self.press_popup;
            self.long_press_menu(gesture);
        }
    }

    /// Pixels per point of the app's window, or of the popup window `popup`.
    fn surface_scale(&self, popup: Option<u32>) -> f32 {
        popup.and_then(|id| self.tree.popups.iter().find(|p| p.id == id)).map_or(self.scale, |p| p.scale)
    }

    /// The control drawn on top at a point of the canvas, pixels: the same geometry taps use
    /// (z_index order, transforms, scroll offsets, clipping), but what is seen there, whether it
    /// takes input or not (a tool picks what you see). Popups drawn on the canvas come first.
    pub fn hit_test(&self, point: Point) -> Option<ControlId> {
        let identity = skia_safe::Matrix::default();
        for popup in self.tree.popups.iter().rev().filter(|p| !p.options.passive && !p.in_window(self.popup_windows_on)) {
            {
                if let Some(hit) = self.tree.visual_pick(popup.root, point, &identity) {
                    return Some(hit);
                }
            }
        }
        self.tree.visual_pick(self.tree.root?, point, &identity)
    }

    /// Feature `designer`: as `hit_test`, but a layout that draws nothing of its own at the point
    /// (no background, no gradient: an empty overlay layer, a SkiaShell's popup or toast layer) is
    /// looked through: the control a person sees there; `None` where only such layouts are.
    #[cfg(feature = "designer")]
    pub fn hit_test_visual(&self, point: Point) -> Option<ControlId> {
        self.pick_seen(point, &|_| false)
    }

    /// The control seen at a canvas point, popups on the canvas first; a layout that draws nothing
    /// there counts only when `also` says so (`hit_test_visual`, tooltips).
    pub(crate) fn pick_seen(&self, point: Point, also: &dyn Fn(ControlId) -> bool) -> Option<ControlId> {
        use crate::controls::layout::SkiaLayout;
        let tree = &self.tree;
        let seen = |id: ControlId| {
            tree.find::<SkiaLayout>(id).is_none()
                || tree.base(id).is_some_and(|b| b.p.background_color.is_some_and(|c| c.a() > 0) || b.p.fill_gradient.is_some())
                || also(id)
        };
        let identity = skia_safe::Matrix::default();
        let on_canvas = tree.popups.iter().rev().filter(|p| !p.options.passive && !p.in_window(self.popup_windows_on));
        on_canvas
            .filter_map(|p| tree.visual_pick_where(p.root, point, &identity, &seen))
            .next()
            .or_else(|| tree.visual_pick_where(tree.root?, point, &identity, &seen))
    }

    /// The root of the popup drawn on the canvas under the pixel, the top one first.
    fn popup_on_canvas_at(&self, point: Point) -> Option<ControlId> {
        let on = self.popup_windows_on;
        self.tree.popups.iter().rev().find(|p| !p.options.passive && !p.in_window(on) && skia_safe::Contains::contains(&p.rect, point)).map(|p| p.root)
    }

    /// Lays out the popup windows after the app's root: each measured at its scale (its window's,
    /// else the canvas's) to its own size or the size asked for, then placed: on the canvas at its
    /// anchor, kept inside `content`; in its window from 0, 0 at the size the host gave it.
    fn layout_popups(&mut self, content: Rect, scale: f32) {
        let mut popups = std::mem::take(&mut self.tree.popups);
        for i in 0..popups.len() {
            // A popup opens from one opened before it: those are placed already.
            let (before, rest) = popups.split_at_mut(i);
            let p = &mut rest[0];
            let windowed = p.in_window(self.popup_windows_on);
            let s = match p.window {
                Some((_, s, _)) if windowed => s,
                _ => scale,
            };
            let (w, h) = p.options.size.map_or((f32::INFINITY, f32::INFINITY), |size| (size.width * s, size.height * s));
            let measured = layout::measure(&mut self.tree, &self.fonts, &self.state, p.root, w, h, s);
            // In a window of its own the popup keeps room for what its content draws outside its
            // box (a menu's shadow), as on the canvas: the window would cut it. Tooltips keep their
            // own room.
            let room = match windowed && !p.options.passive {
                true => self.tree.node(p.root).map_or(crate::types::Thickness::ZERO, |n| {
                    let own = n.kind.as_deref().map_or(crate::types::Thickness::ZERO, |k| k.effects_margin(s));
                    let all = own.max(crate::effects::margin(&n.base, s));
                    crate::types::Thickness::new((all.left / s).ceil(), (all.top / s).ceil(), (all.right / s).ceil(), (all.bottom / s).ceil())
                }),
                false => crate::types::Thickness::ZERO,
            };
            p.margin = room;
            p.wanted = Size::new(measured.width / s + room.horizontal(), measured.height / s + room.vertical());
            p.scale = s;
            let inset = |r: Rect| Rect::new(r.left + room.left * s, r.top + room.top * s, r.right - room.right * s, r.bottom - room.bottom * s);
            p.rect = match p.window {
                Some((size, ..)) if windowed => inset(Rect::from_size(size)),
                _ if windowed => Rect::from_xywh(room.left * s, room.top * s, measured.width, measured.height),
                _ => {
                    let (anchor, point) = p.anchor.pixels(&self.tree, scale);
                    match (p.options.passive, p.options.beside) {
                        (true, _) => crate::popups::place_tooltip(anchor, p.options.tooltip, scale, measured, content),
                        (false, true) => {
                            let anchor = crate::popups::beside_anchor(before, &self.tree, p.anchor, anchor, self.popup_windows_on, scale);
                            crate::popups::place_popup_beside(anchor, measured, content)
                        }
                        (false, false) => crate::popups::place_popup(anchor, point, measured, content),
                    }
                }
            };
            // Cut to the screen (the canvas): measured again inside what is left, so a scroll in
            // it scrolls.
            if p.rect.width() < measured.width || p.rect.height() < measured.height {
                layout::measure(&mut self.tree, &self.fonts, &self.state, p.root, p.rect.width(), p.rect.height(), s);
            }
            layout::arrange(&mut self.tree, &self.fonts, &self.state, p.root, p.rect, s);
        }
        self.tree.popups = popups;
    }

    /// The host shows popup windows in windows of their own (`Host::popup_windows_on`).
    pub(crate) fn set_popup_windows(&mut self, on: bool) {
        self.popup_windows_on = on;
    }

    /// What a host with popup windows shows, for the canvas at `scale`.
    pub(crate) fn popup_window_requests(&self, scale: f32) -> impl Iterator<Item = crate::PopupWindowRequest> + '_ {
        let on = self.popup_windows_on;
        self.tree.popups.iter().filter(move |p| p.in_window(on)).map(move |p| {
            let (anchor, point) = p.anchor.pixels(&self.tree, scale);
            let anchor = match p.options.beside {
                true => {
                    // Only the popups opened before it can hold its anchor.
                    let before = self.tree.popups.iter().position(|q| q.id == p.id).unwrap_or(0);
                    crate::popups::beside_anchor(&self.tree.popups[..before], &self.tree, p.anchor, anchor, on, scale)
                }
                false => anchor,
            };
            crate::PopupWindowRequest { id: p.id, anchor, point, size: p.wanted, margin: p.margin, cpu: p.options.cpu, passive: p.options.passive, tooltip: p.options.tooltip, beside: p.options.beside }
        })
    }

    /// The host placed the popup window `id`: its size in pixels, its scale, its corner relative
    /// to the canvas in the canvas's pixels.
    pub fn popup_window_placed(&mut self, id: u32, width: f32, height: f32, scale: f32, offset: Point) {
        if let Some(p) = self.tree.popups.iter_mut().find(|p| p.id == id) {
            p.window = Some((Size::new(width, height), scale, offset));
            self.tree.needs_frame = true;
        }
    }

    /// What the popup window shows now, to compare with what it showed (`Popup::painted`).
    fn popup_paint_key(&self, p: &crate::popups::Popup) -> crate::popups::PaintKey {
        let epoch = self.tree.base(p.root).map_or(0, |b| b.content_epoch);
        let ring = self.accessibility_focused().filter(|f| self.focus_ring && self.tree.popup_of(*f).is_some_and(|q| q.root == p.root));
        (epoch, self.tree.gpu_epoch, p.rect, p.scale, ring)
    }

    /// The popup window `id` would show something else than it showed when last painted: a host
    /// paints it only then, not with every frame of the app's window.
    pub fn popup_needs_paint(&self, id: u32) -> bool {
        self.tree.popups.iter().find(|p| p.id == id).is_some_and(|p| p.painted != Some(self.popup_paint_key(p)))
    }

    /// Paints the popup window `id` onto its own canvas, after the frame of the app's window laid
    /// it out.
    pub fn draw_popup(&mut self, id: u32, canvas: &Canvas, gpu: &mut Gpu) {
        canvas.clear(Color::TRANSPARENT);
        let Some(index) = self.tree.popups.iter().position(|p| p.id == id) else { return };
        let key = self.popup_paint_key(&self.tree.popups[index]);
        self.tree.popups[index].painted = Some(key);
        self.paint_popup(index, canvas, gpu);
    }

    /// Feature `designer`: a picture of popup window `id` as it was last laid out (in its own
    /// window or on the canvas), its pixels at its scale; `None` when it is closed or not laid out
    /// yet. Its window is not touched.
    #[cfg(feature = "designer")]
    pub fn snapshot_popup(&mut self, id: crate::PopupId, gpu: &mut Gpu) -> Option<skia_safe::Image> {
        self.popup_image(id.0, gpu)
    }

    /// Popup `id` as its window shows it: its box and the room around it (a shadow), pixels.
    pub(crate) fn popup_image(&mut self, id: u32, gpu: &mut Gpu) -> Option<skia_safe::Image> {
        let index = self.tree.popups.iter().position(|p| p.id == id)?;
        let p = &self.tree.popups[index];
        let (m, s) = (p.margin, p.scale);
        let rect = Rect::new(p.rect.left - m.left * s, p.rect.top - m.top * s, p.rect.right + m.right * s, p.rect.bottom + m.bottom * s);
        let mut surface = gpu.offscreen(rect.width().ceil() as i32, rect.height().ceil() as i32)?;
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);
        canvas.translate((-rect.left, -rect.top));
        self.paint_popup(index, canvas, gpu);
        Some(surface.image_snapshot())
    }

    /// Feature `designer`: draws a whole frame of the app off screen, `width` x `height` pixels at
    /// `scale`, and gives its picture: for a tool while the window is minimized or covered (the
    /// host shows no frame then). The next frame of the window lays out at its own size again.
    #[cfg(feature = "designer")]
    pub fn render_offscreen(&mut self, gpu: &mut Gpu, width: i32, height: i32, scale: f32, time_ms: f64) -> Option<skia_safe::Image> {
        let mut surface = gpu.offscreen(width.max(1), height.max(1))?;
        self.draw(surface.canvas(), gpu, width.max(1) as f32, height.max(1) as f32, scale, time_ms);
        Some(surface.image_snapshot())
    }

    /// Paints popup `index` with its layout as it is.
    fn paint_popup(&mut self, index: usize, canvas: &Canvas, gpu: &mut Gpu) {
        let p = &self.tree.popups[index];
        let (root, rect, scale) = (p.root, p.rect, p.scale);
        let Tree { nodes, render, drops, animators, bakes, .. } = &mut self.tree;
        let image_blits = std::cell::Cell::new(0);
        let mut cx = PaintCx {
            canvas,
            rect,
            scale,
            id: root,
            fonts: &self.fonts,
            nodes,
            animators,
            render,
            drops,
            gpu,
            bakes,
            offthread: false,
            target: None,
            playback_distorted: false,
            image_blits: &image_blits,
            alpha: 1.0,
        };
        paint::render(&mut cx, root);
        self.draw_focus_ring(canvas, scale, Some(root));
    }

    /// Another finger than the pointer's, while the pointer is pressed: a second finger makes the
    /// press no tap, its moves are Panning where the press is with what the fingers did.
    // ponytail: the fingers that stay after the pointer's lifts do nothing until all lifted; a
    // pinch that goes on with them would need a new press there.
    fn flush_finger(&mut self, finger: u64, kind: PointerKind, location: Point, time_ms: f64) {
        if !self.recognizer.is_pressed() {
            return;
        }
        match kind {
            PointerKind::Down => {
                self.recognizer.multi_touch();
                self.fingers.moved(finger, location);
            }
            PointerKind::Move => {
                let Some(manipulation) = self.fingers.moved(finger, location) else { return };
                if let Some(mut gesture) = self.recognizer.pan_in_place(time_ms) {
                    (gesture.manipulation, gesture.touches) = (Some(manipulation), self.fingers.count() as u32);
                    self.process_gesture(gesture);
                }
            }
            PointerKind::Up | PointerKind::Cancel => self.fingers.lifted(finger),
            _ => {}
        }
    }

    /// Routes a hover (`Some(location)`) or the mouse leaving (`None`): the controls under the
    /// pointer get `Pointer`, the ones newly under it `PointerEnter`, the ones no longer
    /// `PointerExit`; the cursor follows.
    fn hover(&mut self, location: Option<Point>, time_ms: f64) {
        self.last_pointer = location;
        self.tree.hover_check = false;
        self.over_next.clear();
        if let Some(location) = location {
            self.process_gesture(plain_gesture(GestureKind::Pointer, location, time_ms));
        }
        let Ui { tree, state, state_dirty, over, over_next, by_z, .. } = self;
        let mut router = Router { tree: &mut *tree, r: Routing { state, state_dirty, over: over_next, by_z }, pressed: None };
        for i in 0..router.r.over.len() {
            let id = router.r.over[i];
            if !over.contains(&id) {
                let local = location.map_or(Point::default(), |l| to_local(router.tree, id, l));
                router.deliver(id, &plain_gesture(GestureKind::PointerEnter, location.unwrap_or_default(), time_ms), local);
            }
        }
        for i in 0..over.len() {
            let id = over[i];
            if !router.r.over.contains(&id) {
                router.deliver(id, &plain_gesture(GestureKind::PointerExit, location.unwrap_or_default(), time_ms), Point::default());
            }
        }
        std::mem::swap(over, over_next);
        self.update_hovered();
        let Ui { tree, over, .. } = self;
        // The cursor: the deepest control with an answer, else the hand over anything that takes a
        // tap, by the same "can interact" answer as the accessibility snapshot (a disabled button,
        // a popup's background: no hand).
        let mut cursor = Cursor::Default;
        for &id in over.iter().rev() {
            let Some(node) = tree.node(id) else { continue };
            if let Some(c) = location.and_then(|l| node.kind.as_deref()?.cursor(to_local(tree, id, l))) {
                cursor = c;
                break;
            }
            let can_interact = node.base.p.accessibility_can_interact.or_else(|| node.kind.as_deref().and_then(|k| k.accessibility_can_interact()));
            let interactive = can_interact.unwrap_or(node.handlers.taps()) && tap_reaches(tree, id);
            if interactive {
                cursor = Cursor::Pointer;
                break;
            }
        }
        if cursor != self.cursor {
            self.cursor = cursor;
            self.cursor_changed = true;
        }
    }

    /// DrawnUI hover: after the pointer pass, the controls under the mouse that take hover are
    /// hovered, every one of them (a card and the button inside it alike, as CSS :hover); the ones
    /// that left get `on_hovered(false)`, the new ones `on_hovered(true)`.
    fn update_hovered(&mut self) {
        let Ui { tree, over, hovered_next, .. } = self;
        hovered_next.clear();
        for &id in over.iter() {
            let Some(node) = tree.node(id) else { continue };
            let takes = node.base.p.receives_hover.unwrap_or_else(|| node.kind.as_deref().is_some_and(|k| k.receives_hover()));
            if takes {
                hovered_next.push(id);
            }
        }
        for i in 0..self.hovered.len() {
            let id = self.hovered[i];
            if !self.hovered_next.contains(&id) {
                self.set_hovered(id, false);
            }
        }
        for i in 0..self.hovered_next.len() {
            let id = self.hovered_next[i];
            if !self.hovered.contains(&id) {
                self.set_hovered(id, true);
            }
        }
        std::mem::swap(&mut self.hovered, &mut self.hovered_next);
    }

    fn set_hovered(&mut self, id: ControlId, on: bool) {
        let Some(node) = self.tree.node_mut(id) else { return };
        if node.base.hovered == on {
            return;
        }
        node.base.hovered = on;
        if !node.handlers.input.as_ref().is_some_and(|h| h.hovered.is_some()) {
            return;
        }
        let Some(mut node) = self.tree.take(id) else { return };
        if let Some(control) = node.kind.as_deref_mut()
            && let Some(handler) = node.handlers.input.as_deref_mut().and_then(|h| h.hovered.as_mut())
        {
            let mut queue = Vec::new();
            let raw = Raw { id, control, base: &mut node.base, queue: &mut queue };
            handler(raw, &mut self.state, &mut Cx { tree: &mut self.tree }, on);
            self.tree.queue.append(&mut queue);
            self.state_dirty = true;
        }
        self.tree.put_back(node);
        self.tree.needs_frame = true;
    }

    /// The end of a frame: while a scroll, carousel or drawer moves its content, hover waits; when
    /// they stop, and after the controls under a still mouse may have changed (added, removed,
    /// rebound, hidden, scrolled by a jump), hover is checked again where the mouse is (DrawnUI
    /// OnHoverCheck).
    fn hover_after_frame(&mut self, time_ms: f64) {
        let tree = &self.tree;
        let moving = tree.movers.iter().any(|&id| {
            tree.node(id).is_some_and(|n| n.base.p.is_visible && n.kind.as_deref().and_then(|k| k.moves_content()) == Some(true))
        });
        if moving {
            self.hover_paused = true;
            return;
        }
        if std::mem::take(&mut self.hover_paused) {
            self.tree.hover_check = true;
        }
        // A hovered control (or an ancestor) was hidden under a still mouse: it stops being hovered.
        let tree = &self.tree;
        let shown = |mut id: Option<ControlId>| {
            while let Some(node) = id.and_then(|id| tree.node(id)) {
                if !node.base.p.is_visible {
                    return false;
                }
                id = node.parent;
            }
            true
        };
        if self.hover_visibility != tree.visibility_epoch {
            self.hover_visibility = tree.visibility_epoch;
            if self.hovered.iter().any(|&id| !shown(Some(id))) {
                self.tree.hover_check = true;
            }
        }
        if !std::mem::take(&mut self.tree.hover_check) || self.last_pointer.is_none() || self.recognizer.is_pressed() {
            return;
        }
        self.input_popup = self.hover_popup;
        self.hover(self.last_pointer, time_ms);
    }

    /// A new FPS value goes into every SkiaLabelFps before the layout of the frame, so setting it
    /// asks for no frame of its own.
    fn update_fps_labels(&mut self) {
        if self.fps.value == self.fps.shown {
            return;
        }
        self.fps.shown = self.fps.value;
        // ponytail: a scan of the tree per new value (at most two a second while animating), with
        // no allocation unless a label is there; keep a list of the labels if a tree gets large.
        let mut text = None;
        for index in 0..self.tree.nodes.len() {
            let Some(id) = self.tree.nodes[index].as_ref().map(|n| n.id) else { continue };
            if let Some(mut label) = self.tree.find_mut::<SkiaLabelFps>(id) {
                label.set_text(text.get_or_insert_with(|| SkiaLabelFps::text(self.fps.value)).clone());
            }
        }
    }

    /// One frame, up to but not including the submit: input, animators, observers, invalidation,
    /// layout, paint. `time_ms` is the host's frame time (vsync-aligned where the host has one):
    /// animators run on it, never on a clock read here.
    /// Everything of a frame that does not draw: input, animators, observers, layout. A host whose
    /// drawing target makes it wait (Metal's next drawable, about a vsync) runs it before taking
    /// the target, so the wait does not add to the frame; `draw` at the same
    /// time then only paints. `draw` runs it by itself otherwise.
    /// While the window cannot show a frame (hidden, minimized, fully covered, the app in the
    /// background): the timers (`Cx::after`) and animators that came due run at their time, as a
    /// timer of the platform would, and the app's observers see the changes; nothing is laid out
    /// or drawn until the window shows again. Animators that run every frame sleep meanwhile, except
    /// a game loop set to run in the background (`InBackground::Loop`). Returns when something is
    /// due next.
    pub fn run_due(&mut self, time_ms: f64) -> Option<f64> {
        self.tree.time_ms = time_ms;
        self.tree.images.now_ms = time_ms;
        self.apply_woken();
        self.run_postponed();
        if animators::tick(&mut self.tree, &mut self.state, time_ms, true) {
            self.state_dirty = true;
        }
        if self.state_dirty {
            self.state_dirty = false;
            self.tree.run_observers(&self.state);
        }
        // A game loop running in the background (`InBackground::Loop`) ticks at the display's rate.
        let background = animators::background_running(&self.tree).then(|| time_ms + 1000.0 / crate::display_refresh_rate().max(1.0) as f64);
        [self.wake_at(), background].into_iter().flatten().min_by(f64::total_cmp)
    }

    pub fn prepare(&mut self, width: f32, height: f32, scale: f32, time_ms: f64) {
        // `layout_tick` laid out for the frame that follows it: no input came since.
        if self.reuse_prepared && self.prepared.is_some() && self.input.is_empty() {
            return;
        }
        self.reuse_prepared = false;
        self.tree.needs_frame = false;
        self.tree.layout_due = false;
        self.tree.time_ms = time_ms;
        self.tree.images.now_ms = time_ms;
        self.scale = scale;

        // Text sizes depend on the fonts: a layout made before they arrive would jump, and input
        // would land on controls that are about to move.
        if self.fonts_pending > 0 {
            self.input.clear();
            self.prepared = Some((time_ms, Rect::default(), std::time::Instant::now(), false));
            return;
        }

        let started = std::time::Instant::now();
        // The time this frame has for its layout: a display refresh from its start, less what the
        // last frame spent after its layout, less 1 ms to spare.
        let period_ms = 1000.0 / crate::display_refresh_rate().max(1.0);
        let left_ms = (period_ms - self.tree.after_layout_ms - 1.0).max(0.0);
        self.tree.frame_deadline = Some(started + std::time::Duration::from_secs_f32(left_ms / 1000.0));
        self.apply_woken();
        self.run_postponed();
        let keyboard = self.accessibility_focused().filter(|_| !self.has_no_keyboard_focus());
        crate::controls::scroll::hold_scroll_bars(&mut self.tree, &self.over, keyboard);
        // Not fullscreen: the root's place is the canvas less the safe area.
        let inset = if self.tree.mobile_fullscreen { crate::types::Thickness::default() } else { self.tree.safe_insets };
        let content = Rect::from_ltrb(inset.left * scale, inset.top * scale, width - inset.right * scale, height - inset.bottom * scale);
        let canvas_size = Size::new(content.width().max(0.0) / scale.max(0.1), content.height().max(0.0) / scale.max(0.1));
        let insets_changed = std::mem::take(&mut self.insets_changed);
        if insets_changed {
            // Shells follow the safe area by themselves (their bars and pages, when fullscreen).
            for index in 0..self.tree.nodes.len() {
                let Some(id) = self.tree.nodes[index].as_ref().map(|n| n.id) else { continue };
                if self.tree.find::<crate::controls::shell::SkiaShell>(id).is_some() {
                    self.tree.invalidate(id, crate::types::Dirty::APPLY);
                }
            }
            if let Some(handler) = self.insets_handler.as_mut() {
                handler(&mut self.state, self.tree.safe_insets, &mut Cx { tree: &mut self.tree });
            }
            self.state_dirty = true;
        }
        let focused = self.accessibility_focused();
        if focused != self.focus_seen {
            self.focus_seen = focused;
            if let Some(handler) = self.focus_handler.as_mut() {
                handler(&mut self.state, focused, &mut Cx { tree: &mut self.tree });
                self.state_dirty = true;
            }
        }
        if canvas_size != self.tree.canvas_size || insets_changed {
            self.tree.canvas_size = canvas_size;
            if let Some(resized) = self.resized.as_mut() {
                resized(&mut self.state, canvas_size, &mut Cx { tree: &mut self.tree });
            }
            self.state_dirty = true;
        }
        self.flush_input();
        if animators::tick(&mut self.tree, &mut self.state, time_ms, false) {
            self.state_dirty = true;
        }
        self.report_popups_closed();
        if self.state_dirty {
            self.state_dirty = false;
            self.tree.run_observers(&self.state);
        }
        self.apply_focus_request();
        self.update_fps_labels();
        // The mouse stayed outside every window: popups that close then close.
        if let Some(at) = self.left_all_at
            && time_ms - at >= crate::popups::LEAVE_GRACE_MS
        {
            self.left_all_at = None;
            let leaving: Vec<u32> = self.tree.popups.iter().filter(|p| p.options.close_on_pointer_leave).map(|p| p.id).collect();
            for id in leaving {
                self.tree.close_popup(id);
            }
        }
        // Pictures that arrived go to their controls under the frame's upload budget; what they
        // mark is laid out and drawn in this frame.
        images::run_retries(&mut self.tree);
        images::hand_over(&mut self.tree, scale);
        layout::commit(&mut self.tree);
        if self.hover_popup.is_some_and(|id| !self.tree.popups.iter().any(|p| p.id == id)) {
            self.hover_popup = None;
        }
        animators::follow_visibility(&mut self.tree, time_ms);

        let root = self.tree.root;
        if let Some(root) = root {
            layout::measure(&mut self.tree, &self.fonts, &self.state, root, content.width(), content.height(), scale);
            layout::arrange(&mut self.tree, &self.fonts, &self.state, root, content, scale);
            self.layout_popups(content, scale);
            layout::relayout_independent(&mut self.tree, &self.fonts, &self.state);
            paint::auto_cache(&mut self.tree);
            // A popup in a window of its own takes the keyboard once its window is shown: before,
            // it has no place on the screen, so no node to focus.
            let shown = |p: &crate::popups::Popup| p.window.is_some() || !p.in_window(self.popup_windows_on);
            if let Some(newest) =
                self.tree.popups.iter().rev().find(|p| !p.options.passive).filter(|p| p.id > self.popups_focused && shown(p)).map(|p| (p.id, p.root))
            {
                self.popups_focused = newest.0;
                self.focus_opened_popup(newest.1);
            }
            self.update_tooltip(time_ms);
            // Image handlers run before the bitmap is first painted. What they change (a source set
            // from a preload's `done`) is laid out again before this frame's paint, so a picture
            // never draws empty between its old and its new bitmap; a handler that one of those
            // changes runs (a source already loaded reports success) runs too. Frames without
            // handlers pay nothing.
            for _ in 0..3 {
                if !images::dispatch(&mut self.tree, &mut self.state) {
                    break;
                }
                self.state_dirty = true;
                layout::commit(&mut self.tree);
                layout::measure(&mut self.tree, &self.fonts, &self.state, root, content.width(), content.height(), scale);
                layout::arrange(&mut self.tree, &self.fonts, &self.state, root, content, scale);
                self.layout_popups(content, scale);
                layout::relayout_independent(&mut self.tree, &self.fonts, &self.state);
            }
        }
        self.release_recycled_focus();
        self.prepared = Some((time_ms, content, started, root.is_some()));
        self.laid_out_at = Some(std::time::Instant::now());
    }

    /// Draws a frame at `time_ms`: `prepare`, unless the host ran it for this time already, then
    /// the paint.
    pub fn draw(&mut self, canvas: &Canvas, gpu: &mut Gpu, width: f32, height: f32, scale: f32, time_ms: f64) {
        if self.prepared.is_none_or(|p| p.0 != time_ms) {
            self.prepare(width, height, scale, time_ms);
        }
        let Some((_, content, started, laid_out)) = self.prepared.take() else { return };
        self.reuse_prepared = false;
        // Caches replaced during the previous frame: that frame was submitted, they can go now.
        self.tree.drops.clear();
        // A new GPU context (the old one was lost): what lived on the old one is dead.
        if gpu.epoch() != self.tree.gpu_epoch {
            self.tree.gpu_epoch = gpu.epoch();
            paint::gpu_changed(&mut self.tree);
        }
        // GPU warm-up (games compile their shaders while loading): the screen at rest is drawn
        // where it was recorded, and a shader draw (a gradient, an image) moved for the first time,
        // by a scroll, needs another GPU program, which the driver compiles in that frame (Mali:
        // 8 to 12 ms, a dropped frame on the first fling). Once, when the first screen settled, it
        // is drawn moved by a pixel under this frame and submitted, so the programs exist before
        // the first scroll; the frame drawn over it covers every pixel.
        if self.warm == Warm::Due
            && laid_out
            && let Some(root) = self.tree.root
        {
            self.warm = Warm::Done;
            let Tree { nodes, render, drops, animators, bakes, .. } = &mut self.tree;
            let image_blits = std::cell::Cell::new(0);
            canvas.save();
            canvas.translate((0.0, 1.0));
            let mut cx = PaintCx {
                canvas,
                rect: content,
                scale,
                id: root,
                fonts: &self.fonts,
                nodes,
                animators,
                render,
                drops,
                gpu,
                bakes,
                offthread: false,
                target: None,
                playback_distorted: false,
                image_blits: &image_blits,
                alpha: 1.0,
            };
            paint::render(&mut cx, root);
            canvas.restore();
            // Submitted now: the full clear below drops the draws queued before it.
            if let Some(mut context) = canvas.direct_context() {
                context.flush_and_submit();
            }
        }
        canvas.clear(self.background);
        let (Some(root), true) = (self.tree.root, laid_out) else { return };
        let full = content;

        let Tree { nodes, render, drops, animators, bakes, popups, .. } = &mut self.tree;
        let fonts = &self.fonts;
        let image_blits = std::cell::Cell::new(0);
        let mut cx = PaintCx {
            canvas,
            rect: full,
            scale,
            id: root,
            fonts,
            nodes,
            animators,
            render,
            drops,
            gpu,
            bakes,
            offthread: false,
            target: None,
            playback_distorted: false,
            image_blits: &image_blits,
            alpha: 1.0,
        };
        paint::render(&mut cx, root);
        // Popup windows drawn on the canvas, over everything.
        {
            for p in popups.iter().filter(|p| !p.in_window(self.popup_windows_on)) {
                (cx.id, cx.rect) = (p.root, p.rect);
                paint::render(&mut cx, p.root);
            }
        }
        // Shader files and textures paint found missing are fetched; arrived ones reach their effects.
        crate::effects::after_paint(&mut self.tree);
        // React OnCompilationError: shader effects that failed to compile or load during that paint.
        if crate::effects::dispatch_errors(&mut self.tree, &mut self.state) {
            self.state_dirty = true;
        }
        self.frame_times.push_back(time_ms);
        while self.frame_times.front().is_some_and(|t| *t <= time_ms - 1000.0) {
            self.frame_times.pop_front();
        }
        let frame_time_ms = started.elapsed().as_secs_f32() * 1000.0;
        if let Some(at) = self.laid_out_at.take() {
            self.tree.after_layout_ms = at.elapsed().as_secs_f32() * 1000.0;
        }
        self.tree.frame_stats = FrameStats { frame_time_ms, fps: self.frame_times.len() as u32 };
        self.draw_focus_ring(canvas, scale, None);
        self.fps.measure(time_ms);
        if self.fps.on {
            self.fps.draw(canvas, &self.fonts, content.bottom(), scale);
        }
        self.hover_after_frame(time_ms);
        idle_gpu(&mut self.tree, gpu, height, started.elapsed().as_secs_f32() * 1000.0);
        self.fps.chained = self.needs_draw();
        // The focused control may have moved: the host's keyboard follows it.
        self.update_text_input();
        if self.accessibility_on {
            // A modal that came or went: the snapshot follows in this frame.
            let modal = self.update_modal();
            // A live region that changed is read in this frame (as after a screen reader's action).
            if modal.is_some() || std::mem::take(&mut self.tree.live_changed) {
                self.accessibility_built_ms = f64::NEG_INFINITY;
            }
            let rebuilt = time_ms - self.accessibility_built_ms >= ACCESSIBILITY_INTERVAL_MS;
            if rebuilt {
                self.build_accessibility(width, height, scale, time_ms);
            } else {
                self.accessibility_stale = true;
            }
            if let Some(focus) = modal {
                self.modal_focus(focus);
            }
            if rebuilt {
                self.focus_follows_snapshot();
                self.focus_turned_carousel();
            }
        }
        if self.group_request.is_some() {
            self.process_group_request();
        }
        if self.text_drag.is_some() {
            self.text_drag_frame();
        }
        // A modal whose buttons show a moment after it: the keyboard goes in once one does, unless
        // the modal went, the wait ended or the keyboard is in it already.
        if let Some((modal, deadline)) = self.modal_into {
            let tree = &self.tree;
            let inside = self.tree.accessibility_focused.is_some_and(|k| std::iter::successors(Some(k), |c| tree.parent(*c)).any(|c| c == modal));
            if self.active_modal != Some(modal) || self.tree.time_ms > deadline || inside || self.focus_into(modal) {
                self.modal_into = None;
            } else {
                self.tree.needs_frame = true;
            }
        }
        // A "keep" waits for the popup that closed to be reported (next frame), then goes.
        if matches!(self.tree.accessibility_focus_request, Some((None, _))) && self.tree.popups_closed.is_empty() {
            self.tree.accessibility_focus_request = None;
        }
        if matches!(self.tree.accessibility_focus_request, Some((Some(_), _)))
            && let Some((Some(control), deadline)) = self.tree.accessibility_focus_request.take()
            && self.tree.node(control).is_some()
            && self.tree.time_ms <= deadline
        {
            self.accessibility_stale = true;
            self.fresh_accessibility();
            if self.tree.accessibility.iter().any(|n| n.control == control) {
                let ring = self.focus_ring;
                self.keyboard_focus(control);
                self.focus_ring = ring;
            } else {
                self.tree.accessibility_focus_request = Some((Some(control), deadline));
                self.tree.needs_frame = true;
            }
        }
    }

    /// Frame end: the item a group key asked for gets the keyboard once it is drawn; until then the
    /// scroll above the group brings it in (C# ProcessGroupFocus). Items that take no input or are
    /// hidden are passed over in the key's direction; after 3 s without the item the request ends.
    fn process_group_request(&mut self) {
        use crate::controls::layout::SkiaLayout;
        let Some(mut request) = self.group_request.take() else { return };
        if self.tree.node(request.group).is_none() || self.tree.time_ms > request.deadline {
            return;
        }
        self.accessibility_stale = true;
        self.fresh_accessibility();
        let count = self.tree.find::<SkiaLayout>(request.group).map_or(0, |l| l.items_count());
        while let Some(cell) = self.tree.find::<SkiaLayout>(request.group).and_then(|l| l.templated_item(request.index)) {
            let hidden = self.tree.hidden(cell);
            let inside = |control: ControlId| std::iter::successors(Some(control), |c| self.tree.parent(*c)).any(|c| c == cell);
            if !hidden && !self.tree.accessibility.iter().any(|n| inside(n.control)) {
                // Realized but not drawn yet.
                break;
            }
            let target = if request.last { self.item_last_target(cell) } else { self.item_target(cell) };
            if let Some(node) = target.filter(|_| !hidden) {
                self.keyboard_focus(node);
                return;
            }
            let Some(next) = request.index.checked_add_signed(request.step).filter(|n| *n < count) else { return };
            (request.index, request.deadline, request.scrolled) = (next, self.tree.time_ms + 3000.0, false);
        }
        if !request.scrolled {
            request.scrolled = true;
            let mut scroll = self.tree.parent(request.group);
            while let Some(s) = scroll.filter(|s| self.tree.find::<crate::controls::scroll::SkiaScroll>(*s).is_none()) {
                scroll = self.tree.parent(s);
            }
            if let Some(scroll) = scroll {
                use crate::controls::scroll::RelativePositionType;
                let at = if request.step > 0 { RelativePositionType::End } else { RelativePositionType::Start };
                Cx { tree: &mut self.tree }.scroll_to_index(scroll, request.index, at, 0.0);
            }
        }
        self.group_request = Some(request);
        self.tree.needs_frame = true;
    }

    /// Rebuilds the accessibility snapshot (React SkiaAccessibilityManager.OnFrameEnd): every
    /// visible control with a role, its drawn bounds in points, sorted top to bottom. Kept when
    /// nothing differs from the last one.
    fn build_accessibility(&mut self, width: f32, height: f32, scale: f32, time_ms: f64) {
        self.accessibility_built_ms = time_ms;
        self.accessibility_stale = false;
        // The order is kept from a snapshot taken while the focused control was alive: one taken
        // after it went (its popup closed) no longer knows which layer it was in.
        if let Some(focused) = self.tree.accessibility_focused
            && self.tree.node(focused).is_some()
            && self.tree.accessibility.iter().any(|n| n.control == focused)
        {
            self.focus_order.clear();
            // With its layer: the page (`None`) or the popup it is in.
            let tree = &self.tree;
            self.focus_order.extend(tree.accessibility.iter().map(|n| (n.control, tree.popup_of(n.control).map(|p| p.id))));
        }
        let Some(root) = self.tree.root else { return };
        let mut list = std::mem::take(&mut self.accessibility_next);
        list.clear();
        let mut stack = std::mem::take(&mut self.accessibility_stack);
        // The app's root, then the popup windows over it, each read on its own: a popup in a
        // window of its own maps from its pixels to the canvas's, wherever it is on the screen.
        let mut main_len = 0;
        for seed in 0..=self.tree.popups.len() {
            let (seed_root, seed_matrix, popup) = match seed.checked_sub(1).map(|i| &self.tree.popups[i]) {
                // An active modal: only it, of the app's tree.
                None => match self.active_modal {
                    Some(modal) => (modal, matrix_above(&self.tree, modal), false),
                    None => (root, Matrix::new_identity(), false),
                },
                Some(p) if p.options.passive => continue,
                Some(p) if !p.in_window(self.popup_windows_on) => (p.root, Matrix::new_identity(), true),
                Some(p) => match p.window {
                    Some((_, own, offset)) => {
                        let mut m = Matrix::translate(offset);
                        m.pre_scale((scale / own.max(0.1), scale / own.max(0.1)), None);
                        (p.root, m, true)
                    }
                    // Not shown yet.
                    None => continue,
                },
            };
            stack.push((seed_root, seed_matrix, None, false, !tap_reaches_ancestors(&self.tree, seed_root), None));
        while let Some((id, matrix, parent, inside_look, cut_off, open)) = stack.pop() {
            let mut below_parent = parent;
            let Some(node) = self.tree.node(id) else { continue };
            if !node.base.p.is_visible || node.base.p.opacity <= 0.0 || node.base.offscreen {
                continue;
            }
            // A drawer slid away (C# InClosedDrawer): its open place is its rect without its
            // translation; what lies outside that place is not read until it opens (its header stays).
            let open = match self.tree.find::<crate::controls::drawer::SkiaDrawer>(id) {
                Some(_) if node.base.p.translation_x != 0.0 || node.base.p.translation_y != 0.0 => Some(matrix.map_rect(node.base.rect).0),
                _ => open,
            };
            let matrix = match self.tree.render.get(id.index as usize).and_then(|r| r.matrix) {
                Some(own) => Matrix::concat(&matrix, &own),
                None => matrix,
            };
            let (p, kind) = (&node.base.p, node.kind.as_deref());
            // .NET CanReceiveGesture(Tapped): no tap reaches an input-transparent control or one under
            // an input-transparent ancestor or a lock that holds taps back; it is no Tab stop either.
            let cut_off = cut_off || p.input_transparent;
            let is_modal = self.active_modal == Some(id);
            // Set on the control, else the app's default for its type, else the control's own;
            // the active modal is a dialog unless it has a role.
            let role = match &*p.accessibility_role {
                "" => std::borrow::Cow::Borrowed(
                    kind.and_then(|k| type_role(&self.accessibility_roles, k).or_else(|| k.accessibility_role()))
                        .unwrap_or(if is_modal {
                            Aria::DIALOG
                        } else if crate::PRERENDER.get() && kind.and_then(|k| k.accessibility_label()).is_some_and(|l| !l.trim().is_empty()) {
                            // A static pre-render keeps every text, also those the app gave no role.
                            Aria::TEXT
                        } else {
                            ""
                        }),
                ),
                _ => p.accessibility_role.clone(),
            };
            // A text inside a button, a radio, a tab... is the control's look: its name says it
            // (ARIA children presentational). Selectable text and controls nested in it stay.
            let look = inside_look && !is_control_role(&role) && !p.accessibility_text_selectable;
            let children_look = inside_look || children_presentational(&role);
            if !role.is_empty() && role != Aria::PRESENTATION && !look {
                let rect = matrix.map_rect(node.base.rect).0;
                let outside = !popup && !crate::PRERENDER.get() && (rect.right < -width || rect.bottom < -height || rect.left > 2.0 * width || rect.top > 2.0 * height);
                let slid_away = open.is_some_and(|o| rect.right.min(o.right) - rect.left.max(o.left) <= 1.0 || rect.bottom.min(o.bottom) - rect.top.max(o.top) <= 1.0);
                if rect.width() > 0.0 && rect.height() > 0.0 && !outside && !slid_away {
                    let label = match p.accessibility_label.as_str() {
                        "" => kind.and_then(|k| k.accessibility_label()).map(|l| l.into_owned()).unwrap_or_default(),
                        label => label.to_owned(),
                    };
                    // A modal (a wrapper whose tap outside closes it) is no Tab stop unless the app says so.
                    let can_interact = match is_modal {
                        true => Some(p.accessibility_can_interact == Some(true)),
                        false => p.accessibility_can_interact.or_else(|| kind.and_then(|k| k.accessibility_can_interact())),
                    };
                    let s = scale.max(0.1);
                    below_parent = Some(id.index);
                    list.push(AccessibilityNode {
                        id: id.index,
                        control: id,
                        role,
                        label,
                        hint: p.accessibility_hint.clone(),
                        rect: Rect::new(rect.left / s, rect.top / s, rect.right / s, rect.bottom / s),
                        can_interact: !cut_off && can_interact.unwrap_or(node.handlers.taps()),
                        is_pressed: p.accessibility_is_pressed.or_else(|| kind.and_then(|k| k.accessibility_is_pressed())),
                        is_expanded: p.accessibility_is_expanded,
                        value: kind.and_then(|k| k.accessibility_value()),
                        text_value: kind.and_then(|k| k.accessibility_text_value()).map(|v| v.into_owned()).unwrap_or_default(),
                        scrolls: self.tree.find::<crate::controls::scroll::SkiaScroll>(id).map_or((false, false), |s| s.scroll_axes()),
                        live: p.accessibility_live.clone(),
                        text_lines: match (p.accessibility_text_selectable, kind) {
                            (true, Some(k)) => k.accessibility_text_lines(scale),
                            _ => Vec::new(),
                        },
                        parent,
                        group: None,
                        modal: is_modal,
                        has_context_menu: node.handlers.input.as_ref().is_some_and(|h| h.context_menu.is_some()),
                        is_password: kind.is_some_and(|k| k.accessibility_is_password()),
                    });
                }
            }
            let mut below = matrix;
            below.pre_translate(node.base.content_offset);
            // Reversed: children come off the stack in tree order, which equal positions keep.
            let children_cut_off = cut_off || locks_taps(p.lock_children_gestures);
            // A carousel: only its current slide is read and has Tab stops; the neighbours that peek
            // in are reached by turning it (C# InOtherSlide).
            let current = self.tree.find::<crate::controls::carousel::SkiaCarousel>(id).map(|c| c.selected_index());
            let tree = &self.tree;
            let other_slide = |(i, c): &(usize, &ControlId)| {
                current.is_some_and(|sel| tree.find::<crate::controls::layout::SkiaLayout>(id).and_then(|l| l.templated_index(**c)).unwrap_or(*i) != sel)
            };
            stack.extend(node.children.iter().enumerate().rev().filter(|e| !other_slide(e)).map(|(_, c)| (*c, below, below_parent, children_look, children_cut_off, open)));
        }
            if seed == 0 {
                main_len = list.len();
            }
        }
        // A nameless active modal (a popup host) around a named dialog reads as that one dialog
        //: the host takes the dialog's role and name, the dialog is not read again.
        if let Some(modal) = self.active_modal
            && let Some(at) = list.iter().position(|n| n.control == modal && n.label.is_empty())
        {
            let tree = &self.tree;
            let inside = |c: ControlId| std::iter::successors(tree.parent(c), |p| tree.parent(*p)).any(|p| p == modal);
            let named = list.iter().position(|n| (n.role == Aria::DIALOG || n.role == Aria::ALERT_DIALOG) && !n.label.is_empty() && inside(n.control));
            if let Some(named) = named {
                let dialog = list.remove(named);
                if named < main_len {
                    main_len -= 1;
                }
                let host = &mut list[if named < at { at - 1 } else { at }];
                let host_id = host.id;
                (host.role, host.label) = (dialog.role, dialog.label);
                if host.hint.is_empty() {
                    host.hint = dialog.hint;
                }
                for node in list.iter_mut().filter(|n| n.parent == Some(dialog.id)) {
                    node.parent = Some(host_id);
                }
            }
        }
        let (app, popups) = list.split_at_mut(main_len);
        reading_order(&self.tree, scale, app);
        reading_order(&self.tree, scale, popups);
        // The arrow-key group of each node and the group's item that holds it.
        for i in 0..list.len() {
            let (mut at, mut group) = (list[i].parent, None);
            while let Some(id) = at {
                let Some(node) = list.iter().find(|n| n.id == id) else { break };
                if GROUP_ROLES.contains(&&*node.role) {
                    group = Some(node.control);
                    break;
                }
                at = node.parent;
            }
            list[i].group = group.and_then(|group| {
                let mut item = list[i].control;
                while let Some(parent) = self.tree.parent(item) {
                    if parent == group {
                        return Some((group.index, item.index));
                    }
                    item = parent;
                }
                None
            });
        }
        let same = list.len() == self.tree.accessibility.len()
            && list.iter().zip(&self.tree.accessibility).all(|(a, b)| {
                a.control == b.control
                    && a.role == b.role
                    && a.label == b.label
                    && a.hint == b.hint
                    && a.can_interact == b.can_interact
                    && a.is_pressed == b.is_pressed
                    && a.is_expanded == b.is_expanded
                    && a.value == b.value
                    && a.scrolls == b.scrolls
                    && a.live == b.live
                    && a.parent == b.parent
                    && a.group == b.group
                    && a.text_lines.len() == b.text_lines.len()
                    && a.text_lines.iter().zip(&b.text_lines).all(|(x, y)| {
                        x.text == y.text
                            && (x.left - y.left).abs() <= 0.5
                            && (x.top - y.top).abs() <= 0.5
                            && x.font_size == y.font_size
                    })
                    && (a.rect.left - b.rect.left).abs() <= 0.5
                    && (a.rect.top - b.rect.top).abs() <= 0.5
                    && (a.rect.right - b.rect.right).abs() <= 0.5
                    && (a.rect.bottom - b.rect.bottom).abs() <= 0.5
            });
        self.accessibility_stack = stack;
        if same {
            self.accessibility_next = list;
        } else {
            self.accessibility_next = std::mem::replace(&mut self.tree.accessibility, list);
            self.accessibility_changed = true;
            self.accessibility_revision += 1;
        }
    }

    /// Tab, arrows in groups, Enter / Space, Escape and the focus ring for a host with no keyboard
    /// navigation of its own (the desktop host turns it on; off by default).
    pub fn set_keyboard_navigation(&mut self, on: bool) {
        self.keyboard_navigation = on;
    }

    /// Builds the accessibility snapshot (at most once per `ACCESSIBILITY_INTERVAL_MS`, at the
    /// end of a frame) for a host that renders it. The web host turns it on; off by default.
    pub fn set_accessibility_enabled(&mut self, on: bool) {
        self.accessibility_on = on;
        if on {
            self.accessibility_built_ms = f64::NEG_INFINITY;
            self.tree.needs_frame = true;
        }
    }

    /// Routes one gesture into the tree. Returns the control that consumed it. Handlers read the
    /// gesture with `Cx::gesture` (the button of a tap).
    pub fn process_gesture(&mut self, gesture: Gesture) -> Option<ControlId> {
        self.tree.gesture = Some(gesture);
        let consumed = self.route_gesture(gesture);
        self.tree.gesture = None;
        consumed
    }

    fn route_gesture(&mut self, gesture: Gesture) -> Option<ControlId> {
        let pressing = matches!(
            gesture.kind,
            GestureKind::Down | GestureKind::Panning | GestureKind::Up | GestureKind::Tapped | GestureKind::LongPressing
        );
        let root = match self.input_popup {
            Some(id) => self.tree.popups.iter().find(|p| p.id == id)?.root,
            None => match self.popup_on_canvas_at(gesture.location) {
                Some(root) => root,
                None => {
                    // A press outside the popup windows closes them and goes nowhere, as a click
                    // beside a native menu does; a right click still asks for a new menu there.
                    // The wheel outside closes them too, and still scrolls.
                    if gesture.kind == GestureKind::Wheel {
                        Cx { tree: &mut self.tree }.close_popup_windows();
                    }
                    if gesture.kind == GestureKind::Down {
                        self.eating_press = self.tree.popups.iter().any(|p| !p.options.passive);
                        Cx { tree: &mut self.tree }.close_popup_windows();
                    }
                    if self.eating_press && pressing {
                        return None;
                    }
                    self.tree.root?
                }
            },
        };
        if gesture.kind == GestureKind::Down {
            self.eating_press = false;
        }
        let claimed_before = self.tree.focus_request.is_some();
        let routing = Routing { state: &mut self.state, state_dirty: &mut self.state_dirty, over: &mut self.over_next, by_z: &mut self.by_z };
        let mut router = Router { tree: &mut self.tree, r: routing, pressed: None };
        if gesture.kind == GestureKind::Down {
            self.owner = None;
        } else if let Some(owner) = self.owner
            // The gestures replayed to the owner first (React / C# IsSavedGesture).
            && matches!(gesture.kind, GestureKind::Panning | GestureKind::Up | GestureKind::Wheel)
        {
            let alive = router.tree.node(owner).is_some_and(|n| n.base.p.is_visible && !n.base.p.input_transparent);
            let consumed = if alive { router.route(owner, &gesture, to_local(router.tree, owner, gesture.location)) } else { None };
            if consumed.is_some() {
                // It still wants the gesture: nobody else sees this one.
                self.owner = if gesture.kind == GestureKind::Up { None } else { consumed };
                self.apply_focus_request();
                return consumed;
            }
            // It let go (a button whose press turned into a pan). A wheel it did not use leaves the
            // press with it.
            if gesture.kind != GestureKind::Wheel {
                self.owner = None;
            }
        }
        // A wheel event of the spin going on: to the control that used the spin's first one, which
        // keeps it even when it cannot move further (the page around does not take over halfway).
        if gesture.kind == GestureKind::Wheel
            && !gesture.wheel_zoom
            && let Some((latched, at, horizontal)) = self.wheel_latch
            && horizontal == gesture.wheel_horizontal
            && gesture.time_ms - at < WHEEL_GESTURE_GAP_MS
            && router.tree.node(latched).is_some_and(|n| n.base.p.is_visible && !n.base.p.input_transparent)
        {
            router.route(latched, &gesture, to_local(router.tree, latched, gesture.location));
            self.wheel_latch = Some((latched, gesture.time_ms, horizontal));
            self.apply_focus_request();
            return Some(latched);
        }
        let point = to_local(router.tree, root, gesture.location);
        let consumed = router.route(root, &gesture, point);
        if gesture.kind == GestureKind::Wheel {
            self.wheel_latch = consumed.filter(|_| !gesture.wheel_zoom).map(|c| (c, gesture.time_ms, gesture.wheel_horizontal));
        }
        // Only the press has an owner: a wheel between presses, a hover, a long press and the
        // context menu go to what is under the pointer every time.
        match gesture.kind {
            GestureKind::Down | GestureKind::Panning => self.owner = consumed,
            GestureKind::Up => self.owner = None,
            _ => {}
        }
        if gesture.kind == GestureKind::Tapped && !claimed_before && self.tree.focus_request.is_none() {
            self.focus_after_tap(consumed);
        }
        self.apply_focus_request();
        consumed
    }

    /// DrawnUI's focus rule: the canvas decides on the completed tap only. The consumer takes the
    /// focus when it can be focused; a tap over nothing clears it; a tap on a control that does
    /// not take focus leaves it where it is; a locked focus stays in every case. Skipped when a
    /// control claimed the focus during this gesture (an editor on its Down).
    fn focus_after_tap(&mut self, consumed: Option<ControlId>) {
        let focused = self.focused();
        if focused.is_some_and(|f| self.tree.base(f).is_some_and(|b| b.p.lock_focus)) {
            return;
        }
        match consumed {
            // A tap on the text field that has the focus: its soft keyboard shows again (the user
            // may have closed it with Back, or the app was in the background).
            Some(c) if Some(c) == focused => {
                if self.tree.node(c).and_then(|n| n.kind.as_deref()).is_some_and(|k| k.wants_text_input()) {
                    self.keyboard_reshow = true;
                }
            }
            Some(c) => {
                if self.tree.base(c).is_some_and(|b| b.p.can_be_focused) {
                    self.focus(Some(c));
                }
            }
            None => self.focus(None),
        }
    }
}

/// The keys a group takes: arrows, Home / End, PageUp / PageDown (C# SkiaAccessibilityManager.Key).
/// The item of a recycled group a key asked for (`Ui::move_in_group`), by item index.
#[derive(Clone, Copy)]
struct GroupRequest {
    group: ControlId,
    index: usize,
    /// Where to go on when the item takes no input.
    step: isize,
    /// The item's last stop takes the keyboard, not its first (Shift+Tab).
    last: bool,
    deadline: f64,
    scrolled: bool,
}

const GROUP_KEYS: [&str; 8] = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"];

/// Roles whose items are one Tab stop, walked with the arrows (C# Aria.IsCompositeRole).
const GROUP_ROLES: [&str; 8] = [Aria::LIST, Aria::LIST_BOX, Aria::GRID, Aria::TOOLBAR, Aria::RADIO_GROUP, Aria::TAB_LIST, Aria::MENU, Aria::MENU_BAR];

/// The control and every control above it are visible (C# IsVisible, IsHiddenByAncestor).
/// Reading order (C# SkiaAccessibilityManager), by scroll: the nodes
/// of a scroll take the scroll's place among the nodes around it, and are ordered among themselves
/// inside it, so the order is the same at any scroll position (the content scrolled up under a
/// fixed header still reads after it, the content below the view before the footer). On each
/// level: by top, then left, then depth (a container before what it holds); a node joins a row
/// when its top or middle is within half the smaller height of every node already in the row
/// (its own containers excepted); a row is read left to right, so vertically centered controls
/// of different heights keep their visual order.
fn reading_order(tree: &Tree, scale: f32, list: &mut [AccessibilityNode]) {
    // The scrolls each node is in, outermost first.
    let chains: Vec<Vec<ControlId>> = list
        .iter()
        .map(|n| {
            let mut chain: Vec<ControlId> = std::iter::successors(tree.parent(n.control), |c| tree.parent(*c))
                .filter(|c| tree.find::<crate::controls::scroll::SkiaScroll>(*c).is_some())
                .collect();
            chain.reverse();
            chain
        })
        .collect();
    let mut out = Vec::with_capacity(list.len());
    order_level(tree, scale, list, &chains, 0, (0..list.len()).collect(), &mut out);
    let rank: std::collections::HashMap<u32, usize> = out.iter().enumerate().map(|(r, i)| (list[*i].id, r)).collect();
    list.sort_by_key(|n| rank.get(&n.id).copied().unwrap_or(usize::MAX));
}

/// One level of `reading_order`: the nodes `nodes` share the scrolls `chains[..][..depth]`. A node
/// in no deeper scroll stands for itself; the nodes of one deeper scroll stand together as that
/// scroll's box, then go in their own order at its place.
fn order_level(tree: &Tree, scale: f32, list: &[AccessibilityNode], chains: &[Vec<ControlId>], depth: usize, nodes: Vec<usize>, out: &mut Vec<usize>) {
    enum Item {
        Node(usize),
        Scroll(Vec<usize>),
    }
    // (rect, item, control, depth): control and depth put a container before what it holds.
    let mut items: Vec<(Rect, Item, ControlId, usize)> = Vec::with_capacity(nodes.len());
    let mut scrolls: Vec<(ControlId, usize)> = Vec::new();
    let depth_of = |id: ControlId| std::iter::successors(tree.parent(id), |c| tree.parent(*c)).count();
    for i in nodes {
        let Some(&scroll) = chains[i].get(depth) else {
            items.push((list[i].rect, Item::Node(i), list[i].control, depth_of(list[i].control)));
            continue;
        };
        match scrolls.iter().find(|(s, _)| *s == scroll) {
            Some((_, at)) => {
                if let Item::Scroll(members) = &mut items[*at].1 {
                    members.push(i);
                }
            }
            None => {
                // The scroll's box on the canvas, points; else where its nodes are.
                let s = scale.max(0.1);
                let rect = drawn_rect(tree, scroll).map_or(list[i].rect, |r| Rect::new(r.left / s, r.top / s, r.right / s, r.bottom / s));
                scrolls.push((scroll, items.len()));
                items.push((rect, Item::Scroll(vec![i]), scroll, depth_of(scroll)));
            }
        }
    }
    items.sort_by(|a, b| a.0.top.total_cmp(&b.0.top).then(a.0.left.total_cmp(&b.0.left)).then(a.3.cmp(&b.3)));
    // A node joins a row only when it matches every node already in it (its own containers
    // excepted): tops or middles within half the smaller height. Beside the middle of a tall
    // picture, a text is not in its title's row.
    let inside = |id: ControlId, of: ControlId| std::iter::successors(Some(id), |c| tree.parent(*c)).any(|c| c == of);
    let joins = |items: &[(Rect, Item, ControlId, usize)], row: usize, i: usize| {
        let (next, id) = (items[i].0, items[i].2);
        items[row..i].iter().all(|m| {
            let half = m.0.height().min(next.height()) / 2.0;
            inside(id, m.2) || next.top - m.0.top < half || ((next.top + next.bottom) / 2.0 - (m.0.top + m.0.bottom) / 2.0).abs() < half
        })
    };
    let mut row = 0;
    for i in 1..=items.len() {
        if i < items.len() && joins(&items, row, i) {
            continue;
        }
        items[row..i].sort_by(|a, b| a.0.left.total_cmp(&b.0.left).then(a.0.top.total_cmp(&b.0.top)).then(a.3.cmp(&b.3)));
        row = i;
    }
    for (_, item, _, _) in items {
        match item {
            Item::Node(i) => out.push(i),
            Item::Scroll(members) => order_level(tree, scale, list, chains, depth + 1, members, out),
        }
    }
}

fn shown(tree: &Tree, id: ControlId) -> bool {
    let mut at = Some(id);
    while let Some(control) = at {
        match tree.base(control) {
            Some(base) if base.p.is_visible && base.p.opacity > 0.0 => at = tree.parent(control),
            _ => return false,
        }
    }
    true
}

impl Tree {
    /// Feature `designer`: where a control was drawn on the canvas at the last frame, pixels: its
    /// rect through every matrix recorded while painting (transforms, scroll offsets, also under a
    /// cached parent), as tooltips and popups anchor to it. `None` for a control that is gone.
    #[cfg(feature = "designer")]
    pub fn drawn_rect(&self, id: impl Into<ControlId>) -> Option<Rect> {
        drawn_rect(self, id.into())
    }
}

/// After a frame: the first control waiting for idle GPU work that does some (`Control::idle_gpu`).
/// Controls under a hidden ancestor are not asked. Nothing at all on the CPU.
fn idle_gpu(tree: &mut Tree, gpu: &mut Gpu, canvas_height: f32, frame_ms: f32) {
    if (tree.idle_gpu.is_empty() && tree.gpu_tasks.is_empty()) || gpu.backend().is_none() {
        return;
    }
    if !idle_gpu_controls(tree, gpu, canvas_height, frame_ms) {
        gpu_tasks(tree, gpu, canvas_height, frame_ms);
    }
    // Tasks waiting (`Cx::queue_gpu_task`): the next frame comes for them.
    if !tree.gpu_tasks.is_empty() {
        tree.needs_frame = true;
    }
}

/// `Cx::queue_gpu_task`'s tasks after a frame, in order, until one works.
fn gpu_tasks(tree: &mut Tree, gpu: &mut Gpu, canvas_height: f32, frame_ms: f32) {
    let mut tasks = std::mem::take(&mut tree.gpu_tasks);
    let mut i = 0;
    while i < tasks.len() {
        let mut cx = IdleGpuCx { gpu: &mut *gpu, rect: Rect::default(), canvas_height, scale: 1.0, frame_ms };
        match tasks[i](&mut cx) {
            IdleGpu::Wait | IdleGpu::Later => i += 1,
            IdleGpu::Done => {
                drop(tasks.remove(i));
            }
            IdleGpu::Worked => {
                drop(tasks.remove(i));
                break;
            }
        }
    }
    tasks.append(&mut tree.gpu_tasks);
    tree.gpu_tasks = tasks;
}

/// The controls of `request_idle_gpu`; true when one worked (nothing else works after this frame).
fn idle_gpu_controls(tree: &mut Tree, gpu: &mut Gpu, canvas_height: f32, frame_ms: f32) -> bool {
    let mut i = 0;
    while i < tree.idle_gpu.len() {
        let id = tree.idle_gpu[i];
        if tree.node(id).is_none() {
            tree.idle_gpu.remove(i);
            continue;
        }
        if tree.hidden_above(id) || tree.node(id).is_some_and(|n| !n.base.p.is_visible) {
            i += 1;
            continue;
        }
        let rect = tree.screen_rect(id);
        let Some(mut node) = tree.take(id) else { break };
        let scale = node.base.scale;
        let answer = node.kind.as_deref_mut().map_or(IdleGpu::Done, |control| control.idle_gpu(&mut IdleGpuCx { gpu: &mut *gpu, rect, canvas_height, scale, frame_ms }));
        tree.put_back(node);
        match answer {
            IdleGpu::Wait => i += 1,
            IdleGpu::Later => {
                // No room for it in this frame: the next frame is asked for; a smaller one behind
                // it may fit now.
                tree.needs_frame = true;
                i += 1;
            }
            IdleGpu::Done => {
                tree.idle_gpu.remove(i);
            }
            IdleGpu::Worked => {
                tree.idle_gpu.remove(i);
                return true;
            }
        }
    }
    false
}

/// Where a control is drawn on the canvas, pixels: its rect through every render matrix and
/// scroll offset above it, as the accessibility snapshot maps it.
pub(crate) fn drawn_rect(tree: &Tree, id: ControlId) -> Option<Rect> {
    // Walked up from the control, each parent's matrix and content offset put in front: no
    // allocation (the host's text input follows a focused field every frame).
    let own = |at: ControlId| tree.render.get(at.index as usize).and_then(|r| r.matrix).unwrap_or_else(Matrix::new_identity);
    let mut matrix = own(id);
    let mut at = id;
    while let Some(parent) = tree.parent(at) {
        let mut above = own(parent);
        above.pre_translate(tree.base(parent)?.content_offset);
        matrix = Matrix::concat(&above, &matrix);
        at = parent;
    }
    Some(matrix.map_rect(tree.base(id)?.rect).0)
}

/// React SkiaScroll.EnsureVisible: every scroll above the control scrolls, over 250 ms, just far
/// enough to show it with 8 points to spare.
fn ensure_visible(tree: &mut Tree, id: ControlId) {
    use crate::controls::scroll::SkiaScroll;
    const PADDING: f32 = 8.0;
    const MS: f32 = 250.0;
    let Some(mut rect) = tree.base(id).map(|b| b.rect) else { return };
    let mut child = id;
    while let Some(parent) = tree.parent(child) {
        // Where the control is drawn: children move by their parents' content offsets.
        let Some(base) = tree.base(parent) else { return };
        rect.offset(base.content_offset);
        let (viewport, scale) = (base.rect, base.scale.max(0.1));
        if let Some(scroll) = tree.find::<SkiaScroll>(parent) {
            let (x, y) = (scroll.viewport_offset_x(), scroll.viewport_offset_y());
            let mut delta = Point::default();
            if rect.top < viewport.top {
                delta.y = (viewport.top - rect.top) / scale + PADDING;
            } else if rect.bottom > viewport.bottom {
                delta.y = -((rect.bottom - viewport.bottom) / scale + PADDING);
            }
            if rect.left < viewport.left {
                delta.x = (viewport.left - rect.left) / scale + PADDING;
            } else if rect.right > viewport.right {
                delta.x = -((rect.right - viewport.right) / scale + PADDING);
            }
            if !delta.is_zero() {
                Cx { tree: &mut *tree }.scroll_to(parent, x + delta.x, y + delta.y, MS);
            }
        }
        child = parent;
    }
}

/// The role the app gave the control's type or one of its base parts (`default_accessibility_role`).
fn type_role(roles: &[(std::any::TypeId, &'static str)], control: &dyn Control) -> Option<&'static str> {
    let mut part = Some(control);
    while let Some(c) = part {
        let type_id = (c as &dyn Any).type_id();
        if let Some((_, role)) = roles.iter().find(|(t, _)| *t == type_id) {
            return Some(role);
        }
        part = c.inner();
    }
    None
}

/// Runs a hook of the control with only its kind out of the node: the base stays readable and
/// invalidation reaches it, as in the gesture router. `None` when the control is not mounted.
fn with_kind<R>(tree: &mut Tree, id: ControlId, run: impl FnOnce(&mut dyn Control, &mut GestureCx) -> R) -> Option<R> {
    let mut kind = tree.node_mut(id)?.kind.take()?;
    let result = run(&mut *kind, &mut GestureCx::new(&mut *tree, id, Point::default()));
    if let Some(node) = tree.node_mut(id) {
        node.kind = Some(kind);
    }
    Some(result)
}

/// A key to one control: its `on_key` hook, then its handler for the kind. True when used.
fn key_to_control(tree: &mut Tree, state: &mut dyn Any, state_dirty: &mut bool, id: ControlId, event: &KeyEvent<'_>) -> bool {
    let Some(mut handled) = with_kind(tree, id, |kind, cx| kind.on_key(cx, event)) else { return false };
    tree.needs_frame = true;
    let Some(mut node) = tree.take(id) else { return handled };
    if let Some(control) = node.kind.as_deref_mut() {
        let handler = node.handlers.input.as_deref_mut().and_then(|h| match event.kind {
            KeyKind::Down => h.key_down.as_mut(),
            KeyKind::Up => h.key_up.as_mut(),
            KeyKind::Char => h.key_char.as_mut(),
        });
        if let Some(handler) = handler {
            let mut queue = Vec::new();
            let raw = Raw { id, control, base: &mut node.base, queue: &mut queue };
            handled |= handler(raw, state, &mut Cx { tree: &mut *tree }, event);
            tree.queue.append(&mut queue);
            *state_dirty = true;
        }
    }
    tree.put_back(node);
    tree.needs_frame = true;
    handled
}

/// A gesture with no movement and no button: a wheel, a hover, a context menu.
fn plain_gesture(kind: GestureKind, location: Point, time_ms: f64) -> Gesture {
    let zero = Point::default();
    let (start, delta, total, velocity, wheel, cancelled) = (location, zero, zero, zero, 0.0, false);
    let (button, source) = (MouseButton::Left, ContextMenuSource::Mouse);
    let (wheel_horizontal, wheel_zoom, touch, touches, manipulation) = (false, false, false, 0, None);
    Gesture { kind, location, start, delta, total, time_ms, velocity, wheel, wheel_horizontal, wheel_zoom, wheel_pixels: false, cancelled, button, source, touch, touches, manipulation }
}

/// Maps a canvas point into the control's own space, through every ancestor's render transform.
pub(crate) fn to_local(tree: &Tree, id: ControlId, point: Point) -> Point {
    let Some(parent) = tree.parent(id) else { return map_into(tree, id, point) };
    let offset = tree.base(parent).map_or(Point::default(), |b| b.content_offset);
    map_into(tree, id, to_local(tree, parent, point) - offset)
}

/// Maps a point from the parent's space into the control's own (untransformed) space.
fn map_into(tree: &Tree, id: ControlId, point: Point) -> Point {
    match tree.render[id.index as usize].matrix.and_then(|m| m.invert()) {
        Some(inverse) => inverse.map_point(point),
        None => point,
    }
}

/// What the router carries besides the tree. `GestureCx` holds it, so a control can route the
/// gesture into its children from its own hook (`GestureCx::route_children`).
pub(crate) struct Routing<'a> {
    state: &'a mut dyn Any,
    state_dirty: &'a mut bool,
    /// Every control a `Pointer` gesture went through, root first.
    over: &'a mut Vec<ControlId>,
    /// Children sorted by z order: one segment per control being routed, the nested ones after
    /// it; kept for its allocation.
    by_z: &'a mut Vec<ControlId>,
}

impl Routing<'_> {
    fn reborrow(&mut self) -> Routing<'_> {
        Routing { state: &mut *self.state, state_dirty: &mut *self.state_dirty, over: &mut *self.over, by_z: &mut *self.by_z }
    }
}

/// `GestureCx::route_children`: the children pass of `Router::route` for `id` at `point`.
pub(crate) fn route_children(tree: &mut Tree, routing: &mut Routing<'_>, id: ControlId, gesture: &Gesture, point: Point) -> Option<ControlId> {
    Router { tree, r: routing.reborrow(), pressed: None }.route_children(id, gesture, point)
}

struct Router<'a> {
    tree: &'a mut Tree,
    r: Routing<'a>,
    /// The control whose `on_down` / `on_up` ran for this gesture: an Up replayed to the press's
    /// owner and then routed by its place reaches it twice, its handler runs once.
    pressed: Option<ControlId>,
}

impl Router<'_> {
    /// Same order as DrawnUI ProcessGestures: the app's `consume_gestures` handler, the effects,
    /// the control's own hook, its children top-most first, then its tapped handler. `point` is
    /// in the control's own space.
    fn route(&mut self, id: ControlId, gesture: &Gesture, point: Point) -> Option<ControlId> {
        let node = self.tree.node(id)?;
        let (block, consumes) = (node.base.p.block_gestures_below, node.handlers.input.as_ref().is_some_and(|h| h.consume_gestures.is_some()));
        if gesture.kind == GestureKind::Pointer {
            self.r.over.push(id);
        }
        // React / C# ConsumeGestures: the app decides before the control and its children.
        if consumes && self.fire_consume_gestures(id, gesture, point) {
            return Some(id);
        }
        // Effects that take gestures (a ripple, a shader) see it before the control does (C#
        // EffectsGestureProcessors; React SkiaControl.ProcessGestures, before the children).
        if crate::effects::route(self.tree, id, gesture, point) {
            return Some(id);
        }

        let mut children_routed = false;
        if let Some(mut kind) = self.tree.node_mut(id).and_then(|n| n.kind.take()) {
            let mut cx = GestureCx { tree: &mut *self.tree, id, point, routing: Some(self.r.reborrow()), children_routed: false };
            let handled = kind.on_gesture(&mut cx, gesture);
            children_routed = cx.children_routed;
            if let Some(node) = self.tree.node_mut(id) {
                node.kind = Some(kind);
            }
            match handled {
                Handled::Yes => {
                    self.fire_press(id, gesture.kind, point);
                    return Some(id);
                }
                Handled::Tapped => {
                    self.fire_tapped(id, point);
                    return Some(id);
                }
                Handled::By(child) => return Some(child),
                Handled::No => {}
            }
        }

        if !children_routed && let Some(consumed) = self.route_children(id, gesture, point) {
            return Some(consumed);
        }

        // No child took the press: it is this control's (C# SkiaButton / SkiaHotspot Down, Up).
        self.fire_press(id, gesture.kind, point);
        match gesture.kind {
            GestureKind::Tapped if self.fire_tapped(id, point) => return Some(id),
            GestureKind::LongPressing if self.fire_long_pressing(id, point) => return Some(id),
            GestureKind::ContextMenu if self.fire_context_menu(id, gesture, point) => return Some(id),
            _ => {}
        }
        block.then_some(id)
    }

    /// The children part of `route`: none while `lock_children_gestures` keeps them from this
    /// gesture, else each child under the point, top-most first, until one consumes it.
    fn route_children(&mut self, id: ControlId, gesture: &Gesture, point: Point) -> Option<ControlId> {
        let base = self.tree.base(id)?;
        let locked = match base.p.lock_children_gestures {
            LockTouch::Disabled => false,
            LockTouch::Enabled | LockTouch::PassNone => true,
            LockTouch::PassTap => gesture.kind != GestureKind::Tapped,
            LockTouch::PassTapAndLongPress => !matches!(gesture.kind, GestureKind::Tapped | GestureKind::LongPressing),
        };
        if locked {
            return None;
        }
        // Children are drawn moved by the content offset (scrolling).
        let point = point - base.content_offset;
        let tree = &*self.tree;
        if tree.children(id).iter().any(|c| tree.node(*c).is_some_and(|n| n.base.p.z_index != 0)) {
            // Higher z first, equal z by index: a stable sort of this control's segment.
            let start = self.r.by_z.len();
            self.r.by_z.extend_from_slice(tree.children(id));
            self.r.by_z[start..].sort_by_key(|c| tree.node(*c).map_or(0, |n| n.base.p.z_index));
            let mut consumed = None;
            for i in (start..self.r.by_z.len()).rev() {
                consumed = self.route_child(self.r.by_z[i], gesture, point);
                if consumed.is_some() {
                    break;
                }
            }
            // Nested routes pushed after the segment and truncated back to it.
            self.r.by_z.truncate(start);
            return consumed;
        }
        // Top-most last child first, by index: a handler may change the list, so it is looked up
        // again every step and never copied.
        let mut i = self.tree.children(id).len();
        while i > 0 {
            i -= 1;
            let Some(&child) = self.tree.children(id).get(i) else { continue };
            if let Some(consumed) = self.route_child(child, gesture, point) {
                return Some(consumed);
            }
        }
        None
    }

    /// Routes into one child when the point (the parent's space, offset applied) is inside it.
    fn route_child(&mut self, child: ControlId, gesture: &Gesture, point: Point) -> Option<ControlId> {
        let base = self.tree.base(child)?;
        if !base.p.is_visible || base.p.input_transparent || base.offscreen {
            return None;
        }
        let local = map_into(self.tree, child, point);
        let r = base.rect;
        if local.x < r.left || local.x >= r.right || local.y < r.top || local.y >= r.bottom {
            return None;
        }
        self.route(child, gesture, local)
    }

    /// Hands a gesture to one control's hook alone (PointerEnter / PointerExit).
    fn deliver(&mut self, id: ControlId, gesture: &Gesture, point: Point) {
        let Some(mut kind) = self.tree.node_mut(id).and_then(|n| n.kind.take()) else { return };
        kind.on_gesture(&mut GestureCx::new(&mut *self.tree, id, point), gesture);
        if let Some(node) = self.tree.node_mut(id) {
            node.kind = Some(kind);
        }
    }

    /// Runs a handler of the control with the node out of its slot, so the handler can reach the
    /// rest of the tree; its own control is `me`. False when the control has no such handler.
    /// `point` is where the gesture is in the control's space (pixels): `Cx::gesture_point` gives
    /// it in points from the control's top-left while the handler runs.
    fn fire(
        &mut self,
        id: ControlId,
        point: Point,
        run: impl FnOnce(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &mut crate::tree::Handlers) -> bool,
    ) -> bool {
        let Some(mut node) = self.tree.take(id) else { return false };
        let mut fired = false;
        let mut queue = Vec::new();
        if let Some(control) = node.kind.as_deref_mut() {
            let (rect, scale) = (node.base.rect, node.base.scale.max(0.1));
            self.tree.gesture_point = Some(Point::new((point.x - rect.left) / scale, (point.y - rect.top) / scale));
            let raw = Raw { id, control, base: &mut node.base, queue: &mut queue };
            fired = run(raw, &mut *self.r.state, &mut Cx { tree: self.tree }, &mut node.handlers);
            self.tree.gesture_point = None;
            if fired {
                *self.r.state_dirty = true;
            }
        }
        self.tree.put_back(node);
        self.tree.queue.append(&mut queue);
        fired
    }

    /// Runs the control's tapped handler, after its `animation_tapped` feedback at `point` (the
    /// control's space, pixels), as DrawnUI SendTapped. False when it has no handler.
    fn fire_tapped(&mut self, id: ControlId, point: Point) -> bool {
        // The recycled item, read while the node is still in the tree (its parents are needed).
        let item = std::iter::successors(Some(id), |&n| self.tree.parent(n)).find_map(|n| self.tree.base(n)?.context_index);
        let time_ms = self.tree.gesture.as_ref().map(|g| g.time_ms);
        self.fire(id, point, |mut raw, state, cx, handlers| {
            let series = handlers.input.as_deref_mut().map_or(&mut [][..], |h| &mut h.multi_taps[..]);
            if handlers.tapped.is_none() && series.is_empty() {
                return false;
            }
            let (p, rect, scale) = (&raw.base.p, raw.base.rect, raw.base.scale.max(0.1));
            // Only for a finger, a pen, the left mouse button or the keyboard (no gesture): a
            // right click that opens a context menu plays none.
            let primary = cx.gesture().is_none_or(|g| g.is_primary());
            if primary && p.animation_tapped == crate::controls::button::SkiaTouchAnimation::Ripple {
                let (x, y) = ((point.x - rect.left) / scale, (point.y - rect.top) / scale);
                cx.play_ripple(id, p.touch_effect_color, x, y, p.animation_tapped_speed);
            }
            if let Some(tapped) = handlers.tapped.as_mut() {
                tapped(raw.reborrow(), state, cx);
            }
            for tap in series {
                if tap.add(time_ms, point, scale, item) {
                    (tap.handler)(raw.reborrow(), state, cx);
                }
            }
            true
        })
    }

    /// Runs the control's `consume_gestures` handler; true when it consumed the gesture.
    fn fire_consume_gestures(&mut self, id: ControlId, gesture: &Gesture, point: Point) -> bool {
        let mut consumed = false;
        self.fire(id, point, |raw, state, cx, handlers| match handlers.input.as_deref_mut().and_then(|h| h.consume_gestures.as_mut()) {
            Some(handler) => {
                consumed = handler(raw, state, cx, gesture);
                true
            }
            None => false,
        });
        consumed
    }

    /// Runs the control's `on_down` or `on_up` for a Down or an Up, with the point in its own
    /// points.
    fn fire_press(&mut self, id: ControlId, kind: GestureKind, point: Point) {
        if !matches!(kind, GestureKind::Down | GestureKind::Up) || self.pressed == Some(id) {
            return;
        }
        let Some(node) = self.tree.node(id) else { return };
        let has = node.handlers.input.as_ref().is_some_and(|h| if kind == GestureKind::Down { h.down.is_some() } else { h.up.is_some() });
        // A control switched off for the user (the one "can interact" answer) runs no press handlers.
        let can_interact = node.base.p.accessibility_can_interact.or_else(|| node.kind.as_deref().and_then(|k| k.accessibility_can_interact()));
        if !has || can_interact == Some(false) || !tap_reaches(&self.tree, id) {
            return;
        }
        let (rect, scale) = (node.base.rect, node.base.scale.max(0.1));
        let at = Point::new((point.x - rect.left) / scale, (point.y - rect.top) / scale);
        self.pressed = Some(id);
        self.fire(id, point, |raw, state, cx, handlers| {
            let input = handlers.input.as_deref_mut();
            let handler = input.and_then(|h| if kind == GestureKind::Down { h.down.as_mut() } else { h.up.as_mut() });
            match handler {
                Some(handler) => {
                    handler(raw, state, cx, at);
                    true
                }
                None => false,
            }
        });
    }

    fn fire_long_pressing(&mut self, id: ControlId, point: Point) -> bool {
        self.fire(id, point, |raw, state, cx, handlers| match handlers.input.as_deref_mut().and_then(|h| h.long_pressing.as_mut()) {
            Some(long_pressing) => {
                long_pressing(raw, state, cx);
                true
            }
            None => false,
        })
    }

    /// Runs the control's context menu handler; true when it took the request.
    fn fire_context_menu(&mut self, id: ControlId, gesture: &Gesture, point: Point) -> bool {
        let Some(base) = self.tree.base(id) else { return false };
        let scale = base.scale.max(0.1);
        let pixels = gesture.location;
        let menu = ContextMenu {
            location: Point::new(pixels.x / scale, pixels.y / scale),
            pixels,
            source: gesture.source,
            control: Some(id),
            local: Point::new(point.x - base.rect.left, point.y - base.rect.top),
        };
        self.fire(id, point, |raw, state, cx, handlers| match handlers.input.as_deref_mut().and_then(|h| h.context_menu.as_mut()) {
            Some(context_menu) => context_menu(raw, state, cx, &menu),
            None => false,
        })
    }
}

// ---------------------------------------------------------------- builder handlers

impl<T: Control> Build<T> {
    fn input(&mut self) -> &mut InputHandlers {
        self.handlers.input.get_or_insert_with(Default::default)
    }

    /// Runs `f` on the last of `taps` quick taps (2 = a double tap), then counting starts over:
    /// four quick taps are two doubles (DrawnUI OnTapped(numberOfTaps, ...)). The taps follow each
    /// other within `multi_tap_gap_ms_default` (350 ms), land within 40 points of each other and,
    /// in a recycled cell, on the same item. An `on_tapped` on the same control still runs on every
    /// tap. Panics when `taps` is 0.
    pub fn on_taps<S: Any>(self, taps: u32, f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.on_taps_within(taps, -1.0, f)
    }

    /// `on_taps` with its own longest pause between two taps, milliseconds (negative: the default).
    pub fn on_taps_within<S: Any>(
        mut self,
        taps: u32,
        max_gap_ms: f64,
        mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static,
    ) -> Self {
        assert!(taps >= 1, "on_taps: the number of taps must be 1 or more");
        let handler: crate::tree::Tapped = Box::new(move |raw, state, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx)
        });
        self.input().multi_taps.push(MultiTap { taps, max_gap_ms, count: 0, last_ms: 0.0, last: Point::default(), item: None, handler });
        self
    }

    /// The control gets every key while it is mounted, focused or not (a game, a page's
    /// shortcuts): its `Control::on_key` and its key
    /// handlers, after the focused control. `Cx::listen_keys` turns it on or off later.
    pub fn listen_keys(mut self) -> Self {
        self.input().listen_keys = true;
        self
    }

    /// The control gets `Control::on_history` while it is mounted: the browser went back or
    /// forward (a shell with browser history). `Cx::listen_history` turns it on or off later.
    pub fn listen_history(mut self) -> Self {
        self.input().listen_history = true;
        self
    }

    /// The control gets `Control::on_app_visibility` while it is mounted: the app was hidden or
    /// shown. `Cx::listen_app_visibility` turns it on or off later.
    pub fn listen_app_visibility(mut self) -> Self {
        self.input().listen_app_visibility = true;
        self
    }

    /// The control gets `Control::on_device_rotation` while it is mounted: the device turned to
    /// another quarter. `Cx::listen_device_rotation` turns it on or off later.
    pub fn listen_device_rotation(mut self) -> Self {
        self.input().listen_device_rotation = true;
        self
    }

    /// Sees every gesture that lands on the control before the control and its children: a drag
    /// handle, a game.
    /// True = consumed: the control becomes the owner of the press (Panning, Up and the wheel
    /// come to it first), nothing below sees it. `gesture.location` is canvas pixels;
    /// `cx.gesture_point()` is where it is in points inside the control, `gesture.velocity /
    /// me.base().scale` its speed in points per second. An Up it answers true to is consumed too: the owner's
    /// handler does not see it a second time.
    // Port: React / C# ConsumeGestures (a ProcessGestures override); React always routes the Up on, and the owner's handler sees it twice
    pub fn consume_gestures<S: Any>(
        mut self,
        mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, &Gesture) -> bool + 'static,
    ) -> Self {
        self.input().consume_gestures = Some(Box::new(move |raw, state, cx, gesture| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, gesture)
        }));
        self
    }

    /// The press stayed on the control for `TouchEffect::long_press_time_ms_default` without moving (DrawnUI LongPressing).
    /// A press reached the control, with its point in the control's points (DrawnUI SkiaButton
    /// Down). The control gets it when it takes the press, or when no child under it took it.
    pub fn on_down<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, Point) + 'static) -> Self {
        self.input().down = Some(Box::new(move |raw, state, cx, at| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, at)
        }));
        self
    }

    /// The press was released over the control (DrawnUI SkiaButton Up).
    pub fn on_up<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, Point) + 'static) -> Self {
        self.input().up = Some(Box::new(move |raw, state, cx, at| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, at)
        }));
        self
    }

    pub fn on_long_pressing<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.input().long_pressing = Some(Box::new(move |raw, state, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx)
        }));
        self
    }

    /// A context menu request over the control: a right click, a long press
    /// on touch, the Menu key. Return true to take it: the browser's own menu stays away. Asked
    /// deepest control first.
    // Port: React ContextMenu
    pub fn on_context_menu<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, &ContextMenu) -> bool + 'static) -> Self {
        self.input().context_menu = Some(Box::new(move |raw, state, cx, menu| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, menu)
        }));
        self
    }

    /// A key went down while the control is focused. True = used.
    pub fn on_key_down<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, &KeyEvent<'_>) -> bool + 'static) -> Self {
        self.input().key_down = Some(Box::new(move |raw, state, cx, event| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, event)
        }));
        self
    }

    /// A key went up while the control is focused. True = used.
    pub fn on_key_up<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, &KeyEvent<'_>) -> bool + 'static) -> Self {
        self.input().key_up = Some(Box::new(move |raw, state, cx, event| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, event)
        }));
        self
    }

    /// Text was typed while the control is focused (`event.text`). True = used.
    pub fn on_key_char<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, &KeyEvent<'_>) -> bool + 'static) -> Self {
        self.input().key_char = Some(Box::new(move |raw, state, cx, event| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, event)
        }));
        self
    }

    /// The mouse came over the control (true) or left it (false); the control takes hover then
    /// (`receives_hover`, set for it unless its type takes hover by default). DrawnUI OnHovered.
    pub fn on_hovered<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, bool) + 'static) -> Self {
        if self.base.p.receives_hover.is_none() {
            self.base.p.receives_hover = Some(true);
        }
        self.input().hovered = Some(Box::new(move |raw, state, cx, on| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, on)
        }));
        self
    }

    /// A shell is about to show the view (DrawnUI IVisibilityAware.OnAppearing): a page, tab root,
    /// popup or modal, before its entrance animation.
    pub fn on_appearing<S: Any>(self, f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.on_life(Life::Appearing, f)
    }

    /// The view became the topmost one of its shell (OnAppeared): after its entrance, or when what
    /// covered it went.
    pub fn on_appeared<S: Any>(self, f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.on_life(Life::Appeared, f)
    }

    /// The view starts to leave (OnDisappearing): a pop, a close or a tab switch begins.
    pub fn on_disappearing<S: Any>(self, f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.on_life(Life::Disappearing, f)
    }

    /// The view stopped being the topmost one (OnDisappeared): covered by a page, popup or modal,
    /// another tab shown, or removed (then `on_removed` follows).
    pub fn on_disappeared<S: Any>(self, f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.on_life(Life::Disappeared, f)
    }

    fn on_life<S: Any>(mut self, kind: Life, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.input().life[kind as usize] = Some(Box::new(move |raw, state, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx)
        }));
        self
    }

    /// A shell removed the view from its stack (DrawnUI IVisibilityAware.OnRemoved): a popped page,
    /// also by pop-to-root, a closed popup, modal or toast. Runs once per removal, after the exit
    /// animation and before the view is freed; never for a page that is only covered or a tab switch.
    /// Set it on the view the app pushed; a panic in it is logged and navigation goes on (in
    /// builds that unwind on panic).
    pub fn on_removed<S: Any>(self, f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.on_life(Life::Removed, f)
    }

    /// The control became `Ui::focused` (true) or lost it (false).
    pub fn on_focus_changed<S: Any>(mut self, mut f: impl FnMut(&mut crate::Mut<'_, T>, &mut S, &mut Cx<'_>, bool) + 'static) -> Self {
        self.input().focus_changed = Some(Box::new(move |raw, state, cx, focused| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(&mut raw.typed(), state, cx, focused)
        }));
        self
    }
}

impl Cx<'_> {
    /// The gesture being routed while a gesture handler runs (tapped, long press, context menu,
    /// `consume_gestures`): the button of a tap, canvas pixels, the velocity. `None` in other
    /// handlers.
    pub fn gesture(&self) -> Option<&Gesture> {
        self.tree.gesture.as_ref()
    }

    /// Where the gesture is, in points from the top-left of the control whose gesture handler
    /// runs: through its transforms and its rendering scale
    /// (a RescalingLayout's fitted one). `None` outside gesture handlers.
    // Port: React GetOffsetInsideControlInPoints
    pub fn gesture_point(&self) -> Option<Point> {
        self.tree.gesture_point
    }

    /// The text selected on the page (selectable labels: a mouse drag across them, a double click,
    /// a long press): every label's part in page order, joined by new lines; empty when none.
    pub fn selected_text(&self) -> String {
        text_drag::selected_text(self.tree)
    }

    /// Drops the text selected on the page, in every label (a menu's Cancel).
    pub fn clear_text_selection(&mut self) {
        text_drag::clear_selection(self.tree, None);
    }

    /// The control gets every key while it is mounted, focused or not (a game, a shortcut
    /// layer): its `Control::on_key` and its key
    /// handlers, after the focused control. `false` stops it.
    pub fn listen_keys(&mut self, id: impl Into<ControlId>, on: bool) {
        let id = id.into();
        self.tree.key_listeners.retain(|l| *l != id);
        if on {
            self.tree.key_listeners.push(id);
        }
    }

    /// Puts text on the system clipboard (the host does it after the frame; the browser needs
    /// the frame to follow a key or a tap, which it does).
    pub fn set_clipboard(&mut self, text: impl Into<String>) {
        self.tree.clipboard = Some(text.into());
        self.tree.needs_frame = true;
    }

    /// Opens a link in the system browser (a new tab on the web), after the frame. Only http,
    /// https and mailto links are opened.
    pub fn open_url(&mut self, url: impl Into<String>) {
        self.tree.open_urls.push(url.into());
        self.tree.needs_frame = true;
    }

    /// Asks the host for the clipboard's text (an editor on Ctrl+V): it arrives as typed text,
    /// `KeyKind::Char`, like any other. The browser's own paste over a focused editor needs no
    /// request: it comes the same way.
    pub fn request_paste(&mut self) {
        self.tree.paste_requested = true;
        self.tree.needs_frame = true;
    }

    /// The accessibility snapshot as last built (empty when no host renders it).
    pub fn accessibility_nodes(&self) -> &[AccessibilityNode] {
        &self.tree.accessibility
    }

    /// The control the accessibility overlay's keyboard focus is on.
    pub fn accessibility_focused(&self) -> Option<ControlId> {
        self.tree.accessibility_focused.filter(|f| self.tree.node(*f).is_some())
    }

    /// The canvas in points, as of the frame being drawn.
    pub fn canvas_size(&self) -> Size {
        self.tree.canvas_size
    }

    /// The safe area the platform reported, points (on the web the browser's
    /// `env(safe-area-inset-*)`); zero on the desktop. Reported in both `Ui::mobile_fullscreen` modes.
    // Port: DrawnUI Super.Screen Top/Bottom/Left/RightInset; React Super.Insets
    pub fn safe_insets(&self) -> crate::types::Thickness {
        self.tree.safe_insets
    }

    /// `Ui::mobile_fullscreen`: the root covers the system bars and content keeps out of them itself.
    pub fn mobile_fullscreen(&self) -> bool {
        self.tree.mobile_fullscreen
    }

    /// The part of the safe area that content must keep out of itself: `safe_insets` when
    /// fullscreen, zero otherwise (the root is already inside it).
    pub fn content_insets(&self) -> crate::types::Thickness {
        if self.tree.mobile_fullscreen { self.tree.safe_insets } else { crate::types::Thickness::default() }
    }

    /// The browser's URL hash ("#/page"), as the page opened and after every move in its
    /// history; empty on the desktop.
    pub fn location_hash(&self) -> &str {
        &self.tree.location_hash
    }

    /// The host keeps a browser history (the web): `history` changes it and back / forward come
    /// back through `Control::on_history`. False on the desktop, where a back that waits for the
    /// browser would wait forever.
    pub fn has_history(&self) -> bool {
        self.tree.history_enabled
    }

    /// Changes the browser's history after the frame.
    // Port: React SkiaShell UseBrowserHistory
    pub fn history(&mut self, op: HistoryOp) {
        self.tree.history_ops.push(op);
        self.tree.needs_frame = true;
    }

    /// The control gets `Control::on_history` when the browser moves in its history.
    pub fn listen_history(&mut self, id: impl Into<ControlId>, on: bool) {
        let id = id.into();
        self.tree.history_listeners.retain(|l| *l != id);
        if on {
            self.tree.history_listeners.push(id);
        }
    }

    /// The control gets `Control::on_app_visibility` when the app is hidden or shown.
    pub fn listen_app_visibility(&mut self, id: impl Into<ControlId>, on: bool) {
        let id = id.into();
        self.tree.app_visibility_listeners.retain(|l| *l != id);
        if on {
            self.tree.app_visibility_listeners.push(id);
        }
    }

    /// The control gets `Control::on_device_rotation` when the device turns to another quarter.
    pub fn listen_device_rotation(&mut self, id: impl Into<ControlId>, on: bool) {
        let id = id.into();
        self.tree.device_rotation_listeners.retain(|l| *l != id);
        if on {
            self.tree.device_rotation_listeners.push(id);
        }
    }

    /// How the device is turned: degrees clockwise from its natural position, snapped to 0, 90,
    /// 180 or 270 (landscape right 90, landscape left 270; flat
    /// counts as 0). Mobile hosts read the motion sensor only while a control listens
    /// (`Build::listen_device_rotation`); 0 on the desktop and the web.
    pub fn device_rotation(&self) -> i32 {
        self.tree.device_rotation
    }

    /// Runs `run` at the start of the next frame, before input, animators and layout, and asks
    /// for that frame (DrawnUI PostponeExecutionBeforeDraw), whatever is shown. For events that
    /// reach a control outside a handler (a camera's capture finished) and must reach the app
    /// state. One allocation per call: not for every frame.
    pub fn postpone_before_draw<S: Any>(&mut self, run: impl FnOnce(&mut S, &mut Cx<'_>) + 'static) {
        self.tree.postponed.push(Box::new(move |state, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            run(state, cx)
        }));
        self.tree.needs_frame = true;
    }

    /// Timing of the drawn frames.
    // Port: React Canvas.FrameTime / FPS
    pub fn frame_stats(&self) -> FrameStats {
        self.tree.frame_stats
    }

    /// The picture of the app's window (DrawnUI `TakeScreenShot`): the next frame is drawn, its
    /// pixels are read right after, and `f` gets them on the UI thread with the app state, before
    /// the frame is shown. Popup windows of their own are not in it. Encode and write the picture
    /// off the UI thread (`Screenshot::encode_png` on a thread of the app's).
    pub fn take_screenshot<S: Any>(&mut self, f: impl FnOnce(&mut S, Screenshot, &mut Cx<'_>) + 'static) {
        self.tree.screenshots.push(Box::new(move |state, shot, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| crate::tree::wrong_state::<S>());
            f(state, shot, cx)
        }));
        self.tree.needs_frame = true;
    }

    /// Moves the keyboard focus to a control (`None` clears it), applied right after the current
    /// handler or gesture.
    pub fn focus(&mut self, id: Option<impl Into<ControlId>>) {
        self.tree.focus_request = Some(id.map(Into::into));
    }

    /// The control keys go to (DrawnUI FocusedChild).
    pub fn focused(&self) -> Option<ControlId> {
        self.tree.focused.filter(|f| self.tree.node(*f).is_some())
    }

    /// Moves the keyboard and screen-reader focus to a control with an accessibility node, at the
    /// end of the next frame (a custom menu that moves its highlight tells screen readers where it
    /// is). A control not drawn yet gets it once it is, within 3 s. The focus ring keeps its state.
    /// It also wins over the library giving the keyboard back to a closed popup's opener in the
    /// same frame.
    pub fn set_accessibility_focus(&mut self, id: impl Into<ControlId>) {
        self.tree.accessibility_focus_request = Some((Some(id.into()), self.tree.time_ms + 3000.0));
        self.tree.needs_frame = true;
    }

    /// Scrolls every scroll above the control, over 250 ms, just far enough to show it with 8
    /// points to spare, as the keyboard focus does (DrawnUI SkiaScroll.EnsureVisible). Uses the
    /// control's place in the last layout.
    pub fn ensure_visible(&mut self, id: impl Into<ControlId>) {
        ensure_visible(self.tree, id.into());
    }

    /// `Ui::arrows_start_keyboard_navigation` at run time: menu screens turn it on, a game screen
    /// turns it off while it plays, so its first arrow is only the game's (DrawnUI
    /// `ArrowsStartKeyboardNavigation`).
    pub fn set_arrows_start_keyboard_navigation(&mut self, on: bool) {
        self.tree.arrows_start = on;
    }

    /// Desktop: ends the app (its window closes) after this frame, without asking
    /// `Ui::on_app_closing` again: the app's own "close" after it saved. Phones and the browser keep
    /// running: the system pauses or ends those apps.
    pub fn close_app(&mut self) {
        self.tree.close_app = true;
        self.tree.needs_frame = true;
    }

    /// The keyboard and screen-reader focus stays where it is this frame: a popup closing does not
    /// give it back to its opener (DrawnUI `SetAccessibilityFocus(null)`).
    pub fn keep_accessibility_focus(&mut self) {
        self.tree.accessibility_focus_request = Some((None, self.tree.time_ms));
    }
}

impl<S: 'static> App for Ui<S> {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn rendering_mode(&self) -> RenderingModeType {
        self.rendering_mode
    }

    fn gpu_backend(&self) -> GpuBackend {
        self.gpu_backend
    }

    fn gpu_reorder(&self) -> bool {
        self.gpu_reorder
    }

    fn background(&self) -> crate::skia::Color {
        self.background
    }

    fn gestures(&self) -> GesturesMode {
        self.gestures
    }

    fn prepare(&mut self, width: f32, height: f32, scale: f32, time_ms: f64) {
        Ui::prepare(self, width, height, scale, time_ms)
    }

    fn run_due(&mut self, time_ms: f64) -> Option<f64> {
        Ui::run_due(self, time_ms)
    }

    fn layout_due(&self) -> bool {
        Ui::layout_due(self)
    }

    fn layout_tick(&mut self, width: f32, height: f32, scale: f32, time_ms: f64) -> bool {
        Ui::layout_tick(self, width, height, scale, time_ms)
    }

    fn page_font(&mut self, alias: &str, url: &str, weight: i32, host: &mut Host) {
        let index = self.font_urls.len();
        self.font_urls.push((alias.to_owned(), url.to_owned(), weight, true, true));
        self.fonts_pending += 1;
        host.fetch(index as u32, url);
    }

    fn init(&mut self, host: &mut Host) {
        if let Some(request) = host.frame_requested.take() {
            self.tree.waker.set_frame_requested(request);
        }
        for (index, (_, url, ..)) in self.font_urls.iter().enumerate() {
            host.fetch(index as u32, url);
        }
        // Images preloaded before the first frame.
        for request in self.tree.images.take_requests() {
            host.fetch_image(request);
        }
        for (id, url) in self.tree.assets.take_requests() {
            host.fetch(id, &url);
        }
    }

    fn baked(&mut self, id: u32, image: Option<crate::skia::Image>) {
        crate::paint::bake_arrived(&mut self.tree, id, image);
    }

    fn image(&mut self, id: u32, decoded: Option<Decoded>) {
        images::deliver(&mut self.tree, id, decoded);
    }

    fn page_routes(&self) -> Vec<crate::PageRoute> {
        // The first shell's routes: an app with more shells pre-renders its first one.
        let tree = &self.tree;
        let mut shells = tree.nodes.iter().flatten().filter_map(|n| tree.find::<crate::controls::shell::SkiaShell>(n.id));
        shells.next().map(|s| s.route_titles().collect()).unwrap_or_default()
    }

    fn page_shell(&self) -> (usize, Option<String>) {
        let tree = &self.tree;
        let shells: Vec<_> = tree.nodes.iter().flatten().filter_map(|n| tree.find::<crate::controls::shell::SkiaShell>(n.id)).collect();
        let current = shells.first().and_then(|s| s.navigation_stack().last().map(str::to_owned));
        (shells.len(), current)
    }

    fn asset(&mut self, id: u32, bytes: Vec<u8>) {
        if id >= crate::assets::ASSET_BASE {
            if let Some(deliver) = self.tree.assets.take(id) {
                deliver(&mut self.tree, bytes);
                self.tree.needs_frame = true;
            }
            return;
        }
        let Some((alias, url, weight, gates, page)) = self.font_urls.get(id as usize) else { return };
        if *gates {
            self.fonts_pending = self.fonts_pending.saturating_sub(1);
        }
        self.tree.needs_frame = true;
        if bytes.is_empty() {
            eprintln!("drawnui: font {url} did not load");
        } else if self.fonts.add_face(alias, *weight, &bytes, !page) {
            // Every text may change its size.
            let ids: Vec<ControlId> = self.tree.nodes.iter().flatten().map(|n| n.id).collect();
            for id in ids {
                self.tree.invalidate(id, Dirty::MEASURE);
            }
        }
    }

    fn pointer(&mut self, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        Ui::pointer(self, kind, x, y, time_ms)
    }

    fn pointer_button(&mut self, kind: PointerKind, button: MouseButton, x: f32, y: f32, time_ms: f64) {
        Ui::pointer_button(self, kind, button, x, y, time_ms)
    }

    fn pointer_touch(&mut self, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        Ui::pointer_touch(self, kind, x, y, time_ms)
    }

    fn pointer_finger(&mut self, finger: u64, kind: PointerKind, x: f32, y: f32, time_ms: f64) {
        Ui::pointer_finger(self, finger, kind, x, y, time_ms)
    }

    fn wheel(&mut self, x: f32, y: f32, delta: f32, horizontal: bool, time_ms: f64) -> bool {
        Ui::wheel_on_axis(self, x, y, delta, horizontal, time_ms, None)
    }

    fn wheel_zoom(&mut self) {
        self.wheel_zoom_next = true;
    }

    fn wheel_pixels(&mut self) {
        self.wheel_pixels_next = true;
    }

    fn context_menu(&mut self, x: f32, y: f32, source: ContextMenuSource, time_ms: f64) -> bool {
        Ui::context_menu(self, x, y, source, time_ms)
    }

    fn key(&mut self, kind: KeyKind, key: InputKey, text: &str, modifiers: Modifiers, repeat: bool) -> bool {
        Ui::key(self, kind, key, text, modifiers, repeat)
    }

    fn soft_return(&mut self) -> bool {
        Ui::soft_return(self)
    }

    fn mark_key_handled(&mut self, key: InputKey) {
        Ui::mark_key_handled(self, key);
    }

    fn focus_out(&mut self) {
        Ui::focus_out(self)
    }

    fn back(&mut self) -> bool {
        Ui::system_back(self)
    }

    fn app_closing(&mut self) -> bool {
        let Some(handler) = self.app_closing.as_mut() else { return true };
        let close = handler(&mut self.state, &mut Cx { tree: &mut self.tree });
        self.state_dirty = true;
        self.tree.needs_frame = true;
        self.apply_focus_request();
        close
    }

    fn blur(&mut self) {
        Ui::blur(self)
    }

    fn window_focus(&mut self, focused: bool) {
        if !focused { self.gesture_finger = None; }
        if self.tree.window_focused == Some(focused) {
            return;
        }
        self.tree.window_focused = Some(focused);
        if let Some(control) = self.focused() {
            with_kind(&mut self.tree, control, |kind, cx| kind.on_window_focus(cx, focused));
        }
        if !focused {
            // As native menus: the app losing the keyboard closes its popups.
            self.close_tooltip(false);
            Cx { tree: &mut self.tree }.close_popup_windows();
        }
        if let Some(handler) = self.window_focus.as_mut() {
            handler(&mut self.state, focused, &mut Cx { tree: &mut self.tree });
            self.state_dirty = true;
            self.tree.needs_frame = true;
            self.apply_focus_request();
        }
    }

    fn accessibility_activate(&mut self, id: u32) {
        Ui::accessibility_activate(self, id)
    }

    fn accessibility_context_menu(&mut self, id: u32) -> bool {
        let control = self.tree.nodes.get(id as usize).and_then(|n| n.as_ref()).map(|n| n.id);
        control.is_some() && Ui::keyboard_context_menu(self, control)
    }

    fn system_theme(&mut self, theme: SystemTheme) {
        if self.tree.system_theme == Some(theme) {
            return;
        }
        self.tree.system_theme = Some(theme);
        if let Some(handler) = self.system_theme.as_mut() {
            handler(&mut self.state, theme, &mut Cx { tree: &mut self.tree });
            self.state_dirty = true;
            self.tree.needs_frame = true;
            self.apply_focus_request();
        }
    }

    fn fullscreen(&mut self, on: bool) {
        if self.tree.fullscreen == on {
            return;
        }
        self.tree.fullscreen = on;
        self.tree.needs_frame = true;
        if let Some(handler) = self.fullscreen.as_mut() {
            handler(&mut self.state, on, &mut Cx { tree: &mut self.tree });
            self.state_dirty = true;
            self.apply_focus_request();
        }
    }

    fn accessibility_focused_id(&self) -> Option<u32> {
        Ui::accessibility_focused(self).map(|f| f.index)
    }

    fn accessibility_focus(&mut self, id: u32, focused: bool) {
        Ui::accessibility_focus(self, id, focused)
    }

    fn accessibility_adjust(&mut self, id: u32, up: bool) {
        Ui::accessibility_adjust(self, id, up)
    }

    fn accessibility_scroll_into_view(&mut self, id: u32) {
        Ui::accessibility_scroll_into_view(self, id)
    }

    fn keyboard_cover(&mut self, top: f32, bottom: f32) {
        Ui::keyboard_cover(self, top, bottom)
    }

    fn accessibility_set_value(&mut self, id: u32, value: f64) {
        Ui::accessibility_set_value(self, id, value)
    }

    fn accessibility_scroll(&mut self, id: u32, x: f32, y: f32) {
        Ui::accessibility_scroll(self, id, x, y)
    }

    fn network_restored(&mut self) {
        crate::images::reload_failed(&mut self.tree);
        self.tree.needs_frame = true;
    }

    fn visibility(&mut self, visible: bool) {
        let tree = &mut self.tree;
        tree.app_visibility_listeners.retain(|id| tree.nodes.get(id.index as usize).is_some_and(|n| n.as_ref().is_some_and(|n| n.id == *id)));
        for i in 0..tree.app_visibility_listeners.len() {
            let Some(&id) = tree.app_visibility_listeners.get(i) else { break };
            with_kind(tree, id, |kind, cx| kind.on_app_visibility(cx, visible));
            tree.needs_frame = true;
        }
        if let Some(handler) = self.visibility.as_mut() {
            handler(&mut self.state, visible, &mut Cx { tree: &mut self.tree });
            self.state_dirty = true;
            self.tree.needs_frame = true;
            self.apply_focus_request();
        }
    }

    fn device_rotation(&mut self, degrees: i32) {
        if degrees == self.tree.device_rotation {
            return;
        }
        self.tree.device_rotation = degrees;
        // No frame of its own: a listener that changes what shows invalidates.
        let tree = &mut self.tree;
        tree.device_rotation_listeners.retain(|id| tree.nodes.get(id.index as usize).is_some_and(|n| n.as_ref().is_some_and(|n| n.id == *id)));
        for i in 0..tree.device_rotation_listeners.len() {
            let Some(&id) = tree.device_rotation_listeners.get(i) else { break };
            with_kind(tree, id, |kind, cx| kind.on_device_rotation(cx, degrees));
        }
    }

    fn wants_device_rotation(&self) -> bool {
        self.tree.device_rotation_listeners.iter().any(|&id| self.tree.node(id).is_some())
    }

    fn safe_insets(&mut self, insets: crate::types::Thickness) {
        if insets != self.tree.safe_insets {
            self.tree.safe_insets = insets;
            self.insets_changed = true;
            self.tree.needs_frame = true;
        }
    }

    fn location(&mut self, hash: &str, popped: Option<u32>) {
        hash.clone_into(&mut self.tree.location_hash);
        let Some(depth) = popped else { return };
        let tree = &mut self.tree;
        tree.history_listeners.retain(|id| tree.nodes.get(id.index as usize).is_some_and(|n| n.as_ref().is_some_and(|n| n.id == *id)));
        for i in 0..tree.history_listeners.len() {
            let Some(&id) = tree.history_listeners.get(i) else { break };
            let hash = std::mem::take(&mut tree.location_hash);
            with_kind(tree, id, |kind, cx| kind.on_history(cx, depth, &hash));
            tree.location_hash = hash;
        }
        self.state_dirty = true;
        self.tree.needs_frame = true;
        self.apply_focus_request();
    }

    fn frame(&mut self, frame: &mut Frame) -> bool {
        self.tree.history_enabled = frame.host.history_on;
        self.keyboard_navigation = frame.host.keyboard_navigation;
        self.tree.bakes.enabled = frame.host.bake_workers;
        self.popup_windows_on = frame.host.popup_windows_on;
        if frame.host.accessibility_on != self.accessibility_on {
            self.set_accessibility_enabled(frame.host.accessibility_on);
        }
        self.draw(frame.surface.canvas(), frame.gpu, frame.width, frame.height, frame.scale, frame.time_ms);
        self.deliver_screenshots(frame.surface);
        frame.host.drawn |= self.fonts_pending == 0;
        #[cfg(feature = "designer")]
        if let Some(mut after) = self.after_frame.take() {
            after(self, frame);
            // The hook may have set a new one.
            self.after_frame.get_or_insert(after);
        }
        // A scroll removed in the middle of a fast fling releases its hold on loading.
        {
            let (images, nodes) = (&mut self.tree.images, &self.tree.nodes);
            images.release_gone(|id| nodes.get(id.index as usize).and_then(|n| n.as_ref()).is_some_and(|n| n.id == id));
        }
        // Image loads nobody waits for anymore are dropped first: their slots go to new ones.
        for id in self.tree.images.take_cancels() {
            frame.host.cancel_image(id);
        }
        // Image loads asked for during the frame go to the host.
        for request in self.tree.images.take_requests() {
            frame.host.fetch_image(request);
        }
        for (id, url) in self.tree.assets.take_requests() {
            frame.host.fetch(id, &url);
        }
        frame.host.bakes.append(&mut self.tree.bakes.requests);
        if std::mem::take(&mut self.cursor_changed) {
            frame.host.set_cursor(self.cursor);
        }
        frame.host.text_input_reshow |= std::mem::take(&mut self.keyboard_reshow);
        if std::mem::take(&mut self.text_input_changed) {
            frame.host.set_text_input(self.text_input);
            frame.host.text_input_node = self.focused().map(|f| f.index);
            frame.host.text_input_hint = self.focused().and_then(|f| self.tree.find::<crate::controls::editor::SkiaEditor>(f)).map_or("", |e| e.return_key_hint());
        }
        if let Some(id) = self.keyboard_moved.take() {
            frame.host.keyboard_moved = Some((id, self.focus_ring));
        }
        if std::mem::take(&mut self.accessibility_changed) {
            frame.host.set_accessibility(self.tree.accessibility.clone());
        }
        if let Some(text) = self.tree.clipboard.take() {
            frame.host.set_clipboard(text);
        }
        for url in self.tree.open_urls.drain(..) {
            frame.host.open_url(&url);
        }
        frame.host.close_app |= std::mem::take(&mut self.tree.close_app);
        if let Some(on) = self.tree.fullscreen_request.take() {
            frame.host.fullscreen = Some(on);
        }
        frame.host.history.append(&mut self.tree.history_ops);
        if frame.host.history_on {
            if let Some(title) = self.page_title_change(&frame.host.app_title) {
                frame.host.page_title = Some(title);
            }
        }
        if std::mem::take(&mut self.tree.paste_requested) {
            frame.host.request_paste();
        }
        frame.host.popup_windows.clear();
        if self.popup_windows_on {
            frame.host.popup_windows.extend(self.popup_window_requests(frame.scale));
        }
        frame.host.wake_ms = self.wake_at();
        let more = self.needs_frame();
        // The first screen settled: one more frame, with the GPU warm-up (`draw`). GPU canvases only.
        if !more && self.warm == Warm::Waiting && self.fonts_pending == 0 && self.tree.root.is_some() {
            self.warm = if frame.gpu.backend().is_some() { Warm::Due } else { Warm::Done };
            return self.warm == Warm::Due;
        }
        more
    }

    fn popup_window_placed(&mut self, id: u32, width: f32, height: f32, scale: f32, offset: Point) {
        Ui::popup_window_placed(self, id, width, height, scale, offset)
    }

    fn screen_reader_running(&mut self, running: bool) {
        Ui::set_screen_reader_running(self, running);
    }

    #[cfg(feature = "designer")]
    fn take_hidden_frame_request(&mut self) -> bool {
        self.tree.waker.take_hidden_frame()
    }

    fn popup_frame(&mut self, id: u32, frame: &mut Frame) {
        self.draw_popup(id, frame.surface.canvas(), frame.gpu)
    }

    fn popup_needs_frame(&self, id: u32) -> bool {
        Ui::popup_needs_paint(self, id)
    }

    fn popup_pointer(&mut self, id: u32, kind: PointerKind, button: MouseButton, x: f32, y: f32, time_ms: f64) {
        Ui::popup_pointer(self, id, kind, button, x, y, time_ms)
    }

    fn popup_wheel(&mut self, id: u32, x: f32, y: f32, delta: f32, horizontal: bool, time_ms: f64) -> bool {
        Ui::popup_wheel(self, id, x, y, delta, horizontal, time_ms)
    }

    fn close_popup_windows(&mut self) {
        Cx { tree: &mut self.tree }.close_popup_windows();
    }

    fn popup_window_hider(&mut self, hide: Box<dyn FnMut(u32)>) {
        self.tree.hide_popup_window = Some(hide);
    }
}

impl<S: 'static> Ui<S> {
    /// The active modal of this frame (`accessibility_modal`): among the flagged controls of the
    /// app's tree that show (no hidden or transparent ancestor, drawn in the last frame), the one
    /// drawn on top. Nothing to do while no control is flagged. Answers where the keyboard goes
    /// when it changed.
    fn update_modal(&mut self) -> Option<ModalFocus> {
        if self.active_modal.is_none() && crate::tree::MODALS.with_borrow(|m| m.is_empty()) {
            return None;
        }
        let tree = &self.tree;
        let shows = |id: ControlId| {
            let mut at = Some(id);
            let mut top = id;
            // Where the modal is drawn, pixels: its laid-out rect moved by the drawers around it.
            let mut drawn = tree.base(id).map_or(Rect::default(), |b| b.rect);
            while let Some(c) = at {
                let Some(base) = tree.base(c) else { return false };
                if !base.p.is_visible || base.p.opacity <= 0.0 || base.offscreen {
                    return false;
                }
                // A sheet always flagged modal counts once its drawer slides it in (C# InClosedDrawer).
                if tree.find::<crate::controls::drawer::SkiaDrawer>(c).is_some() && (base.p.translation_x != 0.0 || base.p.translation_y != 0.0) {
                    let s = base.scale.max(0.1);
                    drawn = Rect::new(drawn.left + base.p.translation_x * s, drawn.top + base.p.translation_y * s, drawn.right + base.p.translation_x * s, drawn.bottom + base.p.translation_y * s);
                    let open = base.rect;
                    if drawn.right.min(open.right) - drawn.left.max(open.left) <= 1.0 || drawn.bottom.min(open.bottom) - drawn.top.max(open.top) <= 1.0 {
                        return false;
                    }
                }
                top = c;
                at = tree.parent(c);
            }
            // Laid out with a size: drawn in the last frame.
            Some(top) == tree.root && tree.base(id).is_some_and(|b| !b.rect.is_empty())
        };
        let active = crate::tree::MODALS.with_borrow(|modals| {
            modals
                .iter()
                .copied()
                .filter(|m| tree.base(*m).is_some_and(|b| b.accessibility_modal) && shows(*m))
                .reduce(|top, m| if drawn_over(tree, m, top) { m } else { top })
        });
        if active == self.active_modal {
            return None;
        }
        self.active_modal = active;
        // The one that went, and the one under it that is active again.
        if let Some(i) = active.and_then(|a| self.modal_stack.iter().position(|(m, _)| *m == a)) {
            let gone: Vec<_> = self.modal_stack.drain(i + 1..).collect();
            let to = gone.first().and_then(|g| g.1);
            let gone = if gone.is_empty() { vec![self.modal_stack[i].0] } else { gone.into_iter().map(|g| g.0).collect() };
            return Some(ModalFocus::Back { gone, to });
        }
        match active {
            Some(modal) => {
                self.modal_stack.push((modal, self.tree.accessibility_focused));
                Some(ModalFocus::Into(modal))
            }
            None => {
                let gone: Vec<_> = self.modal_stack.drain(..).collect();
                let to = gone.first()?.1;
                Some(ModalFocus::Back { gone: gone.into_iter().map(|g| g.0).collect(), to })
            }
        }
    }

    /// The control the keyboard is on left the snapshot (left the screen, hidden, gone): with no
    /// screen reader the keyboard goes to nothing and its ring hides, so the keys are the app's
    /// again (a game); with one, the keyboard follows the node the reader moves to, the first one
    /// on screen that says something (`host_access::refocus`).
    fn focus_follows_snapshot(&mut self) {
        let Some(focused) = self.tree.accessibility_focused else { return };
        // A control only covered by the active modal stays (it is no focus while the modal shows).
        let behind_modal = self.tree.node(focused).is_some() && shown(&self.tree, focused) && self.has_no_keyboard_focus();
        if behind_modal || (self.tree.node(focused).is_some() && self.tree.accessibility.iter().any(|n| n.control == focused)) {
            return;
        }
        // Only scrolled off the screen (left out of the snapshot, still shown): it keeps the focus
        // (DrawnUi.Net); a recycled row that went to another item is released on its own.
        let tree = &self.tree;
        let scrolled_away = tree.node(focused).is_some()
            && shown(tree, focused)
            && std::iter::successors(tree.parent(focused), |c| tree.parent(*c)).any(|c| tree.find::<crate::controls::scroll::SkiaScroll>(c).is_some());
        if scrolled_away {
            return;
        }
        let height = self.tree.canvas_size.height;
        let next = match self.screen_reader {
            // A reader: the first control on screen it can act on; a group or a text is no place to
            // land (a list with nothing to focus would take the focus and scroll to its start).
            true => self.tree.accessibility.iter().filter(|n| n.can_interact).find(|n| n.rect.bottom > 0.0 && n.rect.top < height).map(|n| n.control),
            // No reader: the Tab stop that followed it in the last order that held it and is still on
            // the page, else the last one before it (a pin turned to the back of a globe, a row
            // removed: never to nothing); a whole screen replaced leaves none, and the keys are the
            // app's again (DrawnUi.Net NextStopAfter). Only in its own layer: a closed popup's item
            // hands the keyboard to nothing on the page (no stop down the page is scrolled to).
            false => {
                let stops = self.tab_stops();
                let order = &self.focus_order;
                order.iter().position(|(c, _)| *c == focused).and_then(|at| {
                    let layer = order[at].1;
                    let usable = |e: &&(ControlId, Option<u32>)| e.1 == layer && stops.contains(&e.0);
                    order[at + 1..].iter().find(usable).or_else(|| order[..at].iter().rev().find(usable)).map(|e| e.0)
                })
            }
        };
        match next {
            Some(next) => {
                let ring = self.focus_ring;
                self.keyboard_focus(next);
                self.focus_ring = ring;
            }
            None => {
                self.tree.accessibility_focused = None;
                self.focus_ring = false;
                self.tree.needs_frame = true;
            }
        }
    }

    /// The keyboard follows a modal that came or went (after the snapshot was rebuilt).
    fn modal_focus(&mut self, focus: ModalFocus) {
        let inside = |tree: &Tree, control: ControlId, modal: ControlId| std::iter::successors(Some(control), |c| tree.parent(*c)).any(|c| c == modal);
        match focus {
            ModalFocus::Into(modal) => {
                self.modal_into = None;
                if !self.focus_ring {
                    return;
                }
                if !self.focus_into(modal) {
                    self.modal_into = Some((modal, self.tree.time_ms + FOCUS_RETURN_WAIT_MS));
                    self.tree.needs_frame = true;
                }
            }
            ModalFocus::Back { gone, to } => {
                let keyboard = self.tree.accessibility_focused;
                if keyboard.is_some_and(|k| self.tree.node(k).is_some() && !gone.iter().any(|m| inside(&self.tree, k, *m))) {
                    return;
                }
                let Some(to) = to.filter(|t| self.tree.node(*t).is_some()) else { return };
                if self.tree.accessibility.iter().any(|n| n.control == to && n.can_interact) {
                    let ring = self.focus_ring;
                    self.keyboard_focus(to);
                    self.focus_ring = ring;
                } else if self.tree.accessibility_focus_request.is_none() {
                    // The app shows the opener again only after the close (a HUD hidden under the
                    // dialog): the keyboard waits a moment for it.
                    self.tree.accessibility_focus_request = Some((Some(to), self.tree.time_ms + FOCUS_RETURN_WAIT_MS));
                    self.tree.needs_frame = true;
                }
            }
        }
    }

    /// The keyboard to the first item of `modal` that takes input, from a fresh snapshot; false
    /// when it has none yet.
    fn focus_into(&mut self, modal: ControlId) -> bool {
        self.accessibility_stale = true;
        self.fresh_accessibility();
        let tree = &self.tree;
        let inside = |control: ControlId| std::iter::successors(Some(control), |c| tree.parent(*c)).any(|c| c == modal);
        let Some(first) = tree.accessibility.iter().find(|n| n.can_interact && n.control != modal && inside(n.control)).map(|n| n.control) else { return false };
        self.keyboard_focus(first);
        true
    }

    /// Tells the app which popup windows closed (`on_popup_window_closed`). The accessibility
    /// snapshot drops their items in this frame, as it takes them in when a popup opens: the
    /// keyboard and a screen reader never stay on an item that is gone. The keyboard, when it was
    /// in a closed popup (or nowhere), goes back to the control that opened it, as native menus
    /// do: the title of a menu bar, a dropdown's button.
    fn report_popups_closed(&mut self) {
        if self.tree.popups_closed.is_empty() {
            return;
        }
        let closed = std::mem::take(&mut self.tree.popups_closed);
        self.accessibility_now();
        if let Some(handler) = self.popup_closed.as_mut() {
            for popup in &closed {
                handler(&mut self.state, popup.id, &mut Cx { tree: &mut self.tree });
            }
            self.state_dirty = true;
            self.apply_focus_request();
        }
        // The app put the focus somewhere (or kept it) in this frame: that wins.
        if let Some((control, _)) = self.tree.accessibility_focus_request {
            if control.is_none() {
                self.tree.accessibility_focus_request = None;
            }
            return;
        }
        for popup in &closed {
            let inside = |tree: &Tree, control: ControlId| std::iter::successors(Some(control), |c| tree.parent(*c)).any(|c| c == popup.root);
            let keyboard = self.tree.accessibility_focused;
            if keyboard.is_some_and(|k| self.tree.node(k).is_some() && !inside(&self.tree, k)) {
                continue;
            }
            // The app put the keyboard on a control outside the popup while it was open (a menu
            // line focusing the control it acts on, also one that had it already): the
            // screen-reader focus (in the browser, the page focus) follows it, ring as it was,
            // onto its node or, with none, off the closed popup's node; never back to the opener
            //.
            let asked = (self.tree.app_focus_serial != popup.focus_serial).then_some(self.tree.app_focused).flatten();
            if let Some(moved) = asked.filter(|f| self.focused() == Some(*f) && self.tree.node(*f).is_some() && !inside(&self.tree, *f)) {
                let ring = self.focus_ring;
                self.accessibility_stale = true;
                self.fresh_accessibility();
                if self.tree.accessibility.iter().any(|n| n.control == moved && n.can_interact) {
                    self.keyboard_focus(moved);
                } else {
                    self.tree.accessibility_focused = None;
                    self.keyboard_moved = Some(moved.index);
                    self.tree.needs_frame = true;
                }
                self.focus_ring = ring;
                continue;
            }
            let Some(opener) = popup.opener.filter(|o| self.tree.node(*o).is_some() && !inside(&self.tree, *o)) else { continue };
            self.accessibility_stale = true;
            self.fresh_accessibility();
            if self.tree.accessibility.iter().any(|n| n.control == opener && n.can_interact) {
                // The ring shows only if it showed already (a menu picked with the mouse).
                let ring = self.focus_ring;
                self.keyboard_focus(opener);
                self.focus_ring = ring;
            }
        }
    }
}

/// Where an arrow or page key goes in a Masonry group (C# MasonryTarget, 2ad608d1): its columns have
/// uneven heights, so the item `split` places later is rarely under the focused one. Up / Down go
/// to the previous / next item of the same column, Left / Right to the item of the neighbour column
/// whose middle is nearest, PageUp / PageDown as far as one viewport along the column (else the
/// next / previous item of it). `current` when there is no item that way; `None` for other keys
/// and for a page key with no scroll around the group.
fn masonry_target(tree: &Tree, items: &[ControlId], current: usize, key: InputKey, viewport: Option<f32>) -> Option<usize> {
    if !matches!(key, "ArrowDown" | "ArrowUp" | "ArrowLeft" | "ArrowRight" | "PageDown" | "PageUp") {
        return None;
    }
    if matches!(key, "PageDown" | "PageUp") && viewport.is_none() {
        return None;
    }
    // The placed items: index and rect. Items of one column share their left edge.
    let placed: Vec<(usize, Rect)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, id)| tree.base(*id).filter(|b| b.p.is_visible && !b.rect.is_empty()).map(|b| (i, b.rect)))
        .collect();
    let rect = placed.iter().find(|(i, _)| *i == current)?.1;
    let mut lefts: Vec<f32> = placed.iter().map(|(_, r)| r.left).collect();
    lefts.sort_by(f32::total_cmp);
    lefts.dedup();
    let column = |left: f32| placed.iter().filter(move |(_, r)| r.left == left);
    let mut own: Vec<(usize, Rect)> = column(rect.left).copied().collect();
    own.sort_by(|a, b| a.1.top.total_cmp(&b.1.top));
    let below = || own.iter().find(|(_, r)| r.top > rect.top);
    let above = || own.iter().rev().find(|(_, r)| r.top < rect.top);
    let page = viewport.unwrap_or(0.0);
    let found = match key {
        "ArrowDown" => below(),
        "ArrowUp" => above(),
        "PageDown" => own.iter().rev().find(|(_, r)| r.top > rect.top && r.top <= rect.top + page).or_else(below),
        "PageUp" => own.iter().find(|(_, r)| r.top < rect.top && r.top >= rect.top - page).or_else(above),
        _ => {
            let at = lefts.iter().position(|l| *l == rect.left)?;
            let next = if key == "ArrowRight" { lefts.get(at + 1) } else { at.checked_sub(1).and_then(|a| lefts.get(a)) };
            next.and_then(|left| column(*left).min_by(|a, b| (a.1.center_y() - rect.center_y()).abs().total_cmp(&(b.1.center_y() - rect.center_y()).abs())))
        }
    };
    Some(found.map_or(current, |(i, _)| *i))
}

#[cfg(test)]
#[test]
fn a_screenshot_of_a_turned_frame_is_upright() {
    // A 200 x 100 frame drawn turned onto a 100 x 200 surface (Android Vulkan in landscape), red
    // in its top left corner.
    for clockwise in [true, false] {
        let mut ui = Ui::new((), |_| crate::controls::layout::SkiaLayout::new());
        let mut surface = skia_safe::surfaces::raster_n32_premul((100, 200)).unwrap();
        let canvas = surface.canvas();
        canvas.clear(Color::BLUE);
        canvas.concat(&crate::paint::quarter_turn(clockwise, 100.0, 200.0));
        canvas.draw_rect(skia_safe::Rect::from_wh(20.0, 10.0), &skia_safe::Paint::new(skia_safe::Color4f::from(Color::RED), None));
        let shot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let got = shot.clone();
        ui.tree.cx().take_screenshot(move |_: &mut (), s: Screenshot, _| *got.borrow_mut() = Some(s));
        ui.deliver_screenshots(&mut surface);
        let s = shot.borrow_mut().take().unwrap();
        assert_eq!((s.width, s.height), (200, 100));
        let at = |x: usize, y: usize| s.rgba[(y * 200 + x) * 4..][..3].to_vec();
        assert_eq!(at(5, 5), [255, 0, 0], "clockwise {clockwise}");
        assert_eq!(at(150, 80), [0, 0, 255], "clockwise {clockwise}");
    }
}

#[cfg(test)]
mod page_font_tests {
    use super::*;

    const OPEN_SANS: &[u8] = include_bytes!("../../examples/bench/assets/OpenSans-Regular.ttf");
    const INTER: &[u8] = include_bytes!("../tests/fonts/Inter-Regular.ttf");

    /// The page's font is fetched at once, the first frame waits for it, and it never becomes the
    /// default font: only labels that name it use it.
    #[test]
    fn a_page_font_is_waited_for_and_never_the_default() {
        for own in [true, false] {
            let ui = Ui::new((), |_| crate::controls::label::SkiaLabel::new("Hello"));
            let mut ui = if own { ui.font_bytes("Default", OPEN_SANS) } else { ui };
            let mut host = Host::default();
            ui.init(&mut host);
            App::page_font(&mut ui, "MyFont", "fonts/my.ttf", 400, &mut host);
            assert_eq!(host.requests.last(), Some(&(0, "fonts/my.ttf".to_owned())));
            assert!(!ui.needs_frame(), "nothing is laid out before the page's font is there");

            App::asset(&mut ui, 0, INTER.to_vec());
            assert!(ui.needs_frame());
            let family = ui.fonts.font("MyFont", 12.0).map(|f| f.typeface().family_name());
            assert_eq!(family.as_deref(), Some("Inter"));
            assert_eq!(ui.fonts.default_alias(), own.then_some("Default"), "own fonts: {own}");
        }
    }
}

/// The recycled list a control is in, with the item index and the row it is in (a cell the list
/// gives to other items as it scrolls).
fn templated_row(tree: &Tree, control: ControlId) -> Option<(ControlId, usize, ControlId)> {
    use crate::controls::layout::SkiaLayout;
    let mut at = control;
    while let Some(parent) = tree.parent(at) {
        if let Some(index) = tree.find::<SkiaLayout>(parent).and_then(|l| l.templated_index(at)) {
            return Some((parent, index, at));
        }
        at = parent;
    }
    None
}

/// A lock that holds a tap back from the children (.NET CheckChildrenGesturesLocked(Tapped)).
fn locks_taps(lock: crate::types::LockTouch) -> bool {
    matches!(lock, crate::types::LockTouch::Enabled | crate::types::LockTouch::PassNone)
}

/// No ancestor of `id` keeps a tap from it: none is input transparent or locks its children's taps.
fn tap_reaches_ancestors(tree: &Tree, id: ControlId) -> bool {
    std::iter::successors(tree.parent(id), |p| tree.parent(*p))
        .filter_map(|p| tree.node(p))
        .all(|n| !n.base.p.input_transparent && !locks_taps(n.base.p.lock_children_gestures))
}

/// A tap can reach `id` (.NET CanReceiveGesture(Tapped)): it is not input transparent, and neither
/// is any ancestor nor holds taps back with a lock.
fn tap_reaches(tree: &Tree, id: ControlId) -> bool {
    tree.node(id).is_some_and(|n| !n.base.p.input_transparent) && tap_reaches_ancestors(tree, id)
}

/// A drag can reach `id` (.NET CanReceiveGesture(Panning)): as `tap_reaches`, and no ancestor
/// locks its children at all (PassTap and PassTapAndLongPress let only taps and long presses through).
fn drag_reaches(tree: &Tree, id: ControlId) -> bool {
    tap_reaches(tree, id)
        && std::iter::successors(tree.parent(id), |p| tree.parent(*p))
            .filter_map(|p| tree.node(p))
            .all(|n| n.base.p.lock_children_gestures == crate::types::LockTouch::Disabled)
}
