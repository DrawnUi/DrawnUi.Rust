//! A popup in a window of its own shows what its content draws outside its box (a menu's shadow,
//! its edge), as a popup on the canvas does: its window keeps room around the box, and the box
//! stays where the anchor puts it.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App;

#[test]
fn a_menu_window_keeps_room_for_its_shadow() {
    let mut host = Headless::new(Ui::new(App, |_| SkiaLayout::new().fill()).background(Color::WHITE), 600, 400, 1.0);
    host.popup_windows(true);
    host.settle();
    let menu = SkiaShape::new()
        .width_request(200)
        .height_request(100)
        .background_color(Color::from_rgb(38, 43, 59))
        .shadows(SkiaShadow::new(Color::BLACK).x(0).y(4).blur(12).opacity(0.45));
    host.ui.tree.cx().open_popup_window(menu, Point::new(50.0, 50.0), PopupWindowOptions::default());
    host.frame_after(16.0);
    let r = host.popup_window_requests()[0];
    let m = r.margin;
    assert!(m.left > 0.0 && m.bottom > m.top, "room around the box for the shadow (lower: it falls 4 down): {m:?}");
    assert_eq!((r.size.width, r.size.height), (200.0 + m.horizontal(), 100.0 + m.vertical()), "the window: the box and the room");
    host.place_popup_window(r.id, r.size.width, r.size.height, 1.0, Point::new(50.0 - m.left, 50.0 - m.top));
    host.frame_after(16.0);
    let image = host.popup_window_image(r.id).expect("the popup's picture");
    assert_eq!((image.width(), image.height()), (r.size.width as i32, r.size.height as i32));
    let info = drawnui::skia::ImageInfo::new((image.width(), image.height()), drawnui::skia::ColorType::RGBA8888, drawnui::skia::AlphaType::Unpremul, None);
    let mut px = vec![0u8; (image.width() * image.height() * 4) as usize];
    assert!(image.read_pixels(&info, &mut px, image.width() as usize * 4, (0, 0), drawnui::skia::image::CachingHint::Allow));
    let alpha = |x: i32, y: i32| px[((y * image.width() + x) * 4 + 3) as usize];
    let (bx, by) = (m.left as i32, m.top as i32);
    assert_eq!(alpha(bx + 100, by + 50), 255, "the box at the room's offset");
    assert!(alpha(bx + 100, by + 100 + 6) > 0, "the shadow under the box is drawn");
    assert_eq!(alpha(0, 0), 0, "the window's corner stays clear");
}

#[derive(Default)]
struct Sub {
    mark: Handle<SkiaShape>,
}

/// A popup anchored to a control inside a popup window (a submenu beside its line) opens at that
/// control on screen: the room the window keeps for the shadow is part of the window, not an offset
/// to take off again.
#[test]
fn a_popup_anchored_inside_a_menu_window_opens_at_its_control() {
    let mut host = Headless::new(Ui::new(Sub::default(), |_| SkiaLayout::new().fill()), 800, 600, 1.0);
    host.popup_windows(true);
    host.settle();
    let mut mark = Handle::<SkiaShape>::default();
    let menu = SkiaShape::new()
        .width_request(200)
        .height_request(100)
        .background_color(Color::GRAY)
        .shadows(SkiaShadow::new(Color::BLACK).x(0).y(4).blur(12).opacity(0.45))
        .children(SkiaShape::new().width_request(1).height_request(1).margin((150, 30, 0, 0)).assign(&mut mark));
    host.ui.state.mark = mark;
    host.ui.tree.cx().open_popup_window(menu, Point::new(50.0, 50.0), PopupWindowOptions::default());
    host.frame_after(16.0);
    let r = host.popup_window_requests()[0];
    // The host puts the box at the anchor: the window that much further up and left.
    host.place_popup_window(r.id, r.size.width, r.size.height, 1.0, Point::new(50.0 - r.margin.left, 50.0 - r.margin.top));
    host.frame_after(16.0);
    let mark = host.ui.state.mark;
    host.ui.tree.cx().open_popup_window(SkiaShape::new().width_request(80).height_request(40), mark, PopupWindowOptions::default());
    host.frame_after(16.0);
    let sub = host.popup_window_requests()[1];
    assert_eq!((sub.anchor.left, sub.anchor.top), (50.0 + 150.0, 50.0 + 30.0), "at the mark on screen: {:?}", sub.anchor);
}
