//! A recycled list at rest: every row in the accessibility tree is at its own place, below the row
//! before it, and no row is read over another (C# AccessibilityRecycledRowsTests).

use drawnui::prelude::*;
use drawnui::testing::Headless;

const ROWS: usize = 500;
const HEIGHT: f32 = 720.0;

#[derive(Default)]
struct App {
    scroll: Handle<SkiaScroll>,
}

fn text(index: usize) -> String {
    let i = index + 1;
    format!("row {i}: {}", "some words of a message ".repeat(1 + i * 7 % 11))
}

fn host(width: i32) -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaStack::new()
                .spacing(6)
                .recycling_template(RecyclingTemplate::Enabled)
                .measure_items_strategy(MeasuringStrategy::MeasureVisible)
                .items(
                    |_: &App| ROWS,
                    || {
                        let mut label = Handle::default();
                        (SkiaLabel::new("").font_size(14).fill_x().accessibility_role(Aria::LIST_ITEM).assign(&mut label), label)
                    },
                    |label: &Handle<SkiaLabel>, _: &App, index, cx| {
                        if let Some(mut l) = cx.get_mut(*label) {
                            l.set_text(text(index));
                            l.set_accessibility_label(format!("row {}", index + 1));
                        }
                    },
                ),
        )
    });
    let mut host = Headless::new(ui, width, HEIGHT as i32, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.settle();
    host
}

fn rest(host: &mut Headless<App>) {
    host.settle();
    host.frame_after(1100.0);
    host.settle();
}

fn check(host: &Headless<App>, when: &str) -> String {
    let mut rows: Vec<(usize, Rect)> = host
        .ui
        .accessibility_nodes()
        .iter()
        .filter_map(|n| n.label.strip_prefix("row ").and_then(|i| i.parse().ok()).map(|i| (i, n.rect)))
        .collect();
    rows.sort_by_key(|r| r.0);
    let all = rows.iter().map(|(i, r)| format!("{i}: {:.0}-{:.0}", r.top, r.bottom)).collect::<Vec<_>>().join(", ");
    assert!(rows.len() > 2, "{when}: {all}");
    // A row just past the edge stays in the tree at its real place: the screen reader gets it as an
    // empty box at that edge, which lets a swipe go on to the next row (.NET scrolls that row in
    // instead). So: rows in order without a hole, each below the one before it, and the boxes the
    // screen reader gets (clipped by the scroll) never over one another.
    let seen = |r: Rect| (r.top.clamp(0.0, HEIGHT), r.bottom.clamp(0.0, HEIGHT));
    for (k, (i, r)) in rows.iter().enumerate() {
        assert!(r.bottom > -1.0 || k + 1 < rows.len() && rows[k + 1].1.top > -1.0, "{when}, row {i} far above the view: {all}");
        assert!(r.top < HEIGHT + 1.0 || k > 0 && rows[k - 1].1.bottom < HEIGHT + 1.0, "{when}, row {i} far below the view: {all}");
        if k > 0 {
            let (before, above) = rows[k - 1];
            assert!(*i == before + 1 && r.top >= above.bottom - 1.0, "{when}, row {i} out of place: {all}");
            assert!(seen(*r).0 >= seen(above).1 - 1.0, "{when}, row {i} read over row {before}: {all}");
        }
    }
    all
}

fn run(width: i32) {
    let mut host = host(width);
    let scroll = host.ui.state.scroll;
    let mut seen = std::collections::HashSet::new();
    for stop in 0..12 {
        if stop % 4 == 3 {
            host.ui.tree.cx().scroll_to(scroll, 0.0, -1.0e6, 250.0);
        } else {
            for _ in 0..1 + stop % 5 {
                host.wheel(width as f32 / 2.0, 360.0, if stop % 8 < 4 { -1.0 } else { 1.0 });
                for _ in 0..1 + stop % 3 {
                    host.frame_after(16.0);
                }
            }
        }
        rest(&mut host);
        seen.insert(check(&host, &format!("{width} wide, stop {stop}")));
    }
    // Row after row leaves at the top, 3 points at a time (from the start: the wheel stops end at
    // the bottom, where a move down goes nowhere).
    for step in 1..=24 {
        host.ui.tree.cx().scroll_to(scroll, 0.0, -(step as f32 * 3.0 + 400.0), 0.0);
        rest(&mut host);
        seen.insert(check(&host, &format!("{width} wide, step {step}")));
    }
    assert!(seen.len() > 15, "the list hardly moved: {}", seen.len());
}

#[test]
fn at_rest_every_row_in_the_accessibility_tree_is_at_its_own_place_360_wide() {
    run(360);
}

#[test]
fn at_rest_every_row_in_the_accessibility_tree_is_at_its_own_place_800_wide() {
    run(800);
}
