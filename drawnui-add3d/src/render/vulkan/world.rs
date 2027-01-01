//! World batches on Add3D's existing Vulkan context, render targets, submission slots and Skia imports.
#[path = "probe.rs"]
mod probe;
#[cfg(test)]
#[path = "world_tests.rs"]
mod tests;
use super::*;
use crate::render::vk_glsl::{self, Translated};
use crate::world::{PreparedStage, 
    Blend, Stats, Uniform, World3D,
    gpu::{self, Key, ProgramId},
    near_shadows,
};
use glam::Vec4;
use vk::{
    AccessFlags as A, DescriptorType as D, PipelineStageFlags as S, ShaderStageFlags as Stage,
};
type Result<T> = std::result::Result<T, String>;
fn ok<T>(r: Option<T>) -> Result<T> {
    r.ok_or_else(|| "Vulkan resource allocation failed".into())
}
fn check<T>(r: std::result::Result<T, vk::Result>) -> Result<T> {
    r.map_err(|e| format!("{e:?}"))
}
const ONE: vk::SampleCountFlags = vk::SampleCountFlags::TYPE_1;
const READ: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
#[derive(Hash, Eq, PartialEq, Clone, Copy)]
struct State {
    pass: vk::RenderPass,
    ms: vk::SampleCountFlags,
    depth: bool,
    mirror: bool,
    receive: bool,
    post: bool,
    cull: bool,
    test: bool,
    write: bool,
    bias: bool,
    blend: u8,
}
/// What `environmentMap` (0) and `environmentNext` (1) read: a sky, or the cube of `environment_hdr`.
fn sky_image<'a>(cube: &'a Option<(u64, Img)>, skies: &'a [(u64, Img)], w: &World3D, slot: usize) -> &'a Img {
    let sky = w.sky_slots().and_then(|s| s[slot]).and_then(|s| skies.iter().find(|t| t.0 == s.id));
    sky.map_or_else(|| &cube.as_ref().unwrap().1, |s| &s.1)
}

impl State {
    fn material(mut self, m: &crate::world::Material3D, fading: bool) -> Self {
        self.cull = !m.double_sided;
        self.test = self.depth || m.depth_test;
        self.write = self.depth || (!fading && m.depth_write);
        self.bias = !self.depth && m.polygon_offset.is_some();
        self.blend = if fading {
            3
        } else if self.depth || m.blend == Blend::Opaque {
            0
        } else if m.blend == Blend::Alpha {
            1
        } else {
            2
        };
        self
    }
}

type Programs = HashMap<(ProgramId, bool), Program>;
type Request = (Key, State);
/// What a prepared state's list is made for: samples, SMAA, device epoch, width, height.
type ListKey = (u32, bool, u32, i32, i32);

/// Milliseconds of a frame spent listing a prepared state (a slice of its nodes per frame).
const LIST_MS: f32 = 3.;

/// A short name of a program and its state for logs: a hash of each shader text and the state's switches.
fn describe(k: Key, st: &State) -> String {
    use std::hash::{Hash, Hasher};
    let h = |t: &str| { let mut x = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut x); x.finish() as u32 };
    format!("vs {:08x} fs {:08x} ms {} d{} m{} r{} p{} c{} t{} w{} b{} bl{} pass {:x}", h(k.0), h(k.1), st.ms.as_raw(),
        st.depth as u8, st.mirror as u8, st.receive as u8, st.post as u8, st.cull as u8, st.test as u8,
        st.write as u8, st.bias as u8, st.blend, ash::vk::Handle::as_raw(st.pass))
}

/// A program the driver did not take, whether it reads the probe, and why.
type NotBuilt = (Key, bool, String);

struct Warm {
    total: usize,
    ready: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    job: std::thread::JoinHandle<(Programs, Vec<(SpecId, State, vk::Pipeline)>, Vec<NotBuilt>, Result<()>)>,
}

impl Warm {
    /// Builds the requested programs and pipelines the render thread's map lacks on a worker with a
    /// map of its own; `finish` hands them over. The render thread keeps its map meanwhile.
    fn start(
        c: &Context,
        w: &World3D,
        programs: &Programs,
        requests: Vec<Request>,
    ) -> Result<Self> {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        };
        // Shader modules, layouts and pipelines belong to this device. Queue submission stays on
        // the render thread.
        let device = c.prep.dev.device.clone();
        let cache = c.prep.dev.cache;
        let pack = w.vulkan_pack;
        let ready = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (progress, cancelled) = (ready.clone(), stop.clone());
        let mut fresh = Vec::new();
        let mut more = Vec::new();
        for (key, state) in requests {
            let id = (ProgramId::from(key), state.receive);
            match programs.get(&id) {
                Some(p) if p.pipelines.contains_key(&state) => {}
                Some(p) => more.push((key, p.modules, p.layout, state)),
                None => fresh.push((key, state)),
            }
        }
        let total = fresh.len() + more.len();
        let job = std::thread::Builder::new()
            .name("world-vk".into())
            .spawn(move || {
                let mut own = Programs::new();
                let mut pipes = Vec::new();
                let mut refused = Vec::new();
                let tick = || {
                    if cancelled.load(Ordering::Relaxed) {
                        return Err("warm-up cancelled".to_string());
                    }
                    Ok(())
                };
                let result = fresh.into_iter().try_for_each(|(source, state)| {
                    tick()?;
                    if let Err(e) = pipeline(&mut own, &device, cache, pack, source, state) {
                        refused.push((source, state.receive, e));
                    }
                    progress.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }).and_then(|_| more.into_iter().try_for_each(|(source, modules, layout, state)| {
                    tick()?;
                    match make_pipeline(&device, cache, modules, layout, state) {
                        Ok(p) => pipes.push(((ProgramId::from(source), state.receive), state, p)),
                        Err(e) => refused.push((source, state.receive, e)),
                    }
                    progress.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }));
                (own, pipes, refused, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            total,
            ready,
            stop,
            job,
        })
    }

    fn report(&self, w: &World3D) {
        *w.warmup.borrow_mut() = Some(Ok(crate::world::ShaderWarmup {
            ready: self.ready.load(std::sync::atomic::Ordering::Relaxed),
            total: self.total,
            parallel: true,
            complete: false,
        }));
    }

    /// Hands over what is built; what the driver refused is noted in `w`.
    fn finish(self, programs: &mut Programs, d: &ash::Device, w: Option<&World3D>) -> Result<()> {
        let cancel = w.is_none();
        if cancel {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let (built, pipes, refused, status) = self
            .job
            .join()
            .map_err(|_| "Vulkan worker panicked".to_string())?;
        for (id, p) in built {
            // ponytail: a program the render thread made meanwhile keeps its own pipelines; this
            // one's go (a prepared state then builds those in play). Move them over if it shows.
            if programs.contains_key(&id) {
                p.destroy(d)
            } else {
                programs.insert(id, p);
            }
        }
        for (id, state, pipe) in pipes {
            match programs.get_mut(&id) {
                Some(p) if !p.pipelines.contains_key(&state) => {
                    p.pipelines.insert(state, pipe);
                }
                _ => unsafe { d.destroy_pipeline(pipe, None) },
            }
        }
        let Some(w) = w else { return Ok(()) };
        for (key, receive, e) in refused {
            refuse(w, key, receive, e)?;
        }
        status
    }
}

/// Notes a program the driver refused (`refused.rs`): `Ok` when only objects go without it or its
/// effect is off from now on, `Err` when the device itself is gone.
fn refuse(w: &World3D, key: Key, receive: bool, reason: String) -> Result<()> {
    if reason.contains("DEVICE_LOST") {
        return Err(reason);
    }
    let _ = w.refused.add(key, receive, &reason);
    Ok(())
}

fn pipeline<'a>(
    programs: &'a mut Programs,
    device: &ash::Device,
    cache: vk::PipelineCache,
    pack: &[u8],
    source: Key,
    state: State,
) -> Result<(&'a Program, vk::Pipeline)> {
    use std::collections::hash_map::Entry;
    let program = match programs.entry((ProgramId::from(source), state.receive)) {
        Entry::Occupied(e) => e.into_mut(),
        Entry::Vacant(e) => e.insert(Program::new(device, source, pack, state.receive)?),
    };
    let pipe = program.pipeline(device, cache, state)?;
    Ok((program, pipe))
}

struct Program {
    code: Translated,
    layouts: [vk::DescriptorSetLayout; 2],
    layout: vk::PipelineLayout,
    modules: [vk::ShaderModule; 2],
    pipelines: HashMap<State, vk::Pipeline>,
}
impl Program {
    fn new(d: &ash::Device, key: Key, pack: &[u8], receive: bool) -> Result<Self> {
        let code = vk_glsl::translate_with_pack(
            &gpu::world_fragment(key.0),
            &gpu::fragment_variant(key.1, receive),
            pack,
        )?;
        let mut layouts = [vk::DescriptorSetLayout::null(); 2];
        let mut modules = [vk::ShaderModule::null(); 2];
        let mut layout = vk::PipelineLayout::null();
        let mut create = || -> Result<()> {
            for (i, words) in [&code.vs, &code.fs].iter().enumerate() {
                modules[i] = check(unsafe {
                    d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(words), None)
                })?;
                let mut bindings = vec![];
                let mut add = |binding, ty| {
                    bindings.push(
                        vk::DescriptorSetLayoutBinding::default()
                            .binding(binding)
                            .descriptor_type(ty)
                            .descriptor_count(1)
                            .stage_flags(Stage::VERTEX | Stage::FRAGMENT),
                    )
                };
                if i == 0 {
                    for (j, b) in code.blocks.iter().enumerate() {
                        if b.size > 0 {
                            add(j as u32, D::UNIFORM_BUFFER)
                        }
                    }
                } else {
                    for t in &code.textures {
                        add(t.binding, D::SAMPLED_IMAGE);
                        add(t.binding + 1, D::SAMPLER)
                    }
                }
                layouts[i] = check(unsafe {
                    d.create_descriptor_set_layout(
                        &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                        None,
                    )
                })?;
            }
            layout = check(unsafe {
                d.create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts),
                    None,
                )
            })?;
            Ok(())
        };
        if let Err(e) = create() {
            unsafe {
                for m in modules {
                    d.destroy_shader_module(m, None)
                }
                for l in layouts {
                    d.destroy_descriptor_set_layout(l, None)
                }
            }
            return Err(e);
        }
        Ok(Self {
            code,
            layout,
            layouts,
            modules,
            pipelines: HashMap::new(),
        })
    }
    fn pipeline(
        &mut self,
        device: &ash::Device,
        cache: vk::PipelineCache,
        state: State,
    ) -> Result<vk::Pipeline> {
        if let Some(p) = self.pipelines.get(&state) {
            return Ok(*p);
        }
        let p = make_pipeline(device, cache, self.modules, self.layout, state)?;
        self.pipelines.insert(state, p);
        Ok(p)
    }
}
impl Program {
    fn destroy(self, d: &ash::Device) {
        unsafe {
            for (_, pipe) in self.pipelines {
                d.destroy_pipeline(pipe, None)
            }
            for m in self.modules {
                d.destroy_shader_module(m, None)
            }
            d.destroy_pipeline_layout(self.layout, None);
            for l in self.layouts {
                d.destroy_descriptor_set_layout(l, None)
            }
        }
    }
}
/// One pipeline of a program's shader modules and layout. Called from the render thread and from
/// the specialised-program worker (the pipeline cache is synchronised by the driver).
fn make_pipeline(
    device: &ash::Device,
    cache: vk::PipelineCache,
    modules: [vk::ShaderModule; 2],
    layout: vk::PipelineLayout,
    state: State,
) -> Result<vk::Pipeline> {
        let stages = [Stage::VERTEX, Stage::FRAGMENT].map(|stage| {
            vk::PipelineShaderStageCreateInfo::default()
                .module(modules[(stage == Stage::FRAGMENT) as usize])
                .stage(stage)
                .name(c"main")
        });
        // The vertex streams (`gpu::STREAMS`) around the instances' binding 1.
        let [a, b, c] = gpu::STREAMS;
        let bindings = [(0, a), (1, 96), (2, b), (3, c)].map(|(binding, stride)| vk::VertexInputBindingDescription {
            binding,
            stride: stride as u32,
            input_rate: if binding == 1 { vk::VertexInputRate::INSTANCE } else { vk::VertexInputRate::VERTEX },
        });
        let attrs: Vec<_> = [0, 0, 12, 20, 36, 0, 16, 32, 0, 16, 32, 48, 64, 80]
            .into_iter()
            .enumerate()
            .map(|(i, offset)| vk::VertexInputAttributeDescription {
                location: i as u32,
                binding: match i {
                    0 => 0,
                    1..=4 => 2,
                    5..=7 => 3,
                    _ => 1,
                },
                offset,
                format: match i {
                    0 | 1 => vk::Format::R32G32B32_SFLOAT,
                    2 => vk::Format::R32G32_SFLOAT,
                    _ => vk::Format::R32G32B32A32_SFLOAT,
                },
            })
            .collect();
        let mut vertex = vk::PipelineVertexInputStateCreateInfo::default();
        if !state.post {
            vertex = vertex
                .vertex_binding_descriptions(&bindings)
                .vertex_attribute_descriptions(&attrs)
        }
        let ia = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let vp = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .line_width(1.)
            .cull_mode(if state.cull {
                vk::CullModeFlags::BACK
            } else {
                vk::CullModeFlags::NONE
            })
            .front_face(if state.mirror {
                vk::FrontFace::COUNTER_CLOCKWISE
            } else {
                vk::FrontFace::CLOCKWISE
            })
            .depth_bias_enable(state.bias);
        let samples =
            vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(state.ms);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(state.test)
            .depth_write_enable(state.write)
            .depth_compare_op(vk::CompareOp::LESS_OR_EQUAL);
        use vk::BlendFactor as B;
        let (src, dst, sa, da) = match state.blend {
            1 => (
                B::ONE,
                B::ONE_MINUS_SRC_ALPHA,
                B::ONE,
                B::ONE_MINUS_SRC_ALPHA,
            ),
            4 => (B::SRC_ALPHA, B::ONE_MINUS_SRC_ALPHA, B::ZERO, B::ONE),
            3 => (
                B::CONSTANT_ALPHA,
                B::ONE_MINUS_CONSTANT_ALPHA,
                B::ZERO,
                B::ONE,
            ),
            _ => (B::ONE, B::ONE, B::ONE, B::ONE),
        };
        let attachment = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(if state.blend == 5 {
                vk::ColorComponentFlags::A
            } else {
                vk::ColorComponentFlags::RGBA
            })
            .blend_enable(state.blend != 0 && state.blend != 5)
            .src_color_blend_factor(src)
            .dst_color_blend_factor(dst)
            .src_alpha_blend_factor(sa)
            .dst_alpha_blend_factor(da)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(if state.depth {
            &[]
        } else {
            &attachment
        });
        let dynamic = [
            vk::DynamicState::VIEWPORT,
            vk::DynamicState::SCISSOR,
            vk::DynamicState::DEPTH_BIAS,
            vk::DynamicState::BLEND_CONSTANTS,
        ];
        let ds = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex)
            .input_assembly_state(&ia)
            .viewport_state(&vp)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&ds)
            .layout(layout)
            .render_pass(state.pass);
        unsafe { device.create_graphics_pipelines(cache, &[info], None) }
            .map(|p| p[0])
            .map_err(|(_, e)| format!("pipeline {e:?}"))
}
struct Shadow {
    size: ISize,
    img: Img,
    fb: vk::Framebuffer,
}
/// A depth image of `size` with its frame for `pass`.
fn depth_frame(c: &Context, pass: vk::RenderPass, format: vk::Format, size: ISize) -> Result<Shadow> {
    let img = ok(c.image(
        format,
        size,
        1,
        ONE,
        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
        vk::ImageAspectFlags::DEPTH,
    ))?;
    let fb = check(unsafe {
        c.prep.dev.device.create_framebuffer(
            &vk::FramebufferCreateInfo::default()
                .render_pass(pass)
                .attachments(&[img.view])
                .width(size.width as u32)
                .height(size.height as u32)
                .layers(1),
            None,
        )
    })?;
    Ok(Shadow { size, img, fb })
}
/// Frees a depth image once the GPU is done with it.
fn free_depth(c: &Context, s: Shadow) -> Result<()> {
    unsafe {
        check(c.prep.dev.device.queue_wait_idle(c.prep.queue))?;
        c.prep.dev.device.destroy_framebuffer(s.fb, None)
    }
    c.free_image(&s.img);
    Ok(())
}
/// The near shadow maps: the layers of one depth texture, and what each shows
/// (`gpu::sun_shadow_key`, `None` = draw it).
struct NearMaps {
    size: (i32, usize),
    img: Img,
    /// All layers together, as the surfaces read them.
    all: vk::ImageView,
    layers: Vec<(vk::ImageView, vk::Framebuffer)>,
    keys: [Option<u64>; 2],
}
impl NearMaps {
    fn new(c: &Context, pass: vk::RenderPass, size: (i32, usize)) -> Result<Self> {
        let d = &c.prep.dev.device;
        let (side, count) = (ISize::new(size.0, size.0), size.1 as u32);
        let format = vk::Format::D16_UNORM;
        let aspect = vk::ImageAspectFlags::DEPTH;
        let img = ok(c.layered_image(format, side, 1, ONE, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED, aspect, count))?;
        let view = |kind, first, count| {
            let range = vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).base_array_layer(first).layer_count(count);
            check(unsafe { d.create_image_view(&vk::ImageViewCreateInfo::default().image(img.image).view_type(kind).format(format).subresource_range(range), None) })
        };
        let all = view(vk::ImageViewType::TYPE_2D_ARRAY, 0, count)?;
        let layers = (0..count).map(|i| {
            let v = view(vk::ImageViewType::TYPE_2D, i, 1)?;
            Ok((v, ok(c.frame(pass, &[v], side))?))
        }).collect::<Result<_>>()?;
        Ok(Self { size, img, all, layers, keys: [None; 2] })
    }
    fn free(self, c: &Context) {
        let d = &c.prep.dev.device;
        unsafe {
            for (v, f) in self.layers {
                d.destroy_framebuffer(f, None);
                d.destroy_image_view(v, None);
            }
            d.destroy_image_view(self.all, None);
        }
        c.free_image(&self.img);
    }
}

/// A pass that draws a depth of `format` and leaves it to be read.
fn shadow_pass(d: &ash::Device, format: vk::Format) -> Result<vk::RenderPass> {
    let a = [vk::AttachmentDescription::default()
        .format(format)
        .samples(ONE)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .final_layout(READ)];
    let depth = vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
    };
    let sub = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .depth_stencil_attachment(&depth)];
    let tests = S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS;
    let deps = [
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(S::FRAGMENT_SHADER | tests)
            .dst_stage_mask(tests)
            .dst_access_mask(A::DEPTH_STENCIL_ATTACHMENT_WRITE),
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(tests)
            .dst_stage_mask(S::FRAGMENT_SHADER)
            .src_access_mask(A::DEPTH_STENCIL_ATTACHMENT_WRITE)
            .dst_access_mask(A::SHADER_READ),
    ];
    check(unsafe {
        d.create_render_pass(
            &vk::RenderPassCreateInfo::default()
                .attachments(&a)
                .subpasses(&sub)
                .dependencies(&deps),
            None,
        )
    })
}
#[derive(Default)]
pub(super) struct Resources {
    programs: Programs,
    warm: Option<Warm>,
    spec: Spec,
    meshes: Vec<(Buffer, Buffer, bool)>,
    textures: Vec<Img>,
    cube: Option<(u64, Img)>,
    /// The sky cubes on the GPU, by `SkyCube::id`.
    skies: Vec<(u64, Img)>,
    shadow: Option<Shadow>,
    scene_depth: Option<Shadow>,
    /// Single-sampled main pass: its own depth, kept and sampled by the post passes (see
    /// `Dev::keep_depth_pass`), for the main color view, size and epoch it was made for.
    main_depth: Option<(Shadow, (vk::ImageView, ISize, u32))>,
    /// What `shadow` shows (`gpu::sun_shadow_key`); `None` = draw it.
    shadow_key: Option<u64>,
    noise: Option<Img>,
    /// SMAA's area and search tables (RG / R in RGBA8), made the first time SMAA is on.
    smaa_tables: Option<[Img; 2]>,
    pass: vk::RenderPass,
    /// Ambient occlusion: its depth at half size, as fine as the frame's own, and the pass for it.
    fine_pass: vk::RenderPass,
    ambient_depth: Option<Shadow>,
    near: Option<NearMaps>,
    samplers: Vec<vk::Sampler>,
    queries: HashMap<usize, (vk::QueryPool, usize)>,
    pools: HashMap<usize, (usize, vk::DescriptorPool)>,
    targets: [Option<Target>; TARGETS],
    probe: Option<probe::Probe>,
    selection: gpu::probe_selection::Selection,
    objects: gpu::object_motion::History,
    previous: Option<(Mat4, Vec3, f32)>,
    failed: bool,
    /// Targets, shadow maps, depths and probes a state no longer draws: kept (not freed) for the
    /// next state that draws them again (`World3D::prepare_state` switches both ways). Memory
    /// for speed. Emptied when the frame size changes (probes stay).
    stash: Vec<(usize, Target)>,
    stash_shadows: Vec<(Shadow, Option<u64>)>,
    stash_depths: Vec<Shadow>,
    stash_near: Vec<NearMaps>,
    stash_main: Vec<(Shadow, (vk::ImageView, ISize, u32))>,
    spare_probes: Vec<probe::Probe>,
    stash_size: ISize,
    /// While a prepared state is listed: targets that may still be made in this frame, whether
    /// one had to wait, the programs its frame asked for, and its own probe selection.
    budget: Option<u32>,
    short: bool,
    listed: Option<Vec<Request>>,
    list_selection: gpu::probe_selection::Selection,
    /// The prepared state whose programs build in the background (its number), the job and what
    /// it was asked to build.
    building: Option<(u64, Warm, Vec<Request>)>,
    /// The state being listed over several frames: its id, the next node, nodes per frame, what was found.
    /// The key it is listed for: a new size, samples, SMAA or device starts it again from node 0.
    partial: Option<(u64, ListKey, usize, usize, Vec<Request>, std::collections::HashSet<(ProgramId, State)>)>,
}
impl Resources {
    pub(super) fn free(mut self, c: &Context) {
        // Join before destroying render passes, shader layouts or device cache.
        let d = &c.prep.dev.device;
        if let Some(job) = self.warm.take() {
            let _ = job.finish(&mut self.programs, d, None);
        }
        if let Some((_, job, _)) = self.building.take() {
            let _ = job.finish(&mut self.programs, d, None);
        }
        self.spec.stop(d);
        unsafe {
            for (q, _) in self.queries.values() {
                d.destroy_query_pool(*q, None)
            }
            for (_, pool) in self.pools.values() {
                d.destroy_descriptor_pool(*pool, None)
            }
            for (_, p) in self.programs {
                p.destroy(d)
            }
            for s in self.samplers {
                d.destroy_sampler(s, None)
            }
            if let Some(n) = self.noise {
                c.free_image(&n);
            }
            for t in self.smaa_tables.into_iter().flatten() {
                c.free_image(&t);
            }
            let stashed = self.stash_shadows.into_iter().map(|m| m.0)
                .chain(self.stash_depths)
                .chain(self.stash_main.into_iter().map(|m| m.0));
            for s in [self.shadow, self.scene_depth, self.ambient_depth, self.main_depth.map(|m| m.0)].into_iter().flatten().chain(stashed) {
                d.destroy_framebuffer(s.fb, None);
                c.free_image(&s.img)
            }
            d.destroy_render_pass(self.pass, None);
            d.destroy_render_pass(self.fine_pass, None);
        }
        for n in self.near.into_iter().chain(self.stash_near) {
            n.free(c);
        }
        for (v, i, _) in self.meshes {
            c.free_buffer(&v);
            c.free_buffer(&i)
        }
        for img in self.textures {
            c.free_image(&img)
        }
        for p in self.probe.into_iter().chain(self.spare_probes) {
            c.free_image(&p.image);
        }
        if let Some((_, img)) = self.cube {
            c.free_image(&img)
        }
        for (_, img) in self.skies {
            c.free_image(&img)
        }
    }
    /// While a state is listed: whether one more target may be made in this frame (else it waits).
    fn spend(&mut self) -> bool {
        match &mut self.budget {
            Some(0) => {
                self.short = true;
                false
            }
            Some(b) => {
                *b -= 1;
                true
            }
            None => {
                log!("Add3D Vulkan World3D: a target made while drawing");
                true
            }
        }
    }
    fn clear_stash(&mut self, c: &Context) -> Result<()> {
        self.stash.clear();
        let depths: Vec<_> = self.stash_depths.drain(..)
            .chain(self.stash_main.drain(..).map(|m| m.0))
            .chain(self.stash_shadows.drain(..).map(|m| m.0))
            .collect();
        for s in depths {
            free_depth(c, s)?;
        }
        if !self.stash_near.is_empty() {
            check(unsafe { c.prep.dev.device.queue_wait_idle(c.prep.queue) })?;
            for n in self.stash_near.drain(..) {
                n.free(c);
            }
        }
        Ok(())
    }
    /// `World3D::prepare_state`: the first state not listed yet is listed with this frame's own
    /// code on its copy (targets made at most one per frame, then the programs its frame asks
    /// for), and its missing programs and pipelines build on a worker while the live world draws.
    /// One state at a time, in the order asked.
    fn prepare_states(&mut self, c: &mut Context, w: &World3D, size: ISize, aspect: f32, serial: u64) {
        w.prepares_states.set(Some(true));
        let late = |w: &World3D, id: u64, what: &str, e: String| {
            fail!("Add3D World3D: a prepared state {what}: {e}");
            if let Some(p) = w.prepared.borrow_mut().iter_mut().find(|p| p.id == id) {
                p.stage = PreparedStage::Late;
            }
        };
        if self.building.as_ref().is_some_and(|b| b.1.job.is_finished()) {
            let (id, job, asked) = self.building.take().unwrap();
            if let Err(e) = job.finish(&mut self.programs, &c.prep.dev.device, Some(w)) {
                return late(w, id, "could not be built", e);
            }
            // A program the render thread made meanwhile kept its own pipelines and the
            // worker's went: build what is still missing against the program that stayed.
            let missing = self.missing(w, asked);
            if !missing.is_empty() {
                match Warm::start(c, w, &self.programs, missing.clone()) {
                    Ok(job) => self.building = Some((id, job, missing)),
                    Err(e) => late(w, id, "could not be built", e),
                }
                return;
            }
            if let Some(p) = w.prepared.borrow_mut().iter_mut().find(|p| p.id == id) {
                if p.stage == PreparedStage::Building {
                    p.stage = PreparedStage::Ready;
                }
            }
        }
        if self.building.is_some() {
            return;
        }
        // SMAA as the frame will draw it: smaa_auto turns it on only where the main pass has one sample.
        let smaa = w.smaa_on(sample_count(c.prep.samples, w.requested_samples(), true).as_raw());
        let key = (w.requested_samples(), smaa, c.epoch, size.width, size.height);
        let (id, copy) = {
            let mut list = w.prepared.borrow_mut();
            list.retain(|p| p.owner.strong_count() > 0);
            for p in list.iter_mut() {
                // Building without a job: the device was lost and these Resources are new.
                if p.stage == PreparedStage::Building {
                    p.stage = PreparedStage::Listing;
                    p.asked = std::time::Instant::now();
                }
                p.check_limit();
            }
            // A state listed for other samples, smoothing, device or size is listed again.
            let Some(p) = list.iter_mut().find(|p| p.stage == PreparedStage::Listing
                || (matches!(p.stage, PreparedStage::Ready | PreparedStage::Late) && p.key.is_some_and(|k| k != key)))
            else {
                return;
            };
            // Listing reads the live meshes and textures: they must be uploaded first.
            if p.copy.as_ref().is_some_and(|copy| copy.meshes.len() > self.meshes.len() || copy.textures.len() > self.textures.len()) {
                return;
            }
            if p.stage != PreparedStage::Listing {
                // Programs do not depend on the size: a new size only needs its targets.
                p.targets_only = p.stage == PreparedStage::Ready
                    && p.key.is_some_and(|k| (k.0, k.1, k.2) == (key.0, key.1, key.2));
                p.stage = PreparedStage::Listing;
                p.asked = std::time::Instant::now();
            }
            p.key = None;
            let Some(copy) = p.copy.take() else { return };
            (p.id, copy)
        };
        let mut copy = copy;
        // A state is listed a slice of its nodes per frame, sized to take about LIST_MS.
        let (cursor, chunk, mut found, mut seen) = match self.partial.take() {
            Some((pid, k, cursor, chunk, found, seen)) if pid == id && k == key => (cursor, chunk, found, seen),
            _ => (0, 1024, Vec::new(), Default::default()),
        };
        copy.list_range = Some(cursor..cursor + chunk);
        let started = std::time::Instant::now();
        self.budget = Some(1);
        self.short = false;
        self.listed = Some(Vec::new());
        // The listed state has its own probe and probe selection; the live ones wait aside.
        let live_probe = self.probe.take();
        std::mem::swap(&mut self.selection, &mut self.list_selection);
        let result = self.frame(c, &copy, size, aspect, &mut Stats::default(), serial, true);
        std::mem::swap(&mut self.selection, &mut self.list_selection);
        if let Some(p) = std::mem::replace(&mut self.probe, live_probe) {
            self.spare_probes.push(p);
        }
        self.budget = None;
        let ms = started.elapsed().as_secs_f32() * 1000.;
        for r in self.listed.take().unwrap_or_default() {
            if seen.insert((ProgramId::from(r.0), r.1)) {
                found.push(r);
            }
        }
        copy.list_range = None;
        let nodes = copy.node_total();
        if result.is_ok() && (self.short || cursor + chunk < nodes) {
            // A target still to make lists the same slice again; otherwise the next slice.
            let next = if self.short { cursor } else { cursor + chunk };
            if crate::render::debug_flag("listdump") {
                log!("Add3D World3D: state {id} slice {cursor}+{chunk} of {nodes} in {ms:.2} ms");
            }
            let chunk = ((chunk as f32 * LIST_MS / ms.max(0.05)) as usize).clamp(64, 1 << 16);
            self.partial = Some((id, key, next, chunk, found, seen));
            if let Some(p) = w.prepared.borrow_mut().iter_mut().find(|p| p.id == id) {
                p.copy = Some(copy);
            }
            return;
        }
        let requests = found;
        if crate::render::debug_flag("listdump") {
            let per = copy.material_visibility();
            log!("Add3D World3D: state {id} copy: {} materials, {} meshes; per material (visible, hidden) from 100: {:?}",
                copy.materials.len(), copy.meshes.len(), per.range(100..).collect::<Vec<_>>());
            for (k, st) in &requests {
                log!("Add3D World3D: state {id} lists {}", describe(*k, st));
            }
        }
        let mut list = w.prepared.borrow_mut();
        let Some(p) = list.iter_mut().find(|p| p.id == id) else { return };
        p.copy = Some(copy);
        if let Err(e) = result {
            drop(list);
            return late(w, id, "could not be listed", e);
        }
        log!("Add3D World3D: prepared state listed, last slice {ms:.2} ms ({} programs asked)", requests.len());
        p.key = Some(key);
        let missing = if std::mem::take(&mut p.targets_only) { Vec::new() } else { self.missing(w, requests) };
        if missing.is_empty() {
            p.stage = PreparedStage::Ready;
            return;
        }
        drop(list);
        match Warm::start(c, w, &self.programs, missing.clone()) {
            Ok(job) => {
                if let Some(p) = w.prepared.borrow_mut().iter_mut().find(|p| p.id == id) {
                    p.stage = PreparedStage::Building;
                }
                self.building = Some((id, job, missing));
            }
            Err(e) => late(w, id, "could not be built", e),
        }
    }
    /// What of `requests` is not built yet.
    fn missing(&self, w: &World3D, requests: Vec<Request>) -> Vec<Request> {
        requests
            .into_iter()
            .filter(|(k, st)| !self.programs.get(&(ProgramId::from(*k), st.receive)).is_some_and(|q| q.pipelines.contains_key(st)) && !w.refused.has(*k, st.receive))
            .collect()
    }
    fn prepare(
        &mut self,
        c: &Context,
        w: &World3D,
        size: ISize,
        serial: u64,
        mirror: bool,
        post: bool,
        finish: bool,
        bloom: bool,
        smaa: bool,
        fog: Option<ISize>,
        need_depth: bool,
        keep_main_depth: bool,
        overlay: bool,
        selected: Option<ISize>,
    ) -> Result<()> {
        let d = &c.prep.dev.device;
        if self.pass == vk::RenderPass::null() {
            self.pass = shadow_pass(d, vk::Format::D16_UNORM)?;
            self.fine_pass = shadow_pass(d, fine_depth(c))?;
            for i in 0..4 {
                let mode = if i == 1 {
                    vk::SamplerAddressMode::REPEAT
                } else {
                    vk::SamplerAddressMode::CLAMP_TO_EDGE
                };
                let info = vk::SamplerCreateInfo::default()
                    .address_mode_u(mode)
                    .address_mode_v(mode)
                    .address_mode_w(mode)
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .max_lod(32.)
                    .compare_enable(i == 2)
                    .compare_op(vk::CompareOp::LESS_OR_EQUAL);
                let info = if i == 3 {
                    info.mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::NEAREST)
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .max_lod(0.)
                } else {
                    info
                };
                self.samplers
                    .push(check(unsafe { d.create_sampler(&info, None) })?);
            }
        }
        let n = w.shadow.map_or(1, |s| s.resolution);
        if smaa && self.smaa_tables.is_none() {
            // The tables' red / green channels as RGBA8: SMAA reads .rg and .r.
            let rgba = |data: &[u8], channels: usize| data.chunks_exact(channels).flat_map(|t| [t[0], if channels > 1 { t[1] } else { 0 }, 0, 0]).collect::<Vec<u8>>();
            let area = ok(c.upload_rgba(&rgba(gpu::smaa::AREA, 2), 160, 560, 1))?;
            match c.upload_rgba(&rgba(gpu::smaa::SEARCH, 1), 64, 16, 1) {
                Some(search) => self.smaa_tables = Some([area, search]),
                None => {
                    c.free_image(&area);
                    return Err("SMAA tables could not be made".into());
                }
            }
        }
        if fog.is_some() && self.noise.is_none() {
            self.noise = Some(ok(c.upload_rgba(
                &gpu::volume_pass::noise_bytes(),
                128,
                128,
                1,
            ))?);
        }
        // Targets and depths a state no longer draws wait in the stash for the next state that
        // draws them again (speed before memory); a new frame size empties it.
        if self.stash_size != size {
            self.clear_stash(c)?;
            self.stash_size = size;
        }
        let want = ISize::new(n, n);
        if self.shadow.as_ref().map(|s| s.size) != Some(want) {
            if let Some(k) = self.stash_shadows.iter().position(|(s, _)| s.size == want) {
                let (map, key) = self.stash_shadows.swap_remove(k);
                if let Some(old) = self.shadow.replace(map) {
                    self.stash_shadows.push((old, self.shadow_key));
                }
                self.shadow_key = key;
            } else if self.spend() {
                let map = depth_frame(c, self.pass, vk::Format::D16_UNORM, want)?;
                if let Some(old) = self.shadow.replace(map) {
                    self.stash_shadows.push((old, self.shadow_key));
                }
                self.shadow_key = None;
            }
        }
        if !need_depth {
            if let Some(old) = self.scene_depth.take() {
                self.stash_depths.push(old);
            }
        } else if self.scene_depth.as_ref().map(|s| s.size) != Some(size) {
            if let Some(old) = self.scene_depth.take() {
                free_depth(c, old)?;
            }
            if let Some(k) = self.stash_depths.iter().position(|s| s.size == size) {
                self.scene_depth = Some(self.stash_depths.swap_remove(k));
            } else if self.spend() {
                self.scene_depth = Some(depth_frame(c, self.pass, vk::Format::D16_UNORM, size)?);
            }
        }
        let half = w.active_ambient().map(|_| half(size));
        if self.ambient_depth.as_ref().map(|s| s.size) != half && let Some(half) = half {
            if let Some(old) = self.ambient_depth.take() {
                free_depth(c, old)?;
            }
            if self.spend() {
                self.ambient_depth = Some(depth_frame(c, self.fine_pass, fine_depth(c), half)?);
            }
        }
        if let (Some(spans), Some(map)) = (w.active_near_shadows(), w.shadow) {
            let want = (map.resolution.max(1), 1 + (spans[1] > 0.) as usize);
            if self.near.as_ref().is_none_or(|n| n.size != want) {
                self.stash_near.extend(self.near.take());
                if let Some(k) = self.stash_near.iter().position(|n| n.size == want) {
                    self.near = Some(self.stash_near.swap_remove(k));
                } else if self.spend() {
                    self.near = Some(NearMaps::new(c, self.pass, want)?);
                }
            }
        }
        // The probe: a listed state works on its own (the live one is put aside meanwhile).
        let want = w.active_probe().map(|p| p.size);
        if self.probe.as_ref().map(|p| p.size) != want {
            if let Some(old) = self.probe.take() {
                self.spare_probes.push(old);
            }
            if let Some(n) = want {
                if let Some(k) = self.spare_probes.iter().position(|p| p.size == n) {
                    self.probe = Some(self.spare_probes.swap_remove(k));
                } else if self.spend() {
                    probe::Probe::prepare(&mut self.probe, c, w.active_probe())?;
                }
            }
        }
        let hdr = w.active_hdr();
        for (i, enabled) in [
            true,
            mirror,
            post,
            fog.is_some(),
            bloom,
            finish,
            overlay,
            selected.is_some(),
            selected.is_some(),
            self.probe.is_some(),
            smaa,
            smaa,
            smaa,
            w.sharpening().is_some(),
            half.is_some(),
            half.is_some(),
            bloom && hdr,
        ]
        .into_iter()
        .enumerate()
        {
            if !enabled {
                // Retain last capture allocation across temporary occlusion, never sample it.
                if i == MIRROR && w.mirror_y.is_some() { continue; }
                if let Some(t) = self.targets[i].take() {
                    self.stash.push((i, t));
                }
                continue;
            }
            let dim = if i == PROBE_FACE {
                let n = self.probe.as_ref().unwrap().size;
                ISize::new(n, n)
            } else if i == SELECTED {
                selected.unwrap()
            } else if i == FOG {
                fog.unwrap()
            } else if i == BLOOM || i == BLOOM_ROWS {
                ISize::new((size.width + 3) / 4, (size.height + 3) / 4)
            } else if i == AMBIENT || i == AMBIENT_ROWS {
                half.unwrap()
            } else if i == 1 {
                {
                    let d = w.mirror_divisor.max(1) as i32;
                    ISize::new((size.width / d).max(1), (size.height / d).max(1))
                }
            } else {
                size
            };
            // These passes begin with a full-screen write and never test depth.
            // Use the same render pass for allocation and pipeline selection.
            let color = color_only(c, i);
            let samples = (match i {
                MAIN => w.requested_samples(),
                SELECTED => w.requested_samples(),
                _ => 1,
            }, true);
            let light = hdr && float(i);
            let fits = |t: &Target| t.float == light && if color { t.epoch == c.epoch && t.size == dim } else { c.target_fits(t, dim, samples) };
            if !self.targets[i].as_ref().is_some_and(fits) {
                if let Some(k) = self.stash.iter().position(|(j, t)| *j == i && fits(t)) {
                    let (_, t) = self.stash.swap_remove(k);
                    if let Some(old) = self.targets[i].replace(t) {
                        self.stash.push((i, old));
                    }
                } else if !self.spend() {
                    continue;
                } else if let Some(old) = self.targets[i].take() {
                    self.stash.push((i, old));
                }
            }
            if color {
                if self.targets[i].is_none() {
                    self.targets[i] = Some(ok(c.color_target(dim, ONE, serial, None, light))?);
                }
            } else if light {
                if self.targets[i].is_none() {
                    self.targets[i] = Some(ok(c.hdr_target(dim, samples, serial))?);
                }
            } else {
                ok(c.target(&mut self.targets[i], dim, samples, serial, false, false, false, false, false, None, false))?;
            }
            self.targets[i].as_mut().unwrap().serial = serial;
        }
        // Keep the main pass's depth for the post passes (one draw of the scene instead of two).
        let main_key = keep_main_depth
            .then(|| self.targets[MAIN].as_ref())
            .flatten()
            .filter(|t| t.samples == ONE)
            .map(|t| (t.images[0].view, t.size, t.epoch));
        if self.main_depth.as_ref().map(|m| m.1) != main_key {
            if let Some(old) = self.main_depth.take() {
                self.stash_main.push(old);
            }
            if let Some(key @ (color, dim, _)) = main_key {
                if let Some(k) = self.stash_main.iter().position(|m| m.1 == key) {
                    self.main_depth = Some(self.stash_main.swap_remove(k));
                } else if self.spend() {
                    let img = ok(c.image(
                        c.prep.depth_format,
                        dim,
                        1,
                        ONE,
                        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                        vk::ImageAspectFlags::DEPTH,
                    ))?;
                    let fb = check(unsafe {
                        d.create_framebuffer(
                            &vk::FramebufferCreateInfo::default()
                                .render_pass(keep_pass(c, hdr))
                                .attachments(&[color, img.view])
                                .width(dim.width as u32)
                                .height(dim.height as u32)
                                .layers(1),
                            None,
                        )
                    })?;
                    self.main_depth = Some((Shadow { size: dim, img, fb }, key));
                }
            }
        }
        // A kept depth's framebuffer holds its MAIN color view: it goes with that target, before
        // the view's handle can be given out again.
        let mains: Vec<_> = self.targets[MAIN]
            .iter()
            .chain(self.stash.iter().filter(|(j, _)| *j == MAIN).map(|(_, t)| t))
            .map(|t| (t.images[0].view, t.size, t.epoch))
            .collect();
        if self.stash_main.iter().any(|m| !mains.contains(&m.1)) {
            for (m, _) in self.stash_main.extract_if(.., |m| !mains.contains(&m.1)).collect::<Vec<_>>() {
                free_depth(c, m)?;
            }
        }
        // A listed copy has no vertex data or pixels: nothing is uploaded from it.
        if self.listed.is_some() {
            return Ok(());
        }
        for (i, m) in w.meshes.iter().enumerate() {
            if i == self.meshes.len() {
                self.meshes.push((
                    ok(c.buffer_with(vk::BufferUsageFlags::VERTEX_BUFFER, &gpu::vertex_streams(&m.vertices)))?,
                    ok(match gpu::short_indices(m.vertices.len(), &m.indices) {
                        Some(short) => c.buffer_with(vk::BufferUsageFlags::INDEX_BUFFER, bytes(&short)),
                        None => c.buffer_with(vk::BufferUsageFlags::INDEX_BUFFER, bytes(&m.indices)),
                    })?,
                    false,
                ));
                m.dirty.take();
            } else if m.dirty.take().is_some() {
                self.meshes[i].2 = true
            }
        }
        for (i, t) in w.textures.iter().enumerate() {
            let dirty = t.dirty.take();
            if i == self.textures.len() || dirty.is_some() {
                t.reformed.take();
                let img = if let Some((format, count, data)) = t.blocks(crate::world::packed::device()) {
                    use crate::world::packed::Format;
                    let sizes: Vec<_> = format.levels(t.w, t.h, count, &data).map(|(_, w, h, bytes)| (w, h, bytes.len())).collect();
                    let format = match format {
                        Format::Rgba => vk::Format::R8G8B8A8_UNORM,
                        Format::Astc => vk::Format::ASTC_4X4_UNORM_BLOCK,
                        Format::Bc7 => vk::Format::BC7_UNORM_BLOCK,
                        Format::Etc2Rgba => vk::Format::ETC2_R8G8B8A8_UNORM_BLOCK,
                        Format::Etc2Rgb => vk::Format::ETC2_R8G8B8_UNORM_BLOCK,
                        Format::Bc1 => vk::Format::BC1_RGB_UNORM_BLOCK,
                        Format::Bc3 => vk::Format::BC3_UNORM_BLOCK,
                    };
                    ok(c.level_texture(format, &sizes, 1, &data))?
                } else if t.coverage.is_some() {
                    let mut pixels = Vec::with_capacity(t.rgba.len() * 2);
                    pixels.extend_from_slice(&t.rgba);
                    t.coverage_levels(|_, _, _, level| pixels.extend_from_slice(level));
                    ok(c.upload_levels(&pixels, t.w as u32, t.h as u32, 1, true))?
                } else {
                    ok(c.upload_rgba(&t.rgba, t.w as u32, t.h as u32, 1))?
                };
                if i == self.textures.len() {
                    self.textures.push(img)
                } else {
                    c.free_image(&std::mem::replace(&mut self.textures[i], img))
                }
            }
        }
        if self.cube.as_ref().map(|v| v.0) != Some(w.cube_version) {
            let (n, data) = w.cube.as_ref().map_or_else(
                || (1, vec![255; 24]),
                |(n, faces)| (*n as u32, faces.concat()),
            );
            let img = ok(c.upload_rgba(&data, n, n, 6))?;
            if let Some((_, old)) = self.cube.replace((w.cube_version, img)) {
                c.free_image(&old)
            }
        }
        let shown: Vec<_> = w.sky_slots().into_iter().flatten().flatten().collect();
        self.skies.retain(|(id, img)| {
            let keep = shown.iter().any(|s| s.id == *id);
            if !keep {
                c.free_image(img);
            }
            keep
        });
        for sky in shown {
            if !self.skies.iter().any(|s| s.0 == sky.id) {
                self.skies.push((sky.id, ok(c.env_texture(&sky.levels, 6))?));
            }
        }
        Ok(())
    }
    fn pool(&mut self, d: &ash::Device, index: usize, count: usize) -> Result<vk::DescriptorPool> {
        if let Some(&(cap, pool)) = self.pools.get(&index) {
            if cap >= count {
                check(unsafe {
                    d.reset_descriptor_pool(pool, vk::DescriptorPoolResetFlags::empty())
                })?;
                return Ok(pool);
            }
            unsafe { d.destroy_descriptor_pool(pool, None) }
            self.pools.remove(&index);
        }
        let cap = count.max(16).next_power_of_two() as u32;
        let sizes = [
            (D::UNIFORM_BUFFER, 4),
            (D::SAMPLED_IMAGE, 16),
            (D::SAMPLER, 16),
        ]
        .map(|(ty, n)| vk::DescriptorPoolSize {
            ty,
            descriptor_count: n * cap,
        });
        let pool = check(unsafe {
            d.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(cap * 2)
                    .pool_sizes(&sizes),
                None,
            )
        })?;
        self.pools.insert(index, (cap as usize, pool));
        Ok(pool)
    }
}
struct MaterialBindings {
    key: (ProgramId, bool),
    blocks: [u64; 4],
    textures: Vec<(vk::ImageView, vk::Sampler)>,
}
struct Draw {
    bindings: usize,
    pipe: vk::Pipeline,
    mesh: usize,
    offset: u64,
    count: u32,
    alpha: f32,
    bias: (f32, f32),
}
// Color pass identifiers index scratch targets. Depth passes use separate D16 attachments.
fn color_only(c: &Context, id: usize) -> bool {
    fullscreen(id) && c.prep.dev.post_passes[1] != vk::RenderPass::null()
}
/// Passes that draw the whole picture from other pictures.
fn fullscreen(id: usize) -> bool {
    matches!(id, MOTION_PASS | FOG | BLOOM | BLOOM_ROWS | BLOOM_COLUMNS | FINISH | OVERLAY | MASK | AMBIENT | AMBIENT_ROWS | AMBIENT_COLUMNS | SMAA_EDGE | SMAA_WEIGHT | SMAA_BLEND | SHARPEN)
}
/// Passes of an HDR frame that hold its light, in half float.
fn float(id: usize) -> bool {
    matches!(id, MAIN | SELECTED | MASK | OVERLAY | MOTION_PASS | BLOOM | BLOOM_ROWS | BLOOM_COLUMNS)
}
/// The target a pass draws into: a blur's second half goes back to where it began.
fn image(id: usize) -> usize {
    match id {
        AMBIENT_COLUMNS => AMBIENT,
        BLOOM_COLUMNS => BLOOM,
        FIRST_FACE.. => PROBE_FACE,
        own => own,
    }
}
fn keep_pass(c: &Context, hdr: bool) -> vk::RenderPass {
    if hdr { c.prep.dev.keep_depth_hdr_pass } else { c.prep.dev.keep_depth_pass }
}
/// The finest depth the device can draw and read.
fn fine_depth(c: &Context) -> vk::Format {
    if c.prep.dev.keep_depth_pass == vk::RenderPass::null() { vk::Format::D16_UNORM } else { c.prep.depth_format }
}
/// Ambient occlusion's size.
fn half(size: ISize) -> ISize {
    ISize::new((size.width + 1) / 2, (size.height + 1) / 2)
}

const MAIN: usize = 0;
const MIRROR: usize = 1;
const MOTION_PASS: usize = 2;
const FOG: usize = 3;
const BLOOM: usize = 4;
const FINISH: usize = 5;
const OVERLAY: usize = 6;
const SELECTED: usize = 7;
const MASK: usize = 8;
const PROBE_FACE: usize = 9;
/// SMAA's three passes on the finished image: edges, blending weights, the blended image.
const SMAA_EDGE: usize = 10;
const SMAA_WEIGHT: usize = 11;
const SMAA_BLEND: usize = 12;
/// The last pass, on the finished and smoothed image (`World3D::sharpen`).
const SHARPEN: usize = 13;
/// Ambient occlusion at half size, and its blur along the rows.
const AMBIENT: usize = 14;
const AMBIENT_ROWS: usize = 15;
/// An HDR frame's bloom, blurred along the rows.
const BLOOM_ROWS: usize = 16;
const TARGETS: usize = 17;
/// Time stamps a frame can take: one a pass and one before them.
const TIMES: usize = 40;
const CAMERA_DEPTH: usize = 17;
const SUN_DEPTH: usize = 18;
/// The two near shadow maps (`World3D::near_shadows`).
const NEAR: usize = 19;
const NEAR_TWO: usize = 20;
const AMBIENT_DEPTH: usize = 21;
/// The blurs along the columns, back into `AMBIENT` and `BLOOM`.
const AMBIENT_COLUMNS: usize = 22;
const BLOOM_COLUMNS: usize = 23;
const FIRST_FACE: usize = 24;

struct Pass {
    face: Option<u8>,
    /// The render pass to begin when it is not `state.pass` (compatible with it: same pipelines).
    begin: Option<vk::RenderPass>,
    fb: vk::Framebuffer,
    size: ISize,
    state: State,
    bindings: Vec<MaterialBindings>,
    draws: Vec<Draw>,
    clear: [f32; 4],
}
fn push(data: &mut Vec<u8>, v: &[u8], alignment: u64) -> u64 {
    let start = align(data.len() as u64, alignment);
    data.resize(start as usize, 0);
    data.extend_from_slice(v);
    start
}
/// `joints`: where the joints of a skinned draw are in `data` (its window of the palette).
fn blocks(p: &Program, data: &mut Vec<u8>, alignment: u64, values: &[(&str, Uniform)], joints: u64) -> [u64; 4] {
    std::array::from_fn(|i| {
        let b = &p.code.blocks[i];
        if b.size == 0 {
            return 0;
        }
        if i == vk_glsl::JOINTS {
            return joints;
        }
        let start = align(data.len() as u64, alignment) as usize;
        data.resize(start + b.size as usize, 0);
        for (name, value) in values {
            if let Some(m) = b.get(name) {
                let write = |out: &mut [u8], v: &[f32]| vk_glsl::write(out, m, v);
                let out = &mut data[start..];
                match value {
                    Uniform::Float(x) => write(out, &[*x]),
                    Uniform::Int(x) => write(out, &[*x as f32]),
                    Uniform::Vec2(x) => write(out, x),
                    Uniform::Vec3(x) => write(out, &x.to_array()),
                    Uniform::Vec4(x) => write(out, &x.to_array()),
                    Uniform::Matrix(x) => write(out, &x.to_cols_array()),
                    Uniform::Vectors(x) => write(out, &x.iter().flat_map(|v| v.to_array()).collect::<Vec<_>>()),
                }
            }
        }
        start as u64
    })
}
impl Resources {
    /// A frame; when the driver refuses an effect's shader, drawn again without that effect.
    fn frame(&mut self, c: &mut Context, w: &World3D, size: ISize, aspect: f32, s: &mut Stats, serial: u64, prepare_only: bool) -> Result<Option<vk::Image>> {
        let fresh = *s;
        loop {
            let refused = w.refused.features();
            let result = self.frame_once(c, w, size, aspect, s, serial, prepare_only);
            if result.is_ok() || w.refused.features() == refused {
                return result;
            }
            *s = fresh;
            // The commands that drew the sun's maps were never sent.
            self.shadow_key = None;
            if let Some(n) = &mut self.near {
                n.keys = [None; 2];
            }
        }
    }
    fn frame_once(
        &mut self,
        c: &mut Context,
        w: &World3D,
        size: ISize,
        aspect: f32,
        s: &mut Stats,
        serial: u64,
        prepare_only: bool,
    ) -> Result<Option<vk::Image>> {
        if let Some(job) = &self.warm {
            if w.warming_shaders() && !job.job.is_finished() {
                job.report(w);
                return Ok(None);
            }
            let job = self.warm.take().unwrap();
            let total = job.total;
            let cancelled = !w.warming_shaders();
            job.finish(&mut self.programs, &c.prep.dev.device, (!cancelled).then_some(w))?;
            if !cancelled {
                *w.warmup.borrow_mut() = Some(Ok(crate::world::ShaderWarmup {
                    ready: total,
                    total,
                    parallel: true,
                    complete: true,
                }));
                if prepare_only {
                    return Ok(None);
                }
            }
        }
        if !w.warming_shaders() && !prepare_only {
            self.spec.frame(&mut self.programs, c, w);
            self.prepare_states(c, w, size, aspect, serial);
        }
        let mut pending = w
            .warming_shaders()
            .then(|| (std::collections::HashSet::new(), Vec::new()));
        let mut request = |source: Key, state: State| {
            if let Some((seen, list)) = &mut pending {
                // The program asked for, then its 4 and 9 tap shadow filters ahead (`shadow_grids_ahead`).
                for fs in std::iter::once(source.1).chain(gpu::shadow_grids_ahead(w, source.1)) {
                    let key = (source.0, fs);
                    if seen.insert((ProgramId::from(key), state)) {
                        list.push((key, state));
                    }
                }
                true
            } else {
                false
            }
        };
        let vp = w.render_camera().view_projection(aspect);
        let light = w.shadow.map(|sh| sh.matrix(w.sun_direction.normalize()));
        let probe = w.active_probe().map(|p| (&mut self.selection, p));
        let (draws, casters, sea) = gpu::collect_scene(w, vp, light, s, probe);
        let mirror = w.active_mirror();
        let post = w.blurs_camera()
            && w.camera.ortho_height.is_none();
        let fog = w.volume_settings();
        let fog_size = fog.map(|f| {
            let d = f.divisor as i32;
            ISize::new((size.width + d - 1) / d, (size.height + d - 1) / d)
        });
        let hdr = w.active_hdr();
        let fx = w.finishing();
        let finish = fx.is_some() || fog.is_some();
        // SMAA on the finished image (as GL).
        let smaa = w.smaa_on(sample_count(c.prep.samples, w.requested_samples(), true).as_raw());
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
        let moving = gpu::object_motion::History::requested(w);
        if !w.warming_shaders() {
            self.objects
                .update(w, &draws, vp, &mut self.previous, (size.width, size.height));
        }
        // Keep buffers across idle frames to avoid reallocating at every motion threshold.
        let overlay = ssr.is_some() || self.objects.enabled() || (moving && w.warming_shaders());
        // Blended materials with depth_fade read the opaque camera depth: its pass then runs
        // before Main, as its own draw.
        let fade = draws.iter().any(|d| {
            let m = &w.materials[d.mat.0];
            m.depth_fade > 0. && m.blend != Blend::Opaque
        });
        let depth_needed = overlay || fog.is_some() || fx.blur_pixels > 0. || fade || w.hazes();
        // Without MSAA the post passes read the main pass's own depth: no second draw of the scene.
        // SMAA's depth predication reads it too (kept, never drawn again for it).
        let reuse_depth = (depth_needed || moving || smaa)
            && !fade
            && keep_pass(c, hdr) != vk::RenderPass::null()
            && w.requested_samples() == 1;
        let input = if overlay { OVERLAY } else { MAIN };
        // Object motion already lives in the overlay. When reprojection is identity,
        // finish reads RGB and supplies opaque alpha itself. Keep the target allocated
        // and warm its pipeline for the first moving frame. Never bypass heat refraction.
        let stationary = self.previous.is_some_and(|(last, _, _)| last == vp);
        let skip_reprojection = post && finish && stationary && !w.warming_shaders()
            && w.heat_haze.iter().all(Option::is_none);
        let output = if post && !skip_reprojection { MOTION_PASS } else { input };
        let finished = if finish { FINISH } else { output };
        // Sharpening is the last pass, on what SMAA made (as GL).
        let smoothed = if smaa { SMAA_BLEND } else { finished };
        let sharpen = w.sharpening().is_some();
        self.prepare(
            c,
            w,
            size,
            serial,
            mirror.is_some(),
            post,
            finish,
            fx.bloom > 0.,
            smaa,
            fog_size,
            (depth_needed || moving) && !reuse_depth,
            reuse_depth,
            overlay || moving,
            selected.as_ref().map(|p| p.4),
        )?;
        let mut fresh = false;
        let mut first = 0;
        let capture = if let (Some(p), Some(cap)) = (w.active_probe(), &mut self.probe) {
            if self.selection.objects.is_empty() {
                cap.valid = false;
                None
            } else {
                fresh = !cap.valid
                    || !Rc::ptr_eq(&cap.identity, &p.identity)
                    || cap.center.distance_squared(p.center) > (p.radius * 0.5).powi(2);
                if !fresh {
                    first = cap.next;
                }
                Some(p)
            }
        } else {
            None
        };
        let face_count = capture.map_or(0, |p| if w.warming_shaders() { 6 } else { p.budget });
        let mut data = Vec::new();
        let mut dynamic = HashMap::new();
        for (i, (_, _, changed)) in self.meshes.iter().enumerate() {
            if *changed {
                dynamic.insert(i, push(&mut data, &gpu::vertex_streams(&w.meshes[i].vertices), 16));
            }
        }
        // Every skin's joints, once per frame; a skinned draw binds its window of them.
        let joints = push(&mut data, bytes(&w.palette.borrow().rows), c.prep.uniform_align);
        // A still sun over still casters: last frame's map is this frame's.
        let sun_key = light.and_then(|l| gpu::sun_shadow_key(w, l, &casters, |m| self.meshes[m].2));
        let drawn = self.listed.is_none() && !w.warming_shaders();
        let keep_sun = drawn && sun_key.is_some() && sun_key == self.shadow_key;
        // A listed or warming state draws nothing: the map still shows what it showed.
        if drawn {
            self.shadow_key = sun_key;
        }
        // The near maps, and which of them are drawn: their casters, the sun or their place changed.
        let mut near_casters: [Option<Vec<gpu::Draw>>; 2] = [None, None];
        let near = match (w.active_near_shadows(), light, &mut self.near) {
            (Some(_), Some(light), Some(maps)) => {
                let places = near_shadows::places(w, vp, light);
                for (i, place) in places.into_iter().enumerate() {
                    let Some(place) = place else { continue };
                    let mine: Vec<_> = casters.iter().filter(|d| d.near & 1 << i != 0).copied().collect();
                    let key = gpu::sun_shadow_key(w, near_shadows::matrix(light, place), &mine, |m| self.meshes[m].2);
                    if !drawn || key.is_none() || key != maps.keys[i] {
                        if drawn {
                            maps.keys[i] = key;
                        }
                        near_casters[i] = Some(mine);
                    }
                }
                Some(places.map(|p| p.unwrap_or(near_shadows::NOWHERE)))
            }
            _ => None,
        };
        let occlusion = w.active_ambient();
        let half = half(size);
        // Sky domes and overlays that leave no depth in the frame leave none here.
        let solid: Vec<gpu::Draw> = draws.iter().filter(|d| {
            let m = &w.materials[d.mat.0];
            occlusion.is_some() && d.opacity == 255 && m.blend == Blend::Opaque && m.depth_test && m.depth_write
        }).copied().collect();
        let mut passes = Vec::new();
        let shadow = self.shadow.as_ref().unwrap();
        let view = |i: usize| {
            self.targets[i]
                .as_ref()
                .map(|t| t.images[0].view)
                .unwrap_or(c.blank.view)
        };
        // Replay depth writers at 1x because Android
        // Vulkan 1.1 does not guarantee multisampled depth resolve.
        for id in std::iter::once(SUN_DEPTH)
            .chain([NEAR, NEAR_TWO])
            .chain(FIRST_FACE..FIRST_FACE + face_count as usize)
            .chain([AMBIENT_DEPTH, AMBIENT, AMBIENT_ROWS, AMBIENT_COLUMNS])
            .chain(if fade {
                [MIRROR, SELECTED, CAMERA_DEPTH, MAIN]
            } else {
                [MIRROR, SELECTED, MAIN, CAMERA_DEPTH]
            })
            .chain([
                MASK,
                OVERLAY,
                MOTION_PASS,
                FOG,
                BLOOM,
                BLOOM_ROWS,
                BLOOM_COLUMNS,
                FINISH,
                SMAA_EDGE,
                SMAA_WEIGHT,
                SMAA_BLEND,
                SHARPEN,
            ])
        {
            let face = (id >= FIRST_FACE).then(|| (first + (id - FIRST_FACE) as u8) % 6);
            let camera = face.map(|f| capture.unwrap().camera(f));
            if (id == MIRROR && mirror.is_none())
                || (id == CAMERA_DEPTH && (!depth_needed || reuse_depth))
                || (id == SUN_DEPTH && keep_sun)
                || (id == OVERLAY && !overlay)
                || (id == MOTION_PASS && skip_reprojection)
                || (matches!(id, SMAA_EDGE | SMAA_WEIGHT | SMAA_BLEND) && !smaa)
                || (id == SHARPEN && !sharpen)
                || (matches!(id, AMBIENT_DEPTH | AMBIENT | AMBIENT_ROWS | AMBIENT_COLUMNS) && occlusion.is_none())
                || (matches!(id, BLOOM_ROWS | BLOOM_COLUMNS) && !(hdr && fx.bloom > 0.))
                || (matches!(id, NEAR | NEAR_TWO) && near_casters[id - NEAR].is_none())
            {
                continue;
            }
            let camera_depth = id == CAMERA_DEPTH || id == AMBIENT_DEPTH;
            let near_map = matches!(id, NEAR | NEAR_TWO).then(|| id - NEAR);
            let depth = camera_depth || id == SUN_DEPTH || near_map.is_some();
            let reflected = id == MIRROR || id == SELECTED;
            let fullscreen = fullscreen(id);
            let (fb, dim, ms, pass) = if let Some(i) = near_map {
                let maps = self.near.as_ref().unwrap();
                (maps.layers[i].1, ISize::new(maps.size.0, maps.size.0), ONE, self.pass)
            } else if id == AMBIENT_DEPTH {
                let Some(target) = self.ambient_depth.as_ref() else {
                    continue;
                };
                (target.fb, target.size, ONE, self.fine_pass)
            } else if depth {
                let target = if camera_depth {
                    let Some(target) = self.scene_depth.as_ref() else {
                        continue;
                    };
                    target
                } else {
                    shadow
                };
                (target.fb, target.size, ONE, self.pass)
            } else {
                let Some(t) = &self.targets[image(id)] else {
                    continue;
                };

                (
                    t.framebuffer,
                    t.size,
                    t.samples,
                    match (color_only(c, id), hdr && float(id)) {
                        (true, light) => c.prep.dev.post_passes[!light as usize],
                        (false, true) => c.prep.dev.hdr_passes[pass_index(t.samples)],
                        (false, false) => c.prep.dev.passes[pass_index(t.samples)],
                    },
                )
            };
            let state = State {
                pass,
                ms,
                depth,
                mirror: reflected,
                receive: false,
                post: fullscreen,
                cull: false,
                test: false,
                write: false,
                bias: false,
                blend: 0,
            };
            let kept = (id == MAIN).then(|| self.main_depth.as_ref()).flatten();
            let mut pass = Pass {
                face,
                begin: kept.map(|_| keep_pass(c, hdr)),
                fb: kept.map_or(fb, |m| m.0.fb),
                size: dim,
                state,
                bindings: vec![],
                draws: vec![],
                clear: if id == MAIN {
                    w.clear_color().extend(1.).to_array()
                } else {
                    [0.; 4]
                },
            };
            // First use of Vulkan constant-alpha pipelines can block for hundreds
            // of milliseconds. Prepare only variants requested by distance fades.
            if self.listed.is_some() && matches!(id, MAIN | SUN_DEPTH | MIRROR | AMBIENT_DEPTH) {
                // Distant LODs of every visible node, whichever one the camera picked, in each
                // pass that draws them: the view, the sun's shadow (casters) and the mirror.
                for (mat, skinned) in gpu::distant_materials(w, id == SUN_DEPTH) {
                    let m = &w.materials[mat.0];
                    if id == AMBIENT_DEPTH && !(m.blend == Blend::Opaque && m.depth_test && m.depth_write) {
                        continue;
                    }
                    request(gpu::skinned(gpu::material_key(w, m, depth), skinned), state.material(m, false));
                }
            }
            if id == MAIN && (self.previous.is_none() || self.listed.is_some()) {
                for (mat, skinned) in gpu::fade_materials(w) {
                    let m = &w.materials[mat.0];
                    let source = gpu::skinned(gpu::material_key(w, m, false), skinned);
                    let variant = state.material(m, true);
                    if !request(source, variant) {
                        // Refused: the draws that want it say so (`emit`).
                        let _ = pipeline(
                            &mut self.programs,
                            &c.prep.dev.device,
                            c.prep.dev.cache,
                            w.vulkan_pack,
                            source,
                            variant,
                        );
                    }
                }
            }
            // Uniforms and textures depend on material and pass only. Mesh, opacity,
            // pipeline and instance offsets stay per draw, including transparent draws.
            // Point lights differ per draw (`Batch::lights`), so they are part of the key.
            let lights = std::cell::Cell::new(0u16);
            // `Draw::skin` of the draw being emitted: its joints are bound with the uniforms.
            let window = std::cell::Cell::new(0u32);
            let mut by_material = HashMap::new();
            // The specialised text per (material, general text) within the pass.
            let mut spec_text: HashMap<(Option<usize>, usize), Option<&'static str>> = HashMap::new();
            let mut emit = |key: Key,
                            values: &[(&str, Uniform)],
                            mat: Option<usize>,
                            mesh: usize,
                            opacity: u8,
                            instances: &[[f32; 24]]|
             -> Result<()> {
                let key = gpu::skinned(key, window.get() > 0);
                let m = mat.map(|i| &w.materials[i]);
                let bias = m.and_then(|m| m.polygon_offset).filter(|_| !depth);
                let mut state = m.map_or(state, |m| state.material(m, opacity < 255));
                if id == MASK && m.is_some() {
                    state.post = false;
                    state.test = false;
                    state.write = false;
                    state.blend = 5;
                }
                if id == OVERLAY && m.is_some() {
                    state.post = false;
                    state.test = false;
                    state.write = false;
                    state.blend = if key.1 == gpu::ssr::key(w).1 {
                        4
                    } else {
                        0
                    };
                }
                state.receive = id == MAIN
                    && capture.is_some()
                    && m.is_some_and(|mat| {
                        mat.probe_strength > 0.
                            && mat.shading == crate::world::Shading::MetallicRoughness
                    });
                if request(key, state) {
                    return Ok(());
                }
                // A specialised program (`World3D::specialized_shaders`) when its pipeline for this
                // exact state is ready; else the general one, and the worker is told it was wanted.
                let mut key = key;
                if id == MAIN && m.is_some() && self.spec.on(w)
                    && let Some(fs) = *spec_text.entry((mat, key.1.as_ptr() as usize ^ key.1.len()))
                        .or_insert_with(|| gpu::specialised(key.1, values))
                {
                    let sk = (key.0, fs);
                    let sid = (ProgramId::from(sk), state.receive);
                    if self.programs.get(&sid).is_some_and(|p| p.pipelines.contains_key(&state)) {
                        key = sk;
                    } else {
                        self.spec.want(sid, sk, state);
                    }
                }
                if crate::render::debug_flag("listdump")
                    && !self.programs.get(&(ProgramId::from(key), state.receive)).is_some_and(|q| q.pipelines.contains_key(&state))
                {
                    log!("Add3D World3D: drawing material {:?} pass {id} asks a new {}", mat, describe(key, &state));
                }
                // Refused by the driver: an object is left out, an effect goes off (`refused.rs`).
                if !self.programs.contains_key(&(ProgramId::from(key), state.receive)) && w.refused.has(key, state.receive) {
                    return w.refused.add(key, state.receive, "refused before");
                }
                let (program, pipe) = match pipeline(
                    &mut self.programs,
                    &c.prep.dev.device,
                    c.prep.dev.cache,
                    w.vulkan_pack,
                    key,
                    state,
                ) {
                    Ok(found) => found,
                    Err(e) if e.contains("DEVICE_LOST") => return Err(e),
                    Err(e) => return w.refused.add(key, state.receive, &e),
                };
                let key = (ProgramId::from(key), state.receive);
                // Each moving root has its own prior matrix, even with shared material.
                let unique = if id == OVERLAY || id == MASK {
                    pass.draws.len()
                } else {
                    0
                };
                let fading = fade
                    && id == MAIN
                    && m.is_some_and(|m| m.depth_fade > 0. && m.blend != Blend::Opaque);
                let bindings = *by_material.entry((mat, unique, lights.get(), window.get(), key)).or_insert_with(|| {
                    let mut extra = Vec::new();
                    if fading {
                        let rc = w.render_camera();
                        extra.push(("depthFade", Uniform::Float(m.unwrap().depth_fade)));
                        extra.push((
                            "depthCamera",
                            Uniform::Vec3(glam::Vec3::new(rc.near, rc.far, rc.ortho_height.is_some() as u8 as f32)),
                        ));
                    }
                    if state.receive {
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
                    if let Some([a, b]) = near.filter(|_| !depth && !fullscreen) {
                        extra.push(("nearShadowA", Uniform::Vec3(a)));
                        extra.push(("nearShadowB", Uniform::Vec3(b)));
                    }
                    // Only the main pass reads the shade; uniforms start at 0, which is off.
                    if let Some(a) = occlusion.filter(|_| id == MAIN) {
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
                    let joints = joints + window.get().saturating_sub(1) as u64 * (crate::world::skin::WINDOW * 16) as u64;
                    let blocks = blocks(program, &mut data, c.prep.uniform_align, values, joints);
                    let mut textures = Vec::new();
                    for t in &program.code.textures {
                        let (image, sampler) = match t.name.as_str() {
                            "dynamicCube" => (self.probe.as_ref().unwrap().image.view, 0),
                            "opaqueDepthMap" if fading => (
                                self.scene_depth.as_ref().map_or(c.blank.view, |s| s.img.view),
                                3,
                            ),
                            "environmentMap" => (sky_image(&self.cube, &self.skies, w, 0).view, 0),
                            "environmentNext" => (sky_image(&self.cube, &self.skies, w, 1).view, 0),
                            "shadowMap" => (shadow.img.view, 2),
                            "nearShadowMap" if let Some(n) = self.near.as_ref() => (n.all, 2),
                            "ambientMap" => (view(AMBIENT), 3),
                            "u_depth" => (self.ambient_depth.as_ref().map_or(c.blank.view, |s| s.img.view), 3),
                            "u_ao" => (view(if id == AMBIENT_ROWS { AMBIENT } else { AMBIENT_ROWS }), 3),
                            "planarMap" if !reflected && mirror.is_some() => (view(MIRROR), 0),
                            "sourceImage" if id == MOTION_PASS => (view(input), 0),
                            "sourceImage" if id == OVERLAY || id == MASK => (view(MAIN), 0),
                            "sceneColor" if id == OVERLAY => {
                                (view(if selected.is_some() { MASK } else { MAIN }), 0)
                            }
                            "selectedMirror" if id == OVERLAY => (view(SELECTED), 0),
                            "sceneDepth" | "imageDepth" | "opaqueDepth" if fullscreen => (
                                self.main_depth
                                    .as_ref()
                                    .map(|m| m.0.img.view)
                                    .or(self.scene_depth.as_ref().map(|s| s.img.view))
                                    .unwrap_or(c.blank.view),
                                3,
                            ),
                            "lookTable" => (w.look_table().map_or(c.blank.view, |t| self.textures[t.0].view), 0),
                            "noiseField" if fullscreen => (self.noise.as_ref().unwrap().view, 1),
                            "imageColor" if fullscreen => (view(output), 0),
                            "imageBloom" if id == FINISH || id == BLOOM_ROWS => (view(BLOOM), 0),
                            "imageBloom" if id == BLOOM_COLUMNS => (view(BLOOM_ROWS), 0),
                            // SMAA: the finished image, then the edges, then the weights.
                            "sourceTex" if id == SMAA_EDGE || id == SMAA_BLEND => (view(finished), 0),
                            "sourceTex" if id == SHARPEN => (view(smoothed), 0),
                            "sourceTex" if id == SMAA_WEIGHT => (view(SMAA_EDGE), 0),
                            // Predicated edges: the main pass's own one-sample depth, or the camera depth
                            // drawn before it for `depth_fade`.
                            "tableA" if id == SMAA_EDGE => (
                                self.main_depth.as_ref().map(|m| &m.0).or(self.scene_depth.as_ref()).map_or(c.blank.view, |s| s.img.view),
                                3,
                            ),
                            "tableA" if id == SMAA_WEIGHT => (self.smaa_tables.as_ref().unwrap()[0].view, 0),
                            "tableA" if id == SMAA_BLEND => (view(SMAA_WEIGHT), 0),
                            "tableB" if id == SMAA_WEIGHT => (self.smaa_tables.as_ref().unwrap()[1].view, 0),
                            "volumeMap" if fullscreen => (view(FOG), 0),
                            name => match m.and_then(|m| m.textures.get(name)) {
                                Some(id) => {
                                    (self.textures[id.0].view, w.textures[id.0].repeat as usize)
                                }
                                None => (c.blank.view, 0),
                            },
                        };
                        textures.push((image, self.samplers[sampler]));
                    }
                    let index = pass.bindings.len();
                    pass.bindings.push(MaterialBindings {
                        key,
                        blocks,
                        textures,
                    });
                    index
                });
                let offset = push(&mut data, bytes(instances), 16);
                pass.draws.push(Draw {
                    bindings,
                    pipe,
                    mesh,
                    offset,
                    count: instances.len() as u32,
                    alpha: opacity as f32 / 255.,
                    bias: bias.unwrap_or_default(),
                });
                Ok(())
            };
            if id == MASK {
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
                    window.set(group[0].skin);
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
            } else if id == OVERLAY {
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
                        window.set(first.skin);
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
                            gpu::ssr::key(w),
                            &args,
                            Some(first.mat.0),
                            first.mesh.0,
                            255,
                            &instances,
                        )?;
                        s.ssr_batches += 1;
                    }
                }
                if moving && w.warming_shaders() {
                    // Motion cannot be inferred from a single pose. Queue both cull modes.
                    for (i, m) in w.materials.iter().enumerate() {
                        if !m.own_vertex()
                            && m.blend == Blend::Opaque
                            && m.polygon_offset.is_none()
                        {
                            for skin in 0..=!w.skins.is_empty() as u32 {
                                window.set(skin);
                                emit(gpu::object_motion::KEY, &[], Some(i), 0, 255, &[])?;
                            }
                        }
                    }
                } else {
                    for (draw, prior, exposure) in self.objects.projected() {
                        window.set(draw.skin);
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
                }
            } else if id == FOG {
                let mut args = vec![];
                gpu::volume_pass::uniforms(w, vp, fog.unwrap(), |k, v| args.push((k, v)));
                emit(gpu::ray_key(w), &args, None, 0, 255, &[])?;
                s.batches += 1;
            } else if matches!(id, SMAA_EDGE | SMAA_WEIGHT | SMAA_BLEND) {
                let metrics = Uniform::Vec4(Vec4::new(1. / size.width as f32, 1. / size.height as f32, size.width as f32, size.height as f32));
                if id == SMAA_EDGE && (self.main_depth.is_some() || (fade && w.requested_samples() == 1)) && !crate::render::debug_flag("smaaluma") {
                    let range = gpu::smaa::depth_range(&w.camera);
                    emit(gpu::smaa::EDGE_DEPTH, &[("metrics", metrics), ("depthRange", range)], None, 0, 255, &[])?;
                } else {
                    emit(gpu::smaa::STAGES[id - SMAA_EDGE], &[("metrics", metrics)], None, 0, 255, &[])?;
                }
                s.batches += 1;
            } else if id == SHARPEN {
                let mut args = vec![];
                gpu::finish::sharpen_uniforms(w, size.width, size.height, |k, v| args.push((k, v)));
                emit(gpu::finish::SHARPEN, &args, None, 0, 255, &[])?;
                s.batches += 1;
            } else if let (AMBIENT | AMBIENT_ROWS | AMBIENT_COLUMNS, Some(a)) = (id, occlusion) {
                let args = [
                    ("u_inverse", Uniform::Matrix(vp.inverse())),
                    ("u_radius", Uniform::Float(a.radius)),
                    ("u_intensity", Uniform::Float(a.intensity)),
                    ("u_apart", Uniform::Float(a.radius * 0.5)),
                    ("u_dir", Uniform::Vec2(if id == AMBIENT_ROWS { [1., 0.] } else { [0., 1.] })),
                    ("u_camera", Uniform::Vec3(gpu::ambient::camera(w))),
                ];
                emit(if id == AMBIENT { gpu::ambient::shade() } else { gpu::ambient::BLUR }, &args, None, 0, 255, &[])?;
                s.ssr_batches += 1;
            } else if matches!(id, BLOOM | BLOOM_ROWS | BLOOM_COLUMNS | FINISH) {
                let mut args = vec![];
                gpu::finish::uniforms(w, size.width, size.height, fx, |k, v| args.push((k, v)));
                args.push(("stage", Uniform::Int(match id {
                    BLOOM => 1,
                    BLOOM_ROWS => 2,
                    BLOOM_COLUMNS => 3,
                    _ => 0,
                })));
                args.extend(w.finish_look(id == FINISH));
                args.push((
                    "volumeSize",
                    Uniform::Vec2(fog_size.map_or([0., 0.], |d| [d.width as f32, d.height as f32])),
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
                let (list, matrix) = if id == AMBIENT_DEPTH {
                    (&solid, vp)
                } else if camera_depth {
                    (&draws, vp)
                } else if let (Some(i), Some(places)) = (near_map, near) {
                    (near_casters[i].as_ref().unwrap(), near_shadows::matrix(light.unwrap(), places[i]))
                } else if depth {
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
                } else if id == SELECTED {
                    let p = selected.as_ref().unwrap();
                    (&p.2, p.1)
                } else if reflected {
                    let matrix = gpu::mirror_projection(vp, mirror.unwrap());
                    (&sea, matrix)
                } else {
                    (&draws, vp)
                };
                let mut extra = Stats::default();
                gpu::batches_at(
                    w,
                    list,
                    matrix,
                    light.unwrap_or_default(),
                    depth,
                    if id == SELECTED {
                        selected.as_ref().map(|p| p.0)
                    } else if reflected {
                        mirror
                    } else {
                        None
                    },
                    if camera_depth || id == SELECTED || face.is_some() {
                        &mut extra
                    } else {
                        s
                    },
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
                        window.set(b.skin);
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
            if face.is_some() {
                s.probe_faces += 1;
                s.probe_batches += pass.draws.len();
            }
            if id == SELECTED {
                s.planar_batches += pass.draws.len();
            }
            if id == AMBIENT_DEPTH {
                s.ssr_batches += pass.draws.len();
            } else if camera_depth {
                s.batches += pass.draws.len();
            }
            passes.push(pass)
        }
        if let Some((_, requests)) = pending {
            if let Some(listed) = self.listed.as_mut() {
                *listed = requests;
                return Ok(None);
            }
            let job = Warm::start(c, w, &self.programs, requests)?;
            job.report(w);
            self.warm = Some(job);
            return Ok(None);
        }
        s.uploads += data.len();
        let index = ok(c.slot((data.len() as u64).max(65536)))?;
        let d = &c.prep.dev.device;
        let pool = self.pool(d, index, passes.iter().map(|p| p.bindings.len()).sum())?;
        let slot = &mut c.slots[index];
        let cmd = slot.commands;
        let buf = slot.uniforms.buffer;
        // Slot fence has signalled. Mapped memory and descriptor pool are exclusive until submit.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), slot.uniforms.mapped, data.len());
            check(d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()))?;
            check(
                d.begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                ),
            )?;
            let (period, bits) = c.prep.timestamps;
            let query = if option_env!("ADD3D_TIMES") == Some("1") && bits > 0 {
                let (q, n) = self.queries.entry(index).or_insert_with(|| {
                    (
                        d.create_query_pool(
                            &vk::QueryPoolCreateInfo::default()
                                .query_type(vk::QueryType::TIMESTAMP)
                                .query_count(TIMES as u32),
                            None,
                        )
                        .unwrap_or_default(),
                        0,
                    )
                });
                if *q != vk::QueryPool::null() {
                    let mut t = [0u64; TIMES];
                    if *n > 1
                        && d.get_query_pool_results(
                            *q,
                            0,
                            &mut t[..*n],
                            vk::QueryResultFlags::TYPE_64,
                        )
                        .is_ok()
                    {
                        let mask = u64::MAX >> (64 - bits);
                        let times: Vec<_> = t[..*n]
                            .windows(2)
                            .map(|v| ((v[1].wrapping_sub(v[0]) & mask) as f32) * period * 1e-6)
                            .collect();
                        eprintln!("Add3DTimes {times:.2?}");
                    }
                    *n = passes.len() + 1;
                    d.cmd_reset_query_pool(cmd, *q, 0, TIMES as u32);
                    d.cmd_write_timestamp(cmd, S::TOP_OF_PIPE, *q, 0);
                    Some(*q)
                } else {
                    None
                }
            } else {
                None
            };
            for (number, pass) in passes.into_iter().enumerate() {
                let rect = vk::Rect2D {
                    offset: Default::default(),
                    extent: vk::Extent2D {
                        width: pass.size.width as u32,
                        height: pass.size.height as u32,
                    },
                };
                let depth = vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.,
                        stencil: 0,
                    },
                };
                let clears = [
                    vk::ClearValue {
                        color: vk::ClearColorValue {
                            float32: pass.clear,
                        },
                    },
                    depth,
                ];
                let info = vk::RenderPassBeginInfo::default()
                    .render_pass(pass.begin.unwrap_or(pass.state.pass))
                    .framebuffer(pass.fb)
                    .render_area(rect)
                    .clear_values(if pass.state.depth {
                        &clears[1..]
                    } else {
                        &clears
                    });
                d.cmd_begin_render_pass(cmd, &info, vk::SubpassContents::INLINE);
                d.cmd_set_viewport(
                    cmd,
                    0,
                    &[vk::Viewport {
                        x: 0.,
                        y: 0.,
                        width: pass.size.width as f32,
                        height: pass.size.height as f32,
                        min_depth: 0.,
                        max_depth: 1.,
                    }],
                );
                d.cmd_set_scissor(cmd, 0, &[rect]);
                // Keep descriptor sets within this pass and its fenced submission slot.
                let mut descriptors = Vec::with_capacity(pass.bindings.len());
                for material in pass.bindings {
                    let p = &self.programs[&material.key];
                    let sets = check(
                        d.allocate_descriptor_sets(
                            &vk::DescriptorSetAllocateInfo::default()
                                .descriptor_pool(pool)
                                .set_layouts(&p.layouts),
                        ),
                    )?;
                    let buffers: [_; 4] = std::array::from_fn(|i| vk::DescriptorBufferInfo {
                        buffer: buf,
                        offset: material.blocks[i],
                        range: p.code.blocks[i].size as u64,
                    });
                    let images: Vec<_> = material
                        .textures
                        .iter()
                        .map(|&(image_view, sampler)| vk::DescriptorImageInfo {
                            image_view,
                            sampler,
                            image_layout: READ,
                        })
                        .collect();
                    let mut writes = Vec::with_capacity(4 + 2 * images.len());
                    for (i, b) in buffers.iter().enumerate() {
                        if b.range > 0 {
                            writes.push(
                                vk::WriteDescriptorSet::default()
                                    .dst_set(sets[0])
                                    .dst_binding(i as u32)
                                    .descriptor_type(D::UNIFORM_BUFFER)
                                    .buffer_info(std::slice::from_ref(b)),
                            );
                        }
                    }
                    for (t, img) in p.code.textures.iter().zip(&images) {
                        for (i, ty) in [D::SAMPLED_IMAGE, D::SAMPLER].into_iter().enumerate() {
                            writes.push(
                                vk::WriteDescriptorSet::default()
                                    .dst_set(sets[1])
                                    .dst_binding(t.binding + i as u32)
                                    .descriptor_type(ty)
                                    .image_info(std::slice::from_ref(img)),
                            )
                        }
                    }
                    d.update_descriptor_sets(&writes, &[]);
                    descriptors.push((p.layout, sets));
                }
                let mut pipeline = None;
                let mut bound = None;
                let mut bias = None;
                let mut alpha = None;
                let mut mesh = None;
                for draw in pass.draws {
                    if pipeline != Some(draw.pipe) {
                        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, draw.pipe);
                        pipeline = Some(draw.pipe);
                    }
                    if bound != Some(draw.bindings) {
                        let (layout, sets) = &descriptors[draw.bindings];
                        d.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            *layout,
                            0,
                            sets,
                            &[],
                        );
                        bound = Some(draw.bindings);
                    }
                    if bias != Some(draw.bias) {
                        d.cmd_set_depth_bias(cmd, draw.bias.1, 0., draw.bias.0);
                        bias = Some(draw.bias);
                    }
                    if alpha != Some(draw.alpha) {
                        d.cmd_set_blend_constants(cmd, &[0., 0., 0., draw.alpha]);
                        alpha = Some(draw.alpha);
                    }
                    if draw.count == 0 {
                        d.cmd_draw(cmd, 3, 1, 0, 0)
                    } else {
                        let (v, i, _) = &self.meshes[draw.mesh];
                        let (vertex, offset) =
                            dynamic.get(&draw.mesh).map_or((v.buffer, 0), |&o| (buf, o));
                        let count = w.meshes[draw.mesh].vertices.len();
                        let [a, b, c] = gpu::stream_offsets(count).map(|o| offset + o as vk::DeviceSize);
                        d.cmd_bind_vertex_buffers(cmd, 0, &[vertex, buf, vertex, vertex], &[a, draw.offset, b, c]);
                        if mesh != Some(draw.mesh) {
                            let short = count <= u16::MAX as usize;
                            d.cmd_bind_index_buffer(cmd, i.buffer, 0, if short { vk::IndexType::UINT16 } else { vk::IndexType::UINT32 });
                            mesh = Some(draw.mesh);
                        }
                        let r = &w.meshes[draw.mesh].range;
                        d.cmd_draw_indexed(cmd, r.len() as u32, draw.count, r.start as u32, 0, 0);
                    }
                }
                d.cmd_end_render_pass(cmd);
                if let Some(f) = pass.face {
                    self.probe.as_ref().unwrap().store(
                        d,
                        cmd,
                        self.targets[PROBE_FACE].as_ref().unwrap().color,
                        f,
                        fresh && f == first,
                    );
                }
                if let Some(q) = query {
                    d.cmd_write_timestamp(cmd, S::BOTTOM_OF_PIPE, q, number as u32 + 1)
                }
            }
            check(d.end_command_buffer(cmd))?;
            check(d.queue_submit(
                c.prep.queue,
                &[vk::SubmitInfo::default().command_buffers(&[cmd])],
                slot.fence,
            ))?;
            slot.busy = true;
        }
        if self.previous.is_none() {
            save_pipelines(&c.prep.dev);
            log!(
                "Add3D Vulkan World3D: submitted {} programs, {} main, {} shadow, {} reflection batches",
                self.programs.len(),
                s.batches,
                s.shadow_batches,
                s.reflection_batches
            );
        }
        if let Some(p) = capture {
            let cap = self.probe.as_mut().unwrap();
            cap.valid = true;
            cap.next = (first + face_count) % 6;
            cap.center = p.center;
            cap.identity = p.identity.clone();
        }
        self.previous = Some((vp, w.camera.eye, w.time));
        Ok(Some(
            self.targets[if sharpen { SHARPEN } else { smoothed }]
                .as_ref()
                .unwrap()
                .color,
        ))
    }
}
pub(crate) fn draw(
    w: &World3D,
    gpu: &mut Gpu,
    size: ISize,
    aspect: f32,
    s: &mut Stats,
) -> Option<Image> {
    let epoch = gpu.epoch();
    let family = gpu.vulkan_handles()?.queue_family;
    let image = CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None
        }
        if slot.is_none() {
            *slot = Context::new(gpu, epoch)
        }
        let Some(c) = slot.as_mut() else {
            if w.warming_shaders() {
                *w.warmup.borrow_mut() = Some(Err("Vulkan context initialization failed".into()));
            }
            return None;
        };
        c.free_retired(gpu.completed_serial());
        let id = Rc::downgrade(&w.lifetime);
        let mut r = None;
        for (key, old) in std::mem::take(&mut c.worlds) {
            if key.ptr_eq(&id) {
                r = Some(old)
            } else if key.strong_count() == 0 {
                unsafe { c.prep.dev.device.queue_wait_idle(c.prep.queue).ok()? };
                old.free(c)
            } else {
                c.worlds.push((key, old))
            }
        }
        // A new device answers again about shaders the last one refused.
        let mut r = r.unwrap_or_else(|| {
            w.refused.clear();
            Resources::default()
        });
        let result = if r.failed {
            None
        } else {
            match r.frame(c, w, size, aspect, s, gpu.frame_serial(), false) {
                Ok(image) => image,
                Err(e) => {
                    fail!("Add3D Vulkan World3D: {e}");
                    if w.warming_shaders() {
                        *w.warmup.borrow_mut() = Some(Err(e));
                    } else {
                        r.failed = true;
                    }
                    None
                }
            }
        };
        c.worlds.push((id, r));
        result
    })?;
    import(gpu, image, family, size)
}

/// External Skia owner. Borrow device and queue for host lifetime. No swapchain or
/// second Skia context. Only accessed from originating canvas render thread.
#[cfg(feature = "net-world")]
pub(crate) struct External {
    c: Box<Context>,
    world: Resources,
    serial: u64,
    pub(crate) failed: bool,
}

#[cfg(feature = "net-world")]
impl External {
    pub(crate) fn new(handles: drawnui::VulkanHandles) -> Option<Self> {
        let c = Box::new(Context::from_handles(handles, 1)?);
        Some(Self {
            c,
            world: Resources::default(),
            serial: 0,
            failed: false,
        })
    }
    pub(crate) fn cancel_warmup(&mut self) {
        if let Some(job) = self.world.warm.take() {
            let _ = job.finish(&mut self.world.programs, &self.c.prep.dev.device, None);
        }
    }
    pub(crate) fn is_current(&self) -> bool {
        true
    } // TLS owner, no current GL context
    pub(crate) fn render(
        &mut self,
        w: &World3D,
        size: ISize,
        stats: &mut Stats,
    ) -> Result<Option<[u64; 4]>> {
        self.serial += 1;
        let c = &mut self.c;
        let image = self.world.frame(
            c,
            w,
            size,
            size.width as f32 / size.height as f32,
            stats,
            self.serial,
            w.warming_shaders(),
        )?;
        // No frame-completion serial across this ABI. Wait only for replaced
        // targets (resize / sample count / post changes), never on steady frames.
        if !c.retired.borrow().is_empty() {
            check(unsafe { c.prep.dev.device.queue_wait_idle(c.prep.queue) })?;
            c.free_retired(u64::MAX);
        }
        let Some(image) = image else {
            return Ok(None);
        };
        let img = &self
            .world
            .targets
            .iter()
            .flatten()
            .find(|t| t.color == image)
            .ok_or("missing Vulkan resolve target")?
            .images[0];
        let allocation = unsafe { c.prep.dev.device.get_image_memory_requirements(image) };
        Ok(Some([
            image.as_raw(),
            img.memory.as_raw(),
            allocation.size,
            COLOR_USAGE.as_raw() as u64,
        ]))
    }
}
#[cfg(feature = "net-world")]
impl Drop for External {
    fn drop(&mut self) {
        unsafe {
            let _ = self.c.prep.dev.device.queue_wait_idle(self.c.prep.queue);
        }
        std::mem::take(&mut self.world).free(&self.c);
    }
}

type SpecId = (ProgramId, bool);
enum SpecJob {
    Program(Key, State),
    Pipeline(SpecId, [vk::ShaderModule; 2], vk::PipelineLayout, State),
}
enum SpecDone {
    Program(SpecId, Program, f64),
    Pipeline(SpecId, State, vk::Pipeline, f64),
    Failed(SpecId, State, String),
}
/// Specialised programs (`World3D::specialized_shaders`, F1): the general text with the draw's
/// switches built in as constants. Made during play on one worker thread, one at a time, for a
/// (program, state) the main pass asked for in `STABLE` frames in a row, starting `AFTER` frames
/// after warm-up; at most one finished result is taken into use per frame, at most `CAP` programs.
/// A failed one stays general (logged once). Dropped with the resources (lost device included).
#[derive(Default)]
struct Spec {
    worker: Option<(std::sync::mpsc::Sender<SpecJob>, std::sync::mpsc::Receiver<SpecDone>, std::thread::JoinHandle<()>)>,
    frames: u32,
    seen: HashMap<(SpecId, State), (u32, u32, Key)>,
    pending: Option<(SpecId, State)>,
    failed: std::collections::HashSet<(SpecId, State)>,
    made: usize,
    capped: bool,
    dead: bool,
}
impl Spec {
    const AFTER: u32 = 60;
    const STABLE: u32 = 30;
    const CAP: usize = 64;
    fn on(&self, w: &World3D) -> bool {
        w.specialized_shaders && self.frames > Self::AFTER && !self.dead
    }
    fn want(&mut self, sid: SpecId, key: Key, state: State) {
        let frame = self.frames;
        let e = self.seen.entry((sid, state)).or_insert((frame, 0, key));
        if e.0 + 1 == frame {
            e.1 += 1;
        } else if e.0 != frame {
            e.1 = 1;
        }
        e.0 = frame;
    }
    fn frame(&mut self, programs: &mut Programs, c: &Context, w: &World3D) {
        self.frames = self.frames.saturating_add(1);
        if !w.specialized_shaders || self.frames <= Self::AFTER || self.dead {
            return;
        }
        if self.worker.is_none() {
            let (tx, jobs) = std::sync::mpsc::channel::<SpecJob>();
            let (done, rx) = std::sync::mpsc::channel();
            let (device, cache, pack) = (c.prep.dev.device.clone(), c.prep.dev.cache, w.vulkan_pack);
            let job = std::thread::Builder::new().name("world-vk-spec".into()).spawn(move || {
                for job in jobs {
                    let t = std::time::Instant::now();
                    let ms = || t.elapsed().as_secs_f64() * 1000.;
                    let out = match job {
                        SpecJob::Program(key, state) => {
                            let sid = (ProgramId::from(key), state.receive);
                            match Program::new(&device, key, pack, state.receive).and_then(|mut p| match p.pipeline(&device, cache, state) {
                                Ok(_) => Ok(p),
                                Err(e) => { p.destroy(&device); Err(e) }
                            }) {
                                Ok(p) => SpecDone::Program(sid, p, ms()),
                                Err(e) => SpecDone::Failed(sid, state, e),
                            }
                        }
                        SpecJob::Pipeline(sid, modules, layout, state) => match make_pipeline(&device, cache, modules, layout, state) {
                            Ok(p) => SpecDone::Pipeline(sid, state, p, ms()),
                            Err(e) => SpecDone::Failed(sid, state, e),
                        },
                    };
                    if done.send(out).is_err() {
                        break;
                    }
                }
            });
            match job {
                Ok(job) => self.worker = Some((tx, rx, job)),
                Err(_) => return,
            }
        }
        let Some((tx, rx, _)) = self.worker.as_ref() else {
            return;
        };
        let out = match rx.try_recv() {
            Ok(out) => Some(out),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                // The worker panicked: no more specialised programs, the general ones draw.
                fail!("Add3D specialised program worker stopped, the general programs stay");
                self.dead = true;
                self.pending = None;
                if let Some((_, _, job)) = self.worker.take() {
                    let _ = job.join();
                }
                return;
            }
        };
        if let Some(out) = out {
            self.pending = None;
            match out {
                SpecDone::Program(sid, p, ms) => {
                    self.made += 1;
                    log!("Add3D specialised program {} ready in {ms:.0} ms (frame {})", self.made, self.frames);
                    programs.insert(sid, p);
                }
                SpecDone::Pipeline(sid, state, pipe, ms) => {
                    log!("Add3D specialised pipeline ready in {ms:.0} ms (frame {})", self.frames);
                    match programs.get_mut(&sid) {
                        Some(p) => { p.pipelines.insert(state, pipe); }
                        None => unsafe { c.prep.dev.device.destroy_pipeline(pipe, None) },
                    }
                }
                SpecDone::Failed(sid, state, e) => {
                    fail!("Add3D specialised program failed, the general one stays: {e}");
                    self.failed.insert((sid, state));
                }
            }
        }
        if self.pending.is_some() {
            return;
        }
        let last = self.frames - 1;
        let pick = self.seen.iter()
            .filter(|(k, (f, n, _))| *f == last && *n >= Self::STABLE && !self.failed.contains(k))
            .find(|((sid, state), _)| !programs.get(sid).is_some_and(|p| p.pipelines.contains_key(state)))
            .map(|(k, (_, _, key))| (*k, *key));
        if let Some(((sid, state), key)) = pick {
            let job = match programs.get(&sid) {
                Some(p) => SpecJob::Pipeline(sid, p.modules, p.layout, state),
                None if self.made >= Self::CAP => {
                    if !self.capped {
                        self.capped = true;
                        log!("Add3D specialised programs: cap of {} reached, the rest stay general", Self::CAP);
                    }
                    self.failed.insert((sid, state));
                    return;
                }
                None => SpecJob::Program(key, state),
            };
            if tx.send(job).is_ok() {
                self.pending = Some((sid, state));
            }
        }
        if self.seen.len() > 512 {
            self.seen.retain(|_, (f, _, _)| *f + 600 > last);
        }
    }
    fn stop(&mut self, d: &ash::Device) {
        if let Some((tx, rx, job)) = self.worker.take() {
            drop(tx);
            let _ = job.join();
            for out in rx.try_iter() {
                match out {
                    SpecDone::Program(_, p, _) => p.destroy(d),
                    SpecDone::Pipeline(_, _, pipe, _) => unsafe { d.destroy_pipeline(pipe, None) },
                    SpecDone::Failed(..) => {}
                }
            }
        }
    }
}
