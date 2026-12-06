//! `Headless::settle` returns while an editor has the focus (its blinking caret keeps a control at
//! rest alive, nothing more), and it still runs the timers that wait.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!("fonts/Inter-Regular.ttf");

#[derive(Default)]
struct App {
    editor: Handle<SkiaEditor>,
    fired: bool,
}

#[test]
fn settle_returns_with_a_focused_editor_and_runs_waiting_timers() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::column().fill().children((SkiaEditor::new().assign(&mut app.editor),))
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 300, 200, 1.0);
    host.settle();
    let editor = host.ui.state.editor;
    let rect = host.rect(editor);
    host.tap(rect.center_x(), rect.center_y());
    host.settle();
    assert_eq!(host.ui.focused(), Some(editor.id()), "the editor has the focus");
    // A timer 3 s ahead runs within settle.
    host.ui.tree.cx().after(editor, 3000.0, |app: &mut App, _cx: &mut Cx| app.fired = true);
    let before = host.time_ms();
    host.settle();
    assert!(host.ui.state.fired, "the timer ran");
    assert!(host.time_ms() - before < 3600.0, "settle stopped after the timer, not at a blink: {} ms", host.time_ms() - before);
    // The caret still blinks when frames are stepped.
    assert!(host.ui.wake_at().is_some(), "the blink still asks to be woken");
}
