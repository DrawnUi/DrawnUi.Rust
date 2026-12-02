//! A solid-filled shape draws its shadow as a blurred copy of its shape (a mask filter); a gradient
//! fill keeps the drop-shadow image filter. A gradient of one color is the same fill, so both look
//! the same (C# ShapeShadowMaskTests): the mask is a true Gaussian, the filter a box-blur
//! approximation, a small blur's soft edge may differ by a few levels, never more than 12.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App;

const W: i32 = 260;
const H: i32 = 220;

fn draw(shape_type: ShapeType, fill: Color, gradient: bool, clip_background: bool, shadows: &[SkiaShadow]) -> Vec<Color> {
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
        shape = match gradient {
            true => shape.fill_gradient(SkiaGradient { end_x_ratio: 1.0, colors: vec![fill, fill], ..SkiaGradient::default() }),
            false => shape.background_color(fill),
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
