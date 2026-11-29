//! Every layout that splits its width into `split` columns rounds the column width down: at a width
//! where the nearest pixel would overflow (1000 wide, 3 columns, spacing 16: 322.67), the columns are
//! 322 and the last one ends inside the layout (998), for a split Column, a split Wrap and a Masonry.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    layout: Handle<SkiaLayout>,
}

fn cells_of(kind: LayoutType) -> Vec<Rect> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new()
            .layout_type(kind)
            .split(3)
            .spacing(16)
            .horizontal_options(LayoutOptions::Fill)
            .assign(&mut app.layout)
            .children((0..6).map(|i| SkiaShape::new().fill_x().height_request(40 + i * 5).background_color(Color::GRAY)).collect::<Vec<_>>())
    });
    let mut host = Headless::new(ui, 1000, 600, 1.0);
    host.settle();
    let id: ControlId = host.ui.state.layout.into();
    host.ui.tree.children(id).iter().map(|c| host.rect(*c)).collect()
}

#[test]
fn split_columns_round_down_and_stay_inside_the_width() {
    for kind in [LayoutType::Column, LayoutType::Wrap, LayoutType::Masonry] {
        let cells = cells_of(kind);
        assert!(cells.iter().all(|r| r.width() == 322.0), "{kind:?}: columns of 322: {cells:?}");
        let right = cells.iter().fold(0f32, |most, r| most.max(r.right));
        assert_eq!(right, 998.0, "{kind:?}: the last column ends at 998");
        assert!(cells.iter().all(|r| r.left >= 0.0 && r.right <= 1000.0), "{kind:?}: every cell inside the width");
    }
}

/// The same with items (a template): a templated split Column and a templated Wrap.
#[test]
fn templated_split_columns_round_down_and_stay_inside_the_width() {
    for kind in [LayoutType::Column, LayoutType::Wrap, LayoutType::Masonry] {
        let ui = Ui::new(App::default(), move |app: &mut App| {
            SkiaScroll::new().fill().content(
                SkiaLayout::new()
                    .layout_type(kind)
                    .split(3)
                    .spacing(16)
                    .horizontal_options(LayoutOptions::Fill)
                    .assign(&mut app.layout)
                    .items(
                        |_: &App| 9,
                        || {
                            let mut cell = Handle::<SkiaShape>::default();
                            (SkiaShape::new().fill_x().height_request(40).assign(&mut cell), cell)
                        },
                        |_cell: &Handle<SkiaShape>, _: &App, _i, _cx| {},
                    ),
            )
        });
        let mut host = Headless::new(ui, 1000, 600, 1.0);
        host.settle();
        let id: ControlId = host.ui.state.layout.into();
        let cells: Vec<Rect> = host.ui.tree.children(id).iter().map(|c| host.rect(*c)).collect();
        assert!(!cells.is_empty(), "{kind:?}: cells");
        assert!(cells.iter().all(|r| r.width() == 322.0), "{kind:?}: columns of 322: {cells:?}");
        assert!(cells.iter().all(|r| r.left >= 0.0 && r.right <= 1000.0), "{kind:?}: every cell inside the width");
    }
}
