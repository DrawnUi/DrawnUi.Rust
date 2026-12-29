//! Skinned meshes and clips. A skinned part is placed by its joints, which are ordinary nodes, so
//! copies share geometry and textures while each has its own pose. Joint matrices travel in one
//! uniform buffer per frame, cut in windows of the size every GPU guarantees (16 KB): copies whose
//! joints share a window draw in one call.
use super::*;
use crate::{
    player::{Mix, Player},
    scene::{Scene, Track},
};
use std::rc::Rc;

/// Rows (`vec4`) in one window: `u_joints` in the skinned vertex stage.
pub(crate) const WINDOW: usize = 1024;

/// Joints one skin may have: three rows each.
pub(crate) const MAX_JOINTS: usize = WINDOW / 3;

type Row = [f32; 4];

#[derive(Clone)]
pub(crate) struct Skin {
    pub(super) joints: Vec<NodeId>,
    pub(super) inverse_bind: Rc<[Mat4]>,
}

/// Where a skin's joints are in the rows: this frame's, and the last frame's (the same place
/// without object motion blur).
#[derive(Clone, Copy, Default)]
struct Place {
    now: usize,
    before: usize,
    /// Goes up when the pose changes: the sun's shadow map is kept while it stays.
    version: u64,
}

#[derive(Default)]
pub(crate) struct Palette {
    places: Vec<Place>,
    history: bool,
    pub(crate) rows: Vec<Row>,
    /// The rows of the last drawn frame.
    drawn: Vec<Row>,
    /// Goes up when `rows` changed since the last frame: what the GPU holds.
    pub(crate) revision: u64,
    world: Vec<Mat4>,
}

impl Palette {
    /// The count goes on: what a renderer holds of the old rows is never taken for the new.
    pub(super) fn clear(&mut self) {
        *self = Self { revision: self.revision, ..Default::default() };
    }
}

/// Where a mesh node draws: its matrix, or for a skinned part the joints' box in the world.
pub(crate) struct Placed {
    pub(crate) matrix: Mat4,
    pub(crate) center: Vec3,
    pub(crate) radius: f32,
    pub(crate) half: Vec3,
    /// The window of its joints, from 1; 0 = not skinned.
    pub(crate) skin: u32,
    pub(crate) model: [f32; 16],
}

fn point(rows: &[Row], at: Vec3) -> Vec3 {
    Vec3::from_array(std::array::from_fn(|i| Vec4::from(rows[i]).dot(at.extend(1.))))
}

/// The vertices each joint moves, as a sphere in the mesh's own space (radius below 0: none).
pub(super) fn joint_spheres(vertices: &[Vertex]) -> Rc<[(Vec3, f32)]> {
    let moved = |v: &Vertex| {
        let (joints, weights) = (v.attributes[2], v.attributes[3]);
        (0..4).filter(move |&k| weights[k] > 0.).map(move |k| joints[k] as usize)
    };
    let count = vertices.iter().flat_map(moved).max().map_or(0, |j| j + 1);
    let mut boxes = vec![(Vec3::INFINITY, Vec3::NEG_INFINITY); count];
    for v in vertices {
        for j in moved(v) {
            let p = Vec3::from(v.position);
            boxes[j] = (boxes[j].0.min(p), boxes[j].1.max(p));
        }
    }
    let mut spheres: Vec<_> = boxes.iter().map(|(lo, hi)| ((*lo + *hi) * 0.5, -1f32)).collect();
    for v in vertices {
        for j in moved(v) {
            spheres[j].1 = spheres[j].1.max(spheres[j].0.distance(v.position.into()));
        }
    }
    spheres.into()
}

impl World3D {
    /// Works out every skin's joint matrices from the nodes as they are now. `frame`: a frame is
    /// drawn, so what the last one drew becomes the pose before.
    pub(crate) fn pose_skins(&self, frame: bool) {
        if self.skins.is_empty() {
            return;
        }
        let p = &mut *self.palette.borrow_mut();
        let history = self.has_object_motion() && self.shutter > 0. && self.camera.ortho_height.is_none();
        if p.places.len() != self.skins.len() || p.history != history {
            p.history = history;
            p.places.clear();
            let mut end = 0usize;
            for skin in &self.skins {
                let n = skin.joints.len() * 3;
                // Past half a window the pose before does not fit beside this one: such a skin
                // blurs with its root only.
                let two = history && n * 2 <= WINDOW;
                let need = if two { n * 2 } else { n };
                if end % WINDOW + need > WINDOW {
                    end = end.next_multiple_of(WINDOW);
                }
                p.places.push(Place { now: end, before: if two { end + n } else { end }, version: 0 });
                end += need;
            }
            p.rows.clear();
            p.rows.resize(end.next_multiple_of(WINDOW), [0.; 4]);
            p.drawn.clear();
        }
        let fresh = p.drawn.is_empty();
        p.world.clear();
        for n in &self.nodes {
            let parent = n.parent.map_or(Mat4::IDENTITY, |i| p.world[i.0]);
            p.world.push(parent * n.local);
        }
        for (skin, place) in self.skins.iter().zip(&mut p.places) {
            let n = skin.joints.len() * 3;
            for (i, (joint, bind)) in skin.joints.iter().zip(skin.inverse_bind.iter()).enumerate() {
                let m = p.world[joint.0] * *bind;
                for row in 0..3 {
                    p.rows[place.now + i * 3 + row] = m.row(row).to_array();
                }
            }
            if !frame {
                continue;
            }
            if place.before != place.now {
                if fresh {
                    p.rows.copy_within(place.now..place.now + n, place.before);
                } else {
                    p.rows[place.before..place.before + n].copy_from_slice(&p.drawn[place.now..place.now + n]);
                }
            }
            if fresh || p.rows[place.now..place.now + n] != p.drawn[place.now..place.now + n] {
                place.version = p.revision + 1;
            }
        }
        if frame && p.rows != p.drawn {
            p.revision += 1;
            p.drawn.clone_from(&p.rows);
        }
    }

    /// The pose number of a skinned node (see `Place::version`).
    pub(crate) fn pose_version(&self, node: NodeId) -> u64 {
        let skin = self.nodes[node.0].skin;
        skin.and_then(|s| self.palette.borrow().places.get(s).map(|p| p.version)).unwrap_or(0)
    }

    /// Whether a geometry draws with the joints of its node.
    pub(crate) fn is_skinned(&self, n: &Node, (mesh, mat): (MeshId, MaterialId)) -> bool {
        let m = &self.materials[mat.0];
        n.skin.is_some() && self.meshes[mesh.0].spheres.is_some() && m.vertex.is_none() && !m.billboard
    }

    pub(crate) fn placed(&self, palette: &Palette, n: &Node, geometry: (MeshId, MaterialId), matrix: Mat4) -> Placed {
        let m = &self.meshes[geometry.0.0];
        if self.is_skinned(n, geometry)
            && let (Some(skin), Some(spheres)) = (n.skin, &m.spheres)
            && let Some(place) = palette.places.get(skin)
        {
            let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for (i, (center, r)) in spheres.iter().enumerate().filter(|(_, s)| s.1 >= 0.) {
                let rows = &palette.rows[place.now + i * 3..][..3];
                let c = point(rows, *center);
                let reach = Vec3::from_array(std::array::from_fn(|k| Vec4::from(rows[k]).truncate().length())) * *r;
                (lo, hi) = (lo.min(c - reach), hi.max(c + reach));
            }
            let mut model = Mat4::IDENTITY.to_cols_array();
            model[3] = (place.now % WINDOW) as f32;
            model[7] = (place.before % WINDOW) as f32;
            let half = (hi - lo) * 0.5;
            return Placed {
                matrix: Mat4::IDENTITY,
                center: (lo + hi) * 0.5,
                radius: half.length(),
                half,
                skin: (place.now / WINDOW) as u32 + 1,
                model,
            };
        }
        Placed {
            matrix,
            center: matrix.transform_point3(m.center),
            // Frobenius bound is conservative under non-uniformly scaled parents and shear.
            radius: m.radius
                * (matrix.x_axis.length_squared() + matrix.y_axis.length_squared() + matrix.z_axis.length_squared()).sqrt(),
            half: m.half_extents,
            skin: 0,
            model: matrix.to_cols_array(),
        }
    }

    /// Joints of a skinned draw now and in the last frame: the middle of what each one moves.
    pub(crate) fn joint_steps(&self, node: NodeId, mesh: MeshId, mut step: impl FnMut(Vec3, Vec3)) {
        let palette = self.palette.borrow();
        let (Some(skin), Some(spheres)) = (self.nodes[node.0].skin, &self.meshes[mesh.0].spheres) else { return };
        let place = palette.places[skin];
        for (i, (center, _)) in spheres.iter().enumerate().filter(|(_, s)| s.1 >= 0.) {
            let at = |base: usize| point(&palette.rows[base + i * 3..], *center);
            step(at(place.now), at(place.before));
        }
    }

    /// Whether a skinned node keeps the pose of its last frame beside this one.
    pub(crate) fn keeps_pose(&self, node: NodeId) -> bool {
        let palette = self.palette.borrow();
        self.nodes[node.0].skin.and_then(|s| palette.places.get(s)).is_some_and(|p| p.now != p.before)
    }

    /// Where a skinned mesh's vertices are in the world.
    pub(crate) fn posed_vertices(&self, node: NodeId, mesh: MeshId) -> Vec<Vec3> {
        let palette = self.palette.borrow();
        let place = self.nodes[node.0].skin.map_or(0, |s| palette.places[s].now);
        self.meshes[mesh.0]
            .vertices
            .iter()
            .map(|v| {
                let (joints, weights) = (v.attributes[2], v.attributes[3]);
                (0..4).fold(Vec3::ZERO, |sum, k| {
                    sum + point(&palette.rows[place + joints[k] as usize * 3..], v.position.into()) * weights[k]
                })
            })
            .collect()
    }

    /// The clip player of an imported model (`ImportedModel3D::animator`).
    pub fn animator(&mut self, id: AnimatorId) -> &mut Animator3D {
        &mut self.animators[id.0]
    }

    /// One frame of every clip, `seconds` long: writes the `local` of the nodes the clips move and
    /// of no other node, so wheels and doors the app turns itself stay the app's. Call it once a
    /// frame, before changes of your own to nodes a clip moves too.
    pub fn advance_animations(&mut self, seconds: f32) {
        assert!(seconds.is_finite(), "animation step must be finite");
        for a in &mut self.animators {
            a.tick(seconds);
        }
        self.place_animations(false);
    }

    /// Writes the nodes of the clips that changed, or (`all`) of every clip that shows: a host that
    /// writes all nodes every frame.
    pub(crate) fn place_animations(&mut self, all: bool) {
        for a in &mut self.animators {
            let due = if all { a.player.shows() } else { a.changed };
            a.changed = false;
            if !due {
                continue;
            }
            let locals = a.player.locals(&a.scene);
            for &(i, id) in &a.nodes {
                let (t, r, s) = locals[i];
                self.nodes[id.0].local = Mat4::from_scale_rotation_translation(s, r, t);
            }
        }
    }
}

/// A model's clip player in its world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnimatorId(pub(super) usize);

/// A clip of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip3D {
    pub name: String,
    pub seconds: f32,
}

/// Plays the clips of one imported model; every copy has its own. Nothing plays until asked.
/// Clips are numbered as in `ImportedModel3D::clips`; an unknown number panics.
pub struct Animator3D {
    scene: Rc<Scene>,
    /// The nodes some clip moves: in the file, and in the world.
    nodes: Vec<(usize, NodeId)>,
    player: Player,
    changed: bool,
    ended: Option<usize>,
}

impl Animator3D {
    pub(super) fn new(scene: Rc<Scene>, node: impl Fn(usize) -> Option<NodeId>) -> Self {
        let mut moved: Vec<usize> = scene.animations.iter().flat_map(|a| a.channels.iter().map(|c| c.node)).collect();
        moved.sort_unstable();
        moved.dedup();
        let nodes = moved.into_iter().filter_map(|i| Some((i, node(i)?))).collect();
        Self { player: Player::new(None), scene, nodes, changed: false, ended: None }
    }

    /// Time goes on; the nodes wait for `World3D::place_animations`.
    pub(crate) fn tick(&mut self, seconds: f32) {
        if self.player.busy() {
            self.changed = true;
            if let Some(clip) = self.player.advance(&self.scene, seconds) {
                self.ended = Some(clip);
            }
        }
    }

    pub(crate) fn clips(&self) -> usize {
        self.scene.animations.len()
    }

    fn known(&self, clip: usize) -> usize {
        assert!(clip < self.scene.animations.len(), "clip {clip} of {}", self.scene.animations.len());
        clip
    }

    /// The number of the clip with this name.
    pub fn clip(&self, name: &str) -> Option<usize> {
        self.scene.animation_named(name)
    }

    /// Play in a loop, blending from what plays now (see `set_crossfade`).
    pub fn play(&mut self, clip: usize) {
        self.player.play(self.known(clip));
        self.changed = true;
    }

    /// Play once, then go back to the loop that played before.
    pub fn play_once(&mut self, clip: usize) {
        self.player.play_once(self.known(clip));
        self.changed = true;
    }

    /// Play once and stay on the last frame.
    pub fn hold(&mut self, clip: usize) {
        self.player.hold(self.known(clip));
        self.changed = true;
    }

    /// Stop and return the clips' nodes to where the file puts them.
    pub fn stop(&mut self) {
        let (fade, speed) = (self.player.fade, self.player.speed);
        self.player = Player::new(None);
        (self.player.fade, self.player.speed) = (fade, speed);
        self.changed = true;
    }

    /// Mix a second, looping clip over the playing one: 0 = only the playing one, 1 = only this
    /// one, between them a blend (walk and run by speed).
    pub fn blend(&mut self, clip: usize, weight: f32) {
        assert!(weight.is_finite(), "blend weight must be finite");
        let clip = self.known(clip);
        if weight > 0. {
            *self.player.mix(clip) = Mix { weight: weight.min(1.), ..Mix::default() };
            self.player.add_layer(clip);
        } else {
            self.player.remove_layer(clip);
        }
        self.changed = true;
    }

    /// Seconds a new clip takes to blend in; 0.25 at first, 0 = at once.
    pub fn set_crossfade(&mut self, seconds: f32) {
        assert!(seconds.is_finite() && seconds >= 0., "crossfade must be finite and not negative");
        self.player.fade = seconds;
    }

    /// 1 = as the file has it, 2 = twice as fast.
    pub fn set_speed(&mut self, speed: f32) {
        assert!(speed.is_finite(), "speed must be finite");
        self.player.speed = speed;
    }

    pub fn speed(&self) -> f32 {
        self.player.speed
    }

    /// Hold the pose, or go on from it.
    pub fn set_playing(&mut self, playing: bool) {
        self.player.playing = playing;
    }

    pub fn is_playing(&self) -> bool {
        self.player.busy()
    }

    /// The clip that plays, and its time in seconds.
    pub fn playing(&self) -> Option<(usize, f32)> {
        self.player.main.map(|t| {
            let length = self.scene.animations[t.animation].duration;
            (t.animation, if t.looped && length > 0. { t.time.rem_euclid(length) } else { t.time })
        })
    }

    /// Move the playing clip to this time; shown at the next `advance_animations`, paused or not.
    pub fn set_time(&mut self, seconds: f32) {
        assert!(seconds.is_finite(), "clip time must be finite");
        if let Some(Track { time, .. }) = &mut self.player.main {
            *time = seconds;
        }
        self.changed = true;
    }

    /// The `play_once` or `hold` clip that ended since the last call.
    pub fn take_ended(&mut self) -> Option<usize> {
        self.ended.take()
    }
}
