//! Sparse, opaque-only GL capture. Never sample a texture while it is attached for drawing.
use super::*;
use std::rc::Rc;

pub(super) struct Capture {
    draws: Vec<Draw>,
    cube: gl::Texture,
    fbo: gl::Framebuffer,
    depth: gl::Renderbuffer,
    pub(super) ready: bool,
    identity: Rc<()>,
    size: i32,
    next: u8,
    last: Vec3,
}

impl Capture {
    /// Binds the probe cube on unit 9 (leaves unit 9 active). Other code can replace or free
    /// what unit 9 held since the capture (an environment cube upload, a deleted cube), so the
    /// receivers bind it themselves.
    pub(super) unsafe fn bind(&self, g: &Context) {
        unsafe {
            g.active_texture(gl::TEXTURE9);
            g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(self.cube));
        }
    }
    unsafe fn new(g: &Context, p: &ReflectionProbe) -> Result<Self, String> {
        unsafe {
            let size = p.size;
            let cube = g.create_texture()?;
            let fbo = g
                .create_framebuffer()
                .inspect_err(|_| g.delete_texture(cube))?;
            let depth = g.create_renderbuffer().inspect_err(|_| {
                g.delete_texture(cube);
                g.delete_framebuffer(fbo);
            })?;
            let cap = Self {
                draws: Vec::new(),
                cube,
                fbo,
                depth,
                ready: false,
                identity: p.identity.clone(),
                size,
                next: 0,
                last: p.center,
            };
            g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(cube));
            // Every mip level of every face from the start: sampled with LINEAR_MIPMAP_LINEAR, a
            // cube with level 0 alone is incomplete and reads as zero until its first mipmaps.
            let levels = 32 - (size.max(1) as u32).leading_zeros() as i32;
            for level in 0..levels {
                let side = (size >> level).max(1);
                for face in 0..6 {
                    g.tex_image_2d(
                        gl::TEXTURE_CUBE_MAP_POSITIVE_X + face,
                        level,
                        gl::RGBA8 as i32,
                        side,
                        side,
                        0,
                        gl::RGBA,
                        gl::UNSIGNED_BYTE,
                        Slice(None),
                    );
                }
            }
            g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, gl::TEXTURE_BASE_LEVEL, 0);
            g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, gl::TEXTURE_MAX_LEVEL, levels - 1);
            for axis in [gl::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_T, gl::TEXTURE_WRAP_R] {
                g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, axis, gl::CLAMP_TO_EDGE as i32);
            }
            g.tex_parameter_i32(
                gl::TEXTURE_CUBE_MAP,
                gl::TEXTURE_MAG_FILTER,
                gl::LINEAR as i32,
            );
            g.tex_parameter_i32(
                gl::TEXTURE_CUBE_MAP,
                gl::TEXTURE_MIN_FILTER,
                gl::LINEAR_MIPMAP_LINEAR as i32,
            );
            g.bind_texture(gl::TEXTURE_CUBE_MAP, None);
            g.bind_renderbuffer(gl::RENDERBUFFER, Some(depth));
            g.renderbuffer_storage(gl::RENDERBUFFER, gl::DEPTH_COMPONENT24, size, size);
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            g.framebuffer_renderbuffer(
                gl::FRAMEBUFFER,
                gl::DEPTH_ATTACHMENT,
                gl::RENDERBUFFER,
                Some(depth),
            );
            cap.attach(g, 0);
            // A cube face is a kind of its own.
            if let Err(e) = complete(g, (gl::TEXTURE_CUBE_MAP, true, 1), (size, size)) {
                cap.free(g);
                return Err(format!("reflection probe: {e}"));
            }
            Ok(cap)
        }
    }
    unsafe fn attach(&self, g: &Context, face: u8) {
        unsafe {
            g.framebuffer_texture_2d(
                gl::FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_CUBE_MAP_POSITIVE_X + face as u32,
                Some(self.cube),
                0,
            );
        }
    }
    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            g.delete_framebuffer(self.fbo);
            g.delete_renderbuffer(self.depth);
            g.delete_texture(self.cube);
        }
    }
}

impl Resources {
    /// The cubes of the skies the world shows now: new ones uploaded, the others freed.
    pub(super) unsafe fn upload_skies(&mut self, g: &Context, w: &World3D) -> Result<(), String> {
        let shown: Vec<_> = w.sky_slots().into_iter().flatten().flatten().collect();
        unsafe {
            self.skies.retain(|(id, t)| {
                let keep = shown.iter().any(|s| s.id == *id);
                if !keep {
                    g.delete_texture(*t);
                }
                keep
            });
            for sky in shown {
                if self.skies.iter().any(|t| t.0 == sky.id) {
                    continue;
                }
                let t = g.create_texture()?;
                g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(t));
                for (level, (side, _, px)) in sky.levels.iter().enumerate() {
                    let bytes = std::slice::from_raw_parts(px.as_ptr().cast::<u8>(), px.len() * 2);
                    for (face, data) in bytes.chunks_exact(bytes.len() / 6).enumerate() {
                        g.tex_image_2d(gl::TEXTURE_CUBE_MAP_POSITIVE_X + face as u32, level as i32, gl::RGBA16F as i32, *side as i32, *side as i32, 0, gl::RGBA, gl::HALF_FLOAT, Slice(Some(data)));
                    }
                }
                for k in [gl::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_T, gl::TEXTURE_WRAP_R] {
                    g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, k, gl::CLAMP_TO_EDGE as i32);
                }
                g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, gl::TEXTURE_MIN_FILTER, gl::LINEAR_MIPMAP_LINEAR as i32);
                g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
                g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, gl::TEXTURE_MAX_LEVEL, sky.levels.len() as i32 - 1);
                // Small levels read across the edges of a face; ES and WebGL2 always do.
                if !g.version().is_embedded {
                    g.enable(gl::TEXTURE_CUBE_MAP_SEAMLESS);
                }
                self.skies.push((sky.id, t));
            }
        }
        Ok(())
    }

    /// A 1 x 1 black cube, made once, for cube units with nothing else to sample. Leaves it bound
    /// on the active unit.
    pub(super) unsafe fn blank_cube(&mut self, g: &Context) -> Result<gl::Texture, String> {
        unsafe {
            if let Some(t) = self.blank_cube {
                return Ok(t);
            }
            let t = g.create_texture()?;
            g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(t));
            for face in 0..6 {
                g.tex_image_2d(gl::TEXTURE_CUBE_MAP_POSITIVE_X + face, 0, gl::RGBA8 as i32, 1, 1, 0, gl::RGBA, gl::UNSIGNED_BYTE, Slice(Some(&[0, 0, 0, 255])));
            }
            for k in [gl::TEXTURE_MIN_FILTER, gl::TEXTURE_MAG_FILTER] {
                g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, k, gl::NEAREST as i32);
            }
            self.blank_cube = Some(t);
            Ok(t)
        }
    }

    pub(super) unsafe fn capture_probe(
        &mut self,
        g: &Context,
        w: &World3D,
        light: Mat4,
        stats: &mut Stats,
    ) -> Result<(), String> {
        unsafe {
            let Some(p) = w
                .active_probe()
                .filter(|p| p.center.is_finite() && !p.roots.is_empty())
            else {
                if let Some(old) = self.capture.take() {
                    old.free(g);
                }
                return Ok(());
            };
            // No subjects: leave baked reflections active. Keep allocated storage for
            // re-entry, but invalidate old texels so nothing bleeds into later frames.
            if self.selection.objects.is_empty() {
                if let Some(cap) = self.capture.as_mut() {
                    cap.ready = false;
                }
                return Ok(());
            }
            g.active_texture(gl::TEXTURE9);
            g.bind_sampler(9, None);
            let blank = self.blank_cube(g)?;
            g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(blank));
            if self.capture.as_ref().is_some_and(|c| c.size != p.size) {
                self.capture.take().unwrap().free(g);
            }
            let mut cap = match self.capture.take() {
                Some(c) => c,
                None => Capture::new(g, p)?,
            };
            let fresh = !cap.ready
                || !Rc::ptr_eq(&cap.identity, &p.identity)
                || cap.last.distance_squared(p.center) > (p.radius * 0.5).powi(2);
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(cap.fbo));
            g.viewport(0, 0, p.size, p.size);
            g.clear_color(0., 0., 0., 0.);
            if fresh {
                cap.identity = p.identity.clone();
                cap.next = 0;
                for i in 0..6 {
                    cap.attach(g, i);
                    g.clear(gl::COLOR_BUFFER_BIT);
                }
            }
            cap.ready = true;
            cap.last = p.center;

            let mut measured = Stats::default();
            for _ in 0..p.budget {
                let face = cap.next;
                cap.next = (face + 1) % 6;
                cap.attach(g, face);
                g.depth_mask(true);
                g.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
                let camera = p.camera(face);
                let vp = camera.view_projection(1.);
                let frustum = planes(vp);
                let draws = &mut cap.draws;
                draws.clear();
                draws.extend(
                    self.selection
                        .objects
                        .iter()
                        .filter(|(_, center, r)| inside(&frustum, *center, *r))
                        .map(|(d, _, _)| *d),
                );
                if !draws.is_empty() {
                    self.capture_camera = Some(camera);
                    let result = self.pass(g, w, draws, vp, light, false, None, &mut measured);
                    self.capture_camera = None;
                    if let Err(err) = result {
                        cap.free(g);
                        return Err(err);
                    }
                }
                stats.probe_faces += 1;
            }
            stats.probe_batches += measured.batches;
            g.bind_framebuffer(gl::FRAMEBUFFER, None);
            g.active_texture(gl::TEXTURE9);
            g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(cap.cube));
            g.generate_mipmap(gl::TEXTURE_CUBE_MAP);
            self.capture = Some(cap);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_limits_and_face_conventions() {
        for (res, budget) in [(0, 2), (24, 1), (1024, 3), (16, 0), (64, 7)] {
            assert!(ReflectionProbe::new(Vec3::ZERO, 10., res, budget).is_err());
        }
        let p = ReflectionProbe::new(Vec3::ONE, 10., 64, 2).unwrap();
        for face in 0..6 {
            let c = p.camera(face);
            let vp = c.view_projection(1.);
            let point = vp.project_point3(c.target);
            assert!(point.truncate().length() < 1e-5);
            assert!(vp.project_point3(c.target + c.up * 0.5).y > 0.);
            assert_eq!(
                c.target - c.eye,
                [
                    Vec3::X,
                    Vec3::NEG_X,
                    Vec3::Y,
                    Vec3::NEG_Y,
                    Vec3::Z,
                    Vec3::NEG_Z
                ][face as usize]
            );
        }
    }

    fn candidates(w: &World3D, p: &ReflectionProbe) -> Vec<(Draw, Vec3, f32)> {
        let mut selection = Selection::default();
        selection.gather(
            w,
            p,
            w.camera.view_projection(1.),
            None,
            &mut Stats::default(),
            None,
        );
        selection.objects
    }

    #[test]
    fn probe_follows_selected_objects_behind_camera_and_respects_exclusion() {
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 50.));
        let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let mat = w.material(Material3D::default());
        let root = w.group(None, Mat4::from_translation(Vec3::Z * 4.));
        let child = w.add(Some(root), mesh, mat, Mat4::IDENTITY);
        let other = w.add(None, mesh, mat, Mat4::IDENTITY);
        let mut p = ReflectionProbe::new(Vec3::ZERO, 10., 64, 2).unwrap();
        assert!(candidates(&w, &p).is_empty());
        p.include(root);
        assert_eq!(candidates(&w, &p).len(), 1);
        w.node(root).local = Mat4::from_translation(Vec3::X * 3.);
        assert_eq!(candidates(&w, &p)[0].1, Vec3::X * 3.);
        p.exclude(child);
        assert!(candidates(&w, &p).is_empty());
        p.include(child);
        p.exclude(root);
        assert!(candidates(&w, &p).is_empty());
        p.include(other);
        w.node(other).visible = false;
        assert!(candidates(&w, &p).is_empty());
        w.node(other).visible = true;
        w.node(other).local = Mat4::from_translation(Vec3::X * 30.);
        assert!(candidates(&w, &p).is_empty());
    }
}
