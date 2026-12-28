//! An instant scroll from app code asks for its frame, also right after frames that changed
//! something while drawn (DrawnUi.Net d0f5c1683, InstantScrollFrameTests). Frames are drawn only
//! when the host is asked for one, as a real host does.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
}

fn settle(host: &mut Headless<App>) -> usize {
    let mut frames = 0;
    while host.ui.needs_frame() && frames < 200 {
        host.frame_after(16.0);
        frames += 1;
    }
    frames
}

#[test]
fn every_instant_jump_gets_its_frame() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        let rows: Vec<_> = (0..100).map(|i| SkiaLabel::new(format!("Row {i}")).height_request(216).fill_x().background_color(Color::from_rgb(0, 0, 139))).collect();
        SkiaScroll::new().fill().assign(&mut app.scroll).content(SkiaLayout::column().spacing(12).fill_x().children(rows))
    });
    let mut host = Headless::new(ui, 420, 740, 1.0);
    host.frame_after(16.0);
    settle(&mut host);
    let scroll = host.ui.state.scroll;
    for i in 1..=15 {
        host.ui.tree.cx().set_viewport_offset_y(scroll, -228.0 * i as f32);
        assert!(host.ui.needs_frame(), "jump {i}");
        settle(&mut host);
        let at = host.ui.tree.find::<SkiaScroll>(scroll).unwrap().viewport_offset_y();
        assert!((at + 228.0 * i as f32).abs() < 0.5, "jump {i}: {at}");
    }
}
