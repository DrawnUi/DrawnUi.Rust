//! Rows without spacing in an ImageComposite column, each with a line at its bottom edge and a
//! shadow that reaches over the row above: redrawing one row leaves the rows beside it whole
//! (DrawnUI CompositeNeighbourRowTests).

use drawnui::prelude::*;
use drawnui::testing::Headless;

const GRAY: Color = Color::from_rgb(48, 48, 48);
const BLUE: Color = Color::from_rgb(32, 80, 192);

fn build(list: CacheType, row: CacheType, changed: bool) -> (Headless<()>, ControlId, Vec<ControlId>) {
    let rows: Vec<_> = (0..8)
        .map(|i| {
            let line = SkiaShape::new().height_request(1).fill_x().vertical_options(LayoutOptions::End).background_color(Color::WHITE);
            SkiaShape::new()
                .height_request(30)
                .fill_x()
                .background_color(if changed && i == 4 { BLUE } else { GRAY })
                .shadows(SkiaShadow { x: 0.0, y: -1.0, blur: 1.0, opacity: 0.5, color: Color::RED, shadow_only: false })
                .use_cache(row)
                .children(line)
        })
        .collect();
    let ids = rows.iter().map(|r| r.id()).collect();
    let list = SkiaLayout::column().spacing(0).fill_x().use_cache(list).children(rows);
    let id = list.id();
    let ui = Ui::new((), |_| SkiaLayout::new().fill().children(list)).background(Color::BLACK);
    let mut host = Headless::new(ui, 300, 260, 1.0);
    host.settle();
    (host, id, ids)
}

#[test]
fn a_redrawn_row_leaves_the_rows_beside_it_whole() {
    for cache in [CacheType::None, CacheType::Operations, CacheType::Image] {
        let (mut host, list, rows) = build(CacheType::ImageComposite, cache, false);
        host.ui.tree.any_mut(rows[4]).unwrap().set_background_color(BLUE);
        host.settle();

        let record = host.ui.tree.last_composite_record(list).expect("recorded");
        assert!(record.partial);
        assert!(record.children.contains(&rows[3]) && record.children.contains(&rows[5]), "{cache:?}");

        let (mut full, ..) = build(CacheType::None, CacheType::None, true);
        let far = |a: Color, b: Color| a.r().abs_diff(b.r()).max(a.g().abs_diff(b.g())).max(a.b().abs_diff(b.b())) > 2;
        let different: Vec<i32> = (0..260).filter(|&y| (0..300).any(|x| far(host.pixel(x, y), full.pixel(x, y)))).collect();
        assert!(different.is_empty(), "rows {cache:?}: different lines {different:?}");
    }
}
