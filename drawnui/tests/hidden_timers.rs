//! A window that cannot show frames (hidden, minimized, fully covered, the app in the background)
//! still runs the app's timers at their time: the host calls `run_due` instead of drawing, and
//! `run_due` says when the next one is due. Nothing is laid out or drawn meanwhile.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    ticks: u32,
    label: Handle<SkiaLabel>,
}

fn tick(app: &mut App, cx: &mut Cx) {
    app.ticks += 1;
    cx.after(app.label, 1000, tick);
}

#[test]
fn timers_run_while_no_frame_can_be_shown() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new()
            .fill()
            .children((SkiaLabel::new("").assign(&mut app.label).observe(|me, app: &App| me.set_text(format!("{}", app.ticks))),))
    });
    let mut host = Headless::new(ui, 200, 100, 1.0);
    host.settle();
    let label = host.ui.state.label;
    host.ui.tree.cx().after(label, 1000, tick);
    host.frame();
    let start = host.time_ms();
    // Hidden from here: no frames, only the timers when they come due.
    let next = host.ui.run_due(start + 500.0);
    assert_eq!(host.ui.state.ticks, 0, "not due yet");
    let due = next.expect("the timer is waiting");
    assert!((due - (start + 1000.0)).abs() < 20.0, "due at {due}, started {start}");
    let mut at = due;
    for expected in 1..=3 {
        let next = host.ui.run_due(at).expect("the timer arms itself again");
        assert_eq!(host.ui.state.ticks, expected);
        assert!((next - at - 1000.0).abs() < 1.0, "a second later: {next} after {at}");
        at = next;
    }
    // Observers saw the change; the next frame draws it.
    assert_eq!(host.ui.tree.find::<SkiaLabel>(label).unwrap().p.text, "3");
}
