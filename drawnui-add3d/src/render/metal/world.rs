//! World3D shares the Model/Scene Metal device, queue and target allocator.
//! Meshes, material maps and pipelines belong to one world and one GPU epoch.
//! Commands retain their inputs. Edits replace buffers instead of overwriting
//! storage a previous frame might still be reading.
use super::*;
use crate::render::vk_glsl::{self, MSL_BUFFERS, TranslatedMsl};
use crate::world::{
    Blend, Stats, Uniform, World3D,
    gpu::{self, Key, ProgramId},
    near_shadows,
};
#[cfg(test)]
use crate::world::Vertex;
#[cfg(not(feature = "net-world"))]
use drawnui::skia;
use glam::Vec4;
use objc2_metal::{MTLFunction, MTLVertexDescriptor, MTLVertexFormat, MTLVertexStepFunction};

#[cfg(feature = "metal-bench")]
mod bench;

type Result<T> = std::result::Result<T, String>;
type Encoder = ProtocolObject<dyn MTLRenderCommandEncoder>;
type Sampler = Retained<ProtocolObject<dyn MTLSamplerState>>;
type Function = Retained<ProtocolObject<dyn MTLFunction>>;
fn alloc<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| "Metal allocation failed".into())
}

fn layout() -> Retained<MTLVertexDescriptor> {
    let desc = MTLVertexDescriptor::new();
    // SAFETY: slots 0..13 are valid attributes. The vertex streams
    // (`gpu::STREAMS`) sit around the instances' buffer 1, as on Vulkan.
    unsafe {
        for (i, offset) in [0, 0, 12, 20, 36, 0, 16, 32, 0, 16, 32, 48, 64, 80]
            .into_iter()
            .enumerate()
        {
            let a = desc.attributes().objectAtIndexedSubscript(i);
            a.setBufferIndex(match i {
                0 => 0,
                1..=4 => 2,
                5..=7 => 3,
                _ => 1,
            });
            a.setOffset(offset);
            a.setFormat(match i {
                0 | 1 => MTLVertexFormat::Float3,
                2 => MTLVertexFormat::Float2,
                _ => MTLVertexFormat::Float4,
            });
        }
        for (slot, stride) in [0, 2, 3].into_iter().zip(gpu::STREAMS) {
            desc.layouts().objectAtIndexedSubscript(slot).setStride(stride);
        }
        let inst = desc.layouts().objectAtIndexedSubscript(1);
        inst.setStride(size_of::<[f32; 24]>());
        inst.setStepFunction(MTLVertexStepFunction::PerInstance);
        inst.setStepRate(1);
    }
    desc
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mode {
    Opaque,
    Alpha,
    Additive,
    Fade,
    Shadow,
    Post,
    Mask,
    Ssr,
    Object,
    CameraDepth,
}
impl From<Blend> for Mode {
    fn from(value: Blend) -> Self {
        match value {
            Blend::Opaque => Self::Opaque,
            Blend::Alpha => Self::Alpha,
            Blend::Additive => Self::Additive,
        }
    }
}

/// Added to a pipeline's sample count when it draws into half-float colors (an HDR frame).
const FLOAT: usize = 16;

struct Shader {
    code: TranslatedMsl,
    vs: Function,
    fs: Function,
    pipes: HashMap<(Mode, usize), Pipeline>,
}
impl Shader {
    fn new(d: &Device, key: Key, receive: bool) -> Result<Self> {
        let code = vk_glsl::translate_msl(
            &gpu::world_fragment(key.0),
            &gpu::fragment_variant(key.1, receive),
        )?;
        let compile = |source: &str, entry: &str| {
            let lib = d
                .newLibraryWithSource_options_error(&NSString::from_str(source), None)
                .map_err(|e| e.localizedDescription().to_string())?;
            lib.newFunctionWithName(&NSString::from_str(entry))
                .ok_or_else(|| format!("missing Metal function {entry}"))
        };
        Ok(Self {
            vs: compile(&code.vs, &code.vs_entry)?,
            fs: compile(&code.fs, &code.fs_entry)?,
            code,
            pipes: HashMap::new(),
        })
    }
    fn pipeline(&mut self, d: &Device, mode: Mode, samples: usize) -> Result<&Pipeline> {
        let entry = self.pipes.entry((mode, samples));
        if let std::collections::hash_map::Entry::Occupied(p) = entry {
            return Ok(p.into_mut());
        }
        Ok(entry.or_insert(Self::make_pipeline(d, &self.vs, &self.fs, mode, samples)?))
    }
    fn make_pipeline(d: &Device, vs: &Function, fs: &Function, mode: Mode, samples: usize) -> Result<Pipeline> {
        let desc = MTLRenderPipelineDescriptor::new();
        desc.setVertexFunction(Some(vs));
        desc.setFragmentFunction(Some(fs));
        desc.setRasterSampleCount(samples & !FLOAT);
        if mode != Mode::Post {
            desc.setVertexDescriptor(Some(&layout()));
        }
        if !matches!(mode, Mode::Post | Mode::Mask | Mode::Ssr | Mode::Object) {
            desc.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);
        }
        if mode != Mode::Shadow {
            // SAFETY: every color pass has attachment zero.
            let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
            color.setPixelFormat(if mode == Mode::CameraDepth {
                MTLPixelFormat::R32Float
            } else if samples & FLOAT != 0 {
                MTLPixelFormat::RGBA16Float
            } else {
                MTLPixelFormat::RGBA8Unorm
            });
            if mode == Mode::Mask {
                color.setWriteMask(objc2_metal::MTLColorWriteMask::Alpha);
            }
            use MTLBlendFactor as F;
            let factors = match mode {
                Mode::Alpha => Some((
                    F::One,
                    F::OneMinusSourceAlpha,
                    F::One,
                    F::OneMinusSourceAlpha,
                )),
                Mode::Additive => Some((F::One, F::One, F::One, F::One)),
                Mode::Ssr => Some((F::SourceAlpha, F::OneMinusSourceAlpha, F::Zero, F::One)),
                Mode::Fade => Some((F::BlendAlpha, F::OneMinusBlendAlpha, F::Zero, F::One)),
                _ => None,
            };
            if let Some((a, b, c, e)) = factors {
                color.setBlendingEnabled(true);
                color.setSourceRGBBlendFactor(a);
                color.setDestinationRGBBlendFactor(b);
                color.setSourceAlphaBlendFactor(c);
                color.setDestinationAlphaBlendFactor(e);
            }
        }
        d.newRenderPipelineStateWithDescriptor_error(&desc)
            .map_err(|e| e.localizedDescription().to_string())
    }
    fn uniforms(&self, device: &Device, enc: &Encoder, values: &[(&str, Uniform)]) -> Result<()> {
        for (i, (block, slot)) in self.code.blocks.iter().zip(MSL_BUFFERS).enumerate() {
            // The joints are bound per draw (`gpu::Draw::skin`), from the frame's buffer.
            if block.size == 0 || i == vk_glsl::JOINTS {
                continue;
            }
            let mut out = vec![0; block.size as usize];
            for &(name, ref v) in values {
                let Some(m) = block.get(name) else { continue };
                let mut write = |f: &[f32]| vk_glsl::write(&mut out, m, f);
                match v {
                    Uniform::Int(i) => write(&[*i as f32]),
                    Uniform::Float(f) => write(&[*f]),
                    Uniform::Vec2(x) => write(x),
                    Uniform::Vec3(x) => write(&x.to_array()),
                    Uniform::Vec4(x) => write(&x.to_array()),
                    Uniform::Matrix(x) => write(&x.to_cols_array()),
                }
            }
            // SAFETY: reflected non-empty block and fixed MSL buffer slots.
            // Metal copies inline data. Larger custom blocks use retained buffers.
            unsafe {
                if out.len() <= 4096 {
                    let ptr = NonNull::new(out.as_mut_ptr().cast()).unwrap();
                    enc.setVertexBytes_length_atIndex(ptr, out.len(), slot as usize);
                    enc.setFragmentBytes_length_atIndex(ptr, out.len(), slot as usize);
                } else {
                    let buf = alloc(buffer(device, &out))?;
                    enc.setVertexBuffer_offset_atIndex(Some(&buf), 0, slot as usize);
                    enc.setFragmentBuffer_offset_atIndex(Some(&buf), 0, slot as usize);
                }
            }
        }
        Ok(())
    }
}

/// The pipeline that writes a depth texture into an R32Float image, pixel for pixel.
fn depth_copy(d: &Device) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    const SOURCE: &str = "#include <metal_stdlib>
using namespace metal;
struct V { float4 pos [[position]]; };
vertex V dui_depth_vs(uint vid [[vertex_id]]) {
    float2 uv = float2((vid << 1) & 2, vid & 2);
    V o;
    o.pos = float4(uv * 2.0 - 1.0, 0.0, 1.0);
    return o;
}
fragment float dui_depth_fs(V in [[stage_in]], depth2d<float> depth [[texture(0)]]) {
    return depth.read(uint2(in.pos.xy));
}
";
    let lib = d
        .newLibraryWithSource_options_error(&NSString::from_str(SOURCE), None)
        .map_err(|e| e.localizedDescription().to_string())?;
    let function = |name: &str| lib.newFunctionWithName(&NSString::from_str(name)).ok_or_else(|| format!("missing Metal function {name}"));
    let desc = MTLRenderPipelineDescriptor::new();
    let (vs, fs) = (function("dui_depth_vs")?, function("dui_depth_fs")?);
    desc.setVertexFunction(Some(&vs));
    desc.setFragmentFunction(Some(&fs));
    // SAFETY: attachment zero of a new descriptor.
    unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) }.setPixelFormat(MTLPixelFormat::R32Float);
    d.newRenderPipelineStateWithDescriptor_error(&desc).map_err(|e| e.localizedDescription().to_string())
}

/// A program and whether it reads the reflection probe.
type Id = (ProgramId, bool);

/// What a worker makes.
enum Task {
    /// A program (its functions when it exists already) and its missing pipelines.
    Program(Key, bool, Option<(Function, Function)>, Vec<(Mode, usize)>),
    DepthCopy,
}
enum Made {
    Program(Id, Option<Shader>, HashMap<(Mode, usize), Pipeline>),
    /// Metal did not take it, and why.
    Refused(Key, bool, String),
    DepthCopy(Pipeline),
}
/// Moves Metal objects between the render thread and a worker.
struct Sent<T>(T);
// SAFETY: Metal's device, functions and pipelines may be used from any thread, and each value
// has one owner at a time: the queue, then a worker, then the render thread.
unsafe impl<T> Send for Sent<T> {}
impl<T> Sent<T> {
    fn get(self) -> T {
        self.0
    }
}

/// Shaders and pipelines being made on workers while the render thread goes on: a warm-up, or
/// what a prepared state needs.
struct Job {
    total: usize,
    ready: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    workers: Vec<std::thread::JoinHandle<Sent<(Vec<Made>, Result<()>)>>>,
}
impl Job {
    fn start(device: &Retained<Device>, tasks: Vec<Task>, workers: usize) -> Result<Self> {
        use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
        let total = tasks.iter().map(|t| if let Task::Program(.., pipes) = t { pipes.len() } else { 1 }).sum();
        let workers = workers.clamp(1, tasks.len().max(1));
        let queue = Arc::new(Mutex::new(Sent(tasks.into_iter())));
        let mut job = Self { total, ready: Arc::default(), stop: Arc::new(AtomicBool::new(false)), workers: vec![] };
        for _ in 0..workers {
            let (queue, ready, stop) = (queue.clone(), job.ready.clone(), job.stop.clone());
            let device = Sent(device.clone());
            let work = move || {
                let device = device.get();
                let mut made = Vec::new();
                let result = loop {
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).0.next();
                    let (Some(task), false) = (next, stop.load(Ordering::Relaxed)) else { break Ok(()) };
                    if let Err(e) = objc2::rc::autoreleasepool(|_| Self::make(&device, task, &mut made, &ready, &stop)) {
                        stop.store(true, Ordering::Relaxed);
                        break Err(e);
                    }
                };
                Sent((made, result))
            };
            job.workers.push(std::thread::Builder::new().name("world-metal".into()).spawn(work).map_err(|e| e.to_string())?);
        }
        Ok(job)
    }
    fn make(d: &Device, task: Task, made: &mut Vec<Made>, ready: &std::sync::atomic::AtomicUsize, stop: &std::sync::atomic::AtomicBool) -> Result<()> {
        use std::sync::atomic::Ordering::Relaxed;
        match task {
            Task::DepthCopy => {
                made.push(Made::DepthCopy(depth_copy(d)?));
                ready.fetch_add(1, Relaxed);
            }
            Task::Program(key, receive, functions, wanted) => {
                let shader = match functions.is_none().then(|| Shader::new(d, key, receive)).transpose() {
                    Ok(shader) => shader,
                    Err(e) => {
                        ready.fetch_add(wanted.len(), Relaxed);
                        made.push(Made::Refused(key, receive, e));
                        return Ok(());
                    }
                };
                let (vs, fs) = functions.unwrap_or_else(|| shader.as_ref().map(|s| (s.vs.clone(), s.fs.clone())).unwrap());
                let mut pipes = HashMap::new();
                for (mode, samples) in wanted {
                    if stop.load(Relaxed) {
                        break;
                    }
                    match Shader::make_pipeline(d, &vs, &fs, mode, samples) {
                        Ok(p) => {
                            pipes.insert((mode, samples), p);
                        }
                        Err(e) => made.push(Made::Refused(key, receive, e)),
                    }
                    ready.fetch_add(1, Relaxed);
                }
                made.push(Made::Program((ProgramId::from(key), receive), shader, pipes));
            }
        }
        Ok(())
    }
    fn finished(&self) -> bool {
        self.workers.iter().all(|w| w.is_finished())
    }
    fn status(&self) -> crate::world::ShaderWarmup {
        crate::world::ShaderWarmup {
            ready: self.ready.load(std::sync::atomic::Ordering::Relaxed),
            total: self.total,
            complete: false,
            parallel: true,
        }
    }
    /// The workers end after the pipeline they are making.
    fn cancel(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Fitted programs (`World3D::specialized_shaders`): the general text with the draw's switches
/// built in as constants (`gpu::specialised`), as on Vulkan. Made during play on a worker, one at a
/// time, for a program and pipeline the main pass asked for in `STABLE` frames in a row, from
/// `AFTER` frames on, at most `CAP` programs. A draw takes one only once its exact pipeline is
/// ready; a failed one stays general (logged once).
#[derive(Default)]
struct Fitted {
    programs: HashMap<Id, Shader>,
    frames: u32,
    /// The last frame each was asked for in, for how many frames in a row, and its text.
    seen: HashMap<(Id, Mode, usize), (u32, u32, Key)>,
    job: Option<((Id, Mode, usize), Job)>,
    failed: std::collections::HashSet<(Id, Mode, usize)>,
}
impl Fitted {
    const AFTER: u32 = 60;
    const STABLE: u32 = 30;
    const CAP: usize = 64;
    fn on(&self, w: &World3D) -> bool {
        w.specialized_shaders && self.frames > Self::AFTER
    }
    fn has(&self, (id, mode, samples): (Id, Mode, usize)) -> bool {
        self.programs.get(&id).is_some_and(|p| p.pipes.contains_key(&(mode, samples)))
    }
    fn want(&mut self, what: (Id, Mode, usize), key: Key) {
        let frame = self.frames;
        let e = self.seen.entry(what).or_insert((frame, 0, key));
        if e.0 != frame {
            e.1 = if e.0 + 1 == frame { e.1 + 1 } else { 0 };
            e.0 = frame;
        }
    }
    /// Once a frame, before its draws: takes over what is ready and starts the next one. `busy`:
    /// a warm-up or a prepared state has the shader compiler.
    fn frame(&mut self, d: &Retained<Device>, w: &World3D, busy: bool) {
        self.frames = self.frames.saturating_add(1);
        if let Some((what, mut job)) = self.job.take() {
            if !job.finished() {
                self.job = Some((what, job));
                return;
            }
            let mut result = Err("a Metal shader worker panicked".to_string());
            for worker in std::mem::take(&mut job.workers) {
                let Ok(sent) = worker.join() else { continue };
                let (made, status) = sent.get();
                result = status;
                for m in made {
                    let (id, shader, pipes) = match m {
                        Made::Program(id, shader, pipes) => (id, shader, pipes),
                        Made::Refused(_, _, e) => {
                            result = Err(e);
                            continue;
                        }
                        Made::DepthCopy(_) => continue,
                    };
                    if let Some(shader) = shader {
                        self.programs.entry(id).or_insert(shader);
                    }
                    if let Some(shader) = self.programs.get_mut(&id) {
                        shader.pipes.extend(pipes);
                    }
                }
            }
            match result {
                Ok(()) => log!("Add3D fitted program ready: {} programs (frame {})", self.programs.len(), self.frames),
                Err(e) => {
                    fail!("Add3D fitted program failed, the general one stays: {e}");
                    self.failed.insert(what);
                }
            }
        }
        if busy || !self.on(w) {
            return;
        }
        let last = self.frames - 1;
        let full = self.programs.len() >= Self::CAP;
        let next = self.seen.iter().find(|(what, (frame, row, _))| {
            *frame == last && *row >= Self::STABLE && !self.failed.contains(what) && !self.has(**what) && (!full || self.programs.contains_key(&what.0))
        });
        if let Some((&what, &(_, _, key))) = next {
            let ((_, receive), mode, samples) = what;
            let made = self.programs.get(&what.0).map(|s| (s.vs.clone(), s.fs.clone()));
            match Job::start(d, vec![Task::Program(key, receive, made, vec![(mode, samples)])], 1) {
                Ok(job) => self.job = Some((what, job)),
                Err(e) => {
                    fail!("Add3D fitted program failed, the general one stays: {e}");
                    self.failed.insert(what);
                }
            }
        }
        if self.seen.len() > 512 {
            self.seen.retain(|_, (frame, ..)| *frame + 600 > last);
        }
    }
}

// GL and Vulkan use sampler2D for camera depth. Keep that shader contract with
// a single-channel color attachment and the shared alpha-cutout fragment.
fn depth_key(key: Key) -> Key {
    static FRAGMENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    (key.0, FRAGMENT.get_or_init(|| {
        let mut shader=include_str!("../../world/shadow.frag").replace("void main(", "void cutout(");
        shader.push_str("\nout float cameraDepth;\nvoid main(){cutout(); cameraDepth=gl_FragCoord.z;}\n");
        shader
    }).as_str())
}

struct Probe {
    cube: Texture,
    depth: Texture,
    identity: Rc<()>,
    center: Vec3,
    next: u8,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Pass {
    Shadow,
    /// A near shadow map (`World3D::near_shadows`), by its layer.
    Near(u8),
    Face(u8),
    Mirror,
    Selected,
    /// Ambient occlusion at half size: the depth, the shade, and its blur along rows and columns.
    AmbientDepth,
    Ambient,
    AmbientRows,
    AmbientColumns,
    Main,
    CameraDepth,
    Mask,
    Overlay,
    Motion,
    Fog,
    Bloom,
    /// An HDR frame's bloom, blurred along rows and columns.
    BloomRows,
    BloomColumns,
    Finish,
    /// SMAA's three passes on the finished image: edges, blending weights, the blended image.
    SmaaEdge,
    SmaaWeight,
    SmaaBlend,
    /// The last pass, on the finished and smoothed image (`World3D::sharpen`).
    Sharpen,
}
impl Pass {
    /// The pass whose image this one draws into: a blur's second half goes back to where it began.
    fn image(self) -> Self {
        match self {
            Self::AmbientColumns => Self::Ambient,
            Self::BloomColumns => Self::Bloom,
            own => own,
        }
    }
}

/// The near shadow maps: the layers of one depth texture, and what each shows
/// (`gpu::sun_shadow_key`, `None` = draw it).
struct NearMaps {
    depth: Texture,
    keys: [Option<u64>; 2],
}
impl NearMaps {
    fn new(d: &Device, size: usize, layers: usize) -> Result<Self> {
        // SAFETY: a valid format, a size and a count above zero.
        let desc = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(MTLPixelFormat::Depth32Float, size, size, false) };
        desc.setTextureType(MTLTextureType::Type2DArray);
        unsafe { desc.setArrayLength(layers) };
        desc.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        desc.setStorageMode(MTLStorageMode::Private);
        Ok(Self { depth: alloc(d.newTextureWithDescriptor(&desc))?, keys: [None; 2] })
    }
}

pub(crate) struct Renderer {
    epoch: u32,
    shaders: HashMap<(ProgramId, bool), Shader>,
    meshes: Vec<(Buffer, Buffer)>,
    maps: Vec<Texture>,
    cube: Option<(u64, Texture)>,
    /// The sky cubes on the GPU, by `SkyCube::id`.
    skies: Vec<(u64, Texture)>,
    shadow: Option<Texture>,
    near: Option<NearMaps>,
    /// Meshes whose vertices changed this frame.
    changed: Vec<usize>,
    targets: [Option<Target>; 2],
    post: HashMap<Pass, Texture>,
    selected: Option<Target>,
    camera_depth: Option<Texture>,
    /// The depth buffer `AmbientDepth` draws with.
    ambient_depth: Option<Texture>,
    noise: Option<Texture>,
    /// SMAA's area and search tables (RG / R in RGBA8), made the first time SMAA is on.
    smaa_tables: Option<[Texture; 2]>,
    nearest: Sampler,
    selection: gpu::probe_selection::Selection,
    probe: Option<Probe>,
    objects: gpu::object_motion::History,
    motion_epoch: u64,
    previous: Option<(Mat4, Vec3, f32)>,
    clamp: Sampler,
    compare: Sampler,
    depth: Vec<Retained<ProtocolObject<dyn MTLDepthStencilState>>>,
    /// Copies the main pass's kept depth into the post passes' R32Float depth image, made the first
    /// time a frame keeps it.
    depth_copy: Option<Retained<ProtocolObject<dyn MTLRenderPipelineState>>>,
    /// A warm-up was asked for in an earlier frame: its workers may start.
    warm_asked: bool,
    /// The warm-up's workers; cancelled ones stay until they end, so what they made is kept.
    warming: Option<Job>,
    /// The prepared state (`World3D::prepare_state`) whose shaders are being made, by its number.
    building: Option<(u64, Job)>,
    fitted: Fitted,
    /// Frames drawn since the warm-up, up to `MODEL_AFTER`.
    drawn: u32,
}
/// SkiaModel3D's shaders are made ahead (`make_ahead`) once a world has drawn this many frames: the
/// interface's own shaders of the first frames come first.
const MODEL_AFTER: u32 = 30;
/// A KTX2 texture with the levels its file has.
fn packed_texture(d: &Device, t: &crate::world::Texture, s: &mut Stats) -> Option<Texture> {
    use crate::world::packed::{ASTC, BC7, ETC2, Format, S3TC, device_samples};
    let formats = (ASTC | ETC2) * d.supportsFamily(objc2_metal::MTLGPUFamily::Apple2) as u32 | (BC7 | S3TC) * d.supportsBCTextureCompression() as u32;
    device_samples(formats);
    let (format, count, data) = t.blocks(formats)?;
    let pixels = match format {
        Format::Rgba => MTLPixelFormat::RGBA8Unorm,
        Format::Astc => MTLPixelFormat::ASTC_4x4_LDR,
        Format::Bc7 => MTLPixelFormat::BC7_RGBAUnorm,
        Format::Etc2Rgba => MTLPixelFormat::EAC_RGBA8,
        Format::Etc2Rgb => MTLPixelFormat::ETC2_RGB8,
        Format::Bc1 => MTLPixelFormat::BC1_RGBA,
        Format::Bc3 => MTLPixelFormat::BC3_RGBA,
    };
    // SAFETY: a format the device just named and a size above zero.
    let desc = unsafe { MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(pixels, t.w as usize, t.h as usize, count > 1) };
    unsafe { desc.setMipmapLevelCount(count as usize) };
    desc.setStorageMode(cpu_storage());
    desc.setUsage(MTLTextureUsage::ShaderRead);
    let tex = d.newTextureWithDescriptor(&desc)?;
    for (level, w, h, bytes) in format.levels(t.w, t.h, count, &data) {
        let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width: w as usize, height: h as usize, depth: 1 } };
        // SAFETY: `bytes` holds this level, rows of blocks (or pixels) without gaps.
        unsafe { tex.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region, level as usize, NonNull::new(bytes.as_ptr() as *mut c_void)?, format.rows(w, h).0) };
    }
    s.uploads += data.len();
    Some(tex)
}

/// What `environmentMap` (0) and `environmentNext` (1) read: a sky, or the cube of `environment_hdr`.
fn sky_image<'a>(cube: &'a Option<(u64, Texture)>, skies: &'a [(u64, Texture)], w: &World3D, slot: usize) -> &'a Texture {
    let sky = w.sky_slots().and_then(|s| s[slot]).and_then(|s| skies.iter().find(|t| t.0 == s.id));
    sky.map_or_else(|| &cube.as_ref().unwrap().1, |s| &s.1)
}

impl Renderer {
    fn new(c: &Context) -> Result<Self> {
        let d = c.device();
        let sampler = MTLSamplerDescriptor::new();
        sampler.setMinFilter(MTLSamplerMinMagFilter::Linear);
        sampler.setMagFilter(MTLSamplerMinMagFilter::Linear);
        sampler.setMipFilter(MTLSamplerMipFilter::Linear);
        let clamp = alloc(d.newSamplerStateWithDescriptor(&sampler))?;
        sampler.setMipFilter(MTLSamplerMipFilter::NotMipmapped);
        sampler.setCompareFunction(MTLCompareFunction::LessEqual);
        let compare = alloc(d.newSamplerStateWithDescriptor(&sampler))?;
        let mut depth = Vec::new();
        for i in 0..4 {
            let desc = MTLDepthStencilDescriptor::new();
            desc.setDepthWriteEnabled(i & 1 != 0);
            desc.setDepthCompareFunction(if i & 2 != 0 {
                MTLCompareFunction::LessEqual
            } else {
                MTLCompareFunction::Always
            });
            depth.push(alloc(d.newDepthStencilStateWithDescriptor(&desc))?);
        }
        Ok(Self {
            epoch: c.epoch,
            shaders: HashMap::new(),
            meshes: vec![],
            maps: vec![],
            cube: None,
            skies: Vec::new(),
            shadow: None,
            near: None,
            changed: vec![],
            targets: [None, None],
            post: HashMap::new(),
            selected: None,
            camera_depth: None,
            ambient_depth: None,
            noise: None,
            smaa_tables: None,
            nearest: alloc(d.newSamplerStateWithDescriptor(&MTLSamplerDescriptor::new()))?,
            selection: Default::default(),
            probe: None,
            objects: Default::default(),
            motion_epoch: 0,
            previous: None,
            clamp,
            compare,
            depth,
            depth_copy: None,
            warm_asked: false,
            warming: None,
            building: None,
            fitted: Fitted::default(),
            drawn: 0,
        })
    }
    fn prepare(&mut self, c: &Context, w: &World3D, size: ISize, s: &mut Stats) -> Result<()> {
        let d = c.device();
        self.changed.clear();
        for (i, m) in w.meshes.iter().enumerate() {
            if i == self.meshes.len() || m.dirty.get().is_some() {
                let v = gpu::vertex_streams(&m.vertices);
                let vb = alloc(buffer(d, if v.is_empty() { &[0; 4] } else { &v }))?;
                s.uploads += v.len();
                if i == self.meshes.len() {
                    let short = gpu::short_indices(m.vertices.len(), &m.indices);
                    let ix = short.as_deref().map_or_else(|| bytes(&m.indices), |s| bytes(s));
                    self.meshes.push((
                        vb,
                        alloc(buffer(d, if ix.is_empty() { &[0; 4] } else { ix }))?,
                    ));
                    s.uploads += ix.len();
                } else {
                    self.meshes[i].0 = vb;
                }
                m.dirty.set(None);
                self.changed.push(i);
            }
        }
        for (i, t) in w.textures.iter().enumerate() {
            if i == self.maps.len() || t.dirty.get().is_some() {
                t.reformed.take();
                if t.packed.is_some() {
                    let tex = alloc(packed_texture(d, t, s))?;
                    if i == self.maps.len() {
                        self.maps.push(tex)
                    } else {
                        self.maps[i] = tex
                    }
                    t.dirty.set(None);
                    continue;
                }
                let tex = alloc(upload_rgba(
                    d,
                    t.coverage.is_none().then_some(&*c.queue),
                    &t.rgba,
                    t.w as usize,
                    t.h as usize,
                ))?;
                // Cutouts use the same alpha-preserving mip chain as Vulkan.
                // No GPU mip generation is scheduled for these textures.
                t.coverage_levels(|level, width, height, rgba| {
                    let region = MTLRegion {
                        origin: MTLOrigin { x: 0, y: 0, z: 0 },
                        size: MTLSize {
                            width: width as usize,
                            height: height as usize,
                            depth: 1,
                        },
                    };
                    // SAFETY: the shared mip builder supplies a full RGBA8 level.
                    unsafe {
                        tex.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                            region,
                            level as usize,
                            NonNull::new(rgba.as_ptr() as *mut c_void).unwrap(),
                            width as usize * 4,
                        );
                    }
                    s.uploads += rgba.len();
                });
                if i == self.maps.len() {
                    self.maps.push(tex)
                } else {
                    self.maps[i] = tex
                }
                s.uploads += t.rgba.len();
                t.dirty.set(None);
            }
        }
        if self.cube.as_ref().map(|x| x.0) != Some(w.cube_version) {
            let side = w.cube.as_ref().map_or(1, |x| x.0 as usize);
            // SAFETY: environment() validates six square RGBA faces. Always
            // supply a cube, even when the shader branches around its lookup.
            let desc = unsafe {
                MTLTextureDescriptor::textureCubeDescriptorWithPixelFormat_size_mipmapped(
                    MTLPixelFormat::RGBA8Unorm,
                    side,
                    true,
                )
            };
            desc.setStorageMode(cpu_storage());
            desc.setUsage(MTLTextureUsage::ShaderRead);
            let tex = alloc(d.newTextureWithDescriptor(&desc))?;
            for face in 0..6 {
                let data = w
                    .cube
                    .as_ref()
                    .map_or(&[255u8; 4][..], |(_, faces)| faces[face].as_slice());
                let r = MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size: MTLSize {
                        width: side,
                        height: side,
                        depth: 1,
                    },
                };
                if data.len() != side * side * 4 {
                    return Err("invalid environment face".into());
                }
                unsafe {
                    tex.replaceRegion_mipmapLevel_slice_withBytes_bytesPerRow_bytesPerImage(
                        r,
                        0,
                        face,
                        NonNull::new(data.as_ptr() as *mut c_void).unwrap(),
                        side * 4,
                        side * side * 4,
                    )
                };
            }
            if side > 1 {
                let cmd = alloc(c.queue.commandBuffer())?;
                let blit = alloc(cmd.blitCommandEncoder())?;
                blit.generateMipmapsForTexture(&tex);
                blit.endEncoding();
                cmd.commit();
            }
            self.cube = Some((w.cube_version, tex));
        }
        let shown: Vec<_> = w.sky_slots().into_iter().flatten().flatten().collect();
        self.skies.retain(|(id, _)| shown.iter().any(|s| s.id == *id));
        for sky in shown {
            if self.skies.iter().any(|t| t.0 == sky.id) {
                continue;
            }
            // SAFETY: a cube of `side` with the levels made for it, six square faces each.
            let desc = unsafe {
                MTLTextureDescriptor::textureCubeDescriptorWithPixelFormat_size_mipmapped(MTLPixelFormat::RGBA16Float, sky.levels[0].0 as usize, true)
            };
            unsafe { desc.setMipmapLevelCount(sky.levels.len()) };
            desc.setStorageMode(cpu_storage());
            desc.setUsage(MTLTextureUsage::ShaderRead);
            let tex = alloc(d.newTextureWithDescriptor(&desc))?;
            for (level, (side, _, px)) in sky.levels.iter().enumerate() {
                let side = *side as usize;
                let region = MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width: side, height: side, depth: 1 } };
                for (face, data) in px.chunks_exact(side * side * 4).enumerate() {
                    unsafe {
                        tex.replaceRegion_mipmapLevel_slice_withBytes_bytesPerRow_bytesPerImage(
                            region,
                            level,
                            face,
                            NonNull::new(data.as_ptr() as *mut c_void).unwrap(),
                            side * 8,
                            side * side * 8,
                        )
                    };
                }
            }
            self.skies.push((sky.id, tex));
        }
        let n = w.shadow.map_or(1, |sh| sh.resolution.max(1));
        if self.shadow.as_ref().is_none_or(|t| t.width() != n as usize) {
            self.shadow = Some(alloc(render_texture(
                d,
                MTLPixelFormat::Depth32Float,
                ISize::new(n, n),
                1,
                true,
            ))?);
        }
        let format = if w.active_hdr() { MTLPixelFormat::RGBA16Float } else { MTLPixelFormat::RGBA8Unorm };
        alloc(c.target_of(&mut self.targets[0], size, world_samples(c, w), false, format))?;
        if w.active_mirror().is_some() {
            alloc(c.target(
                &mut self.targets[1],
                {
                    let d = w.mirror_divisor.max(1) as i32;
                    ISize::new((size.width / d).max(1), (size.height / d).max(1))
                },
                1,
                false,
            ))?;
        } else if w.mirror_y.is_none() {
            self.targets[1] = None;
        }
        Ok(())
    }
    /// A frame; when Metal refuses an effect's shader, drawn again without that effect.
    fn frame(&mut self, c: &Context, w: &World3D, size: ISize, aspect: f32, s: &mut Stats) -> Result<Texture> {
        let fresh = *s;
        loop {
            let refused = w.refused.features();
            let result = self.frame_once(c, w, size, aspect, s);
            if result.is_ok() || w.refused.features() == refused {
                return result;
            }
            *s = fresh;
            // The commands that drew the near maps were never sent.
            if let Some(near) = &mut self.near {
                near.keys = [None; 2];
            }
        }
    }
    fn frame_once(
        &mut self,
        c: &Context,
        w: &World3D,
        size: ISize,
        aspect: f32,
        s: &mut Stats,
    ) -> Result<Texture> {
        self.prepare(c, w, size, s)?;
        self.fitted.frame(&c.device, w, self.warming.is_some() || self.building.is_some() || super::making());
        if self.motion_epoch != w.motion_epoch {
            self.motion_epoch = w.motion_epoch;
            self.previous = None;
        }
        let vp = w.render_camera().view_projection(aspect);
        let light = w.shadow.map(|sh| sh.matrix(w.sun_direction.normalize()));
        let probe = w.active_probe().map(|p| (&mut self.selection, p));
        let (draws, casters, sea) = gpu::collect_scene(w, vp, light, s, probe);
        // Every skin's joints, once per frame; a skinned draw binds its window of them.
        let joints = match &w.palette.borrow().rows[..] {
            [] => None,
            rows => {
                s.uploads += rows.len() * 16;
                Some(alloc(buffer(c.device(), bytes(rows)))?)
            }
        };
        let plane = w.active_mirror();
        let fog = w.volume_settings();
        let fog_size = fog.map(|f| {
            let d = f.divisor as i32;
            ISize::new((size.width + d - 1) / d, (size.height + d - 1) / d)
        });
        let hdr = w.active_hdr();
        let fx = w.finishing();
        let finish = fx.is_some() || fog.is_some();
        // Motion also replaces packed depth in alpha with 1. Only skip the
        // stationary-camera copy when Finish consumes RGB and writes opaque alpha.
        // Object blur runs independently in Overlay, even with a fixed camera.
        let camera_moved = self.previous.is_some_and(|(last, _, _)| last != vp);
        let post = w.camera.ortho_height.is_none()
            && w.blurs_camera()
            && (w.heat_haze.iter().any(Option::is_some)
                || (w.shutter > 0. && (camera_moved || !finish)));
        let fx = fx.unwrap_or_default();
        let ssr = gpu::ssr::active(w, &draws);
        let selected = gpu::ssr::selected_plane(w, &draws, ssr.is_some()).and_then(|plane| {
            let matrix = gpu::mirror_projection(vp, plane.y);
            let (objects, mask) = gpu::ssr::subjects(w, plane, vp, matrix);
            let dims = ISize::new(
                (size.width / plane.divisor).max(1),
                (size.height / plane.divisor).max(1),
            );
            (!objects.is_empty() || !mask.is_empty())
                .then_some((plane.y, matrix, objects, mask, dims))
        });

        self.objects
            .update(w, &draws, vp, &mut self.previous, (size.width, size.height));
        let overlay = ssr.is_some() || self.objects.enabled();
        // Blended materials with depth_fade read the opaque camera depth, drawn before Main then.
        let fade = draws.iter().any(|d| {
            let m = &w.materials[d.mat.0];
            m.depth_fade > 0. && m.blend != Blend::Opaque
        });
        let need_depth = overlay || fog.is_some() || fx.blur_pixels > 0. || fade;
        // SMAA's depth predication reads the main pass's depth where it is kept at one sample.
        let smaa_depth = w.smaa_on(world_samples(c, w) as u32) && world_samples(c, w) == 1;
        let d = c.device();
        if let Some(p) = &selected {
            alloc(c.target(&mut self.selected, p.4, world_samples(c, w), false))?;
        } else {
            self.selected = None;
        }
        self.fixed_images(c, w)?;
        let mut target = |pass, dim: ISize, format: MTLPixelFormat| -> Result<()> {
            if self.post.get(&pass).is_none_or(|t| {
                t.pixelFormat() != format || t.width() != dim.width as usize || t.height() != dim.height as usize
            }) {
                self.post
                    .insert(pass, alloc(render_texture(d, format, dim, 1, true))?);
            }
            Ok(())
        };
        use self::Pass::*;
        if need_depth || smaa_depth {
            target(CameraDepth, size, MTLPixelFormat::R32Float)?;
            if self.camera_depth.as_ref().is_none_or(|t| {
                t.width() != size.width as usize || t.height() != size.height as usize
            }) {
                self.camera_depth = Some(alloc(render_texture(
                    d,
                    MTLPixelFormat::Depth32Float,
                    size,
                    1,
                    true,
                ))?);
            }
        }
        let occlusion = w.active_ambient();
        let half = ISize::new((size.width + 1) / 2, (size.height + 1) / 2);
        if occlusion.is_some() {
            target(AmbientDepth, half, MTLPixelFormat::R32Float)?;
            target(Ambient, half, MTLPixelFormat::RGBA8Unorm)?;
            target(AmbientRows, half, MTLPixelFormat::RGBA8Unorm)?;
            if self.ambient_depth.as_ref().is_none_or(|t| t.width() != half.width as usize || t.height() != half.height as usize) {
                self.ambient_depth = Some(alloc(render_texture(d, MTLPixelFormat::Depth32Float, half, 1, false))?);
            }
        }
        // Sky domes and overlays that leave no depth in the frame leave none here.
        let solid: Vec<gpu::Draw> = draws.iter().filter(|d| {
            let m = &w.materials[d.mat.0];
            occlusion.is_some() && d.opacity == 255 && m.blend == Blend::Opaque && m.depth_test && m.depth_write
        }).copied().collect();
        let mut passes = vec![Shadow];
        // The near maps whose casters, sun or place changed.
        let mut near_casters: [Vec<gpu::Draw>; 2] = [vec![], vec![]];
        let near = match (w.active_near_shadows(), light, w.shadow) {
            (Some(spans), Some(light), Some(map)) => {
                let (side, layers) = (map.resolution.max(1) as usize, 1 + (spans[1] > 0.) as usize);
                if self.near.as_ref().is_none_or(|n| n.depth.width() != side || n.depth.arrayLength() != layers) {
                    self.near = Some(NearMaps::new(d, side, layers)?);
                }
                let maps = self.near.as_mut().unwrap();
                let places = near_shadows::places(w, vp, light);
                for (i, place) in places.into_iter().enumerate() {
                    let Some(place) = place else { continue };
                    let mine: Vec<_> = casters.iter().filter(|d| d.near & 1 << i != 0).copied().collect();
                    let key = gpu::sun_shadow_key(w, near_shadows::matrix(light, place), &mine, |m| self.changed.contains(&m));
                    if key.is_none() || key != maps.keys[i] {
                        maps.keys[i] = key;
                        near_casters[i] = mine;
                        passes.push(Near(i as u8));
                    }
                }
                Some(places.map(|p| p.unwrap_or(near_shadows::NOWHERE)))
            }
            _ => {
                self.near = None;
                None
            }
        };
        let cmd = alloc(c.queue.commandBuffer())?;
        let capture = w
            .active_probe()
            .filter(|_| !self.selection.objects.is_empty());
        if let Some(p) = capture {
            let n = p.size as usize;
            if self.probe.as_ref().is_none_or(|cap| {
                cap.cube.width() != n
                    || !Rc::ptr_eq(&cap.identity, &p.identity)
                    || cap.center.distance_squared(p.center) > (p.radius * 0.5).powi(2)
            }) {
                let desc = unsafe {
                    MTLTextureDescriptor::textureCubeDescriptorWithPixelFormat_size_mipmapped(
                        MTLPixelFormat::RGBA8Unorm,
                        n,
                        true,
                    )
                };
                desc.setStorageMode(MTLStorageMode::Private);
                desc.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
                let cube = alloc(d.newTextureWithDescriptor(&desc))?;
                // Uncaptured faces must be transparent until their budget comes due.
                for i in p.budget..6 {
                    let desc = MTLRenderPassDescriptor::renderPassDescriptor();
                    let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
                    color.setTexture(Some(&cube));
                    color.setSlice(i as usize);
                    color.setLoadAction(MTLLoadAction::Clear);
                    color.setClearColor(MTLClearColor {
                        red: 0.,
                        green: 0.,
                        blue: 0.,
                        alpha: 0.,
                    });
                    color.setStoreAction(MTLStoreAction::Store);
                    alloc(cmd.renderCommandEncoderWithDescriptor(&desc))?.endEncoding();
                }
                self.probe = Some(Probe {
                    cube,
                    depth: alloc(render_texture(
                        d,
                        MTLPixelFormat::Depth32Float,
                        ISize::new(p.size, p.size),
                        1,
                        false,
                    ))?,
                    identity: p.identity.clone(),
                    center: p.center,
                    next: 0,
                });
            }
            let first = self.probe.as_ref().unwrap().next;
            passes.extend((0..p.budget).map(|i| Face((first + i) % 6)));
        } else {
            self.probe = None;
        }
        if plane.is_some() {
            passes.push(Mirror);
        }
        if selected.is_some() {
            passes.push(Selected);
        }
        if occlusion.is_some() {
            passes.extend([AmbientDepth, Ambient, AmbientRows, AmbientColumns]);
        }
        if fade {
            passes.push(CameraDepth);
        }
        passes.push(Main);
        // Without MSAA the main pass keeps its depth for the post passes (as Vulkan): one draw of
        // the scene instead of two. With MSAA its depth is multisampled, so it is drawn again.
        let keep_depth = (need_depth || smaa_depth) && world_samples(c, w) == 1 && !fade;
        if need_depth && !keep_depth && !fade {
            passes.push(CameraDepth);
        }
        if keep_depth && self.depth_copy.is_none() {
            self.depth_copy = Some(depth_copy(d)?);
        }
        let mut add = |id, dim| -> Result<()> {
            let light = hdr && matches!(id, Mask | Overlay | Motion | Bloom | BloomRows);
            target(id, dim, if light { MTLPixelFormat::RGBA16Float } else { MTLPixelFormat::RGBA8Unorm })?;
            passes.push(id);
            Ok(())
        };
        if selected.is_some() {
            add(Mask, size)?;
        }
        if overlay {
            add(Overlay, size)?;
        }
        if post {
            add(Motion, size)?;
        }
        if let Some(dim) = fog_size {
            add(Fog, dim)?;
        }
        let quarter = ISize::new((size.width + 3) / 4, (size.height + 3) / 4);
        if fx.bloom > 0. {
            add(Bloom, quarter)?;
        }
        let spread = fx.bloom > 0. && hdr;
        if spread {
            add(BloomRows, quarter)?;
        }
        if finish {
            add(Finish, size)?;
        }
        // SMAA on the finished image (as GL).
        let smaa = w.smaa_on(world_samples(c, w) as u32);
        if smaa {
            for pass in [SmaaEdge, SmaaWeight, SmaaBlend] {
                add(pass, size)?;
            }
        }
        // Sharpening is the last pass, on what SMAA made (as GL).
        let sharpen = w.sharpening().is_some();
        if sharpen {
            add(Sharpen, size)?;
        }
        if spread {
            // Back into the image it started from.
            let at = passes.iter().position(|p| *p == BloomRows).unwrap();
            passes.insert(at + 1, BloomColumns);
        }
        let scene = self.targets[0].as_ref().unwrap();
        let mirror = self.targets[1].as_ref().filter(|_| plane.is_some());
        let shadow = self.shadow.as_ref().unwrap();
        let input = if overlay {
            &self.post[&Overlay]
        } else {
            &scene.color
        };
        let output = if post { &self.post[&Motion] } else { input };
        let finished = if finish { &self.post[&Finish] } else { output };
        let smoothed = if smaa { &self.post[&SmaaBlend] } else { finished };
        for pass in passes {
            let camera = if let Face(i) = pass {
                Some(capture.unwrap().camera(i))
            } else {
                None
            };
            let camera_depth = matches!(pass, CameraDepth | AmbientDepth);
            let sun_depth = matches!(pass, Shadow | Near(_));
            let is_shadow = sun_depth || camera_depth;
            let reflected = matches!(pass, Mirror | Selected);
            let fullscreen = matches!(pass, Motion | Fog | Bloom | BloomRows | BloomColumns | Finish | Overlay | Mask | Ambient | AmbientRows | AmbientColumns | SmaaEdge | SmaaWeight | SmaaBlend | Sharpen);
            if pass == Shadow && light.is_none() {
                continue;
            }
            let desc = MTLRenderPassDescriptor::renderPassDescriptor();
            let depth = desc.depthAttachment();
            let mut samples = 1;
            if !fullscreen {
                depth.setLoadAction(MTLLoadAction::Clear);
                depth.setClearDepth(1.);
                depth.setStoreAction(if sun_depth {
                    MTLStoreAction::Store
                } else {
                    MTLStoreAction::DontCare
                });
            }
            if pass == Shadow {
                depth.setTexture(Some(shadow));
            } else if let Near(i) = pass {
                depth.setTexture(self.near.as_ref().map(|n| &*n.depth));
                depth.setSlice(i as usize);
            } else {
                let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
                let clear = w.clear_color();
                color.setClearColor(MTLClearColor {
                    red: clear.x as f64,
                    green: clear.y as f64,
                    blue: clear.z as f64,
                    alpha: 1.,
                });
                color.setLoadAction(MTLLoadAction::Clear);
                color.setStoreAction(MTLStoreAction::Store);
                if fullscreen || camera_depth {
                    color.setTexture(Some(&self.post[&pass.image()]));
                    if camera_depth {
                        depth.setTexture(if pass == CameraDepth { self.camera_depth.as_deref() } else { self.ambient_depth.as_deref() });
                        color.setClearColor(MTLClearColor {
                            red: 1.,
                            green: 1.,
                            blue: 1.,
                            alpha: 1.,
                        });
                    }
                } else if let Face(i) = pass {
                    let cap = self.probe.as_ref().unwrap();
                    color.setTexture(Some(&cap.cube));
                    color.setSlice(i as usize);
                    color.setClearColor(MTLClearColor {
                        red: 0.,
                        green: 0.,
                        blue: 0.,
                        alpha: 0.,
                    });
                    depth.setTexture(Some(&cap.depth));
                } else {
                    let t = match pass {
                        Selected => self.selected.as_ref().unwrap(),
                        Mirror => mirror.unwrap(),
                        _ => scene,
                    };
                    if matches!(pass, Selected | Mirror) {
                        // Mirror images are layers: what they do not cover stays transparent (as GL).
                        color.setClearColor(MTLClearColor { red: 0., green: 0., blue: 0., alpha: 0. });
                    }
                    if let Some((ms, dep)) = &t.msaa {
                        samples = ms.sampleCount();
                        color.setTexture(Some(ms));
                        color.setResolveTexture(Some(&t.color));
                        color.setStoreAction(MTLStoreAction::MultisampleResolve);
                        depth.setTexture(Some(dep));
                    } else if pass == Main && keep_depth {
                        color.setTexture(Some(&t.color));
                        depth.setTexture(self.camera_depth.as_deref());
                        depth.setStoreAction(MTLStoreAction::Store);
                    } else {
                        color.setTexture(Some(&t.color));
                        depth.setTexture(Some(&t.depth));
                    }
                }
            }
            if hdr && matches!(pass, Main | Mask | Overlay | Motion | Bloom | BloomRows | BloomColumns) {
                samples |= FLOAT;
            }
            let enc = alloc(cmd.renderCommandEncoderWithDescriptor(&desc))?;
            enc.setFrontFacingWinding(if reflected {
                MTLWinding::CounterClockwise
            } else {
                MTLWinding::Clockwise
            });
            // Point lights differ per draw (`Batch::lights`), so they are part of the binding.
            let lights = std::cell::Cell::new(0u16);
            let skin = std::cell::Cell::new(0u32);
            let mut last_binding = None;
            let mut window = 0;
            // The fitted text of each material's program, looked up once a pass.
            let mut fitted_text = HashMap::new();
            let mut count = 0;
            let mut encode = |key: Key,
                              values: &[(&str, Uniform)],
                              batch: Option<&gpu::Batch>,
                              stats: &mut Stats|
             -> Result<()> {
                let m = batch.map(|b| &w.materials[b.mat.0]);
                let key = gpu::skinned(key, batch.is_some_and(|b| b.skin > 0));
                let key = if camera_depth { depth_key(key) } else { key };
                let receive = pass == Main
                    && capture.is_some()
                    && m.is_some_and(|m| {
                        m.probe_strength > 0.
                            && m.shading == crate::world::Shading::MetallicRoughness
                    });
                let mode = if camera_depth {
                    Mode::CameraDepth
                } else if pass == Mask && m.is_some() {
                    Mode::Mask
                } else if pass == Overlay && m.is_some() {
                    if key.1 == gpu::ssr::KEY.1 {
                        Mode::Ssr
                    } else {
                        Mode::Object
                    }
                } else if fullscreen {
                    Mode::Post
                } else if is_shadow {
                    Mode::Shadow
                } else if batch.unwrap().opacity < 255 {
                    Mode::Fade
                } else {
                    Mode::from(m.unwrap().blend)
                };
                // The fitted program once its pipeline is ready, else the general one.
                let mut key = key;
                let mut fitted = false;
                if pass == Main
                    && self.fitted.on(w)
                    && let Some(b) = batch
                    && let Some(fs) = *fitted_text
                        .entry((b.mat.0, key.1.as_ptr() as usize, key.1.len()))
                        .or_insert_with(|| gpu::specialised(key.1, values))
                {
                    let own = (key.0, fs);
                    let what = ((ProgramId::from(own), receive), mode, samples);
                    fitted = self.fitted.has(what);
                    if fitted {
                        key = own;
                    } else {
                        self.fitted.want(what, own);
                    }
                }
                let shaders = if fitted { &mut self.fitted.programs } else { &mut self.shaders };
                let shader = match shaders.entry((key.into(), receive)) {
                    // Refused: an object is left out, an effect goes off (`refused.rs`).
                    std::collections::hash_map::Entry::Vacant(_) if w.refused.has(key, receive) => {
                        return w.refused.add(key, receive, "refused before");
                    }
                    std::collections::hash_map::Entry::Vacant(e) => match Shader::new(c.device(), key, receive) {
                        Ok(shader) => e.insert(shader),
                        Err(reason) => return w.refused.add(key, receive, &reason),
                    },
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                };
                match shader.pipeline(c.device(), mode, samples) {
                    Ok(pipe) => enc.setRenderPipelineState(pipe),
                    Err(reason) => return w.refused.add(key, receive, &reason),
                }
                // Mesh and distance fade changes leave per-material uniforms intact.
                let binding = (ProgramId::from(key), batch.map(|b| (b.mat.0, b.lights)));
                if fullscreen || last_binding != Some(binding) {
                    last_binding = Some(binding);
                    let mut extra = Vec::new();
                    let fading = fade
                        && pass == Main
                        && m.is_some_and(|m| m.depth_fade > 0. && m.blend != Blend::Opaque);
                    if fading {
                        let rc = w.render_camera();
                        extra.push(("depthFade", Uniform::Float(m.unwrap().depth_fade)));
                        extra.push((
                            "depthCamera",
                            Uniform::Vec3(glam::Vec3::new(rc.near, rc.far, rc.ortho_height.is_some() as u8 as f32)),
                        ));
                    }
                    if receive {
                        let p = capture.unwrap();
                        extra.push(("probeBounds", Uniform::Vec4(p.center.extend(p.radius))));
                        extra.push((
                            "probeParams",
                            Uniform::Vec2([m.unwrap().probe_strength, (p.size as f32).log2()]),
                        ));
                    }
                    if let Some(cam) = camera {
                        extra.push(("eye", Uniform::Vec3(cam.eye)));
                        extra.push((
                            "cameraRight",
                            Uniform::Vec3((cam.target - cam.eye).cross(cam.up).normalize()),
                        ));
                        extra.push(("cameraUp", Uniform::Vec3(cam.up)));
                        extra.push(("hasPlanar", Uniform::Int(0)));
                        if let Some(m) = m { extra.extend(w.material_look(m.blend, true)) }
                        extra.push(("scenery", Uniform::Int(0)));
                    }
                    if let Some([a, b]) = near.filter(|_| !is_shadow && !fullscreen) {
                        extra.push(("nearShadowA", Uniform::Vec3(a)));
                        extra.push(("nearShadowB", Uniform::Vec3(b)));
                    }
                    // Only the main pass reads the shade; uniforms start at 0, which is off.
                    if let Some(a) = occlusion.filter(|_| pass == Main) {
                        extra.push(("ambientCamera", Uniform::Vec4(gpu::ambient::camera(w).extend(a.radius * 0.5))));
                        extra.push(("ambientScale", Uniform::Vec2([half.width as f32 / size.width as f32, half.height as f32 / size.height as f32])));
                    }
                    let values = if extra.is_empty() {
                        values
                    } else {
                        // After the shared values: a pass's own ones win.
                        extra.splice(0..0, values.iter().cloned());
                        &extra[..]
                    };
                    shader.uniforms(c.device(), &enc, values)?;
                    for t in &shader.code.textures {
                        let (tex, sampler) = match t.name.as_str() {
                            "environmentMap" => (sky_image(&self.cube, &self.skies, w, 0), &self.clamp),
                            "environmentNext" => (sky_image(&self.cube, &self.skies, w, 1), &self.clamp),
                            "shadowMap" if !is_shadow => (shadow, &self.compare),
                            "nearShadowMap" if near.is_some() => (&self.near.as_ref().unwrap().depth, &self.compare),
                            "ambientMap" => (self.post.get(&Ambient).unwrap_or(&c.blank), &self.nearest),
                            "u_depth" => (&self.post[&AmbientDepth], &self.nearest),
                            "u_ao" => (&self.post[if pass == AmbientRows { &Ambient } else { &AmbientRows }], &self.nearest),
                            "planarMap" if !reflected => {
                                (mirror.map_or(&c.blank, |v| &v.color), &self.clamp)
                            }
                            "dynamicCube" => (&self.probe.as_ref().unwrap().cube, &self.clamp),
                            "opaqueDepthMap" if fading => (
                                self.post.get(&CameraDepth).unwrap_or(&c.blank),
                                &self.nearest,
                            ),
                            "sourceImage" if pass == Motion => (input, &self.clamp),
                            "sourceImage" if fullscreen => (&scene.color, &self.clamp),
                            "sceneColor" if pass == Overlay => (
                                if selected.is_some() {
                                    &self.post[&Mask]
                                } else {
                                    &scene.color
                                },
                                &self.clamp,
                            ),
                            "selectedMirror" if pass == Overlay => (
                                self.selected.as_ref().map_or(&c.blank, |t| &t.color),
                                &self.clamp,
                            ),
                            "sceneDepth" | "opaqueDepth" | "imageDepth" if fullscreen => (
                                self.post.get(&CameraDepth).unwrap_or(&c.blank),
                                &self.nearest,
                            ),
                            "lookTable" => (w.look_table().map_or(&c.blank, |t| &self.maps[t.0]), &self.clamp),
                            "noiseField" if pass == Fog => {
                                (self.noise.as_ref().unwrap(), &c.sampler)
                            }
                            "imageColor" if fullscreen => (output, &self.clamp),
                            "volumeMap" if fog.is_some() && matches!(pass, Bloom | Finish) => {
                                (&self.post[&Fog], &self.clamp)
                            }
                            "imageBloom" if pass == BloomRows => (&self.post[&Bloom], &self.clamp),
                            "imageBloom" if pass == BloomColumns => (&self.post[&BloomRows], &self.clamp),
                            "imageBloom" if pass == Finish && fx.bloom > 0. => {
                                (&self.post[&Bloom], &self.clamp)
                            }
                            // SMAA: the finished image, then the edges, then the weights.
                            "sourceTex" if matches!(pass, SmaaEdge | SmaaBlend) => (finished, &self.clamp),
                            "sourceTex" if pass == Sharpen => (smoothed, &self.clamp),
                            "sourceTex" if pass == SmaaWeight => (&self.post[&SmaaEdge], &self.clamp),
                            // Predicated edges: the main pass's kept depth (R32Float copy).
                            "tableA" if pass == SmaaEdge => (self.post.get(&CameraDepth).unwrap_or(&c.blank), &self.nearest),
                            "tableA" if pass == SmaaWeight => (&self.smaa_tables.as_ref().unwrap()[0], &self.clamp),
                            "tableA" if pass == SmaaBlend => (&self.post[&SmaaWeight], &self.clamp),
                            "tableB" if pass == SmaaWeight => (&self.smaa_tables.as_ref().unwrap()[1], &self.clamp),
                            name => match m.and_then(|mat| mat.textures.get(name)) {
                                Some(id) => (
                                    &self.maps[id.0],
                                    if w.textures[id.0].repeat {
                                        &c.sampler
                                    } else {
                                        &self.clamp
                                    },
                                ),
                                None => (&c.blank, &self.clamp),
                            },
                        };
                        let slot = (t.binding / 2) as usize;
                        // SAFETY: slots are the reflected texture/sampler pairs of this pipeline.
                        unsafe {
                            enc.setVertexTexture_atIndex(Some(tex), slot);
                            enc.setFragmentTexture_atIndex(Some(tex), slot);
                            enc.setVertexSamplerState_atIndex(Some(sampler), slot);
                            enc.setFragmentSamplerState_atIndex(Some(sampler), slot);
                        }
                    }
                }
                let Some(b) = batch else {
                    // Fullscreen triangle uses only vertex_id.
                    unsafe {
                        enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3)
                    };
                    return Ok(());
                };
                let mat = m.unwrap();
                let range = &w.meshes[b.mesh.0].range;
                if range.is_empty() {
                    return Ok(());
                }
                let write = is_shadow || (b.opacity == 255 && mat.depth_write);
                let test = is_shadow || mat.depth_test;
                if !fullscreen {
                    enc.setDepthStencilState(Some(&self.depth[2 * test as usize + write as usize]));
                }
                count += 1;
                enc.setCullMode(if mat.double_sided {
                    MTLCullMode::None
                } else {
                    MTLCullMode::Back
                });
                let (slope, bias) = if is_shadow || fullscreen {
                    (0., 0.)
                } else {
                    mat.polygon_offset.unwrap_or_default()
                };
                enc.setDepthBias_slopeScale_clamp(bias, slope, 0.);
                if mode == Mode::Fade {
                    enc.setBlendColorRed_green_blue_alpha(0., 0., 0., b.opacity as f32 / 255.);
                }
                if b.skin > 0 && window != b.skin {
                    window = b.skin;
                    let at = (window as usize - 1) * crate::world::skin::WINDOW * 16;
                    // SAFETY: the buffer holds whole windows, `Draw::skin` counts them.
                    unsafe { enc.setVertexBuffer_offset_atIndex(joints.as_deref(), at, MSL_BUFFERS[vk_glsl::JOINTS] as usize) };
                }
                let (vb, ib) = &self.meshes[b.mesh.0];
                let data = bytes(b.instances);
                stats.uploads += data.len();
                // SAFETY: the vertex layout matches Vertex and the six instance
                // vectors. Geometry::set_draw_range bounds the index span.
                unsafe {
                    let count = w.meshes[b.mesh.0].vertices.len();
                    for (slot, offset) in [0, 2, 3].into_iter().zip(gpu::stream_offsets(count)) {
                        enc.setVertexBuffer_offset_atIndex(Some(vb), offset, slot);
                    }
                    // Metal copies up to 4 KiB of inline vertex data immediately.
                    // Avoid creating a separate MTLBuffer for each small draw.
                    if data.len() <= 4096 {
                        let ptr = NonNull::new(data.as_ptr() as *mut c_void).unwrap();
                        enc.setVertexBytes_length_atIndex(ptr, data.len(), 1);
                    } else {
                        let instances = alloc(buffer(c.device(), data))?;
                        enc.setVertexBuffer_offset_atIndex(Some(&instances), 0, 1);
                    }
                    let (kind, size) = if count <= u16::MAX as usize { (MTLIndexType::UInt16, 2) } else { (MTLIndexType::UInt32, 4) };
                    enc.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset_instanceCount(MTLPrimitiveType::Triangle,range.len(),kind,ib,range.start*size,b.instances.len());
                }
                Ok(())
            };
            let result = (|| -> Result<()> {
                let mut stats = Stats::default();
                let mut emit = |key: Key,
                                values: &[(&str, Uniform)],
                                mat: Option<usize>,
                                mesh: usize,
                                opacity: u8,
                                instances: &[[f32; 24]]| {
                    let batch = mat.map(|i| gpu::Batch {
                        key,
                        values,
                        mesh: crate::world::MeshId(mesh),
                        mat: crate::world::MaterialId(i),
                        opacity,
                        lights: lights.get(),
                        skin: skin.get(),
                        instances,
                    });
                    encode(key, values, batch.as_ref(), &mut stats)
                };
                if pass == Mask {
                    // Mark selected foreground pixels in scratch alpha only.
                    emit(
                        gpu::MOTION,
                        &[("params", Uniform::Vec4(Vec4::W * 2.))],
                        None,
                        0,
                        255,
                        &[],
                    )?;
                    let mut instances = Vec::new();
                    for group in selected
                        .as_ref()
                        .unwrap()
                        .3
                        .chunk_by(gpu::Draw::joins)
                    {
                        skin.set(group[0].skin);
                        instances.clear();
                        instances.extend(group.iter().map(|d| d.instance));
                        emit(
                            gpu::ssr::DEPTH_MASK,
                            &[("vp", Uniform::Matrix(vp))],
                            Some(group[0].mat.0),
                            group[0].mesh.0,
                            255,
                            &instances,
                        )?;
                        s.planar_batches += 1;
                    }
                    s.batches += 1;
                } else if pass == Overlay {
                    // Copy resolved main color including motion depth in alpha. All
                    // receiver draws sample the original, never this attachment.
                    emit(
                        gpu::MOTION,
                        &[("params", Uniform::Vec4(Vec4::W))],
                        None,
                        0,
                        255,
                        &[],
                    )?;
                    s.batches += 1;
                    if let Some(opts) = ssr {
                        let mut instances = Vec::new();
                        for group in draws.chunk_by(gpu::Draw::joins) {
                            let first = &group[0];
                            skin.set(first.skin);
                            let m = &w.materials[first.mat.0];
                            if !gpu::ssr::receiver(m) {
                                continue;
                            }
                            instances.clear();
                            instances.extend(
                                group
                                    .iter()
                                    .filter(|d| d.opacity == 255)
                                    .map(|d| d.instance),
                            );
                            if instances.is_empty() {
                                continue;
                            }
                            let bump = gpu::ssr::surface_normal(m).map_or(Vec3::ZERO, |(_, v)| v);
                            let wet = if m.textures.contains_key("wearMap") {
                                w.active_wetness(m)
                            } else {
                                Vec4::ZERO
                            };
                            let args = [
                                ("vp", Uniform::Matrix(vp)),
                                ("eye", Uniform::Vec3(w.camera.eye)),
                                ("matchDepth", Uniform::Int(1)),
                                ("instanceUV", Uniform::Int(m.instance_uv as i32)),
                                (
                                    "useSelected",
                                    Uniform::Int((selected.is_some() && m.planar_receiver) as i32),
                                ),
                                ("steps", Uniform::Int(opts.steps as i32)),
                                (
                                    "trace",
                                    Uniform::Vec4(Vec4::new(
                                        w.camera.near,
                                        w.render_camera().far,
                                        opts.distance,
                                        opts.thickness,
                                    )),
                                ),
                                ("strength", Uniform::Float(m.screen_reflection.min(1.))),
                                ("roughness", Uniform::Float(m.roughness.clamp(0., 1.))),
                                ("bumpParams", Uniform::Vec3(bump)),
                                ("wetParams", Uniform::Vec4(wet)),
                                (
                                    "wearRepeat",
                                    m.uniforms
                                        .get("wearRepeat")
                                        .cloned()
                                        .unwrap_or(Uniform::Vec2([0.; 2])),
                                ),
                            ];
                            emit(
                                gpu::ssr::KEY,
                                &args,
                                Some(first.mat.0),
                                first.mesh.0,
                                255,
                                &instances,
                            )?;
                            s.ssr_batches += 1;
                        }
                    }
                    for (draw, prior, exposure) in self.objects.projected() {
                        skin.set(draw.skin);
                        let args = [
                            ("vp", Uniform::Matrix(vp)),
                            ("prior", Uniform::Matrix(prior)),
                            ("matchDepth", Uniform::Int(1)),
                            ("exposure", Uniform::Float(exposure)),
                            (
                                "pixel",
                                Uniform::Vec2([1. / size.width as f32, 1. / size.height as f32]),
                            ),
                        ];
                        emit(
                            gpu::object_motion::KEY,
                            &args,
                            Some(draw.mat.0),
                            draw.mesh.0,
                            255,
                            &[draw.instance],
                        )?;
                        s.batches += 1;
                    }
                } else if pass == Fog {
                    let mut args = vec![];
                    gpu::volume_pass::uniforms(w, vp, fog.unwrap(), |k, v| args.push((k, v)));
                    emit(gpu::ray_key(w), &args, None, 0, 255, &[])?;
                    s.batches += 1;
                } else if matches!(pass, SmaaEdge | SmaaWeight | SmaaBlend) {
                    let stage = match pass { SmaaEdge => 0, SmaaWeight => 1, _ => 2 };
                    let metrics = Uniform::Vec4(Vec4::new(1. / size.width as f32, 1. / size.height as f32, size.width as f32, size.height as f32));
                    let key = if stage == 0 { smaa_edge(smaa_depth) } else { gpu::smaa::STAGES[stage] };
                    if ProgramId::from(key) == gpu::smaa::EDGE_DEPTH.into() {
                        let range = gpu::smaa::depth_range(&w.camera);
                        emit(key, &[("metrics", metrics), ("depthRange", range)], None, 0, 255, &[])?;
                    } else {
                        emit(key, &[("metrics", metrics)], None, 0, 255, &[])?;
                    }
                    s.batches += 1;
                } else if pass == Sharpen {
                    let mut args = vec![];
                    gpu::finish::sharpen_uniforms(w, size.width, size.height, |k, v| args.push((k, v)));
                    emit(gpu::finish::SHARPEN, &args, None, 0, 255, &[])?;
                    s.batches += 1;
                } else if let (Ambient | AmbientRows | AmbientColumns, Some(a)) = (pass, occlusion) {
                    let args = [
                        ("u_inverse", Uniform::Matrix(vp.inverse())),
                        ("u_radius", Uniform::Float(a.radius)),
                        ("u_intensity", Uniform::Float(a.intensity)),
                        ("u_apart", Uniform::Float(a.radius * 0.5)),
                        ("u_dir", Uniform::Vec2(if pass == AmbientRows { [1., 0.] } else { [0., 1.] })),
                        ("u_camera", Uniform::Vec3(gpu::ambient::camera(w))),
                    ];
                    emit(if pass == Ambient { gpu::ambient::shade() } else { gpu::ambient::BLUR }, &args, None, 0, 255, &[])?;
                    s.ssr_batches += 1;
                } else if matches!(pass, Bloom | BloomRows | BloomColumns | Finish) {
                    let mut args = vec![];
                    gpu::finish::uniforms(w, size.width, size.height, fx, |k, v| args.push((k, v)));
                    args.push(("stage", Uniform::Int(match pass {
                        Bloom => 1,
                        BloomRows => 2,
                        BloomColumns => 3,
                        _ => 0,
                    })));
                    args.extend(w.finish_look(pass == Finish));
                    args.push((
                        "volumeSize",
                        Uniform::Vec2(
                            fog_size.map_or([0., 0.], |d| [d.width as f32, d.height as f32]),
                        ),
                    ));
                    emit(gpu::finish::key(w), &args, None, 0, 255, &[])?;
                    s.batches += 1;
                } else if fullscreen {
                    let mut values = vec![];
                    gpu::motion(w, self.previous, vp, aspect, |name, v| {
                        values.push((name.to_owned(), v.clone()))
                    });
                    let values: Vec<_> = values
                        .iter()
                        .map(|(n, v)| (n.as_str(), v.clone()))
                        .collect();
                    emit(gpu::MOTION, &values, None, 0, 255, &[])?;
                } else {
                    let objects;
                    let (list, matrix) = if pass == AmbientDepth {
                        (&solid, vp)
                    } else if camera_depth {
                        (&draws, vp)
                    } else if let (Near(i), Some(places)) = (pass, near) {
                        (&near_casters[i as usize], near_shadows::matrix(light.unwrap(), places[i as usize]))
                    } else if is_shadow {
                        (&casters, light.unwrap_or_default())
                    } else if let Some(cam) = camera {
                        let matrix = cam.view_projection(1.);
                        let frustum = crate::world::planes(matrix);
                        objects = self
                            .selection
                            .objects
                            .iter()
                            .filter(|(_, center, r)| crate::world::inside(&frustum, *center, *r))
                            .map(|(d, _, _)| *d)
                            .collect::<Vec<_>>();
                        (&objects, matrix)
                    } else if pass == Selected {
                        let p = selected.as_ref().unwrap();
                        (&p.2, p.1)
                    } else if reflected {
                        let matrix = gpu::mirror_projection(vp, plane.unwrap());
                        (&sea, matrix)
                    } else {
                        (&draws, vp)
                    };

                    let mut extra = Stats::default();
                    let special = camera_depth || pass == Selected || camera.is_some();
                    gpu::batches_at(
                        w,
                        list,
                        matrix,
                        light.unwrap_or_default(),
                        is_shadow,
                        match pass {
                            Selected => selected.as_ref().map(|p| p.0),
                            Mirror => plane,
                            _ => None,
                        },
                        if special { &mut extra } else { s },
                        |b, _| {
                            let m = &w.materials[b.mat.0];
                            // A fading material never writes the depth it fades against.
                            if camera_depth
                                && (!m.depth_write || b.opacity < 255
                                    || (m.depth_fade > 0. && m.blend != Blend::Opaque))
                            {
                                return Ok(());
                            }
                            lights.set(b.lights);
                            skin.set(b.skin);
                            emit(
                                b.key,
                                b.values,
                                Some(b.mat.0),
                                b.mesh.0,
                                b.opacity,
                                b.instances,
                            )
                        },
                    )?;
                }
                s.uploads += stats.uploads;
                Ok(())
            })();
            enc.endEncoding();
            result?;
            if pass == Main && keep_depth {
                let desc = MTLRenderPassDescriptor::renderPassDescriptor();
                let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
                color.setTexture(Some(&self.post[&CameraDepth]));
                color.setLoadAction(MTLLoadAction::DontCare);
                color.setStoreAction(MTLStoreAction::Store);
                let enc = alloc(cmd.renderCommandEncoderWithDescriptor(&desc))?;
                enc.setRenderPipelineState(self.depth_copy.as_ref().unwrap());
                // SAFETY: the kept depth texture, alive until the command buffer completes.
                unsafe {
                    enc.setFragmentTexture_atIndex(self.camera_depth.as_deref(), 0);
                    enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
                }
                enc.endEncoding();
            }
            if camera.is_some() {
                s.probe_faces += 1;
                s.probe_batches += count;
            }
            if pass == Selected {
                s.planar_batches += count;
            }
            if pass == AmbientDepth {
                s.ssr_batches += count;
            } else if camera_depth {
                s.batches += count;
            }
            if let Face(i) = pass {
                let cap = self.probe.as_ref().unwrap();
                if (i + 1) % 6 == (cap.next + capture.unwrap().budget) % 6 {
                    let blit = alloc(cmd.blitCommandEncoder())?;
                    blit.generateMipmapsForTexture(&cap.cube);
                    blit.endEncoding();
                }
            }
        }
        if let (Some(cap), Some(p)) = (&mut self.probe, capture) {
            cap.next = (cap.next + p.budget) % 6;
            cap.center = p.center;
        }
        let output = if sharpen { &self.post[&Sharpen] } else { smoothed };
        #[cfg(feature = "metal-bench")]
        bench::record(&cmd, scene.msaa.as_ref().map_or(1, |(t, _)| t.sampleCount()));
        #[cfg(feature = "net-world")]
        cmd.commit();
        #[cfg(not(feature = "net-world"))]
        if let Some(path) = w.capture.take() {
            // Only explicit diagnostics wait for a GPU readback.
            let stride = output.width() * 4;
            let pitch = stride.next_multiple_of(256);
            let len = pitch * output.height();
            let read = alloc(
                c.device()
                    .newBufferWithLength_options(len, MTLResourceOptions::StorageModeShared),
            )?;
            let blit = alloc(cmd.blitCommandEncoder())?;
            // SAFETY: a single RGBA8 resolve fills the aligned shared allocation.
            unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                    output,0,0,MTLOrigin{x:0,y:0,z:0},MTLSize{width:output.width(),height:output.height(),depth:1},&read,0,pitch,len);
            }
            blit.endEncoding();
            cmd.commit();
            cmd.waitUntilCompleted();
            if cmd.status() != objc2_metal::MTLCommandBufferStatus::Completed {
                return Err("Metal readback failed".into());
            }
            // SAFETY: completed blit, CPU-visible storage, read stays alive through copy.
            let pixels =
                unsafe { std::slice::from_raw_parts(read.contents().as_ptr().cast::<u8>(), len) };
            let top: Vec<_> = pixels
                .chunks_exact(pitch)
                .rev()
                .flat_map(|row| row[..stride].iter().copied())
                .collect();
            let info =
                skia::ImageInfo::new(size, ColorType::RGBA8888, skia::AlphaType::Opaque, None);
            let image = skia::images::raster_from_data(&info, skia::Data::new_copy(&top), stride)
                .ok_or("capture failed")?;
            let jpeg = image
                .encode(None, skia::EncodedImageFormat::JPEG, 95)
                .ok_or("JPEG encoding failed")?;
            std::fs::write(path, jpeg.as_bytes()).map_err(|e| e.to_string())?;
        } else {
            cmd.commit();
        }
        self.previous = Some((vp, w.camera.eye, w.time));
        Ok(output.clone())
    }
}
pub(crate) fn draw(
    w: &World3D,
    gpu: &mut Gpu,
    size: ISize,
    aspect: f32,
    s: &mut Stats,
) -> Option<Image> {
    with_context(gpu, |c, gpu| {
        c.world_draws = true;
        let mut slot = w.renderer.borrow_mut();
        if slot.as_ref().is_none_or(|r| r.epoch != c.epoch) {
            w.refused.clear();
            *slot = Some(
                Renderer::new(c)
                    .map_err(|e| eprintln!("World3D Metal: {e}"))
                    .ok()?,
            );
        }
        let renderer = slot.as_mut()?;
        if w.warming_shaders() {
            let result = renderer.warm(c, w);
            if let Err(e) = &result { fail!("Add3D Metal World3D: a shader could not be built, the view stays empty: {e}"); }
            let complete = result.as_ref().is_ok_and(|s| s.complete);
            *w.warmup.borrow_mut() = Some(result);
            if !complete {
                return None;
            }
        } else {
            renderer.cancel_warm();
        }
        renderer.prepare_states(c, w);
        let color = renderer
            .frame(c, w, size, aspect, s)
            .map_err(|e| eprintln!("World3D Metal: {e}"))
            .ok()?;
        renderer.drawn = (renderer.drawn + 1).min(MODEL_AFTER);
        if renderer.drawn == MODEL_AFTER && renderer.warming.is_none() && renderer.building.is_none() {
            super::make_ahead(&c.device, c.max);
        }
        let ptr = Retained::as_ptr(&color) as *const c_void;
        // Shared translator flips clip Y to preserve GL texture row order.
        // The queue submits the world before Skia samples this resolve.
        c.world_images.push((gpu.frame_serial(), color));
        unsafe {
            gpu.import_metal_texture(ptr, size, SurfaceOrigin::BottomLeft, ColorType::RGBA8888)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_effects_use_warmed_pipelines() {
        use crate::world::{
            Camera3D, Material3D, PlanarReflection, PostProcessing3D, ReflectionProbe, Shading,
        };
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe {
            Context::from_handles(
                Retained::as_ptr(&device).cast(),
                Retained::as_ptr(&queue).cast(),
                0,
            )
        }
        .unwrap();
        let mut renderer = Renderer::new(&c).unwrap();
        let mut world = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        world.camera.eye = Vec3::new(0., 2., 5.);
        world.camera.target = Vec3::ZERO;
        let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let mut mat = Material3D::default();
        mat.shading = Shading::MetallicRoughness;
        mat.set_probe_strength(1.);
        mat.screen_reflection = 0.5;
        mat.planar_receiver = true;
        let material = world.material(mat);
        let actor = world.material(Material3D::default());
        let subject = world.add(None, mesh, actor, Mat4::IDENTITY);
        world.add(
            None,
            mesh,
            material,
            Mat4::from_scale_rotation_translation(
                Vec3::new(8., 0.1, 8.),
                glam::Quat::IDENTITY,
                Vec3::NEG_Y,
            ),
        );
        world.set_object_motion(subject, true);
        world.shutter = 0.016;
        let mut plane = PlanarReflection::new(-1., 2).unwrap();
        plane.include(subject);
        world.set_planar_reflection(Some(plane));
        world.screen_reflections = Some(Default::default());
        let mut probe = ReflectionProbe::new(Vec3::X * 2., 10., 32, 2).unwrap();
        probe.include(subject);
        world.set_reflection_probe(Some(probe));
        world.volumetric_fog = Some(Default::default());
        world.post_processing = Some(PostProcessing3D {
            bloom: 0.4,
            blur_pixels: 1.,
            ..Default::default()
        });
        world.msaa = true;
        assert!(renderer.warm_now(&c, &world).unwrap().complete);
        let pipelines = |r: &Renderer| r.shaders.values().map(|p| p.pipes.len()).sum::<usize>();
        let warmed = pipelines(&renderer);
        for i in 0..3 {
            if i == 2 {
                world.camera.eye.x += 0.1;
            }
            world.time = i as f32 / 60.;
            world.node(subject).local = Mat4::from_translation(Vec3::X * (i as f32 * 0.3));
            let mut stats = Stats::default();
            renderer
                .frame(&c, &world, ISize::new(160, 120), 4. / 3., &mut stats)
                .unwrap();
            assert_eq!(renderer.post.contains_key(&Pass::Motion), i == 2);
            assert_eq!(stats.probe_faces, 2);
            assert!(stats.planar_batches > 0 && stats.ssr_batches > 0);
            assert_eq!(pipelines(&renderer), warmed);
        }
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        assert_eq!(fence.status(), MTLCommandBufferStatus::Completed);
    }

    /// `World3D::prepare_state`: the changed world's first frame makes no shader, pipeline or fixed
    /// image, and a program the live world already has only gets the pipelines it lacks.
    #[test]
    fn a_prepared_state_draws_its_first_frame_without_making_anything() {
        use crate::world::{Camera3D, Material3D, PostProcessing3D, Shading};
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe { Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0) }.unwrap();
        let mut renderer = Renderer::new(&c).unwrap();
        let mut world = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        world.camera.eye = Vec3::new(0., 2., 5.);
        world.camera.target = Vec3::ZERO;
        world.msaa = false;
        let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let mut mat = Material3D::default();
        mat.shading = Shading::MetallicRoughness;
        mat.screen_reflection = 0.5;
        let floor = world.material(mat);
        world.add(None, mesh, floor, Mat4::from_scale(Vec3::new(8., 0.1, 8.)));
        let rain = world.material(Material3D { blend: Blend::Alpha, ..Default::default() });
        let drops = world.add(None, mesh, rain, Mat4::from_translation(Vec3::Y));
        world.node(drops).visible = false;
        let change = |w: &mut World3D| {
            w.node(drops).visible = true;
            w.screen_reflections = Some(Default::default());
            w.volumetric_fog = Some(Default::default());
            w.smaa = true;
            w.post_processing = Some(PostProcessing3D { bloom: 0.4, ..Default::default() });
        };
        let size = ISize::new(160, 120);
        renderer.frame(&c, &world, size, 4. / 3., &mut Stats::default()).unwrap();
        let state = world.prepare_state(change);
        renderer.prepare_states(&c, &world);
        assert!(!world.is_state_ready(&state), "something is left to make");
        while !world.is_state_ready(&state) {
            // The live world keeps drawing meanwhile.
            renderer.frame(&c, &world, size, 4. / 3., &mut Stats::default()).unwrap();
            renderer.prepare_states(&c, &world);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(world.prepared.borrow()[0].stage, crate::world::PreparedStage::Ready);
        let made = |r: &Renderer| {
            (r.shaders.len(), r.shaders.values().map(|p| p.pipes.len()).sum::<usize>(), r.depth_copy.is_some(), r.smaa_tables.is_some(), r.noise.is_some())
        };
        let before = made(&renderer);
        assert!(before.2 && before.3 && before.4);
        change(&mut world);
        renderer.frame(&c, &world, size, 4. / 3., &mut Stats::default()).unwrap();
        assert_eq!(made(&renderer), before);
        assert!(c.program.get().is_none(), "a World3D makes none of SkiaModel3D's shaders");
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
    }

    /// `World3D::specialized_shaders`: off by default, made on a worker during play, and the same
    /// picture with them as without, for every shading and the switches a scene mixes.
    #[test]
    fn fitted_programs_draw_the_same_picture() {
        use crate::world::{Material3D, PointLight3D, Shading, ShadowMap3D, Texture as Map};
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe { Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0) }.unwrap();
        let mut renderer = Renderer::new(&c).unwrap();
        let mut w = World3D::new(crate::world::Camera3D::perspective(60., 0.1, 100.));
        w.camera.eye = Vec3::new(0., 4., 8.);
        w.camera.target = Vec3::ZERO;
        let map = w.texture(Map::rgba(8, 8, (0..64u32).flat_map(|i| [110 + (i * 37 % 60) as u8, 120, 200 + (i % 50) as u8, 180]).collect(), true));
        let ball = w.mesh(crate::Mesh3D::sphere(0.7));
        let floor = w.mesh(crate::Mesh3D::cuboid(14., 0.1, 10.));
        let shadings = [Shading::Unlit, Shading::Lambert, Shading::MetallicRoughness];
        for i in 0..12usize {
            let mut m = Material3D { shading: shadings[i % 3], color: Vec4::new(0.3 + 0.05 * i as f32, 0.6, 0.4, 1.), metallic: (i % 2) as f32, roughness: 0.1 + 0.07 * i as f32, ..Default::default() };
            if i & 1 != 0 { m.textures.insert("baseMap".into(), map); }
            if i & 2 != 0 { m.textures.insert("normalMap".into(), map); }
            if i & 4 != 0 { m.set_wetness(Some((0.8, 0.1, 0.4, 0.5))); }
            if i & 8 != 0 { m.set_clearcoat(Some((0.9, 0.1))); }
            m.receives_shadow = i != 5;
            let m = w.material(m);
            w.add(None, ball, m, Mat4::from_translation(Vec3::new((i % 6) as f32 * 1.7 - 4.2, 0.7, (i / 6) as f32 * 2.4 - 1.)));
        }
        let m = w.material(Material3D { shading: Shading::MetallicRoughness, ..Default::default() });
        w.add(None, floor, m, Mat4::IDENTITY);
        w.shadow = Some(ShadowMap3D { resolution: 512, span: 9., center: Vec3::ZERO, bias: 0.002, normal_bias: 0.02 });
        let size = ISize::new(480, 320);
        for lights in [false, true] {
            if lights {
                w.set_point_lights(&[PointLight3D { position: Vec3::new(0., 2., 1.), color: Vec3::ONE, intensity: 4., radius: 6. }]);
            }
            let draw = |renderer: &mut Renderer, w: &World3D| renderer.frame(&c, w, size, 1.5, &mut Stats::default()).unwrap();
            w.specialized_shaders = false;
            let plain = draw(&mut renderer, &w);
            let (plain, ..) = texture_bytes(&device, &queue, &plain);
            let had = renderer.fitted.programs.len();
            w.specialized_shaders = true;
            let started = std::time::Instant::now();
            for _ in 0..Fitted::AFTER + Fitted::STABLE + 5 {
                draw(&mut renderer, &w);
            }
            loop {
                draw(&mut renderer, &w);
                let f = &renderer.fitted;
                if f.job.is_none() && f.seen.iter().all(|(what, (last, ..))| *last < f.frames || f.has(*what)) {
                    break;
                }
                assert!(started.elapsed().as_secs() < 60, "the fitted programs never came");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(renderer.fitted.failed.is_empty() && renderer.fitted.programs.len() >= had + 8, "{} programs", renderer.fitted.programs.len());
            let fitted = draw(&mut renderer, &w);
            let (fitted, ..) = texture_bytes(&device, &queue, &fitted);
            assert!(plain.chunks(4).any(|p| p[0] != plain[0]), "something is drawn");
            // Folded constants may round the last bit of a colour differently.
            let most = plain.iter().zip(&fitted).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            let differ = plain.iter().zip(&fitted).filter(|(a, b)| a != b).count();
            eprintln!("fitted programs {}, lights {lights}: largest difference {most} of 255, {differ} of {} values", renderer.fitted.programs.len(), plain.len());
            assert!(most <= 1, "the picture differs by {most}");
        }
    }

    /// A warm-up reports its progress from the first call and never waits for the workers.
    #[test]
    fn a_warm_up_runs_on_workers_and_can_be_given_up() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe { Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0) }.unwrap();
        let mut renderer = Renderer::new(&c).unwrap();
        let mut world = World3D::new(crate::world::Camera3D::perspective(60., 0.1, 100.));
        let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let mat = world.material(Default::default());
        world.add(None, mesh, mat, Mat4::IDENTITY);
        let first = renderer.warm(&c, &world).unwrap();
        assert!(!first.complete && first.total > 0, "{first:?}");
        assert!(renderer.warming.is_none(), "the first frame is left to the interface's own shaders");
        assert!(!renderer.warm(&c, &world).unwrap().complete && renderer.warming.is_some());
        while renderer.warming.is_some() {
            renderer.cancel_warm();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Asked for again: the rest is made.
        let last = renderer.warm_now(&c, &world).unwrap();
        assert_eq!(last.ready, last.total);
        assert!(renderer.missing(&world, world_samples(&c, &world)).is_empty());
    }

    /// Copies an RGBA8 texture into rows of bytes, top row first (the texture holds the bottom row
    /// first, as the engine's own capture reads it).
    fn texture_bytes(device: &ProtocolObject<dyn objc2_metal::MTLDevice>, queue: &ProtocolObject<dyn objc2_metal::MTLCommandQueue>, t: &ProtocolObject<dyn objc2_metal::MTLTexture>) -> (Vec<u8>, usize, usize) {
        let (w, h) = (t.width(), t.height());
        let pitch = (w * 4).next_multiple_of(256);
        let read = device.newBufferWithLength_options(pitch * h, MTLResourceOptions::StorageModeShared).unwrap();
        let cmd = queue.commandBuffer().unwrap();
        let blit = cmd.blitCommandEncoder().unwrap();
        // SAFETY: one RGBA8 texture into an aligned shared buffer of its size.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                t, 0, 0, MTLOrigin { x: 0, y: 0, z: 0 }, MTLSize { width: w, height: h, depth: 1 }, &read, 0, pitch, pitch * h);
        }
        blit.endEncoding();
        cmd.commit();
        cmd.waitUntilCompleted();
        // SAFETY: completed blit into CPU-visible storage.
        let bytes = unsafe { std::slice::from_raw_parts(read.contents().as_ptr().cast::<u8>(), pitch * h) };
        let rows = bytes.chunks_exact(pitch).rev().flat_map(|r| r[..w * 4].iter().copied()).collect();
        (rows, w, h)
    }

    /// Ambient occlusion, an HDR frame and near shadow maps, alone and together, with 1 and 4
    /// samples: each does its work, what is drawn was warmed up, and still maps are kept.
    /// `ADD3D_SHOTS=<folder>` keeps the pictures.
    #[test]
    fn desktop_effects_on_metal() {
        use crate::world::{AmbientOcclusion3D, Camera3D, Material3D, PostProcessing3D, Shading, ShadowMap3D};
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe { Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0) }.unwrap();
        for samples in [1u32, 4] {
            let mut world = World3D::new(Camera3D::perspective(50., 0.1, 400.));
            world.camera.eye = Vec3::new(1., 2.2, 7.);
            world.camera.target = Vec3::new(0., 0.8, 0.);
            world.sun_direction = Vec3::new(0.5, 0.8, 0.35).normalize();
            world.sun_color = Vec3::splat(1.2);
            world.sky_light = Vec3::splat(0.5);
            world.ground_light = Vec3::splat(0.4);
            world.clear = Vec3::new(0.1, 0.2, 0.4);
            world.msaa = samples > 1;
            world.msaa_samples = samples as _;
            world.shutter = 0.;
            world.shadow = Some(ShadowMap3D { resolution: 1024, span: 150., center: Vec3::ZERO, bias: 0.0006, normal_bias: 0.2 });
            world.screen_reflections = Some(Default::default());
            world.post_processing = Some(PostProcessing3D { bloom: 0.5, blur_pixels: 0.5, focus_distance: 7., focus_range: 40., ..Default::default() });
            let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
            let lit = |v: f32| Material3D { shading: Shading::MetallicRoughness, color: Vec4::new(v, v, v, 1.), roughness: 0.8, exposure: 1., ..Default::default() };
            let ground = world.material(Material3D { roughness: 0.15, screen_reflection: 0.8, ..lit(0.35) });
            let wall = world.material(lit(0.9));
            let lamp = world.material(Material3D { emissive: Vec3::new(12., 3., 1.), ..lit(0.1) });
            let mut put = |m, size: [f32; 3], at: [f32; 3]| world.add(None, mesh, m, Mat4::from_scale_rotation_translation(size.into(), glam::Quat::IDENTITY, at.into()));
            put(ground, [120., 0.2, 120.], [0., -0.1, 0.]);
            put(wall, [8., 3., 0.3], [0., 1.5, -2.]);
            put(wall, [1.2, 1.2, 1.2], [-1.6, 0.6, -1.]);
            put(lamp, [0.3, 0.3, 0.3], [1.8, 1.6, -1.6]);
            for i in 0..12 {
                put(wall, [0.05, 1., 0.05], [-1. + i as f32 * 0.3, 0.5, 2.]);
            }
            let mut shoot = |name: &str, ao: bool, hdr: bool, near: [f32; 2]| {
                world.ambient_occlusion = ao.then_some(AmbientOcclusion3D { radius: 0.6, intensity: 2. });
                world.hdr = hdr;
                world.near_shadows = near;
                let mut renderer = Renderer::new(&c).unwrap();
                assert!(renderer.warm_now(&c, &world).unwrap().complete);
                let pipelines = |r: &Renderer| r.shaders.values().map(|p| p.pipes.len()).sum::<usize>();
                let warmed = pipelines(&renderer);
                let mut frame = || {
                    let mut stats = Stats::default();
                    let out = renderer.frame(&c, &world, ISize::new(960, 640), 1.5, &mut stats).unwrap();
                    (texture_bytes(&device, &queue, &out).0, stats.shadow_batches)
                };
                let (first, all) = frame();
                let (second, _) = frame();
                assert!(first == second, "{name}: two still frames are the same");
                // The first frame uploads the mesh, so its maps are drawn once more; the third keeps them.
                let (_, again) = frame();
                if near[0] > 0. {
                    assert!(again < all, "{name}: near maps are kept ({again} of {all} draws)");
                }
                assert_eq!(pipelines(&renderer), warmed, "{name}: everything was warmed up");
                if let Some(dir) = std::env::var_os("ADD3D_SHOTS") {
                    let info = drawnui::skia::ImageInfo::new(ISize::new(960, 640), ColorType::RGBA8888, drawnui::skia::AlphaType::Opaque, None);
                    let image = drawnui::skia::images::raster_from_data(&info, drawnui::skia::Data::new_copy(&first), 960 * 4).unwrap();
                    let jpeg = image.encode(None, drawnui::skia::EncodedImageFormat::JPEG, 95).unwrap();
                    std::fs::write(std::path::Path::new(&dir).join(format!("metal-{samples}x-{name}.jpg")), jpeg.as_bytes()).unwrap();
                }
                first
            };
            let plain = shoot("plain", false, false, [0.; 2]);
            let differ = |a: &[u8], b: &[u8], by: i32| a.iter().zip(b).filter(|(a, b)| **a as i32 - **b as i32 >= by).count();
            let ao = shoot("ambient", true, false, [0.; 2]);
            assert!(differ(&plain, &ao, 15) > 1500, "corners are darker: {}", differ(&plain, &ao, 15));
            assert!(differ(&ao, &plain, 15) < 200, "nothing gets brighter: {}", differ(&ao, &plain, 15));
            let hdr = shoot("hdr", false, true, [0.; 2]);
            assert!(differ(&hdr, &plain, 15) > 1500 || differ(&plain, &hdr, 15) > 1500, "the lamp glows on its own");
            let near = shoot("near", false, false, [12., 45.]);
            assert!(differ(&plain, &near, 25) > 500, "thin shadows are darker: {}", differ(&plain, &near, 25));
            shoot("all", true, true, [12., 45.]);
        }
    }

    /// A selected sign and post in front of a wall, over a glossy planar receiver, with MSAA, at
    /// mirror divisors 1 and 2 and a few camera positions (agent-mac's wall scene): the mirror
    /// image has soft edges (partial coverage in its alpha) and is transparent elsewhere; under
    /// the mirrored sign the floor shows the wall's reflection, with neither a dark nor a bright
    /// outline at the edge; and the floor has no isolated dark pixel.
    #[test]
    fn the_planar_mirror_image_has_soft_edges_with_msaa() {
        use crate::world::{Camera3D, Material3D, PlanarReflection, Shading};
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe {
            Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0)
        }
        .unwrap();
        for (divisor, shift) in [(1, 0.), (2, 0.), (1, 3.), (2, 5.)] {
            let mut renderer = Renderer::new(&c).unwrap();
            let mut world = World3D::new(Camera3D::perspective(50., 0.1, 100.));
            world.camera.eye = Vec3::new(0., 1.6, 6.5) + Vec3::new(0.013, 0.007, -0.011) * shift;
            world.camera.target = Vec3::new(0., 0.7, 0.);
            world.sun_color = Vec3::splat(0.1);
            world.sky_light = Vec3::splat(0.15);
            world.ground_light = Vec3::splat(0.1);
            world.clear = Vec3::new(0.02, 0.02, 0.05);
            let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
            let mut ground = Material3D::default();
            ground.shading = Shading::MetallicRoughness;
            ground.color = Vec4::new(0.12, 0.13, 0.16, 1.);
            ground.roughness = 0.08;
            ground.screen_reflection = 1.;
            ground.planar_receiver = true;
            let ground = world.material(ground);
            let unlit = |color: Vec4| {
                let mut m = Material3D::default();
                m.shading = Shading::Unlit;
                m.color = color;
                m
            };
            let sign = world.material(unlit(Vec4::new(1., 0.85, 0.3, 1.)));
            let wall = world.material(unlit(Vec4::new(0.25, 0.45, 0.6, 1.)));
            let bar = world.add(None, mesh, sign, Mat4::from_scale_rotation_translation(Vec3::new(3.4, 0.45, 0.15), glam::Quat::from_rotation_z(0.06), Vec3::new(0., 1.1, 0.)));
            let post = world.add(None, mesh, sign, Mat4::from_scale_rotation_translation(Vec3::new(0.12, 1.1, 0.12), glam::Quat::from_rotation_z(0.12), Vec3::new(1.3, 0.55, 0.)));
            world.add(None, mesh, ground, Mat4::from_scale_rotation_translation(Vec3::new(30., 0.1, 30.), glam::Quat::IDENTITY, Vec3::new(0., -0.05, 0.)));
            world.add(None, mesh, wall, Mat4::from_scale_rotation_translation(Vec3::new(9., 4., 0.3), glam::Quat::IDENTITY, Vec3::new(0., 2., -3.)));
            let mut plane = PlanarReflection::new(0., divisor).unwrap();
            plane.include(bar);
            plane.include(post);
            world.set_planar_reflection(Some(plane));
            world.screen_reflections = Some(Default::default());
            world.msaa = true;
            world.msaa_samples = 4;
            let mut output = None;
            for _ in 0..3 {
                let mut stats = Stats::default();
                output = Some(renderer.frame(&c, &world, ISize::new(960, 640), 1.5, &mut stats).unwrap());
                assert!(stats.planar_batches > 0 && stats.ssr_batches > 0);
            }
            let case = format!("divisor {divisor}, camera shift {shift}");

            let mirror = &renderer.selected.as_ref().expect("the mirror target is used").color;
            let (bytes, w, h) = texture_bytes(&device, &queue, mirror);
            let alpha = |x: usize, y: usize| bytes[(y * w + x) * 4 + 3];
            let pixels = || (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)));
            let covered = pixels().filter(|&(x, y)| alpha(x, y) > 250).count();
            let partial = pixels().filter(|&(x, y)| (8..248).contains(&alpha(x, y))).count();
            let empty = pixels().filter(|&(x, y)| alpha(x, y) == 0).count();
            assert!(covered > 50, "{case}: the sign is in the mirror image ({covered} pixels)");
            assert!(partial > 10, "{case}: edge pixels with partial coverage: {partial}");
            assert!(empty > w * h / 2, "{case}: the mirror target is transparent where nothing is ({empty} pixels)");

            let (bytes, w, h) = texture_bytes(&device, &queue, output.as_ref().unwrap());
            let at = |x: usize, y: usize| {
                let p = &bytes[(y * w + x) * 4..][..3];
                (p[0] as f32, p[1] as f32, p[2] as f32)
            };
            let luma = |x: usize, y: usize| {
                let (r, g, b) = at(x, y);
                0.3 * r + 0.59 * g + 0.11 * b
            };
            let yellow = |x: usize, y: usize| {
                let (r, _, b) = at(x, y);
                r > 60. && r > 1.3 * b
            };
            // The mirrored sign's columns in the lower half; the post stands at its right end.
            let columns: Vec<usize> = (0..w).filter(|&x| (h / 2..h).any(|y| yellow(x, y))).collect();
            let (left, right) = (columns[0], *columns.last().unwrap());
            assert!(right - left > w / 4, "{case}: the mirrored sign is in view ({left}..{right})");
            // Reflections are complete: the wall is reflected beside the sign along its lower edge.
            let mut checked = 0;
            for x in left + 8..left + (right - left) * 3 / 5 {
                let Some(bottom) = (h / 2..h).rev().find(|&y| yellow(x, y)) else { continue };
                if bottom + 6 >= h {
                    continue;
                }
                // The wall's reflection in the same row, beside the sign.
                let wall = luma(left.saturating_sub(20), bottom + 2).min(luma((right + 20).min(w - 1), bottom + 2));
                assert!(wall > 25., "{case}: the wall is reflected beside the sign (luma {wall} in row {})", bottom + 2);
                checked += 1;
            }
            assert!(checked > 20, "{case}: the mirrored sign's lower edge is in view ({checked} columns)");
        }
    }

    /// Sharpening, a surface in stretches and a lighter mesh in the mirror, each against the picture
    /// without it. `ADD3D_SHOTS=<folder>` keeps the pictures.
    #[test]
    fn sharpening_stretches_and_mirror_meshes_on_metal() {
        use crate::world::{Camera3D, Material3D, PlanarReflection, Shading, Stretches3D};
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe { Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0) }.unwrap();
        // Hills of 65 x 65 points, more than 16-bit indices hold when `big`.
        let hills = |big: bool| {
            let n: u32 = if big { 300 } else { 64 };
            let at = |x: u32, z: u32| Vec3::new(x as f32 / n as f32 * 80. - 40., 0., z as f32 / n as f32 * 80. - 70.);
            let height = |p: Vec3| (p.x * 0.25).sin() * (p.z * 0.2).cos() * 1.2 - 1.;
            let (mut points, mut normals, mut uvs, mut indices) = (vec![], vec![], vec![], vec![]);
            for z in 0..=n {
                for x in 0..=n {
                    let p = at(x, z);
                    let slope = |d: Vec3| (height(p + d) - height(p - d)) / 0.02;
                    points.push([p.x, height(p), p.z]);
                    normals.push(Vec3::new(-slope(Vec3::X * 0.01), 1., -slope(Vec3::Z * 0.01)).normalize().to_array());
                    uvs.push([0.; 2]);
                    if x < n && z < n {
                        let i = z * (n + 1) + x;
                        indices.extend([i, i + n + 1, i + 1, i + 1, i + n + 1, i + n + 2]);
                    }
                }
            }
            crate::Mesh3D::from_indexed(points, normals, uvs, indices).unwrap()
        };
        let lit = |color: [f32; 3]| Material3D { shading: Shading::MetallicRoughness, color: Vec3::from(color).extend(1.), roughness: 0.8, exposure: 1., ..Default::default() };
        let start = || {
            let mut world = World3D::new(Camera3D::perspective(50., 0.1, 400.));
            world.camera.eye = Vec3::new(0., 5., 12.);
            world.camera.target = Vec3::new(0., 0., -12.);
            world.sun_direction = Vec3::new(0.5, 0.7, 0.35).normalize();
            world.sun_color = Vec3::splat(1.2);
            world.sky_light = Vec3::splat(0.4);
            world.ground_light = Vec3::splat(0.3);
            world.clear = Vec3::new(0.1, 0.2, 0.4);
            world.shutter = 0.;
            world.msaa = false;
            world
        };
        let shoot = |name: &str, world: &World3D| {
            let mut renderer = Renderer::new(&c).unwrap();
            assert!(renderer.warm_now(&c, world).unwrap().complete);
            let mut stats = Stats::default();
            let out = renderer.frame(&c, world, ISize::new(960, 640), 1.5, &mut stats).unwrap();
            let bytes = texture_bytes(&device, &queue, &out).0;
            if let Some(dir) = std::env::var_os("ADD3D_SHOTS") {
                let info = drawnui::skia::ImageInfo::new(ISize::new(960, 640), ColorType::RGBA8888, drawnui::skia::AlphaType::Opaque, None);
                let image = drawnui::skia::images::raster_from_data(&info, drawnui::skia::Data::new_copy(&bytes), 960 * 4).unwrap();
                let jpeg = image.encode(None, drawnui::skia::EncodedImageFormat::JPEG, 95).unwrap();
                std::fs::write(std::path::Path::new(&dir).join(format!("metal-far-{name}.jpg")), jpeg.as_bytes()).unwrap();
            }
            (bytes, stats)
        };
        let differ = |a: &[u8], b: &[u8], by: i32| a.iter().zip(b).filter(|(a, b)| (**a as i32 - **b as i32).abs() > by).count();
        // Bytes of a picture that is not all one color.
        let drawn = |a: &[u8]| a.chunks_exact(4).filter(|p| p[..3] != a[..3]).count();

        // One mesh against its stretches: the same ground, also with the far ones simple.
        for big in [false, true] {
            let ground = |cut: Option<Stretches3D>| {
                let mut world = start();
                let paint = world.material(lit([0.3, 0.6, 0.25]));
                match cut {
                    Some(cut) => {
                        world.add_stretches(None, hills(big), paint, Mat4::IDENTITY, cut);
                    }
                    None => {
                        let mesh = world.mesh(hills(big));
                        world.add(None, mesh, paint, Mat4::IDENTITY);
                    }
                }
                world
            };
            let (whole, one) = shoot(&format!("whole-{big}"), &ground(None));
            assert!(drawn(&whole) > 960 * 640 / 3, "the hills are in view: {}", drawn(&whole));
            let (cut, many) = shoot(&format!("stretches-{big}"), &ground(Some(Stretches3D { size: 16., far: f32::INFINITY, error: 0., far_material: None })));
            assert!(differ(&whole, &cut, 3) < 600, "big {big}: stretches draw the same ground: {}", differ(&whole, &cut, 3));
            assert!(many.triangles < one.triangles, "big {big}: stretches out of sight are skipped: {} of {}", many.triangles, one.triangles);
            let (far, few) = shoot(&format!("far-{big}"), &ground(Some(Stretches3D { size: 16., far: 25., error: 0.05, far_material: None })));
            assert!(differ(&whole, &far, 40) < 6000, "big {big}: simple stretches keep the outline: {}", differ(&whole, &far, 40));
            assert!(few.triangles < many.triangles, "big {big}: far stretches are simple: {} of {}", few.triangles, many.triangles);
        }

        // Sharpening: more contrast at edges, the same picture elsewhere.
        let mut world = start();
        let paint = world.material(lit([0.3, 0.6, 0.25]));
        let mesh = world.mesh(hills(false));
        world.add(None, mesh, paint, Mat4::IDENTITY);
        let post = world.mesh(crate::Mesh3D::cuboid(0.2, 3., 0.2));
        let white = world.material(lit([0.6; 3]));
        for i in 0..12 {
            world.add(None, post, white, Mat4::from_translation(Vec3::new(i as f32 - 5.5, 1., 0.)));
        }
        let soft = shoot("soft", &world).0;
        world.sharpen = 0.8;
        let sharp = shoot("sharp", &world).0;
        let contrast = |b: &[u8]| b.chunks_exact(960 * 4).map(|r| r.windows(5).map(|p| (p[0] as i64 - p[4] as i64).abs()).sum::<i64>()).sum::<i64>();
        assert!(contrast(&sharp) > contrast(&soft), "edges are crisper: {} against {}", contrast(&sharp), contrast(&soft));
        assert!(differ(&soft, &sharp, 2) < 960 * 640, "flat places stay: {}", differ(&soft, &sharp, 2));

        // A mirror that shows a lower box than the camera sees.
        let mirror = |light: bool| {
            let mut world = start();
            world.camera.eye = Vec3::new(0., 1.6, 6.5);
            world.camera.target = Vec3::new(0., 0.7, 0.);
            let cube = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
            let low = world.mesh(crate::Mesh3D::cuboid(1., 0.4, 1.));
            let floor = world.material(Material3D { roughness: 0.08, screen_reflection: 1., planar_receiver: true, ..lit([0.12, 0.13, 0.16]) });
            let sign = world.material(Material3D { shading: Shading::Unlit, color: Vec4::new(1., 0.85, 0.3, 1.), ..Default::default() });
            let shown = world.add(None, cube, sign, Mat4::from_translation(Vec3::new(0., 1., 0.)));
            world.add(None, cube, floor, Mat4::from_scale_rotation_translation(Vec3::new(30., 0.1, 30.), glam::Quat::IDENTITY, Vec3::new(0., -0.05, 0.)));
            if light {
                world.node(shown).set_planar_mesh(Some((low, sign)));
            }
            let mut plane = PlanarReflection::new(0., 1).unwrap();
            plane.include(shown);
            world.set_planar_reflection(Some(plane));
            world.screen_reflections = Some(Default::default());
            shoot(if light { "mirror-light" } else { "mirror" }, &world).0
        };
        let (full, light) = (mirror(false), mirror(true));
        let half = full.len() / 2;
        assert!(differ(&full[..half], &light[..half], 3) < 300, "the camera sees the same box: {}", differ(&full[..half], &light[..half], 3));
        assert!(differ(&full[half..], &light[half..], 40) > 1000, "the mirror shows the light version: {}", differ(&full[half..], &light[half..], 40));
    }

    /// SMAA on the finished image. A tilted box stands in front of a wall of nearly the same color;
    /// beside it lies an equally tilted plate of the box's color, almost flush with the wall. The
    /// color step is between SMAA's two depth-aided thresholds (0.12 where the depth steps, 0.2
    /// where it does not), so without MSAA only the box's edges may change, and nothing away from
    /// them. With MSAA there is no one-sample depth: the plain luma edge pass must run instead.
    #[test]
    fn smaa_smooths_depth_edges_on_metal() {
        use crate::world::{Camera3D, Material3D, Shading};
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let queue = device.newCommandQueue().unwrap();
        // SAFETY: both Metal objects remain alive until the last submission completes.
        let c = unsafe {
            Context::from_handles(Retained::as_ptr(&device).cast(), Retained::as_ptr(&queue).cast(), 0)
        }
        .unwrap();
        let render = |smaa: bool, auto: bool, msaa: bool| {
            let mut renderer = Renderer::new(&c).unwrap();
            let mut world = World3D::new(Camera3D::perspective(50., 0.1, 100.));
            world.camera.eye = Vec3::new(0., 0., 6.);
            world.camera.target = Vec3::ZERO;
            let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
            let unlit = |v: f32| {
                let mut m = Material3D::default();
                m.shading = Shading::Unlit;
                m.color = Vec4::new(v, v, v, 1.);
                m
            };
            let wall = world.material(unlit(0.2));
            let front = world.material(unlit(0.36));
            let tilt = glam::Quat::from_rotation_z(0.2);
            // The wall's face is at z = -2.
            world.add(None, mesh, wall, Mat4::from_scale_rotation_translation(Vec3::new(30., 30., 1.), glam::Quat::IDENTITY, Vec3::new(0., 0., -2.5)));
            world.add(None, mesh, front, Mat4::from_scale_rotation_translation(Vec3::new(1.2, 1.2, 0.1), tilt, Vec3::new(-1.3, 0., 0.)));
            world.add(None, mesh, front, Mat4::from_scale_rotation_translation(Vec3::new(1.6, 1.6, 0.04), tilt, Vec3::new(1.7, 0., -2.)));
            world.msaa = msaa;
            world.msaa_samples = 4;
            world.smaa = smaa;
            world.smaa_auto = auto;
            // Whether SMAA has to run.
            let smaa = smaa || (auto && !msaa);
            // What warm-up makes, down to the tables: the first frame must find all of it.
            let made = |r: &Renderer| {
                let pipes = r.shaders.values().map(|p| p.pipes.len()).sum::<usize>();
                let tables = r.smaa_tables.as_ref().map(|t| [Retained::as_ptr(&t[0]), Retained::as_ptr(&t[1])]);
                (r.shaders.len(), pipes, r.depth_copy.is_some(), tables)
            };
            assert!(renderer.warm_now(&c, &world).unwrap().complete);
            let warmed = made(&renderer);
            assert_eq!(warmed.3.is_some(), smaa, "the tables are made for SMAA only");
            let mut output = None;
            for _ in 0..2 {
                let mut stats = Stats::default();
                output = Some(renderer.frame(&c, &world, ISize::new(480, 320), 1.5, &mut stats).unwrap());
                assert_eq!(made(&renderer), warmed, "smaa {smaa}, msaa {msaa}: the frame makes no shader, pipeline or table");
            }
            let fence = queue.commandBuffer().unwrap();
            fence.commit();
            fence.waitUntilCompleted();
            assert_eq!(fence.status(), MTLCommandBufferStatus::Completed);
            let used = |key: Key| renderer.shaders.contains_key(&(ProgramId::from(key), false));
            assert_eq!(used(gpu::smaa::EDGE_DEPTH), smaa && !msaa, "the depth-aided edge pass");
            assert_eq!(used(gpu::smaa::STAGES[0]), smaa && msaa, "the plain edge pass");
            assert_eq!(used(gpu::smaa::STAGES[1]), smaa, "the weight pass");
            assert_eq!(used(gpu::smaa::STAGES[2]), smaa, "the blend pass");
            texture_bytes(&device, &queue, output.as_ref().unwrap())
        };
        let draw = |smaa: bool, msaa: bool| render(smaa, false, msaa);

        let (plain, w, h) = draw(false, false);
        let (smooth, ..) = draw(true, false);
        let at = |b: &[u8], x: usize, y: usize| b[(y * w + x) * 4 + 1] as i32;
        let (wall, front) = (at(&plain, 2, 2), at(&plain, w * 3 / 10, h / 2));
        let step = (front - wall) as f32 / 255.;
        assert!((0.13..0.19).contains(&step), "the color step is between the two thresholds: {step}");
        assert_eq!(at(&plain, w * 7 / 10, h / 2), front, "the plate has the box's color");
        let is_front = |x: usize, y: usize| at(&plain, x, y) * 2 > wall + front;
        // [box, plate]
        let (mut edges, mut changed, mut stray) = ([0; 2], [0; 2], 0);
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let side = (x >= w / 2) as usize;
                let inside = is_front(x, y);
                let edge = is_front(x - 1, y) != inside || is_front(x + 1, y) != inside || is_front(x, y - 1) != inside || is_front(x, y + 1) != inside;
                edges[side] += edge as usize;
                let v = at(&smooth, x, y);
                if (v - at(&plain, x, y)).abs() > 1 {
                    changed[side] += 1;
                    stray += (!edge || v < wall - 1 || v > front + 1) as usize;
                }
            }
        }
        eprintln!("SMAA on Metal: step {step:.3}, edge pixels {edges:?}, changed {changed:?}, stray {stray}");
        assert!(edges[0] > 200 && edges[1] > 200, "both shapes are in view: {edges:?}");
        assert!(changed[0] > edges[0] / 4, "SMAA smooths the box's edges: {} of {}", changed[0], edges[0]);
        // The plate stands 0.02 off the wall: its outline has a small bend in depth at a few corners of the stairs.
        assert!(changed[1] < edges[1] / 50, "without a depth step this color step is left alone: {} of {}", changed[1], edges[1]);
        assert_eq!(stray, 0, "only edge pixels change, to colors between the two");

        // With MSAA the plain edge pass runs.
        let (msaa, ..) = draw(false, true);
        let (both, ..) = draw(true, true);
        assert!(both != msaa, "SMAA over MSAA changes the picture");

        // smaa_auto: SMAA without MSAA, none with it.
        assert!(render(false, true, false).0 == smooth, "smaa_auto without MSAA draws as smaa = true");
        assert!(render(false, true, true).0 == msaa, "smaa_auto with MSAA draws as without SMAA");
    }

    #[test]
    fn world_pipelines_compile_on_metal() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            eprintln!("Skipping pipeline test on host without Metal");
            return;
        };
        assert_eq!(size_of::<Vertex>(), 112);
        let vertex = include_str!("../../world/standard.vert");
        let fragment = concat!(
            "#version 330 core\n",
            include_str!("../../world/standard.frag")
        );
        let depth = include_str!("../../world/shadow.frag");
        let mut main = Shader::new(&device, (vertex, fragment), false).unwrap();
        for mode in [Mode::Opaque, Mode::Alpha, Mode::Additive, Mode::Fade] {
            main.pipeline(&device, mode, 1).unwrap();
        }
        Shader::new(&device, (vertex, depth), false)
            .unwrap()
            .pipeline(&device, Mode::Shadow, 1)
            .unwrap();
        for (key, mode, receive) in [
            (gpu::ssr::KEY, Mode::Ssr, false),
            (gpu::ssr::DEPTH_MASK, Mode::Mask, false),
            (gpu::object_motion::KEY, Mode::Object, false),
            (gpu::volume_pass::RAY, Mode::Post, false),
            ((gpu::volume_pass::RAY.0, gpu::variant(gpu::volume_pass::RAY.1, 2, gpu::SPOTS)), Mode::Post, false),
            ((vertex, gpu::variant(fragment, 2, gpu::SPOTS | gpu::FADE | gpu::UV2 | gpu::SRGB | gpu::GLASS | gpu::SKY | gpu::CUTOUT)), Mode::Alpha, false),
            (gpu::finish::FINISH, Mode::Post, false),
            (gpu::finish::SHARPEN, Mode::Post, false),
            (depth_key((vertex, depth)), Mode::CameraDepth, false),
            ((vertex, fragment), Mode::Opaque, true),
        ] {
            Shader::new(&device, key, receive)
                .unwrap()
                .pipeline(&device, mode, 1)
                .unwrap();
        }
        Shader::new(&device, gpu::MOTION, false)
            .unwrap()
            .pipeline(&device, Mode::Post, 1)
            .unwrap();
    }
}

/// Managed canvases retain their own Skia context. Use exactly their device
/// and queue so the resolve and Skia reads are ordered without a CPU fence.
#[cfg(feature = "net-world")]
pub(crate) struct MetalHost {
    context: Context,
    renderer: Renderer,
    output: Option<Texture>,
    pub(crate) failed: bool,
}

#[cfg(feature = "net-world")]
impl MetalHost {
    pub(crate) unsafe fn new(device: *const c_void, queue: *const c_void) -> Option<Self> {
        if device.is_null() || queue.is_null() {
            return None;
        }
        let context = unsafe { Context::from_handles(device, queue, 0) }?;
        if Retained::as_ptr(&context.queue.device()).cast::<c_void>() != device {
            return None;
        }
        let renderer = Renderer::new(&context).ok()?;
        Some(Self {
            context,
            renderer,
            output: None,
            failed: false,
        })
    }

    // Host lookup is thread-local and the retained queue needs no GL-style activation.
    pub(crate) fn is_current(&self) -> bool {
        true
    }
    pub(crate) fn cancel_queue(&mut self) {
        self.renderer.cancel_warm();
    }
    pub(crate) fn poll_queue(&mut self, w: &World3D) -> Result<crate::world::ShaderWarmup> {
        self.renderer.warm(&self.context, w)
    }
    pub(crate) fn frame(
        &mut self,
        w: &World3D,
        size: ISize,
        aspect: f32,
        stats: &mut Stats,
    ) -> Result<*const c_void> {
        self.renderer.prepare_states(&self.context, w);
        let tex = self.renderer.frame(&self.context, w, size, aspect, stats)?;
        let ptr = Retained::as_ptr(&tex).cast::<c_void>();
        self.output = Some(tex);
        Ok(ptr)
    }
}
fn world_samples(c: &Context, w: &World3D) -> usize {
    match w.requested_samples() {
        4 => (c.max as usize).clamp(1, 4),
        2 if c.device().supportsTextureSampleCount(2) => 2,
        _ => 1,
    }
}

/// SMAA's edge pass: with the depth help where the main pass keeps its one-sample depth.
fn smaa_edge(depth: bool) -> Key {
    if depth && !crate::render::debug_flag("smaaluma") { gpu::smaa::EDGE_DEPTH } else { gpu::smaa::STAGES[0] }
}

/// SMAA's area and search tables, their red / green channels as RGBA8: it reads .rg and .r.
fn smaa_tables(d: &ProtocolObject<dyn objc2_metal::MTLDevice>) -> Result<[Texture; 2]> {
    let rgba = |data: &[u8], channels: usize| data.chunks_exact(channels).flat_map(|t| [t[0], if channels > 1 { t[1] } else { 0 }, 0, 0]).collect::<Vec<u8>>();
    Ok([
        alloc(upload_rgba(d, None, &rgba(gpu::smaa::AREA, 2), 160, 560))?,
        alloc(upload_rgba(d, None, &rgba(gpu::smaa::SEARCH, 1), 64, 16))?,
    ])
}

impl Renderer {
    /// Every program and pipeline a frame of `w` can ask for, each once, and whether it copies its
    /// main pass's kept depth.
    fn wanted(w: &World3D, samples: usize) -> (Vec<(Key, Mode, usize, bool)>, bool) {
        let mut list = Vec::new();
        let mut known = std::collections::HashSet::new();
        let mut build = |key: Key, mode: Mode, samples: usize, receive: bool| {
            if known.insert((ProgramId::from(key), mode, samples, receive)) {
                list.push((key, mode, samples, receive));
            }
        };
        let ssr = w.feature_enabled(crate::world::WorldFeatures3D::SSR) && w.screen_reflections.is_some();
        let moving = gpu::object_motion::History::requested(w);
        let fog = w.volume_settings().is_some();
        let fx = w.finishing();
        let ambient = w.active_ambient().is_some();
        // The main image of an HDR frame, and what is copied from it.
        let float = if w.active_hdr() { FLOAT } else { 0 };
        let main = samples | float;
        let depth = ssr || moving || fog || fx.is_some_and(|f| f.blur_pixels > 0.)
            || w.materials.iter().any(|m| gpu::fades(m) != 0);
        let secondary = w.mirror_y.is_some() || ssr || w.active_probe().is_some();
        let receives = |m: &crate::world::Material3D| {
            w.active_probe().is_some()
                && m.probe_strength > 0.
                && m.shading == crate::world::Shading::MetallicRoughness
        };
        let mut seen = std::collections::HashSet::new();
        for (mat, casts_shadow, skinned) in gpu::material_uses(w) {
            // Many nodes share a material.
            if !seen.insert((std::ptr::from_ref(mat), casts_shadow, skinned)) {
                continue;
            }
            let own = gpu::skinned(gpu::material_key(w, mat, false), skinned);
            // The view's own shadow filter, then the 4 and 9 taps ahead.
            for key in std::iter::once(own).chain(gpu::shadow_grids_ahead(w, own.1).map(|fs| (own.0, fs))) {
                build(key, mat.blend.into(), main, false);
                if receives(mat) {
                    build(key, mat.blend.into(), main, true);
                }
                if secondary && main != 1 {
                    build(key, mat.blend.into(), 1, false);
                }
            }
            let shadow = gpu::skinned(gpu::material_key(w, mat, true), skinned);
            if casts_shadow {
                build(shadow, Mode::Shadow, 1, false);
            }
            if (depth || (ambient && mat.blend == Blend::Opaque && mat.depth_test)) && mat.depth_write {
                build(depth_key(shadow), Mode::CameraDepth, 1, false);
            }
        }
        for (id, skinned) in gpu::fade_materials(w) {
            let mat = &w.materials[id.0];
            let key = gpu::skinned(gpu::material_key(w, mat, false), skinned);
            build(key, Mode::Fade, main, false);
            if receives(mat) {
                build(key, Mode::Fade, main, true);
            }
            if secondary && main != 1 {
                build(key, Mode::Fade, 1, false);
            }
        }
        let skins: &[bool] = if w.skins.is_empty() { &[false] } else { &[false, true] };
        if ssr {
            for skinned in skins {
                build(gpu::skinned(gpu::ssr::KEY, *skinned), Mode::Ssr, 1 | float, false);
                build(gpu::skinned(gpu::ssr::DEPTH_MASK, *skinned), Mode::Mask, 1 | float, false);
            }
        }
        if moving {
            for skinned in skins {
                build(gpu::skinned(gpu::object_motion::KEY, *skinned), Mode::Object, 1 | float, false);
            }
        }
        if fog {
            build(gpu::ray_key(w), Mode::Post, 1, false);
        }
        if fx.is_some() || fog {
            build(gpu::finish::key(w), Mode::Post, 1, false);
            if fx.is_some_and(|f| f.bloom > 0.) {
                build(gpu::finish::key(w), Mode::Post, 1 | float, false);
            }
        }
        if ssr || moving || w.blurs_camera() {
            build(gpu::MOTION, Mode::Post, 1 | float, false);
        }
        if ambient {
            build(gpu::ambient::shade(), Mode::Post, 1, false);
            build(gpu::ambient::BLUR, Mode::Post, 1, false);
        }
        let smaa = w.smaa_on(samples as u32);
        if smaa {
            // As the frame asks for them: with SMAA the main pass keeps a one-sample depth.
            for key in [smaa_edge(samples == 1), gpu::smaa::STAGES[1], gpu::smaa::STAGES[2]] {
                build(key, Mode::Post, 1, false);
            }
        }
        if w.sharpening().is_some() {
            build(gpu::finish::SHARPEN, Mode::Post, 1, false);
        }
        (list, samples == 1 && (smaa || depth))
    }
    /// What of a frame of `w` is not made yet, one task per program.
    fn missing(&self, w: &World3D, samples: usize) -> Vec<Task> {
        let (wanted, copies_depth) = Self::wanted(w, samples);
        let mut tasks = Vec::new();
        let mut at = HashMap::new();
        for (key, mode, samples, receive) in wanted {
            let id: Id = (ProgramId::from(key), receive);
            let shader = self.shaders.get(&id);
            if shader.is_some_and(|s| s.pipes.contains_key(&(mode, samples))) || w.refused.has(key, receive) {
                continue;
            }
            let i = *at.entry(id).or_insert_with(|| {
                tasks.push(Task::Program(key, receive, shader.map(|s| (s.vs.clone(), s.fs.clone())), vec![]));
                tasks.len() - 1
            });
            if let Task::Program(.., pipes) = &mut tasks[i] {
                pipes.push((mode, samples));
            }
        }
        if copies_depth && self.depth_copy.is_none() {
            tasks.push(Task::DepthCopy);
        }
        tasks
    }
    /// Takes over what a finished job made. A program the render thread made meanwhile keeps its
    /// own pipelines and gets the ones it lacks.
    fn take(&mut self, mut job: Job, w: Option<&World3D>) -> Result<()> {
        let mut result = Ok(());
        for worker in std::mem::take(&mut job.workers) {
            let (made, status) = match worker.join() {
                Ok(sent) => sent.get(),
                Err(_) => (vec![], Err("a Metal shader worker panicked".to_string())),
            };
            result = result.and(status);
            for m in made {
                match m {
                    // Noted in `w`: what it belongs to goes without it (`refused.rs`).
                    Made::Refused(key, receive, e) => {
                        if let Some(w) = w {
                            let _ = w.refused.add(key, receive, &e);
                        }
                    }
                    Made::DepthCopy(p) => {
                        self.depth_copy.get_or_insert(p);
                    }
                    Made::Program(id, shader, pipes) => {
                        if let Some(shader) = shader {
                            self.shaders.entry(id).or_insert(shader);
                        }
                        if let Some(shader) = self.shaders.get_mut(&id) {
                            for (k, p) in pipes {
                                shader.pipes.entry(k).or_insert(p);
                            }
                        }
                    }
                }
            }
        }
        result
    }
    /// The small fixed images `w`'s effects read, so that their first frame does not make them.
    fn fixed_images(&mut self, c: &Context, w: &World3D) -> Result<()> {
        if w.smaa_on(world_samples(c, w) as u32) && self.smaa_tables.is_none() {
            self.smaa_tables = Some(smaa_tables(c.device())?);
        }
        if w.volume_settings().is_some() && self.noise.is_none() {
            self.noise = Some(alloc(upload_rgba(c.device(), None, &gpu::volume_pass::noise_bytes(), 128, 128))?);
        }
        Ok(())
    }
    /// Ends a warm-up the app gave up. Never waits.
    fn cancel_warm(&mut self) {
        if let Some(job) = &self.warming {
            job.cancel();
            if job.finished() {
                let job = self.warming.take().unwrap();
                let _ = self.take(job, None);
            }
        }
    }
    /// Makes on workers what a frame of `w` needs. Call it every frame until it is complete.
    fn warm(&mut self, c: &Context, w: &World3D) -> Result<crate::world::ShaderWarmup> {
        if let Some(job) = &self.warming {
            if !job.finished() {
                return Ok(job.status());
            }
            let job = self.warming.take().unwrap();
            self.take(job, Some(w))?;
        }
        // Listed again: the app may have changed the world since, or the job was a cancelled one.
        let tasks = self.missing(w, world_samples(c, w));
        if !tasks.is_empty() {
            // Metal compiles only a few shaders at a time and the rest wait. In the first frame
            // Skia makes the interface's shaders too, and the frame waits for them: behind the
            // long ones of a world it took 0.7 s on an iPhone 16 Pro. So the workers start one
            // frame later.
            if !std::mem::replace(&mut self.warm_asked, true) {
                let total = tasks.iter().map(|t| if let Task::Program(.., pipes) = t { pipes.len() } else { 1 }).sum();
                return Ok(crate::world::ShaderWarmup { ready: 0, total, complete: false, parallel: true });
            }
            // Nothing else draws under a loading screen: use the cores, one stays for the app.
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            let job = Job::start(&c.queue.device(), tasks, (cores - 1).min(4))?;
            let status = job.status();
            self.warming = Some(job);
            return Ok(status);
        }
        self.fixed_images(c, w)?;
        let total = Self::wanted(w, world_samples(c, w)).0.len();
        Ok(crate::world::ShaderWarmup { ready: total, total, complete: true, parallel: true })
    }
    /// `World3D::prepare_state`: what the first waiting state lacks is made on one worker while
    /// the live world draws. One state at a time, in the order asked.
    fn prepare_states(&mut self, c: &Context, w: &World3D) {
        use crate::world::PreparedStage::{Building, Late, Listing, Ready};
        w.prepares_states.set(Some(true));
        let late = |id: u64, e: String| {
            fail!("Add3D World3D: a prepared state could not be built: {e}");
            if let Some(p) = w.prepared.borrow_mut().iter_mut().find(|p| p.id == id) {
                p.stage = Late;
            }
        };
        if let Some((id, job)) = &self.building {
            if !job.finished() {
                return;
            }
            let id = *id;
            let (_, job) = self.building.take().unwrap();
            if let Err(e) = self.take(job, Some(w)) {
                late(id, e);
            } else if let Some(p) = w.prepared.borrow_mut().iter_mut().find(|p| p.id == id && p.stage == Building) {
                p.stage = Ready;
            }
        }
        let samples = world_samples(c, w);
        let key = (samples as u32, w.smaa_on(samples as u32), c.epoch, 0, 0);
        let mut list = w.prepared.borrow_mut();
        list.retain(|p| p.owner.strong_count() > 0);
        for p in list.iter_mut() {
            // Building without a job: the device was lost and this renderer is new.
            if p.stage == Building {
                p.stage = Listing;
                p.asked = std::time::Instant::now();
            }
            p.check_limit();
        }
        // A state listed for other samples, smoothing or device is listed again.
        let Some(p) = list.iter_mut().find(|p| p.stage == Listing || p.key.is_some_and(|k| k != key)) else { return };
        let Some(copy) = p.copy.as_ref() else { return };
        if p.stage != Listing {
            p.asked = std::time::Instant::now();
        }
        p.key = Some(key);
        let id = p.id;
        let tasks = self.missing(copy, world_samples(c, copy));
        let started = self.fixed_images(c, copy).and_then(|_| {
            if tasks.is_empty() { Ok(None) } else { Job::start(&c.queue.device(), tasks, 1).map(Some) }
        });
        p.stage = if matches!(started, Ok(Some(_))) { Building } else { Ready };
        drop(list);
        match started {
            Ok(job) => self.building = job.map(|j| (id, j)),
            Err(e) => late(id, e),
        }
    }
    /// `warm` to its end.
    #[cfg(any(test, feature = "metal-bench"))]
    fn warm_now(&mut self, c: &Context, w: &World3D) -> Result<crate::world::ShaderWarmup> {
        loop {
            let status = self.warm(c, w)?;
            if status.complete {
                return Ok(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
