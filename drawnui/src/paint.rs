//! Rendering a control: opacity layer, transform, clip, then its cache or its content.
//! Same order as DrawnUI SkiaControl.Render.

use std::any::Any;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use skia_safe::{
    BlendMode, ClipOp, Color, Color4f, FilterMode, ISize, Image, ImageFilter, Matrix, MipmapMode, Paint, PathBuilder, Picture,
    PictureRecorder, Point, Rect, SamplingOptions, Shader, Surface,
    canvas::{SaveLayerRec, SrcRectConstraint},
    gradient::{self, Gradient, Interpolation},
    image_filters,
};

use skia_safe::QuickReject as _;

use crate::control::{Control, PaintCx, Target};
use crate::controls::backdrop::{BackdropPaint, SkiaBackdrop};
use crate::controls::layout::SkiaLayout;
use crate::controls::shape::ShapeCache;
use crate::effects::{self, CachedTexture};
use crate::tree::{Base, ControlId, ControlProps, Cx, RenderSlot, Tree};
use crate::types::{CacheType, GradientType, SkiaGradient, SkiaShadow, Thickness};

/// What a cached control replays instead of painting again.
pub(crate) struct CachedObject {
    pub(crate) content: CachedContent,
    /// What was recorded, canvas pixels at recording time: the control's rect grown by `margin`
    /// (DrawnUI keeps the two apart as RecordingArea and Bounds). Only the blit uses it; layout
    /// and hit testing know the control's own rect alone.
    bounds: Rect,
    /// The effects margin of the control and its descendants the cache was recorded with.
    margin: Thickness,
    scale: f32,
    /// The `use_cache` it was recorded for.
    kind: CacheType,
    /// A picture recorded to be drawn distorted: the image caches in it took smooth sampling
    /// (DrawnUI PlaybackDistorted).
    playback_distorted: bool,
    /// A picture holding image cache blits, whose sampling was fixed when it was recorded (DrawnUI
    /// HasImageBlits): recorded again when its playback changes between straight and distorted.
    image_blits: bool,
    /// A picture drawn into an image for the shader effects drawn in its place (DrawnUI
    /// CachedObject.GetPictureImage): made at their first draw, kept while the cache lives.
    picture_image: Option<Image>,
    /// An Image cache drawn into a bigger surface (`surface_size`): the size of its own pixels, at
    /// the top-left. The blit takes only those; readers of the cache as a texture get a copy of them.
    pixels: Option<ISize>,
    /// The folded opacity a picture was recorded with (`fold_opacity`); 1 for an image, whose
    /// blit takes the opacity instead.
    alpha: f32,
}

pub(crate) enum CachedContent {
    Picture(Picture),
    Image(Image),
}

impl CachedObject {
    fn cache_type(&self) -> CacheType {
        self.kind
    }

    /// Lives on the GPU context: a texture, or a picture that may draw one.
    fn on_gpu(&self) -> bool {
        match &self.content {
            CachedContent::Image(image) => image.is_texture_backed(),
            CachedContent::Picture(_) => true,
        }
    }

    /// The CPU bitmap of an ImageDoubleBuffered cache, made for `bounds`.
    fn double_buffered(image: Image, bounds: Rect, margin: Thickness, scale: f32) -> Self {
        let (playback_distorted, image_blits) = (false, false);
        let picture_image = None;
        Self { content: CachedContent::Image(image), bounds, margin, scale, kind: CacheType::ImageDoubleBuffered, playback_distorted, image_blits, picture_image, pixels: None, alpha: 1.0 }
    }

    /// The bitmap of an Image cache, its own pixels only, and the canvas rect it was recorded for.
    pub(crate) fn image(&mut self, gpu: &mut crate::Gpu) -> Option<(Image, Rect)> {
        let CachedContent::Image(image) = &self.content else { return None };
        let Some(size) = self.pixels else { return Some((image.clone(), self.bounds)) };
        if self.picture_image.is_none() {
            let mut surface = gpu.offscreen(size.width, size.height)?;
            surface.canvas().draw_image(image, (0, 0), None);
            self.picture_image = gpu.snapshot(&mut surface, None);
        }
        Some((self.picture_image.clone()?, self.bounds))
    }

    /// The size of its own pixels in a bigger bitmap.
    pub(crate) fn pixels(&self) -> Option<ISize> {
        self.pixels
    }

    fn is_image(&self) -> bool {
        matches!(self.content, CachedContent::Image(_))
    }

    /// The cache as an image, for the post renderers drawn in its place (DrawnUI CachedImage): an
    /// image cache itself; a picture drawn into an image of its bounds once (on the GPU when there
    /// is one), kept while the cache lives, so a uniform change or a tick is one shader pass.
    pub(crate) fn effect_image(&mut self, gpu: &mut crate::Gpu) -> Option<Image> {
        match &self.content {
            CachedContent::Image(_) => self.image(gpu).map(|(image, _)| image),
            CachedContent::Picture(picture) => {
                if self.picture_image.is_none() {
                    let b = self.bounds;
                    let (width, height) = (b.width().ceil() as i32, b.height().ceil() as i32);
                    if width <= 0 || height <= 0 {
                        return None;
                    }
                    let mut surface = gpu.offscreen(width, height)?;
                    let canvas = surface.canvas();
                    canvas.clear(Color::TRANSPARENT);
                    canvas.translate((-b.left, -b.top));
                    canvas.draw_picture(picture, None, None);
                    self.picture_image = gpu.snapshot(&mut surface, None);
                }
                self.picture_image.clone()
            }
        }
    }

    /// The effects margin it was recorded with: its bounds are the control's rect grown by it.
    pub(crate) fn margin(&self) -> Thickness {
        self.margin
    }

    /// It blits an image, or holds image blits: a picture recorded while it is drawn holds them too.
    fn blits_images(&self) -> bool {
        matches!(self.content, CachedContent::Image(_)) || self.image_blits
    }

    /// Replays the cache with its top-left moved to (left, top). `distorted`: the canvas does more
    /// than move it (`will_draw_distorted`).
    fn draw(&self, canvas: &skia_safe::Canvas, left: f32, top: f32, distorted: bool, alpha: f32) {
        match &self.content {
            // Nearest keeps a bitmap that is only moved sharp, pixel for pixel; scaled, turned or
            // projected it takes linear sampling and mipmaps (DrawnUI LinearLinear), else stair
            // steps on every edge.
            CachedContent::Image(image) => {
                let sampling = match distorted {
                    true => SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear),
                    false => SamplingOptions::new(FilterMode::Nearest, MipmapMode::None),
                };
                // The bitmap's own edges antialiased, dithered when distorted (DrawnUI
                // PaintRenderObject): a turned bitmap has no stair steps along its border either.
                let mut paint = Paint::default();
                paint.set_anti_alias(true).set_dither(distorted).set_alpha_f(alpha);
                match self.pixels {
                    None => canvas.draw_image_with_sampling_options(image, (left, top), sampling, Some(&paint)),
                    // Only its own pixels, sampled as if the bitmap ended there (Strict).
                    Some(size) => {
                        let src = Rect::from_isize(size);
                        let dst = src.with_offset((left, top));
                        canvas.draw_image_rect_with_sampling_options(image, Some((&src, SrcRectConstraint::Strict)), dst, sampling, &paint)
                    }
                };
            }
            CachedContent::Picture(picture) => {
                canvas.save();
                canvas.translate((left - self.bounds.left, top - self.bounds.top));
                canvas.draw_picture(picture, None, None);
                canvas.restore();
            }
        }
    }
}

/// `rect` with a margin in pixels added on every side.
fn grow(rect: Rect, margin: &Thickness) -> Rect {
    Rect::new(rect.left - margin.left, rect.top - margin.top, rect.right + margin.right, rect.bottom + margin.bottom)
}

/// Pixels a control and its descendants paint outside the control's rect, per side, on whole
/// pixels (DrawnUI AggregatedEffectsMarginPixels). Position-agnostic as DrawnUI for .NET: the overflow of
/// a child counts on the same side of every ancestor, wherever the child sits. Kept per control
/// until something below it changes, so an unchanged subtree is never walked again.
fn effects_margin(cx: &mut PaintCx, id: ControlId) -> Thickness {
    let Some(node) = cx.node(id) else { return Thickness::ZERO };
    let (slot, epoch) = (id.index as usize, node.base.content_epoch);
    if let Some((for_epoch, for_scale, margin)) = cx.render[slot].effects
        && for_epoch == epoch
        && for_scale == cx.scale
    {
        return margin;
    }
    let mut own = node.kind.as_deref().map_or(Thickness::ZERO, |kind| kind.effects_margin(cx.scale));
    if !node.base.visual_effects.is_empty() {
        own = own.max(effects::margin(&node.base, cx.scale));
    }
    let round = f32::round_ties_even;
    let mut margin = Thickness::new(round(own.left), round(own.top), round(own.right), round(own.bottom));
    for &child in &node.children {
        margin = margin.max(effects_margin(cx, child));
    }
    cx.render[slot].effects = Some((epoch, cx.scale, margin));
    margin
}

fn has_matrix_transform(p: &ControlProps) -> bool {
    p.rotation != 0.0 || p.scale_x != 1.0 || p.scale_y != 1.0 || p.skew_x != 0.0 || p.skew_y != 0.0 || has_3d(p)
}

fn has_3d(p: &ControlProps) -> bool {
    p.rotation_x != 0.0 || p.rotation_y != 0.0 || p.rotation_z != 0.0 || p.translation_z != 0.0
}

/// Pixels from the viewer to the screen in the 3D part of a render transform (DrawnUI
/// Sk3dView.CameraDistance: 8 inches at 72 per inch, as Android's Camera).
const CAMERA_DISTANCE: f32 = 576.0;

/// The 3D part of the render transform, around the pivot (DrawnUI Create3dMatrix): RotationX,
/// then RotationY, then RotationZ, seen with perspective from the camera, and TranslationZ as
/// depth: a control at depth z draws CAMERA_DISTANCE / (CAMERA_DISTANCE - z) times its size,
/// turned or flat.
fn matrix_3d(p: &ControlProps) -> Matrix {
    let (sx, cx) = p.rotation_x.to_radians().sin_cos();
    let (sy, cy) = p.rotation_y.to_radians().sin_cos();
    let (sz, cz) = (-p.rotation_z).to_radians().sin_cos();
    let depth = (CAMERA_DISTANCE - p.translation_z).max(1.0) / CAMERA_DISTANCE;
    #[rustfmt::skip]
    let m = Matrix::new_all(
        cy * cz, cy * sz, 0.0,
        sx * sy * cz - cx * sz, sx * sy * sz + cx * cz, 0.0,
        (cx * sy * cz + sx * sz) / CAMERA_DISTANCE, (cx * sy * sz - sx * cz) / CAMERA_DISTANCE, depth,
    );
    m
}

/// Draws a frame lying on its side onto a surface of `width` x `height` pixels: a quarter turn
/// clockwise, or the other way.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn quarter_turn(clockwise: bool, width: f32, height: f32) -> Matrix {
    if clockwise {
        Matrix::new_all(0.0, -1.0, width, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0)
    } else {
        Matrix::new_all(0.0, 1.0, 0.0, -1.0, 0.0, height, 0.0, 0.0, 1.0)
    }
}

#[cfg(test)]
#[test]
fn a_turned_frame_fills_the_surface_and_stays_sharp() {
    // A 200 x 100 frame on a 100 x 200 surface: its top left corner, then its top right one.
    for (clockwise, corners) in [(true, [(100.0, 0.0), (100.0, 200.0)]), (false, [(0.0, 200.0), (0.0, 0.0)])] {
        let m = quarter_turn(clockwise, 100.0, 200.0);
        assert_eq!(m.map_xy(0.0, 0.0), corners[0].into());
        assert_eq!(m.map_xy(200.0, 0.0), corners[1].into());
        assert_eq!(m.map_rect(Rect::from_wh(200.0, 100.0)).0, Rect::from_wh(100.0, 200.0));
        assert!(is_move_only(&m) && m.rect_stays_rect());
    }
    assert!(!is_move_only(&Matrix::scale((2.0, 2.0))));
}

/// The matrix only moves, mirrors or turns by quarters what is drawn, so an image keeps its pixels 1:1 and nearest
/// sampling stays sharp (DrawnUI SkiaSamplingOptions.IsMoveOnly).
fn is_move_only(m: &Matrix) -> bool {
    let mut v = [0.0; 9];
    m.get_9(&mut v);
    let [scale_x, skew_x, _, skew_y, scale_y, _, persp_0, persp_1, persp_2] = v;
    let straight = skew_x == 0.0 && skew_y == 0.0 && scale_x.abs() == 1.0 && scale_y.abs() == 1.0;
    // A phone in landscape: the whole frame is drawn turned (`host_desktop` Vulkan `turn`).
    let quarter = scale_x == 0.0 && scale_y == 0.0 && skew_x.abs() == 1.0 && skew_y.abs() == 1.0;
    (straight || quarter) && persp_0 == 0.0 && persp_1 == 0.0 && persp_2 == 1.0
}

/// What is drawn now on the canvas of `cx` ends up scaled, turned, skewed or projected on screen:
/// by the control's own transform or an ancestor's (the canvas matrix), or by those of the picture
/// it is recorded into (DrawnUI WillDrawDistorted). Images then need smooth sampling.
fn will_draw_distorted(cx: &PaintCx) -> bool {
    cx.playback_distorted || !is_move_only(&cx.canvas.local_to_device_as_3x3())
}

/// Left/Top on a cached control with no other transform: the cache is blitted at an offset, no
/// matrix on the canvas.
fn offset_only(base: &Base) -> bool {
    let p = &base.p;
    (p.left != 0.0 || p.top != 0.0)
        && base.cache_type() != CacheType::None
        && p.translation_x == 0.0
        && p.translation_y == 0.0
        && !has_matrix_transform(p)
}

/// The matrix a control is drawn with, when it has one (see `render`).
fn control_matrix(base: &Base, scale: f32) -> Option<Matrix> {
    let p = &base.p;
    if offset_only(base) {
        return Some(Matrix::translate((p.left * scale, p.top * scale)));
    }
    let moved = p.translation_x != 0.0 || p.translation_y != 0.0 || p.left != 0.0 || p.top != 0.0;
    (moved || has_matrix_transform(p)).then(|| render_transform(base, scale))
}

/// T(pivot + move) · 3D · scale/skew · rotation · T(-pivot), in canvas pixels (DrawnUI
/// ApplyTransforms).
fn render_transform(base: &Base, scale: f32) -> Matrix {
    let p = &base.p;
    let shift = Point::new((p.translation_x + p.left) * scale, (p.translation_y + p.top) * scale);
    if !has_matrix_transform(p) {
        return Matrix::translate(shift);
    }
    let pivot = Point::new(base.rect.left + base.rect.width() * p.anchor_x, base.rect.top + base.rect.height() * p.anchor_y);
    let kx = if p.skew_x != 0.0 { p.skew_x.to_radians().tan() } else { 0.0 };
    let ky = if p.skew_y != 0.0 { p.skew_y.to_radians().tan() } else { 0.0 };
    let mut m = Matrix::translate(pivot + shift);
    if has_3d(p) {
        m.pre_concat(&matrix_3d(p));
    }
    m.pre_concat(&Matrix::new_all(p.scale_x, kx, 0.0, ky, p.scale_y, 0.0, 0.0, 0.0, 1.0));
    if p.rotation != 0.0 {
        m.pre_concat(&Matrix::rotate_deg(p.rotation));
    }
    m.pre_concat(&Matrix::translate(-pivot));
    m
}

/// Draws one control with the canvas of `cx`. `cx` describes the parent; it is restored on return.
pub(crate) fn render(cx: &mut PaintCx, id: ControlId) {
    let Some(node) = cx.node(id) else { return };
    let base = &node.base;
    let p = &base.p;
    // An off-screen subtree is drawn only into the pictures `PaintCx::record_child` makes.
    if !p.is_visible || p.opacity <= 0.0 || (base.offscreen && !cx.offthread) {
        return;
    }
    let canvas = cx.canvas;
    let scale = cx.scale;
    let moved = p.translation_x != 0.0 || p.translation_y != 0.0 || p.left != 0.0 || p.top != 0.0;
    let offset_only = offset_only(base);
    let need_transform = (moved || has_matrix_transform(p)) && !offset_only;

    let mut offset = Point::default();
    let slot = id.index as usize;
    let matrix = need_transform.then(|| render_transform(base, scale));
    if offset_only {
        offset = Point::new(p.left * scale, p.top * scale);
        // Gestures still map through it.
        cx.render[slot].matrix = Some(Matrix::translate(offset));
    } else {
        cx.render[slot].matrix = matrix;
    }

    // The control lies outside the clip (content scrolled out of its scroll, a cache being
    // recorded for another area): its subtree is not painted and its caches are not recorded
    // (DrawnUI Virtualisation: by the control's own rect, whatever its children overflow by).
    let painted = grow(base.rect, &effects_margin(cx, id)).with_offset(offset);
    if canvas.quick_reject(&matrix.map_or(painted, |m| m.map_rect(painted).0)) {
        return;
    }

    let mut saved = false;
    // Opacity goes into the draws when they cannot overlap (`fold_opacity`), else into a layer.
    let fold = p.opacity < 1.0 && fold_opacity(cx, id, node);
    if p.opacity < 1.0 && !fold {
        let mut layer = Paint::default();
        layer.set_alpha_f(p.opacity.clamp(0.0, 1.0));
        canvas.save_layer(&SaveLayerRec::default().paint(&layer));
        saved = true;
    } else if need_transform {
        canvas.save();
        saved = true;
    }
    if let Some(matrix) = &matrix {
        canvas.concat(matrix);
    }

    if p.is_clipped_to_bounds {
        if !saved {
            canvas.save();
            saved = true;
        }
        // ClipEffects, as DrawnUi.React: true cuts at the rect; false lets through what the
        // subtree paints outside on purpose (its shadows), grown by the effects margin (C# always
        // grows it).
        let clip = match p.clip_effects {
            true => base.rect,
            false => grow(base.rect, &effects_margin(cx, id)),
        };
        canvas.clip_rect(clip.with_offset(offset), ClipOp::Intersect, clip_antialiased(canvas));
    }

    let alpha = cx.alpha;
    if fold {
        cx.alpha *= p.opacity.clamp(0.0, 1.0);
    }
    render_content(cx, id, base, offset);
    paint_overlays(cx, id, base.rect.with_offset(offset));
    cx.alpha = alpha;

    if saved {
        canvas.restore();
    }
}

/// Opacity without a layer (Flutter's opacity peephole): a layer per translucent control is an
/// offscreen pass on the GPU (a render target switch and a draw back), the largest cost of a list
/// whose rows show translucent text. It is folded into the draws when they cannot overlap each
/// other: an Image cache (its blit takes the alpha; its content is recorded at full opacity), or
/// a control without children that draws text alone or a fill alone (`Control::folds_opacity`;
/// its picture cache is recorded with the alpha and recorded again when it changes). Anything
/// else keeps the layer: children that may overlap, post renderers and overlay effects (drawn in
/// the layer), a picture being recorded for a worker.
fn fold_opacity(cx: &PaintCx, id: ControlId, node: &crate::tree::Node) -> bool {
    let base = &node.base;
    if cx.offthread || effects::has_post_renderer(base) || cx.animators.iter().any(|a| a.control == id && a.overlay.is_some()) {
        return false;
    }
    match base.cache_type() {
        CacheType::Image => true,
        CacheType::None | CacheType::Operations => node.children.is_empty() && node.kind.as_deref().is_some_and(|k| k.folds_opacity(base)),
        _ => false,
    }
}

/// Cache blit or live paint, then the post renderer effects: the part a transform or an opacity
/// layer wraps.
fn render_content(cx: &mut PaintCx, id: ControlId, base: &Base, offset: Point) {
    let cache_type = base.cache_type();
    let slot = id.index as usize;
    let rect = base.rect.with_offset(offset);
    let post = effects::has_post_renderer(base);
    let baked = cache_type == CacheType::ImageDoubleBuffered && cx.bakes.enabled;
    // A worker's picture takes no GPU texture: a cache on the GPU is painted live into it and left
    // as it is. An ImageDoubleBuffered bitmap is in CPU memory: it is drawn.
    let live = cx.offthread && !baked;
    if cache_type == CacheType::None || live {
        if !live && let Some(old) = cx.render[slot].cache.take() {
            cx.drops.push(old);
        }
        paint_content(cx, id, cx.canvas, rect);
        // DrawnUI DrawDirectInternal: the effects take what was painted.
        if post {
            effects::post_render(cx, id, base, rect, None);
        }
        return;
    }

    // The cache holds what the subtree paints outside the rect too. A cache that is still valid
    // was recorded with the margin the subtree has now.
    let margin = match &cx.render[slot].cache {
        Some(c) if cx.render[slot].cache_epoch == base.content_epoch && c.scale == cx.scale => c.margin,
        _ => effects_margin(cx, id),
    };
    let r = match cache_type {
        // The area the canvas shows, in the control's own coordinates (before its offset).
        CacheType::OperationsFull => cx.canvas.local_clip_bounds().unwrap_or(base.rect).with_offset((-offset.x, -offset.y)),
        _ => cache_rect(base.rect, &margin, cache_type),
    };
    // A picture holds the opacity folded into it (`fold_opacity`); an image takes it at its blit.
    let alpha = if matches!(cache_type, CacheType::Operations | CacheType::OperationsFull) { cx.alpha } else { 1.0 };
    let mut stale = cx.render[slot].cache.as_ref().is_none_or(|c| {
        c.alpha != alpha
            || cx.render[slot].cache_epoch != base.content_epoch
            || c.cache_type() != cache_type
            || c.scale != cx.scale
            || c.bounds.width().round() != r.width().round()
            || c.bounds.height().round() != r.height().round()
    });
    // A picture replays the image caches blitted into it with the sampling chosen when it was
    // recorded: recorded again when it goes from straight to distorted or back (a card with a
    // cached child starts to turn), else the turned child stays jagged (DrawnUI SamplingMismatch).
    if let Some(c) = &cx.render[slot].cache
        && c.image_blits
        && c.playback_distorted != will_draw_distorted(cx)
    {
        stale = true;
    }
    let missing = if baked {
        double_buffered(cx, id, base, r, margin)
    } else {
        if stale {
            record_stale(cx, id, base, cache_type, r, margin, offset);
        }
        Missing::Live
    };
    // A double-buffered cache kept after a failed record was made with its own, older margin.
    let r = match &cx.render[slot].cache {
        Some(c) if c.margin != margin => cache_rect(base.rect, &c.margin, cache_type),
        _ => r,
    };
    draw_cache(cx, id, base, rect, r, offset, post, missing);
}

/// A new cache for a stale one; a failed ImageDoubleBuffered record keeps the last one.
#[allow(clippy::too_many_arguments)]
fn record_stale(cx: &mut PaintCx, id: ControlId, base: &Base, cache_type: CacheType, r: Rect, margin: Thickness, offset: Point) {
    let slot = id.index as usize;
    // ImageComposite draws into the surface its last bitmap was taken from: that bitmap goes first,
    // so the surface is drawn on without copying its pixels (Skia copy-on-write: a raster surface
    // would keep the copy as long as it lives, a GPU one copy its texture every record; 6cw).
    if cache_type == CacheType::ImageComposite {
        drop(cx.render[slot].cache.take());
    }
    let recorded = record(cx, id, base, cache_type, r, margin, offset);
    match recorded {
        // DrawnUI ImageDoubleBuffered: while a new cache cannot be made, the last one is drawn.
        None if cache_type == CacheType::ImageDoubleBuffered && cx.render[slot].cache.is_some() => {}
        recorded => {
            if let Some(old) = std::mem::replace(&mut cx.render[slot].cache, recorded) {
                cx.drops.push(old);
            }
            cx.render[slot].cache_epoch = base.content_epoch;
            cx.render[slot].records += 1;
        }
    }
}

/// A rectangle clip (a scroll's viewport, clip to bounds) cuts on whole pixels while the canvas
/// only moves or scales (C# ClipSmart): content moving under an antialiased edge takes another GPU
/// program for every kind of draw crossing it, compiled in the frame it first crosses (Mali: 11-17
/// ms in a first fling). Turned, skewed or in perspective it is antialiased, else its edge shows
/// stair steps (C# clips those hard too).
pub(crate) fn clip_antialiased(canvas: &skia_safe::Canvas) -> bool {
    !canvas.local_to_device_as_3x3().rect_stays_rect()
}

/// What a control shows this frame while it has no cache.
#[derive(Clone, Copy, PartialEq)]
enum Missing {
    /// Its content, painted live (no surface for a cache).
    Live,
    /// DrawnUI DrawPlaceholder: every frame until its first bitmap is back.
    Placeholder,
    /// Nothing (it has a bitmap, which is drawn).
    Nothing,
}

/// Blits the cache (recorded for `r`, the control's rect grown by the cache's margin) or draws
/// what a missing one shows, then the post renderers.
#[allow(clippy::too_many_arguments)]
fn draw_cache(cx: &mut PaintCx, id: ControlId, base: &Base, rect: Rect, r: Rect, offset: Point, post: bool, missing: Missing) {
    let slot = id.index as usize;
    let (left, top) = (r.left + offset.x, r.top + offset.y);
    // DrawnUI DrawRenderObject: a cache is not drawn under post renderers, they sample it and draw
    // in its place (a transparent result hides the control); a picture cache gives them its picture
    // drawn into an image (drawnui-cross 6ae).
    let texture = match &mut cx.render[slot].cache {
        Some(cache) if post && !cx.offthread => cache.effect_image(cx.gpu).map(|image| {
            let bounds = Rect::from_xywh(left, top, image.width() as f32, image.height() as f32);
            CachedTexture { image, bounds }
        }),
        _ => None,
    };
    if let Some(texture) = &texture
        && effects::post_render(cx, id, base, rect, Some(texture))
    {
        return;
    }
    match &cx.render[slot].cache {
        Some(cache) => {
            let distorted = cache.is_image() && will_draw_distorted(cx);
            if cache.blits_images() {
                cx.image_blits.set(cx.image_blits.get() + 1);
            }
            cache.draw(cx.canvas, left, top, distorted, cx.alpha);
        }
        None => match missing {
            // No surface for the cache: draw live.
            Missing::Live => paint_content(cx, id, cx.canvas, rect),
            Missing::Placeholder => placeholder(cx, base, rect),
            Missing::Nothing => {}
        },
    }
    if post && texture.is_none() {
        effects::post_render(cx, id, base, rect, None);
    }
}

/// The side of the surface an Image cache of `pixels` is drawn into: rounded up to a step, so
/// caches of nearby sizes (list rows of different heights) take the GPU textures that others left,
/// instead of a new texture each.
fn surface_size(pixels: i32) -> i32 {
    let step = match pixels {
        ..=256 => 32,
        ..=1024 => 64,
        _ => 128,
    };
    (pixels + step - 1) / step * step
}

/// What a cache of the control records: its rect grown by `margin`. Image caches are rasterized
/// over whole device pixels, so the blit lands 1:1.
fn cache_rect(rect: Rect, margin: &Thickness, cache_type: CacheType) -> Rect {
    let grown = grow(rect, margin);
    match cache_type {
        CacheType::Operations => grown,
        _ => Rect::new(grown.left.floor(), grown.top.floor(), grown.right.ceil(), grown.bottom.ceil()),
    }
}

/// DrawnUI ImageDoubleBuffered with the host's workers (`bakes`): new content is recorded into a
/// picture a worker draws into a CPU bitmap; meanwhile the last bitmap shows as it was made (its
/// size, at the control's place). The same content at a new size or scale is made in the frame
/// (DrawnUI TrySyncRebuildStaleSize), unless a bake is out. At most one bake per control is out:
/// a change meanwhile is recorded once it is back.
fn double_buffered(cx: &mut PaintCx, id: ControlId, base: &Base, r: Rect, margin: Thickness) -> Missing {
    let slot = id.index as usize;
    // A cache of another type (use_cache changed) may be on the GPU: it goes.
    if cx.render[slot].cache.as_ref().is_some_and(|c| c.kind != CacheType::ImageDoubleBuffered) {
        let old = cx.render[slot].cache.take().expect("just seen");
        cx.drops.push(old);
    }
    // A recycled cell bound to another item: the last bitmap shows the previous item, never drawn
    // again (the placeholder shows until the new one is back). The same item keeps it.
    let item = item_of(cx.nodes, id);
    if cx.render[slot].cache.is_some() && cx.render[slot].cache_item != item {
        let old = cx.render[slot].cache.take().expect("just seen");
        cx.drops.push(old);
    }
    // A bake is out: the bitmap it replaces shows, or the placeholder until the first one is back
    // (C# 23b52ad0: on every frame, never over a bitmap; it used to show one frame, then a hole).
    if cx.bakes.flying(id) {
        return Missing::Placeholder;
    }
    let epoch = base.content_epoch;
    let failed = cx.bakes.failed(id) == Some(epoch);
    let Some(cache) = &cx.render[slot].cache else {
        if failed {
            return Missing::Live;
        }
        let Some(picture) = record_offthread(cx, id, base, r) else {
            // Nothing to bake: tried once per content, not on every frame.
            cx.bakes.set_failed(id, epoch);
            return Missing::Live;
        };
        cx.bakes.send(id, picture, epoch, item, r, margin, cx.scale);
        return Missing::Placeholder;
    };
    let content = cx.render[slot].cache_epoch != epoch;
    let resized = (cache.bounds.width() - r.width()).abs() > 1.0
        || (cache.bounds.height() - r.height()).abs() > 1.0
        || cache.scale != cx.scale;
    if content && !failed {
        match record_offthread(cx, id, base, r) {
            Some(picture) => cx.bakes.send(id, picture, epoch, item, r, margin, cx.scale),
            // Nothing to bake: the last bitmap stays, tried again only for other content.
            None => cx.bakes.set_failed(id, epoch),
        }
    } else if resized && !content {
        let made = record_offthread(cx, id, base, r).and_then(|picture| crate::bakes::rasterize(&picture, r));
        match made {
            Some(image) => {
                let cache = CachedObject::double_buffered(image, r, margin, cx.scale);
                if let Some(old) = cx.render[slot].cache.replace(cache) {
                    cx.drops.push(old);
                }
                cx.render[slot].cache_item = item;
                cx.render[slot].records += 1;
            }
            None => cx.bakes.set_failed(id, epoch),
        }
    }
    Missing::Nothing
}

/// DrawnUI AutoCache for the controls that move their content (`Tree::movers`): each one that
/// wants `Operations` now draws with it (`Base::cache_type`), the app's `use_cache` untouched, so
/// switched off it draws with the app's type again. A handful of controls per frame.
pub(crate) fn auto_cache(tree: &mut crate::tree::Tree) {
    for index in 0..tree.movers.len() {
        let id = tree.movers[index];
        let Some(node) = tree.node_mut(id) else { continue };
        let wants = node.kind.as_deref().and_then(|k| k.auto_cache_operations()) == Some(true);
        if node.base.auto_operations != wants {
            node.base.auto_operations = wants;
            tree.invalidate(id, crate::types::Dirty::DRAW);
        }
    }
}

/// The recycled list item `id` shows: the `context_index` of the cell it is in (itself or the
/// nearest parent that has one); `None` outside recycled lists and in a cell that keeps its pixels
/// across a rebind (`destroy_cache_on_context_change` off).
pub(crate) fn item_of(nodes: &[Option<crate::tree::Node>], id: ControlId) -> Option<usize> {
    let node = |id: ControlId| nodes.get(id.index as usize)?.as_ref().filter(|n| n.id == id);
    let mut at = Some(id);
    while let Some(n) = at.and_then(node) {
        if n.base.context_index.is_some() {
            return n.base.context_index.filter(|_| n.base.p.destroy_cache_on_context_change);
        }
        at = n.parent;
    }
    None
}

/// What `id` paints, recorded for a worker: no GPU texture goes in (`PaintCx::offthread`).
fn record_offthread(cx: &mut PaintCx, id: ControlId, base: &Base, r: Rect) -> Option<Picture> {
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(r, false);
    let was = std::mem::replace(&mut cx.offthread, true);
    let outer = cx.target.take();
    // A worker draws it 1:1 into a bitmap, at full opacity.
    let playback = std::mem::replace(&mut cx.playback_distorted, false);
    let alpha = std::mem::replace(&mut cx.alpha, 1.0);
    paint_content(cx, id, canvas, base.rect);
    (cx.playback_distorted, cx.alpha) = (playback, alpha);
    cx.target = outer;
    cx.offthread = was;
    recorder.finish_recording_as_picture(None)
}

/// DrawnUI DrawPlaceholder: the control's background color, else a faint gray.
fn placeholder(cx: &mut PaintCx, base: &Base, rect: Rect) {
    let color = base.p.background_color.filter(|c| c.a() > 2).unwrap_or(Color::from_argb(32, 128, 128, 128));
    let mut paint = Paint::default();
    paint.set_color(color);
    cx.canvas.draw_rect(rect, &paint);
}

/// The GPU context changed (DrawnUI GraphicContextMismatch, found for every control at once
/// instead of at each one's next draw): caches, kept surfaces and effect textures of the old one go
/// and are made again as they are painted. CPU bitmaps stay (ImageDoubleBuffered on the desktop,
/// decoded pictures, SVG rasters).
pub(crate) fn gpu_changed(tree: &mut Tree) {
    for render in &mut tree.render {
        if render.cache.as_ref().is_some_and(CachedObject::on_gpu) {
            render.cache = None;
        }
        render.paints = None;
    }
    for node in tree.nodes.iter_mut().flatten() {
        for effect in &mut node.base.visual_effects {
            effect.gpu_lost();
        }
    }
    tree.needs_frame = true;
}

/// A worker's bitmap of an ImageDoubleBuffered cache is back: it becomes the control's cache and
/// the controls above draw it again. A failed one is not tried again until the content changes.
pub(crate) fn bake_arrived(tree: &mut Tree, request: u32, image: Option<Image>) {
    let Some((slot, flying)) = tree.bakes.arrived(request) else { return };
    if tree.node(flying.control).is_none() {
        return;
    }
    // Made for the item the recycled cell showed before: thrown away, the next bake follows.
    let image = image.filter(|_| item_of(&tree.nodes, flying.control) == flying.item);
    match image {
        Some(image) => {
            let cache = CachedObject::double_buffered(image, flying.bounds, flying.margin, flying.scale);
            let render = &mut tree.render[slot];
            if let Some(old) = render.cache.replace(cache) {
                tree.drops.push(old);
            }
            render.cache_epoch = flying.epoch;
            render.cache_item = flying.item;
            render.records += 1;
        }
        None if item_of(&tree.nodes, flying.control) != flying.item => {}
        None => tree.bakes.set_failed(flying.control, flying.epoch),
    }
    tree.invalidate(flying.control, crate::types::Dirty::REPAINT);
    tree.needs_frame = true;
}

/// Records the content of a control into a new cache for the rect `r`: its own rect grown by
/// `margin`. `offset` moves it where it is drawn.
/// Many phones' GPUs take textures up to 8192 px a side; a larger cache surface can cost a whole
/// frame to draw (C# SkiaControl.Cache.cs `GpuTextureLimit`). Logged once per control, nothing
/// else changes.
const GPU_TEXTURE_LIMIT: i32 = 8192;

fn warn_big_cache(cx: &mut PaintCx, id: ControlId, base: &Base, w: i32, h: i32) {
    if (w <= GPU_TEXTURE_LIMIT && h <= GPU_TEXTURE_LIMIT) || !cx.gpu.is_gpu() || !cx.gpu.big_caches.insert(id) {
        return;
    }
    let name = cx.node(id).and_then(|n| n.kind.as_deref()).map_or("control", |k| {
        let name = k.type_name();
        let plain = name.split('<').next().unwrap_or(name);
        plain.rsplit("::").next().unwrap_or(plain)
    });
    let tag = if base.p.tag.is_empty() { String::new() } else { format!(" {}", base.p.tag) };
    crate::engine_log(&format!(
        "[Cache] {name}{tag} caches {w}x{h} px, past the {GPU_TEXTURE_LIMIT} px GPU texture limit of many phones, which can cost a whole frame to draw. For tall scroll content use UseCache = Operations."
    ));
}

fn record(
    cx: &mut PaintCx,
    id: ControlId,
    base: &Base,
    cache_type: CacheType,
    r: Rect,
    margin: Thickness,
    offset: Point,
) -> Option<CachedObject> {
    let scale = cx.scale;
    match cache_type {
        CacheType::Operations | CacheType::OperationsFull => {
            let mut recorder = PictureRecorder::new();
            let canvas = recorder.begin_recording(r, false);
            // The picture is replayed moved by `offset` on this canvas: the surface it lands on.
            let here = Matrix::concat(&cx.canvas.local_to_device_as_3x3(), &Matrix::translate(offset));
            // SAFETY: only asked whether the canvas draws into a surface; nothing goes through it.
            let target = match unsafe { cx.canvas.surface() } {
                Some(_) => Some(Target { canvas: cx.canvas, matrix: here }),
                None => cx.target.map(|t| Target { canvas: t.canvas, matrix: Matrix::concat(&t.matrix, &here) }),
            };
            let outer = std::mem::replace(&mut cx.target, target);
            // Image caches blitted into the picture take the sampling it will be drawn with.
            let playback_distorted = will_draw_distorted(cx);
            let playback = std::mem::replace(&mut cx.playback_distorted, playback_distorted);
            let blits = cx.image_blits.get();
            paint_content(cx, id, canvas, base.rect);
            let image_blits = cx.image_blits.get() != blits;
            cx.playback_distorted = playback;
            cx.target = outer;
            let picture = recorder.finish_recording_as_picture(None)?;
            let content = CachedContent::Picture(picture);
            Some(CachedObject { content, bounds: r, margin, scale, kind: cache_type, playback_distorted, image_blits, picture_image: None, pixels: None, alpha: cx.alpha })
        }
        CacheType::Image | CacheType::ImageDoubleBuffered => {
            let (w, h) = ((r.width().round() as i32).max(1), (r.height().round() as i32).max(1));
            warn_big_cache(cx, id, base, w, h);
            let mut offscreen = cx.gpu.cache_surface(surface_size(w), surface_size(h))?;
            let canvas = offscreen.canvas();
            canvas.clear(Color::TRANSPARENT);
            canvas.translate((-r.left, -r.top));
            // Drawn 1:1 into the bitmap, whatever the bitmap is drawn with later; at full opacity,
            // which its blit takes (`fold_opacity`).
            let playback = std::mem::replace(&mut cx.playback_distorted, false);
            let alpha = std::mem::replace(&mut cx.alpha, 1.0);
            paint_content(cx, id, canvas, base.rect);
            (cx.playback_distorted, cx.alpha) = (playback, alpha);
            // The whole surface: a part of it would be copied into a texture of its exact size.
            let image = offscreen.image_snapshot();
            let pixels = (image.width() != w || image.height() != h).then_some(ISize::new(w, h));
            let (playback_distorted, image_blits) = (false, false);
            let content = CachedContent::Image(image);
            Some(CachedObject { content, bounds: r, margin, scale, kind: cache_type, playback_distorted, image_blits, picture_image: None, pixels, alpha: 1.0 })
        }
        CacheType::ImageComposite => {
            let playback = std::mem::replace(&mut cx.playback_distorted, false);
            let image = record_composite(cx, id, base, r, margin);
            cx.playback_distorted = playback;
            let (playback_distorted, image_blits) = (false, false);
            let content = CachedContent::Image(image?);
            Some(CachedObject { content, bounds: r, margin, scale, kind: cache_type, playback_distorted, image_blits, picture_image: None, pixels: None, alpha: 1.0 })
        }
        // `resolved` turned the GPU names into the caches above.
        CacheType::None | CacheType::GPU | CacheType::ImageCompositeGPU => None,
    }
}

// ---------------------------------------------------------------- what is under a control

/// A key of what the canvas shows under control `id` when it paints (SkiaBackdrop): the own paint
/// of its ancestors and every control drawn before it, up to the root. It changes when any of
/// that may have changed. `None` when that cannot be told: a control below with a visual effect or
/// an overlay may draw something new without a change of its own.
pub(crate) fn painted_below(cx: &PaintCx, id: ControlId) -> Option<u64> {
    let mut h = DefaultHasher::new();
    let mut child = cx.node(id)?;
    while let Some(parent) = child.parent.and_then(|p| cx.node(p)) {
        let b = &parent.base;
        (b.own_epoch, b.content_offset.x.to_bits(), b.content_offset.y.to_bits()).hash(&mut h);
        let (z, at) = (child.base.p.z_index, parent.children.iter().position(|c| *c == child.id)?);
        for (i, &sibling) in parent.children.iter().enumerate() {
            let Some(s) = cx.node(sibling) else { continue };
            let p = &s.base.p;
            // Drawn before `child`: lower z, or the same z and earlier (as `paint_children`).
            if !p.is_visible || !(p.z_index < z || (p.z_index == z && i < at)) {
                continue;
            }
            if !s.base.visual_effects.is_empty() || cx.animators.iter().any(|a| a.control == sibling && a.overlay.is_some()) {
                return None;
            }
            let r = s.base.rect;
            (sibling.index, s.base.content_epoch, p.opacity.to_bits(), [r.left, r.top, r.right, r.bottom].map(f32::to_bits)).hash(&mut h);
            // Its transform, as drawn this frame (it was drawn before `child`).
            if let Some(m) = cx.render[sibling.index as usize].matrix {
                let mut values = [0.0; 9];
                m.get_9(&mut values);
                values.map(f32::to_bits).hash(&mut h);
            }
        }
        child = parent;
    }
    Some(h.finish())
}

// ---------------------------------------------------------------- ImageComposite

/// The kept surface of an ImageComposite cache and what its last record knew (DrawnUI
/// SetupRenderingWithComposition, as DrawnUi.React).
pub(crate) struct Composite {
    surface: Surface,
    scale: f32,
    /// The effects margin the surface was laid out with: where the control's rect sits in it.
    margin: Thickness,
    /// Children a change came through since the last record (`layout::flush`), drawn whole.
    dirty: Vec<ControlId>,
    /// Controls deeper than a child that changed without a new layout, the child they are in, and
    /// how they were drawn before: only their area is drawn again.
    deep: Vec<(ControlId, ControlId, DrawnWith)>,
    /// The next record draws everything: the control itself or its layout changed.
    full: bool,
    /// Where each child was drawn at the last record, relative to the cache's top-left.
    bounds: Vec<(ControlId, Rect)>,
    /// What the last record drew: only some children, and which (React LastCompositeRecord).
    partial: bool,
    drawn: Vec<ControlId>,
    /// The areas erased by the last record; reused.
    rects: Vec<Rect>,
    /// The areas of the deep changes of the last record, and the controls that changed.
    areas: Vec<Rect>,
    changed: Vec<ControlId>,
}

/// What a control was drawn with at its last paint: its effects margin and its transform.
/// `layout::flush` reads them for an ImageComposite ancestor before the control paints again.
#[derive(Clone, Copy)]
pub(crate) struct DrawnWith {
    pub margin: Thickness,
    pub matrix: Option<Matrix>,
}

/// More areas than this in one record of an ImageComposite cache draw it whole instead: one full
/// record costs less than many clipped ones (DrawnUI MaxCompositionAreas).
pub const MAX_COMPOSITE_AREAS: usize = 16;
/// Areas covering more than this share of an ImageComposite cache draw it whole instead (DrawnUI
/// MaxCompositionShare).
pub const MAX_COMPOSITE_SHARE: f32 = 0.5;

/// A change reached an ImageComposite control (`layout::flush`): through its child, from a
/// control deeper in it that changed without a new layout (with how it was drawn before), or,
/// with `None`, from the control itself or a new layout, and its next record draws everything.
pub(crate) fn composite_changed(
    render: &mut [RenderSlot],
    id: ControlId,
    change: Option<(ControlId, Option<(ControlId, DrawnWith)>)>,
) {
    let paints = render.get_mut(id.index as usize).and_then(|slot| slot.paints.as_deref_mut());
    // No state yet: the first record draws everything anyway.
    let Some(state) = paints.and_then(|p| p.composite.as_mut()) else { return };
    match change {
        None => state.full = true,
        Some((child, Some((deep, was)))) => {
            if !state.deep.iter().any(|d| d.0 == deep) {
                state.deep.push((deep, child, was));
            }
        }
        Some((child, None)) if !state.dirty.contains(&child) => state.dirty.push(child),
        Some(_) => {}
    }
}

/// What the last record of an ImageComposite cache did.
// Port: React LastCompositeRecord
#[derive(Clone, Debug, PartialEq)]
pub struct CompositeRecord {
    /// Only some children were drawn again; false: everything was.
    // Port: React Mode "partial"
    pub partial: bool,
    /// The children drawn again, in drawing order.
    pub children: Vec<ControlId>,
    /// Pixels erased and drawn again for changes deeper than a child (DrawnUI Areas), in the
    /// control's drawing space; empty when only whole children were.
    pub areas: Vec<Rect>,
    /// The controls those areas belong to (DrawnUI Changed).
    pub changed: Vec<ControlId>,
}

impl Tree {
    /// What the last record of the ImageComposite cache of `id` did; `None` before the first.
    pub fn last_composite_record(&self, id: impl Into<ControlId>) -> Option<CompositeRecord> {
        let slot = self.render.get(id.into().index as usize)?;
        let state = slot.paints.as_deref()?.composite.as_ref()?;
        Some(CompositeRecord {
            partial: state.partial,
            children: state.drawn.clone(),
            areas: state.areas.clone(),
            changed: state.changed.clone(),
        })
    }
}

impl Cx<'_> {
    /// What the last record of the ImageComposite cache of `id` did; `None` before the first.
    pub fn last_composite_record(&self, id: impl Into<ControlId>) -> Option<CompositeRecord> {
        self.tree.last_composite_record(id)
    }
}

/// Where a child is drawn inside its parent, canvas pixels: its rect grown by its effects margin,
/// through its transform, moved by the parent's content offset (DrawnUI GetTransformedDirtyBounds).
fn drawn_bounds(cx: &mut PaintCx, child: ControlId, offset: Point) -> Rect {
    let Some(node) = cx.node(child).filter(|n| n.base.p.is_visible) else { return Rect::default() };
    let rect = grow(node.base.rect, &effects_margin(cx, child));
    let rect = control_matrix(&node.base, cx.scale).map_or(rect, |m| m.map_rect(rect).0);
    rect.with_offset(offset)
}

/// Where a change of control `deep` shows inside ImageComposite control `composite`, before the
/// composite's content offset (DrawnUI DirtyRegion): its rect grown by its effects margin, through
/// its transform, as drawn before and as drawn now; then through the content offset and the
/// transform of every ancestor on the way. `None` when an ancestor's output depends on all of its
/// content (a visual effect, a backdrop): then the child it is in is drawn whole.
fn deep_area(cx: &mut PaintCx, deep: ControlId, composite: ControlId, was: DrawnWith) -> Option<Rect> {
    let node = cx.node(deep).filter(|n| n.base.p.is_visible)?;
    let through = |m: Option<Matrix>, r: Rect| m.map_or(r, |m| m.map_rect(r).0);
    let mut area = through(control_matrix(&node.base, cx.scale), grow(node.base.rect, &effects_margin(cx, deep)));
    area.join(through(was.matrix, grow(node.base.rect, &was.margin)));
    let backdrop = |k: &dyn Control| (k as &dyn Any).downcast_ref::<SkiaBackdrop>().is_some();
    let mut at = node;
    loop {
        let parent = cx.node(at.parent?)?;
        if parent.id == composite {
            return Some(area);
        }
        if !parent.base.visual_effects.is_empty() || parent.kind.as_deref().is_some_and(backdrop) {
            return None;
        }
        area = through(control_matrix(&parent.base, cx.scale), area.with_offset(parent.base.content_offset));
        at = parent;
    }
}

/// Records an ImageComposite cache into its kept surface (DrawnUI ImageComposite, as React):
/// when only children changed since the last record, their old and new places, and every
/// sibling that overlaps those, are erased and only those children are drawn again. Anything else
/// (the control itself, its layout, size or scale, a control that is not a plain layout) draws
/// everything. Returns the picture of the surface.
fn record_composite(cx: &mut PaintCx, id: ControlId, base: &Base, r: Rect, margin: Thickness) -> Option<Image> {
    let slot = id.index as usize;
    let (w, h) = ((r.width().round() as i32).max(1), (r.height().round() as i32).max(1));
    let kept = cx.render[slot].paints.as_deref_mut().and_then(|p| p.composite.take());
    let mut state = match kept {
        Some(mut state) if state.surface.width() == w && state.surface.height() == h && state.scale == cx.scale => {
            // Another margin of the same size (a glow that moved sides): the content sits elsewhere
            // in the surface (C# EffectsMarginMismatch, 97683f19).
            if state.margin != margin {
                state.full = true;
                state.margin = margin;
            }
            state
        }
        kept => {
            let (bounds, drawn, rects, deep, areas, changed) =
                kept.map_or_else(Default::default, |k| (k.bounds, k.drawn, k.rects, k.deep, k.areas, k.changed));
            warn_big_cache(cx, id, base, w, h);
            let surface = cx.gpu.cache_surface(w, h)?;
            Composite { surface, scale: cx.scale, margin, dirty: Vec::new(), deep, full: true, bounds, partial: false, drawn, rects, areas, changed }
        }
    };
    let node = cx.node(id)?;
    let children: &[ControlId] = &node.children;
    // Only a plain layout paints nothing but its background and its children.
    let plain = node.kind.as_deref().is_some_and(|k| (k as &dyn Any).downcast_ref::<SkiaLayout>().is_some_and(|l| l.items.is_none()));
    state.dirty.retain(|c| children.contains(c));
    state.deep.retain(|d| children.contains(&d.1));
    let offset = base.content_offset;
    let origin = Point::new(r.left, r.top);

    state.drawn.clear();
    state.rects.clear();
    state.areas.clear();
    state.changed.clear();
    if plain && !state.full {
        // A change deeper than a child: only its area, unless something on the way moves or
        // filters what it draws; then the child whole.
        for i in 0..state.deep.len() {
            let (deep, child, was) = state.deep[i];
            if state.dirty.contains(&child) {
                continue;
            }
            match deep_area(cx, deep, id, was) {
                Some(area) => {
                    state.areas.push(area.with_offset(offset));
                    state.changed.push(deep);
                    if !state.drawn.contains(&child) {
                        state.drawn.push(child);
                    }
                }
                None => state.dirty.push(child),
            }
        }
        let covered: f32 = state.areas.iter().map(|a| a.width() * a.height()).sum();
        if state.areas.len() > MAX_COMPOSITE_AREAS || covered > r.width() * r.height() * MAX_COMPOSITE_SHARE {
            state.full = true;
        }
    }
    let partial = plain && !state.full && !(state.dirty.is_empty() && state.areas.is_empty());
    if !partial {
        state.drawn.clear();
        state.areas.clear();
        state.changed.clear();
    }
    state.rects.extend_from_slice(&state.areas);
    if partial {
        // What changed: the reported children where they were and where they are now, then every
        // sibling that overlaps any of that, until no more does.
        let old = |state: &Composite, child: ControlId| state.bounds.iter().find(|b| b.0 == child).map(|b| b.1.with_offset(origin));
        for i in 0..state.dirty.len() {
            let child = state.dirty[i];
            let now = drawn_bounds(cx, child, offset);
            state.rects.push(now);
            state.rects.extend(old(&state, child));
            if !state.drawn.contains(&child) {
                state.drawn.push(child);
            }
        }
        let mut grew = true;
        while grew {
            grew = false;
            for &child in children {
                if state.drawn.contains(&child) {
                    continue;
                }
                let (now, was) = (drawn_bounds(cx, child, offset), old(&state, child));
                let hits = |rect: &Rect| !rect.is_empty() && state.rects.iter().any(|d| Rect::intersects2(d, rect));
                if hits(&now) || was.as_ref().is_some_and(hits) {
                    state.rects.push(now);
                    state.rects.extend(was);
                    state.drawn.push(child);
                    grew = true;
                }
            }
        }
        // Drawn in the order `paint_children` draws them.
        let z = |c: &ControlId| (cx.node(*c).map_or(0, |n| n.base.p.z_index), children.iter().position(|x| x == c));
        state.drawn.sort_unstable_by_key(z);
    }

    let canvas = state.surface.canvas();
    canvas.save();
    canvas.translate((-r.left, -r.top));
    if partial {
        let mut clip = PathBuilder::new();
        let mut erase = Paint::default();
        erase.set_blend_mode(BlendMode::Clear);
        for d in &state.rects {
            let d = Rect::new(d.left.floor(), d.top.floor(), d.right.ceil(), d.bottom.ceil());
            clip.add_rect(d, None, None);
            canvas.draw_rect(d, &erase);
        }
        canvas.clip_path(&clip.detach(), ClipOp::Intersect, false);
        let kind = node.kind.as_deref()?;
        let mut own = PaintCx {
            canvas,
            rect: base.rect,
            scale: cx.scale,
            id,
            fonts: cx.fonts,
            nodes: cx.nodes,
            animators: cx.animators,
            render: &mut *cx.render,
            drops: &mut *cx.drops,
            gpu: &mut *cx.gpu,
            bakes: &mut *cx.bakes,
            offthread: cx.offthread,
            target: cx.target,
            playback_distorted: cx.playback_distorted,
            image_blits: cx.image_blits,
            alpha: cx.alpha,
        };
        kind.paint_background(&mut own);
        canvas.translate(offset);
        for &child in &state.drawn {
            render(&mut own, child);
        }
    } else {
        canvas.clear(Color::TRANSPARENT);
        paint_content(cx, id, canvas, base.rect);
        state.drawn.extend_from_slice(children);
    }
    canvas.restore();

    state.bounds.clear();
    for &child in children {
        let now = drawn_bounds(cx, child, offset).with_offset(-origin);
        state.bounds.push((child, now));
    }
    state.partial = partial;
    state.dirty.clear();
    state.deep.clear();
    state.full = false;
    let image = cx.gpu.snapshot(&mut state.surface, None);
    cx.render[slot].paints.get_or_insert_default().composite = Some(state);
    image
}

/// Background, then the control's own paint: what a cache captures.
fn paint_content(cx: &mut PaintCx, id: ControlId, canvas: &skia_safe::Canvas, rect: Rect) {
    let Some(kind) = cx.node(id).and_then(|n| n.kind.as_deref()) else { return };
    let mut own = PaintCx {
        canvas,
        rect,
        scale: cx.scale,
        id,
        fonts: cx.fonts,
        nodes: cx.nodes,
        animators: cx.animators,
        render: &mut *cx.render,
        drops: &mut *cx.drops,
        gpu: &mut *cx.gpu,
        bakes: &mut *cx.bakes,
        offthread: cx.offthread,
        target: cx.target,
        playback_distorted: cx.playback_distorted,
        image_blits: cx.image_blits,
        alpha: cx.alpha,
    };
    kind.paint_background(&mut own);
    kind.paint(&mut own);
}

/// Overlay effects of running animators (DrawnUI ExecutePostAnimators): above the content and
/// outside its cache, clipped to the control's shape.
fn paint_overlays(cx: &mut PaintCx, id: ControlId, rect: Rect) {
    let animators = cx.animators;
    if !animators.iter().any(|a| a.control == id && a.overlay.is_some()) {
        return;
    }
    let Some(node) = cx.node(id) else { return };
    let Some(kind) = node.kind.as_deref() else { return };
    let canvas = cx.canvas;
    canvas.save();
    // ClipEffects: false leaves overlays unclipped.
    if node.base.p.clip_effects {
        canvas.clip_path(&kind.create_clip(rect, cx.scale), ClipOp::Intersect, true);
    }
    let mut own = PaintCx {
        canvas,
        rect,
        scale: cx.scale,
        id,
        fonts: cx.fonts,
        nodes: cx.nodes,
        animators,
        render: &mut *cx.render,
        drops: &mut *cx.drops,
        gpu: &mut *cx.gpu,
        bakes: &mut *cx.bakes,
        offthread: cx.offthread,
        target: cx.target,
        playback_distorted: cx.playback_distorted,
        image_blits: cx.image_blits,
        alpha: cx.alpha,
    };
    for a in animators.iter().filter(|a| a.control == id) {
        if let Some(draw) = &a.overlay {
            draw(&mut own, a.value);
        }
    }
    canvas.restore();
}

/// The default background: `fill_gradient` or `background_color` over the drawing rect.
pub(crate) fn paint_background_rect(cx: &mut PaintCx) {
    if let Some(paint) = background_paint(cx, cx.rect, (0.0, 0.0)) {
        cx.canvas.draw_rect(cx.rect, &paint);
    }
}

// ---------------------------------------------------------------- gradients and shadows

/// Paint objects a control reuses between frames: built in paint, where the rect is known, and
/// kept in its render slot (DrawnUI for .NET keeps them in fields of the control).
#[derive(Default)]
pub(crate) struct PaintCache {
    /// The shader of `fill_gradient`.
    pub fill: Option<GradientShader>,
    /// The shader of a shape's `stroke_gradient`.
    pub stroke: Option<GradientShader>,
    /// A shape's path, shadow filters and dash.
    pub shape: Option<ShapeCache>,
    /// A backdrop's blur and brightness filters.
    pub backdrop: Option<BackdropPaint>,
    /// The kept surface of an ImageComposite cache.
    pub composite: Option<Composite>,
}

/// A gradient's shader and what it was built for.
pub(crate) struct GradientShader {
    gradient: SkiaGradient,
    rect: Rect,
    angles: (f32, f32),
    shader: Option<Shader>,
}

/// The shader of `gradient` over `rect`, built again only when the gradient, the rect or the
/// angles changed (DrawnUI SetupGradient, the caching overload).
pub(crate) fn gradient_shader(
    cache: &mut Option<GradientShader>,
    gradient: &SkiaGradient,
    rect: Rect,
    angles: (f32, f32),
) -> Option<Shader> {
    match cache {
        Some(c) if c.rect == rect && c.angles == angles && c.gradient == *gradient => {}
        _ => {
            let shader = create_gradient(gradient, rect, angles);
            *cache = Some(GradientShader { gradient: gradient.clone(), rect, angles, shader });
        }
    }
    cache.as_ref()?.shader.clone()
}

/// `rgb` (0..1) with its HSL lightness multiplied by `light`, up to 1; hue and saturation kept.
fn lighter([r, g, b]: [f32; 3], light: f32) -> [f32; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    let h = match d {
        0.0 => 0.0,
        _ if max == r => ((g - b) / d).rem_euclid(6.0),
        _ if max == g => (b - r) / d + 2.0,
        _ => (r - g) / d + 4.0,
    };
    let l = (l * light).min(1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r1 + m, g1 + m, b1 + m]
}

/// DrawnUI CreateGradient: the shader of a gradient over `rect`, pixels. `angles` are the start
/// and the sweep of a Sweep gradient in degrees (the control's Value1 and Value2); a zero sweep
/// is the full circle.
pub(crate) fn create_gradient(g: &SkiaGradient, rect: Rect, angles: (f32, f32)) -> Option<Shader> {
    if g.gradient_type == GradientType::None || g.colors.is_empty() {
        return None;
    }
    // Below 1 every channel is scaled down (DrawnUI MakeDarker); above 1 the HSL lightness is
    // multiplied by it, up to 1, hue and saturation kept (.NET MAUI Color.AddLuminosity).
    let color = |c: &Color| {
        let rgb = [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0);
        let [r, g2, b] = match g.light {
            l if l < 1.0 => rgb.map(|v| v * l.max(0.0)),
            l if l > 1.0 => lighter(rgb, l),
            _ => rgb,
        };
        Color4f::new(r, g2, b, c.a() as f32 / 255.0 * g.opacity)
    };
    let colors: Vec<Color4f> = g.colors.iter().map(color).collect();
    let positions = (g.color_positions.len() == colors.len()).then_some(&g.color_positions[..]);
    let colors = gradient::Colors::new(&colors, positions, g.tile_mode, None);
    let gradient = Gradient::new(colors, Interpolation::default());
    let at = |x: f32, y: f32| Point::new(rect.left + rect.width() * x, rect.top + rect.height() * y);
    let (start, end) = (at(g.start_x_ratio, g.start_y_ratio), at(g.end_x_ratio, g.end_y_ratio));
    let (width, height) = (rect.width(), rect.height());
    match g.gradient_type {
        GradientType::Sweep => {
            let sweep = if angles.1 == 0.0 { 360.0 } else { angles.1 };
            gradient::shaders::sweep_gradient(rect.center(), (angles.0, angles.0 + sweep), &gradient, None)
        }
        GradientType::Circular => gradient::shaders::radial_gradient((start, width.min(height) / 2.0), &gradient, None),
        // A circle over the longer side, squeezed to the shorter one around its center.
        GradientType::Oval => {
            let squeeze = if width >= height { (1.0, height / width) } else { (width / height, 1.0) };
            let mut matrix = Matrix::new_identity();
            matrix.set_scale(squeeze, start);
            gradient::shaders::radial_gradient((start, width.max(height) / 2.0), &gradient, &matrix)
        }
        _ => gradient::shaders::linear_gradient((start, end), &gradient, None),
    }
}

/// A gradient that paints every pixel of its shape fully opaque: every color at alpha 255, an
/// opacity of 1 or more, a tile mode other than Decal, and not Conical (a two-point conical
/// gradient can leave parts of the shape unpainted). Its shape casts the shadow of a solid fill.
pub(crate) fn gradient_is_opaque(g: &SkiaGradient) -> bool {
    g.opacity >= 1.0
        && g.tile_mode != skia_safe::TileMode::Decal
        && !matches!(g.gradient_type, GradientType::Conical | GradientType::None)
        && !g.colors.is_empty()
        && g.colors.iter().all(|c| c.a() == 255)
}

/// The paint of a control's background over `rect` (DrawnUI SetupBackgroundPaint): its
/// `fill_gradient`, else its `background_color`. `None` when there is nothing to fill.
/// `angles`: see `create_gradient`.
pub(crate) fn background_paint(cx: &mut PaintCx, rect: Rect, angles: (f32, f32)) -> Option<Paint> {
    let p = &cx.base().p;
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    if let Some(gradient) = p.fill_gradient.as_deref() {
        let paints = cx.render[cx.id.index as usize].paints.get_or_insert_default();
        if let Some(shader) = gradient_shader(&mut paints.fill, gradient, rect, angles) {
            paint.set_shader(shader);
            paint.set_blend_mode(gradient.blend_mode);
            if cx.alpha < 1.0 {
                paint.set_alpha_f(cx.alpha);
            }
            return Some(paint);
        }
    }
    paint.set_color(p.background_color.filter(|color| color.a() > 0)?);
    // A folded opacity (`fold_opacity`): a fill-only shape takes it here.
    if cx.alpha < 1.0 {
        paint.set_alpha_f(paint.alpha_f() * cx.alpha);
    }
    Some(paint)
}

/// DrawnUI CreateShadow: the drop-shadow filter of a shadow. A fully opaque color takes the
/// shadow's `opacity`; a color with its own alpha keeps it.
/// The color a shadow is drawn in: its color, or with its opacity as alpha when the color is opaque.
pub(crate) fn shadow_color(shadow: &SkiaShadow) -> Color {
    match shadow.color.a() {
        255 => shadow.color.with_a((shadow.opacity.clamp(0.0, 1.0) * 255.0).round() as u8),
        _ => shadow.color,
    }
}

pub(crate) fn create_shadow(shadow: &SkiaShadow, scale: f32) -> Option<ImageFilter> {
    let color = shadow_color(shadow);
    let (offset, sigma) = ((shadow.x * scale, shadow.y * scale), (shadow.blur * scale, shadow.blur * scale));
    if shadow.shadow_only {
        image_filters::drop_shadow_only(offset, sigma, color, None, None, None)
    } else {
        image_filters::drop_shadow(offset, sigma, color, None, None, None)
    }
}

impl Tree {
    /// The name of a control's type (`SkiaLabel`, `SkiaButton`, an app's own control), for tools.
    pub fn type_name(&self, id: impl Into<ControlId>) -> Option<&'static str> {
        let name = self.node(id.into())?.kind.as_deref()?.type_name();
        let plain = name.split('<').next().unwrap_or(name);
        Some(plain.rsplit("::").next().unwrap_or(plain))
    }

    /// Where a control shows, in pixels of what it is drawn on (the canvas; for a control in a
    /// popup window, that window): its rect through its own transform and every ancestor's scroll
    /// offset and transform, as the smallest rect around the result (DrawnUI
    /// GetAccessibilityPixelRect). A control that is not there: empty.
    pub fn screen_rect(&self, id: impl Into<ControlId>) -> Rect {
        let Some(node) = self.node(id.into()) else { return Rect::default() };
        let mut m = control_matrix(&node.base, node.base.scale).unwrap_or_default();
        let mut at = node;
        while let Some(parent) = at.parent.and_then(|p| self.node(p)) {
            let mut outer = control_matrix(&parent.base, parent.base.scale).unwrap_or_default();
            outer.pre_translate(parent.base.content_offset);
            m = Matrix::concat(&outer, &m);
            at = parent;
        }
        m.map_rect(node.base.rect).0
    }

    /// The control drawn on top at a point of a subtree (`Ui::hit_test`): what is seen there,
    /// whether it takes input or not.
    pub(crate) fn visual_pick(&self, id: ControlId, point: Point, outer: &Matrix) -> Option<ControlId> {
        self.visual_pick_where(id, point, outer, &|_| true)
    }

    /// `visual_pick`, where a control the point is inside but no child of it was picked counts
    /// only when `counts` says so; otherwise the controls below it are tried.
    pub(crate) fn visual_pick_where(&self, id: ControlId, point: Point, outer: &Matrix, counts: &dyn Fn(ControlId) -> bool) -> Option<ControlId> {
        let node = self.node(id)?;
        let (base, p) = (&node.base, &node.base.p);
        if !p.is_visible || p.opacity <= 0.0 || base.offscreen {
            return None;
        }
        let m = match control_matrix(base, base.scale) {
            Some(own) => Matrix::concat(outer, &own),
            None => *outer,
        };
        let local = m.invert().map(|inv| inv.map_point(point));
        let inside = local.is_some_and(|l| skia_safe::Contains::contains(&base.rect, l));
        if p.is_clipped_to_bounds && !inside {
            return None;
        }
        let mut inner = m;
        inner.pre_translate(base.content_offset);
        // The top child first: the reverse of the drawing order (lowest z_index first). Sorted only
        // when a child sets a z_index (no allocation for a hover over plain children).
        let pick = |c: &ControlId| self.visual_pick_where(*c, point, &inner, counts);
        let hit = if node.children.iter().all(|c| self.node(*c).is_none_or(|n| n.base.p.z_index == 0)) {
            node.children.iter().rev().find_map(pick)
        } else {
            let mut children = node.children.clone();
            children.sort_by_key(|c| self.node(*c).map_or(0, |n| n.base.p.z_index));
            children.iter().rev().find_map(pick)
        };
        hit.or((inside && counts(id)).then_some(id))
    }
}

#[cfg(test)]
mod opaque_gradient_tests {
    use super::*;

    #[test]
    fn only_a_gradient_that_paints_its_whole_shape_opaque_counts_as_solid() {
        let (red, blue) = (Color::from_rgb(255, 51, 102), Color::from_rgb(51, 102, 255));
        let opaque = SkiaGradient { end_x_ratio: 1.0, colors: vec![red, blue], ..SkiaGradient::default() };
        assert!(gradient_is_opaque(&opaque));
        for gradient_type in [GradientType::Linear, GradientType::Circular, GradientType::Oval, GradientType::Sweep] {
            assert!(gradient_is_opaque(&SkiaGradient { gradient_type, ..opaque.clone() }), "{gradient_type:?}");
        }
        assert!(gradient_is_opaque(&SkiaGradient { opacity: 1.5, ..opaque.clone() }));
        assert!(gradient_is_opaque(&SkiaGradient { tile_mode: skia_safe::TileMode::Mirror, ..opaque.clone() }));
        let filter = [
            ("alpha 254", SkiaGradient { colors: vec![red, blue.with_a(254)], ..opaque.clone() }),
            ("opacity 0.99", SkiaGradient { opacity: 0.99, ..opaque.clone() }),
            ("decal", SkiaGradient { tile_mode: skia_safe::TileMode::Decal, ..opaque.clone() }),
            ("conical", SkiaGradient { gradient_type: GradientType::Conical, ..opaque.clone() }),
            ("no colors", SkiaGradient { colors: vec![], ..opaque.clone() }),
        ];
        for (name, gradient) in filter {
            assert!(!gradient_is_opaque(&gradient), "{name}");
        }
    }
}
