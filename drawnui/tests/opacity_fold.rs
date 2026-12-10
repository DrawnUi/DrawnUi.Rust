//! Opacity folded into the draws (`paint::fold_opacity`) draws what the layer drew: each case is
//! rendered with the opacity on the control itself (folded) and with the same opacity on a parent
//! that has children (always a layer), and every pixel is compared.

mod image_common;

use drawnui::prelude::*;
use drawnui::testing::Headless;
use image_common::png;

const FONT: &[u8] = include_bytes!("fonts/Inter-Regular.ttf");
const W: i32 = 320;
const H: i32 = 200;

fn render(build: impl Fn() -> Build<SkiaLayout> + 'static, emoji: Option<&'static [u8]>) -> Vec<Color> {
    let mut ui = Ui::new((), move |_| build()).background(Color::from_rgb(20, 30, 40)).font_bytes("Default", FONT);
    if let Some(bytes) = emoji {
        ui = ui.font_bytes("Emoji", bytes);
    }
    let mut host = Headless::new(ui, W, H, 1.0);
    host.settle();
    host.deliver_images(|_| Some(picture()));
    host.settle();
    (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| host.pixel(x, y)).collect()
}

/// A picture with hard edges and two colors, for the image cases.
fn picture() -> Vec<u8> {
    png(160, 100, |canvas| {
        canvas.clear(Color::from_rgb(40, 200, 120));
        canvas.draw_rect(drawnui::skia::Rect::from_xywh(80.0, 0.0, 80.0, 100.0), &drawnui::skia::Paint::new(drawnui::skia::Color4f::from(Color::from_rgb(230, 60, 160)), None));
    })
}

/// Every pixel within `tolerance` per channel: the fold and the layer round alpha differently by
/// a step at most. `touching`: where two glyphs of one label touch, their edge pixels overlap; the
/// layer counts that overlap once, the folded text twice, so up to that many pixels (0.1 % of the
/// drawn ones) may differ by up to 8 of 255 (Flutter's opacity peephole accepts the same). Without
/// it, edge pixels may differ by 2 of 255 (rounding), the rest by `tolerance`.
fn assert_same(folded: &[Color], layered: &[Color], tolerance: u8, touching: bool, what: &str) {
    let diff = |a: &Color, b: &Color| [a.r().abs_diff(b.r()), a.g().abs_diff(b.g()), a.b().abs_diff(b.b())].into_iter().max().unwrap();
    let drawn = layered.iter().filter(|c| **c != layered[0]).count();
    assert!(drawn > 50, "{what}: nothing drawn");
    let off: Vec<u8> = folded.iter().zip(layered).map(|(a, b)| diff(a, b)).filter(|d| *d > tolerance).collect();
    // The layer rounds twice (into its 8-bit surface, then when drawn back), the fold once: an
    // antialiased edge pixel may land 2/255 apart; 0.1 % of the drawn pixels at most.
    let allowed = drawn / 1000;
    let limit = if touching { 8 } else { 2 };
    assert!(off.iter().all(|d| *d <= limit), "{what}: a pixel differs by {}", off.iter().max().unwrap());
    assert!(off.len() <= allowed, "{what}: {} of {drawn} drawn pixels differ by more than {tolerance}", off.len());
}

/// The control alone with `opacity` (folded), or inside a layer of that opacity: a parent with two
/// children (an empty second one) keeps its layer.
fn scene(control: impl Fn() -> Build<SkiaLayout> + Clone + 'static, folded: bool) -> impl Fn() -> Build<SkiaLayout> + 'static {
    move || {
        let content = control.clone();
        match folded {
            true => SkiaLayout::new().fill().padding(10).children((content(),)),
            false => SkiaLayout::new().fill().padding(10).children((SkiaLayer::new().fill().opacity(0.5).children((content(), SkiaLayer::new().width_request(1).height_request(1))),)),
        }
    }
}

fn label(text: &'static str, opacity: f32) -> impl Fn() -> Build<SkiaLayout> + Clone + 'static {
    move || SkiaLayer::new().children((SkiaLabel::new(text).font_size(28).text_color(Color::WHITE).max_lines(-1).fill_x().opacity(opacity),))
}

#[test]
fn a_text_only_label_folds_its_opacity() {
    let text = "Folded opacity, text only: no layer.\nSecond line, glyphs that touch: ffi WAVY";
    let folded = render(scene(label(text, 0.5), true), None);
    let layered = render(scene(label(text, 1.0), false), None);
    assert_same(&folded, &layered, 2, true, "text label at 0.5");
}

#[test]
fn emoji_glyphs_fold_their_opacity() {
    let bytes = ["C:/Windows/Fonts/seguiemj.ttf", "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"].iter().find_map(|p| std::fs::read(p).ok());
    let Some(bytes) = bytes else { return eprintln!("no color emoji font on this machine: skipped") };
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    let emoji = |opacity: f32| {
        move || SkiaLayer::new().children((SkiaLabel::new("Emoji \u{1F600}\u{1F680}\u{2764}").font_size(36).text_color(Color::WHITE).font_family_fallback("Emoji").opacity(opacity),))
    };
    let folded = render(scene(emoji(0.5), true), Some(bytes));
    let layered = render(scene(emoji(1.0), false), Some(bytes));
    assert_same(&folded, &layered, 2, true, "emoji label at 0.5");
}

#[test]
fn a_fill_only_shape_folds_its_opacity() {
    let shape = |opacity: f32| {
        move || SkiaLayer::new().children((SkiaShape::new().corner_radius(18).width_request(200).height_request(120).background_color(Color::from_rgb(230, 120, 40)).opacity(opacity),))
    };
    let folded = render(scene(shape(0.5), true), None);
    let layered = render(scene(shape(1.0), false), None);
    assert_same(&folded, &layered, 1, false, "fill-only shape at 0.5");
}

fn row(cache: CacheType, opacity: f32, label_opacity: f32) -> impl Fn() -> Build<SkiaLayout> + Clone + 'static {
    move || {
        SkiaLayout::column().fill_x().padding(8).spacing(4).background_color(Color::from_rgb(60, 70, 160)).use_cache(cache).opacity(opacity).children((
            SkiaShape::new().width_request(40).height_request(40).corner_radius(20).background_color(Color::from_rgb(200, 60, 60)),
            SkiaLabel::new("An image-cached row, overlapping children").font_size(20).text_color(Color::WHITE).opacity(label_opacity),
        ))
    }
}

#[test]
fn an_image_cached_row_folds_its_opacity_into_the_blit() {
    // Folded: the row's cache at 0.5. Layered: the same row without a cache, in a 0.5 layer.
    let folded = render(scene(row(CacheType::Image, 0.5, 1.0), true), None);
    let layered = render(scene(row(CacheType::None, 1.0, 1.0), false), None);
    assert_same(&folded, &layered, 1, false, "image-cached row at 0.5");
}

#[test]
fn nested_opacity_multiplies() {
    // A row at 0.5 (image cache, folded into the blit) holding a label at 0.5 (folded into its
    // text): against the same row without a cache in a 0.5 layer, its label in a 0.5 layer.
    let folded = render(scene(row(CacheType::Image, 0.5, 0.5), true), None);
    let reference = || {
        SkiaLayout::column().fill_x().padding(8).spacing(4).background_color(Color::from_rgb(60, 70, 160)).children((
            SkiaShape::new().width_request(40).height_request(40).corner_radius(20).background_color(Color::from_rgb(200, 60, 60)),
            SkiaLayer::new().opacity(0.5).children((SkiaLabel::new("An image-cached row, overlapping children").font_size(20).text_color(Color::WHITE), SkiaLayer::new().width_request(1).height_request(1))),
        ))
    };
    let layered = render(scene(reference, false), None);
    assert_same(&folded, &layered, 2, true, "nested 0.5 in 0.5");
}

#[derive(Default)]
struct Fade {
    label: Handle<SkiaLabel>,
}

#[test]
fn a_fading_label_records_its_picture_per_step_and_draws_like_the_layer() {
    // A label with its picture cache (Operations, the label default) fading: each opacity is a new
    // picture, and every step draws what the layer drew.
    let build = |app: &mut Fade| {
        SkiaLayout::new().fill().padding(10).children((SkiaLabel::new("Fading").font_size(40).text_color(Color::WHITE).use_cache(CacheType::Operations).assign(&mut app.label),))
    };
    let mut host = Headless::new(Ui::new(Fade::default(), build).background(Color::from_rgb(20, 30, 40)).font_bytes("Default", FONT), W, H, 1.0);
    host.settle();
    let label = host.ui.state.label;
    let first = host.cache_records(label);
    for (step, opacity) in [0.9, 0.7, 0.5, 0.3].into_iter().enumerate() {
        host.ui.tree.any_mut(label).unwrap().set_opacity(opacity);
        host.frame();
        assert_eq!(host.cache_records(label), first + step as u32 + 1, "recorded again at {opacity}");
        let folded: Vec<Color> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| host.pixel(x, y)).collect();
        let reference = move || {
            SkiaLayout::new().fill().padding(10).children((SkiaLayer::new().fill().opacity(opacity).children((SkiaLabel::new("Fading").font_size(40).text_color(Color::WHITE), SkiaLayer::new().width_request(1).height_request(1))),))
        };
        let layered = render(reference, None);
        assert_same(&folded, &layered, 2, true, &format!("fade step {opacity}"));
    }
}

/// The kinds that keep their layer draw as before: a stroked shape, a shape with a shadow, an image.
fn kept(control: impl Fn(f32) -> Build<SkiaLayout> + Clone + 'static, what: &str) {
    let (a, b) = (control.clone(), control);
    let folded = render(scene(move || a(0.5), true), None);
    let layered = render(scene(move || b(1.0), false), None);
    assert_same(&folded, &layered, 1, false, what);
}

#[test]
fn a_stroked_shape_keeps_its_layer() {
    kept(
        |opacity| SkiaLayer::new().children((SkiaShape::new().corner_radius(18).width_request(200).height_request(120).background_color(Color::from_rgb(230, 120, 40)).stroke_color(Color::WHITE).stroke_width(6).opacity(opacity),)),
        "stroked shape at 0.5",
    );
}

#[test]
fn a_shape_with_a_shadow_keeps_its_layer() {
    kept(
        |opacity| {
            SkiaLayer::new().children((SkiaShape::new()
                .corner_radius(18)
                .width_request(200)
                .height_request(120)
                .background_color(Color::from_rgb(230, 120, 40))
                .shadows(SkiaShadow::new(Color::BLACK).x(6).y(6).blur(8).opacity(0.6))
                .opacity(opacity),))
        },
        "shape with a shadow at 0.5",
    );
}

#[test]
fn an_image_draws_as_with_its_layer() {
    // Live (keeps the layer) and Image-cached (the blit takes the alpha).
    for cache in [CacheType::None, CacheType::Image] {
        kept(
            move |opacity| SkiaLayer::new().children((SkiaImage::new("picture").width_request(160).height_request(100).use_cache(cache).opacity(opacity),)),
            &format!("image ({cache:?}) at 0.5"),
        );
    }
}
