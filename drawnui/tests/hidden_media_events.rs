//! A hidden SkiaLottie still reports that its file loaded or failed, in the next frame, as
//! DrawnUi.Net does: an app that shows the control only once it is loaded hears it.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const LOTTIE: &[u8] = include_bytes!("lottie/ok.json");

#[derive(Default)]
struct App {
    log: Vec<String>,
}

fn run(source: &'static str) -> Vec<String> {
    let ui = Ui::new(App::default(), move |_: &mut App| {
        SkiaLayout::column().children((SkiaLottie::new(source)
            .is_visible(false)
            .width_request(50)
            .height_request(50)
            .on_success(|_, a: &mut App, _, s| a.log.push(format!("ok {s}")))
            .on_error(|_, a: &mut App, _, s| a.log.push(format!("error {s}"))),))
    });
    let mut h = Headless::new(ui, 200, 200, 1.0);
    h.frame();
    h.deliver_assets(|u| (u == "hidden-ok.json").then(|| LOTTIE.to_vec()));
    for _ in 0..3 {
        h.frame_after(16.0);
    }
    std::mem::take(&mut h.ui.state.log)
}

#[test]
fn a_hidden_lottie_reports_that_its_file_loaded() {
    assert_eq!(run("hidden-ok.json"), ["ok hidden-ok.json"]);
}

#[test]
fn a_hidden_lottie_reports_that_its_file_failed() {
    assert_eq!(run("hidden-none.json"), ["error hidden-none.json"]);
}
