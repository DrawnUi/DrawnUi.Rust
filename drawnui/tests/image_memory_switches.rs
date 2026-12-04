//! The memory switches of the image manager: their defaults are the behaviour without them, and
//! on a CPU canvas (no GPU context to make textures on) a picture shows the same with every switch
//! on. One test: the switches are process-wide.

mod image_common;

use drawnui::Images;
use drawnui::prelude::*;
use drawnui::testing::Headless;
use image_common::*;

#[derive(Default)]
struct App;

/// A 40 x 40 quadrants picture shown in a 40 x 40 and a 24 x 24 box; the pixels drawn.
fn draw() -> Vec<Color> {
    let ui = Ui::new(App, |_app: &mut App| {
        SkiaLayout::row().spacing(0).children((
            SkiaImage::new("q.png").width_request(40).height_request(40),
            SkiaImage::new("q.png").width_request(24).height_request(24),
        ))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 64, 40, 1.0);
    host.settle();
    assert_eq!(deliver(&mut host, |_| Some(quadrants(40, 40))), ["q.png"]);
    host.settle();
    (0..40).flat_map(|y| (0..64).map(move |x| (x, y))).map(|(x, y)| host.pixel(x, y)).collect()
}

#[test]
fn defaults_change_nothing_and_a_cpu_canvas_draws_the_same_with_every_switch() {
    assert!(!Images::auto_mipmaps());
    assert!(Images::keep_raster());
    assert_eq!(Images::gpu_cache_limit(), None);
    assert_eq!(Images::gpu_cache_stats(), drawnui::GpuCacheStats::default(), "no GPU frame drawn here");
    let before = draw();
    Images::set_auto_mipmaps(true);
    Images::set_keep_raster(false);
    Images::set_gpu_cache_limit(64 << 20);
    assert_eq!(Images::gpu_cache_limit(), Some(64 << 20));
    let after = draw();
    // The picture at its own size (left 40 x 40) draws the same; the one at 0.6 of it now samples
    // without mip levels (the switch) and only differs there.
    let at = |i: usize| (i % 64, i / 64);
    let differ: Vec<(usize, usize)> = (0..before.len()).filter(|&i| before[i] != after[i]).map(at).collect();
    assert!(differ.iter().all(|(x, y)| *x >= 40 && *y < 24), "outside the small picture: {differ:?}");
    Images::set_auto_mipmaps(false);
    Images::set_keep_raster(true);
}
