//! An ImageComposite cache draws its changes into the surface it keeps. The bitmap it showed until
//! now goes before that draw, so the surface does not copy its pixels for it (Skia copy-on-write):
//! a raster surface would otherwise keep a second copy of itself for as long as it lives
//! (drawnui-cross 6cw), a GPU one copy its texture on every record.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    field: Handle<SkiaLayout>,
    brick: Handle<SkiaShape>,
}

#[test]
fn a_composite_record_draws_into_its_surface_without_copying_it() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaLayout::new()
            .width_request(300)
            .height_request(150)
            .use_cache(CacheType::ImageComposite)
            .assign(&mut app.field)
            .children((SkiaShape::new().width_request(40).height_request(20).left(10).top(10).background_color(Color::RED).assign(&mut app.brick),)),))
    });
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.settle();
    let (field, brick) = (host.ui.state.field, host.ui.state.brick);
    let pixels = |host: &Headless<App>| host.cache_image(field).and_then(|i| i.peek_pixels().map(|p| p.addr() as usize)).expect("a raster bitmap");
    let first = pixels(&host);
    for color in [Color::GREEN, Color::BLUE, Color::YELLOW] {
        let records = host.cache_records(field);
        host.ui.tree.cx().get_mut(brick).unwrap().set_background_color(color);
        host.frame_after(16.0);
        assert_eq!(host.cache_records(field), records + 1, "recorded again");
        assert_eq!(pixels(&host), first, "the record drew into the kept pixels, no copy");
    }
}
