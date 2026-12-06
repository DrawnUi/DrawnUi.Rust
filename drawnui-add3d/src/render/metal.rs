//! Metal (macOS, iOS): the same drawing as the GL path, from the same shader text. Every program
//! (the plain one, each set of SkSL slots, the shadow floor) is the GL ES program of `programs`
//! translated to MSL while the app runs (`vk_glsl`, the translator the Vulkan path uses for
//! SPIR-V), built on a thread of its own: the plain program and the floor as soon as a 3D control
//! exists, slot programs when asked for (`prepare_slots`), their objects left out until ready, as
//! on GL. The translated programs and the pipelines compiled from them are kept in the app's cache
//! folder, so a later launch starts warm.
//!
//! The translated vertex shader turns y over, so the image comes out bottom-up as on GL and
//! Vulkan, the shadow maps keep GL's rows, and GL's counter-clockwise front faces are clockwise
//! here. One command buffer per draw, committed on Skia's queue before Skia's work of that frame:
//! the shadow maps first (each a depth-only pass), then the control's frame, then a pick.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::{Mutex, Once};
use std::thread::JoinHandle;

use drawnui::skia::{ColorType, gpu::SurfaceOrigin};
use glam::{Mat4, Vec3};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{NSString, NSURL};
use objc2_metal::{
    MTLBinaryArchive, MTLBinaryArchiveDescriptor, MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLCompareFunction, MTLCreateSystemDefaultDevice, MTLCullMode, MTLDepthStencilDescriptor, MTLDepthStencilState, MTLDevice, MTLFunction, MTLIndexType, MTLLibrary, MTLLoadAction, MTLOrigin,
    MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLSamplerAddressMode,
    MTLSamplerDescriptor, MTLSamplerMinMagFilter, MTLSamplerMipFilter, MTLSamplerState, MTLSize, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
    MTLVertexDescriptor, MTLVertexFormat, MTLWinding,
};

use super::super::scene::{Scene, Texture3D};
use super::super::shaders::{Slot, Slots};
use super::vk_glsl::{self, FS_BLOCK, JOINTS, MSL_BUFFERS, VS_BLOCK};
use super::{Item, Style, programs};
use drawnui::Gpu;
use drawnui::skia::{ISize, Image};

/// Joint matrices a skinned mesh may use, as in the other paths.
const MAX_JOINTS: usize = 64;
/// Where a uniform block may start in the frame's buffer (Metal's constant buffers want 256).
const ALIGN: usize = 256;
/// The vertex streams: positions, normals, texture coordinates, joints, weights, outline normals,
/// tangents; each at the buffer of its own index, as `[[attribute(n)]]` of the translated shader.
const STREAMS: usize = 7;
const SIZES: [usize; STREAMS] = [3, 3, 2, 4, 4, 3, 4];
/// SkSL inputs the draw sets itself: an app uniform of the same name is not written over them.
const STANDARD: [&str; 10] = ["iTime", "iResolution", "iImageResolution", "iOffset", "iMouse", "iPosition", "iNormal", "iViewDirection", "iMaterialIndex", "iMaterialImageResolution"];
/// The depth format of the frames and the shadow maps.
const DEPTH_FORMAT: MTLPixelFormat = MTLPixelFormat::Depth32Float;
/// The pick target's format: the point and the normal as they are, not as 8-bit color.
const PICK_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA32Float;

type Device = ProtocolObject<dyn MTLDevice>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Function = Retained<ProtocolObject<dyn MTLFunction>>;
type Queue = Retained<ProtocolObject<dyn MTLCommandQueue>>;
type Commands = Retained<ProtocolObject<dyn MTLCommandBuffer>>;
type Archive = Retained<ProtocolObject<dyn MTLBinaryArchive>>;

/// Where a uniform sits in each stage's block (a uniform both stages read is written in both).
#[derive(Clone, Copy, Default)]
struct At {
    vs: Option<vk_glsl::Member>,
    fs: Option<vk_glsl::Member>,
}

impl At {
    /// Whether either stage declares the uniform: what it takes to work the values out is skipped
    /// where neither does, and a shadow or a pick program declares few of them.
    fn used(&self) -> bool {
        self.vs.is_some() || self.fs.is_some()
    }
}

/// GL-style values into one uniform, in whichever stages declare it.
fn put(vs: &mut [u8], fs: &mut [u8], at: &At, values: &[f32]) {
    if let Some(m) = &at.vs {
        vk_glsl::write(vs, m, values);
    }
    if let Some(m) = &at.fs {
        vk_glsl::write(fs, m, values);
    }
}

/// The uniforms a draw writes by name, looked up once when the program is built.
#[derive(Default)]
struct Named {
    model: At,
    view_proj: At,
    field: At,
    pick: At,
    pick_id: At,
    outline_pass: At,
    outline: At,
    color: At,
    rough: At,
    cut: At,
    maps: At,
    normal_scale: At,
    metal: At,
    emissive: At,
    occlusion: At,
    textured: At,
    skinned: At,
    mouse: At,
    material_index: At,
    material_image_resolution: At,
}

/// What a program reads for one view (GL's `glUseProgram`), made once per program and view.
#[derive(Default)]
struct Template {
    vs: Vec<u8>,
    fs: Vec<u8>,
    /// The view it holds, `u64::MAX` = none yet.
    run: u64,
}

/// A program on the device: its two functions, where its uniforms and textures are, and its
/// pipelines as they are asked for.
struct Program {
    t: vk_glsl::TranslatedMsl,
    vs: Function,
    fs: Function,
    /// An alpha slot: drawn with the blended surfaces.
    blend: bool,
    at: Named,
    pipelines: RefCell<HashMap<i32, Option<Pipeline>>>,
    template: RefCell<Template>,
}

// SAFETY: Metal objects and plain data, built on the worker and then used by the drawing thread
// only; the `RefCell`s are never touched from two threads (the program is handed over whole).
unsafe impl Send for Program {}

/// What a pipeline draws into: the frame, a shadow map, the shadow floor, or a pick.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Frame = 0,
    Shadow = 1,
    Ground = 2,
    Pick = 3,
}

fn pipeline_key(kind: Kind, samples: usize, blend: bool) -> i32 {
    kind as i32 | (samples as i32) << 2 | (blend as i32) << 10
}

/// The device objects a program needs to make a pipeline: the layouts and the archive.
#[derive(Clone)]
struct Dev {
    device: Retained<Device>,
    layout: Retained<MTLVertexDescriptor>,
    ground_layout: Retained<MTLVertexDescriptor>,
    archive: Option<Archive>,
    /// The most samples a pixel this device has (1 = no multisampling).
    max: usize,
}

// SAFETY: as `Program`: Metal objects used by one thread at a time.
unsafe impl Send for Dev {}

impl Dev {
    fn new(device: Retained<Device>) -> Dev {
        let layout = MTLVertexDescriptor::vertexDescriptor();
        for (i, size) in SIZES.iter().enumerate() {
            // SAFETY: indices below the descriptor's fixed count.
            unsafe {
                let a = layout.attributes().objectAtIndexedSubscript(i);
                a.setFormat(match size {
                    2 => MTLVertexFormat::Float2,
                    3 => MTLVertexFormat::Float3,
                    _ => MTLVertexFormat::Float4,
                });
                a.setBufferIndex(i);
                layout.layouts().objectAtIndexedSubscript(i).setStride(size * 4);
            }
        }
        let ground_layout = MTLVertexDescriptor::vertexDescriptor();
        // SAFETY: index 0 always exists.
        unsafe {
            let a = ground_layout.attributes().objectAtIndexedSubscript(0);
            a.setFormat(MTLVertexFormat::Float3);
            a.setBufferIndex(0);
            ground_layout.layouts().objectAtIndexedSubscript(0).setStride(12);
        }
        let max = [4, 2].into_iter().find(|n| device.supportsTextureSampleCount(*n)).unwrap_or(1);
        let archive = open_archive(&device);
        Dev { device, layout, ground_layout, archive, max }
    }
}

/// Where translated programs and the pipeline archive are kept: the app's cache folder. `HOME` is
/// the app's container on iOS and the user's folder on macOS, as the .NET renderer uses.
fn cache_dir() -> Option<&'static std::path::Path> {
    static DIR: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let home = std::env::var_os("HOME")?;
        let dir = std::path::Path::new(&home).join("Library/Caches/drawnui-3d");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    })
    .as_deref()
}

fn archive_path() -> Option<std::path::PathBuf> {
    Some(cache_dir()?.join("pipelines.metallib"))
}

/// Past this an archive is started again: it keeps the pipelines of shader texts the app no longer
/// has, and nothing takes them out, so it would grow for as long as the app is developed.
const ARCHIVE_LIMIT: u64 = 8 * 1024 * 1024;

/// The pipelines compiled on an earlier launch, or a new archive; `None` where the device keeps
/// none. An archive of another OS or GPU does not open: it is thrown away and started again.
fn open_archive(device: &Device) -> Option<Archive> {
    let path = archive_path()?;
    let descriptor = MTLBinaryArchiveDescriptor::new();
    let outgrown = std::fs::metadata(&path).is_ok_and(|m| m.len() > ARCHIVE_LIMIT);
    if outgrown {
        let _ = std::fs::remove_file(&path);
    }
    if path.is_file() {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        // SAFETY: a file URL of an archive this device may or may not accept.
        descriptor.setUrl(Some(&url));
        if let Ok(kept) = device.newBinaryArchiveWithDescriptor_error(&descriptor) {
            return Some(kept);
        }
        let _ = std::fs::remove_file(&path);
        // SAFETY: starting again, with no file behind it.
        descriptor.setUrl(None);
    }
    device.newBinaryArchiveWithDescriptor_error(&descriptor).ok()
}

/// Writes the archive with the pipelines added since the last write.
fn save_archive(archive: Option<&Archive>) {
    let (Some(archive), Some(path)) = (archive, archive_path()) else { return };
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    // SAFETY: a file URL in a folder the app may write.
    if let Err(e) = archive.serializeToURL_error(&url) {
        eprintln!("SkiaModel3D Metal pipeline cache not saved: {}", e.localizedDescription());
    }
}

impl Program {
    /// The GL program `vs` + `fs` translated, compiled, and with the pipelines a draw asks for at
    /// the app's antialias level made now; `Err` = what the translator or the compiler said.
    fn build(dev: &Dev, vs: &str, fs: &str, blend: bool, ground: bool) -> Result<Program, String> {
        let t = vk_glsl::translate_msl_cached(vs, fs, cache_dir())?;
        let function = |source: &str, entry: &str| -> Result<Function, String> {
            let library = dev.device.newLibraryWithSource_options_error(&NSString::from_str(source), None).map_err(|e| e.localizedDescription().to_string())?;
            library.newFunctionWithName(&NSString::from_str(entry)).ok_or_else(|| format!("no function {entry}"))
        };
        let vs_function = function(&t.vs, &t.vs_entry)?;
        let fs_function = function(&t.fs, &t.fs_entry)?;
        let find = |name: &str| At { vs: t.blocks[VS_BLOCK].get(name).copied(), fs: t.blocks[FS_BLOCK].get(name).copied() };
        let at = Named {
            model: find("u_model"),
            view_proj: find("u_view_proj"),
            field: find("u_field"),
            pick: find("u_pick"),
            pick_id: find("u_pick_id"),
            outline_pass: find("u_outline_pass"),
            outline: find("u_outline"),
            color: find("u_color"),
            rough: find("u_rough"),
            cut: find("u_cut"),
            maps: find("u_maps"),
            normal_scale: find("u_normal_scale"),
            metal: find("u_metal"),
            emissive: find("u_emissive"),
            occlusion: find("u_occlusion_strength"),
            textured: find("u_textured"),
            skinned: find("u_skinned"),
            mouse: find("iMouse"),
            material_index: find("iMaterialIndex"),
            material_image_resolution: find("iMaterialImageResolution"),
        };
        let me = Program { t, vs: vs_function, fs: fs_function, blend, at, pipelines: RefCell::new(HashMap::new()), template: RefCell::new(Template { run: u64::MAX, ..Default::default() }) };
        // The pipelines this program will be asked for, made here on the worker: the frame at one
        // and at the app's level, blended and not, and the one a shadow map or a pick draws through.
        let counts: &[usize] = if dev.max > 1 { &[1, dev.max] } else { &[1] };
        for samples in counts.iter().copied() {
            match ground {
                true => {
                    me.pipeline(dev, Kind::Ground, samples, true);
                }
                false => {
                    me.pipeline(dev, Kind::Frame, samples, false);
                    me.pipeline(dev, Kind::Frame, samples, true);
                }
            }
        }
        if !ground {
            me.pipeline(dev, Kind::Shadow, 1, false);
            me.pipeline(dev, Kind::Pick, 1, false);
        }
        if me.pipelines.borrow().values().all(Option::is_none) {
            return Err("the shaders made no pipeline".to_string());
        }
        save_archive(dev.archive.as_ref());
        Ok(me)
    }

    /// The pipeline of this program for a pass at a sample count, blended or not: made the first
    /// time it is asked for, and put in the archive so a later launch does not compile it again.
    fn pipeline(&self, dev: &Dev, kind: Kind, samples: usize, blend: bool) -> Option<Pipeline> {
        let key = pipeline_key(kind, samples, blend);
        if let Some(made) = self.pipelines.borrow().get(&key) {
            return made.clone();
        }
        let d = MTLRenderPipelineDescriptor::new();
        d.setVertexFunction(Some(&self.vs));
        // A shadow map keeps the fragment stage for what cut slots and masks cut away; it writes
        // no color.
        d.setFragmentFunction(Some(&self.fs));
        d.setVertexDescriptor(Some(if kind == Kind::Ground { &dev.ground_layout } else { &dev.layout }));
        // SAFETY: index 0 always exists.
        let color = unsafe { d.colorAttachments().objectAtIndexedSubscript(0) };
        color.setPixelFormat(match kind {
            Kind::Shadow => MTLPixelFormat::Invalid,
            Kind::Pick => PICK_FORMAT,
            _ => MTLPixelFormat::RGBA8Unorm,
        });
        if blend && kind != Kind::Shadow && kind != Kind::Pick {
            color.setBlendingEnabled(true);
            color.setSourceRGBBlendFactor(MTLBlendFactor::One);
            color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
            color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        }
        d.setDepthAttachmentPixelFormat(DEPTH_FORMAT);
        d.setRasterSampleCount(if kind == Kind::Shadow || kind == Kind::Pick { 1 } else { samples });
        if let Some(archive) = &dev.archive {
            // SAFETY: an array of one live archive, read during the call.
            d.setBinaryArchives(Some(&objc2_foundation::NSArray::from_slice(&[&**archive])));
        }
        let made = dev
            .device
            .newRenderPipelineStateWithDescriptor_error(&d)
            .map_err(|e| eprintln!("SkiaModel3D pipeline failed: {}", e.localizedDescription()))
            .ok();
        if made.is_some()
            && let Some(archive) = &dev.archive
        {
            // SAFETY: the descriptor the pipeline was made from, on the live archive.
            let _ = archive.addRenderPipelineFunctionsWithDescriptor_error(&d);
        }
        self.pipelines.borrow_mut().insert(key, made.clone());
        made
    }
}

/// The one thread that builds programs, off the thread that draws: a program is translated and
/// compiled while the app lays out, and the frames before it is ready leave its objects out, as
/// the GL worker does. One thread, not one per program: a page with a dozen slot texts would
/// otherwise start a dozen compiles at once.
struct Worker {
    jobs: std::sync::mpsc::Sender<Job>,
    done: std::sync::Arc<Mutex<Vec<Built>>>,
}

/// A program the worker finished, by the number its job was given.
type Built = (u64, Result<Program, String>);

/// One program to build: its number, the device objects, its GL texts and what it draws.
struct Job {
    id: u64,
    dev: Dev,
    vs: String,
    fs: String,
    blend: bool,
    ground: bool,
}

static WORKER: std::sync::OnceLock<Worker> = std::sync::OnceLock::new();

fn worker() -> &'static Worker {
    WORKER.get_or_init(|| {
        let (jobs, take) = std::sync::mpsc::channel::<Job>();
        let done: std::sync::Arc<Mutex<Vec<Built>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
        let out = done.clone();
        std::thread::spawn(move || {
            while let Ok(job) = take.recv() {
                let built = Program::build(&job.dev, &job.vs, &job.fs, job.blend, job.ground);
                if let Err(log) = &built {
                    eprintln!("SkiaModel3D shader: {log}");
                }
                let Ok(mut out) = out.lock() else { break };
                out.push((job.id, built));
            }
        });
        Worker { jobs, done }
    })
}

thread_local! {
    /// See `super::waiting`: the last draw left objects out, their programs still being built.
    static WAITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The last `draw` left objects out: their programs are still being built on the worker.
pub(in super::super) fn waiting() -> bool {
    WAITING.get()
}

/// The plain program and the shadow floor, built before the first frame.
struct Prebuilt {
    dev: Dev,
    plain: Result<Program, String>,
    ground: Result<Program, String>,
}

static START: Once = Once::new();
static STARTED: Mutex<Option<JoinHandle<Option<Prebuilt>>>> = Mutex::new(None);

/// Translates and compiles the plain program and the shadow floor on a thread of their own, on the
/// system's default device (the one Skia draws with), while the app lays out: the first 3D frame
/// only collects them. Called when a 3D control gets its properties; once per process.
pub(in super::super) fn start_program() {
    START.call_once(|| {
        let job = std::thread::spawn(|| {
            let dev = Dev::new(MTLCreateSystemDefaultDevice()?);
            let (vs, fs, _) = programs::slot_texts(&Slots::default());
            let plain = Program::build(&dev, &vs, &fs, false, false);
            let ground = Program::build(&dev, programs::GROUND_VS, programs::GROUND_FS, true, true);
            Some(Prebuilt { dev, plain, ground })
        });
        if let Ok(mut slot) = STARTED.lock() {
            *slot = Some(job);
        }
    });
}

/// The programs of these slots, asked for ahead of the frame that first draws them. Called while
/// the app is idle.
pub(in super::super) fn prepare_slots(gpu: &mut Gpu, slots: &Slots) {
    if slots.is_empty() {
        return;
    }
    let epoch = gpu.epoch();
    CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Context::new(gpu, epoch);
        }
        if let Some(context) = slot.as_mut() {
            // Also where a control that is not drawing takes in what the worker finished: a
            // hidden model would otherwise wait for a frame that never comes.
            context.poll_building();
            context.slot_program(slots);
        }
    });
}

/// Whether the program of these slots is built, and the compiler's text when it would not build.
pub(in super::super) fn slots_state(slots: &Slots) -> Option<Result<(), String>> {
    if slots.is_empty() {
        return Some(Ok(()));
    }
    CONTEXT.with_borrow(|context| context.as_ref()?.slotted.get(slots).map(|built| built.as_ref().map(|_| ()).map_err(Clone::clone)))
}

/// One primitive on the GPU: its vertex buffers (positions, normals, texture coordinates, joints,
/// weights, outline normals, tangents), its indices and their count.
struct Primitive {
    vertices: [Buffer; STREAMS],
    indices: Buffer,
    count: usize,
}

/// One model on the GPU: per mesh its primitives; its textures.
struct Model {
    meshes: Vec<Vec<Option<Primitive>>>,
    textures: Vec<Texture>,
}

/// A buffer of one frame's uniforms, free again once the GPU finished the frame that reads it.
struct FrameBuffer {
    buffer: Buffer,
    len: usize,
    /// The frame still reading it; `None` = free.
    busy: Option<Commands>,
}

/// The Metal objects of one context: the device, the queue, the programs, the states and the
/// models uploaded to it.
struct Context {
    epoch: u32,
    queue: Queue,
    dev: Dev,
    plain: Program,
    ground: Option<Program>,
    /// Depth test with writes (opaque and outline) and without (blended).
    depth: [Retained<ProtocolObject<dyn MTLDepthStencilState>>; 2],
    sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// How slots sample their children, as 2D effects do: linear, no mipmaps, clamped.
    child_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// The shadow maps compared (a 2 x 2 comparison per read where linear).
    shadow_sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    /// A white pixel, bound where nothing is textured.
    blank: Texture,
    /// Transparent black, bound for a child the app gave no image: what an empty texture unit
    /// reads on GL.
    blank_child: Texture,
    /// A 1 x 1 depth map at the far plane, bound where no shadow map is read: everything lit.
    blank_depth: Texture,
    /// Programs with SkSL slots, by their texts; `Err` = why they did not build.
    slotted: HashMap<Slots, Result<Program, String>>,
    /// Programs the worker is still building, by the number it will answer with.
    building: HashMap<Slots, u64>,
    /// The number of the next program handed to the worker.
    next_job: u64,
    /// 1 x 1 textures of material colors, for `iMaterialImage` on surfaces without a texture.
    color_textures: HashMap<[u8; 4], Texture>,
    // ponytail: a model whose scene is gone keeps its buffers until the context goes, as on WebGL.
    models: HashMap<usize, (Weak<Scene>, Rc<Model>)>,
    /// Images put on materials from code (`set_material_image`), by their pixels' address.
    images: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, Texture)>,
    /// The uniform buffers of the frames in flight.
    frames: RefCell<Vec<FrameBuffer>>,
    /// Counts the views drawn, so a program's template is made once per view.
    run: std::cell::Cell<u64>,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// A control's frame: the texture it draws into and its depth buffer, and with `antialias` the
/// multisampled color and depth drawn into, resolved into `color`.
pub(in super::super) struct Target {
    epoch: u32,
    size: ISize,
    /// The samples a pixel its multisampled textures hold (0 or 1 = none).
    samples: usize,
    color: Texture,
    depth: Texture,
    msaa: Option<(Texture, Texture)>,
    /// The 1 x 1 float target a pick draws into, its depth, and the buffer its two pixels are
    /// copied to; made the first time the control is picked on.
    pick: Option<(Texture, Texture, Buffer)>,
    /// A pick whose pixels the GPU is still writing: nothing waits for it.
    pending: Option<Picking>,
    /// With shadows: per casting light a depth map of `shadow_size` texels a side.
    shadow_maps: Vec<Texture>,
    shadow_size: i32,
    /// What the depth maps show (`super::shadow_key`); `None` = to draw.
    shadow_key: Option<u64>,
}

/// A pick on its way back: what it asked, the surfaces its first pass numbered, and the command
/// buffer whose end means the pixels are there.
struct Picking {
    request: super::PickRequest,
    surfaces: Vec<(u32, usize, usize)>,
    commands: Commands,
}

/// A linear color as 8-bit sRGB (how images are stored), alpha as it is; as the GL path's.
fn srgb8(c: [f32; 4]) -> [u8; 4] {
    let e = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    [e(c[0]), e(c[1]), e(c[2]), (c[3].clamp(0.0, 1.0) * 255.0).round() as u8]
}

fn bytes<T>(v: &[T]) -> &[u8] {
    // SAFETY: plain f32 / u32 arrays.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

fn buffer(device: &Device, data: &[u8]) -> Option<Buffer> {
    let ptr = NonNull::new(data.as_ptr() as *mut c_void)?;
    // SAFETY: `data` is valid for its length; the buffer copies it.
    unsafe { device.newBufferWithBytes_length_options(ptr, data.len(), MTLResourceOptions::StorageModeShared) }
}

/// Memory the CPU writes a texture's pixels into: shared on iOS, managed on macOS (every Mac).
fn cpu_storage() -> MTLStorageMode {
    if cfg!(target_os = "ios") { MTLStorageMode::Shared } else { MTLStorageMode::Managed }
}

/// One RGBA image as a mipmapped texture; the mipmaps are made on `queue` before any later work.
fn texture(device: &Device, queue: &ProtocolObject<dyn MTLCommandQueue>, (rgba, w, h): &(Vec<u8>, u32, u32)) -> Option<Texture> {
    let (w, h) = ((*w).max(1) as usize, (*h).max(1) as usize);
    if rgba.len() < w * h * 4 {
        return None;
    }
    let levels = w > 1 || h > 1;
    // SAFETY: a valid format and a size above zero.
    let d = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(MTLPixelFormat::RGBA8Unorm, w, h, levels) };
    d.setUsage(MTLTextureUsage::ShaderRead);
    d.setStorageMode(cpu_storage());
    let t = device.newTextureWithDescriptor(&d)?;
    let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width: w, height: h, depth: 1 } };
    // SAFETY: `rgba` holds w x h RGBA pixels, rows of 4 x w bytes.
    unsafe { t.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region, 0, NonNull::new(rgba.as_ptr() as *mut c_void)?, 4 * w) };
    // Only a texture that has mip levels: the blit asserts on a 1 x 1 under the validation layer.
    if levels
        && let Some(commands) = queue.commandBuffer()
        && let Some(blit) = commands.blitCommandEncoder()
    {
        blit.generateMipmapsForTexture(&t);
        blit.endEncoding();
        commands.commit();
    }
    Some(t)
}

/// A texture the control draws into, `samples` > 1 multisampled; GPU memory only.
fn render_texture(device: &Device, format: MTLPixelFormat, size: ISize, samples: usize, read: bool) -> Option<Texture> {
    // SAFETY: a valid format and a size above zero.
    let d = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(format, size.width as usize, size.height as usize, false) };
    if samples > 1 {
        d.setTextureType(MTLTextureType::Type2DMultisample);
        // SAFETY: a count the device supports.
        unsafe { d.setSampleCount(samples) };
    }
    d.setUsage(if read { MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead } else { MTLTextureUsage::RenderTarget });
    d.setStorageMode(MTLStorageMode::Private);
    device.newTextureWithDescriptor(&d)
}

/// A depth texture cleared to the far plane on `queue`, before any later work.
fn clear_depth(queue: &ProtocolObject<dyn MTLCommandQueue>, texture: &Texture) {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    let depth = pass.depthAttachment();
    depth.setTexture(Some(texture));
    depth.setLoadAction(MTLLoadAction::Clear);
    depth.setClearDepth(1.0);
    depth.setStoreAction(MTLStoreAction::Store);
    if let Some(commands) = queue.commandBuffer()
        && let Some(encoder) = commands.renderCommandEncoderWithDescriptor(&pass)
    {
        encoder.endEncoding();
        commands.commit();
    }
}

impl Context {
    fn new(gpu: &Gpu, epoch: u32) -> Option<Self> {
        let (device, queue) = gpu.metal_handles()?;
        // SAFETY: the handles are the live `id<MTLDevice>` and `id<MTLCommandQueue>` Skia draws
        // with; retaining keeps them for this context.
        let device: Retained<Device> = unsafe { Retained::retain(device as *mut Device) }?;
        let queue: Queue = unsafe { Retained::retain(queue as *mut ProtocolObject<dyn MTLCommandQueue>) }?;
        // The programs started early when they were made on this device, else made now.
        let started = STARTED.lock().ok().and_then(|mut slot| slot.take()).and_then(|job| job.join().ok()).flatten();
        let (dev, plain, ground) = match started {
            Some(p) if Retained::as_ptr(&p.dev.device) == Retained::as_ptr(&device) => (p.dev, p.plain, p.ground),
            _ => {
                let dev = Dev::new(device.clone());
                let (vs, fs, _) = programs::slot_texts(&Slots::default());
                let plain = Program::build(&dev, &vs, &fs, false, false);
                let ground = Program::build(&dev, programs::GROUND_VS, programs::GROUND_FS, true, true);
                (dev, plain, ground)
            }
        };
        let plain = plain.map_err(|e| eprintln!("SkiaModel3D shader: {e}")).ok()?;
        let ground = ground.map_err(|e| eprintln!("SkiaModel3D shader: {e}")).ok();
        let depth_state = |write: bool| {
            let d = MTLDepthStencilDescriptor::new();
            d.setDepthCompareFunction(MTLCompareFunction::Less);
            d.setDepthWriteEnabled(write);
            device.newDepthStencilStateWithDescriptor(&d)
        };
        let depth = [depth_state(true)?, depth_state(false)?];
        let s = MTLSamplerDescriptor::new();
        s.setMinFilter(MTLSamplerMinMagFilter::Linear);
        s.setMagFilter(MTLSamplerMinMagFilter::Linear);
        s.setMipFilter(MTLSamplerMipFilter::Linear);
        s.setSAddressMode(MTLSamplerAddressMode::Repeat);
        s.setTAddressMode(MTLSamplerAddressMode::Repeat);
        // Text and fine lines on a surface at an angle (a tilted card) stay sharp.
        s.setMaxAnisotropy(8);
        let sampler = device.newSamplerStateWithDescriptor(&s)?;
        let c = MTLSamplerDescriptor::new();
        c.setMinFilter(MTLSamplerMinMagFilter::Linear);
        c.setMagFilter(MTLSamplerMinMagFilter::Linear);
        c.setMipFilter(MTLSamplerMipFilter::NotMipmapped);
        c.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
        c.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
        let child_sampler = device.newSamplerStateWithDescriptor(&c)?;
        let z = MTLSamplerDescriptor::new();
        z.setMinFilter(MTLSamplerMinMagFilter::Linear);
        z.setMagFilter(MTLSamplerMinMagFilter::Linear);
        z.setMipFilter(MTLSamplerMipFilter::NotMipmapped);
        z.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
        z.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
        z.setCompareFunction(MTLCompareFunction::LessEqual);
        let shadow_sampler = device.newSamplerStateWithDescriptor(&z)?;
        let blank = texture(&device, &queue, &(vec![255; 4], 1, 1))?;
        let blank_child = texture(&device, &queue, &(vec![0; 4], 1, 1))?;
        let blank_depth = render_texture(&device, DEPTH_FORMAT, ISize::new(1, 1), 1, true)?;
        clear_depth(&queue, &blank_depth);
        Some(Self {
            epoch,
            queue,
            dev,
            plain,
            ground,
            depth,
            sampler,
            child_sampler,
            shadow_sampler,
            blank,
            blank_child,
            blank_depth,
            slotted: HashMap::new(),
            building: HashMap::new(),
            next_job: 0,
            color_textures: HashMap::new(),
            models: HashMap::new(),
            images: HashMap::new(),
            frames: RefCell::new(Vec::new()),
            run: std::cell::Cell::new(0),
        })
    }

    fn device(&self) -> &Device {
        &self.dev.device
    }

    /// The program of these slots, handed to the worker the first time they are drawn or
    /// prepared. Nothing for slots that are empty: those surfaces draw through the plain program.
    fn slot_program(&mut self, slots: &Slots) {
        if slots.is_empty() || self.slotted.contains_key(slots) || self.building.contains_key(slots) {
            return;
        }
        let (vs, fs, _) = programs::slot_texts(slots);
        let blend = slots.get(Slot::Alpha).is_some();
        let id = self.next_job;
        self.next_job += 1;
        let job = Job { id, dev: self.dev.clone(), vs, fs, blend, ground: false };
        match worker().jobs.send(job) {
            Ok(()) => {
                self.building.insert(slots.clone(), id);
            }
            // No worker (it stopped): build here rather than never draw the slots.
            Err(job) => {
                let job = job.0;
                self.slotted.insert(slots.clone(), Program::build(&job.dev, &job.vs, &job.fs, job.blend, job.ground));
            }
        }
    }

    /// Programs the worker finished become the context's, with the compiler's text for any that
    /// did not build.
    fn poll_building(&mut self) {
        if self.building.is_empty() {
            return;
        }
        let Ok(mut done) = worker().done.lock() else { return };
        if done.is_empty() {
            return;
        }
        for (id, built) in done.drain(..) {
            let Some(slots) = self.building.iter().find(|(_, at)| **at == id).map(|(s, _)| s.clone()) else { continue };
            self.building.remove(&slots);
            self.slotted.insert(slots, built);
        }
    }

    /// `iMaterialImage` on a surface without a texture reads a 1 x 1 of the color it draws.
    fn color_texture(&mut self, color: [f32; 4]) {
        let key = srgb8(color);
        if self.color_textures.contains_key(&key) {
            return;
        }
        let Some(t) = texture(self.device(), &self.queue, &(key.to_vec(), 1, 1)) else { return };
        self.color_textures.insert(key, t);
    }

    /// The scene's model on this context, uploaded the first time any control draws it.
    fn model(&mut self, scene: &Rc<Scene>) -> Rc<Model> {
        let key = Rc::as_ptr(scene) as usize;
        if let Some((weak, model)) = self.models.get(&key)
            && weak.upgrade().is_some_and(|s| Rc::ptr_eq(&s, scene))
        {
            return model.clone();
        }
        let model = Rc::new(self.upload(scene));
        self.models.retain(|_, (weak, _)| weak.strong_count() > 0);
        self.models.insert(key, (Rc::downgrade(scene), model.clone()));
        model
    }

    fn upload(&self, scene: &Scene) -> Model {
        let device = self.device();
        let textures = scene.images.iter().map(|i| texture(device, &self.queue, i).unwrap_or_else(|| self.blank.clone())).collect();
        let meshes = scene
            .meshes
            .iter()
            .map(|primitives| {
                primitives
                    .iter()
                    .map(|p| {
                        let n = p.positions.len();
                        if n == 0 || p.indices.is_empty() {
                            return None;
                        }
                        // Missing attributes get the WebGL2 defaults: no normal, texture point 0,
                        // no joints, all weight on the first.
                        let or = |v: &[u8], default: Vec<u8>| if v.is_empty() { default } else { v.to_vec() };
                        let normals = or(bytes(&p.normals), bytes(&vec![[0f32; 3]; n]).to_vec());
                        let uvs = or(bytes(&p.uvs), bytes(&vec![[0f32; 2]; n]).to_vec());
                        let joints = or(bytes(&p.joints), bytes(&vec![[0f32; 4]; n]).to_vec());
                        let weights = or(bytes(&p.weights), bytes(&vec![[1f32, 0.0, 0.0, 0.0]; n]).to_vec());
                        let outline = super::outline_normals(p);
                        // No tangents: w 0, the normal map's frame then comes from the screen.
                        let tangents = or(bytes(&p.tangents), bytes(&vec![[0f32; 4]; n]).to_vec());
                        let vertices = [
                            buffer(device, bytes(&p.positions))?,
                            buffer(device, &normals)?,
                            buffer(device, &uvs)?,
                            buffer(device, &joints)?,
                            buffer(device, &weights)?,
                            buffer(device, bytes(&outline))?,
                            buffer(device, &tangents)?,
                        ];
                        Some(Primitive { vertices, indices: buffer(device, bytes(&p.indices))?, count: p.indices.len() })
                    })
                    .collect()
            })
            .collect();
        Model { meshes, textures }
    }

    /// The texture of an image put on a material, uploaded the first time it is drawn.
    fn image(&mut self, image: &Texture3D) {
        let key = Rc::as_ptr(&image.0) as usize;
        if let Some((weak, _)) = self.images.get(&key)
            && weak.upgrade().is_some_and(|i| Rc::ptr_eq(&i, &image.0))
        {
            return;
        }
        let Some(t) = texture(self.device(), &self.queue, &image.0) else { return };
        self.images.retain(|_, (weak, _)| weak.strong_count() > 0);
        self.images.insert(key, (Rc::downgrade(&image.0), t));
    }

    /// The control's frame at `size` with `samples` a pixel for this context, made again when any
    /// of them changed: the level the app asks for can change while it runs.
    fn target<'a>(&self, slot: &'a mut Option<Target>, size: ISize, samples: usize) -> Option<&'a Target> {
        let fits = |t: &Target| t.epoch == self.epoch && t.size == size && t.samples == samples;
        if !slot.as_ref().is_some_and(fits) {
            let device = self.device();
            let msaa = match samples > 1 {
                true => Some((
                    render_texture(device, MTLPixelFormat::RGBA8Unorm, size, samples, false)?,
                    render_texture(device, MTLPixelFormat::Depth32Float, size, samples, false)?,
                )),
                false => None,
            };
            let pick = slot.take().and_then(|t| t.pick);
            *slot = Some(Target {
                epoch: self.epoch,
                size,
                samples,
                color: render_texture(device, MTLPixelFormat::RGBA8Unorm, size, 1, true)?,
                depth: render_texture(device, DEPTH_FORMAT, size, 1, false)?,
                msaa,
                pick,
                pending: None,
                shadow_maps: Vec::new(),
                shadow_size: 0,
                shadow_key: None,
            });
        }
        slot.as_ref()
    }

    /// The target's shadow maps: `count` of `size` texels a side, made again when the size changed.
    fn shadow_maps(&self, t: &mut Target, count: usize, size: i32) -> Option<()> {
        if t.shadow_size != size {
            t.shadow_maps.clear();
            t.shadow_size = size;
        }
        while t.shadow_maps.len() < count {
            t.shadow_maps.push(render_texture(self.device(), DEPTH_FORMAT, ISize::new(size, size), 1, true)?);
            t.shadow_key = None;
        }
        Some(())
    }

    /// A uniform buffer the GPU is done with, holding at least `size` bytes.
    fn frame_buffer(&self, size: usize) -> Option<Buffer> {
        let mut frames = self.frames.borrow_mut();
        for f in frames.iter_mut() {
            let done = f.busy.as_ref().is_none_or(|c| matches!(c.status(), MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error));
            if !done {
                continue;
            }
            f.busy = None;
            if f.len < size {
                let bigger = (f.len * 2).max(size);
                f.buffer = self.device().newBufferWithLength_options(bigger, MTLResourceOptions::StorageModeShared)?;
                f.len = bigger;
            }
            return Some(f.buffer.clone());
        }
        let len = size.max(64 * 1024);
        let buffer = self.device().newBufferWithLength_options(len, MTLResourceOptions::StorageModeShared)?;
        frames.push(FrameBuffer { buffer: buffer.clone(), len, busy: None });
        Some(buffer)
    }

    /// Marks the buffer of this frame busy until `commands` is through with it.
    fn frame_in_flight(&self, buffer: &Buffer, commands: &Commands) {
        let mut frames = self.frames.borrow_mut();
        if let Some(f) = frames.iter_mut().find(|f| Retained::as_ptr(&f.buffer) == Retained::as_ptr(buffer)) {
            f.busy = Some(commands.clone());
        }
    }
}

/// The color a surface draws: the material's, or what the app put over it.
fn color_of(changed: Option<&super::super::scene::MaterialOverride>, material: Option<&super::super::scene::Material>) -> [f32; 4] {
    changed.and_then(|c| c.color).unwrap_or(material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.color))
}

/// One view of a frame: into the frame, into a shadow map, or the pass of a pick.
#[derive(Clone, Copy)]
struct View {
    view_proj: Mat4,
    /// GL's `u_pick`: 0 the frame, 1 and 2 the passes a pick reads, 3 a shadow map.
    pick: i32,
    outline: bool,
    blend: bool,
    /// The shadow map it draws into; -1 = the frame or a pick.
    map: i32,
}

/// One surface to draw: its program, where its uniforms are in the frame's buffer, its textures
/// and what it draws.
struct DrawCall<'a> {
    program: &'a Program,
    map: i32,
    kind: Kind,
    blend: bool,
    /// Which pick pass draws this, 1 or 2; 0 outside a pick. The two passes write different things
    /// into the same one-pixel target, so each must draw only its own.
    pick: i32,
    cull: MTLCullMode,
    vs_at: usize,
    fs_at: usize,
    joints_at: usize,
    textures: std::ops::Range<usize>,
    /// The model and the primitive; `None` for the shadow floor, whose corners are in the buffer.
    primitive: Option<(Rc<Model>, usize, usize)>,
    corners: usize,
}

/// The frame's uniforms before they go to the GPU: bytes at 256-byte starts.
struct Staging {
    bytes: Vec<u8>,
    used: usize,
}

impl Staging {
    fn new() -> Staging {
        Staging { bytes: vec![0; 64 * 1024], used: 0 }
    }

    /// `count` bytes at the next offset a uniform block may start at, with the gap before them
    /// zeroed and themselves left as they were; their offset. For what is written over whole.
    fn reserve(&mut self, count: usize) -> usize {
        let at = self.used.div_ceil(ALIGN) * ALIGN;
        if at + count > self.bytes.len() {
            self.bytes.resize((self.bytes.len() * 2).max(at + count), 0);
        }
        self.bytes[self.used..at].fill(0);
        self.used = at + count;
        at
    }

    /// `count` zeroed bytes at the next offset a uniform block may start at; their offset. For a
    /// block written member by member, where what no member covers must read as zero.
    fn push(&mut self, count: usize) -> usize {
        let at = self.reserve(count);
        self.bytes[at..at + count].fill(0);
        at
    }

    fn push_bytes(&mut self, data: &[u8]) -> usize {
        let at = self.reserve(data.len());
        self.bytes[at..at + data.len()].copy_from_slice(data);
        at
    }

    /// The two blocks of a program, as its template left them.
    fn push_blocks(&mut self, template: &Template) -> (usize, usize) {
        (self.push_bytes(&template.vs), self.push_bytes(&template.fs))
    }
}

/// The shadow values a program reads in a view (none in a shadow map or a pick, as on GL).
fn shadow_values(p: &Program, vs: &mut [u8], fs: &mut [u8], shadows: Option<&super::Shadows>, casting: usize) {
    let find = |name: &str| At { vs: p.t.blocks[VS_BLOCK].get(name).copied(), fs: p.t.blocks[FS_BLOCK].get(name).copied() };
    put(vs, fs, &find("u_shadow_count"), &[casting as f32]);
    let Some(shadows) = shadows.filter(|_| casting > 0) else { return };
    let mut view_proj = Vec::with_capacity(16 * casting);
    let mut light = Vec::with_capacity(casting);
    let mut bias = Vec::with_capacity(casting);
    for c in shadows.casters.iter().take(casting) {
        view_proj.extend_from_slice(&c.view_proj.to_cols_array());
        light.push(c.light as f32);
        bias.push(c.bias);
    }
    put(vs, fs, &find("u_shadow_vp"), &view_proj);
    put(vs, fs, &find("u_shadow_light"), &light);
    put(vs, fs, &find("u_shadow_bias"), &bias);
    put(vs, fs, &find("u_shadow_soft"), &[shadows.soft]);
}

/// What every surface of a view reads through this program (GL's `glUseProgram`), made once per
/// program and view of the frame.
#[allow(clippy::too_many_arguments)]
fn template(p: &Program, run: u64, view: &View, style: &Style, image_size: [f32; 2], size: ISize, casting: usize, eye: [f32; 4]) {
    let mut t = p.template.borrow_mut();
    if t.run == run {
        return;
    }
    t.run = run;
    let (vs_size, fs_size) = (p.t.blocks[VS_BLOCK].size as usize, p.t.blocks[FS_BLOCK].size as usize);
    t.vs.clear();
    t.vs.resize(vs_size, 0);
    t.fs.clear();
    t.fs.resize(fs_size, 0);
    let Template { vs, fs, .. } = &mut *t;
    let find = |name: &str| At { vs: p.t.blocks[VS_BLOCK].get(name).copied(), fs: p.t.blocks[FS_BLOCK].get(name).copied() };
    put(vs, fs, &p.at.pick, &[view.pick as f32]);
    put(vs, fs, &p.at.outline_pass, &[view.outline as i32 as f32]);
    put(vs, fs, &p.at.outline, &[if view.outline { style.outline } else { 0.0 }]);
    put(vs, fs, &p.at.view_proj, &view.view_proj.to_cols_array());
    let light = Vec3::from(super::OWN_LIGHT).normalize();
    put(vs, fs, &find("u_light"), &light.to_array());
    // The camera's eye in every view, shadow maps included (as on GL).
    put(vs, fs, &find("u_eye"), &eye);
    put(vs, fs, &find("u_look"), &[style.look as i32 as f32]);
    put(vs, fs, &find("u_tone"), &[(style.tone.0 == crate::ToneMapping::AcesFilmic) as i32 as f32]);
    put(vs, fs, &find("u_exposure"), &[style.tone.1]);
    let lin = |c: drawnui::skia::Color| [c.r(), c.g(), c.b()].map(|v| (v as f32 / 255.0).powf(2.2));
    let (fog, fog_color, fog_range) = match style.fog {
        crate::Fog::None => (0.0, [0.0; 3], [0.0, 0.0]),
        crate::Fog::Linear { color, near, far } => (1.0, lin(color), [near, far]),
        crate::Fog::Exp2 { color, density } => (2.0, lin(color), [density, 0.0]),
    };
    put(vs, fs, &find("u_fog"), &[fog]);
    put(vs, fs, &find("u_fog_color"), &fog_color);
    put(vs, fs, &find("u_fog_range"), &fog_range);
    put(vs, fs, &find("u_viewport"), &[size.width as f32, size.height as f32]);
    put(vs, fs, &find("u_outline_color"), &style.outline_color);
    let shaders = &style.shaders;
    put(vs, fs, &find("u_shader_size"), &shaders.size);
    put(vs, fs, &find("iTime"), &[shaders.time]);
    put(vs, fs, &find("iResolution"), &shaders.size);
    put(vs, fs, &find("iImageResolution"), &image_size);
    put(vs, fs, &find("iOffset"), &[0.0, 0.0]);
    for (name, values) in shaders.uniforms.iter() {
        if !STANDARD.contains(&name.as_str()) {
            put(vs, fs, &find(name), values);
        }
    }
    shadow_values(p, vs, fs, style.shadows.as_ref(), if view.pick == 0 { casting } else { 0 });
}

/// The render pass a frame or a pick draws into: cleared, with depth, multisampled where the
/// frame is.
fn render_pass(color_texture: &Texture, depth_texture: &Texture, msaa: Option<&(Texture, Texture)>) -> Retained<MTLRenderPassDescriptor> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: index 0 always exists.
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setLoadAction(MTLLoadAction::Clear);
    color.setClearColor(MTLClearColor { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 });
    let depth = pass.depthAttachment();
    depth.setLoadAction(MTLLoadAction::Clear);
    depth.setClearDepth(1.0);
    depth.setStoreAction(MTLStoreAction::DontCare);
    match msaa {
        Some((ms_color, ms_depth)) => {
            color.setTexture(Some(ms_color));
            color.setResolveTexture(Some(color_texture));
            color.setStoreAction(MTLStoreAction::MultisampleResolve);
            depth.setTexture(Some(ms_depth));
        }
        None => {
            color.setTexture(Some(color_texture));
            color.setStoreAction(MTLStoreAction::Store);
            depth.setTexture(Some(depth_texture));
        }
    }
    pass
}

/// A pass drawing depth only into `map`, cleared to the far plane.
fn depth_pass(map: &Texture) -> Retained<MTLRenderPassDescriptor> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    let depth = pass.depthAttachment();
    depth.setTexture(Some(map));
    depth.setLoadAction(MTLLoadAction::Clear);
    depth.setClearDepth(1.0);
    depth.setStoreAction(MTLStoreAction::Store);
    pass
}

/// A pick's own target: one float pixel (the point and the normal as they are, not as colour), its
/// depth, and the buffer the two passes' pixels are copied into.
fn pick_target(device: &Device) -> Option<(Texture, Texture, Buffer)> {
    let one = ISize::new(1, 1);
    let color = render_texture(device, PICK_FORMAT, one, 1, false)?;
    let depth = render_texture(device, MTLPixelFormat::Depth32Float, one, 1, false)?;
    // Shared: the CPU reads it without a copy once the GPU is done.
    let buffer = device.newBufferWithLength_options(32, MTLResourceOptions::StorageModeShared)?;
    Some((color, depth, buffer))
}

/// Draws the objects into the control's texture and hands it to Skia as an image.
pub(in super::super) fn draw(target: &mut Option<Target>, gpu: &mut Gpu, items: &[Item], style: &Style, view_proj: Mat4, size: ISize) -> Option<Image> {
    if size.width <= 0 || size.height <= 0 {
        return None;
    }
    let epoch = gpu.epoch();
    CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Context::new(gpu, epoch);
        }
        let context = slot.as_mut()?;
        context.poll_building();
        for image in items.iter().flat_map(|item| item.materials.iter().filter_map(|m| m.image.as_ref())) {
            context.image(image);
        }
        // The programs of the control's slots, and of each material's over them.
        let slots = style.shaders.slots.clone();
        context.slot_program(&slots);
        // Per material: its program's slots and cut, when not every surface takes the control's.
        let own = super::material_programs(items, &slots);
        for (one, _) in own.iter().flat_map(|(keys, _)| keys) {
            context.slot_program(one);
        }
        for (_, image) in style.shaders.images {
            context.image(image);
        }
        // `iMaterialImage` on surfaces without a texture: a 1 x 1 of the colour they draw.
        let reads_image = |s: &Slots| s.0.iter().flatten().any(|t| t.contains("iMaterialImage"));
        if reads_image(&slots) || items.iter().any(|i| i.materials.iter().any(|m| reads_image(&m.shaders))) {
            for item in items {
                let colors: Vec<[f32; 4]> = item.scene.materials.iter().enumerate().map(|(i, m)| item.materials.get(i).and_then(|c| c.color).unwrap_or(m.color)).collect();
                for color in colors.into_iter().chain([[0.8, 0.8, 0.8, 1.0]]) {
                    context.color_texture(color);
                }
            }
        }
        let models: Vec<Rc<Model>> = items.iter().map(|item| context.model(item.scene)).collect();
        let context = &*context;
        let samples = super::msaa_level(style.samples, context.dev.max as i32).max(1) as usize;
        context.target(target, size, samples)?;
        let (color_texture, depth_texture, msaa_pair) = {
            let t = target.as_ref()?;
            (t.color.clone(), t.depth.clone(), t.msaa.clone())
        };
        let slotted = |s: &Slots| context.slotted.get(s).and_then(|p| p.as_ref().ok());
        let base = slotted(&slots).unwrap_or(&context.plain);
        // Objects whose programs the worker is still building are left out until they are, so a
        // surface is never drawn plain for a frame or two and then with its slots.
        let building = |s: &Slots| !context.building.is_empty() && context.building.contains_key(s);
        let all_wait = building(&slots);
        let waiting: Vec<bool> = items
            .iter()
            .enumerate()
            .map(|(n, item)| all_wait || own.as_ref().is_some_and(|(keys, starts)| keys[starts[n]..starts[n] + item.scene.materials.len()].iter().any(|(k, _)| !k.is_empty() && building(k))))
            .collect();
        WAITING.set(waiting.contains(&true));

        // Shadows: per casting light a depth map, drawn again only when what it shows changed.
        let shadows = style.shadows.as_ref().filter(|s| !s.casters.is_empty());
        let casters = shadows.map_or(&[][..], |s| &s.casters[..]);
        let casting = casters.len().min(super::MAX_CASTERS);
        let mut draw_maps = false;
        let mut maps: Vec<Texture> = Vec::new();
        if let Some(s) = shadows {
            let t = target.as_mut()?;
            context.shadow_maps(t, casting, s.map)?;
            // Movement and alpha slots can change them every frame: with those, drawn every frame.
            let moving = |s: &Slots| s.get(Slot::Movement).is_some() || s.get(Slot::Alpha).is_some();
            let still = !moving(&slots) && items.iter().filter(|i| i.key != crate::PARTICLES).all(|i| i.materials.iter().all(|m| !moving(&m.shaders)));
            let key = still.then(|| super::shadow_key(casters, items, &waiting));
            draw_maps = key.is_none() || key != t.shadow_key;
            t.shadow_key = key;
            maps = t.shadow_maps.iter().take(casting).cloned().collect();
        }
        let map_or_blank = |k: usize| maps.get(k).unwrap_or(&context.blank_depth);

        // Per material of each item: the program it draws through and its cut.
        let programs: Vec<(&Program, f32)> = match &own {
            Some((keys, _)) => keys.iter().map(|(k, cut)| (if k.is_empty() { base } else { slotted(k).unwrap_or(&context.plain) }, *cut)).collect(),
            None => Vec::new(),
        };
        let starts: &[usize] = match &own {
            Some((_, s)) => s,
            None => &[],
        };
        let image_size = style.shaders.images.iter().find(|(n, _)| n == "iImage1").map_or(style.shaders.size, |(_, i)| [i.0.1 as f32, i.0.2 as f32]);
        let eye = super::eye(view_proj).to_array();

        // The views this frame draws, in the order they are encoded.
        let mut views: Vec<View> = Vec::new();
        if draw_maps {
            for (k, c) in casters.iter().take(casting).enumerate() {
                views.push(View { view_proj: c.view_proj, pick: 3, outline: false, blend: false, map: k as i32 });
            }
        }
        if style.outline > 0.0 {
            views.push(View { view_proj, pick: 0, outline: true, blend: false, map: -1 });
        }
        views.push(View { view_proj, pick: 0, outline: false, blend: false, map: -1 });
        views.push(View { view_proj, pick: 0, outline: false, blend: true, map: -1 });
        // A pick: the same surfaces through a viewport of the one picked pixel, in two passes.
        let picking = style.pick.filter(|_| target.as_ref().is_some_and(|t| t.pending.is_none()));
        let pick_vp = picking.map(|request| {
            let (w, h) = (size.width as f32, size.height as f32);
            let (nx, ny) = ((request.x + 0.5) / w * 2.0 - 1.0, 1.0 - (request.y + 0.5) / h * 2.0);
            Mat4::from_scale(Vec3::new(w, h, 1.0)) * Mat4::from_translation(Vec3::new(-nx, -ny, 0.0)) * view_proj
        });
        let first_pick_view = views.len();
        if let Some(vp) = pick_vp {
            views.push(View { view_proj: vp, pick: 1, outline: false, blend: false, map: -1 });
            views.push(View { view_proj: vp, pick: 1, outline: false, blend: true, map: -1 });
            views.push(View { view_proj: vp, pick: 2, outline: false, blend: false, map: -1 });
            views.push(View { view_proj: vp, pick: 2, outline: false, blend: true, map: -1 });
        }

        let mut staging = Staging::new();
        let mut draws: Vec<DrawCall> = Vec::new();
        let mut textures: Vec<(&Texture, &Retained<ProtocolObject<dyn MTLSamplerState>>)> = Vec::new();
        // The joints of unskinned draws: identities at 0. The block is bound whole whatever the
        // mesh needs, so it is this long even where the shader reads none of it.
        let identity = Mat4::IDENTITY.to_cols_array();
        let no_joints = staging.reserve(MAX_JOINTS * 64);
        for j in 0..MAX_JOINTS {
            staging.bytes[no_joints + j * 64..no_joints + (j + 1) * 64].copy_from_slice(bytes(&identity));
        }
        let mut surfaces: Vec<(u32, usize, usize)> = Vec::new();

        for (v, view) in views.iter().enumerate() {
            let run = context.run.get() + v as u64;
            for (n, (item, gpu_model)) in items.iter().zip(&models).enumerate() {
                if waiting.get(n).copied().unwrap_or(false) {
                    continue;
                }
                // Snow and rain are never picked: a tap goes through them.
                if view.pick > 0 && item.key == crate::PARTICLES {
                    continue;
                }
                let scene = item.scene;
                for (i, node) in scene.nodes.iter().enumerate() {
                    let (Some(m), Some(gpu_primitives)) = (node.mesh, node.mesh.and_then(|m| gpu_model.meshes.get(m))) else { continue };
                    if item.hidden.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                    let skin = node.skin.and_then(|s| scene.skins.get(s));
                    // A skinned mesh is placed by its joints only (glTF ignores its node's
                    // transform); the object's place is in the joints' world matrices.
                    let model = if skin.is_some() { Mat4::IDENTITY } else { item.pose[i] };
                    // The joints are posed once per node, at its first surface drawn in this view.
                    let mut joints_at: Option<usize> = None;
                    for (pi, (p, gpu_p)) in scene.meshes[m].iter().zip(gpu_primitives).enumerate() {
                        if gpu_p.is_none() {
                            continue;
                        }
                        let material = p.material.and_then(|i| scene.materials.get(i));
                        let changed = p.material.and_then(|i| item.materials.get(i));
                        let (program, cut) = p.material.and_then(|at| starts.get(n).and_then(|s| programs.get(s + at)).copied()).unwrap_or((base, 0.0));
                        // An alpha slot makes the surface see-through: it draws with the blended ones.
                        let blend = material.is_some_and(|m| m.blend) || program.blend;
                        if changed.is_some_and(|c| c.hidden) || blend != view.blend {
                            continue;
                        }
                        // A shadow map takes what blocks the light: opaque surfaces only.
                        if view.pick == 3 && blend {
                            continue;
                        }
                        if joints_at.is_none() {
                            joints_at = Some(match skin {
                                None => no_joints,
                                // Straight into the frame's bytes: a Vec of its own for every
                                // posed node, a hundred of them a view, is what the mobs pay for.
                                Some(skin) => {
                                    let at = staging.reserve(MAX_JOINTS * 64);
                                    let used = skin.joints.len().min(MAX_JOINTS);
                                    for (j, (joint, ibm)) in skin.joints.iter().zip(&skin.inverse_bind).take(MAX_JOINTS).enumerate() {
                                        let pose = (item.pose[*joint] * *ibm).to_cols_array();
                                        staging.bytes[at + j * 64..at + (j + 1) * 64].copy_from_slice(bytes(&pose));
                                    }
                                    // The joints the skin does not use are never read; they are
                                    // made identities so the block never holds another node's pose.
                                    for j in used..MAX_JOINTS {
                                        staging.bytes[at + j * 64..at + (j + 1) * 64].copy_from_slice(bytes(&identity));
                                    }
                                    at
                                }
                            });
                        }
                        template(program, run, view, style, image_size, size, casting, eye);
                        let (vs_at, fs_at) = {
                            let t = program.template.borrow();
                            staging.push_blocks(&t)
                        };
                        let (vs_size, fs_size) = (program.t.blocks[VS_BLOCK].size as usize, program.t.blocks[FS_BLOCK].size as usize);
                        let texture = match changed.and_then(|c| c.image.as_ref()) {
                            Some(image) => context.images.get(&(Rc::as_ptr(&image.0) as usize)).map(|e| &e.1),
                            None => material.and_then(|m| m.texture).and_then(|t| gpu_model.textures.get(t)),
                        };
                        let color = color_of(changed, material);
                        let maps_of = material.map_or_else(Default::default, |m| m.maps);
                        let map = |image: Option<usize>| image.and_then(|i| gpu_model.textures.get(i));
                        let map_textures = [map(maps_of.normal.map(|n| n.0)), map(maps_of.metal_rough), map(maps_of.emissive_map), map(maps_of.occlusion.map(|o| o.0))];
                        let on = match view.pick {
                            0 => map_textures.iter().enumerate().fold(0, |on, (unit, t)| on | ((t.is_some() as i32) << unit)),
                            _ => 0,
                        };
                        if view.pick == 1 {
                            surfaces.push((item.key, i, pi));
                        }
                        // The surface's own image for `iMaterialImage`, and its size; only a slot
                        // text reads the size, so it is looked up only where one does.
                        let own_size = match program.at.material_image_resolution.used() {
                            false => [1.0, 1.0],
                            true => match changed.and_then(|c| c.image.as_ref()) {
                                Some(image) => [image.0.1 as f32, image.0.2 as f32],
                                None => material.and_then(|m| m.texture).and_then(|t| scene.images.get(t)).map_or([1.0, 1.0], |i| [i.1 as f32, i.2 as f32]),
                            },
                        };
                        {
                            let at = &program.at;
                            let (vs, fs) = staging.bytes.split_at_mut(fs_at);
                            let (vs, fs) = (&mut vs[vs_at..vs_at + vs_size], &mut fs[..fs_size]);
                            if at.model.used() {
                                put(vs, fs, &at.model, &model.to_cols_array());
                            }
                            if at.field.used() {
                                put(vs, fs, &at.field, &item.field.to_cols_array());
                            }
                            put(vs, fs, &at.color, &color);
                            put(vs, fs, &at.rough, &[changed.and_then(|c| c.roughness).unwrap_or(material.map_or(1.0, |m| m.roughness))]);
                            put(vs, fs, &at.cut, &[cut]);
                            put(vs, fs, &at.maps, &[on as f32]);
                            put(vs, fs, &at.normal_scale, &[maps_of.normal.map_or(1.0, |n| n.1)]);
                            put(vs, fs, &at.metal, &[maps_of.metallic]);
                            put(vs, fs, &at.emissive, &maps_of.emissive);
                            put(vs, fs, &at.occlusion, &[maps_of.occlusion.map_or(1.0, |o| o.1)]);
                            put(vs, fs, &at.textured, &[texture.is_some() as i32 as f32]);
                            put(vs, fs, &at.skinned, &[(skin.is_some() && !p.joints.is_empty()) as i32 as f32]);
                            put(vs, fs, &at.mouse, &item.mouse);
                            put(vs, fs, &at.material_index, &[p.material.map_or(-1.0, |m| m as f32)]);
                            put(vs, fs, &at.material_image_resolution, &[own_size[0], own_size[1], 0.0, 0.0]);
                            put(vs, fs, &at.pick_id, &[surfaces.len() as f32]);
                        }
                        // The textures the program declares, from what this surface has.
                        let start = textures.len();
                        for x in &program.t.textures {
                            let (t, sampler) = match x.name.as_str() {
                                "u_texture" => (texture.unwrap_or(&context.blank), &context.sampler),
                                "u_normal_map" => (map_textures[0].unwrap_or(&context.blank), &context.sampler),
                                "u_mr_map" => (map_textures[1].unwrap_or(&context.blank), &context.sampler),
                                "u_emissive_map" => (map_textures[2].unwrap_or(&context.blank), &context.sampler),
                                "u_occlusion_map" => (map_textures[3].unwrap_or(&context.blank), &context.sampler),
                                "u_shadow0" => (if view.map < 0 && view.pick == 0 { map_or_blank(0) } else { &context.blank_depth }, &context.shadow_sampler),
                                "u_shadow1" => (if view.map < 0 && view.pick == 0 { map_or_blank(1) } else { &context.blank_depth }, &context.shadow_sampler),
                                "iMaterialImage" => (
                                    texture.unwrap_or_else(|| context.color_textures.get(&srgb8(color)).unwrap_or(&context.blank_child)),
                                    &context.child_sampler,
                                ),
                                name => (
                                    style
                                        .shaders
                                        .images
                                        .iter()
                                        .find(|(n, _)| n == name)
                                        .and_then(|(_, i)| context.images.get(&(Rc::as_ptr(&i.0) as usize)))
                                        .map_or(&context.blank_child, |e| &e.1),
                                    &context.child_sampler,
                                ),
                            };
                            textures.push((t, sampler));
                        }
                        let cull = match (view.outline, material.is_some_and(|m| m.double_sided)) {
                            (true, _) => MTLCullMode::Front,
                            (false, true) => MTLCullMode::None,
                            (false, false) => MTLCullMode::Back,
                        };
                        draws.push(DrawCall {
                            program,
                            map: view.map,
                            kind: match view.pick {
                                3 => Kind::Shadow,
                                1 | 2 => Kind::Pick,
                                _ => Kind::Frame,
                            },
                            blend,
                            pick: if view.pick == 1 || view.pick == 2 { view.pick } else { 0 },
                            cull,
                            vs_at,
                            fs_at,
                            joints_at: joints_at.unwrap_or(no_joints),
                            textures: start..textures.len(),
                            primitive: Some((gpu_model.clone(), m, pi)),
                            corners: 0,
                        });
                    }
                }
            }
        }
        context.run.set(context.run.get() + views.len() as u64 + 1);

        // The floor showing the shadows, over what is drawn, under nothing that stands on it.
        if let Some(s) = shadows.filter(|s| s.ground > 0.0)
            && let Some(g) = context.ground.as_ref()
        {
            let (vs_size, fs_size) = (g.t.blocks[VS_BLOCK].size as usize, g.t.blocks[FS_BLOCK].size as usize);
            let vs_at = staging.push(vs_size);
            let fs_at = staging.push(fs_size);
            {
                let find = |name: &str| At { vs: g.t.blocks[VS_BLOCK].get(name).copied(), fs: g.t.blocks[FS_BLOCK].get(name).copied() };
                let (vs, fs) = staging.bytes.split_at_mut(fs_at);
                let (vs, fs) = (&mut vs[vs_at..vs_at + vs_size], &mut fs[..fs_size]);
                put(vs, fs, &g.at.view_proj, &view_proj.to_cols_array());
                put(vs, fs, &find("u_ground_to_world"), &s.ground_to_world.to_cols_array());
                put(vs, fs, &find("u_ground"), &[s.ground]);
                shadow_values(g, vs, fs, Some(s), casting);
            }
            // GL's fan 0 1 2 3 as a strip.
            let q = s.ground_quad;
            let strip = [q[0].to_array(), q[1].to_array(), q[3].to_array(), q[2].to_array()];
            let corners = staging.push_bytes(bytes(&strip));
            let start = textures.len();
            for x in &g.t.textures {
                let k = if x.name == "u_shadow1" { 1 } else { 0 };
                textures.push((map_or_blank(k), &context.shadow_sampler));
            }
            draws.push(DrawCall {
                program: g,
                map: -1,
                kind: Kind::Ground,
                blend: true,
                pick: 0,
                cull: MTLCullMode::None,
                vs_at,
                fs_at,
                joints_at: no_joints,
                textures: start..textures.len(),
                primitive: None,
                corners,
            });
        }

        // The frame's uniforms in one buffer the GPU reads.
        let uniforms = context.frame_buffer(staging.used.max(1))?;
        // SAFETY: a shared buffer of at least `used` bytes, not in flight (see `frame_buffer`).
        unsafe { std::ptr::copy_nonoverlapping(staging.bytes.as_ptr(), uniforms.contents().as_ptr().cast::<u8>(), staging.used) };

        let encode = |encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, map: i32, kind: Kind, pick: i32, samples: usize| {
            // The image keeps GL's row order (the vertex shader turns y over), so GL's
            // counter-clockwise front faces are clockwise here.
            encoder.setFrontFacingWinding(MTLWinding::Clockwise);
            if kind == Kind::Shadow {
                // A shadow map keeps the surfaces' depth a little behind (GL's glPolygonOffset).
                encoder.setDepthBias_slopeScale_clamp(4.0, 1.5, 0.0);
            }
            let mut bound: Option<*const ProtocolObject<dyn MTLRenderPipelineState>> = None;
            let mut culled: Option<MTLCullMode> = None;
            let mut depth_write: Option<bool> = None;
            // What the encoder already holds. Metal keeps a binding until it is set again, and a
            // hundred mobs are one model, one material and one program: between two of their draws
            // only the two uniform offsets change, and the offset alone is cheaper to set than the
            // buffer. Without this a draw costs some forty messages to the encoder, and the field's
            // hundred of them four thousand a frame.
            let id = |p: *const c_void| p as usize;
            let (mut vs_buffers, mut fs_buffers) = ([None::<(usize, usize)>; 16], [None::<(usize, usize)>; 16]);
            let (mut vs_textures, mut fs_textures) = ([None::<(usize, usize)>; 8], [None::<(usize, usize)>; 8]);
            for d in draws.iter().filter(|d| d.map == map && d.kind == kind && d.pick == pick) {
                let Some(pipeline) = d.program.pipeline(&context.dev, d.kind, if d.kind == Kind::Frame || d.kind == Kind::Ground { samples } else { 1 }, d.blend) else { continue };
                if bound != Some(Retained::as_ptr(&pipeline)) {
                    bound = Some(Retained::as_ptr(&pipeline));
                    encoder.setRenderPipelineState(&pipeline);
                }
                // A pick writes every surface's id with depth; the frame's blended pass does not.
                let write = !d.blend || d.kind == Kind::Pick;
                if depth_write != Some(write) {
                    depth_write = Some(write);
                    encoder.setDepthStencilState(Some(&context.depth[!write as usize]));
                }
                if culled != Some(d.cull) {
                    culled = Some(d.cull);
                    encoder.setCullMode(d.cull);
                }
                // SAFETY: the bound objects outlive the encoder; the indices are the translator's.
                unsafe {
                    let mut vs_buffer = |buffer: &Retained<ProtocolObject<dyn MTLBuffer>>, offset: usize, index: usize| {
                        let want = (id(Retained::as_ptr(buffer).cast()), offset);
                        match vs_buffers[index] {
                            Some(held) if held == want => return,
                            Some((held, _)) if held == want.0 => encoder.setVertexBufferOffset_atIndex(offset, index),
                            _ => encoder.setVertexBuffer_offset_atIndex(Some(buffer), offset, index),
                        }
                        vs_buffers[index] = Some(want);
                    };
                    vs_buffer(&uniforms, d.vs_at, MSL_BUFFERS[VS_BLOCK] as usize);
                    vs_buffer(&uniforms, d.joints_at, MSL_BUFFERS[JOINTS] as usize);
                    vs_buffer(&uniforms, d.fs_at, MSL_BUFFERS[FS_BLOCK] as usize);
                    let mut fs_buffer = |buffer: &Retained<ProtocolObject<dyn MTLBuffer>>, offset: usize, index: usize| {
                        let want = (id(Retained::as_ptr(buffer).cast()), offset);
                        match fs_buffers[index] {
                            Some(held) if held == want => return,
                            Some((held, _)) if held == want.0 => encoder.setFragmentBufferOffset_atIndex(offset, index),
                            _ => encoder.setFragmentBuffer_offset_atIndex(Some(buffer), offset, index),
                        }
                        fs_buffers[index] = Some(want);
                    };
                    fs_buffer(&uniforms, d.fs_at, MSL_BUFFERS[FS_BLOCK] as usize);
                    fs_buffer(&uniforms, d.vs_at, MSL_BUFFERS[VS_BLOCK] as usize);
                    // A movement slot may read a child in the vertex stage: textures go to both.
                    for (x, (t, sampler)) in d.program.t.textures.iter().zip(&textures[d.textures.clone()]) {
                        let at = (x.binding / 2) as usize;
                        let want = (id(Retained::as_ptr(t).cast()), id(Retained::as_ptr(sampler).cast()));
                        if fs_textures[at] != Some(want) {
                            fs_textures[at] = Some(want);
                            encoder.setFragmentTexture_atIndex(Some(t), at);
                            encoder.setFragmentSamplerState_atIndex(Some(sampler), at);
                        }
                        if vs_textures[at] != Some(want) {
                            vs_textures[at] = Some(want);
                            encoder.setVertexTexture_atIndex(Some(t), at);
                            encoder.setVertexSamplerState_atIndex(Some(sampler), at);
                        }
                    }
                    match &d.primitive {
                        None => {
                            vs_buffer(&uniforms, d.corners, 0);
                            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
                        }
                        Some((model, mesh, primitive)) => {
                            let Some(Some(gpu_p)) = model.meshes.get(*mesh).and_then(|m| m.get(*primitive)) else { continue };
                            for (index, b) in gpu_p.vertices.iter().enumerate() {
                                vs_buffer(b, 0, index);
                            }
                            encoder.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset(MTLPrimitiveType::Triangle, gpu_p.count, MTLIndexType::UInt32, &gpu_p.indices, 0);
                        }
                    }
                }
            }
        };

        let commands = context.queue.commandBuffer()?;
        // The shadow maps first, each a depth-only pass seen from its light.
        if draw_maps {
            for k in 0..casting {
                let Some(encoder) = commands.renderCommandEncoderWithDescriptor(&depth_pass(&maps[k])) else { continue };
                encode(&encoder, k as i32, Kind::Shadow, 0, 1);
                encoder.endEncoding();
            }
        }
        let descriptor = render_pass(&color_texture, &depth_texture, msaa_pair.as_ref());
        let encoder = commands.renderCommandEncoderWithDescriptor(&descriptor)?;
        encode(&encoder, -1, Kind::Frame, 0, samples);
        encode(&encoder, -1, Kind::Ground, 0, samples);
        encoder.endEncoding();
        commands.commit();
        context.frame_in_flight(&uniforms, &commands);

        let target = target.as_mut().expect("made above");
        // A pick read earlier: answered once the GPU has written its pixels, never waited for.
        if target.pending.as_ref().is_some_and(|p| p.commands.status() == MTLCommandBufferStatus::Completed || p.commands.status() == MTLCommandBufferStatus::Error) {
            let done = target.pending.take().expect("checked");
            let read = match (done.commands.status(), &target.pick) {
                (MTLCommandBufferStatus::Completed, Some((_, _, buffer))) => {
                    let mut read = [[0f32; 4]; 2];
                    // SAFETY: a shared buffer of 32 bytes the GPU has finished writing.
                    unsafe { std::ptr::copy_nonoverlapping(buffer.contents().as_ptr().cast::<u8>(), read.as_mut_ptr().cast::<u8>(), 32) };
                    Some(read)
                }
                _ => None,
            };
            let outcome = match read {
                Some(read) => super::PickOutcome::Found(super::picked(&done.surfaces, read)),
                None => super::PickOutcome::Cpu,
            };
            super::PICKS.with_borrow_mut(|r| r.answered.push((done.request, outcome)));
        }
        if let Some(request) = style.pick {
            // Busy with an earlier pick: the control asks again next frame.
            let taken = picking.is_some();
            super::PICKS.with_borrow_mut(|r| r.taken = Some(taken));
            if taken {
                if target.pick.is_none() {
                    target.pick = pick_target(context.device());
                }
                match &target.pick {
                    // No float target here: the CPU ray answers this one.
                    None => super::PICKS.with_borrow_mut(|r| r.answered.push((request, super::PickOutcome::Cpu))),
                    Some((color, depth, buffer)) => {
                        let picks = context.queue.commandBuffer();
                        if let Some(picks) = &picks {
                            for mode in 0..2u32 {
                                let descriptor = render_pass(color, depth, None);
                                let Some(encoder) = picks.renderCommandEncoderWithDescriptor(&descriptor) else { continue };
                                // Pass 0 draws the views that write the surface's id, its texture
                                // coordinate and the normal's x; pass 1 those that write the point
                                // and the normal's y. Drawing both in each pass left the second
                                // pass's pixels answering both reads.
                                encode(&encoder, -1, Kind::Pick, 1 + mode as i32, 1);
                                encoder.endEncoding();
                                let _ = first_pick_view;
                                if let Some(blit) = picks.blitCommandEncoder() {
                                    let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width: 1, height: 1, depth: 1 } };
                                    // SAFETY: one float pixel into 16 bytes of a 32-byte buffer.
                                    unsafe {
                                        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                                            color,
                                            0,
                                            0,
                                            region.origin,
                                            region.size,
                                            buffer,
                                            mode as usize * 16,
                                            16,
                                            16,
                                        );
                                    }
                                    blit.endEncoding();
                                }
                            }
                            picks.commit();
                        }
                        match picks {
                            Some(picks) => target.pending = Some(Picking { request, surfaces, commands: picks }),
                            None => super::PICKS.with_borrow_mut(|r| r.answered.push((request, super::PickOutcome::Cpu))),
                        }
                    }
                }
            }
        }
        let color = Retained::as_ptr(&color_texture) as *const c_void;
        // SAFETY: the texture is an `id<MTLTexture>` of Skia's device, of `size`; the control's
        // target keeps it, and Skia keeps what it draws from until its frame ends. The translated
        // vertex shader turns y over, so the rows come out bottom-up as on GL and Vulkan.
        unsafe { gpu.import_metal_texture(color, size, SurfaceOrigin::BottomLeft, ColorType::RGBA8888) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot per stage, with the inputs the shaders3d pages use: an image child, the material's
    /// own image, the 3D inputs, `iMouse`, `iMaterialIndex`, a custom uniform and an array.
    fn demo_slots() -> Slots {
        let glow = "uniform float iTime;\nuniform float2 iResolution;\nuniform float2 iOffset;\nuniform float3 iNormal;\nuniform float3 iViewDirection;\n\
             half4 main(float2 fragCoord) {\n    float2 p = (fragCoord - iOffset) / iResolution - 0.5;\n\
             float rim = pow(1.0 - saturate(dot(iNormal, iViewDirection)), 3.0);\n\
             return half4(half3(0.1, 0.9, 1.0) * mod(length(p) * 8.0 + iTime, 2.0) + rim, 1.0);\n}";
        let color = "uniform shader iImage1;\nuniform shader iMaterialImage;\nuniform float2 iMaterialImageResolution;\n\
             uniform float2 iResolution;\nuniform float2 iOffset;\nuniform float4 iMouse;\nuniform int iMaterialIndex;\n\
             uniform float uLevel;\nuniform float3 uTint;\n\
             half4 main(float2 fragCoord) {\n    float2 uv = (fragCoord - iOffset) / iResolution;\n\
             half4 own = iMaterialImage.eval(uv * iMaterialImageResolution);\n\
             half4 img = iImage1.eval(uv * iResolution);\n\
             half3 c = mix(half3(uTint) * uLevel, own.rgb + img.rgb, step(0.5, fract(uv.y * 10.0)));\n\
             if (iMouse.x + iMouse.y > 0.0) { c *= 0.5; }\n\
             return half4(iMaterialIndex == 0 ? c : c.bgr, 1.0);\n}";
        let normal = "uniform float2 iResolution;\nhalf4 main(float2 fragCoord) {\n    float2 p = fragCoord / iResolution * 6.2831853;\n\
             float3 n = normalize(float3(-cos(p.x), sin(p.y), 1.0));\n    return half4(n * 0.5 + 0.5, 1.0);\n}";
        let movement = "uniform float iTime;\nuniform float3 iPosition;\n\
             half4 main(float2 fragCoord) { return half4(iPosition * -0.42 + float3(0.0, abs(sin(iTime)), 0.0), 0.0); }";
        let alpha = "uniform float iTime;\nuniform float2 iResolution;\n\
             half4 main(float2 fragCoord) { return half4(fract(fragCoord.y / iResolution.y * 8.0 + iTime) < 0.35 ? 0.0 : 1.0); }";
        // Glow, Color, Normal, Movement, Alpha, and the app's lights on.
        Slots([Some(glow.into()), Some(color.into()), Some(normal.into()), Some(movement.into()), Some(alpha.into())], true, false)
    }

    /// Every GL program this path draws through goes to MSL: the plain one, a set of slots with
    /// the lights, the cut variant, and the shadow floor. The translator is the only thing between
    /// the GL text and Metal, so this is what catches a text that Metal cannot take.
    #[test]
    fn every_program_translates_to_msl() {
        let cases: Vec<(String, String, String)> = [Slots::default(), demo_slots(), demo_slots().cut(true), Slots(Default::default(), true, false)]
            .iter()
            .map(|slots| {
                let (vs, fs, _) = programs::slot_texts(slots);
                (format!("{slots:?}").chars().take(60).collect(), vs, fs)
            })
            .chain([("the shadow floor".to_string(), programs::GROUND_VS.to_string(), programs::GROUND_FS.to_string())])
            .collect();
        for (what, vs, fs) in cases {
            let t = vk_glsl::translate_msl(&vs, &fs).unwrap_or_else(|e| panic!("{what} does not translate to MSL: {e}"));
            assert!(!t.vs_entry.is_empty() && !t.fs_entry.is_empty(), "{what} has entry points");
            // The blocks the draw writes into: the vertex stage always has the view, the fragment
            // stage the light.
            assert!(t.blocks[VS_BLOCK].get("u_view_proj").is_some(), "{what} declares u_view_proj");
        }
    }

    /// The MSL of every program compiles on this machine's device and makes its pipelines: the
    /// compiler Metal runs at draw time is the only real check of the translation.
    #[test]
    fn the_programs_compile_and_make_pipelines() {
        let Some(device) = MTLCreateSystemDefaultDevice() else {
            eprintln!("no Metal device here: the MSL was not compiled");
            return;
        };
        let dev = Dev::new(device);
        let (vs, fs, _) = programs::slot_texts(&Slots::default());
        let plain = Program::build(&dev, &vs, &fs, false, false).expect("the plain program");
        assert!(plain.pipeline(&dev, Kind::Frame, 1, false).is_some(), "the frame's pipeline");
        assert!(plain.pipeline(&dev, Kind::Shadow, 1, false).is_some(), "a shadow map's pipeline");
        assert!(plain.pipeline(&dev, Kind::Pick, 1, false).is_some(), "a pick's pipeline");
        let ground = Program::build(&dev, programs::GROUND_VS, programs::GROUND_FS, true, true).expect("the shadow floor");
        assert!(ground.pipeline(&dev, Kind::Ground, 1, true).is_some(), "the floor's pipeline");
        let (vs, fs, _) = programs::slot_texts(&demo_slots());
        let slotted = Program::build(&dev, &vs, &fs, true, false).expect("every slot and the lights");
        assert!(slotted.t.textures.iter().any(|t| t.name == "iImage1"), "the slot's child is a texture of the program");
    }

    /// A slot that does not compile hands back the compiler's text, so a control shows the message
    /// instead of drawing nothing.
    #[test]
    fn a_broken_slot_reports_the_compiler() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let slots = Slots([Some("half4 main(float2 p) { return nonsense(p); }".into()), None, None, None, None], false, false);
        let (vs, fs, _) = programs::slot_texts(&slots);
        let error = Program::build(&Dev::new(device), &vs, &fs, false, false).err().expect("the slot does not compile");
        assert!(error.contains("nonsense"), "{error}");
    }

    /// The worker builds a program off the thread that draws and hands it back by its number.
    #[test]
    fn the_worker_builds_a_program_off_the_frame() {
        let Some(device) = MTLCreateSystemDefaultDevice() else { return };
        let (vs, fs, _) = programs::slot_texts(&demo_slots());
        worker().jobs.send(Job { id: 7, dev: Dev::new(device), vs, fs, blend: true, ground: false }).expect("the worker takes the job");
        let waited = std::time::Instant::now();
        let built = loop {
            // One lock, dropped before the next turn: the worker needs it to answer.
            let taken = {
                let mut done = worker().done.lock().expect("the worker is alive");
                done.iter().position(|(id, _)| *id == 7).map(|at| done.remove(at).1)
            };
            if let Some(built) = taken {
                break built;
            }
            assert!(waited.elapsed() < std::time::Duration::from_secs(60), "the worker did not answer");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let program = built.expect("every slot compiles");
        assert!(program.blend, "an alpha slot blends");
    }

    /// Uniform blocks start where Metal wants them and never overlap.
    #[test]
    fn the_frame_buffer_aligns_every_block() {
        let mut staging = Staging::new();
        let a = staging.push(12);
        let b = staging.push(300);
        let c = staging.push_bytes(&[7u8; 5]);
        assert_eq!(a % ALIGN, 0);
        assert_eq!(b % ALIGN, 0);
        assert_eq!(c % ALIGN, 0);
        assert!(b >= a + 12 && c >= b + 300);
        assert_eq!(&staging.bytes[c..c + 5], &[7u8; 5]);
        assert!(staging.bytes[a..a + 12].iter().all(|b| *b == 0), "a block starts cleared");
    }
}
