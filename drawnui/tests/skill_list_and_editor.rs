//! The two examples of the drawnui-rust skill, "Templated lists" and "Text fields", compiled and
//! run headless as written there: a recycled list fed from the app's Vec with load-more and item
//! updates, and a search field on a dark design that filters it.

use std::cell::Cell;
use std::rc::Rc;

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!("fonts/Inter-Regular.ttf");

// --- Templated lists ---

#[derive(Default)]
struct App {
    names: Vec<String>,
    shown: Vec<usize>,
    query: String,
    list: Handle<SkiaLayout>,
    search: Handle<SkiaEditor>,
    submitted: Option<String>,
    opened: Option<String>,
}

/// What one row is made of: built once per view, reused for every item it shows.
struct Row {
    title: Handle<SkiaLabel>,
    subtitle: Handle<SkiaLabel>,
    /// The item this view shows now: set in `bind`, read when the row is tapped.
    index: Rc<Cell<usize>>,
}

fn row() -> (Build<SkiaLayout>, Row) {
    let (mut title, mut subtitle) = (Handle::default(), Handle::default());
    let index = Rc::new(Cell::new(0));
    let tapped = index.clone();
    let view = SkiaLayout::column().fill_x().padding((16, 10)).spacing(2).background_color(Color::from_rgb(30, 32, 40))
        .on_tapped(move |_me, app: &mut App, _cx| app.opened = Some(app.names[app.shown[tapped.get()]].clone()))
        .children((
        SkiaLabel::new("").font_size(16).text_color(Color::WHITE).assign(&mut title),
        SkiaLabel::new("").font_size(13).text_color(Color::from_rgb(150, 156, 170)).assign(&mut subtitle),
    ));
    (view, Row { title, subtitle, index })
}

/// Shows item `index` in a view the list hands over (a new one or a recycled one).
fn bind_row(row: &Row, app: &App, index: usize, cx: &mut Cx) {
    row.index.set(index);
    let name = &app.names[app.shown[index]];
    if let Some(mut l) = cx.get_mut(row.title) {
        l.set_text(name.clone());
    }
    if let Some(mut l) = cx.get_mut(row.subtitle) {
        l.set_text(format!("Item {}", app.shown[index] + 1));
    }
}

fn next_page(from: usize) -> Vec<String> {
    (from..from + 30).map(|i| format!("Contact {i}")).collect()
}

// --- Text fields ---

fn search_field() -> Build<SkiaEditor> {
    SkiaEditor::new()
        .placeholder_text("Search contacts")
        .placeholder_color(Color::from_rgb(120, 126, 140))
        .text_color(Color::WHITE)
        .font_size(16)
        .background_color(Color::from_rgb(40, 43, 54))
        .corner_radius(10)
        .stroke_color(Color::from_rgb(70, 74, 90))
        .stroke_width(1)
        .cursor_color(Color::from_rgb(110, 160, 255))
        .accessibility_label("Search contacts")
        .on_text_changed(|_me, app: &mut App, cx, text| {
            app.query = text.to_lowercase();
            refilter(app, cx);
        })
        .on_text_submitted(|_me, app: &mut App, _cx, text| app.submitted = Some(text.to_owned()))
}

/// The rows to show changed as a whole (a new filter): the list starts over from the new count.
fn refilter(app: &mut App, cx: &mut Cx) {
    app.shown = (0..app.names.len()).filter(|&i| app.names[i].to_lowercase().contains(&app.query)).collect();
    cx.items_reset(app.list);
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    app.names = next_page(0);
    app.shown = (0..app.names.len()).collect();
    SkiaLayout::column().fill().padding(12).spacing(10).background_color(Color::from_rgb(18, 19, 24)).children((
        search_field().assign(&mut app.search),
        list_for(app),
    ))
}

/// The list: a scroll that asks for the next page near its end, around a recycled column.
fn list_for(app: &mut App) -> Build<SkiaScroll> {
    SkiaScroll::new()
        .fill()
        .load_more_offset(600)
        .on_load_more(|_me, app: &mut App, cx| {
            let at = app.names.len();
            app.names.extend(next_page(at));
            refilter(app, cx);
        })
        .content(
            SkiaLayout::column()
                .spacing(1)
                .recycling_template(RecyclingTemplate::Enabled)
                .assign(&mut app.list)
                .items(|app: &App| app.shown.len(), row, bind_row),
        )
}

/// The other calls the skill's "Text fields" bullets name, compiled.
#[allow(dead_code)]
fn field_options(app: &mut App, cx: &mut Cx) -> [Build<SkiaEditor>; 3] {
    cx.focus(Some(app.search));
    [
        SkiaEditor::new().text("note").is_focused(true).max_lines(5).return_type(ReturnType::Send),
        SkiaEditor::new().max_lines(-1).auto_height(true),
        SkiaEditor::new().is_password(true).max_length(64).keyboard_type(KeyboardType::Numeric).padding(0),
    ]
}

#[test]
fn the_skill_examples_run() {
    let ui = Ui::new(App::default(), build).font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 700, 1.0);
    host.settle();
    let list = host.ui.state.list;
    let (first, last) = host.ui.tree.find::<SkiaLayout>(list).and_then(|l| l.visible_items()).expect("rows show");
    assert_eq!(first, 0);
    assert!(last >= 5, "rows fill the screen: {last}");

    // A tap on a row knows which item it shows.
    host.tap(200.0, 80.0);
    host.settle();
    assert!(host.ui.state.opened.as_deref().is_some_and(|n| n.starts_with("Contact")), "{:?}", host.ui.state.opened);

    // Near the end the scroll asks for the next page.
    for _ in 0..30 {
        host.wheel(200.0, 400.0, -400.0);
        host.frame_after(16.0);
    }
    host.settle();
    assert!(host.ui.state.names.len() > 30, "a page was added: {}", host.ui.state.names.len());

    // An item's data changed: only that row is bound again.
    host.ui.state.names[0] = "Ada Lovelace".into();
    host.ui.tree.cx().items_changed(list, 0);
    host.settle();

    // Typing filters the list; Enter submits.
    let search = host.ui.state.search;
    let r = host.rect(search);
    host.tap(r.center_x(), r.center_y());
    host.settle();
    host.ui.key(KeyKind::Char, "", "12", Modifiers::default(), false);
    host.settle();
    assert_eq!(host.ui.state.query, "12");
    let app = &host.ui.state;
    assert!(!app.shown.is_empty() && app.shown.iter().all(|&i| app.names[i].contains("12")), "only matching rows show");
    host.ui.key(KeyKind::Down, "Enter", "", Modifiers::default(), false);
    host.ui.key(KeyKind::Up, "Enter", "", Modifiers::default(), false);
    host.settle();
    assert_eq!(host.ui.state.submitted.as_deref(), Some("12"));
}
