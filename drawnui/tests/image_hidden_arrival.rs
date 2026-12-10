//! A picture that arrives while its control or an ancestor is hidden shows once that is shown
//! again, under a picture-cached card, with frames drawn only while the UI asks for them.

mod image_common;

use drawnui::App as _;
use drawnui::prelude::*;
use drawnui::testing::Headless;
use image_common::{color, decode, numbered};

#[derive(Default)]
struct App {
    outer: Handle<SkiaLayout>,
    card: Handle<SkiaShape>,
    holder: Handle<SkiaLayout>,
    image: Handle<SkiaImage>,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaLayout::new().width_request(100).height_request(100).assign(&mut app.outer).children((
            SkiaShape::new().fill().background_color(Color::from_rgb(30, 30, 30)).use_cache(CacheType::Operations).assign(&mut app.card).children((
                SkiaLayer::new().fill().assign(&mut app.holder).children((SkiaImage::new("").fill().assign(&mut app.image),)),
            )),
        )),))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 200, 200, 1.0);
    host.settle();
    host
}

#[derive(Clone, Copy, Debug)]
enum Hide {
    Image,
    Holder,
    Card,
    Outer,
}

fn set_visible(host: &mut Headless<App>, which: Hide, on: bool) {
    let s = &host.ui.state;
    let (image, holder, card, outer) = (s.image, s.holder, s.card, s.outer);
    let mut cx = host.ui.tree.cx();
    match which {
        Hide::Image => cx.get_mut(image).unwrap().set_is_visible(on),
        Hide::Holder => cx.get_mut(holder).unwrap().set_is_visible(on),
        Hide::Card => cx.get_mut(card).unwrap().set_is_visible(on),
        Hide::Outer => cx.get_mut(outer).unwrap().set_is_visible(on),
    }
}

/// When the picture arrives relative to the show.
#[derive(Clone, Copy, Debug)]
enum When {
    /// Answered and settled while hidden, then shown.
    WhileHidden,
    /// Answered, then shown before any frame ran.
    SameFrame,
    /// Answered, one frame (handed over, marks flushed while hidden), then shown.
    AfterOneFrame,
}

#[test]
fn a_picture_that_arrived_while_hidden_shows_when_shown() {
    for which in [Hide::Image, Hide::Holder, Hide::Card, Hide::Outer] {
        for when in [When::WhileHidden, When::SameFrame, When::AfterOneFrame] {
            let mut host = host();
            let image = host.ui.state.image;
            host.ui.tree.cx().get_mut(image).unwrap().set_source("1.png".to_string());
            host.settle();
            let requests = host.ui.tree.images.take_requests();
            assert_eq!(requests.len(), 1, "{which:?} {when:?}: one request");
            set_visible(&mut host, which, false);
            host.settle();
            host.ui.image(requests[0].id, decode(&requests[0], numbered));
            match when {
                When::WhileHidden => host.settle(),
                When::SameFrame => {}
                When::AfterOneFrame => host.frame_after(16.0),
            }
            set_visible(&mut host, which, true);
            host.settle();
            assert_eq!(host.pixel(50, 50), color(1), "{which:?} hidden, picture {when:?}: the card does not show it");
        }
    }
}
