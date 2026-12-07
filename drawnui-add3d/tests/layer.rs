//! SkiaScene3D (feature `model3d`): many objects on one game field, placed in the layer's points,
//! each with its own animations, every model read once; taps tell which object was hit.

use drawnui_add3d::prelude::*;
use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::{MouseButton, PointerKind};

const DRAGON: &[u8] = include_bytes!("../../examples/model3d/assets/dragon.glb");
const PUNCH: &str = "CharacterArmature|Punch";

#[derive(Default)]
struct App {
    field: Handle<SkiaScene3D>,
    ended: Vec<(String, String)>,
    hits: Vec<SceneHit>,
}

fn host() -> Headless<App> {
    let ui = Ui::new(App::default(), |app: &mut App| {
        SkiaLayout::new().fill().children((SkiaScene3D::new()
            .model("dragon", DRAGON)
            .fill()
            .assign(&mut app.field)
            .on_animation_ended(|_me, app: &mut App, _cx, object, animation| app.ended.push((object.to_owned(), animation.to_owned())))
            .on_tapped_3d(|_me, app: &mut App, _cx, hit| app.hits.push(hit.clone())),))
    });
    let mut host = Headless::new(ui, 600, 400, 1.0);
    host.frame_after(16.7);
    host
}

fn frames(host: &mut Headless<App>, seconds: f32) {
    for _ in 0..(seconds * 60.0) as usize {
        host.frame_after(16.7);
    }
}

fn tap(host: &mut Headless<App>, x: f32, y: f32) {
    let t = host.time_ms();
    host.ui.pointer_button(PointerKind::Down, MouseButton::Left, x, y, t);
    host.frame_after(16.7);
    let t = host.time_ms();
    host.ui.pointer_button(PointerKind::Up, MouseButton::Left, x, y, t);
    frames(host, 0.1);
}

#[test]
fn many_objects_each_with_its_own_animation_and_taps_by_object() {
    let mut host = host();
    let field = host.ui.state.field;
    {
        let mut layer = host.ui.tree.get_mut(field).unwrap();
        // A crowd: 30 dragons of one model, 60 points tall, standing in rows.
        for i in 0..30 {
            assert!(layer.add(&format!("mob{i}"), "dragon", 40.0 + (i % 10) as f32 * 55.0, 120.0 + (i / 10) as f32 * 110.0, 60.0));
        }
        assert!(!layer.add("x", "no such model", 0.0, 0.0, 10.0));
        assert!(layer.play_once("mob3", PUNCH));
    }
    assert_eq!(host.ui.tree.find::<SkiaScene3D>(field).unwrap().object_names().len(), 30);
    frames(&mut host, 3.0);
    assert_eq!(host.ui.state.ended, [("mob3".to_owned(), PUNCH.to_owned())], "only the one that punched");
    assert!(host.ui.needs_frame(), "the crowd keeps idling");

    // mob0 stands at (40, 120), 60 tall: its body is around (40, 95).
    tap(&mut host, 40.0, 95.0);
    assert_eq!(host.ui.state.hits.last().map(|h| h.object.as_str()), Some("mob0"), "{:?}", host.ui.state.hits);
    // Empty field between the rows hits nothing.
    tap(&mut host, 580.0, 390.0);
    assert_eq!(host.ui.state.hits.len(), 1);

    // Moved, it is hit where it now stands; removed, not at all.
    let mut layer = host.ui.tree.get_mut(field).unwrap();
    assert!(layer.set_position("mob0", 300.0, 380.0));
    assert!(layer.set_facing("mob0", 90.0));
    assert!(layer.remove("mob1"));
    drop(layer);
    tap(&mut host, 300.0, 355.0);
    assert_eq!(host.ui.state.hits.last().map(|h| h.object.as_str()), Some("mob0"));
    assert_eq!(host.ui.tree.find::<SkiaScene3D>(field).unwrap().object_names().len(), 29);
}

#[test]
fn a_still_layer_asks_for_no_frames() {
    let mut host = host();
    let field = host.ui.state.field;
    {
        let mut layer = host.ui.tree.get_mut(field).unwrap();
        layer.add("a", "dragon", 100.0, 200.0, 80.0);
        layer.set_playing(false);
    }
    frames(&mut host, 0.2);
    assert!(!host.ui.needs_frame());
}

#[test]
fn objects_are_found_by_name_after_adds_removes_and_clears() {
    let mut host = host();
    let mut layer = host.ui.tree.get_mut(host.ui.state.field).unwrap();
    for i in 0..50 {
        assert!(layer.add(&format!("m{i}"), "dragon", i as f32, 10.0, 20.0));
    }
    assert!(layer.set_position("m49", 1.0, 2.0) && layer.set_position("m0", 1.0, 2.0));
    // A removal moves the objects after it: each is still found under its own name.
    assert!(layer.remove("m10"));
    assert!(!layer.set_position("m10", 0.0, 0.0));
    assert!((0..50).filter(|&i| i != 10).all(|i| layer.set_position(&format!("m{i}"), 3.0, 4.0)));
    // Added again under a name in use: replaced in place, not a second object.
    assert!(layer.add("m20", "dragon", 0.0, 0.0, 20.0) && layer.add("m10", "dragon", 0.0, 0.0, 20.0));
    assert!(layer.set_position("m10", 5.0, 5.0) && layer.set_position("m20", 5.0, 5.0));
    layer.clear();
    assert!(!layer.set_position("m0", 0.0, 0.0));
    assert!(layer.add("m0", "dragon", 0.0, 0.0, 20.0) && layer.set_position("m0", 1.0, 1.0));
}

#[test]
fn a_layer_scrolled_out_of_view_asks_for_no_frames_until_it_is_back() {
    #[derive(Default)]
    struct Page {
        field: Handle<SkiaScene3D>,
        scroll: Handle<SkiaScroll>,
    }
    let ui = Ui::new(Page::default(), |app: &mut Page| {
        SkiaScroll::new().fill().assign(&mut app.scroll).content(SkiaLayout::column().fill_x().children((
            SkiaScene3D::new().model("dragon", DRAGON).fill_x().height_request(150).assign(&mut app.field),
            SkiaLayout::new().fill_x().height_request(1200),
        )))
    });
    let mut host = Headless::new(ui, 400, 400, 1.0);
    host.frame_after(16.7);
    let mut field = host.ui.tree.get_mut(host.ui.state.field).unwrap();
    field.add("d", "dragon", 100.0, 100.0, 80.0);
    field.play("d", "CharacterArmature|Walk");
    for _ in 0..3 {
        host.frame_after(16.7);
    }
    assert!(host.ui.needs_frame(), "walking on screen");
    host.pan((200.0, 380.0), (200.0, 20.0), 120.0, 6);
    for _ in 0..80 {
        host.frame_after(16.7);
    }
    let offset = host.ui.tree.find::<SkiaScroll>(host.ui.state.scroll).unwrap().viewport_offset_y();
    assert!(offset < -160.0, "scrolled past it: {offset}");
    assert!(!host.ui.needs_frame(), "off screen, nothing asks for frames");
    host.pan((200.0, 20.0), (200.0, 380.0), 120.0, 6);
    for _ in 0..80 {
        host.frame_after(16.7);
    }
    assert!(host.ui.needs_frame(), "back on screen, it walks again");
}
