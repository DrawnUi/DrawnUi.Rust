//! A long press or context menu reported during a drag never takes the drag from its control
//! (drawnui-cross 6n-5, C# SlowDrag_ALongPressOnTheWay_KeepsItsRow): a row dragged slowly by its
//! grip under a page root that keeps gestures from the pages below and takes the long press.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::{ContextMenuSource, PointerKind, TouchEffect};

#[derive(Default)]
struct App {
    pans: [usize; 5],
    downs: Vec<usize>,
    long_presses: usize,
    menus: usize,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |_: &mut App| {
        let rows: Vec<_> = (0..5)
            .map(|i| {
                SkiaLayout::new().fill_x().height_request(80).background_color(Color::from_rgb(40, 90, 200)).consume_gestures(move |_, app: &mut App, _, g| match g.kind {
                    GestureKind::Down => {
                        app.downs.push(i);
                        true
                    }
                    GestureKind::Panning => {
                        app.pans[i] += 1;
                        true
                    }
                    _ => false,
                })
            })
            .collect();
        SkiaLayout::new()
            .fill()
            .block_gestures_below(true)
            .on_long_pressing(|_, app: &mut App, _| app.long_presses += 1)
            .on_context_menu(|_, app: &mut App, _, _| {
                app.menus += 1;
                true
            })
            .children((SkiaLayout::column().spacing(0).fill_x().children(rows),))
    });
    let mut h = Headless::new(ui, 400, 700, 1.0);
    for _ in 0..4 {
        h.frame_after(16.0);
    }
    h
}

fn moves(h: &mut Headless<App>, steps: std::ops::RangeInclusive<i32>) {
    for i in steps {
        h.ui.pointer(PointerKind::Move, 200.0, 40.0 + i as f32 * 5.0, h.time_ms());
        h.frame_after(16.0);
    }
}

fn check(h: &Headless<App>, what: &str) {
    let app = &h.ui.state;
    assert_eq!(app.downs, vec![0], "{what}: the press started on row 0");
    assert_eq!(&app.pans[1..], &[0, 0, 0, 0], "{what}: no other row got moves");
    assert!(app.pans[0] > 40, "{what}: row 0 got {} moves of its own drag", app.pans[0]);
}

/// Held still past the long press time (the root takes the long press), then dragged over the
/// other rows.
#[test]
fn a_long_press_before_the_drag_keeps_its_row() {
    let mut h = host();
    h.ui.pointer(PointerKind::Down, 200.0, 40.0, h.time_ms());
    h.frame();
    h.frame_after(TouchEffect::long_press_time_ms_default() + 50.0);
    h.frame_after(16.0);
    assert_eq!(h.ui.state.long_presses, 1, "the root took the long press");
    moves(&mut h, 1..=50);
    h.ui.pointer(PointerKind::Up, 200.0, 290.0, h.time_ms());
    h.settle();
    check(&h, "long press first");
}

/// The long press time passes while the finger is already over another row, and the browser
/// asks for its touch context menu there: neither takes the drag.
#[test]
fn a_long_press_and_menu_during_the_drag_keep_its_row() {
    let mut h = host();
    h.ui.pointer(PointerKind::Down, 200.0, 40.0, h.time_ms());
    h.frame();
    moves(&mut h, 1..=12);
    h.frame_after(TouchEffect::long_press_time_ms_default() + 50.0);
    h.frame_after(16.0);
    h.ui.context_menu(200.0, 100.0, ContextMenuSource::Touch, h.time_ms());
    h.frame_after(16.0);
    moves(&mut h, 13..=50);
    h.ui.pointer(PointerKind::Up, 200.0, 290.0, h.time_ms());
    h.settle();
    check(&h, "during the drag");
}
