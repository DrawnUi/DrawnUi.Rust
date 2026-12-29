use super::*;
use crate::scene::{Scene, Track};
use skin::WINDOW;

const DRAGON: &[u8] = include_bytes!("../../../examples/model3d/assets/dragon.glb");
const IDLE: &str = "CharacterArmature|Flying_Idle";
const PUNCH: &str = "CharacterArmature|Punch";

fn world() -> World3D {
    let mut c = Camera3D::perspective(60., 0.1, 100.);
    c.eye = Vec3::new(0., 1., 12.);
    World3D::new(c)
}

/// Every vertex of the file's skinned meshes with one clip at `time`, as the model viewer poses it.
fn expected(clip: Option<&str>, time: f32) -> Vec<Vec3> {
    let scene = Scene::load(DRAGON).unwrap();
    let mut local = scene.rest();
    if let Some(name) = clip {
        let animation = scene.animation_named(name).unwrap();
        scene.apply(Track { animation, time, looped: true }, &mut local);
    }
    let pose = scene.world(&local);
    let mut all = Vec::new();
    for (i, n) in scene.nodes.iter().enumerate().filter(|(_, n)| n.skin.is_some()) {
        for (pi, p) in scene.meshes[n.mesh.unwrap()].iter().enumerate() {
            all.extend(scene.posed_positions(i, pi, p, &pose, &Default::default()));
        }
    }
    all
}

fn skinned_parts(w: &World3D, m: &ImportedModel3D) -> Vec<NodeId> {
    m.parts.iter().map(|p| p.node).filter(|n| w.nodes[n.0].skin.is_some()).collect()
}

fn shown(w: &World3D, m: &ImportedModel3D) -> Vec<Vec3> {
    skinned_parts(w, m).into_iter().flat_map(|n| w.posed_vertices(n, w.nodes[n.0].geometry.unwrap().0)).collect()
}

fn assert_same(a: &[Vec3], b: &[Vec3]) {
    let key = |v: &[Vec3]| {
        let mut k: Vec<_> = v.iter().map(|p| p.to_array()).collect();
        k.sort_by(|x, y| x.partial_cmp(y).unwrap());
        k
    };
    assert!(!a.is_empty() && a.len() == b.len());
    let far = a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0., f32::max);
    assert!(far < 1e-3, "{far}: {:?} {:?}", key(a)[0], key(b)[0]);
}

#[test]
fn copies_share_geometry_and_play_on_their_own() {
    let mut w = world();
    let copies = w.import_glb_copies(DRAGON, 2).unwrap();
    let meshes = w.meshes.len();
    let (a, b) = (&copies[0], &copies[1]);
    let clip = w.animator(a.animator.unwrap()).clip(IDLE).unwrap();
    assert_eq!(a.clips[clip].name, IDLE);
    let one = w.animator(a.animator.unwrap());
    one.set_crossfade(0.);
    one.play(clip);
    w.advance_animations(0.4);
    w.pose_skins(false);
    assert_same(&shown(&w, a), &expected(Some(IDLE), 0.4));
    assert_same(&shown(&w, b), &expected(None, 0.));
    // The second one later, at its own time and place; the first goes on.
    let two = w.animator(b.animator.unwrap());
    two.set_crossfade(0.);
    two.play(clip);
    two.set_time(0.7);
    w.node(b.root).local = Mat4::from_translation(Vec3::X * 5.);
    w.advance_animations(0.1);
    w.pose_skins(false);
    assert_same(&shown(&w, a), &expected(Some(IDLE), 0.5));
    let moved: Vec<Vec3> = expected(Some(IDLE), 0.8).into_iter().map(|p| p + Vec3::X * 5.).collect();
    assert_same(&shown(&w, b), &moved);
    assert_eq!(w.meshes.len(), meshes);
    assert_eq!(w.animator(a.animator.unwrap()).playing().map(|p| p.0), Some(clip));
    // Stop: back to the file's pose.
    w.animator(b.animator.unwrap()).stop();
    w.node(b.root).local = Mat4::IDENTITY;
    w.advance_animations(0.1);
    w.pose_skins(false);
    assert_same(&shown(&w, b), &expected(None, 0.));
}

#[test]
fn clips_blend_end_and_leave_other_nodes_to_the_app() {
    let mut w = world();
    let model = w.import_glb(DRAGON).unwrap();
    let id = model.animator.unwrap();
    let (idle, punch) = (w.animator(id).clip(IDLE).unwrap(), w.animator(id).clip(PUNCH).unwrap());
    let a = w.animator(id);
    a.set_crossfade(0.);
    a.play(idle);
    let mut at = |w: &mut World3D, weight: f32| {
        w.animator(id).set_playing(false);
        w.animator(id).blend(punch, weight);
        w.animator(id).set_time(0.3);
        w.advance_animations(0.);
        w.pose_skins(false);
        shown(w, &model)
    };
    let (zero, half, full) = (at(&mut w, 0.), at(&mut w, 0.5), at(&mut w, 1.));
    let differ = |a: &[Vec3], b: &[Vec3]| a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0., f32::max);
    assert_same(&zero, &expected(Some(IDLE), 0.3));
    assert!(differ(&zero, &half) > 0.05 && differ(&half, &full) > 0.05);
    // A node no clip moves (the root) keeps what the app writes.
    let own = Mat4::from_rotation_y(1.);
    w.node(model.root).local = own;
    let a = w.animator(id);
    a.blend(punch, 0.);
    a.set_playing(true);
    a.play_once(punch);
    w.advance_animations(100.);
    assert_eq!(w.nodes[model.root.0].local, own);
    let a = w.animator(id);
    assert_eq!((a.take_ended(), a.take_ended()), (Some(punch), None));
    assert_eq!(a.playing().map(|p| p.0), Some(idle));
}

#[test]
fn skinned_draws_batch_cull_and_remember_the_last_pose() {
    let mut w = world();
    let copies = w.import_glb_copies(DRAGON, 2).unwrap();
    w.shadow = Some(ShadowMap3D { resolution: 256, span: 30., center: Vec3::ZERO, bias: 0.002, normal_bias: 0.01 });
    w.node(copies[1].root).local = Mat4::from_translation(Vec3::X * 2.);
    let vp = w.render_camera().view_projection(1.);
    let light = w.shadow.unwrap().matrix(w.sun_direction.normalize());
    let frame = |w: &World3D| gpu::collect_scene(w, vp, Some(light), &mut Stats::default(), None);
    let (main, casters, _) = frame(&w);
    let parts = skinned_parts(&w, &copies[0]).len();
    assert_eq!((main.iter().filter(|d| d.skin > 0).count(), casters.len()), (parts * 2, main.len()));
    // Both copies' joints fit one window: one draw call per part.
    assert!(main.iter().all(|d| d.skin <= 1));
    let mut stats = Stats::default();
    let mut keys = vec![];
    gpu::batches(&w, &main, vp, light, false, false, &mut stats, |b, _| {
        assert_eq!(b.instances.len(), 2);
        keys.push(b.key.0);
        Ok(())
    })
    .unwrap();
    assert!(keys.iter().any(|vs| vs.contains("u_joints")));
    // The box of every skinned draw holds its vertices.
    let world_of = w.world_transform(copies[1].root);
    for n in skinned_parts(&w, &copies[1]) {
        let g = w.nodes[n.0].geometry.unwrap();
        let p = w.placed(&w.palette.borrow(), &w.nodes[n.0], g, world_of);
        for v in w.posed_vertices(n, g.0) {
            assert!((v - p.center).abs().cmple(p.half + 1e-3).all());
        }
        // Not a loose one either: within three times what it holds.
        let far = w.posed_vertices(n, g.0).iter().map(|v| v.distance(p.center)).fold(0., f32::max);
        assert!(p.radius < far * 3., "{} {far}", p.radius);
    }
    // The shadow map is kept while the pose is, and drawn again when it changes.
    let key = |w: &World3D| gpu::sun_shadow_key(w, light, &frame(w).1, |_| false);
    let still = key(&w);
    assert_eq!(still, key(&w));
    let id = copies[0].animator.unwrap();
    w.animator(id).play(0);
    w.advance_animations(0.2);
    assert_ne!(still, key(&w));
    // Object motion blur keeps the pose before.
    w.shutter = 0.01;
    w.set_object_motion(copies[0].root, true);
    frame(&w);
    let node = skinned_parts(&w, &copies[0])[0];
    let mesh = w.nodes[node.0].geometry.unwrap().0;
    let moved = |w: &World3D| {
        let mut far = 0f32;
        w.joint_steps(node, mesh, |a, b| far = far.max(a.distance(b)));
        far
    };
    assert!(w.keeps_pose(node) && moved(&w) == 0.);
    w.advance_animations(0.1);
    frame(&w);
    assert!(moved(&w) > 1e-3);
    frame(&w);
    assert_eq!(moved(&w), 0.);
    // Picking tests the pose: the first copy is hit where its joints put it.
    let target = w.posed_vertices(node, mesh).iter().copied().sum::<Vec3>() / w.meshes[mesh.0].vertices.len() as f32;
    w.camera.target = target;
    w.node(copies[1].root).visible = false;
    let hit = w.pick(0.5, 0.5, 1.).expect("the dragon is in front of the camera");
    assert!(copies[0].parts.iter().any(|p| p.node == hit.node));
    // A cleared world starts over.
    w.clear();
    assert!(w.skins.is_empty() && w.palette.borrow().rows.is_empty());
}

#[test]
fn many_joints_take_more_windows_and_never_straddle_one() {
    let mut w = world();
    let copies = w.import_glb_copies(DRAGON, 12).unwrap();
    w.pose_skins(true);
    let joints = w.skins[0].joints.len();
    let per = WINDOW / (joints * 3);
    let node = |i: usize| &w.nodes[skinned_parts(&w, &copies[i])[0].0];
    let window = |i: usize| w.placed(&w.palette.borrow(), node(i), node(i).geometry.unwrap(), Mat4::IDENTITY).skin as usize;
    let of = w.skins.len() / 12;
    for i in 0..12 {
        assert_eq!(window(i), i * of / per + 1, "copy {i}");
    }
    assert_eq!(w.palette.borrow().rows.len() % WINDOW, 0);
}
