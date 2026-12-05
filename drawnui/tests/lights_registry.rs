//! `Cx::set_lights` (the app's lights for lit 2D effects and 3D controls): stored, counted, and the
//! controls that watch them are drawn again; nothing else is.

use drawnui::prelude::*;
use drawnui::skia::Color;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    watched: Handle<SkiaShape>,
    other: Handle<SkiaShape>,
}

#[test]
fn setting_lights_redraws_only_the_controls_that_watch_them() {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::row().children((
            SkiaShape::new().width_request(20).height_request(20).use_cache(CacheType::Image).assign(&mut app.watched),
            SkiaShape::new().width_request(20).height_request(20).use_cache(CacheType::Image).assign(&mut app.other),
        ))
    });
    let mut host = Headless::new(ui, 100, 40, 1.0);
    host.settle();
    let (watched, other) = (host.ui.state.watched, host.ui.state.other);
    assert!(host.ui.tree.cx().lights().is_empty());
    assert_eq!(host.ui.tree.cx().lights_revision(), 0);
    host.ui.tree.cx().watch_lights(watched);
    let before = (host.cache_records(watched), host.cache_records(other));
    let sun = Light::Directional { direction: [0.0, 1.0, -1.0], color: Color::WHITE, intensity: 1.0 };
    host.ui.tree.cx().set_lights(&[sun]);
    assert_eq!(host.ui.tree.cx().lights(), &[sun]);
    assert_eq!(host.ui.tree.cx().lights_revision(), 1);
    host.settle();
    assert_eq!((host.cache_records(watched), host.cache_records(other)), (before.0 + 1, before.1), "only the watcher is drawn again");
}
