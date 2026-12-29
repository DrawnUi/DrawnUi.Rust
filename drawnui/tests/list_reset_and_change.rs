//! Rows of two heights (52 and 72): scroll_to_index right after items_reset lands on the row asked
//! for at once (DrawnUi.Net).

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    rows: Vec<u32>,
    list: Handle<SkiaLayout>,
    scroll: Handle<SkiaScroll>,
    how: MeasuringStrategy,
}

fn row() -> (Build<SkiaLayout>, Handle<SkiaLayout>) {
    let mut h = Handle::default();
    (SkiaLayer::new().fill_x().accessibility_role(Aria::OPTION).assign(&mut h), h)
}

fn bind(h: &Handle<SkiaLayout>, a: &App, i: usize, cx: &mut Cx) {
    let id = a.rows[i];
    if let Some(mut m) = cx.get_mut(*h) {
        m.set_height_request(if id % 2 == 1 { 72 } else { 52 });
        m.set_accessibility_label(id.to_string());
    }
}

fn host(how: MeasuringStrategy) -> Headless<App> {
    let ui = Ui::new(App { how, ..Default::default() }, |a: &mut App| {
        a.rows = (100..200).collect();
        let list = SkiaStack::new().fill_x().spacing(4).measure_items_strategy(a.how).items(|a: &App| a.rows.len(), row, bind).assign(&mut a.list);
        SkiaScroll::new().fill().content(list).assign(&mut a.scroll)
    });
    let mut h = Headless::new(ui, 390, 456, 1.0);
    h.ui.set_accessibility_enabled(true);
    h.settle();
    h
}


/// The label of the row at the top of the viewport.
fn top(h: &Headless<App>) -> String {
    let nodes = h.ui.accessibility_nodes();
    nodes.iter().filter(|n| n.role == "option" && n.rect.bottom > 1.0).min_by(|a, b| a.rect.top.total_cmp(&b.rect.top)).map(|n| n.label.clone()).unwrap()
}

fn wheel(h: &mut Headless<App>, times: usize) {
    for _ in 0..times {
        h.wheel(195.0, 200.0, -0.5);
        h.settle();
    }
}

#[test]
fn scroll_to_index_right_after_items_reset_lands_on_the_row() {
    for how in [MeasuringStrategy::MeasureAll, MeasuringStrategy::MeasureVisible] {
        let mut h = host(how);
        wheel(&mut h, 20);
        h.ui.state.rows = (100..200).filter(|i| i % 2 == 0).collect();
        let (list, scroll) = (h.ui.state.list, h.ui.state.scroll);
        let mut cx = h.ui.tree.cx();
        cx.items_reset(list);
        cx.scroll_to_index(scroll, 35, RelativePositionType::Start, 0);
        h.settle();
        assert_eq!(top(&h), "170", "{how:?}");
    }
}
