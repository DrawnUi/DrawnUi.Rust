//! DrawnGame `allow_in_background`: while the window cannot show frames (the host calls
//! `run_due`), a game set to `InBackground::Loop` keeps ticking at the display's rate with the real
//! time between ticks; a game left at `InBackground::None` and every other animator that runs every
//! frame sleep until the frames come back.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    background_ticks: u32,
    background_deltas: Vec<f32>,
    asleep_ticks: u32,
}

fn ui() -> Ui<App> {
    Ui::new(App::default(), |_app: &mut App| {
        SkiaLayout::new().fill().children((
            DrawnGame::new()
                .fill()
                .allow_in_background(InBackground::Loop)
                .on_game_loop(|_me, app: &mut App, _cx, delta| {
                    app.background_ticks += 1;
                    app.background_deltas.push(delta);
                })
                .start_loop(0.0),
            DrawnGame::new()
                .fill()
                .on_game_loop(|_me, app: &mut App, _cx, _delta| app.asleep_ticks += 1)
                .start_loop(0.0),
        ))
    })
}

#[test]
fn a_background_game_loop_keeps_running_while_hidden_and_others_sleep() {
    let mut host = Headless::new(ui(), 200, 100, 1.0);
    for _ in 0..3 {
        host.frame();
    }
    let (background, asleep) = (host.ui.state.background_ticks, host.ui.state.asleep_ticks);
    assert!(background > 0 && asleep > 0, "both loops run while frames are drawn");
    let period = 1000.0 / drawnui::display_refresh_rate().max(1.0) as f64;
    // Hidden from here: the host wakes when run_due says.
    let mut at = host.time_ms() + period;
    for _ in 0..10 {
        let next = host.ui.run_due(at).expect("the background loop asks to be woken");
        assert!((next - at - period).abs() < 0.01, "one display refresh later: {next} after {at}");
        at = next;
    }
    assert_eq!(host.ui.state.background_ticks, background + 10, "ticks while hidden");
    assert_eq!(host.ui.state.asleep_ticks, asleep, "the other loop sleeps");
    for delta in &host.ui.state.background_deltas[host.ui.state.background_deltas.len() - 10..] {
        assert!((delta * 1000.0 - period as f32).abs() < 0.01, "real time between ticks: {delta}");
    }
    // A wake 500 ms late (the platform throttled the timer): the delta is the real time that
    // passed since the last tick, one period before `at`.
    host.ui.run_due(at + 500.0);
    let late = *host.ui.state.background_deltas.last().unwrap() as f64;
    assert!((late * 1000.0 - (period + 500.0)).abs() < 0.05, "late tick delta {late}");
}

#[test]
fn a_game_loop_left_at_none_asks_for_no_wake_while_hidden() {
    let ui = Ui::new(App::default(), |_app: &mut App| {
        SkiaLayout::new()
            .fill()
            .children((DrawnGame::new().fill().on_game_loop(|_me, app: &mut App, _cx, _delta| app.asleep_ticks += 1).start_loop(0.0),))
    });
    let mut host = Headless::new(ui, 200, 100, 1.0);
    for _ in 0..3 {
        host.frame();
    }
    let ticks = host.ui.state.asleep_ticks;
    assert!(ticks > 0);
    let at = host.time_ms() + 16.0;
    assert_eq!(host.ui.run_due(at), None, "nothing to wake for: the CPU rests");
    host.ui.run_due(at + 1000.0);
    assert_eq!(host.ui.state.asleep_ticks, ticks, "no tick while hidden");
}
