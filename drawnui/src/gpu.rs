//! The only module that names the Skia GPU engine. Controls see `Canvas`, `Image`, `Picture`;
//! another engine (Graphite) changes this file and a host, nothing else.

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use skia_safe::gpu::gl::FramebufferInfo;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use skia_safe::gpu::mtl;
use std::sync::atomic::{AtomicU64, Ordering};

use skia_safe::{
    AlphaType, Canvas, ColorType, ISize, IRect, Image, ImageInfo, Surface,
    gpu::{self, BackendAPI, Budgeted, DirectContext, SurfaceOrigin},
    surfaces,
};

/// See `Gpu::last_vulkan_handles`.
static LAST_VULKAN: std::sync::Mutex<Option<VulkanHandles>> = std::sync::Mutex::new(None);

pub struct Gpu {
    /// `None` = CPU raster (headless tests).
    ctx: Option<DirectContext>,
    epoch: u32,
    /// Skia's resource cache budget applied to `ctx` (`set_gpu_resource_cache_bytes`); 0: none yet.
    cache_budget: u64,
    /// `frame_serial` was asked in this frame: its submit reports when the GPU finished it.
    tracked: Option<u64>,
    /// The Vulkan objects the context was made on (Android).
    vulkan: Option<VulkanHandles>,
    /// The Metal device and command queue the context was made on (macOS, iOS).
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    metal: Option<(mtl::Handle, mtl::Handle)>,
    /// Where the context's GL functions are (desktop and Android GL; the web links them).
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    gl_loader: Option<std::rc::Rc<dyn Fn(&str) -> *const std::ffi::c_void>>,
    /// Makes the GL worker (`gl_worker`) the first time it is asked for; the host's.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    gl_worker_maker: Option<Box<dyn Fn(u32) -> Option<GlWorker>>>,
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    gl_worker: std::cell::OnceCell<Option<GlWorker>>,
}

/// What a GL worker job gets: loads a GL function of the worker's context by name.
pub type GlLoad<'a> = &'a dyn Fn(&str) -> *const std::ffi::c_void;
type GlJob = (Box<dyn FnOnce(GlLoad<'_>) + Send>, std::sync::Arc<std::sync::atomic::AtomicU8>);

/// A thread with a GL context of its own in the share group of the frame's context
/// (`Gpu::gl_worker`): GL work too slow for a frame (compiling and linking shader programs,
/// uploading big buffers) runs there, and what it makes is used by the frame's context once its
/// ticket is done. Jobs run one at a time, in the order submitted, and never touch Skia.
pub struct GlWorker {
    jobs: std::sync::mpsc::Sender<GlJob>,
    epoch: u32,
}

/// A job of a `GlWorker`.
pub struct GlTicket {
    /// 0 waiting or running, 1 done (finished on the GPU), 2 never ran (the worker is gone).
    state: std::sync::Arc<std::sync::atomic::AtomicU8>,
    epoch: u32,
}

impl GlWorker {
    /// A worker running the jobs it receives on its thread; `jobs` feeds it.
    #[cfg_attr(any(target_os = "macos", target_os = "ios", target_os = "emscripten"), allow(dead_code))]
    pub(crate) fn new(jobs: std::sync::mpsc::Sender<GlJob>, epoch: u32) -> Self {
        Self { jobs, epoch }
    }

    /// Runs `job` on the worker with its context current; `load` gives its GL functions. Objects
    /// the job makes (programs, shaders, buffers, textures) can be used on the frame's context once
    /// the ticket `is_done`: the worker waits for the GPU to finish the job first (glFinish).
    pub fn submit(&self, job: impl FnOnce(GlLoad<'_>) + Send + 'static) -> GlTicket {
        let state = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        if self.jobs.send((Box::new(job), state.clone())).is_err() {
            state.store(2, std::sync::atomic::Ordering::Release);
        }
        GlTicket { state, epoch: self.epoch }
    }

    /// The GPU context epoch the worker shares objects with (`Gpu::epoch`).
    pub fn epoch(&self) -> u32 {
        self.epoch
    }
}

impl GlTicket {
    /// The job ran and the GPU finished it: its objects can be used (when `epoch` is still the
    /// context's). Cheap: poll it after frames.
    pub fn is_done(&self) -> bool {
        self.state.load(std::sync::atomic::Ordering::Acquire) == 1
    }

    /// The job never ran: the worker went away with its context, or its context could not be made
    /// current on this driver. Do the work on the frame's context instead.
    pub fn is_lost(&self) -> bool {
        self.state.load(std::sync::atomic::Ordering::Acquire) == 2
    }

    /// The GPU context epoch the job's objects belong to; another `Gpu::epoch` means they died with
    /// the old context.
    pub fn epoch(&self) -> u32 {
        self.epoch
    }
}

/// A worker whose context never became current: every job it is given reports lost.
#[cfg_attr(any(target_os = "macos", target_os = "ios", target_os = "emscripten"), allow(dead_code))]
pub(crate) fn lose_gl_jobs(jobs: std::sync::mpsc::Receiver<GlJob>) {
    for (_, state) in jobs {
        state.store(2, std::sync::atomic::Ordering::Release);
    }
}

/// The worker thread's loop: each job with the context current, glFinish, then its ticket done.
/// Jobs left when the worker is dropped are dropped too, their tickets lost.
#[cfg_attr(any(target_os = "macos", target_os = "ios", target_os = "emscripten"), allow(dead_code))]
pub(crate) fn run_gl_jobs(jobs: std::sync::mpsc::Receiver<GlJob>, load: GlLoad<'_>) {
    let finish = load("glFinish");
    // SAFETY: glFinish of the current context, `void glFinish(void)`.
    let finish: Option<unsafe extern "system" fn()> = (!finish.is_null()).then(|| unsafe { std::mem::transmute(finish) });
    for (job, state) in jobs {
        job(load);
        if let Some(finish) = finish {
            unsafe { finish() };
        }
        state.store(1, std::sync::atomic::Ordering::Release);
    }
}

/// The GPU API a context draws with (`Gpu::backend`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GpuApi {
    /// OpenGL, OpenGL ES, WebGL2.
    Gl,
    Vulkan,
    Metal,
}

/// The target of a GL texture to import (`Gpu::import_gl_texture`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GlTarget {
    /// GL_TEXTURE_2D.
    Texture2D,
    /// GL_TEXTURE_EXTERNAL_OES: an Android camera or video frame (read only, no mipmaps).
    ExternalOes,
}

/// The Vulkan objects Skia draws with (`Gpu::vulkan_handles`), as raw handles: `VkInstance`,
/// `VkPhysicalDevice`, `VkDevice`, `VkQueue` and its family, and what the device was made with
/// for importing camera and video frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VulkanHandles {
    pub instance: u64,
    pub physical_device: u64,
    pub device: u64,
    pub queue: u64,
    pub queue_family: u32,
    /// VK_ANDROID_external_memory_android_hardware_buffer (with VK_EXT_queue_family_foreign)
    /// is enabled: AHardwareBuffers can be imported as images.
    pub hardware_buffers: bool,
    /// The device has the samplerYcbcrConversion feature on, and Skia knows it: images with a
    /// YCbCr conversion (camera frames in the device's own format) can be drawn.
    pub sampler_ycbcr_conversion: bool,
    /// The device has the samplerAnisotropy feature on: samplers may filter anisotropically.
    pub sampler_anisotropy: bool,
}

/// Frame serials of every context of the process: the next one, and the newest the GPU finished.
// ponytail: one counter for the process (one window); a serial travels as the finished proc's
// context pointer, 32 bits on 32-bit targets (two years of frames at 60 Hz).
static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);
/// `Ui::gpu_reorder`: desktop GL contexts made from now on let Skia reorder GPU work.
static GL_REORDER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_gl_reorder(on: bool) {
    GL_REORDER.store(on, Ordering::Relaxed);
}
static COMPLETED_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Skia's finished proc: the GPU ran the frame whose serial is `context`.
unsafe extern "C" fn frame_finished(context: *mut std::ffi::c_void) {
    COMPLETED_SERIAL.fetch_max(context as usize as u64, Ordering::AcqRel);
}

/// A flush that reports through `frame_finished` when the GPU ran it (`serial`), and signals
/// `semaphores` (Vulkan presenting) when given. rust-skia keeps `FlushInfo`'s callback fields
/// private: the info is built as Skia's own struct, which `FlushInfo` is a transparent copy of.
fn flush_info(serial: Option<u64>, semaphores: Option<&mut [gpu::BackendSemaphore]>) -> gpu::FlushInfo {
    const _: () = assert!(std::mem::size_of::<gpu::FlushInfo>() == std::mem::size_of::<skia_bindings::GrFlushInfo>());
    let mut info = gpu::FlushInfo::default();
    if let Some(semaphores) = semaphores {
        // SAFETY: the semaphores outlive the flush the info goes to (the caller's array).
        unsafe { info.set_signal_semaphores(semaphores) };
    }
    if let Some(serial) = serial {
        // SAFETY: FlushInfo is `native_transmutable` with GrFlushInfo: same fields, same layout
        // (the size is checked above).
        let raw = unsafe { &mut *(&mut info as *mut gpu::FlushInfo).cast::<skia_bindings::GrFlushInfo>() };
        raw.fFinishedProc = Some(frame_finished);
        raw.fFinishedContext = serial as usize as *mut std::ffi::c_void;
    }
    info
}

impl Gpu {
    fn with(ctx: Option<DirectContext>, epoch: u32) -> Self {
        Self {
            ctx,
            epoch,
            cache_budget: 0,
            tracked: None,
            vulkan: None,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            metal: None,
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            gl_loader: None,
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            gl_worker_maker: None,
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            gl_worker: std::cell::OnceCell::new(),
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn new_gl(interface: gpu::gl::Interface) -> Option<Self> {
        #[allow(unused_mut)]
        let mut options = gpu::ContextOptions::new();
        // Desktop GL (Windows, Linux): Skia keeps its GPU work in the order it was drawn, as Chrome
        // runs it, unless the app asked for reordering (`Ui::gpu_reorder`). Reordered, a desktop GL
        // driver left stale pixels in Image caches recorded in the same frame while their size
        // kept changing.
        #[cfg(not(any(target_os = "android", target_os = "emscripten")))]
        if !GL_REORDER.load(Ordering::Relaxed) {
            options.reduce_ops_task_splitting = skia_safe::gpu::ganesh::context_options::Enable::No;
        }
        let ctx = gpu::direct_contexts::make_gl(interface, Some(&options))?;
        Some(Self::with(Some(ctx), 0))
    }

    /// No GPU: every surface is CPU memory.
    pub fn raster() -> Self {
        Self::with(None, 0)
    }

    /// Wraps the default framebuffer of the current GL context.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn window_surface(&mut self, width: i32, height: i32, samples: usize, stencil: usize) -> Option<Surface> {
        // Larger than the GPU renders to (a window stretched far past the screen): no surface, no
        // frame, until it is smaller again. Wrapping the window's framebuffer does not check it,
        // and drawing past the limit ended the app inside the driver.
        let max = self.ctx.as_mut()?.max_render_target_size();
        if width > max || height > max {
            return None;
        }
        let fb = FramebufferInfo {
            fboid: 0,
            format: gpu::gl::Format::RGBA8.into(),
            ..Default::default()
        };
        let target = gpu::backend_render_targets::make_gl((width, height), samples, stencil, fb);
        gpu::surfaces::wrap_backend_render_target(
            self.ctx.as_mut()?,
            &target,
            SurfaceOrigin::BottomLeft,
            ColorType::RGBA8888,
            None,
            None,
        )
    }

    /// Offscreen surface for image caches, on the same engine as the window.
    pub fn offscreen(&mut self, width: i32, height: i32) -> Option<Surface> {
        let info = ImageInfo::new_n32_premul((width, height), None);
        match &mut self.ctx {
            Some(ctx) => gpu::surfaces::render_target(ctx, Budgeted::Yes, &info, None, SurfaceOrigin::TopLeft, None, false, None),
            None => surfaces::raster(&info, None, None),
        }
    }

    /// Offscreen surface for a cache of any size: on the GPU when it fits the largest texture the
    /// GPU makes, else a bitmap in memory, which Skia draws onto the GPU canvas in tiles (as
    /// DrawnUI's Image cache, a bitmap of any size).
    /// Skia's resource cache budget (`set_gpu_resource_cache_bytes`) for the screen, set when it
    /// changes: the context's first frame, a new screen size, a new setting. 0 leaves Skia's own.
    fn apply_cache_budget(&mut self) {
        let budget = crate::resolve_gpu_resource_cache_bytes(crate::screen_pixels());
        if budget == self.cache_budget {
            return;
        }
        self.cache_budget = budget;
        if let Some(ctx) = &mut self.ctx
            && budget > 0
        {
            ctx.set_resource_cache_limit(budget as usize);
        }
    }

    pub(crate) fn cache_surface(&mut self, width: i32, height: i32) -> Option<Surface> {
        let max = self.ctx.as_mut().map_or(i32::MAX, |ctx| ctx.max_render_target_size());
        if width > max || height > max {
            return surfaces::raster(&ImageInfo::new_n32_premul((width, height), None), None, None);
        }
        self.offscreen(width, height)
    }

    pub fn snapshot(&mut self, surface: &mut Surface, subset: Option<IRect>) -> Option<Image> {
        match subset {
            Some(rect) => surface.image_snapshot_with_bounds(rect),
            None => Some(surface.image_snapshot()),
        }
    }

    /// A copy of what `canvas` shows inside `bounds` (device pixels), cut to its surface: the
    /// window, or the offscreen surface of an Image cache being recorded. Returns the copy and
    /// the part of `bounds` it covers. `None` while a picture is recorded (no surface) or when
    /// `bounds` is off the surface. On the GPU it is a texture copy inside the frame's commands.
    pub(crate) fn snapshot_canvas(&mut self, canvas: &Canvas, bounds: IRect) -> Option<(Image, IRect)> {
        // SAFETY: the surface is only read, and dropped before the canvas draws again.
        let mut surface = unsafe { canvas.surface() }?;
        let bounds = IRect::intersect(&bounds, &IRect::from_wh(surface.width(), surface.height()))?;
        Some((surface.image_snapshot_with_bounds(bounds)?, bounds))
    }

    /// Waits until the GPU ran what was submitted.
    #[cfg(not(target_os = "emscripten"))]
    pub(crate) fn finish(&mut self) {
        if let Some(ctx) = &mut self.ctx {
            ctx.submit(Some(gpu::SyncCpu::Yes));
        }
    }

    pub(crate) fn end_frame(&mut self, surface: &mut Surface) {
        self.apply_cache_budget();
        let tracked = self.tracked.take();
        let Some(ctx) = &mut self.ctx else { return };
        match tracked {
            None => ctx.flush_and_submit_surface(surface, None),
            Some(serial) => {
                ctx.flush_surface_with_access(surface, surfaces::BackendSurfaceAccess::NoAccess, &flush_info(Some(serial), None));
                ctx.submit(gpu::SubmitInfo::default());
            }
        }
    }

    /// Changes when the context is recreated; caches made under an older epoch are dead.
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// The context for the window after `lost`'s was lost: the next epoch, so what was made on
    /// the old one is known dead (`Ui` drops it on the next frame). The old one is abandoned.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn new_gl_after(interface: gpu::gl::Interface, lost: &mut Gpu) -> Option<Self> {
        // No GL call on the lost context: its objects are gone with it.
        if let Some(ctx) = &mut lost.ctx {
            ctx.abandon();
        }
        let mut gpu = Self::new_gl(interface)?;
        gpu.epoch = lost.epoch.wrapping_add(1);
        Some(gpu)
    }

    /// A Metal context on the window's device and command queue.
    ///
    /// SAFETY: `device` is an `MTLDevice` and `queue` an `MTLCommandQueue` of it; both outlive
    /// the context.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(crate) unsafe fn new_metal(device: mtl::Handle, queue: mtl::Handle) -> Option<Self> {
        let backend = unsafe { mtl::BackendContext::new(device, queue) };
        let ctx = gpu::direct_contexts::make_metal(&backend, None)?;
        Some(Self { metal: Some((device, queue)), ..Self::with(Some(ctx), 0) })
    }

    /// The Metal context after `lost`'s was lost: the next epoch, as `new_gl_after`.
    ///
    /// SAFETY: as `new_metal`.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(crate) unsafe fn new_metal_after(device: mtl::Handle, queue: mtl::Handle, lost: &mut Gpu) -> Option<Self> {
        if let Some(ctx) = &mut lost.ctx {
            ctx.abandon();
        }
        let mut gpu = unsafe { Self::new_metal(device, queue) }?;
        gpu.epoch = lost.epoch.wrapping_add(1);
        Some(gpu)
    }

    /// Wraps the texture of a layer's drawable (BGRA8Unorm) for one frame.
    ///
    /// SAFETY: `texture` is an `MTLTexture` that outlives the surface.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(crate) unsafe fn drawable_surface(&mut self, texture: mtl::Handle, width: i32, height: i32) -> Option<Surface> {
        let info = unsafe { mtl::TextureInfo::new(texture) };
        let target = gpu::backend_render_targets::make_mtl((width, height), &info);
        gpu::surfaces::wrap_backend_render_target(self.ctx.as_mut()?, &target, SurfaceOrigin::TopLeft, ColorType::BGRA8888, None, None)
    }

    /// A Vulkan context on a device the host made (Android). `instance_proc` and `device_proc`
    /// find the instance's and the device's functions (vkGetInstanceProcAddr,
    /// vkGetDeviceProcAddr); `version` is the API version the device is used at.
    ///
    /// SAFETY: the handles are a live instance, one of its physical devices, a device made on it
    /// and a queue of that device's `family`; all outlive the context.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn new_vulkan(
        instance: u64,
        physical: u64,
        device: u64,
        queue: u64,
        family: u32,
        version: u32,
        instance_proc: &dyn Fn(u64, *const std::ffi::c_char) -> *const std::ffi::c_void,
        device_proc: &dyn Fn(u64, *const std::ffi::c_char) -> *const std::ffi::c_void,
        instance_extensions: &[&str],
        device_extensions: &[&str],
        ycbcr: bool,
        anisotropy: bool,
        device_features: *const std::ffi::c_void,
        lost: Option<&mut Gpu>,
    ) -> Option<Self> {
        use gpu::vk;
        let get_proc = |of: vk::GetProcOf| match of {
            vk::GetProcOf::Instance(instance, name) => instance_proc(instance as u64, name),
            vk::GetProcOf::Device(device, name) => device_proc(device as u64, name),
        };
        let mut backend = unsafe {
            vk::BackendContext::new_builder(
                instance as vk::Instance,
                physical as vk::PhysicalDevice,
                device as vk::Device,
                (queue as vk::Queue, family as usize),
                &get_proc,
                Some(vk::Version::from(version)),
            )
            .with_extensions(instance_extensions, device_extensions)
            .build()
        };
        // The features the device was made with (the YCbCr sampler): without them Skia assumes
        // none and cannot draw YCbCr images. SAFETY: the caller's chain outlives the context's making.
        unsafe { backend.set_device_features2(device_features) };
        let ctx = gpu::direct_contexts::make_vulkan(&backend, None)?;
        let epoch = match lost {
            Some(lost) => {
                if let Some(ctx) = &mut lost.ctx {
                    ctx.abandon();
                }
                lost.epoch.wrapping_add(1)
            }
            None => 0,
        };
        let mut gpu = Self::with(Some(ctx), epoch);
        let handles = VulkanHandles {
            instance,
            physical_device: physical,
            device,
            queue,
            queue_family: family,
            hardware_buffers: device_extensions.contains(&"VK_ANDROID_external_memory_android_hardware_buffer"),
            sampler_ycbcr_conversion: ycbcr,
            sampler_anisotropy: anisotropy,
        };
        gpu.vulkan = Some(handles);
        if let Ok(mut last) = LAST_VULKAN.lock() {
            *last = Some(handles);
        }
        Some(gpu)
    }

    /// Wraps a swapchain image (Vulkan, Android) as the window's surface; kept for the image's
    /// life, Skia follows its layout.
    ///
    /// SAFETY: `image` is a `VkImage` of the context's device, of `usage`, that outlives the surface.
    #[cfg(target_os = "android")]
    pub(crate) unsafe fn vulkan_surface(&mut self, image: u64, rgba: bool, usage: u32, width: i32, height: i32) -> Option<Surface> {
        use gpu::vk;
        let (format, color) = if rgba { (vk::Format::R8G8B8A8_UNORM, ColorType::RGBA8888) } else { (vk::Format::B8G8R8A8_UNORM, ColorType::BGRA8888) };
        let mut info = unsafe {
            vk::ImageInfo::new(image as vk::Image, vk::Alloc::default(), vk::ImageTiling::OPTIMAL, vk::ImageLayout::UNDEFINED, format, 1, None, None, None, None)
        };
        info.image_usage_flags = usage;
        info.sample_count = 1;
        let target = gpu::backend_render_targets::make_vk((width, height), &info);
        gpu::surfaces::wrap_backend_render_target(self.ctx.as_mut()?, &target, SurfaceOrigin::TopLeft, color, None, None)
    }

    /// The GPU waits for `semaphore` (the swapchain image is free) before it draws more into
    /// `surface`.
    ///
    /// SAFETY: `semaphore` is a `VkSemaphore` of the device, signaled by an acquire, alive until
    /// the GPU waited on it.
    #[cfg(target_os = "android")]
    pub(crate) unsafe fn vulkan_wait(&mut self, surface: &mut Surface, semaphore: u64) -> bool {
        let wait = unsafe { gpu::backend_semaphores::make_vk(semaphore as gpu::vk::Semaphore) };
        surface.wait(&[wait], false)
    }

    /// Ends a Vulkan frame: the surface goes to the presentable layout, the commands are
    /// submitted and `semaphore` is signaled once they ran. False when nothing will signal it
    /// (presenting must then not wait on it).
    ///
    /// SAFETY: `semaphore` is an unsignaled `VkSemaphore` of the device.
    #[cfg(target_os = "android")]
    pub(crate) unsafe fn vulkan_flush(&mut self, surface: &mut Surface, semaphore: u64) -> bool {
        self.apply_cache_budget();
        let tracked = self.tracked.take();
        let Some(ctx) = &mut self.ctx else { return false };
        {
            let u = ctx.resource_cache_usage();
            crate::PROBE[5].store(u.resource_count as i64, Ordering::Relaxed);
            crate::PROBE[6].store(u.resource_bytes as i64, Ordering::Relaxed);
        }
        struct After<'a>(&'a mut DirectContext);
        impl Drop for After<'_> {
            fn drop(&mut self) {
                let u = self.0.resource_cache_usage();
                crate::PROBE[7].store(u.resource_count as i64, Ordering::Relaxed);
                crate::PROBE[8].store(u.resource_bytes as i64, Ordering::Relaxed);
                crate::PROBE[10].store(self.0.resource_cache_purgeable_bytes() as i64, Ordering::Relaxed);
                crate::PROBE[11].store(self.0.resource_cache_limit() as i64, Ordering::Relaxed);
            }
        }
        let after = After(ctx);
        let ctx = &mut *after.0;
        let mut signal = [unsafe { gpu::backend_semaphores::make_vk(semaphore as gpu::vk::Semaphore) }];
        let info = flush_info(tracked, Some(&mut signal));
        let submitted = ctx.flush_surface_with_access(surface, surfaces::BackendSurfaceAccess::Present, &info);
        ctx.submit(gpu::SubmitInfo::default());
        submitted == gpu::SemaphoresSubmitted::Yes
    }

    /// The API the context draws with; `None` on the CPU.
    pub fn backend(&self) -> Option<GpuApi> {
        match self.ctx.as_ref()?.backend() {
            BackendAPI::OpenGL => Some(GpuApi::Gl),
            BackendAPI::Vulkan => Some(GpuApi::Vulkan),
            BackendAPI::Metal => Some(GpuApi::Metal),
            _ => None,
        }
    }

    /// A GL texture made outside Skia (a camera or video frame), as an image to draw in this
    /// frame. `format` is the GL sized internal format (GL_RGBA8 = 0x8058); `color` how its
    /// pixels read. The texture is borrowed: keep it alive and unchanged until
    /// `completed_serial` reaches this frame's `frame_serial`. Made on another GL context, it
    /// must share objects with the window's. After own GL calls, `reset_gl_state`.
    ///
    /// # Safety
    ///
    /// `id` names a live texture of `target` on the current context, of `size` and `format`,
    /// that outlives every use of the image.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn import_gl_texture(&mut self, id: u32, target: GlTarget, format: u32, size: ISize, origin: SurfaceOrigin, color: ColorType) -> Option<Image> {
        let ctx = self.ctx.as_mut().filter(|ctx| ctx.backend() == BackendAPI::OpenGL)?;
        let target = match target {
            GlTarget::Texture2D => 0x0DE1,
            GlTarget::ExternalOes => 0x8D65,
        };
        let info = gpu::gl::TextureInfo { target, id, format, ..Default::default() };
        let texture = unsafe { gpu::backend_textures::make_gl((size.width, size.height), gpu::Mipmapped::No, info, "import") };
        gpu::images::borrow_texture_from(ctx, &texture, origin, color, AlphaType::Premul, None)
    }

    /// A Metal texture made outside Skia (a CVPixelBuffer through CVMetalTextureCache), as an
    /// image to draw in this frame. Borrowed: keep it alive until `completed_serial` reaches this
    /// frame's `frame_serial`.
    ///
    /// # Safety
    ///
    /// `texture` is an `id<MTLTexture>` of the context's device, of `size`, that outlives every
    /// use of the image.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub unsafe fn import_metal_texture(&mut self, texture: *const std::ffi::c_void, size: ISize, origin: SurfaceOrigin, color: ColorType) -> Option<Image> {
        let ctx = self.ctx.as_mut().filter(|ctx| ctx.backend() == BackendAPI::Metal)?;
        let info = unsafe { mtl::TextureInfo::new(texture as mtl::Handle) };
        let texture = unsafe { gpu::backend_textures::make_mtl((size.width, size.height), gpu::Mipmapped::No, &info, "import") };
        gpu::images::borrow_texture_from(ctx, &texture, origin, color, AlphaType::Premul, None)
    }

    /// A Vulkan image made outside Skia (an AHardwareBuffer imported on `vulkan_handles`'
    /// device, with its YCbCr conversion in `info`), as an image to draw in this frame. Borrowed:
    /// keep it alive until `completed_serial` reaches this frame's `frame_serial`.
    ///
    /// # Safety
    ///
    /// `info` describes a live `VkImage` of the context's device, of `size`, in the layout and
    /// queue family it states, that outlives every use of the image.
    #[cfg(target_os = "android")]
    pub unsafe fn import_vulkan_image(&mut self, info: &gpu::vk::ImageInfo, size: ISize, origin: SurfaceOrigin, color: ColorType) -> Option<Image> {
        let ctx = self.ctx.as_mut().filter(|ctx| ctx.backend() == BackendAPI::Vulkan)?;
        let texture = unsafe { gpu::backend_textures::make_vk((size.width, size.height), info, "import") };
        gpu::images::borrow_texture_from(ctx, &texture, origin, color, AlphaType::Premul, None)
    }

    /// The Metal device and command queue the context draws with (`id<MTLDevice>`,
    /// `id<MTLCommandQueue>`), for add-ons that draw with Metal themselves into a texture they
    /// then hand over with `import_metal_texture`. Work committed on this queue before the frame
    /// ends runs before Skia's work of that frame. `None` on other GPU APIs and on the CPU.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub fn metal_handles(&self) -> Option<(*const std::ffi::c_void, *const std::ffi::c_void)> {
        self.metal.filter(|_| self.ctx.is_some())
    }

    /// How the host makes a GL worker for this context (`gl_worker`), given the context's epoch.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn with_gl_worker_maker(mut self, make: Box<dyn Fn(u32) -> Option<GlWorker>>) -> Self {
        self.gl_worker_maker = Some(make);
        self
    }

    /// A thread with its own GL context in the share group of the frame's context, for GL work too
    /// slow for a frame (shader programs compiled and linked off the UI thread). Made the first
    /// time it is asked for (a context creation, then its thread starts on its own), and kept with
    /// this context; `None` where there is none: not GL (Metal, Vulkan, the CPU), the web, or a GL
    /// driver that refuses a shared context. Jobs report `is_lost` if the worker cannot start.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub fn gl_worker(&self) -> Option<&GlWorker> {
        self.gl_worker.get_or_init(|| self.gl_worker_maker.as_ref().and_then(|make| make(self.epoch))).as_ref()
    }

    /// Keeps where the context's GL functions are, for `gl_proc_address`.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn with_gl_loader(mut self, loader: std::rc::Rc<dyn Fn(&str) -> *const std::ffi::c_void>) -> Self {
        self.gl_loader = Some(loader);
        self
    }

    /// The address of a GL function of the context (`"glDrawElements"`), for add-ons that draw
    /// with GL themselves into a texture they hand over with `import_gl_texture` (then call
    /// `reset_gl_state`). Null when the context is not GL, or on the web, where the functions are
    /// linked in.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub fn gl_proc_address(&self, name: &str) -> *const std::ffi::c_void {
        match (&self.gl_loader, &self.ctx) {
            (Some(load), Some(ctx)) if ctx.backend() == BackendAPI::OpenGL => load(name),
            _ => std::ptr::null(),
        }
    }

    /// The Vulkan objects of the newest Vulkan context the host made, before any frame is drawn:
    /// for add-ons that prepare their pipelines on a thread of their own while the app starts (games
    /// compile their shaders while loading). `None` until a Vulkan context exists.
    pub fn last_vulkan_handles() -> Option<VulkanHandles> {
        LAST_VULKAN.lock().ok().and_then(|last| *last)
    }

    /// The Vulkan objects the context draws with (Android on Vulkan); `None` elsewhere.
    pub fn vulkan_handles(&self) -> Option<VulkanHandles> {
        self.vulkan
    }

    /// Tells Skia that GL state changed outside it (bound textures, programs, framebuffers):
    /// call after own GL calls while painting.
    pub fn reset_gl_state(&mut self) {
        if let Some(ctx) = &mut self.ctx {
            ctx.reset(None);
        }
    }

    /// The serial of the frame being drawn. Asking for it makes the frame report when the GPU
    /// finished it (`completed_serial`); frames nobody asks about report nothing and cost
    /// nothing. Serials grow with every frame asked about.
    pub fn frame_serial(&mut self) -> u64 {
        *self.tracked.get_or_insert_with(|| NEXT_SERIAL.fetch_add(1, Ordering::Relaxed))
    }

    /// The newest frame serial whose GPU work finished: what that frame drew from a borrowed
    /// texture can be released or reused. Frames finish in order.
    pub fn completed_serial(&mut self) -> u64 {
        if let Some(ctx) = &mut self.ctx {
            ctx.check_async_work_completion();
        }
        COMPLETED_SERIAL.load(Ordering::Acquire)
    }

    /// No GPU, as `raster`, standing for a context made after `lost`'s (tests).
    pub fn raster_after(lost: &Gpu) -> Self {
        Self::with(None, lost.epoch.wrapping_add(1))
    }

    /// The context is lost (a GPU reset, a lost WebGL context): nothing drawn on it shows, it
    /// has to be made again.
    pub(crate) fn lost(&mut self) -> bool {
        self.ctx.as_mut().is_some_and(|ctx| ctx.abandoned())
    }

    /// Frees the GPU memory the context keeps for reuse (a closed window's context, parked).
    #[cfg(target_os = "android")]
    pub(crate) fn free_unused(&mut self) {
        if let Some(ctx) = &mut self.ctx {
            ctx.free_gpu_resources();
        }
    }

    /// A context kept from a closed window (Android Vulkan, `vulkan::Presenter`) for the next
    /// one: the next epoch, the handles `last_vulkan_handles` reports.
    #[cfg(target_os = "android")]
    pub(crate) fn reused(mut self) -> Self {
        self.epoch = self.epoch.wrapping_add(1);
        if let (Some(handles), Ok(mut last)) = (self.vulkan, LAST_VULKAN.lock()) {
            *last = Some(handles);
        }
        self
    }

    /// Frees the context's GPU objects and stops using it (the window closes).
    #[cfg(not(target_os = "emscripten"))]
    pub(crate) fn abandon(&mut self) {
        if let Some(ctx) = &mut self.ctx {
            ctx.release_resources_and_abandon();
        }
    }
}
