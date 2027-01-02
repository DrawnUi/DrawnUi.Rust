//! Apple Metal, Android Vulkan, Windows / macOS / Linux OpenGL and Blazor WebGL2 ABI. Caller owns current context and render thread.
//! Managed data is copied. Metal retains its device and queue. The host borrows the
//! resolved RGBA8 texture until the next render or disposal.
use super::*;
#[cfg(world_metal)]
use std::ffi::c_void;
#[cfg(not(world_metal))]
use std::ffi::c_void;
#[cfg(any(windows,target_os="emscripten"))]
use std::ffi::{CString, c_char};
use std::sync::atomic::{AtomicU64, Ordering};

// android-activity references this Rust entry even in a library. Only provide it
// when building the standalone MAUI bridge. Rust GameActivity apps own theirs.
#[cfg(all(target_os = "android", drawnui_maui_bridge))]
#[unsafe(no_mangle)]
fn android_main(_: drawnui::AndroidApp) {}

#[cfg(windows)]
#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglGetProcAddress(name: *const c_char) -> *const c_void;
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
}

#[path = "interaction_abi.rs"]
mod interaction_abi;

struct Host {
    import_info: Vec<u8>,
    /// The pictures of dui_world_sky_image_v1.
    skies: Vec<crate::EnvironmentImage>,
    pictures: Vec<TextureId>,
    w: World3D,
    /// Between dui_world_prepare_begin_v1 and _end_v1: the live world, while `w` is the copy the
    /// setters change.
    live: Option<(World3D, Option<f32>, ScreenReflections)>,
    /// States made with dui_world_prepare_end_v1, by number, until dui_world_state_free_v1.
    states: std::collections::HashMap<u64, crate::world::PreparedState>,
#[cfg(not(any(world_metal,target_os="android")))]
    r: Renderer,
    #[cfg(world_metal)]
    r: crate::render::metal::world::MetalHost,
    #[cfg(target_os="android")]
    r: Back,
    nodes: Vec<NodeId>,
    glows: Vec<NodeId>,
    /// Emitters, and what they were made with.
    particles: Vec<(NodeId, ParticleSystem3D)>,
    rain: Vec<NodeId>,
    ribbons: Vec<(usize, Ribbon)>,
    /// Surfaces of dui_world_stretches_v1 by node index, and their stretches.
    stretches: Vec<(usize, Vec<NodeId>)>,
    marks: Marked,
    /// Orthographic view height (dui_world_ortho_height_v1); None = perspective. Kept here because
    /// every frame builds its camera anew.
    ortho: Option<f32>,
    /// What a frame that asks for screen reflections draws them with (dui_world_screen_reflections_v1).
    reflections: ScreenReflections,
}
/// Android: the MAUI canvas draws with Vulkan, or with OpenGL ES where Vulkan failed.
#[cfg(target_os="android")]
enum Back {
    Vulkan(crate::render::vulkan::world::External),
    Gl(Renderer),
}
#[cfg(target_os="android")]
impl Back {
    fn is_current(&self) -> bool {
        match self { Back::Vulkan(r) => r.is_current(), Back::Gl(r) => r.is_current() }
    }
    fn failed(&self) -> bool {
        match self { Back::Vulkan(r) => r.failed, Back::Gl(r) => r.failed }
    }
}
thread_local! {static HOSTS: RefCell<HashMap<u64,Host>> = RefCell::new(HashMap::new());}
static NEXT: AtomicU64 = AtomicU64::new(1);

fn access(id: u64, f: impl FnOnce(&mut Host) -> u32) -> u32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        HOSTS.with_borrow_mut(|hosts| {
            let Some(h) = hosts.get_mut(&id) else {
                return 0;
            };
            #[cfg(not(target_os="android"))]
            if !h.r.is_current() || h.r.failed {
                return 0;
            }
            #[cfg(target_os="android")]
            if !h.r.is_current() || h.r.failed() {
                return 0;
            }
            f(h)
        })
    }))
    .unwrap_or(0)
}

/// SAFETY: device and queue must be the live Metal handles used by the Skia canvas.
#[cfg(world_metal)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_create_metal_v1(
    device: *const c_void,
    queue: *const c_void,
) -> u64 {
    std::panic::catch_unwind(|| {
        let Some(r) = (unsafe { crate::render::metal::world::MetalHost::new(device, queue) })
        else {
            return 0;
        };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let w = World3D::new(Camera3D::perspective(45., 0.05, 500.));
        HOSTS.with_borrow_mut(|all| {
            all.insert(
                id,
                Host {
                    w,
                    #[cfg(not(target_os="android"))]
                    r,
                    #[cfg(target_os="android")]
                    r: Back::Gl(r),
                    live: None,
                    states: Default::default(),
                    import_info: vec![], skies: vec![], pictures: vec![], nodes: vec![],
                    glows: vec![],
                    particles: vec![],
                    rain: vec![],
                    ribbons: vec![],
                    stretches: vec![],
                    marks: Default::default(),
                    ortho: None,
                    reflections: ScreenReflections::default(),
                },
            );
        });
        id
    })
    .unwrap_or(0)
}

#[cfg(not(any(world_metal,target_os="android")))]
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_create_v1() -> u64 {
    create(false)
}

// WPF and MAUI own ANGLE. Never create a second context or load another EGL runtime.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_create_angle_v1() -> u64 {
    create(true)
}

#[cfg(windows)]
unsafe fn angle_context() -> Option<(Context,usize,unsafe extern "system" fn()->usize)> {
    unsafe {
        for (name, current, proc) in [
            (c"libEGL.dll",c"eglGetCurrentContext",c"eglGetProcAddress"),
            (c"av_libglesv2.dll",c"EGL_GetCurrentContext",c"EGL_GetProcAddress")
        ] {
            let module = GetModuleHandleA(name.as_ptr());
            if module.is_null() {continue;}
            let get = GetProcAddress(module,current.as_ptr());
            let load = GetProcAddress(module,proc.as_ptr());
            if get.is_null() || load.is_null() {continue;}
            let get:unsafe extern "system" fn()->usize=std::mem::transmute(get);
            let handle=get();
            if handle==0 {continue;}
            let load:unsafe extern "system" fn(*const c_char)->*const c_void=std::mem::transmute(load);
            let ctx=Context::from_loader_function_cstr(|n| {
                let ptr=load(n.as_ptr());
                if ptr.is_null(){GetProcAddress(module,n.as_ptr())}else{ptr}
            });
            if ctx.version().is_embedded && ctx.version().major>=3 {
                return Some((ctx,handle,get));
            }
        }
        None
    }
}

#[cfg(target_os="android")]
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_create_vulkan_v1(instance:u64, physical_device:u64, device:u64, queue:u64, queue_family:u32, anisotropy:u32) -> u64 {
    if [instance, physical_device, device, queue].contains(&0) { return 0; }
    std::panic::catch_unwind(|| {
        let Some(r) = crate::render::vulkan::world::External::new(drawnui::VulkanHandles {
            instance, physical_device, device, queue, queue_family, sampler_anisotropy: anisotropy != 0,
            hardware_buffers: false, sampler_ycbcr_conversion: false,
        }) else { return 0 };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let w = World3D::new(Camera3D::perspective(45.,0.05,500.));
        HOSTS.with_borrow_mut(|hosts| hosts.insert(id,Host { w,r:Back::Vulkan(r),live:None,reflections:ScreenReflections::default(),states:Default::default(),import_info:vec![],skies:vec![],pictures:vec![],nodes:vec![],glows:vec![],particles:vec![],rain:vec![],ribbons:vec![],stretches:vec![],marks:Default::default(),ortho:None }));
        id
    }).unwrap_or(0)
}

/// A world on the current EGL context (OpenGL ES 3), where the MAUI canvas fell back from
/// Vulkan. 0 when no context is current. Frames with dui_world_frame_gles_v1.
#[cfg(target_os="android")]
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_create_gles_v1() -> u64 {
    create(false)
}

#[cfg(target_os="android")]
#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetProcAddress(name: *const std::ffi::c_char) -> *const c_void;
}

#[cfg(not(world_metal))]
fn create(_angle:bool) -> u64 {
    std::panic::catch_unwind(|| {
        #[cfg(windows)]
        let angle=if _angle {unsafe{angle_context()}} else {None};
        #[cfg(windows)]
        let handle=if _angle {angle.as_ref().map_or(0,|x|x.1)}else{current()};
        #[cfg(not(windows))]
        let handle = current();
        if handle == 0 {
            return 0;
        }
        #[cfg(target_os = "emscripten")]
        let ctx = unsafe {
            Context::from_loader_function(|name| {
                emscripten_webgl_get_proc_address(CString::new(name).unwrap().as_ptr())
            })
        };
        #[cfg(mac_gl)]
        let ctx = unsafe { Context::from_loader_function(super::mac_gl_proc) };
        #[cfg(target_os = "linux")]
        let ctx = unsafe { Context::from_loader_function(super::linux_gl_proc) };
        #[cfg(target_os = "android")]
        let ctx = unsafe {
            Context::from_loader_function_cstr(|name| eglGetProcAddress(name.as_ptr()))
        };
        #[cfg(target_os = "android")]
        if !(ctx.version().is_embedded && ctx.version().major >= 3) {
            return 0;
        }
        #[cfg(windows)]
        let egl_current=angle.as_ref().map(|x|x.2);
        #[cfg(windows)]
        let ctx = if let Some((ctx,_,_))=angle {ctx} else { unsafe {
            Context::from_loader_function(|name| {
                let n = CString::new(name).unwrap();
                let p = wglGetProcAddress(n.as_ptr());
                if matches!(p as isize, -1..=3) {
                    GetProcAddress(GetModuleHandleA(c"opengl32.dll".as_ptr()), n.as_ptr())
                } else {
                    p
                }
            })
        }};
        let samples = unsafe { ctx.get_parameter_i32(gl::MAX_SAMPLES) }.clamp(1, 4);
        let r = Renderer {
            ctx,
            #[cfg(windows)]
            egl_current,
            handle,
            samples,
            exact_two: None,
            float_frames: None,
            res: Resources::default(),
            epoch: 0,
            failed: false,
            check: false,
        };
        let w = World3D::new(Camera3D::perspective(45., 0.05, 500.));
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        HOSTS.with_borrow_mut(|all| {
            all.insert(
                id,
                Host {
                    w,
                    #[cfg(not(target_os="android"))]
                    r,
                    #[cfg(target_os="android")]
                    r: Back::Gl(r),
                    live: None,
                    states: Default::default(),
                    import_info: Vec::new(), skies: Vec::new(), pictures: Vec::new(), nodes: Vec::new(),
                    glows: Vec::new(),
                    particles: Vec::new(),
                    rain: Vec::new(),
                    ribbons: Vec::new(),
                    stretches: Vec::new(),
                    marks: Default::default(),
                    ortho: None,
                    reflections: ScreenReflections::default(),
                },
            )
        });
        id
    })
    .unwrap_or(0)
}

#[cfg(target_os="android")]
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_cancel_vulkan_v1(id: u64) -> u32 {
    access(id, |h| {
        h.w.cancel_shader_warmup();
        match &mut h.r {
            Back::Vulkan(r) => r.cancel_warmup(),
            Back::Gl(r) => r.cancel_queue(),
        }
        1
    })
}

// SAFETY: out points to 3 writable u32 values. Return 0 error, 1 pending, 2 ready.
// Android: GLES worlds only (Vulkan warms up through dui_world_frame_vulkan_v1 mode 1).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_warmup_v1(id:u64,flags:u32,out:*mut [u32;3])->u32{
    access(id,|h|{
        if h.live.is_some() { return 0; }
        #[cfg(target_os="android")]
        let Back::Gl(r) = &mut h.r else { return 0 };
        #[cfg(not(target_os="android"))]
        let r = &mut h.r;
        if flags&1!=0 {r.cancel_queue();return 2;}
        if out.is_null(){return 0}
        h.w.screen_reflections=(flags&2!=0).then_some(h.reflections);
        #[cfg(world_metal)]
        { h.w.msaa = flags & 4 == 0; h.w.msaa_samples = if flags & 8 != 0 { 2 } else { 4 }; }
        match r.poll_queue(&h.w){
            Ok(s)=>{
                unsafe{*out=[s.ready as u32,s.total as u32,s.parallel as u32];}
                if s.complete {2}else{1}
            }
            Err(e)=>{fail!("World3D shader warm-up: {e}");0}
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_free_v1(id: u64) -> u32 {
    std::panic::catch_unwind(|| {
        HOSTS.with_borrow_mut(|all| {
            if all.get(&id).is_some_and(|h| h.r.is_current()) {
                all.remove(&id);
                1
            } else {
                0
            }
        })
    })
    .unwrap_or(0)
}

/// Context already lost. Never delete old GPU names on a replacement context.
/// Android: GLES worlds only.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_abandon_v1(id: u64) -> u32 {
    HOSTS.with_borrow_mut(|all| {
        #[cfg(target_os="android")]
        if !all.get(&id).is_some_and(|h| matches!(h.r, Back::Gl(_))) {
            return 0;
        }
        let Some(host) = all.remove(&id) else {
            return 0;
        };
        #[cfg(not(any(world_metal,target_os="android")))]
        {
            let mut host = host;
            host.r.res = Resources::default();
            host.r.handle = 0;
        }
        #[cfg(target_os="android")]
        if let Back::Gl(mut r) = host.r {
            r.res = Resources::default();
            r.handle = 0;
        }
        #[cfg(world_metal)]
        drop(host);
        1
    })
}

// SAFETY: caller pins position/normal/optional UV arrays of length n, indices of length count,
// and 8 material floats. All copied before return. Index validation precedes upload.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_mesh_v1(
    id: u64,
    n: u32,
    pos: *const [f32; 3],
    nor: *const [f32; 3],
    uv: *const [f32; 2],
    idx: *const u32,
    count: u32,
    params: *const [f32; 8],
    copies: u32,
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if n == 0
            || n > 10_000_000
            || count == 0
            || count > 30_000_000
            || copies == 0
            || copies > 1_000_000
            || pos.is_null()
            || nor.is_null()
            || idx.is_null()
            || params.is_null()
        {
            return 0;
        }
        // SAFETY: as the caller says.
        let Some((mesh, m)) = (unsafe { mesh_and_material(n as usize, pos, nor, uv, idx, count as usize, *params) }) else {
            return 0;
        };
        let mat = h.w.material(m);
        let mesh = h.w.mesh(mesh);
        for _ in 0..copies {
            h.nodes.push(h.w.add(None, mesh, mat, Mat4::IDENTITY));
        }
        1
    })
}

/// # Safety
/// `pos`, `nor` and `uv` (or null) point at `n` items, `idx` at `count`.
unsafe fn mesh_and_material(n: usize, pos: *const [f32; 3], nor: *const [f32; 3], uv: *const [f32; 2], idx: *const u32, count: usize, p: [f32; 8]) -> Option<(Mesh3D, Material3D)> {
    use std::slice::from_raw_parts as read;
    // SAFETY: as the caller says.
    let mesh = unsafe {
        let uv = if uv.is_null() { vec![[0.; 2]; n] } else { read(uv, n).to_vec() };
        Mesh3D::from_indexed(read(pos, n).to_vec(), read(nor, n).to_vec(), uv, read(idx, count).to_vec())
    };
    if !p.iter().all(|x| x.is_finite()) {
        return None;
    }
    let mut m = Material3D {
        shading: Shading::MetallicRoughness,
        color: Vec4::new(p[0], p[1], p[2], 1.),
        metallic: p[3].clamp(0., 1.),
        roughness: p[4].clamp(0., 1.),
        screen_reflection: p[7].clamp(0., 1.),
        ..Default::default()
    };
    m.set_clearcoat(Some((p[5], p[6])));
    Some((mesh.ok()?, m))
}

/// World3D::add_stretches as one node index: the node itself draws nothing and carries the
/// material, its stretches are its children. `cut` = size, far, error (infinity as in Rust);
/// `far_material` = the node index whose material the simple versions take, -1 = the same.
///
/// # Safety
/// As dui_world_mesh_v1; `cut` points at 3 floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_stretches_v1(
    id: u64,
    n: u32,
    pos: *const [f32; 3],
    nor: *const [f32; 3],
    uv: *const [f32; 2],
    idx: *const u32,
    count: u32,
    params: *const [f32; 8],
    cut: *const [f32; 3],
    far_material: i32,
) -> u32 {
    access(id, |h| {
        if h.live.is_some()
            || !(1..=10_000_000).contains(&n)
            || !(1..=30_000_000).contains(&count)
            || pos.is_null()
            || nor.is_null()
            || idx.is_null()
            || params.is_null()
            || cut.is_null()
        {
            return 0;
        }
        // SAFETY: as the caller says.
        let ([size, far, error], read) = unsafe { (*cut, mesh_and_material(n as usize, pos, nor, uv, idx, count as usize, *params)) };
        let Some((mesh, m)) = read else { return 0 };
        if !(size > 0. && far > 0. && error >= 0. && error.is_finite()) {
            return 0;
        }
        let far_material = if far_material == -1 { None } else {
            let node = usize::try_from(far_material).ok().and_then(|i| h.nodes.get(i)).copied();
            let Some((_, mat)) = node.and_then(|n| h.w.node(n).geometry) else { return 0 };
            Some(mat)
        };
        let mat = h.w.material(m);
        // One triangle that is never drawn, so every call that asks a node for its material finds it.
        let empty = h.w.mesh(Mesh3D::from_indexed(vec![[0.; 3]; 3], vec![[0., 1., 0.]; 3], vec![[0.; 2]; 3], vec![0, 1, 2]).unwrap());
        h.w.geometry(empty).set_draw_range(0..0);
        let surface = h.w.add(None, empty, mat, Mat4::IDENTITY);
        let parts = h.w.add_stretches(Some(surface), mesh, mat, Mat4::IDENTITY, crate::world::Stretches3D { size, far, error, far_material });
        h.stretches.push((h.nodes.len(), parts));
        h.nodes.push(surface);
        1
    })
}

/// Node::set_distant_range of a node with a far version, or of every stretch of a surface. Infinity: always the near one.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_distant_range_v1(id: u64, index: u32, near: f32, far: f32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else { return 0 };
        if !(near > 0. && near <= far) {
            return 0;
        }
        let parts = h.stretches.iter().find(|s| s.0 == index as usize).map_or(std::slice::from_ref(&node), |s| &s.1);
        let mut any = 0;
        for &part in parts {
            let part = h.w.node(part);
            any |= part.has_distant() as u32;
            part.set_distant_range(near, far);
        }
        any
    })
}

// SAFETY: transforms points to count consecutive System.Numerics matrices, args to 12 floats.
// Metal returns the borrowed resolve pointer at its native width. It remains valid
// until the next render or disposal. GL continues to return a 32-bit texture name.
#[cfg(world_metal)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_frame_metal_v1(
    id: u64,
    width: i32,
    height: i32,
    transforms: *const [f32; 16],
    count: u32,
    args: *const [f32; 12],
) -> *const c_void {
    let mut texture = std::ptr::null();
    if unsafe { frame(id, width, height, transforms, count, args, &mut texture) } == 0 {
        return std::ptr::null();
    }
    texture
}

// Template contributes only base mesh and material, never transform, visibility or nested LOD.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_lod_v1(id: u64, index: u32, template: i32, near: f32, far: f32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else { return 0 };
        // A surface in stretches has far versions of its own.
        if h.stretches.iter().any(|s| s.0 == index as usize || s.0 as i64 == template as i64) {
            return 0;
        }
        if template == -1 {
            h.w.node(node).clear_distant_lod();
            return 1;
        }
        if template < 0 || template as u32 == index || !(near > 0. && near <= far && (far * far).is_finite()) {
            return 0;
        }
        let Some(&other) = h.nodes.get(template as usize) else { return 0 };
        let Some((mesh, material)) = h.w.node(other).geometry else { return 0 };
        h.w.node(node).set_distant_lod(near, far, mesh, material);
        1
    })
}

/// Node::set_planar_mesh: planar reflections show the mesh and material of `template`, -1 = what the camera sees.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_planar_mesh_v1(id: u64, index: u32, template: i32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else { return 0 };
        // A surface in stretches draws nothing itself.
        if h.w.node(node).geometry.is_none() || h.stretches.iter().any(|s| s.0 == index as usize || s.0 as i64 == template as i64) {
            return 0;
        }
        let version = match template {
            -1 => None,
            i => {
                let other = usize::try_from(i).ok().and_then(|i| h.nodes.get(i)).copied();
                let Some(version) = other.and_then(|n| h.w.node(n).geometry) else { return 0 };
                Some(version)
            }
        };
        h.w.node(node).set_planar_mesh(version);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_parent_v1(id: u64, index: u32, parent: i32) -> u32 {
    access(id, |h| {
        let Some(&child) = h.nodes.get(index as usize) else { return 0 };
        let target = match parent {
            -1 => None,
            i => match h.nodes.get(i as usize) {
                Some(&node) => Some(node),
                None => return 0,
            },
        };
        h.w.set_parent(child, target) as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_visible_v1(id: u64, index: u32, enabled: u32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else { return 0 };
        h.w.node(node).visible = enabled != 0;
        1
    })
}

// Caller pins matrices and camera args until return. Vulkan also supplies writable
// storage for four u64 values (image, memory, allocation bytes and usage flags).
#[cfg(not(world_metal))]
#[cfg_attr(not(target_os="android"), unsafe(no_mangle))]
#[cfg_attr(target_os="android", unsafe(export_name = "dui_world_frame_vulkan_v1"))]
pub unsafe extern "C" fn dui_world_frame_v1(
    id:u64, width:i32, height:i32, transforms:*const [f32;16], count:u32, args:*const [f32;12],
    #[cfg(target_os="android")] mode:u32,
    #[cfg(target_os="android")] out:*mut [u64;4],
) -> u32 {
    unsafe { frame(id, width, height, transforms, count, args,
        #[cfg(target_os="android")] mode, #[cfg(target_os="android")] out) }
}

/// Android GLES worlds: arguments and result as dui_world_frame_v1 on desktop GL (the texture name).
#[cfg(target_os="android")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_frame_gles_v1(
    id:u64, width:i32, height:i32, transforms:*const [f32;16], count:u32, args:*const [f32;12],
) -> u32 {
    unsafe { frame(id, width, height, transforms, count, args, 0, std::ptr::null_mut()) }
}

unsafe fn frame(
    id:u64, width:i32, height:i32, transforms:*const [f32;16], count:u32, args:*const [f32;12],
    #[cfg(target_os="android")] mode:u32,
    #[cfg(target_os="android")] out:*mut [u64;4],
    #[cfg(world_metal)] texture: &mut *const c_void,
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if !(1..=16384).contains(&width)
            || !(1..=16384).contains(&height)
            || count as usize != h.nodes.len()
            || transforms.is_null()
            || args.is_null()
        {
            return 0;
        }
        let (matrices, a) = unsafe {
            (
                std::slice::from_raw_parts(transforms, count as usize),
                *args,
            )
        };
        if !a.iter().all(|v| v.is_finite())
            || a[6] <= 0.
            || a[6] >= 180.
            || a[7] <= 0.
            || a[8] <= a[7]
        {
            return 0;
        }
        let mut cam = Camera3D::perspective(a[6], a[7], a[8]);
        cam.ortho_height = h.ortho;
        cam.eye = Vec3::new(a[0], a[1], a[2]);
        cam.target = Vec3::new(a[3], a[4], a[5]);
        if (cam.eye - cam.target).cross(cam.up).length_squared() < 1e-12 {
            return 0;
        }
        for (&node, matrix) in h.nodes.iter().zip(matrices) {
            let m = Mat4::from_cols_array(matrix);
            if !m.is_finite() {
                return 0;
            }
            h.w.node(node).local = m;
        }
        // A clip that plays or holds places its nodes, the app's matrices place the others.
        h.w.place_animations(true);
        h.marks.place(&mut h.w);
        h.w.advance_sky();
        h.w.camera = cam;
        h.w.time = a[9];
        h.w.advance_particles();
        // Frame v1 keeps 0=off and 1=legacy on. 2 requests a strict two-sample ceiling.
        h.w.msaa = a[10] > 0.;
        h.w.msaa_samples = if a[10] == 2. { 2 } else { 4 };
        h.w.screen_reflections = (a[11] > 0.).then_some(h.reflections);
        let size = ISize::new(width, height);
        #[allow(unused_mut)] // GL takes it by value; Vulkan and Metal fill it here
        let mut stats = Stats {
            width,
            height,
            ..Default::default()
        };
        #[cfg(target_os="android")]
        {
            let r = match &mut h.r {
                Back::Vulkan(r) => r,
                // GLES: dui_world_frame_gles_v1 passes no out.
                Back::Gl(r) if out.is_null() => return gl_frame(r, &h.w, size, width, height, stats),
                Back::Gl(_) => return 0,
            };
            if out.is_null() || mode > 1 { return 0; }
            if mode == 1 {
                h.w.warm_up_shaders();
            } else {
                h.w.cancel_shader_warmup();
            }
            let result = r.render(&h.w, size, &mut stats);
            h.w.stats.set(stats);
            match result {
                Err(e) => { fail!("World3D Vulkan: {e}"); r.failed=true; 0 },
                Ok(_) if mode == 1 => {
                    let Some(Ok(status)) = h.w.shader_warmup() else {return 0};
                    unsafe { *out = [status.ready as u64,status.total as u64,status.parallel as u64,0]; }
                    if status.complete {2} else {1}
                }
                Ok(Some(image)) => {unsafe { *out = image; } 2}
                Ok(None) => 0,
            }
        }
        #[cfg(not(any(target_os="android", world_metal)))]
        return gl_frame(&mut h.r, &h.w, size, width, height, stats);
        #[cfg(world_metal)]
        {
        let result = h.r.frame(&h.w, size, width as f32 / height as f32, &mut stats);
        h.w.stats.set(stats);
        match result {
            Ok(tex) => {
                *texture = tex;
                1
            }
            Err(e) => {
                h.r.failed = true;
                fail!("World3D frame: {e}");
                0
            }
        }
        }
    })
}

/// A GL / GLES frame: states and specialised programs prepared first (`advance_ahead`), then the
/// world drawn into its texture; returns the texture name.
#[cfg(not(world_metal))]
fn gl_frame(r: &mut Renderer, w: &World3D, size: ISize, width: i32, height: i32, mut stats: Stats) -> u32 {
    r.advance_ahead(w);
    let result = unsafe { r.frame(w, size, width as f32 / height as f32, &mut stats) };
    unsafe { reset_after_frame(&r.ctx) };
    w.stats.set(stats);
    match result {
        Ok(tex) => tex,
        Err(e) => {
            r.failed = true;
            fail!("World3D frame: {e}");
            0
        }
    }
}

// Configuration calls never retain managed addresses. Scene mutations happen only after validation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_light_v1(
    id: u64,
    input: *const [f32; 22],
    size: u32,
    steps: u32,
) -> u32 {
    access(id, |h| {
        if input.is_null()
            || (size != 0 && (!size.is_power_of_two() || !(64..=4096).contains(&size)))
            || steps > 12
        {
            return 0;
        }
        let a = unsafe { *input };
        if !a.iter().all(|v| v.is_finite()) || (size != 0 && a[15] <= 0.01) {
            return 0;
        }
        let v = |i: usize| Vec3::new(a[i], a[i + 1], a[i + 2]);
        let Some(sun) = v(0).try_normalize() else {
            return 0;
        };
        h.w.sun_direction = sun;
        h.w.sun_color = v(3);
        h.w.sky_light = v(6);
        h.w.ground_light = v(9);
        h.w.clear = v(12);
        h.w.shadow = (size != 0).then(|| ShadowMap3D {
            resolution: size as i32,
            span: a[15],
            center: v(16),
            // 3x3 PCF taps include adjacent texels. Fixed world units on
            // coarse maps leave sloping receivers comparing against themselves.
            // Orthographic depth spans twice the shadow width.
            bias: 0.00035_f32.max(0.65 / size as f32),
            normal_bias: 0.002_f32.max(1.5 * a[15] / size as f32),
        });
        h.w.atmosphere = (a[19] > 0.).then(|| Atmosphere {
            density: a[19],
            height_falloff: a[20],
            shaft_strength: a[21],
            shaft_samples: steps as u8,
            ..Default::default()
        });
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_capture_v1(
    id: u64,
    kind: u32,
    selection: *const u32,
    count: u32,
    input: *const [f32; 4],
    size: u32,
    budget: u32,
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if kind > 1 || input.is_null() || count as usize > h.nodes.len() {
            return 0;
        }
        if count == 0 {
            if kind == 0 {
                h.w.set_planar_reflection(None)
            } else {
                h.w.set_reflection_probe(None)
            }
            return 1;
        }
        if selection.is_null() {
            return 0;
        }
        let ids = unsafe { std::slice::from_raw_parts(selection, count as usize) };
        if ids.iter().any(|&i| i as usize >= h.nodes.len()) {
            return 0;
        }
        let a = unsafe { *input };
        if kind == 0 {
            let Ok(mut p) = PlanarReflection::new(a[0], size) else {
                return 0;
            };
            for &i in ids {
                p.include(h.nodes[i as usize]);
            }
            h.w.set_planar_reflection(Some(p));
        } else {
            if budget > 6 {
                return 0;
            }
            let Ok(mut p) =
                ReflectionProbe::new(Vec3::new(a[0], a[1], a[2]), a[3], size, budget as u8)
            else {
                return 0;
            };
            for &i in ids {
                p.include(h.nodes[i as usize]);
            }
            h.w.set_reflection_probe(Some(p));
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_receiver_v1(id: u64, index: u32, planar: u32, probe: f32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        let material = h.w.material_mut(mat);
        material.planar_receiver = planar != 0;
        material.set_probe_strength(probe);
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_stats_v1(id: u64, out: *mut [u64; 8]) -> u32 {
    access(id, |h| {
        if out.is_null() {
            return 0;
        }
        let s = h.w.stats.get();
        unsafe {
            *out = [
                s.visible,
                s.batches,
                s.shadow_batches,
                s.ssr_batches,
                s.planar_batches,
                s.probe_faces,
                s.probe_batches,
                s.triangles,
            ]
            .map(|n| n as u64);
        }
        1
    })
}

/// The maps of a material by their slot in C#.
const MAPS: [&str; 7] = ["baseMap", "normalMap", "metalRoughMap", "aoMap", "emissiveMap", "wearMap", "decalMap"];

fn bind_map(h: &mut Host, mat: MaterialId, slot: u32, key: &str, mut tex: Texture) {
    let cutoff = h.w.material_mut(mat).alpha_cutoff;
    if slot == 0 && cutoff > 0. {
        tex = tex.with_alpha_coverage(cutoff);
    }
    let t = h.w.texture(tex);
    let m = h.w.material_mut(mat);
    m.textures.insert(key.into(), t);
    if slot == 5 {
        m.uniforms.insert("wearRepeat".into(), Uniform::Vec2([1., 1.]));
    }
}

// SAFETY: rgba points to length bytes pinned for this call. Each material owns its slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_map_v1(
    id: u64,
    index: u32,
    slot: u32,
    width: i32,
    height: i32,
    rgba: *const u8,
    length: u32,
    repeat: u32,
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        let Some(&key) = MAPS.get(slot as usize) else {
            return 0;
        };
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        if rgba.is_null()
            || !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || width * height * 4 != length as i32
        {
            return 0;
        }
        let pixels = unsafe { std::slice::from_raw_parts(rgba, length as usize) };
        let previous = h.w.material_mut(mat).textures.get(key).copied();
        if let Some(t) = previous {
            let image = h.w.texture_mut(t);
            if image.w != width || image.h != height || image.repeat != (repeat != 0) {
                return 0;
            }
            image.update(0, 0, width, height, pixels);
        } else {
            let tex = Texture::rgba(width, height, pixels.to_vec(), repeat != 0);
            bind_map(h, mat, slot, key, tex);
        }
        1
    })
}

/// dui_world_map_v1 from an image file: PNG, JPEG or KTX2.
///
/// # Safety
/// `file` points at `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_map_file_v1(id: u64, index: u32, slot: u32, file: *const u8, length: u32, repeat: u32) -> u32 {
    if file.is_null() {
        return 0;
    }
    // SAFETY: as the caller says.
    let file = unsafe { std::slice::from_raw_parts(file, length as usize) };
    access(id, |h| {
        let Some((_, mat)) = h.nodes.get(index as usize).and_then(|n| h.w.node(*n).geometry) else {
            return 0;
        };
        let Some(&key) = MAPS.get(slot as usize) else {
            return 0;
        };
        if h.live.is_some() {
            return 0;
        }
        let Some(tex) = Texture::decode(file, repeat != 0) else {
            return 0;
        };
        bind_map(h, mat, slot, key, tex);
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_wet_v1(id: u64, index: u32, params: *const [f32; 6]) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        if params.is_null() {
            return 0;
        }
        let p = unsafe { *params };
        if !p.iter().all(|x| x.is_finite()) {
            return 0;
        }
        let m = h.w.material_mut(mat);
        if p[0] > 0. && !m.textures.contains_key("wearMap") {
            return 0;
        }
        m.set_wetness((p[0] > 0.).then_some((p[0], p[1], p[2], p[3])));
        m.uniforms
            .insert("wearRepeat".into(), Uniform::Vec2([p[4], p[5]]));
        1
    })
}

// SAFETY: caller pins 3*width*height linear RGB floats and separate 4*width*height RGBA output.
// Map orientation matches EnvReader.Direction. Limit peaks before shared-range RGBA8 packing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_panorama_v1(
    id: u64,
    width: u32,
    height: u32,
    pixels: *const [f32; 3],
    output: *mut [u8; 4],
    side: u32,
    exposure: f32,
    peak: f32,
) -> u32 {
    // .NET passes 32-bit ints: a usize would read stray upper bits.
    let (width, height, side) = (width as usize, height as usize, side as usize);
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if !(8..=2048).contains(&height)
            || width != 2 * height
            || pixels.is_null()
            || output.is_null()
            || !(16..=512).contains(&side)
            || !exposure.is_finite()
            || exposure <= 0.
            || !(1.0..=64.0).contains(&peak)
        {
            return 0;
        }
        let rgb = unsafe { std::slice::from_raw_parts(pixels, width * height) };
        let sky = unsafe { std::slice::from_raw_parts_mut(output, width * height) };
        for (dst, src) in sky.iter_mut().zip(rgb) {
            let [r, g, b] = src.map(|x| {
                let v = (x * exposure).max(0.);
                (255. * (v / (1. + v)).sqrt()) as u8
            });
            *dst = [r, g, b, 255];
        }
        let faces = std::array::from_fn(|face| {
            let mut data = Vec::with_capacity(side * side);
            for row in 0..side {
                for col in 0..side {
                    let u = (2 * col + 1) as f32 / side as f32 - 1.;
                    let v = (2 * row + 1) as f32 / side as f32 - 1.;
                    let ray = match face {
                        0 => Vec3::new(1., -v, -u),
                        1 => Vec3::new(-1., -v, u),
                        2 => Vec3::new(u, 1., v),
                        3 => Vec3::new(u, -1., -v),
                        4 => Vec3::new(u, -v, 1.),
                        _ => Vec3::new(-u, -v, -1.),
                    }
                    .normalize();
                    let x = ((0.5 + ray.z.atan2(ray.x) / std::f32::consts::TAU) * width as f32)
                        as usize
                        % width;
                    let y = ((ray.y.acos() / std::f32::consts::PI * height as f32) as usize)
                        .min(height - 1);
                    data.push(rgb[y * width + x].map(|x| (x * exposure).max(0.).min(peak)));
                }
            }
            data
        });
        h.w.environment_hdr(side as i32, faces);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_adaptive_timing_v1(id: u64, downshift_ms: f32, upshift_ms: f32) -> u32 {
    access(id, |h| {
        h.w.resolution.set_adaptive_timing(AdaptiveTiming3D { downshift_ms, upshift_ms }).is_ok() as u32
    })
}

// Return positive scale as IEEE bits, zero on invalid parameters or stale handles.
// Hosted .NET uses caller dimensions, so scale is relative to the supplied render size.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_adaptive_v1(id: u64, hz: f32, dt_ms: f32, min: f32, max: f32) -> u32 {
    if !hz.is_finite() || hz <= 0. || !(0.25..=1.).contains(&min) || !(min..=1.).contains(&max) {
        return 0;
    }
    access(id, |h| {
        let r = &mut h.w.resolution;
        r.density = None;
        r.density_state = None;
        r.set_auto_refresh(hz);
        if r.minimum != min || r.maximum != max || dt_ms == 0. {
            r.minimum = min;
            r.maximum = max;
            r.scale = if dt_ms == 0. { max } else { r.scale.clamp(min, max) };
            r.reset();
        }
        r.sample(dt_ms);
        r.scale.to_bits()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_density_v1(id: u64, hz: f32, dt: f32, min: f32, max: f32,
    width: u32, height: u32, scale: f32, density: f32, budget: u32) -> u32 {
    if [hz, scale, density].iter().any(|v| !v.is_finite() || *v <= 0.)
        || !dt.is_finite() || dt < 0. || width == 0 || height == 0 || budget == 0
        || !(0.25..=1.).contains(&min) || !(min..=1.).contains(&max) {
        return 0;
    }
    access(id, |h| {
        let r = &mut h.w.resolution;
        r.minimum = min;
        r.maximum = max;
        r.set_auto_refresh(hz);
        r.density = Some(Density3D { pixels_per_point: density, pixel_budget: budget });
        if dt == 0. { r.density_state = None; }
        r.update_viewport(width as f32, height as f32, scale);
        r.sample(dt);
        r.scale.to_bits()
    })
}

/// ScreenReflections: ray steps (4 to 64), ray distance and surface thickness in world units.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_screen_reflections_v1(id: u64, steps: u32, distance: f32, thickness: f32) -> u32 {
    if !(4..=64).contains(&steps) || [distance, thickness].iter().any(|v| !v.is_finite() || *v <= 0.) {
        return 0;
    }
    access(id, |h| {
        h.reflections = ScreenReflections { steps: steps as u8, distance, thickness };
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_mirror_batches_v1(id: u64) -> u32 {
    access(id, |h| h.w.stats.get().reflection_batches as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_mirror_v1(id: u64, enabled: u32, height: f32) -> u32 {
    if enabled > 1 || !height.is_finite() { return 0; }
    access(id, |h| {
        h.w.mirror_y = (enabled != 0).then_some(height);
        1
    })
}

/// World3D::mirror_divisor: the mirror's size is the picture's divided by this, 1 to 255.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_mirror_divisor_v1(id: u64, divisor: u32) -> u32 {
    let Ok(divisor @ 1..) = u8::try_from(divisor) else { return 0 };
    access(id, |h| {
        h.w.mirror_divisor = divisor;
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_emissive_v1(
    id: u64, index: usize, r: f32, g: f32, b: f32, strength: f32,
) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index) else { return 0; };
        let Some((_, mat)) = h.w.node(node).geometry else { return 0; };
        h.w.material_mut(mat).set_emissive(Vec3::new(r, g, b), strength).is_ok() as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_reflected_v1(id: u64, index: usize, reflected: u32) -> u32 {
    if reflected > 1 { return 0; }
    access(id, |h| {
        let Some(&node) = h.nodes.get(index) else { return 0; };
        let Some((_, mat)) = h.w.node(node).geometry else { return 0; };
        h.w.material_mut(mat).reflected = reflected != 0;
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_disabled_features_v1(id: u64, bits: u32) -> u32 {
    let Some(mask) = WorldFeatures3D::from_bits(bits) else { return 0; };
    access(id, |h| {
        h.w.set_disabled_features(mask);
        1
    })
}

/// World3D::ambient_occlusion; a radius or intensity of 0 turns it off.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_occlusion_v1(id: u64, radius: f32, intensity: f32) -> u32 {
    access(id, |h| {
        if !(radius >= 0. && radius.is_finite() && intensity >= 0. && intensity.is_finite()) {
            return 0;
        }
        h.w.ambient_occlusion = (radius > 0. && intensity > 0.).then_some(crate::world::AmbientOcclusion3D { radius, intensity });
        1
    })
}

/// World3D::hdr: 1 on, 0 off.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_hdr_v1(id: u64, on: u32) -> u32 {
    access(id, |h| {
        h.w.hdr = on != 0;
        1
    })
}

/// World3D::near_shadows: the widths of the near shadow maps, 0 = none.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_near_shadows_v1(id: u64, near: f32, middle: f32) -> u32 {
    if !(near.is_finite() && middle.is_finite()) {
        return 0;
    }
    access(id, |h| {
        h.w.near_shadows = [near, middle];
        1
    })
}

/// World3D::prepare_state for .NET: setter calls after this go to a copy of the world, until
/// dui_world_prepare_end_v1. Frames and uploads (meshes, textures, panoramas) answer 0 meanwhile.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_prepare_begin_v1(id: u64) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        let copy = h.w.state_copy();
        h.live = Some((std::mem::replace(&mut h.w, copy), h.ortho, h.reflections));
        1
    })
}

/// Ends dui_world_prepare_begin_v1: the changed copy is prepared, calls go to the live world
/// again. `msaa` and `screen_reflections` are the state's frame arguments (as in
/// dui_world_frame_v1: msaa 0 off, 1 on, 2 two samples; reflections 0/1). The state's number
/// for dui_world_state_ready_v1 / _free_v1; 0 when no copy was begun.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_prepare_end_v1(id: u64, msaa: u32, screen_reflections: u32) -> u64 {
    let mut state = 0;
    access(id, |h| {
        let Some((live, ortho, reflections)) = h.live.take() else { return 0 };
        let mut copy = std::mem::replace(&mut h.w, live);
        copy.camera.ortho_height = h.ortho;
        h.ortho = ortho;
        copy.msaa = msaa > 0;
        copy.msaa_samples = if msaa == 2 { 2 } else { 4 };
        copy.screen_reflections = (screen_reflections > 0).then_some(h.reflections);
        h.reflections = reflections;
        let s = h.w.push_prepared(copy);
        state = s.id();
        h.states.insert(state, s);
        1
    });
    state
}

/// World3D::is_state_ready for .NET: 1 ready, 0 not yet (or between begin and end).
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_state_ready_v1(id: u64, state: u64) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        let Some(s) = h.states.get(&state) else { return 1 };
        h.w.is_state_ready(s) as u32
    })
}

/// Drops a state made with dui_world_prepare_end_v1: its preparation ends, what was built stays.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_state_free_v1(id: u64, state: u64) -> u32 {
    access(id, |h| h.states.remove(&state).is_some() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_smaa_v1(id: u64, on: u32) -> u32 {
    access(id, |h| {
        // 0 off, 1 on, 2 not set by the app: SMAA where the main pass draws with one sample.
        if on > 2 { return 0; }
        h.w.smaa = on == 1;
        h.w.smaa_auto = on == 2;
        1
    })
}

/// World3D::sharpen: 0 = off, up to 1. Values the picture cannot use count as 0 or 1.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_sharpen_v1(id: u64, amount: f32) -> u32 {
    access(id, |h| {
        h.w.sharpen = amount;
        1
    })
}

/// Specialised shader programs during play (`World3D::specialized_shaders`, Vulkan and Metal): 1 on, 0 off.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_specialized_shaders_v1(id: u64, on: u32) -> u32 {
    access(id, |h| {
        h.w.specialized_shaders = on != 0;
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_visibility_v1(id: u64, distance: f32) -> u32 {
    if !distance.is_finite() || distance < 0. { return 0; }
    access(id, |h| {
        h.w.visibility_distance = (distance > 0.).then_some(distance);
        1
    })
}

/// Orthographic camera: `height` > 0 is the view height in world units, 0 goes back to
/// perspective; negative or non-finite returns 0.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_ortho_height_v1(id: u64, height: f32) -> u32 {
    if !height.is_finite() || height < 0. { return 0; }
    access(id, |h| {
        h.ortho = (height > 0.).then_some(height);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_world_surface_v1(
    id: u64,
    index: u32,
    reflectivity: f32,
    exposure: f32,
    cutoff: f32,
    flags: u32,
) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        if !(0.0..=1.0).contains(&reflectivity)
            || !(0.0..=1.0).contains(&cutoff)
            || !exposure.is_finite()
            || exposure < 0.
        {
            return 0;
        }
        let m = h.w.material_mut(mat);
        m.reflectivity = reflectivity;
        m.exposure = exposure;
        m.alpha_cutoff = cutoff;
        m.double_sided = flags & 1 != 0;
        let marks = h.marks.groups.iter().any(|(i, _)| *i == index as usize);
        let blended = flags & 16 != 0 || marks;
        m.blend = if blended { Blend::Alpha } else { Blend::Opaque };
        m.depth_write = !blended;
        m.shading = if flags & 2 != 0 {
            Shading::Unlit
        } else {
            Shading::MetallicRoughness
        };
        m.receives_shadow = flags & 4 != 0;
        if let Some(&t) = m.textures.get("baseMap") {
            let image = h.w.texture_mut(t);
            let limit = (cutoff > 0.).then(|| (cutoff * 255.).ceil() as u8);
            if image.coverage != limit {
                image.unpack();
                image.coverage = limit;
                image.dirty.set(Some([0, 0, image.w, image.h]));
            }
        }
        for &id in h.nodes.iter().chain(h.stretches.iter().flat_map(|s| &s.1)) {
            let item = h.w.node(id);
            if item.geometry.is_some_and(|(_, material)| material == mat) {
                item.casts_shadow = flags & 8 != 0 && !marks;
            }
        }
        1
    })
}

// SAFETY: C# pins count contiguous groups of eight floats. Null allowed only for empty list.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_points_v1(id: u64, input: *const [f32; 8], count: u32) -> u32 {
    access(id, |h| {
        if count == 0 {
            h.w.set_point_lights(&[]);
            return 1;
        }
        if input.is_null() || count as usize > isize::MAX as usize / 32 {
            return 0;
        }
        let rows = unsafe { std::slice::from_raw_parts(input, count as usize) };
        h.w.replace_points(rows.iter().map(|a| PointLight3D {
            position: Vec3::from_slice(&a[..3]),
            color: Vec3::from_slice(&a[3..6]),
            intensity: a[6],
            radius: a[7],
        }));
        1
    })
}

// SAFETY: C# pins count contiguous groups of 14 floats: position, direction, color, intensity,
// range, inner and outer half-angles in degrees, fog scatter. Null allowed only for an empty list.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_spots_v1(id: u64, input: *const [f32; 14], count: u32) -> u32 {
    access(id, |h| {
        if count == 0 {
            h.w.set_spot_lights(&[]);
            return 1;
        }
        if input.is_null() || count as usize > isize::MAX as usize / 56 {
            return 0;
        }
        let rows = unsafe { std::slice::from_raw_parts(input, count as usize) };
        if !rows.iter().flatten().all(|v| v.is_finite()) || rows.iter().any(|a| a[13] < 0.) {
            return 0;
        }
        let spots: Vec<SpotLight3D> = rows.iter().map(|a| SpotLight3D {
            position: Vec3::from_slice(&a[..3]),
            direction: Vec3::from_slice(&a[3..6]),
            color: Vec3::from_slice(&a[6..9]),
            intensity: a[9],
            range: a[10],
            inner_angle: a[11],
            outer_angle: a[12],
            fog_scatter: a[13],
        }).collect();
        h.w.set_spot_lights(&spots);
        1
    })
}

/// Material3D::depth_fade (world units, 0 = off) of a mesh node's material.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_depth_fade_v1(id: u64, index: u32, units: f32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        fade(h, node, units)
    })
}

/// A Radiance .hdr panorama for dui_world_sky_v1, read off the frame. Its number from 1, 0 when it
/// is no such file.
///
/// # Safety
/// `bytes` points at `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_sky_image_v1(id: u64, bytes: *const u8, length: u32, max_width: u32) -> u32 {
    if bytes.is_null() || !(64..=8192).contains(&max_width) {
        return 0;
    }
    // SAFETY: as the caller says.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, length as usize) };
    if crate::env::header(bytes).is_err() {
        return 0;
    }
    access(id, |h| {
        h.skies.push(crate::EnvironmentImage::from_hdr(bytes.to_vec(), max_width));
        h.skies.len() as u32
    })
}

/// World3D::set_sky with a picture of dui_world_sky_image_v1, 0 = no sky.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_sky_v1(id: u64, image: u32, intensity: f32, rotation: f32, fade: f32) -> u32 {
    if ![intensity, rotation, fade].iter().all(|v| v.is_finite()) || intensity < 0. || fade < 0. {
        return 0;
    }
    access(id, |h| {
        let sky = match image {
            0 => None,
            n => match h.skies.get(n as usize - 1) {
                Some(image) => Some(crate::world::Sky3D { image: image.clone(), intensity, rotation }),
                None => return 0,
            },
        };
        h.w.set_sky(sky, fade);
        1
    })
}

/// 1 = the sky is as set, 2 = still being read, made or faded in.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_sky_state_v1(id: u64) -> u32 {
    access(id, |h| 1 + h.w.sky_busy() as u32)
}

/// The second UV set of a mesh node (every copy of the mesh), read by its occlusion map:
/// Material3D::occlusion_uv2. `count` must be the mesh's vertex count.
///
/// # Safety
/// `uv` points at `count` pairs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_occlusion_uv_v1(id: u64, index: u32, uv: *const [f32; 2], count: u32) -> u32 {
    access(id, |h| {
        let Some((mesh, mat)) = h.nodes.get(index as usize).and_then(|n| h.w.node(*n).geometry) else {
            return 0;
        };
        let geo = h.w.geometry(mesh);
        if h.live.is_some() || uv.is_null() || geo.vertices.len() != count as usize {
            return 0;
        }
        // SAFETY: as the caller says.
        let uv = unsafe { std::slice::from_raw_parts(uv, count as usize) };
        if !uv.iter().flatten().all(|v| v.is_finite()) {
            return 0;
        }
        for (v, [x, y]) in geo.vertices.iter_mut().zip(uv) {
            v.attributes[0] = [*x, *y, 0., 0.];
        }
        geo.dirty.set(Some((0, count as usize)));
        h.w.material_mut(mat).occlusion_uv2 = true;
        1
    })
}

/// Material3D::srgb_maps of a mesh node's material.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_srgb_v1(id: u64, index: u32, on: u32) -> u32 {
    access(id, |h| {
        let Some((_, mat)) = h.nodes.get(index as usize).and_then(|n| h.w.node(*n).geometry) else {
            return 0;
        };
        h.w.material_mut(mat).srgb_maps = on != 0;
        1
    })
}

/// Material3D::thin_glass of a mesh node's material. On also blends it (Blend::Alpha, no depth
/// write), which thin glass needs; off keeps the blend.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_glass_v1(id: u64, index: u32, on: u32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        let m = h.w.material_mut(mat);
        m.thin_glass = on != 0;
        if on != 0 {
            m.blend = Blend::Alpha;
            m.depth_write = false;
        }
        1
    })
}

/// A picture for particle sheets from an image file (PNG, JPEG, KTX2). Its number from 1, 0
/// when it cannot be read.
///
/// # Safety
/// `file` points at `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_picture_v1(id: u64, file: *const u8, length: u32) -> u32 {
    if file.is_null() {
        return 0;
    }
    // SAFETY: as the caller says.
    let file = unsafe { std::slice::from_raw_parts(file, length as usize) };
    access(id, |h| {
        if h.live.is_some() {
            return 0;
        }
        let Some(tex) = Texture::decode(file, false) else {
            return 0;
        };
        let t = h.w.texture(tex);
        h.pictures.push(t);
        h.pictures.len() as u32
    })
}

/// ParticleSheet3D of an emitter: `counts` = picture, columns, rows, frames, random start;
/// `values` = loops, rotation, spin, fade in, fade out. 0 = refused.
///
/// # Safety
/// Both pointers are null or point at their arrays.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_particle_sheet_v1(id: u64, index: u32, counts: *const [u32; 5], values: *const [f32; 5]) -> u32 {
    // SAFETY: as the caller says.
    let (Some(&[picture, columns, rows, frames, start]), Some(&[loops, rotation, spin, fade_in, fade_out])) = (unsafe { (counts.as_ref(), values.as_ref()) }) else {
        return 0;
    };
    access(id, |h| {
        let image = (picture as usize).checked_sub(1).and_then(|i| h.pictures.get(i));
        let (Some(&(node, _)), Some(&image), None) = (h.particles.get(index as usize), image, &h.live) else {
            return 0;
        };
        let sheet = crate::world::ParticleSheet3D { image, columns, rows, frames, loops, random_start: start != 0, rotation, spin, fade: [fade_in, fade_out] };
        h.w.set_particle_sheet(node, sheet).is_ok() as u32
    })
}

/// ParticleSystem3D::depth_fade (world units, 0 = off), same index as dui_world_particle_state_v1.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_particle_fade_v1(id: u64, index: u32, units: f32) -> u32 {
    access(id, |h| {
        let Some(&(node, _)) = h.particles.get(index as usize) else {
            return 0;
        };
        fade(h, node, units)
    })
}

/// ParticleSystem3D::world_space, lit and exposure of an emitter, before the first frame:
/// `values` = 1 for world space, lit, exposure. 0 = refused.
///
/// # Safety
/// `values` is null or points at 3 floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_particle_space_v1(id: u64, index: u32, values: *const [f32; 3]) -> u32 {
    // SAFETY: as the caller says.
    let Some(&[space, lit, exposure]) = (unsafe { values.as_ref() }) else {
        return 0;
    };
    access(id, |h| {
        let (Some((node, p)), None) = (h.particles.get(index as usize).copied(), &h.live) else {
            return 0;
        };
        if !(0. ..=1.).contains(&lit) || !(exposure >= 0. && exposure.is_finite()) {
            return 0;
        }
        h.w.set_particle_space(node, ParticleSystem3D { world_space: space > 0., lit, exposure, ..p });
        1
    })
}

fn fade(h: &mut Host, node: NodeId, units: f32) -> u32 {
    if !(units >= 0. && units.is_finite()) {
        return 0;
    }
    let Some((_, mat)) = h.w.node(node).geometry else {
        return 0;
    };
    h.w.material_mut(mat).depth_fade = units;
    1
}


// SAFETY: one pinned block of 15 floats. Glow handles do not consume mesh transform slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_glow_v1(id: u64, parent: i32, params: *const [f32; 15]) -> u32 {
    access(id, |h| {
        if params.is_null() || h.glows.len() >= 1_000_000 {
            return 0;
        }
        let a = unsafe { *params };
        if !a.iter().all(|v| v.is_finite()) {
            return 0;
        }
        let root = match parent {
            -1 => None,
            i => match h.nodes.get(i as usize) {
                Some(&n) => Some(n),
                None => return 0,
            },
        };
        let node = h.w.add_glow(
            root,
            Vec3::from_slice(&a),
            Glow3D {
                color: Vec3::from_slice(&a[3..]),
                intensity: a[6],
                size: a[7],
                min_pixels: a[8],
                fade_start: a[9],
                max_distance: a[10],
                direction: Vec3::from_slice(&a[11..]),
                power: a[14],
            },
        );
        h.glows.push(node);
        h.glows.len() as u32
    })
}

// SAFETY: colors points to count linear RGB/intensity tuples. Validate before mutation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_glow_tints_v1(
    id: u64,
    first: u32,
    colors: *const [f32; 4],
    count: u32,
) -> u32 {
    access(id, |h| {
        let Some(nodes) = h
            .glows
            .get(first as usize..)
            .and_then(|v| v.get(..count as usize))
        else {
            return 0;
        };
        if nodes.is_empty() {
            return 1;
        }
        if colors.is_null() {
            return 0;
        }
        let tints = unsafe { std::slice::from_raw_parts(colors, nodes.len()) };
        if !tints.iter().flatten().all(|v| v.is_finite() && *v >= 0.) {
            return 0;
        }
        for (&node, &color) in nodes.iter().zip(tints) {
            let n = h.w.node(node);
            n.tint = Vec4::from_array(color);
            n.visible = color[3] > 0.;
        }
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_finish_v1(id: u64, params: *const [f32; 11]) -> u32 {
    access(id, |h| {
        if params.is_null() {
            h.w.post_processing = None;
            return 1;
        }
        let a = unsafe { *params };
        if !a.iter().all(|v| v.is_finite()) {
            return 0;
        }
        h.w.post_processing = PostProcessing3D {
            bloom: a[0],
            threshold: a[1],
            focus_distance: a[2],
            focus_range: a[3],
            blur_pixels: a[4],
            exposure: a[5],
            contrast: a[6],
            saturation: a[7],
            balance: Vec3::from_slice(&a[8..]),
        }
        .active();
        1
    })
}

/// World3D::set_color_look: `params` = exposure, contrast, saturation, balance r g b; `picture`
/// from dui_world_picture_v1, 0 = no table. Null params = no look. 0 = refused.
///
/// # Safety
/// `params` is null or points to 6 floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_look_v1(id: u64, params: *const [f32; 6], picture: u32) -> u32 {
    // SAFETY: as the caller says.
    let params = unsafe { params.as_ref() };
    access(id, |h| {
        let Some(&[exposure, contrast, saturation, r, g, b]) = params else {
            return h.w.set_color_look(None).is_ok() as u32;
        };
        let table = (picture as usize).checked_sub(1).map(|i| h.pictures.get(i).copied());
        if table == Some(None) {
            return 0;
        }
        let look = crate::world::ColorLook3D { balance: Vec3::new(r, g, b), exposure, contrast, saturation, table: table.flatten() };
        h.w.set_color_look(Some(look)).is_ok() as u32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_tint_v1(id: u64, index: u32, rgba: *const [f32; 4]) -> u32 {
    access(id, |h| {
        let Some(&n) = h.nodes.get(index as usize) else {
            return 0;
        };
        if rgba.is_null() {
            return 0;
        }
        let c = Vec4::from_array(unsafe { *rgba });
        if !c.is_finite() {
            return 0;
        }
        h.w.node(n).tint = c;
        for &part in h.stretches.iter().filter(|s| s.0 == index as usize).flat_map(|s| &s.1) {
            h.w.node(part).tint = c;
        }
        1
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_particles_v1(
    id: u64,
    parent: i32,
    count: u32,
    seed: u32,
    params: *const [f32; 24],
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if params.is_null() {
            return 0;
        }
        let a = unsafe { *params };
        let root = match parent {
            -1 => None,
            i => match h.nodes.get(i as usize) {
                Some(&n) => Some(n),
                None => return 0,
            },
        };
        let v = |i: usize| Vec3::from_slice(&a[i..]);
        let opts = ParticleSystem3D {
            count,
            seed,
            extent: v(3),
            velocity: v(6),
            spread: v(9),
            acceleration: v(12),
            lifetime: a[15],
            size: [a[16], a[17]],
            aspect: a[18],
            color: Vec4::from_slice(&a[19..]),
            additive: a[23] > 0.,
            ..Default::default()
        };
        let Ok(n) = h.w.add_particles(root, v(0), opts) else {
            return 0;
        };
        h.particles.push((n, opts));
        h.particles.len() as u32
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_particle_state_v1(
    id: u64,
    index: u32,
    params: *const [f32; 5],
) -> u32 {
    access(id, |h| {
        let Some(&(n, _)) = h.particles.get(index as usize) else {
            return 0;
        };
        if params.is_null() {
            return 0;
        }
        let a = unsafe { *params };
        if !a.iter().all(|v| v.is_finite()) {
            return 0;
        }
        h.w.set_particle_state(n, Vec3::from_slice(&a), a[3], a[4]);
        1
    })
}

/// Taps of the soft shadow filter per pixel of this world: 1, 4, 9 or 16, other numbers take the
/// nearest; 0 = follow the app-wide value (`set_shadow_samples`, 4 by default).
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_shadow_samples_v1(id: u64, samples: u32) -> u32 {
    access(id, |h| {
        h.w.shadow_samples = (samples != 0).then(|| crate::shadow_samples_of(samples.min(255) as u8));
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_ambient_v1(id: u64, params: *const [f32; 7]) -> u32 {
    access(id, |h| {
        if params.is_null() {
            return 0;
        }
        let a = unsafe { *params };
        if !a.iter().all(|v| v.is_finite() && *v >= 0.) {
            return 0;
        }
        h.w.environment_intensity = a[0];
        if let Some(air) = h.w.atmosphere.as_mut() {
            air.color = Vec3::from_slice(&a[1..]);
            air.sun_color = Vec3::from_slice(&a[4..]);
        }
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_object_motion_v1(id: u64, index: u32, enabled: u32) -> u32 {
    access(id, |h| {
        let Some(&n) = h.nodes.get(index as usize) else {
            return 0;
        };
        h.w.set_object_motion(n, enabled != 0);
        1
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_shutter_v1(id: u64, seconds: f32, reset: u32) -> u32 {
    access(id, |h| {
        if !seconds.is_finite() || seconds < 0. {
            return 0;
        }
        h.w.shutter = seconds;
        if reset != 0 {
            h.w.reset_motion_history();
        }
        1
    })
}

/// World3D::heat_haze[index]: start, end, radius, strength, flow_speed; null turns it off.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_heat_haze_v1(id: u64, index: u32, params: *const [f32; 9]) -> u32 {
    access(id, |h| {
        let Some(place) = h.w.heat_haze.get_mut(index as usize) else {
            return 0;
        };
        if params.is_null() {
            *place = None;
            return 1;
        }
        // SAFETY: the caller gives null or nine floats.
        let a = unsafe { &*params };
        if a.iter().any(|v| !v.is_finite()) || a[6] <= 0. || a[7] < 0. || a[8] < 0. {
            return 0;
        }
        *place = Some(crate::world::HeatHaze {
            start: Vec3::new(a[0], a[1], a[2]),
            end: Vec3::new(a[3], a[4], a[5]),
            radius: a[6],
            strength: a[7],
            flow_speed: a[8],
        });
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_volume_v1(id: u64, params: *const [f32; 23]) -> u32 {
    access(id, |h| {
        if params.is_null() {
            h.w.volumetric_fog = None;
            return 1;
        }
        let a = unsafe { *params };
        if !a.iter().all(|v| v.is_finite()) {
            return 0;
        }
        let v = |i: usize| Vec3::from_slice(&a[i..]);
        h.w.volumetric_fog = VolumetricFog3D {
            density: a[0],
            base_height: a[1],
            height_falloff: a[2],
            start: a[3],
            strength: a[4],
            color: v(5),
            sun_color: v(8),
            offset: v(11),
            wind: v(14),
            scale: a[17],
            variation: a[18],
            distance: a[19],
            steps: a[20] as u8,
            divisor: a[21] as u8,
            light_scatter: a[22],
        }
        .active();
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_rain_v1(
    id: u64,
    count: u32,
    seed: u32,
    params: *const [f32; 16],
) -> u32 {
    access(id, |h| {
        if params.is_null() {
            return 0;
        }
        let a = unsafe { *params };
        let opts = Rain3D {
            count,
            seed,
            half_width: a[3],
            half_depth: a[4],
            height: a[5],
            wind: [a[6], a[7]],
            fall_speed: a[8],
            shutter: a[9],
            width: a[10],
            ripple_radius: a[11],
            color: Vec4::from_slice(&a[12..]),
        };
        let Ok(n) = h.w.add_rain(Vec3::from_slice(&a), opts) else {
            return 0;
        };
        h.rain.push(n);
        h.rain.len() as u32
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_rain_state_v1(
    id: u64,
    index: u32,
    params: *const [f32; 7],
) -> u32 {
    access(id, |h| {
        let Some(&n) = h.rain.get(index as usize) else {
            return 0;
        };
        if params.is_null() {
            return 0;
        }
        let a = unsafe { *params };
        if !a.iter().all(|v| v.is_finite()) {
            return 0;
        }
        h.w.set_rain_state(n, Vec3::from_slice(&a), a[3], a[4], a[5], a[6]);
        1
    })
}

// Hook sources are few and live as long as the process: programs are keyed by &'static str.
// ponytail: one leak per distinct source; an app generating sources per frame would grow memory.
fn intern(src: String) -> &'static str {
    static SEEN: std::sync::Mutex<Option<HashMap<String, &'static str>>> = std::sync::Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashMap::new);
    if let Some(&s) = seen.get(&src) {
        return s;
    }
    let s: &'static str = Box::leak(src.clone().into_boxed_str());
    seen.insert(src, s);
    s
}

// SAFETY: utf8 points to length bytes pinned for this call. Length 0 restores the built-in stage.
// The GLSL is placed before the standard fragment stage: define MATERIAL_DECAL with
// vec4 materialDecal(vec2 uv, vec4 filtered) and/or MATERIAL_SURFACE with
// void materialSurface(vec3 pos, vec2 uv, vec4 attr, vec4 instance, inout vec3 albedo, inout vec3 n, inout vec3 coat).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_hooks_v1(id: u64, index: u32, utf8: *const u8, length: u32) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        let fragment = if length == 0 {
            None
        } else {
            if utf8.is_null() || length > 1 << 20 {
                return 0;
            }
            let bytes = unsafe { std::slice::from_raw_parts(utf8, length as usize) };
            let Ok(hooks) = std::str::from_utf8(bytes) else {
                return 0;
            };
            Some(intern(FS.replacen("#version 330 core\n", &format!("#version 330 core\n{hooks}\n"), 1)))
        };
        h.w.material_mut(mat).fragment = fragment;
        1
    })
}

// SAFETY: name points to name_length UTF-8 bytes, values to count floats (1..=4), pinned for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_uniform_v1(
    id: u64,
    index: u32,
    name: *const u8,
    name_length: u32,
    values: *const f32,
    count: u32,
) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else {
            return 0;
        };
        let Some((_, mat)) = h.w.node(node).geometry else {
            return 0;
        };
        if name.is_null() || values.is_null() || !(1..=256).contains(&name_length) || !(1..=4).contains(&count) {
            return 0;
        }
        let (name, v) = unsafe {
            (
                std::slice::from_raw_parts(name, name_length as usize),
                std::slice::from_raw_parts(values, count as usize),
            )
        };
        let Ok(name) = std::str::from_utf8(name) else {
            return 0;
        };
        if !v.iter().all(|x| x.is_finite()) {
            return 0;
        }
        let u = match v {
            [x] => Uniform::Float(*x),
            [x, y] => Uniform::Vec2([*x, *y]),
            [x, y, z] => Uniform::Vec3(Vec3::new(*x, *y, *z)),
            [x, y, z, w] => Uniform::Vec4(Vec4::new(*x, *y, *z, *w)),
            _ => return 0,
        };
        h.w.material_mut(mat).uniforms.insert(name.into(), u);
        1
    })
}

/// A `MaterialShader3D` of C#, and the last text handed out of it.
pub struct NetMaterialShader {
    shader: super::super::MaterialShader3D,
    text: String,
}

/// SAFETY: `at` points to `length` bytes, or is null for none.
unsafe fn text<'a>(at: *const u8, length: u32) -> Option<&'a str> {
    if at.is_null() || length > 1 << 20 {
        return (length == 0).then_some("");
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(at, length as usize) }).ok()
}

/// The material of records split by a zero byte, each a letter, a name, a tab and the rest:
/// `T` a text, `W` a text while a picture is there (its name), `B` `I` `F` a value built in
/// (its name), `R` raw. Null = not such a list. Free it with `dui_material_shader_free_v1`.
///
/// # Safety
/// `records` points to `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_material_shader_v1(records: *const u8, length: u32) -> *mut NetMaterialShader {
    let Some(records) = (unsafe { text(records, length) }) else {
        return std::ptr::null_mut();
    };
    let made = std::panic::catch_unwind(|| {
        let mut m = super::super::MaterialShader3D::new(Vec::<String>::new());
        for record in records.split('\0') {
            let (kind, rest) = record.split_at_checked(1)?;
            let (name, value) = rest.split_once('\t')?;
            m = match kind {
                "T" => m.with(value.to_string()),
                "W" => m.when(name, value.to_string()),
                "B" => m.fixed(name, value == "1"),
                "I" => m.fixed(name, value.parse::<i32>().ok()?),
                "F" => m.fixed(name, value.parse::<f32>().ok()?),
                "R" => m.raw(),
                _ => return None,
            };
        }
        Some(m)
    });
    match made {
        Ok(Some(shader)) => Box::into_raw(Box::new(NetMaterialShader { shader, text: String::new() })),
        _ => std::ptr::null_mut(),
    }
}

/// The SkSL effect Skia checks: with every picture (`all` 1) or none. `out` stays valid until the
/// next call with this shader. Returns its length.
///
/// # Safety
/// `shader` comes from `dui_material_shader_v1`, `out` points to one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_material_shader_text_v1(shader: *mut NetMaterialShader, all: u32, out: *mut *const u8) -> u32 {
    let Some(s) = (unsafe { shader.as_mut() }) else {
        return 0;
    };
    s.text = s.shader.effect(if all != 0 { u64::MAX } else { 0 }).0;
    unsafe { *out = s.text.as_ptr() };
    s.text.len() as u32
}

/// What is wrong with the texts, named by text and line: Skia's `log` about the effect of `all`, or
/// without a log the library's own check. 0 = nothing. `out` as above.
///
/// # Safety
/// As `dui_material_shader_text_v1`; `log` points to `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_material_shader_check_v1(shader: *mut NetMaterialShader, all: u32, log: *const u8, length: u32, out: *mut *const u8) -> u32 {
    let (Some(s), Some(log)) = (unsafe { (shader.as_mut(), text(log, length)) }) else {
        return 0;
    };
    s.text = match log {
        "" => s.shader.check().err().unwrap_or_default(),
        log => s.shader.told(if all != 0 { u64::MAX } else { 0 }, log),
    };
    unsafe { *out = s.text.as_ptr() };
    s.text.len() as u32
}

/// # Safety
/// `shader` comes from `dui_material_shader_v1` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_material_shader_free_v1(shader: *mut NetMaterialShader) {
    if !shader.is_null() {
        drop(unsafe { Box::from_raw(shader) });
    }
}

/// Gives a material its SkSL; null takes it away. 0 = not such a group.
///
/// # Safety
/// `shader` is null or comes from `dui_material_shader_v1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_material_shader_v1(id: u64, index: u32, shader: *const NetMaterialShader) -> u32 {
    let shader = unsafe { shader.as_ref() }.map(|s| s.shader.clone());
    access(id, |h| {
        let Some((_, mat)) = h.nodes.get(index as usize).and_then(|n| h.w.node(*n).geometry) else {
            return 0;
        };
        h.w.material_mut(mat).shader = shader;
        1
    })
}

/// A value the app's shader text declares: `count` of `parts` floats (1 to 4, or 16 for a matrix; more
/// than one = an array of 4). `index` u32::MAX: for every material of the world.
///
/// # Safety
/// `name` points to `name_length` bytes, `values` to `count * parts` floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_values_v1(id: u64, index: u32, name: *const u8, name_length: u32, values: *const f32, parts: u32, count: u32) -> u32 {
    let Some(name) = (unsafe { text(name, name_length) }).filter(|n| !n.is_empty()) else {
        return 0;
    };
    if values.is_null() || !(1..=1024).contains(&count) || !matches!(parts, 1..=4 | 16) {
        return 0;
    }
    let v = unsafe { std::slice::from_raw_parts(values, (count * parts) as usize) };
    if !v.iter().all(|x| x.is_finite()) {
        return 0;
    }
    let value = match (v, parts) {
        (_, 4) if count > 1 => Uniform::Vectors(v.chunks_exact(4).map(Vec4::from_slice).collect()),
        _ if count > 1 => return 0,
        ([x], _) => Uniform::Float(*x),
        ([x, y], _) => Uniform::Vec2([*x, *y]),
        ([x, y, z], _) => Uniform::Vec3(Vec3::new(*x, *y, *z)),
        ([x, y, z, w], _) => Uniform::Vec4(Vec4::new(*x, *y, *z, *w)),
        _ => Uniform::Matrix(Mat4::from_cols_slice(v)),
    };
    access(id, |h| {
        let all = match index {
            u32::MAX => &mut h.w.scene_uniforms,
            _ => match h.nodes.get(index as usize).and_then(|n| h.w.node(*n).geometry) {
                Some((_, mat)) => &mut h.w.material_mut(mat).uniforms,
                None => return 0,
            },
        };
        all.insert(name.into(), value);
        1
    })
}

/// A picture the material's SkSL reads by this name, from RGBA; again with the same size: new pixels.
///
/// # Safety
/// `name` points to `name_length` bytes, `rgba` to `width * height * 4`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_named_map_v1(id: u64, index: u32, name: *const u8, name_length: u32, width: i32, height: i32, rgba: *const u8, repeat: u32) -> u32 {
    let Some(name) = (unsafe { text(name, name_length) }).filter(|n| !n.is_empty()) else {
        return 0;
    };
    if rgba.is_null() || !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return 0;
    }
    let pixels = unsafe { std::slice::from_raw_parts(rgba, (width * height * 4) as usize) };
    access(id, |h| {
        let Some((_, mat)) = h.nodes.get(index as usize).and_then(|n| h.w.node(*n).geometry) else {
            return 0;
        };
        if h.live.is_some() {
            return 0;
        }
        if let Some(slot) = MAPS.iter().position(|m| *m == name) {
            bind_map(h, mat, slot as u32, name, Texture::rgba(width, height, pixels.to_vec(), repeat != 0));
            return 1;
        }
        let had = h.w.material_mut(mat).textures.get(name).copied();
        match had {
            Some(t) => {
                let image = h.w.texture_mut(t);
                if image.w != width || image.h != height || image.repeat != (repeat != 0) {
                    return 0;
                }
                image.update(0, 0, width, height, pixels);
            }
            None => {
                let t = h.w.texture(Texture::rgba(width, height, pixels.to_vec(), repeat != 0));
                h.w.material_mut(mat).textures.insert(name.into(), t);
            }
        }
        1
    })
}

/// Transform-only node. Takes one transform slot and parents others through dui_world_parent_v1.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_group_v1(id: u64) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        h.nodes.push(h.w.group(None, Mat4::IDENTITY));
        1
    })
}

// SAFETY: params points to the 8 material floats of dui_world_mesh_v1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_ribbon_v1(id: u64, capacity: u32, params: *const [f32; 8]) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if !(2..=1_000_000).contains(&capacity) || params.is_null() {
            return 0;
        }
        let p = unsafe { *params };
        if !p.iter().all(|x| x.is_finite()) {
            return 0;
        }
        let mut m = Material3D::default();
        m.shading = Shading::MetallicRoughness;
        m.color = Vec4::new(p[0], p[1], p[2], 1.);
        m.metallic = p[3].clamp(0., 1.);
        m.roughness = p[4].clamp(0., 1.);
        m.set_clearcoat(Some((p[5], p[6])));
        m.screen_reflection = p[7].clamp(0., 1.);
        m.double_sided = true;
        let mat = h.w.material(m);
        let ribbon = h.w.ribbon(capacity as usize);
        h.ribbons.push((h.nodes.len(), ribbon));
        let mesh = h.ribbons.last().unwrap().1.mesh();
        h.nodes.push(h.w.add(None, mesh, mat, Mat4::IDENTITY));
        1
    })
}

/// Groups of projected marks by node index, and the marks to place at the next frame, when the
/// app's matrices are in.
#[derive(Default)]
struct Marked {
    groups: Vec<(usize, Marks)>,
    waiting: Vec<(usize, u32, Mark3D, Vec<NodeId>)>,
}
impl Marked {
    fn place(&mut self, w: &mut World3D) {
        for (i, id, mark, on) in self.waiting.drain(..) {
            // Nothing in reach: the mark is not there, as the C# side documents.
            let _ = self.groups[i].1.place_as(w, id, &mark, &on);
        }
    }
}

/// World3D::marks as one more node: `args` = color, metallic, roughness. Maps and surface as for
/// any group. 0 = refused.
///
/// # Safety
/// `args` is null or points at 5 floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_marks_v1(id: u64, triangles: u32, args: *const [f32; 5]) -> u32 {
    // SAFETY: as the caller says.
    let Some(&[r, g, b, metallic, roughness]) = (unsafe { args.as_ref() }) else {
        return 0;
    };
    access(id, |h| {
        if h.live.is_some() || !(1..=1_000_000).contains(&triangles) || ![r, g, b, metallic, roughness].iter().all(|v| v.is_finite()) {
            return 0;
        }
        let m = Material3D {
            shading: Shading::MetallicRoughness,
            color: Vec4::new(r, g, b, 1.),
            metallic: metallic.clamp(0., 1.),
            roughness: roughness.clamp(0., 1.),
            ..Default::default()
        };
        let marks = h.w.marks(None, m, triangles as usize);
        let node = marks.node();
        h.marks.groups.push((h.nodes.len(), marks));
        h.nodes.push(node);
        1
    })
}

/// Marks::place at the next frame, on `count` nodes: `values` = position, direction, up, size,
/// depth, color, cell. The mark's number, 0 = refused.
///
/// # Safety
/// `on` points at `count` indices, `values` at 20 floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_mark_v1(id: u64, index: u32, on: *const i32, count: u32, values: *const [f32; 20]) -> u32 {
    // SAFETY: as the caller says.
    let (Some(v), false, 1..=100_000) = (unsafe { values.as_ref() }, on.is_null(), count) else {
        return 0;
    };
    // SAFETY: as the caller says.
    let on = unsafe { std::slice::from_raw_parts(on, count as usize) };
    access(id, |h| {
        let at = |i: usize| Vec3::from_slice(&v[i..]);
        let mark = Mark3D {
            position: at(0),
            direction: at(3),
            up: at(6),
            size: [v[9], v[10]],
            depth: v[11],
            color: Vec4::from_slice(&v[12..]),
            cell: [v[16], v[17], v[18], v[19]],
        };
        let on: Option<Vec<NodeId>> = on.iter().map(|&i| h.nodes.get(usize::try_from(i).ok()?).copied()).collect();
        let group = h.marks.groups.iter().position(|(i, _)| *i == index as usize);
        let (Some(on), Some(group), Ok(()), None) = (on, group, mark.check(), &h.live) else {
            return 0;
        };
        let number = h.marks.groups[group].1.reserve();
        h.marks.waiting.push((group, number, mark, on));
        number
    })
}

/// Marks::set_opacity of mark `number`; an opacity below 0 removes it, number 0 clears the group.
/// 1 = done, 2 = the mark is gone, 0 = refused.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_mark_opacity_v1(id: u64, index: u32, number: u32, opacity: f32) -> u32 {
    access(id, |h| {
        let Some(group) = h.marks.groups.iter().position(|(i, _)| *i == index as usize).filter(|_| h.live.is_none() && opacity.is_finite()) else {
            return 0;
        };
        let marks = &mut h.marks.groups[group].1;
        let waiting = h.marks.waiting.iter().position(|m| m.0 == group && m.1 == number);
        let done = match (number, waiting) {
            (0, _) => {
                h.marks.waiting.retain(|m| m.0 != group);
                marks.clear(&mut h.w);
                true
            }
            (_, Some(i)) if opacity < 0. => {
                h.marks.waiting.remove(i);
                true
            }
            (_, Some(i)) => {
                h.marks.waiting[i].2.color.w = opacity.clamp(0., 1.);
                true
            }
            _ if opacity < 0. => marks.remove(&mut h.w, number),
            _ => marks.set_opacity(&mut h.w, number, opacity),
        };
        2 - done as u32
    })
}

// SAFETY: points holds count mesh-local positions, args = normal xyz, tail width, head width.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_ribbon_update_v1(
    id: u64,
    index: u32,
    points: *const [f32; 3],
    count: u32,
    args: *const [f32; 5],
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if args.is_null() || (count > 0 && points.is_null()) {
            return 0;
        }
        let a = unsafe { *args };
        let normal = Vec3::new(a[0], a[1], a[2]);
        if !a.iter().all(|x| x.is_finite()) || a[3] < 0. || a[4] < 0. || normal.try_normalize().is_none() {
            return 0;
        }
        let pts: Vec<Vec3> = if count == 0 {
            vec![]
        } else {
            unsafe { std::slice::from_raw_parts(points, count as usize) }
                .iter()
                .map(|&p| Vec3::from(p))
                .collect()
        };
        if !pts.iter().all(|p| p.is_finite()) {
            return 0;
        }
        let Some((_, ribbon)) = h.ribbons.iter_mut().find(|(i, _)| *i == index as usize) else {
            return 0;
        };
        ribbon.update(&mut h.w, &pts, normal, [a[3], a[4]]);
        1
    })
}

// SAFETY: zone = center xyz, half size xyz, fade, ground rgb, sky rgb. strips = two groups of
// center xyz, half U xyz, half V xyz, radiance rgb; bit i of mask enables strip i.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_local_environment_v1(
    id: u64,
    zone: *const [f32; 13],
    strips: *const [f32; 24],
    mask: u32,
) -> u32 {
    access(id, |h| {
        if h.live.is_some() { return 0; }
        if zone.is_null() {
            h.w.set_local_environment(None);
            return 1;
        }
        let z = unsafe { *zone };
        let v = |i: usize| Vec3::new(z[i], z[i + 1], z[i + 2]);
        let Ok(mut env) = LocalEnvironment::new(v(0), v(3), z[6], v(7), v(10)) else {
            return 0;
        };
        if mask & 3 != 0 {
            if strips.is_null() {
                return 0;
            }
            let s = unsafe { *strips };
            for i in 0..2 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let o = i * 12;
                let v = |j: usize| Vec3::new(s[o + j], s[o + j + 1], s[o + j + 2]);
                let Ok(strip) = ReflectedStrip::new(v(0), v(3), v(6), v(9)) else {
                    return 0;
                };
                let _ = env.set_strip(i, Some(strip));
            }
        }
        h.w.set_local_environment(Some(env));
        1
    })
}
