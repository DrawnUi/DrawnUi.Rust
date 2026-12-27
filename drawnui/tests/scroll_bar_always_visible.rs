//! A scroll bar with `auto_hide(false)` shows from the first frames, before anything scrolled, and
//! its first drag works (.NET ScrollBarAlwaysVisibleTests). Frames are drawn as an app draws them.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::ControlId;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    bar: Handle<SkiaScrollBar>,
}

fn run_like_a_host(host: &mut Headless<App>) {
    host.frame_after(16.0);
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

fn host(auto_hide: bool) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaScroll::new()
            .fill()
            .scroll_bar(SkiaScrollBar::new().thickness(8.0).grab_padding(12.0).auto_hide(auto_hide).is_draggable(true).assign(&mut app.bar))
            .assign(&mut app.scroll)
            .content(SkiaLayout::column().fill_x().children(
                (0..6).map(|_| SkiaShape::new().height_request(78).fill_x()).collect::<Vec<_>>(),
            ))
    });
    let mut host = Headless::new(ui, 284, 212, 1.0);
    run_like_a_host(&mut host);
    host
}

fn shown(host: &Headless<App>) -> f32 {
    host.ui.tree.find::<SkiaScrollBar>(ControlId::from(host.ui.state.bar)).unwrap().shown()
}

fn offset(host: &Headless<App>) -> f32 {
    host.ui.tree.find::<SkiaScroll>(ControlId::from(host.ui.state.scroll)).unwrap().viewport_offset_y()
}

#[test]
fn the_bar_shows_before_any_scroll_and_its_first_drag_works() {
    let mut host = host(false);
    assert_eq!(shown(&host), 1.0);
    host.pan((278.0, 20.0), (278.0, 120.0), 160.0, 10);
    run_like_a_host(&mut host);
    assert!(offset(&host) < -150.0, "offset {}", offset(&host));
}

#[test]
fn auto_hide_turned_off_later_brings_the_bar_back() {
    let mut host = host(true);
    assert_eq!(shown(&host), 0.0);
    let bar = host.ui.state.bar;
    host.ui.tree.cx().get_mut(bar).unwrap().set_auto_hide(false);
    run_like_a_host(&mut host);
    assert_eq!(shown(&host), 1.0);
}

#[test]
fn an_auto_hiding_bar_waits_for_the_first_scroll() {
    let host = host(true);
    assert_eq!(shown(&host), 0.0);
}
