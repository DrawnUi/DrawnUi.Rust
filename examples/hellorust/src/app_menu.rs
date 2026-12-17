//! The app's menu bar (drawnui-hello-app rule 12), on every page above the shell, as every Hello app
//! has it (DrawnUi `Hello.Shared/Pages/AppMenuBar.cs`): File and Help as titles on a wide window,
//! one hamburger button opening a full-height drawer on a narrow one. A line can lead further
//! ("Recent ›"): its lines replace the dropdown's in place, with a "‹" line on top to go back.
//! Mouse, keyboard (Alt alone onto the bar, Alt + a title's letter, arrows, Enter, Escape one
//! level) and screen readers.

use std::sync::{Arc, Mutex};

use drawnui::Detached;
use drawnui::prelude::*;

use crate::catalog::SAMPLES;
use crate::{App, hex};

/// Below this width (points) the hamburger shows instead of the titles.
pub const NARROW: f32 = 500.0;
/// The bar's height.
pub const HEIGHT: f32 = 40.0;
/// The name in the drawer and the About dialog, also the window title.
pub const APP_NAME: &str = "DrawnUI for Rust";

const BAR: Color = hex(0x2B3035);
const HOVER: Color = hex(0x495057);
const SELECTED: Color = hex(0x0D6EFD);
const LINE_HOVER: Color = hex(0x343B52);
const MUTED: Color = hex(0xADB5BD);
const EDGE: Color = hex(0x3B4256);
const ACCENT: Color = hex(0x6EA8FE);
const PANEL: Color = hex(0x262B3B);

const HAMBURGER_ICON: &str =
    "<svg viewBox='0 0 24 24'><path fill='#fff' d='M3 6h18v2H3zm0 5h18v2H3zm0 5h18v2H3z'/></svg>";

/// The hamburger in place of a title index.
const HAMBURGER: usize = usize::MAX;

/// Save screenshot and Exit: only in a desktop window.
const DESKTOP: bool = cfg!(not(any(
    target_arch = "wasm32",
    target_os = "android",
    target_os = "ios"
)));

/// What a menu line does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Home,
    Open(&'static str),
    Save,
    Exit,
    About,
}

/// A menu line. `text` `None`: a separator. `sub`: it leads to more lines. No action and no sub:
/// dimmed.
#[derive(Clone)]
struct Line {
    text: Option<String>,
    action: Option<Action>,
    sub: Option<fn(&App) -> Vec<Line>>,
}

impl Line {
    fn run(text: &str, action: Option<Action>) -> Self {
        Self {
            text: Some(text.to_owned()),
            action,
            sub: None,
        }
    }

    fn separator() -> Self {
        Self {
            text: None,
            action: None,
            sub: None,
        }
    }

    fn enabled(&self) -> bool {
        self.action.is_some() || self.sub.is_some()
    }
}

struct Menu {
    title: &'static str,
    /// Alt + this key opens it.
    accelerator: &'static str,
    lines: fn(&App) -> Vec<Line>,
}

static MENUS: [Menu; 2] = [
    Menu {
        title: "File",
        accelerator: "KeyF",
        lines: file_lines,
    },
    Menu {
        title: "Help",
        accelerator: "KeyH",
        lines: help_lines,
    },
];

/// File: Home, Recent; Save screenshot and Exit in a desktop window.
fn file_lines(app: &App) -> Vec<Line> {
    let mut lines = vec![
        Line::run("Home", app.route.map(|_| Action::Home)),
        // Dimmed until a screen was opened (native menus): the arrows skip it, Right goes on to Help.
        Line {
            text: Some("Recent".to_owned()),
            action: None,
            sub: (!app.app_menu.recent.is_empty()).then_some(recent_lines as fn(&App) -> Vec<Line>),
        },
    ];
    if DESKTOP {
        lines.extend([
            Line::separator(),
            Line::run("Save screenshot", Some(Action::Save)),
            Line::separator(),
            Line::run("Exit", Some(Action::Exit)),
        ]);
    }
    lines
}

fn help_lines(_app: &App) -> Vec<Line> {
    vec![Line::run("About", Some(Action::About))]
}

/// The screens opened last, newest first; one dimmed line when there is none.
fn recent_lines(app: &App) -> Vec<Line> {
    app.app_menu
        .recent
        .iter()
        .map(|route| Line::run(title_of(route).unwrap_or(route), Some(Action::Open(route))))
        .collect()
}

fn title_of(route: &str) -> Option<&'static str> {
    SAMPLES.iter().find(|s| s.route == route).map(|s| s.title)
}

#[derive(Default)]
pub struct State {
    titles: [Handle<SkiaShape>; 2],
    title_row: Handle<SkiaLayout>,
    hamburger: Handle<SkiaShape>,
    /// Routes opened last, newest first, at most 5.
    recent: Vec<&'static str>,
    narrow: bool,
    /// The title or the hamburger under the mouse.
    hovered: Option<usize>,

    /// The open menu (`HAMBURGER`: the drawer) and the popup of a title's menu.
    open: Option<usize>,
    popup: Option<PopupId>,
    /// The open menu's lines and the 1 pt marks submenus open below (set on lines that lead
    /// further), its lit line.
    lines: Vec<(Handle<SkiaShape>, Line)>,
    marks: Vec<Handle<SkiaShape>>,
    lit: Option<usize>,
    /// The open submenu, in its own popup window beside its line: the menu line it belongs to, its
    /// popup, its lines, its lit line, whether the keyboard is in it, and whether the canvas'
    /// Escape just closed it (the menu stays).
    sub_line: Option<usize>,
    sub_popup: Option<PopupId>,
    sub_lines: Vec<(Handle<SkiaShape>, Line)>,
    sub_lit: Option<usize>,
    in_sub: bool,
    sub_escaped: bool,

    /// The keyboard on the bar: the title it is on, where it came from.
    title: Option<usize>,
    keys: bool,
    on_bar: bool,
    alt_alone: bool,
    back: Option<ControlId>,
    /// Enter or Space on a title: the tap that follows came from the keyboard.
    keyboard_open: bool,
    pointer_at: Option<(f32, f32)>,
    pointer_moves: u32,
    keys_moves: u32,

    drawer_host: Handle<SkiaLayout>,
    dim: Handle<SkiaLayout>,
    drawer: Handle<SkiaDrawer>,
    drawer_stack: Handle<SkiaLayout>,
    drawer_scroll: Handle<SkiaScroll>,
    drawer_open: bool,

    about: bool,
    /// A screenshot being written: its toast text once the thread is done.
    shot: Arc<Mutex<Option<String>>>,
    mailbox: Handle<Mailbox>,
}

#[cfg(test)]
impl State {
    pub(crate) fn recent(&self) -> &[&'static str] {
        &self.recent
    }

    pub(crate) fn open_menu(&self) -> Option<usize> {
        self.open
    }

    pub(crate) fn bar_title(&self) -> Option<usize> {
        self.title
    }

    pub(crate) fn line_texts(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|(_, l)| l.text.clone().unwrap_or_default())
            .collect()
    }

    pub(crate) fn lit(&self) -> Option<usize> {
        self.lit
    }

    pub(crate) fn about(&self) -> bool {
        self.about
    }

    pub(crate) fn drawer_open(&self) -> bool {
        self.drawer_open
    }

    pub(crate) fn narrow(&self) -> bool {
        self.narrow
    }

    pub(crate) fn title_handle(&self, index: usize) -> ControlId {
        self.titles[index].into()
    }

    pub(crate) fn hamburger_handle(&self) -> ControlId {
        self.hamburger.into()
    }

    pub(crate) fn drawer_handle(&self) -> ControlId {
        self.drawer.into()
    }

    pub(crate) fn line_handle(&self, index: usize) -> ControlId {
        self.lines[index].0.into()
    }

    /// The open submenu's lines, its lit line, whether the keyboard is in it.
    pub(crate) fn sub_texts(&self) -> Option<Vec<String>> {
        self.sub_popup.map(|_| {
            self.sub_lines
                .iter()
                .map(|(_, l)| l.text.clone().unwrap_or_default())
                .collect()
        })
    }

    pub(crate) fn sub_lit(&self) -> Option<usize> {
        self.sub_lit
    }

    pub(crate) fn in_sub(&self) -> bool {
        self.in_sub
    }

    pub(crate) fn sub_line_handle(&self, index: usize) -> ControlId {
        self.sub_lines[index].0.into()
    }

    /// Plays the screenshot thread: its answer in the inbox, the mailbox woken.
    pub(crate) fn answer_from_a_thread(&self, text: &str, waker: &Waker) {
        *self.shot.lock().unwrap() = Some(text.to_owned());
        waker.invalidate(self.mailbox, Dirty::APPLY);
    }
}

impl State {
    fn mouse_takes_over(&self) -> bool {
        !self.keys || self.pointer_moves != self.keys_moves
    }

    fn keys_on(&mut self) {
        (self.keys, self.keys_moves) = (true, self.pointer_moves);
    }

    fn title_node(&self, index: usize) -> ControlId {
        if index == HAMBURGER {
            self.hamburger.into()
        } else {
            self.titles[index].into()
        }
    }

    /// The bar's titles in keyboard order.
    fn bar_order(&self) -> Vec<usize> {
        if self.narrow {
            vec![HAMBURGER]
        } else {
            (0..MENUS.len()).collect()
        }
    }

    fn neighbour(&self, index: usize, step: isize) -> usize {
        let order = self.bar_order();
        let at = order.iter().position(|i| *i == index).unwrap_or(0) as isize;
        order[(at + step).rem_euclid(order.len() as isize) as usize]
    }
}

/// Every mouse button taps (DrawnUI); the menus act on the primary one only.
fn primary(cx: &Cx) -> bool {
    cx.gesture()
        .is_none_or(|gesture| gesture.button == MouseButton::Left)
}

/// Counts real mouse moves (the bar's and the menus'): a menu opening under a resting mouse never
/// takes the highlight from the keyboard.
fn note_pointer(app: &mut App, g: &Gesture) -> bool {
    let state = &mut app.app_menu;
    if g.kind == GestureKind::Pointer && state.pointer_at != Some((g.location.x, g.location.y)) {
        state.pointer_at = Some((g.location.x, g.location.y));
        state.pointer_moves = state.pointer_moves.wrapping_add(1);
    }
    false
}

/// Any press: with the keyboard on the bar and no menu open, a press off the bar takes the keyboard
/// off it; the press goes on to what is under it.
/// `scale`: pixels per point.
pub fn note_press(app: &mut App, cx: &mut Cx, g: &Gesture, scale: f32) -> bool {
    // The bar's bottom on the canvas: under the top safe area the root keeps out of (a phone's
    // status bar), unless the app draws under it.
    let bar_bottom = (cx.safe_insets().top - cx.content_insets().top + HEIGHT) * scale;
    if g.kind == GestureKind::Down
        && app.app_menu.on_bar
        && app.app_menu.open.is_none()
        && g.location.y > bar_bottom
    {
        leave_bar(app, cx);
    }
    note_pointer(app, g)
}

/// The window lost the keyboard: the bar lets go of it, as desktop menu bars do.
pub fn window_unfocused(app: &mut App, cx: &mut Cx) {
    if app.app_menu.on_bar {
        leave_bar(app, cx);
    }
}

/// A screen opened: it goes to the top of Recent.
pub fn route_changed(app: &mut App, route: Option<&'static str>) {
    let Some(route) = route else { return };
    let recent = &mut app.app_menu.recent;
    recent.retain(|r| *r != route);
    recent.insert(0, route);
    recent.truncate(5);
}

/// The canvas' width (points): titles on a wide window, the hamburger on a narrow one.
pub fn resized(app: &mut App, cx: &mut Cx, width: f32) {
    let narrow = width < NARROW;
    if app.app_menu.narrow == narrow {
        return;
    }
    app.app_menu.narrow = narrow;
    if app.app_menu.open.is_some() {
        leave_bar(app, cx);
    }
    if let Some(mut row) = cx.get_mut(app.app_menu.title_row) {
        row.set_is_visible(!narrow);
    }
    if let Some(mut button) = cx.get_mut(app.app_menu.hamburger) {
        button.set_is_visible(narrow);
    }
}

/// The bar.
pub fn bar(app: &mut App) -> Build<SkiaShape> {
    let mut titles = [Handle::default(), Handle::default()];
    let row = SkiaRow::new()
        .spacing(2)
        .vertical_options(LayoutOptions::Center)
        .accessibility_role(Aria::MENU_BAR)
        .accessibility_label("Menu bar")
        .keyboard_wrap(true)
        .assign(&mut app.app_menu.title_row)
        .children((title(0, &mut titles[0]), title(1, &mut titles[1])));
    app.app_menu.titles = titles;
    SkiaShape::new()
        .fill_x()
        .height_request(HEIGHT)
        .vertical_options(LayoutOptions::Start)
        .background_color(BAR)
        .padding((8, 0))
        .consume_gestures(|_me, app: &mut App, _cx, g| note_pointer(app, g))
        .children((
            row,
            SkiaShape::new()
                .width_request(36)
                .height_request(32)
                .vertical_options(LayoutOptions::Center)
                .is_visible(false)
                .accessibility_role(Aria::MENU_ITEM)
                .accessibility_can_interact(Some(true))
                .accessibility_label("Menu")
                .accessibility_is_expanded(Some(false))
                .assign(&mut app.app_menu.hamburger)
                .observe(|me, app: &App| paint_title(me, app, HAMBURGER))
                .on_hovered(|_me, app: &mut App, _cx, on| hover_title(app, HAMBURGER, on))
                .on_key_down(|_me, app: &mut App, _cx, event| {
                    app.app_menu.keyboard_open =
                        matches!(event.key, "Enter" | "NumpadEnter" | "Space");
                    false
                })
                .on_tapped(|_me, app: &mut App, cx| tap_title(app, cx, HAMBURGER))
                .children(
                    SkiaSvg::from_string(HAMBURGER_ICON)
                        .width_request(20)
                        .height_request(20)
                        .center()
                        .accessibility_role(Aria::PRESENTATION),
                ),
            // The line under the bar.
            SkiaShape::new()
                .height_request(1)
                .fill_x()
                .vertical_options(LayoutOptions::End)
                .background_color(hex(0x343A40))
                .margin((-8, 0)),
            Build::new(Mailbox {
                inbox: app.app_menu.shot.clone(),
            })
            .assign(&mut app.app_menu.mailbox),
        ))
}

fn title(index: usize, handle: &mut Handle<SkiaShape>) -> Build<SkiaShape> {
    let text = MENUS[index].title;
    SkiaShape::new()
        .padding((12, 6))
        .accessibility_role(Aria::MENU_ITEM)
        .accessibility_can_interact(Some(true))
        .accessibility_label(text)
        .accessibility_is_expanded(Some(false))
        .assign(handle)
        .observe(move |me, app: &App| paint_title(me, app, index))
        .on_hovered(move |_me, app: &mut App, cx, on| {
            hover_title(app, index, on);
            // While a menu is open, the mouse over another title opens that one.
            if on
                && app.app_menu.mouse_takes_over()
                && app
                    .app_menu
                    .open
                    .is_some_and(|o| o != index && o != HAMBURGER)
            {
                app.app_menu.keys = false;
                open_menu(app, cx, index, false);
            }
        })
        .on_key_down(|_me, app: &mut App, _cx, event| {
            app.app_menu.keyboard_open = matches!(event.key, "Enter" | "NumpadEnter" | "Space");
            false
        })
        .on_tapped(move |_me, app: &mut App, cx| tap_title(app, cx, index))
        .children(
            // The accelerator letter (Alt + it opens the menu) is underlined, as in desktop menu bars.
            SkiaLabel::new("")
                .font_size(14)
                .text_color(Color::WHITE)
                .accessibility_role(Aria::PRESENTATION)
                .spans((
                    TextSpan::new(&text[..1]).underline(true),
                    TextSpan::new(&text[1..]),
                )),
        )
}

/// The selected look where the keyboard is (one place at a time) and on the open menu's title until
/// the keyboard lights a line in it, the hover look under the mouse and on an open title.
fn paint_title(me: &mut drawnui::Mut<'_, SkiaShape>, app: &App, index: usize) {
    let state = &app.app_menu;
    let open = state.open == Some(index);
    // One selection at a time: an open menu's title hands the selected look to the line the
    // keyboard lit inside it, and keeps the open look until the selection comes back to the bar.
    let lit_inside = open && state.keys && state.lit.is_some();
    let strong = !lit_inside && (open || state.title == Some(index));
    let hover = !strong && !state.keys && state.hovered == Some(index);
    me.set_background_color(match () {
        _ if strong => SELECTED,
        _ if open || hover => HOVER,
        _ => Color::TRANSPARENT,
    });
    me.set_accessibility_is_expanded(Some(open));
}

fn hover_title(app: &mut App, index: usize, on: bool) {
    let state = &mut app.app_menu;
    if on {
        state.hovered = Some(index);
        // A real move takes the highlight from the keyboard, as the menu's lines do.
        if state.mouse_takes_over() {
            state.keys = false;
        }
    } else if state.hovered == Some(index) {
        state.hovered = None;
    }
}

fn tap_title(app: &mut App, cx: &mut Cx, index: usize) {
    if !primary(cx) {
        return;
    }
    // Enter or Space on it (keyboard navigation, a screen reader): the keyboard comes along.
    if std::mem::take(&mut app.app_menu.keyboard_open) {
        enter_bar(app, cx);
        if app.app_menu.open == Some(index) {
            close_menu(app, cx);
            app.app_menu.title = Some(index);
        } else {
            open_menu(app, cx, index, true);
        }
        return;
    }
    app.app_menu.keys = false;
    if app.app_menu.open == Some(index) {
        leave_bar(app, cx);
    } else {
        open_menu(app, cx, index, false);
    }
}

/// The drawer over the whole window (narrow windows): hidden until the hamburger opens it.
pub fn drawer_layer(app: &mut App) -> Build<SkiaLayout> {
    let state = &mut app.app_menu;
    SkiaLayer::new()
        .fill()
        .z_index(200)
        .is_visible(false)
        .assign(&mut state.drawer_host)
        .children((
            // The dimmed page: a tap closes the drawer.
            SkiaLayer::new()
                .fill()
                .background_color(Color::new(0x9900_0000))
                .opacity(0.0)
                .assign(&mut state.dim)
                .on_tapped(|_me, app: &mut App, cx| leave_bar(app, cx)),
            SkiaDrawer::new()
                .direction(DrawerDirection::FromLeft)
                .header_size(0)
                .bounces(false)
                .width_request(320)
                .horizontal_options(LayoutOptions::Start)
                .vertical_options(LayoutOptions::Fill)
                .assign(&mut state.drawer)
                .on_is_open_changed(|_me, app: &mut App, cx, open| {
                    // A finger dragged it closed.
                    if !open && app.app_menu.drawer_open && app.app_menu.open == Some(HAMBURGER) {
                        leave_bar(app, cx);
                    }
                })
                .children(
                    SkiaShape::new()
                        .fill()
                        .background_color(PANEL)
                        // A tap on the drawer's empty space closes it too (lines take their own taps).
                        .on_tapped(|_me, app: &mut App, cx| leave_bar(app, cx))
                        .consume_gestures(|_me, app: &mut App, _cx, g| note_pointer(app, g))
                        .children(
                            SkiaStack::new()
                                .spacing(0)
                                .vertical_options(LayoutOptions::Fill)
                                .children((
                                    SkiaLabel::new(APP_NAME)
                                        .font_size(18)
                                        .font_family("FontTextBold")
                                        .text_color(Color::WHITE)
                                        .margin((16, 18, 16, 10))
                                        .accessibility_role(Aria::PRESENTATION),
                                    SkiaShape::new()
                                        .height_request(1)
                                        .fill_x()
                                        .background_color(EDGE),
                                    SkiaScroll::new()
                                        .vertical_options(LayoutOptions::Fill)
                                        .fill_x()
                                        .assign(&mut state.drawer_scroll)
                                        .content(
                                            SkiaStack::new()
                                                .spacing(0)
                                                .padding((4, 0, 4, 16))
                                                .accessibility_role(Aria::MENU)
                                                .accessibility_label("Menu")
                                                .keyboard_wrap(true)
                                                .assign(&mut state.drawer_stack),
                                        ),
                                )),
                        ),
                ),
        ))
}

fn separator() -> Build<SkiaShape> {
    SkiaShape::new()
        .height_request(1)
        .fill_x()
        .background_color(EDGE)
        .margin((8, 4))
        .accessibility_role(Aria::SEPARATOR)
}

/// A menu line; `index` among the lines on show at its `level` (0 the menu, 1 its submenu). A line
/// that leads further (Recent ›) holds `mark`: a 1 pt shape at its top-right corner, as high above it
/// as the submenu's padding and edge, so the submenu opens below it with its first line level with
/// this one, beside the menu (DrawnCPC menu.rs, C# AppMenuBar).
fn line_view(
    line: &Line,
    index: usize,
    label: String,
    level: u8,
    handle: &mut Handle<SkiaShape>,
    mark: Option<&mut Handle<SkiaShape>>,
) -> Build<SkiaShape> {
    let enabled = line.enabled();
    let leads = line.sub.is_some();
    let mark = mark.map(|handle| {
        SkiaShape::new()
            .width_request(1)
            .height_request(1)
            .background_color(Color::TRANSPARENT)
            .horizontal_options(LayoutOptions::End)
            .vertical_options(LayoutOptions::Start)
            // Out of the line's padding (12, 7) to its right edge, and above it by the submenu's
            // padding 4, its 1 px edge and the mark itself: its first line level with this one.
            .margin((0, -13, -12, 0))
            .accessibility_role(Aria::PRESENTATION)
            .assign(handle)
    });
    let mut children: Vec<Detached> = vec![
        SkiaLabel::new(line.text.clone().unwrap_or_default())
            .font_size(14)
            .text_color(if enabled { Color::WHITE } else { MUTED })
            .vertical_options(LayoutOptions::Center)
            .accessibility_role(Aria::PRESENTATION)
            .into(),
        // The line's text size: every line the same height (an empty label measures 0).
        SkiaLabel::new(if leads { "›" } else { "" })
            .font_size(14)
            .text_color(MUTED)
            .horizontal_options(LayoutOptions::End)
            .vertical_options(LayoutOptions::Center)
            .accessibility_role(Aria::PRESENTATION)
            .into(),
    ];
    children.extend(mark.map(Detached::from));
    SkiaShape::new()
        .fill_x()
        .padding((12, 7))
        .accessibility_role(Aria::MENU_ITEM)
        .accessibility_can_interact(Some(enabled))
        .accessibility_label(label)
        .accessibility_is_expanded(leads.then_some(false))
        .assign(handle)
        .observe(move |me, app: &App| {
            let state = &app.app_menu;
            // One selection at a time: the keyboard's place is blue; the submenu's own line keeps
            // the light look while its submenu is open (and has the keyboard).
            let (lit, keys_here) = match level {
                0 => (
                    state.lit == Some(index) || (leads && state.sub_line == Some(index)),
                    state.keys && !state.in_sub,
                ),
                _ => (state.sub_lit == Some(index), state.keys && state.in_sub),
            };
            me.set_background_color(match () {
                _ if lit && keys_here => SELECTED,
                _ if lit => LINE_HOVER,
                _ => Color::TRANSPARENT,
            });
            if leads {
                me.set_accessibility_is_expanded(Some(state.sub_line == Some(index)));
            }
        })
        .on_hovered(move |_me, app: &mut App, cx, on| {
            let state = &mut app.app_menu;
            if !on {
                // The mouse left the line it lit: none is lit (a line the keyboard lit stays, and
                // the line whose submenu is open).
                if level == 0
                    && !state.keys
                    && state.lit == Some(index)
                    && state.sub_line != Some(index)
                {
                    state.lit = None;
                } else if level == 1 && !state.keys && state.sub_lit == Some(index) {
                    state.sub_lit = None;
                }
                return;
            }
            // A menu opening under a resting mouse leaves the keyboard's line lit; a real move takes over.
            if !state.mouse_takes_over() {
                return;
            }
            state.keys = false;
            if level == 1 {
                state.in_sub = true;
                if enabled {
                    state.sub_lit = Some(index);
                }
                return;
            }
            state.in_sub = false;
            // The mouse on a line that leads further opens its submenu; on another line, an open one closes.
            if leads {
                light(app, cx, Some(index));
                open_sub(app, cx, index, false);
                return;
            }
            close_sub(app, cx);
            if enabled {
                light(app, cx, Some(index));
            }
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            if !primary(cx) {
                return;
            }
            match level {
                0 => pick(app, cx, index),
                _ => pick_sub(app, cx, index),
            }
        })
        .children(children)
}

/// A menu's panel (`level` 0) or a submenu's (1), its lines, and the marks of its lines that lead further.
fn panel(
    title: &str,
    lines: Vec<Line>,
    level: u8,
) -> (
    Build<SkiaShape>,
    Vec<(Handle<SkiaShape>, Line)>,
    Vec<Handle<SkiaShape>>,
) {
    let mut children: Vec<Detached> = Vec::new();
    let (mut shown, mut marks) = (Vec::new(), Vec::new());
    for line in lines {
        match &line.text {
            None => children.push(separator().into()),
            Some(text) => {
                let (mut handle, mut mark) = (Handle::default(), Handle::default());
                let leads = line.sub.is_some() && level == 0;
                children.push(
                    line_view(
                        &line,
                        shown.len(),
                        text.clone(),
                        level,
                        &mut handle,
                        leads.then_some(&mut mark),
                    )
                    .into(),
                );
                shown.push((handle, line));
                marks.push(mark);
            }
        }
    }
    let content = SkiaShape::new()
        .background_color(PANEL)
        .stroke_color(EDGE)
        .stroke_width(1)
        .width_request(240)
        // Room above and below the lines; a highlight runs edge to edge.
        .padding((0, 4))
        .shadows(
            SkiaShadow::new(Color::BLACK)
                .x(0)
                .y(4)
                .blur(12)
                .opacity(0.45),
        )
        .consume_gestures(|_me, app: &mut App, _cx, g| note_pointer(app, g))
        // Taller than the window: it scrolls, nothing is out of reach.
        .children(
            SkiaScroll::new().fill_x().content(
                SkiaStack::new()
                    .spacing(0)
                    .accessibility_role(Aria::MENU)
                    .accessibility_label(title)
                    .keyboard_wrap(true)
                    .children(children),
            ),
        );
    (content, shown, marks)
}

/// Opens a title's menu (or the drawer).
fn open_menu(app: &mut App, cx: &mut Cx, index: usize, keyboard: bool) {
    close_menu(app, cx);
    if index == HAMBURGER {
        open_drawer(app, cx, keyboard, 0);
        return;
    }
    open_popup(app, cx, index, keyboard);
}

/// The popup of a title's menu below its title.
fn open_popup(app: &mut App, cx: &mut Cx, index: usize, keyboard: bool) {
    let lines = (MENUS[index].lines)(app);
    let (content, shown, marks) = panel(MENUS[index].title, lines, 0);
    let state = &mut app.app_menu;
    state.open = Some(index);
    state.title = None;
    (state.lines, state.marks, state.lit) = (shown, marks, None);
    let anchor = state.title_node(index);
    state.popup = Some(cx.open_popup_window(
        content,
        anchor,
        PopupWindowOptions {
            cpu: true,
            ..Default::default()
        },
    ));
    if keyboard {
        state.keys_on();
        let first = step(&app.app_menu.lines, None, "Home");
        light(app, cx, first);
    }
}

/// Opens the submenu of menu line `line` in its own popup window beside it; the menu stays open.
/// `keyboard`: the keyboard goes in, on its first line. A submenu with nothing to pick opens nothing.
fn open_sub(app: &mut App, cx: &mut Cx, line: usize, keyboard: bool) {
    let Some((
        _,
        Line {
            text,
            sub: Some(sub),
            ..
        },
    )) = app.app_menu.lines.get(line).cloned()
    else {
        return;
    };
    if app.app_menu.sub_line == Some(line) && app.app_menu.sub_popup.is_some() {
        if keyboard {
            enter_sub(app, cx);
        }
        return;
    }
    close_sub(app, cx);
    let lines = sub(app);
    if !lines.iter().any(Line::enabled) {
        return;
    }
    let Some(&mark) = app.app_menu.marks.get(line) else {
        return;
    };
    let (content, shown, _) = panel(&text.unwrap_or_default(), lines, 1);
    let state = &mut app.app_menu;
    state.sub_popup = Some(cx.open_popup_window(
        content,
        mark,
        PopupWindowOptions {
            cpu: true,
            ..Default::default()
        },
    ));
    (state.sub_line, state.sub_lines, state.sub_lit) = (Some(line), shown, None);
    if keyboard {
        enter_sub(app, cx);
    }
}

/// The keyboard goes into the open submenu, on its first usable line.
fn enter_sub(app: &mut App, cx: &mut Cx) {
    let state = &mut app.app_menu;
    state.in_sub = true;
    state.keys_on();
    let first = step(&state.sub_lines, None, "Home");
    light_sub(app, cx, first);
}

/// Closes the open submenu; the menu stays.
fn close_sub(app: &mut App, cx: &mut Cx) {
    let state = &mut app.app_menu;
    if let Some(popup) = state.sub_popup.take() {
        cx.close_popup_window(popup);
    }
    (state.sub_line, state.sub_lit, state.in_sub) = (None, None, false);
    state.sub_lines.clear();
}

/// The keyboard lights line `index` of the open submenu; screen readers follow it.
fn light_sub(app: &mut App, cx: &mut Cx, index: Option<usize>) {
    let state = &mut app.app_menu;
    state.sub_lit = index;
    if let Some((view, _)) = index.and_then(|i| state.sub_lines.get(i)) {
        cx.set_accessibility_focus(*view);
    }
}

/// The drawer, mobile style: every menu under its name, a line that leads further shows its lines
/// under a caption. `section`: the menu whose first line the keyboard takes.
fn open_drawer(app: &mut App, cx: &mut Cx, keyboard: bool, section: usize) {
    let width = cx.canvas_size().width;
    let state = &mut app.app_menu;
    state.open = Some(HAMBURGER);
    state.title = None;
    state.lines.clear();
    state.marks.clear();
    state.lit = None;
    state.drawer_open = true;
    let stack = state.drawer_stack;
    cx.clear_children(stack);
    let mut section_start = [0usize; 2];
    for (m, menu) in MENUS.iter().enumerate() {
        if m > 0 {
            cx.add_child(stack, separator());
        }
        section_start[m] = app.app_menu.lines.len();
        cx.add_child(
            stack,
            SkiaLabel::new(menu.title.to_uppercase())
                .font_size(12)
                .font_family("FontTextBold")
                .text_color(ACCENT)
                .margin((12, 12, 12, 4))
                .accessibility_role(Aria::HEADING),
        );
        for line in (menu.lines)(app) {
            let Some(text) = line.text.clone() else {
                cx.add_child(stack, separator());
                continue;
            };
            match line.sub {
                None => add_drawer_line(app, cx, stack, line, text, 0),
                Some(sub) => {
                    // A line that leads further: its lines under a caption, a step in.
                    cx.add_child(
                        stack,
                        SkiaLabel::new(text)
                            .font_size(13)
                            .text_color(MUTED)
                            .margin((12, 6, 12, 2))
                            .accessibility_role(Aria::HEADING),
                    );
                    for sub_line in sub(app) {
                        let text = sub_line.text.clone().unwrap_or_default();
                        add_drawer_line(app, cx, stack, sub_line, text, 12);
                    }
                }
            }
        }
    }
    let state = &mut app.app_menu;
    cx.set_viewport_offset_y(state.drawer_scroll, 0.0);
    if let Some(mut drawer) = cx.get_mut(state.drawer) {
        drawer.set_width_request((width * 0.85).min(320.0));
        drawer.set_is_open(true);
    }
    if let Some(mut host) = cx.get_mut(state.drawer_host) {
        host.set_is_visible(true);
    }
    cx.fade_to(state.dim, 1.0, 200.0, easing::linear);
    if keyboard {
        state.keys_on();
        let start = section_start[section.min(1)];
        let first = (start..state.lines.len()).find(|i| state.lines[*i].1.enabled());
        let first = first.or_else(|| step(&app.app_menu.lines, None, "Home"));
        light(app, cx, first);
    }
}

fn add_drawer_line(
    app: &mut App,
    cx: &mut Cx,
    stack: Handle<SkiaLayout>,
    line: Line,
    text: String,
    indent: i32,
) {
    let state = &mut app.app_menu;
    let mut handle = Handle::default();
    let view =
        line_view(&line, state.lines.len(), text, 0, &mut handle, None).margin((indent, 0, 0, 0));
    state.lines.push((handle, line));
    state.marks.push(Handle::default());
    cx.add_child(stack, view);
}

/// The drawer slides out and the dim fades; the layer hides once it is out.
fn close_drawer(app: &mut App, cx: &mut Cx) {
    let state = &mut app.app_menu;
    if !state.drawer_open {
        return;
    }
    state.drawer_open = false;
    if let Some(mut drawer) = cx.get_mut(state.drawer) {
        drawer.set_is_open(false);
    }
    let fade = cx.fade_to(state.dim, 0.0, 200.0, easing::linear);
    cx.on_finished(fade, |app: &mut App, cx| {
        // Not opened again meanwhile.
        if !app.app_menu.drawer_open
            && let Some(mut host) = cx.get_mut(app.app_menu.drawer_host)
        {
            host.set_is_visible(false);
        }
    });
}

/// A popup closed from outside (a click elsewhere, the window moving or losing the keyboard): the
/// bar lets go. Escape is the key handler's (`key`); a menu closed here took its popup first.
pub fn popup_closed(app: &mut App, id: PopupId, cx: &mut Cx) {
    // The submenu alone closed (the canvas' Escape, a press on its menu): the menu stays.
    if app.app_menu.sub_popup == Some(id) {
        app.app_menu.sub_popup = None;
        app.app_menu.sub_escaped = true;
        close_sub(app, cx);
        return;
    }
    let state = &mut app.app_menu;
    if state.popup != Some(id) {
        return;
    }
    state.popup = None;
    if state.open.is_some_and(|o| o != HAMBURGER) {
        leave_bar(app, cx);
    }
}

/// Closes the open menu; the keyboard stays where it is.
fn close_menu(app: &mut App, cx: &mut Cx) {
    close_sub(app, cx);
    let state = &mut app.app_menu;
    state.sub_escaped = false;
    // First: a menu closed here is no menu closed from outside.
    let open = state.open.take();
    state.lit = None;
    match open {
        Some(HAMBURGER) => close_drawer(app, cx),
        Some(_) => {
            if let Some(popup) = state.popup.take() {
                cx.close_popup_window(popup);
            }
        }
        None => {}
    }
}

/// A line picked by a click, Enter or a screen reader: it runs, or leads to its lines.
fn pick(app: &mut App, cx: &mut Cx, index: usize) {
    let Some((_, line)) = app.app_menu.lines.get(index).cloned() else {
        return;
    };
    if line.sub.is_some() {
        // Beside the line; the keyboard goes in when it picked it (Enter).
        let keys = app.app_menu.keys;
        open_sub(app, cx, index, keys);
        return;
    }
    let Some(action) = line.action else { return };
    leave_bar(app, cx);
    run(app, cx, action);
}

/// A submenu line picked by a click, Enter or a screen reader: it runs, the bar lets go.
fn pick_sub(app: &mut App, cx: &mut Cx, index: usize) {
    let Some(action) = app
        .app_menu
        .sub_lines
        .get(index)
        .and_then(|(_, line)| line.action)
    else {
        return;
    };
    leave_bar(app, cx);
    run(app, cx, action);
}

fn run(app: &mut App, cx: &mut Cx, action: Action) {
    match action {
        Action::Home => cx.pop_to_root(app.shell),
        Action::Open(route) => {
            if app.route != Some(route) {
                cx.pop_to_root(app.shell);
                cx.go_to(app.shell, route, true);
            }
        }
        Action::Save => save_screenshot(app, cx),
        Action::Exit => cx.close_app(),
        Action::About => show_about(app, cx),
    }
}

/// The window's picture as a PNG in Pictures/DrawnUI: the menu or the drawer leaves first, the
/// pixels are read after the next frame, the file is encoded and written off the UI thread, and a
/// toast says where it went (the thread's answer comes back through the mailbox).
fn save_screenshot(app: &mut App, cx: &mut Cx) {
    let wait = cx.animate(app.shell, 300.0, easing::linear, |_, _| {});
    cx.on_finished(wait, |_app: &mut App, cx| {
        cx.take_screenshot(|app: &mut App, shot, cx| {
            let (inbox, waker, mailbox) =
                (app.app_menu.shot.clone(), cx.waker(), app.app_menu.mailbox);
            std::thread::spawn(move || {
                let text = match write_screenshot(&shot) {
                    Ok(path) => format!("Screenshot saved to {}", path.display()),
                    Err(e) => format!("Screenshot not saved: {e}"),
                };
                *inbox.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
                waker.invalidate(mailbox, Dirty::APPLY);
            });
        });
    });
}

/// Where another thread's answer reaches the UI thread: the thread puts its text in `inbox` and
/// wakes this control (`Waker::invalidate(.., Dirty::APPLY)`); it shows the text as a toast.
pub struct Mailbox {
    inbox: Arc<Mutex<Option<String>>>,
}

impl Control for Mailbox {
    fn measure(&mut self, _cx: &mut LayoutCx, _width: f32, _height: f32) -> Size {
        Size::default()
    }

    fn on_props_changed(&mut self, cx: &mut Cx) {
        let Some(text) = self.inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        // The toast reads markdown: the path's backslashes and underscores stay as they are.
        let text: String = text
            .chars()
            .flat_map(|c| {
                ("\\`*_[]#<>~|".contains(c).then_some('\\'))
                    .into_iter()
                    .chain([c])
            })
            .collect();
        cx.postpone_before_draw(move |app: &mut App, cx| cx.show_toast(app.shell, &text, 4000.0));
    }
}

fn write_screenshot(shot: &Screenshot) -> Result<std::path::PathBuf, String> {
    let png = shot
        .encode_png()
        .ok_or("the picture could not be encoded")?;
    let folder = pictures_folder()
        .ok_or("no Pictures folder")?
        .join("DrawnUI");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(format!(
        "{}-{}.png",
        APP_NAME.replace(' ', "-"),
        timestamp()
    ));
    std::fs::write(&path, png).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The user's Pictures folder.
fn pictures_folder() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        known_pictures().or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| std::path::PathBuf::from(home).join("Pictures"))
        })
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join("Pictures"))
    }
}

/// Windows: the Pictures known folder (it may live on OneDrive or another drive).
#[cfg(windows)]
fn known_pictures() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    const FOLDERID_PICTURES: Guid = Guid(
        0x33E28130,
        0x4E1E,
        0x4676,
        [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB],
    );
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(
            id: *const Guid,
            flags: u32,
            token: isize,
            path: *mut *mut u16,
        ) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(memory: *mut std::ffi::c_void);
    }
    let mut path = std::ptr::null_mut();
    // SAFETY: a valid folder id; the path the call allocates is read up to its zero, then freed.
    unsafe {
        if SHGetKnownFolderPath(&FOLDERID_PICTURES, 0, 0, &mut path) != 0 || path.is_null() {
            return None;
        }
        let len = (0..).take_while(|i| *path.add(*i) != 0).count();
        let text = std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, len));
        CoTaskMemFree(path.cast());
        Some(text.into())
    }
}

/// Local time as yyyyMMdd-HHmmss.
fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + local_offset_secs();
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The local time zone's offset from UTC now, seconds.
fn local_offset_secs() -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTime([u16; 8]);
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetSystemTime(time: *mut SystemTime);
            fn GetLocalTime(time: *mut SystemTime);
        }
        let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
        // SAFETY: both fill a SYSTEMTIME.
        unsafe {
            GetSystemTime(&mut utc);
            GetLocalTime(&mut local);
        }
        let minutes =
            |t: &SystemTime| i64::from(t.0[3]) * 1440 + i64::from(t.0[4]) * 60 + i64::from(t.0[5]);
        let mut diff = minutes(&local) - minutes(&utc);
        // Across midnight / a month end: the offset is never more than 14 hours.
        if diff > 14 * 60 {
            diff -= 1440 * ((diff + 720) / 1440);
        } else if diff < -14 * 60 {
            diff += 1440 * ((-diff + 720) / 1440);
        }
        diff * 60
    }
    #[cfg(not(windows))]
    {
        #[repr(C)]
        struct Tm {
            fields: [i32; 9],
            gmtoff: std::ffi::c_long,
            zone: *const std::ffi::c_char,
        }
        unsafe extern "C" {
            fn time(t: *mut i64) -> i64;
            fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
        }
        // SAFETY: localtime_r fills the struct it is given.
        unsafe {
            let now = time(std::ptr::null_mut());
            let mut tm: Tm = std::mem::zeroed();
            if localtime_r(&now, &mut tm).is_null() {
                0
            } else {
                tm.gmtoff as i64
            }
        }
    }
}

fn show_about(app: &mut App, cx: &mut Cx) {
    if app.app_menu.about {
        return;
    }
    app.app_menu.about = true;
    let versions = format!(
        "drawnui {} · Skia m{}",
        drawnui::VERSION,
        drawnui::skia::MILESTONE
    );
    let mut ok = Handle::default();
    let dialog = SkiaShape::new()
        .corner_radius(12)
        .background_color(PANEL)
        .stroke_color(EDGE)
        .stroke_width(1.5)
        .width_request(320)
        .padding((24, 20))
        .center()
        .accessibility_role(Aria::DIALOG)
        .accessibility_label("About")
        .children(
            SkiaStack::new().spacing(10).children((
                SkiaSvg::new("assets/images/drawnui.svg")
                    .width_request(96)
                    .height_request(80)
                    .horizontal_options(LayoutOptions::Center)
                    .accessibility_role(Aria::PRESENTATION),
                SkiaLabel::new(APP_NAME)
                    .font_size(20)
                    .font_family("FontTextBold")
                    .text_color(Color::WHITE)
                    .horizontal_options(LayoutOptions::Center),
                SkiaLabel::new(versions)
                    .font_size(13)
                    .text_color(MUTED)
                    .horizontal_options(LayoutOptions::Center)
                    .horizontal_text_alignment(TextAlignment::Center),
                SkiaLabel::new("github.com/DrawnUi/DrawnUi.Rust")
                    .font_size(13)
                    .text_color(ACCENT)
                    .horizontal_options(LayoutOptions::Center),
                SkiaShape::new()
                    .corner_radius(8)
                    .background_color(SELECTED)
                    .padding((28, 8))
                    .margin((0, 8, 0, 0))
                    .horizontal_options(LayoutOptions::Center)
                    .accessibility_role(Aria::BUTTON)
                    .accessibility_can_interact(Some(true))
                    .accessibility_label("OK")
                    .assign(&mut ok)
                    .on_tapped(|_me, app: &mut App, cx| close_about(app, cx))
                    .children(
                        SkiaLabel::new("OK")
                            .font_size(14)
                            .text_color(Color::WHITE)
                            .accessibility_role(Aria::PRESENTATION),
                    ),
            )),
        );
    cx.open_popup(
        app.shell,
        dialog,
        PopupOptions {
            close_when_background_tapped: false,
            ..PopupOptions::default()
        },
    );
    cx.set_accessibility_focus(ok);
}

fn close_about(app: &mut App, cx: &mut Cx) {
    if !std::mem::take(&mut app.app_menu.about) {
        return;
    }
    cx.close_popup(app.shell, true);
    give_back(app, cx);
}

/// The shell's popups changed (one closed by Back, the system): About is gone.
pub fn shell_changed(app: &mut App, popups: usize) {
    if popups == 0 {
        app.app_menu.about = false;
    }
}

fn light(app: &mut App, cx: &mut Cx, index: Option<usize>) {
    let state = &mut app.app_menu;
    state.lit = index;
    if let Some((view, _)) = index.and_then(|i| state.lines.get(i)) {
        cx.set_accessibility_focus(*view);
    }
}

/// The usable line a key moves to: round past either end, dimmed lines skipped.
fn step(lines: &[(Handle<SkiaShape>, Line)], from: Option<usize>, key: &str) -> Option<usize> {
    let usable: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].1.enabled()).collect();
    let (first, last) = (*usable.first()?, *usable.last()?);
    let at = from.and_then(|f| usable.iter().position(|u| *u == f));
    Some(match key {
        "Home" => first,
        "End" => last,
        "ArrowDown" => at.map_or(first, |a| usable[(a + 1) % usable.len()]),
        _ => at.map_or(last, |a| usable[(a + usable.len() - 1) % usable.len()]),
    })
}

fn enter_bar(app: &mut App, cx: &mut Cx) {
    let state = &mut app.app_menu;
    state.keys_on();
    if state.on_bar {
        return;
    }
    state.on_bar = true;
    state.back = cx.accessibility_focused();
}

fn leave_bar(app: &mut App, cx: &mut Cx) {
    close_menu(app, cx);
    let state = &mut app.app_menu;
    (state.title, state.keys) = (None, false);
    if std::mem::take(&mut state.on_bar) {
        give_back(app, cx);
    }
}

/// The keyboard back where it was before the bar took it; it wins over the canvas' return to a
/// closed menu's title.
fn give_back(app: &mut App, cx: &mut Cx) {
    match app.app_menu.back.take() {
        Some(back) => cx.set_accessibility_focus(back),
        None => cx.keep_accessibility_focus(),
    }
}

/// Tab or a screen reader moved the keyboard off the bar and its menus (C# OnFocusMoved): the bar
/// lets go at once, the keyboard stays where it went.
pub fn focus_moved(app: &mut App, on: Option<ControlId>, cx: &mut Cx) {
    let Some(on) = on else { return };
    if !app.app_menu.on_bar || is_menu_node(app, on) {
        return;
    }
    app.app_menu.back = None;
    app.app_menu.on_bar = false;
    leave_bar(app, cx);
    cx.set_accessibility_focus(on);
}

/// The bar's titles, the hamburger and the lines on show, the submenu's included.
fn is_menu_node(app: &App, control: ControlId) -> bool {
    let state = &app.app_menu;
    (0..MENUS.len()).any(|i| state.title_node(i) == control)
        || state.title_node(HAMBURGER) == control
        || state
            .lines
            .iter()
            .chain(&state.sub_lines)
            .any(|(h, _)| ControlId::from(*h) == control)
}

/// The bar's keys, before the pages'. True = used. While the Tooltips & Menus page is open, its
/// demo bar has the same letters: Alt is its own then.
pub fn key(app: &mut App, event: &KeyEvent, cx: &mut Cx) -> bool {
    if app.route == Some("menus") {
        return false;
    }
    let alt = matches!(event.key, "AltLeft" | "AltRight");
    if event.kind == KeyKind::Up {
        // Alt let go with nothing pressed with it: onto the bar, or back from it.
        if !alt || !std::mem::take(&mut app.app_menu.alt_alone) {
            return false;
        }
        if app.app_menu.open.is_some() || app.app_menu.title.is_some() {
            leave_bar(app, cx);
        } else {
            enter_bar(app, cx);
            let first = app.app_menu.bar_order()[0];
            app.app_menu.title = Some(first);
            let node = app.app_menu.title_node(first);
            cx.set_accessibility_focus(node);
        }
        return true;
    }
    if event.kind != KeyKind::Down {
        return false;
    }
    if app.app_menu.about {
        // The key that opened it (Enter on About) was already used by the canvas.
        if !event.handled && matches!(event.key, "Escape" | "Enter" | "NumpadEnter") {
            close_about(app, cx);
            return true;
        }
        return false;
    }
    let modifiers = event.modifiers();
    app.app_menu.alt_alone = alt && !modifiers.ctrl && !modifiers.shift && !modifiers.meta;
    // Alt + a title's letter opens its menu, its first line lit; narrow: the drawer at that section.
    if modifiers.alt && !modifiers.ctrl {
        let Some(index) = MENUS.iter().position(|m| m.accelerator == event.key) else {
            return false;
        };
        enter_bar(app, cx);
        if app.app_menu.narrow {
            close_menu(app, cx);
            open_drawer(app, cx, true, index);
        } else {
            open_menu(app, cx, index, true);
        }
        return true;
    }
    // Escape: the canvas closed the top popup already. The submenu: it alone, the keyboard back on
    // its line. The menu: the keyboard back on its title.
    if event.key == "Escape"
        && std::mem::take(&mut app.app_menu.sub_escaped)
        && app.app_menu.open.is_some()
    {
        app.app_menu.keys_on();
        let lit = app.app_menu.lit;
        light(app, cx, lit);
        return true;
    }
    if event.key == "Escape"
        && event.handled
        && let Some(open) = app.app_menu.open.filter(|o| *o != HAMBURGER)
    {
        // The submenu was on top: it alone went.
        if app.app_menu.sub_popup.take().is_some() {
            close_sub(app, cx);
            app.app_menu.keys_on();
            let lit = app.app_menu.lit;
            light(app, cx, lit);
            return true;
        }
        app.app_menu.popup = None;
        close_menu(app, cx);
        app.app_menu.title = Some(open);
        let node = app.app_menu.title_node(open);
        cx.set_accessibility_focus(node);
        return true;
    }
    // The canvas' navigation already pressed the control the keyboard is on.
    if event.handled && matches!(event.key, "Enter" | "NumpadEnter" | "Space") {
        return false;
    }
    let Some(open) = app.app_menu.open else {
        let Some(title) = app.app_menu.title else {
            return false;
        };
        match event.key {
            "ArrowLeft" | "ArrowRight" => {
                let to = app
                    .app_menu
                    .neighbour(title, if event.key == "ArrowLeft" { -1 } else { 1 });
                app.app_menu.title = Some(to);
                app.app_menu.keys_on();
                let node = app.app_menu.title_node(to);
                cx.set_accessibility_focus(node);
            }
            "ArrowDown" | "Enter" | "NumpadEnter" | "Space" => open_menu(app, cx, title, true),
            "Escape" => leave_bar(app, cx),
            _ => return false,
        }
        return true;
    };
    if !matches!(
        event.key,
        "ArrowDown"
            | "ArrowUp"
            | "Home"
            | "End"
            | "ArrowLeft"
            | "ArrowRight"
            | "Enter"
            | "NumpadEnter"
            | "Space"
            | "Escape"
    ) {
        return false;
    }
    // A menu the mouse opened: the keyboard comes along.
    enter_bar(app, cx);
    // In the submenu: its lines; Left (or Escape) closes it alone, the keyboard back on its line.
    if app.app_menu.in_sub && app.app_menu.sub_popup.is_some() {
        match event.key {
            "ArrowLeft" | "Escape" => {
                close_sub(app, cx);
                let lit = app.app_menu.lit;
                light(app, cx, lit);
            }
            "Enter" | "NumpadEnter" | "Space" => {
                if let Some(l) = app.app_menu.sub_lit {
                    pick_sub(app, cx, l);
                }
            }
            "ArrowRight" => {}
            key => {
                let to = step(&app.app_menu.sub_lines, app.app_menu.sub_lit, key);
                light_sub(app, cx, to);
            }
        }
        return true;
    }
    let lit = app.app_menu.lit;
    let leads = lit
        .and_then(|l| app.app_menu.lines.get(l))
        .is_some_and(|(_, line)| line.sub.is_some());
    match event.key {
        "ArrowRight" if leads => open_sub(app, cx, lit.unwrap_or(0), true),
        "ArrowLeft" | "ArrowRight" => {
            if open != HAMBURGER {
                let to = app
                    .app_menu
                    .neighbour(open, if event.key == "ArrowLeft" { -1 } else { 1 });
                open_menu(app, cx, to, true);
            }
        }
        "Enter" | "NumpadEnter" | "Space" => {
            if let Some(l) = lit {
                pick(app, cx, l);
            }
        }
        "Escape" => {
            if open == HAMBURGER {
                leave_bar(app, cx);
            } else {
                close_menu(app, cx);
                app.app_menu.title = Some(open);
                let node = app.app_menu.title_node(open);
                cx.set_accessibility_focus(node);
            }
        }
        key => {
            // A submenu the mouse opened closes: the keyboard moves in its menu now.
            close_sub(app, cx);
            app.app_menu.keys_on();
            let to = step(&app.app_menu.lines, lit, key);
            light(app, cx, to);
        }
    }
    true
}
