//! Desktop and web OpenGL work done ahead of the frame that needs it: states asked for with
//! `World3D::prepare_state` and the specialised programs of `World3D::specialized_shaders`.
//! - With KHR_parallel_shader_compile (the driver's own threads) programs compile off the frame:
//!   the render thread submits, polls the completion status and takes a program once linked.
//!   Specialised programs are made while drawing only there.
//! - Without it a prepared state's programs compile on the render thread, one per frame, while
//!   the current state keeps drawing: the cost of a change is spread over frames, and a state
//!   prepared behind a loading screen costs nothing later. Specialised programs come only from
//!   the warm-up (`World3D::warm_up_shaders`), so none is ever made while the user watches.
//!
//! A GL worker (a shared context on its own thread) was measured on Intel Arc (Windows driver
//! 32.0.101.9033): the driver serializes compiles across contexts, so the frame waited longer.
//! ponytail: no worker mode; add one only for a driver measured to compile truly in parallel.
use super::*;
use crate::world::PreparedStage;
use std::collections::HashSet;

const COMPLETE: u32 = 0x91B1; // COMPLETION_STATUS_KHR
type Variant = (Key, bool);
type SpecId = (ProgramId, bool);

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mode {
    Parallel,
    /// One program per frame on the render thread.
    Sync,
}

/// Programs compiling: on the driver's threads, or one per frame on the render thread.
enum Job {
    Parallel { todo: Vec<Variant>, pending: Vec<(Variant, gl::Program)> },
    Sync { todo: Vec<Variant> },
}

#[derive(Default)]
pub(super) struct Ahead {
    at_once: std::cell::OnceCell<usize>,
    /// How programs compile off the frame; `None` until the first frame asks.
    mode: Option<Mode>,
    /// The state being built and its programs.
    building: Option<(u64, Job)>,
    spec: Spec,
}

#[derive(Default)]
struct Spec {
    frames: u32,
    /// Per wanted program: last frame it was wanted, frames in a row, its key.
    seen: HashMap<SpecId, (u32, u32, Key)>,
    pending: Option<(SpecId, Job, std::time::Instant)>,
    failed: HashSet<SpecId>,
    made: usize,
    capped: bool,
}

impl Spec {
    /// As Vulkan: after the first second, wanted 30 frames in a row, at most 64 programs.
    const AFTER: u32 = 60;
    const STABLE: u32 = 30;
    const CAP: usize = 64;
}

impl Ahead {
    /// Programs given to a GL that builds on its own threads at a time. Safari answers no question
    /// about a program before all it was given are built: the first picture, and with it the loading
    /// screen, would wait for them (iPhone 16 Pro, 11 programs: 2.3 s, with four at a time 1.3 s,
    /// all ready 0.6 s later). Chromium on Direct3D gains nothing by it.
    pub(super) fn at_once(&self) -> usize {
        *self.at_once.get_or_init(|| {
            #[cfg(target_os = "emscripten")]
            {
                unsafe extern "C" {
                    // src/web.c
                    fn dui_add3d_webkit() -> i32;
                }
                // SAFETY: no arguments, no state.
                if unsafe { dui_add3d_webkit() } != 0 {
                    return 4;
                }
            }
            usize::MAX
        })
    }

    pub(super) fn spec_on(&self, w: &World3D) -> bool {
        w.specialized_shaders && (self.mode == Some(Mode::Sync) || self.spec.frames > Spec::AFTER)
    }

    pub(super) fn want(&mut self, sid: SpecId, key: Key) {
        let frame = self.spec.frames;
        let e = self.spec.seen.entry(sid).or_insert((frame, 0, key));
        if e.0 + 1 == frame {
            e.1 += 1;
        } else if e.0 != frame {
            e.1 = 1;
        }
        e.0 = frame;
    }

    pub(super) unsafe fn discard(self, g: &Context) {
        unsafe {
            if let Some((_, job)) = self.building {
                job.discard(g)
            }
            if let Some((_, job, _)) = self.spec.pending {
                job.discard(g)
            }
        }
    }
}

impl Job {
    unsafe fn discard(self, g: &Context) {
        unsafe {
            match self {
                Job::Parallel { pending, .. } => {
                    for (_, p) in pending {
                        g.delete_program(p)
                    }
                }
                Job::Sync { .. } => {}
            }
        }
    }

    fn start(mode: Mode, list: Vec<Variant>) -> Job {
        match mode {
            Mode::Parallel => Job::Parallel { todo: list, pending: Vec::new() },
            Mode::Sync => Job::Sync { todo: list },
        }
    }

    /// Takes in what is linked (at most 4 programs per frame); `Ok(true)` once everything is in.
    unsafe fn poll(&mut self, g: &Context, r: &mut Resources, w: &World3D) -> Result<bool, String> {
        unsafe {
            match self {
                Job::Parallel { todo, pending } => {
                    let mut i = 0;
                    let mut budget = 4;
                    while i < pending.len() && budget > 0 {
                        if g.get_program_parameter_i32(pending[i].1, COMPLETE) == 0 {
                            i += 1;
                            continue;
                        }
                        let (v, p) = pending.swap_remove(i);
                        keep(g, r, v, p).or_else(|e| refuse(g, w, v, e))?;
                        budget -= 1;
                    }
                    let mut submitted = false;
                    while pending.len() < r.ahead.at_once() {
                        let Some(v) = todo.pop() else { break };
                        pending.push((v, submit_program(g, v.0, v.1)?));
                        submitted = true;
                    }
                    if submitted {
                        g.flush();
                    }
                    Ok(pending.is_empty())
                }
                Job::Sync { todo } => {
                    if let Some(v) = todo.pop() {
                        let t = std::time::Instant::now();
                        let p = submit_program(g, v.0, v.1)?;
                        keep(g, r, v, p).or_else(|e| refuse(g, w, v, e))?;
                        log!("Add3D World3D GL: a program built in {:.0} ms (one per frame)", t.elapsed().as_secs_f32() * 1000.);
                    }
                    Ok(todo.is_empty())
                }
            }
        }
    }
}

fn parallel(g: &Context) -> bool {
    g.supported_extensions().iter().any(|s| {
        matches!(s.as_str(), "GL_KHR_parallel_shader_compile" | "KHR_parallel_shader_compile" | "GL_ARB_parallel_shader_compile")
    })
}

/// A linked program goes into its cache, unless the frame made the same one meanwhile.
unsafe fn keep(g: &Context, r: &mut Resources, (key, probe): Variant, p: gl::Program) -> Result<(), String> {
    unsafe {
        let cache = if probe { &mut r.probe_programs } else { &mut r.programs };
        if cache.contains_key(&ProgramId::from(key)) {
            g.delete_program(p);
            return Ok(());
        }
        let program = finish_program(g, p, key, probe)?;
        cache.insert(key.into(), program);
        Ok(())
    }
}

/// A program of a prepared state the driver does not take: noted (`refused.rs`), the others go on.
/// A fitted program has the general one to fall back on: its job fails.
unsafe fn refuse(g: &Context, w: &World3D, (key, probe): Variant, reason: String) -> Result<(), String> {
    if key.1.contains("#define WORLD_SPEC\n") || unsafe { g.get_error() } == super::CONTEXT_LOST {
        return Err(reason);
    }
    let _ = w.refused.add(key, probe, &reason);
    Ok(())
}

impl Renderer {
    /// How this context builds programs ahead (and with it the shadow texts), chosen once:
    /// before the first warm-up or frame, so both build the same texts.
    pub(super) fn ahead_mode(&mut self) -> Mode {
        let g = &self.ctx;
        *self.res.ahead.mode.get_or_insert_with(|| {
            let mode = if parallel(g) { Mode::Parallel } else { Mode::Sync };
            set_dynamic_shadow_grid(mode == Mode::Sync);
            log!("Add3D World3D GL: programs ahead of the frame: {}", match mode {
                Mode::Parallel => "parallel shader compile",
                Mode::Sync => "one per frame (no parallel shader compile)",
            });
            mode
        })
    }

    /// Once per frame, after warm-up and before the frame: advances the prepared states and the
    /// specialised programs.
    pub(super) fn advance_ahead(&mut self, w: &World3D) {
        let mode = self.ahead_mode();
        let g = &self.ctx;
        let r = &mut self.res;
        w.prepares_states.set(Some(true));
        r.ahead.spec.frames = r.ahead.spec.frames.saturating_add(1);
        if w.warming_shaders() {
            return;
        }
        unsafe {
            prepare(g, r, w, mode, self.epoch);
            specialise(g, r, w);
        }
    }
}

unsafe fn prepare(g: &Context, r: &mut Resources, w: &World3D, mode: Mode, epoch: u32) {
    unsafe {
        if r.ahead.building.is_none() {
            let mut list = w.prepared.borrow_mut();
            list.retain(|p| p.owner.strong_count() > 0);
            // Programs do not depend on size, samples or smoothing: only a new context lists again.
            let key = (0, false, epoch, 0, 0);
            for p in list.iter_mut() {
                if p.stage == PreparedStage::Building {
                    p.stage = PreparedStage::Listing;
                }
                p.check_limit();
            }
            let Some(p) = list.iter_mut().find(|p| p.stage == PreparedStage::Listing
                || (matches!(p.stage, PreparedStage::Ready | PreparedStage::Late) && p.key.is_some_and(|k| k != key)))
            else {
                return;
            };
            let Some(copy) = p.copy.as_ref() else { return };
            let started = std::time::Instant::now();
            let mut todo = warmup::variants(copy);
            // Only what the state's first frame draws: the camera's motion blur when the camera
            // is moving, or when it draws on a still camera too (`camera_pass`).
            let blur = r.camera_moved
                || copy.heat_haze.iter().any(Option::is_some)
                || (copy.shutter > 0. && copy.volume_settings().is_none() && copy.finishing().is_none());
            if !blur {
                todo.retain(|(k, _)| ProgramId::from(*k) != ProgramId::from(MOTION));
            }
            let total = todo.len();
            todo.retain(|(k, probe)| !(if *probe { &r.probe_programs } else { &r.programs }).contains_key(&ProgramId::from(*k)) && !w.refused.has(*k, *probe));
            log!("Add3D World3D GL: state {} lists {} programs, {} to build ({:.2} ms)", p.id, total, todo.len(), started.elapsed().as_secs_f32() * 1000.);
            p.key = Some(key);
            p.stage = PreparedStage::Building;
            r.ahead.building = Some((p.id, Job::start(mode, todo)));
            return;
        }
        let Some((id, mut job)) = r.ahead.building.take() else { return };
        let result = job.poll(g, r, w);
        let mut list = w.prepared.borrow_mut();
        let entry = list.iter_mut().find(|p| p.id == id);
        match result {
            Ok(false) => r.ahead.building = Some((id, job)),
            Ok(true) => {
                if let Some(p) = entry.filter(|p| p.stage == PreparedStage::Building) {
                    log!("Add3D World3D GL: state {id} ready in {:.0} ms", p.asked.elapsed().as_secs_f32() * 1000.);
                    p.stage = PreparedStage::Ready;
                }
            }
            Err(e) => {
                fail!("Add3D World3D: a prepared state could not be built: {e}");
                job.discard(g);
                if let Some(p) = entry {
                    p.stage = PreparedStage::Late;
                }
            }
        }
    }
}

unsafe fn specialise(g: &Context, r: &mut Resources, w: &World3D) {
    unsafe {
        if r.ahead.mode != Some(Mode::Parallel) || !r.ahead.spec_on(w) {
            return;
        }
        if let Some((sid, mut job, started)) = r.ahead.spec.pending.take() {
            match job.poll(g, r, w) {
                Ok(false) => r.ahead.spec.pending = Some((sid, job, started)),
                Ok(true) => {
                    let s = &mut r.ahead.spec;
                    s.made += 1;
                    log!("Add3D specialised program {} ready in {:.0} ms (frame {})", s.made, started.elapsed().as_secs_f32() * 1000., s.frames);
                }
                Err(e) => {
                    fail!("Add3D specialised program failed, the general one stays: {e}");
                    job.discard(g);
                    r.ahead.spec.failed.insert(sid);
                }
            }
            return;
        }
        let s = &mut r.ahead.spec;
        let last = s.frames - 1;
        let (programs, probe_programs) = (&r.programs, &r.probe_programs);
        let pick = s.seen.iter()
            .filter(|(k, (f, n, _))| *f == last && *n >= Spec::STABLE && !s.failed.contains(*k))
            .find(|(sid, _)| !(if sid.1 { probe_programs } else { programs }).contains_key(&sid.0))
            .map(|(sid, (_, _, key))| (*sid, *key));
        if let Some((sid, key)) = pick {
            if s.made >= Spec::CAP {
                if !s.capped {
                    s.capped = true;
                    log!("Add3D specialised programs: cap of {} reached, the rest stay general", Spec::CAP);
                }
                s.failed.insert(sid);
            } else {
                s.pending = Some((sid, Job::start(Mode::Parallel, vec![(key, sid.1)]), std::time::Instant::now()));
            }
        }
        if s.seen.len() > 512 {
            s.seen.retain(|_, (f, _, _)| *f + 600 > last);
        }
    }
}
