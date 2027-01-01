//! `PopupWindowOptions::beside`: a submenu opens next to the menu it comes from, on the right,
//! on the left where the right has no room, on the roomier side where neither has, kept on screen.

use drawnui::prelude::*;
use drawnui::place_popup_beside;
use drawnui::testing::Headless;

#[derive(Default)]
struct App;

const RED: Color = Color::from_rgb(220, 30, 30);
const BLUE: Color = Color::from_rgb(30, 30, 220);

/// Two 120 x 30 pt items, red then blue: 240 x 120 px at scale 2.
fn menu() -> Build<SkiaLayout> {
    let item = |color: Color| SkiaShape::new().width_request(120).height_request(30).background_color(color);
    SkiaLayout::column().spacing(0.0).children((item(RED), item(BLUE)))
}

/// A 600 x 400 px canvas at scale 2; a right click opens the menu at its point.
fn page() -> Headless<App> {
    let ui = Ui::new(App, |_| SkiaLayout::new().fill())
        .background(Color::WHITE)
        .on_context_menu(|_app: &mut App, at, cx| {
            cx.open_popup_window(menu(), at.location, PopupWindowOptions::default());
            true
        });
    let mut host = Headless::new(ui, 600, 400, 2.0);
    host.settle();
    host
}

/// Opens the submenu from a point (in pixels) on the open menu.
fn submenu(host: &mut Headless<App>, x: f32, y: f32) -> PopupId {
    let options = PopupWindowOptions { beside: true, ..Default::default() };
    let id = host.ui.tree.cx().open_popup_window(menu(), Point::new(x / 2.0, y / 2.0), options);
    host.settle();
    id
}

#[test]
fn it_opens_on_the_right_of_the_whole_menu_with_tops_level() {
    let mut host = page();
    // The menu: x 20..260, y 20..140.
    host.right_click(20.0, 20.0);
    submenu(&mut host, 140.0, 30.0);
    // Its left edge at the menu's right edge, its top at the point: x 260..500, y 30..150.
    assert_eq!(host.pixel(261, 145), BLUE);
    assert_eq!(host.pixel(259, 145), Color::WHITE);
    assert_eq!(host.pixel(498, 31), RED);
    assert_eq!(host.pixel(498, 29), Color::WHITE);
}

#[test]
fn without_room_on_the_right_it_opens_on_the_left() {
    let mut host = page();
    // The menu flips to the left of the point: x 350..590.
    host.right_click(590.0, 20.0);
    submenu(&mut host, 400.0, 30.0);
    // Its right edge at the menu's left edge: x 110..350.
    assert_eq!(host.pixel(349, 145), BLUE);
    assert_eq!(host.pixel(351, 145), Color::WHITE);
    assert_eq!(host.pixel(111, 31), RED);
    assert_eq!(host.pixel(109, 31), Color::WHITE);
}

#[test]
fn without_room_on_either_side_it_takes_the_roomier_one_and_stays_on_screen() {
    let mut host = page();
    // The menu: x 180..420, 180 px free on each side.
    host.right_click(180.0, 20.0);
    submenu(&mut host, 200.0, 30.0);
    // The right side (as roomy as the left), moved in: x 360..600.
    assert_eq!(host.pixel(361, 145), BLUE);
    assert_eq!(host.pixel(359, 145), Color::WHITE);
    assert_eq!(host.pixel(599, 145), BLUE);
}

#[test]
fn near_the_bottom_it_moves_up_only_as_far_as_needed() {
    let mut host = page();
    // The menu flips above the point: y 180..300, x 20..260.
    host.right_click(20.0, 300.0);
    submenu(&mut host, 100.0, 290.0);
    // 120 px tall from 290 would end at 410: moved up to y 280..400.
    assert_eq!(host.pixel(265, 281), RED);
    assert_eq!(host.pixel(265, 279), Color::WHITE);
    assert_eq!(host.pixel(265, 399), BLUE);
}

#[test]
fn in_popup_windows_the_request_carries_the_menu_window_edges() {
    let mut host = page();
    host.popup_windows(true);
    host.right_click(100.0, 50.0);
    let menu = host.popup_window_requests()[0].id;
    // The host put the menu's window at 100, 50, 240 x 120 px at the canvas' scale.
    host.place_popup_window(menu, 240.0, 120.0, 2.0, Point::new(100.0, 50.0));
    submenu(&mut host, 220.0, 60.0);
    let requests = host.popup_window_requests();
    let request = requests.iter().find(|r| r.id != menu).unwrap();
    assert!(request.beside);
    assert_eq!(request.anchor, Rect::new(100.0, 60.0, 340.0, 60.0));
    // What the host then does with it, on a 1000 x 400 px screen and on one ending at 500 px.
    let size = Size::new(240.0, 120.0);
    assert_eq!(place_popup_beside(request.anchor, size, Rect::from_wh(1000.0, 400.0)), Rect::from_xywh(340.0, 60.0, 240.0, 120.0));
    assert_eq!(place_popup_beside(request.anchor, size, Rect::from_wh(500.0, 400.0)), Rect::from_xywh(260.0, 60.0, 240.0, 120.0));
}

#[test]
fn off_by_default_a_popup_opens_at_its_point_as_before() {
    let mut host = page();
    host.right_click(20.0, 20.0);
    let id = host.ui.tree.cx().open_popup_window(menu(), Point::new(70.0, 15.0), PopupWindowOptions::default());
    host.settle();
    assert!(host.ui.tree.cx().is_popup_window_open(id));
    // At the point, over the menu: x 140..380.
    assert_eq!(host.pixel(141, 31), RED);
}
