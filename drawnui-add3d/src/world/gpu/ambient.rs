//! The half-size depth, the occlusion worked out from it (`shaders/post_ao_fs.glsl`, as the model
//! viewer has it) and its blur.
use super::*;

pub(crate) static BLUR: Key = (include_str!("../motion.vert"), include_str!("../ambient_blur.frag"));

/// The model viewer's occlusion, reading a depth buffer instead of depth packed in colors, and
/// writing the distance along the view in 8-bit channels.
pub(crate) fn shade() -> Key {
    static TEXT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let mut t = include_str!("../../../shaders/post_ao_fs.glsl").replace("\r\n", "\n");
        for (old, new) in [
            ("#version 300 es\nprecision highp float;\nin vec2 v_uv;\n", "#version 330 core\nin vec2 uv;\nuniform vec3 u_camera;\n//!include world/ambient.sksl\n"),
            ("uniform int u_ba;\n", ""),
            ("    vec4 t = texelFetch(u_depth, clamp(ivec2(px), ivec2(0), dui_size - 1), 0);\n    vec2 far = u_ba != 0 ? t.ba : t.rg;\n    return 1.0 - far.x * (1.0 + far.y / 256.0);\n",
                "    return texelFetch(u_depth, clamp(ivec2(px), ivec2(0), dui_size - 1), 0).r;\n"),
            // Whole pixels: a depth taken half a pixel aside makes steps on ground seen at a low angle.
            ("vec2 d = spin * spiral[i] * reach;", "vec2 d = floor(spin * spiral[i] * reach + 0.5);"),
            // Far away the radius covers a pixel or two and steps of the depth pass for creases.
            ("1.0 - u_intensity * sum", "1.0 - smoothstep(2.0, 6.0, reach.y) * u_intensity * sum"),
            ("vec4(1.0, 0.0, 0.0, 1.0)", "vec4(0.0)"),
            ("distance(c, hn.xyz / hn.w), 1.0, 1.0)", "worldAmbientPack(worldAmbientEye(z, u_camera), u_camera), 1.0)"),
        ] {
            assert!(t.contains(old), "post_ao_fs.glsl changed: {old}");
            t = t.replacen(old, new, 1);
        }
        t.replace("v_uv", "uv")
    });
    (include_str!("../motion.vert"), &TEXT)
}

/// Near, far and whether the camera is straight-on, as `ambient.sksl` reads them.
pub(crate) fn camera(w: &World3D) -> Vec3 {
    let c = w.render_camera();
    Vec3::new(c.near, c.far, c.ortho_height.is_some() as u8 as f32)
}

#[cfg(not(world_metal))]
pub(super) struct Buffers {
    /// The depth, and the color the blur's first pass goes to.
    depth: ssr::SceneCopy,
    shade: Post,
    size: (i32, i32),
}

#[cfg(not(world_metal))]
impl Buffers {
    pub(super) unsafe fn new(g: &Context, x: i32, y: i32) -> Result<Self, String> {
        let size = ((x + 1) / 2, (y + 1) / 2);
        unsafe {
            let depth = ssr::SceneCopy::new(g, size.0, size.1, gl::RGBA8)?;
            match finish::surface(g, size.0, size.1) {
                Ok(shade) => Ok(Self { depth, shade, size }),
                Err(e) => {
                    depth.free(g);
                    Err(e)
                }
            }
        }
    }

    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            self.depth.free(g);
            g.delete_texture(self.shade.texture);
            g.delete_framebuffer(self.shade.fbo);
            g.delete_vertex_array(self.shade.vao);
        }
    }
}

#[cfg(not(world_metal))]
impl Resources {
    /// Works out the shade of the opaque `draws` and leaves it on unit 13 for the main pass.
    pub(super) unsafe fn draw_ambient(&mut self, g: &Context, w: &World3D, draws: &[Draw], vp: Mat4, a: AmbientOcclusion3D, s: &mut Stats) -> Result<(), String> {
        let t = self.target.as_ref().unwrap();
        let (x, y, _) = t.size;
        let b = t.ambient.as_ref().unwrap();
        let (depth, depth_fb, half_fb, half, fb, vao, size) = (b.depth.depth, b.depth.fb, b.depth.fb, b.depth.color, b.shade.fbo, b.shade.vao, b.size);
        let shade_map = b.shade.texture;
        unsafe {
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(depth_fb));
            g.viewport(0, 0, size.0, size.1);
            g.color_mask(false, false, false, false);
            g.depth_mask(true);
            g.clear(gl::DEPTH_BUFFER_BIT);
            // Sky domes and overlays that leave no depth in the frame leave none here.
            let solid: Vec<Draw> = draws.iter().filter(|d| {
                let m = &w.materials[d.mat.0];
                d.opacity == 255 && m.blend == Blend::Opaque && m.depth_test && m.depth_write
            }).copied().collect();
            let before = s.shadow_batches;
            self.prepass = true;
            let drawn = self.pass(g, w, &solid, vp, Mat4::IDENTITY, true, None, s);
            self.prepass = false;
            s.ssr_batches += s.shadow_batches - before + 3;
            s.shadow_batches = before;
            g.color_mask(true, true, true, true);
            drawn?;
            g.disable(gl::DEPTH_TEST);
            g.disable(gl::CULL_FACE);
            g.disable(gl::BLEND);
            g.depth_mask(false);
            g.bind_vertex_array(Some(vao));
            g.active_texture(gl::TEXTURE0);
            let camera = camera(w);
            for (key, from, into, dir) in [
                (shade(), depth, fb, [0., 0.]),
                (BLUR, shade_map, half_fb, [1., 0.]),
                (BLUR, half, fb, [0., 1.]),
            ] {
                let p = match self.programs.entry(key.into()) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, key)?),
                };
                g.use_program(Some(p.0));
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(into));
                g.bind_texture(gl::TEXTURE_2D, Some(from));
                for (k, v) in [
                    ("u_depth", Uniform::Int(0)),
                    ("u_ao", Uniform::Int(0)),
                    ("u_inverse", Uniform::Matrix(vp.inverse())),
                    ("u_radius", Uniform::Float(a.radius)),
                    ("u_intensity", Uniform::Float(a.intensity)),
                    ("u_apart", Uniform::Float(a.radius * 0.5)),
                    ("u_dir", Uniform::Vec2(dir)),
                    ("u_camera", Uniform::Vec3(camera)),
                ] {
                    uniform(g, p, k, &v);
                }
                g.draw_arrays(gl::TRIANGLES, 0, 3);
            }
            g.bind_texture(gl::TEXTURE_2D, None);
            g.active_texture(gl::TEXTURE13);
            g.bind_texture(gl::TEXTURE_2D, Some(shade_map));
            g.depth_mask(true);
        }
        self.ambient = Some((camera(w).extend(a.radius * 0.5), [size.0 as f32 / x as f32, size.1 as f32 / y as f32]));
        Ok(())
    }
}
