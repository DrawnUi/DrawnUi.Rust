//! Changes among measured rows of a MeasureVisible list (DrawnUi.Net ListMiddleChangesTests):
//! replace, insert, remove and their mixes, in a column, a horizontal row and two columns. After
//! settling every row on screen sits where the sizes of the rows before it say.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Column,
    Row,
    Split2,
}

#[derive(Default)]
struct App {
    rows: Vec<u32>,
    next: u32,
    list: Handle<SkiaLayout>,
    kind: Option<Kind>,
}

const GAP: f32 = 4.0;

/// Three sizes, from the id.
fn size(id: u32) -> f32 {
    40.0 + (id % 3) as f32 * 16.0
}

fn row() -> (Build<SkiaLayout>, Handle<SkiaLayout>) {
    let mut h = Handle::default();
    (SkiaLayer::new().accessibility_role(Aria::OPTION).assign(&mut h), h)
}

fn bind(h: &Handle<SkiaLayout>, a: &App, i: usize, cx: &mut Cx) {
    let id = a.rows[i];
    if let Some(mut m) = cx.get_mut(*h) {
        match a.kind.unwrap() {
            Kind::Row => {
                m.set_width_request(size(id));
                m.set_height_request(50.0);
            }
            _ => {
                m.set_horizontal_options(LayoutOptions::Fill);
                m.set_height_request(size(id));
            }
        }
        m.set_accessibility_label(id.to_string());
    }
}

fn host(kind: Kind) -> Headless<App> {
    let ui = Ui::new(App { kind: Some(kind), next: 1000, ..Default::default() }, |a: &mut App| {
        a.rows = (100..300).collect();
        let base = match a.kind.unwrap() {
            Kind::Column => SkiaStack::new().fill_x(),
            Kind::Row => SkiaRow::new(),
            Kind::Split2 => SkiaStack::new().fill_x().split(2),
        };
        let list = base.spacing(GAP).measure_items_strategy(MeasuringStrategy::MeasureVisible).items(|a: &App| a.rows.len(), row, bind).assign(&mut a.list);
        let scroll = SkiaScroll::new().fill().content(list);
        if a.kind == Some(Kind::Row) { scroll.orientation(ScrollOrientation::Horizontal) } else { scroll }
    });
    let mut h = Headless::new(ui, 390, 500, 1.0);
    h.ui.set_accessibility_enabled(true);
    h.settle();
    let (x, y, d) = if kind == Kind::Row { (200.0, 250.0, 0.0) } else { (195.0, 250.0, -0.5) };
    for _ in 0..12 {
        if kind == Kind::Row { h.wheel_horizontal(x, y, -0.5); } else { h.wheel(x, y, d); }
        h.settle();
    }
    h
}

/// (index, rect) of the rows on screen, by index.
fn shown(h: &Headless<App>) -> Vec<(usize, Rect)> {
    let rows = &h.ui.state.rows;
    let mut out: Vec<_> = h.ui.accessibility_nodes().iter().filter(|n| n.role == "option" && n.rect.bottom > 0.0 && n.rect.top < 500.0 && n.rect.right > 0.0 && n.rect.left < 390.0)
        .map(|n| (rows.iter().position(|r| r.to_string() == n.label.as_str()).expect("a row of the data"), n.rect)).collect();
    out.sort_by_key(|r| r.0);
    out
}

fn check(h: &Headless<App>, what: &str) {
    let kind = h.ui.state.kind.unwrap();
    let rows = &h.ui.state.rows;
    let shown = shown(h);
    assert!(shown.len() > 3, "{kind:?} {what}: rows on screen {shown:?}");
    for w in shown.windows(2) {
        // Two columns: the other row of a line can be off the screen while this one is not.
        let step = if kind == Kind::Split2 { w[1].0 / 2 - w[0].0 / 2 <= 1 } else { w[1].0 == w[0].0 + 1 };
        assert!(step, "{kind:?} {what}: a row is missing between {:?}", w);
    }
    let near = |a: f32, b: f32| (a - b).abs() < 1.01;
    for &(i, r) in &shown {
        let s = size(rows[i]);
        let ok = if kind == Kind::Row { near(r.width(), s) } else { near(r.height(), s) };
        assert!(ok, "{kind:?} {what}: row {i} (id {}) is {r:?}, its size {s}", rows[i]);
    }
    match kind {
        Kind::Column | Kind::Row => {
            for w in shown.windows(2) {
                let (a, b) = (w[0].1, w[1].1);
                let ok = if kind == Kind::Row { near(b.left, a.right + GAP) } else { near(b.top, a.bottom + GAP) };
                assert!(ok, "{kind:?} {what}: row {} at {b:?} after row {} at {a:?}", w[1].0, w[0].0);
            }
        }
        Kind::Split2 => {
            for w in shown.windows(2) {
                let (a, b) = (w[0], w[1]);
                if a.0 / 2 == b.0 / 2 {
                    assert!(near(a.1.top, b.1.top), "{kind:?} {what}: rows {} and {} share a line: {a:?} {b:?}", a.0, b.0);
                } else {
                    // b starts a line: under the taller of the line before.
                    let line = a.0 / 2;
                    let bottom = shown.iter().filter(|r| r.0 / 2 == line).map(|r| r.1.bottom).fold(f32::MIN, f32::max);
                    let full = shown.iter().filter(|r| r.0 / 2 == line).count() == 2 || line * 2 + 1 >= rows.len();
                    if full {
                        assert!(near(b.1.top, bottom + GAP), "{kind:?} {what}: line of row {} at {:?}, the line before ends at {bottom}", b.0, b.1);
                    }
                }
            }
        }
    }
}

fn first(h: &Headless<App>) -> usize {
    shown(h)[0].0 + 1
}

type Mix = fn(&mut App, &mut Cx, usize);

fn new_id(a: &mut App) -> u32 {
    a.next += 1;
    a.next
}

fn replace(a: &mut App, cx: &mut Cx, i: usize) {
    a.rows[i] = new_id(a) + 1; // another size
    cx.items_changed(a.list, i);
}

fn insert(a: &mut App, cx: &mut Cx, i: usize, n: usize) {
    for k in 0..n {
        let id = new_id(a);
        a.rows.insert(i + k, id);
    }
    cx.items_inserted(a.list, i, n);
}

const MIXES: &[(&str, Mix)] = &[
    ("replace one", |a, cx, i| replace(a, cx, i)),
    ("replace several one by one", |a, cx, i| (0..4).for_each(|k| replace(a, cx, i + k))),
    ("insert one", |a, cx, i| insert(a, cx, i, 1)),
    ("insert 24", |a, cx, i| insert(a, cx, i, 24)),
    ("insert at two places", |a, cx, i| {
        insert(a, cx, i, 1);
        insert(a, cx, i + 6, 2);
    }),
    ("remove then insert at the same place", |a, cx, i| {
        a.rows.remove(i);
        cx.items_removed(a.list, i, 1);
        insert(a, cx, i, 1);
    }),
    ("insert at the top and in the middle", |a, cx, i| {
        insert(a, cx, 0, 3);
        insert(a, cx, i + 3, 1);
    }),
    ("replace and append", |a, cx, i| {
        replace(a, cx, i);
        let len = a.rows.len();
        insert(a, cx, len, 5);
    }),
];

fn run(kind: Kind) {
    for (what, mix) in MIXES {
        let mut h = host(kind);
        check(&h, "before");
        let i = first(&h);
        let (state, mut cx) = (&mut h.ui.state, h.ui.tree.cx());
        mix(state, &mut cx, i);
        h.settle();
        check(&h, what);
    }
}

#[test]
fn changes_among_measured_rows_of_a_column() {
    run(Kind::Column);
}

#[test]
fn changes_among_measured_rows_of_a_horizontal_row() {
    run(Kind::Row);
}

#[test]
fn changes_among_measured_rows_of_two_columns() {
    run(Kind::Split2);
}
