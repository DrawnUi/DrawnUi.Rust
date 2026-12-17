//! The browser tab's title follows the screen: "page - app" as the pre-rendered page has it.

use drawnui::App as _;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App;

fn host(home_title: Option<&'static str>) -> Headless<App> {
    let ui = Ui::new(App, move |_: &mut App| {
        let mut meta = vec![("pong", PageMeta::default().title("Pong game"))];
        if let Some(t) = home_title {
            meta.push(("", PageMeta::default().title(t)));
        }
        SkiaShell::new()
            .titles([("about", "About us"), ("pong", "Pong")])
            .page_meta(meta)
            .route("about", |_: &mut App, _| SkiaLayout::column())
            .route("pong", |_: &mut App, _| SkiaLayout::column())
            .root(SkiaLayout::column())
    });
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.ui.set_history_enabled(true);
    host
}

fn go(host: &mut Headless<App>, hash: &str, popped: Option<u32>) -> Option<(bool, String)> {
    host.ui.location(hash, popped);
    host.settle();
    host.take_page_title("Demo")
}

#[test]
fn the_tab_title_follows_the_screen() {
    let mut host = host(None);
    assert_eq!(go(&mut host, "", None), Some((true, "Demo".into())), "home keeps the site's title");
    assert_eq!(go(&mut host, "#/pong", Some(1)), Some((false, "Pong game - Demo".into())), "page meta title");
    assert_eq!(go(&mut host, "#/about", Some(2)), Some((false, "About us - Demo".into())), "nav title");
    assert_eq!(go(&mut host, "", Some(0)), Some((true, "Demo".into())), "Back home");
    assert_eq!(host.take_page_title("Demo"), None, "no change, no title");
}

#[test]
fn a_deep_link_and_a_home_title_of_its_own() {
    let mut host = host(Some("Start"));
    assert_eq!(go(&mut host, "#/pong", None), Some((false, "Pong game - Demo".into())));
    assert_eq!(go(&mut host, "", Some(0)), Some((false, "Start - Demo".into())));
}
