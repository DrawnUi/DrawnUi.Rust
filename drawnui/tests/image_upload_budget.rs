//! `image_upload_budget_ms` (DrawnUI `Super.ImageUploadBudgetMs`): pictures that arrive together
//! go to their controls over the next frames, nearest to the screen first, at least one a frame,
//! while their decoded bytes fit the frame's upload budget; budget 0 hands them all over at once;
//! a picture already loaded is never delayed. One test: the setting is process-wide.

mod image_common;

use drawnui::App as _;
use drawnui::prelude::*;
use drawnui::testing::Headless;
use image_common::*;

#[derive(Default)]
struct App {
    images: Vec<Handle<SkiaImage>>,
}

/// Five 40 x 40 images in a column, the first on screen, the others further and further below it.
fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        app.images = vec![Handle::default(); 5];
        let tiles: Vec<Build<SkiaImage>> =
            app.images.iter_mut().enumerate().map(|(i, h)| SkiaImage::new(format!("{i}.png")).width_request(40).height_request(40).assign(h)).collect();
        SkiaLayout::column().spacing(100).children(tiles)
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 100, 100, 1.0);
    host.settle();
    host
}

fn shown(host: &Headless<App>) -> Vec<bool> {
    host.ui.state.images.iter().map(|h| host.ui.tree.find::<SkiaImage>(*h).unwrap().image().is_some()).collect()
}

#[test]
fn pictures_arriving_together_go_out_over_frames_nearest_first() {
    // 400 x 400 pictures: 640 KB each, one fits the default 2 ms budget.
    let big = |_: &str| Some(quadrants(400, 400));
    assert_eq!(drawnui::image_upload_budget_ms(), 2.0);
    let mut host = host();
    // Delivered in the reverse order of their distance to the screen.
    let mut requests = host.ui.tree.images.take_requests();
    requests.reverse();
    for r in &requests {
        host.ui.image(r.id, decode(r, big));
    }
    let mut order = Vec::new();
    for _ in 0..8 {
        host.frame_after(16.0);
        let now = shown(&host);
        let new: Vec<usize> = (0..5).filter(|i| now[*i] && !order.contains(i)).collect();
        order.extend(new);
        if now.iter().all(|s| *s) {
            break;
        }
    }
    assert_eq!(order, [0, 1, 2, 3, 4], "one a frame, nearest to the screen first");

    // A picture already loaded is never delayed: a sixth control showing source 2 has it at once.
    let root = host.ui.tree.root().unwrap();
    let late = host.ui.tree.add_child(root, SkiaImage::new("2.png").width_request(40).height_request(40));
    host.frame_after(16.0);
    assert!(host.ui.tree.find::<SkiaImage>(late).unwrap().image().is_some());

    // Budget 0: all of them in the first frame.
    drawnui::set_image_upload_budget_ms(0.0);
    let mut host = self::host();
    for r in host.ui.tree.images.take_requests() {
        host.ui.image(r.id, decode(&r, big));
    }
    host.frame_after(16.0);
    assert_eq!(shown(&host), [true; 5]);
    drawnui::set_image_upload_budget_ms(2.0);
}
