//! SkiaRichLabel markdown, read by the CommonMark standard: `markdown-samples.json` holds the texts
//! every DrawnUI engine reads the same way (the copy of DrawnUi.Net's
//! src/Net/Tests/DrawnUi.Net.Tests/markdown-samples.json, unchanged), plus the demo page's text.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hellorust/assets/OpenSans-Regular.ttf"));

/// Markdown and its spans: text, flags (b bold, i italic, s strikeout, u underline, c takes
/// taps), font size (0 = the label's), text color, background color, tag.
type Case = (&'static str, &'static [(&'static str, &'static str, i32, &'static str, &'static str, &'static str)]);

/// The spans of the demo's TextPage markdown.
const PAGE: Case = ("# Heading 1\n## Heading 2\n### Heading 3\nA paragraph with **bold**, *italic*, ~~strikethrough~~, `inline code` and a [tappable link](https://drawnui.net).\nSoft line breaks stay inside the paragraph.\n\n- Bullet item with **bold**\n- Second bullet\n1. Numbered item\n2. Another one, *emphasised*\n\n```\nconst label = new SkiaRichLabel();\nlabel.Text = \"# Hello\";\n```", &[
    ("Heading 1\n", "b", 24, "#FFFFFF", "", ""),
    ("Heading 2\n", "b", 19, "#FFFFFF", "", ""),
    ("Heading 3\n", "b", 17, "#FFFFFF", "", ""),
    ("A paragraph with ", "", 0, "", "", ""),
    ("bold", "b", 0, "", "", ""),
    (", ", "", 0, "", "", ""),
    ("italic", "i", 0, "", "", ""),
    (", ", "", 0, "", "", ""),
    ("strikethrough", "s", 0, "", "", ""),
    (", ", "", 0, "", "", ""),
    ("inline code", "", 0, "#FFFFFF", "#696969", ""),
    (" and a ", "", 0, "", "", ""),
    ("tappable link", "uc", 0, "#6495ED", "", "https://drawnui.net"),
    (".\nSoft line breaks stay inside the paragraph.\n", "", 0, "", "", ""),
    ("\u{2022} ", "", 0, "", "", ""),
    ("Bullet item with ", "", 0, "", "", ""),
    ("bold\n", "b", 0, "", "", ""),
    ("\u{2022} ", "", 0, "", "", ""),
    ("Second bullet\n", "", 0, "", "", ""),
    ("1. ", "", 0, "", "", ""),
    ("Numbered item\n", "", 0, "", "", ""),
    ("2. ", "", 0, "", "", ""),
    ("Another one, ", "", 0, "", "", ""),
    ("emphasised\n", "i", 0, "", "", ""),
    ("const label = new SkiaRichLabel();\n", "", 0, "#FFFFFF", "#222222", ""),
    ("label.Text = \"# Hello\";", "", 0, "#FFFFFF", "#222222", ""),
]);

fn hex(color: Option<Color>) -> String {
    color.map_or(String::new(), |c| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()))
}

/// The spans a rich label built from `markdown`, in the shape of the table.
fn spans(markdown: &str) -> Vec<(String, String, f32, String, String, String)> {
    let build = |rich: &mut Handle<SkiaRichLabel>| SkiaLayout::new().fill().children(SkiaRichLabel::new(markdown).font_size(15).assign(rich));
    let mut host = Headless::new(Ui::new(Handle::default(), build).font_bytes("FontText", FONT), 400, 400, 1.0);
    host.settle();
    let rich: &SkiaRichLabel = host.ui.tree.find(host.ui.state).unwrap();
    rich.label()
        .spans
        .iter()
        .map(|s| {
            let flags = [(s.is_bold, 'b'), (s.is_italic, 'i'), (s.strikeout, 's'), (s.underline, 'u'), (s.force_capture_input, 'c')];
            let flags = flags.iter().filter(|f| f.0).map(|f| f.1).collect();
            (s.text.clone(), flags, s.font_size.unwrap_or(0.0), hex(s.text_color), hex(s.background_color), s.tag.clone())
        })
        .collect()
}

#[test]
fn the_demo_page_reads_as_before() {
    let expected: Vec<_> = PAGE.1.iter().map(|e| (e.0.to_owned(), e.1.to_owned(), e.2 as f32, e.3.to_owned(), e.4.to_owned(), e.5.to_owned())).collect();
    assert_eq!(spans(PAGE.0), expected);
}

/// A span of the shared samples: [marks, text] or [marks, text, url]; b bold, i italic,
/// s strikethrough, c code, k code block, l link, 1 2 3 heading. Neighbours with the same marks
/// are one span, a line break belongs to the span before it.
fn sample_spans(markdown: &str) -> serde_json::Value {
    let build = |rich: &mut Handle<SkiaRichLabel>| {
        SkiaLayout::new().fill().children(SkiaRichLabel::new(markdown).font_size(16).code_background_color(Color::RED).assign(rich))
    };
    let mut host = Headless::new(Ui::new(Handle::default(), build).font_bytes("FontText", FONT), 400, 200, 1.0);
    host.settle();
    let rich: &SkiaRichLabel = host.ui.tree.find(host.ui.state).unwrap();
    let mut all: Vec<(String, String, String)> = Vec::new();
    for s in &rich.label().spans {
        let heading = match s.font_size {
            Some(25.0) => "1",
            Some(19.0) | Some(20.0) => "2",
            Some(18.0) => "3",
            _ => "",
        };
        let mut marks = heading.to_owned();
        for (on, mark) in [
            (s.is_bold && heading.is_empty(), 'b'),
            (s.is_italic, 'i'),
            (s.strikeout, 's'),
            (s.background_color == Some(Color::RED), 'c'),
            (s.background_color == Some(Color::from_argb(255, 0x22, 0x22, 0x22)), 'k'),
            (!s.tag.is_empty(), 'l'),
        ] {
            if on {
                marks.push(mark);
            }
        }
        match all.last_mut() {
            Some(last) if last.0 == marks && last.2 == s.tag => last.1.push_str(&s.text),
            _ => all.push((marks, s.text.clone(), s.tag.clone())),
        }
    }
    serde_json::Value::Array(
        all.into_iter()
            .map(|(marks, text, url)| if url.is_empty() { serde_json::json!([marks, text]) } else { serde_json::json!([marks, text, url]) })
            .collect(),
    )
}

#[test]
fn every_shared_sample_reads_as_written() {
    let file = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/markdown-samples.json")).unwrap();
    let samples: Vec<serde_json::Value> = serde_json::from_str(&file).unwrap();
    let mut wrong = Vec::new();
    for sample in &samples {
        let actual = sample_spans(sample["markdown"].as_str().unwrap());
        if actual != sample["spans"] {
            wrong.push(format!("{}\n  expected {}\n  actual   {}", sample["name"], sample["spans"], actual));
        }
    }
    assert!(wrong.is_empty(), "{} of {} wrong:\n{}", wrong.len(), samples.len(), wrong.join("\n"));
}

/// HTML and images: the words stay visible, as plain text.
#[test]
fn html_and_images_show_as_text() {
    let texts = |markdown: &str| spans(markdown).into_iter().map(|s| s.0).collect::<String>();
    assert_eq!(texts("A List<int> and <b>bold</b>"), "A List<int> and <b>bold</b>");
    assert_eq!(texts("<div>block</div>"), "<div>block</div>");
    assert_eq!(texts("See ![a cat](cat.png) here"), "See a cat here");
}

#[test]
fn without_markdown_the_text_is_one_span() {
    let build = |rich: &mut Handle<SkiaRichLabel>| {
        SkiaLayout::new().fill().children(SkiaRichLabel::new("**not bold** `x`").markdown_enabled(false).assign(rich))
    };
    let mut host = Headless::new(Ui::new(Handle::default(), build).font_bytes("FontText", FONT), 400, 100, 1.0);
    host.settle();
    let rich: &SkiaRichLabel = host.ui.tree.find(host.ui.state).unwrap();
    let texts: Vec<&str> = rich.label().spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, ["**not bold** `x`"]);
}

#[test]
fn a_new_text_or_font_size_builds_the_spans_again() {
    let build = |rich: &mut Handle<SkiaRichLabel>| SkiaLayout::new().fill().children(SkiaRichLabel::new("# Title").font_size(15).assign(rich));
    let mut host = Headless::new(Ui::new(Handle::default(), build).font_bytes("FontText", FONT), 400, 100, 1.0);
    host.settle();
    let id = host.ui.state;
    host.ui.tree.find_mut::<SkiaRichLabel>(id).unwrap().set_font_size(20);
    host.settle();
    assert_eq!(host.ui.tree.find::<SkiaRichLabel>(id).unwrap().label().spans[0].font_size, Some(29.0));
    host.ui.tree.find_mut::<SkiaRichLabel>(id).unwrap().set_text("*plain*");
    host.settle();
    let rich = host.ui.tree.find::<SkiaRichLabel>(id).unwrap();
    assert_eq!((rich.label().spans[0].text.as_str(), rich.label().spans[0].is_italic), ("plain", true));
}

/// `***bold italic***` and `___bold italic___` (CommonMark; C# SkiaMarkdownLabel draws both), as in
/// the DrawnUI .NET demo's markdown.
#[test]
fn triple_markers_are_bold_and_italic() {
    let got = spans("will ***auto-split*** it, ___SkiaMarkdownLabel___ here");
    let texts: Vec<(&str, &str)> = got.iter().map(|s| (s.0.as_str(), s.1.as_str())).collect();
    assert_eq!(texts, [("will ", ""), ("auto-split", "bi"), (" it, ", ""), ("SkiaMarkdownLabel", "bi"), (" here", "")]);
}
