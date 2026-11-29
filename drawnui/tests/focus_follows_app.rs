//! A popup that closes after the app moved the keyboard elsewhere hands the screen-reader focus (in the
//! browser, the page focus) to that control, never back to its opener. Seen in DrawnCPC: a menu item
//! picked with the mouse runs `cx.focus(Some(screen))` and closes its menu; the focus went back to
//! the menu's title ("Commands"), and the next key, typed for the CPC, selected that title.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    title: Handle<SkiaShape>,
    screen: Handle<SkiaShape>,
    menu: Option<PopupId>,
    log: Vec<String>,
}

fn menu() -> Build<SkiaShape> {
    SkiaShape::new().accessibility_role(Aria::MENU).children((SkiaShape::new()
        .width_request(120)
        .height_request(30)
        .accessibility_role(Aria::MENU_ITEM)
        .accessibility_label("Reset")
        .on_tapped(|_me, app: &mut App, cx| {
            app.log.push("reset".into());
            if let Some(menu) = app.menu.take() {
                cx.close_popup_window(menu);
            }
            cx.focus(Some(app.screen));
        }),))
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::column().spacing(0.0).children((
            SkiaShape::new()
                .width_request(100)
                .height_request(30)
                .accessibility_role(Aria::MENU_ITEM)
                .accessibility_label("Commands")
                .assign(&mut app.title)
                .on_tapped(|_me, app: &mut App, cx| {
                    app.menu = Some(cx.open_popup_window(menu(), app.title, PopupWindowOptions::default()));
                }),
            // The CPC screen: takes the keys, no node of its own for the keyboard to stop on.
            SkiaShape::new()
                .width_request(300)
                .height_request(200)
                .can_be_focused(true)
                .assign(&mut app.screen)
                .on_key_down(|_me, app: &mut App, _cx, e| {
                    app.log.push(format!("screen {}", e.key));
                    true
                }),
        ))
    })
    .background(Color::WHITE);
    let mut host = Headless::new(ui, 600, 400, 1.0);
    host.ui.set_keyboard_navigation(true);
    host.ui.set_accessibility_enabled(true);
    host.settle();
    host
}

#[test]
fn a_focus_the_app_moves_after_a_mouse_pick_takes_the_keys_and_not_the_menu_title() {
    let mut host = host();
    // The screen has the keyboard already (DrawnCPC: always), as the menu opens.
    let screen: ControlId = host.ui.state.screen.into();
    host.ui.focus(Some(screen));
    host.settle();
    assert_eq!(host.ui.focused(), Some(screen));
    // Mouse: open the menu under its title, then pick its line.
    host.tap(50.0, 15.0);
    host.settle();
    assert!(host.ui.state.menu.is_some(), "the menu opened");
    host.tap(60.0, 45.0);
    host.frame();
    host.settle();
    assert_eq!(host.ui.state.log, ["reset"]);
    assert_eq!(host.ui.focused(), Some(screen));
    // The screen has no node: the screen-reader focus leaves the title instead of going back to it.
    assert_eq!(host.ui.accessibility_focused(), None, "the title gave up the screen-reader focus");
    // The next key is the CPC's: the title does not take it and no menu opens.
    host.press_key("KeyC");
    host.settle();
    assert_eq!(host.ui.state.log, ["reset", "screen KeyC"]);
    assert!(host.ui.state.menu.is_none(), "no menu opened");
}

/// The same pick, the app focusing a control that has a node (a button): the screen-reader focus
/// (in the browser, the page focus) goes onto it, with no ring after the mouse.
#[test]
fn a_focus_the_app_moves_onto_a_control_with_a_node_takes_the_screen_reader_focus() {
    #[derive(Default)]
    struct Run {
        title: Handle<SkiaShape>,
        run: Handle<SkiaShape>,
        menu: Option<PopupId>,
    }
    let ui = Ui::new(Run::default(), |app: &mut Run| {
        SkiaLayout::column().spacing(0.0).children((
            SkiaShape::new()
                .width_request(100)
                .height_request(30)
                .accessibility_role(Aria::MENU_ITEM)
                .accessibility_label("Commands")
                .assign(&mut app.title)
                .on_tapped(|_me, app: &mut Run, cx| {
                    let line = SkiaShape::new().width_request(120).height_request(30).accessibility_role(Aria::MENU_ITEM).accessibility_label("Go").on_tapped(
                        |_me, app: &mut Run, cx| {
                            if let Some(menu) = app.menu.take() {
                                cx.close_popup_window(menu);
                            }
                            cx.focus(Some(app.run));
                        },
                    );
                    app.menu = Some(cx.open_popup_window(SkiaShape::new().accessibility_role(Aria::MENU).children((line,)), app.title, PopupWindowOptions::default()));
                }),
            SkiaShape::new()
                .width_request(100)
                .height_request(30)
                .can_be_focused(true)
                .accessibility_role(Aria::BUTTON)
                .accessibility_label("Run")
                .assign(&mut app.run)
                .on_tapped(|_me, _app: &mut Run, _cx| {}),
        ))
    })
    .background(Color::WHITE);
    let mut host = Headless::new(ui, 600, 400, 1.0);
    host.ui.set_keyboard_navigation(true);
    host.ui.set_accessibility_enabled(true);
    host.settle();
    host.tap(50.0, 15.0);
    host.settle();
    host.tap(60.0, 45.0);
    host.settle();
    let run: ControlId = host.ui.state.run.into();
    assert_eq!(host.ui.focused(), Some(run));
    assert_eq!(host.ui.accessibility_focused(), Some(run), "onto the button, not back to the title");
}

/// A tap on a text field partly below the visible edge focuses it and moves nothing: only a popup
/// closing after the app moved the keyboard hands the screen-reader focus over.
#[test]
fn a_tapped_text_field_near_the_edge_does_not_scroll_the_page() {
    const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));
    #[derive(Default)]
    struct Page {
        scroll: Handle<SkiaScroll>,
        field: Handle<SkiaEditor>,
    }
    let ui = Ui::new(Page::default(), |app: &mut Page| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(SkiaLayout::column().fill_x().spacing(0).children((
            SkiaLayout::new().fill_x().height_request(780),
            SkiaEditor::new().fill_x().height_request(44).font_size(16).assign(&mut app.field),
            SkiaLayout::new().fill_x().height_request(600),
        )))
    })
    .font_bytes("FontText", FONT)
    .background(Color::BLACK);
    let mut host = Headless::new(ui, 800, 1600, 2.0);
    host.ui.set_keyboard_navigation(true);
    host.ui.set_accessibility_enabled(true);
    host.settle();
    // Down and up at the same place, no settle: the focused field's caret blinks.
    host.pan((400.0, 1580.0), (400.0, 1580.0), 16.0, 1);
    for _ in 0..40 {
        host.frame_after(16.0);
    }
    let field: ControlId = host.ui.state.field.into();
    assert_eq!(host.ui.focused(), Some(field));
    let offset = host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().viewport_offset_y();
    assert_eq!(offset, 0.0, "the page stays where it was");
}
