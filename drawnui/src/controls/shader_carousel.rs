//! SkiaShaderCarousel (React SkiaShaderCarousel, DrawnUI SkiaShaderCarousel): a SkiaCarousel
//! whose slides are shown through a gl-transitions shader. The carousel moves as usual; a
//! `CarouselTransition` effect draws in place of its Image cache, blending the Image caches of the
//! slide the position comes from (`iImage1`) and the one it goes to (`iImage2`) by the fraction
//! between them (`progress`, 0..1). `transition_shader` is a file (or registered name) holding a
//! `vec4 transition(vec2 uv)`, wrapped by `effects::TRANSITION_TEMPLATE`. Slides must be cached as
//! Image: the effect samples their caches. While the shader is not ready the carousel shows its
//! slides as a plain carousel.

use std::any::Any;
use std::cell::Cell;

use skia_safe::{Image, Point, Rect};

use crate::control::{Control, Has, LayoutCx, PaintCx, part};
use crate::controls::carousel::{CarouselProps, SkiaCarousel};
use crate::controls::layout::LayoutProps;
use crate::controls::snapping_layout::SnappingProps;
use crate::effects::{CachedTexture, SkiaEffect, SkiaShaderEffect};
use crate::props;
use crate::tree::{Build, Container, ControlId, Cx, Handle, Mut, wrong_state};
use crate::types::{CacheType, Dirty, LayoutOptions};

props!(@table ShaderCarouselProps, ShaderCarouselBuild, ShaderCarouselSet {
    /// Url or registered name of the transition file; it can change any time.
    // Port: React TransitionShader
    transition_shader / set_transition_shader: String = String::new(), APPLY;
    /// A swipe that interrupts a running transition first finishes it within this many
    /// milliseconds, then plays the next one at normal speed; 0 finishes it at once.
    // Port: C# InterruptedTransitionMs
    interrupted_transition_ms / set_interrupted_transition_ms: f32 = 50.0, APPLY;
    /// Inline SkSL instead of a file.
    // Port: React TransitionShaderCode
    transition_shader_code / set_transition_shader_code: String = String::new(), APPLY;
    /// Url or registered name of a template replacing the gl-transitions adapter.
    // Port: React TransitionTemplate
    transition_template / set_transition_template: String = String::new(), APPLY;
});

/// The carousel: a SkiaCarousel, cached as Image, with the transition effect attached.
pub struct SkiaShaderCarousel {
    carousel: SkiaCarousel,
    pub p: ShaderCarouselProps,
    id: ControlId,
    /// The sources the effect was given.
    applied: (String, String, String),
    /// Past an end of a looped carousel the transition wraps to the other end (React wasWrapped).
    wrapped: Cell<bool>,
    /// The last transition: kept while a carousel that is not looped bounces past an end.
    last: Cell<Option<(usize, usize, f32)>>,
    /// The slides `on_from_to_changed` was last told of.
    reported: Option<(usize, usize)>,
    on_from_to_changed: Option<Box<dyn FnMut(&mut dyn Any, &mut Cx<'_>)>>,
}

impl SkiaShaderCarousel {
    /// A horizontal carousel filling the width, clipped to its bounds, cached as Image.
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> Build<SkiaShaderCarousel> {
        let mut inner = SkiaCarousel::default();
        inner.shader = Some(crate::controls::carousel::ShaderSwipe::new(50.0));
        let carousel = SkiaShaderCarousel {
            carousel: inner,
            p: ShaderCarouselProps::default(),
            // Set right below, once the builder reserved one.
            id: Handle::<SkiaShaderCarousel>::default().id(),
            applied: Default::default(),
            wrapped: Cell::new(false),
            last: Cell::new(None),
            reported: None,
            on_from_to_changed: None,
        };
        let mut build = Build::new(carousel)
            .horizontal_options(LayoutOptions::Fill)
            .is_clipped_to_bounds(true)
            .use_cache(CacheType::Image)
            .visual_effect(CarouselTransition::default());
        build.control_mut().id = build.id();
        build
    }

    /// The carousel inside: position, snap points, selected slide.
    pub fn carousel(&self) -> &SkiaCarousel {
        &self.carousel
    }

    /// The slide the transition comes from; `None` below two slides.
    // Port: React TransitionFromIndex
    pub fn transition_from_index(&self) -> Option<usize> {
        self.transition().map(|t| t.0)
    }

    /// The slide the transition goes to, 0 after the last one when looped.
    // Port: React TransitionToIndex
    pub fn transition_to_index(&self) -> Option<usize> {
        self.transition().map(|t| t.1)
    }

    /// How far the transition is, 0..1.
    pub fn transition_progress(&self) -> Option<f32> {
        self.transition().map(|t| t.2)
    }

    /// From, to and progress for the position of the carousel (React OnScrollProgressChanged).
    fn transition(&self) -> Option<(usize, usize, f32)> {
        let c = &self.carousel;
        let snaps = c.snap_points();
        let count = c.children_count();
        if count < 2 || snaps.len() != count {
            return None;
        }
        let max = count - 1;
        let along = |p: Point| if c.p.is_vertical { p.y } else { p.x };
        let last = along(snaps[max]);
        // React ScrollProgress: 0 at the first slide, 1 at the last.
        let progress = if last == 0.0 { 0.0 } else { along(c.current_position()) / last };
        let mut scaled = progress * max as f32;
        if c.p.is_looped {
            if scaled < 0.0 || scaled > max as f32 {
                // Beyond the strip: a wrap when panning, when going to the slide at the other end
                // (a virtual anchor) or when a wrap is shown already; else the rubber band at an end.
                let selected = c.selected_index();
                let wrap = c.is_user_panning()
                    || self.wrapped.get()
                    || (scaled < 0.0 && selected == max)
                    || (scaled > max as f32 && selected == 0);
                self.wrapped.set(wrap);
                let slides = count as f32;
                scaled = if wrap { scaled.rem_euclid(slides) } else { scaled.clamp(0.0, max as f32) };
            } else {
                self.wrapped.set(false);
            }
            let from = (scaled.floor() as usize).min(max);
            let t = (from, (from + 1) % count, scaled - from as f32);
            self.last.set(Some(t));
            return Some(t);
        }
        // Not looped: a bounce past an end keeps the last transition.
        if !(0.0..=1.0).contains(&progress)
            && let Some(t) = self.last.get()
        {
            return Some(t);
        }
        let from = if progress > 0.0 { (scaled.floor() as usize).min(max) } else { 0 };
        let t = if from < max { (from, from + 1, scaled - from as f32) } else { (max - 1, max, 1.0) };
        self.last.set(Some(t));
        Some(t)
    }
}

impl Has<ShaderCarouselProps> for SkiaShaderCarousel {
    fn part(&self) -> &ShaderCarouselProps {
        &self.p
    }
    fn part_mut(&mut self) -> &mut ShaderCarouselProps {
        &mut self.p
    }
}

impl Has<CarouselProps> for SkiaShaderCarousel {
    fn part(&self) -> &CarouselProps {
        &self.carousel.p
    }
    fn part_mut(&mut self) -> &mut CarouselProps {
        &mut self.carousel.p
    }
}

impl Has<SnappingProps> for SkiaShaderCarousel {
    fn part(&self) -> &SnappingProps {
        &self.carousel.sp
    }
    fn part_mut(&mut self) -> &mut SnappingProps {
        &mut self.carousel.sp
    }
}

impl Has<LayoutProps> for SkiaShaderCarousel {
    fn part(&self) -> &LayoutProps {
        Has::<LayoutProps>::part(&self.carousel)
    }
    fn part_mut(&mut self) -> &mut LayoutProps {
        Has::<LayoutProps>::part_mut(&mut self.carousel)
    }
}

impl Container for SkiaShaderCarousel {}

impl Control for SkiaShaderCarousel {
    fn inner(&self) -> Option<&dyn Control> {
        Some(&self.carousel)
    }
    fn inner_mut(&mut self) -> Option<&mut dyn Control> {
        Some(&mut self.carousel)
    }

    /// The transition sources go into the effect.
    fn on_props_changed(&mut self, cx: &mut Cx) {
        if let Some(s) = &mut self.carousel.shader {
            s.interrupted_ms = self.p.interrupted_transition_ms;
        }
        self.carousel.on_props_changed(cx);
        let wanted = (self.p.transition_shader.clone(), self.p.transition_shader_code.clone(), self.p.transition_template.clone());
        if wanted == self.applied {
            return;
        }
        let Some(node) = cx.tree.node_mut(self.id) else { return };
        let effect = node.base.visual_effects.iter_mut().find_map(|e| (e.as_mut() as &mut dyn Any).downcast_mut::<CarouselTransition>());
        if let Some(effect) = effect {
            effect.shader.set_shader_source(wanted.0.clone());
            effect.shader.set_shader_code(wanted.1.clone());
            effect.shader.set_shader_template(wanted.2.clone());
        }
        self.applied = wanted;
        cx.tree.invalidate(self.id, Dirty::REPAINT);
    }

    /// A new layout starts the transition over (React MeasureAbsolute: initialized = false).
    fn arrange(&mut self, cx: &mut LayoutCx) {
        self.last.set(None);
        self.carousel.arrange(cx);
    }
}

impl Mut<'_, SkiaShaderCarousel> {
    /// The next slide; from the last one to the first when looped. A running snap stops where it
    /// is, then the carousel goes on from there.
    // Port: C# GoNext
    pub fn go_next(&mut self) {
        if let Some(index) = self.carousel.next_index() {
            self.control_mut().carousel.order_index(index, true);
            self.mark(Dirty::APPLY);
        }
    }

    /// The slide before; from the first one to the last when looped.
    // Port: C# GoPrev
    pub fn go_prev(&mut self) {
        if let Some(index) = self.carousel.prev_index() {
            self.control_mut().carousel.order_index(index, true);
            self.mark(Dirty::APPLY);
        }
    }
}

/// The effect of a SkiaShaderCarousel:
/// `shader` is a `SkiaShaderEffect::transition()`, for extra uniforms through `Mut::effect_mut`.
// Port: React ShaderTransitionEffect as its TransitionEffect
pub struct CarouselTransition {
    pub shader: SkiaShaderEffect,
}

impl Default for CarouselTransition {
    fn default() -> Self {
        Self { shader: SkiaShaderEffect::transition() }
    }
}

impl SkiaEffect for CarouselTransition {
    fn gpu_lost(&mut self) {
        self.shader.gpu_lost();
    }

    fn is_post_renderer(&self) -> bool {
        true
    }

    fn render(&self, cx: &mut PaintCx<'_>, _cached: Option<&CachedTexture>) -> bool {
        let Some(node) = cx.node(cx.id) else { return false };
        let Some(carousel) = node.kind.as_deref().and_then(part::<SkiaShaderCarousel>) else { return false };
        let Some((from, to, progress)) = carousel.transition() else { return false };
        // Slides lie along the strip, where they were when their caches were recorded; their
        // textures are put where the carousel's content is, as an Image cache is recorded there.
        let shift = (cx.rect.left - node.base.rect.left, cx.rect.top - node.base.rect.top);
        let inner = crate::layout::content_rect(&node.base, cx.scale).with_offset(shift);
        let slides: Vec<Option<ControlId>> = node.children.iter().map(|&c| cx.node(c).map(|s| s.id)).collect();
        // An image starts on the whole pixel left and above the slide's effects margin; the shader's
        // 0..1 coordinates start at the content (as in DrawnUI), so the image is sampled that much in.
        let texture = |cx: &mut PaintCx<'_>, index: usize| -> Option<(Image, Point)> {
            let slide = (*slides.get(index)?)?;
            let cache = cx.render[slide.index as usize].cache.as_mut()?;
            let m = cache.margin();
            let image = cache.image(cx.gpu)?.0;
            let shift = Point::new(inner.left - (inner.left - m.left).floor(), inner.top - (inner.top - m.top).floor());
            Some((image, shift))
        };
        // No texture of the slide it comes from yet: the plain carousel shows.
        let Some((image, shift)) = texture(cx, from) else { return false };
        let (to, to_shift) = texture(cx, to).map_or((None, Point::default()), |(i, s)| (Some(i), s));
        let bounds = Rect::from_xywh(inner.left, inner.top, image.width() as f32 - shift.x, image.height() as f32 - shift.y);
        self.shader.render_textures_shifted(cx, Some(CachedTexture { image, bounds }), to, [shift, to_shift], &mut |u| u.set("progress", &[progress]))
    }

    fn shader_mut(&mut self) -> Option<&mut SkiaShaderEffect> {
        Some(&mut self.shader)
    }
}

/// After the slides moved (the carousel's tick): when the slides of the transition are other ones,
/// `on_from_to_changed` runs (DrawnUI SkiaShaderCarousel.FromToChanged). True when it ran.
pub(crate) fn report_from_to(cx: &mut Cx<'_>, id: ControlId, state: &mut dyn Any) -> bool {
    let Some(mut me) = cx.tree.find_mut::<SkiaShaderCarousel>(id) else { return false };
    let shader = me.control_mut();
    let now = shader.transition().map(|t| (t.0, t.1));
    if now == shader.reported {
        return false;
    }
    shader.reported = now;
    let Some(mut handler) = shader.on_from_to_changed.take() else { return false };
    handler(state, cx);
    if let Some(mut me) = cx.tree.find_mut::<SkiaShaderCarousel>(id) {
        me.control_mut().on_from_to_changed.get_or_insert(handler);
    }
    true
}

impl Build<SkiaShaderCarousel> {
    /// Runs when the transition is between other slides (DrawnUI FromToChanged): read them with
    /// `transition_from_index` / `transition_to_index`.
    pub fn on_from_to_changed<S: Any>(mut self, mut f: impl FnMut(Handle<SkiaShaderCarousel>, &mut S, &mut Cx<'_>) + 'static) -> Self {
        let me = self.handle();
        let shader = self.control_mut();
        shader.carousel.reports_from_to = true;
        shader.on_from_to_changed = Some(Box::new(move |state, cx| f(me, state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>()), cx)));
        self
    }
}
