use super::*;
pub(super) static FINISH: Key = (include_str!("motion.vert"), include_str!("finish.frag"));
#[derive(Default)]
pub(super) struct Finish {
    pub(super) fog: Option<volume_pass::FogTarget>,
    full: Option<Post>,
    low: Option<Post>,
}
impl Finish {
    pub(super) unsafe fn prepare(&mut self, g: &Context, x: i32, y: i32, bloom: bool) -> Result<(), String> {
        unsafe {
            if self.full.is_none() {
                self.full = Some(surface(g, x, y)?);
            }
            if bloom && self.low.is_none() {
                self.low = Some(surface(g, (x + 3) / 4, (y + 3) / 4)?);
            }
        }
        Ok(())
    }

    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            if let Some(fog) = self.fog {
                fog.free(g);
            }
            for t in [self.full, self.low].into_iter().flatten() {
                g.delete_texture(t.texture);
                g.delete_framebuffer(t.fbo);
                g.delete_vertex_array(t.vao);
            }
        }
    }
}
pub(super) unsafe fn surface(g: &Context, x: i32, y: i32) -> Result<Post, String> {
    unsafe {
        let texture = texture(g, x, y, gl::RGBA8, false, None)?;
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
        let vao = complete(g)
            .and_then(|_| g.create_vertex_array())
            .inspect_err(|_| {
                g.delete_framebuffer(fbo);
                g.delete_texture(texture);
            })?;
        Ok(Post { texture, fbo, vao })
    }
}
impl Resources {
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
            let effect = w.post_processing.and_then(PostProcessing3D::active);
            if volume.is_none() && effect.is_none() {
                std::mem::take(&mut target.finish).free(g);
                return Ok(input);
            };
            let (x, y, _) = target.size;
            let fx = effect.unwrap_or_default();
            let depth = if fx.blur_pixels > 0. || volume.is_some() {
                if target.scene_copy.is_none() {
                    target.scene_copy = Some(ssr::SceneCopy::new(g, x, y)?);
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
            let p = match self.programs.entry(FINISH.into()) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, FINISH)?),
            };
            let t = &mut target.finish;
            let small = ((x + 3) / 4, (y + 3) / 4);
            g.disable(gl::DEPTH_TEST);
            g.disable(gl::CULL_FACE);
            g.disable(gl::BLEND);
            g.use_program(Some(p.0));
            let cam = &w.camera;
            uniform(
                g,
                p,
                "pixel",
                &Uniform::Vec2([1. / x as f32, 1. / y as f32]),
            );
            uniform(
                g,
                p,
                "focus",
                &Uniform::Vec2([fx.focus_distance, fx.focus_range]),
            );
            uniform(
                g,
                p,
                "clip",
                &Uniform::Vec3(Vec3::new(
                    cam.near,
                    cam.far,
                    if cam.ortho_height.is_some() { 1. } else { 0. },
                )),
            );
            uniform(
                g,
                p,
                "grade",
                &Uniform::Vec3(Vec3::new(fx.exposure, fx.contrast, fx.saturation)),
            );
            uniform(g, p, "balance", &Uniform::Vec3(fx.balance));
            uniform(
                g,
                p,
                "lens",
                &Uniform::Vec3(Vec3::new(fx.bloom, fx.threshold, fx.blur_pixels)),
            );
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
            if fx.bloom > 0. {
                let low = t.low.as_ref().unwrap();
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(low.fbo));
                g.viewport(0, 0, small.0, small.1);
                g.bind_vertex_array(Some(low.vao));
                uniform(g, p, "stage", &Uniform::Int(1));
                g.draw_arrays(gl::TRIANGLES, 0, 3);
                s.batches += 1;
                g.bind_texture(gl::TEXTURE_2D, Some(low.texture));
            }
            let full = t.full.as_ref().unwrap();
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(full.fbo));
            g.viewport(0, 0, x, y);
            g.bind_vertex_array(Some(full.vao));
            uniform(g, p, "stage", &Uniform::Int(0));
            g.draw_arrays(gl::TRIANGLES, 0, 3);
            s.batches += 1;
            g.active_texture(gl::TEXTURE0);
            Ok((full.texture, full.fbo))
        }
    }
}
