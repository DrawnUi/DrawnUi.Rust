//! What a screen reader and the Tab key meet, as DrawnUi.Net AccessibilityGapsTests: a row is read
//! left to right whatever the heights in it, a column beside a tall picture stays top to bottom, a
//! container comes before what it holds, Tab goes on from a control that disabled itself, a rich
//! label tells its new text, Enter follows a link, the hidden part of a closed drawer is not there.

use drawnui::prelude::*;
use drawnui::testing::Headless;

fn rect(label: &str, role: &'static str, x: f32, y: f32, w: f32, h: f32) -> Build<SkiaShape> {
    SkiaShape::new()
        .margin((x, y, 0.0, 0.0))
        .width_request(w)
        .height_request(h)
        .background_color(Color::GRAY)
        .accessibility_role(role)
        .accessibility_label(label)
}

fn show(page: impl Fn() -> Build<SkiaLayout> + 'static) -> Headless<()> {
    let ui = Ui::new((), move |_| page());
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.ui.set_keyboard_navigation(true);
    host.settle();
    host
}

fn labels(host: &Headless<()>) -> Vec<String> {
    host.ui.accessibility_nodes().iter().map(|n| n.label.clone()).filter(|l| !l.is_empty()).collect()
}

#[test]
fn a_low_label_between_tall_buttons_is_read_in_its_place() {
    let host = show(|| {
        SkiaLayer::new().fill().children((
            rect("Minus", Aria::BUTTON, 0.0, 0.0, 60.0, 48.0),
            rect("Plus", Aria::BUTTON, 160.0, 0.0, 60.0, 48.0),
            rect("Amount", Aria::TEXT, 80.0, 16.0, 60.0, 16.0),
            rect("Below", Aria::TEXT, 0.0, 60.0, 60.0, 16.0),
        ))
    });
    assert_eq!(labels(&host), ["Minus", "Amount", "Plus", "Below"]);
}

#[test]
fn a_column_beside_a_tall_picture_stays_top_to_bottom() {
    let host = show(|| {
        SkiaLayer::new().fill().children((
            rect("Picture", Aria::IMG, 0.0, 0.0, 100.0, 200.0),
            rect("Title", Aria::TEXT, 120.0, 0.0, 200.0, 20.0),
            rect("Middle", Aria::TEXT, 110.0, 90.0, 200.0, 20.0),
            rect("End", Aria::TEXT, 105.0, 180.0, 200.0, 20.0),
        ))
    });
    assert_eq!(labels(&host), ["Picture", "Title", "Middle", "End"]);
}

#[test]
fn a_container_comes_before_what_it_holds_and_its_rows_keep_their_order() {
    let host = show(|| {
        // The last one first: the order never comes from the order of the children.
        SkiaLayer::new().fill().children((SkiaLayer::new()
            .width_request(300)
            .height_request(200)
            .horizontal_options(LayoutOptions::Start)
            .accessibility_role(Aria::RADIO_GROUP)
            .accessibility_label("Size")
            .children((
                rect("Large", Aria::RADIO, 0.0, 100.0, 100.0, 40.0),
                rect("Hint", Aria::TEXT, 110.0, 12.0, 60.0, 16.0),
                rect("Help", Aria::BUTTON, 180.0, 0.0, 60.0, 40.0),
                rect("Small", Aria::RADIO, 0.0, 0.0, 100.0, 40.0),
                rect("Medium", Aria::RADIO, 0.0, 50.0, 100.0, 40.0),
            )),))
    });
    assert_eq!(labels(&host), ["Size", "Small", "Hint", "Help", "Medium", "Large"]);
}

#[derive(Default)]
struct App {
    two: Handle<SkiaShape>,
    label: Handle<SkiaRichLabel>,
    drawer: Handle<SkiaDrawer>,
    followed: Option<String>,
}

fn host_with(page: impl Fn(&mut App) -> Build<SkiaLayout> + 'static) -> Headless<App> {
    let ui = Ui::new(App::default(), page);
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.ui.set_keyboard_navigation(true);
    host.settle();
    host
}

fn button(label: &str, y: f32) -> Build<SkiaShape> {
    rect(label, Aria::BUTTON, 0.0, y, 100.0, 40.0).accessibility_can_interact(Some(true))
}

fn focused_label(host: &Headless<App>) -> String {
    let id = host.ui.accessibility_focused();
    host.ui.accessibility_nodes().iter().find(|n| Some(n.control) == id).map(|n| n.label.clone()).unwrap_or_default()
}

#[test]
fn tab_goes_on_from_a_control_that_disabled_itself() {
    for (back, expected) in [(false, "Three"), (true, "One")] {
        let mut host = host_with(|app| SkiaLayout::new().fill().children((button("One", 0.0), button("Two", 50.0).assign(&mut app.two), button("Three", 100.0))));
        host.press_key("Tab");
        host.press_key("Tab");
        assert_eq!(focused_label(&host), "Two");
        let two = host.ui.state.two;
        host.ui.tree.get_mut(two).unwrap().set_accessibility_can_interact(Some(false));
        host.frame_after(1100.0);
        host.settle();
        if back {
            host.key_down("Tab", Modifiers { shift: true, ..Default::default() });
        } else {
            host.press_key("Tab");
        }
        assert_eq!(focused_label(&host), expected, "back {back}");
    }
}

#[test]
fn a_rich_label_tells_its_new_text() {
    let mut host = host_with(|app| {
        SkiaLayout::new().fill().children((SkiaRichLabel::new("first").accessibility_role(Aria::TEXT).accessibility_live(Aria::LIVE_POLITE).assign(&mut app.label),))
    });
    let label = host.ui.state.label;
    host.ui.tree.get_mut(label).unwrap().set_text("**second** one");
    host.frame_after(16.0);
    host.settle();
    assert_eq!(labels_of(&host), ["second one"]);
}

#[test]
fn enter_on_a_label_that_is_only_a_link_follows_it() {
    for (text, expected) in [("[Terms](https://a.b)", Some("https://a.b")), ("Read the terms", None)] {
        let mut host = host_with(move |_| {
            SkiaLayout::new().fill().children((SkiaRichLabel::new(text)
                .width_request(300)
                .accessibility_role(Aria::LINK)
                .accessibility_can_interact(Some(true))
                .on_link_tapped(|_me, app: &mut App, _cx, url| app.followed = Some(url.to_owned())),))
        });
        host.press_key("Tab");
        host.press_key("Enter");
        host.settle();
        assert_eq!(host.ui.state.followed.as_deref(), expected, "{text}");
    }
}

#[test]
fn a_closed_drawer_is_not_read_until_it_opens_its_header_is() {
    for header in [0.0f32, 50.0] {
        let mut host = host_with(move |app| {
            let items: Vec<_> = (0..12).map(|i| rect(&format!("Item {i}"), Aria::BUTTON, 0.0, 0.0, 100.0, 40.0).accessibility_can_interact(Some(true))).collect();
            SkiaLayout::new().fill().children((
                button("Page", 0.0),
                SkiaDrawer::new()
                    .direction(DrawerDirection::FromBottom)
                    .header_size(header)
                    .height_request(250)
                    .vertical_options(LayoutOptions::End)
                    .assign(&mut app.drawer)
                    .children((SkiaLayout::new().fill().background_color(Color::WHITE).children((
                        rect("Handle", Aria::BUTTON, 0.0, 5.0, 100.0, 40.0).accessibility_can_interact(Some(true)),
                        SkiaScroll::new().margin((0.0, 60.0, 0.0, 0.0)).fill().content(SkiaLayout::column().spacing(0).children(items)),
                    )),)),
            ))
        });
        let closed: Vec<&str> = if header > 0.0 { vec!["Page", "Handle"] } else { vec!["Page"] };
        assert_eq!(labels_of(&host), closed, "closed, header {header}");
        let drawer = host.ui.state.drawer;
        host.ui.tree.get_mut(drawer).unwrap().set_is_open(true);
        for _ in 0..120 {
            host.frame_after(16.0);
        }
        host.frame_after(1100.0);
        let mut open = vec!["Page".to_owned(), "Handle".to_owned()];
        open.extend((0..12).map(|i| format!("Item {i}")));
        assert_eq!(labels_of(&host), open, "open, header {header}");
        host.ui.tree.get_mut(drawer).unwrap().set_is_open(false);
        for _ in 0..120 {
            host.frame_after(16.0);
        }
        host.frame_after(1100.0);
        assert_eq!(labels_of(&host), closed, "closed again, header {header}");
    }
}

fn labels_of(host: &Headless<App>) -> Vec<String> {
    host.ui.accessibility_nodes().iter().map(|n| n.label.clone()).filter(|l| !l.is_empty()).collect()
}

#[test]
fn a_text_field_is_named_by_its_label_or_placeholder_and_its_text_is_its_value() {
    let host = show(|| {
        SkiaLayout::column().fill().children((
            SkiaEditor::new().width_request(300).font_size(16).placeholder_text("Search").text("cats"),
            SkiaEditor::new().width_request(300).font_size(16).accessibility_label("Email").text("a@b.c"),
            SkiaEditor::new().width_request(300).font_size(16).placeholder_text("Password").is_password(true).text("hunter2"),
        ))
    });
    let fields: Vec<(String, String)> = host.ui.accessibility_nodes().iter().map(|n| (n.label.clone(), n.text_value.clone())).collect();
    // Nothing a field draws is a second node: three nodes, one per field.
    let expected: Vec<(String, String)> = [("Search", "cats"), ("Email", "a@b.c"), ("Password", "")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(fields, expected);
}

#[test]
fn a_sheet_always_flagged_modal_leaves_the_page_alone_while_its_drawer_is_closed() {
    let mut host = host_with(|app| {
        SkiaLayout::new().fill().children((
            button("Page", 0.0),
            SkiaDrawer::new()
                .direction(DrawerDirection::FromBottom)
                .height_request(250)
                .vertical_options(LayoutOptions::End)
                .assign(&mut app.drawer)
                .children((SkiaLayout::new()
                    .fill()
                    .background_color(Color::WHITE)
                    .accessibility_modal(true)
                    .accessibility_role(Aria::DIALOG)
                    .accessibility_label("Sheet")
                    .children((rect("Close", Aria::BUTTON, 0.0, 5.0, 100.0, 40.0).accessibility_can_interact(Some(true)),)),)),
        ))
    });
    let settle = |host: &mut Headless<App>| {
        for _ in 0..120 {
            host.frame_after(16.0);
        }
        host.frame_after(1100.0);
        host.frame_after(16.0);
    };
    settle(&mut host);
    assert_eq!(labels_of(&host), ["Page"], "closed");
    let drawer = host.ui.state.drawer;
    host.ui.tree.get_mut(drawer).unwrap().set_is_open(true);
    settle(&mut host);
    assert_eq!(labels_of(&host), ["Sheet", "Close"], "open");
    host.ui.tree.get_mut(drawer).unwrap().set_is_open(false);
    settle(&mut host);
    assert_eq!(labels_of(&host), ["Page"], "closed again");
}
