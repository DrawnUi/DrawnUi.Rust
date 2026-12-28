use super::*;
pub(crate) static FINISH: Key = (include_str!("motion.vert"), include_str!("finish.frag"));
/// `FINISH`, with the color look of a world that has one.
pub(crate) fn key(w: &World3D) -> Key {
    (FINISH.0, variant(FINISH.1, 2, looks(w) | if w.active_hdr() { HDR } else { 0 }))
}
/// The last pass, only with `World3D::sharpen`.
pub(crate) static SHARPEN: Key = (include_str!("motion.vert"), include_str!("sharpen.frag"));
/// What `SHARPEN` reads besides its two images.
pub(crate) fn sharpen_uniforms(w: &World3D, x: i32, y: i32, mut set: impl FnMut(&'static str, Uniform)) {
    uniforms(w, x, y, w.finishing().unwrap_or_default(), &mut set);
    set("sharpen", Uniform::Float(w.sharpening().unwrap_or(0.)));
}

#[cfg(not(world_metal))]
#[derive(Default)]
pub(super) struct Finish {
    pub(super) fog: Option<volume_pass::FogTarget>,
    full: Option<Post>,
    low: Option<Post>,
    /// Where an HDR frame's bloom blurs along the rows.
    rows: Option<Post>,
}
#[cfg(not(world_metal))]
impl Finish {
    pub(super) unsafe fn prepare(&mut self, g: &Context, x: i32, y: i32, bloom: bool, hdr: bool, format: u32) -> Result<(), String> {
        unsafe {
            if self.full.is_none() {
                self.full = Some(surface(g, x, y)?);
            }
            let small = |slot: &mut Option<Post>| -> Result<(), String> {
                if slot.is_none() {
                    *slot = Some(surface_of(g, (x + 3) / 4, (y + 3) / 4, format)?);
                }
                Ok(())
            };
            if bloom {
                small(&mut self.low)?;
            }
            if bloom && hdr {
                small(&mut self.rows)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            if let Some(fog) = self.fog {
                fog.free(g);
            }
            for t in [self.full, self.low, self.rows].into_iter().flatten() {
                g.delete_texture(t.texture);
                g.delete_framebuffer(t.fbo);
                g.delete_vertex_array(t.vao);
            }
        }
    }
}
#[cfg(not(world_metal))]
pub(super) unsafe fn surface(g: &Context, x: i32, y: i32) -> Result<Post, String> {
    unsafe { surface_of(g, x, y, gl::RGBA8) }
}

#[cfg(not(world_metal))]
pub(super) unsafe fn surface_of(g: &Context, x: i32, y: i32, format: u32) -> Result<Post, String> {
    unsafe {
        let texture = texture(g, x, y, format, false, None)?;
        let fbo = g
            .create_framebuffer()
            .inspect_err(|_| g.delete_texture(texture))?;
        g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
        g.framebuffer_texture_2d(
            gl::FRAMEBUFFER,
            gl::COLOR_ATTACHMENT0,
            gl::TEXTURE_2D,
            Some(texture),
            0,
        );
        let vao = complete(g, (format, false, 1), (x, y))
            .and_then(|_| g.create_vertex_array())
            .inspect_err(|_| {
                g.delete_framebuffer(fbo);
                g.delete_texture(texture);
            })?;
        Ok(Post { texture, fbo, vao })
    }
}
#[cfg(not(world_metal))]
pub(super) unsafe fn free_surface(g: &Context, p: Post) {
    unsafe {
        g.delete_texture(p.texture);
        g.delete_framebuffer(p.fbo);
        g.delete_vertex_array(p.vao);
    }
}

#[cfg(not(world_metal))]
impl Resources {
    pub(super) unsafe fn sharpen_scene(&mut self, g: &Context, w: &World3D, input: (gl::Texture, gl::Framebuffer), s: &mut Stats) -> Result<(gl::Texture, gl::Framebuffer), String> {
        let target = self.target.as_ref().unwrap();
        let Some(into) = &target.sharpen else { return Ok(input) };
        let (x, y, _) = target.size;
        // The lens blur made the copy of the depth; without it nothing is read.
        let depth = target.scene_copy.as_ref().map_or(input.0, |c| c.depth);
        unsafe {
            let p = match self.programs.entry(SHARPEN.into()) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, SHARPEN)?),
            };
            g.disable(gl::DEPTH_TEST);
            g.disable(gl::CULL_FACE);
            g.disable(gl::BLEND);
            g.use_program(Some(p.0));
            sharpen_uniforms(w, x, y, |k, v| uniform(g, p, k, &v));
            for (unit, key, tex) in [(1, "imageDepth", depth), (0, "sourceTex", input.0)] {
                g.active_texture(gl::TEXTURE0 + unit);
                g.bind_texture(gl::TEXTURE_2D, Some(tex));
                uniform(g, p, key, &Uniform::Int(unit as i32));
            }
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(into.fbo));
            g.viewport(0, 0, x, y);
            g.bind_vertex_array(Some(into.vao));
            g.draw_arrays(gl::TRIANGLES, 0, 3);
        }
        s.batches += 1;
        Ok((into.texture, into.fbo))
    }

    pub(super) unsafe fn finish_scene(
        &mut self,
        g: &Context,
        w: &World3D,
        vp: Mat4,
        ssr_active: bool,
        input: (gl::Texture, gl::Framebuffer),
        s: &mut Stats,
    ) -> Result<(gl::Texture, gl::Framebuffer), String> {
        unsafe {
            let target = self.target.as_mut().unwrap();
            let volume = w.volume_settings();
            let effect = w.finishing();
            if volume.is_none() && effect.is_none() {
                std::mem::take(&mut target.finish).free(g);
                return Ok(input);
            };
            let (x, y, _) = target.size;
            let fx = effect.unwrap_or_default();
            let depth = if fx.blur_pixels > 0. || volume.is_some() {
                if target.scene_copy.is_none() {
                    target.scene_copy = Some(ssr::SceneCopy::new(g, x, y, target.format)?);
                }
                if !ssr_active {
                    let copy = target.scene_copy.as_ref().unwrap();
                    g.bind_framebuffer(
                        gl::READ_FRAMEBUFFER,
                        Some(target.ms.map_or(target.fbo, |m| m.0)),
                    );
                    g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(copy.fb));
                    g.blit_framebuffer(0, 0, x, y, 0, 0, x, y, gl::DEPTH_BUFFER_BIT, gl::NEAREST);
                }
                target.scene_copy.as_ref().unwrap().depth
            } else {
                input.0
            };
            if let Some(f) = volume {
                volume_pass::draw(g, &mut self.programs, target, w, depth, vp, f, s)?;
            } else if let Some(old) = target.finish.fog.take() {
                old.free(g);
            }
            let table = w.look_table().map(|id| self.maps[id.0]);
            let key = key(w);
            let p = match self.programs.entry(key.into()) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, key)?),
            };
            let t = &mut target.finish;
            let small = ((x + 3) / 4, (y + 3) / 4);
            g.disable(gl::DEPTH_TEST);
            g.disable(gl::CULL_FACE);
            g.disable(gl::BLEND);
            g.use_program(Some(p.0));
            uniforms(w, x, y, fx, |k, v| uniform(g, p, k, &v));
            let (fog_map, dimensions) = t.fog.as_ref().map_or((input.0, [0., 0.]), |v| {
                (v.surface.texture, [v.dims.0 as f32, v.dims.1 as f32])
            });
            uniform(g, p, "volumeSize", &Uniform::Vec2(dimensions));
            for (unit, key, tex) in [
                (3, "volumeMap", fog_map),
                (0, "imageColor", input.0),
                (1, "imageDepth", depth),
                (2, "imageBloom", input.0),
            ] {
                g.active_texture(gl::TEXTURE0 + unit);
                g.bind_texture(gl::TEXTURE_2D, Some(tex));
                uniform(g, p, key, &Uniform::Int(unit as i32));
            }
            if let Some(table) = table {
                g.active_texture(gl::TEXTURE12);
                g.bind_texture(gl::TEXTURE_2D, Some(table));
                uniform(g, p, "lookTable", &Uniform::Int(12));
                g.active_texture(gl::TEXTURE2);
            }
            if fx.bloom > 0. {
                for (k, v) in w.finish_look(false) { uniform(g, p, k, &v) }
                let low = t.low.as_ref().unwrap();
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(low.fbo));
                g.viewport(0, 0, small.0, small.1);
                g.bind_vertex_array(Some(low.vao));
                uniform(g, p, "stage", &Uniform::Int(1));
                g.draw_arrays(gl::TRIANGLES, 0, 3);
                s.batches += 1;
                g.bind_texture(gl::TEXTURE_2D, Some(low.texture));
                if let Some(rows) = t.rows.as_ref().filter(|_| w.active_hdr()) {
                    for (stage, from, into) in [(2, low, rows), (3, rows, low)] {
                        g.bind_texture(gl::TEXTURE_2D, Some(from.texture));
                        g.bind_framebuffer(gl::FRAMEBUFFER, Some(into.fbo));
                        uniform(g, p, "stage", &Uniform::Int(stage));
                        g.draw_arrays(gl::TRIANGLES, 0, 3);
                        s.batches += 1;
                    }
                    g.bind_texture(gl::TEXTURE_2D, Some(low.texture));
                }
            }
            let full = t.full.as_ref().unwrap();
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(full.fbo));
            g.viewport(0, 0, x, y);
            g.bind_vertex_array(Some(full.vao));
            uniform(g, p, "stage", &Uniform::Int(0));
            for (k, v) in w.finish_look(true) { uniform(g, p, k, &v) }
            g.draw_arrays(gl::TRIANGLES, 0, 3);
            s.batches += 1;
            g.active_texture(gl::TEXTURE0);
            Ok((full.texture, full.fbo))
        }
    }
}

pub(crate) fn uniforms(
    w: &World3D,
    x: i32,
    y: i32,
    fx: PostProcessing3D,
    mut set: impl FnMut(&'static str, Uniform),
) {
    let fx = w.finish_grade(fx);
    let cam = w.render_camera();
    set("pixel", Uniform::Vec2([1. / x as f32, 1. / y as f32]));
    set("focus", Uniform::Vec2([fx.focus_distance, fx.focus_range]));
    set(
        "clip",
        Uniform::Vec3(Vec3::new(
            cam.near,
            cam.far,
            if cam.ortho_height.is_some() { 1. } else { 0. },
        )),
    );
    set(
        "grade",
        Uniform::Vec3(Vec3::new(fx.exposure, fx.contrast, fx.saturation)),
    );
    set("balance", Uniform::Vec3(fx.balance));
    set(
        "lens",
        Uniform::Vec3(Vec3::new(fx.bloom, fx.threshold, fx.blur_pixels)),
    );
}
