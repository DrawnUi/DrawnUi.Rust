//! Stacks and rows holding labels (OpenSans 16 px), compared with what DrawnUI for .NET 1.11 draws for
//! the same trees (headless, 400 x 600 points at scale 1, 2 and 3; the 11 trees DrawnUi.React checks
//! in dev/check-stack-fill-text.ts). Rects in pixels.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));
const F: LayoutOptions = LayoutOptions::Fill;
const ST: LayoutOptions = LayoutOptions::Start;
const LONG: &str = "This is a long text that will wrap across several lines in a narrow column of the layout";

#[derive(Default)]
struct App {
    root: Handle<SkiaLayout>,
}

fn s(w: f32, h: f32) -> Build<SkiaShape> {
    let mut b = SkiaShape::new().background_color(Color::from_rgb(255, 0, 0));
    if w >= 0.0 {
        b = b.width_request(w);
    }
    if h >= 0.0 {
        b = b.height_request(h);
    }
    b
}

fn t(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(16)
}

fn r(h: &Headless<App>, id: ControlId) -> String {
    let r = h.rect(id);
    format!("{},{},{}x{}", r.left.round(), r.top.round(), r.width().round(), r.height().round())
}

fn got(make: fn(&mut App) -> Build<SkiaLayout>, scale: f32) -> String {
    let ui = Ui::new(App::default(), move |app: &mut App| SkiaLayout::new().fill().children((make(app),))).font_bytes("Default", FONT);
    let mut h = Headless::new(ui, (400.0 * scale) as i32, (600.0 * scale) as i32, scale);
    for _ in 0..3 {
        h.frame_after(16.0);
    }
    let root: ControlId = h.ui.state.root.into();
    let kids: Vec<String> = h
        .ui
        .tree
        .children(root)
        .to_vec()
        .into_iter()
        .map(|k| {
            let inner: Vec<String> = h.ui.tree.children(k).to_vec().into_iter().map(|g| r(&h, g)).collect();
            if inner.is_empty() { r(&h, k) } else { format!("{}[{}]", r(&h, k), inner.join(" ")) }
        })
        .collect();
    format!("root {} | {}", r(&h, root), kids.join(" ; "))
}

type Case = (&'static str, fn(&mut App) -> Build<SkiaLayout>, [&'static str; 3]);

const CASES: &[Case] = &[
    ("stack Start: wrapped label + Fill h1", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((t(LONG), s(-1.0, 1.0).horizontal_options(F))),
        ["root 0,0,399x45 | 0,0,399x44 ; 0,44,399x1", "root 0,0,799x90 | 0,0,799x88 ; 0,88,799x2", "root 0,0,1198x133 | 0,0,1198x130 ; 0,130,1198x3"]),
    ("row Fill: label + Fill h10 + label", |a| SkiaLayout::row().spacing(0).horizontal_options(F).assign(&mut a.root).children((t("Left"), s(-1.0, 10.0).horizontal_options(F), t("Right"))),
        ["root 0,0,400x22 | 0,0,28x22 ; 28,0,334x10 ; 362,0,38x22", "root 0,0,800x44 | 0,0,57x44 ; 57,0,667x20 ; 724,0,76x44", "root 0,0,1200x65 | 0,0,85x65 ; 85,0,1000x30 ; 1085,0,115x65"]),
    ("stack Start: 300x10 + Fill stack holding a wrapped label", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(300.0, 10.0), SkiaLayout::column().spacing(0).horizontal_options(F).children((t(LONG),)))),
        ["root 0,0,400x54 | 0,0,300x10 ; 0,10,400x44[0,10,399x44]", "root 0,0,800x108 | 0,0,600x20 ; 0,20,800x88[0,20,799x88]", "root 0,0,1200x160 | 0,0,900x30 ; 0,30,1200x130[0,30,1198x130]"]),
    ("row Fill: 100x20 + Fill wrapped label", |a| SkiaLayout::row().spacing(0).horizontal_options(F).assign(&mut a.root).children((s(100.0, 20.0), t(LONG).horizontal_options(F))),
        ["root 0,0,400x66 | 0,0,100x20 ; 100,0,300x66", "root 0,0,800x132 | 0,0,200x40 ; 200,0,600x132", "root 0,0,1200x195 | 0,0,300x60 ; 300,0,900x195"]),
    ("row Start, Spacing 8: label + vertical Fill w2 + label", |a| SkiaLayout::row().spacing(8).horizontal_options(ST).assign(&mut a.root).children((t("Short"), s(2.0, -1.0).vertical_options(F), t("Other"))),
        ["root 0,0,101x22 | 0,0,40x22 ; 48,0,2x22 ; 58,0,43x22", "root 0,0,204x44 | 0,0,81x44 ; 97,0,4x44 ; 117,0,87x44", "root 0,0,305x65 | 0,0,121x65 ; 145,0,6x65 ; 175,0,130x65"]),
    ("stack w200: wrapped label", |a| SkiaLayout::column().spacing(0).width_request(200).assign(&mut a.root).children((t(LONG),)),
        ["root 0,0,200x88 | 0,0,193x88", "root 0,0,400x176 | 0,0,386x176", "root 0,0,600x260 | 0,0,578x260"]),
    ("stack Start max200: wrapped label + Fill h1", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).maximum_width_request(200).assign(&mut a.root).children((t(LONG), s(-1.0, 1.0).horizontal_options(F))),
        ["root 0,0,193x89 | 0,0,193x88 ; 0,88,193x1", "root 0,0,386x178 | 0,0,386x176 ; 0,176,386x2", "root 0,0,578x263 | 0,0,578x260 ; 0,260,578x3"]),
    ("label widths are rounded to whole pixels", |a| SkiaLayout::row().spacing(0).horizontal_options(ST).assign(&mut a.root).children((t("World"), t("Tab"), t("Hello"))),
        ["root 0,0,112x22 | 0,0,45x22 ; 45,0,28x22 ; 73,0,39x22", "root 0,0,222x44 | 0,0,90x44 ; 90,0,55x44 ; 145,0,77x44", "root 0,0,334x65 | 0,0,135x65 ; 135,0,83x65 ; 218,0,116x65"]),
    ("label at 15 px: line height rounded", |a| SkiaLayout::row().spacing(0).horizontal_options(ST).assign(&mut a.root).children((t("Hello").font_size(15),)),
        ["root 0,0,36x20 | 0,0,36x20", "root 0,0,72x41 | 0,0,72x41", "root 0,0,108x61 | 0,0,108x61"]),
    ("two lines at 15 px: each line rounded", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((t(LONG).font_size(15),)),
        ["root 0,0,387x40 | 0,0,387x40", "root 0,0,773x82 | 0,0,773x82", "root 0,0,1160x122 | 0,0,1160x122"]),
    ("stack Start max250: wrapped label + Fill h5", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).maximum_width_request(250).assign(&mut a.root).children((t(LONG), s(-1.0, 5.0).horizontal_options(F))),
        ["root 0,0,233x71 | 0,0,233x66 ; 0,66,233x5", "root 0,0,467x142 | 0,0,467x132 ; 0,132,467x10", "root 0,0,700x210 | 0,0,700x195 ; 0,195,700x15"]),
];

#[test]
fn stacks_with_labels_lay_out_as_dotnet() {
    let mut fails = Vec::new();
    for (name, make, expected) in CASES {
        for (k, scale) in [1.0, 2.0, 3.0].into_iter().enumerate() {
            let got = got(*make, scale);
            if got != expected[k] {
                fails.push(format!("{name}, scale {scale}\n  got      {got}\n  expected {}", expected[k]));
            }
        }
    }
    assert!(fails.is_empty(), "{} of {} differ from DrawnUI for .NET:\n{}", fails.len(), CASES.len() * 3, fails.join("\n"));
}
