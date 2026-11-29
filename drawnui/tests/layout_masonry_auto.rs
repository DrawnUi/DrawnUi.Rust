//! A masonry with `split` 0 fits as many columns as its `minimum_column_width` allows (C#
//! MinimumColumnWidth, SplitChangeRelayoutTests), one column without it; the cells fill their
//! column and stay inside a window narrower than the minimum; a split change lays children out
//! again.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    layout: Handle<SkiaLayout>,
}

fn host(width: i32, split: i32, minimum: f32) -> Headless<App> {
    let ui = Ui::new(App::default(), move |app: &mut App| {
        SkiaLayout::new()
            .layout_type(LayoutType::Masonry)
            .split(split)
            .minimum_column_width(minimum)
            .spacing(16)
            .horizontal_options(LayoutOptions::Fill)
            .assign(&mut app.layout)
            .children((0..6).map(|i| SkiaShape::new().fill_x().height_request(60 + i * 10).background_color(Color::GRAY)).collect::<Vec<_>>())
    });
    let mut host = Headless::new(ui, width, 900, 1.0);
    host.settle();
    host
}

fn cells(host: &Headless<App>) -> Vec<Rect> {
    let id: ControlId = host.ui.state.layout.into();
    host.ui.tree.children(id).iter().map(|c| host.rect(*c)).collect()
}

fn columns(host: &Headless<App>) -> (usize, f32) {
    let rects = cells(host);
    let mut lefts: Vec<i32> = rects.iter().map(|r| r.left.round() as i32).collect();
    lefts.sort();
    lefts.dedup();
    (lefts.len(), rects[0].width())
}

#[test]
fn split_0_fits_as_many_columns_as_the_minimum_column_width_allows() {
    for (width, split, want) in [(1000, 0, 3), (700, 0, 2), (500, 0, 1), (250, 0, 1), (1000, 2, 2)] {
        let host = host(width, split, 300.0);
        let (count, first) = columns(&host);
        assert_eq!(count, want, "{width} wide, split {split}");
        let expected = (width as f32 - (want as f32 - 1.0) * 16.0) / want as f32;
        assert!((first - expected).abs() <= 1.5, "{width} wide: column {first}, want {expected}");
        // Column widths are rounded down: the last column ends inside the width.
        let outside: Vec<Rect> = cells(&host).into_iter().filter(|r| r.left < 0.0 || r.right > width as f32).collect();
        assert!(outside.is_empty(), "{width} wide: cells past the width {outside:?}");
    }
}

#[test]
fn split_0_without_a_minimum_is_one_column() {
    let host = host(1000, 0, 0.0);
    assert_eq!(columns(&host).0, 1);
}

#[test]
fn children_follow_a_split_change() {
    let mut host = host(600, 2, 0.0);
    assert!(columns(&host).1 < 400.0);
    for (split, narrow) in [(1, false), (2, true)] {
        let layout = host.ui.state.layout;
        host.ui.tree.cx().get_mut(layout).unwrap().set_split(split);
        host.settle();
        assert_eq!(columns(&host).1 < 400.0, narrow, "split {split}");
    }
}

#[derive(Default)]
struct Feed {
    layout: Handle<SkiaLayout>,
}

/// Items (a template) too.
#[test]
fn templated_split_0_follows_the_minimum_column_width() {
    for (width, want) in [(1000, 3), (700, 2), (500, 1)] {
        let ui = Ui::new(Feed::default(), |app: &mut Feed| {
            SkiaScroll::new().fill().content(
                SkiaLayout::new()
                    .layout_type(LayoutType::Masonry)
                    .split(0)
                    .minimum_column_width(300)
                    .spacing(16)
                    .horizontal_options(LayoutOptions::Fill)
                    .assign(&mut app.layout)
                    .items(
                        |_: &Feed| 12,
                        || {
                            let mut cell = Handle::<SkiaShape>::default();
                            (SkiaShape::new().fill_x().height_request(60).assign(&mut cell), cell)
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

/// Measured with an unbounded width (inside a horizontal scroll, a pass before the window has a
/// size): one column, never an endless count (C# d6ee2d925 threw OutOfMemoryException there).
#[test]
fn split_0_with_an_unbounded_width_is_one_column() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaScroll::new().orientation(ScrollOrientation::Horizontal).fill().content(
            SkiaLayout::new()
                .layout_type(LayoutType::Masonry)
                .split(0)
                .minimum_column_width(300)
                .spacing(16)
                .assign(&mut app.layout)
                .children((0..6).map(|i| SkiaShape::new().width_request(200).height_request(60 + i * 10).background_color(Color::GRAY)).collect::<Vec<_>>()),
        )
    });
    let mut host = Headless::new(ui, 1000, 900, 1.0);
    host.settle();
    assert_eq!(columns(&host).0, 1);
}
