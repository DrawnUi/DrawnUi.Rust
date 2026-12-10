//! A recycled list binds the rows a screen ahead in the way it scrolls (Glide ListPreloader, Coil
//! prefetch, DrawnUI CellPreparationService), so their pictures are asked for before they show;
//! `visible_items` still reports only the rows in view.

use drawnui::App as _;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    list: Handle<SkiaLayout>,
}

fn cell() -> (Build<SkiaImage>, Handle<SkiaImage>) {
    let mut h = Handle::default();
    (SkiaImage::new("").fill_x().height_request(100).assign(&mut h), h)
}

fn bind(h: &Handle<SkiaImage>, _app: &App, index: usize, cx: &mut Cx) {
    if let Some(mut image) = cx.get_mut(*h) {
        image.set_source(format!("{index}.png"));
    }
}

#[test]
fn rows_a_screen_ahead_ask_for_their_pictures_before_they_show() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaLayout::column().split(2).spacing(0).fill_x().recycling_template(RecyclingTemplate::Enabled).assign(&mut app.list).items(|_| 200, cell, bind),
        )
    });
    // 4 rows of 2 on screen (400 points).
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    let scroll = host.ui.state.scroll;
    // Scrolled down a little: the content moves up, so the rows below are ahead.
    host.ui.tree.cx().set_viewport_offset_y(scroll, -150.0);
    host.settle();
    // Every picture asked for (5 at a time: each is answered, the next ones go out).
    let mut asked: Vec<usize> = Vec::new();
    for _ in 0..20 {
        let requests = host.ui.tree.images.take_requests();
        if requests.is_empty() {
            break;
        }
        for r in requests {
            asked.extend(r.source.trim_end_matches(".png").parse::<usize>().ok());
            host.ui.image(r.id, None);
        }
        host.frame_after(16.0);
    }
    let (first, last) = host.ui.tree.find::<SkiaLayout>(host.ui.state.list).unwrap().visible_items().unwrap();
    assert!(last <= 11, "in view: items {first}..={last}");
    assert!(asked.iter().any(|i| *i > last + 4), "pictures of the next screen are asked for: {asked:?}");
}
