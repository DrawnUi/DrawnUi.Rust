//! `Ui::add_symbols` / `Ui::add_emojis`: characters the text font lacks (an arrow, a math sign, a
//! dingbat, an emoji) draw from the registered subsets named in `font_family_fallback`.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));

#[derive(Default)]
struct App {
    label: Handle<SkiaLabel>,
}

/// Width of `text` with or without the subsets, the system fonts left out.
fn width(text: &'static str, subsets: bool) -> f32 {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaLabel::new(text)
            .font_size(30)
            .system_font_fallback(false)
            .font_family_fallback("FontSymbols, FontSymbols2, FontEmoji")
            .horizontal_options(LayoutOptions::Start)
            .assign(&mut app.label),))
    })
    .font_bytes("Default", FONT);
    let ui = if subsets { ui.add_symbols().add_emojis() } else { ui };
    let mut h = Headless::new(ui, 400, 200, 1.0);
    h.settle();
    h.rect(h.ui.state.label).width()
}

#[test]
fn symbols_and_emojis_draw_from_the_subsets() {
    for text in ["\u{2191}", "\u{2200}", "\u{2714}", "\u{1F600}"] {
        let (without, with) = (width(text, false), width(text, true));
        assert!(with > 10.0, "{text:?} measures as a glyph with the subsets: {with}");
        assert_ne!(with, without, "{text:?} comes from a subset, not the text font's missing glyph: {with} vs {without}");
    }
}
