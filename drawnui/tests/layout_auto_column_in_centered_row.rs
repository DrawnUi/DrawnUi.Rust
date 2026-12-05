//! A Fill column in a centered row takes the rest of the row's room, and its centered children
//! draw centered in it. Numbers from DrawnUI for .NET (DrawnUi.Net.Tests AutoColumnInCenteredRowTests,
//! 800 px canvas): column Left 108 Width 692, the 378 box at Left 265. Found by drawnui-3d: the
//! children were not drawn at all.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[test]
fn a_fill_column_in_a_centered_row_takes_the_rest_and_centers_its_children() {
    let (tile, column, wide, label) = (
        SkiaLayout::new().width_request(100).height_request(50).background_color(Color::RED),
        SkiaLayout::column().spacing(6),
        SkiaLayout::new().width_request(378).height_request(80).horizontal_options(LayoutOptions::Center).background_color(Color::BLUE),
        SkiaLabel::new("Caption").font_size(12).horizontal_options(LayoutOptions::Center),
    );
    let (column_id, wide_id, label_id) = (column.id(), wide.id(), label.id());
    let ui = Ui::new((), move |_| {
        SkiaLayout::row().spacing(8).horizontal_options(LayoutOptions::Center).children((tile, column.children((wide, label))))
    });
    let mut host = Headless::new(ui, 800, 400, 1.0);
    host.settle();
    let (column, wide, label) = (host.rect(column_id), host.rect(wide_id), host.rect(label_id));
    assert_eq!((column.left, column.width()), (108.0, 692.0), "the column takes the rest of the row");
    assert_eq!((wide.left, wide.width()), (265.0, 378.0), "the box is centered in it");
    assert!((label.center_x() - column.center_x()).abs() <= 1.0, "the caption is centered: {label:?}");
    assert_eq!(host.pixel(wide.center_x() as i32, wide.center_y() as i32), Color::BLUE, "the box draws");
}

/// A row on an unbounded axis (inside a horizontal scroll) has no rest to share: the Fill column
/// takes its widest child's width and still draws its centered children.
#[test]
fn a_fill_column_in_a_row_without_a_width_limit_takes_its_content_width() {
    let (column, wide) = (
        SkiaLayout::column().spacing(6),
        SkiaLayout::new().width_request(378).height_request(80).horizontal_options(LayoutOptions::Center).background_color(Color::BLUE),
    );
    let (column_id, wide_id) = (column.id(), wide.id());
    let ui = Ui::new((), move |_| {
        SkiaScroll::new().orientation(ScrollOrientation::Horizontal).fill().content(
            SkiaLayout::row().spacing(8).children((SkiaLayout::new().width_request(100).height_request(50), column.children((wide,)))),
        )
    });
    let mut host = Headless::new(ui, 800, 400, 1.0);
    host.settle();
    let (column, wide) = (host.rect(column_id), host.rect(wide_id));
    assert_eq!(column.width(), 378.0);
    assert_eq!((wide.left, wide.width()), (column.left, 378.0));
    assert_eq!(host.pixel(wide.center_x() as i32, wide.center_y() as i32), Color::BLUE, "the box draws");
}
