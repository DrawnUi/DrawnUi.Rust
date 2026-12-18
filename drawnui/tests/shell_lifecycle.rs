//! SkiaShell navigation lifecycle (DrawnUI IVisibilityAware, C# SkiaShell SendAppearing ...
//! OnLayersChanged): appearing before the entrance, appeared when topmost, disappearing when the
//! leave starts, disappeared when no longer topmost, removed last.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    shell: Handle<SkiaShell>,
    log: Vec<String>,
}

type Host = Headless<App>;

fn view(name: &'static str) -> Build<SkiaLayout> {
    SkiaLayer::new()
        .fill()
        .background_color(Color::GRAY)
        .on_appearing(move |_me, app: &mut App, _cx| app.log.push(format!("{name} appearing")))
        .on_appeared(move |_me, app: &mut App, _cx| app.log.push(format!("{name} appeared")))
        .on_disappearing(move |_me, app: &mut App, _cx| app.log.push(format!("{name} disappearing")))
        .on_disappeared(move |_me, app: &mut App, _cx| app.log.push(format!("{name} disappeared")))
        .on_removed(move |_me, app: &mut App, _cx| app.log.push(format!("{name} removed")))
}

fn host(tabs: bool) -> Host {
    let ui = Ui::new(App::default(), move |app| {
        let shell = SkiaShell::new()
            .assign(&mut app.shell)
            .animate_tabs(true)
            .on_navigated(|_me, app: &mut App, _cx, e| app.log.push(format!("navigated {:?}", e.source)));
        let shell = if tabs { shell.tabs([("t1", "One"), ("t2", "Two")]) } else { shell.root(view("root")) };
        shell
            .route("t1", |_: &mut App, _| view("t1"))
            .route("t2", |_: &mut App, _| view("t2"))
            .route("a", |_: &mut App, _| view("a"))
            .route("b", |_: &mut App, _| view("b"))
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.settle();
    host
}

/// The lifecycle steps (navigation events left out).
fn taken(host: &mut Host) -> Vec<String> {
    std::mem::take(&mut host.ui.state.log).into_iter().filter(|e| !e.starts_with("navigated")).collect()
}

#[test]
fn push_and_pop_report_in_the_csharp_order() {
    let mut host = host(false);
    let id = host.ui.state.shell;
    assert_eq!(taken(&mut host), ["root appearing", "root appeared"]);
    host.ui.tree.cx().go_to(id, "a", true);
    host.settle();
    // The covered page only disappears.
    assert_eq!(taken(&mut host), ["a appearing", "root disappeared", "a appeared"]);
    host.ui.tree.cx().go_to(id, "b", false);
    host.settle();
    assert_eq!(taken(&mut host), ["b appearing", "a disappeared", "b appeared"]);
    // Pop: disappearing, the slide, disappeared, the page below appeared, removed.
    host.ui.tree.cx().go_back(id, true);
    host.frame();
    assert_eq!(taken(&mut host), ["b disappearing"]);
    host.settle();
    assert_eq!(taken(&mut host), ["b disappeared", "a appeared", "b removed"]);
}

#[test]
fn pop_to_root_reports_nothing_for_hidden_tabs_roots() {
    let mut host = host(true);
    let id = host.ui.state.shell;
    assert_eq!(taken(&mut host), ["t1 appearing", "t1 appeared"]);
    host.ui.tree.cx().go_to(id, "a", false);
    host.settle();
    host.ui.tree.cx().select_tab(id, 1);
    host.settle();
    host.ui.tree.cx().go_to(id, "b", false);
    host.settle();
    host.ui.tree.cx().select_tab(id, 0);
    host.settle();
    assert_eq!(
        taken(&mut host),
        [
            "a appearing", "t1 disappeared", "a appeared",
            // Tab switch: the leaving view disappearing, the coming one appearing, then the swap.
            "a disappearing", "t2 appearing", "a disappeared", "t2 appeared",
            "b appearing", "t2 disappeared", "b appeared",
            "b disappearing", "a appearing", "b disappeared", "a appeared",
        ]
    );
    host.ui.tree.cx().pop_to_root(id);
    host.settle();
    // Each page leaves once; only the selected tab's root appears; nothing for t2's root.
    assert_eq!(
        taken(&mut host),
        ["a disappearing", "a disappeared", "a removed", "b disappearing", "b disappeared", "b removed", "t1 appeared"]
    );
}

#[test]
fn popup_and_modal_appear_once_and_leave_in_order() {
    let mut host = host(false);
    let id = host.ui.state.shell;
    taken(&mut host);
    host.ui.tree.cx().push_modal(id, view("modal"), ModalOptions::default());
    host.settle();
    // Once, though its content sits in a drawer.
    assert_eq!(taken(&mut host), ["modal appearing", "root disappeared", "modal appeared"]);
    host.ui.tree.cx().open_popup(id, view("popup"), PopupOptions::default());
    host.settle();
    assert_eq!(taken(&mut host), ["popup appearing", "modal disappeared", "popup appeared"]);
    host.ui.tree.cx().close_popup(id, true);
    host.settle();
    assert_eq!(taken(&mut host), ["popup disappearing", "popup disappeared", "modal appeared", "popup removed"]);
    host.ui.tree.cx().pop_modal(id, true);
    host.settle();
    assert_eq!(taken(&mut host), ["modal disappearing", "modal disappeared", "root appeared", "modal removed"]);

    // Dragged down: disappearing once.
    let draggable = ModalOptions { use_gestures: true, ..ModalOptions::default() };
    host.ui.tree.cx().push_modal(id, view("dragged"), draggable);
    host.settle();
    taken(&mut host);
    host.fling((200.0, 60.0), (200.0, 260.0), 150.0, 10);
    host.settle();
    assert_eq!(taken(&mut host), ["dragged disappearing", "dragged disappeared", "root appeared", "dragged removed"]);

    // Without animation.
    host.ui.tree.cx().push_modal(id, view("quick"), ModalOptions { animated: false, ..ModalOptions::default() });
    host.settle();
    taken(&mut host);
    host.ui.tree.cx().pop_modal(id, false);
    host.settle();
    assert_eq!(taken(&mut host), ["quick disappearing", "quick disappeared", "root appeared", "quick removed"]);
}

#[test]
fn pop_tab_to_root_reports_only_the_last_pop() {
    let mut host = host(false);
    let id = host.ui.state.shell;
    for r in ["a", "b"] {
        host.ui.tree.cx().go_to(id, r, false);
    }
    host.settle();
    taken(&mut host);
    host.ui.tree.cx().pop_tab_to_root(id);
    host.settle();
    // "a" is passed through: never appeared; the root appears once.
    assert_eq!(
        taken(&mut host),
        ["b disappearing", "b disappeared", "b removed", "a disappearing", "root appeared", "a disappeared", "a removed"]
    );
}

#[test]
fn only_the_pushed_view_gets_the_hooks() {
    let ui = Ui::new(App::default(), |app| {
        SkiaShell::new().assign(&mut app.shell).root(view("root")).route("a", |_: &mut App, _| {
            // A control inside the page with its own hooks (as a nested shell's page would be).
            view("a").children(view("nested"))
        })
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.settle();
    let id = host.ui.state.shell;
    host.ui.tree.cx().go_to(id, "a", false);
    host.settle();
    host.ui.tree.cx().go_back(id, false);
    host.settle();
    let log = taken(&mut host);
    assert!(log.iter().all(|e| !e.starts_with("nested")), "{log:?}");
    assert!(log.contains(&"a removed".to_owned()));
}

fn navigations(host: &mut Host) -> Vec<String> {
    std::mem::take(&mut host.ui.state.log).into_iter().filter(|e| e.starts_with("navigated")).collect()
}

#[test]
fn a_popup_reports_navigated_once_each_way() {
    for animated in [false, true] {
        let mut host = host(false);
        let id = host.ui.state.shell;
        taken(&mut host);
        host.ui.tree.cx().open_popup(id, view("popup"), PopupOptions { animated, ..PopupOptions::default() });
        host.settle();
        assert_eq!(navigations(&mut host), ["navigated Push"], "animated {animated}");
        host.ui.tree.cx().close_popup(id, animated);
        host.settle();
        assert_eq!(navigations(&mut host), ["navigated Pop"], "animated {animated}");
        host.frame();
        host.settle();
        assert!(host.ui.state.log.is_empty(), "animated {animated}");
    }
}

#[test]
fn quick_tab_changes_end_on_the_last_tab() {
    let mut host = host(true);
    let id = host.ui.state.shell;
    taken(&mut host);
    host.ui.tree.cx().select_tab(id, 1);
    host.frame();
    host.ui.tree.cx().select_tab(id, 0);
    host.frame();
    host.ui.tree.cx().select_tab(id, 1);
    host.settle();
    let log = taken(&mut host);
    // The last word on each tab: t2 appeared, t1 not appeared.
    let last = |name: &str| log.iter().rev().find(|e| e.starts_with(name) && (e.ends_with(" appeared") || e.ends_with(" disappeared"))).cloned();
    assert_eq!(last("t2").as_deref(), Some("t2 appeared"), "{log:?}");
    assert_ne!(last("t1").as_deref(), Some("t1 appeared"), "{log:?}");
    assert_eq!(host.ui.tree.find::<SkiaShell>(id).unwrap().selected_tab(), 1);
    assert!(!host.ui.needs_frame(), "nothing hangs");
}
