//! Desktop and web OpenGL work done ahead of the frame that needs it: states asked for with
//! `World3D::prepare_state` and the specialised programs of `World3D::specialized_shaders`.
//! Both compile with KHR_parallel_shader_compile (the driver's own threads): the render thread
//! submits, polls the completion status and takes a program only once it is linked, so no frame
//! waits for a compile. A driver without the extension keeps the general behavior: states are
//! ready at once and no specialised program is made.
use super::*;
use crate::world::PreparedStage;
use std::collections::HashSet;

const COMPLETE: u32 = 0x91B1; // COMPLETION_STATUS_KHR
type Variant = (Key, bool);
type SpecId = (ProgramId, bool);

#[derive(Default)]
pub(super) struct Ahead {
    /// Whether the context compiles in parallel; `None` until the first frame asks.
    parallel: Option<bool>,
    /// The state being built: its number, programs still to submit, programs compiling.
    building: Option<(u64, Vec<Variant>, Vec<(Variant, gl::Program)>)>,
    spec: Spec,
}

#[derive(Default)]
struct Spec {
    frames: u32,
    /// Per wanted program: last frame it was wanted, frames in a row, its key.
    seen: HashMap<SpecId, (u32, u32, Key)>,
    pending: Option<(SpecId, Key, gl::Program, std::time::Instant)>,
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
    pub(super) fn spec_on(&self, w: &World3D) -> bool {
        w.specialized_shaders && self.parallel == Some(true) && self.spec.frames > Spec::AFTER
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
            if let Some((_, _, pending)) = self.building {
                for (_, p) in pending {
                    g.delete_program(p)
                }
            }
            if let Some((_, _, p, _)) = self.spec.pending {
                g.delete_program(p)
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

impl Renderer {
    /// Once per frame, after warm-up and before the frame: advances the prepared states and the
    /// specialised programs.
    pub(super) fn advance_ahead(&mut self, w: &World3D) {
        let g = &self.ctx;
        let r = &mut self.res;
        let parallel = *r.ahead.parallel.get_or_insert_with(|| parallel(g));
        // Without parallel compiles a prepared state is ready at once (nothing is built ahead).
        w.prepares_states.set(Some(parallel));
        r.ahead.spec.frames = r.ahead.spec.frames.saturating_add(1);
        if !parallel || w.warming_shaders() {
            return;
        }
        unsafe {
            prepare(g, r, w, self.epoch);
            specialise(g, r, w);
        }
    }
}

unsafe fn prepare(g: &Context, r: &mut Resources, w: &World3D, epoch: u32) {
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
            let total = todo.len();
            todo.retain(|(k, probe)| !(if *probe { &r.probe_programs } else { &r.programs }).contains_key(&ProgramId::from(*k)));
            log!("Add3D World3D GL: state {} lists {} programs, {} to build ({:.2} ms)", p.id, total, todo.len(), started.elapsed().as_secs_f32() * 1000.);
            p.key = Some(key);
            p.stage = PreparedStage::Building;
            r.ahead.building = Some((p.id, todo, Vec::new()));
        }
        let Some((id, mut todo, mut pending)) = r.ahead.building.take() else { return };
        let mut failed = None;
        if !todo.is_empty() {
            while let Some(v) = todo.pop() {
                match submit_program(g, v.0, v.1) {
                    Ok(p) => pending.push((v, p)),
                    Err(e) => { failed = Some(e); break }
                }
            }
            g.flush();
        } else {
            let mut i = 0;
            let mut budget = 4;
            while i < pending.len() && budget > 0 {
                if g.get_program_parameter_i32(pending[i].1, COMPLETE) == 0 {
                    i += 1;
                    continue;
                }
                let (v, p) = pending.swap_remove(i);
                if let Err(e) = keep(g, r, v, p) {
                    failed = Some(e);
                    break;
                }
                budget -= 1;
            }
        }
        let mut list = w.prepared.borrow_mut();
        let entry = list.iter_mut().find(|p| p.id == id);
        if let Some(e) = failed {
            fail!("Add3D World3D: a prepared state could not be built: {e}");
            for (_, p) in pending {
                g.delete_program(p)
            }
            if let Some(p) = entry {
                p.stage = PreparedStage::Late;
            }
            return;
        }
        if todo.is_empty() && pending.is_empty() {
            if let Some(p) = entry.filter(|p| p.stage == PreparedStage::Building) {
                log!("Add3D World3D GL: state {id} ready in {:.0} ms", p.asked.elapsed().as_secs_f32() * 1000.);
                p.stage = PreparedStage::Ready;
            }
            return;
        }
        r.ahead.building = Some((id, todo, pending));
    }
}

unsafe fn specialise(g: &Context, r: &mut Resources, w: &World3D) {
    unsafe {
        if !r.ahead.spec_on(w) {
            return;
        }
        let s = &mut r.ahead.spec;
        if let Some((sid, key, p, started)) = s.pending.take() {
            if g.get_program_parameter_i32(p, COMPLETE) == 0 {
                s.pending = Some((sid, key, p, started));
                return;
            }
            let ms = started.elapsed().as_secs_f32() * 1000.;
            let made = s.made + 1;
            match keep(g, r, (key, sid.1), p) {
                Ok(()) => {
                    r.ahead.spec.made = made;
                    log!("Add3D specialised program {made} ready in {ms:.0} ms (frame {})", r.ahead.spec.frames);
                }
                Err(e) => {
                    fail!("Add3D specialised program failed, the general one stays: {e}");
                    r.ahead.spec.failed.insert(sid);
                }
            }
            return;
        }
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
                match submit_program(g, key, sid.1) {
                    Ok(p) => {
                        g.flush();
                        s.pending = Some((sid, key, p, std::time::Instant::now()));
                    }
                    Err(e) => {
                        fail!("Add3D specialised program failed, the general one stays: {e}");
                        s.failed.insert(sid);
                    }
                }
            }
        }
        if s.seen.len() > 512 {
            s.seen.retain(|_, (f, _, _)| *f + 600 > last);
        }
    }
}
