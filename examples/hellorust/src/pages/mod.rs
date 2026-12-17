//! The pages of the demo and what they share: the scrolling page column and the cards.

pub mod a11y;
pub mod animations;
pub mod cells;
pub mod editor;
pub mod images;
pub mod keyboard;
pub mod layouts;
pub mod looks;
pub mod menus;
pub mod pong;
pub mod reorder;
pub mod root;
pub mod scroll;
pub mod shaders;
pub mod shapes;
pub mod shell;
pub mod snapping;
pub mod sprites;
pub mod svg;
pub mod text;
pub mod transforms;
pub mod uneven;

use drawnui::prelude::*;

use crate::catalog::Sample;
use crate::{App, hex};

/// Canvas and page background, same as the C#, React and WPF demos.
pub const PAGE_BACKGROUND: Color = hex(0x212529);

/// The page of a sample, built by the shell on every navigation to it, from a fresh state as C#
/// and React build a new page per navigation. The shell puts it under its nav bar.
// ponytail: one state per page type; the same page pushed twice shares it (the Shell page's
// "GoToAsync('shell') again"): the lower one's handles then point at the upper one's controls.
pub fn page(app: &mut App, sample: &'static Sample) -> Build<SkiaLayout> {
    match sample.route {
        "cells" => app.cells = Default::default(),
        "uneven" => app.uneven = Default::default(),
        "images" => app.images = Default::default(),
        "text" => app.text = Default::default(),
        "layouts" => app.layouts = Default::default(),
        "looks" => app.looks = Default::default(),
        "animations" => app.animations = Default::default(),
        "shell" => app.shell_page = Default::default(),
        "menus" => app.menus = Default::default(),
        "snapping" => app.snapping = Default::default(),
        "pong" => app.pong = Default::default(),
        "editor" => app.editor = Default::default(),
        "keyboard" => app.keyboard = Default::default(),
        "scroll" => app.scroll = Default::default(),
        "shaders" => app.shaders = Default::default(),
        "sprites" => app.sprites = Default::default(),
        "transforms" => app.transforms = Default::default(),
        "reorder" => app.reorder = Default::default(),
        "a11y" => app.a11y = Default::default(),
        _ => {}
    }
    app.opening.push(sample.route);
    (sample.build)(app)
}

/// Pages the shell built since the last call start what they run while open.
pub fn start(app: &mut App, cx: &mut Cx) {
    for route in std::mem::take(&mut app.opening) {
        opened(app, cx, route);
    }
}

/// Pages that run something while they are open start it here.
fn opened(app: &mut App, cx: &mut Cx, route: &str) {
    match route {
        "images" => images::opened(app, cx),
        "shaders" => shaders::opened(app, cx),
        "a11y" => a11y::opened(app, cx),
        "menus" => menus::opened(app, cx),
        "layouts" => layouts::opened(app, cx),
        _ => {}
    }
}

/// A key event goes to the page on top if it listens to the keyboard. True = used.
pub fn key(app: &mut App, event: &KeyEvent, cx: &mut Cx) -> bool {
    match app.route {
        Some("keyboard") => keyboard::key(app, event),
        Some("menus") => menus::key(app, event, cx),
        _ => false,
    }
}

/// A page that scrolls, built as the C# pages are: a layer, one vertical SkiaScroll filling it,
/// the page's stack as its content. Cache the content or its cards, never the scroll or this layer.
/// The layer takes a tap on the page's empty space and can be focused, so the tap takes the focus
/// away from a focused editor (no tap handler: no hand cursor over the page).
pub fn scrolling(content: Build<SkiaLayout>) -> Build<SkiaLayout> {
    // Horizontal drags go to the carousels and horizontal scrolls inside the page. A text field the
    // soft keyboard would cover moves above it (phones).
    SkiaLayer::new()
        .fill()
        .block_gestures_below(true)
        .can_be_focused(true)
        .children(
            SkiaScroll::new()
                .fill()
                .ignore_wrong_direction(true)
                .adapt_to_keyboard_auto(true)
                .adapt_to_keyboard_gap(16)
                .content(content),
        )
}

/// The content column of the React pages: centered, at most 720 points wide, as wide as its
/// widest child; a Fill child makes it take the constraint.
pub fn column() -> Build<SkiaLayout> {
    SkiaStack::new()
        .spacing(16)
        .padding(16)
        .horizontal_options(LayoutOptions::Center)
        .maximum_width_request(720)
}

/// A titled card of the React pages (their `Card` component): the title label is given, so a
/// page can keep it changing.
pub fn card(title: Build<SkiaLabel>, content: impl IntoChildren) -> Build<SkiaShape> {
    // A tap on the card's empty area takes the focus away from an editor, as one on the page does.
    SkiaShape::new()
        .can_be_focused(true)
        .corner_radius(8)
        .background_color(hex(0x2B3035))
        .fill_x()
        .children(
            SkiaStack::new()
                .spacing(10)
                .padding((16, 12))
                .children((title, content)),
        )
}

/// The title of a card: small, bold, uppercase, accent blue.
pub fn card_title(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text)
        .font_size(12)
        .text_color(hex(0x6EA8FE))
        .font_attributes(FontAttributes::Bold)
        .text_transform(TextTransform::Uppercase)
}

/// A page heading.
/// A page heading. When it says the shell bar's title, make it `Aria::PRESENTATION`: the bar
/// already reads the page name (hello rule: the page name is read once).
pub fn page_title(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text)
        .font_size(24)
        .text_color(Color::WHITE)
        .horizontal_options(LayoutOptions::Center)
}

/// Sets the text of a label through its handle: what binding a recycled cell is made of.
pub fn set_text(cx: &mut Cx, label: Handle<SkiaLabel>, text: impl Into<String>) {
    if let Some(mut label) = cx.get_mut(label) {
        label.set_text(text.into());
    }
}

#[cfg(test)]
mod tests {
    //! The whole app on the headless host, driven by real taps, wheel and pans.
    use drawnui::testing::Headless;

    use super::*;
    use crate::catalog::SAMPLES;

    fn font(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/assets/{name}", env!("CARGO_MANIFEST_DIR"))).expect("font file")
    }

    /// The app in a window of 1000 x `height` points.
    fn host(height: i32) -> Headless<App> {
        host_sized(1000, height)
    }

    /// The app in a window of `width` x `height` points.
    fn host_sized(width: i32, height: i32) -> Headless<App> {
        let mut host = unsettled(width, height);
        host.settle();
        host
    }

    /// The app before its first frame.
    fn unsettled(width: i32, height: i32) -> Headless<App> {
        unsettled_at(width, height, 1.0)
    }

    /// The app on a canvas of `width` x `height` pixels at `scale` pixels per point.
    fn unsettled_at(width: i32, height: i32, scale: f32) -> Headless<App> {
        let mut ui = crate::configure(Ui::new(App::default(), crate::build))
            .font_bytes("FontText", &font("OpenSans-Regular.ttf"))
            .font_bytes("FontGame", &font("Orbitron-Regular.ttf"))
            .font_bytes("FontTextBold", &font("OpenSans-Semibold.ttf"))
            .font_bytes("FontSymbols", &font("NotoSansMathSymbols-Subset.ttf"))
            .font_bytes("FontSymbols2", &font("NotoSansSymbols2-Subset.ttf"))
            .font_bytes("FontEmoji", &font("NotoColorEmoji-Subset.ttf"))
            .font_bytes("FontArabic", &font("NotoSansArabic-Subset.ttf"))
            .background(PAGE_BACKGROUND);
        ui.fonts
            .add_weight("FontText", 600, &font("OpenSans-Semibold.ttf"));
        Headless::new(ui, width, height, scale)
    }

    /// Every visible control under `id`, depth first.
    fn visible(host: &Headless<App>, id: ControlId, out: &mut Vec<ControlId>) {
        let tree = &host.ui.tree;
        if tree.base(id).is_none_or(|b| !b.p.is_visible) {
            return;
        }
        out.push(id);
        for &child in tree.children(id) {
            visible(host, child, out);
        }
    }

    fn all(host: &Headless<App>) -> Vec<ControlId> {
        let mut out = Vec::new();
        visible(host, host.ui.tree.root().unwrap(), &mut out);
        out
    }

    /// Where a control is on screen: its rect moved by every scroll above it.
    fn on_screen(host: &Headless<App>, id: ControlId) -> Rect {
        let tree = &host.ui.tree;
        let (mut rect, mut current) = (host.rect(id), tree.parent(id));
        while let Some(parent) = current {
            rect = rect.with_offset(tree.base(parent).unwrap().content_offset);
            current = tree.parent(parent);
        }
        rect
    }

    /// The bytes of an app file; a cache-busting query (`?queue=3`) is not part of the path.
    fn file(source: &str) -> Option<Vec<u8>> {
        let path = source.split('?').next().unwrap_or(source);
        std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).ok()
    }

    /// Frames 16 ms apart (jumping to waiting timers) until nothing is pending, for at most
    /// `ms`: unlike `settle`, a page that animates forever is fine.
    fn run(host: &mut Headless<App>, ms: f64) {
        let end = host.time_ms() + ms;
        host.frame();
        while host.time_ms() < end {
            match (host.ui.needs_frame(), host.ui.wake_at()) {
                (true, _) => host.frame_after(16.0),
                (false, Some(wake)) => {
                    host.frame_after((wake - host.time_ms()).clamp(1.0, end - host.time_ms() + 1.0))
                }
                (false, None) => return,
            }
        }
    }

    /// Answers the image and asset loads the pages asked for with the files of the app folder,
    /// again while frames ask for more.
    fn deliver(host: &mut Headless<App>) {
        for _ in 0..8 {
            let (images, assets) = (
                host.deliver_images(file).len(),
                host.deliver_assets(file).len(),
            );
            run(host, 2000.0);
            if images + assets == 0 {
                return;
            }
        }
    }

    /// The visible label or button with this text.
    fn showing(host: &Headless<App>, text: &str) -> ControlId {
        let tree = &host.ui.tree;
        let shows = |id: &ControlId| {
            tree.find::<SkiaButton>(*id)
                .is_some_and(|b| b.p.text == text)
                || tree
                    .find::<SkiaLabel>(*id)
                    .is_some_and(|l| l.p.text == text)
        };
        all(host)
            .into_iter()
            .find(shows)
            .unwrap_or_else(|| panic!("nothing shows \"{text}\""))
    }

    /// Scrolls the catalog so the card with this title is inside the window.
    fn scroll_into_view(host: &mut Headless<App>, text: &str) {
        let target = showing(host, text);
        let rect = on_screen(host, target);
        let height = host.rect(host.ui.tree.root().unwrap()).height();
        if rect.top >= 0.0 && rect.bottom <= height {
            return;
        }
        // The scroll is the catalog layer's child.
        let scroll = host.ui.tree.children(host.ui.state.catalog)[0];
        let offset = host
            .ui
            .tree
            .find::<SkiaScroll>(scroll)
            .unwrap()
            .viewport_offset_y();
        host.ui
            .tree
            .cx()
            .scroll_to(scroll, 0.0, offset - (rect.center_y() - height / 2.0), 0);
        host.settle();
    }

    /// Taps the middle of the visible label or button with this text.
    fn tap(host: &mut Headless<App>, text: &str) {
        let rect = on_screen(host, showing(host, text));
        host.tap(rect.center_x(), rect.center_y());
    }

    /// Scrolls the nearest scroll above the visible label or button with this text so it is in
    /// the window, then taps it without `settle`.
    fn tap_on_page(host: &mut Headless<App>, text: &str) {
        into_view(host, text);
        tap_no_settle(host, text);
    }

    /// Scrolls the nearest scroll above the visible label or button with this text so it is in the window.
    fn into_view(host: &mut Headless<App>, text: &str) {
        let target = showing(host, text);
        let height = host.rect(host.ui.tree.root().unwrap()).height();
        let rect = on_screen(host, target);
        if rect.top < 0.0 || rect.bottom > height {
            let mut scroll = host.ui.tree.parent(target);
            while let Some(id) = scroll.filter(|id| host.ui.tree.find::<SkiaScroll>(*id).is_none())
            {
                scroll = host.ui.tree.parent(id);
            }
            let scroll = scroll.expect("a scroll above the control");
            let offset = host
                .ui
                .tree
                .find::<SkiaScroll>(scroll)
                .unwrap()
                .viewport_offset_y();
            host.ui
                .tree
                .cx()
                .scroll_to(scroll, 0.0, offset - (rect.center_y() - height / 2.0), 0);
            run(host, 500.0);
        }
    }

    /// A tap without `settle`, for while an endless animation runs.
    fn tap_no_settle(host: &mut Headless<App>, text: &str) {
        let rect = on_screen(host, showing(host, text));
        let now = host.time_ms();
        host.ui.pointer(
            drawnui::PointerKind::Down,
            rect.center_x(),
            rect.center_y(),
            now,
        );
        host.ui.pointer(
            drawnui::PointerKind::Up,
            rect.center_x(),
            rect.center_y(),
            now,
        );
        host.frame();
    }

    fn shot(host: &mut Headless<App>, name: &str) {
        if let Ok(folder) = std::env::var("HELLORUST_SHOTS") {
            host.save_png(&format!("{folder}/{}.png", name.replace(' ', "")));
        }
    }

    /// The item of the list row under a point of the screen (the gap below a row belongs to it),
    /// and where the middle of that row is.
    fn row_at(host: &Headless<App>, list: Handle<SkiaLayout>, x: f32, y: f32) -> (usize, f32) {
        let tree = &host.ui.tree;
        let cell = tree
            .children(list)
            .iter()
            .map(|cell| (*cell, on_screen(host, *cell)))
            .filter(|(cell, r)| {
                tree.base(*cell).unwrap().p.is_visible && r.left <= x && x < r.right && r.top <= y
            })
            .max_by(|a, b| a.1.top.total_cmp(&b.1.top));
        let (cell, rect) = cell.expect("a row under the point");
        (
            tree.base(cell).unwrap().context_index.unwrap(),
            rect.center_y(),
        )
    }

    /// Taps the middle of the row under a point; returns its item.
    fn tap_row(host: &mut Headless<App>, list: Handle<SkiaLayout>, x: f32, y: f32) -> usize {
        let (item, middle) = row_at(host, list, x, y);
        host.tap(x, middle);
        item
    }

    /// Opens a page from the catalog and delivers what it loads; the page may animate forever.
    /// A tap on a page's empty space or on a card's empty area takes the focus away from a focused
    /// editor; a tap on a button keeps it (Nick, 2026-11-01).
    #[test]
    fn a_tap_away_from_the_editor_takes_its_focus() {
        let mut host = host(700);
        open_page(&mut host, "Editor");
        let editor = all(&host)
            .into_iter()
            .find(|id| host.ui.tree.find::<SkiaEditor>(*id).is_some())
            .unwrap();
        let field = on_screen(&host, editor);
        let tap = |host: &mut Headless<App>, x: f32, y: f32| {
            let t = host.time_ms();
            host.ui.pointer(drawnui::PointerKind::Down, x, y, t);
            host.ui.pointer(drawnui::PointerKind::Up, x, y, t + 50.0);
            for _ in 0..3 {
                host.frame_after(16.0);
            }
        };
        let focus = |host: &mut Headless<App>| {
            host.ui.focus(Some(editor));
            for _ in 0..3 {
                host.frame_after(16.0);
            }
            assert_eq!(host.ui.focused(), Some(editor));
        };
        let button = on_screen(&host, showing(&host, "Set Text"));
        for (what, x, y, keeps) in [
            ("a button", button.center_x(), button.center_y(), true),
            (
                "the card beside the field",
                field.right + 2.0,
                field.bottom + 60.0,
                false,
            ),
            ("the page's edge", 2.0, 400.0, false),
        ] {
            focus(&mut host);
            tap(&mut host, x, y);
            assert_eq!(host.ui.focused() == Some(editor), keeps, "a tap on {what}");
        }
    }

    fn open_page(host: &mut Headless<App>, title: &str) {
        scroll_into_view(host, title);
        tap_no_settle(host, title);
        deliver(host);
        assert!(host.ui.state.route.is_some(), "{title} did not open");
    }

    /// A key pressed and released, with frames after both.
    fn press(host: &mut Headless<App>, key: &'static str) {
        host.ui
            .key(KeyKind::Down, key, "", Modifiers::default(), false);
        host.frame_after(16.0);
        host.ui
            .key(KeyKind::Up, key, "", Modifiers::default(), false);
        host.frame_after(16.0);
    }

    #[test]
    fn catalog_lists_the_react_samples_with_gradient_titles() {
        let host = host(700);
        let titles: Vec<&str> = SAMPLES.iter().map(|s| s.title).collect();
        assert_eq!(titles.len(), 21);
        assert_eq!(
            (titles[0], titles[11], titles[20]),
            ("Recycled cells", "Tooltips & Menus", "Accessibility")
        );
        // Every card title is drawn with one of the six accent gradients, in turn.
        for (i, sample) in SAMPLES.iter().enumerate() {
            let label = showing(&host, sample.title);
            let gradient = host
                .ui
                .tree
                .base(label)
                .unwrap()
                .p
                .fill_gradient
                .clone()
                .expect("a title gradient");
            assert_eq!(
                gradient.colors[0],
                root::title_gradient(i)[0],
                "{}",
                sample.title
            );
        }
    }

    #[test]
    fn menus_page_menu_bar_keys_shortcuts_and_closing_from_outside() {
        let mut host = host(900);
        // The desktop host's keyboard: Tab, the arrows in groups, Enter activates.
        host.ui.set_accessibility_enabled(true);
        host.ui.set_keyboard_navigation(true);
        open_page(&mut host, "Tooltips & Menus");
        showing(&host, "Last command: none");
        let key = |host: &mut Headless<App>, key: &'static str, modifiers: Modifiers| {
            host.ui.key(KeyKind::Down, key, "", modifiers, false);
            host.frame_after(16.0);
            host.ui
                .key(KeyKind::Up, key, "", Modifiers::default(), false);
            host.frame_after(16.0);
        };
        let open = |host: &Headless<App>| host.ui.state.menus_open();
        let keyboard_on = |host: &Headless<App>| {
            host.ui
                .accessibility_focused()
                .and_then(|f| host.ui.tree.base(f))
                .map(|b| b.p.accessibility_label.to_string())
        };
        // Tab to the File title, Enter: File opens, the keyboard on its first line; Down: the
        // second, highlighted too; Right: Edit on its first line; Escape closes it.
        let file = host.ui.state.menus.title(0);
        for _ in 0..40 {
            if host.ui.accessibility_focused() == Some(file) {
                break;
            }
            press(&mut host, "Tab");
        }
        assert_eq!(
            host.ui.accessibility_focused(),
            Some(file),
            "Tab reaches File"
        );
        press(&mut host, "Enter");
        assert_eq!(open(&host), Some(0));
        assert_eq!(keyboard_on(&host).as_deref(), Some("New"));
        assert_eq!(
            host.ui.state.menus_highlighted(),
            Some(0),
            "opened from the keyboard: the first line highlighted"
        );
        press(&mut host, "ArrowDown");
        assert_eq!(keyboard_on(&host).as_deref(), Some("Open…"));
        assert_eq!(
            host.ui.state.menus_highlighted(),
            Some(1),
            "the highlight goes with the keyboard"
        );
        press(&mut host, "ArrowRight");
        assert_eq!(open(&host), Some(1));
        assert_eq!(keyboard_on(&host).as_deref(), Some("Undo"));
        press(&mut host, "Escape");
        assert_eq!(open(&host), None, "Escape closes the menu");
        assert_eq!(
            host.ui.accessibility_focused(),
            Some(host.ui.state.menus.title(1)),
            "the keyboard is back on Edit"
        );
        // Down, Enter picks.
        key(
            &mut host,
            "KeyF",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        );
        press(&mut host, "ArrowDown");
        press(&mut host, "Enter");
        assert_eq!(open(&host), None);
        showing(&host, "Last command: File › Open… (Ctrl+O)");
        // Alt+F opens File with its first line ready; Down, Enter picks the second.
        key(
            &mut host,
            "KeyF",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        );
        assert_eq!(open(&host), Some(0));
        press(&mut host, "ArrowDown");
        press(&mut host, "Enter");
        assert_eq!(open(&host), None);
        showing(&host, "Last command: File › Open… (Ctrl+O)");
        // Right goes to the next menu; Escape closes.
        key(
            &mut host,
            "KeyF",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        );
        press(&mut host, "ArrowRight");
        assert_eq!(open(&host), Some(1));
        press(&mut host, "Escape");
        assert_eq!(open(&host), None);
        // The shortcuts work with the menus closed.
        key(
            &mut host,
            "KeyS",
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );
        showing(&host, "Last command: File › Save (Ctrl+S)");
        key(&mut host, "F1", Modifiers::default());
        showing(&host, "Last command: Help › Documentation (F1)");
        // A click on a title opens its menu; a press outside closes it and the title unselects.
        let title = on_screen(&host, host.ui.state.menus.title(2));
        tap_at(&mut host, title.center_x(), title.center_y());
        assert_eq!(open(&host), Some(2));
        let heading = on_screen(&host, showing(&host, "Tooltips & Menus"));
        tap_at(&mut host, heading.center_x(), heading.center_y());
        assert_eq!(
            open(&host),
            None,
            "closed from outside: the title unselects"
        );
        // A right click on "Choose a fruit" opens the page's context menu only, not the dropdown.
        host.settle();
        host.popup_windows(true);
        let fruit = on_screen(
            &host,
            all(&host)
                .into_iter()
                .find(|id| {
                    host.ui
                        .tree
                        .base(*id)
                        .is_some_and(|b| b.p.accessibility_label == "Choose a fruit")
                })
                .unwrap(),
        );
        assert!(host.right_click(fruit.center_x(), fruit.center_y()));
        host.settle();
        let requests = host.popup_window_requests();
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0].point, "the context menu, opened at the click");
        // The dropdown open, then a context menu elsewhere: only the context menu stays, also from
        // the Menu key (no press closes the dropdown first).
        for keyboard in [false, true] {
            host.press_key("Escape");
            host.settle();
            host.tap(fruit.center_x(), fruit.center_y());
            host.settle();
            assert_eq!(host.popup_window_requests().len(), 1, "the dropdown");
            let (x, y) = (fruit.right + 200.0, fruit.center_y());
            match keyboard {
                false => assert!(host.right_click(x, y)),
                true => assert!(host.ui.context_menu(
                    x,
                    y,
                    drawnui::ContextMenuSource::Keyboard,
                    host.time_ms()
                )),
            }
            host.settle();
            let requests = host.popup_window_requests();
            assert_eq!(requests.len(), 1, "keyboard {keyboard}: {requests:?}");
            assert!(requests[0].point, "keyboard {keyboard}: the context menu");
        }
    }

    /// The Tooltips & Menus page with popup windows on, as on a desktop: the host shows every menu
    /// in a window of its own under its title.
    fn menus_in_windows() -> Headless<App> {
        let mut host = host(900);
        host.ui.set_accessibility_enabled(true);
        host.ui.set_keyboard_navigation(true);
        open_page(&mut host, "Tooltips & Menus");
        host.popup_windows(true);
        host
    }

    /// Frames, the host placing the menu windows it was asked for.
    fn bar_frames(host: &mut Headless<App>) {
        for _ in 0..4 {
            for r in host.popup_window_requests() {
                host.place_popup_window(
                    r.id,
                    r.size.width,
                    r.size.height,
                    1.0,
                    Point::new(r.anchor.left, r.anchor.bottom),
                );
            }
            host.frame_after(16.0);
        }
    }

    fn bar_press(host: &mut Headless<App>, key: &'static str) {
        host.ui
            .key(KeyKind::Down, key, "", Modifiers::default(), false);
        host.ui
            .key(KeyKind::Up, key, "", Modifiers::default(), false);
        bar_frames(host);
    }

    fn alt_alone(host: &mut Headless<App>) {
        host.ui.key(
            KeyKind::Down,
            "AltLeft",
            "",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            false,
        );
        host.ui
            .key(KeyKind::Up, "AltLeft", "", Modifiers::default(), false);
        bar_frames(host);
    }

    /// The bar's place: the title the keyboard is on, the open menu, its lit line.
    fn bar_at(host: &Headless<App>) -> (Option<usize>, Option<usize>, Option<usize>) {
        (
            host.ui.state.menus.bar_title(),
            host.ui.state.menus_open(),
            host.ui.state.menus_highlighted(),
        )
    }

    /// Recent with nothing in it is dimmed (native menus): the arrows pass it and Right on the
    /// menu goes on to Help.
    #[test]
    fn app_menu_right_passes_an_empty_recent() {
        let mut host = app_host(1000, 900);
        host.popup_windows(true);
        bar_frames(&mut host);
        let file = on_screen(&host, host.ui.state.app_menu.title_handle(0));
        tap_at(&mut host, file.center_x(), file.center_y());
        bar_frames(&mut host);
        assert_eq!(host.ui.state.app_menu.open_menu(), Some(0));
        bar_press(&mut host, "ArrowDown");
        let menu = &host.ui.state.app_menu;
        assert_eq!(
            menu.lit().map(|i| menu.line_texts()[i].clone()).as_deref(),
            Some("Save screenshot"),
            "Down skips the dimmed Recent"
        );
        bar_press(&mut host, "ArrowRight");
        assert_eq!(
            host.ui.state.app_menu.open_menu(),
            Some(1),
            "Right opened Help"
        );
    }

    /// The keyboard on the bar (Alt alone): a real mouse move takes the highlight back, and the title
    /// under the mouse lights (desktop menu bar rule).
    #[test]
    fn app_menu_title_hover_after_the_keyboard() {
        let mut host = app_host(1000, 900);
        bar_frames(&mut host);
        alt_alone(&mut host);
        let help = on_screen(&host, host.ui.state.app_menu.title_handle(1));
        host.hover(help.center_x() - 6.0, help.center_y());
        host.hover(help.center_x(), help.center_y());
        bar_frames(&mut host);
        let id: drawnui::ControlId = host.ui.state.app_menu.title_handle(1).into();
        let fill = host.ui.tree.base(id).unwrap().p.background_color;
        assert!(
            fill.is_some_and(|c| c != drawnui::prelude::Color::TRANSPARENT),
            "Help lights under the mouse: {fill:?}"
        );
    }

    /// Every dropdown line is the same height, a line that leads further included.
    #[test]
    fn app_menu_lines_are_one_height() {
        let mut host = app_host(1000, 900);
        open_page(&mut host, "Recycled cells");
        alt_key(&mut host, "KeyF");
        let m = &host.ui.state.app_menu;
        let heights: Vec<f32> = (0..m.line_texts().len())
            .filter(|i| !m.line_texts()[*i].is_empty())
            .map(|i| host.rect(m.line_handle(i)).height())
            .collect();
        assert!(
            heights.windows(2).all(|w| w[0] == w[1]),
            "{:?} {heights:?}",
            m.line_texts()
        );
    }

    /// Alt + a letter: the app menu bar opens that menu.
    fn alt_key(host: &mut Headless<App>, key: &'static str) {
        host.ui.key(
            KeyKind::Down,
            key,
            "",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            false,
        );
        host.ui
            .key(KeyKind::Up, key, "", Modifiers::default(), false);
        bar_frames(host);
    }

    fn app_host(width: i32, height: i32) -> Headless<App> {
        let mut host = host_sized(width, height);
        host.ui.set_accessibility_enabled(true);
        host.ui.set_keyboard_navigation(true);
        host
    }

    /// File: Home, Recent, Save screenshot, Exit. Recent lists the screens opened, newest first;
    /// before any it is dimmed, and Right goes on to Help. Home goes back to the catalog.
    #[test]
    fn app_menu_file_recent_and_home() {
        let mut host = app_host(1000, 900);
        alt_key(&mut host, "KeyF");
        let menu = &host.ui.state.app_menu;
        assert_eq!(menu.open_menu(), Some(0));
        assert_eq!(
            menu.line_texts(),
            ["Home", "Recent", "Save screenshot", "Exit"]
        );
        assert_eq!(
            menu.lit(),
            Some(2),
            "Home and an empty Recent are dimmed on the catalog"
        );
        bar_press(&mut host, "ArrowRight");
        assert_eq!(
            host.ui.state.app_menu.open_menu(),
            Some(1),
            "Right went on to Help"
        );
        bar_press(&mut host, "Escape");
        for title in ["Recycled cells", "Uneven cells"] {
            open_page(&mut host, title);
            // File › Home.
            alt_key(&mut host, "KeyF");
            assert_eq!(
                host.ui.state.app_menu.lit(),
                Some(0),
                "Home usable on a screen"
            );
            bar_press(&mut host, "Enter");
            deliver(&mut host);
            assert_eq!(host.ui.state.route, None, "Home: the catalog");
        }
        assert_eq!(host.ui.state.app_menu.recent(), ["uneven", "cells"]);
        alt_key(&mut host, "KeyF");
        assert_eq!(
            host.ui.state.app_menu.lit(),
            Some(1),
            "Recent, Home dimmed on the catalog"
        );
        bar_press(&mut host, "ArrowRight");
        let menu = &host.ui.state.app_menu;
        assert_eq!(
            menu.sub_texts().as_deref(),
            Some(&["Uneven cells".to_owned(), "Recycled cells".to_owned()][..]),
            "newest first, beside the menu"
        );
        assert_eq!(
            (menu.open_menu(), menu.in_sub(), menu.sub_lit()),
            (Some(0), true, Some(0)),
            "the menu stays, the keyboard in the submenu"
        );
        bar_press(&mut host, "ArrowDown");
        bar_press(&mut host, "Enter");
        deliver(&mut host);
        assert_eq!(host.ui.state.route, Some("cells"));
        assert_eq!(
            (
                host.ui.state.app_menu.open_menu(),
                host.ui.state.app_menu.sub_texts()
            ),
            (None, None),
            "the bar let go"
        );
    }

    /// Recent's submenu opens beside its line in its own popup, on a real mouse move, and the menu
    /// stays open; a move onto another line closes it; a click opens it too (C# AppMenuBar,
    /// DrawnCPC menu.rs).
    #[test]
    fn app_menu_submenu_opens_beside_its_line_under_the_mouse() {
        let mut host = app_host(1000, 900);
        for title in ["Recycled cells", "Uneven cells"] {
            open_page(&mut host, title);
            alt_key(&mut host, "KeyF");
            bar_press(&mut host, "Enter");
            deliver(&mut host);
        }
        let file = on_screen(&host, host.ui.state.app_menu.title_handle(0));
        tap_at(&mut host, file.center_x(), file.center_y());
        bar_frames(&mut host);
        let recent = on_screen(&host, host.ui.state.app_menu.line_handle(1));
        host.hover(recent.center_x() - 6.0, recent.center_y());
        host.hover(recent.center_x(), recent.center_y());
        bar_frames(&mut host);
        let menu = &host.ui.state.app_menu;
        assert_eq!(
            menu.sub_texts().map(|t| t.len()),
            Some(2),
            "the submenu opened under the mouse"
        );
        assert_eq!(menu.open_menu(), Some(0), "the menu stays open");
        let first = on_screen(&host, menu.sub_line_handle(0));
        assert!(
            (first.left - recent.right).abs() <= 1.5,
            "beside the menu: submenu line {first:?}, its line {recent:?}"
        );
        assert!(
            (first.top - recent.top).abs() <= 0.5,
            "level with its line: {first:?} {recent:?}"
        );
        // The mouse onto another line: the submenu closes, the menu stays.
        let exit = on_screen(&host, host.ui.state.app_menu.line_handle(3));
        host.hover(exit.center_x(), exit.center_y());
        bar_frames(&mut host);
        assert_eq!(
            (
                host.ui.state.app_menu.sub_texts(),
                host.ui.state.app_menu.open_menu()
            ),
            (None, Some(0))
        );
        // A click on Recent opens it as well.
        tap_at(&mut host, recent.center_x(), recent.center_y());
        bar_frames(&mut host);
        assert!(
            host.ui.state.app_menu.sub_texts().is_some(),
            "a click opened it"
        );
        // A click on a submenu line runs it; the bar lets go.
        let line = on_screen(&host, host.ui.state.app_menu.sub_line_handle(1));
        host.hover(line.center_x(), line.center_y());
        tap_at(&mut host, line.center_x(), line.center_y());
        deliver(&mut host);
        assert_eq!(host.ui.state.route, Some("cells"));
        assert_eq!(host.ui.state.app_menu.open_menu(), None);
    }

    /// In the submenu: Left and Escape close it alone, the keyboard back on its line; one selection
    /// at a time (its lit line blue, the owner line light, the File title gray).
    #[test]
    fn app_menu_submenu_keys_and_one_selection() {
        let mut host = app_host(1000, 900);
        open_page(&mut host, "Recycled cells");
        alt_key(&mut host, "KeyF");
        bar_press(&mut host, "ArrowDown");
        assert_eq!(host.ui.state.app_menu.lit(), Some(1), "Recent");
        let color = |host: &Headless<App>, id: ControlId| {
            host.ui.tree.base(id).and_then(|b| b.p.background_color)
        };
        for close in ["ArrowLeft", "Escape"] {
            bar_press(&mut host, "ArrowRight");
            let m = &host.ui.state.app_menu;
            assert_eq!((m.in_sub(), m.sub_lit()), (true, Some(0)), "Right went in");
            let (title, owner, lit) = (m.title_handle(0), m.line_handle(1), m.sub_line_handle(0));
            assert_eq!(
                color(&host, lit),
                Some(crate::hex(0x0D6EFD)),
                "the lit submenu line is blue"
            );
            assert_eq!(
                color(&host, owner),
                Some(crate::hex(0x343B52)),
                "the owner line light"
            );
            assert_ne!(
                color(&host, title),
                Some(crate::hex(0x0D6EFD)),
                "the title gives up the blue"
            );
            bar_press(&mut host, close);
            let m = &host.ui.state.app_menu;
            assert_eq!(
                (m.sub_texts(), m.open_menu(), m.lit(), m.in_sub()),
                (None, Some(0), Some(1), false),
                "{close} closed the submenu alone"
            );
        }
        bar_press(&mut host, "Escape");
        assert_eq!(
            host.ui.state.app_menu.open_menu(),
            None,
            "Escape on the menu closes it"
        );
    }

    /// Help › About: the dialog shows, Enter on its OK closes it.
    #[test]
    fn app_menu_about() {
        let mut host = app_host(1000, 900);
        alt_key(&mut host, "KeyH");
        assert_eq!(host.ui.state.app_menu.line_texts(), ["About"]);
        bar_press(&mut host, "Enter");
        deliver(&mut host);
        assert!(host.ui.state.app_menu.about());
        host.frame_after(drawnui::ACCESSIBILITY_INTERVAL_MS);
        assert!(
            host.ui
                .accessibility_nodes()
                .iter()
                .any(|n| n.label == "OK"),
            "the dialog's OK"
        );
        bar_press(&mut host, "Enter");
        deliver(&mut host);
        assert!(!host.ui.state.app_menu.about(), "Enter closed it");
    }

    /// A narrow window: the hamburger opens a drawer over the window's full height with every
    /// menu's lines in one list; a picked line closes it.
    #[test]
    fn app_menu_drawer_on_a_narrow_window() {
        let mut host = app_host(400, 800);
        assert!(host.ui.state.app_menu.narrow());
        let burger = on_screen(&host, host.ui.state.app_menu.hamburger_handle());
        tap_at(&mut host, burger.center_x(), burger.center_y());
        deliver(&mut host);
        let menu = &host.ui.state.app_menu;
        assert!(menu.drawer_open());
        assert_eq!(
            menu.line_texts(),
            ["Home", "Recent", "Save screenshot", "Exit", "About"]
        );
        let drawer = host.rect(menu.drawer_handle());
        assert_eq!(
            (drawer.top, drawer.height()),
            (0.0, 800.0),
            "the window's full height"
        );
        let about = on_screen(&host, host.ui.state.app_menu.line_handle(4));
        tap_at(&mut host, about.center_x(), about.center_y());
        deliver(&mut host);
        assert!(
            !host.ui.state.app_menu.drawer_open(),
            "a picked line closes it"
        );
        assert!(host.ui.state.app_menu.about());
    }

    /// Save screenshot's answer comes from its writing thread through the mailbox: a toast with the
    /// path (backslashes kept), and no frames asked for while waiting.
    #[test]
    fn app_menu_screenshot_answer_shows_a_toast() {
        let mut host = app_host(1000, 900);
        host.settle();
        assert!(!host.ui.needs_frame(), "nothing waits");
        let waker = host.ui.waker();
        host.ui
            .state
            .app_menu
            .answer_from_a_thread(r"Screenshot saved to C:\Pictures\DrawnUI_b.png", &waker);
        assert!(host.ui.needs_frame(), "the thread's answer wakes a frame");
        for _ in 0..3 {
            host.frame_after(16.0);
        }
        let shell = host.ui.tree.find::<SkiaShell>(host.ui.state.shell).unwrap();
        assert_eq!(shell.toasts_count(), 1, "the toast shows");
    }

    /// On a phone the bar sits under the status bar (the top safe area): a press on the bar keeps
    /// the keyboard on it, a press under it lets go.
    #[test]
    fn app_menu_press_on_the_bar_under_a_safe_area_keeps_it() {
        let mut host = app_host(400, 800);
        drawnui::App::safe_insets(&mut host.ui, Thickness::new(0.0, 24.0, 0.0, 0.0));
        bar_frames(&mut host);
        alt_alone(&mut host);
        assert!(host.ui.state.app_menu.bar_title().is_some());
        // On the bar, 20 points below its top (24 + 20): the bar keeps the keyboard.
        tap_at(&mut host, 300.0, 44.0);
        assert!(
            host.ui.state.app_menu.bar_title().is_some(),
            "a press on the bar"
        );
        tap_at(&mut host, 300.0, 400.0);
        assert_eq!(host.ui.state.app_menu.bar_title(), None, "a press under it");
    }

    /// The keyboard on the app bar (Alt alone) lets go on a press off it, on Tab, and when the
    /// window loses the keyboard.
    #[test]
    fn app_menu_bar_lets_go_of_the_keyboard() {
        let mut host = app_host(1000, 900);
        alt_alone(&mut host);
        assert_eq!(host.ui.state.app_menu.bar_title(), Some(0));
        tap_at(&mut host, 500.0, 600.0);
        assert_eq!(
            host.ui.state.app_menu.bar_title(),
            None,
            "a press off the bar"
        );
        alt_alone(&mut host);
        bar_press(&mut host, "Tab");
        assert_eq!(host.ui.state.app_menu.bar_title(), None, "Tab");
        let on = host
            .ui
            .accessibility_focused()
            .expect("the keyboard went on");
        assert_ne!(on, host.ui.state.app_menu.title_handle(0));
        assert_ne!(on, host.ui.state.app_menu.title_handle(1));
        alt_alone(&mut host);
        drawnui::App::window_focus(&mut host.ui, false);
        bar_frames(&mut host);
        assert_eq!(
            host.ui.state.app_menu.bar_title(),
            None,
            "the window lost the keyboard"
        );
    }

    /// A screen reader moving its cursor off the bar (no key pressed) lets the bar go at once; the
    /// cursor stays where it went (C# OnFocusMoved).
    #[test]
    fn app_menu_bar_lets_go_when_a_screen_reader_moves_off_it() {
        let mut host = app_host(1000, 900);
        host.ui.set_accessibility_enabled(true);
        alt_alone(&mut host);
        assert_eq!(host.ui.state.app_menu.bar_title(), Some(0));
        host.frame_after(drawnui::ACCESSIBILITY_INTERVAL_MS);
        let titles: Vec<ControlId> = (0..2)
            .map(|i| host.ui.state.app_menu.title_handle(i).into())
            .collect();
        let node = host
            .ui
            .accessibility_nodes()
            .iter()
            .find(|n| n.can_interact && !titles.contains(&n.control))
            .map(|n| (n.id, n.control))
            .expect("a page control");
        drawnui::App::accessibility_focus(&mut host.ui, node.0, true);
        bar_frames(&mut host);
        assert_eq!(host.ui.state.app_menu.bar_title(), None, "the bar let go");
        assert_eq!(
            host.ui.accessibility_focused(),
            Some(node.1),
            "the cursor stays where it went"
        );
    }

    /// The keyboard on the bar (Alt alone) lets go on a click off its titles, which still reaches
    /// what is under it, and when the window loses the keyboard, as native menu bars do.
    #[test]
    fn menus_page_a_click_off_the_bar_or_leaving_the_window_takes_the_keyboard_off_it() {
        let mut host = menus_in_windows();
        alt_alone(&mut host);
        assert_eq!(bar_at(&host), (Some(0), None, None));
        let file = on_screen(&host, host.ui.state.menus.title(0));
        tap_at(&mut host, file.left + 4.0, file.bottom + 300.0);
        bar_frames(&mut host);
        assert_eq!(bar_at(&host), (None, None, None), "a click off the bar");
        // Keys are the page's again: Left does not light a title.
        bar_press(&mut host, "ArrowLeft");
        assert_eq!(bar_at(&host), (None, None, None));
        alt_alone(&mut host);
        assert_eq!(bar_at(&host), (Some(0), None, None));
        drawnui::App::window_focus(&mut host.ui, false);
        bar_frames(&mut host);
        assert_eq!(
            bar_at(&host),
            (None, None, None),
            "the window lost the keyboard"
        );
        drawnui::App::window_focus(&mut host.ui, true);
        bar_frames(&mut host);
        assert_eq!(bar_at(&host), (None, None, None));
        // The click that takes the keyboard off the bar still presses the button under it.
        alt_alone(&mut host);
        host.frame_after(drawnui::ACCESSIBILITY_INTERVAL_MS);
        let fruit = host
            .ui
            .accessibility_nodes()
            .iter()
            .find(|n| n.label == "Choose a fruit")
            .map(|n| n.control)
            .expect("the dropdown button");
        let at = on_screen(&host, fruit);
        tap_at(&mut host, at.center_x(), at.center_y());
        bar_frames(&mut host);
        host.frame_after(drawnui::ACCESSIBILITY_INTERVAL_MS);
        assert_eq!(bar_at(&host), (None, None, None));
        assert!(
            host.ui
                .accessibility_nodes()
                .iter()
                .any(|n| n.label == "Apple"),
            "the dropdown opened"
        );
    }

    /// Tab from the bar (Alt alone) takes the keyboard off it to the next control, which keeps it:
    /// no title stays lit, no give-back; Enter there presses that control.
    #[test]
    fn menus_page_tab_takes_the_keyboard_off_the_bar_to_the_next_control() {
        let mut host = menus_in_windows();
        alt_alone(&mut host);
        assert_eq!(bar_at(&host), (Some(0), None, None));
        bar_press(&mut host, "Tab");
        assert_eq!(bar_at(&host), (None, None, None), "Tab left the bar");
        let titles: Vec<ControlId> = (0..4)
            .map(|i| host.ui.state.menus.title(i).into())
            .collect();
        let on = host
            .ui
            .accessibility_focused()
            .expect("the keyboard is on the next control");
        assert!(!titles.contains(&on), "not on a title");
        bar_press(&mut host, "Enter");
        assert_eq!(
            bar_at(&host),
            (None, None, None),
            "Enter pressed that control, the bar stayed off"
        );
    }

    /// The menu bar works from the keyboard alone, as Windows menus (the designer's menu bar).
    #[test]
    fn menus_page_menu_bar_from_the_keyboard_alone() {
        let mut host = menus_in_windows();
        let reader_on = |host: &Headless<App>| {
            host.ui
                .accessibility_focused()
                .and_then(|f| host.ui.tree.base(f))
                .map(|b| b.p.accessibility_label.to_string())
        };
        // Alt alone: the keyboard on the bar, on File, nothing open.
        alt_alone(&mut host);
        assert_eq!(bar_at(&host), (Some(0), None, None));
        assert_eq!(reader_on(&host).as_deref(), Some("File"));
        // Left and Right go round the titles.
        bar_press(&mut host, "ArrowRight");
        assert_eq!(host.ui.state.menus.bar_title(), Some(1));
        bar_press(&mut host, "ArrowLeft");
        bar_press(&mut host, "ArrowLeft");
        assert_eq!(host.ui.state.menus.bar_title(), Some(3));
        bar_press(&mut host, "ArrowRight");
        // Down opens File on its first line; Down goes round its four lines, Up back round, Home.
        bar_press(&mut host, "ArrowDown");
        assert_eq!(bar_at(&host), (None, Some(0), Some(0)));
        for want in [1, 2, 3, 0] {
            bar_press(&mut host, "ArrowDown");
            assert_eq!(host.ui.state.menus_highlighted(), Some(want));
        }
        bar_press(&mut host, "ArrowUp");
        assert_eq!(host.ui.state.menus_highlighted(), Some(3));
        bar_press(&mut host, "Home");
        assert_eq!(host.ui.state.menus_highlighted(), Some(0));
        // Right: the next menu on its first line; Left: the one before.
        bar_press(&mut host, "ArrowRight");
        assert_eq!(bar_at(&host), (None, Some(1), Some(0)));
        bar_press(&mut host, "ArrowLeft");
        assert_eq!(bar_at(&host), (None, Some(0), Some(0)));
        // Escape closes the menu, the keyboard stays on its title; Escape again leaves the bar.
        bar_press(&mut host, "Escape");
        assert_eq!(bar_at(&host), (Some(0), None, None));
        bar_press(&mut host, "Escape");
        assert_eq!(bar_at(&host), (None, None, None));
        // Alt+V opens View on its first line; Enter runs it and everything closes.
        host.ui.key(
            KeyKind::Down,
            "KeyV",
            "",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            false,
        );
        host.ui
            .key(KeyKind::Up, "KeyV", "", Modifiers::default(), false);
        bar_frames(&mut host);
        assert_eq!(bar_at(&host), (None, Some(2), Some(0)));
        bar_press(&mut host, "Enter");
        assert_eq!(bar_at(&host), (None, None, None));
        showing(&host, "Last command: View › Zoom in (Ctrl+=)");
        // A menu the mouse opened walks with the keys too; Alt leaves the bar.
        let help = on_screen(&host, host.ui.state.menus.title(3));
        tap_at(&mut host, help.center_x(), help.center_y());
        bar_frames(&mut host);
        assert_eq!(bar_at(&host), (None, Some(3), None));
        bar_press(&mut host, "ArrowDown");
        assert_eq!(host.ui.state.menus_highlighted(), Some(0));
        alt_alone(&mut host);
        assert_eq!(bar_at(&host), (None, None, None));
        // Screen readers: the bar, its titles (View reads expanded) and the reader on the lit line.
        alt_alone(&mut host);
        bar_press(&mut host, "ArrowRight");
        bar_press(&mut host, "ArrowRight");
        bar_press(&mut host, "Enter");
        host.frame_after(drawnui::ACCESSIBILITY_INTERVAL_MS);
        let nodes = host.ui.accessibility_nodes().to_vec();
        assert!(
            nodes
                .iter()
                .any(|n| n.role == Aria::MENU_BAR && n.label == "Menu bar")
        );
        assert!(
            nodes.iter().any(|n| n.role == Aria::MENU_ITEM
                && n.label == "View"
                && n.is_expanded == Some(true)),
            "View reads expanded"
        );
        assert!(nodes.iter().any(|n| n.role == Aria::MENU_ITEM
            && n.label == "File"
            && n.is_expanded == Some(false)));
        assert_eq!(reader_on(&host).as_deref(), Some("Zoom in"));
        bar_press(&mut host, "ArrowDown");
        assert_eq!(
            reader_on(&host).as_deref(),
            Some("Zoom out"),
            "the reader follows the lit line"
        );
        bar_press(&mut host, "Escape");
        bar_press(&mut host, "Escape");
    }

    /// The keyboard's place reads selected; a mouse resting on the bar moves nothing; a real move of
    /// the mouse takes over again.
    #[test]
    fn menus_page_keyboard_place_reads_selected_and_a_resting_mouse_moves_nothing() {
        let mut host = menus_in_windows();
        let edit = on_screen(&host, host.ui.state.menus.title(1));
        host.hover(edit.center_x(), edit.center_y());
        bar_frames(&mut host);
        alt_alone(&mut host);
        let mut seen = vec![host.ui.state.menus.bar_title()];
        for _ in 0..4 {
            bar_press(&mut host, "ArrowRight");
            seen.push(host.ui.state.menus.bar_title());
        }
        assert_eq!(
            seen,
            [Some(0), Some(1), Some(2), Some(3), Some(0)],
            "Right goes round all four"
        );
        let mut seen = vec![];
        for _ in 0..4 {
            bar_press(&mut host, "ArrowLeft");
            seen.push(host.ui.state.menus.bar_title());
        }
        assert_eq!(seen, [Some(3), Some(2), Some(1), Some(0)], "Left too");
        // File reads selected; Edit under the resting mouse is not lit.
        let fill = |host: &mut Headless<App>, menu: usize| {
            let r = on_screen(host, host.ui.state.menus.title(menu));
            host.pixel((r.left + 4.0) as i32, r.center_y() as i32)
        };
        let near = |a: Color, b: Color| {
            (a.r() as i32 - b.r() as i32).abs()
                + (a.g() as i32 - b.g() as i32).abs()
                + (a.b() as i32 - b.b() as i32).abs()
                < 12
        };
        let selected = menus::SELECTED;
        assert!(
            near(fill(&mut host, 0), selected),
            "File reads selected: {:?}",
            fill(&mut host, 0)
        );
        assert!(
            !near(fill(&mut host, 1), selected),
            "Edit under the resting mouse: {:?}",
            fill(&mut host, 1)
        );
        assert!(host.ui.state.menus.keys());
        // With a menu open, Right and Left go round all four, the mouse resting on Edit.
        bar_press(&mut host, "ArrowDown");
        let mut seen = vec![host.ui.state.menus_open()];
        for _ in 0..4 {
            bar_press(&mut host, "ArrowRight");
            seen.push(host.ui.state.menus_open());
        }
        assert_eq!(
            seen,
            [Some(0), Some(1), Some(2), Some(3), Some(0)],
            "with a menu open too"
        );
        for want in [3, 2, 1, 0] {
            bar_press(&mut host, "ArrowLeft");
            assert_eq!(
                host.ui.state.menus_open(),
                Some(want),
                "Left with a menu open"
            );
        }
        assert!(near(fill(&mut host, 0), selected), "the open menu's title");
        assert_eq!(host.ui.state.menus_highlighted(), Some(0));
        // A real move of the mouse onto View takes over: View opens, the keyboard lets go.
        let view = on_screen(&host, host.ui.state.menus.title(2));
        host.hover(view.center_x(), view.center_y());
        bar_frames(&mut host);
        assert_eq!(
            host.ui.state.menus_open(),
            Some(2),
            "a real move over View opens it"
        );
        assert!(!host.ui.state.menus.keys());
        bar_press(&mut host, "Escape");
        bar_press(&mut host, "Escape");
    }

    /// A game page turns arrows-start off: with the desktop's keyboard navigation on, the first arrow
    /// only walks the warrior; back on the catalog the arrows start keyboard navigation again.
    #[test]
    fn a_game_page_owns_its_arrows_with_keyboard_navigation_on() {
        let mut host = host(1400);
        host.ui.set_accessibility_enabled(true);
        host.ui.set_keyboard_navigation(true);
        open_page(&mut host, "Sprites");
        press(&mut host, "ArrowRight");
        run(&mut host, 400.0);
        assert_eq!(host.ui.state.sprites.col, 2, "the warrior walked");
        assert!(
            host.ui.has_no_keyboard_focus(),
            "the arrow started no keyboard navigation"
        );
        // Home: the catalog's arrows start navigation.
        let home = all(&host)
            .into_iter()
            .filter(|id| {
                host.ui
                    .tree
                    .find::<SkiaButton>(*id)
                    .is_some_and(|b| b.p.text == "Home")
            })
            .last()
            .expect("the Home button");
        let rect = on_screen(&host, home);
        tap_at(&mut host, rect.center_x(), rect.center_y());
        host.settle();
        press(&mut host, "ArrowDown");
        assert!(
            !host.ui.has_no_keyboard_focus(),
            "on the catalog the first arrow starts keyboard navigation"
        );
    }

    /// A tap at a canvas point, with frames after it.
    fn tap_at(host: &mut Headless<App>, x: f32, y: f32) {
        let t = host.time_ms();
        host.ui.pointer(drawnui::PointerKind::Down, x, y, t);
        host.ui.pointer(drawnui::PointerKind::Up, x, y, t + 50.0);
        for _ in 0..3 {
            host.frame_after(16.0);
        }
    }

    #[test]
    fn keyboard_page_shows_keys_modifiers_and_typed_text() {
        let mut host = host(900);
        open_page(&mut host, "Keyboard Input");
        showing(&host, "Keyboard input ready");
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        host.ui.key(KeyKind::Down, "KeyA", "", shift, false);
        host.ui.key(KeyKind::Char, "", "A", shift, false);
        host.frame_after(16.0);
        showing(&host, "Keyboard probe live");
        showing(&host, "Last key: down KeyA");
        showing(&host, "Modifiers: shift true, ctrl false, alt false");
        showing(&host, "KeyChar (printable, no Ctrl/Alt): \"A\"");
        host.ui
            .key(KeyKind::Up, "KeyA", "", Modifiers::default(), false);
        host.frame_after(16.0);
        showing(&host, "Last key: up KeyA");
        showing(&host, "Modifiers: shift false, ctrl false, alt false");
        // Recent events, newest first.
        showing(&host, "up KeyA");
        showing(&host, "down KeyA");
        shot(&mut host, "Keyboard Input keys");
    }

    #[test]
    fn sprites_warrior_walks_with_the_keys_and_attacks() {
        let mut host = host(1400);
        open_page(&mut host, "Sprites");
        assert!(
            host.ui.state.sprites.info.starts_with("8 frames"),
            "{}",
            host.ui.state.sprites.info
        );
        let player = host.ui.state.sprites.player;
        press(&mut host, "ArrowRight");
        run(&mut host, 400.0);
        let page = &host.ui.state.sprites;
        assert_eq!(
            (page.col, page.row, page.warrior),
            (2, 1, sprites::Warrior::IdleRight)
        );
        assert_eq!(host.ui.tree.base(player).unwrap().p.translation_x, 128.0);
        // A left key turns the warrior: its sheet is mirrored.
        press(&mut host, "KeyA");
        run(&mut host, 400.0);
        let page = &host.ui.state.sprites;
        assert_eq!((page.col, page.warrior), (1, sprites::Warrior::IdleLeft));
        assert_eq!(host.ui.tree.base(player).unwrap().p.scale_x, -1.0);
        // Space attacks for half a second, then the warrior stands again.
        press(&mut host, "Space");
        assert_eq!(host.ui.state.sprites.warrior, sprites::Warrior::WarLeft);
        shot(&mut host, "Sprites attack");
        run(&mut host, 600.0);
        assert_eq!(host.ui.state.sprites.warrior, sprites::Warrior::IdleLeft);
        // The edge stops the walk.
        press(&mut host, "ArrowUp");
        run(&mut host, 400.0);
        press(&mut host, "ArrowUp");
        run(&mut host, 400.0);
        assert_eq!(host.ui.state.sprites.row, 0);
    }

    /// The cards from the DrawnUI .NET demo: the Arabic paragraph draws with the Arabic font
    /// (shaped, right to left) and the emoji of the spans with the emoji font.
    #[test]
    fn text_shaped_cards_use_their_fonts() {
        let mut host = host_sized(1000, 3600);
        open_page(&mut host, "Text");
        let label_with = |host: &Headless<App>, start: &str| {
            let has = |l: &SkiaLabel| {
                l.p.text.starts_with(start) || l.runs().any(|r| r.text.starts_with(start))
            };
            all(host)
                .into_iter()
                .find(|id| host.ui.tree.find::<SkiaLabel>(*id).is_some_and(has))
                .unwrap_or_else(|| panic!("no label with \"{start}\""))
        };
        let arabic = label_with(&host, "\u{0645}\u{0631}\u{062D}\u{0628}\u{064B}\u{0627}");
        let arabic = host.ui.tree.find::<SkiaLabel>(arabic).unwrap();
        assert_eq!(arabic.lines_count(), 5);
        let plain: Vec<_> = arabic
            .runs()
            .filter(|r| !r.text.trim().is_empty() && r.fallback != 1)
            .map(|r| r.text.escape_unicode().to_string())
            .collect();
        assert!(
            plain.is_empty(),
            "Arabic words without the Arabic font: {plain:?}"
        );
        let spans = label_with(&host, "ANY");
        let spans = host.ui.tree.find::<SkiaLabel>(spans).unwrap();
        assert!(
            spans
                .runs()
                .any(|r| r.text.contains('\u{1F64E}') && r.fallback == 1),
            "the emoji without the emoji font"
        );
        shot(&mut host, "Text shaped");
    }

    /// The Masonry card: twelve tiles in three columns, each under the shortest column, so the
    /// masonry is shorter than the same tiles in a Split 3 wrap (rows as tall as their tallest tile).
    #[test]
    fn layouts_masonry_fills_the_shortest_column() {
        let mut host = host(4200);
        open_page(&mut host, "Layouts");
        let content = |host: &Headless<App>, title: &str| {
            let stack = host.ui.tree.parent(showing(host, title)).unwrap();
            host.ui.tree.children(stack)[1]
        };
        let masonry = content(
            &host,
            "SkiaMasonry · Split=3 · Spacing 8 · every tile goes to the shortest column",
        );
        let wrap = content(
            &host,
            "The same tiles in a SkiaWrap · Split=3: each row is as tall as its tallest tile",
        );
        let tiles = |layout| {
            host.ui
                .tree
                .children(layout)
                .iter()
                .map(|t| host.rect(*t))
                .collect::<Vec<_>>()
        };
        let (columns, rows) = (tiles(masonry), tiles(wrap));
        assert_eq!(columns.len(), 12);
        // Tile 4 (50) goes under tile 2 (60), the column that ends highest, not to a new row.
        assert_eq!(columns[3].left, columns[1].left);
        assert_eq!(columns[3].top, columns[1].bottom + 8.0);
        let height = |layout| host.ui.tree.base(layout).unwrap().measured.height;
        assert!(
            height(masonry) < height(wrap),
            "masonry {} vs wrap {}",
            height(masonry),
            height(wrap)
        );
        assert_eq!(rows[3].top, rows[0].bottom + 8.0);
        shot(&mut host, "Layouts masonry");
    }

    #[test]
    fn layouts_templated_wrap_follows_count_and_split() {
        let mut host = host(4200);
        open_page(&mut host, "Layouts");
        showing(
            &host,
            "SkiaWrap ItemsSource (10 recycled ChipCell) · Split=3 · DynamicColumns=false",
        );
        tap_no_settle(&mut host, "+ item");
        run(&mut host, 1000.0);
        assert_eq!(host.ui.state.layouts.count, 11);
        showing(&host, "Item 11");
        showing(
            &host,
            "SkiaWrap ItemsSource (11 recycled ChipCell) · Split=3 · DynamicColumns=false",
        );
        tap_no_settle(&mut host, "Split 0 (flow)");
        run(&mut host, 1000.0);
        assert_eq!(host.ui.state.layouts.split, 0);
        // The decorated grid shows its twelve facts.
        showing(&host, "drawnui.net");
        shot(&mut host, "Layouts templated");
    }

    #[test]
    fn images_page_opens_with_the_photo_preloaded_by_the_catalog() {
        let mut host = host(900);
        let preloaded: Vec<String> = host
            .deliver_images(file)
            .into_iter()
            .map(|request| request.source)
            .collect();
        assert!(
            preloaded.iter().any(|source| source == images::PHOTO),
            "preloaded {preloaded:?}"
        );
        run(&mut host, 100.0);
        scroll_into_view(&mut host, "Images");
        tap_no_settle(&mut host, "Images");
        run(&mut host, 2000.0);
        assert_eq!(host.ui.state.route, Some("images"));
        let loaded: Vec<String> = host
            .deliver_images(file)
            .into_iter()
            .map(|request| request.source)
            .collect();
        assert!(loaded.is_empty(), "the page loaded {loaded:?}");
    }

    #[test]
    fn images_tiles_move_every_50_ms() {
        let mut host = host(900);
        open_page(&mut host, "Images");
        let before = host.ui.state.images.offset;
        run(&mut host, 500.0);
        let moved = host.ui.state.images.offset - before;
        assert!((36.0..=44.0).contains(&moved), "moved {moved}");
    }

    #[test]
    fn gif_plays_stops_and_reports() {
        let mut host = host(1600);
        open_page(&mut host, "Lottie & GIF");
        let status = host.ui.state.animations.gif_status.clone();
        assert!(status.ends_with("ms, playing"), "{status}");
        // The GIF card's Stop: the second Stop of the page (the first one is the Lottie's).
        let stops: Vec<ControlId> = all(&host)
            .into_iter()
            .filter(|id| {
                host.ui
                    .tree
                    .find::<SkiaButton>(*id)
                    .is_some_and(|b| b.p.text == "Stop")
            })
            .collect();
        let rect = on_screen(&host, stops[1]);
        let now = host.time_ms();
        host.ui.pointer(
            drawnui::PointerKind::Down,
            rect.center_x(),
            rect.center_y(),
            now,
        );
        host.ui.pointer(
            drawnui::PointerKind::Up,
            rect.center_x(),
            rect.center_y(),
            now,
        );
        // A GIF frame lasts 100 ms: the stopped run reports Finished at the next tick.
        run(&mut host, 200.0);
        assert_eq!(host.ui.state.animations.gif_status, "Finished");
        let gif = host.ui.state.animations.gif;
        assert!(
            !host
                .ui
                .tree
                .find::<SkiaGif>(gif)
                .unwrap()
                .player()
                .is_playing()
        );
    }

    #[test]
    fn a11y_toggles_report_pressed_in_the_overlay() {
        let mut host = host(1000);
        // What the web host does: it renders the overlay.
        host.ui.set_accessibility_enabled(true);
        open_page(&mut host, "Accessibility");
        tap_on_page(&mut host, "Sound: on");
        // The snapshot is rebuilt at most once a second.
        run(&mut host, 1100.0);
        host.frame_after(1100.0);
        showing(&host, "Sound: off");
        // The page reads the snapshot every 300 ms.
        let page = &host.ui.state.a11y;
        assert_eq!(page.last_activated, "sound");
        assert!(page.nodes > 10, "{} nodes", page.nodes);
        showing(
            &host,
            &format!(
                "Nodes in the overlay: {} · focused: none · last activated: sound",
                page.nodes
            ),
        );
        let nodes = host.ui.accessibility_nodes();
        let sound = nodes
            .iter()
            .find(|n| n.label == "Sound")
            .expect("a Sound node");
        assert_eq!(
            (&*sound.role, sound.is_pressed),
            (Aria::BUTTON, Some(false))
        );
        let settings = nodes
            .iter()
            .find(|n| n.label == "Open settings")
            .expect("the settings card");
        assert!(settings.can_interact);
        assert!(!nodes.iter().any(|n| n.role == Aria::PRESENTATION));
        // The selectable paragraph carries its drawn lines; a normal label carries none.
        let selectable = nodes
            .iter()
            .find(|n| n.label.starts_with("This paragraph is drawn on the canvas"))
            .expect("the selectable paragraph");
        assert!(
            selectable.text_lines.len() > 1,
            "{} lines",
            selectable.text_lines.len()
        );
        let normal = nodes
            .iter()
            .find(|n| n.label.starts_with("This one is a normal label"))
            .expect("the normal label");
        assert!(normal.text_lines.is_empty());
    }

    #[test]
    fn reorder_buttons_and_a_drag_move_the_rows() {
        let mut host = host(900);
        open_page(&mut host, "Drag to reorder");
        let tags = |host: &Headless<App>| {
            host.ui
                .state
                .reorder
                .items
                .iter()
                .map(|item| item.tag)
                .take(12)
                .collect::<Vec<_>>()
        };
        tap_no_settle(&mut host, "1st below 10th");
        run(&mut host, 500.0);
        assert_eq!(tags(&host)[9], "en-US");
        showing(
            &host,
            "moved 1st below 10th · offset 0 pt · es-ES, fr-FR, de-DE, it-IT, pt-BR…",
        );
        tap_no_settle(&mut host, "Reverse");
        run(&mut host, 500.0);
        assert_eq!(tags(&host)[0], "af-ZA");
        showing(&host, "af-ZA");
        tap_no_settle(&mut host, "Reset");
        run(&mut host, 500.0);
        assert_eq!(tags(&host)[..3], ["en-US", "es-ES", "fr-FR"]);

        // A drag by the grip of the second row: carried two rows down and dropped there.
        let rows = host.ui.state.reorder.rows;
        let grip_of = |host: &mut Headless<App>, index: usize| {
            let rect = host
                .ui
                .tree
                .cx()
                .item_rect(rows, index)
                .expect("the row on screen");
            (rect.left + 23.0, rect.center_y())
        };
        let (x, y) = grip_of(&mut host, 1);
        let now = host.time_ms();
        host.ui.pointer(drawnui::PointerKind::Down, x, y, now);
        run(&mut host, 50.0);
        let ghost = host.ui.state.reorder.ghost;
        assert_eq!(host.ui.state.reorder.dragging, Some(2));
        assert!(host.ui.tree.base(ghost).unwrap().p.is_visible);
        shot(&mut host, "Drag to reorder lifted");
        // Two strides (a 44 pt row and the 6 pt gap) and a bit, in small steps.
        for step in 1..=11 {
            let now = host.time_ms();
            host.ui
                .pointer(drawnui::PointerKind::Move, x, y + 10.0 * step as f32, now);
            host.frame_after(16.0);
        }
        run(&mut host, 100.0);
        assert_eq!(host.ui.state.reorder.items[3].tag, "es-ES");
        // The list did not scroll: the grip took the pan.
        let scroll = host.ui.state.reorder.scroll;
        assert_eq!(
            host.ui
                .tree
                .find::<SkiaScroll>(scroll)
                .unwrap()
                .viewport_offset_y(),
            0.0
        );
        shot(&mut host, "Drag to reorder carried");
        let now = host.time_ms();
        host.ui.pointer(drawnui::PointerKind::Up, x, y + 110.0, now);
        run(&mut host, 400.0);
        assert_eq!(host.ui.state.reorder.dragging, None);
        assert!(!host.ui.tree.base(ghost).unwrap().p.is_visible);
        assert_eq!(tags(&host)[..4], ["en-US", "fr-FR", "de-DE", "es-ES"]);
        assert!(
            host.ui.state.reorder.status.starts_with("dropped"),
            "{}",
            host.ui.state.reorder.status
        );

        // Held at the bottom edge the list scrolls under the ghost and the row keeps advancing.
        let (x, y) = grip_of(&mut host, 0);
        let bottom = host.ui.tree.base(scroll).unwrap().rect.bottom;
        let now = host.time_ms();
        host.ui.pointer(drawnui::PointerKind::Down, x, y, now);
        host.frame_after(16.0);
        let mut at = y;
        while at < bottom - 10.0 {
            at = (at + 20.0).min(bottom - 10.0);
            let now = host.time_ms();
            host.ui.pointer(drawnui::PointerKind::Move, x, at, now);
            host.frame_after(16.0);
        }
        run(&mut host, 1000.0);
        let position = host
            .ui
            .state
            .reorder
            .items
            .iter()
            .position(|item| item.tag == "en-US")
            .unwrap();
        assert!(position > 15, "en-US at {position}");
        let now = host.time_ms();
        host.ui.pointer(drawnui::PointerKind::Up, x, at, now);
        run(&mut host, 400.0);
        assert_eq!(host.ui.state.reorder.dragging, None);
        shot(&mut host, "Drag to reorder edge");

        // A drag beside the grip scrolls the list.
        let offset = host
            .ui
            .tree
            .find::<SkiaScroll>(scroll)
            .unwrap()
            .viewport_offset_y();
        host.pan((500.0, 600.0), (500.0, 400.0), 200.0, 10);
        run(&mut host, 1000.0);
        assert_ne!(
            host.ui
                .tree
                .find::<SkiaScroll>(scroll)
                .unwrap()
                .viewport_offset_y(),
            offset
        );
    }

    #[test]
    fn looks_live_card_follows_the_style_and_controls_report() {
        let mut host = host(1400);
        open_page(&mut host, "Common Controls");
        showing(&host, "Live — Unset");
        tap_on_page(&mut host, "Live card: Unset — tap to switch style");
        run(&mut host, 500.0);
        showing(&host, "Live — Windows");
        showing(&host, "Live card: Windows — tap to switch style");
        // The first "One" radio is the live card's; the second is the Default card's.
        let twos: Vec<ControlId> = all(&host)
            .into_iter()
            .filter(|id| {
                host.ui
                    .tree
                    .find::<SkiaRadioButton>(*id)
                    .is_some_and(|r| r.p.text == "Two")
            })
            .collect();
        let rect = on_screen(&host, twos[1]);
        host.tap(rect.left + 5.0, rect.center_y());
        run(&mut host, 500.0);
        assert_eq!(host.ui.state.looks.last, "Default radio: Two");
        showing(&host, "Last: Default radio: Two");
    }

    #[test]
    fn shell_page_opens_popups_toasts_and_navigates_its_tabs() {
        let mut host = host(1400);
        open_page(&mut host, "Shell");
        showing(
            &host,
            "Route=shell · NavigationStack=[shell] · Popups=0 · Modals=0 · Toasts=0 ",
        );
        tap_on_page(&mut host, "Open popup");
        run(&mut host, 600.0);
        showing(
            &host,
            "Route=shell · NavigationStack=[shell] · Popups=1 · Modals=0 · Toasts=0 · popup opened",
        );
        shot(&mut host, "Shell popup");
        tap_no_settle(&mut host, "Close");
        run(&mut host, 600.0);
        tap_on_page(&mut host, "ShowToast('Saved!')");
        run(&mut host, 500.0);
        showing(
            &host,
            "Route=shell · NavigationStack=[shell] · Popups=0 · Modals=0 · Toasts=1 · popup opened",
        );
        shot(&mut host, "Shell toast");
        run(&mut host, 5000.0);
        // The nested shell: a detail page pushed inside the Home tab, with arguments.
        tap_on_page(&mut host, "GoToAsync('detail?id=7')");
        run(&mut host, 600.0);
        showing(&host, "Detail id=7");
        showing(
            &host,
            "Tab 0 · stack [detail?id=7] · Arguments {\"id\":\"7\"}",
        );
        let events = &host.ui.state.shell_page.events;
        assert!(
            events
                .iter()
                .any(|e| e == "Navigated Push 'detail?id=7' view=SkiaLayout"),
            "{events:?}"
        );
        // The app shell: another page over this one, then back.
        tap_on_page(&mut host, "GoToAsync('shapes')");
        run(&mut host, 600.0);
        assert_eq!(host.ui.state.route, Some("shapes"));
        host.ui.tree.cx().go_back(host.ui.state.shell, true);
        run(&mut host, 600.0);
        assert_eq!(host.ui.state.route, Some("shell"));
    }

    #[test]
    fn shapes_context_menu_shows_a_toast() {
        let mut host = host(1000);
        open_page(&mut host, "Shapes");
        let rect = on_screen(&host, showing(&host, "right-click me"));
        let scale = 1.0;
        assert!(host.ui.context_menu(
            rect.center_x() * scale,
            rect.center_y() * scale,
            ContextMenuSource::Mouse,
            host.time_ms()
        ));
        run(&mut host, 500.0);
        let toasts = host
            .ui
            .tree
            .find::<SkiaShell>(host.ui.state.shell)
            .unwrap()
            .toasts_count();
        assert_eq!(toasts, 1);
        shot(&mut host, "Shapes context menu toast");
    }

    #[test]
    fn catalog_takes_one_column_on_a_phone() {
        let two = host(700);
        let first = on_screen(&two, showing(&two, "Recycled cells"));
        let second = on_screen(&two, showing(&two, "Uneven cells"));
        assert_eq!(first.top, second.top, "side by side");
        let one = host_sized(390, 800);
        let first = on_screen(&one, showing(&one, "Recycled cells"));
        let second = on_screen(&one, showing(&one, "Uneven cells"));
        assert!(second.top > first.bottom, "one under the other");
    }

    #[test]
    fn snapping_carousels_and_drawer_follow_the_buttons() {
        let mut host = host(1400);
        open_page(&mut host, "Carousel & Drawer");
        tap_on_page(&mut host, "Next →");
        run(&mut host, 1500.0);
        assert_eq!(host.ui.state.snapping.index, 1);
        tap_on_page(&mut host, "Set index 3");
        run(&mut host, 1500.0);
        assert_eq!(host.ui.state.snapping.index, 3);
        let status = all(&host)
            .into_iter()
            .filter_map(|id| host.ui.tree.find::<SkiaLabel>(id).map(|l| l.p.text.clone()))
            .find(|text| text.starts_with("Selected Index: "))
            .unwrap();
        assert!(status.starts_with("Selected Index: 3   ·   InTransition: false   ·   Looping disabled - bounded scroll   ·   Item"), "{status}");
        // The looped one wraps from the first slide to the last.
        let prevs: Vec<ControlId> = all(&host)
            .into_iter()
            .filter(|id| {
                host.ui
                    .tree
                    .find::<SkiaButton>(*id)
                    .is_some_and(|b| b.p.text == "Prev")
            })
            .collect();
        let rect = on_screen(&host, prevs[0]);
        host.tap(rect.center_x(), rect.center_y());
        run(&mut host, 1500.0);
        assert_eq!(host.ui.state.snapping.loop_index, 11);
        shot(&mut host, "Carousel & Drawer moved");
        tap_on_page(&mut host, "Open drawer");
        run(&mut host, 1500.0);
        assert!(host.ui.state.snapping.open);
        showing(&host, "IsOpen: true");
        shot(&mut host, "Carousel & Drawer open");
    }

    /// The hello-app rule: nothing inside a card is cut at any width from 360 to 980 points. Run it
    /// before a publish: `cargo test --release -p hellorust -- --ignored nothing_is_cut`. Carousels,
    /// horizontal scrolls and the drawer are wider on purpose; the "SkiaRow ItemsSource" card shows
    /// a row of chips, which a phone cuts at its fifth.
    #[test]
    #[ignore]
    fn nothing_is_cut_at_phone_and_desktop_width() {
        fn walk(
            host: &Headless<App>,
            id: ControlId,
            width: f32,
            card: Option<Rect>,
            out: &mut Vec<String>,
        ) {
            let tree = &host.ui.tree;
            let Some(base) = tree.base(id) else { return };
            if !base.p.is_visible {
                return;
            }
            let wide = tree
                .find::<SkiaScroll>(id)
                .is_some_and(|s| s.p.orientation != ScrollOrientation::Vertical)
                || tree.find::<SkiaCarousel>(id).is_some()
                || tree.find::<SkiaShaderCarousel>(id).is_some()
                || tree.find::<SkiaDrawer>(id).is_some()
                || tree
                    .find::<SkiaLayout>(id)
                    .is_some_and(|l| l.items_count() > 0 && l.p.layout_type == LayoutType::Row);
            let r = on_screen(host, id);
            if r.width() > 0.5 && r.height() > 0.5 {
                let name = tree
                    .find::<SkiaLabel>(id)
                    .map(|l| format!("label {:?}", l.p.text.chars().take(40).collect::<String>()))
                    .or_else(|| {
                        tree.find::<SkiaButton>(id)
                            .map(|b| format!("button {:?}", b.p.text))
                    })
                    .unwrap_or_else(|| format!("{id:?}"));
                if r.right > width + 0.5 || r.left < -0.5 {
                    out.push(format!("past the window: {name} {r:?}"));
                } else if let Some(c) = card
                    && (r.right > c.right + 0.5 || r.left < c.left - 0.5)
                {
                    out.push(format!("past its card: {name} {r:?} card {c:?}"));
                }
            }
            if wide {
                return;
            }
            let is_card = tree.find::<SkiaShape>(id).is_some()
                && base.p.background_color == Some(hex(0x2B3035));
            let card = if is_card { Some(r) } else { card };
            for &child in tree.children(id) {
                walk(host, child, width, card, out);
            }
        }
        for width in [360, 980] {
            for sample in SAMPLES.iter() {
                let mut host = host_sized(width, 3200);
                open_page(&mut host, sample.title);
                run(&mut host, 1500.0);
                let mut out = Vec::new();
                walk(
                    &host,
                    host.ui.tree.root().unwrap(),
                    width as f32,
                    None,
                    &mut out,
                );
                assert!(
                    out.is_empty(),
                    "{} at {width}: {}",
                    sample.route,
                    out.join(" | ")
                );
            }
        }
    }

    /// The Shell page's frosted glass: no picture cache between the backdrop and the layer's Image
    /// cache it copies (a picture would freeze its copy, drawnui-cross 6af), and it blurs the photo.
    #[test]
    fn the_shell_glass_copies_the_photo_through_no_picture_cache() {
        let mut host = host(1400);
        open_page(&mut host, "Shell");
        let glass = all(&host)
            .into_iter()
            .find(|id| host.ui.tree.find::<SkiaBackdrop>(*id).is_some())
            .expect("the frosted glass");
        let mut at = host.ui.tree.parent(glass);
        let mut first_cache = None;
        while let Some(id) = at {
            let cache = host.ui.tree.base(id).unwrap().p.use_cache;
            if cache != CacheType::None {
                first_cache = Some(cache);
                break;
            }
            at = host.ui.tree.parent(id);
        }
        assert_eq!(
            first_cache,
            Some(CacheType::Image),
            "the nearest cache above the glass"
        );
        run(&mut host, 300.0);
        assert!(
            host.ui.tree.find::<SkiaBackdrop>(glass).unwrap().copies() >= 1,
            "the glass copied what is behind"
        );
    }

    /// The Shell page's turned frosted glass: the buttons turn and tilt it, and its backdrop copies
    /// what is behind it again at every new angle.
    #[test]
    fn the_shell_turned_glass_rotates_tilts_and_resets() {
        let mut host = host(1600);
        open_page(&mut host, "Shell");
        let glass: ControlId = host.ui.state.shell_page.glass.into();
        let backdrop = all(&host)
            .into_iter()
            .filter(|id| host.ui.tree.find::<SkiaBackdrop>(*id).is_some())
            .find(|id| {
                let mut at = Some(*id);
                while let Some(a) = at {
                    if a == glass {
                        return true;
                    }
                    at = host.ui.tree.parent(a);
                }
                false
            })
            .expect("the turned glass's backdrop");
        run(&mut host, 300.0);
        let copies = host
            .ui
            .tree
            .find::<SkiaBackdrop>(backdrop)
            .unwrap()
            .copies();
        tap_on_page(&mut host, "Rotate 30°");
        run(&mut host, 600.0);
        assert_eq!(host.ui.tree.base(glass).unwrap().p.rotation, 30.0);
        tap_on_page(&mut host, "Tilt in 3D");
        run(&mut host, 700.0);
        assert_eq!(host.ui.tree.base(glass).unwrap().p.rotation_y, 40.0);
        assert!(
            host.ui
                .tree
                .find::<SkiaBackdrop>(backdrop)
                .unwrap()
                .copies()
                > copies,
            "the glass copied again while it turned"
        );
        tap_on_page(&mut host, "Reset");
        run(&mut host, 700.0);
        let p = &host.ui.tree.base(glass).unwrap().p;
        assert_eq!((p.rotation, p.rotation_y), (0.0, 0.0));
    }

    /// The Shaders page's effect ticks never record its image caches again (C# HelloMaui 1931af12:
    /// iTime, the ripple progress and SetUniform go through UpdateUniforms, a repaint): the wave
    /// photo while iTime runs and after a strength change, the ripple photo while a ripple plays.
    #[test]
    fn shader_ticks_and_uniforms_keep_the_image_caches() {
        let mut host = host(1400);
        open_page(&mut host, "Shaders");
        let wave: ControlId = host.ui.state.shaders.wave.into();
        let ripple = all(&host)
            .into_iter()
            .find(|id| {
                host.ui
                    .tree
                    .any_mut(*id)
                    .is_some_and(|c| c.effect::<MultiRippleWithTouchEffect>().is_some())
            })
            .expect("the ripple photo");
        into_view(&mut host, "strength 0.03");
        run(&mut host, 300.0);
        let (wave_records, ripple_records) = (host.cache_records(wave), host.cache_records(ripple));
        assert!(
            wave_records >= 1 && ripple_records >= 1,
            "the photos are cached: {wave_records} / {ripple_records}"
        );
        assert!(!host.ui.state.shaders.running.is_empty(), "iTime runs");
        run(&mut host, 500.0);
        tap_on_page(&mut host, "strength 0.03");
        run(&mut host, 300.0);
        assert_eq!(host.ui.state.shaders.strength, 0.03);
        assert_eq!(
            host.cache_records(wave),
            wave_records,
            "iTime ticks or the strength change recorded the wave photo again"
        );

        let rect = on_screen(&host, ripple);
        let (x, y) = (rect.center_x(), rect.top + 40.0);
        host.ui
            .pointer(drawnui::PointerKind::Down, x, y, host.time_ms());
        run(&mut host, 50.0);
        host.ui
            .pointer(drawnui::PointerKind::Up, x, y, host.time_ms());
        run(&mut host, 800.0);
        assert_eq!(
            host.cache_records(ripple),
            ripple_records,
            "the ripple ticks recorded the photo again"
        );
    }

    #[test]
    fn shader_carousel_and_composite_spinner_move() {
        let mut host = host(1200);
        open_page(&mut host, "Shaders");
        // The first slide shows when the page opens: its photo, not the empty card.
        let carousel = all(&host)
            .into_iter()
            .find(|id| host.ui.tree.find::<SkiaShaderCarousel>(*id).is_some())
            .unwrap();
        let rect = on_screen(&host, carousel);
        let mut colors = Vec::new();
        for (i, j) in (1..4).flat_map(|i| (1..4).map(move |j| (i, j))) {
            let (x, y) = (
                rect.left + rect.width() * i as f32 / 4.0,
                rect.top + rect.height() * j as f32 / 4.0,
            );
            let color = host.pixel(x as i32, y as i32);
            if !colors.contains(&color) {
                colors.push(color);
            }
        }
        assert!(
            colors.len() > 3,
            "the carousel shows {} colors",
            colors.len()
        );
        tap_on_page(&mut host, "Next ›");
        run(&mut host, 1500.0);
        let from_to = &host.ui.state.shaders.from_to;
        assert!(
            from_to.starts_with("· ") && from_to.contains(" → "),
            "{from_to}"
        );
        tap_on_page(&mut host, "swirl");
        run(&mut host, 200.0);
        assert_eq!(host.ui.state.shaders.transition, "swirl");

        let mut host = host_sized(1000, 900);
        open_page(&mut host, "Layouts");
        // Only a layer that is drawn records.
        into_view(&mut host, "Caching · UseCache=ImageComposite");
        let spinner = host.ui.state.layouts.spinner;
        let before = host.ui.tree.base(spinner).unwrap().p.rotation;
        run(&mut host, 400.0);
        let after = host.ui.tree.base(spinner).unwrap().p.rotation;
        // Degrees turned, through 360.
        assert!(
            (after - before).rem_euclid(360.0) > 30.0,
            "{before} -> {after}"
        );
        // The composite layer draws again only the spinner and what its bounds overlap.
        let page = &host.ui.state.layouts;
        assert!(
            page.info.starts_with("last record: partial · "),
            "{}",
            page.info
        );
        assert!(
            page.info.ends_with(" of 25 children redrawn"),
            "{}",
            page.info
        );
        assert!(
            page.redrawn.contains(&24) && page.redrawn.len() < 25,
            "{:?}",
            page.redrawn
        );
        shot(&mut host, "Layouts composite");
    }

    #[test]
    fn pong_serves_moves_the_paddle_and_plays() {
        let mut host = host(900);
        open_page(&mut host, "Pong");
        assert_eq!(host.ui.state.pong.phase, pong::Phase::WaitingToStart);
        showing(&host, "TAP TO SERVE");
        // The arrows move the player's paddle; the game hears them without focus.
        let start = host.ui.state.pong.player_left;
        host.ui
            .key(KeyKind::Down, "ArrowLeft", "", Modifiers::default(), false);
        run(&mut host, 200.0);
        host.ui
            .key(KeyKind::Up, "ArrowLeft", "", Modifiers::default(), false);
        host.frame_after(16.0);
        let moved = start - host.ui.state.pong.player_left;
        assert!(moved > 50.0, "moved {moved}");
        // Space serves: the ball flies until someone scores.
        host.ui
            .key(KeyKind::Down, "Space", "", Modifiers::default(), false);
        host.frame_after(16.0);
        assert_eq!(host.ui.state.pong.phase, pong::Phase::Playing);
        shot(&mut host, "Pong playing");
        let mut scored = false;
        for _ in 0..60 {
            run(&mut host, 500.0);
            let page = &host.ui.state.pong;
            if page.player_score + page.ai_score > 0 {
                scored = true;
                break;
            }
        }
        assert!(scored, "nobody scored in 30 s");
        shot(&mut host, "Pong scored");
    }

    /// Types text into the focused control, a key and its character at a time.
    fn type_text(host: &mut Headless<App>, text: &str) {
        for c in text.chars() {
            let mut buffer = [0u8; 4];
            host.ui.key(
                KeyKind::Char,
                "",
                c.encode_utf8(&mut buffer),
                Modifiers::default(),
                false,
            );
        }
        host.frame_after(16.0);
    }

    #[test]
    fn editor_types_submits_and_chats() {
        let mut host = host(1400);
        open_page(&mut host, "Editor");
        tap_on_page(&mut host, "Focus");
        run(&mut host, 300.0);
        assert!(host.ui.state.editor.focused);
        type_text(&mut host, "hi 🙂");
        assert_eq!(host.ui.state.editor.text, "hi 🙂");
        host.ui
            .key(KeyKind::Down, "Enter", "", Modifiers::default(), false);
        host.frame_after(16.0);
        assert_eq!(host.ui.state.editor.submitted, "hi 🙂");
        showing(
            &host,
            "Single line — Text=\"hi 🙂\" · IsFocused=true · cursor 4 · selection 0 · 4 chars · submitted: \"hi 🙂\"",
        );
        shot(&mut host, "Editor typed");
        tap_on_page(&mut host, "Set Text");
        run(&mut host, 300.0);
        assert_eq!(host.ui.state.editor.text, "Hello from code");

        // The chat input: a tap focuses it, Enter sends and clears it.
        let chat = all(&host)
            .into_iter()
            .find(|id| {
                host.ui
                    .tree
                    .find::<SkiaEditor>(*id)
                    .is_some_and(|e| e.p.placeholder_text == "Message")
            })
            .unwrap();
        into_view(
            &mut host,
            "Multiline + AutoHeight — MaxLines={-1}: the editor grows with the text",
        );
        // A focused editor blinks its caret: taps without settle.
        let rect = on_screen(&host, chat);
        let now = host.time_ms();
        host.ui.pointer(
            drawnui::PointerKind::Down,
            rect.center_x(),
            rect.center_y(),
            now,
        );
        host.ui.pointer(
            drawnui::PointerKind::Up,
            rect.center_x(),
            rect.center_y(),
            now,
        );
        run(&mut host, 300.0);
        type_text(&mut host, "yo");
        host.ui
            .key(KeyKind::Down, "Enter", "", Modifiers::default(), false);
        run(&mut host, 300.0);
        assert_eq!(host.ui.state.editor.chat, ["yo"]);
        assert_eq!(host.ui.tree.find::<SkiaEditor>(chat).unwrap().p.text, "");
        showing(&host, "yo");
        shot(&mut host, "Editor chat");
    }

    #[test]
    fn every_page_opens_scrolls_and_goes_back() {
        let mut host = host(700);
        shot(&mut host, "catalog");
        for sample in &SAMPLES {
            // The catalog scrolls: the card is brought into view first.
            scroll_into_view(&mut host, sample.title);
            // Some pages animate as long as they are open: no settle.
            tap_no_settle(&mut host, sample.title);
            deliver(&mut host);
            assert_eq!(
                host.ui.state.route,
                Some(sample.route),
                "{} did not open",
                sample.title
            );
            shot(&mut host, sample.title);
            // Every page is a scroll; one shorter than the window leaves the wheel alone (React).
            host.wheel(500.0, 400.0, -2.0);
            deliver(&mut host);
            shot(&mut host, &format!("{} wheel", sample.title));
            // For looking at a whole page: three more screens of it.
            if std::env::var("HELLORUST_SHOTS").is_ok() {
                for part in 2..5 {
                    host.wheel(500.0, 400.0, -4.0);
                    deliver(&mut host);
                    shot(&mut host, &format!("{} part {part}", sample.title));
                }
            }
            // Home is in the nav bar, drawn over the page: the last control that shows "Home" (the
            // Shell page has a Home tab too). A plain tap, then the catalog settles.
            let home = all(&host)
                .into_iter()
                .filter(|id| {
                    host.ui
                        .tree
                        .find::<SkiaButton>(*id)
                        .is_some_and(|b| b.p.text == "Home")
                })
                .last()
                .expect("the Home button");
            let rect = on_screen(&host, home);
            let now = host.time_ms();
            host.ui.pointer(
                drawnui::PointerKind::Down,
                rect.center_x(),
                rect.center_y(),
                now,
            );
            host.ui.pointer(
                drawnui::PointerKind::Up,
                rect.center_x(),
                rect.center_y(),
                now,
            );
            host.settle();
            assert!(host.ui.state.route.is_none());
            // Nothing is pending once the catalog is back: the app draws on demand.
            host.frame_after(16.0);
            assert!(!host.ui.needs_frame());
        }
    }

    /// Hello rule 11 on every page: no control a screen reader reaches is without a name, and every
    /// value has a range. The page is scrolled to its end so every card is in the snapshot once.
    #[test]
    fn every_control_on_every_page_has_a_name() {
        const CONTROLS: [&str; 17] = [
            Aria::BUTTON,
            Aria::LINK,
            Aria::CHECKBOX,
            Aria::RADIO,
            Aria::SWITCH,
            Aria::SLIDER,
            Aria::SPIN_BUTTON,
            Aria::TEXT_BOX,
            Aria::SEARCH_BOX,
            Aria::COMBO_BOX,
            Aria::OPTION,
            Aria::TAB,
            Aria::MENU_ITEM,
            Aria::MENU_ITEM_CHECKBOX,
            Aria::MENU_ITEM_RADIO,
            Aria::PROGRESS_BAR,
            Aria::MENU,
        ];
        let mut host = host(700);
        host.ui.set_accessibility_enabled(true);
        let (mut missing, mut checked) = (Vec::new(), 0);
        for sample in &SAMPLES {
            open_page(&mut host, sample.title);
            for _ in 0..12 {
                host.frame_after(1100.0);
                for n in host.ui.accessibility_nodes() {
                    checked += CONTROLS.contains(&&*n.role) as usize;
                    if CONTROLS.contains(&&*n.role) && n.label.trim().is_empty() {
                        missing.push(format!(
                            "{}: a {} without a name at {:?}",
                            sample.title, n.role, n.rect
                        ));
                    }
                    if let Some(v) = n.value.as_ref().filter(|v| !(v.min < v.max)) {
                        missing.push(format!(
                            "{}: {} \"{}\" has the range {} to {}",
                            sample.title, n.role, n.label, v.min, v.max
                        ));
                    }
                }
                host.wheel(500.0, 400.0, -6.0);
                deliver(&mut host);
            }
            let home = all(&host)
                .into_iter()
                .filter(|id| {
                    host.ui
                        .tree
                        .find::<SkiaButton>(*id)
                        .is_some_and(|b| b.p.text == "Home")
                })
                .last()
                .expect("the Home button");
            let rect = on_screen(&host, home);
            let now = host.time_ms();
            host.ui.pointer(
                drawnui::PointerKind::Down,
                rect.center_x(),
                rect.center_y(),
                now,
            );
            host.ui.pointer(
                drawnui::PointerKind::Up,
                rect.center_x(),
                rect.center_y(),
                now,
            );
            host.settle();
        }
        missing.dedup();
        assert!(checked > 500, "{checked} controls checked");
        assert!(
            missing.is_empty(),
            "{}",
            missing.join(
                "
"
            )
        );
    }

    /// The page name is read once: a heading on the page that says the shell bar's title is
    /// presentation (hello rule), so every page has exactly one node with its catalog title.
    #[test]
    fn the_page_name_is_read_once() {
        let mut host = host(700);
        host.ui.set_accessibility_enabled(true);
        let mut twice = Vec::new();
        for sample in &SAMPLES {
            open_page(&mut host, sample.title);
            host.frame_after(1100.0);
            let said: Vec<String> = host
                .ui
                .accessibility_nodes()
                .iter()
                .filter(|n| n.label == sample.title)
                .map(|n| n.role.to_string())
                .collect();
            if said.len() != 1 {
                twice.push(format!("{}: {said:?}", sample.title));
            }
            let home = all(&host)
                .into_iter()
                .filter(|id| {
                    host.ui
                        .tree
                        .find::<SkiaButton>(*id)
                        .is_some_and(|b| b.p.text == "Home")
                })
                .last()
                .expect("the Home button");
            let rect = on_screen(&host, home);
            let now = host.time_ms();
            host.ui.pointer(
                drawnui::PointerKind::Down,
                rect.center_x(),
                rect.center_y(),
                now,
            );
            host.ui.pointer(
                drawnui::PointerKind::Up,
                rect.center_x(),
                rect.center_y(),
                now,
            );
            host.settle();
        }
        assert!(
            twice.is_empty(),
            "{}",
            twice.join(
                "
"
            )
        );
    }

    /// Transforms: a slider's caption repeats its name, so only the slider is read.
    #[test]
    fn a_slider_caption_is_not_read_twice() {
        let mut host = host(700);
        host.ui.set_accessibility_enabled(true);
        open_page(&mut host, "Transforms");
        let mut seen = false;
        for _ in 0..12 {
            host.frame_after(1100.0);
            for name in ["RotationX", "RotationY", "TranslationZ"] {
                let said: Vec<_> = host
                    .ui
                    .accessibility_nodes()
                    .iter()
                    .filter(|n| n.label == name)
                    .map(|n| n.role.to_string())
                    .collect();
                seen |= !said.is_empty();
                assert!(
                    said.is_empty() || said == [Aria::SLIDER],
                    "{name}: {said:?}"
                );
            }
            host.wheel(500.0, 400.0, -4.0);
            deliver(&mut host);
        }
        assert!(seen, "the sliders were never in the snapshot");
    }

    /// Cells: the keyboard walks all 100 000 rows (hello spec), End to the last one.
    #[test]
    fn cells_keys_walk_all_rows() {
        let mut host = host(700);
        host.ui.set_accessibility_enabled(true);
        host.ui.set_keyboard_navigation(true);
        open_page(&mut host, "Recycled cells");
        host.frame_after(1100.0);
        let first = host
            .ui
            .accessibility_nodes()
            .iter()
            .find(|n| n.label == "Contact 1")
            .map(|n| n.id)
            .expect("row 1");
        host.ui.accessibility_focus(first, true);
        let on = |host: &Headless<App>| {
            let focused = host.ui.accessibility_focused()?;
            host.ui
                .accessibility_nodes()
                .iter()
                .find(|n| n.control == focused)
                .map(|n| (n.label.clone(), n.rect))
        };
        for (key, row) in [
            ("End", 100_000),
            ("ArrowUp", 99_999),
            ("Home", 1),
            ("ArrowDown", 2),
        ] {
            press(&mut host, key);
            for _ in 0..60 {
                host.frame_after(16.0);
            }
            host.frame_after(1100.0);
            let (label, rect) =
                on(&host).unwrap_or_else(|| panic!("{key}: nothing has the keyboard"));
            assert_eq!(label, format!("Contact {row}"), "{key}");
            assert!(rect.top >= 0.0 && rect.bottom <= 700.0, "{key}: {rect:?}");
        }
    }

    #[test]
    fn cells_tap_the_row_under_the_pointer_and_jump() {
        let mut host = host(700);
        open_page(&mut host, "Recycled cells");
        let (list, point) = (host.ui.state.cells.feed, (500.0, 400.0));
        let visible_rows = |host: &Headless<App>| {
            host.ui
                .tree
                .find::<SkiaLayout>(list)
                .unwrap()
                .visible_items()
                .unwrap()
        };

        // A tap, then the wheel, then a fling: each time the tapped item is the row under the pointer.
        let first = tap_row(&mut host, list, point.0, point.1);
        assert_eq!(host.ui.state.cells.last_tapped, Some(first + 1));
        assert!(host.wheel(point.0, point.1, -3.0));
        host.settle();
        let after_wheel = tap_row(&mut host, list, point.0, point.1);
        assert!(after_wheel > 5, "the wheel scrolled the list");
        assert_eq!(host.ui.state.cells.last_tapped, Some(after_wheel + 1));
        host.fling((500.0, 600.0), (500.0, 200.0), 120.0, 6);
        let after_fling = tap_row(&mut host, list, point.0, point.1);
        assert!(after_fling > after_wheel + 10, "the release flung the list");
        assert_eq!(host.ui.state.cells.last_tapped, Some(after_fling + 1));
        // The debug line follows the scroll.
        let debug = &host.ui.state.cells.debug;
        assert!(
            debug.starts_with("items 100000 visible ") && debug.ends_with(" fps"),
            "{debug}"
        );

        tap(&mut host, "END");
        assert_eq!(visible_rows(&host).1, 99_999);
        tap(&mut host, "MIDDLE");
        assert_eq!(visible_rows(&host).0, 50_000);
        tap(&mut host, "FORWARD");
        assert_eq!(visible_rows(&host).0, 50_005);
        tap(&mut host, "HOME");
        assert_eq!(visible_rows(&host).0, 0);
        // A handful of cells serves all 100 000 rows.
        assert!(
            host.ui.tree.children(list).len() < 60,
            "{} cells",
            host.ui.tree.children(list).len()
        );
    }

    #[test]
    fn uneven_items_are_the_csharp_ones_and_the_end_loads_more() {
        // Reference values printed by the C# MakeItem of UnevenCellsPage.cs.
        let first = uneven::make_item(1);
        assert_eq!(
            first.body,
            "Renders idle ui product idle pixel drawn ui product recycled time canvas idle itself itself catalog renders renders feed in catalog pixel."
        );
        assert_eq!(first.color, hex(0x6610F2));
        assert_eq!(
            (
                uneven::make_item(200).body.len(),
                uneven::make_item(-29).body.len()
            ),
            (263, 269)
        );
        assert!(
            uneven::make_item(-29)
                .body
                .starts_with("Timeline every idle measure itself")
        );

        let mut host = host(700);
        open_page(&mut host, "Uneven cells");
        // LoadMore is looked at when the list scrolls (React OnScrolled): the page opens with its 200.
        assert_eq!(host.ui.state.uneven.items.len(), 200);
        showing(
            &host,
            "200 uneven cells · MeasureVisible · LoadMore at both ends",
        );
        showing(&host, "Post 1");
        // The end is within LoadMoreOffset: the next page of 100 arrives 400 ms later.
        tap(&mut host, "END");
        assert_eq!(host.ui.state.uneven.items.len(), 300);
        showing(
            &host,
            "300 uneven cells · MeasureVisible · LoadMore at both ends",
        );
        // The jump landed on the last post there was; the new page is below it.
        showing(&host, "Post 200");
        shot(&mut host, "Uneven cells end");
        // Back at the start, inside LoadMoreTopOffset: 30 older posts arrive above, and the first
        // post stays where it was.
        tap(&mut host, "HOME");
        assert_eq!(host.ui.state.uneven.items.len(), 330);
        showing(&host, "Post 1");
    }

    #[test]
    fn scroll_page_inner_scrolls_move_track_and_refresh() {
        // Tall enough to show all seven cards.
        let mut host = host(2300);
        open_page(&mut host, "SkiaScroll");
        deliver(&mut host);
        // The page scroll first, then the eight scrolls of the cards.
        let scrolls: Vec<ControlId> = all(&host)
            .into_iter()
            .filter(|id| host.ui.tree.find::<SkiaScroll>(*id).is_some())
            .collect();
        assert_eq!(scrolls.len(), 9);
        let opened = (
            host.ui.state.scroll.snap_index,
            host.ui.state.scroll.track_index,
        );
        for &scroll in &scrolls[1..] {
            host.ui.tree.cx().scroll_to(scroll, -212.0, -60.0, 0);
        }
        // One frame, not settled: the scroll bars are still showing.
        host.frame();
        let offsets: Vec<(f32, f32)> = scrolls[1..]
            .iter()
            .map(|id| {
                host.ui
                    .tree
                    .find::<SkiaScroll>(*id)
                    .map(|s| (s.viewport_offset_x(), s.viewport_offset_y()))
                    .unwrap()
            })
            .collect();
        let expected = [
            (0.0, -60.0),
            (0.0, -60.0),
            (0.0, -60.0),
            (0.0, -60.0),
            (-212.0, 0.0),
            (0.0, -60.0),
            (-212.0, 0.0),
            (0.0, -60.0),
        ];
        assert_eq!(offsets, expected);
        // The strip moved by one tile: the next one is under the center of its viewport. The
        // list moved by 60 points: the second row is at its start. The titles follow.
        assert_eq!(opened, (None, None));
        assert_eq!(
            (
                host.ui.state.scroll.snap_index,
                host.ui.state.scroll.track_index
            ),
            (Some(2), Some(1))
        );
        host.frame();
        showing(
            &host,
            "SnapToChildren=\"Center\" + TrackIndexPosition=\"Center\" (horizontal) · CurrentIndex 2",
        );
        showing(
            &host,
            "TrackIndexPosition=\"Start\" (vertical) · CurrentIndex 1 · SnapToChildren=\"Side\"",
        );

        // IsRefreshing set by the app starts a refresh (the page scroll takes a pull); two seconds
        // later the handler ends it.
        let refreshing = |host: &Headless<App>| {
            host.ui
                .tree
                .find::<SkiaScroll>(host.ui.state.scroll.refresh_scroll)
                .unwrap()
                .p
                .is_refreshing
        };
        let refresh_scroll = host.ui.state.scroll.refresh_scroll;
        host.ui
            .tree
            .get_mut(refresh_scroll)
            .unwrap()
            .set_is_refreshing(true);
        host.frame();
        host.frame_after(16.0);
        assert!(refreshing(&host));
        assert_eq!(host.ui.state.scroll.refresh_state, "refreshing… (2 s)");
        // The content goes down to show the indicator and stays there.
        host.frame_after(600.0);
        shot(&mut host, "SkiaScroll inner scrolled");
        host.frame_after(2100.0);
        host.settle();
        assert!(!refreshing(&host));
        assert_eq!(host.ui.state.scroll.refresh_state, "done · pull again");
        // Nothing is pending after it.
        host.frame_after(16.0);
        assert!(!host.ui.needs_frame());
    }

    #[test]
    fn transforms_taps_count_and_animations_run_to_their_end() {
        // Tall enough to show the whole page.
        let mut host = host(2100);
        open_page(&mut host, "Transforms");
        // The button is rotated and scaled; its layout box center is still inside the drawn one.
        tap(&mut host, "Tapped 0×");
        tap(&mut host, "Tapped 1×");
        assert_eq!(host.ui.state.transforms.taps, 2);

        let logo = host.ui.state.transforms.logo;
        let props = |host: &Headless<App>| host.ui.tree.base(logo).unwrap().p.clone();
        // Fade: down to 0.15 and back, the second half started by on_finished.
        tap_no_settle(&mut host, "Fade");
        host.frame_after(300.0);
        assert_eq!(props(&host).opacity, 0.15);
        host.settle();
        assert_eq!(props(&host).opacity, 1.0);

        // Spin runs until stopped and asks for frames all the while (the logo's: the 3D card's
        // Spin is higher up).
        let tree = &host.ui.tree;
        let spins: Vec<_> = all(&host)
            .into_iter()
            .filter(|id| {
                tree.find::<SkiaButton>(*id)
                    .is_some_and(|b| b.p.text == "Spin")
            })
            .collect();
        let spin = on_screen(&host, *spins.last().unwrap());
        let now = host.time_ms();
        host.ui.pointer(
            drawnui::PointerKind::Down,
            spin.center_x(),
            spin.center_y(),
            now,
        );
        host.ui.pointer(
            drawnui::PointerKind::Up,
            spin.center_x(),
            spin.center_y(),
            now,
        );
        host.frame();
        host.frame_after(300.0);
        assert_eq!(props(&host).rotation, 90.0);
        assert!(host.ui.needs_frame());
        tap_no_settle(&mut host, "Stop spin");
        host.frame_after(600.0); // the ripple of the button ends
        host.frame_after(16.0);
        assert!(!host.ui.needs_frame());
        assert!(host.ui.state.transforms.spin.is_none());
    }

    #[test]
    fn transforms_3d_card_flips_follows_its_sliders_and_the_strip_takes_taps_and_swipes() {
        let mut host = host(2100);
        open_page(&mut host, "Transforms");
        let card = host.ui.state.transforms.card;
        let values = |host: &Headless<App>| {
            let p = &host.ui.tree.base(card.card).unwrap().p;
            (p.rotation_x, p.rotation_y, p.translation_z)
        };
        let opacity = |host: &Headless<App>, face: Handle<SkiaShape>| {
            host.ui.tree.base(face).unwrap().p.opacity
        };

        // Flip: half a turn around Y in 700 ms; the back face shows, mirrored to read right.
        tap(&mut host, "Flip");
        assert_eq!(values(&host), (0.0, -180.0, 0.0));
        assert_eq!(
            (opacity(&host, card.front), opacity(&host, card.back)),
            (0.0, 1.0)
        );
        assert_eq!(host.ui.tree.base(card.back).unwrap().p.scale_x, -1.0);
        showing(&host, "RotationX 0°  ·  RotationY -180°  ·  TranslationZ 0");
        assert_eq!(
            host.ui.tree.find::<SkiaSlider>(card.y).unwrap().p.end,
            -180.0
        );

        // A slider moves the card: TranslationZ toward the viewer.
        host.ui.tree.get_mut(card.z).unwrap().set_end(150);
        host.settle();
        assert_eq!(values(&host), (0.0, -180.0, 150.0));

        // Reset brings all three back to 0, the front face shows again.
        tap(&mut host, "Reset");
        assert_eq!(values(&host), (0.0, 0.0, 0.0));
        assert_eq!(
            (opacity(&host, card.front), opacity(&host, card.back)),
            (1.0, 0.0)
        );

        // The tilted strip: its center is the pivot of its 3D matrix, over tile 2 at rest.
        let strip = on_screen(&host, showing(&host, "1"));
        let shape = host
            .ui
            .tree
            .parent(
                host.ui
                    .tree
                    .parent(host.ui.tree.parent(showing(&host, "1")).unwrap())
                    .unwrap(),
            )
            .unwrap();
        let shape = on_screen(&host, host.ui.tree.parent(shape).unwrap());
        assert!(strip.top > shape.top, "tile 1 lies inside the strip");
        host.tap(shape.center_x(), shape.center_y());
        host.settle();
        assert_eq!(host.ui.state.transforms.last_tile, Some(2));
        // A sideways swipe scrolls the strip under the turned matrix (it flings on), and a tap
        // then picks a tile further on (left of the center: the center may land between tiles).
        host.pan(
            (shape.center_x() + 100.0, shape.center_y()),
            (shape.center_x() - 150.0, shape.center_y()),
            300.0,
            15,
        );
        host.settle();
        host.ui.state.transforms.last_tile = None;
        host.tap(shape.center_x() - 60.0, shape.center_y());
        host.settle();
        assert!(
            host.ui
                .state
                .transforms
                .last_tile
                .is_some_and(|tile| tile > 3),
            "{:?}",
            host.ui.state.transforms.last_tile
        );
    }

    #[test]
    fn accessibility_paragraph_selects_a_word_with_a_double_click_and_copies_it() {
        let mut host = host(1600);
        open_page(&mut host, "Accessibility");
        run(&mut host, 1000.0);
        let paragraph = |host: &Headless<App>| {
            let tree = &host.ui.tree;
            all(host)
                .into_iter()
                .find(|id| {
                    tree.find::<SkiaLabel>(*id)
                        .is_some_and(|l| l.p.text.starts_with("This paragraph is drawn"))
                })
                .expect("the selectable paragraph")
        };
        let label = paragraph(&host);
        let rect = on_screen(&host, label);
        let (x, y) = (rect.left + 40.0, rect.top + 9.0);
        let before = host.pixel(x as i32 + 8, y as i32 - 6);
        for _ in 0..2 {
            let now = host.time_ms();
            host.ui.pointer(drawnui::PointerKind::Down, x, y, now);
            host.frame_after(16.0);
            host.ui
                .pointer(drawnui::PointerKind::Up, x, y, host.time_ms());
            host.frame_after(16.0);
        }
        assert_eq!(
            host.ui
                .tree
                .find::<SkiaLabel>(label)
                .unwrap()
                .selected_text(),
            "paragraph"
        );
        let after = host.pixel(x as i32 + 8, y as i32 - 6);
        assert!(
            after.b() > before.b() + 20,
            "the highlight is drawn over the word: {before:?} then {after:?}"
        );
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        host.ui.key(KeyKind::Down, "KeyC", "", ctrl, false);
        host.frame_after(16.0);
        assert_eq!(host.take_clipboard().as_deref(), Some("paragraph"));
    }

    /// The label of the node the keyboard is on.
    fn keyboard_on(host: &Headless<App>) -> Option<String> {
        let focused = host.ui.accessibility_focused()?;
        host.ui
            .accessibility_nodes()
            .iter()
            .find(|n| n.control == focused)
            .map(|n| n.label.clone())
    }

    /// Tab (Shift+Tab with `back`) until the keyboard is on the node with this label.
    fn tab_to(host: &mut Headless<App>, label: &str) {
        for _ in 0..200 {
            host.ui
                .key(KeyKind::Down, "Tab", "", Modifiers::default(), false);
            run(host, 400.0);
            if keyboard_on(host).as_deref() == Some(label) {
                return;
            }
        }
        panic!("Tab never reached \"{label}\"");
    }

    fn key_on(host: &mut Headless<App>, key: &'static str) -> bool {
        let used = host
            .ui
            .key(KeyKind::Down, key, "", Modifiers::default(), false);
        host.ui
            .key(KeyKind::Up, key, "", Modifiers::default(), false);
        run(host, 400.0);
        used
    }

    fn keyboard_host() -> Headless<App> {
        let mut host = host(1000);
        host.ui.set_keyboard_navigation(true);
        host.ui.set_accessibility_enabled(true);
        run(&mut host, 1200.0);
        host
    }

    /// Pixels of the focus ring color on the ring's left stroke around a rect.
    fn ring_pixels(host: &mut Headless<App>, rect: Rect) -> usize {
        let x = (rect.left - 3.0) as i32;
        ((rect.top + 8.0) as i32..(rect.bottom - 8.0) as i32)
            .filter(|y| host.pixel(x, *y) == hex(0x6EA8FE))
            .count()
    }

    /// A screen reader's ScrollIntoView brings the last slider of Common Controls on screen in one
    /// call.
    #[test]
    fn scroll_into_view_reaches_the_last_slider_in_one_call() {
        // A desktop window at 150 %.
        let mut host = unsettled_at(1227, 1033, 1.5);
        host.settle();
        host.ui.set_accessibility_enabled(true);
        open_page(&mut host, "Common Controls");
        run(&mut host, 1200.0);
        // The last slider the snapshot has (a screen past the viewport at most), as a screen
        // reader sees it.
        let last = host
            .ui
            .accessibility_nodes()
            .iter()
            .filter(|n| n.role == Aria::SLIDER)
            .last()
            .expect("a slider");
        let (node, last) = (last.id, last.control);
        assert!(on_screen(&host, last).bottom > 1033.0, "already on screen");
        host.ui.accessibility_scroll_into_view(node);
        run(&mut host, 1200.0);
        let rect = on_screen(&host, last);
        assert!(rect.top >= 0.0 && rect.bottom <= 1033.0, "{rect:?}");
        run(&mut host, 3000.0);
        // The snapshot follows (points).
        let read = host
            .ui
            .accessibility_nodes()
            .iter()
            .find(|n| n.id == node)
            .expect("still there")
            .rect;
        assert!(read.top >= 0.0 && read.bottom * 1.5 <= 1033.0, "{read:?}");
    }

    /// A page pushed from the catalog starts its work once it slid in, not during the slide.
    #[test]
    fn a_page_pushed_from_the_catalog_starts_its_work_after_the_slide() {
        let mut host = host(900);
        scroll_into_view(&mut host, "Shaders");
        tap_no_settle(&mut host, "Shaders");
        host.frame_after(16.0);
        host.frame_after(16.0);
        assert_eq!(host.ui.state.route, Some("shaders"));
        assert!(
            host.ui.state.shaders.running.is_empty(),
            "nothing runs while the page slides in"
        );
        run(&mut host, 600.0);
        assert!(
            !host.ui.state.shaders.running.is_empty(),
            "the shaders run once it is in place"
        );
    }

    /// A page opened from a link (the shell rebuilds the stack from the URL and reports no
    /// navigation) starts what it runs, as one opened from the catalog.
    #[test]
    fn pages_opened_from_a_link_start_their_work() {
        let opened = |hash: &str| {
            // As the browser opens the page: the history is on before the first frame.
            let mut host = unsettled(1000, 1000);
            host.ui.set_history_enabled(true);
            host.ui.set_accessibility_enabled(true);
            drawnui::App::location(&mut host.ui, hash, None);
            run(&mut host, 1500.0);
            host
        };
        let host = opened("#/a11y");
        assert_eq!(host.ui.state.route, Some("a11y"));
        assert!(
            host.ui.state.a11y.nodes > 0,
            "the live status counts the nodes"
        );
        assert!(
            opened("#/images").ui.state.images.offset > 0.0,
            "the tiles move"
        );
        assert!(
            opened("#/layouts").ui.state.layouts.angle > 0.0,
            "the spinner turns"
        );
        assert!(
            !opened("#/shaders").ui.state.shaders.running.is_empty(),
            "the shaders run"
        );
    }

    #[test]
    fn a_card_opened_with_enter_leaves_no_ring_over_the_new_page() {
        let mut host = keyboard_host();
        tab_to(&mut host, "Accessibility");
        let card = host.ui.accessibility_focused().unwrap();
        let rect = on_screen(&host, card);
        assert!(
            ring_pixels(&mut host, rect) > 0,
            "the ring around the card the keyboard is on"
        );
        // As the desktop host: a frame for the key, then frames only while something animates or
        // a timer is due (the snapshot rebuild is one), none after.
        host.ui
            .key(KeyKind::Down, "Enter", "", Modifiers::default(), false);
        host.frame_after(16.0);
        let shown = |host: &Headless<App>| {
            let mut at = Some(card);
            while let Some(id) = at {
                if !host.ui.tree.base(id).is_some_and(|b| b.p.is_visible) {
                    return false;
                }
                at = host.ui.tree.parent(id);
            }
            true
        };
        let (end, mut hidden_frames) = (host.time_ms() + 2000.0, 0);
        while host.time_ms() < end {
            match (host.ui.needs_frame(), host.ui.wake_at()) {
                (true, _) => host.frame_after(16.0),
                (false, Some(wake)) => host.frame_after((wake - host.time_ms()).max(1.0)),
                (false, None) => break,
            }
            // Once the page under the new one is hidden, no frame draws the ring where the card was.
            if !shown(&host) {
                hidden_frames += 1;
                assert_eq!(
                    ring_pixels(&mut host, rect),
                    0,
                    "a ring where the card was, over the page that opened"
                );
            }
        }
        assert_eq!(host.ui.state.route, Some("a11y"));
        assert!(hidden_frames > 0, "the catalog was hidden");
        host.ui
            .key(KeyKind::Down, "Tab", "", Modifiers::default(), false);
        run(&mut host, 400.0);
        let first = host
            .ui
            .accessibility_focused()
            .expect("a node of the new page");
        assert_ne!(first, card, "Tab starts on the new page");
    }

    #[test]
    fn accessibility_page_groups_move_with_the_arrows() {
        let mut host = keyboard_host();
        tab_to(&mut host, "Accessibility");
        key_on(&mut host, "Enter");
        run(&mut host, 1500.0);

        // The toolbar: Left / Right.
        tab_to(&mut host, "Sound");
        assert!(key_on(&mut host, "ArrowRight"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("Dark mode"));
        assert!(!key_on(&mut host, "ArrowDown"), "a row leaves Up / Down");
        assert!(key_on(&mut host, "ArrowLeft"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("Sound"));

        // The list: Up / Down, End, no wrap; the toolbar was one stop.
        tab_to(&mut host, "Apple");
        assert!(key_on(&mut host, "ArrowDown"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("Banana"));
        assert!(key_on(&mut host, "End"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("Date"));
        assert!(key_on(&mut host, "ArrowDown"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("Date"));

        // The grid: all four arrows, Down by one row.
        tab_to(&mut host, "1");
        assert!(key_on(&mut host, "ArrowRight"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("2"));
        let two = host.rect(host.ui.accessibility_focused().unwrap());
        assert!(key_on(&mut host, "ArrowDown"));
        let below = host.rect(host.ui.accessibility_focused().unwrap());
        assert_eq!(below.center_x(), two.center_x(), "the same column");
        assert!(below.top > two.bottom, "the next row");
        assert!(key_on(&mut host, "ArrowUp"));
        assert_eq!(keyboard_on(&host).as_deref(), Some("2"));
        assert!(key_on(&mut host, "Enter"));
        assert_eq!(host.ui.state.a11y.last_activated, "2");
    }
}
