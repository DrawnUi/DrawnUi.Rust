//! A column with no width in a centered row takes its widest child's width, and its centered
//! children draw inside it (found by drawnui-3d: they were not drawn).

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[test]
fn an_auto_width_column_in_a_centered_row_shows_its_centered_children() {
    let (tile, column, wide, label) = (
        SkiaLayout::new().width_request(100).height_request(50).background_color(Color::RED),
        SkiaLayout::column().spacing(6),
        SkiaLayout::new().width_request(378).height_request(80).horizontal_options(LayoutOptions::Center).background_color(Color::BLUE),
        SkiaLabel::new("Caption").font_size(12).horizontal_options(LayoutOptions::Center),
    );
    let (tile_id, column_id, wide_id, label_id) = (tile.id(), column.id(), wide.id(), label.id());
    let ui = Ui::new((), move |_| {
        SkiaLayout::row().spacing(18).horizontal_options(LayoutOptions::Center).children((tile, column.children((wide, label))))
    });
    let mut host = Headless::new(ui, 1280, 400, 1.0);
    host.settle();
    let (tile, column, wide, label) = (host.rect(tile_id), host.rect(column_id), host.rect(wide_id), host.rect(label_id));
    println!("tile {tile:?}\ncolumn {column:?}\nwide {wide:?}\nlabel {label:?}");
    assert_eq!(column.width(), 378.0, "the column takes its widest child's width");
    assert_eq!(wide.left, column.left);
    assert_eq!(wide.width(), 378.0);
    assert!(label.width() > 0.0 && label.left > column.left && label.right < column.right, "the caption is centered inside the column");
    // Drawn: blue pixels in the middle of the wide child.
    let (x, y) = (wide.center_x() as i32, wide.center_y() as i32);
    assert_eq!(host.pixel(x, y), Color::BLUE, "the wide child draws");
}
