//! Image caches are drawn into surfaces rounded up to a step (GPU textures reused across sizes):
//! the screen and the cache's own bitmap are the same as with an exact surface.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    card: Handle<SkiaShape>,
}

fn host(cache: CacheType, rotation: f32) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaShape::new()
            .width_request(70.4)
            .height_request(45.3)
            .margin((13, 9, 0, 0))
            .rotation(rotation)
            .corner_radius(9)
            .stroke_width(2)
            .stroke_color(Color::WHITE)
            .background_color(Color::from_rgb(200, 60, 40))
            .use_cache(cache)
            .assign(&mut app.card)
            .children((SkiaLabel::new("Row 7").font_size(13).text_color(Color::YELLOW).margin(6),)),))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 160, 120, 1.0);
    host.settle();
    host
}

fn pixels(host: &mut Headless<App>) -> Vec<Color> {
    (0..120).flat_map(|y| (0..160).map(move |x| (x, y))).map(|(x, y)| host.pixel(x, y)).collect()
}

#[test]
fn a_stepped_cache_surface_draws_the_same_pixels() {
    for rotation in [0.0] {
        let mut image = host(CacheType::Image, rotation);
        let card = image.ui.state.card;
        let bitmap = image.cache_image(card).expect("an image cache");
        assert!(bitmap.width() < 96 && bitmap.height() < 64, "the cache's own bitmap keeps its size: {}x{}", bitmap.width(), bitmap.height());
        let cached = pixels(&mut image);
        let live = pixels(&mut host(CacheType::None, rotation));
        let off = cached.iter().zip(&live).filter(|(a, b)| a != b).count();
        assert!(off == 0, "rotation {rotation}: {off} pixels differ from the live drawing");
    }
}

