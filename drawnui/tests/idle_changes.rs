//! Changes made while nothing moves, drawn as a real host draws (a frame only when one is asked
//! for), and a Path shape's clip away from the canvas origin. Checks of DrawnUi.Net fixes
//! (drawnui-cross 6ep, 6er).

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    holder: Handle<SkiaLayout>,
}

/// Frames only while one is asked for or a timer waits, as a real host draws.
fn run_like_a_host<S>(host: &mut Headless<S>) {
    for _ in 0..600 {
        if host.ui.needs_frame() {
            host.frame_after(16.0);
        } else if let Some(wake) = host.ui.wake_at() {
            host.frame_after(wake - host.time_ms());
        } else {
            return;
        }
    }
    panic!("frames never stopped");
}

fn block(color: Color) -> Build<SkiaShape> {
    SkiaShape::new().fill().background_color(color)
}

fn idle_host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app| SkiaLayout::new().fill().assign(&mut app.holder).children((block(Color::BLUE),))).background(Color::BLACK);
    let mut host = Headless::new(ui, 200, 200, 1.0);
    host.settle();
    run_like_a_host(&mut host);
    assert_eq!(host.pixel(100, 100), Color::BLUE);
    host
}

/// .NET OnChildAdded / OnChildRemoved: content replaced on an idle canvas shows with no input.
/// The root control lives as long as the app here, so its content is what gets replaced.
#[test]
fn content_replaced_on_an_idle_canvas_shows_without_input() {
    let mut host = idle_host();
    let holder = host.ui.state.holder;
    host.ui.tree.cx().clear_children(holder);
    host.ui.tree.cx().add_child(holder, block(Color::RED));
    run_like_a_host(&mut host);
    assert_eq!(host.pixel(100, 100), Color::RED);
}

/// .NET PathShapeClipTests: a stroked Path shape away from the origin clips its child to the
/// outline where it is drawn, at scale 1 and 2.
#[test]
fn a_path_shape_clips_its_child_to_the_outline_where_it_is_drawn() {
    for scale in [1.0, 2.0] {
        let ui = Ui::new(App::default(), |_| {
            SkiaLayout::new().fill().padding(Thickness::new(70.0, 50.0, 0.0, 0.0)).children((SkiaShape::new()
                .shape_type(ShapeType::Path)
                .path_data("M50 0 L100 100 L0 100 Z")
                .stroke_color(Color::WHITE)
                .stroke_width(4)
                .width_request(100)
                .height_request(100)
                .children((block(Color::RED),)),))
        })
        .background(Color::BLACK);
        let mut host = Headless::new(ui, (200.0 * scale) as i32, (200.0 * scale) as i32, scale);
        host.settle();
        let at = |x: f32, y: f32| (((70.0 + x) * scale) as i32, ((50.0 + y) * scale) as i32);
        let px = |host: &mut Headless<App>, (x, y): (i32, i32)| host.pixel(x, y);
        // Inside the triangle, near its centre and near its lower corners: the child.
        for (x, y) in [(50.0, 70.0), (15.0, 92.0), (85.0, 92.0)] {
            assert_eq!(px(&mut host, at(x, y)), Color::RED, "scale {scale}, inside at ({x}, {y})");
        }
        // Outside the triangle, inside the box: no child.
        for (x, y) in [(8.0, 20.0), (92.0, 20.0)] {
            assert_ne!(px(&mut host, at(x, y)), Color::RED, "scale {scale}, outside at ({x}, {y})");
        }
    }
}
