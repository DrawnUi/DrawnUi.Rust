//! SkiaShell `on_removed` (DrawnUI IVisibilityAware.OnRemoved): once per removal from a stack, after
//! the exit animation and before the view is freed; never for a covered page or a tab switch.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    shell: Handle<SkiaShell>,
    removed: Vec<String>,
    /// Whether the view's child still lived when its handler ran (not freed yet).
    attached: Vec<bool>,
    /// The ids of the views the routes built, by name.
    views: Vec<(String, ControlId)>,
}

type Host = Headless<App>;

fn view(name: &'static str, color: Color) -> Build<SkiaLayout> {
    let mut child = Handle::<SkiaLayout>::default();
    SkiaLayer::new()
        .fill()
        .background_color(color)
        .children(SkiaLayer::new().fill().assign(&mut child))
        .on_removed(move |_me, app: &mut App, cx| {
            app.removed.push(name.into());
            app.attached.push(cx.base(child).is_some());
        })
}

fn routed(name: &'static str, color: Color) -> impl Fn(&mut App, &ShellArguments) -> Build<SkiaLayout> {
    move |_app: &mut App, _| view(name, color)
}

fn host(tabs: bool) -> Host {
    let ui = Ui::new(App::default(), move |app| {
        let mut shell = SkiaShell::new().assign(&mut app.shell);
        shell = if tabs { shell.tabs([("t1", "One"), ("t2", "Two")]) } else { shell.root(view("root", Color::BLUE)) };
        shell
            .route("a", routed("a", Color::RED))
            .route("b", routed("b", Color::GREEN))
            .route("c", routed("c", Color::WHITE))
    })
    .font_bytes("Default", FONT)
    .background(Color::BLACK);
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.settle();
    host
}

fn taken(host: &mut Host) -> Vec<String> {
    std::mem::take(&mut host.ui.state.removed)
}

fn stack(host: &Host) -> Vec<String> {
    host.ui.tree.find::<SkiaShell>(host.ui.state.shell).unwrap().navigation_stack().map(str::to_owned).collect()
}

#[test]
fn a_popped_page_is_removed_once_a_covered_one_never() {
    let mut host = host(false);
    let id = host.ui.state.shell;
    host.ui.tree.cx().go_to(id, "a", true);
    host.settle();
    host.ui.tree.cx().go_to(id, "b", true);
    host.settle();
    // "a" is only covered.
    assert!(taken(&mut host).is_empty());
    host.ui.tree.cx().go_back(id, true);
    host.settle();
    assert_eq!(taken(&mut host), ["b"]);
    assert_eq!(std::mem::take(&mut host.ui.state.attached), [true], "runs before the view is freed");
    // Without animation too.
    host.ui.tree.cx().go_back(id, false);
    host.settle();
    assert_eq!(taken(&mut host), ["a"]);
    // Nothing left to pop: nothing more.
    host.ui.tree.cx().go_back(id, false);
    host.settle();
    assert!(taken(&mut host).is_empty());
}

#[test]
fn pop_to_root_removes_each_page_once_the_root_never() {
    let mut host = host(false);
    let id = host.ui.state.shell;
    for r in ["a", "b", "c"] {
        host.ui.tree.cx().go_to(id, r, false);
    }
    host.settle();
    host.ui.tree.cx().pop_to_root(id);
    host.settle();
    // Top first, as each would be popped.
    assert_eq!(taken(&mut host), ["c", "b", "a"]);
    assert!(host.ui.state.attached.iter().all(|a| *a));
    // Back at the root: an empty stack, the root shows, and nothing stale fires later.
    assert!(stack(&host).is_empty());
    assert_eq!(host.pixel(200, 150), Color::BLUE);
    assert!(!host.ui.tree.find::<SkiaShell>(id).unwrap().can_go_back());
    host.ui.tree.cx().go_to(id, "a", false);
    host.settle();
    host.ui.tree.cx().go_back(id, false);
    host.settle();
    assert_eq!(taken(&mut host), ["a"]);
}

#[test]
fn a_tab_switch_removes_nothing_pop_tab_to_root_removes_that_tab() {
    let mut host = host(true);
    let id = host.ui.state.shell;
    host.ui.tree.cx().go_to(id, "a", false);
    host.settle();
    host.ui.tree.cx().select_tab(id, 1);
    host.settle();
    host.ui.tree.cx().go_to(id, "b", false);
    host.settle();
    host.ui.tree.cx().select_tab(id, 0);
    host.settle();
    assert!(taken(&mut host).is_empty(), "tab switches remove nothing");
    host.ui.tree.cx().pop_tab_to_root(id);
    host.settle();
    assert_eq!(taken(&mut host), ["a"]);
    host.ui.tree.cx().select_tab(id, 1);
    host.settle();
    assert_eq!(stack(&host), ["b"], "the other tab keeps its page");
    assert!(taken(&mut host).is_empty());
}

#[test]
fn popup_modal_and_toast_are_removed_once_before_they_are_freed() {
    let mut host = host(false);
    let id = host.ui.state.shell;
    host.ui.tree.cx().open_popup(id, view("popup", Color::YELLOW), PopupOptions::default());
    host.settle();
    host.ui.tree.cx().close_popup(id, true);
    host.settle();
    assert_eq!(taken(&mut host), ["popup"]);

    host.ui.tree.cx().push_modal(id, view("modal", Color::YELLOW), ModalOptions::default());
    host.settle();
    host.ui.tree.cx().pop_modal(id, true);
    host.settle();
    assert_eq!(taken(&mut host), ["modal"]);

    // A modal dragged down.
    let draggable = ModalOptions { use_gestures: true, ..ModalOptions::default() };
    host.ui.tree.cx().push_modal(id, view("dragged", Color::YELLOW), draggable);
    host.settle();
    host.fling((200.0, 60.0), (200.0, 260.0), 150.0, 10);
    host.settle();
    assert_eq!(taken(&mut host), ["dragged"]);

    // A toast that times out, and one replaced by the next.
    host.ui.tree.cx().show_toast_content(id, view("toast1", Color::YELLOW), 1000);
    host.frame();
    host.ui.tree.cx().show_toast_content(id, view("toast2", Color::YELLOW), 1000);
    host.settle();
    assert_eq!(taken(&mut host), ["toast1", "toast2"]);
    assert!(host.ui.state.attached.iter().all(|a| *a), "every handler ran before its view was freed");
}

#[test]
fn a_panic_in_the_handler_does_not_stop_navigation() {
    let ui = Ui::new(App::default(), |app| {
        SkiaShell::new()
            .assign(&mut app.shell)
            .root(view("root", Color::BLUE))
            .route("a", |_app: &mut App, _| SkiaLayer::new().fill().on_removed(|_me, _app: &mut App, _cx| panic!("app bug")))
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.settle();
    let id = host.ui.state.shell;
    host.ui.tree.cx().go_to(id, "a", false);
    host.settle();
    host.ui.tree.cx().go_back(id, false);
    host.settle();
    assert!(stack(&host).is_empty());
    assert_eq!(host.pixel(200, 150), Color::BLUE);
}
