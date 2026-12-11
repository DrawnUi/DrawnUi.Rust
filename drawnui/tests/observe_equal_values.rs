use std::cell::Cell;
use std::rc::Rc;
use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App { frame: u32, count: u32, row: Handle<SkiaLayout> }

/// Observers run on every frame the app state may have changed (here: each frame), as one
/// closure per control. A setter given the value the property already has changes nothing: an
/// Image-cached row whose button observer sets the same color and pressed state every frame is
/// not recorded again; a real change records it once (DrawnUi.Net: an equal value raises no
/// change).
#[test]
fn equal_values_from_observers_keep_the_cache() {
    let runs = Rc::new(Cell::new(0u32));
    let r = runs.clone();
    let ui = Ui::new(App { count: 2, ..Default::default() }, move |app| {
        let r = r.clone();
        SkiaLayout::column().fill().children((
            SkiaLayout::row().use_cache(CacheType::Image).assign(&mut app.row).children(
                SkiaButton::new("2").observe(move |me, app: &App| {
                    r.set(r.get() + 1);
                    me.set_background_color(if app.count == 2 { Color::RED } else { Color::BLUE });
                    me.set_accessibility_is_pressed(Some(app.count == 2));
                }),
            ),
        ))
    });
    let mut host = Headless::new(ui, 300, 200, 1.0);
    host.settle();
    let row = host.ui.state.row;
    let (r0, c0) = (runs.get(), host.cache_records(row));
    for _ in 0..10 {
        host.ui.state.frame += 1;
        host.ui.state_changed();
        host.frame_after(16.0);
    }
    assert_eq!(runs.get() - r0, 10);
    assert_eq!(host.cache_records(row), c0);
    host.ui.state.count = 3;
    host.ui.state_changed();
    host.frame_after(16.0);
    assert_eq!(host.cache_records(row), c0 + 1);
}
