//! World batches on Add3D's existing Vulkan context, render targets, submission slots and Skia imports.
use super::*;
use crate::render::vk_glsl::{self, Translated};
use crate::world::{
    Blend, Stats, Uniform, World3D,
    gpu::{self, Key, ProgramId},
};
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
    post: bool,
    cull: bool,
    test: bool,
    write: bool,
    bias: bool,
    blend: u8,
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

type Programs = HashMap<ProgramId, Program>;
type Request = (Key, State);

struct Warm {
    total: usize,
    ready: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    job: std::thread::JoinHandle<(Programs, Result<()>)>,
}

impl Warm {
    fn start(c: &Context, w: &World3D, programs: &mut Programs, requests: Vec<Request>) -> Result<Self> {
        use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}};
        // Shader modules, layouts and pipelines belong to this device. Only move
        // cache ownership after spawn succeeds. Queue submission stays on render thread.
        let device = c.prep.dev.device.clone();
        let cache = c.prep.dev.cache;
        let pack = w.vulkan_pack;
        let ready = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (progress, cancelled) = (ready.clone(), stop.clone());
        let total = requests.len();
        let (tx, rx) = std::sync::mpsc::channel::<Programs>();
        let job = std::thread::Builder::new().name("world-vk".into()).spawn(move || {
            let mut programs = rx.recv().unwrap_or_default();
            let result = requests.into_iter().try_for_each(|(source, state)| {
                if cancelled.load(Ordering::Relaxed) { return Err("warm-up cancelled".into()); }
                pipeline(&mut programs, &device, cache, pack, source, state)?;
                progress.fetch_add(1, Ordering::Relaxed);
                Ok(())
            });
            (programs, result)
        }).map_err(|e| e.to_string())?;
        tx.send(std::mem::take(programs)).map_err(|_| "Vulkan worker stopped".to_string())?;
        Ok(Self { total, ready, stop, job })
    }

    fn report(&self, w: &World3D) {
        *w.warmup.borrow_mut() = Some(Ok(crate::world::ShaderWarmup {
            ready: self.ready.load(std::sync::atomic::Ordering::Relaxed),
            total: self.total, parallel: true, complete: false,
        }));
    }

    fn finish(self, programs: &mut Programs, cancel: bool) -> Result<()> {
        if cancel { self.stop.store(true, std::sync::atomic::Ordering::Relaxed); }
        let (built, status) = self.job.join().map_err(|_| "Vulkan worker panicked".to_string())?;
        *programs = built;
        if cancel { Ok(()) } else { status }
    }
}

fn pipeline<'a>(
    programs: &'a mut HashMap<ProgramId, Program>,
    device: &ash::Device,
    cache: vk::PipelineCache,
    pack: &[u8],
    source: Key,
    state: State,
) -> Result<(&'a Program, vk::Pipeline)> {
    use std::collections::hash_map::Entry;
    let program = match programs.entry(ProgramId::from(source)) {
        Entry::Occupied(e) => e.into_mut(),
        Entry::Vacant(e) => e.insert(Program::new(device, source, pack)?),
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
    fn new(d: &ash::Device, key: Key, pack: &[u8]) -> Result<Self> {
        let code = vk_glsl::translate_with_pack(&gpu::world_fragment(key.0), &gpu::world_fragment(key.1), pack)?;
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
    fn pipeline(&mut self, device: &ash::Device, cache: vk::PipelineCache, state: State) -> Result<vk::Pipeline> {
        if let Some(p) = self.pipelines.get(&state) {
            return Ok(*p);
        }
        let stages = [Stage::VERTEX, Stage::FRAGMENT].map(|stage| {
            vk::PipelineShaderStageCreateInfo::default()
                .module(self.modules[(stage == Stage::FRAGMENT) as usize])
                .stage(stage)
                .name(c"main")
        });
        let bindings = [
            vk::VertexInputBindingDescription {
                binding: 0,
                stride: 112,
                input_rate: vk::VertexInputRate::VERTEX,
            },
            vk::VertexInputBindingDescription {
                binding: 1,
                stride: 96,
                input_rate: vk::VertexInputRate::INSTANCE,
            },
        ];
        let attrs: Vec<_> = [0, 12, 24, 32, 48, 64, 80, 96, 0, 16, 32, 48, 64, 80]
            .into_iter()
            .enumerate()
            .map(|(i, offset)| vk::VertexInputAttributeDescription {
                location: i as u32,
                binding: (i >= 8) as u32,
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
        let samples = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(state.ms);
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
            3 => (
                B::CONSTANT_ALPHA,
                B::ONE_MINUS_CONSTANT_ALPHA,
                B::ZERO,
                B::ONE,
            ),
            _ => (B::ONE, B::ONE, B::ONE, B::ONE),
        };
        let attachment = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)
            .blend_enable(state.blend != 0)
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
            .layout(self.layout)
            .render_pass(state.pass);
        let p = unsafe {
            device.create_graphics_pipelines(cache, &[info], None)
        }
        .map_err(|(_, e)| format!("pipeline {e:?}"))?[0];
        self.pipelines.insert(state, p);
        Ok(p)
    }
}
struct Shadow {
    size: i32,
    img: Img,
    fb: vk::Framebuffer,
}
fn shadow_pass(d: &ash::Device) -> Result<vk::RenderPass> {
    let a = [vk::AttachmentDescription::default()
        .format(vk::Format::D16_UNORM)
        .samples(ONE)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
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
    meshes: Vec<(Buffer, Buffer, bool)>,
    textures: Vec<Img>,
    cube: Option<(u64, Img)>,
    shadow: Option<Shadow>,
    pass: vk::RenderPass,
    samplers: Vec<vk::Sampler>,
    queries: HashMap<usize, (vk::QueryPool, usize)>,
    pools: HashMap<usize, (usize, vk::DescriptorPool)>,
    targets: [Option<Target>; 3],
    previous: Option<(Mat4, Vec3, f32)>,
    failed: bool,
}
impl Resources {
    pub(super) fn free(mut self, c: &Context) {
        // Join before destroying render passes, shader layouts or device cache.
        if let Some(job) = self.warm.take() { let _ = job.finish(&mut self.programs, true); }
        let d = &c.prep.dev.device;
        unsafe {
            for (q, _) in self.queries.values() {
                d.destroy_query_pool(*q, None)
            }
            for (_, pool) in self.pools.values() {
                d.destroy_descriptor_pool(*pool, None)
            }
            for (_, p) in self.programs {
                for (_, pipe) in p.pipelines {
                    d.destroy_pipeline(pipe, None)
                }
                for m in p.modules {
                    d.destroy_shader_module(m, None)
                }
                d.destroy_pipeline_layout(p.layout, None);
                for l in p.layouts {
                    d.destroy_descriptor_set_layout(l, None)
                }
            }
            for s in self.samplers {
                d.destroy_sampler(s, None)
            }
            if let Some(s) = self.shadow {
                d.destroy_framebuffer(s.fb, None);
                c.free_image(&s.img)
            }
            d.destroy_render_pass(self.pass, None);
        }
        for (v, i, _) in self.meshes {
            c.free_buffer(&v);
            c.free_buffer(&i)
        }
        for img in self.textures {
            c.free_image(&img)
        }
        if let Some((_, img)) = self.cube {
            c.free_image(&img)
        }
    }
    fn prepare(
        &mut self,
        c: &Context,
        w: &World3D,
        size: ISize,
        serial: u64,
        mirror: bool,
        post: bool,
    ) -> Result<()> {
        let d = &c.prep.dev.device;
        if self.pass == vk::RenderPass::null() {
            self.pass = shadow_pass(d)?;
            for i in 0..3 {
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
                self.samplers
                    .push(check(unsafe { d.create_sampler(&info, None) })?);
            }
        }
        let n = w.shadow.map_or(1, |s| s.resolution);
        if self.shadow.as_ref().is_none_or(|s| s.size != n) {
            if let Some(old) = self.shadow.take() {
                unsafe {
                    check(d.queue_wait_idle(c.prep.queue))?;
                    d.destroy_framebuffer(old.fb, None)
                }
                c.free_image(&old.img)
            }
            let img = ok(c.image(
                vk::Format::D16_UNORM,
                ISize::new(n, n),
                1,
                ONE,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                vk::ImageAspectFlags::DEPTH,
            ))?;
            let fb = check(unsafe {
                d.create_framebuffer(
                    &vk::FramebufferCreateInfo::default()
                        .render_pass(self.pass)
                        .attachments(&[img.view])
                        .width(n as u32)
                        .height(n as u32)
                        .layers(1),
                    None,
                )
            })?;
            self.shadow = Some(Shadow { size: n, img, fb });
        }
        for (i, enabled) in [true, mirror, post].into_iter().enumerate() {
            if !enabled {
                self.targets[i] = None;
                continue;
            }
            let dim = if i == 1 {
                ISize::new((size.width / 3).max(1), (size.height / 3).max(1))
            } else {
                size
            };
            ok(c.target(&mut self.targets[i], dim, (if w.msaa && i == 0 {4} else {1}, true), serial, false, false, false, false))?;
            self.targets[i].as_mut().unwrap().serial = serial;
        }
        for (i, m) in w.meshes.iter().enumerate() {
            if i == self.meshes.len() {
                self.meshes.push((
                    ok(c.buffer_with(vk::BufferUsageFlags::VERTEX_BUFFER, bytes(&m.vertices)))?,
                    ok(c.buffer_with(vk::BufferUsageFlags::INDEX_BUFFER, bytes(&m.indices)))?,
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
                let img = if t.coverage.is_some() {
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
    key: ProgramId,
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
struct Pass {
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
fn blocks(p: &Program, data: &mut Vec<u8>, alignment: u64, values: &[(&str, Uniform)]) -> [u64; 4] {
    std::array::from_fn(|i| {
        let b = &p.code.blocks[i];
        if b.size == 0 {
            return 0;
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
                }
            }
        }
        start as u64
    })
}
impl Resources {
    fn frame(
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
            job.finish(&mut self.programs, cancelled)?;
            if !cancelled {
                *w.warmup.borrow_mut() = Some(Ok(crate::world::ShaderWarmup {
                    ready: total, total, parallel: true, complete: true,
                }));
                if prepare_only { return Ok(None); }
            }
        }
        let mut pending = w.warming_shaders().then(|| (std::collections::HashSet::new(), Vec::new()));
        let mut request = |source: Key, state: State| {
            if let Some((seen, list)) = &mut pending {
                if seen.insert((ProgramId::from(source), state)) { list.push((source, state)); }
                true
            } else { false }
        };
        let vp = w.camera.view_projection(aspect);
        let light = w.shadow.map(|sh| sh.matrix(w.sun_direction.normalize()));
        let (draws, casters) = gpu::collect(w, vp, light, s);
        let mirror = w.mirror_y.filter(|h| w.camera.eye.y > *h);
        let post = (w.shutter > 0. || w.heat_haze.iter().any(Option::is_some))
            && w.camera.ortho_height.is_none();
        self.prepare(c, w, size, serial, mirror.is_some(), post)?;
        let mut data = Vec::new();
        let mut dynamic = HashMap::new();
        for (i, (_, _, changed)) in self.meshes.iter().enumerate() {
            if *changed {
                dynamic.insert(i, push(&mut data, bytes(&w.meshes[i].vertices), 16));
            }
        }
        let mut passes = Vec::new();
        let shadow = self.shadow.as_ref().unwrap();
        let view = |i: usize| {
            self.targets[i]
                .as_ref()
                .map(|t| t.images[0].view)
                .unwrap_or(c.blank.view)
        };
        for id in [3, 1, 0, 2] {
            let depth = id == 3;
            let reflected = id == 1;
            let fullscreen = id == 2;
            let (fb, dim, ms, pass) = if depth {
                (
                    shadow.fb,
                    ISize::new(shadow.size, shadow.size),
                    ONE,
                    self.pass,
                )
            } else {
                let Some(t) = &self.targets[id] else { continue };

                (
                    t.framebuffer,
                    t.size,
                    t.samples,
                    c.prep.dev.passes[pass_index(t.samples)],
                )
            };
            let state = State {
                pass,
                ms,
                depth,
                mirror: reflected,
                post: fullscreen,
                cull: false,
                test: false,
                write: false,
                bias: false,
                blend: 0,
            };
            let mut pass = Pass {
                fb,
                size: dim,
                state,
                bindings: vec![],
                draws: vec![],
                clear: if id == 0 {
                    w.clear.extend(1.).to_array()
                } else {
                    [0.; 4]
                },
            };
            // First use of Vulkan constant-alpha pipelines can block for hundreds
            // of milliseconds. Prepare only variants requested by distance fades.
            if id == 0 && self.previous.is_none() {
                for mat in gpu::fade_materials(w) {
                    let m = &w.materials[mat.0];
                    let source = gpu::material_key(w, m, false);
                    let variant = state.material(m, true);
                    if !request(source, variant) {
                        pipeline(&mut self.programs, &c.prep.dev.device, c.prep.dev.cache, w.vulkan_pack, source, variant)?;
                    }
                }
            }
            // Uniforms and textures depend on material and pass only. Mesh, opacity,
            // pipeline and instance offsets stay per draw, including transparent draws.
            let mut by_material = HashMap::new();
            let mut emit = |key: Key,
                            values: &[(&str, Uniform)],
                            mat: Option<usize>,
                            mesh: usize,
                            opacity: u8,
                            instances: &[[f32; 24]]|
             -> Result<()> {
                let m = mat.map(|i| &w.materials[i]);
                let bias = m.and_then(|m| m.polygon_offset).filter(|_| !depth);
                let state = m.map_or(state, |m| state.material(m, opacity < 255));
                if request(key, state) { return Ok(()); }
                let (program, pipe) = pipeline(&mut self.programs, &c.prep.dev.device, c.prep.dev.cache, w.vulkan_pack, key, state)?;
                let key = ProgramId::from(key);
                let bindings = *by_material.entry(mat).or_insert_with(|| {
                    let blocks = blocks(program, &mut data, c.prep.uniform_align, values);
                    let mut textures = Vec::new();
                    for t in &program.code.textures {
                        let (image, sampler) = match t.name.as_str() {
                            "environmentMap" => (self.cube.as_ref().unwrap().1.view, 0),
                            "shadowMap" => (shadow.img.view, 2),
                            "planarMap" if !reflected => (view(1), 0),
                            "sourceImage" if fullscreen => (view(0), 0),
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
                    pass.bindings.push(MaterialBindings { key, blocks, textures });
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
            if fullscreen {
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
                let mut objects;
                let (list, matrix) = if depth {
                    (&casters, light.unwrap_or_default())
                } else if reflected {
                    let matrix = gpu::mirror_projection(vp, mirror.unwrap());
                    objects = gpu::collect(w, matrix, None, &mut Stats::default()).0;
                    objects.retain(|o| {
                        let m = &w.materials[o.mat.0];
                        m.reflected && m.blend == Blend::Opaque
                    });
                    (&objects, matrix)
                } else {
                    (&draws, vp)
                };
                gpu::batches(
                    w,
                    list,
                    matrix,
                    light.unwrap_or_default(),
                    depth,
                    reflected,
                    s,
                    |b, _| {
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
            passes.push(pass)
        }
        if let Some((_, requests)) = pending {
            let job = Warm::start(c, w, &mut self.programs, requests)?;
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
                                .query_count(5),
                            None,
                        )
                        .unwrap_or_default(),
                        0,
                    )
                });
                if *q != vk::QueryPool::null() {
                    let mut t = [0u64; 5];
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
                    d.cmd_reset_query_pool(cmd, *q, 0, 5);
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
                    .render_pass(pass.state.pass)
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
                    if pass.state.post {
                        d.cmd_draw(cmd, 3, 1, 0, 0)
                    } else {
                        let (v, i, _) = &self.meshes[draw.mesh];
                        let (vertex, offset) =
                            dynamic.get(&draw.mesh).map_or((v.buffer, 0), |&o| (buf, o));
                        d.cmd_bind_vertex_buffers(cmd, 0, &[vertex, buf], &[offset, draw.offset]);
                        if mesh != Some(draw.mesh) {
                            d.cmd_bind_index_buffer(cmd, i.buffer, 0, vk::IndexType::UINT32);
                            mesh = Some(draw.mesh);
                        }
                        let r = &w.meshes[draw.mesh].range;
                        d.cmd_draw_indexed(cmd, r.len() as u32, draw.count, r.start as u32, 0, 0);
                    }
                }
                d.cmd_end_render_pass(cmd);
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
            eprintln!(
                "Add3D Vulkan World3D: submitted {} programs, {} main, {} shadow, {} reflection batches",
                self.programs.len(),
                s.batches,
                s.shadow_batches,
                s.reflection_batches
            );
        }
        self.previous = Some((vp, w.camera.eye, w.time));
        Ok(Some(self.targets[if post { 2 } else { 0 }]
            .as_ref()
            .unwrap()
            .color))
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
        let mut r = Resources::default();
        for (key, old) in std::mem::take(&mut c.worlds) {
            if key.ptr_eq(&id) {
                r = old
            } else if key.strong_count() == 0 {
                unsafe { c.prep.dev.device.queue_wait_idle(c.prep.queue).ok()? };
                old.free(c)
            } else {
                c.worlds.push((key, old))
            }
        }
        let result = if r.failed {
            None
        } else {
            match r.frame(c, w, size, aspect, s, gpu.frame_serial(), false) {
                Ok(image) => image,
                Err(e) => {
                    eprintln!("Add3D Vulkan World3D: {e}");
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
        Some(Self { c, world: Resources::default(), serial: 0, failed: false })
    }
    pub(crate) fn cancel_warmup(&mut self) {
        if let Some(job) = self.world.warm.take() {
            let _ = job.finish(&mut self.world.programs, true);
        }
    }
    pub(crate) fn is_current(&self) -> bool { true } // TLS owner, no current GL context
    pub(crate) fn render(&mut self, w: &World3D, size: ISize, stats: &mut Stats) -> Result<Option<[u64; 4]>> {
        self.serial += 1;
        let c = &mut self.c;
        let image = self.world.frame(c, w, size, size.width as f32 / size.height as f32, stats, self.serial, w.warming_shaders())?;
        // No frame-completion serial across this ABI. Wait only for replaced
        // targets (resize / sample count / post changes), never on steady frames.
        if !c.retired.borrow().is_empty() {
            check(unsafe { c.prep.dev.device.queue_wait_idle(c.prep.queue) })?;
            c.free_retired(u64::MAX);
        }
        let Some(image) = image else { return Ok(None); };
        let img = &self.world.targets.iter().flatten().find(|t| t.color == image)
            .ok_or("missing Vulkan resolve target")?.images[0];
        let allocation = unsafe { c.prep.dev.device.get_image_memory_requirements(image) };
        Ok(Some([image.as_raw(), img.memory.as_raw(), allocation.size, COLOR_USAGE.as_raw() as u64]))
    }
}
#[cfg(feature = "net-world")]
impl Drop for External {
    fn drop(&mut self) {
        unsafe { let _ = self.c.prep.dev.device.queue_wait_idle(self.c.prep.queue); }
        std::mem::take(&mut self.world).free(&self.c);
    }
}
