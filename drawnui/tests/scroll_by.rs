//! Cx::scroll_by (DrawnUI ScrollBy): moves by a delta from where the content is, kept inside it;
//! calls frame after frame count as scrolling (is_scrolling, hover waits meanwhile), a frame
//! without a call ends it (C# ScrollByTests).

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
}

/// 40 rows of 50 points in a 400-point viewport: 1,600 points to scroll.
fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaLayout::column()
                .spacing(0)
                .fill_x()
                .children((0..40).map(|i| SkiaShape::new().height_request(50).fill_x().background_color(if i % 2 == 0 { Color::GRAY } else { Color::DARK_GRAY })).collect::<Vec<_>>()),
        )
    });
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.settle();
    host
}

fn scrolling(host: &Headless<App>) -> bool {
    host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().is_scrolling()
}

fn offset(host: &Headless<App>) -> f32 {
    host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().viewport_offset_y()
}

#[test]
fn calls_every_frame_scroll_then_rest() {
    let mut host = host();
    let scroll = host.ui.state.scroll;
    assert!(!scrolling(&host));
    for _ in 0..30 {
        host.ui.tree.cx().scroll_by(scroll, 0.0, 10.0);
        host.frame_after(16.0);
        assert!(scrolling(&host), "calls frame after frame scroll");
    }
    assert!((offset(&host) + 300.0).abs() < 0.5, "{}", offset(&host));
    let mut frames = 0;
    while scrolling(&host) && frames < 5 {
        host.frame_after(16.0);
        frames += 1;
    }
    assert!(!scrolling(&host), "a frame without a call ends it");
    assert!(frames <= 2, "back at rest within two frames, took {frames}");
    host.settle();
    assert!(!host.ui.needs_frame(), "no frames at rest");
}

#[test]
fn stops_at_the_ends() {
    let mut host = host();
    let scroll = host.ui.state.scroll;
    host.ui.tree.cx().scroll_by(scroll, 0.0, -100.0);
    host.frame_after(16.0);
    assert_eq!(offset(&host), 0.0, "already at the top");
    host.ui.tree.cx().scroll_by(scroll, 0.0, 100_000.0);
    host.frame_after(16.0);
    assert!((offset(&host) + 1600.0).abs() < 0.5, "{}", offset(&host));
}
