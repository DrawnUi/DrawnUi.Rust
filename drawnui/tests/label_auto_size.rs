//! AutoSize FitHorizontal (DrawnUI SkiaLabel): a one-line label shrinks its font until the text
//! fits the width, never grows past `font_size`, and comes back up for a shorter text.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));
const SCALE: f32 = 3.0;
/// A 62 point tile with a 2 point margin on each side.
const ROOM: f32 = 58.0;

#[derive(Default)]
struct App {
    label: Handle<SkiaLabel>,
}

fn host(text: &'static str, auto: AutoSizeType) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaLabel::new(text)
            .font_size(9)
            .character_spacing(2)
            .max_lines(1)
            .line_break_mode(LineBreakMode::NoWrap)
            .auto_size(auto)
            .width_request(ROOM)
            .assign(&mut app.label),))
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 300, 200, SCALE);
    host.settle();
    host
}

/// Line count and the widest line, pixels.
fn lines(host: &Headless<App>) -> (usize, f32) {
    let label = host.ui.tree.find::<SkiaLabel>(host.ui.state.label).unwrap();
    (label.lines_count(), label.lines().fold(0f32, |w, (_, x)| w.max(x)))
}

#[test]
fn a_long_title_shrinks_to_the_width() {
    let room = ROOM * SCALE;
    let (count, plain) = lines(&host("PORTRAIT MONOCHROME", AutoSizeType::None));
    assert!(count == 1 && plain > room, "the test text overflows without AutoSize: {plain}");
    let (count, fitted) = lines(&host("PORTRAIT MONOCHROME", AutoSizeType::FitHorizontal));
    assert_eq!(count, 1);
    assert!(fitted <= room + 1.0, "fitted line {fitted} px in {room} px");
    assert!(fitted > room * 0.95, "the largest font that fits: {fitted} px in {room} px");
}

#[test]
fn a_short_title_keeps_the_font_size() {
    let plain = lines(&host("BW", AutoSizeType::None));
    assert_eq!(lines(&host("BW", AutoSizeType::FitHorizontal)), plain);
}

#[test]
fn the_size_comes_back_for_a_shorter_text() {
    let mut host = host("PORTRAIT MONOCHROME", AutoSizeType::FitHorizontal);
    let label = host.ui.state.label;
    host.ui.tree.get_mut(label).map(|mut me| me.set_text("BW"));
    host.settle();
    assert_eq!(lines(&host), lines(&self::host("BW", AutoSizeType::None)));
}

/// DrawnUi.Net (measured on its headless host): a NoWrap line wider than the label starts at the
/// label's left edge and is cut on the right, even when centered.
#[test]
fn an_overflowing_centered_line_starts_at_the_left() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().width_request(62).children((SkiaLabel::new("GOLDEN PORTRAIT")
            .font_size(9)
            .character_spacing(2)
            .max_lines(1)
            .line_break_mode(LineBreakMode::NoWrap)
            .horizontal_options(LayoutOptions::Center)
            .horizontal_text_alignment(TextAlignment::Center)
            .margin((2, 0, 2, 4))
            .assign(&mut app.label),))
    })
    .font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 300, 200, SCALE);
    host.settle();
    let id = host.ui.state.label;
    let rect = host.ui.tree.base(id).unwrap().rect;
    let label = host.ui.tree.find::<SkiaLabel>(id).unwrap();
    let line = label.text_lines().next().unwrap().rect;
    assert!(line.width() > rect.width(), "the text overflows: {} in {}", line.width(), rect.width());
    assert!((line.left - rect.left).abs() < 1.0, "line starts at {}, label at {}", line.left, rect.left);
}

/// DrawnUi.Net (measured): right-to-left text that overflows starts at the left edge too.
#[test]
fn an_overflowing_right_to_left_line_starts_at_the_right() {
    for alignment in [TextAlignment::Start, TextAlignment::Center, TextAlignment::End] {
        let ui = Ui::new(App::default(), move |app: &mut App| {
            SkiaLayout::new().width_request(62).children((SkiaLabel::new("שלום עולם שלום עולם שלום")
                .font_size(9)
                .max_lines(1)
                .line_break_mode(LineBreakMode::NoWrap)
                .horizontal_options(LayoutOptions::Fill)
                .horizontal_text_alignment(alignment)
                .assign(&mut app.label),))
        })
        .font_bytes("Default", FONT);
        let mut host = Headless::new(ui, 300, 200, SCALE);
        host.settle();
        let id = host.ui.state.label;
        let rect = host.ui.tree.base(id).unwrap().rect;
        let label = host.ui.tree.find::<SkiaLabel>(id).unwrap();
        let line = label.text_lines().next().unwrap();
        assert!(line.base_rtl, "{alignment:?}: the line reads right to left");
        assert!(line.rect.width() > rect.width(), "{alignment:?}: the text overflows");
        assert!((line.rect.right - rect.right).abs() < 1.0, "{alignment:?}: line ends at {}, label at {}", line.rect.right, rect.right);
    }
}
