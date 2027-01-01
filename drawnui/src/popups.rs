//! Popup windows: content shown over everything at a point or beside a rect, the way native menus
//! open (a context menu, a dropdown). A desktop host shows each one in a window of its own, which
//! may extend past the app's window; the browser and mobile hosts, and Wayland, draw it on the
//! canvas, kept inside it. Either way it is a root of the same tree: same state, fonts, GPU.

use skia_safe::{Point, Rect, Size};

use crate::tree::{ControlId, Cx, Detached};

/// A popup window opened with [`Cx::open_popup_window`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PopupId(pub(crate) u32);

impl PopupId {
    /// Its number: the `id` a host gets for its window (`PopupWindowRequest::id`,
    /// `App::popup_frame`, `Ui::draw_popup`).
    pub fn get(self) -> u32 {
        self.0
    }
}

/// Where a popup window opens from, in canvas points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupAnchor {
    /// A point (where a right click was): the popup's top-left corner is there. Where the screen
    /// ends it opens to the left of the point, or above it.
    Point(Point),
    /// A rect (the button a dropdown belongs to): the popup opens below it, left edges together.
    /// Where the screen ends it opens above it, or right edges together.
    Rect(Rect),
    /// A control: as `Rect`, with the rect the control was last drawn at (moved, scaled, scrolled).
    Control(ControlId),
}

impl From<Point> for PopupAnchor {
    fn from(point: Point) -> Self {
        PopupAnchor::Point(point)
    }
}

impl From<Rect> for PopupAnchor {
    fn from(rect: Rect) -> Self {
        PopupAnchor::Rect(rect)
    }
}

impl<T: crate::Control> From<crate::tree::Handle<T>> for PopupAnchor {
    fn from(handle: crate::tree::Handle<T>) -> Self {
        PopupAnchor::Control(handle.into())
    }
}

impl From<ControlId> for PopupAnchor {
    fn from(id: ControlId) -> Self {
        PopupAnchor::Control(id)
    }
}

impl PopupAnchor {
    /// The anchor in the canvas's pixels (`scale`), and whether it is a point.
    pub(crate) fn pixels(self, tree: &crate::tree::Tree, scale: f32) -> (Rect, bool) {
        match self {
            PopupAnchor::Point(p) => (Rect::from_xywh(p.x * scale, p.y * scale, 0.0, 0.0), true),
            PopupAnchor::Rect(r) => (Rect::new(r.left * scale, r.top * scale, r.right * scale, r.bottom * scale), false),
            PopupAnchor::Control(id) => {
                let rect = crate::ui::drawn_rect(tree, id).unwrap_or_default();
                // A control inside a popup with a window of its own is drawn in that window's
                // pixels at its own scale (its box inside the room the window keeps for the
                // shadow): brought to the canvas from the window's corner.
                let Some((_, own, offset)) = tree.popup_of(id).and_then(|p| p.window) else {
                    return (rect, false);
                };
                let k = scale / own.max(0.01);
                let left = offset.x + rect.left * k;
                let top = offset.y + rect.top * k;
                (Rect::from_xywh(left, top, rect.width() * k, rect.height() * k), false)
            }
        }
    }
}

/// How a popup window behaves. `PopupWindowOptions::default()`: sized to its content, closed by
/// a press outside it, Escape, the app losing the keyboard, or the app.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PopupWindowOptions {
    /// Its size in points; `None`: the size its content measures to. Never larger than the
    /// screen (the canvas, where it is drawn on the canvas).
    pub size: Option<Size>,
    /// It also closes once the mouse has left both it and the app's window (for 300 ms).
    pub close_on_pointer_leave: bool,
    /// Drawn on the app's canvas, inside it, also where the platform gives popups windows of their
    /// own (the desktop). The browser, phones and Wayland always draw popups on the canvas.
    pub on_canvas: bool,
    /// Its own window is drawn on the CPU instead of the GPU (Windows: a layered window with
    /// per-pixel alpha, so round corners and shadows show the desktop through them on any GPU).
    /// For small popups; a big one costs a CPU upload per frame. Ignored on the canvas.
    pub cpu: bool,
    /// Shows only, as a tooltip: takes no input (clicks go through its window), has no
    /// accessibility node, takes no keyboard focus and is not the popup Tab or Escape works on;
    /// a press outside it is not kept from the controls below.
    pub passive: bool,
    /// Where a passive popup goes ([`place_tooltip`]).
    pub tooltip: TooltipPlacement,
    /// Opens beside its anchor, as a submenu: its left edge at the anchor's right edge, tops
    /// level; where there is no room on the right, its right edge at the anchor's left edge; with
    /// room on neither side, on the side with more room. Moved up only as far as the screen needs
    /// ([`place_popup_beside`]). An anchor inside another popup (a control in it, or a point on
    /// it) counts with that popup's left and right edges, so a submenu lies next to its menu
    /// without covering it.
    pub beside: bool,
}

/// Where a passive popup (a tooltip) goes from its anchor ([`place_tooltip`]). Offsets in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TooltipPlacement {
    /// False: centered above the anchor, a control (below it where there is no room). True: below
    /// and to the right of the anchor, the pointer (above it where there is no room).
    pub at_cursor: bool,
    /// Moves it right (negative: left).
    pub offset_x: f32,
    /// Moves it down (negative: up); on the flipped side it moves the other way, so it keeps its
    /// distance from the anchor.
    pub offset_y: f32,
}

/// How long the mouse may be outside every window before `close_on_pointer_leave` closes.
pub(crate) const LEAVE_GRACE_MS: f64 = 300.0;

/// A popup the app shows in a window of its own, as a desktop host reads it from
/// [`crate::Host::popup_windows`] after every frame of the app's window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupWindowRequest {
    pub id: u32,
    /// Where it opens from, in the pixels of the app window's canvas: a point (`point`, zero
    /// size) or a rect it opens beside. The host places it with [`place_popup`] on the screen.
    pub anchor: Rect,
    pub point: bool,
    /// The size of its window, in points: the visible box and `margin` around it.
    pub size: Size,
    /// Room around the visible box, in points, for what its content draws outside it (a shadow):
    /// the host places the visible box at the anchor and the window that much further out.
    pub margin: crate::types::Thickness,
    /// Drawn on the CPU (`PopupWindowOptions::cpu`).
    pub cpu: bool,
    /// Takes no input: its window lets the mouse through (`PopupWindowOptions::passive`).
    pub passive: bool,
    /// Where it goes when passive (`PopupWindowOptions::tooltip`).
    pub tooltip: TooltipPlacement,
    /// Placed beside its anchor with [`place_popup_beside`] (`PopupWindowOptions::beside`); the
    /// anchor already carries the edges of the popup it opens from.
    pub beside: bool,
}

impl Popup {
    /// In a window of its own: the host makes popup windows and the app did not ask for the canvas.
    pub(crate) fn in_window(&self, windows_on: bool) -> bool {
        windows_on && !self.options.on_canvas
    }
}

/// A popup that closed, until `Ui::report_popups_closed` hears it.
pub(crate) struct Closed {
    pub(crate) id: PopupId,
    pub(crate) root: ControlId,
    pub(crate) opener: Option<ControlId>,
    pub(crate) focus_serial: u32,
}

pub(crate) struct Popup {
    pub(crate) id: u32,
    pub(crate) root: ControlId,
    pub(crate) anchor: PopupAnchor,
    pub(crate) options: PopupWindowOptions,
    /// Where the keyboard goes back when it closes: the control it opened from, else the control
    /// the keyboard was on as it opened.
    pub(crate) opener: Option<ControlId>,
    /// `Tree::app_focus_serial` as it opened.
    pub(crate) focus_serial: u32,
    /// In a window of its own, as the host placed it: its size in pixels, its scale, and its
    /// corner relative to the app window's canvas, in the canvas's pixels. `None`: on the canvas,
    /// or the window is not made yet.
    pub(crate) window: Option<(Size, f32, Point)>,
    /// Where it is laid out, in the pixels of what it is drawn on (on the canvas: where it shows;
    /// in its window: from 0, 0), and at what scale.
    pub(crate) rect: Rect,
    pub(crate) scale: f32,
    /// The size its content measured to, in points.
    pub(crate) wanted: Size,
    /// Room around the visible box in its window, points (`PopupWindowRequest::margin`).
    pub(crate) margin: crate::types::Thickness,
    /// What its window showed when last painted (`Ui::popup_needs_paint`).
    pub(crate) painted: Option<PaintKey>,
}

/// What a popup window's picture depends on: its content (the root's content epoch), the GPU
/// context, its place and scale, the control the focus ring is drawn around.
pub(crate) type PaintKey = (u32, u32, Rect, f32, Option<ControlId>);

/// Where a popup of `size` goes for `anchor` (both pixels) inside `bounds` (the screen's work
/// area, or the canvas): at the anchor's corner, flipped to the other side of the anchor where it
/// does not fit, then moved and cut to stay inside. The rect is whole pixels.
pub fn place_popup(anchor: Rect, point: bool, size: Size, bounds: Rect) -> Rect {
    let (w, h) = (size.width.min(bounds.width()).max(0.0), size.height.min(bounds.height()).max(0.0));
    let mut left = anchor.left;
    if left + w > bounds.right {
        left = if point { anchor.left - w } else { anchor.right - w };
    }
    let mut top = anchor.bottom;
    if top + h > bounds.bottom {
        top = anchor.top - h;
    }
    let left = left.clamp(bounds.left, bounds.right - w).round();
    let top = top.clamp(bounds.top, bounds.bottom - h).round();
    Rect::from_xywh(left, top, w.round(), h.round())
}

/// Where a popup of `size` goes beside `anchor` (both pixels) inside `bounds`: its left edge at
/// the anchor's right edge; where that does not fit, its right edge at the anchor's left edge;
/// where neither fits, on the side with more room. Tops level, moved only to stay inside. Whole
/// pixels.
pub fn place_popup_beside(anchor: Rect, size: Size, bounds: Rect) -> Rect {
    let (w, h) = (size.width.min(bounds.width()).max(0.0), size.height.min(bounds.height()).max(0.0));
    let (right, left) = (bounds.right - anchor.right, anchor.left - bounds.left);
    let x = if w <= right || (w > left && right >= left) { anchor.right } else { anchor.left - w };
    let x = x.clamp(bounds.left, bounds.right - w).round();
    let y = anchor.top.clamp(bounds.top, bounds.bottom - h).round();
    Rect::from_xywh(x, y, w.round(), h.round())
}

/// The anchor of a `beside` popup, pixels: where it lies inside another popup (a control in it,
/// or a point on it), its left and right edges become that popup's, so the new one opens next to
/// the whole panel. `popups` = the popups that may hold it.
pub(crate) fn beside_anchor(popups: &[Popup], tree: &crate::tree::Tree, anchor: PopupAnchor, rect: Rect, windows_on: bool, scale: f32) -> Rect {
    // A popup's box on the canvas, pixels: in its window, brought over from the window's corner.
    let panel = |q: &Popup| match q.window {
        Some((_, own, at)) if q.in_window(windows_on) => {
            let k = scale / own.max(0.01);
            Rect::new(at.x + q.rect.left * k, at.y + q.rect.top * k, at.x + q.rect.right * k, at.y + q.rect.bottom * k)
        }
        _ => q.rect,
    };
    let host = match anchor {
        PopupAnchor::Control(mut id) => {
            while let Some(parent) = tree.parent(id) {
                id = parent;
            }
            popups.iter().find(|q| q.root == id)
        }
        _ => popups.iter().rev().find(|q| !q.options.passive && skia_safe::Contains::contains(&panel(q), Point::new(rect.left, rect.top))),
    };
    match host {
        Some(q) => {
            let p = panel(q);
            Rect::new(p.left, rect.top, p.right, rect.bottom)
        }
        None => rect,
    }
}

/// Where a tooltip goes, in pixels, inside `bounds`. `scale` = pixels per point.
/// The popup may keep room around its visible box (a shadow); the anchor carries it, so the gaps
/// are measured from the visible box:
/// - attached to a control: the visible box centered over it, 6 points above it, 6 points below it
///   where there is no room above. `anchor` = the control's drawn rect with its top moved down and
///   its bottom moved up by the room (a control lower than twice the room gives top below bottom).
/// - `at_cursor`: the visible box's top-left corner 4 points right of and 20 points below the
///   pointer, its bottom 6 points above the pointer where there is no room below. `anchor` = the
///   pointer grown by the room on every side.
///
/// The offsets are added; the vertical one is mirrored on the flipped side.
pub fn place_tooltip(anchor: Rect, placement: TooltipPlacement, scale: f32, size: Size, bounds: Rect) -> Rect {
    let (w, h) = (size.width.min(bounds.width()).max(0.0), size.height.min(bounds.height()).max(0.0));
    let (gap, dx, dy) = (6.0 * scale, placement.offset_x * scale, placement.offset_y * scale);
    let (left, top) = if placement.at_cursor {
        let below = anchor.top + 20.0 * scale + dy;
        (anchor.left + 4.0 * scale + dx, if below + h > bounds.bottom { anchor.bottom - gap - h - dy } else { below })
    } else {
        let above = anchor.top - gap - h + dy;
        (anchor.center_x() - w / 2.0 + dx, if above < bounds.top { anchor.bottom + gap - dy } else { above })
    };
    let left = left.clamp(bounds.left, bounds.right - w).round();
    let top = top.clamp(bounds.top, bounds.bottom - h).round();
    Rect::from_xywh(left, top, w.round(), h.round())
}

impl Cx<'_> {
    /// Shows `content` over everything, opening from `anchor` (canvas points) the way native menus
    /// do. A desktop host gives it a window of its own (frameless, on top, no taskbar entry, it
    /// does not take the activation from the app's window), which may extend past the app's
    /// window; elsewhere it is drawn on the canvas. It closes with a press outside it, Escape,
    /// the app losing the keyboard, [`Cx::close_popup_window`], and with the options.
    pub fn open_popup_window(&mut self, content: impl Into<Detached>, anchor: impl Into<PopupAnchor>, options: PopupWindowOptions) -> PopupId {
        let tree = &mut *self.tree;
        let main = tree.root;
        let root = tree.mount(None, content);
        tree.root = main;
        tree.popup_next_id += 1;
        let id = tree.popup_next_id;
        let anchor = anchor.into();
        let opener = match anchor {
            PopupAnchor::Control(control) => Some(control),
            _ => tree.accessibility_focused,
        };
        let popup = Popup {
            id,
            root,
            anchor,
            options,
            opener,
            focus_serial: tree.app_focus_serial,
            window: None,
            rect: Rect::default(),
            scale: 1.0,
            wanted: Size::default(),
            margin: crate::types::Thickness::ZERO,
            painted: None,
        };
        tree.popups.push(popup);
        tree.needs_frame = true;
        PopupId(id)
    }

    /// Closes the popup window (nothing when it is closed already).
    pub fn close_popup_window(&mut self, id: PopupId) {
        self.tree.close_popup(id.0);
    }

    /// Closes every popup window.
    pub fn close_popup_windows(&mut self) {
        while let Some(id) = self.tree.popups.last().map(|p| p.id) {
            self.tree.close_popup(id);
        }
    }

    /// The popup window is still open.
    pub fn is_popup_window_open(&self, id: PopupId) -> bool {
        self.tree.popups.iter().any(|p| p.id == id.0)
    }
}

impl crate::tree::Tree {
    pub(crate) fn close_popup(&mut self, id: u32) {
        let Some(index) = self.popups.iter().position(|p| p.id == id) else { return };
        let popup = self.popups.remove(index);
        // Off the screen now: the handler that closed it may go on with a call that blocks (a
        // file dialog), and the host takes the window away only after the frame.
        if let Some(hide) = self.hide_popup_window.as_mut() {
            hide(popup.id);
        }
        if !popup.options.passive {
            self.popups_closed.push(crate::popups::Closed { id: PopupId(popup.id), root: popup.root, opener: popup.opener, focus_serial: popup.focus_serial });
        }
        self.removals.push(popup.root);
        self.needs_frame = true;
    }

    /// The popup whose content `id` is part of.
    pub(crate) fn popup_of(&self, mut id: ControlId) -> Option<&Popup> {
        while let Some(parent) = self.parent(id) {
            id = parent;
        }
        self.popups.iter().find(|p| p.root == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { left: 0.0, top: 0.0, right: 1000.0, bottom: 800.0 };

    #[test]
    fn a_popup_opens_at_the_point_and_flips_where_the_screen_ends() {
        let at = |x, y| Rect::from_xywh(x, y, 0.0, 0.0);
        let size = Size::new(200.0, 300.0);
        assert_eq!(place_popup(at(100.0, 100.0), true, size, SCREEN), Rect::from_xywh(100.0, 100.0, 200.0, 300.0));
        // Right edge: to the left of the point; bottom: above it.
        assert_eq!(place_popup(at(900.0, 700.0), true, size, SCREEN), Rect::from_xywh(700.0, 400.0, 200.0, 300.0));
        // No room on either side: kept inside, cut to the screen.
        assert_eq!(place_popup(at(100.0, 200.0), true, Size::new(200.0, 900.0), SCREEN), Rect::from_xywh(100.0, 0.0, 200.0, 800.0));
    }

    #[test]
    fn a_dropdown_opens_below_its_rect_else_above_or_right_aligned() {
        let button = Rect::from_xywh(850.0, 600.0, 120.0, 30.0);
        let size = Size::new(200.0, 300.0);
        assert_eq!(place_popup(Rect::from_xywh(100.0, 100.0, 120.0, 30.0), false, size, SCREEN), Rect::from_xywh(100.0, 130.0, 200.0, 300.0));
        assert_eq!(place_popup(button, false, size, SCREEN), Rect::from_xywh(770.0, 300.0, 200.0, 300.0));
    }
}
