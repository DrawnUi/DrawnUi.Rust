//! A label sized by its own text, given exactly that width back, keeps its text on one line and
//! uncut (DrawnUI SkiaLabel: a word gets 1 px of room, the character fit rounds, as the width it
//! reports is rounded). Plain, one line with an ellipsis, spans, a rich label and a button caption,
//! over many texts, font sizes and screen scales.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));
const TEXTS: [&str; 14] = ["2m ago", "9m ago", "8m ago", "tests", "Tab", "Left", "OK", "Settings", "1.8.17", "Wi", "fill", "Back", "Ïj", "12:45"];
const SCALES: [f32; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.625, 3.0];

#[derive(Clone, Copy, Debug)]
enum Kind {
    Plain,
    OneLine,
    Spans,
    Rich,
    Button,
}

#[derive(Default)]
struct App {
    label: Handle<SkiaLabel>,
    rich: Handle<SkiaRichLabel>,
    button: Handle<SkiaButton>,
    kind: Option<Kind>,
}

impl App {
    fn id(&self) -> ControlId {
        match self.kind.unwrap() {
            Kind::Rich => self.rich.id(),
            Kind::Button => self.button.id(),
            _ => self.label.id(),
        }
    }
}

fn build(kind: Kind, text: &'static str, size: f32, width: Option<f32>) -> Box<dyn FnMut(&mut App) -> Build<SkiaLayout>> {
    Box::new(move |app: &mut App| {
        app.kind = Some(kind);
        let width = |w: f32| width.unwrap_or(w);
        match kind {
            Kind::Plain => SkiaLayout::row().children((SkiaLabel::new(text).font_size(size).width_request(width(-1.0)).assign(&mut app.label),)),
            Kind::OneLine => SkiaLayout::row().children((SkiaLabel::new(text).font_size(size).max_lines(1).width_request(width(-1.0)).assign(&mut app.label),)),
            Kind::Spans => SkiaLayout::row().children((SkiaLabel::new("")
                .font_size(size)
                .spans(vec![TextSpan::new(&text[..text.ceil_char_boundary(1)]), TextSpan::new(&text[text.ceil_char_boundary(1)..])])
                .width_request(width(-1.0))
                .assign(&mut app.label),)),
            Kind::Rich => SkiaLayout::row().children((SkiaRichLabel::new(text).font_size(size).width_request(width(-1.0)).assign(&mut app.rich),)),
            Kind::Button => SkiaLayout::row().children((SkiaButton::new(text).font_size(size).width_request(width(-1.0)).assign(&mut app.button),)),
        }
    })
}

fn host(kind: Kind, text: &'static str, size: f32, scale: f32, width: Option<f32>) -> Headless<App> {
    let ui = Ui::new(App::default(), build(kind, text, size, width)).font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 600, 200, scale);
    host.settle();
    host
}

/// Line count and the text shown, of the control's label.
fn shown(host: &Headless<App>) -> (usize, String) {
    let id = host.ui.state.id();
    let mut ids = vec![id];
    while let Some(c) = ids.pop() {
        let label = host.ui.tree.find::<SkiaLabel>(c).or_else(|| host.ui.tree.find::<SkiaRichLabel>(c).map(|r| r.label()));
        if let Some(label) = label {
            return (label.lines_count(), label.lines().map(|(t, _)| t).collect());
        }
        ids.extend(host.ui.tree.children(c).iter().copied());
    }
    panic!("no label");
}

#[test]
fn a_label_given_its_own_width_stays_on_one_line_and_uncut() {
    let mut bad = Vec::new();
    for kind in [Kind::Plain, Kind::OneLine, Kind::Spans, Kind::Rich, Kind::Button] {
        for scale in SCALES {
            for size in 10..=20 {
                for text in TEXTS {
                    let natural = host(kind, text, size as f32, scale, None);
                    let own = natural.rect(natural.ui.state.id()).width() / scale;
                    let given = host(kind, text, size as f32, scale, Some(own));
                    let (lines, shown) = shown(&given);
                    if lines != 1 || shown.replace(' ', "") != text.replace(' ', "") {
                        bad.push(format!("{kind:?} {text:?} {size} pt x{scale}: {lines} lines {shown:?} at {own} pt"));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of {} cut or wrapped:\n{}", bad.len(), 5 * SCALES.len() * 11 * TEXTS.len(), bad[..bad.len().min(25)].join("\n"));
}
