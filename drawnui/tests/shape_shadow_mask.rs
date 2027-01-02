//! A solid-filled shape, or one filled with a fully opaque gradient, draws its shadow as a blurred
//! copy of its shape (a mask filter); other gradient fills keep the drop-shadow image filter. A
//! Decal gradient of one color is the same fill on the filter, so both look the same (C#
//! ShapeShadowMaskTests): the mask is a true Gaussian, the filter a box-blur approximation, a small
//! blur's soft edge may differ by a few levels, never more than 12.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App;

const W: i32 = 260;
const H: i32 = 220;

/// A Decal gradient of one color: the fill of `fill`, kept on the image filter.
fn on_filter(fill: Color) -> SkiaGradient {
    SkiaGradient { end_x_ratio: 1.0, colors: vec![fill, fill], tile_mode: TileMode::Decal, ..SkiaGradient::default() }
}

fn draw(shape_type: ShapeType, fill: Color, gradient: bool, clip_background: bool, shadows: &[SkiaShadow]) -> Vec<Color> {
    draw_with(shape_type, fill, gradient.then(|| on_filter(fill)), clip_background, shadows)
}

fn draw_with(shape_type: ShapeType, fill: Color, gradient: Option<SkiaGradient>, clip_background: bool, shadows: &[SkiaShadow]) -> Vec<Color> {
    let shadows = shadows.to_vec();
    let ui = Ui::new(App, move |_| {
        let mut shape = SkiaShape::new()
            .shape_type(shape_type)
            .width_request(110)
            .height_request(80)
            .corner_radius(14)
            .center()
            .clip_background_color(clip_background)
            .shadows(shadows.clone());
        if shape_type == ShapeType::Polygon {
            let star: Vec<Point> = (0..10)
                .map(|i| {
                    let (r, a) = (if i % 2 == 0 { 0.5 } else { 0.2 }, std::f32::consts::PI * i as f32 / 5.0 - std::f32::consts::FRAC_PI_2);
                    Point::new(0.5 + r * a.cos(), 0.5 + r * a.sin())
                })
                .collect();
            shape = shape.points(star);
        }
        shape = match gradient.clone() {
            Some(gradient) => shape.fill_gradient(gradient),
            None => shape.background_color(fill),
        };
        SkiaLayout::new().fill().children((shape,))
    });
    let mut host = Headless::new(ui.background(Color::WHITE), W, H, 1.5);
    host.settle();
    (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| host.pixel(x, y)).collect()
}

fn shadow(x: f32, y: f32, blur: f32, color: Color, opacity: f32) -> SkiaShadow {
    SkiaShadow { x, y, blur, color, opacity, shadow_only: false }
}

#[test]
fn a_solid_fill_shadow_matches_the_drop_shadow_filter() {
    let orange = Color::from_rgb(255, 165, 0);
    let sets: Vec<Vec<SkiaShadow>> = vec![
        vec![shadow(2.0, 5.0, 10.0, Color::BLACK, 0.35)],
        vec![shadow(-4.0, 6.0, 3.0, Color::from_argb(0x99, 0, 0, 255), 1.0)],
        vec![shadow(0.0, 0.0, 12.0, orange, 0.6), shadow(3.0, 3.0, 2.0, Color::BLACK, 0.4)],
        vec![SkiaShadow { shadow_only: true, ..shadow(6.0, 6.0, 0.0, Color::BLACK, 0.5) }],
        vec![shadow(0.0, 0.0, 12.0, orange, 0.6)],
        vec![shadow(3.0, 3.0, 2.0, Color::BLACK, 0.4)],
        vec![shadow(0.0, 0.0, 12.0, Color::BLACK, 0.6)],
    ];
    let red = Color::from_rgb(0xFF, 0x33, 0x66);
    let cases = [
        (ShapeType::Rectangle, red, false, 0),
        (ShapeType::Rectangle, Color::from_argb(0x80, 0x33, 0x66, 0xFF), false, 0),
        (ShapeType::Circle, red, false, 0),
        (ShapeType::Ellipse, Color::from_rgb(0x22, 0xAA, 0x44), false, 1),
        (ShapeType::Polygon, red, false, 0),
        (ShapeType::Rectangle, red, false, 2),
        (ShapeType::Rectangle, red, true, 0),
        (ShapeType::Rectangle, red, false, 3),
        (ShapeType::Rectangle, red, false, 4),
        (ShapeType::Rectangle, red, false, 5),
        (ShapeType::Rectangle, red, false, 6),
    ];
    for (shape_type, fill, clip, set) in cases {
        let mask = draw(shape_type, fill, false, clip, &sets[set]);
        let filter = draw(shape_type, fill, true, clip, &sets[set]);
        let channel = |a: u8, b: u8| (a as i32 - b as i32).abs();
        let diffs: Vec<i32> =
            mask.iter().zip(&filter).map(|(a, b)| channel(a.r(), b.r()).max(channel(a.g(), b.g())).max(channel(a.b(), b.b()))).collect();
        let (max, over) = (diffs.iter().copied().max().unwrap_or(0), diffs.iter().filter(|d| **d > 12).count());
        assert_eq!(over, 0, "{shape_type:?} fill {fill:?} clip {clip} set {set}: {over} pixels differ by more than 12, max {max}");
    }
}

fn max_diff(a: &[Color], b: &[Color], inside: bool) -> i32 {
    let channel = |a: u8, b: u8| (a as i32 - b as i32).abs();
    (0..H)
        .flat_map(|y| (0..W).map(move |x| (x, y)))
        // Well inside the shape (165 x 120 pixels around the center), away from its soft edge.
        .filter(|(x, y)| !inside || ((60..200).contains(x) && (60..160).contains(y)))
        .map(|(x, y)| (y * W + x) as usize)
        .map(|i| channel(a[i].r(), b[i].r()).max(channel(a[i].g(), b[i].g())).max(channel(a[i].b(), b[i].b())))
        .max()
        .unwrap_or(0)
}

fn linear(colors: Vec<Color>) -> SkiaGradient {
    SkiaGradient { end_x_ratio: 1.0, colors, ..SkiaGradient::default() }
}

#[test]
fn an_opaque_gradient_casts_the_shadow_of_a_solid_fill() {
    let (red, blue) = (Color::from_rgb(0xFF, 0x33, 0x66), Color::from_rgb(0x33, 0x66, 0xFF));
    let only = [SkiaShadow { shadow_only: true, ..shadow(4.0, 6.0, 10.0, Color::BLACK, 0.5) }];
    let solid = draw_with(ShapeType::Rectangle, red, None, false, &only);
    // The same blurred copy of the shape: pixel for pixel.
    for gradient in [
        linear(vec![red, blue]),
        SkiaGradient { gradient_type: GradientType::Circular, ..linear(vec![red, blue]) },
        SkiaGradient { gradient_type: GradientType::Sweep, tile_mode: TileMode::Repeat, ..linear(vec![red, blue]) },
    ] {
        let kind = gradient.gradient_type;
        assert_eq!(max_diff(&draw_with(ShapeType::Rectangle, red, Some(gradient), false, &only), &solid, false), 0, "{kind:?}");
    }
    // The two paths differ by a level or two in the shadow's soft edge: outside the shape, a fully
    // painting one-color gradient matches the solid fill's mask bit for bit, the same gradient with
    // Decal (on the image filter) does not.
    let probe = [shadow(2.0, 5.0, 10.0, Color::BLACK, 0.35)];
    let probe_only = [SkiaShadow { shadow_only: true, ..probe[0] }];
    for shadows in [&probe[..], &probe_only[..]] {
        let solid = draw_with(ShapeType::Rectangle, red, None, false, shadows);
        let gradient = draw_with(ShapeType::Rectangle, red, Some(linear(vec![red, red])), false, shadows);
        let decal = draw_with(ShapeType::Rectangle, red, Some(on_filter(red)), false, shadows);
        // Outside the shape (165 x 120 pixels around the center): the shadow alone.
        let outside = |i: usize| {
            let (x, y) = ((i as i32) % W, (i as i32) / W);
            !((46..215).contains(&x) && (48..173).contains(&y))
        };
        let differing = |a: &[Color], b: &[Color]| a.iter().zip(b).enumerate().filter(|(i, (a, b))| outside(*i) && a != b).count();
        assert_eq!(differing(&gradient, &solid), 0, "an opaque gradient takes the mask");
        assert!(differing(&decal, &solid) > 1000, "a Decal gradient takes the image filter");
    }
    // A Decal gradient that paints only the left half stays on the image filter: its shadow follows
    // the painted half, where the mask would shade the whole shape.
    let half = SkiaGradient { tile_mode: TileMode::Decal, end_x_ratio: 0.5, ..linear(vec![red, blue]) };
    let follows = draw_with(ShapeType::Rectangle, red, Some(half), false, &only);
    assert!(max_diff(&follows, &solid, false) > 40, "a half-painted Decal gradient casts the shadow of its painted half");
    // Against the image filter, within the tolerance of a solid fill.
    let shadows = [shadow(2.0, 5.0, 10.0, Color::BLACK, 0.35), shadow(-3.0, 3.0, 2.0, Color::BLACK, 0.4)];
    let fast = draw_with(ShapeType::Rectangle, red, Some(linear(vec![red, red])), false, &shadows);
    let filter = draw_with(ShapeType::Rectangle, red, Some(on_filter(red)), false, &shadows);
    assert!(max_diff(&fast, &filter, false) <= 12);
}

#[test]
fn an_opaque_gradient_fill_is_unchanged_by_its_shadow() {
    let gradient = linear(vec![Color::from_rgb(0xFF, 0x33, 0x66), Color::from_rgb(0x33, 0x66, 0xFF)]);
    let plain = draw_with(ShapeType::Rectangle, Color::WHITE, Some(gradient.clone()), false, &[]);
    let shadowed = draw_with(ShapeType::Rectangle, Color::WHITE, Some(gradient), false, &[shadow(3.0, 4.0, 8.0, Color::BLACK, 0.6)]);
    assert_eq!(max_diff(&plain, &shadowed, true), 0);
}
