//! Levels of detail: simpler index lists of a model's primitives for when it is small on screen,
//! made off the frame when the model loads (on a thread; on the web, one primitive between frames).
//! A level keeps the primitive's vertices and drops triangles (meshoptimizer's simplifier), so it
//! draws from the same vertex buffers with its own indices.

use std::sync::{Arc, Mutex, OnceLock};

use crate::scene::Primitive;

/// One simpler version of a primitive: its triangles (indices into the primitive's vertices) and
/// how far, at most, its surface moved from the original, in the mesh's units.
pub(crate) struct Level {
    pub(crate) indices: Vec<u32>,
    pub(crate) error: f32,
}

/// Levels per primitive, each about half the triangles of the one before.
const LEVELS: usize = 3;
/// Primitives with fewer triangles get no levels (they cost little as they are).
const MIN_TRIANGLES: usize = 256;
/// How much the shading inputs count against moving the surface: normals, texture coordinates.
const WEIGHTS: [f32; 5] = [0.5, 0.5, 0.5, 1.0, 1.0];

/// What a primitive's levels are made from (a copy: the scene stays on its thread).
struct Input {
    mesh: usize,
    prim: usize,
    positions: Vec<f32>,
    attributes: Vec<f32>,
    indices: Vec<u32>,
}

struct Shared {
    /// Per mesh, per primitive: its levels, set once made.
    levels: Vec<Vec<OnceLock<Vec<Level>>>>,
    jobs: Mutex<Vec<Input>>,
    /// A thread makes the levels; `step` does nothing.
    threaded: bool,
    started: std::time::Instant,
}

/// The levels of one model's primitives.
pub(crate) struct Lods(Arc<Shared>);

impl Lods {
    /// Starts making the levels of these meshes' primitives. Skinned primitives get none: their
    /// joints move vertices the simplifier does not see.
    pub(crate) fn start(meshes: &[Vec<Primitive>]) -> Lods {
        let levels = meshes.iter().map(|m| m.iter().map(|_| OnceLock::new()).collect()).collect();
        let mut jobs = Vec::new();
        for (mesh, primitives) in meshes.iter().enumerate() {
            for (prim, p) in primitives.iter().enumerate() {
                if !p.joints.is_empty() || p.indices.len() / 3 < MIN_TRIANGLES || p.normals.len() != p.positions.len() {
                    continue;
                }
                let uv = |i: usize| p.uvs.get(i).copied().unwrap_or_default();
                let attributes = p.normals.iter().enumerate().flat_map(|(i, n)| [n[0], n[1], n[2], uv(i)[0], uv(i)[1]]).collect();
                jobs.push(Input { mesh, prim, positions: p.positions.concat(), attributes, indices: p.indices.clone() });
            }
        }
        let busy = !jobs.is_empty();
        let shared = Shared { levels, jobs: Mutex::new(jobs), threaded: false, started: std::time::Instant::now() };
        #[cfg(not(target_os = "emscripten"))]
        if busy {
            let shared = Arc::new(Shared { threaded: true, ..shared });
            let worker = shared.clone();
            if std::thread::Builder::new().name("add3d levels of detail".into()).spawn(move || while worker.make_one() {}).is_ok() {
                return Lods(shared);
            }
            // No thread: made between frames, as on the web.
            let mut shared = Arc::try_unwrap(shared).unwrap_or_else(|_| unreachable!("the thread did not start"));
            shared.threaded = false;
            return Lods(Arc::new(shared));
        }
        let _ = busy;
        Lods(Arc::new(shared))
    }

    /// A primitive's levels, finest first; empty while they are being made or when it has none.
    pub(crate) fn of(&self, mesh: usize, prim: usize) -> &[Level] {
        self.0.levels.get(mesh).and_then(|m| m.get(prim)).and_then(OnceLock::get).map_or(&[], Vec::as_slice)
    }

    /// Levels are made between frames (`step`) and some are left.
    pub(crate) fn stepping(&self) -> bool {
        !self.0.threaded && !self.0.jobs.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// Makes the levels of one more primitive where no thread does (the web), between frames;
    /// true while more are left.
    pub(crate) fn step(&self) -> bool {
        !self.0.threaded && self.0.make_one()
    }
}

impl Shared {
    /// Makes the levels of the next primitive waiting; true while more are left.
    fn make_one(&self) -> bool {
        let Some(input) = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).pop() else { return false };
        let levels = make(&input);
        if let Some(slot) = self.levels.get(input.mesh).and_then(|m| m.get(input.prim)) {
            let _ = slot.set(levels);
        }
        let more = !self.jobs.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        // How long a model's levels took: `DRAWNUI_3D_DEBUG=lodlog` (Android: debug.drawnui.3d).
        if !more && crate::render::debug_flag("lodlog") {
            let made: usize = self.levels.iter().flatten().filter_map(OnceLock::get).map(Vec::len).sum();
            eprintln!("SkiaModel3D: {made} levels of detail ready in {:.0} ms", self.started.elapsed().as_secs_f32() * 1000.0);
        }
        more
    }
}

/// A primitive's levels: each simplified from the original to about half the triangles of the
/// one before, until it stops getting much smaller.
fn make(input: &Input) -> Vec<Level> {
    let count = input.positions.len() / 3;
    let scale = meshoptimizer::simplify_scale(&input.positions, count, 12).unwrap_or(1.0);
    let mut levels: Vec<Level> = Vec::new();
    let mut last = input.indices.len();
    for _ in 0..LEVELS {
        let target = last / 2 / 3 * 3;
        if target / 3 < MIN_TRIANGLES / 2 {
            break;
        }
        let mut indices = vec![0u32; input.indices.len()];
        let mut error = 0.0;
        let simplified = meshoptimizer::simplify_with_attributes(
            &mut indices,
            &input.indices,
            input.indices.len(),
            &input.positions,
            count,
            12,
            &input.attributes,
            20,
            &WEIGHTS,
            WEIGHTS.len(),
            None,
            target,
            1.0,
            0,
            Some(&mut error),
        );
        // Borders and seams can stop it early: a level hardly smaller than the last is not kept.
        let Ok(n) = simplified else { break };
        if n * 4 > last * 3 {
            break;
        }
        indices.truncate(n);
        levels.push(Level { indices, error: error * scale });
        last = n;
    }
    levels
}

/// Which of `levels` a surface draws (0 = the original, k = levels[k - 1]): the simplest whose
/// error stays under a pixel on screen. `pixels` turns the mesh's units into pixels where the
/// surface is; `held` is the level it drew last, kept until the next one is clearly fine or this
/// one no longer is (no flicker at the boundary).
pub(crate) fn choose(levels: &[Level], pixels: f32, held: u8) -> u8 {
    let px = |l: usize| if l == 0 { 0.0 } else { levels[l - 1].error * pixels };
    let mut l = (held as usize).min(levels.len());
    while l > 0 && px(l) >= 1.0 {
        l -= 1;
    }
    while l < levels.len() && px(l + 1) < 0.8 {
        l += 1;
    }
    l as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(error: f32) -> Level {
        Level { indices: Vec::new(), error }
    }

    #[test]
    fn the_simplest_level_under_a_pixel_is_drawn_and_kept_near_the_boundary() {
        let levels = [level(0.01), level(0.02), level(0.04)];
        // 0.01 units = 0.5 px, 0.02 = 1 px: level 1.
        assert_eq!(choose(&levels, 50.0, 0), 1);
        // Far away: the simplest.
        assert_eq!(choose(&levels, 10.0, 0), 3);
        // Close: the original.
        assert_eq!(choose(&levels, 200.0, 3), 0);
        // Level 2 at 0.9 px: kept when drawn, not taken from level 1 (needs under 0.8).
        assert_eq!(choose(&levels, 45.0, 2), 2);
        assert_eq!(choose(&levels, 45.0, 1), 1);
    }

    #[test]
    fn the_barrel_gets_levels_each_about_half_the_last() {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/shaders3d/assets/barrel.glb")).expect("the barrel");
        let scene = crate::scene::Scene::load(&bytes).expect("a scene");
        let p = &scene.meshes[0][0];
        let lods = Lods::start(&scene.meshes);
        let t = std::time::Instant::now();
        while lods.of(0, 0).is_empty() && t.elapsed().as_secs() < 10 {
            std::thread::yield_now();
        }
        let levels = lods.of(0, 0);
        assert!(levels.len() >= 2, "{} levels", levels.len());
        let mut last = p.indices.len();
        for l in levels {
            assert!(l.indices.len() * 4 <= last * 3 && l.error > 0.0);
            assert!(l.indices.iter().all(|&i| (i as usize) < p.positions.len()));
            last = l.indices.len();
        }
    }
}
