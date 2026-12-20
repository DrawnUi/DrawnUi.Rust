//! Shared visibility, batches and motion uniforms feed Metal, Vulkan and GL.
//! GL calls run on DrawnUI paint thread while host context is current.
//! All handles are local to that context. Skia borrows resolved color until frame submission.
use super::*;
use drawnui::{
    Gpu,
    skia::{self, ISize},
};
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) use crate::render::metal::world::Renderer;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use drawnui::{GlTarget, skia::{ColorType, gpu::SurfaceOrigin}};
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use glow::{self as gl, Context, HasContext, PixelUnpackData::Slice};
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use std::collections::HashMap;

const VS: &str = include_str!("standard.vert");
const FS: &str = concat!("#version 330 core\n", include_str!("standard.frag"));
const DEPTH: &str = include_str!("shadow.frag");
pub(crate) type Key = (&'static str, &'static str);
// Shader sources are static. Avoid hashing several kilobytes on each instanced draw.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) struct ProgramId([usize; 4]);
impl From<Key> for ProgramId {
    fn from(k: Key) -> Self {
        Self([
            k.0.as_ptr() as usize,
            k.0.len(),
            k.1.as_ptr() as usize,
            k.1.len(),
        ])
    }
}
// Uniform state belongs to a linked program, unlike texture units and raster state.
// The cache dies with its GL program, including on context loss.
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
type Program = (gl::Program, HashMap<String, (gl::UniformLocation, Option<Uniform>)>);

#[cfg(any(test, not(any(target_os = "macos", target_os = "ios"))))]
fn same_uniform(old: &Uniform, new: &Uniform) -> bool {
    // Preserve signed zero and exact NaN payloads for custom shaders.
    match (old, new) {
        (Uniform::Int(a), Uniform::Int(b)) => a == b,
        (Uniform::Float(a), Uniform::Float(b)) => a.to_bits() == b.to_bits(),
        (Uniform::Vec2(a), Uniform::Vec2(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Uniform::Vec3(a), Uniform::Vec3(b)) => a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits),
        (Uniform::Vec4(a), Uniform::Vec4(b)) => a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits),
        (Uniform::Matrix(a), Uniform::Matrix(b)) => a.to_cols_array().map(f32::to_bits) == b.to_cols_array().map(f32::to_bits),
        _ => false,
    }
}
type Instance = [f32; 24];
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct Buffers {
    vao: gl::VertexArray,
    vbo: gl::Buffer,
    ibo: gl::Buffer,
    streams: HashMap<(MaterialId, bool), Stream>,
}
// Separate retained streams for each mesh/material/pass. Only changed spans travel to GL.
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct Stream {
    buffer: gl::Buffer,
    previous: Vec<Instance>,
    capacity: usize,
}
#[cfg(any(test, not(any(target_os = "macos", target_os = "ios"))))]
fn changed(old: &[Instance], new: &[Instance]) -> Range<usize> {
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let last = new.len().min(old.len());
    let mut end = new.len();
    while end <= last && end > first && new[end - 1] == old[end - 1] {
        end -= 1;
    }
    first..end
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Stream {
    unsafe fn sync(&mut self, g: &Context, data: &[Instance]) -> usize {
        unsafe {
            g.bind_buffer(gl::ARRAY_BUFFER, Some(self.buffer));
            if data.len() > self.capacity {
                self.capacity = data.len().next_power_of_two();
                g.buffer_data_size(
                    gl::ARRAY_BUFFER,
                    (self.capacity * 96)
                        .try_into()
                        .expect("instance buffer too large"),
                    gl::DYNAMIC_DRAW,
                );
                self.previous.clear();
            }
            let range = changed(&self.previous, data);
            if range.is_empty() {
                self.previous.truncate(data.len());
                return 0;
            }
            let upload = bytes(&data[range.clone()]);
            g.buffer_sub_data_u8_slice(gl::ARRAY_BUFFER, (range.start * 96) as i32, upload);
            self.previous.resize(data.len(), [0.; 24]);
            self.previous[range.clone()].copy_from_slice(&data[range]);
            upload.len()
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct Post {
    fbo: gl::Framebuffer,
    texture: gl::Texture,
    vao: gl::VertexArray,
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct Target {
    post: Option<Post>,
    fbo: gl::Framebuffer,
    color: gl::Texture,
    depth: gl::Renderbuffer,
    ms: Option<(gl::Framebuffer, gl::Renderbuffer)>,
    size: (i32, i32, i32),
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct Shadow {
    fbo: gl::Framebuffer,
    depth: gl::Texture,
    size: i32,
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[derive(Default)]
struct Resources {
    meshes: Vec<Buffers>,
    maps: Vec<gl::Texture>,
    cube: Option<(gl::Texture, u64)>,
    programs: HashMap<ProgramId, Program>,
    target: Option<Target>,
    mirror: Option<Target>,
    shadow: Option<Shadow>,
    previous: Option<(Mat4, Vec3, f32)>,
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(super) struct Renderer {
    ctx: Context,
    epoch: u32,
    handle: usize,
    res: Resources,
    failed: bool,
    check: bool,
    samples: i32,
}
#[cfg(windows)]
#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglGetCurrentContext() -> *mut std::ffi::c_void;
}
#[cfg(target_os = "emscripten")]
unsafe extern "C" {
    fn emscripten_webgl_get_current_context() -> usize;
    fn emscripten_webgl_get_proc_address(name: *const std::ffi::c_char) -> *const std::ffi::c_void;
}
#[cfg(target_os = "emscripten")]
fn current() -> usize {
    unsafe { emscripten_webgl_get_current_context() }
}
#[cfg(target_os = "android")]
#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetCurrentContext() -> *mut std::ffi::c_void;
}
#[cfg(target_os = "android")]
fn current() -> usize {
    unsafe { eglGetCurrentContext() as usize }
}
#[cfg(windows)]
fn current() -> usize {
    unsafe { wglGetCurrentContext() as usize }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
thread_local! {
    static RETIRED:RefCell<Vec<(usize,u32,Resources)>>=const{RefCell::new(Vec::new())};
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Drop for Renderer {
    fn drop(&mut self) {
        // Controls can be removed outside paint. Never issue GL calls on an unrelated context.
        let resources = std::mem::take(&mut self.res);
        if self.handle != 0 && self.handle == current() {
            unsafe { resources.free(&self.ctx) }
        } else {
            let _ = RETIRED.try_with(|q| q.borrow_mut().push((self.handle, self.epoch, resources)));
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Resources {
    unsafe fn free(self, g: &Context) {
        unsafe {
            if let Some(t) = self.mirror {
                t.free(g)
            }
            if let Some(t) = self.target {
                t.free(g)
            }
            if let Some(t) = self.shadow {
                t.free(g)
            }
            for m in self.meshes {
                g.delete_vertex_array(m.vao);
                g.delete_buffer(m.vbo);
                g.delete_buffer(m.ibo);
                for stream in m.streams.into_values() {
                    g.delete_buffer(stream.buffer)
                }
            }
            for t in self.maps {
                g.delete_texture(t)
            }
            if let Some((t, _)) = self.cube {
                g.delete_texture(t)
            }
            for (_, (p, _)) in self.programs {
                g.delete_program(p)
            }
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn uniform(g: &Context, p: &mut Program, k: &str, v: &Uniform) {
    unsafe {
        let Some((loc, last)) = p.1.get_mut(k) else { return };
        if last.as_ref().is_some_and(|old| same_uniform(old, v)) {
            return;
        }
        *last = Some(v.clone());
        let l = Some(&*loc);
        match v {
            Uniform::Int(x) => g.uniform_1_i32(l, *x),
            Uniform::Float(x) => g.uniform_1_f32(l, *x),
            Uniform::Vec2(x) => g.uniform_2_f32_slice(l, x),
            Uniform::Vec3(x) => g.uniform_3_f32_slice(l, &x.to_array()),
            Uniform::Vec4(x) => g.uniform_4_f32_slice(l, &x.to_array()),
            Uniform::Matrix(x) => g.uniform_matrix_4_f32_slice(l, false, &x.to_cols_array()),
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
unsafe fn program(g: &Context, key: Key) -> Result<Program, String> {
    unsafe {
        let p = g.create_program()?;
        for (stage, src) in [(gl::VERTEX_SHADER, key.0), (gl::FRAGMENT_SHADER, key.1)] {
            let s = g.create_shader(stage)?;
            #[cfg(any(target_os = "android", target_os = "emscripten"))]
            let web = src.replacen("#version 330 core", "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2DShadow;", 1);
            #[cfg(any(target_os = "android", target_os = "emscripten"))]
            let src = web.as_str();
            g.shader_source(s, src);
            g.compile_shader(s);
            if !g.get_shader_compile_status(s) {
                let e = g.get_shader_info_log(s);
                g.delete_shader(s);
                g.delete_program(p);
                return Err(e);
            }
            g.attach_shader(p, s);
            g.delete_shader(s);
        }
        g.link_program(p);
        if !g.get_program_link_status(p) {
            let e = g.get_program_info_log(p);
            g.delete_program(p);
            return Err(e);
        }
        let mut u = HashMap::new();
        for i in 0..g.get_active_uniforms(p) {
            if let Some(a) = g.get_active_uniform(p, i) {
                if let Some(l) = g.get_uniform_location(p, &a.name) {
                    u.insert(a.name, (l, None));
                }
            }
        }
        Ok((p, u))
    }
}
// Only used for packed arrays of numbers and repr(C) Vertex (28 f32, no padding).
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
unsafe fn bytes<T>(s: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(s.as_ptr().cast(), std::mem::size_of_val(s)) }
}
const _: () = assert!(size_of::<Vertex>() == 112);
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Buffers {
    unsafe fn new(g: &Context, m: &Geometry) -> Result<Self, String> {
        unsafe {
            let vao = g.create_vertex_array()?;
            g.bind_vertex_array(Some(vao));
            let vbo = g.create_buffer()?;
            g.bind_buffer(gl::ARRAY_BUFFER, Some(vbo));
            g.buffer_data_u8_slice(gl::ARRAY_BUFFER, bytes(&m.vertices), gl::DYNAMIC_DRAW);
            let mut offset = 0;
            for (index, n) in [3, 3, 2, 4, 4, 4, 4, 4].into_iter().enumerate() {
                g.enable_vertex_attrib_array(index as u32);
                g.vertex_attrib_pointer_f32(index as u32, n, gl::FLOAT, false, 112, offset);
                offset += n * 4;
            }
            let ibo = g.create_buffer()?;
            g.bind_buffer(gl::ELEMENT_ARRAY_BUFFER, Some(ibo));
            g.buffer_data_u8_slice(gl::ELEMENT_ARRAY_BUFFER, bytes(&m.indices), gl::STATIC_DRAW);

            for i in 0..6 {
                g.enable_vertex_attrib_array(8 + i);
                g.vertex_attrib_divisor(8 + i, 1);
            }
            m.dirty.set(None);
            Ok(Self {
                vao,
                vbo,
                ibo,
                streams: HashMap::new(),
            })
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
unsafe fn texture(
    g: &Context,
    w: i32,
    h: i32,
    internal: u32,
    repeat: bool,
    data: Option<&[u8]>,
) -> Result<gl::Texture, String> {
    unsafe {
        let t = g.create_texture()?;
        let ty = gl::TEXTURE_2D;
        g.bind_texture(ty, Some(t));
        let depth = internal == gl::DEPTH_COMPONENT24;
        g.tex_image_2d(
            ty,
            0,
            internal as i32,
            w,
            h,
            0,
            if depth { gl::DEPTH_COMPONENT } else { gl::RGBA },
            if depth {
                gl::UNSIGNED_INT
            } else {
                gl::UNSIGNED_BYTE
            },
            Slice(data),
        );
        let wrap = if repeat {
            gl::REPEAT
        } else {
            gl::CLAMP_TO_EDGE
        };
        for k in [gl::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_T] {
            g.tex_parameter_i32(ty, k, wrap as i32)
        }
        g.tex_parameter_i32(
            ty,
            gl::TEXTURE_MIN_FILTER,
            if data.is_some() {
                gl::LINEAR_MIPMAP_LINEAR
            } else {
                gl::LINEAR
            } as i32,
        );
        g.tex_parameter_i32(ty, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        if data.is_some() {
            g.generate_mipmap(ty);
            if g.supported_extensions()
                .contains("GL_EXT_texture_filter_anisotropic")
            {
                g.tex_parameter_f32(ty, 0x84fe, g.get_parameter_f32(0x84ff).min(8.));
            }
        }
        Ok(t)
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
unsafe fn complete(g: &Context) -> Result<(), String> {
    unsafe {
        let code = g.check_framebuffer_status(gl::FRAMEBUFFER);
        if code != gl::FRAMEBUFFER_COMPLETE {
            return Err(format!("incomplete framebuffer {code:x}"));
        }
        Ok(())
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Target {
    unsafe fn new(g: &Context, size: (i32, i32, i32)) -> Result<Self, String> {
        unsafe {
            let (w, h, s) = size;
            let fbo = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            let color = texture(g, w, h, gl::RGBA8, false, None)?;
            g.framebuffer_texture_2d(
                gl::FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                Some(color),
                0,
            );
            complete(g)?;
            let ms = if s > 1 {
                let fb = g.create_framebuffer()?;
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
                let rb = g.create_renderbuffer()?;
                g.bind_renderbuffer(gl::RENDERBUFFER, Some(rb));
                g.renderbuffer_storage_multisample(gl::RENDERBUFFER, s, gl::RGBA8, w, h);
                g.framebuffer_renderbuffer(
                    gl::FRAMEBUFFER,
                    gl::COLOR_ATTACHMENT0,
                    gl::RENDERBUFFER,
                    Some(rb),
                );
                Some((fb, rb))
            } else {
                None
            };
            let depth = g.create_renderbuffer()?;
            g.bind_renderbuffer(gl::RENDERBUFFER, Some(depth));
            if s > 1 {
                g.renderbuffer_storage_multisample(gl::RENDERBUFFER, s, gl::DEPTH_COMPONENT24, w, h)
            } else {
                g.renderbuffer_storage(gl::RENDERBUFFER, gl::DEPTH_COMPONENT24, w, h)
            }
            g.framebuffer_renderbuffer(
                gl::FRAMEBUFFER,
                gl::DEPTH_ATTACHMENT,
                gl::RENDERBUFFER,
                Some(depth),
            );
            complete(g)?;
            Ok(Self {
                post: None,
                fbo,
                color,
                depth,
                ms,
                size,
            })
        }
    }
    unsafe fn free(self, g: &Context) {
        unsafe {
            if let Some(post) = self.post {
                g.delete_texture(post.texture);
                g.delete_framebuffer(post.fbo);
                g.delete_vertex_array(post.vao);
            }
            if let Some((f, r)) = self.ms {
                g.delete_framebuffer(f);
                g.delete_renderbuffer(r)
            }
            g.delete_framebuffer(self.fbo);
            g.delete_texture(self.color);
            g.delete_renderbuffer(self.depth);
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Shadow {
    unsafe fn new(g: &Context, size: i32) -> Result<Self, String> {
        unsafe {
            let fbo = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            let depth = texture(g, size, size, gl::DEPTH_COMPONENT24, false, None)?;
            g.tex_parameter_i32(
                gl::TEXTURE_2D,
                gl::TEXTURE_COMPARE_MODE,
                gl::COMPARE_REF_TO_TEXTURE as i32,
            );
            g.tex_parameter_i32(gl::TEXTURE_2D, gl::TEXTURE_COMPARE_FUNC, gl::LEQUAL as i32);
            g.framebuffer_texture_2d(
                gl::FRAMEBUFFER,
                gl::DEPTH_ATTACHMENT,
                gl::TEXTURE_2D,
                Some(depth),
                0,
            );
            g.draw_buffers(&[gl::NONE]);
            g.read_buffer(gl::NONE);
            complete(g)?;
            Ok(Self { fbo, depth, size })
        }
    }
    unsafe fn free(self, g: &Context) {
        unsafe {
            g.delete_framebuffer(self.fbo);
            g.delete_texture(self.depth)
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Resources {
    unsafe fn upload(&mut self, g: &Context, w: &World3D, s: &mut Stats) -> Result<(), String> {
        unsafe {
            g.active_texture(gl::TEXTURE0);
            g.pixel_store_i32(gl::UNPACK_ALIGNMENT, 1);
            g.pixel_store_i32(gl::UNPACK_ROW_LENGTH, 0);
            for (i, m) in w.meshes.iter().enumerate() {
                if i == self.meshes.len() {
                    self.meshes.push(Buffers::new(g, m)?);
                }
                if let Some((a, b)) = m.dirty.take() {
                    g.bind_buffer(gl::ARRAY_BUFFER, Some(self.meshes[i].vbo));
                    let data = bytes(&m.vertices[a..b]);
                    g.buffer_sub_data_u8_slice(gl::ARRAY_BUFFER, (a * 112) as i32, data);
                    s.uploads += data.len();
                }
            }
            for (i, t) in w.textures.iter().enumerate() {
                if i == self.maps.len() {
                    self.maps
                        .push(texture(g, t.w, t.h, gl::RGBA8, t.repeat, Some(&t.rgba))?);
                    t.dirty.set(None);
                }
                if let Some([x, y, r, b]) = t.dirty.take() {
                    g.bind_texture(gl::TEXTURE_2D, Some(self.maps[i]));
                    g.pixel_store_i32(gl::UNPACK_ROW_LENGTH, t.w);
                    let start = ((t.w * y + x) * 4) as usize;
                    g.tex_sub_image_2d(
                        gl::TEXTURE_2D,
                        0,
                        x,
                        y,
                        r - x,
                        b - y,
                        gl::RGBA,
                        gl::UNSIGNED_BYTE,
                        Slice(Some(&t.rgba[start..])),
                    );
                    g.pixel_store_i32(gl::UNPACK_ROW_LENGTH, 0);
                    g.generate_mipmap(gl::TEXTURE_2D);
                    s.uploads += ((r - x) * (b - y) * 4) as usize;
                }
            }
            if let Some((side, faces)) = &w.cube
                && self.cube.map(|v| v.1) != Some(w.cube_version)
            {
                if let Some((id, _)) = self.cube.take() {
                    g.delete_texture(id)
                }
                let id = g.create_texture()?;
                g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(id));
                for (i, p) in faces.iter().enumerate() {
                    g.tex_image_2d(
                        gl::TEXTURE_CUBE_MAP_POSITIVE_X + i as u32,
                        0,
                        gl::RGBA8 as i32,
                        *side,
                        *side,
                        0,
                        gl::RGBA,
                        gl::UNSIGNED_BYTE,
                        Slice(Some(p)),
                    );
                }
                for k in [gl::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_T, gl::TEXTURE_WRAP_R] {
                    g.tex_parameter_i32(gl::TEXTURE_CUBE_MAP, k, gl::CLAMP_TO_EDGE as i32)
                }
                g.generate_mipmap(gl::TEXTURE_CUBE_MAP);
                self.cube = Some((id, w.cube_version));
            }
            Ok(())
        }
    }
}

pub(crate) struct Draw {
    mesh: MeshId,
    pub(crate) mat: MaterialId,
    instance: Instance,
    distance: f32,
    opacity: u8,
}
// Reflect world about Y=h, then make water plane near clip plane.
// X/Y stay unchanged for projective lookup in main pass.
pub(crate) fn mirror_projection(vp: Mat4, h: f32) -> Mat4 {
    let mut m = vp
        * Mat4::from_scale_rotation_translation(
            Vec3::new(1., -1., 1.),
            Quat::IDENTITY,
            Vec3::Y * (2. * h),
        );
    let clip = Vec4::new(0., 1., 0., -h);
    let c = m.inverse().transpose() * clip;
    let far = c.dot(Vec4::new(c.x.signum(), c.y.signum(), 1., 1.));
    if far > 0.00001 {
        let row = clip * (2. / far) - m.row(3);
        m.x_axis.z = row.x;
        m.y_axis.z = row.y;
        m.z_axis.z = row.z;
        m.w_axis.z = row.w;
    }
    m
}
pub(crate) fn collect(
    world: &World3D,
    view: Mat4,
    light: Option<Mat4>,
    stats: &mut Stats,
) -> (Vec<Draw>, Vec<Draw>) {
    let eye = world.camera.eye;
    let main_planes = planes(view);
    let shadow_planes = light.map(planes);
    let mut transforms: Vec<(Mat4, bool)> = Vec::with_capacity(world.nodes.len());
    let mut main = Vec::new();
    let mut shadow = Vec::new();
    for n in &world.nodes {
        let (parent, visible) = n.parent.map_or((Mat4::IDENTITY, true), |p| transforms[p.0]);
        let matrix = parent * n.local;
        transforms.push((matrix, visible && n.visible));
        let Some((mesh, mat)) = n.geometry else {
            continue;
        };
        let m = &world.meshes[mesh.0];
        if !visible || !n.visible || m.range.is_empty() {
            continue;
        }
        let center = matrix.transform_point3(m.center);
        // Frobenius bound is conservative under non-uniformly scaled parents and shear.
        let radius = m.radius
            * (matrix.x_axis.length_squared()
                + matrix.y_axis.length_squared()
                + matrix.z_axis.length_squared())
            .sqrt();
        let mut data = [0.; 24];
        data[..16].copy_from_slice(&matrix.to_cols_array());
        data[16..20].copy_from_slice(&n.tint.to_array());
        data[20..].copy_from_slice(&n.data.to_array());
        let distance = center.distance_squared(eye);
        let mut opacity = 255;
        if n.cull && n.fade_start < n.max_distance && n.max_distance.is_finite() {
            let t = ((n.max_distance - distance.sqrt()) / (n.max_distance - n.fade_start))
                .clamp(0., 1.);
            let coverage = t * t * (3. - 2. * t);
            if world.materials[mat.0].blend == Blend::Opaque || coverage == 0. {
                opacity = (255. * coverage).round() as u8;
            } else {
                // Premultiplied and additive materials derive coverage from tint alpha.
                data[19] *= coverage;
            }
        }
        let draw = |opacity| Draw {
            mesh,
            mat,
            instance: data,
            distance,
            opacity,
        };
        if !n.cull
            || (inside(&main_planes, center, radius)
                && opacity > 0
                && distance <= (radius + n.max_distance).powi(2))
        {
            main.push(draw(opacity));
            stats.visible += 1
        } else {
            stats.culled += 1
        }
        if n.casts_shadow
            && shadow_planes
                .as_ref()
                .is_some_and(|p| !n.cull || inside(p, center, radius))
        {
            shadow.push(draw(255))
        }
    }
    main.sort_by(|a, b| {
        let key = |d: &Draw| {
            let m = &world.materials[d.mat.0];
            (
                if m.blend != Blend::Opaque {
                    2
                } else if d.opacity < 255 {
                    1
                } else {
                    0
                },
                m.order,
            )
        };
        key(a).cmp(&key(b)).then_with(|| {
            if key(a).0 != 0 {
                b.distance.total_cmp(&a.distance)
            } else {
                (a.mat, a.mesh).cmp(&(b.mat, b.mesh))
            }
        })
    });
    shadow.sort_unstable_by_key(|d| (d.mat, d.mesh));
    (main, shadow)
}
pub(crate) struct Batch<'a> {
    pub mesh: MeshId,
    pub mat: MaterialId,
    pub opacity: u8,
    pub key: Key,
    pub instances: &'a [Instance],
    pub values: &'a [(&'a str, Uniform)],
}
pub(crate) fn batches(
    w: &World3D,
    draws: &[Draw],
    vp: Mat4,
    light: Mat4,
    depth: bool,
    mirror: bool,
    s: &mut Stats,
    mut emit: impl FnMut(Batch, &mut Stats) -> Result<(), String>,
) -> Result<(), String> {
    let mut values = Vec::with_capacity(48);
    let mut data = Vec::new();
    let mut cam = w.camera;
    if mirror {
        let y = w.mirror_y.unwrap();
        cam.eye.y = 2. * y - cam.eye.y;
        cam.target.y = 2. * y - cam.target.y;
        cam.up.y = -cam.up.y;
    }
    let right = (cam.target - cam.eye).cross(cam.up).normalize();
    let up = right.cross((cam.target - cam.eye).normalize());
    let mut i = 0;
    while i < draws.len() {
        let Draw {
            mesh, mat, opacity, ..
        } = draws[i];
        data.clear();
        while i < draws.len()
            && draws[i].mesh == mesh
            && draws[i].mat == mat
            && draws[i].opacity == opacity
        {
            data.push(draws[i].instance);
            i += 1;
        }
        let m = &w.materials[mat.0];
        let key = (
            m.vertex.unwrap_or(VS),
            if depth {
                DEPTH
            } else {
                m.fragment.unwrap_or(FS)
            },
        );
        values.clear();
        let mut set = |name, v| values.push((name, v));
        macro_rules! int {
            ($name:expr, $val:expr $(,)?) => {
                set($name, Uniform::Int($val))
            };
        }
        set("vp", Uniform::Matrix(vp));
        set("eye", Uniform::Vec3(cam.eye));
        set("time", Uniform::Float(w.time));
        set("cameraRight", Uniform::Vec3(right));
        set("cameraUp", Uniform::Vec3(up));
        int!("instanceUV", m.instance_uv as i32);
        int!("billboard", m.billboard as i32);
        set("baseColor", Uniform::Vec4(m.color));
        set("alphaCutoff", Uniform::Float(m.alpha_cutoff));
        int!("hasBase", m.textures.contains_key("baseMap") as i32);
        if m.textures.len() > 6 {
            return Err("maximum six material textures".into());
        }
        for (unit, (name, _)) in m.textures.iter().enumerate() {
            int!(name, unit as i32);
        }
        if !depth {
            int!(
                "scenery",
                (!mirror
                    && m.scenery
                    && m.blend == Blend::Opaque
                    && w.shutter > 0.
                    && w.camera.ortho_height.is_none()) as i32,
            );
            int!("planarMap", 8);
            int!(
                "hasPlanar",
                (!mirror && w.mirror_y.is_some_and(|h| w.camera.eye.y > h)) as i32
            );
            int!("shading", m.shading as i32);
            set("uvMotion", Uniform::Vec2(m.uv_motion));
            int!("hasDecal", m.textures.contains_key("decalMap") as i32);
            int!("hasWear", m.textures.contains_key("wearMap") as i32);
            int!("hasDetail", m.textures.contains_key("detailMap") as i32);
            int!(
                "hasLightField",
                m.textures.contains_key("lightField") as i32,
            );
            int!("hasNormal", m.textures.contains_key("normalMap") as i32);
            int!("hasMR", m.textures.contains_key("metalRoughMap") as i32);
            set(
                "surfaceParams",
                Uniform::Vec4(Vec4::new(m.metallic, m.roughness, m.exposure, w.cube_range)),
            );
            int!("hasEmission", m.textures.contains_key("emissiveMap") as i32);
            int!("hasAO", m.textures.contains_key("aoMap") as i32);
            int!("environmentMap", 6);
            int!("shadowMap", 7);
            int!("hasCube", w.cube.is_some() as i32);
            int!(
                "hasShadow",
                (w.shadow.is_some() && m.receives_shadow) as i32,
            );
            set("lightVP", Uniform::Matrix(light));
            if let Some(sh) = w.shadow {
                set(
                    "shadowSettings",
                    Uniform::Vec3(Vec3::new(
                        sh.bias,
                        sh.normal_bias,
                        1. / sh.resolution as f32,
                    )),
                );
            }
            let (fog, a, b) = w.fog.unwrap_or((Vec3::ZERO, 0., 0.));
            set("fogRange", Uniform::Vec2([a, b]));
            set("fogColor", Uniform::Vec3(fog));
            set("sun", Uniform::Vec3(w.sun_direction.normalize()));
            set("sunColor", Uniform::Vec3(w.sun_color));
            set("skyLight", Uniform::Vec3(w.sky_light));
            set("groundLight", Uniform::Vec3(w.ground_light));
            set("emissive", Uniform::Vec3(m.emissive));
            set(
                "shadowAmbient",
                Uniform::Float(m.shadow_ambient.clamp(0., 1.)),
            );
            set("gloss", Uniform::Float(m.gloss));
            set("reflection", Uniform::Float(m.reflectivity));
        }
        if !depth {
            for (k, v) in &w.scene_uniforms {
                set(k, v.clone());
            }
        }
        for (k, v) in &m.uniforms {
            set(k, v.clone())
        }

        emit(
            Batch {
                mesh,
                mat,
                opacity,
                key,
                instances: &data,
                values: &values,
            },
            s,
        )?;
        let r = &w.meshes[mesh.0].range;
        if depth {
            s.shadow_batches += 1
        } else if mirror {
            s.reflection_batches += 1;
        } else {
            s.batches += 1;
            s.triangles += r.len() / 3 * data.len();
        }
    }
    Ok(())
}
pub(crate) fn motion(
    w: &World3D,
    previous: Option<(Mat4, Vec3, f32)>,
    vp: Mat4,
    aspect: f32,
    mut set: impl FnMut(&str, &Uniform),
) {
    let cam = w.camera;
    let (last, pos, stamp) = previous.unwrap_or((vp, cam.eye, w.time));
    let dt = w.time - stamp;
    let exposure = if dt > 0.0001 && dt < 0.1 && pos.distance(cam.eye) < 5. {
        (w.shutter / dt).min(1.)
    } else {
        0.
    };
    set("reproject", &Uniform::Matrix(last * vp.inverse()));
    // Pack two projected segments as column pairs, in viewport heights.
    let mut jets = [Vec4::ZERO; 4];
    let scale = Vec3::new(aspect, 1., 0.) * 0.5;
    for (i, jet) in w.heat_haze.iter().enumerate() {
        let Some(jet) = jet else { continue };
        let a = vp * jet.start.extend(1.);
        let b = vp * jet.end.extend(1.);
        if a.w <= cam.near || b.w <= cam.near {
            continue;
        }
        let from = (a.truncate() / a.w + Vec3::ONE) * scale;
        let to = (b.truncate() / b.w + Vec3::ONE) * scale;
        let radius = jet.radius / (2. * a.w * (cam.fov_y_degrees.to_radians() * 0.5).tan());
        jets[2 * i] = Vec4::new(from.x, from.y, radius, jet.strength);
        let length = jet.start.distance(jet.end).max(0.001);
        let span = (jet.flow_speed * w.shutter / length).clamp(0., 0.24);
        jets[2 * i + 1] = Vec4::new(to.x - from.x, to.y - from.y, span, 0.);
    }
    set(
        "jets",
        &Uniform::Matrix(Mat4::from_cols(jets[0], jets[1], jets[2], jets[3])),
    );
    set("clockTime", &Uniform::Float(w.time));
    let z = cam.far - cam.near;
    set(
        "params",
        &Uniform::Vec4(Vec4::new(
            (cam.far + cam.near) / z,
            2. * cam.far * cam.near / z,
            exposure,
            0.,
        )),
    );
}
pub(crate) const MOTION: Key = (include_str!("motion.vert"), include_str!("motion.frag"));

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Resources {
    unsafe fn pass(
        &mut self,
        g: &Context,
        w: &World3D,
        draws: &[Draw],
        vp: Mat4,
        light: Mat4,
        depth: bool,
        mirror: bool,
        s: &mut Stats,
    ) -> Result<(), String> {
        // Skia and other passes can change GL state between passes.
        let mut bound_program = None;
        let mut bound_material = None;
        let mut textures = [None; 6];
        let mut raster = None;
        let mut bound_mesh = None;
        unsafe {
            batches(w, draws, vp, light, depth, mirror, s, |batch, s| {
                let Batch {
                    mesh,
                    mat,
                    opacity,
                    key,
                    instances: data,
                    values,
                } = batch;
                let m = &w.materials[mat.0];
                if bound_material != Some(mat) {
                    let p = match self.programs.entry(key.into()) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, key)?),
                    };
                    if bound_program != Some(p.0) {
                        g.use_program(Some(p.0));
                        bound_program = Some(p.0);
                    }
                    for (unit, id) in m.textures.values().enumerate() {
                        if textures[unit] != Some(*id) {
                            g.active_texture(gl::TEXTURE0 + unit as u32);
                            g.bind_texture(gl::TEXTURE_2D, Some(self.maps[id.0]));
                            textures[unit] = Some(*id);
                        }
                    }
                    for (k, v) in values {
                        uniform(g, p, k, v);
                    }
                    bound_material = Some(mat);
                }
                let state = (m.double_sided, m.depth_test, m.depth_write, m.polygon_offset, m.blend, opacity);
                if raster != Some(state) {
                    raster = Some(state);
                    if m.double_sided {
                        g.disable(gl::CULL_FACE)
                    } else {
                        g.enable(gl::CULL_FACE)
                    }
                    if depth || m.depth_test {
                        g.enable(gl::DEPTH_TEST)
                    } else {
                        g.disable(gl::DEPTH_TEST)
                    }
                    g.depth_mask(depth || (opacity == 255 && m.depth_write));
                    if let Some((a, b)) = m.polygon_offset.filter(|_| !depth) {
                        g.enable(gl::POLYGON_OFFSET_FILL);
                        g.polygon_offset(a, b)
                    } else {
                        g.disable(gl::POLYGON_OFFSET_FILL)
                    }
                    if opacity < 255 {
                        // Keep destination motion depth intact and support custom opaque shaders.
                        g.enable(gl::BLEND);
                        g.blend_color(0., 0., 0., opacity as f32 / 255.);
                        g.blend_func_separate(
                            gl::CONSTANT_ALPHA,
                            gl::ONE_MINUS_CONSTANT_ALPHA,
                            gl::ZERO,
                            gl::ONE,
                        );
                    } else if depth || m.blend == Blend::Opaque {
                        g.disable(gl::BLEND)
                    } else {
                        g.enable(gl::BLEND);
                        g.blend_func(
                            gl::ONE,
                            if m.blend == Blend::Alpha {
                                gl::ONE_MINUS_SRC_ALPHA
                            } else {
                                gl::ONE
                            },
                        );
                    }
                }
                let b = &mut self.meshes[mesh.0];
                if bound_mesh != Some(mesh) {
                    g.bind_vertex_array(Some(b.vao));
                    bound_mesh = Some(mesh);
                }
                let stream = match b.streams.entry((mat, depth)) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(Stream {
                        buffer: g.create_buffer()?,
                        previous: Vec::new(),
                        capacity: 0,
                    }),
                };
                s.uploads += stream.sync(g, data);
                for i in 0..6 {
                    g.vertex_attrib_pointer_f32(8 + i, 4, gl::FLOAT, false, 96, i as i32 * 16);
                }
                let r = &w.meshes[mesh.0].range;
                g.draw_elements_instanced(
                    gl::TRIANGLES,
                    r.len() as i32,
                    gl::UNSIGNED_INT,
                    (r.start * 4) as i32,
                    data.len() as i32,
                );
                Ok(())
            })?;
            g.blend_color(0., 0., 0., 0.);
            Ok(())
        }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Renderer {
    unsafe fn frame(
        &mut self,
        w: &World3D,
        size: ISize,
        aspect: f32,
        s: &mut Stats,
    ) -> Result<u32, String> {
        unsafe {
            let g = &self.ctx;
            let r = &mut self.res;
            g.bind_vertex_array(None);
            g.bind_buffer(gl::PIXEL_UNPACK_BUFFER, None);
            for i in 0..9 {
                g.bind_sampler(i, None);
            }
            g.disable(gl::SCISSOR_TEST);
            g.disable(gl::STENCIL_TEST);
            #[cfg(windows)]
            g.disable(gl::FRAMEBUFFER_SRGB);
            #[cfg(windows)]
            g.enable(gl::MULTISAMPLE);
            g.disable(gl::SAMPLE_ALPHA_TO_COVERAGE);
            g.blend_equation(gl::FUNC_ADD);
            g.color_mask(true, true, true, true);
            g.depth_mask(true);
            g.depth_func(gl::LEQUAL);
            g.clear_depth_f32(1.);
            g.cull_face(gl::BACK);
            g.front_face(gl::CCW);
            r.upload(g, w, s)?;
            let vp = w.camera.view_projection(aspect);
            let light = w.shadow.map(|sh| sh.matrix(w.sun_direction.normalize()));
            let (draws, casters) = collect(w, vp, light, s);
            let (x, y) = (size.width, size.height);
            let samples = if w.msaa { self.samples } else { 1 };
            if r.target.as_ref().is_none_or(|t| t.size != (x, y, samples)) {
                if let Some(old) = r.target.take() {
                    old.free(g)
                }

                r.target = Some(Target::new(g, (x, y, samples))?);
            }
            if r.shadow.as_ref().map(|t| t.size) != w.shadow.map(|sh| sh.resolution) {
                if let Some(old) = r.shadow.take() {
                    old.free(g)
                }
                if let Some(sh) = w.shadow {
                    if !(1..=g.get_parameter_i32(gl::MAX_TEXTURE_SIZE)).contains(&sh.resolution) {
                        return Err("invalid shadow map size".into());
                    }
                    r.shadow = Some(Shadow::new(g, sh.resolution)?);
                }
            }
            // Attachment creation uses unit 0. WebGL validates even inactive material samplers.
            g.active_texture(gl::TEXTURE0);
            g.bind_texture(gl::TEXTURE_2D, None);
            if let Some(t) = &r.shadow {
                g.active_texture(gl::TEXTURE7);
                g.bind_texture(gl::TEXTURE_2D, None);
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(t.fbo));
                g.viewport(0, 0, t.size, t.size);
                g.clear(gl::DEPTH_BUFFER_BIT);
                r.pass(
                    g,
                    w,
                    &casters,
                    light.unwrap(),
                    Mat4::IDENTITY,
                    true,
                    false,
                    s,
                )?;
            }
            g.active_texture(gl::TEXTURE6);
            g.bind_texture(gl::TEXTURE_CUBE_MAP, r.cube.map(|c| c.0));
            g.active_texture(gl::TEXTURE7);
            g.bind_texture(gl::TEXTURE_2D, r.shadow.as_ref().map(|t| t.depth));
            g.active_texture(gl::TEXTURE8);
            g.bind_texture(gl::TEXTURE_2D, None);
            if let Some(h) = w.mirror_y.filter(|h| w.camera.eye.y > *h) {
                let dims = ((x / 3).max(1), (y / 3).max(1), 1);
                if r.mirror.as_ref().is_none_or(|t| t.size != dims) {
                    if let Some(old) = r.mirror.take() {
                        old.free(g)
                    }
                    r.mirror = Some(Target::new(g, dims)?);
                    g.bind_texture(gl::TEXTURE_2D, None);
                }
                let reflected = mirror_projection(vp, h);
                let (mut objects, _) = collect(w, reflected, None, &mut Stats::default());
                objects.retain(|o| {
                    let m = &w.materials[o.mat.0];
                    m.reflected && m.blend == Blend::Opaque
                });
                let t = r.mirror.as_ref().unwrap();
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(t.fbo));
                g.viewport(0, 0, dims.0, dims.1);
                g.depth_mask(true);
                g.clear_color(0., 0., 0., 0.);
                g.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
                g.front_face(gl::CW);
                let result = r.pass(
                    g,
                    w,
                    &objects,
                    reflected,
                    light.unwrap_or_default(),
                    false,
                    true,
                    s,
                );
                g.front_face(gl::CCW);
                result?;
                g.active_texture(gl::TEXTURE8);
                g.bind_texture(gl::TEXTURE_2D, Some(r.mirror.as_ref().unwrap().color));
            } else if let Some(old) = r.mirror.take() {
                old.free(g)
            }
            let target = r.target.as_ref().unwrap();
            let fb = target.ms.map_or(target.fbo, |ms| ms.0);
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
            g.viewport(0, 0, x, y);
            g.clear_color(w.clear.x, w.clear.y, w.clear.z, 1.);
            g.depth_mask(true);
            g.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            r.pass(g, w, &draws, vp, light.unwrap_or_default(), false, false, s)?;
            let target = r.target.as_ref().unwrap();
            if target.ms.is_some() {
                g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(target.fbo));
                g.blit_framebuffer(0, 0, x, y, 0, 0, x, y, gl::COLOR_BUFFER_BIT, gl::NEAREST);
            }
            // Reproject opaque scenery only. Store reciprocal eye depth in spare
            // alpha during main pass. Post restores one before handing image to Skia.
            let original = (target.color, target.fbo);
            let (output, read) = if (w.shutter > 0. || w.heat_haze.iter().any(Option::is_some))
                && w.camera.ortho_height.is_none()
            {
                let key = MOTION;
                let p = match r.programs.entry(key.into()) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, key)?),
                };
                let target = r.target.as_mut().unwrap();
                g.active_texture(gl::TEXTURE0);
                if target.post.is_none() {
                    let fbo = g.create_framebuffer()?;
                    let texture = texture(g, x, y, gl::RGBA8, false, None)?;
                    g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
                    g.framebuffer_texture_2d(
                        gl::FRAMEBUFFER,
                        gl::COLOR_ATTACHMENT0,
                        gl::TEXTURE_2D,
                        Some(texture),
                        0,
                    );
                    complete(g)?;
                    target.post = Some(Post {
                        fbo,
                        texture,
                        vao: g.create_vertex_array()?,
                    });
                }
                let post = target.post.as_ref().unwrap();
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(post.fbo));
                g.disable(gl::DEPTH_TEST);
                g.disable(gl::CULL_FACE);
                g.disable(gl::BLEND);
                g.bind_vertex_array(Some(post.vao));
                g.use_program(Some(p.0));
                g.bind_texture(gl::TEXTURE_2D, Some(target.color));
                motion(w, r.previous, vp, aspect, |k, v| uniform(g, p, k, v));
                g.draw_arrays(gl::TRIANGLES, 0, 3);
                (post.texture, post.fbo)
            } else {
                original
            };
            r.previous = Some((vp, w.camera.eye, w.time));
            if let Some(path) = w.capture.take() {
                g.bind_framebuffer(gl::READ_FRAMEBUFFER, Some(read));
                g.bind_buffer(gl::PIXEL_PACK_BUFFER, None);
                g.pixel_store_i32(gl::PACK_ROW_LENGTH, 0);
                g.pixel_store_i32(gl::PACK_ALIGNMENT, 1);
                let mut pixels = vec![0u8; x as usize * y as usize * 4];
                g.read_pixels(
                    0,
                    0,
                    x,
                    y,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    gl::PixelPackData::Slice(Some(&mut pixels)),
                );
                let stride = x as usize * 4;
                let top: Vec<u8> = pixels
                    .chunks_exact(stride)
                    .rev()
                    .flatten()
                    .copied()
                    .collect();
                let info =
                    skia::ImageInfo::new(size, ColorType::RGBA8888, skia::AlphaType::Opaque, None);
                let image =
                    skia::images::raster_from_data(&info, skia::Data::new_copy(&top), stride)
                        .ok_or("capture failed")?;
                let jpeg = image
                    .encode(None, skia::EncodedImageFormat::JPEG, 95)
                    .ok_or("JPEG encoding failed")?;
                std::fs::write(path, jpeg.as_bytes()).map_err(|e| e.to_string())?;
            }
            Ok(output.0.get())
        }
    }
}
impl World3D {
    pub(super) fn render(&self, gpu: &mut Gpu, width: f32, height: f32) -> Option<skia::Image> {
        let start = std::time::Instant::now();
        let scale = self.resolution.effective_scale(width, height);
        let size = ISize::new(
            (width * scale).round().max(1.) as i32,
            (height * scale).round().max(1.) as i32,
        );
        let mut stats = Stats {
            width: size.width,
            height: size.height,
            ..Default::default()
        };
        #[cfg(target_os = "android")]
        if crate::render::uses_vulkan(gpu) {
            let result =
                crate::render::vulkan::world::draw(self, gpu, size, width / height, &mut stats);
            stats.cpu_ms = start.elapsed().as_secs_f32() * 1000.;
            self.stats.set(stats);
            return result;
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let result = crate::render::metal::world::draw(self, gpu, size, width / height, &mut stats);
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        return self.render_gl(gpu, size, width, height, stats, start);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            stats.cpu_ms = start.elapsed().as_secs_f32() * 1000.;
            self.stats.set(stats);
            result
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn render_gl(&self, gpu: &mut Gpu, size: ISize, width: f32, height: f32, mut stats: Stats, start: std::time::Instant) -> Option<skia::Image> {
        let mut slot = self.renderer.borrow_mut();
        let epoch = gpu.epoch();
        let handle = current();
        if slot
            .as_ref()
            .is_none_or(|r| r.epoch != epoch || r.handle != handle)
        {
            #[cfg(any(windows, target_os = "android"))]
            if gpu.gl_proc_address("glGetString").is_null() {
                return None;
            }
            if let Some(mut stale) = slot.take() {
                stale.res = Resources::default();
            }
            // SAFETY: DrawnUI makes this context current before paint. Loader belongs to it.
            #[cfg(target_os = "emscripten")]
            let ctx = unsafe {
                if handle == 0 {
                    return None;
                }
                Context::from_loader_function(|name| {
                    emscripten_webgl_get_proc_address(
                        std::ffi::CString::new(name).unwrap().as_ptr(),
                    )
                })
            };
            #[cfg(any(windows, target_os = "android"))]
            let ctx = unsafe { Context::from_loader_function(|name| gpu.gl_proc_address(name)) };
            #[cfg(any(windows, target_os = "android"))]
            eprintln!(
                "World3D GL: {} / {}",
                unsafe { ctx.get_parameter_string(gl::RENDERER) },
                unsafe { ctx.get_parameter_string(gl::VERSION) }
            );
            let samples = unsafe { ctx.get_parameter_i32(gl::MAX_SAMPLES) }.clamp(1, 4);
            *slot = Some(Renderer {
                ctx,
                epoch,
                handle,
                res: Resources::default(),
                failed: false,
                samples,
                check: cfg!(debug_assertions) || std::env::var_os("WORLD_GL_CHECK").is_some(),
            });
        }
        let renderer = slot.as_mut().unwrap();
        if renderer.failed {
            return None;
        }
        // SAFETY: All buffers are owned here and only used on this GL thread and epoch.
        unsafe {
            RETIRED.with_borrow_mut(|q| {
                let mut i = 0;
                while i < q.len() {
                    if q[i].0 == renderer.handle {
                        let (_, e, r) = q.swap_remove(i);
                        if e == epoch {
                            r.free(&renderer.ctx)
                        }
                    } else {
                        i += 1;
                    }
                }
            });
            let result = renderer.frame(self, size, width / height, &mut stats);
            let g = &renderer.ctx;
            g.bind_vertex_array(None);
            g.bind_buffer(gl::ARRAY_BUFFER, None);
            g.use_program(None);
            g.bind_framebuffer(gl::FRAMEBUFFER, None);
            g.bind_renderbuffer(gl::RENDERBUFFER, None);
            g.active_texture(gl::TEXTURE0);
            g.disable(gl::POLYGON_OFFSET_FILL);
            g.disable(gl::DEPTH_TEST);
            g.disable(gl::CULL_FACE);
            g.disable(gl::BLEND);
            g.depth_mask(true);
            g.pixel_store_i32(gl::UNPACK_ALIGNMENT, 4);
            g.pixel_store_i32(gl::PACK_ALIGNMENT, 4);
            if renderer.check {
                let code = g.get_error();
                if code != 0 {
                    eprintln!("World3D GL error {code:x}");
                }
            }
            gpu.reset_gl_state();
            let id = match result {
                Ok(v) => v,
                Err(e) => {
                    renderer.failed = true;
                    eprintln!("World3D: {e}");
                    return None;
                }
            };
            stats.cpu_ms = start.elapsed().as_secs_f32() * 1000.;
            self.stats.set(stats);
            gpu.import_gl_texture(
                id,
                GlTarget::Texture2D,
                gl::RGBA8,
                size,
                SurfaceOrigin::BottomLeft,
                ColorType::RGBA8888,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uniform_reuse_requires_identical_type_and_bits() {
        let samples = [
            Uniform::Int(1),
            Uniform::Float(1.),
            Uniform::Float(-0.),
            Uniform::Float(0.),
            Uniform::Float(f32::from_bits(0x7fc00001)),
            Uniform::Float(f32::from_bits(0x7fc00002)),
            Uniform::Vec2([1., 0.]),
            Uniform::Vec2([1., -0.]),
            Uniform::Vec3(Vec3::X),
            Uniform::Vec4(Vec4::X),
            Uniform::Matrix(Mat4::IDENTITY),
            Uniform::Matrix(Mat4::from_translation(Vec3::Y)),
        ];
        for (i, previous) in samples.iter().enumerate() {
            for (j, current) in samples.iter().enumerate() {
                assert_eq!(same_uniform(previous, current), i == j);
            }
        }
    }

    #[test]
    fn partial_instance_updates() {
        let mut batch = vec![[1.; 24]; 12];
        let prev = batch.clone();
        assert_eq!(changed(&prev, &batch).len(), 0);
        batch[3][0] = 0.;
        batch[7][18] = 0.;
        assert_eq!(changed(&prev, &batch), 3..8);
        assert_eq!(changed(&prev[..6], &batch), 3..12);
        assert_eq!(changed(&prev, &prev[..4]).len(), 0);
    }
    fn setup() -> (World3D, MeshId, MaterialId) {
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let mat = w.material(Material3D::default());
        (w, mesh, mat)
    }
    #[test]
    fn distance_fade_bounds() {
        let (mut w, mesh, mat) = setup();
        w.camera.eye = Vec3::ZERO;
        w.camera.target = Vec3::NEG_Z;
        for d in [5., 15., 20., 25.] {
            let n = w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * d));
            w.node(n).max_distance = 20.;
            w.node(n).fade_start = 10.;
        }
        let (draws, _) = collect(
            &w,
            w.camera.view_projection(1.),
            None,
            &mut Stats::default(),
        );
        assert_eq!(
            draws.iter().map(|d| d.opacity).collect::<Vec<_>>(),
            [255, 128]
        );
    }
    #[test]
    fn additive_fade_preserves_batch_and_scales_tint() {
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).blend = Blend::Additive;
        w.camera.eye = Vec3::ZERO;
        w.camera.target = Vec3::NEG_Z;
        let id = w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 15.));
        w.node(id).max_distance = 20.;
        w.node(id).fade_start = 10.;
        w.node(id).tint.w = 0.6;
        let (draws, _) = collect(
            &w,
            w.camera.view_projection(1.),
            None,
            &mut Stats::default(),
        );
        assert_eq!(draws[0].opacity, 255);
        assert_eq!(draws[0].instance[19], 0.3);
    }
    #[test]
    fn independent_visibility_and_hierarchy() {
        let (mut w, mesh, mat) = setup();
        let parent = w.group(None, Mat4::from_translation(Vec3::new(2., 0., -10.)));
        let child = w.add(Some(parent), mesh, mat, Mat4::from_translation(Vec3::X));
        w.add(
            None,
            mesh,
            mat,
            Mat4::from_translation(Vec3::new(36., 0., -10.)),
        );
        let vp = w.camera.view_projection(1.);
        let light = Mat4::orthographic_rh_gl(-50., 50., -50., 50., 0.1, 100.);
        let (main, depth) = collect(&w, vp, Some(light), &mut Stats::default());
        assert_eq!((main.len(), depth.len()), (1, 2));
        assert_eq!(main[0].instance[12], 3.);
        w.node(child).casts_shadow = false;
        assert_eq!(
            collect(&w, vp, Some(light), &mut Stats::default()).1.len(),
            1
        );
        w.node(parent).visible = false;
        assert!(collect(&w, vp, None, &mut Stats::default()).0.is_empty());
    }
    #[test]
    fn transparency_sorted_after_opaque() {
        let (mut w, mesh, mat) = setup();
        let glass = w.material(Material3D {
            blend: Blend::Alpha,
            ..Default::default()
        });
        for (m, z) in [(glass, -3.), (glass, -8.), (mat, -5.)] {
            w.add(None, mesh, m, Mat4::from_translation(Vec3::Z * z));
        }
        let (main, _) = collect(
            &w,
            w.camera.view_projection(1.),
            None,
            &mut Stats::default(),
        );
        assert_eq!(
            main.iter().map(|d| d.instance[14]).collect::<Vec<_>>(),
            vec![-5., -8., -3.]
        );
    }
    #[test]
    fn updates_coalesce_and_reset() {
        let (mut w, id, _) = setup();
        let m = w.geometry(id);
        m.edit(2..4, |v| v[0].color = [0.; 4]);
        m.edit(6..8, |v| v[0].position = [9., 0., 0.]);
        assert_eq!(m.dirty.take(), Some((2, 8)));
        assert!(m.radius >= 9.);
        m.set_draw_range(3..9);
        assert_eq!(m.range.len(), 6);
        let mut tex = Texture::rgba(8, 8, vec![0; 256], false);
        tex.update(2, 2, 2, 1, &[1; 8]);
        tex.update(4, 6, 1, 2, &[2; 8]);
        assert_eq!(tex.dirty.take(), Some([2, 2, 5, 8]));
        assert_eq!(tex.rgba[4 * (7 * 8 + 4)], 2);
        w.clear();
        assert!(w.meshes.is_empty());
    }
    #[test]
    fn radiance_and_legacy_environment_replacement() {
        let (mut w, _, _) = setup();
        w.environment_hdr(1, std::array::from_fn(|_| vec![[0., 2., 4.]]));
        assert_eq!(w.cube_range, 4.);
        assert_eq!(w.cube.as_ref().unwrap().1[5], [0, 128, 255, 255]);
        let version = w.cube_version;
        w.environment(1, std::array::from_fn(|_| vec![255; 4]));
        assert_eq!(w.cube_range, 1.);
        assert!(w.cube_version > version);
    }
    #[test]
    fn mixed_intervals_and_pixel_floor() {
        let (mut w, _, _) = setup();
        let r = &mut w.resolution;
        r.target_ms = Some(1000. / 30.);
        for dt in [33., 45.].into_iter().cycle().take(16) { r.sample(dt); }
        assert!(r.scale < 1.);
        let reduced = r.scale;
        for dt in [33., 33., 33., 33.].into_iter().cycle().take(128) { r.sample(dt); }
        assert_eq!(r.scale, reduced);
        r.minimum_pixels = 500_000;
        r.scale = 0.5;
        assert_eq!(r.effective_scale(800., 500.), 1.);
        assert_eq!(r.effective_scale(2000., 1000.), 0.5);
        r.target_ms = None;
        assert_eq!(r.effective_scale(800., 500.), 0.5);
    }
    #[test]
    fn adaptive_reference_matches_capped_canvas_and_preserves_full_res() {
        let (mut w, _, _) = setup();
        let r = &mut w.resolution;
        r.target_ms = Some(1000. / 30.);
        r.reference_pixels = 1_800_000;
        r.minimum_pixels = 520_000;
        for scale in [0.55, 0.65, 0.8] {
            r.scale = scale;
            let native = r.effective_scale(2186., 996.);
            let area = 2186. * 996. * native * native;
            assert!((area - 1_800_000. * scale * scale).abs() < 1.);
            assert!((r.effective_scale(1800., 1000.) - scale).abs() < 1e-6);
        }
        assert_eq!(r.effective_scale(800., 500.), 1.);
        r.target_ms = None;
        r.scale = 1.;
        assert_eq!(r.effective_scale(2186., 996.), 1.);
    }
    #[test]
    fn quality_switch_resets_resolution_and_limits_mobile_recovery() {
        let (mut w, _, _) = setup();
        assert_eq!(w.resolution.target_ms, Some(1000. / 60.));
        w.shadow = Some(ShadowMap3D {
            resolution: 2048,
            span: 50.,
            center: Vec3::ZERO,
            bias: 0.001,
            normal_bias: 0.01,
        });
        w.set_quality(Quality3D::Mobile);
        assert!(!w.msaa);
        assert_eq!(w.shadow.unwrap().resolution, 1024);
        assert_eq!(w.resolution.scale, 0.65);
        assert_eq!(w.resolution.target_ms, Some(1000. / 30.));
        for _ in 0..600 {
            w.resolution.sample(14.);
        }
        assert_eq!(w.resolution.scale, 0.8);
        for _ in 0..95 {
            w.resolution.sample(50.);
        }
        assert_eq!(w.resolution.scale, 0.55);
        w.set_quality(Quality3D::Full);
        assert!(w.msaa);
        assert_eq!(w.shadow.unwrap().resolution, 2048);
        assert_eq!(w.resolution.target_ms, None);
        assert_eq!(w.resolution.effective_scale(3840., 2160.), 1.);
        w.set_quality(Quality3D::Desktop);
        w.resolution.sample(45.);
        assert_eq!(w.resolution.scale, 1.);
        assert_eq!(w.resolution.reference_pixels, 0);
    }
    #[test]
    fn desktop_recovers_after_sustained_60hz() {
        let (mut w, _, _) = setup();
        w.set_quality(Quality3D::Desktop);
        let r = &mut w.resolution;
        for _ in 0..64 {
            r.sample(30.);
        }
        assert_eq!(r.scale, 0.6);
        for step in 1..=8 {
            let previous = r.scale;
            for _ in 0..95 {
                r.sample(1000. / 60.);
            }
            assert_eq!(r.scale, previous);
            r.sample(1000. / 60.);
            assert!((r.scale - (0.6 + 0.05 * step as f32)).abs() < 1e-5);
        }
        assert_eq!(r.scale, 1.);
    }
    #[test]
    fn scale_hysteresis() {
        let (mut w, _, _) = setup();
        let r = &mut w.resolution;
        r.target_ms = Some(16.67);
        for _ in 0..11 {
            r.sample(30.)
        }
        assert_eq!(r.scale, 1.);
        for _ in 0..120 {
            r.sample(30.)
        }
        assert_eq!(r.scale, r.minimum);
        for _ in 0..1200 {
            r.sample(16.)
        }
        assert_eq!(r.scale, 1.);
    }
    #[test]
    fn mirror_keeps_waterline_and_clips_submerged_geometry() {
        let vp = Mat4::perspective_rh_gl(1., 1.6, 0.1, 200.)
            * Mat4::look_at_rh(Vec3::new(0., 3., 5.), Vec3::ZERO, Vec3::Y);
        let mirror = mirror_projection(vp, -1.);
        let line = Vec4::new(1., -1., 0., 1.);
        let a = vp * line;
        let b = mirror * line;
        assert!((a.x - b.x).abs() + (a.y - b.y).abs() + (a.w - b.w).abs() < 1e-5);
        let above = mirror * (line + Vec4::Y);
        let below = mirror * (line - Vec4::Y);
        assert!(above.z + above.w > 0.);
        assert!(below.z + below.w < 0.);
    }

    #[test]
    fn stable_shadow_camera() {
        let a = ShadowMap3D {
            resolution: 1024,
            span: 100.,
            center: Vec3::ZERO,
            bias: 0.,
            normal_bias: 0.,
        };
        let b = ShadowMap3D {
            center: Vec3::X * 0.01,
            ..a
        };
        assert_eq!(a.matrix(Vec3::Y), b.matrix(Vec3::Y));
    }
}
