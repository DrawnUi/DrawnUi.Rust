use super::*;
pub(crate) static RAY: Key = (
    include_str!("../motion.vert"),
    include_str!("../volume.frag"),
);
#[cfg(not(target_vendor = "apple"))]
pub(super) struct FogTarget {
    pub surface: Post,
    pub dims: (i32, i32),
    noise: gl::Texture,
}
pub(crate) fn noise_bytes() -> Vec<u8> {
    let mut pixels = vec![0u8; 128 * 128 * 4];
    let mut state = 203u32;
    for p in pixels.chunks_exact_mut(4) {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        p[0] = (state >> 24) as u8;
        p[3] = 255;
    }
    for y in 0..128 {
        for x in 0..128 {
            pixels[(y * 128 + x) * 4 + 1] = pixels[(((y + 17) % 128) * 128 + (x + 37) % 128) * 4];
        }
    }
    pixels
}
#[cfg(not(target_vendor = "apple"))]
impl FogTarget {
    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            g.delete_texture(self.noise);
            g.delete_framebuffer(self.surface.fbo);
            g.delete_texture(self.surface.texture);
            g.delete_vertex_array(self.surface.vao);
        }
    }
}
#[cfg(not(target_vendor = "apple"))]
pub(super) unsafe fn prepare(g: &Context, target: &mut Target, f: VolumetricFog3D) -> Result<(), String> {
    unsafe {
        let d = f.divisor as i32;
        let dims = ((target.size.0 + d - 1) / d, (target.size.1 + d - 1) / d);
        g.active_texture(gl::TEXTURE0);
        if target.finish.fog.as_ref().is_none_or(|v| v.dims != dims) {
            if let Some(old) = target.finish.fog.take() {
                old.free(g);
            }
            let noise = texture(g, 128, 128, gl::RGBA8, true, Some(&noise_bytes()))?;
            let surface =
                finish::surface(g, dims.0, dims.1).inspect_err(|_| g.delete_texture(noise))?;
            target.finish.fog = Some(FogTarget {
                surface,
                dims,
                noise,
            });
        }
        Ok(())
    }
}

#[cfg(not(target_vendor = "apple"))]
pub(super) unsafe fn draw(
    g: &Context,
    programs: &mut HashMap<ProgramId, Program>,
    target: &mut Target,
    w: &World3D,
    depth: gl::Texture,
    vp: Mat4,
    f: VolumetricFog3D,
    s: &mut Stats,
) -> Result<(), String> {
    unsafe {
        let p = match programs.entry(RAY.into()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, RAY)?),
        };
        let t = target.finish.fog.as_ref().unwrap();
        g.bind_framebuffer(gl::FRAMEBUFFER, Some(t.surface.fbo));
        g.viewport(0, 0, t.dims.0, t.dims.1);
        g.disable(gl::DEPTH_TEST);
        g.disable(gl::BLEND);
        g.disable(gl::CULL_FACE);
        g.bind_vertex_array(Some(t.surface.vao));
        g.use_program(Some(p.0));
        for (unit, name, tex) in [(0, "sceneDepth", depth), (1, "noiseField", t.noise)] {
            g.active_texture(gl::TEXTURE0 + unit);
            g.bind_texture(gl::TEXTURE_2D, Some(tex));
            uniform(g, p, name, &Uniform::Int(unit as i32));
        }
        uniforms(w, vp, f, |k, v| uniform(g, p, k, &v));
        g.draw_arrays(gl::TRIANGLES, 0, 3);
        s.batches += 1;
        Ok(())
    }
}
#[test]
fn noise_tiles_and_slices() {
    let b = noise_bytes();
    assert_eq!(b, noise_bytes());
    for y in 0..128 {
        for x in 0..128 {
            assert_eq!(
                b[4 * (128 * y + x) + 1],
                b[4 * (128 * ((y + 17) % 128) + (x + 37) % 128)]
            );
        }
    }
}

pub(crate) fn uniforms(
    w: &World3D,
    vp: Mat4,
    f: VolumetricFog3D,
    mut set: impl FnMut(&'static str, Uniform),
) {
    set("invVP", Uniform::Matrix(vp.inverse()));
    set("eye", Uniform::Vec3(w.camera.eye));
    set(
        "lightDir",
        Uniform::Vec3(w.sun_direction.normalize_or_zero()),
    );
    set("mistColor", Uniform::Vec3(f.color));
    set("sunTint", Uniform::Vec3(f.sun_color));
    set(
        "medium",
        Uniform::Vec4(Vec4::new(
            f.density,
            f.base_height,
            f.height_falloff,
            f.variation,
        )),
    );
    set(
        "flow",
        Uniform::Vec4((f.offset - f.wind * w.time).extend(1. / f.scale)),
    );
    set(
        "rayLimits",
        Uniform::Vec4(Vec4::new(f.start, f.distance, f.steps as f32, f.strength)),
    );
    set("scatterGain", Uniform::Float(f.light_scatter));
    set("lightCount", Uniform::Int(w.active_lights().count as i32));
    if f.light_scatter > 0. {
        w.active_lights().uniforms(|k, v| set(k, v));
    }
}
