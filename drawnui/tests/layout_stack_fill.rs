//! Stacks, rows, layers and wraps with Fill children, compared with what DrawnUI for .NET 1.11 draws
//! for the same trees (headless, 400 x 600, scale 1; the 24 trees DrawnUi.React checks in
//! dev/check-stack-fill.ts). A Fill child on a bounded main axis takes what the other children leave,
//! shared between the Fill children; an auto stack whose only children are Fill on its cross axis
//! takes the width (height) it is given.

use drawnui::prelude::*;
use drawnui::testing::Headless;

const F: LayoutOptions = LayoutOptions::Fill;
const ST: LayoutOptions = LayoutOptions::Start;
const C: LayoutOptions = LayoutOptions::Center;
const E: LayoutOptions = LayoutOptions::End;

#[derive(Default)]
struct App {
    root: Handle<SkiaLayout>,
}

/// A red shape: `w` / `h` < 0 = not set.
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

fn r(h: &Headless<App>, id: ControlId) -> String {
    let r = h.rect(id);
    format!("{},{},{}x{}", r.left.round(), r.top.round(), r.width().round(), r.height().round())
}

fn got(make: fn(&mut App) -> Build<SkiaLayout>) -> String {
    let ui = Ui::new(App::default(), move |app: &mut App| SkiaLayout::new().fill().children((make(app),)));
    let mut h = Headless::new(ui, 400, 600, 1.0);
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
            format!("{}[{}]", r(&h, k), inner.join(" "))
        })
        .collect();
    format!("root {} | {}", r(&h, root), kids.join(" ; "))
}

type Case = (&'static str, fn(&mut App) -> Build<SkiaLayout>, &'static str);

const CASES: &[Case] = &[
    ("stack Start: 120x30 + Fill h20", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(120.0, 30.0), s(-1.0, 20.0).horizontal_options(F))),
        "root 0,0,120x50 | 0,0,120x30[] ; 0,30,120x20[]"),
    ("row Start: 40x80 + vertical Fill w30", |a| SkiaLayout::row().spacing(0).vertical_options(ST).horizontal_options(ST).assign(&mut a.root).children((s(40.0, 80.0), s(30.0, -1.0).vertical_options(F))),
        "root 0,0,70x80 | 0,0,40x80[] ; 40,0,30x80[]"),
    ("row Fill: 50x30 + Fill h30", |a| SkiaLayout::row().spacing(0).horizontal_options(F).assign(&mut a.root).children((s(50.0, 30.0), s(-1.0, 30.0).horizontal_options(F))),
        "root 0,0,400x30 | 0,0,50x30[] ; 50,0,350x30[]"),
    ("row Fill: Fill + Fill", |a| SkiaLayout::row().spacing(0).horizontal_options(F).assign(&mut a.root).children((s(-1.0, 30.0).horizontal_options(F), s(-1.0, 30.0).horizontal_options(F))),
        "root 0,0,400x30 | 0,0,200x30[] ; 200,0,200x30[]"),
    ("stack h300: h50 + vertical Fill", |a| SkiaLayout::column().spacing(0).height_request(300).assign(&mut a.root).children((s(-1.0, 50.0).horizontal_options(F), s(-1.0, -1.0).horizontal_options(F).vertical_options(F))),
        "root 0,0,400x300 | 0,0,400x50[] ; 0,50,400x250[]"),
    ("stack Start: only a Fill h20", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(-1.0, 20.0).horizontal_options(F),)),
        "root 0,0,400x20 | 0,0,400x20[]"),
    ("row Start: 50x30 + Fill h30", |a| SkiaLayout::row().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(50.0, 30.0), s(-1.0, 30.0).horizontal_options(F))),
        "root 0,0,400x30 | 0,0,50x30[] ; 50,0,350x30[]"),
    ("stack Start: 120x30 + Center 60x20", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(120.0, 30.0), s(60.0, 20.0).horizontal_options(C))),
        "root 0,0,120x50 | 0,0,120x30[] ; 30,30,60x20[]"),
    ("stack: Fill max100 + Center max100", |a| SkiaLayout::column().spacing(0).assign(&mut a.root).children((s(-1.0, 20.0).horizontal_options(F).maximum_width_request(100), s(-1.0, 20.0).horizontal_options(C).maximum_width_request(100))),
        "root 0,0,400x40 | 0,0,100x20[] ; 200,20,0x20[]"),
    ("stack Start: 120x30 + End 60x20", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(120.0, 30.0), s(60.0, 20.0).horizontal_options(E))),
        "root 0,0,120x50 | 0,0,120x30[] ; 60,30,60x20[]"),
    ("row Start: 40x80 + vertical Center 30x20", |a| SkiaLayout::row().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(40.0, 80.0), s(30.0, 20.0).vertical_options(C))),
        "root 0,0,70x80 | 0,0,40x80[] ; 40,30,30x20[]"),
    ("stack Start holding a Fill stack", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(150.0, 10.0), SkiaLayout::column().spacing(0).horizontal_options(F).children((s(-1.0, 20.0).horizontal_options(F),)))),
        "root 0,0,150x30 | 0,0,150x10[] ; 0,10,150x20[0,10,150x20]"),
    ("auto layer: 120x30 + Fill", |a| SkiaLayout::layer().spacing(0).horizontal_options(ST).vertical_options(ST).assign(&mut a.root).children((s(120.0, 30.0), s(-1.0, -1.0).horizontal_options(F).vertical_options(F))),
        "root 0,0,120x30 | 0,0,120x30[] ; 0,0,120x30[]"),
    ("auto layer: only a Fill with no content", |a| SkiaLayout::layer().spacing(0).horizontal_options(ST).vertical_options(ST).assign(&mut a.root).children((s(-1.0, -1.0).horizontal_options(F).vertical_options(F),)),
        "root 0,0,400x600 | 0,0,400x600[]"),
    ("stack Start with Padding 10: 120x30 + Fill h20", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).padding(10).assign(&mut a.root).children((s(120.0, 30.0), s(-1.0, 20.0).horizontal_options(F))),
        "root 0,0,140x70 | 10,10,120x30[] ; 10,40,120x20[]"),
    ("stack Start, margins 5: 120x30 + Fill h20", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(120.0, 30.0).margin(5), s(-1.0, 20.0).horizontal_options(F).margin(5))),
        "root 0,0,130x70 | 5,5,120x30[] ; 5,45,120x20[]"),
    ("row Fill: 50 + Fill max100 + Fill", |a| SkiaLayout::row().spacing(0).horizontal_options(F).assign(&mut a.root).children((s(50.0, 30.0), s(-1.0, 30.0).horizontal_options(F).maximum_width_request(100), s(-1.0, 30.0).horizontal_options(F))),
        "root 0,0,400x30 | 0,0,50x30[] ; 50,0,100x30[] ; 150,0,175x30[]"),
    ("row Fill: Fill min300 + Fill", |a| SkiaLayout::row().spacing(0).horizontal_options(F).assign(&mut a.root).children((s(-1.0, 30.0).horizontal_options(F).minimum_width_request(300), s(-1.0, 30.0).horizontal_options(F))),
        "root 0,0,400x30 | 0,0,300x30[] ; 300,0,200x30[]"),
    ("stack h300: vertical Fill + vertical Fill", |a| SkiaLayout::column().spacing(0).height_request(300).assign(&mut a.root).children((s(-1.0, -1.0).horizontal_options(F).vertical_options(F), s(-1.0, -1.0).horizontal_options(F).vertical_options(F))),
        "root 0,0,400x300 | 0,0,400x150[] ; 0,150,400x150[]"),
    ("stack h300, Spacing 10: h50 + vertical Fill", |a| SkiaLayout::column().spacing(10).height_request(300).assign(&mut a.root).children((s(-1.0, 50.0).horizontal_options(F), s(-1.0, -1.0).horizontal_options(F).vertical_options(F))),
        "root 0,0,400x300 | 0,0,400x50[] ; 0,60,400x240[]"),
    ("auto wrap, Spacing 8: five 100x30", |a| SkiaLayout::wrap().spacing(8).assign(&mut a.root).children((s(100.0, 30.0), s(100.0, 30.0), s(100.0, 30.0), s(100.0, 30.0), s(100.0, 30.0))),
        "root 0,0,400x68 | 0,0,100x30[] ; 108,0,100x30[] ; 216,0,100x30[] ; 0,38,100x30[] ; 108,38,100x30[]"),
    ("row Fill, Spacing 10: 50 + Fill + 50", |a| SkiaLayout::row().spacing(10).horizontal_options(F).assign(&mut a.root).children((s(50.0, 30.0), s(-1.0, 30.0).horizontal_options(F), s(50.0, 30.0))),
        "root 0,0,400x30 | 0,0,50x30[] ; 60,0,280x30[] ; 350,0,50x30[]"),
    ("stack Start: 80x20 + vertical Fill w60", |a| SkiaLayout::column().spacing(0).horizontal_options(ST).vertical_options(ST).assign(&mut a.root).children((s(80.0, 20.0), s(60.0, -1.0).vertical_options(F))),
        "root 0,0,80x600 | 0,0,80x20[] ; 0,20,60x580[]"),
    ("row Start, margins 5: 50x30 + Fill h30", |a| SkiaLayout::row().spacing(0).horizontal_options(ST).assign(&mut a.root).children((s(50.0, 30.0).margin(5), s(-1.0, 30.0).horizontal_options(F).margin(5))),
        "root 0,0,400x40 | 5,5,50x30[] ; 65,5,330x30[]"),
];

#[test]
fn stacks_with_fill_children_lay_out_as_dotnet() {
    let mut fails = Vec::new();
    for (name, make, expected) in CASES {
        let got = got(*make);
        if got != *expected {
            fails.push(format!("{name}\n  got      {got}\n  expected {expected}"));
        }
    }
    assert!(fails.is_empty(), "{} of {} differ from DrawnUI for .NET:\n{}", fails.len(), CASES.len(), fails.join("\n"));
}
