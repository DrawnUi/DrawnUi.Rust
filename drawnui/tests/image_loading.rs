//! The image manager through the headless host: one load per source, the in-flight limit and the
//! order of the queue, preloads, failures, source changes, handlers, and what an arriving bitmap
//! invalidates. The test plays the host: it takes the requests and answers with `App::asset`.

mod image_common;

use std::cell::Cell;
use std::rc::Rc;

use drawnui::App as _;
use drawnui::{Detached, ImageRequest};
use drawnui::prelude::*;
use drawnui::testing::Headless;
use image_common::*;

#[derive(Default)]
struct App {
    images: Vec<Handle<SkiaImage>>,
    shape: Handle<SkiaShape>,
    log: Vec<String>,
}

/// A row of 20 x 20 images, one per source, image `i` at x = 20 * i.
fn gallery(sources: &[&str], each: fn(Build<SkiaImage>) -> Build<SkiaImage>) -> Headless<App> {
    let sources: Vec<String> = sources.iter().map(|s| s.to_string()).collect();
    let ui = Ui::new(App::default(), move |app: &mut App| {
        app.images = vec![Handle::default(); sources.len()];
        let tiles: Vec<Build<SkiaImage>> = sources
            .iter()
            .zip(&mut app.images)
            .map(|(source, handle)| (SkiaImage::new(source.as_str()).width_request(20).height_request(20), handle))
            .map(|(image, handle)| each(image).assign(handle))
            .collect();
        SkiaLayout::row().spacing(0).children(tiles)
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 400, 100, 1.0);
    host.settle();
    host
}

fn plain(image: Build<SkiaImage>) -> Build<SkiaImage> {
    image
}

/// The pixel in the middle of image `i`.
fn shows(host: &mut Headless<App>, i: usize) -> Color {
    host.pixel(20 * i as i32 + 10, 10)
}

fn image(host: &Headless<App>, i: usize) -> &SkiaImage {
    host.ui.tree.find::<SkiaImage>(host.ui.state.images[i]).unwrap()
}

fn set_source(host: &mut Headless<App>, i: usize, source: &str) {
    host.ui.tree.get_mut(host.ui.state.images[i]).unwrap().set_source(source);
}

#[test]
fn the_same_source_in_many_controls_is_one_request_and_one_bitmap() {
    let mut host = gallery(&["7.png", "7.png", "7.png"], plain);
    assert_eq!(shows(&mut host, 0), Color::BLACK);
    assert!(image(&host, 0).is_loading());
    // A control added while the load is with the host waits for the same one.
    let root = host.ui.tree.root().unwrap();
    let late = host.ui.tree.add_child(root, SkiaImage::new("7.png").width_request(20).height_request(20));
    host.settle();

    assert_eq!(deliver(&mut host, numbered), ["7.png"]);
    host.settle();
    for i in 0..4 {
        assert_eq!(shows(&mut host, i), color(7), "image {i}");
    }
    assert!(!image(&host, 0).is_loading());
    // One decoded 8 x 8 bitmap, shared.
    assert_eq!(host.ui.tree.images.memory_bytes(), 8 * 8 * 4);
    let shared = |id: ControlId| host.ui.tree.find::<SkiaImage>(id).unwrap().image().unwrap().unique_id();
    assert_eq!(shared(late), shared(host.ui.state.images[0].into()));
    assert_eq!(Some(shared(late)), host.ui.tree.images.get("7.png").map(|image| image.unique_id()));
    assert!(host.ui.tree.images.take_requests().is_empty());

    // Cleared: the controls keep their bitmap, the next one to ask loads again.
    host.ui.tree.images.clear();
    assert_eq!(host.ui.tree.images.memory_bytes(), 0);
    host.ui.tree.add_child(root, SkiaImage::new("7.png").width_request(20).height_request(20));
    host.settle();
    assert_eq!(shows(&mut host, 0), color(7));
    assert_eq!(shows(&mut host, 4), Color::BLACK);
    assert_eq!(deliver(&mut host, numbered), ["7.png"]);
}

#[test]
fn five_loads_at_once_controls_before_preloads() {
    let mut host = gallery(&["0.png", "1.png", "2.png", "3.png", "4.png", "5.png", "6.png", "7.png"], plain);
    let mut with_host = host.ui.tree.images.take_requests();
    let sources = |requests: &[ImageRequest]| requests.iter().map(|r| r.source.clone()).collect::<Vec<_>>();
    assert_eq!(drawnui::Images::MAX_IN_FLIGHT, 5);
    assert_eq!(sources(&with_host), ["0.png", "1.png", "2.png", "3.png", "4.png"]);

    // Preloads wait behind what controls want; one a control asks for goes before the others.
    host.ui.tree.images.preload(["20.png", "21.png", "0.png"]);
    set_source(&mut host, 0, "21.png");
    host.settle();
    assert!(host.ui.tree.images.take_requests().is_empty());

    // Every answer frees one slot for the next in line.
    let mut order = Vec::new();
    while !with_host.is_empty() {
        let request = with_host.remove(0);
        host.ui.image(request.id, decode(&request, numbered));
        host.settle();
        let next = host.ui.tree.images.take_requests();
        assert!(next.len() <= 1);
        order.extend(sources(&next));
        with_host.extend(next);
    }
    assert_eq!(order, ["5.png", "6.png", "7.png", "21.png", "20.png"]);
    assert_eq!(shows(&mut host, 0), color(21));
    assert_eq!(shows(&mut host, 7), color(7));
    // Preloaded and loaded for a control that left it: both are in the cache.
    assert!(host.ui.tree.images.get("20.png").is_some() && host.ui.tree.images.get("0.png").is_some());
}

/// React's ImagesPage preload card: `PreloadImages(8 urls, Low)` awaited, the queue counts read
/// from the manager meanwhile.
#[test]
fn a_preload_handler_runs_once_every_source_arrived_or_failed() {
    let mut host = gallery(&["0.png"], plain);
    deliver_all(&mut host, numbered);
    let sources = ["10.png", "11.png", "12.png", "13.png", "14.png", "15.png", "bad.png", "10.png"];
    host.ui.tree.cx().preload_images_then(sources, |app: &mut App, cx| {
        let images = cx.images();
        app.log.push(format!("done, {} in flight, {} queued", images.in_flight(), images.queued()));
    });
    host.frame();
    let mut first = host.ui.tree.images.take_requests();
    assert_eq!((first.len(), host.ui.tree.images.in_flight(), host.ui.tree.images.queued()), (5, 5, 2));
    // Four of the five answered: the rest still loads, nothing runs.
    let last = first.pop().unwrap();
    for request in first {
        host.ui.image(request.id, decode(&request, numbered));
    }
    host.settle();
    assert!(host.ui.state.log.is_empty());
    host.ui.image(last.id, decode(&last, numbered));
    host.settle();
    assert!(host.ui.state.log.is_empty());
    // The last two, one of them a failure: over, once.
    deliver_all(&mut host, numbered);
    host.settle();
    assert_eq!(host.ui.state.log, ["done, 0 in flight, 0 queued"]);

    // Everything loaded already: the handler runs in the next frame.
    host.ui.tree.cx().preload_images_then(["10.png", "11.png"], |app: &mut App, _cx| app.log.push("cached".to_owned()));
    host.frame();
    assert!(host.ui.tree.images.take_requests().is_empty());
    assert_eq!(host.ui.state.log, ["done, 0 in flight, 0 queued", "cached"]);
}

#[test]
fn a_queued_load_nobody_waits_for_is_dropped() {
    let mut host = gallery(&["0.png", "1.png", "2.png", "3.png", "4.png", "5.png", "6.png"], plain);
    // "5.png" and "6.png" wait for a slot. Image 6 moves on before its load started.
    set_source(&mut host, 6, "9.png");
    host.settle();
    let answered = deliver_all(&mut host, numbered);
    assert_eq!(answered, ["0.png", "1.png", "2.png", "3.png", "4.png", "5.png", "9.png"]);
    assert_eq!(shows(&mut host, 6), color(9));
    assert!(host.ui.tree.images.get("6.png").is_none());
}

/// DrawnUI CancelLoading: a load the host has already, which no control waits for anymore (a
/// recycled cell moved on to another item), is dropped there; its slot goes at once to the next
/// source in line, and a late answer to it changes nothing.
#[test]
fn a_flying_load_nobody_waits_for_is_dropped_and_frees_its_slot() {
    let sources = |requests: &[ImageRequest]| requests.iter().map(|r| r.source.clone()).collect::<Vec<_>>();
    let mut host = gallery(&["0.png", "1.png", "2.png", "3.png", "4.png", "5.png", "6.png"], plain);
    let flying = host.ui.tree.images.take_requests();
    assert_eq!(sources(&flying), ["0.png", "1.png", "2.png", "3.png", "4.png"]);
    assert_eq!((host.ui.tree.images.in_flight(), host.ui.tree.images.queued()), (5, 2));
    // Image 1 shows another item while its load flies.
    set_source(&mut host, 1, "9.png");
    host.settle();
    let dropped = flying.iter().find(|r| r.source == "1.png").unwrap();
    assert_eq!(host.ui.tree.images.take_cancels(), [dropped.id], "the host is told to drop it");
    // Its slot went to the next one in line at once.
    let next = host.ui.tree.images.take_requests();
    assert_eq!(sources(&next), ["5.png"]);
    assert_eq!(host.ui.tree.images.in_flight(), 5);
    // A late answer to the dropped load is ignored: nothing cached, image 1 still waits for 9.png.
    host.ui.image(dropped.id, decode(dropped, numbered));
    host.settle();
    assert!(host.ui.tree.images.get("1.png").is_none());
    assert!(image(&host, 1).image().is_none());
    // The other loads answer.
    for request in flying.iter().filter(|r| r.id != dropped.id).chain(&next) {
        host.ui.image(request.id, decode(request, numbered));
    }
    host.settle();
    deliver_all(&mut host, numbered);
    // A control asking for it again later loads it again.
    set_source(&mut host, 1, "1.png");
    host.settle();
    let answered = deliver_all(&mut host, numbered);
    assert!(answered.contains(&"1.png".to_string()), "{answered:?}");
    assert_eq!(shows(&mut host, 1), color(1));
}

#[test]
fn a_new_source_clears_the_picture_at_once() {
    let mut host = gallery(&["1.png"], plain);
    deliver(&mut host, numbered);
    host.settle();
    assert_eq!(shows(&mut host, 0), color(1));

    set_source(&mut host, 0, "2.png");
    // The very next frame: nothing of the old picture. The host gets its requests after a frame.
    host.frame();
    let mut requests = host.ui.tree.images.take_requests();
    assert_eq!(shows(&mut host, 0), Color::BLACK);
    assert!(image(&host, 0).image().is_none() && image(&host, 0).is_loading());

    // It moves on again before "2.png" arrived: that load is dropped (DrawnUI CancelLoading), and
    // its late answer is neither shown nor cached.
    set_source(&mut host, 0, "3.png");
    host.frame();
    requests.extend(host.ui.tree.images.take_requests());
    assert_eq!(requests.iter().map(|r| r.source.as_str()).collect::<Vec<_>>(), ["2.png", "3.png"]);
    host.ui.image(requests[0].id, decode(&requests[0], numbered));
    host.settle();
    assert_eq!(shows(&mut host, 0), Color::BLACK);
    assert!(host.ui.tree.images.get("2.png").is_none());
    host.ui.image(requests[1].id, decode(&requests[1], numbered));
    host.settle();
    assert_eq!(shows(&mut host, 0), color(3));

    // Back to a loaded one: there in the next frame, nothing asked from the host.
    set_source(&mut host, 0, "1.png");
    host.frame();
    assert_eq!(shows(&mut host, 0), color(1));
    // No source: no picture.
    set_source(&mut host, 0, "");
    host.frame();
    assert_eq!(shows(&mut host, 0), Color::BLACK);
    assert!(!image(&host, 0).is_loading());
    assert!(host.ui.tree.images.take_requests().is_empty());
}

#[test]
fn a_failed_load_is_reported_once_and_tried_again_only_when_asked() {
    fn logged(image: Build<SkiaImage>) -> Build<SkiaImage> {
        // No timed retries here (`retry_loading` has its own tests).
        image
            .retry_loading(0)
            .on_success(|_me, app: &mut App, _cx, source| app.log.push(format!("ok {source}")))
            .on_error(|_me, app: &mut App, _cx, source| app.log.push(format!("error {source}")))
    }
    let mut host = gallery(&["missing.png", "missing.png", "not-an-image.png"], logged);
    // The host could not read one; the other is not a picture.
    let answer = |source: &str| (source == "not-an-image.png").then(|| b"plain text".to_vec());
    assert_eq!(deliver(&mut host, answer), ["missing.png", "not-an-image.png"]);
    host.settle();
    assert_eq!(host.ui.state.log, ["error missing.png", "error missing.png", "error not-an-image.png"]);
    assert!(image(&host, 0).has_error() && !image(&host, 0).is_loading());
    assert_eq!(shows(&mut host, 0), Color::BLACK);

    // Frames go by: nobody asks again.
    for _ in 0..5 {
        host.frame_after(16.0);
    }
    assert!(host.ui.tree.images.take_requests().is_empty());
    assert_eq!(host.ui.state.log.len(), 3);

    // Setting the source again is a new try (upstream: a failure is not cached).
    set_source(&mut host, 0, "1.png");
    host.settle();
    // The host has the request when the control moves on.
    let mut requests = host.ui.tree.images.take_requests();
    set_source(&mut host, 0, "missing.png");
    host.settle();
    requests.extend(host.ui.tree.images.take_requests());
    assert_eq!(requests.iter().map(|r| r.source.as_str()).collect::<Vec<_>>(), ["1.png", "missing.png"]);
    for request in &requests {
        host.ui.image(request.id, decode(request, numbered));
    }
    host.settle();
    assert_eq!(host.ui.state.log[3..], ["error missing.png"]);
    // "1.png" was dropped when the control moved on: its answer ran no handler and was not
    // cached; shown again, it loads again and reports.
    set_source(&mut host, 0, "1.png");
    host.settle();
    deliver_all(&mut host, numbered);
    host.settle();
    assert_eq!(host.ui.state.log[4..], ["ok 1.png"]);
    assert!(!image(&host, 0).has_error());
    assert_eq!(shows(&mut host, 0), color(1));
}

#[test]
fn the_success_handler_runs_before_the_first_paint() {
    // The upstream fade-in recipe starts here: the handler hides the image before it ever shows.
    fn hidden(image: Build<SkiaImage>) -> Build<SkiaImage> {
        image.on_success(|me, app: &mut App, cx, source| {
            app.log.push(source.to_owned());
            cx.any_mut(me).unwrap().set_opacity(0.0);
        })
    }
    let mut host = gallery(&["1.png"], hidden);
    deliver(&mut host, numbered);
    host.frame();
    assert_eq!(host.ui.state.log, ["1.png"]);
    assert_eq!(shows(&mut host, 0), Color::BLACK);

    // The same for a bitmap that is cached when the source is set.
    host.ui.tree.images.preload(["2.png"]);
    deliver(&mut host, numbered);
    host.ui.tree.any_mut(host.ui.state.images[0]).unwrap().set_opacity(1.0);
    host.settle();
    assert_eq!(shows(&mut host, 0), color(1));
    set_source(&mut host, 0, "2.png");
    host.frame();
    assert_eq!(host.ui.state.log, ["1.png", "2.png"]);
    assert_eq!(shows(&mut host, 0), Color::BLACK);
}

// ---------------------------------------------------------------- invalidation

/// A layout that counts its measures.
struct Counting {
    layout: SkiaLayout,
    measures: Rc<Cell<u32>>,
}
impl Container for Counting {}
impl Control for Counting {
    fn inner(&self) -> Option<&dyn Control> {
        Some(&self.layout)
    }
    fn inner_mut(&mut self) -> Option<&mut dyn Control> {
        Some(&mut self.layout)
    }
    fn measure(&mut self, cx: &mut LayoutCx, width: f32, height: f32) -> Size {
        self.measures.set(self.measures.get() + 1);
        self.layout.measure(cx, width, height)
    }
}

/// A counting layout with one image (cached) and a cached shape beside it.
fn counted(sized: bool) -> (Headless<App>, Rc<Cell<u32>>) {
    let measures = Rc::new(Cell::new(0));
    let counter = measures.clone();
    let ui = Ui::new(App::default(), move |app: &mut App| {
        app.images = vec![Handle::default()];
        let image = SkiaImage::new("1.png").aspect(TransformAspect::None).use_cache(CacheType::Image);
        let image = if sized { image.width_request(20).height_request(20) } else { image };
        Build::new(Counting { layout: SkiaLayout::default(), measures: counter }).fill().children((
            image.assign(&mut app.images[0]),
            SkiaShape::new()
                .margin((100, 0, 0, 0))
                .width_request(20)
                .height_request(20)
                .background_color(Color::WHITE)
                .use_cache(CacheType::Image)
                .assign(&mut app.shape),
        ))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 400, 100, 1.0);
    host.settle();
    (host, measures)
}

#[test]
fn nothing_happens_while_waiting_and_an_arrival_draws_once() {
    let (mut host, measures) = counted(true);
    let (image, shape) = (host.ui.state.images[0], host.ui.state.shape);
    let requests = host.ui.tree.images.take_requests();
    assert_eq!(requests.len(), 1);

    // Waiting for the host asks for no frame, and a frame somebody else asked for does nothing here.
    assert!(!host.ui.needs_frame());
    let before = (measures.get(), host.cache_records(image), host.cache_records(shape));
    for _ in 0..3 {
        host.frame_after(16.0);
        assert!(!host.ui.needs_frame());
    }
    assert_eq!((measures.get(), host.cache_records(image), host.cache_records(shape)), before);

    // The bitmap arrives: a frame is due, the image's cache is recorded once, no layout, nothing else redrawn.
    host.ui.image(requests[0].id, decode(&requests[0], numbered));
    assert!(host.ui.needs_frame());
    host.frame_after(16.0);
    let after = (before.0, before.1 + 1, before.2);
    assert_eq!((measures.get(), host.cache_records(image), host.cache_records(shape)), after);
    assert_eq!(host.pixel(10, 10), color(1));
    assert_eq!(host.pixel(110, 10), Color::WHITE);
    host.settle();
    let after = (before.0, before.1 + 1, before.2);
    assert_eq!((measures.get(), host.cache_records(image), host.cache_records(shape)), after);
}

#[test]
fn an_auto_sized_image_is_measured_again_when_its_bitmap_arrives() {
    let (mut host, measures) = counted(false);
    let image = host.ui.state.images[0];
    // Nothing loaded: the offered box.
    assert_eq!(host.rect(image).size(), Size::new(400.0, 100.0));
    let before = measures.get();
    deliver(&mut host, numbered);
    assert!(host.ui.needs_frame());
    host.settle();
    assert_eq!(measures.get(), before + 1);
    // Aspect None: the 8 x 8 bitmap as it is.
    assert_eq!(host.rect(image).size(), Size::new(8.0, 8.0));
    assert_eq!(host.pixel(4, 4), color(1));
    assert_eq!(host.pixel(12, 4), Color::BLACK);
}

// ---------------------------------------------------------------- first draw

/// Measures its child and never places it: what a list does with a row it only measures.
struct MeasureOnly;
impl Container for MeasureOnly {}
impl Control for MeasureOnly {
    fn measure(&mut self, cx: &mut LayoutCx, width: f32, height: f32) -> Size {
        let child = cx.child(0);
        cx.measure_child(child, width, height)
    }
    fn arrange(&mut self, _cx: &mut LayoutCx) {}
    fn paint(&self, _cx: &mut PaintCx) {}
}

#[test]
fn load_source_on_first_draw_waits_until_the_control_is_placed() {
    let requests = |on_first_draw: bool, placed: bool| {
        let ui = Ui::new((), move |_: &mut ()| {
            let image = SkiaImage::new("1.png").width_request(20).height_request(20);
            let image = image.load_source_on_first_draw(on_first_draw);
            let parent: Detached = if placed {
                SkiaLayout::new().children((image,)).into()
            } else {
                Build::new(MeasureOnly).children((image,)).into()
            };
            parent
        });
        let mut host = Headless::new(ui.background(Color::BLACK), 100, 100, 1.0);
        host.settle();
        let asked = deliver(&mut host, numbered).len();
        host.settle();
        (asked, host.pixel(10, 10))
    };
    // Measured only: the default loads, `load_source_on_first_draw` does not.
    assert_eq!(requests(false, false), (1, Color::BLACK));
    assert_eq!(requests(true, false), (0, Color::BLACK));
    // Placed: both load and show.
    assert_eq!(requests(false, true), (1, color(1)));
    assert_eq!(requests(true, true), (1, color(1)));
}

#[test]
fn a_cached_bitmap_found_on_first_draw_sizes_an_auto_image_on_the_next_frame() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        app.images = vec![Handle::default()];
        SkiaLayout::new().fill().children((SkiaImage::new("")
            .aspect(TransformAspect::None)
            .load_source_on_first_draw(true)
            .assign(&mut app.images[0]),))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 100, 100, 1.0);
    host.ui.tree.images.preload(["1.png"]);
    host.settle();
    deliver(&mut host, numbered);
    set_source(&mut host, 0, "1.png");
    host.settle();
    assert_eq!(host.rect(host.ui.state.images[0]).size(), Size::new(8.0, 8.0));
    assert_eq!(host.pixel(4, 4), color(1));
    assert!(host.ui.tree.images.take_requests().is_empty());
}

/// A source set from an image handler (a preload's `done`, an `on_success`) shows in the frame the
/// handler runs: the picture never goes empty between the old bitmap and the new one.
#[test]
fn a_source_set_from_a_preload_handler_shows_in_the_same_frame() {
    let mut host = gallery(&["1.png"], plain);
    deliver_all(&mut host, numbered);
    host.settle();
    assert_eq!(shows(&mut host, 0), color(1));
    let first = host.ui.state.images[0];
    host.ui.tree.cx().preload_images_then(["2.png"], move |_: &mut App, cx| {
        if let Some(mut image) = cx.get_mut(first) {
            image.set_source("2.png");
        }
    });
    host.frame();
    // The bitmap arrives; the handler runs in the next frame, and that frame draws it.
    for request in host.ui.tree.images.take_requests() {
        host.ui.image(request.id, decode(&request, numbered));
    }
    for step in 0..4 {
        host.frame();
        let shown = shows(&mut host, 0);
        assert!(shown == color(1) || shown == color(2), "frame {step}: {shown:?}");
    }
    assert_eq!(shows(&mut host, 0), color(2));
}

/// More preloads than slots, then a control asks for the last one still waiting: it takes the next
/// free slot, not the place of a preload (upstream SharedImageLoads: a joining request raises the
/// shared load's priority). The same for a SkiaGif's frames.
#[test]
fn a_waiting_preload_a_control_asks_for_takes_the_next_free_slot() {
    #[derive(Default)]
    struct Two {
        image: Handle<SkiaImage>,
        gif: Handle<SkiaGif>,
    }
    let ui = Ui::new(Two::default(), |app: &mut Two| {
        SkiaLayout::row().children((
            SkiaImage::new("").width_request(20).height_request(20).assign(&mut app.image),
            SkiaGif::new("").width_request(20).height_request(20).assign(&mut app.gif),
        ))
    });
    let mut host = Headless::new(ui.background(Color::BLACK), 100, 50, 1.0);
    host.settle();
    let preloads: Vec<String> = (0..9).map(|i| format!("{i}.png")).collect();
    host.ui.tree.images.preload(&preloads);
    host.settle();
    let mut with_host = host.ui.tree.images.take_requests();
    assert_eq!(with_host.len(), drawnui::Images::MAX_IN_FLIGHT);

    // 5..=8 wait. The image asks for the last, the gif for the one before it.
    host.ui.tree.get_mut(host.ui.state.image).unwrap().set_source("8.png");
    host.ui.tree.get_mut(host.ui.state.gif).unwrap().set_source("7.png");
    host.settle();
    assert!(host.ui.tree.images.take_requests().is_empty(), "no slot is free yet");

    let mut order = Vec::new();
    for _ in 0..2 {
        let request = with_host.remove(0);
        host.ui.image(request.id, decode(&request, numbered));
        host.settle();
        let next = host.ui.tree.images.take_requests();
        order.extend(next.iter().map(|r| r.source.clone()));
        with_host.extend(next);
    }
    assert_eq!(order, ["8.png", "7.png"], "the controls' sources go before the preloads queued earlier");
}

#[test]
fn failed_images_load_again_when_the_network_is_back() {
    // Even with no timed retries.
    let mut host = gallery(&["1.png", "2.png"], |image| image.retry_loading(0));
    // Both loads fail (the network is down).
    assert_eq!(deliver(&mut host, |_| None), ["1.png", "2.png"]);
    host.settle();
    assert!(image(&host, 0).has_error() && image(&host, 1).has_error());
    // The browser's `online` event (DrawnUi.Net CanReload): both ask again and show.
    host.ui.network_restored();
    host.settle();
    deliver_all(&mut host, numbered);
    host.settle();
    assert!(!image(&host, 0).has_error() && !image(&host, 1).has_error());
    assert_eq!((shows(&mut host, 0), shows(&mut host, 1)), (color(1), color(2)));
}

/// One image of `source` with `retry_loading(n)` whose loads keep failing: the times (ms) of
/// every request over two minutes.
fn retry_times(n: i32) -> Vec<f64> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        app.images = vec![Handle::default()];
        SkiaLayout::row().children((SkiaImage::new("down.png").retry_loading(n).width_request(20).height_request(20).assign(&mut app.images[0]),))
    });
    let mut host = Headless::new(ui, 100, 100, 1.0);
    host.frame();
    let mut times = Vec::new();
    for _ in 0..1200 {
        for _ in deliver(&mut host, |_| None) {
            times.push(host.time_ms());
        }
        host.frame_after(100.0);
    }
    let start = times[0];
    times.iter().map(|t| ((t - start) / 100.0).round() * 100.0).collect()
}

#[test]
fn retry_loading_counts_and_backoff() {
    assert_eq!(retry_times(0), [0.0]);
    assert_eq!(retry_times(1), [0.0, 1000.0], "the default: one retry after 1 s");
    // Waits 1 s, 4 s, 15 s, then 15 s, each counted from the failure.
    assert_eq!(retry_times(4), [0.0, 1000.0, 5000.0, 20000.0, 35000.0]);
    let forever = retry_times(-1);
    assert!(forever.len() > 8 && forever.windows(2).skip(3).all(|w| (w[1] - w[0] - 15000.0).abs() < 1.0), "{forever:?}");
}

#[test]
fn a_source_change_cancels_the_retry() {
    let mut host = gallery(&["down.png"], plain);
    assert_eq!(deliver(&mut host, |_| None), ["down.png"]);
    host.frame_after(100.0);
    // A recycled cell gets new data before the retry is due.
    set_source(&mut host, 0, "1.png");
    host.frame();
    assert_eq!(deliver(&mut host, numbered), ["1.png"]);
    for _ in 0..30 {
        host.frame_after(100.0);
        assert!(host.ui.tree.images.take_requests().is_empty(), "no retry of the old source");
    }
    assert_eq!(shows(&mut host, 0), color(1));
}

#[test]
fn controls_of_one_source_share_one_retry() {
    let mut host = gallery(&["down.png"; 10], plain);
    assert_eq!(deliver(&mut host, |_| None), ["down.png"]);
    host.frame_after(1100.0);
    host.frame();
    // One request for the ten controls, and they all show it.
    assert_eq!(deliver(&mut host, numbered_down), ["down.png"]);
    host.settle();
    for i in 0..10 {
        assert_eq!(shows(&mut host, i), color(7));
    }
}

fn numbered_down(source: &str) -> Option<Vec<u8>> {
    if source == "down.png" { numbered("7.png") } else { numbered(source) }
}

#[test]
fn a_recycled_list_swapped_fast_never_shows_a_wrong_picture() {
    let sources: Vec<String> = (0..8).map(|i| format!("down{i}.png")).collect();
    let refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    let mut host = gallery(&refs, |image| image.retry_loading(-1));
    // Every load fails, retries pile up; the cells are rebound to new data again and again.
    for round in 1..=20usize {
        deliver(&mut host, |s| if s.starts_with("down") { None } else { numbered(s) });
        for i in 0..8 {
            let n = round * 10 + i;
            // Odd rounds bind sources that fail, even ones sources that load.
            let source = if round % 2 == 1 { format!("down{n}.png") } else { format!("{n}.png") };
            set_source(&mut host, i, &source);
        }
        host.frame_after(700.0);
    }
    // Last round bound working sources: each cell shows its own picture, none is stuck.
    deliver_all(&mut host, numbered);
    host.frame_after(16.0);
    for i in 0..8 {
        assert!(!image(&host, i).has_error());
        assert_eq!(shows(&mut host, i), color(200 + i));
    }
    // The dropped failing sources left no timers behind.
    for _ in 0..40 {
        host.frame_after(500.0);
        assert!(host.ui.tree.images.take_requests().is_empty());
    }
}

#[test]
fn recycled_failing_cells_leave_no_growing_lists() {
    let sources: Vec<String> = (0..8).map(|i| format!("down{i}.png")).collect();
    let refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    let mut host = gallery(&refs, |image| image.retry_loading(-1));
    for round in 1..=200usize {
        deliver(&mut host, |_| None);
        for i in 0..8 {
            set_source(&mut host, i, &format!("down{}.png", round * 10 + i));
        }
        host.frame_after(300.0);
    }
    deliver(&mut host, |_| None);
    host.frame();
    let (failed, retrying) = host.ui.tree.images.failed_and_retrying();
    assert!(failed <= 8 && retrying <= 8, "failed {failed}, retrying {retrying}");
}

#[test]
fn a_control_that_fails_again_is_listed_once() {
    let mut host = gallery(&["down.png"], |image| image.retry_loading(-1));
    for _ in 0..10 {
        deliver(&mut host, |_| None);
        host.frame_after(16000.0);
    }
    // Right after the last failure: once in each list.
    assert_eq!(deliver(&mut host, |_| None), ["down.png"]);
    assert_eq!(host.ui.tree.images.failed_and_retrying(), (1, 1));
}

/// A small deterministic random source (xorshift), so a failing run can be replayed.
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[test]
fn random_rebinds_while_loads_fail_and_recover_never_show_a_wrong_picture() {
    for seed in 1..=20u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let first: Vec<String> = (0..12).map(|i| format!("{}.png", i % 6 + 1)).collect();
        let refs: Vec<&str> = first.iter().map(String::as_str).collect();
        let mut host = gallery(&refs, |image| image.retry_loading(-1));
        let mut flying: Vec<drawnui::ImageRequest> = Vec::new();
        let mut current: Vec<usize> = (0..12).map(|i| i % 6 + 1).collect();
        for _ in 0..400 {
            // The network goes down and up again.
            let down = rng.next(3) == 0;
            flying.extend(host.ui.tree.images.take_requests());
            // Random latency: a random part of the loads in flight is answered now.
            let mut keep = Vec::new();
            for request in flying.drain(..) {
                if rng.next(3) == 0 {
                    let answer = if down { None } else { decode(&request, numbered) };
                    host.ui.image(request.id, answer);
                } else {
                    keep.push(request);
                }
            }
            flying = keep;
            // Random rebinds of recycled cells, often back to a source that is retrying.
            if rng.next(2) == 0 {
                let cell = rng.next(12) as usize;
                let n = rng.next(6) as usize + 1;
                current[cell] = n;
                set_source(&mut host, cell, &format!("{n}.png"));
            }
            host.frame_after(rng.next(600) as f64);
        }
        // Every cell shows its current source's picture or nothing, never another one.
        for (i, n) in current.iter().enumerate() {
            let shown = shows(&mut host, i);
            assert!(shown == color(*n) || shown == Color::BLACK, "seed {seed} cell {i}: shows {shown:?}, source {n}.png");
            if let Some(source) = image(&host, i).p.source.strip_suffix(".png") {
                assert_eq!(source, n.to_string());
            }
        }
        // The network is back for good: answer everything, wait out the retries; all show.
        for request in flying.drain(..) {
            host.ui.image(request.id, decode(&request, numbered));
        }
        for _ in 0..60 {
            deliver(&mut host, numbered);
            host.frame_after(500.0);
        }
        for (i, n) in current.iter().enumerate() {
            assert_eq!(shows(&mut host, i), color(*n), "seed {seed} cell {i} after recovery");
        }
    }
}

#[test]
fn a_removed_image_asks_for_nothing_after() {
    let mut host = gallery(&["down.png", "1.png"], |image| image.retry_loading(-1));
    assert_eq!(deliver(&mut host, |s| if s == "down.png" { None } else { numbered(s) }), ["down.png", "1.png"]);
    host.frame_after(100.0);
    let gone = host.ui.state.images[0];
    host.ui.tree.remove(gone);
    host.frame();
    for _ in 0..200 {
        host.frame_after(1000.0);
        assert!(host.ui.tree.images.take_requests().is_empty(), "a request after the control was removed");
    }
    assert_eq!(host.ui.tree.images.failed_and_retrying(), (0, 0));
}

/// A control waiting for its retry takes the picture as soon as another control loads the same
/// source, without waiting for its own timer.
#[test]
fn a_retrying_control_takes_the_picture_another_control_loaded() {
    let mut host = gallery(&["down.png", "1.png"], |image| image.retry_loading(-1));
    assert_eq!(deliver(&mut host, |s| if s == "down.png" { None } else { numbered(s) }), ["down.png", "1.png"]);
    host.frame_after(100.0);
    // A recycled cell shows the same source while A's retry waits (due at 1 s).
    set_source(&mut host, 1, "down.png");
    host.frame();
    assert_eq!(deliver(&mut host, numbered_down), ["down.png"]);
    host.frame_after(16.0);
    host.frame_after(16.0);
    assert_eq!(shows(&mut host, 1), color(7));
    assert_eq!(shows(&mut host, 0), color(7), "the retrying control still waits for its timer");
    // Nothing more is asked for, and nothing is left listed.
    for _ in 0..30 {
        host.frame_after(500.0);
        assert!(host.ui.tree.images.take_requests().is_empty());
    }
    assert_eq!(host.ui.tree.images.failed_and_retrying(), (0, 0));
}

/// A Retry button: after a failed load, setting the same source again asks again, with or without
/// "" in between in the same handler. A source that is loading or loaded is not asked twice.
#[test]
fn a_failed_source_set_again_is_asked_again() {
    // No timed retries: only the app asks again.
    let mut host = gallery(&["missing.png"], |image| image.retry_loading(0));
    assert_eq!(deliver(&mut host, |_| None), ["missing.png"]);
    host.settle();
    assert!(image(&host, 0).has_error());
    // "" then the same address, in one go.
    set_source(&mut host, 0, "");
    set_source(&mut host, 0, "missing.png");
    host.settle();
    assert_eq!(deliver(&mut host, |_| None), ["missing.png"], "asked again after empty + same");
    host.settle();
    assert!(image(&host, 0).has_error());
    // The same address alone.
    set_source(&mut host, 0, "missing.png");
    host.settle();
    assert_eq!(deliver(&mut host, |_| Some(solid(Color::RED))), ["missing.png"], "asked again, same address");
    host.settle();
    assert!(!image(&host, 0).has_error());
    // Loaded: set again, nothing is asked.
    set_source(&mut host, 0, "missing.png");
    host.settle();
    assert!(host.ui.tree.images.take_requests().is_empty());
}
