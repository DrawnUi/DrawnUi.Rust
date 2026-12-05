//! `Cx::set_lights` (the app's lights for lit 2D effects and 3D controls): stored, counted, and the
//! controls that watch them are drawn again; nothing else is.

use drawnui::prelude::*;
use drawnui::skia::Color;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    watched: Handle<SkiaShape>,
    other: Handle<SkiaShape>,
    lamp: Handle<Lamp>,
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

/// A control that takes the lights itself, as a 3D control copies them into its uniforms.
#[derive(Default)]
struct Lamp {
    seen: usize,
}

impl Control for Lamp {
    fn on_lights_changed(&mut self, cx: &mut Cx) {
        self.seen = cx.lights().len();
    }
}

#[test]
fn a_watching_control_takes_the_new_lights_before_it_is_drawn_again() {
    let ui = Ui::new(App::default(), |app: &mut App| SkiaLayout::new().fill().children((Build::new(Lamp::default()).width_request(10).height_request(10).assign(&mut app.lamp),)));
    let mut host = Headless::new(ui, 40, 40, 1.0);
    host.settle();
    let lamp = host.ui.state.lamp;
    host.ui.tree.cx().watch_lights(lamp);
    let sky = Light::Sky { top: Color::WHITE, bottom: Color::BLACK };
    let sun = Light::Directional { direction: [0.0, 0.0, -1.0], color: Color::WHITE, intensity: 1.0 };
    host.ui.tree.cx().set_lights(&[sky, sun]);
    assert_eq!(host.ui.tree.find::<Lamp>(lamp).unwrap().seen, 2);
}
