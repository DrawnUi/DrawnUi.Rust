use super::*;
use drawnui::skia::{
    Color4f, Point, TileMode,
    gradient::{self, Gradient, Interpolation},
};

fn glass(canvas: &drawnui::skia::Canvas, distance: f32) {
    let mut lens = Paint::default();
    lens.set_anti_alias(true);

    let arc = heading(distance);
    let inside = ((distance - tunnel::ENTRY).min(tunnel::EXIT - distance) / 8.).clamp(0., 1.);
    let lamp = (distance * std::f32::consts::TAU / 12.).cos() * 0.5 + 0.5;
    let shift = arc.sin() * 17. + inside * lamp * 5.;
    let sky = 0.098 - 0.07 * inside;
    let shine = 0.72 * (0.11 + 0.08 * arc.cos() + inside * (0.12 * lamp - 0.06));
    let stops = [
        Color4f::new(0.65, 0.81, 0.98, sky),
        Color4f::new(0.72, 0.86, 1., sky * 0.43),
        Color4f::new(0.87, 0.94, 1., shine),
        Color4f::new(0.78, 0.88, 1., shine * 0.22),
        Color4f::new(0.36, 0.53, 0.73, 0.025),
        Color4f::new(0.98, 0.63, 0.27, 0.06 * inside),
    ];
    let pos = [0., 0.26, 0.36, 0.40, 0.71, 1.];
    let colors = gradient::Colors::new(&stops, Some(&pos), TileMode::Clamp, None);
    let g = Gradient::new(colors, Interpolation::default());
    lens.set_shader(gradient::shaders::linear_gradient(
        (Point::new(shift - 46., -106.), Point::new(shift + 24., 87.)),
        &g,
        None,
    ));
    canvas.draw_circle((0., 0.), 101., &lens);
    let mut rim = Paint::default();
    rim.set_anti_alias(true)
        .set_style(Style::Stroke)
        .set_stroke_width(1.)
        .set_color(Color::from_argb(54, 201, 219, 235));
    canvas.draw_circle((0., 0.), 101., &rim);
}
use drawnui::skia::{Paint, Rect, paint::Style};
// Tabular, forward-leaning figures. Build outlines once, including counters.
fn figures() -> Vec<drawnui::skia::Path> {
    use drawnui::skia::PathBuilder;
    let outlines: [&[(i32, i32)]; 11] = [
        &[
            (4, 0),
            (13, 0),
            (17, 4),
            (17, 20),
            (13, 24),
            (4, 24),
            (0, 20),
            (0, 4),
        ],
        &[(2, 4), (8, 0), (13, 0), (13, 24), (7, 24), (7, 6), (2, 8)],
        &[
            (0, 4),
            (4, 0),
            (14, 0),
            (17, 3),
            (17, 11),
            (13, 15),
            (5, 15),
            (5, 19),
            (17, 19),
            (17, 24),
            (0, 24),
            (0, 14),
            (4, 10),
            (12, 10),
            (12, 5),
            (0, 5),
        ],
        &[
            (0, 0),
            (14, 0),
            (17, 3),
            (17, 10),
            (15, 12),
            (17, 14),
            (17, 21),
            (14, 24),
            (0, 24),
            (0, 19),
            (12, 19),
            (12, 14),
            (4, 14),
            (4, 10),
            (12, 10),
            (12, 5),
            (0, 5),
        ],
        &[
            (0, 0),
            (5, 0),
            (5, 13),
            (11, 13),
            (11, 5),
            (16, 5),
            (16, 13),
            (18, 13),
            (18, 18),
            (16, 18),
            (16, 24),
            (11, 24),
            (11, 18),
            (0, 18),
        ],
        &[
            (0, 0),
            (17, 0),
            (17, 5),
            (5, 5),
            (5, 9),
            (14, 9),
            (17, 12),
            (17, 20),
            (13, 24),
            (0, 24),
            (0, 19),
            (12, 19),
            (12, 14),
            (0, 14),
        ],
        &[
            (4, 0),
            (17, 0),
            (17, 5),
            (5, 5),
            (5, 9),
            (14, 9),
            (17, 12),
            (17, 21),
            (14, 24),
            (3, 24),
            (0, 21),
            (0, 4),
        ],
        &[(0, 0), (17, 0), (17, 5), (8, 24), (2, 24), (11, 5), (0, 5)],
        &[
            (3, 0),
            (14, 0),
            (17, 3),
            (17, 10),
            (15, 12),
            (17, 14),
            (17, 21),
            (14, 24),
            (3, 24),
            (0, 21),
            (0, 14),
            (2, 12),
            (0, 10),
            (0, 3),
        ],
        &[
            (3, 0),
            (14, 0),
            (17, 3),
            (17, 20),
            (13, 24),
            (0, 24),
            (0, 19),
            (12, 19),
            (12, 15),
            (3, 15),
            (0, 12),
            (0, 3),
        ],
        // Drive indicator shares digit cap height, forward lean and stroke.
        &[(0, 0), (12, 0), (17, 5), (17, 19), (12, 24), (0, 24)],
    ];
    outlines
        .iter()
        .enumerate()
        .map(|(i, outline)| {
            let mut path = PathBuilder::new();
            let mut polygon = |pts: &[(i32, i32)]| {
                for (j, &(x, y)) in pts.iter().enumerate() {
                    let pt = (x as f32 + (12. - y as f32) * 0.18, y as f32);
                    if j == 0 {
                        path.move_to(pt);
                    } else {
                        path.line_to(pt);
                    }
                }
                path.close();
            };
            polygon(outline);
            if i == 10 {
                polygon(&[(5, 5), (5, 19), (10, 19), (12, 17), (12, 7), (10, 5)]);
            }
            for &(top, bottom) in match i {
                0 => &[(5, 19)][..],
                6 => &[(14, 19)],
                8 => &[(5, 10), (14, 19)],
                9 => &[(5, 10)],
                _ => &[],
            } {
                polygon(&[(5, top), (5, bottom), (12, bottom), (12, top)]);
            }
            path.detach()
        })
        .collect()
}
fn number(
    canvas: &drawnui::skia::Canvas,
    value: u32,
    center: (f32, f32),
    scale: f32,
    color: Color,
) {
    readout(canvas, &value.to_string(), center, scale, color)
}
fn readout(
    canvas: &drawnui::skia::Canvas,
    text: &str,
    center: (f32, f32),
    scale: f32,
    color: Color,
) {
    thread_local! {static GLYPHS:Vec<drawnui::skia::Path>=figures();}
    let mut ink = Paint::default();
    ink.set_color(color).set_anti_alias(true);

    canvas.save();
    canvas.translate(center);
    canvas.scale((scale, scale));
    let width: f32 = text
        .bytes()
        .map(|b| if b.is_ascii_digit() || b == b'D' { 20. } else { 9. })
        .sum();
    canvas.translate((1.5 - width * 0.5, -12.));
    GLYPHS.with(|glyphs| {
        for digit in text.bytes() {
            if digit == b':' || digit == b'.' {
                if digit == b':' {
                    canvas.draw_circle((4., 7.), 2.2, &ink);
                }
                canvas.draw_circle((2., if digit == b':' { 18. } else { 22. }), 2.2, &ink);
                canvas.translate((9., 0.));
                continue;
            }
            let index = if digit == b'D' { 10 } else { (digit - b'0') as usize };
            canvas.draw_path(&glyphs[index], &ink);
            canvas.translate((20., 0.));
        }
    });
    canvas.restore();
}
// DrawnUI points, shared by painting and touch dispatch.
pub(super) const PEDAL_WIDTH: f32 = 72.;
pub(super) const PEDAL_HEIGHT: f32 = 84.;
pub(super) const PEDAL_STEP: f32 = PEDAL_HEIGHT + 12.;

fn pedal(c: &drawnui::skia::Canvas, gas: bool, down: bool) {
    let mut shape = drawnui::skia::PathBuilder::new();
    if gas {
        shape.move_to((-11., -40.)).quad_to((1., -43.), (14., -40.))
            .quad_to((19., -39.), (19., -33.)).line_to((14., 34.))
            .quad_to((14., 40.), (9., 40.)).line_to((-12., 40.))
            .quad_to((-18., 40.), (-18., 34.)).line_to((-17., -32.))
            .quad_to((-17., -39.), (-11., -40.));
    } else {
        shape.move_to((-31., -20.)).quad_to((0., -26.), (31., -20.))
            .quad_to((36., -19.), (35., -13.)).line_to((30., 16.))
            .quad_to((29., 21.), (24., 21.)).line_to((-24., 21.))
            .quad_to((-29., 21.), (-30., 16.)).line_to((-35., -13.))
            .quad_to((-36., -19.), (-31., -20.));
    }
    shape.close();
    let face = shape.detach();
    c.save();
    c.translate((PEDAL_WIDTH * 0.5, PEDAL_HEIGHT * 0.5 + if down { 2. } else { 0. }));
    let mut p = Paint::default();
    p.set_anti_alias(true).set_color(Color::from_argb(if down { 62 } else { 42 }, 4, 9, 16));
    c.save();
    c.translate((0., 2.5));
    c.draw_path(&face, &p);
    c.restore();
    let steel = if down && !gas { (255, 107, 83) } else { (227, 239, 248) };
    p.set_color(Color::from_argb(if down { 136 } else { 49 }, steel.0, steel.1, steel.2));
    c.draw_path(&face, &p);
    p.set_style(Style::Stroke).set_stroke_width(1.35)
        .set_color(Color::from_argb(if down { 196 } else { 87 }, 245, 250, 255));
    c.draw_path(&face, &p);
    p.set_style(Style::Fill).set_color(Color::from_argb(if down { 151 } else { 68 }, 7, 14, 23));
    if gas {
        c.rotate(2.5, None);
        for x in [-10., -1., 8.] {
            c.draw_round_rect(Rect::from_xywh(x - 2.4, -30., 4.8, 59.), 2.4, 2.4, &p);
        }
    } else {
        for i in 0..4 {
            let w = 26. - i as f32;
            for x in [-w, 3.] {
                c.draw_round_rect(Rect::from_xywh(x, -15. + 8. * i as f32, w - 3., 4.5), 2., 2., &p);
            }
        }
    }
    c.restore();
}

/// The part of a full-canvas control the HUD may use (`Controls::insets`).
fn safe_rect(cx: &drawnui::PaintCx, i: drawnui::Thickness) -> Rect {
    let (r, k) = (cx.rect, cx.scale);
    Rect::new(r.left + i.left * k, r.top + i.top * k, r.right - i.right * k, r.bottom - i.bottom * k)
}

pub struct Instruments(pub drive::Controls);
impl Instruments {
    fn photo_finish(&self, cx: &mut drawnui::PaintCx) {
        let state = &self.0;
        let age = state.result_age.get() - drive::FINISH_HOLD;
        if age < 0. { return; }
        let reveal = (age.min(drive::RESULT_SECONDS - age) / 0.32).clamp(0., 1.);
        let place = state.place.get();
        let ms = state.finish_ms.get();
        let c = cx.canvas;
        let width = cx.rect.width();
        let height = cx.rect.height();
        let wide = width >= height * 1.2;
        let scale = if wide { (width / 970.).min(height / 510.) }
                    else { (width / 465.).min(height / 920.) };
        let (w, h) = (width / scale, height / scale);
        let white = Color::from_rgb(250, 252, 255);
        let gold = Color::from_rgb(255, 205, 40);
        let mut ink = Paint::default();
        ink.set_anti_alias(true);
        c.save();
        c.translate((cx.rect.left, cx.rect.top));
        c.scale((scale, scale));
        let stops = [0.98, 0.86, 0.54, 0.].map(|a| Color4f::new(0.01, 0.036, 0.078, a * reveal));
        let pos = if wide { [0., 0.38, 0.67, 1.] } else { [0., 0.76, 0.88, 1.] };
        let colors = gradient::Colors::new(&stops, Some(&pos), TileMode::Clamp, None);
        let g = Gradient::new(colors, Interpolation::default());
        let end = if wide { Point::new(w * 0.64, h * 0.12) } else { Point::new(0., h * 0.58) };
        let mut shade = Paint::default();
        shade.set_shader(gradient::shaders::linear_gradient((Point::new(0., 0.), end), &g, None));
        c.draw_rect(Rect::from_xywh(0., 0., w, h), &shade);
        let bar = h * 0.055 * reveal;
        ink.set_color(Color::BLACK);
        for y in [0., h - bar] {
            c.draw_rect(Rect::from_xywh(0., y, w, bar), &ink);
        }
        let enter = |delay: f32| {
            let slide = (1. - ((age - delay) / 0.47).clamp(0., 1.)).powi(4);
            slide.max((1. - reveal).powi(3))
        };
        let label = |text: &str, x: f32, y: f32, size: f32, color: Color| {
            if let Some(mut font) = cx.fonts.font("", size * scale) {
                font.set_embolden(true);
                font.set_skew_x(-0.16);
                let mut p = Paint::default();
                p.set_color(color).set_anti_alias(true);
                c.save();
                c.translate((x, y));
                c.scale((1. / scale, 1. / scale));
                c.draw_str(text, (0., 0.), &font, &p);
                c.restore();
            }
        };
        c.save();
        // Text clear of the island; shade, bars and progress line run to the screen's edges.
        let left = (w * 0.079).max(state.insets.get().left * cx.scale / scale);
        c.translate((left, if wide { h * 0.5 - 166. } else { h * 0.10 }));
        let x = 7. - w * enter(0.12);
        ink.set_color(gold);
        for j in 0..3 {
            for i in 0..6 {
                if (i+j)%2 == 0 {
                    c.draw_rect(Rect::from_xywh(x + i as f32 * 7. - j as f32 * 1.4,
                        j as f32 * 7., 7.1, 7.1), &ink);
                }
            }
        }
        let title = if place <= 3 { "PODIUM FINISH" } else { "RACE COMPLETE" };
        label(title, x + 53., 21., 27., white);
        let suffix = match place { 1 => "ST", 2 => "ND", 3 => "RD", _ => "TH" };
        let digits = if place < 10 { 1. } else { 2. };
        let size = if digits == 1. { 8. } else { 6.55 };
        let x = -w * enter(0.31);
        number(c, place, (x + 10. * digits * size, 147.), size, gold);
        label(suffix, x + 20. * digits * size + 8., 147. - 6. * size, 46., white);
        let x = -w * enter(0.62);
        ink.set_color(Color::from_argb(96, 240, 246, 255));
        c.draw_rect(Rect::from_xywh(x, 268., 276., 1.), &ink);
        label("R A C E   T I M E", x, 297., 14., gold);
        let time = format!("{:02}:{:02}.{:03}", ms/60000, ms/1000%60, ms%1000);
        readout(c, &time, (x + 105., 329.), 1.32, white);
        c.restore();
        ink.set_color(gold);
        c.draw_rect(Rect::from_xywh(0., h-bar, w * age / drive::RESULT_SECONDS, 3.), &ink);

        c.restore();
    }
}

impl drawnui::Control for Instruments {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        let c = cx.canvas;
        let state = &self.0;
        if state.finish_ms.get() != 0 {
            self.photo_finish(cx);
            return;
        }
        let rect = safe_rect(cx, state.insets.get());
        if state.pedal_bounds.get().is_some() {
            // Convert points to canvas pixels once, independently of gauge and scene resolution.
            let unit = cx.scale;
            let left = rect.left + 8. * unit;
            let top = rect.bottom - (2. + PEDAL_HEIGHT + PEDAL_STEP) * unit;
            state.pedal_bounds.set(Some([left, top, PEDAL_WIDTH * unit, PEDAL_HEIGHT * unit]));
            c.save();
            c.translate((left, top));
            c.scale((unit, unit));
            pedal(c, true, state.pedals.get() & 4 != 0);
            c.translate((0., PEDAL_STEP));
            pedal(c, false, state.pedals.get() & 8 != 0);
            c.restore();
        }
        let scale = cx
            .scale
            .min(rect.width() / 850.)
            .min(rect.height() / 550.);
        let w = rect.width() / scale;
        let h = rect.height() / scale;
        c.save();
        c.translate((rect.left, rect.top));
        c.scale((scale, scale));
        let mut p = Paint::default();
        p.set_anti_alias(true);
        let white = Color::from_rgb(247, 251, 255);
        let secondary = Color::from_argb(205, 222, 229, 238);
        let gold = Color::from_argb(175, 241, 195, 112);
        let red = Color::from_rgb(255, 67, 69);
        let navy = Color::from_argb(148, 6, 14, 26);
        let label = |text: &str, x: f32, y: f32, size: f32, color: Color| {
            if let Some(font) = cx.fonts.font("", size * scale) {
                let mut ink = Paint::default();
                ink.set_color(color).set_anti_alias(true);
                c.save();
                c.translate((x, y));
                c.scale((1. / scale, 1. / scale));
                c.draw_str(
                    text,
                    (-font.measure_str(text, None).0 * 0.5, 0.),
                    &font,
                    &ink,
                );
                c.restore();
            }
        };
        // Cache route in track coordinates. Align stroke edges 20 points from both sides.
        static ROUTE: std::sync::OnceLock<Vec<(f32, f32)>> = std::sync::OnceLock::new();
        let route = ROUTE.get_or_init(|| {
            let pts: Vec<_> = (0..=192)
                .map(|i| point(i as f32 * LAP / 192., 0., 0.))
                .collect();
            let low = pts.iter().copied().reduce(Vec3::min).unwrap();
            let high = pts.iter().copied().reduce(Vec3::max).unwrap();
            let scale = 180. / (high.x - low.x).max(high.z - low.z);
            pts.into_iter()
                .map(|q| ((q.x - low.x) * scale, (q.z - low.z) * scale))
                .collect()
        });
        c.save();
        c.translate((22.45, 22.45));
        c.scale((0.7, 0.7));
        let route_gold = Color::from_argb(127, 241, 195, 112);
        for (width, border) in [(7., true), (3., false)] {
            p.set_stroke_width(width);
            for i in 0..192 {
                let d = i as f32 * LAP / 192.;
                p.set_color(if border {
                    Color::from_argb(68, 5, 12, 24)
                } else if (tunnel::ENTRY..tunnel::EXIT).contains(&d) {
                    route_gold
                } else {
                    Color::from_argb(109, 237, 242, 247)
                });
                c.draw_line(route[i], route[i + 1], &p);
            }
        }
        p.set_style(Style::Fill).set_color(route_gold);
        let on_map = |s: f32| {
            let step = s.rem_euclid(LAP) * 192. / LAP;
            let index = (step as usize).min(191);
            let (a, b) = (route[index], route[index + 1]);
            (
                a.0 + (b.0 - a.0) * step.fract(),
                a.1 + (b.1 - a.1) * step.fract(),
            )
        };
        c.draw_circle(on_map(START_LINE), 4., &p);
        let pos = on_map(state.map.get());
        for (radius, col) in [(8., navy), (6., white), (4.5, red)] {
            p.set_color(col);
            c.draw_circle(pos, radius, &p);
        }
        c.restore();
        let speed = state.speed.get();
        let (gear, rpm) = drive::rev_band(speed);
        c.save();
        // Keep scaled dial above fixed-height controls even in narrow portrait.
        let dial_bottom = (175. * scale).max(104. * scale + 60. * cx.scale);
        c.translate((w - 125., h - dial_bottom / scale));
        c.save_layer_alpha_f(Some(Rect::from_xywh(-108., -108., 216., 216.)), 0.80);
        let digits = Color::from_argb(223, 223, 229, 230);
        let etched = Color::from_argb(179, 205, 213, 217);
        p.set_color(Color::from_argb(176, 7, 14, 23));
        c.draw_circle((0., 0.), 102., &p);
        let at = |t: f32, r: f32| {
            let a = (142. + 256. * t).to_radians();
            (a.cos() * r, a.sin() * r)
        };
        for k in 0..=64 {
            let t = k as f32 / 64.;
            let major = k % 8 == 0;
            let color = if t > 0.86 {
                Color::from_argb(191, 231, 65, 54)
            } else if t > rpm {
                Color::from_argb(85, 140, 150, 163)
            } else if t > 0.74 {
                gold
            } else if major {
                etched
            } else {
                Color::from_argb(137, 202, 210, 220)
            };
            p.set_stroke_width(if major { 3.2 } else { 2.4 })
                .set_color(color);
            c.draw_line(at(t, if major { 76. } else { 83. }), at(t, 94.), &p);
            if major {
                let (x, y) = at(t, 65.);
                label(&(k / 8).to_string(), x, y + 4., 12., etched);
            }
        }
        // Parallel edges keep needle slim. Light catches one side under glass.
        let needle = rpm + state.needle.get();
        let (dx, dy) = at(needle, 1.);
        let light = (0.83 * dx - 0.55 * dy).clamp(-1., 1.);
        let edge = |r: f32, w: f32| (dx * r - dy * w, dy * r + dx * w);
        let mut enamel = Paint::default();
        enamel.set_anti_alias(true).set_style(Style::Stroke);
        enamel
            .set_stroke_width(3.6)
            .set_color(Color::from_argb(172, 47, 6, 9));
        c.draw_line(edge(53., 0.35), edge(96., 0.35), &enamel);
        enamel
            .set_stroke_width(3.)
            .set_color(Color::from_rgb(255, 38, 39));
        c.draw_line(edge(53., 0.), edge(96., 0.), &enamel);
        enamel.set_stroke_width(0.75);
        for side in [-1., 1.] {
            let alpha = (24. + 112. * (-light * side).max(0.)) as u8;
            enamel.set_color(Color::from_argb(alpha, 255, 215, 211));
            c.draw_line(edge(54., side), edge(95., side), &enamel);
        }
        number(c, speed, (0., -9.), 1.46, digits);
        label("KM/H", 0., 26., 11., etched);
        // Recessed gear LCD under same glass as dial.
        p.set_style(Style::Fill)
            .set_color(Color::from_rgb(5, 14, 19));
        c.draw_round_rect(Rect::from_xywh(-26., 43., 52., 26.), 4., 4., &p);
        p.set_color(Color::from_rgb(67, 135, 125));
        c.draw_round_rect(Rect::from_xywh(-24.5, 44.5, 49., 23.), 3., 3., &p);
        let lcd = Color::from_rgb(26, 29, 31);
        readout(c, "D", (-7., 56.), 0.56, lcd);
        number(c, (gear + 1) as u32, (7., 56.), 0.56, lcd);
        if (state.abs_active.get() && state.braking()) || state.abs_tail.get() {
            label("ABS", 0., 86., 14., Color::from_rgb(255, 177, 38));
        }
        glass(c, state.map.get());
        c.restore();
        c.restore();
        // Fixed-width timing strip stays centered through digit and position changes.
        let t = state.tenths.get();
        c.save();
        c.translate((w * 0.5, 16.));
        let panel = |x: f32, end: f32, color: Color| {
            let mut edge = drawnui::skia::PathBuilder::new();
            edge.move_to((x + 6., 0.))
                .line_to((end + 6., 0.))
                .line_to((end - 6., 57.))
                .line_to((x - 6., 57.))
                .close();
            let mut fill = Paint::default();
            fill.set_color(color).set_anti_alias(true);
            c.draw_path(&edge.detach(), &fill);
        };
        let base = Color::from_argb(145, 7, 15, 27);
        let yellow = Color::from_rgb(255, 204, 66);
        panel(-182., -178., yellow);
        panel(-175., -96., base);
        panel(-94., 22., Color::from_argb(157, 16, 28, 44));
        panel(24., 175., base);
        for (name, x) in [(if state.racing.get() { "LAP / 3" } else { "L A P" }, -135.), ("P O S", -36.), ("L A P   T I M E", 100.)] {
            if let Some(mut font) = cx.fonts.font("", 10. * scale) {
                font.set_embolden(true);
                font.set_skew_x(-0.17);
                let mut ink = Paint::default();
                ink.set_color(secondary).set_anti_alias(true);
                c.save();
                c.translate((x + 2., 16.));
                c.scale((1. / scale, 1. / scale));
                c.draw_str(
                    name,
                    (-font.measure_str(name, None).0 * 0.5, 0.),
                    &font,
                    &ink,
                );
                c.restore();
            }
        }
        number(c, state.lap.get().max(1), (-138., 36.), 0.88, white);
        number(c, state.place.get().max(1), (-60., 36.), 0.9, yellow);
        p.set_color(secondary).set_stroke_width(1.6);
        c.draw_line((-36., 46.), (-28., 26.), &p);
        number(c, GRID as u32, (-12., 38.), 0.64, secondary);
        readout(
            c,
            &format!("{:02}:{:02}.{}", t / 600, t / 10 % 60, t % 10),
            (96., 36.),
            0.85,
            white,
        );
        c.restore();
        c.restore();
    }
}

/// Test builds (`COAST_BENCH` or `COAST_PANEL` at build time) show a measurement panel; the
/// probe `nopanel` hides it for timed runs and pictures. Released builds have none.
pub const PANEL: bool = option_env!("COAST_BENCH").is_some() || option_env!("COAST_PANEL").is_some();

/// The measurement panel: left, a quarter from the top (between the map and the pedals), text made once a second by the scene.
pub struct Panel(pub std::rc::Rc<std::cell::RefCell<(Vec<String>, (i32, i32))>>, pub std::rc::Rc<std::cell::Cell<drawnui::Thickness>>);

impl drawnui::Control for Panel {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        let (lines, (w, h)) = &*self.0.borrow();
        if lines.is_empty() {
            return;
        }
        let unit = cx.scale;
        let Some(font) = cx.fonts.font("", 7. * unit) else { return };
        let row = 8.5 * unit;
        let left = cx.rect.left + (8. + self.1.get().left) * unit;
        let top = cx.rect.top + cx.rect.height() * 0.24;
        let size = format!("3D {w}x{h}  {:.0}% of canvas {:.0}x{:.0}", *w as f32 * 100. / cx.rect.width().max(1.), cx.rect.width(), cx.rect.height());
        let text: Vec<&str> = lines.iter().map(|l| if l.is_empty() { size.as_str() } else { l.as_str() }).collect();
        let width = text.iter().map(|t| font.measure_str(t, None).0).fold(0., f32::max) + 12. * unit;
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_color(Color::from_argb(200, 9, 16, 29));
        cx.canvas.draw_round_rect(Rect::from_xywh(left, top, width, row * text.len() as f32 + 8. * unit), 4. * unit, 4. * unit, &p);
        p.set_color(Color::from_rgb(235, 242, 250));
        for (i, t) in text.iter().enumerate() {
            cx.canvas.draw_str(t, (left + 6. * unit, top + 4. * unit + row * (i as f32 + 0.78)), &font, &p);
        }
    }
}
