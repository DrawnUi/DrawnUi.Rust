//! Fiddle API: a message posted to the running app reaches its handler with the app's state at the
//! next frame; the query parses like the .NET player's.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    got: Vec<(String, String)>,
    label: Handle<SkiaLabel>,
}

#[test]
fn message_reaches_handler_and_updates_controls() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        Fiddle::on_message(|app: &mut App, cx, name, data| {
            app.got.push((name.to_owned(), data.to_string()));
            if let Some(mut label) = cx.get_mut(app.label) {
                label.set_text(data["preset"].as_str().unwrap_or("?"));
            }
        });
        SkiaLayout::new().fill().children((SkiaLabel::new("start").assign(&mut app.label),))
    });
    let mut host = Headless::new(ui, 200, 100, 1.0);
    host.settle();
    Fiddle::post_message("preset", drawnui::serde_json::json!({ "preset": "Noir" })).unwrap();
    host.frame();
    let app = &host.ui.state;
    assert_eq!(app.got, vec![("preset".to_owned(), r#"{"preset":"Noir"}"#.to_owned())]);
    assert!(Fiddle::post_message("ready", 1).is_err(), "the host's own names never reach the app");
}

#[test]
fn query_typed_helpers() {
    let q = FiddleQuery::new(Fiddle::parse_query("?plan=pro&n=3&on=1&vals=1,2"));
    assert_eq!((q.text("PLAN", ""), q.int("n", 0), q.bool("on", false), q.csv("vals")), ("pro".to_owned(), 3, true, vec![1.0, 2.0]));
}

/// Network: `cargo test --features http --test fiddle_api -- --ignored`.
#[test]
#[ignore]
fn load_calls_back_with_json_or_error() {
    #[derive(Default)]
    struct S {
        json: Option<String>,
        error: Option<String>,
    }
    let ui = Ui::new(S::default(), |_s: &mut S| SkiaLayout::new().fill());
    let mut host = Headless::new(ui, 50, 50, 1.0);
    host.settle();
    Fiddle::load("https://crates.io/api/v1/crates/drawnui", |s: &mut S, _cx, v| s.json = v["crate"]["name"].as_str().map(str::to_owned), |s: &mut S, _cx, e| s.error = Some(e)).unwrap();
    Fiddle::load("https://crates.io/api/v1/no-such-route-xyz", |_s: &mut S, _cx, _v| {}, |s: &mut S, _cx, e| s.error = Some(e)).unwrap();
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        host.frame();
        if host.ui.state.json.is_some() && host.ui.state.error.is_some() {
            break;
        }
    }
    assert_eq!(host.ui.state.json.as_deref(), Some("drawnui"));
    assert!(host.ui.state.error.as_deref().is_some_and(|e| e.starts_with("HTTP ")), "{:?}", host.ui.state.error);
}
