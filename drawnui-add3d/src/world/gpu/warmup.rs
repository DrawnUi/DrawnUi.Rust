//! Incremental preparation on the same GL context and caches used by frame().
use super::*;
type Variant = (Key, bool);
const COMPLETE: u32 = 0x91B1; // COMPLETION_STATUS_KHR

pub(super) struct Queue {
    todo: Vec<Variant>,
    pending: Vec<(Variant, gl::Program)>,
    progress: ShaderWarmup,
}

pub(super) fn variants(w: &World3D) -> Vec<Variant> {
    let mut all = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |k: Key, probe: bool| {
        if seen.insert((ProgramId::from(k), probe)) {
            all.push((k, probe))
        }
    };
    for (m, casts_shadow, skin) in material_uses(w) {
        let key = skinned(material_key(w, m, false), skin);
        // The view's own shadow filter, then the 4 and 9 taps ahead.
        let keys = std::iter::once(key).chain(super::shadow_grids_ahead(w, key.1).map(|fs| (key.0, fs)));
        for key in keys {
            add(key, false);
            if w.active_probe().is_some()
                && m.probe_strength > 0.
                && m.shading == Shading::MetallicRoughness
            {
                add(key, true)
            }
        }
        // Contact shading draws the same surfaces in `ambient.rs`: a sky without depth is not one.
        if casts_shadow || (w.active_ambient().is_some() && m.blend == Blend::Opaque && m.depth_test && m.depth_write) {
            add(skinned(material_key(w, m, true), skin), false)
        }
    }
    // As `ssr::active`: only with a surface that receives reflections.
    if w.feature_enabled(WorldFeatures3D::SSR)
        && w.screen_reflections.is_some()
        && w.camera.ortho_height.is_none()
        && material_uses(w).any(|(m, ..)| ssr::receiver(m))
    {
        add(ssr::MASK, false);
        add(ssr::key(w), false);
        if material_uses(w).any(|(.., skin)| skin) {
            add(skinned(ssr::MASK, true), false);
        }
        if material_uses(w).any(|(m, _, skin)| skin && ssr::receiver(m)) {
            add(skinned(ssr::key(w), true), false);
        }
    }
    if w.active_ambient().is_some() {
        add(ambient::shade(), false);
        add(ambient::BLUR, false);
    }
    if w.blurs_camera() {
        add(MOTION, false)
    }
    if w.shutter > 0. && w.has_object_motion() {
        add(object_motion::KEY, false);
        if material_uses(w).any(|(.., skin)| skin) {
            add(skinned(object_motion::KEY, true), false);
        }
    }
    if w.volume_settings().is_some() {
        add(super::ray_key(w), false)
    }
    // With smaa_auto the device decides at the first frame whether SMAA runs: make it ready.
    if (w.smaa || w.smaa_auto) && w.feature_enabled(WorldFeatures3D::SMAA) {
        for key in smaa::STAGES { add(key, false) }
        add(smaa::EDGE_DEPTH, false)
    }
    if w.volume_settings().is_some() || w.enabled_post().is_some() || w.active_hdr() {
        add(finish::key(w), false)
    }
    if w.sharpening().is_some() {
        add(finish::SHARPEN, false)
    }
    all
}

/// The specialised programs (`World3D::specialized_shaders`) of every material as the world is now,
/// in view or not: made behind the loading screen where a program made later would hold a frame.
fn specialised_variants(w: &World3D) -> Vec<Variant> {
    let mut seen = std::collections::HashSet::new();
    let mut draws = Vec::new();
    for (index, node) in w.nodes.iter().enumerate().filter(|(_, n)| w.feature_enabled(n.effect)) {
        for (mesh, mat) in node.geometry.into_iter().chain(node.distant.as_ref().map(|l| l.geometry)).chain(node.planar) {
            let skin = w.is_skinned(node, (mesh, mat)) as u32;
            if seen.insert((mat, skin)) {
                draws.push(Draw { node: NodeId(index), mesh, mat, instance: [0.; 24], distance: 0., opacity: 255, lights: 0, skin, near: 0 });
            }
        }
    }
    let mut all = Vec::new();
    let listed = batches_at(w, &draws, w.camera.view_projection(1.), Mat4::IDENTITY, false, None, &mut Stats::default(), |b, _| {
        if let Some(fs) = specialised(b.key.1, b.values) {
            let m = &w.materials[b.mat.0];
            let probe = w.active_probe().is_some() && m.probe_strength > 0. && m.shading == Shading::MetallicRoughness;
            let v = ((b.key.0, fs), probe);
            if !all.iter().any(|(k, p): &Variant| *p == probe && ProgramId::from(*k) == ProgramId::from(v.0)) {
                all.push(v);
            }
        }
        Ok(())
    });
    // The frame reports what is wrong with a material; here it only stays general.
    if listed.is_err() { Vec::new() } else { all }
}

impl Queue {
    pub(super) unsafe fn discard(self, g: &Context) {
        for (_, p) in self.pending {
            unsafe { g.delete_program(p) }
        }
    }
}
impl Renderer {
    pub(super) fn cancel_queue(&mut self) {
        if let Some(q) = self.res.warm.take() {
            unsafe { q.discard(&self.ctx) }
        }
    }
    pub(super) fn poll_queue(&mut self, w: &World3D) -> Result<ShaderWarmup, String> {
        // The texts the warm-up builds depend on it (the shadow filter): chosen before listing.
        let mode = self.ahead_mode();
        let g = &self.ctx;
        let r = &mut self.res;
        let mut q = r.warm.take().unwrap_or_else(|| {
            let mut todo = variants(w);
            if w.specialized_shaders && mode == ahead::Mode::Sync {
                todo.extend(specialised_variants(w));
            }
            let total = todo.len();
            todo.retain(|(k, probe)| {
                let cache = if *probe {
                    &r.probe_programs
                } else {
                    &r.programs
                };
                !cache.contains_key(&ProgramId::from(*k)) && !w.refused.has(*k, *probe)
            });
            let parallel = g.supported_extensions().iter().any(|s| {
                matches!(
                    s.as_str(),
                    "GL_KHR_parallel_shader_compile"
                        | "KHR_parallel_shader_compile"
                        | "GL_ARB_parallel_shader_compile"
                )
            });
            Queue {
                progress: ShaderWarmup {
                    total,
                    ready: total - todo.len(),
                    parallel,
                    complete: false,
                },
                todo,
                pending: vec![],
            }
        });
        // SAFETY: only called on owning GL thread while renderer context is current.
        unsafe {
            let mut i = 0;
            let mut budget = 4;
            while i < q.pending.len() && budget > 0 {
                if q.progress.parallel
                    && g.get_program_parameter_i32(q.pending[i].1, COMPLETE) == 0
                {
                    i += 1;
                    continue;
                }
                let ((key, probe), p) = q.pending.swap_remove(i);
                let cache = if probe {
                    &mut r.probe_programs
                } else {
                    &mut r.programs
                };
                match finish_program(g, p, key, probe) {
                    Ok(program) => {
                        cache.insert(key.into(), program);
                        q.progress.ready += 1;
                    }
                    Err(e) if g.get_error() == super::CONTEXT_LOST => {
                        q.discard(g);
                        return Err(e);
                    }
                    // What it belongs to is left out of the picture; the others go on.
                    Err(e) => {
                        let _ = w.refused.add(key, probe, &e);
                        q.progress.ready += 1;
                    }
                }
                budget -= 1;
            }
            let mut submitted = false;
            let at_once = if q.progress.parallel { r.ahead.at_once() } else { 1 };
            while q.pending.len() < at_once {
                let Some((k, probe)) = q.todo.pop() else { break };
                match submit_program(g, k, probe) {
                    Ok(p) => q.pending.push(((k, probe), p)),
                    Err(e) => {
                        q.discard(g);
                        return Err(e);
                    }
                }
                submitted = true;
            }
            if submitted && q.progress.parallel {
                g.flush();
            }
        }
        let mut status = q.progress;
        status.complete = status.ready == status.total;
        if !status.complete {
            r.warm = Some(q)
        }
        Ok(status)
    }

    pub(super) fn advance_warmup(&mut self, w: &World3D) -> bool {
        let mut status = w.warmup.borrow_mut();
        if !matches!(&*status,Some(Ok(s)) if !s.complete) {
            self.cancel_queue();
            return !matches!(&*status, Some(Err(_)));
        }
        let next = self.poll_queue(w);
        if let Err(e) = &next { fail!("Add3D World3D: a shader could not be built, the view stays empty: {e}"); }
        let done = matches!(next,Ok(s) if s.complete);
        *status = Some(next);
        done
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equivalent_sources_reuse_programs_across_allocations() {
        let copy:&'static str=Box::leak(FS.to_owned().into_boxed_str());
        assert_ne!(copy.as_ptr(),FS.as_ptr());
        let keys=std::collections::HashSet::from([ProgramId::from((VS,FS))]);
        assert!(keys.contains(&ProgramId::from((VS,copy))));
        assert!(!keys.contains(&ProgramId::from((VS,DEPTH))));
    }
    #[test]
    fn specialised_programs_of_every_material_are_listed_once() {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 120.));
        let mesh = w.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let plain = w.material(Material3D { shading: Shading::MetallicRoughness, ..Default::default() });
        let same = w.material(Material3D { shading: Shading::MetallicRoughness, ..Default::default() });
        // Behind the camera, and one only as a far version.
        w.add(None, mesh, plain, Mat4::from_translation(Vec3::Z * 500.));
        let node = w.add(None, mesh, same, Mat4::IDENTITY);
        assert_eq!(specialised_variants(&w).len(), 1);
        let coated = w.material(Material3D { shading: Shading::MetallicRoughness, ..Default::default() });
        w.material_mut(coated).set_clearcoat(Some((0.8, 0.15)));
        w.node(node).set_distant_lod(5., 6., mesh, coated);
        assert_eq!(specialised_variants(&w).len(), 2);
    }
    #[test]
    fn a_sky_without_depth_gets_no_depth_program() {
        const SKY: &str = "void main(){}";
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 120.));
        w.ambient_occlusion = Some(Default::default());
        let mesh = w.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let sky = w.material(Material3D { vertex: Some(SKY), depth_write: false, ..Default::default() });
        let node = w.add(None, mesh, sky, Mat4::IDENTITY);
        w.node(node).casts_shadow = false;
        let depth = |w: &World3D| variants(w).iter().any(|(k, _)| *k == (SKY, DEPTH));
        assert!(!depth(&w));
        w.material_mut(sky).depth_write = true;
        assert!(depth(&w));
    }
    #[test]
    fn deduplicates_and_includes_optional_passes() {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 120.));
        w.shutter = 0.;
        assert!(variants(&w).iter().all(|(k, _)| smaa::STAGES.contains(k) || *k == smaa::EDGE_DEPTH) && !variants(&w).is_empty());
        w.smaa_auto = false;
        assert!(variants(&w).is_empty());
        let mat = w.material(Material3D::default());
        w.add(None, MeshId(0), mat, Mat4::IDENTITY);
        w.add(None, MeshId(0), mat, Mat4::IDENTITY);
        assert_eq!(variants(&w).len(), 1);
        w.shutter = 0.012;
        w.screen_reflections = Some(Default::default());
        w.post_processing = Some(Default::default());
        // SSR needs an actual receiver before either program belongs in warm-up.
        assert_eq!(variants(&w).len(), 3);
        w.material_mut(mat).screen_reflection = 0.8;
        assert_eq!(variants(&w).len(), 5);
    }
    #[test]
    fn worlds_with_shadows_build_the_4_and_9_tap_filters_ahead() {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 120.));
        w.shutter = 0.;
        let mat = w.material(Material3D::default());
        w.add(None, MeshId(0), mat, Mat4::IDENTITY);
        w.shadow = Some(crate::world::ShadowMap3D { resolution: 1024, span: 20., center: glam::Vec3::ZERO, bias: 0.001, normal_bias: 0.02 });
        let fs: Vec<&str> = variants(&w).iter().filter(|(_, probe)| !probe).map(|(k, _)| k.1).filter(|fs| fs.contains("WORLD_SHADOW_GRID")).collect();
        // The default (2 x 2) is one of the two ahead: two programs, 2 x 2 and 3 x 3.
        assert!(fs.iter().any(|t| t.contains("#define WORLD_SHADOW_GRID_3\n")), "9 taps ahead");
        assert_eq!(fs.len(), 2, "the default once");
    }
}
