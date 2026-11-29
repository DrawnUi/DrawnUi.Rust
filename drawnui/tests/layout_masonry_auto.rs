//! A masonry with `split` 0 fits as many columns as its cells' minimum width allows (C#
//! SplitChangeRelayoutTests), one column when no cell sets one; a split change lays children out
//! again.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    layout: Handle<SkiaLayout>,
    split: i32,
}

fn host(width: i32, split: i32, minimum: f32) -> Headless<App> {
    let ui = Ui::new(App { split, ..App::default() }, move |app: &mut App| {
        SkiaLayout::new()
            .layout_type(LayoutType::Masonry)
            .split(app.split)
            .spacing(16)
            .horizontal_options(LayoutOptions::Fill)
            .assign(&mut app.layout)
            .observe(|me, app: &App| me.set_split(app.split))
            .children(
                (0..6)
                    .map(|i| SkiaShape::new().fill_x().minimum_width_request(minimum).height_request(60 + i * 10).background_color(Color::GRAY))
                    .collect::<Vec<_>>(),
            )
    });
    let mut host = Headless::new(ui, width, 900, 1.0);
    host.settle();
    host
}

fn columns(host: &Headless<App>) -> (usize, f32) {
    let id: ControlId = host.ui.state.layout.into();
    let rects: Vec<Rect> = host.ui.tree.children(id).iter().map(|c| host.rect(*c)).collect();
    let mut lefts: Vec<i32> = rects.iter().map(|r| r.left.round() as i32).collect();
    lefts.sort();
    lefts.dedup();
    (lefts.len(), rects[0].width())
}

#[test]
fn split_0_fits_as_many_columns_as_the_cells_minimum_width_allows() {
    for (width, split, want) in [(1000, 0, 3), (700, 0, 2), (500, 0, 1), (1000, 2, 2)] {
        let host = host(width, split, 300.0);
        let (count, first) = columns(&host);
        assert_eq!(count, want, "{width} wide, split {split}");
        let expected = (width as f32 - (want as f32 - 1.0) * 16.0) / want as f32;
        assert!((first - expected).abs() <= 1.5, "{width} wide: column {first}, want {expected}");
    }
}

#[test]
fn split_0_without_a_minimum_is_one_column() {
    let host = host(1000, 0, -1.0);
    assert_eq!(columns(&host).0, 1);
}

#[test]
fn children_follow_a_split_change() {
    let mut host = host(600, 2, -1.0);
    assert!(columns(&host).1 < 400.0);
    let layout = host.ui.state.layout;
    host.ui.tree.cx().get_mut(layout).unwrap().set_split(1);
    host.settle();
    assert!(columns(&host).1 > 550.0, "one column after split 1");
    let layout = host.ui.state.layout;
    host.ui.tree.cx().get_mut(layout).unwrap().set_split(2);
    host.settle();
    assert!(columns(&host).1 < 400.0, "two columns again");
}

#[derive(Default)]
struct Feed {
    layout: Handle<SkiaLayout>,
}

/// Items (a template) too: the template's minimum width decides the columns.
#[test]
fn templated_split_0_takes_the_template_minimum() {
    for (width, want) in [(1000, 3), (700, 2), (500, 1)] {
        let ui = Ui::new(Feed::default(), |app: &mut Feed| {
            SkiaScroll::new().fill().content(
                SkiaLayout::new()
                    .layout_type(LayoutType::Masonry)
                    .split(0)
                    .spacing(16)
                    .horizontal_options(LayoutOptions::Fill)
                    .assign(&mut app.layout)
                    .items(
                        |_: &Feed| 12,
                        || {
                            let mut cell = Handle::<SkiaShape>::default();
                            (SkiaShape::new().fill_x().minimum_width_request(300).height_request(60).assign(&mut cell), cell)
                        },
                        |cell: &Handle<SkiaShape>, _: &Feed, i, cx| {
                            if let Some(mut c) = cx.get_mut(*cell) {
                                c.set_height_request(60.0 + (i % 4) as f32 * 10.0);
                            }
                        },
                    ),
            )
        });
        let mut host = Headless::new(ui, width, 900, 1.0);
        host.settle();
        let id: ControlId = host.ui.state.layout.into();
        let mut lefts: Vec<i32> = host.ui.tree.children(id).iter().map(|c| host.rect(*c).left.round() as i32).collect();
        lefts.sort();
        lefts.dedup();
        assert_eq!(lefts.len(), want, "{width} wide");
    }
}
