//! SkiaShell: navigation for a drawn app, a port of the React SkiaShell (`src/react/SkiaShell.tsx`),
//! which mirrors DrawnUI SkiaShell and SkiaViewSwitcher: routed pages that slide in over a root
//! (or over the root of a tab; each tab keeps its own stack), a nav bar with Back, title and Home,
//! popups over a dimmed page, modals in a SkiaDrawer from the bottom, toasts.
//!
//! Handlers ask for navigation through `Cx` (`cx.go_to(shell, "shapes", true)`). The shell carries
//! it out on its own frame, where it has the app state for the route factories and its event
//! handlers; asked from input, that is the same frame. No async: what C# awaits comes as the
//! `on_navigated` event.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use skia_safe::Color;

use crate::ui::Life;
use crate::animators::{self, AnimationId, FrameTick, ValueAnimator, easing};
use crate::control::{Control, GestureCx, Handled, Has, part_mut};
use crate::controls::backdrop::{BackdropBuild, SkiaBackdrop};
use crate::controls::button::{ButtonBuild, ButtonSet, SkiaButton};
use crate::controls::drawer::{DrawerBuild, DrawerDirection, DrawerSet, SkiaDrawer};
use crate::controls::label::{LabelBuild, SkiaLabel, TextAlignment};
use crate::controls::layout::{GridLength, LayoutBuild, SkiaGrid, SkiaLayer, SkiaLayout};
use crate::controls::rich_label::SkiaRichLabel;
use crate::controls::shape::{ShapeBuild, SkiaShape};
use crate::controls::snapping_layout::{SnappingBuild, SnappingSet};
use crate::gestures::{Gesture, GestureKind};
use crate::props;
use crate::tree::{Build, ControlId, Cx, Detached, Handle, IntoChildren, Mut, Raw, Tree, wrong_state};
use crate::types::{CacheType, IntoProp, LayoutOptions, Thickness};
use crate::ui::{Aria, HistoryOp};

const fn rgb(v: u32) -> Color {
    Color::new(0xFF00_0000 | v)
}

/// Background of pages, nav bar and tab bar (React defaults).
const PAGE: Color = rgb(0x212529);
/// Back / Home captions and the selected tab.
const ACCENT: Color = rgb(0x6EA8FE);
/// The hairline under the nav bar and over the tab bar.
const LINE: Color = rgb(0x343A40);
/// DrawnUI SkiaViewSwitcher `Custom` easing: a back-ease with side coefficient 0.55, for tabs.
fn tabs_easing(x: f32) -> f32 {
    (x - 1.0) * (x - 1.0) * ((0.55 + 1.0) * (x - 1.0) + 0.55) + 1.0
}
/// Toast slide + fade in and out (C# ShowToast).
const TOAST_IN_MS: f32 = 300.0;
const TOAST_OUT_MS: f32 = 250.0;
/// Requests carried out per frame at most; the rest waits for the next frame, so a handler that
/// navigates on every navigation cannot hang one.
const REQUESTS_PER_FRAME: usize = 32;

// ---------------------------------------------------------------- routes and arguments

/// What a page gets besides the app state: the query of its route and the arguments given with it
///, name and value, in the order given. Values are text.
// Port: C# GoToAsync arguments
pub type ShellArguments = Vec<(String, String)>;

/// `"name?a=1&b=2"` into the name and its arguments. Values are decoded
/// as a query string (`+` is a space, `%XX` a byte).
// Port: React SplitRoute
pub fn split_route(route: &str) -> (&str, ShellArguments) {
    let Some((name, query)) = route.split_once('?') else { return (route, Vec::new()) };
    let mut arguments = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        set_argument(&mut arguments, decode(key, true), decode(value, true));
    }
    (name, arguments)
}

/// The name and arguments back into a route, `"name?a=1"`.
// Port: React BuildRoute
pub fn build_route(name: &str, arguments: &[(String, String)]) -> String {
    let mut route = name.to_owned();
    for (i, (key, value)) in arguments.iter().enumerate() {
        route.push(if i == 0 { '?' } else { '&' });
        encode(&mut route, key, true);
        route.push('=');
        encode(&mut route, value, true);
    }
    route
}

/// Sets an argument, in place when the name is there already.
fn set_argument(arguments: &mut ShellArguments, key: String, value: String) {
    match arguments.iter_mut().find(|(k, _)| *k == key) {
        Some((_, v)) => *v = value,
        None => arguments.push((key, value)),
    }
}

/// `form`: application/x-www-form-urlencoded, as URLSearchParams writes it; else as
/// encodeURIComponent.
fn encode(out: &mut String, text: &str, form: bool) {
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b'!' | b'~' | b'\'' | b'(' | b')' if !form => out.push(b as char),
            b' ' if form => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

/// `form`: `+` is a space too.
fn decode(text: &str, form: bool) -> String {
    let (bytes, mut out, mut i) = (text.as_bytes(), Vec::with_capacity(text.len()), 0);
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match bytes[i] {
            b'+' if form => out.push(b' '),
            b'%' if hex(i + 1).is_some() && hex(i + 2).is_some() => {
                out.push((hex(i + 1).unwrap_or(0) * 16 + hex(i + 2).unwrap_or(0)) as u8);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- options and events

/// How `Cx::open_popup` shows a popup; `PopupOptions::default()` for the usual look.
// Port: C# OpenPopupAsync parameters, default() = the React default
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupOptions {
    /// Scales and fades in and out.
    pub animated: bool,
    /// A tap outside the content closes the popup.
    pub close_when_background_tapped: bool,
    /// Dims the page behind.
    pub show_overlay: bool,
    /// The dim color; `None` = `ShellDefaults::popup_background_color`.
    pub background_color: Option<Color>,
}

impl Default for PopupOptions {
    fn default() -> Self {
        Self { animated: true, close_when_background_tapped: true, show_overlay: true, background_color: None }
    }
}

/// How `Cx::push_modal` shows a modal; `ModalOptions::default()` for the usual look.
// Port: C# PushModalAsync parameters, default() = the React default
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalOptions {
    /// The modal can be dragged down to close (its SkiaDrawer's `responds_to_gestures`).
    pub use_gestures: bool,
    /// Slides up and down.
    pub animated: bool,
    /// Blurs and dims the page behind.
    // Port: C# freezeBackground; the frozen screenshot is not ported
    pub freeze_background: bool,
}

impl Default for ModalOptions {
    fn default() -> Self {
        Self { use_gestures: false, animated: true, freeze_background: true }
    }
}

/// Which way a navigation goes.
// Port: C# NavigationSource
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationSource {
    /// Something comes up front.
    Push,
    /// Something goes away.
    Pop,
}

/// Before a page, popup or modal is pushed or popped: set `cancel`
/// to stop it.
// Port: C# SkiaShellNavigatingArgs
#[derive(Clone, Debug, PartialEq)]
pub struct ShellNavigatingArgs {
    /// The route the shell shows afterwards: the pushed one, the one below, or the current one
    /// for a popup or a modal.
    pub route: String,
    /// Push or pop.
    pub source: NavigationSource,
    /// Set to true to stop the navigation.
    pub cancel: bool,
    /// The control that goes away (a pop); `None` for a push.
    pub view: Option<ControlId>,
    /// The page that stays below a push, or the control that goes away (a pop).
    pub previous: Option<ControlId>,
}

/// After a page, popup or modal went up front or was removed.
// Port: C# SkiaShellNavigatedArgs
#[derive(Clone, Debug, PartialEq)]
pub struct ShellNavigatedArgs {
    /// The route the shell shows now.
    pub route: String,
    /// Push or pop.
    pub source: NavigationSource,
    /// The page host, the popup or modal content that came up, or the page below after a pop.
    pub view: Option<ControlId>,
}

/// What an app's own nav bar gets for a pushed page (`SkiaShell::nav_bar_template`).
// Port: C# ShellNavBarInfo
#[derive(Clone, Debug, PartialEq)]
pub struct ShellNavBarInfo {
    /// The shell, for the bar's buttons: `cx.go_back(info.shell, true)`, `cx.pop_to_root(info.shell)`.
    pub shell: ControlId,
    /// The page's route name.
    pub route: String,
    /// The page's title (`SkiaShell::titles`, else the route name).
    pub title: String,
    /// Back has a page to leave; true for every pushed page.
    pub can_go_back: bool,
    /// The bar belongs to the root; false for pushed pages, the only ones with a nav bar.
    pub is_root: bool,
}

/// What an app's own tab bar gets (`SkiaShell::tab_bar_template`).
// Port: C# ShellTabBarInfo
#[derive(Clone, Debug, PartialEq)]
pub struct ShellTabBarInfo {
    /// The shell, for the bar's buttons: `cx.select_tab(info.shell, i)`.
    pub shell: ControlId,
    /// (route, title) per tab.
    pub tabs: Vec<(String, String)>,
    /// The tab shown when the bar is built; `on_tab_selected` tells the later ones.
    pub selected_tab: usize,
}

type Factory = Rc<dyn Fn(&mut dyn Any, &ShellArguments) -> Detached>;
type NavBarTemplate = Rc<dyn Fn(&mut dyn Any, &ShellNavBarInfo) -> Detached>;
type TabBarTemplate = Rc<dyn Fn(&mut dyn Any, &ShellTabBarInfo) -> Detached>;
type TabSelectedHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, usize)>;
type NavigatingHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &mut ShellNavigatingArgs)>;
type NavigatedHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &ShellNavigatedArgs)>;
type RouteChangedHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &str)>;
type ChangedHandler = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>)>;

// ---------------------------------------------------------------- the control

props!(@table ShellProps, ShellBuild, ShellSet {
    /// Nav bar height over a pushed page, points; the top inset comes on top. Read when a page is
    /// built.
    nav_bar_height / set_nav_bar_height: f32 = 56.0, NONE;
    /// Nav bar background; with `nav_bar_template` it fills the strip under the status bar.
    nav_bar_color / set_nav_bar_color: Color = PAGE, NONE;
    /// Gives pushed pages a navigation bar; false = none, and the page starts at the top of the
    /// safe area. Read when a page is built.
    // Port: C# ShowNavBar
    show_nav_bar / set_show_nav_bar: bool = true, NONE;
    /// Shows the tab bar of a shell with tabs; false = none, the tab roots reach the bottom of the
    /// safe area and your app switches tabs with `Cx::select_tab`. Read when the shell is mounted.
    // Port: C# ShowTabBar
    show_tab_bar / set_show_tab_bar: bool = true, NONE;
    /// The nav bar's Back button text; screen readers get it without the leading arrow. Read when
    /// a page is built: set it in another language and pages pushed after show it.
    back_text / set_back_text: String = String::from("‹  Back"), NONE;
    /// The nav bar's Home button text. Read when a page is built.
    home_text / set_home_text: String = String::from("Home"), NONE;
    /// Milliseconds a page takes to slide in or out.
    pages_animation_speed / set_pages_animation_speed: f32 = 200.0, NONE;
    /// Background of pushed pages: they slide over what is below.
    page_background_color / set_page_background_color: Color = PAGE, NONE;
    /// Tab bar height, points; the bottom inset comes on top. Read when the shell is mounted.
    tab_bar_height / set_tab_bar_height: f32 = 56.0, NONE;
    /// Tab bar background.
    tab_bar_color / set_tab_bar_color: Color = PAGE, NONE;
    /// Slide and fade between tabs.
    animate_tabs / set_animate_tabs: bool = false, NONE;
    /// Milliseconds of a tab switch.
    tabs_animation_speed / set_tabs_animation_speed: f32 = 150.0, NONE;
    /// Safe area in points: the navigation bar grows by the top one, the tab bar by the bottom one,
    /// and pages and overlays keep out of the sides and the bottom. `None` = the safe area content
    /// keeps out of itself (`Cx::content_insets`: the platform's when `Ui::mobile_fullscreen`, zero
    /// otherwise), followed when it changes. Setting it fixes them.
    // Port: React `Insets`
    insets / set_insets: Option<Thickness> = None, APPLY;
    /// The pages live in the URL hash (`#/a/b`) and the browser's Back button closes the top popup,
    /// then the top modal, then pops the page. Only on a host with a history (the browser); read
    /// when the shell is mounted.
    // Port: React UseBrowserHistory
    use_browser_history / set_use_browser_history: bool = true, NONE;
});

impl IntoProp<Option<Thickness>> for Thickness {
    fn into_prop(self) -> Option<Thickness> {
        Some(self)
    }
}

/// The layers the shell is made of, in paint order.
#[derive(Clone, Copy)]
struct Parts {
    /// Holds one layer per tab (one without tabs): its root, then its pushed pages.
    pages: ControlId,
    modals: ControlId,
    popups: ControlId,
    toasts: ControlId,
}

struct Stack {
    layer: ControlId,
    root: ControlId,
    pages: Vec<Page>,
}

struct Page {
    /// With its query.
    route: String,
    arguments: ShellArguments,
    host: ControlId,
    /// The slide running on it.
    slide: Option<AnimationId>,
    /// It slides out; it stays in the stack until it is gone, as in React.
    popping: bool,
    /// The control the keyboard was on when the page was pushed: it gets it back on Back.
    opener: Option<ControlId>,
}

/// A popup, modal or toast.
struct Overlay {
    wrapper: ControlId,
    /// Popup: the centered layer around the content. Modal: the panel that slides.
    content: ControlId,
    animation: Option<AnimationId>,
    closing: bool,
    animated: bool,
    /// OnDisappearing was sent.
    disappearing: bool,
    /// It has an entry in the browser's history.
    history: bool,
}

enum Request {
    Start,
    /// The first view gets Appearing and Appeared.
    Shown,
    GoTo { route: String, animated: bool, arguments: ShellArguments },
    GoBack { animated: bool },
    PopToRoot,
    PopTabToRoot,
    SelectTab(usize),
    OpenPopup { content: Detached, options: PopupOptions },
    ClosePopup { wrapper: Option<ControlId>, animated: bool },
    CloseAllPopups,
    PushModal { content: Detached, options: ModalOptions },
    PopModal { animated: bool },
    ShowToast { content: Detached, ms: f32 },
    CloseAllToasts,
    HistoryMoved { depth: u32, hash: String },
    Done(Done),
}

/// An animation reached its end.
#[derive(Clone, Copy)]
enum Done {
    Pushed(ControlId),
    Popped(ControlId),
    TabShown(usize),
    PopupOpened(ControlId),
    PopupClosed(ControlId),
    ModalOpened(ControlId),
    ModalClosed(ControlId),
    /// A modal's drawer started closing: it leaves the stack now, its view when the slide ends.
    ModalClosing(ControlId),
    ToastDue(ControlId),
    ToastClosed(ControlId),
}

/// Navigation host: routes, per-tab page stacks, popups, modals, toasts. Build it with
/// `SkiaShell::new()`, register pages with `route`, give the root
/// with `root` or the tabs with `tabs`, and navigate with the `Cx` methods (`go_to`, `go_back`,
/// `open_popup`, ...). Read its state with `find::<SkiaShell>`: `route`, `navigation_stack`, ...
pub struct SkiaShell {
    layout: SkiaLayout,
    /// The shell's own properties.
    pub p: ShellProps,
    me: ControlId,
    routes: Vec<(String, Factory)>,
    titles: Vec<(String, String)>,
    /// route -> (public address, search title) for a static pre-render.
    page_meta: Vec<(String, crate::PageMeta)>,
    /// (route, title) per tab.
    tabs: Vec<(String, String)>,
    /// The root content, until the shell is mounted.
    root: Vec<Detached>,
    parts: Option<Parts>,
    /// One per tab (one without tabs); a tab gets its layer when it is first selected.
    stacks: Vec<Option<Stack>>,
    selected: usize,
    /// An animated tab switch: its animation and the tab that leaves.
    tab_switch: Option<(AnimationId, usize)>,
    /// The view last reported Appeared (C# _topmost).
    topmost: Option<ControlId>,
    /// Pop to root over every tab: only Disappeared until the end (C# _holdLayers).
    hold_layers: bool,
    /// A page, popup, modal or toast and the layer holding the app's view in it; a tab root is its own.
    slots: Vec<(ControlId, ControlId)>,
    /// Caption button and indicator of every tab.
    tab_bar: Vec<(Handle<SkiaButton>, ControlId)>,
    popups: Vec<Overlay>,
    modals: Vec<Overlay>,
    /// Modals off the stack still sliding out (C# LeaveModalStack): removed when the slide ends.
    leaving: Vec<Overlay>,
    /// Browser Backs asked for modals that already left (a swipe closed one with a history entry):
    /// the history move they cause pops nothing more.
    leaving_backs: u32,
    toasts: Vec<Overlay>,
    requests: VecDeque<Request>,
    ticking: bool,
    /// The route `on_route_changed` reported last.
    route_seen: Option<String>,
    /// The browser's history is used; its entries this shell pushed, oldest first.
    history_on: bool,
    history: Vec<HistoryKind>,
    /// The safe area the bars were built or moved for.
    applied_insets: Option<Thickness>,
    tab_bar_id: Option<ControlId>,
    nav_bar_template: Option<NavBarTemplate>,
    tab_bar_template: Option<TabBarTemplate>,
    on_tab_selected: Option<TabSelectedHandler>,
    on_navigating: Option<NavigatingHandler>,
    on_navigated: Option<NavigatedHandler>,
    on_route_changed: Option<RouteChangedHandler>,
    on_changed: Option<ChangedHandler>,
}

/// The looks every shell of the app gives its toasts, popups and tab bar, read when one is shown.
/// Change them with `SkiaShell::set_defaults`, before the shell shows what they style.
// Port: C# SkiaShell's static ToastBackgroundColor, PopupBackgroundColor ..., React ShellDefaults
#[derive(Clone, Debug, PartialEq)]
pub struct ShellDefaults {
    /// Toast background.
    // Port: C# ToastBackgroundColor
    pub toast_background_color: Color,
    /// Text of `show_toast`.
    // Port: C# ToastTextColor
    pub toast_text_color: Color,
    /// Font alias of `show_toast`'s text; empty: the app's default font.
    // Port: C# ToastTextFont
    pub toast_text_font: String,
    /// Weight of `show_toast`'s text; 0: the font's own.
    // Port: C# ToastTextFontWeight
    pub toast_text_font_weight: i32,
    /// Points.
    // Port: C# ToastTextSize
    pub toast_text_size: f32,
    /// Points around `show_toast`'s text.
    // Port: C# ToastTextMargins
    pub toast_text_margins: f32,
    /// The dim behind popups and modals.
    // Port: C# PopupBackgroundColor
    pub popup_background_color: Color,
    /// Points of blur behind popups and modals.
    // Port: C# PopupsBackgroundBlur
    pub popups_background_blur: f32,
    /// Milliseconds a popup takes to open or close.
    // Port: C# PopupsAnimationSpeed
    pub popups_animation_speed: f32,
    /// Caption and indicator of the selected tab.
    pub tab_selected_color: Color,
    /// Caption of the other tabs.
    pub tab_color: Color,
}

impl Default for ShellDefaults {
    fn default() -> Self {
        Self {
            toast_background_color: SkiaShell::TOAST_BACKGROUND_COLOR,
            toast_text_color: SkiaShell::TOAST_TEXT_COLOR,
            toast_text_font: String::new(),
            toast_text_font_weight: 0,
            toast_text_size: SkiaShell::TOAST_TEXT_SIZE,
            toast_text_margins: SkiaShell::TOAST_TEXT_MARGINS,
            popup_background_color: SkiaShell::POPUP_BACKGROUND_COLOR,
            popups_background_blur: SkiaShell::POPUPS_BACKGROUND_BLUR,
            popups_animation_speed: SkiaShell::POPUPS_ANIMATION_SPEED,
            tab_selected_color: SkiaShell::TAB_SELECTED_COLOR,
            tab_color: SkiaShell::TAB_COLOR,
        }
    }
}

thread_local! {
    /// The UI thread's shell defaults.
    static DEFAULTS: std::cell::RefCell<ShellDefaults> = std::cell::RefCell::new(ShellDefaults::default());
}

/// The defaults as they are now.
fn defaults() -> ShellDefaults {
    DEFAULTS.with(|d| d.borrow().clone())
}

impl SkiaShell {
    /// The looks every shell of the app gives its toasts, popups and tab bar now.
    pub fn defaults() -> ShellDefaults {
        defaults()
    }

    /// Changes the looks every shell of the app gives its toasts, popups and tab bar, from the
    /// next one shown. The constants below are the
    /// built-in values.
    ///
    /// ```
    /// use drawnui::prelude::*;
    /// SkiaShell::set_defaults(ShellDefaults { toast_background_color: Color::from_rgb(0x2B, 0x30, 0x35),..SkiaShell::defaults() });
    /// ```
    // Port: C# `SkiaShell.ToastBackgroundColor = ...`
    pub fn set_defaults(defaults: ShellDefaults) {
        DEFAULTS.with(|d| *d.borrow_mut() = defaults);
    }

    /// Built-in toast background.
    // Port: C# ToastBackgroundColor
    pub const TOAST_BACKGROUND_COLOR: Color = Color::new(0xCC00_0000);
    /// Built-in toast text.
    // Port: C# ToastTextColor
    pub const TOAST_TEXT_COLOR: Color = Color::WHITE;
    /// Points.
    pub const TOAST_TEXT_SIZE: f32 = 16.0;
    /// Points around the toast text.
    pub const TOAST_TEXT_MARGINS: f32 = 24.0;
    /// Built-in dim behind popups and modals.
    // Port: C# PopupBackgroundColor
    pub const POPUP_BACKGROUND_COLOR: Color = Color::new(0x6600_0000);
    /// Points of blur behind popups and modals.
    // Port: C# PopupsBackgroundBlur
    pub const POPUPS_BACKGROUND_BLUR: f32 = 6.0;
    /// Milliseconds a popup takes to open or close.
    // Port: C# PopupsAnimationSpeed
    pub const POPUPS_ANIMATION_SPEED: f32 = 250.0;
    /// Caption and indicator of the selected tab.
    pub const TAB_SELECTED_COLOR: Color = ACCENT;
    /// Caption of the other tabs.
    pub const TAB_COLOR: Color = rgb(0xADB5BD);

    /// A shell filling its parent, with no routes yet.
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> Build<SkiaShell> {
        let shell = SkiaShell {
            layout: SkiaLayout::default(),
            p: ShellProps::default(),
            me: Handle::<SkiaShell>::default().id(),
            routes: Vec::new(),
            titles: Vec::new(),
            page_meta: Vec::new(),
            tabs: Vec::new(),
            root: Vec::new(),
            parts: None,
            stacks: Vec::new(),
            selected: 0,
            tab_switch: None,
            topmost: None,
            hold_layers: false,
            slots: Vec::new(),
            tab_bar: Vec::new(),
            popups: Vec::new(),
            modals: Vec::new(),
            leaving: Vec::new(),
            leaving_backs: 0,
            toasts: Vec::new(),
            requests: VecDeque::new(),
            ticking: false,
            route_seen: None,
            history_on: false,
            history: Vec::new(),
            applied_insets: None,
            tab_bar_id: None,
            nav_bar_template: None,
            tab_bar_template: None,
            on_tab_selected: None,
            on_navigating: None,
            on_navigated: None,
            on_route_changed: None,
            on_changed: None,
        };
        let mut build = Build::new(shell).fill();
        let id = build.id();
        build.control_mut().me = id;
        build
    }

    fn stack(&self) -> Option<&Stack> {
        self.stacks.get(self.selected)?.as_ref()
    }

    /// The current route with its query; "" while the root shows.
    // Port: React `Route`
    pub fn route(&self) -> &str {
        self.stack().and_then(|s| s.pages.last()).map_or("", |p| &p.route)
    }

    /// The arguments of the current page.
    // Port: React `Arguments`
    pub fn arguments(&self) -> &[(String, String)] {
        self.stack().and_then(|s| s.pages.last()).map_or(&[], |p| &p.arguments)
    }

    /// The routes pushed on the current tab, oldest first; the root is not one.
    // Port: React `NavigationStack`
    pub fn navigation_stack(&self) -> impl Iterator<Item = &str> {
        self.stack().into_iter().flat_map(|s| s.pages.iter().map(|p| p.route.as_str()))
    }

    /// A page, a modal or a popup is open: `go_back` has something to close.
    pub fn can_go_back(&self) -> bool {
        self.stack().is_some_and(|s| !s.pages.is_empty()) || !self.popups.is_empty() || !self.modals.is_empty()
    }

    /// Popups open, closing ones included.
    pub fn popups_count(&self) -> usize {
        self.popups.len()
    }

    pub fn modals_count(&self) -> usize {
        self.modals.len()
    }

    pub fn toasts_count(&self) -> usize {
        self.toasts.len()
    }

    /// The tab shown (DrawnUI SkiaViewSwitcher.SelectedIndex); 0 without tabs.
    pub fn selected_tab(&self) -> usize {
        self.selected
    }

    /// Every registered route with its title and pre-render address, the home page ("") first
    /// when the app gave it a search title.
    pub(crate) fn route_titles(&self) -> impl Iterator<Item = crate::PageRoute> + '_ {
        // A route given meta more than once: the last one counts.
        let meta = |r: &str| self.page_meta.iter().rfind(|(m, _)| m == r).map(|(_, m)| m.clone()).unwrap_or_default();
        let home = self.page_meta.iter().rfind(|(r, _)| r.is_empty()).map(|(_, m)| crate::PageRoute { meta: m.clone(), ..Default::default() }).into_iter();
        home.chain(self.routes.iter().map(move |(r, _)| crate::PageRoute { route: r.clone(), title: self.title(r), meta: meta(r) }))
    }

    /// The title of a route's page, as the pre-render writes it and the browser tab shows it:
    /// "page title - app title" (the page meta's title, else the nav title, else the route). The
    /// home screen (`""`) has one only when its page meta sets a title.
    pub fn page_title(&self, route: &str, app_title: &str) -> Option<String> {
        let meta = self.page_meta.iter().rfind(|(r, _)| r == route).map(|(_, m)| m.title.as_str()).filter(|t| !t.is_empty());
        match (route, meta) {
            ("", None) => None,
            (_, Some(t)) => Some(format!("{t} - {app_title}")),
            (r, None) => Some(format!("{} - {app_title}", self.title(r))),
        }
    }

    fn title(&self, name: &str) -> String {
        self.titles.iter().find(|(r, _)| r == name).map_or(name, |(_, t)| t.as_str()).to_owned()
    }

    fn factory(&self, name: &str) -> Option<Factory> {
        self.routes.iter().find(|(r, _)| r == name).map(|(_, f)| f.clone())
    }

    /// Builds the layers at mount: pages (with the first tab), tab bar, modals, popups, toasts.
    fn mount_parts(&mut self, cx: &mut Cx) {
        let me = self.me;
        let insets = self.p.insets.unwrap_or(cx.content_insets());
        self.applied_insets = Some(insets);
        let pages = cx.add_child(me, SkiaLayer::new().fill().internal());
        if self.tab_bar_shown() {
            // An app's own bar is built on the first frame, with the app state.
            let bar = if self.tab_bar_template.is_some() { self.tab_bar_host(insets) } else { self.tab_bar_build(insets) };
            self.tab_bar_id = Some(cx.add_child(me, bar.internal_tree()));
        }
        // Modals, popups and toasts keep out of the safe area on every side.
        let overlays = || SkiaLayer::new().fill().margin(insets).internal();
        let (modals, popups, toasts) = (cx.add_child(me, overlays()), cx.add_child(me, overlays()), cx.add_child(me, overlays()));
        self.parts = Some(Parts { pages, modals, popups, toasts });
        self.stacks = (0..self.tabs.len().max(1)).map(|_| None).collect();
        let root = std::mem::take(&mut self.root);
        self.stacks[0] = Some(mount_stack(cx, pages, root, true, self.tab_look(insets), insets));
        self.history_on = self.p.use_browser_history && cx.has_history();
        if self.history_on {
            cx.listen_history(me, true);
        }
        if !self.tabs.is_empty() || self.on_route_changed.is_some() || self.history_on {
            // The first tab's root comes from its route, the first route is reported, a deep link
            // builds its pages: that needs the app state, so it is done on the shell's first frame.
            self.requests.push_front(Request::Start);
        }
        // The first view appears once its content is built (after Start).
        self.requests.push_back(Request::Shown);
    }

    /// For a shell with tabs: the room left for the tab bar and the background of a tab's root.
    fn tab_look(&self, insets: Thickness) -> Option<(f32, Color)> {
        let bar = if self.tab_bar_shown() { self.p.tab_bar_height + insets.bottom } else { 0.0 };
        (!self.tabs.is_empty()).then_some((bar, self.p.page_background_color))
    }

    fn tab_bar_shown(&self) -> bool {
        !self.tabs.is_empty() && self.p.show_tab_bar
    }

    /// The bars follow a new safe area.
    fn apply_insets(&mut self, cx: &mut Cx) {
        let insets = self.p.insets.unwrap_or(cx.content_insets());
        if self.applied_insets == Some(insets) {
            return;
        }
        self.applied_insets = Some(insets);
        let (bar, nav_top) = (self.p.tab_bar_height + insets.bottom, self.p.nav_bar_height + insets.top);
        if let Some(mut tab_bar) = self.tab_bar_id.and_then(|id| cx.any_mut(id)) {
            tab_bar.set_height_request(bar);
            tab_bar.set_padding((0.0, 0.0, 0.0, insets.bottom));
        }
        let tabs = self.tab_bar_shown();
        let (root_margin, content_margin, nav_padding) = self.page_insets(insets);
        for stack in self.stacks.iter().flatten() {
            if tabs && let Some(mut layer) = cx.any_mut(stack.layer) {
                layer.set_margin((0.0, 0.0, 0.0, bar));
            }
            if let Some(mut root) = cx.any_mut(stack.root) {
                root.set_margin(root_margin);
            }
            for page in &stack.pages {
                // Without a nav bar the page is its only child.
                let (content, nav) = match *cx.tree.children(page.host) {
                    [content, nav, ..] => (content, Some(nav)),
                    [content] => (content, None),
                    [] => continue,
                };
                if let Some(mut content) = cx.any_mut(content) {
                    content.set_margin(if nav.is_some() { content_margin } else { root_margin });
                }
                if let Some(mut nav) = nav.and_then(|nav| cx.any_mut(nav)) {
                    nav.set_height_request(nav_top);
                    nav.set_padding(nav_padding);
                }
            }
        }
        if let Some(parts) = self.parts {
            for layer in [parts.modals, parts.popups, parts.toasts] {
                if let Some(mut layer) = cx.any_mut(layer) {
                    layer.set_margin(insets);
                }
            }
        }
    }

    /// Where pages keep out of the safe area: the root page's margin, a pushed page's content
    /// margin (under its nav bar) and its nav bar's padding (the bar's color goes under the status
    /// bar and to the sides, its buttons do not). The bottom one belongs to the tab bar when there
    /// is one.
    fn page_insets(&self, insets: Thickness) -> (Thickness, Thickness, Thickness) {
        let bottom = if self.tab_bar_shown() { 0.0 } else { insets.bottom };
        let nav_top = self.p.nav_bar_height + insets.top;
        (
            Thickness::new(insets.left, insets.top, insets.right, bottom),
            Thickness::new(insets.left, nav_top, insets.right, bottom),
            Thickness::new(insets.left, insets.top, insets.right, 0.0),
        )
    }

    fn tab_bar_build(&mut self, insets: Thickness) -> Build<SkiaLayout> {
        let me = self.me;
        let mut cells = Vec::with_capacity(self.tabs.len());
        for (i, (_, title)) in self.tabs.iter().enumerate() {
            let selected = i == self.selected;
            let mut button = Handle::default();
            let indicator = SkiaShape::new()
                .height_request(3)
                .width_request(36)
                .corner_radius(2)
                .background_color(defaults().tab_selected_color)
                .horizontal_options(LayoutOptions::Center)
                .vertical_options(LayoutOptions::End)
                .input_transparent(true)
                .is_visible(selected);
            let indicator_id = indicator.id();
            let caption = SkiaButton::new(title.as_str())
                .assign(&mut button)
                .fill()
                .background_color(Color::TRANSPARENT)
                .corner_radius(0)
                .font_size(13)
                .font_family(if selected { "FontTextBold" } else { "" })
                .text_color({
                    let d = defaults();
                    if selected { d.tab_selected_color } else { d.tab_color }
                })
                .accessibility_role(Aria::BUTTON)
                .accessibility_label(title.as_str());
            self.tab_bar.push((button, indicator_id));
            let caption = hover_lift(caption, Color::from_argb(0x0F, 0xFF, 0xFF, 0xFF));
            cells.push(SkiaLayer::new().column(i as i32).fill().children((tapped(caption, move |cx| cx.select_tab(me, i)), indicator)));
        }
        self.tab_bar_host(insets).children((
            SkiaLayer::new().height_request(1).background_color(LINE),
            SkiaGrid::new().column_definitions(vec![GridLength::STAR; self.tabs.len()]).fill().children(cells),
        ))
    }

    /// The tab bar's place: bottom, its height and color, the bottom inset under it.
    fn tab_bar_host(&self, insets: Thickness) -> Build<SkiaLayout> {
        let p = &self.p;
        SkiaLayer::new()
            .height_request(p.tab_bar_height + insets.bottom)
            .vertical_options(LayoutOptions::End)
            .background_color(p.tab_bar_color)
            .block_gestures_below(true)
            .padding((0.0, 0.0, 0.0, insets.bottom))
    }

    /// A pushed page: the content under a nav bar with Back, the title and Home (React PageHost).
    /// `nav`: the app's own nav bar (`nav_bar_template`), None = the built-in one.
    fn page_host(&self, title: &str, page: Detached, nav: Option<Detached>, insets: Thickness) -> Build<SkiaLayout> {
        let (me, p) = (self.me, &self.p);
        let nav_top = p.nav_bar_height + insets.top;
        let (root_margin, content_margin, nav_padding) = self.page_insets(insets);
        let host = SkiaLayer::new().fill().background_color(p.page_background_color).block_gestures_below(true).internal();
        if !p.show_nav_bar {
            return host.children(SkiaLayer::new().fill().margin(root_margin).internal().children(page));
        }
        if let Some(nav) = nav {
            return host.children((
                SkiaLayer::new().fill().margin(content_margin).internal().children(page),
                SkiaLayer::new().height_request(nav_top).background_color(p.nav_bar_color).padding(nav_padding).internal().children(nav),
            ));
        }
        let nav_button = |text: &str| {
            let button = SkiaButton::new(text)
                .background_color(Color::TRANSPARENT)
                .text_color(ACCENT)
                .font_size(16)
                .vertical_options(LayoutOptions::Center)
                .accessibility_role(Aria::BUTTON)
                .accessibility_label(text.trim_start_matches(['‹', ' ']));
            hover_lift(button, Color::from_argb(0x1F, 0xFF, 0xFF, 0xFF))
        };
        host.children((
            SkiaLayer::new().fill().margin(content_margin).internal().children(page),
            // Static chrome: one bitmap; the ripple of a button is drawn over it.
            SkiaLayer::new()
                .height_request(nav_top)
                .background_color(p.nav_bar_color)
                .padding(nav_padding)
                .use_cache(CacheType::Image)
                .children((
                    tapped(nav_button(&p.back_text).margin((8, 0)), move |cx| cx.go_back(me, true)),
                    SkiaLabel::new(title)
                        .font_size(18)
                        .font_family("FontTextBold")
                        .text_color(Color::WHITE)
                        .fill_x()
                        .horizontal_text_alignment(TextAlignment::Center)
                        .vertical_options(LayoutOptions::Center)
                        .max_lines(1)
                        .margin((96, 0))
                        .accessibility_role(Aria::HEADING),
                    tapped(nav_button(&p.home_text).horizontal_options(LayoutOptions::End).margin((0, 0, 8, 0)), move |cx| {
                        cx.pop_to_root(me)
                    }),
                    SkiaLayer::new().height_request(1).vertical_options(LayoutOptions::End).background_color(LINE),
                ))
                .internal_tree(),
        ))
    }
}

impl Has<ShellProps> for SkiaShell {
    fn part(&self) -> &ShellProps {
        &self.p
    }
    fn part_mut(&mut self) -> &mut ShellProps {
        &mut self.p
    }
}

impl Control for SkiaShell {
    fn inner(&self) -> Option<&dyn Control> {
        Some(&self.layout)
    }
    fn inner_mut(&mut self) -> Option<&mut dyn Control> {
        Some(&mut self.layout)
    }

    fn on_props_changed(&mut self, cx: &mut Cx) {
        if self.parts.is_none() {
            self.mount_parts(cx);
        } else {
            self.apply_insets(cx);
        }
        if !self.requests.is_empty() && !std::mem::replace(&mut self.ticking, true) {
            animators::start_frame(cx.tree, self.me, tick);
        }
    }

    /// The browser went back or forward: done on the shell's frame, with the app state.
    fn on_history(&mut self, cx: &mut GestureCx, depth: u32, hash: &str) {
        self.requests.push_back(Request::HistoryMoved { depth, hash: hash.to_owned() });
        if !std::mem::replace(&mut self.ticking, true) {
            animators::start_frame(cx.tree, self.me, tick);
        }
    }
}

impl Build<SkiaShell> {
    /// Registers a page: `factory(app, arguments)` builds it each time the route is navigated to.
    pub fn route<S: Any, B: Into<Detached>>(
        mut self,
        name: &str,
        factory: impl Fn(&mut S, &ShellArguments) -> B + 'static,
    ) -> Self {
        let factory: Factory = Rc::new(move |state, arguments| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            factory(state, arguments).into()
        });
        self.control_mut().routes.push((name.to_owned(), factory));
        self
    }

    /// For a static pre-render of the web build (`DRAWNUI_PRERENDER`): per route, its public
    /// address, title, description and link preview picture (`PageMeta`). Route "" is the home page.
    pub fn page_meta<'a>(mut self, pages: impl IntoIterator<Item = (&'a str, crate::PageMeta)>) -> Self {
        let own = &mut self.control_mut().page_meta;
        own.extend(pages.into_iter().map(|(r, m)| (r.to_owned(), m)));
        self
    }

    /// Nav bar titles by route name; a route without one shows its name.
    pub fn titles<'a>(mut self, titles: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let own = &mut self.control_mut().titles;
        own.extend(titles.into_iter().map(|(r, t)| (r.to_owned(), t.to_owned())));
        self
    }

    /// The bottom tab bar: (route, title) per tab. A tab's root is built from its route when the
    /// tab is first shown, and each tab keeps its own page stack (DrawnUI SkiaViewSwitcher tabs).
    pub fn tabs<'a>(mut self, tabs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let own = &mut self.control_mut().tabs;
        own.extend(tabs.into_iter().map(|(r, t)| (r.to_owned(), t.to_owned())));
        self
    }

    /// The app's own nav bar over every pushed page, in place of the built-in one: built for
    /// each page with its title and the shell to call; it sits in the
    /// `nav_bar_height` strip under the top inset. Its buttons call `cx.go_back(info.shell, true)`
    /// or `cx.pop_to_root(info.shell)`.
    // Port: C# NavBarTemplate
    pub fn nav_bar_template<S: Any, B: Into<Detached>>(mut self, template: impl Fn(&mut S, &ShellNavBarInfo) -> B + 'static) -> Self {
        self.control_mut().nav_bar_template = Some(Rc::new(move |state, info| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            template(state, info).into()
        }));
        self
    }

    /// The app's own tab bar, in place of the built-in one: built once, on the
    /// shell's first frame, in the `tab_bar_height` strip over the bottom inset. Its buttons call
    /// `cx.select_tab(info.shell, i)`; `on_tab_selected` tells it which tab shows.
    // Port: C# TabBarTemplate
    pub fn tab_bar_template<S: Any, B: Into<Detached>>(mut self, template: impl Fn(&mut S, &ShellTabBarInfo) -> B + 'static) -> Self {
        self.control_mut().tab_bar_template = Some(Rc::new(move |state, info| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            template(state, info).into()
        }));
        self
    }

    /// Another tab is shown, its index: an app's own tab bar marks it.
    // Port: C# TabSelected
    pub fn on_tab_selected<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaShell>, &mut S, &mut Cx<'_>, usize) + 'static) -> Self {
        self.control_mut().on_tab_selected = Some(Box::new(move |me, state, cx, index| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut me.typed(), state, cx, index)
        }));
        self
    }

    /// What shows while no page is pushed. Unused with tabs.
    pub fn root(mut self, content: impl IntoChildren) -> Self {
        content.push_into(&mut self.control_mut().root);
        self
    }

    /// Before a page, popup or modal is pushed or popped: set `cancel` to stop it.
    /// A navigation of this shell asked for inside runs after it.
    // Port: C# Navigating
    pub fn on_navigating<S: Any>(
        mut self,
        mut f: impl FnMut(&mut Mut<'_, SkiaShell>, &mut S, &mut Cx<'_>, &mut ShellNavigatingArgs) + 'static,
    ) -> Self {
        self.control_mut().on_navigating = Some(Box::new(move |me, state, cx, e| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut me.typed(), state, cx, e)
        }));
        self
    }

    /// After a page, popup or modal went up front or was removed, its animation done.
    // Port: C# Navigated
    pub fn on_navigated<S: Any>(
        mut self,
        mut f: impl FnMut(&mut Mut<'_, SkiaShell>, &mut S, &mut Cx<'_>, &ShellNavigatedArgs) + 'static,
    ) -> Self {
        self.control_mut().on_navigated = Some(Box::new(move |me, state, cx, e| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut me.typed(), state, cx, e)
        }));
        self
    }

    /// The current route changed, "" = the root. Runs once at mount too.
    // Port: C# RouteChanged
    pub fn on_route_changed<S: Any>(
        mut self,
        mut f: impl FnMut(&mut Mut<'_, SkiaShell>, &mut S, &mut Cx<'_>, &str) + 'static,
    ) -> Self {
        self.control_mut().on_route_changed = Some(Box::new(move |me, state, cx, route| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut me.typed(), state, cx, route)
        }));
        self
    }
}

impl Build<SkiaShell> {
    /// After a frame in which the shell changed: a page, popup, modal or toast came or went, an
    /// animation of one ended, the tab changed.
    /// The place to copy `route`, `navigation_stack` or the counts into the app state.
    pub fn on_changed<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaShell>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.control_mut().on_changed = Some(Box::new(move |me, state, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut me.typed(), state, cx)
        }));
        self
    }
}

/// A stateless tapped handler for the shell's own buttons: they only ask the shell.
/// A transparent chrome button shows `lift` (a light tint over the bar) while the mouse is over
/// it; a touch never hovers. The bar it sits in records its cache again (the setter marks it).
fn hover_lift(mut build: Build<SkiaButton>, lift: Color) -> Build<SkiaButton> {
    build.base.p.receives_hover.get_or_insert(true);
    build.handlers.input.get_or_insert_with(Default::default).hovered = Some(Box::new(move |raw, _, _, on| {
        raw.typed::<SkiaButton>().set_background_color(if on { lift } else { Color::TRANSPARENT });
    }));
    build
}

fn tapped<T: Control>(mut build: Build<T>, mut run: impl FnMut(&mut Cx) + 'static) -> Build<T> {
    build.handlers.tapped = Some(Box::new(move |_, _, cx| run(cx)));
    build
}

// ---------------------------------------------------------------- popup wrapper

/// The layer a popup lives in (C# PopupWrapper): it fills the shell, takes every gesture the
/// content leaves, and closes the popup on a tap outside the content.
struct PopupWrapper {
    layout: SkiaLayout,
    content: ControlId,
    /// The last tap landed outside the drawn content.
    outside: bool,
}

impl Control for PopupWrapper {
    fn inner(&self) -> Option<&dyn Control> {
        Some(&self.layout)
    }
    fn inner_mut(&mut self) -> Option<&mut dyn Control> {
        Some(&mut self.layout)
    }

    /// Its tapped handler only closes the popup on a tap beside the content: the background is
    /// nothing to interact with (no hand over it, no tab stop).
    fn accessibility_can_interact(&self) -> Option<bool> {
        Some(false)
    }

    fn on_gesture(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        if gesture.kind == GestureKind::Tapped {
            // Through the content's transform, as C# HitIsInside: a popup scaling in is hit where drawn.
            let tree = &*cx.tree;
            let matrix = tree.render.get(self.content.index as usize).and_then(|r| r.matrix).and_then(|m| m.invert());
            let local = matrix.map_or(cx.point, |m| m.map_point(cx.point));
            let r = tree.base(self.content).map(|b| b.rect).unwrap_or_default();
            self.outside = !(local.x >= r.left && local.x < r.right && local.y >= r.top && local.y < r.bottom);
        }
        Handled::No
    }
}

// ---------------------------------------------------------------- navigation from handlers

impl Cx<'_> {
    /// Pushes a registered route over the current page, sliding in from the right when `animated`
    ///. The route may carry a query: `"detail?id=7"`. Panics for a route that is
    /// not registered.
    // Port: C# GoToAsync
    pub fn go_to(&mut self, shell: impl Into<ControlId>, route: &str, animated: bool) {
        self.go_to_with(shell, route, animated, Vec::new())
    }

    /// `go_to` with arguments; they override query values of the same name.
    // Port: C# GoToAsync arguments
    pub fn go_to_with(&mut self, shell: impl Into<ControlId>, route: &str, animated: bool, arguments: ShellArguments) {
        request(self, shell.into(), Request::GoTo { route: route.to_owned(), animated, arguments });
    }

    /// Closes the top popup, else the top modal, else pops the current page.
    // Port: C# GoBack order
    pub fn go_back(&mut self, shell: impl Into<ControlId>, animated: bool) {
        request(self, shell.into(), Request::GoBack { animated });
    }

    /// Removes every pushed page of every tab at once; the roots show.
    // Port: React PopToRootAsync
    pub fn pop_to_root(&mut self, shell: impl Into<ControlId>) {
        request(self, shell.into(), Request::PopToRoot);
    }

    /// Removes every pushed page of the current tab.
    // Port: C# PopTabToRoot
    pub fn pop_tab_to_root(&mut self, shell: impl Into<ControlId>) {
        request(self, shell.into(), Request::PopTabToRoot);
    }

    /// Shows a tab, sliding and fading when `animate_tabs`.
    // Port: C# SkiaViewSwitcher.SelectedIndex
    pub fn select_tab(&mut self, shell: impl Into<ControlId>, index: usize) {
        request(self, shell.into(), Request::SelectTab(index));
    }

    /// Shows `content` centered above everything, over a dimmed page; it scales in from 0.5 and
    /// fades in.
    // Port: C# OpenPopupAsync
    pub fn open_popup(&mut self, shell: impl Into<ControlId>, content: impl Into<Detached>, options: PopupOptions) {
        request(self, shell.into(), Request::OpenPopup { content: content.into(), options });
    }

    /// Closes the top popup.
    // Port: C# ClosePopupAsync
    pub fn close_popup(&mut self, shell: impl Into<ControlId>, animated: bool) {
        request(self, shell.into(), Request::ClosePopup { wrapper: None, animated });
    }

    /// Closes every popup, top first, without animation.
    pub fn close_all_popups(&mut self, shell: impl Into<ControlId>) {
        request(self, shell.into(), Request::CloseAllPopups);
    }

    /// Shows `content` full screen, sliding up from the bottom over a dimmed page.
    // Port: C# PushModalAsync
    pub fn push_modal(&mut self, shell: impl Into<ControlId>, content: impl Into<Detached>, options: ModalOptions) {
        request(self, shell.into(), Request::PushModal { content: content.into(), options });
    }

    /// Closes the top modal, sliding it down.
    // Port: C# PopModalAsync
    pub fn pop_modal(&mut self, shell: impl Into<ControlId>, animated: bool) {
        request(self, shell.into(), Request::PopModal { animated });
    }

    /// A banner of markdown text at the bottom for `ms` milliseconds; it slides up and fades in,
    /// then down and out. A toast shown before goes at once.
    // Port: C# ShowToast
    pub fn show_toast(&mut self, shell: impl Into<ControlId>, text: &str, ms: impl IntoProp<f32>) {
        let d = defaults();
        let label = SkiaRichLabel::new(text)
            .text_color(d.toast_text_color)
            .font_family(d.toast_text_font)
            .font_weight(d.toast_text_font_weight)
            .font_size(d.toast_text_size)
            .margin(d.toast_text_margins)
            .fill_x();
        self.show_toast_content(shell, label, ms);
    }

    /// `show_toast` with any content.
    pub fn show_toast_content(&mut self, shell: impl Into<ControlId>, content: impl Into<Detached>, ms: impl IntoProp<f32>) {
        request(self, shell.into(), Request::ShowToast { content: content.into(), ms: ms.into_prop() });
    }

    /// Removes every toast at once.
    pub fn close_all_toasts(&mut self, shell: impl Into<ControlId>) {
        request(self, shell.into(), Request::CloseAllToasts);
    }
}

thread_local! {
    // The shell whose event handler runs (it is out of the tree meanwhile) and what was asked of
    // it from inside: carried out right after the handler.
    static FIRING: RefCell<(Option<ControlId>, Vec<Request>)> = const { RefCell::new((None, Vec::new())) };
}

fn shell(tree: &mut Tree, id: ControlId) -> Option<&mut SkiaShell> {
    part_mut(tree.node_mut(id)?.kind.as_deref_mut()?)
}

fn request(cx: &mut Cx, id: ControlId, request: Request) {
    let Some(s) = shell(cx.tree, id) else {
        FIRING.with_borrow_mut(|(firing, pending)| {
            if *firing == Some(id) {
                pending.push(request);
            }
        });
        return;
    };
    s.requests.push_back(request);
    wake(cx.tree, id);
}

fn post(cx: &mut Cx, id: ControlId, done: Done) {
    request(cx, id, Request::Done(done));
}

/// Starts the shell's frame, unless it runs.
fn wake(tree: &mut Tree, id: ControlId) {
    if let Some(s) = shell(tree, id)
        && !std::mem::replace(&mut s.ticking, true)
    {
        animators::start_frame(tree, id, tick);
    }
}

/// The shell's frame: carries out what was asked, with the app state at hand.
fn tick(id: ControlId, _time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let mut ran = false;
    for _ in 0..REQUESTS_PER_FRAME {
        let Some(request) = shell(cx.tree, id).and_then(|s| s.requests.pop_front()) else { break };
        run(cx, id, state, request);
        ran = true;
    }
    if ran {
        fire(cx, id, |s| &mut s.on_changed, |h, me, cx| h(me, state, cx));
    }
    let keep = shell(cx.tree, id).is_some_and(|s| {
        s.ticking = !s.requests.is_empty();
        s.ticking
    });
    FrameTick { keep, state_touched: ran }
}

fn run(cx: &mut Cx, id: ControlId, state: &mut dyn Any, request: Request) {
    match request {
        Request::Start => start(cx, id, state),
        Request::Shown => {
            if shell(cx.tree, id).is_some_and(|s| s.topmost.is_none()) {
                let view = topmost_view(cx.tree, id);
                send(cx, id, state, view, Life::Appearing);
                layers_changed(cx, id, state, None);
            }
        }
        Request::GoTo { route, animated, arguments } => go_to(cx, id, state, &route, animated, arguments),
        Request::GoBack { animated } => go_back(cx, id, state, animated),
        Request::PopToRoot => pop_to_root(cx, id, state, true),
        Request::PopTabToRoot => pop_to_root(cx, id, state, false),
        Request::SelectTab(index) => select_tab(cx, id, state, index),
        Request::OpenPopup { content, options } => open_popup(cx, id, state, content, options),
        Request::ClosePopup { wrapper, animated } => {
            let top = shell(cx.tree, id).and_then(|s| s.popups.last()).map(|p| p.wrapper);
            if let Some(wrapper) = wrapper.or(top) {
                close_popup(cx, id, state, wrapper, animated);
            }
        }
        Request::CloseAllPopups => {
            let count = shell(cx.tree, id).map_or(0, |s| s.popups.len());
            for i in (0..count).rev() {
                if let Some(wrapper) = shell(cx.tree, id).and_then(|s| s.popups.get(i)).map(|p| p.wrapper) {
                    close_popup(cx, id, state, wrapper, false);
                }
            }
        }
        Request::PushModal { content, options } => push_modal(cx, id, state, content, options),
        Request::PopModal { animated } => pop_modal(cx, id, state, animated),
        Request::ShowToast { content, ms } => show_toast(cx, id, state, content, ms),
        Request::CloseAllToasts => close_all_toasts(cx, id, state),
        Request::HistoryMoved { depth, hash } => history_moved(cx, id, state, depth, &hash),
        Request::Done(done) => finish(cx, id, state, done),
    }
}

// ---------------------------------------------------------------- events

/// Runs one of the shell's handlers with the shell as `me`: the shell leaves the tree meanwhile,
/// so the handler can reach the rest; what it asks of this shell is queued after it.
fn fire<H: ?Sized>(
    cx: &mut Cx,
    id: ControlId,
    slot: fn(&mut SkiaShell) -> &mut Option<Box<H>>,
    call: impl FnOnce(&mut H, Raw<'_>, &mut Cx<'_>),
) {
    let Some(mut handler) = shell(cx.tree, id).and_then(|s| slot(s).take()) else { return };
    let Some(mut node) = cx.tree.take(id) else { return };
    let outer = FIRING.with_borrow_mut(|(firing, _)| firing.replace(id));
    let mut queue = Vec::new();
    if let Some(control) = node.kind.as_deref_mut() {
        call(&mut *handler, Raw { id, control, base: &mut node.base, queue: &mut queue }, cx);
    }
    cx.tree.put_back(node);
    cx.tree.queue.append(&mut queue);
    let asked = FIRING.with_borrow_mut(|(firing, pending)| {
        *firing = outer;
        std::mem::take(pending)
    });
    if let Some(s) = shell(cx.tree, id) {
        slot(s).get_or_insert(handler);
        s.requests.extend(asked);
    }
}

/// C# NotifyAndCheckCanNavigate: false when the handler cancelled.
fn navigating(
    cx: &mut Cx,
    id: ControlId,
    state: &mut dyn Any,
    route: &str,
    source: NavigationSource,
    view: Option<ControlId>,
    previous: Option<ControlId>,
) -> bool {
    let mut e = ShellNavigatingArgs { route: route.to_owned(), source, cancel: false, view, previous };
    fire(cx, id, |s| &mut s.on_navigating, |h, me, cx| h(me, state, cx, &mut e));
    !e.cancel
}

fn navigated(cx: &mut Cx, id: ControlId, state: &mut dyn Any, route: &str, source: NavigationSource, view: Option<ControlId>) {
    if shell(cx.tree, id).is_some_and(|s| s.on_navigated.is_some()) {
        let e = ShellNavigatedArgs { route: route.to_owned(), source, view };
        fire(cx, id, |s| &mut s.on_navigated, |h, me, cx| h(me, state, cx, &e));
    }
}

/// Reports the current route when it is not the one reported last.
fn route_changed(cx: &mut Cx, id: ControlId, state: &mut dyn Any) {
    let Some(s) = shell(cx.tree, id) else { return };
    if s.route_seen.as_deref() == Some(s.route()) {
        return;
    }
    let route = s.route().to_owned();
    s.route_seen = Some(route.clone());
    fire(cx, id, |s| &mut s.on_route_changed, |h, me, cx| h(me, state, cx, &route));
}

fn current_route(tree: &mut Tree, id: ControlId) -> String {
    shell(tree, id).map_or_else(String::new, |s| s.route().to_owned())
}

// ---------------------------------------------------------------- pages

fn set_visible(tree: &mut Tree, id: ControlId, visible: bool) {
    if let Some(mut c) = tree.any_mut(id) {
        c.set_is_visible(visible);
    }
}

/// A tab's layer (the only one without tabs), with its root layer holding `content`. `tab`: the
/// room left for the tab bar and the root's background, for a shell with tabs.
fn mount_stack(cx: &mut Cx, pages: ControlId, content: Vec<Detached>, visible: bool, tab: Option<(f32, Color)>, insets: Thickness) -> Stack {
    // The root page keeps out of the safe area; the tab bar takes the bottom one when there is one.
    let bottom_inset = if tab.is_some_and(|(bar, _)| bar > 0.0) { 0.0 } else { insets.bottom };
    let mut root = SkiaLayer::new().fill().margin((insets.left, insets.top, insets.right, bottom_inset)).internal().children(content);
    if let Some((_, background)) = tab {
        root = root.background_color(background);
    }
    let root_id = root.id();
    let bottom = tab.map_or(0.0, |(bottom, _)| bottom);
    let layer = SkiaLayer::new().fill().margin((0.0, 0.0, 0.0, bottom)).is_visible(visible).internal().children(root);
    Stack { layer: cx.add_child(pages, layer), root: root_id, pages: Vec::new() }
}

/// The end value exactly at the end.
fn lerp(from: f32, to: f32, v: f32) -> f32 {
    if v == 1.0 { to } else { from + (to - from) * v }
}

/// Width of the shell in points: how far a page slides.
fn width(tree: &Tree, id: ControlId) -> f32 {
    tree.base(id).map_or(0.0, |b| b.rect.width() / b.scale.max(0.01))
}

/// Only the top page (or the root) shows; while a page slides, everything below it shows too,
/// as React.
fn show_pages(tree: &mut Tree, id: ControlId, tab: usize) {
    let Some(stack) = shell(tree, id).and_then(|s| s.stacks.get(tab)?.as_ref()) else { return };
    let moving = stack.pages.iter().any(|p| p.slide.is_some());
    let (root, count) = (stack.root, stack.pages.len());
    set_visible(tree, root, moving || count == 0);
    for i in 0..count {
        let Some(host) = shell(tree, id).and_then(|s| Some(s.stacks.get(tab)?.as_ref()?.pages.get(i)?.host)) else { break };
        set_visible(tree, host, moving || i + 1 == count);
    }
}

/// A page host slides along x (React TranslateToAsync, linear), then `done` is posted.
fn slide(cx: &mut Cx, id: ControlId, host: ControlId, from: f32, to: f32, ms: f32, done: Done) -> AnimationId {
    cx.animate(host, ms, easing::linear, move |v, cx| {
        if let Some(mut c) = cx.any_mut(host) {
            c.set_translation_x(lerp(from, to, v));
        }
        if v == 1.0 {
            post(cx, id, done);
        }
    })
}

fn start(cx: &mut Cx, id: ControlId, state: &mut dyn Any) {
    let hash = cx.location_hash().to_owned();
    if let Some(s) = shell(cx.tree, id)
        && let (Some(template), Some(bar)) = (s.tab_bar_template.clone(), s.tab_bar_id)
    {
        let info = ShellTabBarInfo { shell: id, tabs: s.tabs.clone(), selected_tab: s.selected };
        let content = template(state, &info);
        cx.add_child(bar, content);
    }
    let Some(s) = shell(cx.tree, id) else { return };
    if let (Some((route, _)), Some(root)) = (s.tabs.first(), s.stack().map(|st| st.root))
        && let Some(factory) = s.factory(route)
    {
        let content = factory(state, &Vec::new());
        cx.add_child(root, content);
    }
    // A deep link: the pages the URL hash names, built without animation (React's first effect).
    if let Some(s) = shell(cx.tree, id)
        && s.history_on
    {
        let initial = parse_hash(s, &hash);
        if !initial.is_empty() {
            s.history = vec![HistoryKind::Page; initial.len()];
            seed_history(cx, &initial, true);
            rebuild(cx, id, state, &initial);
        }
    }
    route_changed(cx, id, state);
}

/// Builds a page and puts it on top of the current tab, off screen from its first frame and then
/// sliding in from the right when `animated`. Returns its host and whether it slides.
fn push_page(
    cx: &mut Cx,
    id: ControlId,
    state: &mut dyn Any,
    name: &str,
    route: String,
    arguments: ShellArguments,
    animated: bool,
) -> Option<(ControlId, bool)> {
    let opener = cx.tree.accessibility_focused;
    let factory = shell(cx.tree, id)?.factory(name)?;
    let page = factory(state, &arguments);
    let s = shell(cx.tree, id)?;
    let (title, template) = (s.title(name), s.nav_bar_template.clone().filter(|_| s.p.show_nav_bar));
    let nav = template.map(|t| {
        let info = ShellNavBarInfo { shell: id, route: name.to_owned(), title: title.clone(), can_go_back: true, is_root: false };
        t(state, &info)
    });
    let distance = if animated { width(cx.tree, id) } else { 0.0 };
    let s = shell(cx.tree, id)?;
    let (tab, speed, insets) = (s.selected, s.p.pages_animation_speed, s.applied_insets.unwrap_or(Thickness::ZERO));
    let layer = s.stack()?.layer;
    let build = s.page_host(&title, page, nav, insets).translation_x(distance);
    let host = cx.add_child(layer, build);
    if let Some(slot) = cx.tree.children(host).first().copied()
        && let Some(s) = shell(cx.tree, id)
    {
        s.slots.push((host, slot));
    }
    send(cx, id, state, Some(host), Life::Appearing);
    let slide = (distance > 0.0).then(|| slide(cx, id, host, distance, 0.0, speed, Done::Pushed(host)));
    shell(cx.tree, id)?.stacks.get_mut(tab)?.as_mut()?.pages.push(Page { route, arguments, host, slide, popping: false, opener });
    show_pages(cx.tree, id, tab);
    Some((host, slide.is_some()))
}

fn go_to(cx: &mut Cx, id: ControlId, state: &mut dyn Any, route: &str, animated: bool, arguments: ShellArguments) {
    let Some(s) = shell(cx.tree, id) else { return };
    let (name, mut merged) = split_route(route);
    if s.factory(name).is_none() {
        panic!("DrawnUi: route '{name}' is not registered in SkiaShell routes");
    }
    for (key, value) in arguments {
        set_argument(&mut merged, key, value);
    }
    let full = build_route(name, &merged);
    let previous = s.stack().and_then(|st| st.pages.last()).map(|p| p.host);
    if !navigating(cx, id, state, &full, NavigationSource::Push, None, previous) {
        return;
    }
    let Some((host, slides)) = push_page(cx, id, state, name, full.clone(), merged, animated) else { return };
    push_history(cx, id, HistoryKind::Page);
    route_changed(cx, id, state);
    if !slides {
        layers_changed(cx, id, state, None);
        navigated(cx, id, state, &full, NavigationSource::Push, Some(host));
    }
}

fn go_back(cx: &mut Cx, id: ControlId, state: &mut dyn Any, animated: bool) {
    let Some(s) = shell(cx.tree, id) else { return };
    if let Some(top) = s.popups.last() {
        let wrapper = top.wrapper;
        return close_popup(cx, id, state, wrapper, animated);
    }
    if !s.modals.is_empty() {
        return pop_modal(cx, id, state, animated);
    }
    if !s.stack().is_some_and(|st| st.pages.iter().any(|p| !p.popping)) || back_through_history(cx, id, HistoryKind::Page) {
        return;
    }
    pop_page(cx, id, state, animated);
}

/// The page below page `i` of a stack: its route and host; "" and none for the root.
fn below(stack: &Stack, i: usize) -> (String, Option<ControlId>) {
    match i.checked_sub(1).and_then(|b| stack.pages.get(b)) {
        Some(p) => (p.route.clone(), Some(p.host)),
        None => (String::new(), None),
    }
}

/// Pops the current page; false when Navigating cancelled it (React popPage). Nothing to pop
/// counts as done.
fn pop_page(cx: &mut Cx, id: ControlId, state: &mut dyn Any, animated: bool) -> bool {
    let Some(s) = shell(cx.tree, id) else { return true };
    let (tab, speed) = (s.selected, s.p.pages_animation_speed);
    let Some(stack) = s.stack() else { return true };
    // A page already sliding out is on its way: the one below it goes next.
    let Some(i) = stack.pages.iter().rposition(|p| !p.popping) else { return true };
    let (host, opener, (below_route, below_host)) = (stack.pages[i].host, stack.pages[i].opener, below(stack, i));
    if !navigating(cx, id, state, &below_route, NavigationSource::Pop, Some(host), Some(host)) {
        return false;
    }
    // The keyboard was on the page (or nowhere): it goes back to the control that opened it, as a
    // popup window returns it. A focus the app asked for wins.
    let tree = &*cx.tree;
    let on_page = tree.accessibility_focused.is_none_or(|f| std::iter::successors(Some(f), |c| tree.parent(*c)).any(|c| c == host));
    if let Some(opener) = opener.filter(|_| on_page && tree.accessibility_focus_request.is_none()) {
        cx.tree.accessibility_focus_request = Some((Some(opener), cx.tree.time_ms + 3000.0));
        cx.tree.needs_frame = true;
    }
    send(cx, id, state, Some(host), Life::Disappearing);
    let distance = if animated { width(cx.tree, id) } else { 0.0 };
    let from = cx.base(host).map_or(0.0, |b| b.p.translation_x);
    let Some(page) = shell(cx.tree, id).and_then(|s| s.stacks.get_mut(tab)?.as_mut()?.pages.iter_mut().find(|p| p.host == host)) else {
        return true;
    };
    // A page still sliding in turns back from where it is.
    let running = page.slide.take();
    if let Some(running) = running {
        cx.stop_animation(running);
    }
    if distance > 0.0 {
        let slide = slide(cx, id, host, from, distance, speed, Done::Popped(host));
        if let Some(page) = shell(cx.tree, id).and_then(|s| s.stacks.get_mut(tab)?.as_mut()?.pages.iter_mut().find(|p| p.host == host)) {
            (page.slide, page.popping) = (Some(slide), true);
        }
        show_pages(cx.tree, id, tab);
        return true;
    }
    if let Some(stack) = shell(cx.tree, id).and_then(|s| s.stacks.get_mut(tab)?.as_mut()) {
        stack.pages.retain(|p| p.host != host);
    }
    layers_changed(cx, id, state, Some(host));
    discard(cx, id, state, host);
    show_pages(cx.tree, id, tab);
    route_changed(cx, id, state);
    navigated(cx, id, state, &below_route, NavigationSource::Pop, below_host);
    true
}


/// Reports a lifecycle step to a view the shell shows: the handler of every control in it that has
/// one (the view the app pushed sits inside the shell's wrapper). A panic is logged.
fn send(cx: &mut Cx, id: ControlId, state: &mut dyn Any, root: Option<ControlId>, kind: Life) {
    let Some(root) = root else { return };
    // Only the view the app gave: the children of the shell's slot around it, never deeper (a
    // shell nested in a page keeps its own lifecycle).
    let Some(s) = shell(cx.tree, id) else { return };
    let slot = s.slots.iter().find(|(r, _)| *r == root).map_or(root, |(_, slot)| *slot);
    let has = |cx: &Cx, id| cx.tree.node(id).is_some_and(|n| n.handlers.input.as_ref().is_some_and(|h| h.life[kind as usize].is_some()));
    let ids: Vec<ControlId> = cx.tree.children(slot).iter().copied().filter(|c| has(cx, *c)).collect();
    for id in ids {
        let Some(mut node) = cx.tree.take(id) else { continue };
        if let Some(control) = node.kind.as_deref_mut()
            && let Some(handler) = node.handlers.input.as_deref_mut().and_then(|h| h.life[kind as usize].as_mut())
        {
            let mut queue = Vec::new();
            let raw = crate::tree::Raw { id, control, base: &mut node.base, queue: &mut queue };
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(raw, &mut *state, &mut Cx { tree: &mut *cx.tree })));
            if ran.is_err() {
                eprintln!("drawnui: {kind:?} handler panicked; navigation goes on");
            }
            cx.tree.queue.append(&mut queue);
        }
        cx.tree.put_back(node);
    }
}

/// Takes a view out of the shell for good: `on_removed`, then the view is freed.
fn discard(cx: &mut Cx, id: ControlId, state: &mut dyn Any, root: ControlId) {
    send(cx, id, state, Some(root), Life::Removed);
    if let Some(s) = shell(cx.tree, id) {
        s.slots.retain(|(r, _)| *r != root);
    }
    cx.remove(root);
}

/// The view the user looks at: the top popup, else the top modal, else the selected tab's top page
/// or root (C# GetTopmostView).
fn topmost_view(tree: &mut Tree, id: ControlId) -> Option<ControlId> {
    let s = shell(tree, id)?;
    if let Some(p) = s.popups.last() {
        return Some(p.wrapper);
    }
    if let Some(m) = s.modals.last() {
        return Some(m.wrapper);
    }
    let stack = s.stack()?;
    Some(stack.pages.last().map_or(stack.root, |p| p.host))
}

/// C# OnLayersChanged: the view that stopped being topmost gets Disappeared, the new topmost one
/// Appeared; a removed view that was not topmost still gets its Disappeared. Runs before the
/// removed view is freed.
fn layers_changed(cx: &mut Cx, id: ControlId, state: &mut dyn Any, mut disappeared: Option<ControlId>) {
    let Some(s) = shell(cx.tree, id) else { return };
    if s.hold_layers {
        if s.topmost == disappeared {
            s.topmost = None;
        }
        send(cx, id, state, disappeared, Life::Disappeared);
        return;
    }
    let old = s.topmost;
    let new = topmost_view(cx.tree, id);
    if old != new {
        if old == disappeared {
            disappeared = None;
        }
        if let Some(s) = shell(cx.tree, id) {
            s.topmost = new;
        }
        send(cx, id, state, old, Life::Disappeared);
        send(cx, id, state, new, Life::Appeared);
    }
    send(cx, id, state, disappeared, Life::Disappeared);
}

/// A popup or modal starts to leave: OnDisappearing, once.
fn overlay_disappearing(cx: &mut Cx, id: ControlId, state: &mut dyn Any, wrapper: ControlId) {
    let Some(s) = shell(cx.tree, id) else { return };
    let Some(o) = s.popups.iter_mut().chain(s.modals.iter_mut()).chain(s.leaving.iter_mut()).find(|o| o.wrapper == wrapper) else { return };
    if !std::mem::replace(&mut o.disappearing, true) {
        send(cx, id, state, Some(wrapper), Life::Disappearing);
    }
}

fn pop_to_root(cx: &mut Cx, id: ControlId, state: &mut dyn Any, every_tab: bool) {
    let Some(s) = shell(cx.tree, id) else { return };
    if every_tab && s.history_on {
        // React PopToRootAsync: the page entries leave the history, the URL loses its hash.
        let pages = s.history.iter().filter(|k| **k == HistoryKind::Page).count();
        s.history.retain(|k| *k != HistoryKind::Page);
        let depth = s.history.len() as u32;
        if pages > 0 {
            cx.history(HistoryOp::Replace { depth, hash: Some(String::new()) });
        }
    }
    let Some(s) = shell(cx.tree, id) else { return };
    let tabs = if every_tab { 0..s.stacks.len() } else { s.selected..s.selected + 1 };
    s.hold_layers = every_tab;
    for tab in tabs {
        clear_stack(cx, id, state, tab);
    }
    if let Some(s) = shell(cx.tree, id) {
        s.hold_layers = false;
    }
    layers_changed(cx, id, state, None);
    route_changed(cx, id, state);
}

/// Removes every pushed page of a tab at once, top first, each as a pop without animation.
fn clear_stack(cx: &mut Cx, id: ControlId, state: &mut dyn Any, tab: usize) {
    // The covered pages leave held: only the last pop reports (C# PopTabToRootAsync).
    let outer = shell(cx.tree, id).is_some_and(|s| s.hold_layers);
    while let Some(page) = shell(cx.tree, id).and_then(|s| s.stacks.get_mut(tab)?.as_mut()?.pages.pop()) {
        if !outer && let Some(s) = shell(cx.tree, id) {
            s.hold_layers = s.stacks.get(tab).and_then(|st| st.as_ref()).is_some_and(|st| !st.pages.is_empty());
        }
        if let Some(slide) = page.slide {
            cx.stop_animation(slide);
        }
        send(cx, id, state, Some(page.host), Life::Disappearing);
        layers_changed(cx, id, state, Some(page.host));
        discard(cx, id, state, page.host);
    }
    if !outer && let Some(s) = shell(cx.tree, id) {
        s.hold_layers = false;
    }
    show_pages(cx.tree, id, tab);
}

/// The current tab's stack becomes `routes`, built without animation or events (React sets the
/// stack from the URL hash).
fn rebuild(cx: &mut Cx, id: ControlId, state: &mut dyn Any, routes: &[String]) {
    let Some(s) = shell(cx.tree, id) else { return };
    let tab = s.selected;
    s.hold_layers = true;
    clear_stack(cx, id, state, tab);
    for route in routes {
        let (name, arguments) = split_route(route);
        push_page(cx, id, state, name, route.clone(), arguments, false);
    }
    if let Some(s) = shell(cx.tree, id) {
        s.hold_layers = false;
    }
    layers_changed(cx, id, state, None);
    route_changed(cx, id, state);
}

// ---------------------------------------------------------------- browser history

/// What an entry of the browser's history stands for (React HistoryKind).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HistoryKind {
    Page,
    Popup,
    Modal,
}

/// The URL hash of a page stack (React hashFor): `#/a/b%3Fid%3D7`; "" for none, which leaves
/// the URL without a hash.
fn hash_for<'a>(routes: impl Iterator<Item = &'a str>) -> String {
    let mut hash = String::new();
    for route in routes {
        hash.push_str(if hash.is_empty() { "#/" } else { "/" });
        encode(&mut hash, route, false);
    }
    hash
}

/// The registered routes a URL hash names (React parseHash).
fn parse_hash(s: &SkiaShell, hash: &str) -> Vec<String> {
    let path = hash.strip_prefix('#').map_or(hash, |h| h.strip_prefix('/').unwrap_or(h));
    let routes = path.split('/').filter(|r| !r.is_empty()).map(|r| decode(r, false));
    routes.filter(|r| s.factory(split_route(r).0).is_some()).collect()
}

/// Records an entry in the browser's history (React pushHistory): a page with the hash of the
/// stack, a popup or a modal keeping the URL.
fn push_history(cx: &mut Cx, id: ControlId, kind: HistoryKind) {
    let Some(s) = shell(cx.tree, id).filter(|s| s.history_on) else { return };
    s.history.push(kind);
    let depth = s.history.len() as u32;
    let hash = (kind == HistoryKind::Page).then(|| hash_for(s.navigation_stack()));
    cx.history(HistoryOp::Push { depth, hash });
}

/// Something that has the last entry of the history closes through `history.back()`, so the URL
/// stays in step; the browser's answer (`on_history`) closes it (React backThroughHistory).
fn back_through_history(cx: &mut Cx, id: ControlId, kind: HistoryKind) -> bool {
    if !shell(cx.tree, id).is_some_and(|s| s.history_on && s.history.last() == Some(&kind)) {
        return false;
    }
    cx.history(HistoryOp::Back);
    true
}

/// The browser moved in its history (React onPop). Back: the entries above the one it is at are
/// unwound, top first, as GoBack would; one Navigating cancels gets its entry back. Forward, or
/// another hash at the same depth (a link, a typed hash): the stack is rebuilt from the hash
/// without animation; overlays are not restored.
fn history_moved(cx: &mut Cx, id: ControlId, state: &mut dyn Any, depth: u32, hash: &str) {
    let Some(s) = shell(cx.tree, id) else { return };
    let count = s.history.len() as u32;
    // An entry of ours shows the stack it was pushed with. A hash typed into the address bar or a
    // plain `#/route` link makes a new entry without our depth (the host reports 0): that is a
    // move to its hash, not a Back to the root (React reads it as a Back).
    let target = parse_hash(s, hash);
    let pages = s.history.iter().take(depth as usize).filter(|k| **k == HistoryKind::Page).count();
    let ours = target.iter().map(String::as_str).eq(s.navigation_stack().take(pages));
    if depth < count && ours {
        while let Some(kind) = shell(cx.tree, id).filter(|s| s.history.len() as u32 > depth).and_then(|s| s.history.pop()) {
            let done = match kind {
                HistoryKind::Popup => match shell(cx.tree, id).and_then(|s| s.popups.last_mut()) {
                    Some(top) => {
                        top.history = false;
                        let wrapper = top.wrapper;
                        let done = close_popup_now(cx, id, state, wrapper, true);
                        set_overlay_history(cx.tree, id, wrapper, !done);
                        done
                    }
                    None => true,
                },
                // The Back a modal asked for when it left the stack: nothing more to pop.
                HistoryKind::Modal if shell(cx.tree, id).is_some_and(|s| s.leaving_backs > 0) => {
                    if let Some(s) = shell(cx.tree, id) {
                        s.leaving_backs -= 1;
                    }
                    true
                }
                HistoryKind::Modal => match shell(cx.tree, id).and_then(|s| s.modals.last_mut()) {
                    Some(top) => {
                        top.history = false;
                        let wrapper = top.wrapper;
                        let done = pop_modal_now(cx, id, state, true);
                        set_overlay_history(cx.tree, id, wrapper, !done);
                        done
                    }
                    None => true,
                },
                HistoryKind::Page => pop_page(cx, id, state, true),
            };
            if !done {
                // Navigating cancelled it: the browser gets its entry back.
                if let Some(s) = shell(cx.tree, id) {
                    s.history.push(kind);
                    let depth = s.history.len() as u32;
                    let hash = (kind == HistoryKind::Page).then(|| hash_for(s.navigation_stack()));
                    cx.history(HistoryOp::Push { depth, hash });
                }
                break;
            }
        }
        return;
    }
    if depth == count && target.iter().map(String::as_str).eq(s.navigation_stack()) {
        return;
    }
    s.history = vec![HistoryKind::Page; target.len()];
    if depth == 0 {
        // A new entry the browser made for a typed hash or a link: it becomes the first page, and
        // every page above it gets an entry of its own, so Back walks down one page at a time.
        seed_history(cx, &target, false);
    } else {
        // An entry of ours (Forward): the browser already has the ones below it.
        cx.history(HistoryOp::Replace { depth: target.len() as u32, hash: Some(hash_for(target.iter().map(String::as_str))) });
    }
    rebuild(cx, id, state, &target);
}

/// Browser entries for a stack the shell builds at once, one per page, so every page it counts
/// has an entry under it. `root`: the current entry becomes the root (no hash) and every page is
/// pushed (a deep link in a new tab, where Back must reach the root); else the current entry
/// becomes the first page.
fn seed_history(cx: &mut Cx, routes: &[String], root: bool) {
    let hash = |n: usize| hash_for(routes[..n].iter().map(String::as_str));
    let first = if root {
        cx.history(HistoryOp::Replace { depth: 0, hash: Some(String::new()) });
        1
    } else if routes.is_empty() {
        cx.history(HistoryOp::Replace { depth: 0, hash: Some(String::new()) });
        return;
    } else {
        cx.history(HistoryOp::Replace { depth: 1, hash: Some(hash(1)) });
        2
    };
    for n in first..=routes.len() {
        cx.history(HistoryOp::Push { depth: n as u32, hash: Some(hash(n)) });
    }
}

fn set_overlay_history(tree: &mut Tree, id: ControlId, wrapper: ControlId, history: bool) {
    let Some(s) = shell(tree, id) else { return };
    if let Some(o) = s.popups.iter_mut().chain(s.modals.iter_mut()).find(|o| o.wrapper == wrapper) {
        o.history = history;
    }
}

// ---------------------------------------------------------------- tabs

fn select_tab(cx: &mut Cx, id: ControlId, state: &mut dyn Any, index: usize) {
    let Some(s) = shell(cx.tree, id) else { return };
    let (count, from) = (s.tabs.len(), s.selected);
    if count == 0 {
        return;
    }
    // A switch still running ends here.
    if let Some((animation, left)) = s.tab_switch.take() {
        cx.stop_animation(animation);
        end_tab_switch(cx.tree, id, left);
    }
    let to = index.min(count - 1);
    if to == from {
        return;
    }
    // A tab gets its layer and its root when it is first shown.
    let Some(s) = shell(cx.tree, id) else { return };
    let Some(pages) = s.parts.map(|p| p.pages) else { return };
    if s.stacks[to].is_none() {
        let insets = s.applied_insets.unwrap_or(Thickness::ZERO);
        let look = s.tab_look(insets);
        let stack = mount_stack(cx, pages, Vec::new(), false, look, insets);
        let root = stack.root;
        let Some(s) = shell(cx.tree, id) else { return };
        s.stacks[to] = Some(stack);
        if let Some(factory) = s.factory(&s.tabs[to].0.clone()) {
            let content = factory(state, &Vec::new());
            cx.add_child(root, content);
        }
    }
    let leaving = topmost_view(cx.tree, id);
    send(cx, id, state, leaving, Life::Disappearing);
    let Some(s) = shell(cx.tree, id) else { return };
    s.selected = to;
    let coming = topmost_view(cx.tree, id);
    send(cx, id, state, coming, Life::Appearing);
    let Some(s) = shell(cx.tree, id) else { return };
    let (animate, ms) = (s.p.animate_tabs, s.p.tabs_animation_speed);
    let (Some(old), Some(new)) = (s.stacks[from].as_ref().map(|st| st.layer), s.stacks[to].as_ref().map(|st| st.layer)) else {
        return;
    };
    paint_tab_bar(cx.tree, id);
    set_visible(cx.tree, new, true);
    let distance = width(cx.tree, id);
    if !animate || distance <= 0.0 {
        set_visible(cx.tree, old, false);
        layers_changed(cx, id, state, None);
    } else {
        // C# SelectRightTab / SelectLeftTab: the new root comes from 0.75 of the width, fading in,
        // over the old one, which goes out the other way.
        bring_to_front(cx.tree, pages, new);
        let dir = if to > from { 1.0 } else { -1.0 };
        let (enter, leave) = (dir * 0.75 * distance, -dir * distance);
        if let Some(mut c) = cx.any_mut(new) {
            c.set_translation_x(enter);
            c.set_opacity(0.001);
        }
        let animation = cx.animate(new, ms, easing::linear, move |p, cx| {
            let v = if p == 1.0 { 1.0 } else { tabs_easing(p) };
            if let Some(mut c) = cx.any_mut(new) {
                c.set_translation_x(lerp(enter, 0.0, v));
                c.set_opacity(lerp(0.001, 1.0, p));
            }
            if let Some(mut c) = cx.any_mut(old) {
                c.set_translation_x(lerp(0.0, leave, v));
            }
            if p == 1.0 {
                post(cx, id, Done::TabShown(from));
            }
        });
        if let Some(s) = shell(cx.tree, id) {
            s.tab_switch = Some((animation, from));
        }
    }
    fire(cx, id, |s| &mut s.on_tab_selected, |h, me, cx| h(me, state, cx, to));
    route_changed(cx, id, state);
}

/// Moves a child to the end of its parent's children: it paints over its siblings and takes
/// gestures first, without a z-index (which would sort a copy of the children every frame).
fn bring_to_front(tree: &mut Tree, parent: ControlId, child: ControlId) {
    let Some(node) = tree.node_mut(parent) else { return };
    if let Some(i) = node.children.iter().position(|c| *c == child) {
        let id = node.children.remove(i);
        node.children.push(id);
        tree.invalidate(parent, crate::types::Dirty::DRAW);
    }
}

/// The tab that left an animated switch: hidden, and ready to come back untransformed.
fn end_tab_switch(tree: &mut Tree, id: ControlId, left: usize) {
    let Some(s) = shell(tree, id) else { return };
    if left == s.selected {
        return;
    }
    let Some(layer) = s.stacks.get(left).and_then(|st| st.as_ref()).map(|st| st.layer) else { return };
    if let Some(mut c) = tree.any_mut(layer) {
        c.set_is_visible(false);
        c.set_translation_x(0.0);
        c.set_opacity(1.0);
    }
}

/// The selected tab's caption bold and accented, its indicator shown.
fn paint_tab_bar(tree: &mut Tree, id: ControlId) {
    let Some(s) = shell(tree, id) else { return };
    let (selected, count) = (s.selected, s.tab_bar.len());
    for i in 0..count {
        let Some((button, indicator)) = shell(tree, id).map(|s| s.tab_bar[i]) else { return };
        let on = i == selected;
        if let Some(mut b) = tree.get_mut(button) {
            b.set_font_family(if on { "FontTextBold" } else { "" });
            let d = defaults();
            b.set_text_color(if on { d.tab_selected_color } else { d.tab_color });
        }
        set_visible(tree, indicator, on);
    }
}

// ---------------------------------------------------------------- popups

fn open_popup(cx: &mut Cx, id: ControlId, state: &mut dyn Any, content: Detached, o: PopupOptions) {
    let route = current_route(cx.tree, id);
    if !navigating(cx, id, state, &route, NavigationSource::Push, None, None) {
        return;
    }
    let Some(layer) = shell(cx.tree, id).and_then(|s| s.parts).map(|p| p.popups) else { return };
    let inner = SkiaLayer::new().center().scale(if o.animated { 0.5 } else { 1.0 }).internal().children(content);
    let content = inner.id();
    let wrapper = PopupWrapper { layout: SkiaLayout::default(), content, outside: false };
    // Screen readers and Tab keep to the popup while it shows (drawnui-cross 6av).
    let mut wrapper = Build::new(wrapper).fill().block_gestures_below(true).opacity(if o.animated { 0.1 } else { 1.0 }).internal().accessibility_modal(true);
    if o.show_overlay {
        let dim = o.background_color.unwrap_or_else(|| defaults().popup_background_color);
        wrapper.push_child(backdrop(dim).internal_tree());
    }
    wrapper.push_child(inner);
    let close = o.close_when_background_tapped;
    wrapper.handlers.tapped = Some(Box::new(move |me, _, cx| {
        let me = me.typed::<PopupWrapper>();
        if close && me.outside {
            let wrapper = me.id();
            request(cx, id, Request::ClosePopup { wrapper: Some(wrapper), animated: o.animated });
        }
    }));
    let wrapper = cx.add_child(layer, wrapper);
    if let Some(s) = shell(cx.tree, id) {
        s.slots.push((wrapper, content));
    }
    send(cx, id, state, Some(wrapper), Life::Appearing);
    let animation = o.animated.then(|| {
        cx.animate(wrapper, defaults().popups_animation_speed, easing::linear, move |v, cx| {
            if let Some(mut c) = cx.any_mut(wrapper) {
                c.set_opacity(lerp(0.1, 1.0, v));
            }
            if let Some(mut c) = cx.any_mut(content) {
                c.set_scale_x(lerp(0.5, 1.0, v));
                c.set_scale_y(lerp(0.5, 1.0, v));
            }
            if v == 1.0 {
                post(cx, id, Done::PopupOpened(wrapper));
            }
        })
    });
    if let Some(s) = shell(cx.tree, id) {
        let history = s.history_on;
        s.popups.push(Overlay { wrapper, content, animation, closing: false, animated: o.animated, history, disappearing: false });
    }
    push_history(cx, id, HistoryKind::Popup);
    if animation.is_none() {
        layers_changed(cx, id, state, None);
        navigated(cx, id, state, &route, NavigationSource::Push, Some(content));
    }
}

/// Closes a popup; with an entry in the browser's history, through `history.back()` (React closePopup).
fn close_popup(cx: &mut Cx, id: ControlId, state: &mut dyn Any, wrapper: ControlId, animated: bool) {
    let Some(p) = shell(cx.tree, id).and_then(|s| s.popups.iter().find(|p| p.wrapper == wrapper)) else { return };
    if p.closing {
        return;
    }
    if p.history && back_through_history(cx, id, HistoryKind::Popup) {
        set_overlay_history(cx.tree, id, wrapper, false);
        return;
    }
    close_popup_now(cx, id, state, wrapper, animated);
}

/// Closes a popup at once; false when Navigating cancelled (React closePopupNow).
fn close_popup_now(cx: &mut Cx, id: ControlId, state: &mut dyn Any, wrapper: ControlId, animated: bool) -> bool {
    let Some(p) = shell(cx.tree, id).and_then(|s| s.popups.iter().find(|p| p.wrapper == wrapper)) else { return true };
    if p.closing {
        return true;
    }
    let (content, own) = (p.content, p.animated);
    let route = current_route(cx.tree, id);
    if !navigating(cx, id, state, &route, NavigationSource::Pop, Some(content), Some(content)) {
        return false;
    }
    overlay_disappearing(cx, id, state, wrapper);
    let Some(p) = shell(cx.tree, id).and_then(|s| s.popups.iter_mut().find(|p| p.wrapper == wrapper)) else { return true };
    p.closing = true;
    let opening = p.animation.take();
    if let Some(opening) = opening {
        cx.stop_animation(opening);
    }
    if animated && own {
        let opacity = cx.base(wrapper).map_or(1.0, |b| b.p.opacity);
        let scale = cx.base(content).map_or(1.0, |b| b.p.scale_x);
        let animation = cx.animate(wrapper, defaults().popups_animation_speed, easing::linear, move |v, cx| {
            if let Some(mut c) = cx.any_mut(wrapper) {
                c.set_opacity(lerp(opacity, 0.0, v));
            }
            if let Some(mut c) = cx.any_mut(content) {
                c.set_scale_x(lerp(scale, 0.0, v));
                c.set_scale_y(lerp(scale, 0.0, v));
            }
            if v == 1.0 {
                post(cx, id, Done::PopupClosed(wrapper));
            }
        });
        if let Some(p) = shell(cx.tree, id).and_then(|s| s.popups.iter_mut().find(|p| p.wrapper == wrapper)) {
            p.animation = Some(animation);
        }
        return true;
    }
    remove_overlay(cx, id, state, wrapper);
    navigated(cx, id, state, &route, NavigationSource::Pop, None);
    true
}

/// The blurred, dimmed page behind a popup or a modal.
fn backdrop(color: Color) -> Build<SkiaBackdrop> {
    SkiaBackdrop::new().blur(defaults().popups_background_blur).background_color(color).input_transparent(true)
}

/// Removes a popup, modal or toast and forgets it.
fn remove_overlay(cx: &mut Cx, id: ControlId, state: &mut dyn Any, wrapper: ControlId) {
    let toast = shell(cx.tree, id).is_some_and(|s| s.toasts.iter().any(|t| t.wrapper == wrapper));
    if !toast {
        // Closed without a closing start (a modal popped without animation): OnDisappearing now.
        overlay_disappearing(cx, id, state, wrapper);
    }
    if let Some(s) = shell(cx.tree, id) {
        for list in [&mut s.popups, &mut s.modals, &mut s.leaving, &mut s.toasts] {
            list.retain(|o| o.wrapper != wrapper);
        }
    }
    if !toast {
        layers_changed(cx, id, state, Some(wrapper));
    }
    discard(cx, id, state, wrapper);
}

// ---------------------------------------------------------------- modals

fn push_modal(cx: &mut Cx, id: ControlId, state: &mut dyn Any, content: Detached, o: ModalOptions) {
    let route = current_route(cx.tree, id);
    if !navigating(cx, id, state, &route, NavigationSource::Push, None, None) {
        return;
    }
    let Some(layer) = shell(cx.tree, id).and_then(|s| s.parts).map(|p| p.modals) else { return };
    // React: a full-screen SkiaDrawer from the bottom, closed until it was laid out, then opened.
    let mut drawer = SkiaDrawer::new()
        .direction(DrawerDirection::FromBottom)
        .header_size(0)
        .fill()
        .responds_to_gestures(o.use_gestures)
        .animated(o.animated)
        .bounces(false)
        .block_gestures_below(true)
        .internal()
        .children(content);
    let dim = o.freeze_background.then(|| backdrop(defaults().popup_background_color).internal_tree());
    // Screen readers and Tab keep to the modal while it shows (drawnui-cross 6av).
    let wrapper = SkiaLayer::new().fill().block_gestures_below(true).internal().accessibility_modal(true);
    let (wrapper_id, drawer_id) = (wrapper.id(), drawer.id());
    let d = drawer.control_mut();
    d.on_state_transition_complete = Some(Box::new(move |_, _, cx, open| {
        post(cx, id, if open { Done::ModalOpened(wrapper_id) } else { Done::ModalClosed(wrapper_id) })
    }));
    d.on_closing_started = Some(Box::new(move |_, _, cx, _| post(cx, id, Done::ModalClosing(wrapper_id))));
    if !o.animated {
        d.on_is_open_changed = Some(Box::new(move |_, _, cx, open| {
            if !open {
                post(cx, id, Done::ModalClosed(wrapper_id));
            }
        }));
    }
    let wrapper = cx.add_child(layer, wrapper.children((dim, drawer)));
    if let Some(s) = shell(cx.tree, id) {
        s.slots.push((wrapper, drawer_id));
    }
    send(cx, id, state, Some(wrapper), Life::Appearing);
    // Opened on the next frame, once it knows its travel; until Navigated it stands for "opening".
    let animated = o.animated;
    let opener = cx.start_animator(drawer_id, ValueAnimator::new(0.0, 1.0, 0.0, easing::linear), move |_, cx| {
        if let Some(mut drawer) = cx.tree.find_mut::<SkiaDrawer>(drawer_id) {
            drawer.set_is_open(true);
        }
        if !animated {
            post(cx, id, Done::ModalOpened(wrapper));
        }
    });
    if let Some(s) = shell(cx.tree, id) {
        let history = s.history_on;
        s.modals.push(Overlay { wrapper, content: drawer_id, animation: Some(opener), closing: false, animated, history, disappearing: false });
    }
    push_history(cx, id, HistoryKind::Modal);
}

/// Closes the top modal; with an entry in the browser's history, through `history.back()` (React
/// PopModalAsync).
fn pop_modal(cx: &mut Cx, id: ControlId, state: &mut dyn Any, animated: bool) {
    let Some(top) = shell(cx.tree, id).and_then(|s| s.modals.last()) else { return };
    if top.closing {
        return;
    }
    let wrapper = top.wrapper;
    if top.history && back_through_history(cx, id, HistoryKind::Modal) {
        set_overlay_history(cx.tree, id, wrapper, false);
        return;
    }
    pop_modal_now(cx, id, state, animated);
}

/// Closes the top modal: its drawer slides down, then it goes; false when Navigating cancelled
/// (React popModalNow).
fn pop_modal_now(cx: &mut Cx, id: ControlId, state: &mut dyn Any, animated: bool) -> bool {
    let Some(top) = shell(cx.tree, id).and_then(|s| s.modals.last()) else { return true };
    if top.closing {
        return true;
    }
    let (wrapper, drawer) = (top.wrapper, top.content);
    let route = current_route(cx.tree, id);
    if !navigating(cx, id, state, &route, NavigationSource::Pop, Some(drawer), Some(drawer)) {
        return false;
    }
    let Some(m) = shell(cx.tree, id).and_then(|s| s.modals.iter_mut().find(|m| m.wrapper == wrapper)) else { return true };
    m.closing = true;
    let opener = m.animation.take();
    if let Some(opener) = opener {
        cx.stop_animation(opener);
    }
    if let Some(mut d) = cx.tree.find_mut::<SkiaDrawer>(drawer)
        && d.is_open()
        && animated
    {
        // It rests closed: `on_state_transition_complete` ends the pop.
        d.set_animated(true);
        d.set_is_open(false);
        return true;
    }
    remove_overlay(cx, id, state, wrapper);
    navigated(cx, id, state, &route, NavigationSource::Pop, None);
    true
}

/// A modal's drawer started closing, whatever started it (PopModal, a swipe released, is_open =
/// false): it leaves the stack now (C# LeaveModalStack): Navigated Pop, the count drops, its drawer
/// takes no more pans and Tab is no longer kept inside it; a swipe with a browser history entry
/// goes back through the history. Its view goes when the slide ends (`modal_closed`).
fn modal_closing(cx: &mut Cx, id: ControlId, state: &mut dyn Any, wrapper: ControlId) {
    let Some(s) = shell(cx.tree, id) else { return };
    if !s.modals.iter().any(|m| m.wrapper == wrapper) {
        return;
    }
    overlay_disappearing(cx, id, state, wrapper);
    let Some(s) = shell(cx.tree, id) else { return };
    let Some(index) = s.modals.iter().position(|m| m.wrapper == wrapper) else { return };
    let m = s.modals.remove(index);
    let (by_code, history, drawer) = (m.closing, m.history, m.content);
    s.leaving.push(Overlay { closing: true, history: false, ..m });
    if !by_code && history && s.history_on && s.history.last() == Some(&HistoryKind::Modal) {
        s.leaving_backs += 1;
        cx.history(HistoryOp::Back);
    }
    if let Some(mut d) = cx.tree.find_mut::<SkiaDrawer>(drawer) {
        d.set_responds_to_gestures(false);
    }
    if let Some(mut w) = cx.any_mut(wrapper) {
        w.set_accessibility_modal(false);
    }
    let route = current_route(cx.tree, id);
    navigated(cx, id, state, &route, NavigationSource::Pop, None);
}

/// The drawer of a modal came to rest closed: the end of a pop, or the user dragged it down
/// (React userClosed: through the history when it has an entry, else it just goes, no events).
fn modal_closed(cx: &mut Cx, id: ControlId, state: &mut dyn Any, wrapper: ControlId) {
    // It left the stack when it started closing: only its view goes now.
    if shell(cx.tree, id).is_some_and(|s| s.leaving.iter().any(|m| m.wrapper == wrapper)) {
        remove_overlay(cx, id, state, wrapper);
        return;
    }
    let Some(m) = shell(cx.tree, id).and_then(|s| s.modals.iter_mut().find(|m| m.wrapper == wrapper)) else { return };
    if m.closing {
        remove_overlay(cx, id, state, wrapper);
        let route = current_route(cx.tree, id);
        navigated(cx, id, state, &route, NavigationSource::Pop, None);
        return;
    }
    if m.history && back_through_history(cx, id, HistoryKind::Modal) {
        set_overlay_history(cx.tree, id, wrapper, false);
        return;
    }
    remove_overlay(cx, id, state, wrapper);
}

// ---------------------------------------------------------------- toasts

fn show_toast(cx: &mut Cx, id: ControlId, state: &mut dyn Any, content: Detached, ms: f32) {
    close_all_toasts(cx, id, state);
    let Some(layer) = shell(cx.tree, id).and_then(|s| s.parts).map(|p| p.toasts) else { return };
    let toast = SkiaLayer::new()
        .vertical_options(LayoutOptions::End)
        .background_color(defaults().toast_background_color)
        .block_gestures_below(true)
        .use_cache(CacheType::Operations)
        .opacity(0)
        .internal()
        .children(SkiaLayer::new().internal().children(content));
    let toast = cx.add_child(layer, toast);
    if let Some(slot) = cx.tree.children(toast).first().copied()
        && let Some(s) = shell(cx.tree, id)
    {
        s.slots.push((toast, slot));
    }
    // Up from its own height and in, once laid out: the first tick comes after the frame that measured it.
    let animation = cx.animate(toast, TOAST_IN_MS, easing::linear, move |v, cx| {
        let height = cx.base(toast).map_or(0.0, |b| b.rect.height() / b.scale.max(0.01));
        if let Some(mut c) = cx.any_mut(toast) {
            c.set_translation_y(lerp(height, 0.0, v));
            c.set_opacity(v);
        }
    });
    // The timer: no frames while it waits.
    cx.start_animator(toast, ValueAnimator::new(0.0, 1.0, 0.0, easing::linear).delay(ms), move |_, cx| {
        post(cx, id, Done::ToastDue(toast))
    });
    if let Some(s) = shell(cx.tree, id) {
        s.toasts.push(Overlay { wrapper: toast, content: toast, animation: Some(animation), closing: false, animated: true, history: false, disappearing: false });
    }
}

fn close_toast(cx: &mut Cx, id: ControlId, toast: ControlId) {
    let Some(t) = shell(cx.tree, id).and_then(|s| s.toasts.iter_mut().find(|t| t.wrapper == toast)) else { return };
    if std::mem::replace(&mut t.closing, true) {
        return;
    }
    let showing = t.animation.take();
    if let Some(showing) = showing {
        cx.stop_animation(showing);
    }
    let (from_y, from_opacity) = cx.base(toast).map_or((0.0, 1.0), |b| (b.p.translation_y, b.p.opacity));
    cx.animate(toast, TOAST_OUT_MS, easing::linear, move |v, cx| {
        let height = cx.base(toast).map_or(0.0, |b| b.rect.height() / b.scale.max(0.01));
        if let Some(mut c) = cx.any_mut(toast) {
            c.set_translation_y(lerp(from_y, height, v));
            c.set_opacity(lerp(from_opacity, 0.0, v));
        }
        if v == 1.0 {
            post(cx, id, Done::ToastClosed(toast));
        }
    });
}

fn close_all_toasts(cx: &mut Cx, id: ControlId, state: &mut dyn Any) {
    let toasts: Vec<ControlId> = shell(cx.tree, id).map(|s| s.toasts.drain(..).map(|t| t.wrapper).collect()).unwrap_or_default();
    for toast in toasts {
        discard(cx, id, state, toast);
    }
}

// ---------------------------------------------------------------- ends of animations

fn finish(cx: &mut Cx, id: ControlId, state: &mut dyn Any, done: Done) {
    match done {
        Done::Pushed(host) => {
            let Some(s) = shell(cx.tree, id) else { return };
            let found = s.stacks.iter_mut().enumerate().find_map(|(tab, st)| {
                let page = st.as_mut()?.pages.iter_mut().find(|p| p.host == host && !p.popping)?;
                page.slide = None;
                Some((tab, page.route.clone()))
            });
            if let Some((tab, route)) = found {
                show_pages(cx.tree, id, tab);
                layers_changed(cx, id, state, None);
                navigated(cx, id, state, &route, NavigationSource::Push, Some(host));
            }
        }
        Done::Popped(host) => {
            let Some(s) = shell(cx.tree, id) else { return };
            let found = s.stacks.iter_mut().enumerate().find_map(|(tab, st)| {
                let st = st.as_mut()?;
                let i = st.pages.iter().position(|p| p.host == host)?;
                let (route, view) = below(st, i);
                st.pages.remove(i);
                Some((tab, route, view))
            });
            if found.is_some() {
                layers_changed(cx, id, state, Some(host));
            }
            discard(cx, id, state, host);
            if let Some((tab, route, view)) = found {
                show_pages(cx.tree, id, tab);
                route_changed(cx, id, state);
                navigated(cx, id, state, &route, NavigationSource::Pop, view);
            }
        }
        Done::TabShown(left) => {
            if let Some(s) = shell(cx.tree, id) {
                s.tab_switch = None;
            }
            end_tab_switch(cx.tree, id, left);
            layers_changed(cx, id, state, None);
        }
        Done::PopupOpened(wrapper) | Done::ModalOpened(wrapper) => {
            let Some(s) = shell(cx.tree, id) else { return };
            let Some(o) = s.popups.iter_mut().chain(s.modals.iter_mut()).find(|o| o.wrapper == wrapper) else { return };
            // Once: a modal dragged part way and snapping back open rests open again.
            if o.animation.take().is_none() {
                return;
            }
            let content = o.content;
            layers_changed(cx, id, state, None);
            let route = current_route(cx.tree, id);
            navigated(cx, id, state, &route, NavigationSource::Push, Some(content));
        }
        Done::PopupClosed(wrapper) => {
            remove_overlay(cx, id, state, wrapper);
            let route = current_route(cx.tree, id);
            navigated(cx, id, state, &route, NavigationSource::Pop, None);
        }
        Done::ModalClosed(wrapper) => modal_closed(cx, id, state, wrapper),
        Done::ModalClosing(wrapper) => modal_closing(cx, id, state, wrapper),
        Done::ToastDue(toast) => close_toast(cx, id, toast),
        Done::ToastClosed(toast) => remove_overlay(cx, id, state, toast),
    }
}
