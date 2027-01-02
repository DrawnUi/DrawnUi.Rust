//! Levels of detail: simpler versions of a model's primitives for when it is small on screen,
//! made off the frame when the model loads (on a thread; on the web, one primitive between frames).
//! A level keeps some of the primitive's triangles (meshoptimizer's simplifier) and goes to the
//! GPU with the vertices they use (`surface`).

use std::sync::{Arc, Mutex, OnceLock};

use crate::scene::Primitive;

/// One simpler version of a primitive: its triangles (indices into the primitive's vertices) and
/// how far, at most, its surface moved from the original, in the mesh's units.
pub(crate) struct Level {
    pub(crate) indices: Vec<u32>,
    pub(crate) error: f32,
}

impl Level {
    /// The level as a surface of its own: only the vertices it uses, in the order it uses them. GPUs
    /// shade vertices in blocks of neighbours: a few picked out of the full mesh's shade most of the
    /// others for nothing (Mali-G57: 2000 barrels in 19 ms instead of 31).
    pub(crate) fn surface(&self, p: &Primitive) -> Primitive {
        let mut at = vec![u32::MAX; p.positions.len()];
        let mut used = Vec::new();
        let indices = self
            .indices
            .iter()
            .map(|&v| {
                let new = &mut at[v as usize];
                if *new == u32::MAX {
                    *new = used.len() as u32;
                    used.push(v as usize);
                }
                *new
            })
            .collect();
        fn of<T: Copy>(data: &[T], used: &[usize]) -> Vec<T> {
            if data.is_empty() { Vec::new() } else { used.iter().map(|&v| data[v]).collect() }
        }
        Primitive {
            positions: of(&p.positions, &used),
            normals: of(&p.normals, &used),
            outline_normals: of(&p.outline_normals, &used),
            uvs: of(&p.uvs, &used),
            map_uvs: [of(&p.map_uvs[0], &used), of(&p.map_uvs[1], &used)],
            uv2: Vec::new(),
            tangents: of(&p.tangents, &used),
            joints: Vec::new(),
            weights: Vec::new(),
            colors: of(&p.colors, &used),
            indices,
            material: p.material,
        }
    }
}

/// Levels per primitive, each about half the triangles of the one before.
const LEVELS: usize = 3;
/// Primitives with fewer triangles get no levels (they cost little as they are).
const MIN_TRIANGLES: usize = 256;
/// How much the shading inputs count against moving the surface: normals, texture coordinates.
const WEIGHTS: [f32; 5] = [0.5, 0.5, 0.5, 1.0, 1.0];

/// A primitive's levels being made (a copy of what they are made from: the scene stays on its
/// thread). Each level is simplified from the one before, so a step costs less each time.
struct Job {
    mesh: usize,
    prim: usize,
    positions: Vec<f32>,
    attributes: Vec<f32>,
    /// What the next level is made from: the original's indices, then the last level's.
    from: Vec<u32>,
    /// The levels made so far and the error of the last, in the mesh's units.
    made: Vec<Level>,
    /// The mesh's size, what the simplifier's errors are relative to.
    scale: f32,
}

struct Queue {
    jobs: Vec<Job>,
    /// What a level costs per triangle simplified, ms, as last measured (where steps fit frames).
    ms_per_triangle: f64,
}

struct Shared {
    /// Per mesh, per primitive: its levels, set once all are made.
    levels: Vec<Vec<OnceLock<Vec<Level>>>>,
    queue: Mutex<Queue>,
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
                let positions = p.positions.concat();
                let scale = meshoptimizer::simplify_scale(&positions, p.positions.len(), 12).unwrap_or(1.0);
                jobs.push(Job { mesh, prim, positions, attributes, from: p.indices.clone(), made: Vec::new(), scale });
            }
        }
        let busy = !jobs.is_empty();
        // Desktop wasm measures about 0.0005 ms; a phone's browser several times that.
        let queue = Mutex::new(Queue { jobs, ms_per_triangle: 0.002 });
        let shared = Shared { levels, queue, threaded: false, started: std::time::Instant::now() };
        #[cfg(not(target_os = "emscripten"))]
        if busy {
            let shared = Arc::new(Shared { threaded: true, ..shared });
            let worker = shared.clone();
            if std::thread::Builder::new().name("add3d levels of detail".into()).spawn(move || while worker.make_one(f64::INFINITY) {}).is_ok() {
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
        !self.0.threaded && !self.0.queue.lock().unwrap_or_else(|e| e.into_inner()).jobs.is_empty()
    }

    /// Where no thread makes the levels (the web): makes one more level if it fits in `budget_ms`
    /// (the time this frame leaves), as its cost is estimated. True while more are left: a level
    /// that does not fit waits for a frame with more room, never making one late.
    pub(crate) fn step(&self, budget_ms: f32) -> bool {
        !self.0.threaded && self.0.make_one(budget_ms as f64)
    }
}

impl Shared {
    /// Makes the next level waiting if its estimated cost fits `budget_ms`; true while more are left.
    fn make_one(&self, budget_ms: f64) -> bool {
        let mut job = {
            let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if queue.jobs.is_empty() {
                return false;
            }
            // The last waiting level that fits (a big one waiting does not hold up small ones).
            let rate = queue.ms_per_triangle;
            let Some(at) = queue.jobs.iter().rposition(|j| (j.from.len() / 3) as f64 * rate <= budget_ms) else { return true };
            queue.jobs.remove(at)
        };
        let started = std::time::Instant::now();
        let triangles = job.from.len() / 3;
        let done = !next_level(&mut job);
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if budget_ms.is_finite() {
            let measured = started.elapsed().as_secs_f64() * 1000.0 / triangles.max(1) as f64;
            queue.ms_per_triangle = 0.5 * (queue.ms_per_triangle + measured);
        }
        if done {
            if let Some(slot) = self.levels.get(job.mesh).and_then(|m| m.get(job.prim)) {
                let _ = slot.set(std::mem::take(&mut job.made));
            }
        } else {
            queue.jobs.push(job);
        }
        let more = !queue.jobs.is_empty();
        // How long a model's levels took: `DRAWNUI_3D_DEBUG=lodlog` (Android: debug.drawnui.3d).
        if !more && crate::render::debug_flag("lodlog") {
            let made: usize = self.levels.iter().flatten().filter_map(OnceLock::get).map(Vec::len).sum();
            measure!("SkiaModel3D: {made} levels of detail ready in {:.0} ms", self.started.elapsed().as_secs_f32() * 1000.0);
        }
        more
    }
}

/// Makes a primitive's next level: about half the triangles of the one before, simplified from
/// it (its error adds to that one's). False when there is none: enough levels, too few triangles
/// left, or the simplifier stopped early (borders, seams: under a quarter fewer triangles).
fn next_level(job: &mut Job) -> bool {
    if job.made.len() == LEVELS {
        return false;
    }
    let last = job.from.len();
    let target = last / 2 / 3 * 3;
    if target / 3 < MIN_TRIANGLES / 2 {
        return false;
    }
    let mut indices = vec![0u32; last];
    let mut error = 0.0;
    let simplified = meshoptimizer::simplify_with_attributes(
        &mut indices,
        &job.from,
        last,
        &job.positions,
        job.positions.len() / 3,
        12,
        &job.attributes,
        20,
        &WEIGHTS,
        WEIGHTS.len(),
        None,
        target,
        1.0,
        0,
        Some(&mut error),
    );
    let Ok(n) = simplified else { return false };
    if n * 4 > last * 3 {
        return false;
    }
    indices.truncate(n);
    let error = job.made.last().map_or(0.0, |l| l.error) + error * job.scale;
    job.made.push(Level { indices: indices.clone(), error });
    job.from = indices;
    true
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

/// Which level a shadow map draws: the simplest whose error stays within twice `bias`, the way a lit
/// point moves off its surface before the shadow test (`Caster::bias`). A mesh further off stands
/// out of the surface drawn on screen and shadows it. Twice: an error also counts normals and
/// texture coordinates, the surface itself moves less. `scale` turns mesh units into the bias's.
/// It does not depend on the camera, so a map kept while only the camera moves stays right.
pub(crate) fn choose_shadow(levels: &[Level], scale: f32, bias: f32) -> u8 {
    levels.iter().take_while(|l| l.error * scale <= bias * 2.0).count() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(error: f32) -> Level {
        Level { indices: Vec::new(), error }
    }

    #[test]
    fn a_shadow_map_draws_no_mesh_further_off_than_twice_its_bias() {
        let levels = [level(0.01), level(0.02), level(0.08)];
        assert_eq!(choose_shadow(&levels, 1.0, 0.004), 0);
        assert_eq!(choose_shadow(&levels, 1.0, 0.0125), 2);
        assert_eq!(choose_shadow(&levels, 1.0, 0.05), 3);
        // The same mesh three times larger stands three times further off.
        assert_eq!(choose_shadow(&levels, 3.0, 0.025), 1);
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

    /// A level on the GPU has the vertices its triangles use, in their order, and nothing else.
    #[test]
    fn a_level_brings_only_its_own_vertices() {
        let n = 8;
        let p = Primitive {
            positions: (0..n).map(|i| [i as f32, 0.0, 1.0]).collect(),
            normals: (0..n).map(|i| [0.0, i as f32, 0.0]).collect(),
            outline_normals: Vec::new(),
            uvs: (0..n).map(|i| [i as f32, -1.0]).collect(),
            map_uvs: Default::default(),
            uv2: Vec::new(),
            tangents: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            colors: (0..n).map(|i| [i as f32; 4]).collect(),
            indices: (0..n as u32).collect(),
            material: Some(3),
        };
        let l = Level { indices: vec![7, 2, 5, 5, 2, 0], error: 0.1 };
        let s = l.surface(&p);
        assert_eq!(s.indices, [0, 1, 2, 2, 1, 3]);
        assert_eq!(s.positions.len(), 4);
        for (new, old) in s.indices.iter().zip(&l.indices) {
            let (new, old) = (*new as usize, *old as usize);
            assert!(s.positions[new] == p.positions[old] && s.normals[new] == p.normals[old] && s.uvs[new] == p.uvs[old] && s.colors[new] == p.colors[old]);
        }
        assert!(s.tangents.is_empty() && s.material == Some(3));
    }

    #[test]
    fn the_barrel_gets_levels_each_about_half_the_last() {
        // The barrel is not in git: `dev/fetch-assets.ps1 -Example shaders3d` puts it there.
        let Ok(bytes) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/shaders3d/assets/barrel.glb")) else {
            eprintln!("SKIPPED: examples/shaders3d/assets/barrel.glb is missing; run dev/fetch-assets.ps1 -Example shaders3d");
            return;
        };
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
