//! Shared visibility, batches and motion uniforms feed Metal, Android Vulkan and GL.
//! GL calls run on DrawnUI paint thread while host context is current.
//! All handles are local to that context. Skia borrows resolved color until frame submission.
use super::*;
#[cfg(world_metal)]
pub(super) use crate::render::metal::world::Renderer;
#[cfg(any(world_metal, mac_gl))]
use drawnui::{Gpu, skia::{self, ISize}};
#[cfg(not(target_vendor = "apple"))]
use drawnui::{
    GlTarget, Gpu,
    skia::{self, ColorType, ISize, gpu::SurfaceOrigin},
};
#[cfg(not(world_metal))]
use glow::{self as gl, Context, HasContext, PixelUnpackData::Slice};
use std::collections::HashMap;

#[cfg(all(feature="net-world",any(windows,world_metal,mac_gl,target_os="linux",target_os="emscripten",target_os="android")))]
mod net_world;
#[cfg(not(world_metal))]
mod probe_capture;
pub(crate) mod probe_selection;
pub(crate) mod object_motion;
pub(crate) mod volume_pass;
pub(crate) mod ambient;
#[cfg(not(world_metal))]
mod near;
#[cfg(not(world_metal))]
mod warmup;
#[cfg(not(world_metal))]
mod ahead;
#[cfg(windows)]
mod kept;
use probe_selection::Selection;
#[cfg(not(world_metal))]
use probe_capture::Capture;
#[path = "ssr.rs"]
pub(crate) mod ssr;
#[path="finish.rs"] pub(crate) mod finish;
#[path="smaa.rs"] pub(crate) mod smaa;

static VS: &str = include_str!("standard.vert");
static FS: &str = concat!("#version 330 core\n", include_str!("standard.frag"));
// Expand once per program compilation, after static program cache lookup.
// Includes custom compositions of standard.frag, without modifying unrelated shaders.
pub(crate) fn world_fragment(src: &str) -> std::borrow::Cow<'_, str> {
    let mut out = std::borrow::Cow::Borrowed(src);
    for (marker, body) in [
        ("//!include world/atmosphere.glsl", include_str!("atmosphere.glsl")),
        ("//!include world/shadow_edge.sksl", include_str!("shadow_edge.sksl")),
        ("//!include world/near_shadow.sksl", include_str!("near_shadow.sksl")),
        ("//!include world/wetness.sksl", include_str!("wetness.sksl")),
        ("//!include world/clearcoat.sksl", include_str!("clearcoat.sksl")),
        ("//!include world/reflection.sksl", include_str!("reflection.sksl")),
        ("//!include world/environment.sksl", include_str!("environment.sksl")),
    ] {
        if out.contains(marker) {
            out = std::borrow::Cow::Owned(out.replace(marker, body));
        }
    }
    if out.contains("//!include world/rain.sksl") {
        let body=include_str!("rain.sksl").replace("float3","vec3").replace("float2","vec2");
        out=out.replace("//!include world/rain.sksl",&body).into();
    }
    if out.contains("//!include world/particles.sksl") {
        let body=include_str!("particles.sksl").replace("float4","vec4").replace("float3","vec3").replace("float2","vec2");
        out=out.replace("//!include world/particles.sksl",&body).into();
    }
    if out.contains("//!include world/receiver_depth.sksl") {
        out=out.replace("//!include world/receiver_depth.sksl",include_str!("receiver_depth.sksl")).into();
    }
    if out.contains("//!include world/object_motion.sksl") {
        let body=include_str!("object_motion.sksl").replace("float3","vec3").replace("float2","vec2");
        out=out.replace("//!include world/object_motion.sksl",&body).into();
    }
    // volume.sksl stays SkSL (no preprocessor): the spot variant swaps its lamp call here.
    if out.contains("#define WORLD_SPOTS") && out.contains("//!include world/volume.sksl") {
        let body=include_str!("volume.sksl").replace("float4","vec4").replace("float3","vec3").replace("float2","vec2")
            .replacen(VOLUME_LAMP, "fogLamp(origin,dir,span,optical,i)", 1)
            .replacen("vec4 fogIntegral(", concat!(include_str!("volume_spot.glsl"), "vec4 fogIntegral("), 1);
        out=out.replace("//!include world/volume.sksl",&body).into();
    }
    for (marker,source) in [
        ("//!include world/volume.sksl",include_str!("volume.sksl")),
        ("//!include world/volume_composite.sksl",include_str!("volume_composite.sksl"))
    ] {
        if out.contains(marker) {
            let body=source.replace("float4","vec4").replace("float3","vec3").replace("float2","vec2");
            out=out.replace(marker,&body).into();
        }
    }
    if out.contains("//!include world/finish.sksl") {
        let body=include_str!("finish.sksl").replace("float3","vec3").replace("float2","vec2");
        out=out.replace("//!include world/finish.sksl",&body).into();
    }
    for (marker, source) in [
        ("//!include world/sharpen.sksl", include_str!("sharpen.sksl")),
        ("//!include world/eye_distance.sksl", include_str!("eye_distance.sksl")),
    ] {
        if out.contains(marker) {
            out = out.replace(marker, &source.replace("float3", "vec3").replace("float2", "vec2")).into();
        }
    }
    if out.contains("//!include world/look.sksl") {
        let body = include_str!("look.sksl").replace("float4", "vec4").replace("float3", "vec3");
        out = out.replace("//!include world/look.sksl", &body).into();
    }
    if out.contains("//!include world/sky.sksl") {
        let body = include_str!("sky.sksl").replace("float4x4", "mat4").replace("float4", "vec4").replace("float3", "vec3");
        out = out.replace("//!include world/sky.sksl", &body).into();
    }
    if out.contains("//!include world/haze.sksl") {
        let body = include_str!("haze.sksl").replace("float4", "vec4").replace("float3", "vec3").replace("float2", "vec2");
        out = out.replace("//!include world/haze.sksl", &body).into();
    }
    if out.contains("//!include world/reflected_light.sksl") {
        let body = include_str!("reflected_light.sksl").replace("float4", "vec4").replace("float3", "vec3");
        out = out.replace("//!include world/reflected_light.sksl", &body).into();
    }
    if out.contains("//!include world/range.sksl") {
        out = out.replace("//!include world/range.sksl", &include_str!("range.sksl").replace("float3", "vec3")).into();
    }
    if out.contains("//!include world/ambient.sksl") {
        let body = include_str!("ambient.sksl").replace("float3", "vec3").replace("float2", "vec2");
        out = out.replace("//!include world/ambient.sksl", &body).into();
    }
    if out.contains("//!include world/lights.sksl") {
        let body = include_str!("lights.sksl").replace("float4", "vec4").replace("float3", "vec3").replace("float2", "vec2");
        out = out.replace("//!include world/lights.sksl", &body).into();
    }
    if out.contains("//!include world/atmosphere.sksl") {
        let body = include_str!("atmosphere.sksl").replace("float3", "vec3");
        out = out.replace("//!include world/atmosphere.sksl", &body).into();
    }
    out
}
static ENV_FS: &str = concat!(
    "#version 330 core\n",
    include_str!("environment.glsl"),
    include_str!("standard.frag")
);
static DEPTH: &str = include_str!("shadow.frag");
/// fogIntegral's lamp call in volume.sksl, pointed at volume.frag's fogLamp in the spot variant.
pub(crate) const VOLUME_LAMP: &str = "fogPoint(origin,dir,span,optical,lampPosition(i),lampColor(i))";
pub(crate) type Key = (&'static str, &'static str);
// Equal shader text can occupy different addresses across codegen units.
// Keep hash cost independent of source length and compare bytes only on a pointer miss.
#[derive(Clone, Copy, Eq)]
pub(crate) struct ProgramId(Key);
impl From<Key> for ProgramId {
    fn from(key:Key)->Self { Self(key) }
}
impl PartialEq for ProgramId {
    fn eq(&self,other:&Self)->bool {
        fn same(a:&str,b:&str)->bool { std::ptr::eq(a,b) || a==b }
        let (av,af)=self.0;
        let (bv,bf)=other.0;
        same(av,bv) && same(af,bf)
    }
}
impl std::hash::Hash for ProgramId {
    fn hash<H:std::hash::Hasher>(&self,state:&mut H){
        state.write_usize(self.0.0.len());
        state.write_usize(self.0.1.len());
    }
}
// Uniform state belongs to a linked program, unlike texture units and raster state.
// The cache dies with its GL program, including on context loss.
/// Uniform names are looked up for every draw: FNV-1a instead of SipHash keeps that lookup cheap.
#[cfg(not(world_metal))]
#[derive(Default)]
struct Fnv(u64);
#[cfg(not(world_metal))]
impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf2_9ce4_8422_2325 } else { self.0 };
        for b in bytes { h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3); }
        self.0 = h;
    }
}
#[cfg(not(world_metal))]
type Uniforms = HashMap<String, (gl::UniformLocation, Option<Uniform>), std::hash::BuildHasherDefault<Fnv>>;
#[cfg(not(world_metal))]
type Program = (gl::Program, Uniforms);

fn same_uniform(old: &Uniform, new: &Uniform) -> bool {
    // Preserve signed zero and exact NaN payloads for custom shaders.
    match (old, new) {
        (Uniform::Int(a), Uniform::Int(b)) => a == b,
        (Uniform::Float(a), Uniform::Float(b)) => a.to_bits() == b.to_bits(),
        (Uniform::Vec2(a), Uniform::Vec2(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Uniform::Vec3(a), Uniform::Vec3(b)) => a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits),
        (Uniform::Vec4(a), Uniform::Vec4(b)) => a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits),
        (Uniform::Vectors(a), Uniform::Vectors(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)),
        (Uniform::Matrix(a), Uniform::Matrix(b)) => a.to_cols_array().map(f32::to_bits) == b.to_cols_array().map(f32::to_bits),
        _ => false,
    }
}
type Instance = [f32; 24];
#[cfg(not(world_metal))]
struct Buffers {
    unused_vao: Option<gl::VertexArray>,
    vbo: gl::Buffer,
    ibo: gl::Buffer,
    streams: HashMap<(MaterialId, bool), Stream>,
}
// Separate retained streams for each mesh/material/pass. Only changed spans travel to GL.
#[cfg(not(world_metal))]
struct Stream {
    vao: gl::VertexArray,
    buffer: gl::Buffer,
    previous: Vec<Instance>,
    capacity: usize,
}
fn changed(old: &[Instance], new: &[Instance]) -> Range<usize> {
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let last = new.len().min(old.len());
    let mut end = new.len();
    while end <= last && end > first && new[end - 1] == old[end - 1] {
        end -= 1;
    }
    first..end
}
#[cfg(not(world_metal))]
impl Buffers {
    unsafe fn draw_instances(&mut self, g: &Context, w: &World3D, mesh: MeshId,
        mat: MaterialId, depth: bool, data: &[Instance], s: &mut Stats) -> Result<(), String> {
        unsafe {
            // VAOs capture buffer identities, not storage. Resizing a stream
            // keeps its layout valid. Reuse mesh upload VAO for first stream.
            let stream = match self.streams.entry((mat, depth)) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let stream = e.into_mut();
                    g.bind_vertex_array(Some(stream.vao));
                    stream
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    let buffer = g.create_buffer()?;
                    let vao = match self.unused_vao.take() {
                        Some(vao) => vao,
                        None => match g.create_vertex_array() {
                            Ok(vao) => vao,
                            Err(err) => {
                                g.delete_buffer(buffer);
                                return Err(err);
                            }
                        },
                    };
                    g.bind_vertex_array(Some(vao));
                    g.bind_buffer(gl::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
                    g.bind_buffer(gl::ARRAY_BUFFER, Some(self.vbo));
                    let mut index = 0;
                    let starts = stream_offsets(w.meshes[mesh.0].vertices.len());
                    for ((mut offset, stride), sizes) in starts.into_iter().zip(STREAMS).zip([&[3][..], &[3, 2, 4, 4], &[4, 4, 4]]) {
                        for &n in sizes {
                            g.enable_vertex_attrib_array(index);
                            g.vertex_attrib_pointer_f32(index, n, gl::FLOAT, false, stride as i32, offset as i32);
                            offset += n as usize * 4;
                            index += 1;
                        }
                    }
                    for i in 0..6 {
                        g.enable_vertex_attrib_array(8 + i);
                        g.vertex_attrib_divisor(8 + i, 1);
                    }
                    e.insert(Stream { vao, buffer, previous: Vec::new(), capacity: 0 })
                }
            };
            s.uploads += stream.sync(g, data)?;
            let r = &w.meshes[mesh.0].range;
            let (kind, size) = if w.meshes[mesh.0].vertices.len() <= u16::MAX as usize { (gl::UNSIGNED_SHORT, 2) } else { (gl::UNSIGNED_INT, 4) };
            g.draw_elements_instanced(
                gl::TRIANGLES,
                r.len() as i32,
                kind,
                (r.start * size) as i32,
                data.len() as i32,
            );
            Ok(())
        }
    }
}
#[cfg(not(world_metal))]
impl Stream {
    // Caller binds this stream's VAO. Re-specifying live storage can stall
    // ANGLE for hundreds of ms. Grow into a fresh object and retire old
    // storage only after all six instance attributes point at replacement.
    unsafe fn sync(&mut self, g: &Context, data: &[Instance]) -> Result<usize, String> {
        unsafe {
            let grow = data.len() > self.capacity;
            if grow {
                let capacity = data.len().checked_next_power_of_two()
                    .ok_or("instance count overflow")?;
                let size = capacity.checked_mul(size_of::<Instance>())
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or("instance buffer too large")?;
                let first = self.capacity == 0;
                let buffer = if first { self.buffer } else { g.create_buffer()? };
                g.bind_buffer(gl::ARRAY_BUFFER, Some(buffer));
                g.buffer_data_size(gl::ARRAY_BUFFER, size, gl::DYNAMIC_DRAW);
                for i in 0..6 {
                    g.vertex_attrib_pointer_f32(8 + i, 4, gl::FLOAT, false, 96, i as i32 * 16);
                }
                if !first {
                    g.delete_buffer(self.buffer);
                }
                self.buffer = buffer;
                self.capacity = capacity;
                self.previous.clear();
            }
            let range = changed(&self.previous, data);
            if range.is_empty() {
                self.previous.truncate(data.len());
                return Ok(0);
            }
            if !grow { g.bind_buffer(gl::ARRAY_BUFFER, Some(self.buffer)); }
            let upload = bytes(&data[range.clone()]);
            g.buffer_sub_data_u8_slice(gl::ARRAY_BUFFER, (range.start * 96) as i32, upload);
            self.previous.resize(data.len(), [0.; 24]);
            self.previous[range.clone()].copy_from_slice(&data[range]);
            Ok(upload.len())
        }
    }
}
#[cfg(not(world_metal))]
struct Post {
    fbo: gl::Framebuffer,
    texture: gl::Texture,
    vao: gl::VertexArray,
}
#[cfg(not(world_metal))]
struct Target {
    scene_copy: Option<ssr::SceneCopy>,
    smaa: Option<smaa::Buffers>,
    ambient: Option<ambient::Buffers>,
    finish: finish::Finish,
    sharpen: Option<Post>,
    post: Option<Post>,
    fbo: gl::Framebuffer,
    color: gl::Texture,
    /// Multisampled: a renderbuffer. One sample: a texture, so the post passes can read the main
    /// pass's depth without a copy (SMAA's depth predication).
    depth: Result<gl::Texture, gl::Renderbuffer>,
    ms: Option<(gl::Framebuffer, gl::Renderbuffer)>,
    size: (i32, i32, i32),
    /// Of the color: RGBA8, or RGBA16F for an HDR frame.
    format: u32,
}
#[cfg(not(world_metal))]
struct Shadow {
    fbo: gl::Framebuffer,
    depth: gl::Texture,
    size: i32,
}
#[cfg(not(world_metal))]
#[derive(Default)]
struct Resources {
    warm: Option<warmup::Queue>,
    ahead: ahead::Ahead,
    meshes: Vec<Buffers>,
    maps: Vec<gl::Texture>,
    cube: Option<(gl::Texture, u64)>,
    programs: HashMap<ProgramId, Program>,
    target: Option<Target>,
    objects: object_motion::History,
    selection: Selection,
    capture: Option<Capture>,
    capture_camera: Option<Camera3D>,
    /// 1x1 black cube on unit 6 while the world has no environment cube (see `blank_cube`).
    blank_cube: Option<gl::Texture>,
    /// The sky cubes on the GPU, by `SkyCube::id`.
    skies: Vec<(u64, gl::Texture)>,
    /// Near, far and ortho flag of the camera while blended draws fade against the opaque depth.
    fade_depth: Option<Vec3>,
    /// `ambientCamera` and `ambientScale` while the main pass draws with ambient occlusion.
    ambient: Option<(Vec4, [f32; 2])>,
    /// The depth being drawn is the view's own (ambient occlusion), not a light's.
    prepass: bool,
    probe_programs: HashMap<ProgramId, Program>,
    mirror: Option<Target>,
    planar: Option<Target>,
    shadow: Option<Shadow>,
    near: Option<near::Maps>,
    /// `World3D::palette` on the GPU, and its revision.
    joints: Option<(gl::Buffer, u64)>,
    /// What `shadow` shows (`sun_shadow_key`); `None` = draw it.
    shadow_key: Option<u64>,
    /// Meshes whose vertices this frame's upload changed.
    changed_meshes: Vec<usize>,
    previous: Option<(Mat4, Vec3, f32)>,
    /// The last frame drew the camera's motion blur (the camera moved).
    camera_moved: bool,
}
#[cfg(not(world_metal))]
pub(super) struct Renderer {
    ctx: Context,
    #[cfg(all(windows,feature="net-world"))]
    egl_current: Option<unsafe extern "system" fn() -> usize>,
    epoch: u32,
    handle: usize,
    res: Resources,
    failed: bool,
    check: bool,
    samples: i32,
    exact_two: Option<bool>,
    /// `draws_floats`, asked once.
    float_frames: Option<bool>,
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
#[cfg(mac_gl)]
#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {
    fn CGLGetCurrentContext() -> *mut std::ffi::c_void;
}
#[cfg(mac_gl)]
fn current() -> usize {
    unsafe { CGLGetCurrentContext() as usize }
}
/// A GL function of the current context on macOS, from the OpenGL framework.
#[cfg(mac_gl)]
pub(super) fn mac_gl_proc(name: &str) -> *const std::ffi::c_void {
    use std::sync::OnceLock;
    unsafe extern "C" {
        fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut std::ffi::c_void;
        fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    static LIB: OnceLock<usize> = OnceLock::new();
    // RTLD_LAZY | RTLD_GLOBAL on macOS.
    let lib = *LIB.get_or_init(|| unsafe { dlopen(c"/System/Library/Frameworks/OpenGL.framework/OpenGL".as_ptr(), 0x1 | 0x8) as usize });
    if lib == 0 {
        return std::ptr::null();
    }
    let Ok(n) = std::ffi::CString::new(name) else { return std::ptr::null() };
    unsafe { dlsym(lib as *mut _, n.as_ptr()) as *const _ }
}
/// The current GL context on Linux: GLX (X11, the default of GLFW / OpenTK) or EGL (Wayland),
/// with the matching function loader. Both libraries are opened at run time, so neither is a
/// link dependency.
#[cfg(target_os = "linux")]
mod linux_gl {
    use std::ffi::{c_char, c_void};
    use std::sync::OnceLock;
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    struct Api {
        current: Option<unsafe extern "C" fn() -> *mut c_void>,
        proc: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
    }
    fn api(lib: &'static [u8], current: &'static [u8], proc: &'static [u8]) -> Api {
        // RTLD_LAZY | RTLD_GLOBAL
        let h = unsafe { dlopen(lib.as_ptr() as *const c_char, 0x1 | 0x100) };
        if h.is_null() {
            return Api { current: None, proc: None };
        }
        let sym = |n: &[u8]| unsafe { dlsym(h, n.as_ptr() as *const c_char) };
        let (c, p) = (sym(current), sym(proc));
        Api {
            current: (!c.is_null()).then(|| unsafe { std::mem::transmute(c) }),
            proc: (!p.is_null()).then(|| unsafe { std::mem::transmute(p) }),
        }
    }
    fn glx() -> &'static Api {
        static A: OnceLock<Api> = OnceLock::new();
        A.get_or_init(|| api(b"libGL.so.1\0", b"glXGetCurrentContext\0", b"glXGetProcAddressARB\0"))
    }
    fn egl() -> &'static Api {
        static A: OnceLock<Api> = OnceLock::new();
        A.get_or_init(|| api(b"libEGL.so.1\0", b"eglGetCurrentContext\0", b"eglGetProcAddress\0"))
    }
    fn get(a: &Api) -> usize {
        a.current.map_or(0, |f| unsafe { f() } as usize)
    }
    /// GLX first, then EGL: the API whose context is current on this thread.
    fn active() -> Option<&'static Api> {
        [glx(), egl()].into_iter().find(|a| get(a) != 0)
    }
    pub(crate) fn current() -> usize {
        active().map_or(0, get)
    }
    pub(crate) fn proc(name: &str) -> *const c_void {
        let Some(f) = active().and_then(|a| a.proc) else { return std::ptr::null() };
        let Ok(n) = std::ffi::CString::new(name) else { return std::ptr::null() };
        unsafe { f(n.as_ptr()) }
    }
}
#[cfg(target_os = "linux")]
fn current() -> usize {
    linux_gl::current()
}
#[cfg(all(target_os = "linux", feature = "net-world"))]
pub(super) fn linux_gl_proc(name: &str) -> *const std::ffi::c_void {
    linux_gl::proc(name)
}
#[cfg(not(world_metal))]
thread_local! {
    static RETIRED:RefCell<Vec<(usize,u32,Resources)>>=const{RefCell::new(Vec::new())};
}
#[cfg(not(world_metal))]
impl Renderer {
    fn is_current(&self) -> bool {
        #[cfg(all(windows,feature="net-world"))]
        if let Some(get) = self.egl_current {
            return self.handle != 0 && self.handle == unsafe { get() };
        }
        self.handle != 0 && self.handle == current()
    }
}
#[cfg(not(world_metal))]
impl Drop for Renderer {
    fn drop(&mut self) {
        // Controls can be removed outside paint. Never issue GL calls on an unrelated context.
        let resources = std::mem::take(&mut self.res);
        if self.is_current() {
            unsafe { resources.free(&self.ctx) }
        } else {
            let _ = RETIRED.try_with(|q| q.borrow_mut().push((self.handle, self.epoch, resources)));
        }
    }
}
#[cfg(not(world_metal))]
impl Resources {
    unsafe fn free(self, g: &Context) {
        unsafe {
            if let Some(job) = self.warm { job.discard(g); }
            self.ahead.discard(g);
            if let Some(t) = self.capture {
                t.free(g);
            }
            for (_, (p, _)) in self.probe_programs {
                g.delete_program(p);
            }
            if let Some(t) = self.planar { t.free(g) }
            if let Some((b, _)) = self.joints { g.delete_buffer(b) }
            if let Some(t) = self.blank_cube { g.delete_texture(t) }
            if let Some(t) = self.mirror {
                t.free(g)
            }
            if let Some(t) = self.target {
                t.free(g)
            }
            if let Some(t) = self.shadow {
                t.free(g)
            }
            if let Some(t) = self.near { t.free(g) }
            for m in self.meshes {
                if let Some(vao) = m.unused_vao { g.delete_vertex_array(vao); }
                g.delete_buffer(m.vbo);
                g.delete_buffer(m.ibo);
                for stream in m.streams.into_values() {
                    g.delete_vertex_array(stream.vao);
                    g.delete_buffer(stream.buffer)
                }
            }
            for t in self.maps {
                g.delete_texture(t)
            }
            if let Some((t, _)) = self.cube {
                g.delete_texture(t)
            }
            for (_, t) in self.skies {
                g.delete_texture(t)
            }
            for (_, (p, _)) in self.programs {
                g.delete_program(p)
            }
        }
    }
}
/// The joints a skinned draw reads (`Draw::skin`).
#[cfg(not(world_metal))]
unsafe fn bind_joints(g: &Context, joints: Option<(gl::Buffer, u64)>, skin: u32) {
    if let (Some((buffer, _)), Some(window)) = (joints, skin.checked_sub(1)) {
        const BYTES: i32 = (skin::WINDOW * 16) as i32;
        unsafe { g.bind_buffer_range(gl::UNIFORM_BUFFER, 0, Some(buffer), window as i32 * BYTES, BYTES) }
    }
}
#[cfg(not(world_metal))]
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
            Uniform::Vectors(x) => g.uniform_4_f32_slice(l, &x.iter().flat_map(|v| v.to_array()).collect::<Vec<_>>()),
        }
    }
}
#[cfg(not(world_metal))]
/// The program of `key`, built now when it is missing. `Err` once the driver refused it: the
/// reason is logged the first time (`refused.rs`), and it is not tried again.
#[cfg(not(world_metal))]
unsafe fn built<'a>(g: &Context, w: &World3D, programs: &'a mut HashMap<ProgramId, Program>, key: Key, receive: bool) -> Result<&'a mut Program, String> {
    use std::collections::hash_map::Entry;
    match programs.entry(key.into()) {
        Entry::Occupied(e) => Ok(e.into_mut()),
        Entry::Vacant(_) if w.refused.has(key, receive) => Err("a refused shader".into()),
        Entry::Vacant(e) => match unsafe { program_variant(g, key, receive) } {
            Ok(p) => Ok(e.insert(p)),
            // A lost context refuses everything, its successor does not.
            Err(reason) if unsafe { g.get_error() } == CONTEXT_LOST => Err(reason),
            Err(reason) => {
                let _ = w.refused.add(key, receive, &reason);
                Err(reason)
            }
        },
    }
}
/// `GL_CONTEXT_LOST_WEBGL`.
#[cfg(not(world_metal))]
const CONTEXT_LOST: u32 = 0x9242;
#[cfg(not(world_metal))]
unsafe fn program_variant(g: &Context, key: Key, receive: bool) -> Result<Program, String> {
    unsafe {
        let started = std::time::Instant::now();
        let p = submit_program(g,key,receive)?;
        let program = finish_program(g,p,key,receive);
        log!("Add3D World3D GL: a program built while drawing ({:.0} ms)", started.elapsed().as_secs_f32() * 1000.);
        program
    }
}
pub(crate) fn fragment_variant(source: &str, receive: bool) -> std::borrow::Cow<'_,str> {
    let fragment = world_fragment(source);
    if receive {
        fragment.replace("//!world_dynamic_probe", include_str!("probe.glsl"))
            .replace("//!include world/probe.sksl", include_str!("probe.sksl")).into()
    } else { fragment }
}

#[cfg(not(world_metal))]
unsafe fn submit_program(g:&Context,key:Key,receive:bool)->Result<gl::Program,String>{
    unsafe {
        let sources = program_sources(g, key, receive);
        #[cfg(windows)]
        if let Some(p) = kept::file(g, &sources).and_then(|f| kept::load(g, &f)) {
            return Ok(p);
        }
        let p = g.create_program()?;
        for (stage, src) in sources {
            let s = g.create_shader(stage).inspect_err(|_|g.delete_program(p))?;
            g.shader_source(s, &src);
            g.compile_shader(s);
            g.attach_shader(p, s);
            g.delete_shader(s);
        }
        g.link_program(p);
        Ok(p)
    }
}
/// The vertex and fragment texts of `key` as this context compiles them.
#[cfg(not(world_metal))]
unsafe fn program_sources(g:&Context,key:Key,receive:bool)->[(u32,String);2]{
    let block = |src: &str| if let Some((before, after)) = src.split_once("uniform vec4 u_joints[1024];") {
        // One buffer of joints per frame, a window of it per draw (`bind_joints`): block 0.
        format!("{before}layout(std140) uniform DuiJoints{{vec4 u_joints[1024];}};{after}")
    } else { src.to_string() };
    let web = |src: &str| if g.version().is_embedded {
        src.replacen("#version 330 core", "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2DShadow;\nprecision highp sampler2DArrayShadow;", 1)
    } else { src.to_string() };
    [(gl::VERTEX_SHADER, web(&block(&world_fragment(key.0)))), (gl::FRAGMENT_SHADER, web(&fragment_variant(key.1,receive)))]
}
/// Why `key` does not link: each stage's compile log, compiled again (a failure path only, so
/// programs keep compiling in parallel).
#[cfg(not(world_metal))]
unsafe fn compile_logs(g:&Context,key:Key,receive:bool)->String{
    unsafe {
        let mut logs = String::new();
        for (stage, src) in program_sources(g, key, receive) {
            let Ok(s) = g.create_shader(stage) else { continue };
            g.shader_source(s, &src);
            g.compile_shader(s);
            if !g.get_shader_compile_status(s) {
                let first = src.lines().find(|l| l.starts_with("#define WORLD_") || l.starts_with("// ")).unwrap_or("");
                logs += &format!(" {} shader ({first}): {}", if stage == gl::VERTEX_SHADER { "vertex" } else { "fragment" }, g.get_shader_info_log(s).trim());
            }
            g.delete_shader(s);
        }
        logs
    }
}
#[cfg(not(world_metal))]
unsafe fn finish_program(g:&Context,p:gl::Program,key:Key,receive:bool)->Result<Program,String>{
    unsafe {
        if !g.get_program_link_status(p) {
            let e = format!("{}{}", g.get_program_info_log(p).trim(), compile_logs(g, key, receive));
            g.delete_program(p);
            return Err(e);
        }
        #[cfg(windows)]
        if let Some(f) = kept::file(g, &program_sources(g, key, receive)) {
            kept::save(g, f, p);
        }
        let mut u = Uniforms::default();
        for i in 0..g.get_active_uniforms(p) {
            if let Some(a) = g.get_active_uniform(p, i) {
                if let Some(l) = g.get_uniform_location(p, &a.name) {
                    // An array is listed by its first element.
                    u.insert(a.name.trim_end_matches("[0]").to_string(), (l, None));
                }
            }
        }
        Ok((p, u))
    }
}
// Only used for packed arrays of numbers and repr(C) Vertex (28 f32, no padding).
unsafe fn bytes<T>(s: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(s.as_ptr().cast(), std::mem::size_of_val(s)) }
}
const _: () = assert!(size_of::<Vertex>() == 112);
/// Bytes per vertex of the streams a mesh has on the GPU, one after the other in one buffer:
/// position; normal, UV, color and the first custom attribute; the other three (skins). Phones
/// place all vertices from the position alone and read the rest only for triangles in view, so
/// positions side by side save most of the memory a dense scene reads.
pub(crate) const STREAMS: [usize; 3] = [12, 52, 48];
/// Offset of each stream in the buffer of a mesh of `count` vertices.
pub(crate) fn stream_offsets(count: usize) -> [usize; 3] {
    [0, count * STREAMS[0], count * (STREAMS[0] + STREAMS[1])]
}
pub(crate) fn vertex_streams(vertices: &[Vertex]) -> Vec<u8> {
    // SAFETY: a repr(C) struct of f32 arrays, without padding.
    let all = unsafe { bytes(vertices) };
    let mut out = Vec::with_capacity(all.len());
    let mut from = 0;
    for size in STREAMS {
        for v in all.chunks_exact(size_of::<Vertex>()) {
            out.extend_from_slice(&v[from..from + size]);
        }
        from += size;
    }
    out
}
#[test]
fn streams_hold_the_same_numbers_side_by_side() {
    let f = |i: usize, k: usize| (i * 100 + k) as f32;
    let vertices: Vec<_> = (0..3).map(|i| Vertex {
        position: std::array::from_fn(|k| f(i, k)),
        normal: std::array::from_fn(|k| f(i, 3 + k)),
        uv: std::array::from_fn(|k| f(i, 6 + k)),
        color: std::array::from_fn(|k| f(i, 8 + k)),
        attributes: std::array::from_fn(|a| std::array::from_fn(|k| f(i, 12 + a * 4 + k))),
    }).collect();
    let data = vertex_streams(&vertices);
    assert_eq!(STREAMS.iter().sum::<usize>(), size_of::<Vertex>());
    let mut k = 0;
    for (start, stride) in stream_offsets(3).into_iter().zip(STREAMS) {
        for at in (0..stride).step_by(4) {
            for i in 0..3 {
                let from = start + i * stride + at;
                assert_eq!(f32::from_le_bytes(data[from..from + 4].try_into().unwrap()), f(i, k));
            }
            k += 1;
        }
    }
    assert_eq!(short_indices(65535, &[0, 65534]), Some(vec![0, 65534]));
    assert_eq!(short_indices(65536, &[0]), None);
}
/// The indices as 16-bit numbers when every vertex has one.
pub(crate) fn short_indices(vertices: usize, indices: &[u32]) -> Option<Vec<u16>> {
    (vertices <= u16::MAX as usize).then(|| indices.iter().map(|&i| i as u16).collect())
}
#[cfg(not(world_metal))]
impl Buffers {
    unsafe fn new(g: &Context, m: &Geometry) -> Result<Self, String> {
        unsafe {
            let vao = g.create_vertex_array()?;
            g.bind_vertex_array(Some(vao));
            let vbo = g.create_buffer()?;
            g.bind_buffer(gl::ARRAY_BUFFER, Some(vbo));
            g.buffer_data_u8_slice(gl::ARRAY_BUFFER, &vertex_streams(&m.vertices), gl::DYNAMIC_DRAW);
            let ibo = g.create_buffer()?;
            g.bind_buffer(gl::ELEMENT_ARRAY_BUFFER, Some(ibo));
            match short_indices(m.vertices.len(), &m.indices) {
                Some(short) => g.buffer_data_u8_slice(gl::ELEMENT_ARRAY_BUFFER, bytes(&short), gl::STATIC_DRAW),
                None => g.buffer_data_u8_slice(gl::ELEMENT_ARRAY_BUFFER, bytes(&m.indices), gl::STATIC_DRAW),
            }

            m.dirty.set(None);
            Ok(Self {
                unused_vao: Some(vao),
                vbo,
                ibo,
                streams: HashMap::new(),
            })
        }
    }
}
/// The depth format of shadow maps: `coarse_shadows`, 16 bits, else 24.
#[cfg(not(world_metal))]
pub(crate) fn shadow_format() -> u32 {
    if crate::coarse_shadows() { gl::DEPTH_COMPONENT16 } else { gl::DEPTH_COMPONENT24 }
}
#[cfg(not(world_metal))]
unsafe fn texture(g: &Context, w:i32, h:i32, internal:u32, repeat:bool, data:Option<&[u8]>) -> Result<gl::Texture,String> {
    unsafe { texture_with_mips(g, w, h, internal, repeat, data, None) }
}

#[cfg(target_os = "emscripten")]
fn compressed_formats(_: &Context) -> u32 {
    let formats = super::packed::web_formats();
    super::packed::device_samples(formats);
    formats
}

/// What this context samples compressed, as `packed` counts it.
#[cfg(not(any(world_metal, target_os = "emscripten")))]
fn compressed_formats(g: &Context) -> u32 {
    use super::packed::{ASTC, BC7, ETC2, S3TC};
    let has = |name: &str| g.supported_extensions().contains(name);
    let version = g.version();
    let core = !version.is_embedded && (version.major, version.minor) >= (4, 2);
    let formats = ASTC * has("GL_KHR_texture_compression_astc_ldr") as u32
        | BC7 * (core || has("GL_ARB_texture_compression_bptc") || has("GL_EXT_texture_compression_bptc")) as u32
        | ETC2 * (version.is_embedded && version.major >= 3) as u32
        | S3TC * has("GL_EXT_texture_compression_s3tc") as u32;
    super::packed::device_samples(formats);
    formats
}

/// A KTX2 texture with the levels its file has.
#[cfg(not(world_metal))]
unsafe fn packed_texture(g: &Context, t: &Texture, s: &mut Stats) -> Result<gl::Texture, String> {
    use super::packed::Format;
    let (format, count, data) = t.blocks(compressed_formats(g)).ok_or("a texture without blocks")?;
    unsafe {
        let map = texture(g, t.w, t.h, gl::RGBA8, t.repeat, None)?;
        let ty = gl::TEXTURE_2D;
        for (level, w, h, bytes) in format.levels(t.w, t.h, count, &data) {
            let (level, w, h) = (level as i32, w as i32, h as i32);
            let internal = match format {
                Format::Rgba => {
                    g.tex_image_2d(ty, level, gl::RGBA8 as i32, w, h, 0, gl::RGBA, gl::UNSIGNED_BYTE, Slice(Some(bytes)));
                    continue;
                }
                Format::Astc => 0x93B0,
                Format::Bc7 => 0x8E8C,
                Format::Etc2Rgba => 0x9278,
                Format::Etc2Rgb => 0x9274,
                Format::Bc1 => 0x83F0,
                Format::Bc3 => 0x83F3,
            };
            g.compressed_tex_image_2d(ty, level, internal, w, h, 0, bytes.len() as i32, bytes);
        }
        s.uploads += data.len();
        g.tex_parameter_i32(ty, gl::TEXTURE_MAX_LEVEL, count as i32 - 1);
        if count > 1 {
            g.tex_parameter_i32(ty, gl::TEXTURE_MIN_FILTER, gl::LINEAR_MIPMAP_LINEAR as i32);
        }
        if g.supported_extensions().contains("GL_EXT_texture_filter_anisotropic") {
            g.tex_parameter_f32(ty, 0x84fe, g.get_parameter_f32(0x84ff).min(8.));
        }
        Ok(map)
    }
}

/// Caller binds texture and resets UNPACK_ROW_LENGTH before supplying tightly packed levels.
#[cfg(not(world_metal))]
unsafe fn upload_coverage(g: &Context, t: &Texture) -> usize {
    let mut bytes = 0;
    t.coverage_levels(|level, w, h, rgba| {
        unsafe {
            g.tex_image_2d(gl::TEXTURE_2D, level, gl::RGBA8 as i32, w, h, 0, gl::RGBA, gl::UNSIGNED_BYTE, Slice(Some(rgba)));
        }
        bytes += rgba.len();
    });
    bytes
}

#[cfg(not(world_metal))]
unsafe fn texture_with_mips(
    g: &Context,
    w: i32,
    h: i32,
    internal: u32,
    repeat: bool,
    data: Option<&[u8]>,
    cutout: Option<&Texture>,
) -> Result<gl::Texture, String> {
    unsafe {
        let t = g.create_texture()?;
        let ty = gl::TEXTURE_2D;
        g.bind_texture(ty, Some(t));
        let depth = matches!(internal, gl::DEPTH_COMPONENT24 | gl::DEPTH_COMPONENT16);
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
            } else if internal == gl::RGBA16F {
                gl::HALF_FLOAT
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
            if let Some(t) = cutout {
                upload_coverage(g, t);
            } else {
                g.generate_mipmap(ty);
            }
            if g.supported_extensions()
                .contains("GL_EXT_texture_filter_anisotropic")
            {
                g.tex_parameter_f32(ty, 0x84fe, g.get_parameter_f32(0x84ff).min(8.));
            }
        }
        Ok(t)
    }
}
#[cfg(not(world_metal))]
unsafe fn complete(g: &Context, kind: FrameKind, size: (i32, i32)) -> Result<(), String> {
    // Browsers finish all earlier GPU work before they answer, a pause of several frames on a busy
    // phone, so an answer there also holds for later frames of its kind up to that size.
    thread_local!(static ANSWERS: std::cell::RefCell<Vec<(FrameKind, (i32, i32))>> = const { std::cell::RefCell::new(vec![]) });
    if cfg!(target_os = "emscripten") && ANSWERS.with_borrow(|a| answered(a, kind, size)) {
        return Ok(());
    }
    unsafe {
        let code = g.check_framebuffer_status(gl::FRAMEBUFFER);
        if code != gl::FRAMEBUFFER_COMPLETE {
            return Err(format!("incomplete framebuffer {code:x}"));
        }
    }
    if cfg!(target_os = "emscripten") {
        ANSWERS.with_borrow_mut(|a| a.push((kind, size)));
    }
    Ok(())
}

/// Color format (0 = none), depth attached, samples.
#[cfg(not(world_metal))]
pub(crate) type FrameKind = (u32, bool, i32);

#[cfg(not(world_metal))]
pub(crate) fn answered(answers: &[(FrameKind, (i32, i32))], kind: FrameKind, (w, h): (i32, i32)) -> bool {
    w > 0 && h > 0 && answers.iter().any(|(k, (x, y))| *k == kind && w <= *x && h <= *y)
}

#[cfg(not(world_metal))]
#[test]
fn smaller_frames_of_a_known_kind_need_no_second_answer() {
    let color = (gl::RGBA8, false, 1);
    let known = [(color, (800, 400))];
    assert!(answered(&known, color, (800, 400)) && answered(&known, color, (400, 200)));
    assert!(!answered(&known, color, (801, 400)) && !answered(&known, color, (400, 401)));
    assert!(!answered(&known, color, (0, 200)));
    assert!(!answered(&known, (gl::RGBA16F, false, 1), (400, 200)));
    assert!(!answered(&known, (gl::RGBA8, true, 1), (400, 200)));
    assert!(!answered(&known, (gl::RGBA8, false, 4), (400, 200)));
}
#[cfg(not(world_metal))]
impl Target {
    unsafe fn new(g: &Context, size: (i32, i32, i32), format: u32) -> Result<Self, String> {
        unsafe {
            let (w, h, s) = size;
            let fbo = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            let color = texture(g, w, h, format, false, None)?;
            g.framebuffer_texture_2d(
                gl::FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                Some(color),
                0,
            );
            let ms = if s > 1 {
                // Separate resolve FBO only for multisampling. Single-sample
                // targets are checked once below with depth attached.
                complete(g, (format, false, 1), (w, h))?;
                let fb = g.create_framebuffer()?;
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
                let rb = g.create_renderbuffer()?;
                g.bind_renderbuffer(gl::RENDERBUFFER, Some(rb));
                g.renderbuffer_storage_multisample(gl::RENDERBUFFER, s, format, w, h);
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
            let depth = if s > 1 {
                let depth = g.create_renderbuffer()?;
                g.bind_renderbuffer(gl::RENDERBUFFER, Some(depth));
                g.renderbuffer_storage_multisample(gl::RENDERBUFFER, s, gl::DEPTH_COMPONENT24, w, h);
                g.framebuffer_renderbuffer(
                    gl::FRAMEBUFFER,
                    gl::DEPTH_ATTACHMENT,
                    gl::RENDERBUFFER,
                    Some(depth),
                );
                Err(depth)
            } else {
                let depth = texture(g, w, h, gl::DEPTH_COMPONENT24, false, None)?;
                // Depth textures are not filterable in GLES / WebGL2.
                for k in [gl::TEXTURE_MIN_FILTER, gl::TEXTURE_MAG_FILTER] {
                    g.tex_parameter_i32(gl::TEXTURE_2D, k, gl::NEAREST as i32);
                }
                g.framebuffer_texture_2d(
                    gl::FRAMEBUFFER,
                    gl::DEPTH_ATTACHMENT,
                    gl::TEXTURE_2D,
                    Some(depth),
                    0,
                );
                Ok(depth)
            };
            complete(g, (format, true, s), (w, h))?;
            Ok(Self {
                scene_copy: None,
                smaa: None,
                ambient: None,
                finish: Default::default(),
                sharpen: None,
                post: None,
                fbo,
                color,
                depth,
                ms,
                size,
                format,
            })
        }
    }
    unsafe fn free(self, g: &Context) {
        unsafe {
            if let Some(copy) = self.scene_copy { copy.free(g); }
            if let Some(aa) = self.smaa { aa.free(g); }
            if let Some(ao) = self.ambient { ao.free(g); }
            self.finish.free(g);
            for post in [self.post, self.sharpen].into_iter().flatten() {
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
            match self.depth {
                Ok(t) => g.delete_texture(t),
                Err(r) => g.delete_renderbuffer(r),
            }
        }
    }
}
#[cfg(not(world_metal))]
impl Shadow {
    unsafe fn new(g: &Context, size: i32) -> Result<Self, String> {
        unsafe {
            let fbo = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            let depth = texture(g, size, size, shadow_format(), false, None)?;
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
            complete(g, (0, true, 1), (size, size))?;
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
#[cfg(not(world_metal))]
impl Resources {
    unsafe fn upload(&mut self, g: &Context, w: &World3D, s: &mut Stats) -> Result<(), String> {
        unsafe {
            g.active_texture(gl::TEXTURE0);
            g.pixel_store_i32(gl::UNPACK_ALIGNMENT, 1);
            g.pixel_store_i32(gl::UNPACK_ROW_LENGTH, 0);
            self.changed_meshes.clear();
            for (i, m) in w.meshes.iter().enumerate() {
                if i == self.meshes.len() {
                    self.meshes.push(Buffers::new(g, m)?);
                }
                if let Some((a, b)) = m.dirty.take() {
                    self.changed_meshes.push(i);
                    g.bind_buffer(gl::ARRAY_BUFFER, Some(self.meshes[i].vbo));
                    let data = vertex_streams(&m.vertices[a..b]);
                    let (into, from) = (stream_offsets(m.vertices.len()), stream_offsets(b - a));
                    for (k, stride) in STREAMS.into_iter().enumerate() {
                        let part = &data[from[k]..from[k] + (b - a) * stride];
                        g.buffer_sub_data_u8_slice(gl::ARRAY_BUFFER, (into[k] + a * stride) as i32, part);
                    }
                    s.uploads += data.len();
                }
            }
            for (i, t) in w.textures.iter().enumerate() {
                if i == self.maps.len() || t.reformed.take() {
                    let map = if t.packed.is_some() {
                        packed_texture(g, t, s)?
                    } else {
                        texture_with_mips(g, t.w, t.h, gl::RGBA8, t.repeat, Some(&t.rgba), t.coverage.map(|_| t))?
                    };
                    if i == self.maps.len() {
                        self.maps.push(map)
                    } else {
                        g.delete_texture(std::mem::replace(&mut self.maps[i], map))
                    }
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
                    if t.coverage.is_some() {
                        s.uploads += upload_coverage(g, t);
                    } else {
                        g.generate_mipmap(gl::TEXTURE_2D);
                    }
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
            self.upload_skies(g, w)?;
            Ok(())
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Draw {
    node: NodeId,
    pub(crate) mesh: MeshId,
    pub(crate) mat: MaterialId,
    pub(crate) instance: Instance,
    distance: f32,
    pub(crate) opacity: u8,
    /// Point lights that reach it (`Lighting::reaching`).
    lights: u16,
    /// The window of its joints in `World3D::palette`, from 1; 0 = not skinned.
    pub(crate) skin: u32,
    /// The near shadow maps it is in, a bit each.
    pub near: u8,
}
impl Draw {
    /// Whether both can go in one call (material state aside).
    pub(crate) fn joins(&self, other: &Draw) -> bool {
        self.mesh == other.mesh && self.mat == other.mat && self.skin == other.skin
    }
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
#[cfg(test)]
pub(crate) fn collect(
    world: &World3D,
    view: Mat4,
    light: Option<Mat4>,
    stats: &mut Stats,
) -> (Vec<Draw>, Vec<Draw>) {
    collect_with(world, view, light, stats, None, |_, _, _, _| true)
}

// Project transformed box onto each separating plane, including parent shear.
// A plane containing the center on its inner side cannot reject this mesh.
#[inline]
fn box_visible(planes: &[Vec4; 6], center: Vec3, model: Mat4, half: Vec3) -> bool {
    for plane in planes {
        let d = plane.dot(center.extend(1.));
        if d >= 0. { continue; }
        let n = plane.truncate();
        let reach = n.dot(model.x_axis.truncate()).abs() * half.x
            + n.dot(model.y_axis.truncate()).abs() * half.y
            + n.dot(model.z_axis.truncate()).abs() * half.z;
        let slack = 1e-4 + 8. * f32::EPSILON * (center.abs().max_element() + reach + plane.w.abs());
        if d + reach < -slack { return false; }
    }
    true
}

// Main view, directional shadows and horizontal mirror share world transforms and LOD.
// Keep mirror visibility independent, including geometry outside main frustum.
pub(crate) fn collect_scene(
    w: &World3D, vp: Mat4, light: Option<Mat4>, stats: &mut Stats,
    probe: Option<(&mut Selection, &ReflectionProbe)>,
) -> (Vec<Draw>, Vec<Draw>, Vec<Draw>) {
    w.pose_skins(true);
    let mut reflected = Vec::new();
    let extra = w.active_mirror()
        .map(|h| ExtraView::Mirror(mirror_projection(vp, h), &mut reflected));
    let (mut main, mut shadow) = match probe {
        Some((selection, p)) => selection.gather(w, p, vp, light, stats, extra),
        None => collect_with(w, vp, light, stats, extra, |_, _, _, _| true),
    };
    for draws in [&mut main, &mut shadow, &mut reflected] {
        w.leave_out_refused(draws);
    }
    sort_view(w, &mut reflected);
    (main, shadow, reflected)
}

/// What the sun's shadow map shows, as one number: the same number means the same map, so the
/// renderer can keep last frame's map. `None` = draw it: a caster whose shape moves without its
/// node moving (own vertex stage, billboard, vertices changed this frame).
// ponytail: alpha-tested casters whose texture changes keep the old map until something else moves.
pub(crate) fn sun_shadow_key(w: &World3D, light: Mat4, casters: &[Draw], changed: impl Fn(usize) -> bool) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    w.shadow.map(|s| s.resolution).hash(&mut h);
    for v in light.to_cols_array() { v.to_bits().hash(&mut h) }
    for d in casters {
        let m = &w.materials[d.mat.0];
        if m.own_vertex() || m.billboard || changed(d.mesh.0) { return None; }
        (d.mesh.0, d.mat.0, d.opacity).hash(&mut h);
        if d.skin > 0 { w.pose_version(d.node).hash(&mut h); }
        for v in d.instance { v.to_bits().hash(&mut h) }
    }
    Some(h.finish())
}

enum ExtraView<'a> {
    Mirror(Mat4, &'a mut Vec<Draw>),
    Mask(Mat4, &'a mut Vec<Draw>),
}

fn collect_with(
    world: &World3D,
    view: Mat4,
    light: Option<Mat4>,
    stats: &mut Stats,
    extra_view: Option<ExtraView<'_>>,
    mut observe: impl FnMut(usize, &Node, Mat4, bool) -> bool,
) -> (Vec<Draw>, Vec<Draw>) {
    let eye = world.camera.eye;
    let lighting = world.active_lights();
    let palette = world.palette.borrow();
    let main_planes = planes(view);
    let mut extra = extra_view.map(|view| match view {
        ExtraView::Mirror(vp, draws) => (planes(vp), draws, true),
        ExtraView::Mask(vp, draws) => (planes(vp), draws, false),
    });
    // Oblique water clipping replaces original far plane. Keep that depth
    // bound too, reflected around y=h. Mask and probe cameras stay independent.
    let mirror_far = world.visibility_distance
        .filter(|d| d.is_finite() && *d > world.camera.near)
        .and(world.active_mirror()).map(|h| {
            let p = main_planes[5];
            Vec4::new(p.x, -p.y, p.z, p.w + 2. * h * p.y)
        });
    let shadow_planes = light.map(planes);
    let near_planes = light.map_or([None; 2], |l| near_shadows::places(world, view, l).map(|p| p.map(|p| planes(near_shadows::matrix(l, p)))));
    let mut transforms: Vec<(Mat4, bool)> = Vec::with_capacity(world.nodes.len());
    let mut main = Vec::new();
    let mut shadow = Vec::new();
    for (index, n) in world.nodes.iter().enumerate() {
        let (parent, visible) = n.parent.map_or((Mat4::IDENTITY, true), |p| transforms[p.0]);
        let matrix = parent * n.local;
        transforms.push((matrix, visible && n.visible));
        let enabled = world.feature_enabled(n.effect);
        // observe runs for every node (selections pass from parent to child); a prepared state is
        // listed a slice of its nodes per frame.
        if !observe(index, n, matrix, enabled && visible && n.visible) || !enabled
            || world.list_range.as_ref().is_some_and(|r| !r.contains(&index))
        {
            continue;
        }
        let Some((mesh, mat)) = n.geometry_at(matrix, eye) else {
            continue;
        };
        let m = &world.meshes[mesh.0];
        // An emitter with nothing in the air (`advance_particles`).
        let idle = n.data.w > 0.5 && n.effect == WorldFeatures3D::PARTICLES && !world.list_all;
        if !visible || !n.visible || m.range.is_empty() || idle {
            continue;
        }
        let skin::Placed { matrix, center, radius, half, skin, model } = world.placed(&palette, n, (mesh, mat), matrix);
        let mut data = [0.; 24];
        data[..16].copy_from_slice(&model);
        data[16..20].copy_from_slice(&n.tint.to_array());
        data[20..].copy_from_slice(&n.data.to_array());
        let distance = center.distance_squared(eye);
        let mut opacity = 255;
        // A prepare_state copy asks for the normal pipelines; fade variants come from fade_materials.
        if n.cull && !world.list_all && n.fade_start < n.max_distance && n.max_distance.is_finite() {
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
        let draw = |opacity, lights| Draw {
            node:NodeId(index),
            mesh,
            mat,
            instance: data,
            distance,
            opacity,
            lights,
            skin,
            near: 0,
        };
        // Asked once per listed node, however many views list it.
        let mut reaching = None;
        let mut lights = || *reaching.get_or_insert_with(||
            lighting.reaching(n, &world.materials[mat.0], matrix, center, radius, half));
        // Preserve existing range and fade distances. Vertex displacement and billboards
        // can move outside model-space bounds, so retain their original sphere test.
        // A prepare_state copy lists every visible node, in view and range or not.
        let cull = n.cull && !world.list_all;
        let visible_in = |planes: &[Vec4; 6]| {
            if !cull { return true; }
            if !inside(planes, center, radius) { return false; }
            let material = &world.materials[mat.0];
            if material.own_vertex() || material.billboard { return true; }
            box_visible(planes, center, matrix, half)
        };
        // Selective mirror and its exclusion mask share transforms, not frusta.
        let in_range = !cull || (opacity > 0 && distance <= (radius + n.max_distance).powi(2));
        if let Some((v, list, mirror)) = &mut extra {
            let m = &world.materials[mat.0];
            if in_range && (!*mirror || (m.reflected && m.blend == Blend::Opaque))
                && (!*mirror || !cull || mirror_far.is_none_or(|p| p.dot(center.extend(1.)) >= -radius))
                && visible_in(v) {
                list.push(draw(opacity, lights()));
            }
        }
        if in_range && visible_in(&main_planes) {
            main.push(draw(opacity, lights()));
            stats.visible += 1
        } else {
            stats.culled += 1
        }
        // Test against the light's own frustum, including off-camera casters.
        // The sphere alone admits long, narrow meshes entirely outside the map.
        if n.casts_shadow && shadow_planes.as_ref().is_some_and(visible_in) {
            let near = near_planes.iter().enumerate().map(|(i, p)| (p.as_ref().is_some_and(visible_in) as u8) << i).sum();
            shadow.push(Draw { near, ..draw(255, 0) })
        }
    }
    sort_view(world, &mut main);
    shadow.sort_unstable_by_key(|d| (d.mat, d.mesh, d.skin));
    (main, shadow)
}

/// The order of a view: 0 opaque, 1 marks, 2 opaque fading with distance, 3 blended. Screen
/// reflections go over the first two: paint on a wet road mirrors like the road it lies on.
fn layer(w: &World3D, d: &Draw) -> u8 {
    let blended = w.materials[d.mat.0].blend != Blend::Opaque;
    if blended && d.opacity == 255 && w.nodes[d.node.0].mark && w.screen_reflections.is_some() && w.feature_enabled(WorldFeatures3D::SSR) {
        1
    } else if blended {
        3
    } else if d.opacity < 255 {
        2
    } else {
        0
    }
}

fn sort_view(world: &World3D, main: &mut [Draw]) {
    main.sort_by(|a, b| {
        let key = |d: &Draw| {
            let m = &world.materials[d.mat.0];
            (layer(world, d), m.order)
        };
        key(a).cmp(&key(b)).then_with(|| {
            if key(a).0 != 0 {
                b.distance.total_cmp(&a.distance)
            } else {
                (a.mat, a.mesh).cmp(&(b.mat, b.mesh))
            }
        })
    });
}
pub(crate) struct Batch<'a> {
    pub mesh: MeshId,
    pub mat: MaterialId,
    pub opacity: u8,
    pub key: Key,
    /// Point lights in `values` (a bit each): draws of one material can differ in nothing else.
    pub lights: u16,
    /// `Draw::skin` of all of them.
    pub skin: u32,
    pub instances: &'a [Instance],
    pub values: &'a [(&'a str, Uniform)],
}
#[cfg(test)]
pub(crate) fn batches(
    w: &World3D,
    draws: &[Draw],
    vp: Mat4,
    light: Mat4,
    depth: bool,
    mirror: bool,
    s: &mut Stats,
    emit: impl FnMut(Batch, &mut Stats) -> Result<(), String>,
) -> Result<(), String> {
    batches_at(w, draws, vp, light, depth, if mirror { w.active_mirror() } else { None }, s, emit)
}
/// Materials of the distant LODs and planar meshes of visible nodes (a prepared state lists them all); `casters`:
/// only nodes that cast a shadow (the sun's shadow pass).
#[cfg(any(target_os = "android", test))]
pub(crate) fn distant_materials(w: &World3D, casters: bool) -> Vec<(MaterialId, bool)> {
    let mut ids: Vec<_> = w.nodes.iter().filter(|n| n.visible && (!casters || n.casts_shadow))
        .flat_map(|n| n.distant.as_ref().map(|l| l.geometry).into_iter().chain(n.planar.filter(|_| !casters)).map(|g| (g.1, w.is_skinned(n, g)))).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
/// Opaque distance fades use constant-alpha blending and disable depth writes.
/// Include distant LOD even if current camera cannot see it yet.
#[cfg(any(target_os = "android", world_metal, test))]
pub(crate) fn fade_materials(w: &World3D) -> Vec<(MaterialId, bool)> {
    let mut seen = vec![[false; 2]; w.materials.len()];
    let mut ids = Vec::new();
    for n in &w.nodes {
        if !n.cull || !n.max_distance.is_finite() || !(n.fade_start < n.max_distance) {
            continue;
        }
        for g in n.geometry.into_iter().chain(n.distant.as_ref().map(|lod| lod.geometry)) {
            let (id, skinned) = (g.1, w.is_skinned(n, g));
            let seen = &mut seen[id.0][skinned as usize];
            if !*seen && w.materials[id.0].blend == Blend::Opaque {
                *seen = true;
                ids.push((id, skinned));
            }
        }
    }
    ids
}
/// Include distant LODs but never pair a non-caster's custom vertex shader
/// with the shadow fragment shader during pipeline preparation. Each with whether it casts a
/// shadow and whether joints move it (`skinned`).
pub(crate) fn material_uses(w: &World3D) -> impl Iterator<Item = (&Material3D, bool, bool)> {
    w.nodes.iter().filter(move |n| w.feature_enabled(n.effect)).flat_map(move |node| {
        node.geometry.into_iter()
            .chain(node.distant.as_ref().map(|lod| lod.geometry))
            .map(move |g| (g, true))
            .chain(node.planar.map(|g| (g, false)))
            .map(move |(g, casts)| (&w.materials[g.1.0], casts && w.shadow.is_some() && node.casts_shadow, w.is_skinned(node, g)))
    })
}

/// `VS` for a skinned draw, and the same with `P` where the point was in the last frame (object
/// motion blur). The position comes from up to four joints of the window in `u_joints`, three rows
/// each; the instance's matrix holds where this frame's and the last frame's joints start.
fn skinned_vs(motion: bool) -> &'static str {
    static TEXT: std::sync::OnceLock<[String; 2]> = std::sync::OnceLock::new();
    &TEXT.get_or_init(|| [false, true].map(|motion| {
        let mut t = VS.replace("\r\n", "\n");
        let mut put = |from: &str, to: &str| {
            assert!(t.contains(from), "standard.vert changed: {from}");
            t = t.replacen(from, to, 1);
        };
        // Passes that draw a surface again (reflections, blur) test for equal depth.
        put("#version 330 core\n", "#version 330 core\ninvariant gl_Position;\n");
        put("uniform mat4 vp;\n", "layout(location=6) in vec4 attribute2;\nlayout(location=7) in vec4 attribute3;\nuniform mat4 vp;\nuniform vec4 u_joints[1024];\n");
        put("void main(){\n", concat!(
            "vec4 jointRow(int first,int row){\n",
            "    ivec4 j=ivec4(attribute2)*3+first+row;\n",
            "    return u_joints[j.x]*attribute3.x+u_joints[j.y]*attribute3.y+u_joints[j.z]*attribute3.z+u_joints[j.w]*attribute3.w;\n",
            "}\n",
            "vec3 jointPoint(int first){\n",
            "    vec4 p=vec4(position,1.);\n",
            "    return vec3(dot(jointRow(first,0),p),dot(jointRow(first,1),p),dot(jointRow(first,2),p));\n",
            "}\n",
            "void main(){\n"));
        put("    vec4 point=model*vec4(position,1.);\n", "    int joints=int(model[0].w);\n    vec4 point=vec4(jointPoint(joints),1.);\n");
        put("        N=transpose(inverse(mat3(model)))*normal;\n", concat!(
            "        vec3 a=jointRow(joints,0).xyz,b=jointRow(joints,1).xyz,c=jointRow(joints,2).xyz;\n",
            "        vec3 bc=cross(b,c);\n",
            "        N=vec3(dot(bc,normal),dot(cross(c,a),normal),dot(cross(a,b),normal))*(dot(a,bc)<0.?-1.:1.);\n"));
        if motion {
            put("    P=point.xyz;", "    P=jointPoint(int(model[1].w));");
        }
        t
    }))[motion as usize]
}

/// The built-in stages (`sksl.rs` writes an app's hooks into them), the skinned vertex stage, and
/// the motion filter of a picture.
pub(crate) fn standard() -> &'static str {
    FS
}

pub(crate) fn standard_vertex() -> &'static str {
    VS
}

pub(crate) fn skinned_vertex(motion: bool) -> &'static str {
    skinned_vs(motion)
}

pub(crate) fn moving_sample() -> String {
    let start = FS.find("vec4 movingSample(").expect("standard.frag");
    let end = FS[start..].find("\n}").expect("standard.frag") + start + 2;
    FS[start..end].replace("\r\n", "\n")
}

/// `key` for skinned draws when `on`; keys with a vertex stage of their own stay.
pub(crate) fn skinned(key: Key, on: bool) -> Key {
    let motion = key.1 == object_motion::KEY.1;
    match on.then(|| super::sksl::skinned_vertex(key.0, motion)).flatten() {
        Some(vs) => (vs, key.1),
        None if on && key.0 == VS => (skinned_vs(motion), key.1),
        None => key,
    }
}

pub(crate) fn material_key(w:&World3D,m:&Material3D,depth:bool)->Key{
    let fs=if w.local_environment.is_some() && m.shading==Shading::MetallicRoughness { ENV_FS } else { FS };
    let (vs,fs)=m.shader.as_ref().and_then(|s| s.stages(m,fs)).unwrap_or((VS,fs));
    (m.vertex.unwrap_or(vs), if depth { DEPTH } else { variant(m.fragment.unwrap_or(fs), world_shadow_grid(w), world_options(w) | fades(m) | maps(m) | if w.active_hdr() { 0 } else { looks(w) }) })
}

/// The text of `fs` (one with `standard.frag`'s `WORLD_SPEC` block) with the switches the draw
/// uploads built in as constants: texture switches, shading, shadow, cube, and whether clearcoat,
/// point lights (in the world) and wetness are on. Read from `values` (last value of a name wins, as the uniform
/// writer), so the constants equal what the general program would read. `None` for texts without
/// the block or when a switch is not uploaded. Each text is made once per (text, switches).
pub(crate) fn specialised(fs: &'static str, values: &[(&str, Uniform)]) -> Option<&'static str> {
    const NAMES: [&str; 15] = ["hasLightField", "hasDetail", "hasWear", "hasDecal", "hasNormal", "hasMR",
        "hasBase", "hasAO", "hasEmission", "hasCube", "hasShadow", "shading", "clearcoatParams", "worldHasLights", "wetParams"];
    thread_local! {
        static BLOCK: std::cell::RefCell<HashMap<(usize, usize), bool>> = Default::default();
        static MADE: std::cell::RefCell<HashMap<(usize, usize, u32), &'static str>> = Default::default();
    }
    let id = (fs.as_ptr() as usize, fs.len());
    if !BLOCK.with_borrow_mut(|b| *b.entry(id).or_insert_with(|| fs.contains("#ifdef WORLD_SPEC"))) {
        return None;
    }
    let mut v = [None; 15];
    for (name, value) in values {
        if let Some(i) = NAMES.iter().position(|n| n == name) {
            v[i] = Some(match value {
                Uniform::Int(x) if i == 11 => (*x as u32).min(3),
                Uniform::Int(x) => (*x != 0) as u32,
                Uniform::Vec2(x) => (*x != [0.; 2]) as u32,
                Uniform::Vec4(x) => (*x != Vec4::ZERO) as u32,
                _ => return None,
            });
        }
    }
    let mut mask = 0u32;
    for (i, b) in v.iter().enumerate() {
        let b = (*b)?;
        mask |= if i == 11 { b << 11 } else if i > 11 { b << (i + 1) } else { b << i };
    }
    Some(MADE.with_borrow_mut(|made| {
        *made.entry((id.0, id.1, mask)).or_insert_with(|| {
            let bit = |i: u32| (mask >> i) & 1 == 1;
            let defines = format!(
                "#define WORLD_SPEC\n#define WS_LF {}\n#define WS_DETAIL {}\n#define WS_WEAR {}\n#define WS_DECAL {}\n#define WS_NORMAL {}\n#define WS_MR {}\n#define WS_BASE {}\n#define WS_AO {}\n#define WS_EMIT {}\n#define WS_CUBE {}\n#define WS_SHADOW {}\n#define WS_SHADING {}\n#define WS_COAT {}\n#define WS_LIGHTS {}\n#define WS_WET {}\n",
                bit(0), bit(1), bit(2), bit(3), bit(4), bit(5), bit(6), bit(7), bit(8), bit(9), bit(10),
                (mask >> 11) & 3, bit(13) as i32, bit(14) as i32, bit(15) as i32,
            );
            let t = match fs.split_once('\n') {
                Some((first, rest)) if first.starts_with("#version") => format!("{first}\n{defines}{rest}"),
                _ => format!("{defines}{fs}"),
            };
            Box::leak(t.into_boxed_str())
        })
    }))
}

/// Shader options a world draws with (`SPOTS`): code for an option that is off is not in the
/// shader at all, so a world without it runs the same program as before the option existed.
pub(crate) fn world_options(w: &World3D) -> u16 {
    (if w.active_lights().has_spots() { SPOTS } else { 0 }) | (if w.sky.is_some() { SKY } else { 0 }) | (if w.active_ambient().is_some() { AMBIENT } else { 0 }) | (if w.active_hdr() { HDR } else { 0 }) | if w.active_near_shadows().is_some() { NEAR } else { 0 }
}

/// `FADE` for a blended material with depth_fade.
pub(crate) fn fades(m: &Material3D) -> u16 {
    if m.depth_fade > 0. && m.blend != Blend::Opaque { FADE } else { 0 }
}

/// The color look of a world (`World3D::set_color_look`), after any material's own `main`.
pub(crate) fn looks(w: &World3D) -> u16 {
    match w.color_look { None => 0, Some(l) if l.table.is_none() => LOOK, _ => LOOK | TABLE }
}

/// How a material reads its maps: `UV2` for occlusion on the second UV set, `SRGB` for color maps
/// to decode; `GLASS` for thin glass, `CUTOUT` for an alpha cutoff.
fn maps(m: &Material3D) -> u16 {
    let has = |name| m.textures.contains_key(name);
    (if m.occlusion_uv2 && has("aoMap") { UV2 } else { 0 })
        | if m.srgb_maps && (has("baseMap") || has("emissiveMap")) { SRGB } else { 0 }
        | if m.thin_glass && m.blend == Blend::Alpha && m.shading == Shading::MetallicRoughness { GLASS } else { 0 }
        | if m.alpha_cutoff > 0. { CUTOUT } else { 0 }
}

/// The fog program of a world (`RAY`, with spot shafts when the world has spots).
pub(crate) fn ray_key(w: &World3D) -> Key {
    (volume_pass::RAY.0, variant(volume_pass::RAY.1, 2, world_options(w)))
}

/// Spot lights: `WORLD_SPOTS` in standard.frag and volume.frag.
pub(crate) const SPOTS: u16 = 1;
/// Soft depth fade: `WORLD_DEPTH_FADE` in standard.frag and particles.frag.
pub(crate) const FADE: u16 = 2;
/// Occlusion on the second UV set: `WORLD_UV2` in standard.frag.
pub(crate) const UV2: u16 = 4;
/// Color maps in sRGB: `SRGB_BASE_MAP` and `SRGB_EMISSIVE_MAP` in standard.frag.
pub(crate) const SRGB: u16 = 8;
/// Thin glass (`Material3D::thin_glass`): `WORLD_GLASS` in standard.frag.
pub(crate) const GLASS: u16 = 16;
/// A world lit by a sky picture (`World3D::set_sky`): `WORLD_SKY` in standard.frag.
pub(crate) const SKY: u16 = 32;
/// A color look: look.glsl after the text's own `main`, for every text that writes a color.
pub(crate) const LOOK: u16 = 64;
/// The look's color table: `WORLD_LOOK_TABLE` in look.glsl.
pub(crate) const TABLE: u16 = 128;
/// Ambient occlusion (`World3D::ambient_occlusion`): `WORLD_AMBIENT` in standard.frag.
pub(crate) const AMBIENT: u16 = 256;
/// An HDR frame (`World3D::hdr`): `WORLD_HDR` in standard.frag and finish.frag.
pub(crate) const HDR: u16 = 512;
/// Near shadow maps (`World3D::near_shadows`): `WORLD_NEAR_SHADOWS` in standard.frag.
pub(crate) const NEAR: u16 = 1024;
/// A material with an alpha cutoff: `WORLD_CUTOUT` in standard.frag.
pub(crate) const CUTOUT: u16 = 2048;

/// Taps per side of World3D's shadow filter (`shadow_samples`): 1 to 4.
pub(crate) fn world_shadow_grid(w: &World3D) -> u8 {
    (w.shadow_samples.map(crate::shadow_samples_of).or_else(|| crate::shadow_samples().map(|n| n as u8)).unwrap_or(4) as f32).sqrt() as u8
}

/// `fs` with the shadow filter `grid` (taps per side, `standard.frag`'s `WORLD_SHADOW_GRID`) and
/// the shader `options` (`SPOTS`, `FADE`, `UV2`, `SRGB`, `GLASS`, `SKY`, `LOOK`, `TABLE`, `AMBIENT`, `HDR`, `NEAR`, `CUTOUT`) built in: its own text, so each is its own program in
/// every backend's cache and its loop unrolls. Only what the text uses counts; with nothing to add it is `fs` itself. With
/// `set_dynamic_shadow_grid` the filter is a uniform instead, the same picture as the unrolled
/// texts (2 x 2 keeps its four filtered comparisons).
pub(crate) fn variant(fs: &'static str, grid: u8, options: u16) -> &'static str {
    const MARK: &str = "#ifndef WORLD_SHADOW_GRID";
    const LOOP: &str = "    const int g=WORLD_SHADOW_GRID;\n";
    // 0: taps per side from `worldShadowGrid`.
    let grid = if DYNAMIC_GRID.get() { 0 } else { grid };
    if grid == 2 && options == 0 {
        return fs;
    }
    let id = (fs.as_ptr() as usize, fs.len(), grid, options);
    if let Some(t) = MADE.with_borrow(|made| made.get(&id).copied()) {
        return t;
    }
    let grid = if fs.contains(MARK) && (grid != 0 || fs.contains(LOOP)) { grid } else { 2 };
    let options = options
        & (if fs.contains("WORLD_SPOTS") { SPOTS } else { 0 }
            | if fs.contains("WORLD_DEPTH_FADE") { FADE } else { 0 }
            | if fs.contains("WORLD_UV2") { UV2 } else { 0 }
            | if fs.contains("SRGB_EMISSIVE_MAP") { SRGB } else { 0 }
            | if fs.contains("WORLD_GLASS") { GLASS } else { 0 }
            | if fs.contains("WORLD_SKY") { SKY } else { 0 }
            | if fs.contains("WORLD_AMBIENT") { AMBIENT } else { 0 }
            | if fs.contains("WORLD_HDR") { HDR } else { 0 }
            | if fs.contains("WORLD_NEAR_SHADOWS") { NEAR } else { 0 }
            | if fs.contains("WORLD_CUTOUT") { CUTOUT } else { 0 }
            | if super::look::output(fs).is_some() { LOOK | TABLE } else { 0 });
    let own = (id.0, id.1, grid, options);
    let made = MADE.with_borrow(|made| made.get(&own).copied());
    let t = if grid == 2 && options == 0 {
        fs
    } else if let Some(t) = made {
        t
    } else {
        let mut t = if options & LOOK != 0 { super::look::wrap(fs) } else { fs.to_string() };
        if grid == 0 {
            t = t
                .replacen(MARK, &format!("#define WORLD_SHADOW_GRID 0\n#define WORLD_SHADOW_GRID_0\nuniform int worldShadowGrid;\n{MARK}"), 1)
                .replacen(LOOP, "    int g=worldShadowGrid;
    if(g==2){
        float o=.75*shadowSettings.z;
        v=texture(shadowMap,vec3(q.xy+vec2(-o,-o),z))+texture(shadowMap,vec3(q.xy+vec2(o,-o),z))
         +texture(shadowMap,vec3(q.xy+vec2(-o,o),z))+texture(shadowMap,vec3(q.xy+vec2(o,o),z));
        return mix(1.,v*.25,worldShadowCoverage(q.x,q.y,q.z));
    }
", 1);
        } else if grid != 2 {
            t = t.replacen(MARK, &format!("#define WORLD_SHADOW_GRID {grid}\n#define WORLD_SHADOW_GRID_{grid}\n{MARK}"), 1);
        }
        let defines = [(SPOTS, "#define WORLD_SPOTS\n"), (FADE, "#define WORLD_DEPTH_FADE\n"), (UV2, "#define WORLD_UV2\n"),
            (SRGB, "#define SRGB_BASE_MAP\n#define SRGB_EMISSIVE_MAP\n"), (GLASS, "#define WORLD_GLASS\n"), (SKY, "#define WORLD_SKY\n"),
            (TABLE, "#define WORLD_LOOK_TABLE\n"), (AMBIENT, "#define WORLD_AMBIENT\n"), (HDR, "#define WORLD_HDR\n"), (NEAR, "#define WORLD_NEAR_SHADOWS\n"),
            (CUTOUT, "#define WORLD_CUTOUT\n")]
            .iter().filter(|(o, _)| options & o != 0).map(|(_, d)| *d).collect::<String>();
        // Right after the #version line, which must stay first.
        let at = if t.starts_with("#version") { t.find('\n').map_or(t.len(), |i| i + 1) } else { 0 };
        t.insert_str(at, &defines);
        let t: &'static str = Box::leak(t.into_boxed_str());
        BASE.with_borrow_mut(|b| b.insert(t.as_ptr() as usize, (fs, options)));
        t
    };
    MADE.with_borrow_mut(|made| {
        made.insert(own, t);
        made.insert(id, t);
    });
    t
}

/// Desktop GL without parallel shader compile (`ahead`): one program for every shadow filter, its
/// taps per side a uniform (`worldShadowGrid`), so a change of `shadow_samples` builds nothing.
/// Elsewhere each filter is its own text, its loop unrolled.
pub(super) fn set_dynamic_shadow_grid(on: bool) {
    DYNAMIC_GRID.set(on)
}

thread_local! {
    static DYNAMIC_GRID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `variant`'s texts, by their source text, grid and options.
    static MADE: std::cell::RefCell<HashMap<(usize, usize, u8, u16), &'static str>> = Default::default();
    /// The source text and options of each text `variant` made.
    static BASE: std::cell::RefCell<HashMap<usize, (&'static str, u16)>> = Default::default();
}

/// The texts of `fs` (a material's fragment key) with the filters built ahead, 4 and 9 taps
/// (`render::SHADOW_GRIDS_AHEAD`), so warmups build them with the view's own: an app switching
/// between them never builds a shader in a frame. None for a world without shadows; texts without
/// the filter give themselves.
pub(crate) fn shadow_grids_ahead(w: &World3D, fs: &'static str) -> impl Iterator<Item = &'static str> {
    // One program serves every filter (`set_dynamic_shadow_grid`): nothing to build ahead.
    let (base, options) = BASE.with_borrow(|b| b.get(&(fs.as_ptr() as usize)).copied()).unwrap_or((fs, 0));
    (w.shadow.is_some() && !DYNAMIC_GRID.get()).then(|| crate::render::SHADOW_GRIDS_AHEAD.map(|g| variant(base, g, options))).into_iter().flatten()
}
pub(crate) fn batches_at(
    w: &World3D,
    draws: &[Draw],
    vp: Mat4,
    light: Mat4,
    depth: bool,
    plane: Option<f32>,
    s: &mut Stats,
    mut emit: impl FnMut(Batch, &mut Stats) -> Result<(), String>,
) -> Result<(), String> {
    let mirror = plane.is_some();
    let air = w.active_air().map(|a| a.uniforms(w.shadow.is_some()));
    let sky = if depth { None } else { w.sky_uniforms() };
    let mut values = Vec::with_capacity(56);
    let mut data = Vec::new();
    let mut cam = w.camera;
    if let Some(y) = plane {
        cam.eye.y = 2. * y - cam.eye.y;
        cam.target.y = 2. * y - cam.target.y;
        cam.up.y = -cam.up.y;
    }
    let right = (cam.target - cam.eye).cross(cam.up).normalize();
    let up = right.cross((cam.target - cam.eye).normalize());
    let mut i = 0;
    while i < draws.len() {
        let Draw {
            mesh, mat, opacity, skin, ..
        } = draws[i];
        data.clear();
        let mut lights = 0;
        while i < draws.len()
            && draws[i].mesh == mesh
            && draws[i].mat == mat
            && draws[i].opacity == opacity
            && draws[i].skin == skin
        {
            data.push(draws[i].instance);
            lights |= draws[i].lights;
            i += 1;
        }
        if !depth && w.lighting.glow.is_some_and(|(_,id)| mat == id) {
            for item in &mut data {
                lights::billboard(item,cam.eye,vp,up,s.height);
            }
        }
        let m = &w.materials[mat.0];
        let zone = if !depth && m.fragment.is_none() && m.shading == Shading::MetallicRoughness {
            w.local_environment.as_ref()
        } else {
            None
        };
        let key = skinned(material_key(w,m,depth), skin > 0);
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
        int!("opaqueMask", (m.blend==Blend::Opaque) as i32);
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
                    && w.feature_enabled(features::CAMERA_BLUR)
                    && w.camera.ortho_height.is_none()) as i32,
            );
            int!("planarMap", 8);
            int!(
                "hasPlanar",
                (!mirror && w.active_mirror().is_some()) as i32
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
                Uniform::Vec4(Vec4::new(m.metallic, m.roughness, m.exposure, w.cube_range * w.environment_intensity.max(0.))),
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
            int!("worldShadowGrid", world_shadow_grid(w) as i32);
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
            if let Some([control, medium, tint, sun]) = air {
                set("airControl", Uniform::Vec4(control));
                set("airMedium", Uniform::Vec4(medium));
                set("airTint", Uniform::Vec4(tint));
                set("airSun", Uniform::Vec4(sun));
            } else {
                set("airControl", Uniform::Vec4(Vec4::ZERO));
            }
            set("sun", Uniform::Vec3(w.sun_direction.normalize()));
            set("sunColor", Uniform::Vec3(w.sun_color));
            set("skyLight", Uniform::Vec3(w.sky_light));
            set("groundLight", Uniform::Vec3(w.ground_light));
            // Lit particles read the two colors in the same form.
            if let Some([a, b]) = sky.or_else(|| m.uniforms.contains_key(particles::LIGHT)
                .then(|| super::sky::Skies::default().uniforms(w.sky_light, w.ground_light, 0., 0.)))
            {
                set("skyFillA", Uniform::Matrix(a));
                set("skyFillB", Uniform::Matrix(b));
                set("environmentNext", Uniform::Int(11));
            }
            set("emissive", Uniform::Vec3(m.emissive));
            set(
                "shadowAmbient",
                Uniform::Float(m.shadow_ambient.clamp(0., 1.)),
            );
            let lighting = w.active_lights();
            // `specialised` builds by the world's lights, so a passing lamp asks no new program.
            int!("worldHasLights", (lighting.count > 0) as i32);
            if lights == lighting.all() {
                lighting.uniforms(|name, value| set(name, value));
            } else {
                lighting.only(lights).uniforms(|name, value| set(name, value));
            }
            if w.color_look.is_some() {
                // The sea mirror is sampled by materials that get the look themselves. A planar mirror
                // goes over the finished surface (ssr.frag), so it brings its own.
                // ponytail: told apart by height; a planar mirror level with the sea keeps plain colors.
                for (k, v) in w.material_look(m.blend, mirror && plane == w.active_mirror()) { set(k, v) }
                int!("lookTable", 12);
            }
            set("gloss", Uniform::Float(m.gloss));
            set("reflection", Uniform::Float(m.reflectivity));
            // Upload zero too: adjacent draws may share a program with coated paint.
            set("clearcoatParams", Uniform::Vec2(if w.feature_enabled(WorldFeatures3D::CLEARCOAT) { m.clearcoat } else { [0.;2] }));
            set("wetParams", Uniform::Vec4(w.active_wetness(m)));
            if let Some(zone) = zone {
                zone.uniforms(|name, value| set(name, Uniform::Vec4(value)));
            }
        }
        let hooks = m.shader.as_ref().is_some_and(|s| s.moves());
        if depth && hooks {
            // `vertex` and `place` move the shadow as the surface: they read the same values.
            set("sun", Uniform::Vec3(w.sun_direction.normalize()));
            set("sunColor", Uniform::Vec3(w.sun_color));
            set("skyLight", Uniform::Vec3(w.sky_light));
        }
        if !depth || hooks {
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
                lights: if depth { 0 } else { lights },
                skin,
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
// Camera motion restores opaque alpha after main pass packs depth into it.
// Finish can do that job when projection is unchanged. Object blur runs earlier.
#[cfg(any(not(world_metal), test))]
fn camera_pass(w: &World3D, previous: Option<(Mat4, Vec3, f32)>, vp: Mat4) -> bool {
    if w.camera.ortho_height.is_some() { return false; }
    if !w.blurs_camera() { return false; }
    if w.heat_haze.iter().any(Option::is_some) { return true; }
    w.shutter > 0. && (previous.is_none_or(|(last, _, _)| last != vp)
        || (w.volume_settings().is_none() && w.finishing().is_none()))
}

pub(crate) fn motion(
    w: &World3D,
    previous: Option<(Mat4, Vec3, f32)>,
    vp: Mat4,
    aspect: f32,
    mut set: impl FnMut(&str, &Uniform),
) {
    let cam = w.render_camera();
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
    let mut ends = Vec4::ONE;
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
        (ends[2 * i], ends[2 * i + 1]) = (a.w, b.w);
    }
    // Longest streak is 19 texels. Phones keep three taps a side: their streaks are a few points long.
    // ponytail: by platform, a phone's browser counts as a computer; needs the quality level if one turns shutter on there.
    jets[1].w = if cfg!(any(target_os = "android", target_os = "ios")) { 3. } else { 10. };
    set(
        "jets",
        &Uniform::Matrix(Mat4::from_cols(jets[0], jets[1], jets[2], jets[3])),
    );
    set("jetEnds", &Uniform::Vec4(ends));
    set("jetCamera", &Uniform::Vec3(Vec3::new(cam.near, cam.far, 0.)));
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
pub(crate) static MOTION: Key = (include_str!("motion.vert"), include_str!("motion.frag"));

#[cfg(not(world_metal))]
impl Resources {
    unsafe fn pass(
        &mut self,
        g: &Context,
        w: &World3D,
        draws: &[Draw],
        vp: Mat4,
        light: Mat4,
        depth: bool,
        plane: Option<f32>,
        s: &mut Stats,
    ) -> Result<(), String> {
        // Skia and other passes can change GL state between passes.
        let mut bound_program = None;
        let mut bound_material = None;
        let mut probe_bound = false;
        let mut textures = [None; 6];
        let mut raster = None;
        let mut window = 0;
        // Specialised programs (`World3D::specialized_shaders`) in the main pass, per material.
        let spec_on = !depth && plane.is_none() && self.ahead.spec_on(w);
        let mut spec_text: HashMap<usize, Option<&'static str>> = HashMap::new();
        unsafe {
            let mirror = plane.is_some();
            batches_at(w, draws, vp, light, depth, plane, s, |batch, s| {
                let Batch {
                    mesh,
                    mat,
                    opacity,
                    key,
                    lights,
                    skin,
                    instances: data,
                    values,
                } = batch;
                let m = &w.materials[mat.0];
                if skin > 0 && window != skin {
                    bind_joints(g, self.joints, skin);
                    window = skin;
                }
                if bound_material != Some((mat, lights, skin > 0)) {
                    // Capture is temporarily removed during face passes, avoiding feedback.
                    let receiver = w.active_probe().filter(|_| self.capture.as_ref().is_some_and(|c| c.ready)
                        && !depth && !mirror && m.probe_strength > 0.
                        && m.shading == Shading::MetallicRoughness);
                    let mut key = key;
                    if spec_on && let Some(fs) = *spec_text.entry(mat.0).or_insert_with(|| specialised(key.1, values)) {
                        let sk = (key.0, fs);
                        let cache = if receiver.is_some() { &self.probe_programs } else { &self.programs };
                        if cache.contains_key(&ProgramId::from(sk)) {
                            key = sk;
                        } else {
                            self.ahead.want((ProgramId::from(sk), receiver.is_some()), sk);
                        }
                    }
                    let programs = if receiver.is_some() { &mut self.probe_programs } else { &mut self.programs };
                    // Refused by the driver: this material's objects are left out.
                    let Ok(p) = built(g, w, programs, key, receiver.is_some()) else { return Ok(()) };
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
                    if let Some(cam) = self.capture_camera {
                        let right = (cam.target - cam.eye).cross(cam.up).normalize();
                        uniform(g, p, "eye", &Uniform::Vec3(cam.eye));
                        uniform(g, p, "cameraRight", &Uniform::Vec3(right));
                        uniform(g, p, "cameraUp", &Uniform::Vec3(cam.up));
                        uniform(g, p, "hasPlanar", &Uniform::Int(0));
                        for (k, v) in w.material_look(m.blend, true) { uniform(g, p, k, &v) }
                        uniform(g, p, "scenery", &Uniform::Int(0));
                        if let Some(air) = w.active_air() {
                            uniform(g, p, "airControl", &Uniform::Vec4(air.uniforms(false)[0]));
                        }
                    }
                    // Only fading materials have the fade program; every pass sets it there (a
                    // program keeps its last value across passes).
                    if fades(m) != 0 {
                        let fade = self.fade_depth.filter(|_| !depth && !mirror);
                        uniform(g, p, "depthFade", &Uniform::Float(fade.map_or(0., |_| m.depth_fade)));
                        if let Some(camera) = fade {
                            uniform(g, p, "opaqueDepthMap", &Uniform::Int(10));
                            uniform(g, p, "depthCamera", &Uniform::Vec3(camera));
                        }
                    }
                    if let Some(near) = self.near.as_ref().filter(|_| !depth) {
                        uniform(g, p, "nearShadowMap", &Uniform::Int(14));
                        uniform(g, p, "nearShadowA", &Uniform::Vec3(near.places[0]));
                        uniform(g, p, "nearShadowB", &Uniform::Vec3(near.places[1]));
                    }
                    // Every pass of a world with ambient occlusion sets it: only the main one has it on.
                    if !depth && w.active_ambient().is_some() {
                        let (camera, scale) = self.ambient.filter(|_| !mirror).unwrap_or_default();
                        uniform(g, p, "ambientMap", &Uniform::Int(13));
                        uniform(g, p, "ambientCamera", &Uniform::Vec4(camera));
                        uniform(g, p, "ambientScale", &Uniform::Vec2(scale));
                    }
                    if let Some(probe) = receiver {
                        if !probe_bound {
                            self.capture.as_ref().unwrap().bind(g);
                            probe_bound = true;
                        }
                        uniform(g, p, "dynamicCube", &Uniform::Int(9));
                        uniform(g, p, "probeBounds", &Uniform::Vec4(probe.center.extend(probe.radius)));
                        uniform(g, p, "probeParams", &Uniform::Vec2([m.probe_strength, (probe.size as f32).log2()]));
                    }
                    bound_material = Some((mat, lights, skin > 0));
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
                // The view's depth draws the main pass's instances: one stream for both.
                b.draw_instances(g, w, mesh, mat, depth && !self.prepass, data, s)?;
                Ok(())
            })?;
            g.blend_color(0., 0., 0., 0.);
            Ok(())
        }
    }
}
#[cfg(not(world_metal))]
unsafe fn reset_after_frame(g: &Context) {
    unsafe {
        g.bind_vertex_array(None);
        g.bind_buffer(gl::ARRAY_BUFFER, None);
        g.bind_buffer_base(gl::UNIFORM_BUFFER, 0, None);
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
    }
}

/// Whether the context draws into half-float colors: desktop GL does, WebGL2 and GLES say so.
/// Without them an HDR world draws the picture it has without HDR.
#[cfg(not(world_metal))]
fn draws_floats(g: &Context) -> bool {
    !g.version().is_embedded || g.supported_extensions().iter().any(|e| e.ends_with("color_buffer_float") || e.ends_with("color_buffer_half_float"))
}

#[cfg(not(world_metal))]
fn supports_two(g: &Context) -> bool {
    // GL may round 2 up to 4. Probe both target formats once per context.
    unsafe {
        let Ok(rb) = g.create_renderbuffer() else { return false };
        g.bind_renderbuffer(gl::RENDERBUFFER, Some(rb));
        let exact = [gl::RGBA8, gl::DEPTH_COMPONENT24].into_iter().all(|format| {
            g.renderbuffer_storage_multisample(gl::RENDERBUFFER, 2, format, 1, 1);
            g.get_renderbuffer_parameter_i32(gl::RENDERBUFFER, gl::RENDERBUFFER_SAMPLES) == 2
        });
        g.bind_renderbuffer(gl::RENDERBUFFER, None);
        g.delete_renderbuffer(rb);
        exact
    }
}

#[cfg(not(world_metal))]
impl Renderer {
    /// A frame; when the driver refuses an effect's shader, drawn again without that effect.
    unsafe fn frame(&mut self, w: &World3D, size: ISize, aspect: f32, s: &mut Stats) -> Result<u32, String> {
        let fresh = *s;
        loop {
            let refused = w.refused.features();
            let result = unsafe { self.frame_once(w, size, aspect, s) };
            if result.is_ok() || w.refused.features() == refused {
                return result;
            }
            unsafe { reset_after_frame(&self.ctx) };
            *s = fresh;
        }
    }
    unsafe fn frame_once(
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
            #[cfg(any(windows, mac_gl, target_os = "linux"))]
            if !g.version().is_embedded {
                g.disable(gl::FRAMEBUFFER_SRGB);
                g.enable(gl::MULTISAMPLE);
            }
            g.disable(gl::SAMPLE_ALPHA_TO_COVERAGE);
            g.blend_equation(gl::FUNC_ADD);
            g.color_mask(true, true, true, true);
            g.depth_mask(true);
            g.depth_func(gl::LEQUAL);
            g.clear_depth_f32(1.);
            g.cull_face(gl::BACK);
            g.front_face(gl::CCW);
            r.upload(g, w, s)?;
            let vp = w.render_camera().view_projection(aspect);
            let light = w.shadow.map(|sh| sh.matrix(w.sun_direction.normalize()));
            let probe = match w.active_probe() {
                Some(p) if !p.roots.is_empty() && p.center.is_finite() => {
                    Some((&mut r.selection, p))
                }
                _ => {
                    if r.selection.initialized() {
                        r.selection = Selection::default();
                    }
                    None
                }
            };
            let (draws, casters, objects) = collect_scene(w, vp, light, s, probe);
            {
                let palette = w.palette.borrow();
                if !palette.rows.is_empty() && r.joints.is_none_or(|(_, held)| held != palette.revision) {
                    let buffer = match r.joints {
                        Some((b, _)) => b,
                        None => g.create_buffer()?,
                    };
                    g.bind_buffer(gl::UNIFORM_BUFFER, Some(buffer));
                    g.buffer_data_u8_slice(gl::UNIFORM_BUFFER, bytes(&palette.rows), gl::STREAM_DRAW);
                    r.joints = Some((buffer, palette.revision));
                    s.uploads += palette.rows.len() * 16;
                }
            }
            let (x, y) = (size.width, size.height);
            let samples = match w.requested_samples() {
                4 => self.samples,
                2 if self.samples >= 2 && *self.exact_two.get_or_insert_with(|| supports_two(g)) => 2,
                _ => 1,
            };
            let format = if w.active_hdr() && *self.float_frames.get_or_insert_with(|| draws_floats(g)) { gl::RGBA16F } else { gl::RGBA8 };
            if r.target.as_ref().is_none_or(|t| t.size != (x, y, samples) || t.format != format) {
                if let Some(old) = r.target.take() {
                    old.free(g)
                }

                r.target = Some(Target::new(g, (x, y, samples), format)?);
                r.previous=None;
            }
            // WebGL validates comparison samplers before evaluating uniform branches.
            let shadow_size = w.shadow.map_or(1, |sh| sh.resolution);
            if r.shadow.as_ref().map(|t| t.size) != Some(shadow_size) {
                if let Some(old) = r.shadow.take() {
                    old.free(g)
                }
                if !(1..=g.get_parameter_i32(gl::MAX_TEXTURE_SIZE)).contains(&shadow_size) {
                    return Err("invalid shadow map size".into());
                }
                r.shadow = Some(Shadow::new(g, shadow_size)?);
                r.shadow_key = None;
                if w.shadow.is_none() {
                    g.clear(gl::DEPTH_BUFFER_BIT);
                }
            }
            // Attachment creation uses unit 0. WebGL validates even inactive material samplers.
            g.active_texture(gl::TEXTURE0);
            g.bind_texture(gl::TEXTURE_2D, None);
            // Allocate before issuing shadow, reflection or main draws. On WebGL,
            // framebuffer validation can otherwise wait for all earlier passes.
            let ssr_settings = ssr::active(w, &draws);
            r.objects.update(w,&draws,vp,&mut r.previous,(x,y));
            let needs_motion = camera_pass(w, r.previous, vp);
            r.camera_moved = needs_motion;
            let target = r.target.as_mut().unwrap();
            if needs_motion && target.post.is_none() {
                target.post = Some(finish::surface_of(g, x, y, format)?);
            }
            let fx = w.finishing();
            let volume = w.volume_settings();
            if let Some(fog) = volume {
                volume_pass::prepare(g, target, fog)?;
            }
            if w.smaa_on(samples as u32) {
                if target.smaa.is_none() { target.smaa = Some(smaa::Buffers::new(g, x, y)?); }
            } else if let Some(aa) = target.smaa.take() { aa.free(g); }
            if w.sharpening().is_some() {
                if target.sharpen.is_none() { target.sharpen = Some(finish::surface(g, x, y)?); }
            } else if let Some(p) = target.sharpen.take() { finish::free_surface(g, p); }
            let occlusion = w.active_ambient();
            if occlusion.is_some() {
                if target.ambient.is_none() { target.ambient = Some(ambient::Buffers::new(g, x, y)?); }
            } else if let Some(ao) = target.ambient.take() { ao.free(g); }
            if fx.is_some() || volume.is_some() {
                target.finish.prepare(g, x, y, fx.is_some_and(|f| f.bloom > 0.), w.active_hdr(), format)?;
            }
            let fade = draws.iter().any(|d| { let m = &w.materials[d.mat.0]; m.depth_fade > 0. && m.blend != Blend::Opaque });
            if target.scene_copy.is_none() && (ssr_settings.is_some() || r.objects.enabled() || fade
                || volume.is_some() || fx.is_some_and(|f| f.blur_pixels > 0.) || w.hazes()) {
                target.scene_copy = Some(ssr::SceneCopy::new(g, x, y, format)?);
            }
            let planar = r.prepare_planar(g, w, &draws, vp, (x, y), ssr_settings.is_some())?;
            if w.active_mirror().is_some() {
                let d = w.mirror_divisor.max(1) as i32;
                let dims = ((x / d).max(1), (y / d).max(1), 1);
                if r.mirror.as_ref().is_none_or(|t| t.size != dims) {
                    if let Some(old) = r.mirror.take() {
                        old.free(g)
                    }
                    r.mirror = Some(Target::new(g, dims, gl::RGBA8)?);
                    g.bind_texture(gl::TEXTURE_2D, None);
                }
            }
            g.bind_texture(gl::TEXTURE_2D, None);
            // A still sun over still casters: last frame's map is this frame's.
            let sun_key = light.and_then(|l| sun_shadow_key(w, l, &casters, |m| r.changed_meshes.contains(&m)));
            let keep_sun = !w.warming_shaders() && sun_key.is_some() && sun_key == r.shadow_key;
            r.shadow_key = sun_key;
            if let (Some(t), Some(light_vp), false) = (&r.shadow, light, keep_sun) {
                g.active_texture(gl::TEXTURE7);
                g.bind_texture(gl::TEXTURE_2D, None);
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(t.fbo));
                g.viewport(0, 0, t.size, t.size);
                g.clear(gl::DEPTH_BUFFER_BIT);
                r.pass(
                    g,
                    w,
                    &casters,
                    light_vp,
                    Mat4::IDENTITY,
                    true,
                    None,
                    s,
                )?;
            }
            r.draw_near(g, w, &casters, vp, light, s)?;
            g.active_texture(gl::TEXTURE6);
            // Never an empty cube unit: macOS GL warns about it on every draw that declares the
            // sampler, even when hasCube keeps the shader from reading it.
            let base = match r.cube {
                Some(c) => c.0,
                None => r.blank_cube(g)?,
            };
            let slots = w.sky_slots();
            let slot = |i: usize| slots.and_then(|s| s[i]).and_then(|s| r.skies.iter().find(|t| t.0 == s.id)).map_or(base, |t| t.1);
            g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(slot(0)));
            if slots.is_some() {
                g.active_texture(gl::TEXTURE11);
                g.bind_texture(gl::TEXTURE_CUBE_MAP, Some(slot(1)));
            }
            if let Some(table) = w.look_table() {
                g.active_texture(gl::TEXTURE12);
                g.bind_texture(gl::TEXTURE_2D, Some(r.maps[table.0]));
            }
            g.active_texture(gl::TEXTURE7);
            g.bind_texture(gl::TEXTURE_2D, r.shadow.as_ref().map(|t| t.depth));
            if w.active_probe().is_some() || r.capture.is_some() {
                r.capture_probe(g, w, light.unwrap_or_default(), s)?;
            }
            g.active_texture(gl::TEXTURE8);
            g.bind_texture(gl::TEXTURE_2D, None);
            let subjects = r.capture_planar(g, w, planar, light.unwrap_or_default(), s)?;
            g.active_texture(gl::TEXTURE8);
            if let Some(h) = w.active_mirror() {
                let d = w.mirror_divisor.max(1) as i32;
                let dims = ((x / d).max(1), (y / d).max(1), 1);
                let reflected = mirror_projection(vp, h);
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
                    Some(h),
                    s,
                );
                g.front_face(gl::CCW);
                result?;
                g.active_texture(gl::TEXTURE8);
                g.bind_texture(gl::TEXTURE_2D, Some(r.mirror.as_ref().unwrap().color));
            } else if w.mirror_y.is_none() {
                if let Some(old) = r.mirror.take() { old.free(g); }
            }
            if let Some(a) = occlusion { r.draw_ambient(g, w, &draws, vp, a, s)?; }
            let target = r.target.as_ref().unwrap();
            let fb = target.ms.map_or(target.fbo, |ms| ms.0);
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
            g.viewport(0, 0, x, y);
            let clear = w.clear_color();
            g.clear_color(clear.x, clear.y, clear.z, 1.);
            g.depth_mask(true);
            g.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            // Resolve opaque geometry before drawing translucent overlays.
            let split = if ssr_settings.is_some() || r.objects.enabled() || fade {
                let end = draws.partition_point(|d| layer(w, d) < 2);
                r.pass(g, w, &draws[..end], vp, light.unwrap_or_default(), false, None, s)?;
                if let Some(settings)=ssr_settings {r.screen_reflections(g, w, &draws[..end], subjects.as_deref(), vp, settings, s)?;}
                r.blur_objects(g,w,vp,ssr_settings.is_some(),s)?;
                if fade {
                    let t = r.target.as_ref().unwrap();
                    let copy = t.scene_copy.as_ref().unwrap();
                    // The copy holds the opaque depth once SSR or object blur ran; else copy it now.
                    if ssr_settings.is_none() && !r.objects.enabled() {
                        g.bind_framebuffer(gl::READ_FRAMEBUFFER, Some(t.ms.map_or(t.fbo, |ms| ms.0)));
                        g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(copy.fb));
                        g.blit_framebuffer(0, 0, x, y, 0, 0, x, y, gl::DEPTH_BUFFER_BIT, gl::NEAREST);
                        g.bind_framebuffer(gl::FRAMEBUFFER, Some(t.ms.map_or(t.fbo, |ms| ms.0)));
                    }
                    g.active_texture(gl::TEXTURE10);
                    g.bind_texture(gl::TEXTURE_2D, Some(copy.depth));
                    let c = w.render_camera();
                    r.fade_depth = Some(Vec3::new(c.near, c.far, c.ortho_height.is_some() as u8 as f32));
                }
                end
            } else {
                if !w.finishing().is_some_and(|fx|fx.blur_pixels>0.) && w.volume_settings().is_none() && !w.hazes() {
                    if let Some(copy) = r.target.as_mut().unwrap().scene_copy.take() { copy.free(g); }
                }
                0
            };
            if split < draws.len() {
                r.pass(g, w, &draws[split..], vp, light.unwrap_or_default(), false, None, s)?;
            }
            r.fade_depth = None;
            r.ambient = None;
            let target = r.target.as_ref().unwrap();
            if target.ms.is_some() {
                g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(target.fbo));
                g.blit_framebuffer(0, 0, x, y, 0, 0, x, y, gl::COLOR_BUFFER_BIT, gl::NEAREST);
            }
            // Reproject opaque scenery only. Store reciprocal eye depth in spare
            // alpha during main pass. Post restores one before handing image to Skia.
            let original = (target.color, target.fbo);
            let (output, read) = if needs_motion {
                let key = MOTION;
                let p = built(g, w, &mut r.programs, key, false)?;
                let target = r.target.as_mut().unwrap();
                // Hot air bends only what is behind it: the opaque depth, copied here unless the
                // reflections did.
                let depth = match target.scene_copy.as_ref().filter(|_| w.hazes()) {
                    Some(copy) => {
                        if ssr_settings.is_none() {
                            g.bind_framebuffer(gl::READ_FRAMEBUFFER, Some(target.ms.map_or(target.fbo, |m| m.0)));
                            g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(copy.fb));
                            g.blit_framebuffer(0, 0, x, y, 0, 0, x, y, gl::DEPTH_BUFFER_BIT, gl::NEAREST);
                        }
                        copy.depth
                    }
                    None => target.color,
                };
                g.active_texture(gl::TEXTURE1);
                g.bind_texture(gl::TEXTURE_2D, Some(depth));
                g.active_texture(gl::TEXTURE0);
                let post = target.post.as_ref().unwrap();
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(post.fbo));
                g.disable(gl::DEPTH_TEST);
                g.disable(gl::CULL_FACE);
                g.disable(gl::BLEND);
                g.bind_vertex_array(Some(post.vao));
                g.use_program(Some(p.0));
                g.bind_texture(gl::TEXTURE_2D, Some(target.color));
                uniform(g, p, "sceneDepth", &Uniform::Int(1));
                motion(w, r.previous, vp, aspect, |k, v| uniform(g, p, k, v));
                g.draw_arrays(gl::TRIANGLES, 0, 3);
                (post.texture, post.fbo)
            } else {
                original
            };
            let (output,read)=r.finish_scene(g,w,vp,ssr_settings.is_some()||r.objects.enabled(),(output,read),s)?;
            // SMAA runs on the finished image, after post-processing.
            let (output,read)=if let Some(aa)=r.target.as_ref().unwrap().smaa.as_ref(){
                let depth=r.target.as_ref().unwrap().depth.ok().filter(|_|!crate::render::debug_flag("smaaluma"));
                aa.draw(g,&mut r.programs,output,depth,w,x,y,s)?
            }else{(output,read)};
            // Sharpening is the last pass, so it never brings back the steps SMAA smoothed.
            let (output, read) = r.sharpen_scene(g, w, (output, read), s)?;
            r.previous = Some((vp, w.camera.eye, w.time));
            #[cfg(feature = "net-world")]
            let _ = read;
            #[cfg(not(feature = "net-world"))]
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
                    skia::ImageInfo::new(size, skia::ColorType::RGBA8888, skia::AlphaType::Opaque, None);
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
        // Every backend prepares states (`World3D::prepare_state`); GL in `advance_ahead`.
        #[cfg(world_metal)]
        {
            let result = crate::render::metal::world::draw(self, gpu, size, width / height, &mut stats);
            stats.cpu_ms = start.elapsed().as_secs_f32() * 1000.;
            self.stats.set(stats);
            result
        }
        #[cfg(not(target_vendor = "apple"))]
        return self.render_gl(gpu, size, width / height, stats, start);
        // macOS with OpenGL serves the .NET OpenTK head only (net_world); a Rust app on macOS
        // draws with Metal, so this build has no Skia-GPU path of its own.
        #[cfg(mac_gl)]
        {
            let _ = (gpu, size, stats, start);
            None
        }
    }

    #[cfg(not(target_vendor = "apple"))]
    fn render_gl(&self, gpu: &mut Gpu, size: ISize, aspect: f32, mut stats: Stats, start: std::time::Instant) -> Option<skia::Image> {
        let mut slot = self.renderer.borrow_mut();
        let epoch = gpu.epoch();
        let handle = current();
        if slot
            .as_ref()
            .is_none_or(|r| r.epoch != epoch || r.handle != handle)
        {
            #[cfg(any(windows, target_os = "android", target_os = "linux"))]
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
            #[cfg(any(windows, target_os = "android", target_os = "linux"))]
            let ctx = unsafe { Context::from_loader_function(|name| gpu.gl_proc_address(name)) };
            #[cfg(any(windows, target_os = "android", target_os = "linux"))]
            eprintln!(
                "World3D GL: {} / {}",
                unsafe { ctx.get_parameter_string(gl::RENDERER) },
                unsafe { ctx.get_parameter_string(gl::VERSION) }
            );
            let samples = unsafe { ctx.get_parameter_i32(gl::MAX_SAMPLES) }.clamp(1, 4);
            self.refused.clear();
            *slot = Some(Renderer {
                ctx,
                #[cfg(all(windows,feature="net-world"))]
                egl_current: None,
                epoch,
                handle,
                res: Resources::default(),
                failed: false,
                samples,
                exact_two: None,
                float_frames: None,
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
            if !renderer.advance_warmup(self) { return None; }
            renderer.advance_ahead(self);
            let result = renderer.frame(self, size, aspect, &mut stats);
            let g = &renderer.ctx;
            reset_after_frame(g);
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

#[cfg(all(test, windows))]
mod gl_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_camera_requires_opaque_finish_before_skipping_reprojection() {
        let mut w = World3D::new(Camera3D::perspective(45., 0.05, 500.));
        let vp = Mat4::IDENTITY;
        let previous = Some((vp, Vec3::ZERO, 0.));
        w.shutter = 0.012;
        assert!(camera_pass(&w, previous, vp));
        w.post_processing = Some(PostProcessing3D { bloom: 0.3, ..Default::default() });
        assert!(!camera_pass(&w, previous, vp));
        assert!(camera_pass(&w, None, vp));
        assert!(camera_pass(&w, previous, Mat4::from_translation(Vec3::X)));
        w.heat_haze[0] = Some(HeatHaze { start: Vec3::ZERO, end: Vec3::X, radius: 0.1,
            strength: 1., flow_speed: 0. });
        assert!(camera_pass(&w, previous, vp));
    }

    #[test]
    fn surface_hook_is_optional_and_precedes_lighting() {
        let src = world_fragment(include_str!("standard.frag"));
        let hook = "#ifdef MATERIAL_SURFACE\n    materialSurface(P,UV,A,D,diffuse.rgb,n,coatNormal);\n#endif";
        let normalized = src.replace("\r\n", "\n");
        let (before, after) = normalized.split_once(hook).unwrap();
        assert!(before.contains("n=normalize(n*bump.z"));
        assert!(!before.contains("#define MATERIAL_SURFACE"));
        assert!(after.trim_start().starts_with("vec3 view=normalize(eye-P);"));
        assert!(!after.contains("materialSurface("));
    }

    #[test]
    fn shadow_edge_shared_by_visibility_and_shafts() {
        let src = world_fragment(include_str!("standard.frag"));
        assert_eq!(src.matches("float worldShadowCoverage(").count(), 1);
        assert!(src.contains("worldShadowCoverage(q.x,q.y,q.z)"));
        assert!(src.contains("worldShadowCoverage(uvw.x,uvw.y,uvw.z)"));
        let kernel = include_str!("shadow_edge.sksl");
        let code = format!("{kernel}\nhalf4 main(float2 p) {{ return half4(worldShadowCoverage(p.x,p.y,0.5)); }}");
        drawnui::skia::RuntimeEffect::make_for_shader(&code, None).unwrap();
    }

    #[test]
    fn wetness_is_opt_in() {
        let mut m = Material3D::default();
        assert_eq!(m.wetness, Vec4::ZERO);
        m.set_wetness(Some((2., 0.12, -1., 0.8)));
        assert_eq!(m.wetness, Vec4::new(1., 0.12, 0., 0.8));
        m.set_wetness(Some((1., f32::NAN, 1., 1.)));
        assert_eq!(m.wetness, Vec4::ZERO);
    }

    #[test]
    fn world_clearcoat_limits_and_shader_composition() {
        let mut m = Material3D::default();
        assert_eq!(m.clearcoat, [0.; 2]);
        for bad in [None, Some((-1., 0.2)), Some((0., 1.)), Some((1., f32::NAN))] {
            m.set_clearcoat(Some((0.85, 0.12)));
            assert_eq!(m.clearcoat, [0.85, 0.12]);
            m.set_clearcoat(bad);
            assert_eq!(m.clearcoat, [0.; 2]);
        }
        m.set_clearcoat(Some((2., -1.)));
        assert_eq!(m.clearcoat, [1., 0.]);
        let custom = format!("#define LOCAL_REFLECTION\n{FS}");
        for src in [FS, custom.as_str()] {
            let shader = world_fragment(src);
            assert_eq!(shader.matches("float worldCoatDirect(").count(), 1);
            assert!(!shader.contains("//!include"));
        }
        assert!(matches!(world_fragment(DEPTH), std::borrow::Cow::Borrowed(_)));
    }
    #[test]
    fn prepare_state_leaves_the_live_world_as_it_is() {
        let (mut w, mesh, mat) = setup();
        let node = w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let before = |w: &World3D| format!("{:?} {:?} {:?} {:?} {} {:?}", w.materials, w.screen_reflections, w.fog,
            w.sun_direction, w.smaa, w.nodes.iter().map(|n| (n.local, n.visible)).collect::<Vec<_>>());
        let was = before(&w);
        let state = w.prepare_state(|c| {
            c.material_mut(mat).set_wetness(Some((0.9, 0.16, 0.5, 0.9)));
            c.material_mut(mat).set_clearcoat(Some((0.8, 0.1)));
            c.screen_reflections = Some(crate::world::ScreenReflections::default());
            c.fog = Some((Vec3::ONE, 10., 100.));
            c.sun_direction = Vec3::Y;
            c.smaa = true;
            c.node(node).visible = false;
        });
        assert_eq!(before(&w), was);
        // The copy carries the change, without vertex data or pixels.
        let list = w.prepared.borrow();
        let copy = list[0].copy.as_ref().unwrap();
        assert!(copy.smaa && copy.screen_reflections.is_some() && !copy.nodes[node.0].visible);
        assert!(copy.meshes.iter().all(|m| m.vertices.is_empty()) && copy.meshes.len() == w.meshes.len());
        drop(list);
        // No backend has drawn yet: not ready until the limit; a backend that does not prepare
        // answers ready at once.
        assert!(!w.is_state_ready(&state));
        w.prepares_states.set(Some(false));
        assert!(w.is_state_ready(&state));
    }

    #[test]
    fn a_dropped_prepared_state_leaves_the_list() {
        let (mut w, _, _) = setup();
        let kept = w.prepare_state(|_| {});
        let dropped = w.prepare_state(|c| c.smaa = true);
        assert_eq!(w.prepared.borrow().len(), 2);
        drop(dropped);
        let _third = w.prepare_state(|c| c.fog = Some((Vec3::ONE, 1., 2.)));
        let ids: Vec<_> = w.prepared.borrow().iter().map(|p| p.id).collect();
        assert_eq!(ids, [kept.id(), 3]);
    }

    #[test]
    fn the_prepare_limit_counts_from_the_last_listing() {
        let (mut w, _, _) = setup();
        let state = w.prepare_state(|_| {});
        let started = std::time::Instant::now();
        let old = started.checked_sub(crate::world::PREPARE_LIMIT + std::time::Duration::from_secs(1)).unwrap();
        // Listed again (a resize) just now: still waiting, although asked for long ago.
        w.prepared.borrow_mut()[0].asked = started;
        assert!(!w.is_state_ready(&state));
        w.prepared.borrow_mut()[0].asked = old;
        assert!(w.is_state_ready(&state));
        assert_eq!(w.prepared.borrow()[0].stage, crate::world::PreparedStage::Late);
    }

    #[test]
    fn a_prepared_copy_lists_nodes_out_of_view() {
        let (mut w, mesh, mat) = setup();
        // Behind the camera (it looks down -Z).
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::Z * 10.));
        let vp = w.camera.view_projection(1.);
        assert!(collect_scene(&w, vp, None, &mut Stats::default(), None).0.is_empty());
        let _state = w.prepare_state(|_| {});
        let list = w.prepared.borrow();
        let copy = list[0].copy.as_ref().unwrap();
        assert!(copy.list_all);
        assert_eq!(collect_scene(copy, vp, None, &mut Stats::default(), None).0.len(), 1);
    }
    #[test]
    fn slices_of_a_prepared_copy_list_what_one_whole_listing_lists() {
        let (mut w, mesh, mat) = setup();
        let group = w.group(None, Mat4::from_translation(Vec3::NEG_Z * 6.));
        for i in 0..9 {
            let parent = if i % 3 == 0 { Some(group) } else { None };
            let id = w.add(parent, mesh, mat, Mat4::from_translation(Vec3::new(i as f32 - 4., 0., -8. + (i % 4) as f32 * 9.)));
            w.node(id).visible = i != 5;
        }
        let light = Some(Mat4::orthographic_rh(-20., 20., -20., 20., -50., 50.));
        let _state = w.prepare_state(|_| {});
        let mut copy = w.prepared.borrow_mut()[0].copy.take().unwrap();
        let vp = copy.camera.view_projection(1.);
        let key = |d: &Draw| (d.node.0, d.mat.0);
        let whole = collect_scene(&copy, vp, light, &mut Stats::default(), None);
        let (mut main, mut shadow) = (Vec::new(), Vec::new());
        let n = copy.node_total();
        for start in (0..n).step_by(4) {
            copy.list_range = Some(start..start + 4);
            let part = collect_scene(&copy, vp, light, &mut Stats::default(), None);
            main.extend(part.0.iter().map(key));
            shadow.extend(part.1.iter().map(key));
        }
        let sorted = |mut v: Vec<(usize, usize)>| { v.sort(); v };
        assert_eq!(sorted(main), sorted(whole.0.iter().map(key).collect()));
        assert_eq!(sorted(shadow), sorted(whole.1.iter().map(key).collect()));
    }
    #[test]
    fn a_planar_child_in_a_later_slice_than_its_root_is_still_selected() {
        let (mut w, mesh, mat) = setup();
        w.camera.eye = Vec3::new(0., 3., 0.);
        let road = w.material(Material3D { planar_receiver: true, ..Default::default() });
        w.add(None, mesh, road, Mat4::from_translation(Vec3::new(0., -0.5, -6.)));
        let root = w.group(None, Mat4::IDENTITY);
        let child = w.add(Some(root), mesh, mat, Mat4::from_translation(Vec3::new(0., 1., -6.)));
        let mut plane = crate::world::PlanarReflection::new(0., 2).unwrap();
        plane.roots = vec![root];
        w.set_planar_reflection(Some(plane));
        let _state = w.prepare_state(|_| {});
        let mut copy = w.prepared.borrow_mut()[0].copy.take().unwrap();
        // The slice holds the child only: root and receiver are in earlier slices.
        copy.list_range = Some(child.0..child.0 + 1);
        let vp = copy.camera.view_projection(1.);
        let plane = copy.planar_reflection.clone().unwrap();
        let (objects, _) = ssr::subjects(&copy, &plane, vp, mirror_projection(vp, plane.y));
        assert!(objects.iter().any(|d| d.node == child));
        // The receiver sits in another slice, yet the copy counts as having one.
        assert!(copy.any_drawn(|m| m.planar_receiver));
    }
    #[test]
    fn specialised_texts_follow_the_uploaded_switches() {
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).shading = Shading::MetallicRoughness;
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let vp = w.camera.view_projection(1.);
        let mut stats = Stats::default();
        let values_of = |w: &World3D, stats: &mut Stats| {
            let (draws, _) = collect(w, vp, None, stats);
            let mut out: Vec<(String, Uniform)> = Vec::new();
            batches(w, &draws, vp, Mat4::IDENTITY, false, false, stats, |b, _| {
                out = b.values.iter().map(|(n, v)| (n.to_string(), v.clone())).collect();
                Ok(())
            }).unwrap();
            out
        };
        let (vs, fs) = material_key(&w, &w.materials[mat.0], false);
        let spec = |values: &[(String, Uniform)]| {
            let list: Vec<(&str, Uniform)> = values.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
            specialised(fs, &list)
        };
        // Only a cutout material's program may discard.
        assert!(!fs.contains("#define WORLD_CUTOUT"));
        w.material_mut(mat).alpha_cutoff = 0.4;
        assert!(material_key(&w, &w.materials[mat.0], false).1.contains("#define WORLD_CUTOUT"));
        w.material_mut(mat).alpha_cutoff = 0.;
        let plain = values_of(&w, &mut stats);
        let base = spec(&plain).expect("a standard material specialises");
        // Each switch must be uploaded under the name the text reads: a renamed value turns
        // specialisation off for every draw.
        const NAMES: [&str; 15] = ["hasLightField", "hasDetail", "hasWear", "hasDecal", "hasNormal", "hasMR",
            "hasBase", "hasAO", "hasEmission", "hasCube", "hasShadow", "shading", "clearcoatParams", "worldHasLights", "wetParams"];
        for name in NAMES {
            let less: Vec<_> = plain.iter().filter(|(n, _)| n != name).cloned().collect();
            assert!(spec(&less).is_none(), "{name} missing must keep the general program");
        }
        w.material_mut(mat).set_clearcoat(Some((0.8, 0.15)));
        let coat = spec(&values_of(&w, &mut stats)).unwrap();
        assert_ne!(coat, base);
        let mut wet = plain.clone();
        for (n, v) in &mut wet {
            if n == "wetParams" { *v = Uniform::Vec4(Vec4::new(1., 0.1, 0.5, 0.5)); }
        }
        assert_ne!(spec(&wet).unwrap(), base);
        for on in [false, true] {
            let all: Vec<(String, Uniform)> = NAMES.iter().map(|&n| (n.to_string(), match n {
                "shading" => Uniform::Int(if on { 3 } else { 0 }),
                "clearcoatParams" => Uniform::Vec2(if on { [0.8, 0.15] } else { [0.; 2] }),
                "wetParams" => Uniform::Vec4(if on { Vec4::ONE } else { Vec4::ZERO }),
                _ => Uniform::Int(on as i32),
            })).collect();
            let text = spec(&all).unwrap();
            crate::render::vulkan_translates(vs, text).unwrap_or_else(|e| panic!("all switches {on}: {e}"));
        }
    }
    #[test]
    fn clearcoat_uniform_resets_for_shared_custom_program() {
        let (mut w, mesh, mat) = setup();
        let m = w.material_mut(mat);
        m.shading = Shading::MetallicRoughness;
        m.fragment = Some(concat!("#version 330 core\n#define CUSTOM\n", include_str!("standard.frag")));
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let vp = w.camera.view_projection(1.);
        let mut stats = Stats::default();
        for (coat, expected) in [(Some((0.8, 0.15)), [0.8, 0.15]), (None, [0., 0.])] {
            w.material_mut(mat).set_clearcoat(coat);
            let (draws, _) = collect(&w, vp, None, &mut stats);
            let mut seen = Vec::new();
            batches(&w, &draws, vp, Mat4::IDENTITY, false, false, &mut stats, |batch, _| {
                for (name, value) in batch.values {
                    if let ("clearcoatParams", Uniform::Vec2(v)) = (*name, value) {
                        seen.push(*v);
                    }
                }
                Ok(())
            }).unwrap();
            assert_eq!(seen, [expected]);
        }
    }
    #[test]
    fn an_opaque_material_covers_the_frame_whatever_its_tint_alpha() {
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).color = Vec4::new(1., 0.5, 0.2, 0.4);
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let vp = w.camera.view_projection(1.);
        let mut stats = Stats::default();
        for (blend, expected) in [(Blend::Opaque, 1), (Blend::Alpha, 0)] {
            w.material_mut(mat).blend = blend;
            let (draws, _) = collect(&w, vp, None, &mut stats);
            let mut seen = Vec::new();
            batches(&w, &draws, vp, Mat4::IDENTITY, false, false, &mut stats, |batch, _| {
                for (name, value) in batch.values {
                    if let ("opaqueMask", Uniform::Int(v)) = (*name, value) {
                        seen.push(*v);
                    }
                }
                Ok(())
            }).unwrap();
            assert_eq!(seen, [expected], "{blend:?}");
        }
    }
    #[test]
    fn zone_validation_and_emitter_removal() {
        let rect = |v| ReflectedStrip::new(Vec3::Z, Vec3::X, v, Vec3::ONE);
        for invalid in [Vec3::ZERO, Vec3::X, Vec3::NAN, Vec3::INFINITY] {
            assert!(rect(invalid).is_err());
        }
        let volume = |fade| LocalEnvironment::new(Vec3::ZERO, Vec3::ONE, fade, Vec3::ZERO, Vec3::ONE);
        for invalid in [0., -1., 1.5, f32::NAN] {
            assert!(volume(invalid).is_err());
        }
        let mut zone = volume(0.5).unwrap();
        assert!(zone.set_strip(2, None).is_err());
        zone.set_strip(1, Some(rect(Vec3::Y * 0.2).unwrap())).unwrap();
        let mut values = BTreeMap::new();
        zone.uniforms(|k, v| { values.insert(k, v); });
        assert_eq!(values["strip1V"], Vec3::Y.extend(0.2));
        assert_eq!(values["strip1Center"], Vec3::Z.extend(1.));
        zone.set_strip(1, None).unwrap();
        zone.uniforms(|k, v| { values.insert(k, v); });
        assert_eq!(values["strip1Center"], Vec4::ZERO);
    }

    #[test]
    fn environment_program_is_opt_in_for_builtin_pbr_only() {
        let (mut w, mesh, mat) = setup();
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let vp = w.camera.view_projection(1.);
        let zone = LocalEnvironment::new(Vec3::ZERO, Vec3::ONE, 0.5, Vec3::ZERO, Vec3::ONE).unwrap();
        let mut stats = Stats::default();
        for (enabled, pbr, custom, expected) in [
            (false, true, false, false),
            (true, true, false, true),
            (true, true, true, false),
            (true, false, false, false),
            (false, true, false, false),
        ] {
            w.set_local_environment(enabled.then_some(zone));
            let m = w.material_mut(mat);
            m.fragment = custom.then_some(FS);
            m.shading = if pbr { Shading::MetallicRoughness } else { Shading::Lambert };
            let (draws, _) = collect(&w, vp, None, &mut stats);
            assert_eq!(draws.len(), 1);
            for depth in [true, false] {
                let mut count = 0;
                batches(&w, &draws, vp, Mat4::IDENTITY, depth, false, &mut stats, |batch, _| {
                    count += 1;
                    let src = world_fragment(batch.key.1);
                    assert_eq!(src.contains("float3 worldEnvironment("), expected && !depth);
                    assert!(!src.contains("//!include"));
                    assert_eq!(batch.values.iter().any(|(k, _)| *k == "zoneCenter"), expected && !depth);
                    Ok(())
                }).unwrap();
                assert_eq!(count, 1);
            }
        }
    }

    #[test]
    fn atmosphere_custom_stage_and_runtime_reset() {
        let custom = "#version 330 core\n//!include world/atmosphere.glsl\n";
        let src = world_fragment(custom);
        assert!(src.contains("uniform sampler2DShadow shadowMap;"));
        assert!(src.contains("vec3 worldAtmosphere("));
        assert!(!src.contains("//!include"));
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).fragment = Some(custom);
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let vp=w.camera.view_projection(1.);
        let mut stats=Stats::default();
        let (draws,_) = collect(&w,vp,None,&mut stats);
        for strength in [Some(1.), Some(0.), None] {
            w.atmosphere = strength.map(|strength| Atmosphere { strength, ..Default::default() });
            let mut controls=Vec::new();
            batches(&w,&draws,vp,Mat4::IDENTITY,false,false,&mut stats,|batch,_| {
                for (key,value) in batch.values {
                    if let ("airControl", Uniform::Vec4(v)) = (*key,value) {
                        controls.push(*v);
                    }
                }
                Ok(())
            }).unwrap();
            assert_eq!(controls, [Vec4::new(if strength.is_some(){1.}else{0.}, strength.unwrap_or(0.), 0., 0.)]);
        }
    }

    #[test]
    fn atmosphere_uses_shadow_map_even_on_non_receivers() {
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).receives_shadow = false;
        w.material_mut(mat).fragment = Some("//!include world/atmosphere.glsl");
        w.shadow = Some(ShadowMap3D {
            resolution: 512, span: 80., center: Vec3::ZERO, bias: 0.001, normal_bias: 0.02,
        });
        w.atmosphere = Some(Atmosphere {
            shaft_strength: 0.5, shaft_samples: 4, ..Default::default()
        });
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let vp = w.camera.view_projection(1.);
        let light = w.shadow.unwrap().matrix(w.sun_direction);
        let mut stats = Stats::default();
        let (draws, _) = collect(&w, vp, Some(light), &mut stats);
        assert_eq!(draws.len(), 1);
        batches(&w, &draws, vp, light, false, false, &mut stats, |batch, _| {
            let has = |key: &str, value: Uniform| batch.values.iter()
                .any(|(name, actual)| *name == key && same_uniform(actual, &value));
            assert!(has("hasShadow", Uniform::Int(0)));
            assert!(has("shadowMap", Uniform::Int(7)));
            assert!(has("lightVP", Uniform::Matrix(light)));
            assert!(has("airControl", Uniform::Vec4(Vec4::new(1., 1., 0., 4.))));
            Ok(())
        }).unwrap();
    }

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
    fn box_bounds_reject_thin_offscreen_mesh_but_keep_sheared_edges() {
        let clip = planes(Mat4::IDENTITY);
        let half = Vec3::new(0.05, 5., 0.3);
        let center = Vec3::new(1.2, 0., 0.);
        assert!(inside(&clip, center, half.length()));
        assert!(!box_visible(&clip, center, Mat4::IDENTITY, half));
        let mut shear = Mat4::IDENTITY;
        shear.y_axis.x = -0.25;
        assert!(box_visible(&clip, center, shear, half));
        assert!(box_visible(&clip, Vec3::X * 1.05, Mat4::IDENTITY, half));
    }

    #[test]
    fn shadow_culling_keeps_off_camera_casters_and_displacement() {
        let (mut w, _, mat) = setup();
        let mesh = w.mesh(Mesh3D::cuboid(0.1, 10., 0.6));
        let id = w.add(None, mesh, mat, Mat4::from_translation(Vec3::X * 1.2));
        w.node(id).casts_shadow = true;
        let count = |w: &World3D, light| {
            let (view, shadow) = collect(w, Mat4::IDENTITY, Some(light), &mut Stats::default());
            (view.len(), shadow.len())
        };
        assert_eq!(count(&w, Mat4::IDENTITY), (0, 0));
        assert_eq!(count(&w, Mat4::from_translation(-Vec3::X)), (0, 1));
        w.material_mut(mat).billboard = true;
        assert_eq!(count(&w, Mat4::IDENTITY), (1, 1));
        w.material_mut(mat).billboard = false;
        w.node(id).cull = false;
        assert_eq!(count(&w, Mat4::IDENTITY), (1, 1));
    }

    #[test]
    fn edits_expand_box_until_rebound() {
        let (mut w, mesh, _) = setup();
        let g = w.geometry(mesh);
        let old = g.vertices()[0].position;
        g.edit(0..1, |v| v[0].position[0] = -500.);
        assert!(g.center.x - g.half_extents.x <= -500.);
        g.edit(0..1, |v| v[0].position = old);
        g.rebound();
        assert!(g.half_extents.x < 500.);
    }

    #[test]
    fn visibility_cap_culls_both_views_and_restores_camera() {
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).reflected = true;
        w.camera.eye = Vec3::new(0., 2., 0.);
        w.camera.target = Vec3::new(0., 2., -1.);
        w.mirror_y = Some(0.);
        for z in [-15., -70.] {
            w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(0., 2., z)));
        }
        for (cap, far, count) in [(None,100.,2),(Some(30.),30.,1),(Some(200.),100.,2),
            (Some(0.01),100.,2),(Some(f32::NAN),100.,2),(None,100.,2)] {
            w.visibility_distance = cap;
            let c = w.render_camera();
            assert_eq!(c.far, far);
            assert_eq!(w.camera.far, 100.);
            let (main, _, mirror) = collect_scene(&w, c.view_projection(1.), None, &mut Stats::default(), None);
            assert_eq!((main.len(),mirror.len()), (count,count));
        }
    }

    #[test]
    fn fused_mirror_matches_independent_sorted_view() {
        let (mut w, mesh, mat) = setup();
        w.material_mut(mat).reflected = true;
        let hidden = w.material(Material3D { reflected: false, ..Default::default() });
        let glass = w.material(Material3D { reflected: true, blend: Blend::Alpha, ..Default::default() });
        w.camera.eye = Vec3::new(0., 3., 5.);
        w.camera.target = Vec3::ZERO;
        w.mirror_y = Some(-1.);
        let vp = w.camera.view_projection(1.6);
        let parent = w.group(None, Mat4::from_translation(Vec3::NEG_Z * 5.));
        for i in 0..96 {
            let m = [mat, hidden, glass, mat][i % 4];
            let id = w.add(Some(parent), mesh, m, Mat4::from_translation(
                Vec3::new((i % 9) as f32 - 4., (i / 9) as f32 - 2., 0.)));
            if i % 3 == 0 { w.node(id).fade_start = 4.; w.node(id).max_distance = 16.; }
        }
        let (main, shadow, mirror) = collect_scene(&w, vp, Some(vp), &mut Stats::default(), None);
        let (a, b) = collect(&w, vp, Some(vp), &mut Stats::default());
        let (mut expected, _) = collect(&w, mirror_projection(vp, -1.), None, &mut Stats::default());
        expected.retain(|d| d.mat == mat);
        assert!(!expected.is_empty());
        let keys = |v: &[Draw]| v.iter().map(|d| (d.node.0, d.mat.0, d.mesh.0, d.opacity, d.instance)).collect::<Vec<_>>();
        assert_eq!(keys(&main), keys(&a));
        assert_eq!(keys(&shadow), keys(&b));
        assert_eq!(keys(&mirror), keys(&expected));
        let mut probe = ReflectionProbe::new(Vec3::ZERO, 30., 64, 2).unwrap();
        probe.include(parent);
        let mut selection = Selection::default();
        let (p_main, p_shadow, p_mirror) = collect_scene(
            &w, vp, Some(vp), &mut Stats::default(), Some((&mut selection, &probe)));
        assert!(!selection.objects.is_empty());
        assert_eq!(keys(&p_main), keys(&a));
        assert_eq!(keys(&p_shadow), keys(&b));
        assert_eq!(keys(&p_mirror), keys(&expected));
        w.set_disabled_features(WorldFeatures3D::SEA_MIRROR);
        let (main_off, shadows_off, mirror_off) =
            collect_scene(&w, vp, Some(vp), &mut Stats::default(), None);
        assert!(mirror_off.is_empty());
        assert_eq!(keys(&main_off), keys(&a));
        assert_eq!(keys(&shadows_off), keys(&b));
        assert_eq!(w.mirror_y, Some(-1.));
        assert_eq!(w.active_mirror(), None);
        w.set_disabled_features(WorldFeatures3D::from_bits(262143).unwrap());
        assert_eq!(keys(&collect_scene(&w, vp, None, &mut Stats::default(), None).2), keys(&expected));
        w.set_disabled_features(WorldFeatures3D::ALL);
        assert_eq!(w.active_mirror(), None);
        w.set_disabled_features(WorldFeatures3D::NONE);
        assert_eq!(w.active_mirror(), Some(-1.));
        w.mirror_y = Some(w.camera.eye.y);
        assert!(collect_scene(&w, vp, None, &mut Stats::default(), None).2.is_empty());
    }
    #[test]
    fn foliage_lod_tracks_parent_and_camera_in_both_passes() {
        let (mut w, mesh, mat) = setup();
        let card = w.mesh(Mesh3D::cuboid(1., 1., 0.01));
        let leaves = w.material(Material3D::default());
        let parent = w.group(None, Mat4::from_translation(Vec3::NEG_Z * 10.));
        let tree = w.add(Some(parent), mesh, mat, Mat4::IDENTITY);
        w.node(tree).set_distant_lod(9., 11., card, leaves);
        for (z, expected) in [(0., (mesh, mat)), (2., (card, leaves)), (0., (card, leaves)),
                              (-2., (mesh, mat)), (2., (card, leaves))] {
            w.camera.eye = Vec3::Z * z;
            w.camera.target = w.camera.eye - Vec3::Z;
            let vp = w.camera.view_projection(1.);
            let (main, shadow) = collect(&w, vp, Some(vp), &mut Stats::default());
            for draws in [main, shadow] {
                assert_eq!(draws.len(), 1);
                assert_eq!((draws[0].mesh, draws[0].mat), expected);
            }
        }
        w.node(tree).clear_distant_lod();
        let vp = w.camera.view_projection(1.);
        assert_eq!(collect(&w, vp, None, &mut Stats::default()).0[0].mesh, mesh);
    }

    #[test]
    fn fade_pipeline_selection() {
        let (mut world, mesh, mat) = setup();
        let lod = world.material(Material3D::default());
        let ignored = world.material(Material3D::default());
        world.add(None, mesh, ignored, Mat4::IDENTITY);
        for _ in 0..2 {
            let id = world.add(None, mesh, mat, Mat4::IDENTITY);
            let node = world.node(id);
            node.max_distance = 30.;
            node.fade_start = 20.;
            node.set_distant_lod(9., 11., mesh, lod);
        }
        assert_eq!(fade_materials(&world), vec![(mat, false), (lod, false)]);
        assert_eq!(distant_materials(&world, false), vec![(lod, false)]);
        let first = world.nodes.iter().position(|n| n.distant.is_some()).unwrap();
        world.nodes.iter_mut().filter(|n| n.distant.is_some()).for_each(|n| n.casts_shadow = false);
        assert!(distant_materials(&world, true).is_empty());
        world.nodes[first].casts_shadow = true;
        assert_eq!(distant_materials(&world, true), vec![(lod, false)]);
        world.material_mut(lod).blend = Blend::Additive;
        assert_eq!(fade_materials(&world), vec![(mat, false)]);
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
    fn marks_come_before_screen_reflections() {
        let (mut w, mesh, mat) = setup();
        let glass = w.material(Material3D { blend: Blend::Alpha, order: -9, ..Default::default() });
        w.add(None, mesh, glass, Mat4::from_translation(Vec3::Z * -3.));
        let marks = w.marks(None, Material3D::default(), 10);
        w.node(marks.node()).cull = false;
        w.add(None, mesh, mat, Mat4::from_translation(Vec3::Z * -5.));
        let layers = |w: &World3D| {
            let (main, _) = collect(w, w.camera.view_projection(1.), None, &mut Stats::default());
            main.iter().map(|d| (d.node == marks.node(), layer(w, d))).collect::<Vec<_>>()
        };
        assert_eq!(layers(&w), [(false, 0), (false, 3), (true, 3)], "in their own order without reflections");
        w.screen_reflections = Some(Default::default());
        assert_eq!(layers(&w), [(false, 0), (true, 1), (false, 3)]);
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
    fn world_msaa_ceiling_and_switch() {
        let mut w = World3D::new(Camera3D::perspective(45., 0.05, 500.));
        w.msaa = true;
        assert_eq!(w.requested_samples(), 4);
        w.msaa_samples = 2;
        assert_eq!(w.requested_samples(), 2);
        w.msaa = false;
        assert_eq!(w.requested_samples(), 1);
        w.msaa = true;
        assert_eq!(w.requested_samples(), 2);
    }

    #[test]
    fn quality_switch_resets_resolution_and_limits_mobile_recovery() {
        let (mut w, _, _) = setup();
        assert_eq!(w.resolution.target_ms, Some(2000. / drawnui::display_refresh_rate()));
        w.shadow = Some(ShadowMap3D {
            resolution: 2048,
            span: 50.,
            center: Vec3::ZERO,
            bias: 0.001,
            normal_bias: 0.01,
        });
        w.msaa = true;
        w.set_quality(Quality3D::Desktop);
        assert!(w.msaa, "what the app set stays");
        w.set_quality(Quality3D::Mobile);
        assert!(!w.msaa);
        assert_eq!(w.shadow.unwrap().resolution, 1024);
        assert_eq!(w.resolution.scale, 0.65);
        assert_eq!(w.resolution.target_ms, Some(2000. / drawnui::display_refresh_rate()));
        for _ in 0..1350 {
            w.resolution.sample(14.);
        }
        assert_eq!(w.resolution.scale, 0.8);
        for _ in 0..95 {
            w.resolution.sample(50.);
        }
        assert_eq!(w.resolution.scale, 0.55);
        w.set_quality(Quality3D::Full);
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
        r.set_auto_refresh(120.);
        for _ in 0..63 {
            r.sample(30.);
        }
        assert_eq!(r.scale, 0.6);
        for step in 1..=8 {
            let previous = r.scale;
            for _ in 0..359 {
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
        for _ in 0..8 {
            r.sample(30.)
        }
        assert_eq!(r.scale, 1.);
        for _ in 0..120 {
            r.sample(30.)
        }
        assert_eq!(r.scale, r.minimum);
        for _ in 0..3100 {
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

pub(crate) mod picking;
#[test]
fn options_off_leave_the_shaders_as_they_were() {
    // No option: the very same text (and program) as before the options existed.
    assert!(std::ptr::eq(variant(FS, 2, 0), FS));
    assert!(std::ptr::eq(variant(volume_pass::RAY.1, 2, 0), volume_pass::RAY.1));
    let particles = particles::ROUND.1;
    assert!(std::ptr::eq(variant(particles, 2, SPOTS), particles), "particles have no spot code");
    // Each option adds only its define; the spot fog calls fogLamp instead of fogPoint.
    let spots = variant(FS, 2, SPOTS);
    assert!(spots.contains("#define WORLD_SPOTS") && !spots.contains("#define WORLD_DEPTH_FADE"));
    assert!(std::ptr::eq(variant(FS, 2, SPOTS), spots), "made once");
    assert!(spots.starts_with("#version 330 core\n#define WORLD_SPOTS\n"));
    let ray = world_fragment(variant(volume_pass::RAY.1, 2, SPOTS)).into_owned();
    assert!(ray.contains("scatterGain*fogLamp(origin,dir,span,optical,i)") && !ray.contains("scatterGain*fogPoint("));
    assert!(world_fragment(volume_pass::RAY.1).contains(&format!("scatterGain*{VOLUME_LAMP}")));
    // The filters built ahead keep the options.
    let faded = variant(FS, 3, SPOTS | FADE);
    assert!(faded.contains("WORLD_SHADOW_GRID 3") && faded.contains("#define WORLD_DEPTH_FADE"));
}
