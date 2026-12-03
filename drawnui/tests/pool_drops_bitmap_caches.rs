//! A recycled cell waiting hidden in the pool keeps no cache bitmap (Image caches, on the GPU or
//! in memory): its memory is free meanwhile, and shown again it records anew, as a rebind makes
//! it do anyway.

use drawnui::controls::layout::MeasureBudget;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    #[allow(dead_code)]
    scroll: Handle<SkiaScroll>,
    list: Handle<SkiaLayout>,
}

#[test]
fn a_cell_in_the_pool_has_no_cache_bitmap() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(
            SkiaLayout::column().spacing(0).measure_budget(MeasureBudget::Items(0)).assign(&mut app.list).items(
                |_: &App| 200,
                || {
                    let mut row = Handle::default();
                    (SkiaShape::new().fill_x().height_request(50).background_color(Color::BLUE).use_cache(CacheType::Image).assign(&mut row), row)
                },
                |_: &Handle<SkiaShape>, _: &App, _, _| {},
            ),
        )
    });
    let mut host = Headless::new(ui, 200, 400, 1.0);
    host.settle();
    let list = host.ui.state.list;
    let cells: Vec<ControlId> = host.ui.tree.children(list).to_vec();
    let cached = cells.iter().filter(|c| host.cache_image(**c).is_some()).count();
    assert!(cached >= 8, "rows on screen have their bitmap: {cached}");
    // A smaller window: fewer rows on screen, the cells of the others go to the pool.
    host.resize(200, 120);
    host.settle();
    // Cells shown now have their bitmap; the earlier ones not shown now wait in the pool.
    let shown: Vec<ControlId> =
        host.ui.tree.children(list).iter().copied().filter(|c| host.ui.tree.base(*c).is_some_and(|b| b.p.is_visible)).collect();
    for cell in &shown {
        assert!(host.cache_image(*cell).is_some(), "a shown cell has its bitmap");
    }
    let mut pooled = 0;
    for cell in cells.iter().filter(|c| !shown.contains(c)) {
        if host.ui.tree.base(*cell).is_some() {
            pooled += 1;
            assert!(host.cache_image(*cell).is_none(), "a pooled cell keeps no bitmap");
        }
    }
    assert!(pooled > 0, "some cells wait in the pool");
}
