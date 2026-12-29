//! The control tree: an arena of nodes addressed by generational ids. Parents and children hold
//! ids, never references. Builders make detached subtrees; `Tree::mount` moves them in.

use std::any::{Any, type_name};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::ops::Deref;

use skia_safe::{Color, Matrix, Point, Rect, Size};

use crate::animators::Animator;
use crate::control::{Control, part, part_mut};
use crate::paint::{CachedObject, PaintCache};
use crate::types::{CacheType, Dirty, IntoProp, LayoutOptions, LockTouch, SkiaGradient, Thickness};

// ---------------------------------------------------------------- ids

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ControlId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl ControlId {
    /// The id as one number, for a tool that sends it elsewhere (DrawnUI Designer).
    pub fn to_bits(self) -> u64 {
        (self.generation as u64) << 32 | self.index as u64
    }

    /// The id `to_bits` gave. An id of a control that is gone finds nothing in the tree.
    pub fn from_bits(bits: u64) -> ControlId {
        ControlId { index: bits as u32, generation: (bits >> 32) as u32 }
    }
}

thread_local! {
    // (generation per index, free indices). Builders have no tree to ask, so ids come from here.
    // ponytail: one allocator per thread shared by every Tree, so a second tree gets sparse slots,
    // and a Build dropped unmounted leaks its index. Move it into the tree when either matters.
    static IDS: RefCell<(Vec<u32>, Vec<u32>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

fn reserve_id() -> ControlId {
    IDS.with_borrow_mut(|(generations, free)| {
        let index = free.pop().unwrap_or_else(|| {
            generations.push(0);
            generations.len() as u32 - 1
        });
        ControlId { index, generation: generations[index as usize] }
    })
}

fn release_id(id: ControlId) {
    IDS.with_borrow_mut(|(generations, free)| {
        generations[id.index as usize] += 1;
        free.push(id.index);
    })
}

/// Typed, copyable reference to a control. `Default` points at nothing.
pub struct Handle<T>(ControlId, PhantomData<fn() -> T>);

impl<T> Handle<T> {
    pub fn id(self) -> ControlId {
        self.0
    }
}
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> Default for Handle<T> {
    fn default() -> Self {
        Handle(ControlId { index: u32::MAX, generation: 0 }, PhantomData)
    }
}
// Hot reload hands the app state to the new code as JSON: a handle is not data, it is written as
// nothing and read back pointing at nothing, until the rebuilt tree assigns it again.
#[cfg(feature = "hot-reload")]
impl<T> serde::Serialize for Handle<T> {
    fn serialize<Z: serde::Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
        serializer.serialize_unit()
    }
}
#[cfg(feature = "hot-reload")]
impl<'de, T> serde::Deserialize<'de> for Handle<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer)?;
        Ok(Handle::default())
    }
}
impl<T> From<Handle<T>> for ControlId {
    fn from(h: Handle<T>) -> Self {
        h.0
    }
}

// ---------------------------------------------------------------- node

/// State every control has: the common properties and the layout results.
#[derive(Debug)]
pub struct Base {
    pub p: ControlProps,
    /// `accessibility_modal`: while it is the active modal, accessibility and Tab keep to it.
    pub(crate) accessibility_modal: bool,
    /// Measured size in pixels, margin included.
    pub measured: Size,
    /// Where the control draws, in pixels (DrawingRect).
    pub rect: Rect,
    /// Pixels per point used by the last measure (RenderingScale).
    pub scale: f32,
    pub(crate) need_measure: bool,
    pub(crate) need_arrange: bool,
    pub(crate) last_constraints: (f32, f32),
    pub(crate) last_destination: Rect,
    /// Grows whenever the pixels of this subtree may have changed; caches compare against it.
    pub(crate) content_epoch: u32,
    /// Grows when the control itself changed (DRAW, MEASURE), not what is below it: a backdrop
    /// over it tells from it that its own paint changed.
    pub(crate) own_epoch: u32,
    /// Laid out at a scale of its own (`LayoutCx::measure_child_scaled`): drawn only into
    /// pictures (`PaintCx::record_child`), never on screen, not hit, not in accessibility.
    pub(crate) offscreen: bool,
    pub(crate) dirty: Dirty,
    /// Pixels the children are moved by at paint time (a scroll's viewport offset). Layout does
    /// not see it: children keep their rects, only drawing and hit testing shift.
    pub content_offset: Point,
    /// The control arranges by what is visible (a virtualized list): it is arranged again
    /// whenever an ancestor's `content_offset` changes.
    pub(crate) tracks_viewport: bool,
    /// The item a recycled cell shows (DrawnUI ContextIndex); `None` for every other control.
    pub context_index: Option<usize>,
    /// AutoCache (`Control::auto_cache_operations`): the control draws with `Operations` now
    /// instead of the `use_cache` the app set, which is never written (`Base::cache_type`).
    pub(crate) auto_operations: bool,
    /// The control is a SkiaScroll, known also while its own hooks run (its kind is out of the
    /// tree then, during the arrange of its content).
    pub(crate) is_scroll: bool,
    /// Pixels the content above the visible rows of a virtualized list grew by during its last
    /// arrange. A scroll takes it right after arranging its content (`LayoutCx::take_viewport_shift`)
    /// and moves its offset back by it, so the rows on screen stay where they are.
    pub viewport_shift: f32,
    /// Effects attached to the control (DrawnUI VisualEffects): `Build::visual_effect`,
    /// `Mut::add_visual_effect`. Empty for most controls; an empty list allocates nothing.
    pub visual_effects: Vec<Box<dyn crate::effects::SkiaEffect>>,
    /// The mouse is over the control and it takes hover (`is_hovered`).
    pub(crate) hovered: bool,
}

impl Base {
    /// The mouse is over the control and it takes hover (DrawnUI IsHovered): true on every
    /// control under the pointer that takes hover, a card and the button inside it alike.
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// Grows whenever what this control or anything below it paints may have changed: a picture
    /// of the subtree (`PaintCx::record_child`) made at an older value is stale.
    pub fn content_epoch(&self) -> u32 {
        self.content_epoch
    }
}

impl Default for Base {
    fn default() -> Self {
        Self {
            p: ControlProps::default(),
            accessibility_modal: false,
            measured: Size::default(),
            rect: Rect::default(),
            scale: 1.0,
            need_measure: true,
            need_arrange: true,
            last_constraints: (f32::NAN, f32::NAN),
            last_destination: Rect::default(),
            content_epoch: 0,
            own_epoch: 0,
            offscreen: false,
            dirty: Dirty::NONE,
            content_offset: Point::default(),
            tracks_viewport: false,
            context_index: None,
            auto_operations: false,
            is_scroll: false,
            viewport_shift: 0.0,
            visual_effects: Vec::new(),
            hovered: false,
        }
    }
}

pub(crate) type Observer = Box<dyn FnMut(Raw<'_>, &dyn Any)>;
pub(crate) type Tapped = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>)>;

#[derive(Default)]
pub(crate) struct Handlers {
    pub observers: Vec<Observer>,
    pub tapped: Option<Tapped>,
    /// The rarer handlers (long press, context menu, keys, focus), boxed together so a node
    /// without them stays small.
    pub input: Option<Box<crate::ui::InputHandlers>>,
}

impl Handlers {
    /// A tap does something here: `on_tapped` or an `on_taps` series.
    pub(crate) fn taps(&self) -> bool {
        self.tapped.is_some() || self.input.as_ref().is_some_and(|i| !i.multi_taps.is_empty())
    }
}

pub struct Node {
    pub(crate) id: ControlId,
    pub(crate) parent: Option<ControlId>,
    pub(crate) children: Vec<ControlId>,
    /// A part its parent made itself (a toggle's look), not a child the app put there: the
    /// children operations (insert, move, replace, clear) leave it in its place (C# a subview
    /// that is not an `IsChildrenItem`).
    pub(crate) part: bool,
    /// Made by the engine for itself (`Tree::is_internal`).
    #[cfg(feature = "designer")]
    pub(crate) internal: bool,
    pub base: Base,
    /// `None` only while one of its own hooks runs.
    pub(crate) kind: Option<Box<dyn Control>>,
    pub(crate) handlers: Handlers,
}

/// What painting keeps per node. The only state a paint pass writes.
#[derive(Default)]
pub(crate) struct RenderSlot {
    pub cache: Option<CachedObject>,
    pub cache_epoch: u32,
    /// The item of a recycled list the ImageDoubleBuffered bitmap shows (`item_of`).
    pub cache_item: Option<usize>,
    /// Transform applied at the last paint, canvas space. Gestures map through its inverse.
    pub matrix: Option<Matrix>,
    /// Times the cache was recorded. Diagnostics: tests prove with it that a change did not re-record.
    pub records: u32,
    /// Effects margin of the control and its descendants, pixels, with the `content_epoch` and
    /// scale it was computed for (DrawnUI AggregatedEffectsMarginPixels).
    pub effects: Option<(u32, f32, Thickness)>,
    /// Shaders, paths and filters the control's paint reuses between frames.
    pub paints: Option<Box<PaintCache>>,
}

// ---------------------------------------------------------------- write access

/// Untyped write access to one control, handed to erased handlers.
pub(crate) struct Raw<'a> {
    pub id: ControlId,
    pub control: &'a mut dyn Control,
    pub base: &'a mut Base,
    pub queue: &'a mut Vec<ControlId>,
}

impl<'a> Raw<'a> {
    /// The same access for a shorter time: several handlers in a row.
    pub(crate) fn reborrow(&mut self) -> Raw<'_> {
        Raw { id: self.id, control: &mut *self.control, base: &mut *self.base, queue: &mut *self.queue }
    }

    pub(crate) fn typed<T: Control>(self) -> Mut<'a, T> {
        let control = part_mut::<T>(self.control).expect("handler bound to its own control type");
        Mut { id: self.id, control, base: self.base, queue: self.queue }
    }

    /// Write access to the control whatever its type (a handler of an effect).
    pub(crate) fn any(self) -> Mut<'a, dyn Control> {
        Mut { id: self.id, control: self.control, base: self.base, queue: self.queue }
    }
}

/// Write access to a mounted control. Setters compare, and mark the control dirty on a change.
/// Dereferences to the control for reading. `Mut<dyn Control>` reaches the common properties of
/// a control of any type.
pub struct Mut<'a, T: ?Sized> {
    id: ControlId,
    control: &'a mut T,
    base: &'a mut Base,
    queue: &'a mut Vec<ControlId>,
}

impl<T: ?Sized> Mut<'_, T> {
    pub fn id(&self) -> ControlId {
        self.id
    }

    /// See `Build::accessibility_modal`.
    pub fn set_accessibility_modal(&mut self, on: bool) {
        if self.base.accessibility_modal != on {
            self.base.accessibility_modal = on;
            register_modal(self.id, on);
        }
    }
    pub fn base(&self) -> &Base {
        self.base
    }
    /// Write access to the common state. Call `mark` after changing anything.
    pub(crate) fn base_mut(&mut self) -> &mut Base {
        self.base
    }
    /// For property setters (the `props!` macro). Call `mark` after changing anything.
    pub fn control_mut(&mut self) -> &mut T {
        self.control
    }
    /// Sets scale_x and scale_y together (DrawnUI `Scale`).
    pub fn set_scale(&mut self, v: impl IntoProp<f32>) {
        let v = v.into_prop();
        self.set_scale_x(v);
        self.set_scale_y(v);
    }
    pub fn mark(&mut self, dirty: Dirty) {
        if dirty.is_empty() {
            return;
        }
        if self.base.dirty.is_empty() {
            self.queue.push(self.id);
        }
        self.base.dirty |= dirty;
    }
}

impl<T: ?Sized> Deref for Mut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.control
    }
}

// ---------------------------------------------------------------- common properties

/// Declares the properties every control has: the `ControlProps` struct, a builder method on
/// every `Build<T>` and a setter on every `Mut<T>`.
macro_rules! base_props {
    ($($(#[$doc:meta])* $name:ident / $setter:ident : $ty:ty = $default:expr, $dirty:ident;)*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct ControlProps { $($(#[$doc])* pub $name: $ty,)* }

        crate::__prop_table!(ControlProps, ControlBuild, ControlSet { $($name / $setter : $ty = $default, $dirty;)* });

        impl Default for ControlProps {
            fn default() -> Self { Self { $($name: $default,)* } }
        }

        impl<T: Control> Build<T> {
            $($(#[$doc])* pub fn $name(mut self, v: impl IntoProp<$ty>) -> Self {
                self.base.p.$name = v.into_prop();
                self
            })*
        }

        impl<T: ?Sized> Mut<'_, T> {
            $(pub fn $setter(&mut self, v: impl IntoProp<$ty>) {
                let v = v.into_prop();
                if self.base.p.$name != v {
                    self.base.p.$name = v;
                    self.mark(Dirty::$dirty);
                }
            })*
        }
    };
}

base_props! {
    horizontal_options / set_horizontal_options: LayoutOptions = LayoutOptions::Start, MEASURE;
    vertical_options / set_vertical_options: LayoutOptions = LayoutOptions::Start, MEASURE;
    /// Points; -1 = auto.
    width_request / set_width_request: f32 = -1.0, MEASURE;
    height_request / set_height_request: f32 = -1.0, MEASURE;
    minimum_width_request / set_minimum_width_request: f32 = -1.0, MEASURE;
    minimum_height_request / set_minimum_height_request: f32 = -1.0, MEASURE;
    maximum_width_request / set_maximum_width_request: f32 = -1.0, MEASURE;
    maximum_height_request / set_maximum_height_request: f32 = -1.0, MEASURE;
    margin / set_margin: Thickness = Thickness::ZERO, MEASURE;
    padding / set_padding: Thickness = Thickness::ZERO, MEASURE;
    /// 0 = off; positive = square of the larger side, negative = square of the smaller one.
    lock_ratio / set_lock_ratio: f32 = 0.0, MEASURE;
    horizontal_fill_ratio / set_horizontal_fill_ratio: f32 = 1.0, MEASURE;
    vertical_fill_ratio / set_vertical_fill_ratio: f32 = 1.0, MEASURE;
    /// The column in a Grid parent.
    column / set_column: i32 = 0, MEASURE;
    row / set_row: i32 = 0, MEASURE;
    column_span / set_column_span: i32 = 1, MEASURE;
    row_span / set_row_span: i32 = 1, MEASURE;
    is_visible / set_is_visible: bool = true, MEASURE_VISIBILITY;
    /// Points beyond the visible area, on each side, that still count as visible for a control
    /// that realizes only what is visible.
    virtualisation_inflated / set_virtualisation_inflated: f32 = 0.0, MEASURE;
    background_color / set_background_color: Option<Color> = None, DRAW;
    /// Painted instead of the plain background color. On a SkiaLabel it goes to one place: the
    /// background when the label has one (a background color with alpha above 0), where the glyphs
    /// keep `text_color`; else the glyphs.
    fill_gradient / set_fill_gradient: Option<Box<SkiaGradient>> = None, DRAW;
    use_cache / set_use_cache: CacheType = CacheType::None, DRAW;
    /// For the cell of a recycled list: when the cell is bound to another item, its
    /// ImageDoubleBuffered bitmaps show the placeholder until the new item's are made. False keeps
    /// showing the last pixels meanwhile, for lists where the next item looks the same or is a
    /// neighbour, such as a chat.
    destroy_cache_on_context_change / set_destroy_cache_on_context_change: bool = true, NONE;
    is_clipped_to_bounds / set_is_clipped_to_bounds: bool = false, REPAINT;
    /// True: `is_clipped_to_bounds` cuts at the control's rectangle, and overlay effects such as
    /// the ripple are clipped to the control's shape. False: that clip grows by what children paint
    /// outside, so a child's shadow stays, and overlays are not clipped.
    clip_effects / set_clip_effects: bool = true, REPAINT;
    translation_x / set_translation_x: f32 = 0.0, REPAINT;
    translation_y / set_translation_y: f32 = 0.0, REPAINT;
    /// Depth in points: positive comes toward the viewer and draws bigger, negative goes away and
    /// draws smaller, turned or flat (scale 576 / (576 - z)).
    translation_z / set_translation_z: f32 = 0.0, REPAINT;
    /// Degrees, around the anchor.
    rotation / set_rotation: f32 = 0.0, REPAINT;
    /// Degrees around the horizontal axis through the anchor, seen with perspective: the top goes
    /// away from the viewer for positive values.
    rotation_x / set_rotation_x: f32 = 0.0, REPAINT;
    /// Degrees around the vertical axis through the anchor, seen with perspective.
    rotation_y / set_rotation_y: f32 = 0.0, REPAINT;
    /// Degrees around the axis toward the viewer, applied after `rotation_x` and `rotation_y`, the
    /// same way `rotation` turns.
    rotation_z / set_rotation_z: f32 = 0.0, REPAINT;
    scale_x / set_scale_x: f32 = 1.0, REPAINT;
    scale_y / set_scale_y: f32 = 1.0, REPAINT;
    skew_x / set_skew_x: f32 = 0.0, REPAINT;
    skew_y / set_skew_y: f32 = 0.0, REPAINT;
    anchor_x / set_anchor_x: f32 = 0.5, REPAINT;
    anchor_y / set_anchor_y: f32 = 0.5, REPAINT;
    opacity / set_opacity: f32 = 1.0, REPAINT;
    /// Paint-time offset in points; a cached control is blitted at the offset with no matrix.
    left / set_left: f32 = 0.0, REPAINT;
    top / set_top: f32 = 0.0, REPAINT;
    /// Higher draws later and receives gestures first.
    z_index / set_z_index: i32 = 0, REPAINT;
    input_transparent / set_input_transparent: bool = false, NONE;
    /// A change of this control's size never changes the layout around it (DrawnUI
    /// IsParentIndependent): it is measured and arranged again on its own, in the box it had, and
    /// its parents only draw again. For overlays and readouts that change often (an FPS label).
    is_parent_independent / set_is_parent_independent: bool = false, NONE;
    block_gestures_below / set_block_gestures_below: bool = false, NONE;
    /// Makes the control follow the mouse: `is_hovered` and `on_hovered` change while it is over
    /// the control. `None` = the control's default: on for buttons, sliders, toggles, radio
    /// buttons, carousels and drawers. A tap handler alone does not turn it on.
    receives_hover / set_receives_hover: Option<bool> = None, NONE;
    lock_children_gestures / set_lock_children_gestures: LockTouch = LockTouch::Disabled, NONE;
    /// Color of touch feedback effects (the ripple).
    touch_effect_color / set_touch_effect_color: Color = Color::WHITE, NONE;
    /// Feedback played where a tap lands when the control's tapped handler runs: `Ripple` in
    /// `touch_effect_color`.
    animation_tapped / set_animation_tapped: crate::controls::button::SkiaTouchAnimation = crate::controls::button::SkiaTouchAnimation::None, NONE;
    /// Milliseconds of the tap feedback; 0 = the animator's default (500 for the ripple).
    animation_tapped_speed / set_animation_tapped_speed: f32 = 0.0, NONE;
    tag / set_tag: String = String::new(), NONE;
    /// A tap makes the control `Ui::focused`; false: a tap on it leaves the focus where it is.
    /// Controls that take focus themselves call `GestureCx::focus`.
    can_be_focused / set_can_be_focused: bool = false, NONE;
    /// While focused, a tap on another control or on nothing does not take the focus away.
    lock_focus / set_lock_focus: bool = false, NONE;
    /// ARIA role (`Aria::BUTTON`, ...); set, the control is in the accessibility tree.
    /// `Aria::PRESENTATION` keeps it out even when a default applies.
    accessibility_role / set_accessibility_role: std::borrow::Cow<'static, str> = std::borrow::Cow::Borrowed(""), NONE;
    /// Spoken label; empty = the control's own text (`Control::accessibility_label`).
    accessibility_label / set_accessibility_label: String = String::new(), NONE;
    accessibility_hint / set_accessibility_hint: String = String::new(), NONE;
    /// Shown in a small bubble when the mouse rests on the control; empty: none.
    tooltip / set_tooltip: String = String::new(), NONE;
    /// Tab stop and activation in the overlay; unset = true when the control has a tapped handler.
    accessibility_can_interact / set_accessibility_can_interact: Option<bool> = None, NONE;
    /// aria-pressed / aria-checked for toggles; `None` = not a toggle.
    accessibility_is_pressed / set_accessibility_is_pressed: Option<bool> = None, NONE;
    /// aria-expanded: the menu or list this control opens is open (`Some(true)`) or closed
    /// (`Some(false)`), as a menu bar title or a dropdown button; `None` = it opens nothing.
    accessibility_is_expanded / set_accessibility_is_expanded: Option<bool> = None, NONE;
    /// Lets people select and copy the text: drag with the mouse, also across labels, double click
    /// a word, or long press on touch. Ctrl+C or Cmd+C copies; a right click or long press raises
    /// the context menu. Off by default. Leave it off on controls that react to gestures.
    // Port: C# AccessibilityTextSelectable
    accessibility_text_selectable / set_accessibility_text_selectable: bool = false, NONE;
    /// aria-live: `Aria::LIVE_POLITE` or `Aria::LIVE_ASSERTIVE`; changes are announced.
    accessibility_live / set_accessibility_live: std::borrow::Cow<'static, str> = std::borrow::Cow::Borrowed(""), NONE;
    /// On an arrow-key group (a menu, a list): the arrow keys go round, from the last item to the
    /// first and back, as native menus do. Off: they stop at the ends.
    keyboard_wrap / set_keyboard_wrap: bool = false, NONE;
}

impl<T: Control> Build<T> {
    /// Fills the parent on both axes.
    pub fn fill(self) -> Self {
        self.horizontal_options(LayoutOptions::Fill).vertical_options(LayoutOptions::Fill)
    }
    pub fn fill_x(self) -> Self {
        self.horizontal_options(LayoutOptions::Fill)
    }
    pub fn fill_y(self) -> Self {
        self.vertical_options(LayoutOptions::Fill)
    }
    pub fn center(self) -> Self {
        self.horizontal_options(LayoutOptions::Center).vertical_options(LayoutOptions::Center)
    }
    /// Sets scale_x and scale_y together.
    pub fn scale(self, v: impl IntoProp<f32>) -> Self {
        let v = v.into_prop();
        self.scale_x(v).scale_y(v)
    }
}

impl ControlProps {
    /// DrawnUI `Scale`: the smaller of scale_x and scale_y (set both with `scale` / `set_scale`).
    pub fn scale(&self) -> f32 {
        self.scale_x.min(self.scale_y)
    }
}

// ---------------------------------------------------------------- builder

/// A control under construction. Its id is reserved already, so `assign` hands out a real handle.
pub struct Build<T: Control> {
    id: ControlId,
    pub(crate) base: Base,
    control: T,
    children: Vec<Detached>,
    pub(crate) handlers: Handlers,
    /// Made by the engine for itself (`Tree::is_internal`).
    #[cfg(feature = "designer")]
    internal: bool,
}

/// A type-erased subtree, ready to mount.
pub struct Detached {
    id: ControlId,
    base: Base,
    control: Box<dyn Control>,
    children: Vec<Detached>,
    handlers: Handlers,
    #[cfg(feature = "designer")]
    internal: bool,
}

impl Detached {
    /// Marks the subtree as made by the engine for itself.
    #[cfg(feature = "designer")]
    fn mark_internal(&mut self) {
        self.internal = true;
        for child in &mut self.children {
            child.mark_internal();
        }
    }
}

impl<T: Control> From<Build<T>> for Detached {
    fn from(b: Build<T>) -> Self {
        Detached {
            id: b.id,
            base: b.base,
            control: Box::new(b.control),
            children: b.children,
            handlers: b.handlers,
            #[cfg(feature = "designer")]
            internal: b.internal,
        }
    }
}

/// Work for the start of the next frame, with the app state (`Cx::postpone_before_draw`).
pub(crate) type Postponed = Box<dyn FnOnce(&mut dyn Any, &mut Cx<'_>)>;
/// Gets the next drawn frame's picture (`Cx::take_screenshot`).
pub(crate) type ScreenshotFn = Box<dyn FnOnce(&mut dyn Any, crate::ui::Screenshot, &mut Cx<'_>)>;

// The engine is not generic over the app state: handlers get it as `dyn Any` and downcast here.
pub(crate) fn wrong_state<S>() -> ! {
    panic!("handler expects app state `{}`", type_name::<S>())
}

/// For add-on controls: the app state a stored handler was written for, from the erased state the
/// engine passes around (`with_control`, frame functions). Panics, naming the type, when the app
/// state is another type.
pub fn downcast_state<S: Any>(state: &mut dyn Any) -> &mut S {
    state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>())
}

impl<T: Control> Build<T> {
    pub fn new(control: T) -> Self {
        Build {
            id: reserve_id(),
            base: Base::default(),
            control,
            children: Vec::new(),
            handlers: Handlers::default(),
            #[cfg(feature = "designer")]
            internal: false,
        }
    }

    pub fn id(&self) -> ControlId {
        self.id
    }

    /// For property builders (the `props!` macro).
    pub fn control_mut(&mut self) -> &mut T {
        &mut self.control
    }

    /// Stores a typed handle to this control.
    pub fn assign(self, slot: &mut Handle<T>) -> Self {
        *slot = Handle(self.id, PhantomData);
        self
    }

    pub(crate) fn handle(&self) -> Handle<T> {
        Handle(self.id, PhantomData)
    }

    /// Runs once at mount and again whenever the app state may have changed.
    pub fn observe<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, T>, &S) + 'static) -> Self {
        self.handlers.observers.push(Box::new(move |raw, state| {
            let state = state.downcast_ref::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut raw.typed(), state)
        }));
        self
    }

    pub fn on_tapped<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, T>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        self.handlers.tapped = Some(Box::new(move |raw, state, cx| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>());
            f(&mut raw.typed(), state, cx)
        }));
        self
    }

    pub(crate) fn push_child(&mut self, child: impl Into<Detached>) {
        self.children.push(child.into());
    }

    /// A control the engine makes for itself (a button's caption, a shell's bar), without the
    /// children it holds (the app's content in a wrapper) (`Tree::is_internal`).
    #[cfg_attr(not(feature = "designer"), allow(unused_mut))]
    pub(crate) fn internal(mut self) -> Self {
        #[cfg(feature = "designer")]
        {
            self.internal = true;
        }
        self
    }

    /// `internal` for the whole subtree: all of it is the engine's.
    #[cfg_attr(not(feature = "designer"), allow(unused_mut))]
    pub(crate) fn internal_tree(mut self) -> Self {
        #[cfg(feature = "designer")]
        {
            self.internal = true;
            for child in &mut self.children {
                child.mark_internal();
            }
        }
        self
    }
}

impl<T: Control> Build<T> {
    /// ARIA aria-modal (DrawnUI `AccessibilityModal`): while this control shows (no hidden or
    /// transparent ancestor, drawn in the last frame), screen readers and Tab keep to it and the
    /// popup windows open: what is under it leaves the accessibility tree until it goes. With
    /// several, the one drawn on top wins. The keyboard, when in use, moves to its first item, and
    /// goes back where it was when it goes. Its node is read as a modal dialog (role `dialog` unless
    /// it has a role). Input is not touched: a backdrop under it keeps taps from the page.
    pub fn accessibility_modal(mut self, on: bool) -> Self {
        self.base.accessibility_modal = on;
        register_modal(self.id, on);
        self
    }
}

impl Base {
    /// The cache type the control draws with: `Operations` while AutoCache asks for it (a resting
    /// scroll, a moving drawer), else the app's `use_cache` resolved.
    pub fn cache_type(&self) -> CacheType {
        if self.auto_operations { CacheType::Operations } else { self.p.use_cache.resolved() }
    }

    /// `Build::accessibility_modal`.
    pub fn accessibility_modal(&self) -> bool {
        self.accessibility_modal
    }
}

thread_local! {
    /// Controls flagged `accessibility_modal` (on this thread): empty, nothing is ever checked.
    pub(crate) static MODALS: std::cell::RefCell<Vec<ControlId>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn register_modal(id: ControlId, on: bool) {
    MODALS.with_borrow_mut(|modals| {
        if on {
            if !modals.contains(&id) {
                modals.push(id);
            }
        } else {
            modals.retain(|m| *m != id);
        }
    });
}

/// `accessibility_modal` is registered (tests).
#[doc(hidden)]
pub fn modal_registered(id: ControlId) -> bool {
    MODALS.with_borrow(|modals| modals.contains(&id))
}

/// Controls that host children.
pub trait Container: Control {}

impl<T: Container> Build<T> {
    pub fn children(mut self, children: impl IntoChildren) -> Self {
        children.push_into(&mut self.children);
        self
    }
}

pub trait IntoChildren {
    fn push_into(self, out: &mut Vec<Detached>);
}

impl IntoChildren for Detached {
    fn push_into(self, out: &mut Vec<Detached>) {
        out.push(self)
    }
}
impl<T: Control> IntoChildren for Build<T> {
    fn push_into(self, out: &mut Vec<Detached>) {
        out.push(self.into())
    }
}
impl<C: IntoChildren> IntoChildren for Option<C> {
    fn push_into(self, out: &mut Vec<Detached>) {
        if let Some(c) = self {
            c.push_into(out)
        }
    }
}
impl<C: IntoChildren> IntoChildren for Vec<C> {
    fn push_into(self, out: &mut Vec<Detached>) {
        for c in self {
            c.push_into(out)
        }
    }
}

macro_rules! tuple_children {
    () => {};
    ($head:ident $($tail:ident)*) => {
        impl<$head: IntoChildren, $($tail: IntoChildren),*> IntoChildren for ($head, $($tail,)*) {
            #[allow(non_snake_case)]
            fn push_into(self, out: &mut Vec<Detached>) {
                let ($head, $($tail,)*) = self;
                $head.push_into(out);
                $($tail.push_into(out);)*
            }
        }
        tuple_children!($($tail)*);
    };
}
tuple_children!(A B C D E F G H I J K L);

// ---------------------------------------------------------------- tree

#[derive(Default)]
pub struct Tree {
    pub(crate) nodes: Vec<Option<Node>>,
    pub(crate) render: Vec<RenderSlot>,
    pub(crate) root: Option<ControlId>,
    /// Controls with pending dirty flags, drained by the commit step of a frame.
    pub(crate) queue: Vec<ControlId>,
    /// The emptied list of the last commit, kept for its allocation.
    pub(crate) queue_spare: Vec<ControlId>,
    pub(crate) removals: Vec<ControlId>,
    /// Caches replaced during a frame; dropped after the frame was submitted.
    pub(crate) drops: Vec<CachedObject>,
    pub(crate) needs_frame: bool,
    /// Layout to do that changes nothing on screen (a list measuring rows ahead at rest): the host
    /// lays out at its next display tick without drawing (`Ui::layout_tick`).
    pub(crate) layout_due: bool,
    /// Marks from other threads (`Cx::waker`), and the list they are handed over in.
    pub(crate) waker: crate::waker::Waker,
    pub(crate) woken: Vec<(ControlId, Dirty)>,
    /// Running animators, oldest first. Ticked once per frame; paint reads their overlays.
    pub(crate) animators: Vec<Animator>,
    /// Id of the newest animator ever started.
    pub(crate) last_animation: u32,
    /// Frame time of the last animators' tick, shown or hidden: while no frame can be shown, an
    /// animator ticks only when its wake time came after it (a timer), or when it runs in the
    /// background.
    pub(crate) last_tick_ms: f64,
    /// Frame time of the frame being drawn (the last one, between frames).
    pub(crate) time_ms: f64,
    /// The frame clock is synthetic (the headless host): work budgets count work, not time, so a
    /// test gives the same frames on every machine.
    pub(crate) synthetic_clock: bool,
    /// When this frame's layout must be done for the frame to keep its deadline: its start plus a
    /// display refresh, less what the last frame spent after its layout (paint, present). Work a
    /// list does ahead of time (MeasureVisible) uses only the time left before it.
    pub(crate) frame_deadline: Option<std::time::Instant>,
    /// What the last frame spent after its layout, milliseconds.
    pub(crate) after_layout_ms: f32,
    /// Controls that arrange by what is visible (`LayoutCx::track_viewport`).
    pub(crate) trackers: Vec<ControlId>,
    /// The frame time of the first shader frame (`Cx::animate_shaders`): iTime counts from it.
    pub(crate) shader_time_origin_ms: Option<f64>,
    /// While a pan goes into a scroll's children: the axes (horizontal, vertical) each scroll on the
    /// way can move along, outermost first (scroll chaining).
    pub(crate) outer_scrolls: Vec<(bool, bool)>,
    /// During a main-button mouse press: the scrolls that hold selectable text, which leave a
    /// mouse drag to the text selection instead of scrolling.
    pub(crate) text_scrolls: Vec<ControlId>,
    /// The labels holding text selected on the page (a mouse drag across labels, a double click, a
    /// long press), page order: `Cx::selected_text`, Ctrl+C, a click elsewhere.
    pub(crate) text_selection: Vec<ControlId>,
    /// Controls waiting for GPU work after a frame (`LayoutCx::request_idle_gpu`), in order.
    pub(crate) idle_gpu: Vec<ControlId>,
    /// GPU work of the app or an add-on after frames, with no control (`Cx::queue_gpu_task`).
    pub(crate) gpu_tasks: Vec<GpuTask>,
    /// The app's lights (`Cx::set_lights`), the number of times they were set, and the controls
    /// drawn again when they change (`Cx::watch_lights`).
    pub(crate) lights: Vec<crate::lights::Light>,
    pub(crate) lights_revision: u64,
    pub(crate) light_watchers: Vec<ControlId>,
    /// The image manager: loads, the decoded bitmaps by source, `preload`.
    pub images: crate::images::Images,
    /// Asset loads of controls (SVG, Lottie, shader sources): urls out, bytes back.
    pub(crate) assets: crate::assets::Assets,
    /// ImageDoubleBuffered caches out with the host's workers.
    pub(crate) bakes: crate::bakes::Bakes,
    /// The `Gpu::epoch` the caches and kept surfaces were made on.
    pub(crate) gpu_epoch: u32,
    /// The control keys go to (DrawnUI FocusedChild).
    pub(crate) focused: Option<ControlId>,
    /// A control asked for the focus (`Some(id)`) or gave it up (`None`) while a gesture or key
    /// was routed; applied right after.
    pub(crate) focus_request: Option<Option<ControlId>>,
    /// `Cx::close_app`, for the host after the frame.
    pub(crate) close_app: bool,
    /// `Ui::arrows_start_keyboard_navigation` / `Cx::set_arrows_start_keyboard_navigation`.
    pub(crate) arrows_start: bool,
    /// `Cx::set_accessibility_focus`: the control (`None`: keep it where it is) and until when it may
    /// wait to be drawn.
    pub(crate) accessibility_focus_request: Option<(Option<ControlId>, f64)>,
    /// The gesture being routed, for handlers (`Cx::gesture`), and where it is, points from the
    /// top-left of the control whose handler runs (`Cx::gesture_point`).
    pub(crate) gesture: Option<crate::gestures::Gesture>,
    pub(crate) gesture_point: Option<skia_safe::Point>,
    /// Controls that get every key while mounted, focused or not (`Cx::listen_keys`).
    pub(crate) key_listeners: Vec<ControlId>,
    /// The last accessibility snapshot and the control the overlay's focus is on.
    pub(crate) accessibility: Vec<crate::ui::AccessibilityNode>,
    pub(crate) accessibility_focused: Option<ControlId>,
    /// Text for the system clipboard, handed to the host after the frame (`Cx::set_clipboard`).
    pub(crate) clipboard: Option<String>,
    /// The clipboard's text is wanted as typed text for the focused control (`Cx::request_paste`).
    pub(crate) paste_requested: bool,
    /// The canvas in points, as of the frame being drawn (`Cx::canvas_size`).
    pub(crate) canvas_size: skia_safe::Size,
    /// Timing of the drawn frames (`Cx::frame_stats`).
    pub(crate) frame_stats: crate::ui::FrameStats,
    /// Links to open in the system browser, handed to the host after the frame (`Cx::open_url`).
    pub(crate) open_urls: Vec<String>,
    /// The safe area of the screen, points (`Cx::safe_insets`); zero on the desktop.
    pub(crate) safe_insets: crate::types::Thickness,
    /// `Ui::mobile_fullscreen`.
    pub(crate) mobile_fullscreen: bool,
    /// The browser's URL hash and the history entries asked for (`Cx::history`).
    pub(crate) location_hash: String,
    pub(crate) history_ops: Vec<crate::ui::HistoryOp>,
    /// The host has a browser history (`Cx::has_history`).
    pub(crate) history_enabled: bool,
    /// Controls told when the browser moves in its history (`Cx::listen_history`).
    pub(crate) history_listeners: Vec<ControlId>,
    /// Controls told when the app is hidden or shown (`Cx::listen_app_visibility`).
    pub(crate) app_visibility_listeners: Vec<ControlId>,
    /// Controls told when the device turns (`Cx::listen_device_rotation`); the motion sensor
    /// runs only while one is mounted.
    pub(crate) device_rotation_listeners: Vec<ControlId>,
    /// The last snapped rotation the host reported (`Cx::device_rotation`).
    pub(crate) device_rotation: i32,
    /// Runs at the start of the next frame (`Cx::postpone_before_draw`).
    pub(crate) postponed: Vec<Postponed>,
    /// Waiting for the picture of the next drawn frame (`Cx::take_screenshot`).
    pub(crate) screenshots: Vec<ScreenshotFn>,
    /// What is under the mouse may have changed without the mouse moving (controls added,
    /// removed, rebound, hidden, scrolled by a jump): the frame ends with a hover check.
    pub(crate) hover_check: bool,
    /// Controls that move their content by themselves (`Control::moves_content`: scrolls,
    /// carousels, drawers): while one moves, hover waits.
    pub(crate) movers: Vec<ControlId>,
    /// Controls with `is_parent_independent` whose own measure is due: laid out again on their
    /// own after the tree's layout (`layout::relayout_independent`).
    pub(crate) independent: Vec<ControlId>,
    /// Counts the changes that can show or hide a control (`is_visible` set, a mount, a list
    /// cell shown or released): what follows visibility looks again only after one, never on
    /// every frame.
    pub(crate) visibility_epoch: u64,
    /// A live region (`accessibility_live`) changed: the accessibility snapshot is rebuilt at the
    /// end of this frame, so a screen reader reads it at once, not after the snapshot interval.
    pub(crate) live_changed: bool,
    /// `visibility_epoch` as the animators last followed it.
    pub(crate) animators_visibility: u64,
    /// The popup windows open (`Cx::open_popup_window`), the last one on top; their roots are
    /// roots of this tree besides `root`.
    pub(crate) popups: Vec<crate::popups::Popup>,
    pub(crate) popup_next_id: u32,
    /// Counts the app's requests to put the keyboard on a control (`Cx::focus`), with the last
    /// one: a popup closing after one does not give the focus back to its opener.
    pub(crate) app_focus_serial: u32,
    pub(crate) app_focused: Option<ControlId>,
    /// Popups closed since `Ui::on_popup_window_closed` last heard (passive ones not counted).
    pub(crate) popups_closed: Vec<crate::popups::Closed>,
    /// The host's way to take a popup window off the screen at once (`App::popup_window_hider`).
    pub(crate) hide_popup_window: Option<Box<dyn FnMut(u32)>>,
    /// How tooltips look (`Ui::tooltip_style`, `Cx::set_tooltip_style`).
    pub(crate) tooltip_style: crate::TooltipStyle,
    /// `Ui::tooltips_from_accessibility`, `Cx::set_tooltips_from_accessibility`.
    pub(crate) tooltips_from_accessibility: bool,
    /// The app's window has the keyboard (`Cx::window_focused`); `None` until a host says.
    pub(crate) window_focused: Option<bool>,
    /// The system's light or dark appearance (`Cx::system_theme`); `None` until a host says.
    pub(crate) system_theme: Option<crate::SystemTheme>,
    /// The app fills the screen, as the host reported last (`Cx::is_fullscreen`).
    pub(crate) fullscreen: bool,
    /// `Cx::set_fullscreen`, for the host after the frame.
    pub(crate) fullscreen_request: Option<bool>,
    /// Designer actions by path, in the order added; a running one is out (`None`).
    pub(crate) designer_actions: Vec<(String, Option<DesignerAction>)>,
    /// Counts the changes of `designer_actions` (`Ui::designer_actions_revision`).
    pub(crate) designer_actions_revision: u32,
}

/// An action the DrawnUI Designer can run (`Ui::designer_action`), with the app state.
pub(crate) type DesignerAction = Box<dyn FnMut(&mut dyn std::any::Any, &mut Cx<'_>)>;

impl Tree {
    /// Adds the action, or replaces the one with the same path where it is.
    pub(crate) fn add_designer_action(&mut self, path: String, action: DesignerAction) {
        match self.designer_actions.iter_mut().find(|(p, _)| *p == path) {
            Some(entry) => entry.1 = Some(action),
            None => self.designer_actions.push((path, Some(action))),
        }
        self.designer_actions_revision = self.designer_actions_revision.wrapping_add(1);
    }
}

impl Tree {
    pub fn root(&self) -> Option<ControlId> {
        self.root
    }

    pub(crate) fn node(&self, id: ControlId) -> Option<&Node> {
        self.nodes.get(id.index as usize)?.as_ref().filter(|n| n.id == id)
    }

    pub(crate) fn node_mut(&mut self, id: ControlId) -> Option<&mut Node> {
        self.nodes.get_mut(id.index as usize)?.as_mut().filter(|n| n.id == id)
    }

    pub(crate) fn take(&mut self, id: ControlId) -> Option<Node> {
        self.nodes.get_mut(id.index as usize)?.take_if(|n| n.id == id)
    }

    pub(crate) fn put_back(&mut self, node: Node) {
        let index = node.id.index as usize;
        self.nodes[index] = Some(node);
    }

    /// Moves a detached subtree into the arena under `parent` (`None` makes it the root).
    pub fn mount(&mut self, parent: Option<ControlId>, detached: impl Into<Detached>) -> ControlId {
        let d = detached.into();
        let index = d.id.index as usize;
        if self.nodes.len() <= index {
            self.nodes.resize_with(index + 1, || None);
            self.render.resize_with(index + 1, RenderSlot::default);
        }
        if let Some(old) = self.render[index].cache.take() {
            self.drops.push(old);
        }
        self.render[index] = RenderSlot::default();
        let mut base = d.base;
        // Every new control gets one `on_props_changed` before its first layout.
        base.dirty = Dirty::APPLY;
        self.queue.push(d.id);
        if d.handlers.input.as_ref().is_some_and(|h| h.listen_keys) {
            self.key_listeners.push(d.id);
        }
        if d.handlers.input.as_ref().is_some_and(|h| h.listen_history) {
            self.history_listeners.push(d.id);
        }
        if d.handlers.input.as_ref().is_some_and(|h| h.listen_app_visibility) {
            self.app_visibility_listeners.push(d.id);
        }
        if d.handlers.input.as_ref().is_some_and(|h| h.listen_device_rotation) {
            self.device_rotation_listeners.push(d.id);
        }
        if d.control.moves_content().is_some() {
            self.movers.push(d.id);
        }
        base.is_scroll = crate::control::part::<crate::controls::scroll::SkiaScroll>(&*d.control).is_some();
        self.hover_check = true;
        self.visibility_epoch += 1;
        self.nodes[index] = Some(Node {
            id: d.id,
            parent,
            children: Vec::with_capacity(d.children.len()),
            part: false,
            #[cfg(feature = "designer")]
            internal: d.internal,
            base,
            kind: Some(d.control),
            handlers: d.handlers,
        });
        match parent.and_then(|p| self.node_mut(p)) {
            Some(p) => p.children.push(d.id),
            None => self.root = Some(d.id),
        }
        for child in d.children {
            self.mount(Some(d.id), child);
        }
        self.needs_frame = true;
        d.id
    }

    /// Removes the control and its subtree now; every handle into it goes stale.
    pub(crate) fn remove_now(&mut self, id: ControlId) {
        let Some(node) = self.take(id) else { return };
        release_id(id);
        if let Some(cache) = self.render[id.index as usize].cache.take() {
            self.drops.push(cache);
        }
        // Its shaders and paths go now, not when the slot gets its next control.
        self.render[id.index as usize] = RenderSlot::default();
        if node.base.tracks_viewport {
            self.trackers.retain(|t| *t != id);
        }
        if node.base.accessibility_modal {
            register_modal(id, false);
        }
        // Its listener entries go with it (otherwise they waited for their next event).
        for listeners in [&mut self.key_listeners, &mut self.history_listeners, &mut self.app_visibility_listeners, &mut self.device_rotation_listeners] {
            if !listeners.is_empty() {
                listeners.retain(|l| *l != id);
            }
        }
        if node.kind.as_deref().is_some_and(|k| k.moves_content().is_some()) {
            self.movers.retain(|m| *m != id);
        }
        self.hover_check = true;
        if let Some(p) = node.parent.and_then(|p| self.node_mut(p)) {
            p.children.retain(|c| *c != id);
        }
        if self.root == Some(id) {
            self.root = None;
        }
        for child in node.children {
            self.remove_now(child);
        }
    }

    pub fn children(&self, id: impl Into<ControlId>) -> &[ControlId] {
        self.node(id.into()).map_or(&[], |n| &n.children)
    }

    pub fn parent(&self, id: impl Into<ControlId>) -> Option<ControlId> {
        self.node(id.into())?.parent
    }

    pub fn base(&self, id: impl Into<ControlId>) -> Option<&Base> {
        Some(&self.node(id.into())?.base)
    }

    /// Typed lookup. Walks the inner chain, so `find::<SkiaLayout>(button)` works.
    pub fn find<T: Control>(&self, id: impl Into<ControlId>) -> Option<&T> {
        part(self.node(id.into())?.kind.as_deref()?)
    }

    pub fn find_mut<T: Control>(&mut self, id: impl Into<ControlId>) -> Option<Mut<'_, T>> {
        let id = id.into();
        let Tree { nodes, queue, .. } = self;
        let node = nodes.get_mut(id.index as usize)?.as_mut().filter(|n| n.id == id)?;
        Some(Mut { id, control: part_mut(node.kind.as_deref_mut()?)?, base: &mut node.base, queue })
    }

    pub fn get_mut<T: Control>(&mut self, handle: Handle<T>) -> Option<Mut<'_, T>> {
        self.find_mut(handle)
    }

    /// Write access to the common properties of a control of any type.
    pub fn any_mut(&mut self, id: impl Into<ControlId>) -> Option<Mut<'_, dyn Control>> {
        let id = id.into();
        let Tree { nodes, queue, .. } = self;
        let node = nodes.get_mut(id.index as usize)?.as_mut().filter(|n| n.id == id)?;
        Some(Mut { id, control: node.kind.as_deref_mut()?, base: &mut node.base, queue })
    }

    /// What handlers get: the way to start animations and change the tree from outside a handler.
    pub fn cx(&mut self) -> Cx<'_> {
        Cx { tree: self }
    }

    /// Adds a subtree as the last child of `parent`.
    pub fn add_child(&mut self, parent: impl Into<ControlId>, child: impl Into<Detached>) -> ControlId {
        Cx { tree: self }.add_child(parent, child)
    }

    /// Removes a control and its subtree before the next layout.
    pub fn remove(&mut self, id: impl Into<ControlId>) {
        Cx { tree: self }.remove(id)
    }

    /// Moves the children of a control at paint time (pixels). This is what scrolling is: no
    /// layout runs, except for descendants that arrange by the visible area.
    pub fn set_content_offset(&mut self, id: impl Into<ControlId>, offset: Point) {
        let id = id.into();
        let Some(node) = self.node_mut(id) else { return };
        if node.base.content_offset == offset {
            return;
        }
        node.base.content_offset = offset;
        // The content moved under a still mouse (a jump; a running scroll pauses hover till it stops).
        self.hover_check = true;
        // Own pixels changed: own cache and the ancestors' caches are stale.
        self.invalidate(id, Dirty::DRAW);
        self.rearrange_trackers(id, None);
    }

    /// What can be seen through `ancestor` changed (it scrolled, or it has another rect): the
    /// controls below it that arrange by what is visible are arranged again. Arrange must reach
    /// them, so every control on the way up is marked too, up to the root or up to `below`.
    pub(crate) fn rearrange_trackers(&mut self, ancestor: ControlId, below: Option<ControlId>) {
        for i in 0..self.trackers.len() {
            let tracker = self.trackers[i];
            if !self.is_ancestor(ancestor, tracker) {
                continue;
            }
            let mut current = Some(tracker);
            while let Some(node) = current.filter(|c| Some(*c) != below).and_then(|c| self.node_mut(c)) {
                node.base.need_arrange = true;
                current = node.parent;
            }
        }
    }

    pub(crate) fn is_ancestor(&self, ancestor: ControlId, id: ControlId) -> bool {
        let mut current = self.parent(id);
        while let Some(c) = current {
            if c == ancestor {
                return true;
            }
            current = self.parent(c);
        }
        false
    }

    /// The part of a control's rect that can be seen through its ancestors, in the control's own
    /// coordinates: every ancestor's rect and scroll offset applied. Render transforms are ignored.
    pub fn visible_rect(&self, id: impl Into<ControlId>) -> Rect {
        let id = id.into();
        let Some(node) = self.node(id) else { return Rect::default() };
        let mut visible = node.base.rect;
        let mut shift = Point::default();
        let mut current = node.parent;
        while let Some(ancestor) = current.and_then(|c| self.node(c)) {
            shift += ancestor.base.content_offset;
            // The ancestor's box, seen from the control's coordinates.
            if !visible.intersect(ancestor.base.rect.with_offset(-shift)) {
                return Rect::default();
            }
            current = ancestor.parent;
        }
        visible
    }

    /// Marks a control dirty from outside a setter.
    /// An ancestor of the control (not the control itself) is hidden: nothing of it is drawn. A
    /// change of such a control asks for no frame (C# 329f6c44: an update stops at the first
    /// control that is not visible); it applies with the next frame, at the latest when the
    /// ancestor is shown, which asks for one.
    pub(crate) fn hidden_above(&self, id: ControlId) -> bool {
        let mut at = self.node(id).and_then(|n| n.parent);
        while let Some(node) = at.and_then(|p| self.node(p)) {
            if !node.base.p.is_visible {
                return true;
            }
            at = node.parent;
        }
        false
    }

    /// The control or an ancestor is hidden (C# `!IsVisibleInViewTree`).
    pub(crate) fn hidden(&self, id: ControlId) -> bool {
        self.node(id).is_some_and(|n| !n.base.p.is_visible) || self.hidden_above(id)
    }

    pub fn invalidate(&mut self, id: impl Into<ControlId>, dirty: Dirty) {
        let id = id.into();
        let Tree { nodes, queue, .. } = self;
        let Some(node) = nodes.get_mut(id.index as usize).and_then(|n| n.as_mut()).filter(|n| n.id == id) else { return };
        if dirty.is_empty() {
            return;
        }
        if node.base.dirty.is_empty() {
            queue.push(id);
        }
        node.base.dirty |= dirty;
    }

    /// Runs every observer against the app state.
    pub(crate) fn run_observers(&mut self, state: &dyn Any) {
        let Tree { nodes, queue, .. } = self;
        for node in nodes.iter_mut().flatten() {
            observe(node, queue, state);
        }
    }

    /// Runs the observers of a subtree mounted after the frame's observers ran (a list cell
    /// created during layout): an observer runs once at mount.
    pub(crate) fn run_observers_under(&mut self, id: ControlId, state: &dyn Any) {
        let Tree { nodes, queue, .. } = self;
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let Some(node) = nodes.get_mut(id.index as usize).and_then(|n| n.as_mut()).filter(|n| n.id == id) else {
                continue;
            };
            stack.extend_from_slice(&node.children);
            observe(node, queue, state);
        }
    }
}

fn observe(node: &mut Node, queue: &mut Vec<ControlId>, state: &dyn Any) {
    let Some(control) = node.kind.as_deref_mut() else { return };
    for observer in &mut node.handlers.observers {
        observer(Raw { id: node.id, control: &mut *control, base: &mut node.base, queue }, state);
    }
}

/// What a handler may reach besides its own control and the app state.
pub struct Cx<'a> {
    pub(crate) tree: &'a mut Tree,
}

/// A task of `Cx::queue_gpu_task`.
pub(crate) type GpuTask = Box<dyn FnMut(&mut crate::control::IdleGpuCx<'_>) -> crate::control::IdleGpu>;

impl Cx<'_> {
    /// GPU work after frames that belongs to no control (DrawnUI `Super.QueueGpuTask`): shaders
    /// compiled while a loading screen shows, before the controls that use them exist. `task` is
    /// called after a frame, as `Control::idle_gpu` is and with the same budget (`IdleGpuCx::fits`;
    /// `rect` is empty, the canvas height is given), after the controls waiting there, and answers
    /// the same: `Wait` or `Later` (called again after the next frame), `Worked` (it did work: no
    /// other task runs after this frame), `Done` (removed). Frames are asked for only while tasks
    /// wait; an empty queue costs nothing. Without a GPU context (the CPU) tasks are never called.
    pub fn queue_gpu_task(&mut self, task: impl FnMut(&mut crate::control::IdleGpuCx<'_>) -> crate::control::IdleGpu + 'static) {
        self.tree.gpu_tasks.push(Box::new(task));
        self.tree.needs_frame = true;
    }

    /// The app's lights, for every lit 2D effect and 3D control (`crate::lights`): stored, and each
    /// control that watches them (`watch_lights`) takes them (`Control::on_lights_changed`) and is
    /// drawn again. Nothing runs per frame.
    pub fn set_lights(&mut self, lights: &[crate::lights::Light]) {
        self.tree.lights.clear();
        self.tree.lights.extend_from_slice(lights);
        self.tree.lights_revision += 1;
        let watchers = std::mem::take(&mut self.tree.light_watchers);
        let alive: Vec<ControlId> = watchers.into_iter().filter(|id| self.tree.node(*id).is_some()).collect();
        // Each watcher takes the lights (`Control::on_lights_changed`), out of the tree meanwhile
        // as for any hook, then is drawn again.
        for id in &alive {
            if let Some(mut node) = self.tree.take(*id) {
                if let Some(control) = node.kind.as_deref_mut() {
                    control.on_lights_changed(&mut Cx { tree: &mut *self.tree });
                }
                self.tree.put_back(node);
            }
            self.tree.invalidate(*id, Dirty::DRAW);
        }
        // A watcher may have added others meanwhile.
        let added = std::mem::take(&mut self.tree.light_watchers);
        self.tree.light_watchers = alive;
        for id in added {
            if !self.tree.light_watchers.contains(&id) {
                self.tree.light_watchers.push(id);
            }
        }
    }

    /// The lights set with `set_lights`; empty before.
    pub fn lights(&self) -> &[crate::lights::Light] {
        &self.tree.lights
    }

    /// Grows each time `set_lights` is called: a control compares it with the one it drew with.
    pub fn lights_revision(&self) -> u64 {
        self.tree.lights_revision
    }

    /// Draws `id` again whenever `set_lights` is called; a removed control is forgotten.
    pub fn watch_lights(&mut self, id: impl Into<ControlId>) {
        let id = id.into();
        if !self.tree.light_watchers.contains(&id) {
            self.tree.light_watchers.push(id);
        }
    }

    /// For add-on controls: runs `f` with the control of type `T` as `me` and the app state, the
    /// control out of the tree meanwhile, as for any handler. This is how a control calls the
    /// handlers the app gave it (from a frame function or after a gesture). `None` when the control
    /// is gone or is not a `T`.
    pub fn with_control<T: Control, R>(
        &mut self,
        id: impl Into<ControlId>,
        state: &mut dyn Any,
        f: impl FnOnce(&mut Mut<'_, T>, &mut dyn Any, &mut Cx<'_>) -> R,
    ) -> Option<R> {
        let id = id.into();
        let mut node = self.tree.take(id)?;
        let mut queue = Vec::new();
        let result = match node.kind.as_deref_mut().and_then(crate::control::part_mut::<T>) {
            Some(control) => {
                let mut me = Mut { id, control, base: &mut node.base, queue: &mut queue };
                Some(f(&mut me, state, &mut Cx { tree: &mut *self.tree }))
            }
            None => None,
        };
        self.tree.put_back(node);
        self.tree.queue.append(&mut queue);
        result
    }

    /// The app's window has the keyboard: the last value `Ui::on_window_focus` got, `true` until
    /// the host reported one.
    pub fn window_focused(&self) -> bool {
        self.tree.window_focused.unwrap_or(true)
    }

    /// The system's light or dark appearance, `None` until the host reported it or where the host
    /// cannot tell (`Ui::on_system_theme_changed`).
    pub fn system_theme(&self) -> Option<crate::SystemTheme> {
        self.tree.system_theme
    }

    /// The app fills the screen (`set_fullscreen`, F11, the browser's own fullscreen).
    pub fn is_fullscreen(&self) -> bool {
        self.tree.fullscreen
    }

    /// The app fills the screen (true) or goes back to its window (false), after this frame.
    /// Desktop: a borderless window over its monitor, then back to the window's size and place.
    /// Browser: the page goes fullscreen; ask from a tap or a key handler (browsers allow it only
    /// right after the user's input), and the user leaves with Esc. Every change, asked or not,
    /// runs `Ui::on_fullscreen_changed`. Phones: nothing (apps there use `Ui::mobile_fullscreen`).
    pub fn set_fullscreen(&mut self, on: bool) {
        self.tree.fullscreen_request = Some(on);
        self.tree.needs_frame = true;
    }

    /// Adds a designer action while the app runs (`Ui::designer_action`), or replaces the one with
    /// the same path: one a screen offers while it is shown. `S` is the app state type.
    pub fn add_designer_action<S: std::any::Any>(&mut self, path: impl Into<String>, mut run: impl FnMut(&mut S, &mut Cx<'_>) + 'static) {
        let action: DesignerAction = Box::new(move |state, cx| {
            if let Some(state) = state.downcast_mut::<S>() {
                run(state, cx)
            }
        });
        self.tree.add_designer_action(path.into(), action);
    }

    /// Removes the designer action with this path; false when there was none.
    pub fn remove_designer_action(&mut self, path: &str) -> bool {
        let before = self.tree.designer_actions.len();
        self.tree.designer_actions.retain(|(p, _)| p != path);
        let removed = self.tree.designer_actions.len() != before;
        if removed {
            self.tree.designer_actions_revision = self.tree.designer_actions_revision.wrapping_add(1);
        }
        removed
    }

    /// A handle another thread uses to mark controls dirty and wake the frame loop (a camera
    /// frame arrived): see [`crate::Waker`].
    pub fn waker(&self) -> crate::Waker {
        self.tree.waker.clone()
    }

    pub fn get_mut<T: Control>(&mut self, handle: Handle<T>) -> Option<Mut<'_, T>> {
        self.tree.get_mut(handle)
    }

    pub fn find<T: Control>(&self, id: impl Into<ControlId>) -> Option<&T> {
        self.tree.find(id)
    }

    /// Typed write access by id (an add-on control reaching itself from a callback).
    pub fn find_mut<T: Control>(&mut self, id: impl Into<ControlId>) -> Option<Mut<'_, T>> {
        self.tree.find_mut(id)
    }

    /// For add-on controls: asks for the bytes of `url`; `deliver` runs on the frame thread when
    /// they arrive, empty when the load failed. The browser fetches the url; desktop reads it as a
    /// file path relative to the working directory.
    pub fn fetch_bytes(&mut self, url: &str, deliver: impl FnOnce(&mut Cx<'_>, Vec<u8>) + 'static) {
        self.tree.assets.fetch(url, move |tree, bytes| deliver(&mut Cx { tree }, bytes));
        self.tree.needs_frame = true;
    }

    /// Write access to the common properties of a control of any type.
    pub fn any_mut(&mut self, id: impl Into<ControlId>) -> Option<Mut<'_, dyn Control>> {
        self.tree.any_mut(id)
    }

    pub fn base(&self, id: impl Into<ControlId>) -> Option<&Base> {
        self.tree.base(id)
    }

    /// Adds a subtree as the last child of `parent`.
    pub fn add_child(&mut self, parent: impl Into<ControlId>, child: impl Into<Detached>) -> ControlId {
        let parent = parent.into();
        let id = self.tree.mount(Some(parent), child);
        self.tree.invalidate(parent, Dirty::MEASURE);
        id
    }

    /// Moves the children of a control at paint time (pixels): scrolling.
    pub fn set_content_offset(&mut self, id: impl Into<ControlId>, offset: Point) {
        self.tree.set_content_offset(id, offset)
    }

    /// The part of a control that is visible through its ancestors, in its own coordinates.
    pub fn visible_rect(&self, id: impl Into<ControlId>) -> Rect {
        self.tree.visible_rect(id)
    }

    /// Removes a control and its subtree before the next layout.
    pub fn remove(&mut self, id: impl Into<ControlId>) {
        self.tree.removals.push(id.into());
        self.tree.needs_frame = true;
    }

    /// Adds a subtree as the app's child number `index` of `parent` (past the end: the last).
    /// It is drawn in that place.
    // Port: C# Children.Insert
    pub fn insert_child(&mut self, parent: impl Into<ControlId>, index: usize, child: impl Into<Detached>) -> ControlId {
        let parent = parent.into();
        let id = self.add_child(parent, child);
        let mut order = self.app_children(parent);
        order.retain(|c| *c != id);
        order.insert(index.min(order.len()), id);
        self.reorder(parent, &order);
        id
    }

    /// Puts a subtree where `old` is and removes `old`. `None` when
    /// `old` has no parent.
    // Port: C# `Children[i] = child`
    pub fn replace_child(&mut self, old: impl Into<ControlId>, child: impl Into<Detached>) -> Option<ControlId> {
        let old = old.into();
        let parent = self.tree.parent(old)?;
        let id = self.add_child(parent, child);
        let mut order = self.app_children(parent);
        order.retain(|c| *c != id);
        let at = order.iter().position(|c| *c == old)?;
        order[at] = id;
        // Drawn nowhere it matters until it goes before the next layout.
        order.push(old);
        self.reorder(parent, &order);
        self.remove(old);
        Some(id)
    }

    /// Feature `designer`: moves a control with everything inside it to another parent, as the
    /// app's child number `index` there (past the end: the last). Its id, handlers and state stay.
    /// False when it cannot go there: no such control or parent, the root, a part a control made
    /// itself, or into itself or one of its descendants.
    #[cfg(feature = "designer")]
    pub fn move_to(&mut self, id: impl Into<ControlId>, parent: impl Into<ControlId>, index: usize) -> bool {
        let (id, parent) = (id.into(), parent.into());
        let tree = &mut *self.tree;
        let Some(old) = tree.node(id).filter(|n| !n.part).and_then(|n| n.parent) else { return false };
        if tree.node(parent).is_none() || std::iter::successors(Some(parent), |c| tree.parent(*c)).any(|c| c == id) {
            return false;
        }
        if let Some(node) = tree.node_mut(old) {
            node.children.retain(|c| *c != id);
        }
        tree.invalidate(old, Dirty::MEASURE);
        if let Some(node) = tree.node_mut(parent) {
            node.children.push(id);
        }
        if let Some(node) = tree.node_mut(id) {
            node.parent = Some(parent);
        }
        tree.invalidate(id, Dirty::MEASURE);
        tree.visibility_epoch += 1;
        tree.hover_check = true;
        let mut order = self.app_children(parent);
        order.retain(|c| *c != id);
        order.insert(index.min(order.len()), id);
        self.reorder(parent, &order);
        true
    }

    /// Moves the app's child number `from` of `parent` to number `to`.
    // Port: C# Move
    pub fn move_child(&mut self, parent: impl Into<ControlId>, from: usize, to: usize) {
        let parent = parent.into();
        let mut order = self.app_children(parent);
        if from >= order.len() {
            return;
        }
        let id = order.remove(from);
        order.insert(to.min(order.len()), id);
        self.reorder(parent, &order);
    }

    /// Removes every child the app put under `parent` before the next layout; the parts the
    /// control made itself stay.
    // Port: C# Children.Clear
    pub fn clear_children(&mut self, parent: impl Into<ControlId>) {
        for child in self.app_children(parent.into()) {
            self.remove(child);
        }
    }

    /// The children the app put under `parent`, in order: not the control's own parts, not the
    /// ones waiting to be removed.
    pub fn app_children(&self, parent: impl Into<ControlId>) -> Vec<ControlId> {
        let tree = &*self.tree;
        let own = |c: &ControlId| tree.node(*c).is_some_and(|n| n.part);
        tree.children(parent).iter().copied().filter(|c| !own(c) && !tree.removals.contains(c)).collect()
    }

    /// Puts the app's children in `order` into the places they hold now, so the control's own
    /// parts keep theirs (C# ChildrenCollectionSync), and lays the parent out again. Work only
    /// on a change, nothing per frame.
    fn reorder(&mut self, parent: ControlId, order: &[ControlId]) {
        let Some(node) = self.tree.node_mut(parent) else { return };
        let mut next = order.iter();
        for slot in node.children.iter_mut() {
            if order.contains(slot)
                && let Some(id) = next.next()
            {
                *slot = *id;
            }
        }
        self.tree.invalidate(parent, Dirty::MEASURE);
    }

    pub fn invalidate(&mut self, id: impl Into<ControlId>, dirty: Dirty) {
        self.tree.invalidate(id, dirty)
    }
}
