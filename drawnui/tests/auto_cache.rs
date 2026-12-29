//! AutoCache (DrawnUI SkiaScroll / SkiaDrawer AutoCache, on by default): a scroll draws with
//! Operations while its content rests and with the app's `use_cache` while it scrolls; a drawer
//! the other way round. Off, the app's type comes back. A picture of a resting scroll records again
//! when something inside it changes, so it never shows stale content.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    label: Handle<SkiaLabel>,
    text: String,
    rows: usize,
    auto: bool,
}

type Host = Headless<App>;

/// A 200 x 400 point scroll (scale 1) over 2000 points of rows, the app's cache `Image`.
fn scene(auto: bool) -> Host {
    let ui = Ui::new(App { text: "one".into(), rows: 20, auto, ..App::default() }, |app: &mut App| {
        SkiaScroll::new()
            .fill()
            .use_cache(CacheType::Image)
            .auto_cache(app.auto)
            .assign(&mut app.scroll)
            .observe(|me, app: &App| me.set_auto_cache(app.auto))
            .content(
                SkiaLayout::column()
                    .fill_x()
                    .spacing(0)
                    .children((
                        SkiaLabel::new("")
                            .font_size(20)
                            .font_family("FontText")
                            .text_color(Color::WHITE)
                            .assign(&mut app.label)
                            .observe(|me, app: &App| me.set_text(app.text.clone())),
                        SkiaLayout::column().fill_x().spacing(0).items(
                            |app: &App| app.rows,
                            || {
                                let mut cell = Handle::default();
                                (SkiaShape::new().fill_x().height_request(100).background_color(Color::from_rgb(60, 60, 60)).assign(&mut cell), cell)
                            },
                            |_: &Handle<SkiaShape>, _: &App, _, _| {},
                        ),
                    )),
            )
    })
    .font_bytes("FontText", FONT)
    .background(Color::BLACK);
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    host
}

/// Light pixels in the label's row right of the short text: the longer text reaches there.
fn lit(host: &mut Host) -> usize {
    let mut n = 0;
    for y in (4..24).step_by(2) {
        for x in (60..190).step_by(2) {
            if host.pixel(x, y).r() > 128 {
                n += 1;
            }
        }
    }
    n
}

fn cache(host: &Host) -> CacheType {
    host.ui.tree.base(host.ui.state.scroll).unwrap().cache_type()
}

#[test]
fn a_scroll_draws_a_picture_at_rest_and_the_apps_cache_while_it_scrolls() {
    let mut host = scene(true);
    assert_eq!(cache(&host), CacheType::Operations, "at rest");
    host.pan((100.0, 300.0), (100.0, 100.0), 200.0, 10);
    assert_eq!(cache(&host), CacheType::Image, "while the finger moves it");
    host.settle();
    assert_eq!(cache(&host), CacheType::Operations, "resting again");
}

#[test]
fn switched_off_the_scroll_gives_back_the_apps_cache() {
    let mut host = scene(true);
    assert_eq!(cache(&host), CacheType::Operations);
    host.ui.state.auto = false;
    host.ui.state_changed();
    host.frame_after(16.0);
    assert_eq!(cache(&host), CacheType::Image, "off after the content was set");
    let host = scene(false);
    assert_eq!(cache(&host), CacheType::Image, "off from the start");
}

#[test]
fn a_type_the_app_sets_at_rest_is_the_one_given_back() {
    let mut host = scene(true);
    let scroll = host.ui.state.scroll;
    host.ui.tree.cx().get_mut(scroll).unwrap().set_use_cache(CacheType::None);
    host.frame_after(16.0);
    assert_eq!(cache(&host), CacheType::Operations, "still a picture at rest");
    host.pan((100.0, 300.0), (100.0, 100.0), 200.0, 10);
    assert_eq!(cache(&host), CacheType::None, "the app's new type while scrolling");
}

#[test]
fn the_picture_follows_changes_inside_the_resting_scroll() {
    let mut host = scene(true);
    let scroll = host.ui.state.scroll;
    let records = host.cache_records(scroll);
    let before = lit(&mut host);
    host.ui.state.text = "a much longer text".into();
    host.ui.state_changed();
    host.settle();
    assert!(host.cache_records(scroll) > records, "a changed label records the picture again");
    assert!(lit(&mut host) > before, "and the screen shows it");

    let records = host.cache_records(scroll);
    host.ui.state.rows = 25;
    host.ui.state_changed();
    host.settle();
    assert!(host.cache_records(scroll) > records, "added rows record it again");
}

#[test]
fn a_child_changing_every_frame_records_the_picture_every_frame() {
    let mut host = scene(true);
    let scroll = host.ui.state.scroll;
    let records = host.cache_records(scroll);
    for i in 0..10 {
        host.ui.state.text = format!("frame {i}");
        host.ui.state_changed();
        host.frame_after(16.0);
    }
    assert_eq!(host.cache_records(scroll) - records, 10, "one record per frame, the child stays live");
}

#[test]
fn a_scroll_moved_by_its_offset_every_frame_records_every_frame() {
    // As DrawnUI: code that moves the offset every frame (no scroll_by) leaves it at rest, so the
    // picture is recorded each frame; such apps switch auto_cache off.
    let mut host = scene(true);
    let scroll = host.ui.state.scroll;
    let records = host.cache_records(scroll);
    for i in 1..=10 {
        host.ui.tree.cx().set_viewport_offset_y(scroll, -(i as f32) * 10.0);
        host.frame_after(16.0);
    }
    let per_frame = host.cache_records(scroll) - records;
    assert_eq!(cache(&host), CacheType::Operations);
    assert_eq!(per_frame, 10, "recorded on each frame the offset moved");
}

#[derive(Default)]
struct DrawerApp {
    drawer: Handle<SkiaDrawer>,
    open: bool,
}

#[test]
fn a_drawer_draws_a_picture_while_it_moves_and_the_apps_cache_at_rest() {
    let ui = Ui::new(DrawerApp::default(), |app: &mut DrawerApp| {
        SkiaLayout::new().fill().children(
            SkiaDrawer::new()
                .width_request(150)
                .fill_y()
                .direction(DrawerDirection::FromLeft)
                .use_cache(CacheType::Image)
                .assign(&mut app.drawer)
                .observe(|me, app: &DrawerApp| me.set_is_open(app.open))
                .children(SkiaShape::new().fill().background_color(Color::RED)),
        )
    })
    .background(Color::BLACK);
    let mut host = Headless::new(ui, 300, 300, 1.0);
    host.settle();
    let cache = |host: &Headless<DrawerApp>| host.ui.tree.base(host.ui.state.drawer).unwrap().cache_type();
    assert_eq!(cache(&host), CacheType::Operations, "as DrawnUI: a picture until the first transition ends");
    host.ui.state.open = true;
    host.ui.state_changed();
    host.frame_after(16.0);
    host.frame_after(16.0);
    assert!(host.ui.tree.find::<SkiaDrawer>(host.ui.state.drawer).unwrap().in_transition());
    assert_eq!(cache(&host), CacheType::Operations, "moving");
    host.settle();
    assert_eq!(cache(&host), CacheType::Image, "at rest");
}

#[test]
fn the_apps_use_cache_is_never_written() {
    let mut host = scene(true);
    let scroll = host.ui.state.scroll;
    let app_type = |host: &Host| host.ui.tree.base(host.ui.state.scroll).unwrap().p.use_cache;
    assert_eq!((cache(&host), app_type(&host)), (CacheType::Operations, CacheType::Image));
    host.pan((100.0, 300.0), (100.0, 100.0), 200.0, 10);
    host.settle();
    assert_eq!(app_type(&host), CacheType::Image);
    let _ = scroll;
}
