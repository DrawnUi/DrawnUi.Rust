//! Arrow keys, Home, End, PageUp and PageDown in a recycled list reach every item, also the ones
//! that are not realized yet: the scroll brings the item in, then it gets the keyboard (C#
//! SkiaAccessibilityManager MoveInGroup / ProcessGroupFocus). 100 000 rows, as the hello app's Cells.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::ControlId;

const ROWS: usize = 100_000;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
    taps: usize,
    tapped: Vec<String>,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaStack::new()
                .recycling_template(RecyclingTemplate::Enabled)
                .measure_items_strategy(MeasuringStrategy::MeasureFirst)
                .spacing(8)
                .accessibility_role(Aria::LIST)
                .items(
                    |_: &App| ROWS,
                    || {
                        let mut button = Handle::default();
                        (SkiaButton::new("").fill_x().height_request(40).on_tapped(|me, app: &mut App, _cx| {
                                app.taps += 1;
                                app.tapped.push(me.p.text.clone());
                            }).assign(&mut button), button)
                    },
                    |button: &Handle<SkiaButton>, _: &App, index, cx| {
                        if let Some(mut b) = cx.get_mut(*button) {
                            b.set_text(format!("Contact {}", index + 1));
                        }
                    },
                ),
        )
    })
    .default_accessibility_role::<SkiaButton>(Aria::BUTTON);
    let mut host = Headless::new(ui, 400, 600, 1.0);
    host.ui.set_keyboard_navigation(true);
    host.ui.set_accessibility_enabled(true);
    host.settle();
    host
}

/// The control the keyboard is on: its name and its rect on screen.
fn keyboard_on(host: &Headless<App>) -> Option<(String, Rect)> {
    let focused = host.ui.accessibility_focused()?;
    let node = host.ui.accessibility_nodes().iter().find(|n| n.control == focused)?;
    Some((node.label.clone(), node.rect))
}

fn press(host: &mut Headless<App>, key: &str) {
    host.press_key(key);
    for _ in 0..60 {
        host.frame_after(16.0);
    }
    host.frame_after(1100.0);
}

fn on_screen(host: &Headless<App>, label: &str) {
    let (name, rect) = keyboard_on(host).unwrap_or_else(|| panic!("nothing has the keyboard, {label} expected"));
    assert_eq!(name, label);
    assert!(rect.top >= -0.5 && rect.bottom <= 600.5, "{label} at {rect:?}");
}

#[test]
fn keys_reach_rows_that_are_not_realized_yet() {
    let mut host = host();
    press(&mut host, "Tab");
    on_screen(&host, "Contact 1");
    press(&mut host, "End");
    on_screen(&host, &format!("Contact {ROWS}"));
    press(&mut host, "ArrowUp");
    on_screen(&host, &format!("Contact {}", ROWS - 1));
    press(&mut host, "Home");
    on_screen(&host, "Contact 1");
    // A page is the viewport over the row height (C# PageSize): 600 / 40 = 15 rows.
    press(&mut host, "PageDown");
    on_screen(&host, "Contact 16");
    for _ in 0..30 {
        press(&mut host, "ArrowDown");
    }
    on_screen(&host, "Contact 46");
}

/// Key repeat: one frame between key presses, the list follows one item per press.
#[test]
fn fast_key_repeat_moves_one_item_per_press() {
    let mut host = host();
    press(&mut host, "Tab");
    for _ in 0..40 {
        host.press_key("ArrowDown");
        host.frame_after(33.0);
    }
    press(&mut host, "ArrowDown");
    on_screen(&host, "Contact 42");
}


/// Once the item has the keyboard, the scroll the key asked for does not pull the list later.
#[test]
fn the_list_stays_where_the_keyboard_landed() {
    let mut host = host();
    press(&mut host, "Tab");
    press(&mut host, "End");
    on_screen(&host, &format!("Contact {ROWS}"));
    let at = keyboard_on(&host).unwrap().1;
    for _ in 0..200 {
        host.frame_after(16.0);
    }
    host.frame_after(3500.0);
    on_screen(&host, &format!("Contact {ROWS}"));
    assert_eq!(keyboard_on(&host).unwrap().1, at);
}

fn offset(host: &Headless<App>) -> f32 {
    host.ui.tree.find::<SkiaScroll>(ControlId::from(host.ui.state.scroll)).unwrap().viewport_offset_y()
}

/// A slow wheel scroll of `notches`, one notch a frame; `each` runs after every frame.
fn slow_wheel(host: &mut Headless<App>, notches: i32, mut each: impl FnMut(&Headless<App>)) {
    for _ in 0..notches.abs() {
        host.wheel(200.0, 300.0, -notches.signum() as f32);
        host.frame_after(16.0);
        each(host);
    }
    for _ in 0..120 {
        host.frame_after(16.0);
        each(host);
    }
}

/// The keyboard is on the item: the moment its row is given to another item the focus leaves that
/// row, nothing else takes it, nothing scrolls, and the next arrow goes on from the item.
#[test]
fn focus_belongs_to_the_item_when_its_row_is_recycled() {
    // The same wheel scroll without the keyboard: what the wheel asks for.
    let mut plain = host();
    slow_wheel(&mut plain, 60, |_| {});
    let wanted = offset(&plain);

    let mut host = host();
    press(&mut host, "Tab");
    press(&mut host, "ArrowDown");
    on_screen(&host, "Contact 2");
    let taps = host.ui.state.taps;
    slow_wheel(&mut host, 60, |host| {
        let on = keyboard_on(host).map(|k| k.0);
        assert!(on.as_deref().is_none_or(|l| l == "Contact 2"), "keyboard on {on:?} during the scroll");
    });
    assert!(wanted < -1000.0, "the wheel scrolled {wanted}");
    assert_eq!(offset(&host), wanted, "the keyboard moved the scroll");
    assert_eq!(keyboard_on(&host), None);
    // Enter and Space act on nothing the user cannot see.
    press(&mut host, "Enter");
    press(&mut host, "Space");
    assert_eq!(host.ui.state.taps, taps, "a hidden item was activated");
    assert_eq!(offset(&host), wanted);
    // The next arrow goes on from the item and brings it in.
    press(&mut host, "ArrowDown");
    on_screen(&host, "Contact 3");
}

/// The row coming back does not bring the ring back by itself; Tab then lands on a row on screen.
#[test]
fn a_row_scrolled_back_stays_unfocused_and_tab_starts_on_screen() {
    let mut host = host();
    press(&mut host, "Tab");
    press(&mut host, "ArrowDown");
    slow_wheel(&mut host, 60, |_| {});
    assert_eq!(keyboard_on(&host), None);
    let away = offset(&host);
    slow_wheel(&mut host, -60, |_| {});
    assert_eq!(keyboard_on(&host), None, "the ring came back by itself");
    slow_wheel(&mut host, 60, |_| {});
    assert_eq!(offset(&host), away);
    press(&mut host, "Tab");
    let (_, rect) = keyboard_on(&host).expect("Tab lands in the list");
    assert!(rect.top >= -0.5 && rect.bottom <= 600.5, "Tab landed off screen at {rect:?}");
    // At most the row cut at the top comes fully into view; the old item stays where it is.
    assert!((offset(&host) - away).abs() <= 48.0, "Tab scrolled from {away} to {}", offset(&host));
    assert_ne!(keyboard_on(&host).unwrap().0, "Contact 2");
}

/// Enter while End or PageDown still scrolls: it acts on the item the keyboard is on at that
/// moment, never on an old row that already shows another item.
#[test]
fn enter_during_a_key_scroll_never_taps_a_row_showing_another_item() {
    for key in ["End", "PageDown"] {
        let mut host = host();
        press(&mut host, "Tab");
        host.press_key(key);
        for _ in 0..40 {
            let on = keyboard_on(&host).map(|k| k.0);
            let before = host.ui.state.tapped.len();
            host.press_key("Enter");
            host.frame_after(16.0);
            let tapped = &host.ui.state.tapped[before..];
            assert!(tapped.len() <= 1, "{key}: {tapped:?}");
            if let Some(label) = tapped.first() {
                assert_eq!(Some(label), on.as_ref(), "{key}: Enter tapped another item than the focused one");
            }
        }
        assert!(!host.ui.state.tapped.is_empty(), "{key}: Enter tapped nothing");
    }
}
