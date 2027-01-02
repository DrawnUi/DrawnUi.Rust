//! Vulkan (Android): the same drawing as the GL path, from the same shader text: every program
//! (the plain one, each set of SkSL slots, the shadow floor) is the GL ES program made Vulkan's and
//! compiled to SPIR-V while the app runs (`vk_glsl`). The plain program and the floor are built with
//! their pipelines on a thread of their own as soon as a 3D control exists; slot programs on a thread
//! each when asked for (`prepare_slots`), their objects left out until ready, as on GL.
//!
//! Clip space stays GL's, so the image comes out bottom-up as on GL and GL's counter-clockwise front
//! faces read as clockwise here. Each draw records one command buffer, submitted at once on Skia's
//! queue: the shadow maps first (each a depth-only pass), then the control's frame. Skia's work of
//! the frame comes after it in the queue, and each pass waits for the previous frame's reads of its
//! image before it draws again.
//!
//! With bloom the scene draws into a half-float frame, and the GL path's bloom passes follow in the
//! same command buffer, the last one into the control's image.
//!
//! A pick (a tap on surfaces a movement slot moved) draws the GL pick passes after the frame into
//! one float pixel, copies each to a buffer, and is read once that frame's GPU work finished.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use ash::vk::{self, Handle};
use drawnui::Gpu;
use drawnui::skia::gpu::vk as skia_vk;
use drawnui::skia::{ColorType, ISize, Image, gpu::SurfaceOrigin};
use glam::{Mat4, Vec3};

use super::super::scene::{Scene, Texture3D};
use super::super::shaders::{Slot, Slots};
use super::vk_glsl::{self, DRAW, FS_BLOCK, JOINTS, VS_BLOCK};
use super::{Item, MAX_CASTERS, PickOutcome, PickRequest, Shadows, Style};

/// Joint matrices a skinned mesh may use: 16 KB of them, the uniform range Vulkan guarantees.
const MAX_JOINTS: usize = 256;
const COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
/// Bloom's frames: the scene and the chain's levels in half float, light brighter than white kept.
const HDR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
/// Motion blur's velocity: two half floats a pixel.
const VELOCITY_FORMAT: vk::Format = vk::Format::R16G16_SFLOAT;
const HDR_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::SAMPLED.as_raw());
/// A pick's target: the point and the normal as they are, not as 8-bit color.
const PICK_FORMAT: vk::Format = vk::Format::R32G32B32A32_SFLOAT;
/// What the control's image is used for: drawn into, sampled by Skia, and copied from or into
/// (Skia borrows an image only with the transfer usages: it may copy it).
const COLOR_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::SAMPLED.as_raw() | vk::ImageUsageFlags::TRANSFER_SRC.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
);
const JOINT_BYTES: u64 = (MAX_JOINTS * 64) as u64;
/// The range each stage's uniform block is bound with (Vulkan guarantees 16 KB).
const BLOCK_RANGE: u64 = 16 * 1024;
/// The vertex streams: positions, normals, texture coordinates, joints, weights, outline normals,
/// tangents; their strides and formats.
const STREAMS: usize = 7;
/// `Context::variants` bits: shapes (DUI_MORPH), vertex colors and map coordinates (DUI_MAP_UV).
const VARIANT_MORPH: u8 = 1;
const VARIANT_EXTRA: u8 = 2;
const STRIDES: [u32; STREAMS] = [12, 12, 8, 16, 16, 12, 16];
const FORMATS: [vk::Format; STREAMS] = [
    vk::Format::R32G32B32_SFLOAT,
    vk::Format::R32G32B32_SFLOAT,
    vk::Format::R32G32_SFLOAT,
    vk::Format::R32G32B32A32_SFLOAT,
    vk::Format::R32G32B32A32_SFLOAT,
    vk::Format::R32G32B32_SFLOAT,
    vk::Format::R32G32B32A32_SFLOAT,
];
/// Bytes per object in an instanced draw (GL's `INSTANCE_FLOATS`): its matrix's 3 rows, its color,
/// its field space's place, its matrix the frame before; the instance inputs' locations and offsets.
const INSTANCE_STRIDE: u32 = 144;
const INSTANCE_INPUTS: [(u32, vk::Format, u32); 9] = [
    (7, vk::Format::R32G32B32A32_SFLOAT, 0),
    (8, vk::Format::R32G32B32A32_SFLOAT, 16),
    (9, vk::Format::R32G32B32A32_SFLOAT, 32),
    (10, vk::Format::R32G32B32A32_SFLOAT, 48),
    (15, vk::Format::R32G32B32_SFLOAT, 64),
    (11, vk::Format::R32G32B32A32_SFLOAT, 80),
    (12, vk::Format::R32G32B32A32_SFLOAT, 96),
    (13, vk::Format::R32G32B32A32_SFLOAT, 112),
    (14, vk::Format::R32G32B32A32_SFLOAT, 128),
];
/// SkSL inputs the draw sets itself: an app uniform of the same name is not written over them.
const STANDARD: [&str; 10] = ["iTime", "iResolution", "iImageResolution", "iOffset", "iMouse", "iPosition", "iNormal", "iViewDirection", "iMaterialIndex", "iMaterialImageResolution"];

fn bytes<T>(v: &[T]) -> &[u8] {
    // SAFETY: plain f32 / u32 arrays and repr(C) structs of them.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

fn align(value: u64, to: u64) -> u64 {
    value.div_ceil(to.max(1)) * to.max(1)
}

/// A buffer in memory the CPU writes (coherent), mapped for its life.
struct Buffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: *mut u8,
    size: u64,
}

/// An image with its memory and view.
struct Img {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

/// One primitive on the GPU: its vertex streams (`STREAMS`), its indices and their count.
struct Primitive {
    vertices: [Buffer; STREAMS],
    /// glTF COLOR_0 and the maps' own texture points (locations 7, 8, 9, as GL's a_color, a_uv_nm,
    /// a_uv_ea), only on surfaces that have any: drawn with the program variant that reads them.
    extra: Option<[Buffer; 3]>,
    indices: Buffer,
    count: u32,
    /// Its levels of detail (`lod`): one index buffer, per level its first index and count; made
    /// the first time one is drawn (`None`: could not be).
    lods: std::cell::OnceCell<Option<(Buffer, Vec<(u32, u32)>)>>,
}

/// One model on the GPU: per mesh its primitives; its textures (index = the scene's image).
struct Model {
    meshes: Vec<Vec<Option<Primitive>>>,
    textures: Vec<Option<Img>>,
    /// Per surface (mesh, primitive) with shapes (morph targets): its deltas, read by the vertex index.
    morphs: HashMap<(usize, usize), Img>,
}

/// What a pipeline draws into: the control's frame (its sample count; half float with bloom), a
/// shadow map, the shadow floor in the control's frame, a pick's one float pixel, or a bloom pass
/// (into a half-float level, or the last one into the control's image).
/// `Main` / `Ground`: (sample count, frame kind: 0 the control's image, 1 half float (bloom), 2
/// half float with a second target of two half floats (motion blur's velocity or ambient
/// occlusion's depth), 3 with a second target of four (both)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pass {
    Main(u32, u8),
    /// As `Main`, the depth pre-pass: depth only, no fragment stage (see `prepass`).
    Depth(u32, u8),
    Shadow,
    Ground(u32, u8),
    /// As `Ground`, drawn under what is there (the environment under a mirror floor's reflection).
    Under(u32, u8),
    Pick,
    Post(bool),
}

/// The frame's opaque surfaces write their depth first, then each pixel is lit once: a tiled phone
/// GPU otherwise lights every surface behind the nearest one (City on a Mali-G57: 12 fps without,
/// 36 with). The `noprepass` debug flag turns it off (measurement).
fn prepass() -> bool {
    !super::debug_flag("noprepass")
}

/// A program on the device: its two shaders, its uniform blocks and textures (`vk_glsl`), the layout
/// of its textures (set 1), and its pipelines as they are asked for.
struct Program {
    blocks: [vk_glsl::Block; 4],
    textures: Vec<vk_glsl::Tex>,
    modules: [vk::ShaderModule; 2],
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipelines: RefCell<HashMap<(Pass, bool, i32), vk::Pipeline>>,
    /// An alpha slot: drawn with the blended surfaces.
    blend: bool,
    /// The variant for vertex colors and map coordinates (`DUI_MAP_UV`): never instanced, the
    /// surface's three extra streams where the per-copy rows go otherwise.
    extra: bool,
}

// SAFETY: Vulkan handles, built on a worker and used by one thread at a time.
unsafe impl Send for Program {}

/// The device-level objects a program needs to build its pipelines: cheap to copy to a worker.
#[derive(Clone)]
struct Dev {
    device: ash::Device,
    cache: vk::PipelineCache,
    /// The frame's render passes: single sampled, 2 and 4 samples (null where the device has none).
    passes: [vk::RenderPass; 3],
    /// The same with a half-float color, for bloom (null where the device cannot draw half floats).
    hdr_passes: [vk::RenderPass; 3],
    /// The same with a second target of two half floats (motion blur's velocity or ambient
    /// occlusion's depth), and of four (both).
    motion_passes: [vk::RenderPass; 3],
    both_passes: [vk::RenderPass; 3],
    /// Bloom's passes: into a half-float level, into the control's image (null as above).
    post_passes: [vk::RenderPass; 2],
    shadow_pass: vk::RenderPass,
    /// `passes[0]` with its depth kept and left ready to sample (World3D post passes read the main
    /// pass's depth instead of drawing the scene again); null where the depth format cannot be sampled.
    keep_depth_pass: vk::RenderPass,
    /// The same with a half-float color (null where the device cannot draw half floats).
    keep_depth_hdr_pass: vk::RenderPass,
    /// Into a pick's float pixel (null where the device cannot draw into one: the CPU ray picks).
    pick_pass: vk::RenderPass,
    /// Per frame pass: its variants for a frame with glass, [before the copy of the frame, after it]
    /// (everything stored, everything loaded; compatible with the frame pass).
    glass_passes: Vec<(vk::RenderPass, [vk::RenderPass; 2])>,
    uniforms_layout: vk::DescriptorSetLayout,
    /// The sample count of the app's antialias level on this device.
    level: vk::SampleCountFlags,
}

/// The extra usage of an attachment that lives only inside the frame's pass: transient (lazily
/// allocated where the device has it), or none with glass, whose passes store and load it.
fn kept(glass: bool) -> vk::ImageUsageFlags {
    if glass { vk::ImageUsageFlags::empty() } else { vk::ImageUsageFlags::TRANSIENT_ATTACHMENT }
}

/// The slot of a sample count in `Dev::passes`.
fn pass_index(samples: vk::SampleCountFlags) -> usize {
    match samples {
        vk::SampleCountFlags::TYPE_2 => 1,
        vk::SampleCountFlags::TYPE_4 => 2,
        _ => 0,
    }
}

const CULLS: [vk::CullModeFlags; 3] = [vk::CullModeFlags::BACK, vk::CullModeFlags::FRONT, vk::CullModeFlags::NONE];

impl Program {
    /// The GL program `vs` + `fs` on the device, with the pipelines a draw asks for at the app's
    /// antialias level made now (`ground`: the shadow floor's).
    fn build(dev: &Dev, vs: &str, fs: &str, blend: bool, ground: bool) -> Result<Program, String> {
        let program = Self::compile(dev, vs, fs, blend)?;
        let counts: &[vk::SampleCountFlags] = if dev.level != vk::SampleCountFlags::TYPE_1 { &[vk::SampleCountFlags::TYPE_1, dev.level] } else { &[vk::SampleCountFlags::TYPE_1] };
        for &samples in counts {
            if ground {
                program.pipeline(dev, Pass::Ground(samples.as_raw(), 0), true, vk::CullModeFlags::NONE, false);
                continue;
            }
            // The mirror floor's pass too: its pipelines ready before the first mirrored frame.
            for (blend, mirrored) in [(false, false), (true, false), (false, true), (true, true)] {
                for cull in CULLS {
                    program.pipeline(dev, Pass::Main(samples.as_raw(), 0), blend, cull, mirrored);
                }
            }
            if prepass() {
                for cull in [vk::CullModeFlags::BACK, vk::CullModeFlags::NONE] {
                    program.pipeline(dev, Pass::Depth(samples.as_raw(), 0), false, cull, false);
                }
            }
        }
        if !ground {
            for cull in [vk::CullModeFlags::BACK, vk::CullModeFlags::NONE] {
                program.pipeline(dev, Pass::Shadow, false, cull, false);
            }
        }
        Ok(program)
    }

    /// The GL program `vs` + `fs` on the device, its pipelines made as they are asked for.
    fn compile(dev: &Dev, vs: &str, fs: &str, blend: bool) -> Result<Program, String> {
        // `mediump` flag: fragments GL ES declares mediump run at RelaxedPrecision, as on GL.
        let relaxed = super::debug_flag("mediump") && fs.contains("precision mediump float;");
        // The depth pre-pass and the lit pass compute the same position: invariant, or a driver may
        // compile the two pipelines differently and the lit pass misses its own depth (speckles).
        let vs = &vs.replacen("#version 300 es", &format!("#version 300 es\ninvariant gl_Position;\n#define DUI_MAX_JOINTS {MAX_JOINTS}"), 1);
        let t = vk_glsl::translate_cached(vs, fs, cache_dir(), relaxed)?;
        if [VS_BLOCK, FS_BLOCK, DRAW].iter().any(|&k| t.blocks[k].size as u64 > BLOCK_RANGE) {
            return Err(format!("the uniforms take more than {} KB", BLOCK_RANGE / 1024));
        }
        let extra = vs.contains("#define DUI_MAP_UV");
        let device = &dev.device;
        // SAFETY: valid descriptions on the live device; what is made here is destroyed by `free`.
        let program = unsafe {
            let module = |words: &[u32]| device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(words), None);
            let modules = [module(&t.vs).map_err(|e| e.to_string())?, module(&t.fs).map_err(|e| e.to_string())?];
            let stages = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
            let bindings: Vec<_> = t
                .textures
                .iter()
                .flat_map(|x| {
                    [
                        vk::DescriptorSetLayoutBinding::default().binding(x.binding).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(stages),
                        vk::DescriptorSetLayoutBinding::default().binding(x.binding + 1).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(stages),
                    ]
                })
                .collect();
            let set_layout = device.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None).map_err(|e| e.to_string())?;
            let layouts = [dev.uniforms_layout, set_layout];
            let layout = device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None).map_err(|e| e.to_string())?;
            Program { blocks: t.blocks, textures: t.textures, modules, set_layout, layout, pipelines: RefCell::new(HashMap::new()), blend, extra }
        };
        Ok(program)
    }

    /// The pipeline of this program for a pass, blended or not, with a cull mode; `mirrored`: the
    /// mirror floor's pass, whose reflected triangles turn the other way (front face switched, as GL's
    /// glFrontFace and Metal's winding), so gl_FrontFacing stays true on the visible side.
    fn pipeline(&self, dev: &Dev, pass: Pass, blend: bool, cull: vk::CullModeFlags, mirrored: bool) -> Option<vk::Pipeline> {
        let key = (pass, blend, cull.as_raw() as i32 | (mirrored as i32) << 8);
        if let Some(p) = self.pipelines.borrow().get(&key) {
            return Some(*p);
        }
        let entry = c"main";
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.modules[0]).name(entry),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.modules[1]).name(entry),
        ];
        let depth_only = matches!(pass, Pass::Depth(..));
        let ground = matches!(pass, Pass::Ground(..) | Pass::Under(..));
        let under = matches!(pass, Pass::Under(..));
        // A bloom pass: a triangle made from the vertex index, over the whole frame, no depth.
        let post = matches!(pass, Pass::Post(_));
        let streams = if post { 0 } else if ground { 1 } else { STREAMS as u32 };
        let mut bindings: Vec<_> = (0..streams).map(|i| vk::VertexInputBindingDescription { binding: i, stride: STRIDES[i as usize], input_rate: vk::VertexInputRate::VERTEX }).collect();
        let mut attributes: Vec<_> = (0..streams).map(|i| vk::VertexInputAttributeDescription { location: i, binding: i, format: FORMATS[i as usize], offset: 0 }).collect();
        // Vertex colors and map coordinates: three more streams of four floats (`Primitive::extra`).
        if streams == STREAMS as u32 && self.extra {
            for location in STREAMS as u32..STREAMS as u32 + 3 {
                bindings.push(vk::VertexInputBindingDescription { binding: location, stride: 16, input_rate: vk::VertexInputRate::VERTEX });
                attributes.push(vk::VertexInputAttributeDescription { location, binding: location, format: vk::Format::R32G32B32A32_SFLOAT, offset: 0 });
            }
        }
        // A mesh's objects: one row each (`INSTANCE_INPUTS`), one row for a draw of one.
        else if streams == STREAMS as u32 {
            let binding = STREAMS as u32;
            bindings.push(vk::VertexInputBindingDescription { binding, stride: INSTANCE_STRIDE, input_rate: vk::VertexInputRate::INSTANCE });
            attributes.extend(INSTANCE_INPUTS.map(|(location, format, offset)| vk::VertexInputAttributeDescription { location, binding, format, offset }));
        }
        let input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
        let topology = if ground { vk::PrimitiveTopology::TRIANGLE_STRIP } else { vk::PrimitiveTopology::TRIANGLE_LIST };
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let shadow = pass == Pass::Shadow;
        // A shadow map keeps the surfaces' depth a little behind (GL's glPolygonOffset(1.5, 4)).
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(cull)
            .front_face(if mirrored { vk::FrontFace::COUNTER_CLOCKWISE } else { vk::FrontFace::CLOCKWISE })
            .depth_bias_enable(shadow)
            .depth_bias_constant_factor(4.0)
            .depth_bias_slope_factor(1.5)
            .line_width(1.0);
        let samples = match pass {
            Pass::Main(s, _) | Pass::Depth(s, _) | Pass::Ground(s, _) | Pass::Under(s, _) => vk::SampleCountFlags::from_raw(s),
            Pass::Shadow | Pass::Pick | Pass::Post(_) => vk::SampleCountFlags::TYPE_1,
        };
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(samples);
        // Under what is drawn: everywhere the reflection leaves uncovered, whatever its depth.
        let depth = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(!post && !under).depth_write_enable(!blend && !post).depth_compare_op(if matches!(pass, Pass::Main(..)) && prepass() { vk::CompareOp::LESS_OR_EQUAL } else { vk::CompareOp::LESS });
        let attachment = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(blend)
            .src_color_blend_factor(if under { vk::BlendFactor::ONE_MINUS_DST_ALPHA } else { vk::BlendFactor::ONE })
            .dst_color_blend_factor(if under { vk::BlendFactor::ONE } else { vk::BlendFactor::ONE_MINUS_SRC_ALPHA })
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(if under { vk::BlendFactor::ONE_MINUS_DST_ALPHA } else { vk::BlendFactor::ONE })
            .dst_alpha_blend_factor(if under { vk::BlendFactor::ONE } else { vk::BlendFactor::ONE_MINUS_SRC_ALPHA })
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(if depth_only { vk::ColorComponentFlags::empty() } else { vk::ColorComponentFlags::RGBA })];
        // Motion blur's frame: the velocity target blends as the color (a blended surface writes
        // none: 0 with alpha 0).
        let two = [attachment[0], attachment[0]];
        let blending = vk::PipelineColorBlendStateCreateInfo::default().attachments(match pass {
            Pass::Shadow => &[],
            Pass::Main(_, 2 | 3) | Pass::Depth(_, 2 | 3) | Pass::Ground(_, 2 | 3) | Pass::Under(_, 2 | 3) => &two,
            _ => &attachment,
        });
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let render_pass = match pass {
            Pass::Shadow => dev.shadow_pass,
            Pass::Pick => dev.pick_pass,
            Pass::Post(level) => dev.post_passes[if level { 0 } else { 1 }],
            Pass::Main(_, 2) | Pass::Depth(_, 2) | Pass::Ground(_, 2) | Pass::Under(_, 2) => dev.motion_passes[pass_index(samples)],
            Pass::Main(_, 3) | Pass::Depth(_, 3) | Pass::Ground(_, 3) | Pass::Under(_, 3) => dev.both_passes[pass_index(samples)],
            Pass::Main(_, 1) | Pass::Depth(_, 1) | Pass::Ground(_, 1) | Pass::Under(_, 1) => dev.hdr_passes[pass_index(samples)],
            _ => dev.passes[pass_index(samples)],
        };
        if render_pass == vk::RenderPass::null() {
            return None;
        }
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .stages(if depth_only { &stages[..1] } else { &stages })
            .vertex_input_state(&input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth)
            .color_blend_state(&blending)
            .dynamic_state(&dynamic)
            .layout(self.layout)
            .render_pass(render_pass)];
        // SAFETY: valid descriptions on the live device; the pipeline cache is internally synchronized.
        let pipeline = unsafe { dev.device.create_graphics_pipelines(dev.cache, &info, None) }
            .map_err(|(_, e)| fail!("SkiaModel3D pipeline: {e}"))
            .ok()?[0];
        self.pipelines.borrow_mut().insert(key, pipeline);
        Some(pipeline)
    }

    fn free(&self, device: &ash::Device) {
        // SAFETY: the device is idle; nothing uses the program any more.
        unsafe {
            for p in self.pipelines.borrow().values() {
                device.destroy_pipeline(*p, None);
            }
            for m in self.modules {
                device.destroy_shader_module(m, None);
            }
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}

/// One command buffer and what it uses until its fence signals: the buffer of its draw's uniforms,
/// joints and floor corners, the descriptor set of the uniforms (set 0), and the pools of its
/// draws' texture sets (set 1), emptied when the slot is used again.
struct Submit {
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    uniforms: Buffer,
    set: vk::DescriptorSet,
    pools: Vec<vk::DescriptorPool>,
    busy: bool,
    /// With GPU times on: the timestamps of its passes and what each one ends.
    times: Option<(vk::QueryPool, Vec<&'static str>)>,
}

/// Up to this many timestamps per frame (start, shadows, scene, each post pass).
const TIMES: u32 = 24;


/// What goes once the GPU finished the frames that used it.
type Retired = Rc<RefCell<Vec<(u64, Vec<Img>, Vec<vk::Framebuffer>, Vec<Buffer>)>>>;

/// Bloom's frames of a control: the scene in half float (`images`: its color, with `antialias` the
/// multisampled color, then the depth) and its frame, and the chain's levels down and back up.
struct Post {
    images: Vec<Img>,
    scene: vk::ImageView,
    framebuffer: vk::Framebuffer,
    down: Vec<Level>,
    up: Vec<Level>,
    /// The scene's pass, and its second target (its view; the image is in `images`): the velocity,
    /// the depth or both (`super::second_out`).
    pass: vk::RenderPass,
    second: Option<vk::ImageView>,
    /// Motion blur: the blurred scene, the largest move per block of 8, per tile and per tile's
    /// neighbourhood.
    motion: Option<[Level; 4]>,
    /// Ambient occlusion: the light reaching each pixel at half size, then blurred.
    ao: Option<[Level; 2]>,
    /// Light shafts: the sun's light along each ray at a quarter of the size, then smoothed along it.
    shafts: Option<[Level; 2]>,
    /// Depth of field: the scene gathered over each pixel's blur circle, at half size.
    dof: Option<Level>,
    /// The app's post chain: one level per intermediate output, at the size its divisor gives.
    extra: Vec<Level>,
}

/// A post chain level's size: the control's divided by `divisor`, at least 1 x 1 (GL's).
fn extra_size(size: ISize, divisor: u8) -> ISize {
    ISize::new((size.width / divisor as i32).max(1), (size.height / divisor as i32).max(1))
}

/// A level of the bloom chain: a half-float image, its frame and its size.
struct Level {
    img: Img,
    frame: vk::Framebuffer,
    size: ISize,
}

/// A control's frame: the image it draws into (handed to Skia), its depth buffer, with `antialias`
/// the multisampled color and depth drawn into and resolved into `color`; and with shadows, per
/// casting light a depth map and its frame.
pub(in super::super) struct Target {
    epoch: u32,
    size: ISize,
    samples: vk::SampleCountFlags,
    images: Vec<Img>,
    color: vk::Image,
    /// Into `color`: the scene's pass, or with bloom (`post`) the last bloom pass alone.
    framebuffer: vk::Framebuffer,
    post: Option<Post>,
    shadow_maps: Vec<(Img, vk::Framebuffer)>,
    shadow_size: i32,
    /// What the depth maps show (`gl::shadow_key`); `None` = to draw.
    shadow_key: Option<u64>,
    /// The frame serial of the last draw into it.
    serial: u64,
    retired: Retired,
    /// A pick's float pixel and its depth, their frame, and the buffer its two pixels are copied to;
    /// made the first time the control is picked on.
    pick: Option<(Vec<Img>, vk::Framebuffer, Buffer)>,
    /// A pick whose pixels the GPU is still writing: nothing waits for it.
    pending: Option<Picking>,
    /// Made for frames with glass: its multisampled color, depth and second color kept in ordinary
    /// memory (stored and loaded around the copy), the scene copyable.
    glass: bool,
    /// A half-float frame (`hdr_target`, `color_target`).
    float: bool,
    /// The copy of the frame behind glass and its mipmap levels, made at the first frame with glass.
    behind: Option<(Img, u32)>,
}

/// A pick on its way back: what it asked, the surfaces its first pass numbered, and the frame it
/// was drawn in (read once that frame's GPU work finished).
struct Picking {
    request: PickRequest,
    surfaces: Vec<(u32, usize, usize)>,
    serial: u64,
}

impl Target {
    fn retire_shadows(&mut self) {
        let (images, frames): (Vec<_>, Vec<_>) = self.shadow_maps.drain(..).unzip();
        if !images.is_empty() {
            self.retired.borrow_mut().push((self.serial, images, frames, Vec::new()));
        }
        self.shadow_key = None;
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        self.retire_shadows();
        let mut images = std::mem::take(&mut self.images);
        images.extend(self.behind.take().map(|b| b.0));
        let mut frames = vec![self.framebuffer];
        let mut buffers = Vec::new();
        if let Some(p) = self.post.take() {
            frames.push(p.framebuffer);
            for l in p.down.into_iter().chain(p.up).chain(p.motion.into_iter().flatten()).chain(p.ao.into_iter().flatten()).chain(p.shafts.into_iter().flatten()).chain(p.dof).chain(p.extra) {
                frames.push(l.frame);
                images.push(l.img);
            }
            images.extend(p.images);
        }
        if let Some((pick_images, frame, buffer)) = self.pick.take() {
            images.extend(pick_images);
            frames.push(frame);
            buffers.push(buffer);
        }
        self.retired.borrow_mut().push((self.serial, images, frames, buffers));
    }
}

/// The Vulkan objects of one context: the device, the queue, the programs, samplers and render
/// passes, the command buffers and the models uploaded to it.
pub(crate) mod world;

struct Context {
    worlds: Vec<(Weak<()>,world::Resources)>,
    epoch: u32,
    prep: Prepared,
    pool: vk::CommandPool,
    slots: Vec<Submit>,
    next: usize,
    /// White 1 x 1 for textures a program declares but the surface has none of; a 1 x 1 depth
    /// for shadow maps not drawn.
    blank: Img,
    blank_depth: Img,
    /// Programs with SkSL slots, by their texts; `Err` = why they did not compile.
    programs: HashMap<Slots, Result<Rc<Program>, String>>,
    /// The plain program, the shadow floor's per filter (`grid` - 1; the platform's made with the
    /// device, the others when a control asks) and the blob shadows'.
    plain: Rc<Program>,
    /// Program variants of surfaces drawn one at a time, by the program they vary and `VARIANT_*`
    /// bits: shapes (morph targets, DUI_MORPH), vertex colors and map coordinates (DUI_MAP_UV).
    /// Asked for only when a drawn model has such surfaces, built on threads as `programs`; until
    /// one is ready its surfaces draw with the program they vary (at rest, white).
    variants: HashMap<(Slots, u8), Result<Rc<Program>, String>>,
    variant_building: HashMap<(Slots, u8), std::thread::JoinHandle<Result<Program, String>>>,
    ground: [Option<Rc<Program>>; 4],
    blob: Rc<Program>,
    /// Bloom's programs (down, up, last) once asked for; `Some(None)` = they cannot be built here.
    post: Option<Option<[Rc<Program>; 3]>>,
    /// Motion blur's programs (tiles, neighbourhood, gather), the same way.
    motion: Option<Option<[Rc<Program>; 3]>>,
    /// Ambient occlusion's programs (shade, blur), as `post`.
    ao: Option<Option<[Rc<Program>; 2]>>,
    /// Light shafts' program, as `post`.
    shafts: Option<Option<Rc<Program>>>,
    /// Depth of field's program, as `post`.
    dof: Option<Option<Rc<Program>>>,
    /// The app's post shaders by text and stage (true = an intermediate pass); `None` = it did not
    /// build (logged once).
    // ponytail: kept until the context goes, one per text; evict when apps swap post texts while animating.
    post_custom: HashMap<(String, bool), Option<Rc<Program>>>,
    /// The environment behind the scene, once asked for; `Some(None)` = it cannot be built here.
    env_background: Option<Option<Rc<Program>>>,
    // ponytail: a panorama stays until the context goes, as the models' textures.
    /// Environment panoramas with their levels, by `EnvData::id`.
    envs: HashMap<u64, (Img, Img)>,
    /// The pools of the slots' uniforms sets.
    uniform_pools: Vec<vk::DescriptorPool>,
    building: HashMap<Slots, std::thread::JoinHandle<Result<Program, String>>>,
    // ponytail: a model whose scene is gone keeps its buffers until the context goes, as on the
    // other paths.
    models: HashMap<usize, (Weak<Scene>, Rc<Model>)>,
    images: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, Img)>,
    /// Models and pictures on their way to the GPU, a few pieces a frame.
    models_coming: HashMap<usize, super::Coming<Context>>,
    images_coming: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, Option<(Buffer, u32)>)>,
    /// 1 x 1 textures of material colors, for `iMaterialImage` on surfaces without a texture.
    color_textures: HashMap<[u8; 4], Img>,
    retired: Retired,
    /// The frame being recorded, and the uploads' command buffers by the frame they went with.
    serial: u64,
    spent: RefCell<Vec<(u64, vk::CommandBuffer)>>,
    /// The bytes of a draw's uniforms before they go to its slot (kept: no allocation per frame).
    staging: Vec<u8>,
    gpu_times: super::GpuTimes,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
    /// The GPU epoch whose context could not be made (its shaders did not compile): not tried
    /// again on every frame, only on a new GPU context.
    static FAILED: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// See `super::waiting`.
    static WAITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// This device draws no half floats: bloom stays off, said once.
    static NO_BLOOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Context {
    /// SAFETY (whole impl): Vulkan calls on the device Skia draws with, from the thread Skia draws
    /// on; every object made here is destroyed in `Drop` after the device is idle.
    /// The context for this GPU epoch, None without trying again when its shaders failed before.
    fn made(gpu: &Gpu, epoch: u32) -> Option<Self> {
        if FAILED.get() == Some(epoch) {
            return None;
        }
        Self::new(gpu, epoch)
    }

    fn new(gpu: &Gpu, epoch: u32) -> Option<Self> {
        Self::from_handles(gpu.vulkan_handles()?, epoch)
    }

    fn from_handles(handles: drawnui::VulkanHandles, epoch: u32) -> Option<Self> {
        let Some((mut prep, (plain, (grid, ground), blob))) = prepared(handles).and_then(|mut p| p.programs.take().map(|t| (p, t))) else {
            FAILED.set(Some(epoch));
            return None;
        };
        let ground = {
            // The platform's filter, and the 4 and 9 taps ahead (`SHADOW_GRIDS_AHEAD`).
            let mut g: [Option<Rc<Program>>; 4] = Default::default();
            g[grid as usize - 1] = Some(Rc::new(ground));
            for grid in super::SHADOW_GRIDS_AHEAD {
                let slot = &mut g[grid as usize - 1];
                if slot.is_none() {
                    *slot = Program::build(&prep.dev, super::gl::GROUND_VS, &super::gl::ground_fs(grid), false, true).map(Rc::new).map_err(|e| fail!("SkiaModel3D shaders: {e}")).ok();
                }
            }
            g
        };
        let pool = unsafe {
            prep.dev
                .device
                .create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(handles.queue_family).flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER), None)
                .ok()?
        };
        let null = || Img { image: vk::Image::null(), memory: vk::DeviceMemory::null(), view: vk::ImageView::null() };
        let mut context = Self {
            worlds: Vec::new(),
            epoch,
            prep,
            pool,
            slots: Vec::new(),
            next: 0,
            blank: null(),
            blank_depth: null(),
            programs: HashMap::new(),
            plain: Rc::new(plain),
            variants: HashMap::new(),
            variant_building: HashMap::new(),
            ground,
            blob: Rc::new(blob),
            post: None,
            motion: None,
            ao: None,
            shafts: None,
            dof: None,
            post_custom: HashMap::new(),
            env_background: None,
            envs: HashMap::new(),
            uniform_pools: Vec::new(),
            building: HashMap::new(),
            models: HashMap::new(),
            images: HashMap::new(),
            color_textures: HashMap::new(),
            models_coming: HashMap::new(),
            images_coming: HashMap::new(),
            serial: 0,
            spent: RefCell::default(),
            retired: Rc::new(RefCell::new(Vec::new())),
            staging: Vec::new(),
            gpu_times: super::GpuTimes::default(),
        };
        if super::gpu_times_on() {
            let (period, bits) = context.prep.timestamps;
            measure!("SkiaModel3D gpu times: {period} ns per tick, {bits} valid bits");
        }
        context.blank = context.texture(&(vec![255; 4], 1, 1))?;
        context.blank_depth = context.depth_map(1)?;
        Some(context)
    }

    fn device(&self) -> &ash::Device {
        &self.prep.dev.device
    }

    fn memory_type(&self, bits: u32, flags: vk::MemoryPropertyFlags) -> Option<u32> {
        (0..self.prep.memory.memory_type_count).find(|i| bits & (1 << i) != 0 && self.prep.memory.memory_types[*i as usize].property_flags.contains(flags))
    }

    fn buffer(&self, usage: vk::BufferUsageFlags, size: u64) -> Option<Buffer> {
        let device = self.device();
        unsafe {
            let buffer = device.create_buffer(&vk::BufferCreateInfo::default().size(size.max(4)).usage(usage), None).ok()?;
            let needs = device.get_buffer_memory_requirements(buffer);
            let kind = self.memory_type(needs.memory_type_bits, vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT)?;
            let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind), None).ok()?;
            device.bind_buffer_memory(buffer, memory, 0).ok()?;
            let mapped = device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).ok()?.cast::<u8>();
            Some(Buffer { buffer, memory, mapped, size: size.max(4) })
        }
    }

    fn buffer_with(&self, usage: vk::BufferUsageFlags, data: &[u8]) -> Option<Buffer> {
        let b = self.buffer(usage, data.len() as u64)?;
        // SAFETY: the mapping holds at least `data.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), b.mapped, data.len()) };
        Some(b)
    }

    fn free_buffer(&self, b: &Buffer) {
        unsafe {
            self.device().destroy_buffer(b.buffer, None);
            self.device().free_memory(b.memory, None);
        }
    }

    /// An image in GPU memory (lazily allocated where it never leaves the GPU, if the device has it).
    fn image(&self, format: vk::Format, size: ISize, levels: u32, samples: vk::SampleCountFlags, usage: vk::ImageUsageFlags, aspect: vk::ImageAspectFlags) -> Option<Img> {
        self.layered_image(format,size,levels,samples,usage,aspect,1)
    }

    fn layered_image(&self, format: vk::Format, size: ISize, levels: u32, samples: vk::SampleCountFlags, usage: vk::ImageUsageFlags, aspect: vk::ImageAspectFlags, layers:u32) -> Option<Img> {
        let device = self.device();
        unsafe {
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D { width: size.width as u32, height: size.height as u32, depth: 1 })
                .mip_levels(levels)
                .array_layers(layers)
                .flags(if layers==6 { vk::ImageCreateFlags::CUBE_COMPATIBLE } else {vk::ImageCreateFlags::empty()})
                .samples(samples)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .initial_layout(vk::ImageLayout::UNDEFINED);
            let image = device.create_image(&info, None).ok()?;
            let needs = device.get_image_memory_requirements(image);
            let transient = usage.contains(vk::ImageUsageFlags::TRANSIENT_ATTACHMENT);
            let lazy = transient.then(|| self.memory_type(needs.memory_type_bits, vk::MemoryPropertyFlags::LAZILY_ALLOCATED)).flatten();
            if transient && super::gpu_times_on() {
                measure!("SkiaModel3D attachment {format:?} x{} {}x{}: {}", samples.as_raw(), size.width, size.height, if lazy.is_some() { "lazily allocated" } else { "ordinary memory" });
            }
            let kind = lazy.or_else(|| self.memory_type(needs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL))?;
            let memory = device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(needs.size).memory_type_index(kind), None).ok()?;
            device.bind_image_memory(image, memory, 0).ok()?;
            let range = vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(levels).layer_count(layers);
            let view = device.create_image_view(&vk::ImageViewCreateInfo::default().image(image).view_type(match layers { 6 => vk::ImageViewType::CUBE, 1 => vk::ImageViewType::TYPE_2D, _ => vk::ImageViewType::TYPE_2D_ARRAY }).format(format).subresource_range(range), None).ok()?;
            Some(Img { image, memory, view })
        }
    }

    fn free_image(&self, img: &Img) {
        unsafe {
            self.device().destroy_image_view(img.view, None);
            self.device().destroy_image(img.image, None);
            self.device().free_memory(img.memory, None);
        }
    }

    /// Records `record` into a new command buffer, submits it and waits for it (uploads only).
    fn once(&self, record: impl FnOnce(vk::CommandBuffer)) -> Option<()> {
        self.submit(true, record)
    }

    /// `wait`: until the GPU has done it. Without, what it reads stays until this frame is done
    /// (`free_retired`): later work on the queue sees the result through the barriers.
    fn submit(&self, wait: bool, record: impl FnOnce(vk::CommandBuffer)) -> Option<()> {
        let device = self.device();
        unsafe {
            let commands = device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(self.pool).level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(1)).ok()?[0];
            device.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).ok()?;
            record(commands);
            device.end_command_buffer(commands).ok()?;
            let list = [commands];
            let submit = [vk::SubmitInfo::default().command_buffers(&list)];
            if !wait {
                if device.queue_submit(self.prep.queue, &submit, vk::Fence::null()).is_err() {
                    device.free_command_buffers(self.pool, &list);
                    return None;
                }
                self.spent.borrow_mut().push((self.serial, commands));
                return Some(());
            }
            let fence = device.create_fence(&vk::FenceCreateInfo::default(), None).ok()?;
            if device.queue_submit(self.prep.queue, &submit, fence).is_err() {
                device.destroy_fence(fence, None);
                device.free_command_buffers(self.pool, &list);
                return None;
            }
            let done = wait_fence(device, fence, "upload");
            device.destroy_fence(fence, None);
            device.free_command_buffers(self.pool, &list);
            done.then_some(())
        }
    }

    /// One RGBA image as a mipmapped texture.
    fn texture(&self, (rgba, w, h): &(Vec<u8>, u32, u32)) -> Option<Img> {
        self.upload_rgba(rgba,*w,*h,1)
    }

    /// Upload one RGBA map or six cubemap faces and generate all mip levels.
    /// Four floats per texel, `width` texels a row, one level, read by the vertex stage (a shape's
    /// deltas: `texelFetch`, no filtering).
    fn upload_floats(&self, texels: &[[f32; 4]], width: u32) -> Option<Img> {
        let height = (texels.len() as u32).div_ceil(width.max(1)).max(1);
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let img = self.image(vk::Format::R32G32B32A32_SFLOAT, ISize::new(width as i32, height as i32), 1, vk::SampleCountFlags::TYPE_1, usage, vk::ImageAspectFlags::COLOR)?;
        let Some(staging) = self.buffer_with(vk::BufferUsageFlags::TRANSFER_SRC, bytes(texels)) else {
            self.free_image(&img);
            return None;
        };
        let (image, device) = (img.image, self.device());
        let barrier = |commands, from, to, src, dst, src_stage, dst_stage| {
            let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
            let b = [vk::ImageMemoryBarrier::default().image(image).old_layout(from).new_layout(to).src_access_mask(src).dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED).dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED).subresource_range(range)];
            // SAFETY: recording into `commands`.
            unsafe { device.cmd_pipeline_barrier(commands, src_stage, dst_stage, vk::DependencyFlags::empty(), &[], &[], &b) };
        };
        let copy = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width, height, depth: 1 })];
        let uploaded = self.submit(false, |commands| {
            let transfer = vk::PipelineStageFlags::TRANSFER;
            barrier(commands, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TOP_OF_PIPE, transfer);
            // SAFETY: the staging buffer holds exactly width x height texels.
            unsafe { device.cmd_copy_buffer_to_image(commands, staging.buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &copy) };
            barrier(commands, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ, transfer, vk::PipelineStageFlags::VERTEX_SHADER);
        });
        self.retire(Vec::new(), vec![staging]);
        if uploaded.is_none() {
            self.free_image(&img);
            return None;
        }
        Some(img)
    }

    fn upload_rgba(&self,rgba:&[u8],w:u32,h:u32,layers:u32)->Option<Img>{
        self.upload_levels(rgba,w,h,layers,false)
    }

    // Packed chains contain tightly packed RGBA levels in descending size.
    fn upload_levels(&self,rgba:&[u8],w:u32,h:u32,layers:u32,packed:bool)->Option<Img>{
        let (w, h) = (w.max(1), h.max(1));
        if rgba.len() < (w * h * 4 * layers) as usize {
            return None;
        }
        let all = if packed { 32 - w.max(h).leading_zeros() } else { 1 };
        let size = (0..all).map(|l| (w >> l).max(1) as usize * (h >> l).max(1) as usize * 4 * layers as usize).sum();
        let staging = self.buffer_with(vk::BufferUsageFlags::TRANSFER_SRC, rgba.get(..size)?)?;
        let img = self.levels_from(&staging, w, h, layers, packed, true);
        self.free_buffer(&staging);
        img
    }

    /// The texture of the pixels in `staging`; `wait` as `submit`.
    fn levels_from(&self, staging: &Buffer, w: u32, h: u32, layers: u32, packed: bool, wait: bool) -> Option<Img> {
        let levels = 32 - w.max(h).leading_zeros();
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
        let img = self.layered_image(COLOR_FORMAT, ISize::new(w as i32, h as i32), levels, vk::SampleCountFlags::TYPE_1, usage, vk::ImageAspectFlags::COLOR,layers)?;
        let mut copies = Vec::new();
        let mut offset = 0usize;
        for level in 0..if packed { levels } else { 1 } {
            let width = (w >> level).max(1);
            let height = (h >> level).max(1);
            copies.push(vk::BufferImageCopy::default()
                .buffer_offset(offset as u64)
                .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(level).layer_count(layers))
                .image_extent(vk::Extent3D { width, height, depth: 1 }));
            offset += width as usize * height as usize * 4 * layers as usize;
        }
        let image = img.image;
        let device = self.device();
        let barrier = |commands, level: u32, count: u32, from: vk::ImageLayout, to: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags, src_stage, dst_stage| {
            let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).base_mip_level(level).level_count(count).layer_count(layers);
            let b = [vk::ImageMemoryBarrier::default()
                .image(image)
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(range)];
            // SAFETY: recording into `commands`.
            unsafe { device.cmd_pipeline_barrier(commands, src_stage, dst_stage, vk::DependencyFlags::empty(), &[], &[], &b) };
        };
        let uploaded = self.submit(wait, |commands| {
            let transfer = vk::PipelineStageFlags::TRANSFER;
            barrier(commands, 0, levels, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TOP_OF_PIPE, transfer);
            // SAFETY: disjoint mip regions cover exactly the checked staging slice.
            unsafe { device.cmd_copy_buffer_to_image(commands, staging.buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &copies) };
            if packed {
                barrier(commands, 0, levels, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ, transfer, vk::PipelineStageFlags::FRAGMENT_SHADER);
                return;
            }
            // Each level from the one above, halved with linear filtering.
            for level in 1..levels {
                barrier(commands, level - 1, 1, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::TRANSFER_READ, transfer, transfer);
                let size = |l: u32| [vk::Offset3D::default(), vk::Offset3D { x: (w >> l).max(1) as i32, y: (h >> l).max(1) as i32, z: 1 }];
                let layer = |l| vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(l).layer_count(layers);
                let blit = [vk::ImageBlit::default().src_subresource(layer(level - 1)).src_offsets(size(level - 1)).dst_subresource(layer(level)).dst_offsets(size(level))];
                // SAFETY: recording into `commands`.
                unsafe { device.cmd_blit_image(commands, image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &blit, vk::Filter::LINEAR) };
                barrier(commands, level - 1, 1, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_READ, vk::AccessFlags::SHADER_READ, transfer, vk::PipelineStageFlags::FRAGMENT_SHADER);
            }
            barrier(commands, levels - 1, 1, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ, transfer, vk::PipelineStageFlags::FRAGMENT_SHADER);
        });
        if uploaded.is_none() {
            self.free_image(&img);
            return None;
        }
        Some(img)
    }

    /// A panorama's textures: half floats, its levels and its rough bands as they were made (env.rs).
    fn env_textures(&self, data: &crate::env::EnvData) -> Option<(Img, Img)> {
        let levels = self.env_texture(&data.levels, 1)?;
        match self.env_texture(std::slice::from_ref(&data.rough), 1) {
            Some(rough) => Some((levels, rough)),
            None => {
                self.free_image(&levels);
                None
            }
        }
    }

    /// Half float levels as they are; with 6 `layers` a cube, its faces in a row in each level.
    fn env_texture(&self, data: &[(u32, u32, Vec<u16>)], layers: u32) -> Option<Img> {
        let bytes: Vec<u8> = data.iter().flat_map(|l| l.2.iter().flat_map(|v| v.to_le_bytes())).collect();
        let sizes: Vec<_> = data.iter().map(|(w, h, px)| (*w, *h, px.len() * 2)).collect();
        self.level_texture(HDR_FORMAT, &sizes, layers, &bytes)
    }

    /// Levels lying one after another in `bytes`: width, height and length of each.
    fn level_texture(&self, format: vk::Format, sizes: &[(u32, u32, usize)], layers: u32, bytes: &[u8]) -> Option<Img> {
        let (w, h, _) = sizes[0];
        let levels = sizes.len() as u32;
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let img = self.layered_image(format, ISize::new(w as i32, h as i32), levels, vk::SampleCountFlags::TYPE_1, usage, vk::ImageAspectFlags::COLOR, layers)?;
        let mut offset = 0;
        let mut copies = Vec::new();
        for (level, (w, h, size)) in sizes.iter().enumerate() {
            copies.push(
                vk::BufferImageCopy::default()
                    .buffer_offset(offset as u64)
                    .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(level as u32).layer_count(layers))
                    .image_extent(vk::Extent3D { width: *w, height: *h, depth: 1 }),
            );
            offset += size;
        }
        let staging = self.buffer_with(vk::BufferUsageFlags::TRANSFER_SRC, bytes)?;
        let device = self.device();
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(levels).layer_count(layers);
        let barrier = |from, to, src, dst| {
            [vk::ImageMemoryBarrier::default()
                .image(img.image)
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(range)]
        };
        // SAFETY: recording into the upload's command buffer.
        let done = self.once(|commands| unsafe {
            let to_copy = barrier(vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE);
            device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &to_copy);
            device.cmd_copy_buffer_to_image(commands, staging.buffer, img.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &copies);
            let to_read = barrier(vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ);
            device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &to_read);
        });
        self.free_buffer(&staging);
        if done.is_none() {
            self.free_image(&img);
            return None;
        }
        Some(img)
    }

    /// The environment behind the scene, built the first time.
    fn env_background(&mut self) -> Option<Rc<Program>> {
        let dev = &self.prep.dev;
        self.env_background
            .get_or_insert_with(|| {
                Program::build(dev, super::gl::ENV_BACKGROUND_VS, super::gl::ENV_BACKGROUND_FS, false, true).map(Rc::new).map_err(|e| fail!("SkiaModel3D environment: {e}")).ok()
            })
            .clone()
    }

    /// A `size` square shadow map (cleared to far, ready to be read: what a map not drawn shows).
    fn depth_map(&self, size: i32) -> Option<Img> {
        let usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let img = self.image(self.prep.shadow_format, ISize::new(size, size), 1, vk::SampleCountFlags::TYPE_1, usage, vk::ImageAspectFlags::DEPTH)?;
        let device = self.device();
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::DEPTH).level_count(1).layer_count(1);
        let barrier = |from, to, src, dst| {
            [vk::ImageMemoryBarrier::default()
                .image(img.image)
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(range)]
        };
        let done = self.once(|commands| unsafe {
            let to_clear = barrier(vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE);
            device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &to_clear);
            device.cmd_clear_depth_stencil_image(commands, img.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 }, &[range]);
            let to_read = barrier(vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ);
            device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &to_read);
        });
        if done.is_none() {
            self.free_image(&img);
            return None;
        }
        Some(img)
    }

    /// The scene's model on this context, uploaded the first time any control draws it as far as
    /// this frame has time; `None` until it is all there.
    fn model(&mut self, scene: &Rc<Scene>) -> Option<Rc<Model>> {
        let key = Rc::as_ptr(scene) as usize;
        if let Some((weak, model)) = self.models.get(&key)
            && weak.upgrade().is_some_and(|s| Rc::ptr_eq(&s, scene))
        {
            return Some(model.clone());
        }
        let mut coming = super::coming(&mut self.models_coming, scene);
        if !super::in_portions(|| coming.piece(scene, self)) {
            self.models_coming.insert(key, coming);
            return None;
        }
        let model = Rc::new(Model { meshes: coming.meshes, textures: coming.textures, morphs: coming.morphs });
        self.models.retain(|_, (weak, _)| weak.strong_count() > 0);
        self.models.insert(key, (Rc::downgrade(scene), model.clone()));
        self.forget_gone();
        Some(model)
    }

    /// Frees images and buffers once the GPU is done with this frame.
    fn retire(&self, images: Vec<Img>, buffers: Vec<Buffer>) {
        self.retired.borrow_mut().push((self.serial, images, Vec::new(), buffers));
    }

    /// Models and pictures whose owner went while they were under way.
    fn forget_gone(&mut self) {
        let gone: Vec<usize> = self.models_coming.iter().filter(|(_, c)| c.scene.strong_count() == 0).map(|(k, _)| *k).collect();
        for c in gone.iter().filter_map(|k| self.models_coming.remove(k)).collect::<Vec<_>>() {
            let mut buffers: Vec<Buffer> = c.part.into_iter().map(|p| p.0).collect();
            for p in c.meshes.into_iter().flatten().flatten() {
                buffers.extend(p.vertices.into_iter().chain(p.extra.into_iter().flatten()).chain([p.indices]));
            }
            self.retire(c.textures.into_iter().flatten().chain(c.morphs.into_values()).collect(), buffers);
        }
        let gone: Vec<usize> = self.images_coming.iter().filter(|(_, (weak, _))| weak.strong_count() == 0).map(|(k, _)| *k).collect();
        for k in gone {
            if let Some((_, Some((staging, _)))) = self.images_coming.remove(&k) {
                self.retire(Vec::new(), vec![staging]);
            }
        }
    }

    /// The texture of an image put on a material or given to a slot, uploaded the first time it is
    /// drawn as far as this frame has time. True = it can be drawn.
    fn image_texture(&mut self, image: &Texture3D) -> bool {
        let key = Rc::as_ptr(&image.0) as usize;
        if let Some((weak, _)) = self.images.get(&key)
            && weak.upgrade().is_some_and(|i| Rc::ptr_eq(&i, &image.0))
        {
            return true;
        }
        let mut part = match self.images_coming.remove(&key) {
            Some((weak, part)) if weak.upgrade().is_some_and(|i| Rc::ptr_eq(&i, &image.0)) => part,
            Some((_, Some((staging, _)))) => {
                self.retire(Vec::new(), vec![staging]);
                None
            }
            _ => None,
        };
        let mut made = None;
        if !super::in_portions(|| {
            made = super::Upload::picture(self, &image.0, &mut part);
            made.is_some()
        }) {
            self.images_coming.insert(key, (Rc::downgrade(&image.0), part));
            return false;
        }
        let Some(t) = made.flatten() else { return true };
        let gone: Vec<usize> = self.images.iter().filter(|(_, (weak, _))| weak.strong_count() == 0).map(|(k, _)| *k).collect();
        for k in gone {
            // ponytail: freed at once; an image dropped this frame was not drawn by a frame in flight
            // after its control dropped it, as on the GL path.
            if let Some((_, img)) = self.images.remove(&k) {
                self.retired.borrow_mut().push((u64::MAX, vec![img], Vec::new(), Vec::new()));
            }
        }
        self.images.insert(key, (Rc::downgrade(&image.0), t));
        true
    }

    /// Frees what the GPU finished with: replaced or dropped frames up to `completed`.
    fn free_retired(&mut self, completed: u64) {
        let done: Vec<(u64, Vec<Img>, Vec<vk::Framebuffer>, Vec<Buffer>)> = {
            let mut list = self.retired.borrow_mut();
            // Images retired without a serial (`u64::MAX`) wait for the frame after the next one.
            for entry in list.iter_mut().filter(|e| e.0 == u64::MAX) {
                entry.0 = completed + 2;
            }
            let (done, keep): (Vec<_>, Vec<_>) = list.drain(..).partition(|(serial, _, _, _)| *serial <= completed);
            *list = keep;
            done
        };
        self.spent.borrow_mut().retain(|(serial, commands)| {
            let keep = *serial > completed;
            if !keep {
                unsafe { self.device().free_command_buffers(self.pool, &[*commands]) };
            }
            keep
        });
        for (_, images, frames, buffers) in &done {
            for f in frames {
                unsafe { self.device().destroy_framebuffer(*f, None) };
            }
            for i in images {
                self.free_image(i);
            }
            for b in buffers {
                self.free_buffer(b);
            }
        }
    }

    /// Whether `target` would keep `t` as it is (no bloom, motion, AO, shafts or glass).
    fn target_fits(&self, t: &Target, size: ISize, (samples, down): (u32, bool)) -> bool {
        let samples = sample_count(self.prep.samples, samples, down);
        t.epoch == self.epoch && t.size == size && t.samples == samples && t.post.is_none() && !t.glass
    }

    /// The half-float frame of a World3D at `size` with its own depth, resolved where `samples` ask
    /// for it. Its passes read it; Skia never does.
    fn hdr_target(&self, size: ISize, (samples, down): (u32, bool), serial: u64) -> Option<Target> {
        let samples = sample_count(self.prep.samples, samples, down);
        let pass = self.prep.dev.hdr_passes[pass_index(samples)];
        if pass == vk::RenderPass::null() {
            return None;
        }
        let single = vk::SampleCountFlags::TYPE_1;
        let color = vk::ImageAspectFlags::COLOR;
        let mut images = vec![self.image(HDR_FORMAT, size, 1, single, HDR_USAGE, color)?];
        if samples != single {
            images.push(self.image(HDR_FORMAT, size, 1, samples, vk::ImageUsageFlags::COLOR_ATTACHMENT | kept(false), color)?);
        }
        images.push(self.image(self.prep.depth_format, size, 1, samples, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | kept(false), vk::ImageAspectFlags::DEPTH)?);
        let mut views: Vec<_> = images.iter().map(|i| i.view).collect();
        if samples != single {
            views.rotate_left(1);
        }
        let framebuffer = self.frame(pass, &views, size)?;
        Some(Target { epoch: self.epoch, size, samples, color: images[0].image, images, framebuffer, post: None, shadow_maps: Vec::new(), shadow_size: 0, shadow_key: None, serial, retired: self.retired.clone(), pick: None, pending: None, glass: false, float: true, behind: None })
    }

    /// The control's frame at `size` for this context, made again when either changed; the
    /// multisampled part with `samples` (0 = none) as near as the device has.
    fn target(&self, slot: &mut Option<Target>, size: ISize, (samples, down): (u32, bool), serial: u64, bloom: bool, motion: bool, ao: bool, shafts: bool, dof: bool, custom: Option<&[u8]>, glass: bool) -> Option<()> {
        let samples = sample_count(self.prep.samples, samples, down);
        let msaa = samples != vk::SampleCountFlags::TYPE_1;
        let (motion, ao, shafts, dof) = (bloom && motion, bloom && ao, bloom && shafts, bloom && dof);
        let custom = custom.filter(|_| bloom);
        let scales = custom.unwrap_or(&[]);
        // A frame without post stays as it is too (`is_none_or`): made again per frame, its kept
        // depth was freed each time, which waits for the GPU.
        let same_post = |p: &Option<Post>| {
            p.is_some() == bloom && p.as_ref().is_some_and(|p| p.motion.is_some()) == motion && p.as_ref().is_some_and(|p| p.ao.is_some()) == ao && p.as_ref().is_some_and(|p| p.shafts.is_some()) == shafts && p.as_ref().is_some_and(|p| p.dof.is_some()) == dof
                && p.as_ref().is_none_or(|p| p.second.is_some() == (super::second_format(motion, ao || shafts || dof || custom.is_some(), VELOCITY_FORMAT, HDR_FORMAT) != vk::Format::UNDEFINED))
                && p.as_ref().is_none_or(|p| p.extra.len() == scales.len() && p.extra.iter().zip(scales).all(|(l, d)| l.size == extra_size(size, *d)))
        };
        if slot.as_ref().is_some_and(|t| t.epoch == self.epoch && t.size == size && t.samples == samples && same_post(&t.post) && t.glass == glass) {
            return Some(());
        }
        // The old one is freed once the GPU finished the frames that drew it (its Drop); a pick
        // it still waited for is answered by the CPU ray.
        if let Some(old) = slot.as_mut() {
            old.serial = old.serial.max(serial.saturating_sub(1));
            if let Some(p) = old.pending.take() {
                super::PICKS.with_borrow_mut(|r| r.answered.push((p.request, PickOutcome::Cpu)));
            }
        }
        *slot = None;
        // With bloom the scene has its own half-float frame; the image only takes the last pass.
        if bloom {
            let post = self.post_frames(size, samples, motion, ao, shafts, dof, custom, glass)?;
            let mut t = self.color_target(size, samples, serial, Some(post), false)?;
            t.glass = glass;
            *slot = Some(t);
            return Some(());
        }
        let depth_usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | kept(glass);
        let depth_aspect = vk::ImageAspectFlags::DEPTH;
        // The image Skia shows, then what is drawn into: multisampled color and depth resolved
        // into it, or its own depth.
        let mut images = vec![self.image(COLOR_FORMAT, size, 1, vk::SampleCountFlags::TYPE_1, COLOR_USAGE, vk::ImageAspectFlags::COLOR)?];
        if msaa {
            images.push(self.image(COLOR_FORMAT, size, 1, samples, vk::ImageUsageFlags::COLOR_ATTACHMENT | kept(glass), vk::ImageAspectFlags::COLOR)?);
        }
        images.push(self.image(self.prep.depth_format, size, 1, samples, depth_usage, depth_aspect)?);
        let views: Vec<vk::ImageView> = if msaa { vec![images[1].view, images[2].view, images[0].view] } else { vec![images[0].view, images[1].view] };
        let pass = self.prep.dev.passes[pass_index(samples)];
        let framebuffer = unsafe {
            self.device()
                .create_framebuffer(&vk::FramebufferCreateInfo::default().render_pass(pass).attachments(&views).width(size.width as u32).height(size.height as u32).layers(1), None)
                .ok()?
        };
        let color = images[0].image;
        *slot = Some(Target { epoch: self.epoch, size, samples, images, color, framebuffer, post: None, shadow_maps: Vec::new(), shadow_size: 0, shadow_key: None, serial, retired: self.retired.clone(), pick: None, pending: None, glass, float: false, behind: None });
        Some(())
    }

    /// Single resolved color attachment. Callers must cover every pixel before reading.
    /// `float`: in half float, for the passes of an HDR frame.
    fn color_target(&self, size: ISize, samples: vk::SampleCountFlags, serial: u64, post: Option<Post>, float: bool) -> Option<Target> {
        let (format, usage) = if float { (HDR_FORMAT, HDR_USAGE) } else { (COLOR_FORMAT, COLOR_USAGE) };
        let output = self.image(format, size, 1, vk::SampleCountFlags::TYPE_1, usage, vk::ImageAspectFlags::COLOR)?;
        let Some(framebuffer) = self.frame(self.prep.dev.post_passes[!float as usize], &[output.view], size) else {
            self.free_image(&output);
            return None;
        };
        let color = output.image;
        let images = vec![output];
        Some(Target { epoch: self.epoch, size, samples, images, color, framebuffer, post, shadow_maps: Vec::new(), shadow_size: 0, shadow_key: None, serial, retired: self.retired.clone(), pick: None, pending: None, glass: false, float, behind: None })
    }

    /// A frame of `pass` over `views`.
    fn frame(&self, pass: vk::RenderPass, views: &[vk::ImageView], size: ISize) -> Option<vk::Framebuffer> {
        let info = vk::FramebufferCreateInfo::default().render_pass(pass).attachments(views).width(size.width as u32).height(size.height as u32).layers(1);
        unsafe { self.device().create_framebuffer(&info, None).ok() }
    }

    /// Bloom's frames at `size`: the scene in half float (multisampled with `samples`) and the
    /// chain's levels, each half the one before, down to 4 pixels or `BLOOM_LEVELS` of them.
    fn post_frames(&self, size: ISize, samples: vk::SampleCountFlags, motion: bool, ao: bool, shafts: bool, dof: bool, custom: Option<&[u8]>, glass: bool) -> Option<Post> {
        let single = vk::SampleCountFlags::TYPE_1;
        let color = vk::ImageAspectFlags::COLOR;
        let msaa = samples != single;
        // With glass the scene is copied from.
        let scene_usage = if glass { HDR_USAGE | vk::ImageUsageFlags::TRANSFER_SRC } else { HDR_USAGE };
        let mut images = vec![self.image(HDR_FORMAT, size, 1, single, scene_usage, color)?];
        if msaa {
            images.push(self.image(HDR_FORMAT, size, 1, samples, vk::ImageUsageFlags::COLOR_ATTACHMENT | kept(glass), color)?);
        }
        let depth_usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | kept(glass);
        images.push(self.image(self.prep.depth_format, size, 1, samples, depth_usage, vk::ImageAspectFlags::DEPTH)?);
        let mut views: Vec<vk::ImageView> = if msaa { vec![images[1].view, images[2].view, images[0].view] } else { vec![images[0].view, images[1].view] };
        // The second target (and its multisampled one) after the color's: the velocity, the depth
        // (two half floats) or both (four).
        // The app's post shaders read the depth too.
        let format = super::second_format(motion, ao || shafts || dof || custom.is_some(), VELOCITY_FORMAT, HDR_FORMAT);
        let mut second = None;
        if format != vk::Format::UNDEFINED {
            let v = self.image(format, size, 1, single, HDR_USAGE, color)?;
            second = Some(v.view);
            if msaa {
                let ms = self.image(format, size, 1, samples, vk::ImageUsageFlags::COLOR_ATTACHMENT | kept(glass), color)?;
                views.extend([ms.view, v.view]);
                images.push(ms);
            } else {
                views.push(v.view);
            }
            images.push(v);
        }
        let dev = &self.prep.dev;
        let pass = match format {
            vk::Format::UNDEFINED => dev.hdr_passes,
            VELOCITY_FORMAT => dev.motion_passes,
            _ => dev.both_passes,
        }[pass_index(samples)];
        if pass == vk::RenderPass::null() {
            return None;
        }
        let framebuffer = self.frame(pass, &views, size)?;
        let level = |s: ISize| -> Option<Level> {
            let img = self.image(HDR_FORMAT, s, 1, single, HDR_USAGE, color)?;
            let frame = self.frame(self.prep.dev.post_passes[0], &[img.view], s)?;
            Some(Level { img, frame, size: s })
        };
        let mut down = Vec::new();
        // The chain starts at a quarter of the size: the bright pass's 4 reads cover 4 x 4.
        let mut s = ISize::new(size.width / 2, size.height / 2);
        while down.len() < super::BLOOM_LEVELS && s.width >= 4 && s.height >= 4 {
            s = ISize::new(s.width / 2, s.height / 2);
            down.push(level(s)?);
        }
        let up = down.iter().take(down.len().saturating_sub(1)).map(|l| level(l.size)).collect::<Option<Vec<_>>>()?;
        let half = ISize::new((size.width / 2).max(1), (size.height / 2).max(1));
        let motion = match motion {
            true => {
                let tile = super::BLUR_TILE;
                let tiles = ISize::new((size.width + tile - 1) / tile, (size.height + tile - 1) / tile);
                Some([level(half)?, level(super::blocks(size, super::BLUR_BLOCK))?, level(tiles)?, level(tiles)?])
            }
            false => None,
        };
        let ao = match ao {
            true => Some([level(half)?, level(half)?]),
            false => None,
        };
        let shafts = match shafts {
            true => Some([level(super::shafts_size(size))?, level(super::shafts_size(size))?]),
            false => None,
        };
        let dof = match dof {
            true => Some(level(half)?),
            false => None,
        };
        let extra = custom.unwrap_or(&[]).iter().map(|d| level(extra_size(size, *d))).collect::<Option<Vec<_>>>()?;
        Some(Post { scene: images[0].view, images, framebuffer, down, up, pass, second, motion, ao, shafts, dof, extra })
    }

    /// Bloom's programs (down, up, last), built the first time; `None` where this device cannot
    /// draw half floats or they did not compile.
    fn post_programs(&mut self) -> Option<[Rc<Program>; 3]> {
        let dev = &self.prep.dev;
        if dev.hdr_passes[0] == vk::RenderPass::null() || dev.post_passes.contains(&vk::RenderPass::null()) {
            return None;
        }
        self.post
            .get_or_insert_with(|| {
                // ponytail: a program built before one that fails stays until the context goes.
                let built = |fs: &str, level: bool| -> Option<Rc<Program>> {
                    let p = Program::compile(dev, super::gl::POST_VS, fs, false).map_err(|e| fail!("SkiaModel3D bloom: {e}")).ok()?;
                    p.pipeline(dev, Pass::Post(level), false, vk::CullModeFlags::NONE, false)?;
                    Some(Rc::new(p))
                };
                Some([built(super::gl::POST_DOWN_FS, true)?, built(super::gl::POST_UP_FS, true)?, built(super::gl::POST_LAST_FS, false)?])
            })
            .clone()
    }

    /// Motion blur's programs (tiles, neighbourhood, gather), built the first time; `None` as
    /// `post_programs`.
    fn motion_programs(&mut self) -> Option<[Rc<Program>; 3]> {
        self.post_programs()?;
        let dev = &self.prep.dev;
        self.motion
            .get_or_insert_with(|| {
                let built = |fs: &str| -> Option<Rc<Program>> {
                    let p = Program::compile(dev, super::gl::POST_VS, fs, false).map_err(|e| fail!("SkiaModel3D motion blur: {e}")).ok()?;
                    p.pipeline(dev, Pass::Post(true), false, vk::CullModeFlags::NONE, false)?;
                    Some(Rc::new(p))
                };
                Some([built(super::gl::POST_TILES_FS)?, built(super::gl::POST_NEAR_FS)?, built(super::gl::POST_BLUR_FS)?])
            })
            .clone()
    }

    /// Ambient occlusion's programs (shade, blur), built the first time; `None` as `post_programs`.
    fn ao_programs(&mut self) -> Option<[Rc<Program>; 2]> {
        self.post_programs()?;
        let dev = &self.prep.dev;
        self.ao
            .get_or_insert_with(|| {
                let built = |fs: &str| -> Option<Rc<Program>> {
                    let p = Program::compile(dev, super::gl::POST_VS, fs, false).map_err(|e| fail!("SkiaModel3D ambient occlusion: {e}")).ok()?;
                    p.pipeline(dev, Pass::Post(true), false, vk::CullModeFlags::NONE, false)?;
                    Some(Rc::new(p))
                };
                Some([built(super::gl::POST_AO_FS)?, built(super::gl::POST_AO_BLUR_FS)?])
            })
            .clone()
    }

    /// Light shafts' program, built the first time; `None` as `post_programs`.
    fn shafts_program(&mut self) -> Option<Rc<Program>> {
        self.post_programs()?;
        let dev = &self.prep.dev;
        self.shafts
            .get_or_insert_with(|| {
                let p = Program::compile(dev, super::gl::POST_VS, super::gl::POST_SHAFTS_FS, false).map_err(|e| fail!("SkiaModel3D light shafts: {e}")).ok()?;
                p.pipeline(dev, Pass::Post(true), false, vk::CullModeFlags::NONE, false)?;
                Some(Rc::new(p))
            })
            .clone()
    }

    /// Depth of field's program (GL's `dof.glsl` text), built the first time; `None` as `post_programs`.
    fn dof_program(&mut self) -> Option<Rc<Program>> {
        self.post_programs()?;
        let dev = &self.prep.dev;
        self.dof
            .get_or_insert_with(|| {
                let p = Program::compile(dev, super::gl::POST_VS, super::gl::POST_DOF_FS, false).map_err(|e| fail!("SkiaModel3D depth of field: {e}")).ok()?;
                p.pipeline(dev, Pass::Post(true), false, vk::CullModeFlags::NONE, false)?;
                Some(Rc::new(p))
            })
            .clone()
    }

    /// The app's post shader `text` (SkSL `half4 post(float2 uv, half4 color)`) in GL's last pass text,
    /// as an intermediate pass (into a half-float level) or the last pass; built the first time.
    fn post_custom(&mut self, text: &str, intermediate: bool) -> Option<Rc<Program>> {
        self.post_programs()?;
        let dev = &self.prep.dev;
        self.post_custom
            .entry((text.to_owned(), intermediate))
            .or_insert_with(|| {
                let (mut fs, _) = super::gl::post_last_text(text);
                if intermediate {
                    fs = fs.replacen("#define DUI_POST", "#define DUI_INTERMEDIATE\n#define DUI_POST", 1);
                }
                let p = Program::compile(dev, super::gl::POST_VS, &fs, false).map_err(|e| fail!("SkiaModel3D post shader: {e}")).ok()?;
                p.pipeline(dev, Pass::Post(intermediate), false, vk::CullModeFlags::NONE, false)?;
                Some(Rc::new(p))
            })
            .clone()
    }

    /// Bloom ready before its first frame: its programs and the half-float pipelines of the plain
    /// program and the shadow floor at the app's antialias level.
    fn prepare_bloom(&mut self) {
        if self.post_programs().is_none() {
            return;
        }
        let dev = &self.prep.dev;
        let counts: &[vk::SampleCountFlags] = if dev.level != vk::SampleCountFlags::TYPE_1 { &[vk::SampleCountFlags::TYPE_1, dev.level] } else { &[vk::SampleCountFlags::TYPE_1] };
        for &samples in counts {
            for (blend, mirrored) in [(false, false), (true, false), (false, true), (true, true)] {
                for cull in CULLS {
                    self.plain.pipeline(dev, Pass::Main(samples.as_raw(), 1), blend, cull, mirrored);
                }
            }
            if prepass() {
                for cull in [vk::CullModeFlags::BACK, vk::CullModeFlags::NONE] {
                    self.plain.pipeline(dev, Pass::Depth(samples.as_raw(), 1), false, cull, false);
                }
            }
            for g in self.ground.iter().flatten() {
                g.pipeline(dev, Pass::Ground(samples.as_raw(), 1), true, vk::CullModeFlags::NONE, false);
            }
            self.blob.pipeline(dev, Pass::Ground(samples.as_raw(), 1), true, vk::CullModeFlags::NONE, false);
        }
        save_pipelines(dev);
    }

    /// The target's shadow maps: `count` of `size`, made again when the size changed.
    fn shadow_maps(&self, t: &mut Target, count: usize, size: i32) -> Option<()> {
        if t.shadow_size != size {
            t.retire_shadows();
            t.shadow_size = size;
        }
        while t.shadow_maps.len() < count {
            let img = self.depth_map(size)?;
            let views = [img.view];
            let frame = unsafe {
                self.device()
                    .create_framebuffer(&vk::FramebufferCreateInfo::default().render_pass(self.prep.dev.shadow_pass).attachments(&views).width(size as u32).height(size as u32).layers(1), None)
                    .ok()?
            };
            t.shadow_maps.push((img, frame));
            t.shadow_key = None;
        }
        Some(())
    }

    /// The target's pick pixel, made the first time; `None` where the device cannot draw one.
    fn pick_target(&self, t: &mut Target) -> Option<()> {
        if t.pick.is_some() {
            return Some(());
        }
        if self.prep.dev.pick_pass == vk::RenderPass::null() {
            return None;
        }
        let one = ISize::new(1, 1);
        let single = vk::SampleCountFlags::TYPE_1;
        let color = self.image(PICK_FORMAT, one, 1, single, vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC, vk::ImageAspectFlags::COLOR)?;
        let depth = self.image(self.prep.depth_format, one, 1, single, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT, vk::ImageAspectFlags::DEPTH)?;
        let views = [color.view, depth.view];
        let frame = unsafe { self.device().create_framebuffer(&vk::FramebufferCreateInfo::default().render_pass(self.prep.dev.pick_pass).attachments(&views).width(1).height(1).layers(1), None).ok()? };
        let buffer = self.buffer(vk::BufferUsageFlags::TRANSFER_DST, 32)?;
        t.pick = Some((vec![color, depth], frame, buffer));
        Some(())
    }

    /// A free command buffer slot whose buffer holds `bytes`: the oldest one when the GPU finished
    /// it, else a new one (no waiting for the GPU). Its texture sets' pools are emptied.
    fn slot(&mut self, bytes: u64) -> Option<usize> {
        let free = (0..self.slots.len()).map(|i| (self.next + i) % self.slots.len().max(1)).find(|i| {
            let s = &self.slots[*i];
            // SAFETY: the slot's fence.
            !s.busy || unsafe { self.device().get_fence_status(s.fence) }.unwrap_or(false)
        });
        let usage = vk::BufferUsageFlags::UNIFORM_BUFFER | vk::BufferUsageFlags::VERTEX_BUFFER;
        let index = match free {
            Some(i) => i,
            None => {
                let device = self.device();
                let commands = unsafe { device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(self.pool).level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(1)).ok()?[0] };
                let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None).ok()? };
                let uniforms = self.buffer(usage, bytes.max(64 * 1024))?;
                let set = self.uniforms_set()?;
                let times = (super::gpu_times_on() && self.prep.timestamps.1 > 0)
                    .then(|| unsafe { self.device().create_query_pool(&vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(TIMES), None).ok() })
                    .flatten()
                    .map(|pool| (pool, Vec::new()));
                self.slots.push(Submit { commands, fence, uniforms, set, pools: Vec::new(), busy: false, times });
                self.write_uniforms_set(self.slots.len() - 1);
                self.slots.len() - 1
            }
        };
        let device = self.device().clone();
        let slot = &mut self.slots[index];
        if slot.busy {
            // SAFETY: signaled, nothing waits on it.
            unsafe { device.reset_fences(&[slot.fence]).ok()? };
            slot.busy = false;
            if let Some((pool, names)) = &mut slot.times
                && !names.is_empty()
            {
                let mut stamps = vec![0u64; names.len() + 1];
                // SAFETY: the frame finished (its fence signaled): every query written is ready.
                if unsafe { device.get_query_pool_results(*pool, 0, &mut stamps, vk::QueryResultFlags::TYPE_64) }.is_ok() {
                    let (period, bits) = self.prep.timestamps;
                    self.gpu_times.add_stamps(names, &stamps, period, bits);
                }
                names.clear();
            }
        }
        let slot = &mut self.slots[index];
        for pool in &slot.pools {
            // SAFETY: the GPU finished the slot's last draw; its sets are not used any more.
            unsafe { device.reset_descriptor_pool(*pool, vk::DescriptorPoolResetFlags::empty()).ok()? };
        }
        if slot.uniforms.size < bytes {
            let bigger = self.buffer(usage, bytes.next_power_of_two())?;
            let old = std::mem::replace(&mut self.slots[index].uniforms, bigger);
            self.free_buffer(&old);
            self.write_uniforms_set(index);
        }
        self.next = (index + 1) % self.slots.len();
        Some(index)
    }

    /// A set of the uniforms' layout (set 0), from a pool of its own.
    fn uniforms_set(&mut self) -> Option<vk::DescriptorSet> {
        let sizes = [vk::DescriptorPoolSize { ty: vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, descriptor_count: 4 }];
        let layouts = [self.prep.dev.uniforms_layout];
        unsafe {
            let pool = self.device().create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes), None).ok()?;
            self.uniform_pools.push(pool);
            self.device().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts)).ok()?.first().copied()
        }
    }

    /// Points the slot's uniforms set at its buffer: each stage's block, the joints and the draw block.
    fn write_uniforms_set(&self, index: usize) {
        let s = &self.slots[index];
        let info = |range| [vk::DescriptorBufferInfo { buffer: s.uniforms.buffer, offset: 0, range }];
        let (vs, fs, joints, draw) = (info(BLOCK_RANGE), info(BLOCK_RANGE), info(JOINT_BYTES), info(BLOCK_RANGE));
        let write = |binding: usize, info| vk::WriteDescriptorSet::default().dst_set(s.set).dst_binding(binding as u32).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(info);
        let writes = [write(VS_BLOCK, &vs), write(FS_BLOCK, &fs), write(JOINTS, &joints), write(DRAW, &draw)];
        // SAFETY: the set is not in use (a new or finished slot).
        unsafe { self.device().update_descriptor_sets(&writes, &[]) };
    }

    /// A texture set of `layout` for slot `index`, from its pools (a new pool when they are full).
    fn texture_set(&mut self, index: usize, layout: vk::DescriptorSetLayout) -> Option<vk::DescriptorSet> {
        let layouts = [layout];
        let device = self.prep.dev.device.clone();
        let slot = &mut self.slots[index];
        unsafe {
            if let Some(pool) = slot.pools.last()
                && let Ok(sets) = device.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(*pool).set_layouts(&layouts))
            {
                return sets.first().copied();
            }
            let sizes = [
                vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: 2048 },
                vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLER, descriptor_count: 2048 },
            ];
            let pool = device.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(256).pool_sizes(&sizes), None).ok()?;
            slot.pools.push(pool);
            device.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts)).ok()?.first().copied()
        }
    }

    /// The program of these slots asked for: built on a thread of its own.
    fn request(&mut self, slots: &Slots) {
        if slots.is_empty() || self.programs.contains_key(slots) || self.building.contains_key(slots) {
            return;
        }
        let (vs, fs, _) = super::gl::slot_texts(slots);
        let dev = self.prep.dev.clone();
        let blend = slots.get(Slot::Alpha).is_some();
        self.building.insert(
            slots.clone(),
            std::thread::spawn(move || {
                let program = Program::build(&dev, &vs, &fs, blend, false);
                save_pipelines(&dev);
                program
            }),
        );
    }

    /// The program `slots` with the variant bits `bits` (`VARIANT_*`), started on a thread the first time.
    fn request_variant(&mut self, slots: &Slots, bits: u8) {
        let key = (slots.clone(), bits);
        if bits == 0 || self.variants.contains_key(&key) || self.variant_building.contains_key(&key) {
            return;
        }
        let (mut vs, mut fs, _) = super::gl::slot_texts(slots);
        if bits & VARIANT_MORPH != 0 {
            vs = vs.replacen("#version 300 es", "#version 300 es\n#define DUI_MORPH", 1);
        }
        if bits & VARIANT_EXTRA != 0 {
            // Not instanced: the translator defines DUI_INSTANCING for every Vulkan text, so the
            // name is changed here, and the per-copy inputs give their locations to the streams.
            for text in [&mut vs, &mut fs] {
                *text = text.replace("DUI_INSTANCING", "DUI_ONE_AT_A_TIME").replacen("#version 300 es", "#version 300 es\n#define DUI_MAP_UV", 1);
            }
        }
        let dev = self.prep.dev.clone();
        let blend = slots.get(Slot::Alpha).is_some();
        self.variant_building.insert(
            key,
            std::thread::spawn(move || {
                let program = Program::build(&dev, &vs, &fs, blend, false);
                save_pipelines(&dev);
                program
            }),
        );
    }

    /// Takes the programs the threads finished.
    fn poll(&mut self) {
        let finished: Vec<(Slots, u8)> = self.variant_building.iter().filter(|(_, job)| job.is_finished()).map(|(k, _)| k.clone()).collect();
        for key in finished {
            let Some(job) = self.variant_building.remove(&key) else { continue };
            let program = job.join().unwrap_or_else(|_| Err("the shader build failed".to_string()));
            if let Err(log) = &program {
                fail!("SkiaModel3D variant {}: {log}", key.1);
            }
            self.variants.insert(key, program.map(Rc::new));
        }
        let finished: Vec<Slots> = self.building.iter().filter(|(_, job)| job.is_finished()).map(|(s, _)| s.clone()).collect();
        for slots in finished {
            let Some(job) = self.building.remove(&slots) else { continue };
            let program = job.join().unwrap_or_else(|_| Err("the shader build failed".to_string()));
            if let Err(log) = &program {
                fail!("SkiaModel3D SkSL: {log}");
            }
            self.programs.insert(slots, program.map(Rc::new));
        }
    }
}

/// What a context needs that depends only on the device: render passes, samplers, the plain
/// program and the shadow floor's with their pipelines. Made on a thread of its own as soon as a 3D
/// control exists (`start_program`), so the first frame finds them; made in the first draw when no
/// Vulkan context existed yet.
struct Prepared {
    device_handle: u64,
    dev: Dev,
    queue: vk::Queue,
    memory: vk::PhysicalDeviceMemoryProperties,
    uniform_align: u64,
    /// Nanoseconds per timestamp tick and the queue's valid timestamp bits (0 = no timestamps).
    timestamps: (f32, u32),
    /// What the device has (color and depth), single sampled included.
    samples: vk::SampleCountFlags,
    depth_format: vk::Format,
    shadow_format: vk::Format,
    /// Materials' textures (repeat, mipmaps, anisotropic), panoramas (around in x, clamped in y),
    /// slots' children (as 2D effects: linear, clamped, no mipmaps), shadow maps (compared).
    sampler: vk::Sampler,
    env_sampler: vk::Sampler,
    child_sampler: vk::Sampler,
    shadow_sampler: vk::Sampler,
    /// The copy of the frame behind glass: linear between its mipmaps, clamped.
    behind_sampler: vk::Sampler,
    /// The plain program, the shadow floor's and the blob shadows', taken by the context.
    programs: Option<(Program, (u8, Program), Program)>,
}

/// A render pass that clears color and depth and leaves the color ready to sample; multisampled,
/// it resolves into the single-sampled color.
fn render_pass(device: &ash::Device, samples: vk::SampleCountFlags, depth_format: vk::Format, format: vk::Format) -> Option<vk::RenderPass> {
    render_pass_with(device, samples, depth_format, format, vk::Format::UNDEFINED, 0)
}

/// The single-sampled `render_pass` whose depth is stored and left in `SHADER_READ_ONLY_OPTIMAL`
/// for later passes to sample. Compatible with `render_pass` (same formats and samples), so the
/// same pipelines draw into it.
fn keep_depth_pass(device: &ash::Device, depth_format: vk::Format, color: vk::Format) -> Option<vk::RenderPass> {
    let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    let attachments = [
        vk::AttachmentDescription::default()
            .format(color)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(read),
        vk::AttachmentDescription::default()
            .format(depth_format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(read),
    ];
    let color_ref = [vk::AttachmentReference { attachment: 0, layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL }];
    let depth_ref = vk::AttachmentReference { attachment: 1, layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL };
    let subpasses = [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&color_ref).depth_stencil_attachment(&depth_ref)];
    let draw_stages = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    let dependencies = [
        // The previous frame's reads of color and depth end before they are drawn again.
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER | draw_stages)
            .dst_stage_mask(draw_stages)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
        // Color and depth are written before the next passes sample them.
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS)
            .dst_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ),
    ];
    let info = vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpasses).dependencies(&dependencies);
    // SAFETY: a valid description on the live device.
    unsafe { device.create_render_pass(&info, None) }.ok()
}

/// `render_pass`, with `velocity` a second color target in half float (motion blur), resolved as
/// the color: attachments color, depth, [color resolve], velocity, [velocity resolve].
/// With `second` (not `UNDEFINED`): a second color target of that format, resolved as the first.
/// `split`: 0 the whole frame; with glass 1 the part before the copy of the frame (everything
/// stored, same final layouts) and 2 the part after it (everything loaded; the single-sampled
/// color comes from the copy in `TRANSFER_SRC_OPTIMAL`). Same dependencies: compatible passes.
fn render_pass_with(device: &ash::Device, samples: vk::SampleCountFlags, depth_format: vk::Format, format: vk::Format, second: vk::Format, split: u8) -> Option<vk::RenderPass> {
    let multi = samples != vk::SampleCountFlags::TYPE_1;
    let (store, load) = (split == 1, split == 2);
    let load_op = if load { vk::AttachmentLoadOp::LOAD } else { vk::AttachmentLoadOp::CLEAR };
    let color = vk::AttachmentDescription::default()
        .format(format)
        .samples(samples)
        .load_op(load_op)
        .store_op(if multi && !store { vk::AttachmentStoreOp::DONT_CARE } else { vk::AttachmentStoreOp::STORE })
        .initial_layout(match (load, multi) {
            (false, _) => vk::ImageLayout::UNDEFINED,
            (true, true) => vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            (true, false) => vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        })
        .final_layout(if multi { vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL } else { vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL });
    let depth = vk::AttachmentDescription::default()
        .format(depth_format)
        .samples(samples)
        .load_op(load_op)
        .store_op(if store { vk::AttachmentStoreOp::STORE } else { vk::AttachmentStoreOp::DONT_CARE })
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(if load { vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL } else { vk::ImageLayout::UNDEFINED })
        .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
    let resolve = vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .store_op(vk::AttachmentStoreOp::STORE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
    let mut attachments: Vec<_> = if multi { vec![color, depth, resolve] } else { vec![color, depth] };
    let at = |attachment: u32| vk::AttachmentReference { attachment, layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL };
    let mut color_ref = vec![at(0)];
    let depth_ref = vk::AttachmentReference { attachment: 1, layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL };
    let mut resolve_ref = vec![at(2)];
    if second != vk::Format::UNDEFINED {
        // Not copied: after the copy it is where the part before left it.
        let initial = match (load, multi) {
            (false, _) => vk::ImageLayout::UNDEFINED,
            (true, true) => vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            (true, false) => vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        };
        let v = vk::AttachmentDescription { format: second, initial_layout: initial, ..color };
        color_ref.push(at(attachments.len() as u32));
        attachments.push(v);
        if multi {
            resolve_ref.push(at(attachments.len() as u32));
            attachments.push(vk::AttachmentDescription { format: second, ..resolve });
        }
    }
    let mut subpass = vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&color_ref).depth_stencil_attachment(&depth_ref);
    if multi {
        subpass = subpass.resolve_attachments(&resolve_ref);
    }
    let draw_stages = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    let dependencies = [
        // The previous frame's reads of the image (Skia sampling it) end before it is drawn again.
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER | draw_stages)
            .dst_stage_mask(draw_stages)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
        // The drawing ends before Skia samples the image.
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ),
    ];
    let subpasses = [subpass];
    let info = vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpasses).dependencies(&dependencies);
    // SAFETY: a valid description on the live device.
    unsafe { device.create_render_pass(&info, None) }.ok()
}

/// A pass into one color image drawn over whole (a bloom pass), left for the next pass or Skia to
/// read.
fn color_pass(device: &ash::Device, format: vk::Format) -> Option<vk::RenderPass> {
    let color = [vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .store_op(vk::AttachmentStoreOp::STORE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
    let color_ref = [vk::AttachmentReference { attachment: 0, layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL }];
    let subpass = [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&color_ref)];
    let output = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
    let dependencies = [
        // Earlier reads of the image (the previous frame's passes, Skia) end before it is drawn again.
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER | output)
            .dst_stage_mask(output)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
        // Drawn before the next pass or Skia samples it.
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(output)
            .dst_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ),
    ];
    let info = vk::RenderPassCreateInfo::default().attachments(&color).subpasses(&subpass).dependencies(&dependencies);
    // SAFETY: a valid description on the live device.
    unsafe { device.create_render_pass(&info, None) }.ok()
}

/// A depth-only pass into a shadow map, left ready for the frame's fragment shaders to read.
fn shadow_pass(device: &ash::Device, format: vk::Format) -> Option<vk::RenderPass> {
    let depth = [vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)];
    let depth_ref = vk::AttachmentReference { attachment: 0, layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL };
    let subpass = [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).depth_stencil_attachment(&depth_ref)];
    let tests = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    let dependencies = [
        // The previous frame's reads of the map end before it is drawn again.
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
            .dst_stage_mask(tests)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
        // The map is written before the frame reads it.
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(tests)
            .dst_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ),
    ];
    let info = vk::RenderPassCreateInfo::default().attachments(&depth).subpasses(&subpass).dependencies(&dependencies);
    // SAFETY: a valid description on the live device.
    unsafe { device.create_render_pass(&info, None) }.ok()
}

/// A pass into a pick's one float pixel and its depth, the pixel left ready to copy to the CPU's
/// buffer; drawn twice per pick, each waiting for the copy of the one before.
fn pick_pass(device: &ash::Device, depth_format: vk::Format) -> Option<vk::RenderPass> {
    let attachments = [
        vk::AttachmentDescription::default()
            .format(PICK_FORMAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL),
        vk::AttachmentDescription::default()
            .format(depth_format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
    ];
    let color_ref = [vk::AttachmentReference { attachment: 0, layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL }];
    let depth_ref = vk::AttachmentReference { attachment: 1, layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL };
    let subpass = [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&color_ref).depth_stencil_attachment(&depth_ref)];
    let draw_stages = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    let dependencies = [
        // The copy of the pass before has read the pixel before it is drawn again.
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::TRANSFER | draw_stages)
            .dst_stage_mask(draw_stages)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
        // The pixel is written before it is copied.
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::TRANSFER)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ),
    ];
    let info = vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpass).dependencies(&dependencies);
    // SAFETY: a valid description on the live device.
    unsafe { device.create_render_pass(&info, None) }.ok()
}

/// SAFETY (whole impl): Vulkan calls on the device Skia draws with; the objects made here are
/// destroyed by the context that takes them over (`Drop for Context`).
impl Prepared {
    fn new(handles: drawnui::VulkanHandles) -> Option<Self> {
        unsafe {
            let entry = ash::Entry::load().ok()?;
            let instance = ash::Instance::load(entry.static_fn(), vk::Instance::from_raw(handles.instance));
            let physical = vk::PhysicalDevice::from_raw(handles.physical_device);
            let device = ash::Device::load(instance.fp_v1_0(), vk::Device::from_raw(handles.device));
            let memory = instance.get_physical_device_memory_properties(physical);
            let limits = instance.get_physical_device_properties(physical).limits;
            let samples = (limits.framebuffer_color_sample_counts & limits.framebuffer_depth_sample_counts & (vk::SampleCountFlags::TYPE_2 | vk::SampleCountFlags::TYPE_4)) | vk::SampleCountFlags::TYPE_1;
            let features = |f: vk::Format| instance.get_physical_device_format_properties(physical, f).optimal_tiling_features;
            let depth_format = [vk::Format::D32_SFLOAT, vk::Format::X8_D24_UNORM_PACK32, vk::Format::D24_UNORM_S8_UINT, vk::Format::D16_UNORM]
                .into_iter()
                .find(|f| features(*f).contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT))?;
            // A shadow map is drawn into and read, a 2 x 2 comparison per read where the device filters it.
            let map_features = vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT | vk::FormatFeatureFlags::SAMPLED_IMAGE;
            {
                use crate::world::packed::{ASTC, BC7, ETC2, S3TC, device_samples};
                let reads = |f| features(f).contains(vk::FormatFeatureFlags::SAMPLED_IMAGE | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR) as u32;
                device_samples(
                    ASTC * reads(vk::Format::ASTC_4X4_UNORM_BLOCK)
                        | BC7 * reads(vk::Format::BC7_UNORM_BLOCK)
                        | ETC2 * reads(vk::Format::ETC2_R8G8B8A8_UNORM_BLOCK)
                        | S3TC * reads(vk::Format::BC3_UNORM_BLOCK),
                );
            }
            let shadow_formats = [vk::Format::D16_UNORM, vk::Format::D32_SFLOAT, vk::Format::X8_D24_UNORM_PACK32];
            let shadow_format = shadow_formats
                .into_iter()
                .find(|f| features(*f).contains(map_features | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR))
                .or_else(|| shadow_formats.into_iter().find(|f| features(*f).contains(map_features)))?;
            let filter = if features(shadow_format).contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR) { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
            let stages = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
            let uniform = |b: usize| vk::DescriptorSetLayoutBinding::default().binding(b as u32).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(stages);
            let bindings = [uniform(VS_BLOCK), uniform(FS_BLOCK), uniform(JOINTS), uniform(DRAW)];
            let uniforms_layout = device.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None).ok()?;
            // The pipelines an earlier launch built (the driver ignores data of another device or driver).
            let saved = cache_dir().and_then(|d| std::fs::read(d.join(PIPELINES)).ok()).unwrap_or_default();
            let cache = device.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default().initial_data(&saved), None).ok()?;
            let single = render_pass(&device, vk::SampleCountFlags::TYPE_1, depth_format, COLOR_FORMAT)?;
            let multi = |count: vk::SampleCountFlags| if samples.contains(count) { render_pass(&device, count, depth_format, COLOR_FORMAT) } else { Some(vk::RenderPass::null()) };
            let (two, four) = (multi(vk::SampleCountFlags::TYPE_2)?, multi(vk::SampleCountFlags::TYPE_4)?);
            // Bloom: the scene drawn (and blended) in half float, the chain read linearly.
            let null = vk::RenderPass::null();
            let hdr = features(HDR_FORMAT).contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT | vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR);
            let hdr_pass = |count: vk::SampleCountFlags, second: vk::Format| match hdr && samples.contains(count) {
                true => render_pass_with(&device, count, depth_format, HDR_FORMAT, second, 0).unwrap_or(null),
                false => null,
            };
            let counts = [vk::SampleCountFlags::TYPE_1, vk::SampleCountFlags::TYPE_2, vk::SampleCountFlags::TYPE_4];
            let hdr_passes = counts.map(|c| hdr_pass(c, vk::Format::UNDEFINED));
            let motion_passes = counts.map(|c| hdr_pass(c, VELOCITY_FORMAT));
            let both_passes = counts.map(|c| hdr_pass(c, HDR_FORMAT));
            let mut glass_passes = Vec::new();
            for (bases, format, second) in [([single, two, four], COLOR_FORMAT, vk::Format::UNDEFINED), (hdr_passes, HDR_FORMAT, vk::Format::UNDEFINED), (motion_passes, HDR_FORMAT, VELOCITY_FORMAT), (both_passes, HDR_FORMAT, HDR_FORMAT)] {
                for (base, count) in bases.into_iter().zip(counts).filter(|(b, _)| *b != null) {
                    if let (Some(b), Some(a)) = (render_pass_with(&device, count, depth_format, format, second, 1), render_pass_with(&device, count, depth_format, format, second, 2)) {
                        glass_passes.push((base, [b, a]));
                    }
                }
            }
            let post_passes = match hdr {
                true => [color_pass(&device, HDR_FORMAT).unwrap_or(null), color_pass(&device, COLOR_FORMAT).unwrap_or(null)],
                false => [null; 2],
            };
            let sampler = |info: vk::SamplerCreateInfo| device.create_sampler(&info, None).ok();
            let anisotropy = handles.sampler_anisotropy;
            let material_sampler = sampler(
                vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .address_mode_u(vk::SamplerAddressMode::REPEAT)
                    .address_mode_v(vk::SamplerAddressMode::REPEAT)
                    .address_mode_w(vk::SamplerAddressMode::REPEAT)
                    .max_lod(vk::LOD_CLAMP_NONE)
                    // Text and fine lines on a surface at an angle (a tilted card) stay sharp.
                    .anisotropy_enable(anisotropy)
                    .max_anisotropy(if anisotropy { limits.max_sampler_anisotropy.min(8.0) } else { 1.0 }),
            )?;
            let clamp = vk::SamplerAddressMode::CLAMP_TO_EDGE;
            // Panoramas (as the GL path): around in x (the seam), clamped in y (the poles), their levels as mipmaps.
            let env_sampler = sampler(
                vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .address_mode_u(vk::SamplerAddressMode::REPEAT)
                    .address_mode_v(clamp)
                    .address_mode_w(clamp)
                    .max_lod(vk::LOD_CLAMP_NONE),
            )?;
            let child_sampler = sampler(
                vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                    .address_mode_u(clamp)
                    .address_mode_v(clamp)
                    .address_mode_w(clamp)
                    .max_lod(0.0),
            )?;
            let shadow_sampler = sampler(
                vk::SamplerCreateInfo::default()
                    .mag_filter(filter)
                    .min_filter(filter)
                    .address_mode_u(clamp)
                    .address_mode_v(clamp)
                    .address_mode_w(clamp)
                    .compare_enable(true)
                    .compare_op(vk::CompareOp::LESS_OR_EQUAL)
                    .max_lod(0.0),
            )?;
            let behind_sampler = sampler(
                vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .address_mode_u(clamp)
                    .address_mode_v(clamp)
                    .address_mode_w(clamp)
                    .max_lod(vk::LOD_CLAMP_NONE),
            )?;
            let mut dev = Dev {
                device: device.clone(),
                cache,
                passes: [single, two, four],
                hdr_passes,
                motion_passes,
                both_passes,
                post_passes,
                shadow_pass: shadow_pass(&device, shadow_format)?,
                keep_depth_pass: if features(depth_format).contains(vk::FormatFeatureFlags::SAMPLED_IMAGE) { keep_depth_pass(&device, depth_format, COLOR_FORMAT).unwrap_or_default() } else { null },
                keep_depth_hdr_pass: if hdr && features(depth_format).contains(vk::FormatFeatureFlags::SAMPLED_IMAGE) { keep_depth_pass(&device, depth_format, HDR_FORMAT).unwrap_or_default() } else { null },
                pick_pass: if features(PICK_FORMAT).contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT) { pick_pass(&device, depth_format).unwrap_or_default() } else { vk::RenderPass::null() },
                glass_passes,
                uniforms_layout,
                level: vk::SampleCountFlags::TYPE_1,
            };
            let sample_count = |asked: u32| sample_count(samples, asked, false);
            dev.level = sample_count(crate::antialias_level().samples());
            let (vs, fs, _) = super::gl::slot_texts(&Slots::default());
            let built = |vs: &str, fs: &str, ground: bool| Program::build(&dev, vs, fs, false, ground).map_err(|e| fail!("SkiaModel3D shaders: {e}")).ok();
            let plain = built(&vs, &fs, false)?;
            let grid = super::shadow_grid(None);
            let ground = (grid, built(super::gl::GROUND_VS, &super::gl::ground_fs(grid), true)?);
            let blob = built(super::gl::BLOB_VS, super::gl::BLOB_FS, true)?;
            save_pipelines(&dev);
            Some(Self {
                device_handle: handles.device,
                dev,
                queue: vk::Queue::from_raw(handles.queue),
                memory,
                uniform_align: limits.min_uniform_buffer_offset_alignment.max(16),
                timestamps: (
                    limits.timestamp_period,
                    instance.get_physical_device_queue_family_properties(physical).get(handles.queue_family as usize).map_or(0, |q| q.timestamp_valid_bits),
                ),
                samples,
                depth_format,
                shadow_format,
                sampler: material_sampler,
                env_sampler,
                child_sampler,
                behind_sampler,
                shadow_sampler,
                programs: Some((plain, ground, blob)),
            })
        }
    }
}

/// The sample count the device has (`have`) for `asked`: see `super::sample_choice`.
fn sample_count(have: vk::SampleCountFlags, asked: u32, down: bool) -> vk::SampleCountFlags {
    vk::SampleCountFlags::from_raw(super::sample_choice(|n| have.contains(vk::SampleCountFlags::from_raw(n)), asked, down))
}

/// The pipeline cache's file in `cache_dir`.
const PIPELINES: &str = "pipelines.bin";

/// Where compiled programs (`vk_glsl::translate_cached`) and the pipeline cache are kept: the app's
/// cache folder. `None` = not found, nothing kept.
fn cache_dir() -> Option<&'static std::path::Path> {
    static DIR: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        // ponytail: the package from the process name, the folder of Android's first user; another
        // user's process cannot write there and keeps nothing. Take the folder from the host (the
        // AndroidApp) if drawnui ever exposes it.
        let name = std::fs::read("/proc/self/cmdline").ok()?;
        let package = String::from_utf8(name.split(|b| *b == 0 || *b == b':').next()?.to_vec()).ok()?;
        let dir = std::path::Path::new("/data/data").join(package).join("cache");
        dir.is_dir().then(|| dir.join("drawnui-3d"))
    })
    .as_deref()
}

/// Writes the pipeline cache to its file (each finished build, so the next launch starts warm).
fn save_pipelines(dev: &Dev) {
    static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(dir) = cache_dir() else { return };
    let _one = SAVING.lock();
    // SAFETY: the live cache; reading its data is safe beside pipelines being built with it.
    if let Ok(data) = unsafe { dev.device.get_pipeline_cache_data(dev.cache) } {
        vk_glsl::write_file(&dir.join(PIPELINES), &data);
    }
}

static START: std::sync::Once = std::sync::Once::new();
static STARTED: std::sync::Mutex<Option<std::thread::JoinHandle<Option<Prepared>>>> = std::sync::Mutex::new(None);

// SAFETY: plain Vulkan handles and the device's function table, used by one thread at a time.
unsafe impl Send for Prepared {}

/// Builds the render passes, the programs and their pipelines on a thread of its own as soon as a
/// 3D control exists and the host made its Vulkan context, before anything is drawn (as games
/// compile their shaders while loading). Once per process.
pub(in super::super) fn start_program() {
    let Some(handles) = Gpu::last_vulkan_handles() else { return };
    START.call_once(|| {
        let job = std::thread::spawn(move || Prepared::new(handles));
        if let Ok(mut slot) = STARTED.lock() {
            *slot = Some(job);
        }
    });
}

/// Seconds between the log lines of a long GPU wait.
const WAIT_STEP_S: u64 = 5;
/// The early device start is given up after this many seconds: the render thread makes its own.
const EARLY_START_LIMIT_S: u64 = 10;

/// Waits for `fence`, with a line in the log every `WAIT_STEP_S` seconds; false on a device error.
/// It never stops waiting while the GPU job runs: the callers free the job's image and staging
/// buffer when it fails, which the GPU must no longer use. A device that never finishes is lost,
/// and a lost device ends the wait with an error.
unsafe fn wait_fence(device: &ash::Device, fence: vk::Fence, what: &str) -> bool {
    let mut waited = 0;
    loop {
        match unsafe { device.wait_for_fences(&[fence], true, WAIT_STEP_S * 1_000_000_000) } {
            Ok(()) => {
                if waited > 0 {
                    log!("Add3D Vulkan {what} finished after more than {waited} s");
                }
                return true;
            }
            Err(vk::Result::TIMEOUT) => {
                waited += WAIT_STEP_S;
                fail!("Add3D Vulkan {what} still running on the GPU after {waited} s; the view waits for it");
            }
            Err(e) => {
                fail!("Add3D Vulkan {what} wait failed: {e:?}");
                return false;
            }
        }
    }
}

/// The device-level objects for `handles`: the ones started early when they were made on that
/// device, else made now.
fn prepared(handles: drawnui::VulkanHandles) -> Option<Prepared> {
    let started = STARTED.lock().ok().and_then(|mut slot| slot.take()).and_then(|job| {
        // The early start runs on its own thread; a driver that never returns would block the
        // first frame for good. Wait with a deadline, say so, then make it on this thread.
        let at = std::time::Instant::now();
        let mut next = WAIT_STEP_S;
        while !job.is_finished() {
            let waited = at.elapsed().as_secs();
            if waited >= next {
                if next >= EARLY_START_LIMIT_S {
                    // The late thread's objects, if they ever arrive, are left alone (a few
                    // device objects, once): destroying them would race this thread's device use.
                    fail!("Add3D Vulkan early device start still running after {waited} s; preparing the device on the render thread instead");
                    return None;
                }
                fail!("Add3D Vulkan early device start still running after {waited} s");
                next += WAIT_STEP_S;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        job.join().ok().flatten()
    });
    match started {
        Some(p) if p.device_handle == handles.device => Some(p),
        _ => {
            // One line per device preparation on the calling thread: a start that hangs before it
            // hangs here, after it in the frame (the first-submit line follows the first frame).
            let at = std::time::Instant::now();
            let p = Prepared::new(handles);
            log!("Add3D Vulkan device prepared in {} ms ({})", at.elapsed().as_millis(), if p.is_some() { "ok" } else { "failed" });
            p
        }
    }
}

impl super::Upload for Context {
    type Picture = Option<Img>;
    type Surface = Option<Primitive>;
    type Morph = Img;
    /// The pixels the GPU copies from, and how many rows are in them.
    type Part = (Buffer, u32);

    fn picture(&mut self, (rgba, w, h): &(Vec<u8>, u32, u32), part: &mut Option<(Buffer, u32)>) -> Option<Option<Img>> {
        let (w, h) = ((*w).max(1), (*h).max(1));
        let line = w as usize * 4;
        if rgba.len() < line * h as usize {
            return Some(None);
        }
        let Some((staging, row)) = part.take().or_else(|| Some((self.buffer(vk::BufferUsageFlags::TRANSFER_SRC, (line * h as usize) as u64)?, 0))) else { return Some(None) };
        let rows = super::rows_a_piece(w).min(h - row);
        let (at, size) = (line * row as usize, line * rows as usize);
        // SAFETY: the mapping holds `h` rows; `rgba` was checked to.
        unsafe { std::ptr::copy_nonoverlapping(rgba[at..at + size].as_ptr(), staging.mapped.add(at), size) };
        if row + rows < h {
            *part = Some((staging, row + rows));
            return None;
        }
        let img = self.levels_from(&staging, w, h, 1, false, false);
        self.retire(Vec::new(), vec![staging]);
        Some(img)
    }

    fn surface(&mut self, p: &crate::scene::Primitive) -> Option<Primitive> {
        let vertex = vk::BufferUsageFlags::VERTEX_BUFFER;
        let n = p.positions.len();
        if n == 0 || p.indices.is_empty() {
            return None;
        }
        // Missing attributes get GL's defaults: no normal, texture point 0, no
        // joints, all weight on the first, no tangent.
        let or = |v: &[u8], default: Vec<u8>| if v.is_empty() { default } else { v.to_vec() };
        let normals = or(bytes(&p.normals), bytes(&vec![[0f32; 3]; n]).to_vec());
        let uvs = or(bytes(&p.uvs), bytes(&vec![[0f32; 2]; n]).to_vec());
        let joints = or(bytes(&p.joints), bytes(&vec![[0f32; 4]; n]).to_vec());
        let weights = or(bytes(&p.weights), bytes(&vec![[1f32, 0.0, 0.0, 0.0]; n]).to_vec());
        let tangents = or(bytes(&p.tangents), bytes(&vec![[0f32; 4]; n]).to_vec());
        let outline = super::outline_normals(p);
        let vertices = [
            self.buffer_with(vertex, bytes(&p.positions))?,
            self.buffer_with(vertex, &normals)?,
            self.buffer_with(vertex, &uvs)?,
            self.buffer_with(vertex, &joints)?,
            self.buffer_with(vertex, &weights)?,
            self.buffer_with(vertex, bytes(&outline))?,
            self.buffer_with(vertex, &tangents)?,
        ];
        // Vertex colors and map coordinates: white and 0 where only the other is in the file.
        let extra = if p.colors.is_empty() && p.map_uvs[0].is_empty() {
            None
        } else {
            let four = |v: &[[f32; 4]], default: [f32; 4]| if v.is_empty() { bytes(&vec![default; n]).to_vec() } else { bytes(v).to_vec() };
            Some([
                self.buffer_with(vertex, &four(&p.colors, [1.0; 4]))?,
                self.buffer_with(vertex, &four(&p.map_uvs[0], [0.0; 4]))?,
                self.buffer_with(vertex, &four(&p.map_uvs[1], [0.0; 4]))?,
            ])
        };
        Some(Primitive { vertices, extra, indices: self.buffer_with(vk::BufferUsageFlags::INDEX_BUFFER, bytes(&p.indices))?, count: p.indices.len() as u32, lods: Default::default() })
    }

    fn morph(&mut self, deltas: &Vec<[f32; 4]>) -> Option<Img> {
        let width = deltas.len().clamp(1, 2048);
        let mut rows = deltas.clone();
        rows.resize(width * deltas.len().div_ceil(width).max(1), [0.0; 4]);
        self.upload_floats(&rows, width as u32)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: nothing of this context is used after it goes; the device finishes first.
        unsafe {
            let device = self.prep.dev.device.clone();
            let _ = device.device_wait_idle();
            // What is still under way goes as if its owner had.
            self.models_coming.values_mut().for_each(|c| c.scene = Weak::new());
            self.images_coming.values_mut().for_each(|c| c.0 = Weak::new());
            self.forget_gone();
            for (_, world) in std::mem::take(&mut self.worlds) { world.free(self); }
            let retired: Vec<_> = self.retired.borrow_mut().drain(..).collect();
            for (_, images, frames, buffers) in &retired {
                for f in frames {
                    device.destroy_framebuffer(*f, None);
                }
                for i in images {
                    self.free_image(i);
                }
                for b in buffers {
                    self.free_buffer(b);
                }
            }
            let models: Vec<_> = self.models.drain().map(|(_, (_, model))| model).collect();
            for model in models {
                for p in model.meshes.iter().flatten().flatten() {
                    for b in p.vertices.iter().chain(p.extra.iter().flatten()) {
                        self.free_buffer(b);
                    }
                    self.free_buffer(&p.indices);
                    if let Some(Some((b, _))) = p.lods.get() {
                        self.free_buffer(b);
                    }
                }
                for t in model.textures.iter().flatten().chain(model.morphs.values()) {
                    self.free_image(t);
                }
            }
            let images: Vec<_> = self.images.drain().map(|(_, (_, t))| t).chain(self.color_textures.drain().map(|(_, t)| t)).chain(self.envs.drain().flat_map(|(_, (a, b))| [a, b])).collect();
            for t in images {
                self.free_image(&t);
            }
            self.free_image(&self.blank);
            self.free_image(&self.blank_depth);
            for s in &self.slots {
                device.destroy_fence(s.fence, None);
                if let Some((pool, _)) = &s.times {
                    device.destroy_query_pool(*pool, None);
                }
                self.free_buffer(&s.uniforms);
                for pool in &s.pools {
                    device.destroy_descriptor_pool(*pool, None);
                }
            }
            for pool in &self.uniform_pools {
                device.destroy_descriptor_pool(*pool, None);
            }
            device.destroy_command_pool(self.pool, None);
            // ponytail: a program still building when its context goes is left to its thread.
            for p in self.programs.values().flatten().chain(self.variants.values().flatten()).chain([&self.plain, &self.blob]).chain(self.ground.iter().flatten()).chain(self.post.iter().chain(&self.motion).flatten().flatten()).chain(self.ao.iter().flatten().flatten()).chain(self.shafts.iter().flatten()).chain(self.dof.iter().flatten()).chain(self.post_custom.values().flatten()) {
                p.free(&device);
            }
            let dev = &self.prep.dev;
            for pass in dev.passes.into_iter().chain(dev.hdr_passes).chain(dev.motion_passes).chain(dev.both_passes).chain(dev.post_passes).chain([dev.shadow_pass, dev.keep_depth_pass, dev.keep_depth_hdr_pass, dev.pick_pass]).chain(dev.glass_passes.iter().flat_map(|g| g.1)) {
                if pass != vk::RenderPass::null() {
                    device.destroy_render_pass(pass, None);
                }
            }
            for s in [self.prep.sampler, self.prep.env_sampler, self.prep.child_sampler, self.prep.shadow_sampler, self.prep.behind_sampler] {
                device.destroy_sampler(s, None);
            }
            device.destroy_pipeline_cache(self.prep.dev.cache, None);
            device.destroy_descriptor_set_layout(self.prep.dev.uniforms_layout, None);
        }
    }
}

/// The program of these slots compiled ahead of the frame that first draws it (`super::prepare_slots`).
pub(in super::super) fn prepare_slots(gpu: &Gpu, slots: &Slots) {
    let epoch = gpu.epoch();
    CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Context::made(gpu, epoch);
        }
        if let Some(context) = slot.as_mut() {
            context.poll();
            context.request(slots);
        }
    });
}

/// Bloom's programs and pipelines built ahead of the frame that first draws it (`super::prepare_bloom`).
pub(in super::super) fn prepare_bloom(gpu: &Gpu) {
    let epoch = gpu.epoch();
    CONTEXT.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Context::made(gpu, epoch);
        }
        if let Some(context) = slot.as_mut() {
            context.prepare_bloom();
        }
    });
}

/// Whether this thread draws 3D with Vulkan (a context exists).
pub(in super::super) fn active() -> bool {
    CONTEXT.with_borrow(|c| c.is_some())
}

/// The program of these slots (`super::slots_state`).
pub(in super::super) fn slots_state(slots: &Slots) -> Option<Result<(), String>> {
    CONTEXT.with_borrow(|c| match c {
        None => Some(Ok(())),
        Some(_) if slots.is_empty() => Some(Ok(())),
        Some(c) => c.programs.get(slots).map(|p| p.as_ref().map(|_| ()).map_err(Clone::clone)),
    })
}

/// See `super::waiting`.
pub(in super::super) fn waiting() -> bool {
    WAITING.get()
}

/// A program's vertex, fragment and draw blocks, zeroed.
fn blocks_of(p: &Program) -> [Vec<u8>; 3] {
    [VS_BLOCK, FS_BLOCK, DRAW].map(|k| vec![0u8; p.blocks[k].size as usize])
}

/// Writes a GL uniform into a program's blocks (each one that declares it).
fn put(p: &Program, b: &mut [Vec<u8>; 3], name: &str, values: &[f32]) {
    for (k, out) in [VS_BLOCK, FS_BLOCK, DRAW].into_iter().zip(b.iter_mut()) {
        if let Some(m) = p.blocks[k].get(name) {
            vk_glsl::write(out, m, values);
        }
    }
}

/// A draw's dynamic offsets: its blocks appended to the staging bytes, the joints at `joints` (a
/// program without a draw block binds offset 0 there, never read).
fn push_blocks(staging: &mut Vec<u8>, b: &[Vec<u8>; 3], joints: u32, align_to: u64) -> [u32; 4] {
    let draw = if b[2].is_empty() { 0 } else { push(staging, &b[2], align_to) };
    [push(staging, &b[0], align_to), push(staging, &b[1], align_to), joints, draw]
}

/// Appends `data` to the staging bytes at the next offset a uniform buffer may be bound at.
fn push(staging: &mut Vec<u8>, data: &[u8], align_to: u64) -> u32 {
    let at = align(staging.len() as u64, align_to) as usize;
    staging.resize(at, 0);
    staging.extend_from_slice(data);
    at as u32
}

/// What surfaces drawn in one instanced call share (GL's `BatchKey`; the pass, the cull and the
/// textures follow from these).
#[derive(Hash, PartialEq, Eq)]
struct InstanceKey {
    program: usize,
    model: usize,
    mesh: usize,
    prim: usize,
    cut: u32,
    rough: u32,
    coat: [u32; 2],
    aniso: [u32; 2],
    image: usize,
    color: [u32; 4],
    mouse: [u32; 4],
    /// The field space's turn (its place goes per object).
    field: [u32; 12],
    /// Its level of detail's first index.
    lod: u32,
}

/// One pass of a draw: into the frame (`map` = None) or into the shadow map of caster `map`.
struct Render {
    view_proj: Mat4,
    /// The mirror floor's pass: `view_proj` mirrored across the floor, the triangles' winding flipped.
    mirror: bool,
    /// GL's `u_pick`: 0 the frame, 1 and 2 a pick's passes, 3 a shadow map.
    pick: i32,
    outline: bool,
    blend: bool,
    map: Option<usize>,
}

/// One surface drawn: its program, pipeline state, uniform offsets, textures and buffers.
#[derive(Clone)]
struct Draw<'a> {
    program: Rc<Program>,
    /// The shadow map it draws into (`None` = the frame or a pick).
    map: Option<usize>,
    /// The pick pass it draws in (1, 2), 0 = none.
    pick: i32,
    pass: Pass,
    blend: bool,
    cull: vk::CullModeFlags,
    /// Drawn in the mirror floor's pass (front face switched).
    mirrored: bool,
    offsets: [u32; 4],
    /// Its textures: `(view, layout, sampler)` per texture of the program, in its order.
    textures: std::ops::Range<usize>,
    mesh: Option<&'a Primitive>,
    /// The floor's corners: their offset in the slot's buffer.
    corners: u32,
    /// Its objects' rows (`INSTANCE_STRIDE` each): their offset in the slot's buffer and count.
    /// Without a mesh (floor, blobs, environment): 0 and how many corners its strip has.
    instances: (u32, u32),
    /// The indices it draws (its level of detail's): buffer, first index, count.
    indices: (vk::Buffer, u32, u32),
    /// A cut surface (its fragments can be discarded): no depth pre-pass.
    cut: bool,
    /// A depth pre-pass draw: the draw it repeats (its texture set).
    twin: Option<usize>,
}

/// One bloom pass: its program, what it draws into (a half-float level, or the control's image),
/// its uniforms' offsets and its textures.
struct PostDraw {
    /// What it is, for the GPU times.
    name: &'static str,
    program: Rc<Program>,
    level: bool,
    frame: vk::Framebuffer,
    size: ISize,
    offsets: [u32; 4],
    textures: std::ops::Range<usize>,
}

/// A texture set (set 1) of `program` in slot `index`, pointed at its `textures` in `images`.
fn texture_set_for(context: &mut Context, index: usize, program: &Program, textures: &std::ops::Range<usize>, images: &[vk::DescriptorImageInfo]) -> Option<vk::DescriptorSet> {
    let set = context.texture_set(index, program.set_layout)?;
    let writes: Vec<vk::WriteDescriptorSet> = program
        .textures
        .iter()
        .enumerate()
        .flat_map(|(i, x)| {
            let at = textures.start + 2 * i;
            [
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(x.binding).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(std::slice::from_ref(&images[at])),
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(x.binding + 1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(std::slice::from_ref(&images[at + 1])),
            ]
        })
        .collect();
    // SAFETY: a new set of the slot's pools, not in use.
    unsafe { context.device().update_descriptor_sets(&writes, &[]) };
    Some(set)
}

/// Records the frame into a free slot and submits it: the shadow maps to draw (`maps`), then the
/// control's frame, with bloom its passes (`post`), then with `picking` a pick's two passes, each
/// copied to the target's buffer; `staging` = the draws' uniforms, `bytes` = the room they need.
#[allow(clippy::too_many_arguments)]
/// The frame drawn so far (`scene`, single-sampled, left by the pass in `SHADER_READ_ONLY_OPTIMAL`)
/// into `behind` and its mipmaps, as GL's `copy_behind`; `scene` is left in `TRANSFER_SRC_OPTIMAL`
/// for the pass after the copy, `behind` ready to sample.
///
/// SAFETY: recording into `commands`; both images live until the frame's fence signals.
unsafe fn copy_behind(device: &ash::Device, commands: vk::CommandBuffer, scene: vk::Image, behind: vk::Image, levels: u32, size: ISize) {
    let range = |level: u32, count: u32| vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: level, level_count: count, base_array_layer: 0, layer_count: 1 };
    let barrier = |image, r, (from, src), (to, dst)| {
        vk::ImageMemoryBarrier::default()
            .image(image)
            .subresource_range(r)
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(src)
            .dst_access_mask(dst)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
    };
    let layer = |level| vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR, mip_level: level, base_array_layer: 0, layer_count: 1 };
    let extent = |level: u32| vk::Offset3D { x: (size.width >> level).max(1), y: (size.height >> level).max(1), z: 1 };
    let none = vk::AccessFlags::empty();
    let (read_only, src, dst) = (vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
    // SAFETY: as the function.
    unsafe {
        // The pass's color writes end before the copy reads them; the last frame's reads of `behind` before it is written.
        device.cmd_pipeline_barrier(
            commands,
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::FRAGMENT_SHADER,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[
                barrier(scene, range(0, 1), (read_only, vk::AccessFlags::COLOR_ATTACHMENT_WRITE), (src, vk::AccessFlags::TRANSFER_READ)),
                barrier(behind, range(0, levels), (vk::ImageLayout::UNDEFINED, none), (dst, vk::AccessFlags::TRANSFER_WRITE)),
            ],
        );
        let blit = |from: u32, to: u32, source: vk::Image| {
            let region = vk::ImageBlit::default().src_subresource(layer(from)).src_offsets([vk::Offset3D::default(), extent(from)]).dst_subresource(layer(to)).dst_offsets([vk::Offset3D::default(), extent(to)]);
            device.cmd_blit_image(commands, source, src, behind, dst, &[region], vk::Filter::LINEAR);
        };
        blit(0, 0, scene);
        for level in 1..levels {
            device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &[barrier(behind, range(level - 1, 1), (dst, vk::AccessFlags::TRANSFER_WRITE), (src, vk::AccessFlags::TRANSFER_READ))]);
            blit(level - 1, level, behind);
        }
        // Every level ready to sample; the pass after waits for the copy's read of `scene`.
        let mut done = vec![barrier(behind, range(levels - 1, 1), (dst, vk::AccessFlags::TRANSFER_WRITE), (read_only, vk::AccessFlags::SHADER_READ))];
        if levels > 1 {
            done.push(barrier(behind, range(0, levels - 1), (src, vk::AccessFlags::TRANSFER_READ), (read_only, vk::AccessFlags::SHADER_READ)));
        }
        let stages = vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS;
        device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TRANSFER, stages, vk::DependencyFlags::empty(), &[], &[], &done);
    }
}

fn record(context: &mut Context, t: &Target, draws: &[Draw], post: &[PostDraw], images: &[vk::DescriptorImageInfo], staging: &[u8], bytes: u64, maps: usize, samples: vk::SampleCountFlags, picking: bool, glass_from: Option<usize>) -> Option<()> {
    let index = context.slot(bytes)?;
    // SAFETY: the slot's buffer holds at least `bytes` >= `staging.len()`; the GPU finished with it.
    unsafe { std::ptr::copy_nonoverlapping(staging.as_ptr(), context.slots[index].uniforms.mapped, staging.len()) };
    // Each draw's textures (set 1); a draw with the same program and textures as the one before
    // keeps its set.
    let same = |a: &std::ops::Range<usize>, b: &std::ops::Range<usize>| {
        a.len() == b.len() && images[a.clone()].iter().zip(&images[b.clone()]).all(|(x, y)| x.image_view == y.image_view && x.sampler == y.sampler && x.image_layout == y.image_layout)
    };
    let mut sets: Vec<vk::DescriptorSet> = Vec::with_capacity(draws.len());
    for (k, d) in draws.iter().enumerate() {
        if d.program.textures.is_empty() || d.twin.is_some() {
            sets.push(vk::DescriptorSet::null());
            continue;
        }
        if k > 0 && draws[k - 1].twin.is_none() && Rc::ptr_eq(&draws[k - 1].program, &d.program) && same(&draws[k - 1].textures, &d.textures) {
            sets.push(sets[k - 1]);
            continue;
        }
        sets.push(texture_set_for(context, index, &d.program, &d.textures, images)?);
    }
    for (k, d) in draws.iter().enumerate() {
        if let Some(t) = d.twin {
            sets[k] = sets[t];
        }
    }
    let post_sets: Vec<vk::DescriptorSet> = post.iter().map(|d| texture_set_for(context, index, &d.program, &d.textures, images)).collect::<Option<_>>()?;
    let c = &*context;
    let device = c.device();
    let slot = &c.slots[index];
    let commands = slot.commands;
    let mut names: Vec<&'static str> = Vec::new();
    // SAFETY: recording into a finished, reset slot; every object used lives in the context or the
    // target until the slot's fence signals.
    unsafe {
        device.reset_command_buffer(commands, vk::CommandBufferResetFlags::empty()).ok()?;
        device.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).ok()?;
        // GPU times: a stamp before the first pass and after each one, named for what it ends.
        let times = slot.times.as_ref().map(|t| t.0);
        if let Some(pool) = times {
            device.cmd_reset_query_pool(commands, pool, 0, TIMES);
            device.cmd_write_timestamp(commands, vk::PipelineStageFlags::TOP_OF_PIPE, pool, 0);
        }
        let mut stamp = |name: &'static str| {
            if let Some(pool) = times
                && names.len() + 1 < TIMES as usize
            {
                names.push(name);
                device.cmd_write_timestamp(commands, vk::PipelineStageFlags::BOTTOM_OF_PIPE, pool, names.len() as u32);
            }
        };
        let draw_all = |map: Option<usize>, pick: i32, range: std::ops::Range<usize>| {
            let mut bound = vk::Pipeline::null();
            for (d, set) in draws[range.clone()].iter().zip(&sets[range]).filter(|(d, _)| d.map == map && d.pick == pick) {
                let Some(pipeline) = d.program.pipeline(&c.prep.dev, d.pass, d.blend, d.cull, d.mirrored) else { continue };
                if pipeline != bound {
                    device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, pipeline);
                    bound = pipeline;
                }
                device.cmd_bind_descriptor_sets(commands, vk::PipelineBindPoint::GRAPHICS, d.program.layout, 0, &[slot.set], &d.offsets);
                if *set != vk::DescriptorSet::null() {
                    device.cmd_bind_descriptor_sets(commands, vk::PipelineBindPoint::GRAPHICS, d.program.layout, 1, &[*set], &[]);
                }
                match d.mesh {
                    Some(p) => {
                        match (d.program.extra, &p.extra) {
                            (true, Some(extra)) => {
                                let buffers: Vec<vk::Buffer> = p.vertices.iter().chain(extra).map(|b| b.buffer).collect();
                                device.cmd_bind_vertex_buffers(commands, 0, &buffers, &[0u64; STREAMS + 3]);
                            }
                            _ => {
                                let buffers: Vec<vk::Buffer> = p.vertices.iter().map(|b| b.buffer).chain([slot.uniforms.buffer]).collect();
                                let mut offsets = [0u64; STREAMS + 1];
                                offsets[STREAMS] = d.instances.0 as u64;
                                device.cmd_bind_vertex_buffers(commands, 0, &buffers, &offsets);
                            }
                        }
                        let (indices, first, count) = d.indices;
                        device.cmd_bind_index_buffer(commands, indices, 0, vk::IndexType::UINT32);
                        device.cmd_draw_indexed(commands, count, d.instances.1, first, 0, 0);
                    }
                    None => {
                        device.cmd_bind_vertex_buffers(commands, 0, &[slot.uniforms.buffer], &[d.corners as u64]);
                        device.cmd_draw(commands, d.instances.1, 1, 0, 0);
                    }
                }
            }
        };
        let begin = |pass: vk::RenderPass, frame: vk::Framebuffer, size: ISize, clear: &[vk::ClearValue]| {
            let area = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: size.width as u32, height: size.height as u32 } };
            let info = vk::RenderPassBeginInfo::default().render_pass(pass).framebuffer(frame).render_area(area).clear_values(clear);
            device.cmd_begin_render_pass(commands, &info, vk::SubpassContents::INLINE);
            device.cmd_set_viewport(commands, 0, &[vk::Viewport { x: 0.0, y: 0.0, width: size.width as f32, height: size.height as f32, min_depth: 0.0, max_depth: 1.0 }]);
            device.cmd_set_scissor(commands, 0, &[area]);
        };
        let depth = vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 } };
        let color = vk::ClearValue { color: vk::ClearColorValue { float32: [0.0; 4] } };
        for (k, (_, frame)) in t.shadow_maps.iter().enumerate().take(maps) {
            begin(c.prep.dev.shadow_pass, *frame, ISize::new(t.shadow_size, t.shadow_size), &[depth]);
            draw_all(Some(k), 0, 0..draws.len());
            device.cmd_end_render_pass(commands);
        }
        if maps > 0 {
            stamp("shadows");
        }
        let msaa = samples != vk::SampleCountFlags::TYPE_1;
        // With bloom the scene goes into its half-float frame, the bloom passes into the image.
        let (main_pass, frame, velocity) = match &t.post {
            Some(p) => (p.pass, p.framebuffer, p.second.is_some()),
            None => (c.prep.dev.passes[pass_index(samples)], t.framebuffer, false),
        };
        let attachments = (2 + msaa as usize) * if velocity { 2 } else { 1 } - velocity as usize;
        let clear = &[color, depth, color, color, color][..attachments];
        let glass = glass_from.zip(t.behind.as_ref()).and_then(|(k, b)| c.prep.dev.glass_passes.iter().find(|g| g.0 == main_pass).map(|g| (k, b, g.1)));
        match glass {
            None => {
                begin(main_pass, frame, t.size, clear);
                draw_all(None, 0, 0..draws.len());
                device.cmd_end_render_pass(commands);
            }
            Some((k, (behind, levels), [before, after])) => {
                begin(before, frame, t.size, clear);
                draw_all(None, 0, 0..k);
                device.cmd_end_render_pass(commands);
                let scene = t.post.as_ref().map_or(t.color, |p| p.images[0].image);
                copy_behind(device, commands, scene, behind.image, *levels, t.size);
                begin(after, frame, t.size, clear);
                draw_all(None, 0, k..draws.len());
                device.cmd_end_render_pass(commands);
            }
        }
        stamp(if msaa { "scene + resolve" } else { "scene" });
        for (d, set) in post.iter().zip(&post_sets) {
            let Some(pipeline) = d.program.pipeline(&c.prep.dev, Pass::Post(d.level), false, vk::CullModeFlags::NONE, false) else { continue };
            begin(c.prep.dev.post_passes[if d.level { 0 } else { 1 }], d.frame, d.size, &[]);
            device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, pipeline);
            device.cmd_bind_descriptor_sets(commands, vk::PipelineBindPoint::GRAPHICS, d.program.layout, 0, &[slot.set], &d.offsets);
            if *set != vk::DescriptorSet::null() {
                device.cmd_bind_descriptor_sets(commands, vk::PipelineBindPoint::GRAPHICS, d.program.layout, 1, &[*set], &[]);
            }
            device.cmd_draw(commands, 3, 1, 0, 0);
            device.cmd_end_render_pass(commands);
            stamp(d.name);
        }
        if let (true, Some((pick_images, frame, buffer))) = (picking, &t.pick) {
            for pass in 1..=2 {
                begin(c.prep.dev.pick_pass, *frame, ISize::new(1, 1), &[color, depth]);
                draw_all(None, pass, 0..draws.len());
                device.cmd_end_render_pass(commands);
                let layers = vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR, mip_level: 0, base_array_layer: 0, layer_count: 1 };
                let region = vk::BufferImageCopy::default().buffer_offset((pass as u64 - 1) * 16).image_subresource(layers).image_extent(vk::Extent3D { width: 1, height: 1, depth: 1 });
                device.cmd_copy_image_to_buffer(commands, pick_images[0].image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, buffer.buffer, &[region]);
            }
            // The CPU reads the two pixels once the frame's work finished.
            let to_host = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(buffer.buffer)
                .size(vk::WHOLE_SIZE);
            device.cmd_pipeline_barrier(commands, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[], &[to_host], &[]);
        }
        device.end_command_buffer(commands).ok()?;
        let list = [commands];
        let submit = [vk::SubmitInfo::default().command_buffers(&list)];
        device.queue_submit(c.prep.queue, &submit, slot.fence).ok()?;
    }
    context.slots[index].busy = true;
    if let Some(t) = &mut context.slots[index].times {
        t.1 = names;
    }
    Some(())
}

/// Draws the objects into the control's image (after their shadow maps) and hands it to Skia.
pub(in super::super) fn draw(target: &mut Option<Target>, gpu: &mut Gpu, items: &[Item], style: &Style, view_proj: Mat4, size: ISize) -> Option<Image> {
    if size.width <= 0 || size.height <= 0 {
        return None;
    }
    let epoch = gpu.epoch();
    let serial = gpu.frame_serial();
    let completed = gpu.completed_serial();
    let family = gpu.vulkan_handles()?.queue_family;
    let color_image = CONTEXT.with_borrow_mut(|slot| -> Option<vk::Image> {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Context::made(gpu, epoch);
        }
        let context = slot.as_mut()?;
        context.serial = serial;
        context.free_retired(completed);
        context.poll();
        let shaders = &style.shaders;
        // Per material: its program's slots and cut, when not every surface takes the control's.
        let own = super::material_programs(items, shaders.slots);
        // Each program in the variants drawn (plain, skinned), reading the shadow maps drawn.
        let maps = style.shadows.as_ref().filter(|_| !super::debug_flag("noshadow")).map_or(0, |s| super::shadow_variant(s.casters.len().min(MAX_CASTERS) as u8, s.grid));
        let any_skins = items.iter().any(|i| !i.scene.skins.is_empty());
        let base_keys = [shaders.slots.variant(false, maps), shaders.slots.variant(true, maps)];
        let own_keys: Vec<[Slots; 2]> = own.iter().flat_map(|(keys, _)| keys).map(|(k, _)| [k.variant(false, maps), k.variant(true, maps)]).collect();
        for keys in std::iter::once(&base_keys).chain(&own_keys) {
            context.request(&keys[0]);
            if any_skins {
                context.request(&keys[1]);
            }
        }
        // What the whole frame needs, and each object, as far as it is on the GPU.
        let mut late = false;
        let mut missing = vec![false; items.len()];
        for (_, image) in shaders.images {
            late |= !context.image_texture(image);
        }
        for (item, missing) in items.iter().zip(&mut missing) {
            for image in item.materials.iter().filter_map(|m| m.image.as_ref()) {
                *missing |= !context.image_texture(image);
            }
        }
        // `iMaterialImage` on surfaces without a texture: a 1 x 1 of the color they draw.
        let reads_image = |s: &Slots| s.0.iter().flatten().any(|t| t.contains("iMaterialImage"));
        if reads_image(shaders.slots) || items.iter().any(|i| i.materials.iter().any(|m| reads_image(&m.shaders))) {
            for item in items {
                let colors = item.scene.materials.iter().enumerate().map(|(i, m)| item.materials.get(i).and_then(|c| c.color).unwrap_or(m.color));
                for color in colors.chain([[0.8, 0.8, 0.8, 1.0]]) {
                    let key = super::gl::srgb8(color);
                    if !context.color_textures.contains_key(&key)
                        && let Some(t) = context.texture(&(key.to_vec(), 1, 1))
                    {
                        context.color_textures.insert(key, t);
                    }
                }
            }
        }
        // The environment's panorama, uploaded the first time a control draws with it.
        if let Some(e) = &style.environment
            && !context.envs.contains_key(&e.data.id)
        {
            if !super::upload_left() {
                late = true;
            } else {
                if let Some(t) = context.env_textures(&e.data) {
                    context.envs.insert(e.data.id, t);
                }
                super::upload_done();
            }
        }
        let empty = Rc::new(Model { meshes: Vec::new(), textures: Vec::new(), morphs: HashMap::new() });
        let models: Vec<Rc<Model>> = items
            .iter()
            .zip(&mut missing)
            .map(|(item, missing)| {
                context.model(item.scene).unwrap_or_else(|| {
                    *missing = true;
                    empty.clone()
                })
            })
            .collect();
        // Surfaces with shapes, vertex colors or map coordinates: the variants they draw with
        // (asked for only here, for the bit combinations the drawn models have).
        let mut bits_used = [false; 4];
        for (item, model) in items.iter().zip(&models) {
            for (m, prims) in model.meshes.iter().enumerate() {
                for (pi, p) in prims.iter().enumerate() {
                    let Some(p) = p else { continue };
                    let morph = model.morphs.contains_key(&(m, pi)) && item.scene.nodes.iter().enumerate().any(|(i, n)| n.mesh == Some(m) && item.morphs.contains_key(&i));
                    bits_used[(morph as usize) | (p.extra.is_some() as usize) << 1] = true;
                }
            }
        }
        for bits in (1..4u8).filter(|b| bits_used[*b as usize]) {
            for keys in std::iter::once(&base_keys).chain(&own_keys) {
                context.request_variant(&keys[0], bits);
                if any_skins {
                    context.request_variant(&keys[1], bits);
                }
            }
        }
        // Objects whose model is on its way or whose programs are still being built are left out
        // until they are there.
        let building = |s: &Slots| !s.is_empty() && context.building.contains_key(s);
        let all_wait = building(&base_keys[0]);
        let skin_wait = building(&base_keys[1]);
        let waiting: Vec<bool> = items
            .iter()
            .enumerate()
            .map(|(n, item)| {
                let skins = !item.scene.skins.is_empty();
                missing[n]
                    || all_wait
                    || (skins && skin_wait)
                    || own.as_ref().is_some_and(|(_, starts)| own_keys[starts[n]..starts[n] + item.scene.materials.len()].iter().any(|k| building(&k[0]) || (skins && building(&k[1]))))
            })
            .collect();
        if super::keeps(style.shown, style.pick.is_some(), late, items, &waiting) {
            return None;
        }
        let env = style.environment.as_ref().and_then(|e| context.envs.get(&e.data.id).map(|t| (e, t.0.view, t.1.view)));
        let env_background = env.filter(|e| e.0.background).and_then(|_| context.env_background());
        // Bloom where this device draws half floats; said once where it cannot.
        // Motion blur draws a velocity image with the scene and blurs in the last passes, as bloom.
        // Ambient occlusion: the depth as a second target, shaded and blurred at half size.
        let post_on = style.bloom.is_some() || style.motion_blur.is_some() || style.ambient_occlusion.is_some() || style.light_shafts.is_some() || style.depth_of_field.is_some() || style.post_shader.is_some() || style.post_chain.is_some();
        let post_programs = post_on.then(|| context.post_programs()).flatten();
        if post_on && post_programs.is_none() && !NO_BLOOM.replace(true) {
            fail!("SkiaModel3D: this GPU cannot draw into half-float targets; bloom, motion blur and ambient occlusion are off");
        }
        let motion_programs = style.motion_blur.and_then(|_| context.motion_programs());
        let ao_programs = style.ambient_occlusion.and_then(|_| context.ao_programs());
        let shafts_program = style.light_shafts.and_then(|_| context.shafts_program());
        let dof_program = style.depth_of_field.and_then(|_| context.dof_program());
        // The app's post shader or chain: its last pass replaces the plain one, its other passes run
        // before it into the chain's levels. One that does not build drops the whole chain (GL's).
        let last_text = style.post_chain.map(|c| c.0.passes.last().expect("a chain has passes").source.as_str()).or(style.post_shader);
        let custom_last = last_text.filter(|_| post_programs.is_some()).and_then(|t| context.post_custom(t, false));
        let chain_programs = match (style.post_chain, &custom_last) {
            (Some(c), Some(_)) => c.0.outputs.iter().enumerate().map(|(i, _)| context.post_custom(&c.0.passes[i].source, true)).collect::<Option<Vec<_>>>(),
            _ => None,
        };
        let custom_last = custom_last.filter(|_| style.post_chain.is_none() || chain_programs.is_some());
        let custom_scales = custom_last.as_ref().map(|_| style.post_chain.map_or(&[][..], |c| c.0.scales.as_slice()));
        let asked = if super::debug_flag("msaa1") { (1, false) } else if super::debug_flag("msaa4") { (4, false) } else { style.samples };
        let glass = super::has_glass(items);
        context.target(target, size, asked, serial, post_programs.is_some(), motion_programs.is_some(), ao_programs.is_some(), shafts_program.is_some(), dof_program.is_some(), custom_scales, glass)?;
        let t = target.as_mut()?;
        // The copy of the frame behind glass, as GL's: the frame's format, mipmaps down to the 7
        // levels the shader reads.
        if glass && t.behind.is_none() {
            let levels = (u32::BITS - (t.size.width.max(t.size.height).max(1) as u32).leading_zeros()).min(7);
            let format = if t.post.is_some() { HDR_FORMAT } else { COLOR_FORMAT };
            let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED;
            t.behind = Some((context.image(format, t.size, levels, vk::SampleCountFlags::TYPE_1, usage, vk::ImageAspectFlags::COLOR)?, levels));
        }
        let behind_view = t.behind.as_ref().map(|b| b.0.view);
        t.serial = serial;
        let samples = t.samples;
        let hdr = t.post.is_some();
        let motion = t.post.as_ref().is_some_and(|p| p.motion.is_some());
        // What the surfaces write into the second target: the depth for ambient occlusion, light
        // shafts and depth of field.
        let second_out = super::second_out(motion, t.post.as_ref().is_some_and(|p| p.ao.is_some() || p.shafts.is_some() || p.dof.is_some() || custom_last.is_some()));
        let kind = hdr as u8 + (second_out != 0) as u8 + (second_out == 3) as u8;

        // A pick drawn earlier: answered once its frame's GPU work finished, never waited for.
        if t.pending.as_ref().is_some_and(|p| p.serial <= completed) {
            let p = t.pending.take().expect("checked");
            let outcome = match &t.pick {
                Some((_, _, buffer)) => {
                    let mut read = [[0f32; 4]; 2];
                    // SAFETY: 32 bytes of a coherent buffer the GPU finished writing.
                    unsafe { std::ptr::copy_nonoverlapping(buffer.mapped, read.as_mut_ptr().cast::<u8>(), 32) };
                    PickOutcome::Found(super::picked(&p.surfaces, read))
                }
                None => PickOutcome::Cpu,
            };
            super::PICKS.with_borrow_mut(|r| r.answered.push((p.request, outcome)));
        }
        // A pick asked now: drawn after the frame into one float pixel. Busy with an earlier one:
        // the control asks again next frame; no float pixel here: the CPU ray answers it.
        let pick = match style.pick {
            Some(_) if t.pending.is_some() => {
                super::PICKS.with_borrow_mut(|r| r.taken = Some(false));
                None
            }
            Some(request) if context.pick_target(t).is_none() => {
                super::PICKS.with_borrow_mut(|r| {
                    r.taken = Some(true);
                    r.answered.push((request, PickOutcome::Cpu));
                });
                None
            }
            other => other,
        };

        // Shapes still building: their surfaces draw at rest meanwhile, and a frame is asked for after.
        WAITING.set(waiting.contains(&true) || !context.variant_building.is_empty());
        let program_of = |s: &Slots| -> Option<Rc<Program>> {
            match s.is_empty() {
                true => Some(context.plain.clone()),
                false => context.programs.get(s).and_then(|p| p.as_ref().ok()).cloned(),
            }
        };

        // Shadows: per casting light a depth map, drawn again only when what it shows changed.
        let shadows: Option<&Shadows> = style.shadows.as_ref().filter(|s| !s.casters.is_empty() && !super::debug_flag("noshadow"));
        let casters = shadows.map_or(&[][..], |s| &s.casters[..]);
        let mut draw_maps = false;
        if let Some(s) = shadows {
            context.shadow_maps(t, casters.len().min(MAX_CASTERS), s.map)?;
            let moving = |s: &Slots| s.get(Slot::Movement).is_some() || s.get(Slot::Alpha).is_some();
            let still = !moving(shaders.slots) && items.iter().filter(|i| i.key != crate::PARTICLES).all(|i| i.materials.iter().all(|m| !moving(&m.shaders)));
            let key = still.then(|| super::shadow_key(casters, items, &waiting));
            draw_maps = key.is_none() || key != t.shadow_key;
            t.shadow_key = key;
        }
        let mut renders: Vec<Render> = Vec::new();
        if draw_maps {
            for (k, c) in casters.iter().enumerate().take(MAX_CASTERS) {
                renders.push(Render { view_proj: c.view_proj, mirror: false, pick: 3, outline: false, blend: false, map: Some(k) });
            }
        }
        // The mirror floor first: the scene mirrored across the floor, faded, over nothing (GL's).
        let mirror = style.mirror.as_ref().and_then(|m| m.view_proj(view_proj).map(|vp| (m, vp)));
        for (vp, is_mirror) in mirror.map(|m| (m.1, true)).into_iter().chain([(view_proj, false)]) {
            if style.outline > 0.0 {
                renders.push(Render { view_proj: vp, mirror: is_mirror, pick: 0, outline: true, blend: false, map: None });
            }
            renders.push(Render { view_proj: vp, mirror: is_mirror, pick: 0, outline: false, blend: false, map: None });
            renders.push(Render { view_proj: vp, mirror: is_mirror, pick: 0, outline: false, blend: true, map: None });
        }
        // The picked pixel made the whole 1 x 1 target (as on GL); opaque then blended, unblended.
        if let Some(request) = pick {
            let (w, h) = (size.width as f32, size.height as f32);
            let (nx, ny) = ((request.x + 0.5) / w * 2.0 - 1.0, 1.0 - (request.y + 0.5) / h * 2.0);
            let vp = Mat4::from_scale(Vec3::new(w, h, 1.0)) * Mat4::from_translation(Vec3::new(-nx, -ny, 0.0)) * view_proj;
            for pass in 1..=2 {
                for blend in [false, true] {
                    renders.push(Render { view_proj: vp, mirror: false, pick: pass, outline: false, blend, map: None });
                }
            }
        }

        // The uniforms of every surface, written into `staging`; the joints of each skinned node once.
        let align_to = context.prep.uniform_align;
        let mut staging = std::mem::take(&mut context.staging);
        staging.clear();
        // An unskinned draw reads no joints: one matrix stands for them (the buffer has room past it).
        let no_joints = push(&mut staging, bytes(&Mat4::IDENTITY.to_cols_array()), align_to);
        let mut joint_offsets: HashMap<(usize, usize), u32> = HashMap::new();
        for (o, item) in items.iter().enumerate() {
            for (i, node) in item.scene.nodes.iter().enumerate() {
                let Some(skin) = node.skin.and_then(|s| item.scene.skins.get(s)).filter(|_| node.mesh.is_some()) else { continue };
                // Only the skin's joints, written in place: glTF's joint indices stay below the skin's
                // count, so the rest of the bound range is never read.
                super::over_joints(item.scene, skin, MAX_JOINTS);
                let at = align(staging.len() as u64, align_to) as usize;
                staging.resize(at, 0);
                for j in 0..skin.joints.len().min(MAX_JOINTS) {
                    let m = match skin.inverse_bind.get(j) {
                        Some(ibm) => item.pose[skin.joints[j]] * *ibm,
                        None => Mat4::IDENTITY,
                    };
                    staging.extend_from_slice(bytes(&m.to_cols_array()));
                }
                joint_offsets.insert((o, i), at as u32);
            }
        }
        let light = Vec3::from(super::OWN_LIGHT).normalize().to_array();
        let eye = super::eye(view_proj).to_array();
        let lin = |c: drawnui::skia::Color| [c.r(), c.g(), c.b()].map(|v| (v as f32 / 255.0).powf(2.2));
        let (fog, fog_color, fog_range) = match style.fog {
            crate::Fog::None => (0, [0.0; 3], [0.0, 0.0]),
            crate::Fog::Linear { color, near, far } => (1, lin(color), [near, far]),
            crate::Fog::Exp2 { color, density } => (2, lin(color), [density, 0.0]),
        };
        let image_size = shaders.images.iter().find(|(n, _)| n == "iImage1").map_or(shaders.size, |(_, i)| [i.0.1 as f32, i.0.2 as f32]);
        let shadow_values = |p: &Program, b: &mut [Vec<u8>; 3], on: bool| {
            put(p, b, "u_shadow_count", &[if on { casters.len().min(MAX_CASTERS) as f32 } else { 0.0 }]);
            if let (true, Some(s)) = (on, shadows) {
                let vp: Vec<f32> = casters.iter().flat_map(|c| c.view_proj.to_cols_array()).collect();
                put(p, b, "u_shadow_vp", &vp);
                put(p, b, "u_shadow_light", &casters.iter().map(|c| c.light as f32).collect::<Vec<_>>());
                put(p, b, "u_shadow_bias", &casters.iter().map(|c| c.bias).collect::<Vec<_>>());
                put(p, b, "u_shadow_soft", &[s.soft]);
            }
        };
        // What a program reads for one pass (GL's `use_program`), made once per program and pass.
        let template = |p: &Program, r: &Render| -> [Vec<u8>; 3] {
            let mut b = blocks_of(p);
            let mut set = |name: &str, v: &[f32]| put(p, &mut b, name, v);
            set("u_pick", &[r.pick as f32]);
            set("u_outline_pass", &[r.outline as i32 as f32]);
            set("u_outline", &[if r.outline { style.outline } else { 0.0 }]);
            set("u_view_proj", &r.view_proj.to_cols_array());
            set("u_light", &light);
            set("u_eye", &if r.mirror { super::eye(r.view_proj).to_array() } else { eye });
            if let (true, Some(m)) = (r.mirror, mirror) {
                set("u_mirror", &m.0.plane);
                set("u_mirror_fade", &m.0.fade);
            }
            set("u_look", &[style.look as i32 as f32]);
            set("u_tone", &[(style.tone.0 == crate::ToneMapping::AcesFilmic) as i32 as f32]);
            set("u_hdr", &[hdr as i32 as f32]);
            set("u_exposure", &[style.tone.1]);
            set("u_fog", &[fog as f32]);
            set("u_fog_color", &fog_color);
            set("u_fog_range", &fog_range);
            set("u_viewport", &[size.width as f32, size.height as f32]);
            set("u_outline_color", &style.outline_color);
            set("u_env_on", &[env.is_some() as i32 as f32]);
            if let Some((e, _, _)) = env {
                set("u_env_sh", &e.sh());
                set("u_env_look", &e.look());
            }
            set("u_shader_size", &shaders.size);
            set("iTime", &[shaders.time]);
            set("iResolution", &shaders.size);
            set("iImageResolution", &image_size);
            set("iOffset", &[0.0, 0.0]);
            for (name, v) in shaders.uniforms.iter().filter(|(n, _)| !STANDARD.contains(&n.as_str())) {
                set(name, v);
            }
            shadow_values(p, &mut b, r.pick == 0);
            b
        };
        // Per program and pass: its blocks, and where its stage blocks went once a surface used them.
        let mut templates: HashMap<(usize, usize), ([Vec<u8>; 3], Option<[u32; 2]>)> = HashMap::new();
        // More lights than a surface reads: each surface takes the ones that light it most.
        let many = super::many_lights(shaders.lights);
        let mut picks = super::LightPicks::default();
        let mut images: Vec<vk::DescriptorImageInfo> = Vec::new();
        let mut draws: Vec<Draw> = Vec::new();
        // The surfaces a pick's first pass numbers (`u_pick_id` = place + 1).
        let mut surfaces: Vec<(u32, usize, usize)> = Vec::new();
        let blank = (context.blank.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let read_only_depth = vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL;
        let shadow_view = |k: usize| t.shadow_maps.get(k).filter(|_| k < casters.len()).map_or(context.blank_depth.view, |m| m.0.view);
        let view_of = |image: &Texture3D| context.images.get(&(Rc::as_ptr(&image.0) as usize)).map(|e| e.1.view);
        // A draw of one object reads this row (never used: `u_instanced` is off there).
        let one_row = push(&mut staging, &[0u8; INSTANCE_STRIDE as usize], 16);
        let instancing = !super::debug_flag("noinst");
        let lod_on = style.lod && !super::debug_flag("nolod");
        // As GL: surfaces outside a pass's frustum are not drawn, but for objects whose slots move
        // vertices (their bounds at rest do not hold) and snow or rain.
        let moving = |s: &Slots| s.get(Slot::Movement).is_some();
        let kept: Vec<bool> = items.iter().map(|i| super::debug_flag("nocull") || i.key == crate::PARTICLES || moving(shaders.slots) || i.materials.iter().any(|m| moving(&m.shaders))).collect();
        // Where the mirror floor's draws end: the environment goes under them.
        let mut mirror_end = 0;
        // The first draw of the main view's blended pass: the frame drawn so far is copied before it.
        let mut glass_from = None;
        for (r, render) in renders.iter().enumerate() {
            let planes = super::frustum(render.view_proj);
            // The camera of the frame before, mirrored in the mirror's pass.
            let camera_before = style.before.map(|b| mirror.filter(|_| render.mirror).map_or(b, |m| b * m.0.matrix));
            // Surfaces of several objects drawn in one call: per shared key its draw and rows.
            let mut groups: HashMap<InstanceKey, (usize, Vec<f32>)> = HashMap::new();
            let first = draws.len();
            if behind_view.is_some() && glass_from.is_none() && render.blend && !render.mirror && render.pick == 0 && render.map.is_none() {
                glass_from = Some(first);
            }
            for (n, (item, gpu_model)) in items.iter().zip(&models).enumerate() {
                // Snow and rain are never picked: a tap goes through them.
                if waiting[n] || (matches!(render.pick, 1 | 2) && item.key == crate::PARTICLES) || (render.pick == 3 && !item.casts) {
                    continue;
                }
                let scene = item.scene;
                for (i, node) in scene.nodes.iter().enumerate() {
                    let (Some(m), Some(primitives)) = (node.mesh, node.mesh.and_then(|m| gpu_model.meshes.get(m))) else { continue };
                    if (render.outline && !style.outlines(item.key, i)) || item.hidden.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                    let skin = node.skin.and_then(|s| scene.skins.get(s));
                    // A skinned mesh is placed by its joints only (glTF ignores its node's
                    // transform); the object's place is in the joints' world matrices.
                    let model = if skin.is_some() { Mat4::IDENTITY } else { item.pose[i] };
                    let joints = joint_offsets.get(&(n, i)).copied().unwrap_or(no_joints);
                    for (pi, (prim, gpu_p)) in scene.meshes[m].iter().zip(primitives).enumerate() {
                        let Some(gpu_p) = gpu_p else { continue };
                        let material = prim.material.and_then(|i| scene.materials.get(i));
                        let changed = prim.material.and_then(|i| item.materials.get(i));
                        let (keys, cut) = match (&own, prim.material) {
                            (Some((keys, starts)), Some(i)) => keys.get(starts[n] + i).map_or((&base_keys, 0.0), |(_, c)| (&own_keys[starts[n] + i], *c)),
                            _ => (&base_keys, 0.0),
                        };
                        let key = &keys[(skin.is_some() && !prim.joints.is_empty()) as usize];
                        // A cutting program that did not compile: the surface draws uncut.
                        let Some(program) = program_of(key).or_else(|| program_of(&key.cut(false))) else { continue };
                        // Shapes (morph targets): their deltas and weights; with vertex colors or map
                        // coordinates, the variant once built.
                        let shapes = item.morphs.get(&i).zip(gpu_model.morphs.get(&(m, pi)));
                        let bits = (shapes.is_some() as u8) * VARIANT_MORPH | (gpu_p.extra.is_some() as u8) * VARIANT_EXTRA;
                        let variant = (bits != 0).then(|| context.variants.get(&(key.clone(), bits)).and_then(|p| p.as_ref().ok()).cloned()).flatten();
                        let morph = shapes.filter(|_| variant.is_some()).map(|(w, img)| (w, img.view));
                        let program = variant.unwrap_or(program);
                        let blend = material.is_some_and(|m| m.blend) || program.blend || changed.is_some_and(|c| c.transmission.is_some_and(|t| t[0] > 0.0));
                        if changed.is_some_and(|c| c.hidden) || blend != render.blend {
                            continue;
                        }
                        if !kept[n] && !super::may_show(&planes, item, i, m, pi, render.pick == 3) {
                            continue;
                        }
                        let cull = match (render.outline, material.is_some_and(|m| m.double_sided)) {
                            (true, _) => vk::CullModeFlags::FRONT,
                            (false, true) => vk::CullModeFlags::NONE,
                            (false, false) => vk::CullModeFlags::BACK,
                        };
                        let color = changed.and_then(|c| c.color).unwrap_or(material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.color));
                        // As GL: unskinned surfaces sharing all but place and color, in the frame or a
                        // shadow map (a pick numbers each surface; many lights pick per surface).
                        let instanced = instancing && skin.is_none() && bits == 0 && !many && matches!(render.pick, 0 | 3);
                        // Its level of detail: the same indices for every object it is drawn with.
                        let level = super::lod_level(lod_on, item, i, m, pi, (view_proj, size), render.map.map_or(0.0, |k| casters[k].bias));
                        let levels = scene.lods.of(m, pi);
                        let lod_buffer = (level > 0).then(|| {
                            gpu_p.lods.get_or_init(|| {
                                let all: Vec<u32> = levels.iter().flat_map(|l| l.indices.iter().copied()).collect();
                                let mut first = 0;
                                let ranges = levels
                                    .iter()
                                    .map(|l| {
                                        let count = l.indices.len() as u32;
                                        first += count;
                                        (first - count, count)
                                    })
                                    .collect();
                                context.buffer_with(vk::BufferUsageFlags::INDEX_BUFFER, bytes(&all)).map(|b| (b, ranges))
                            })
                        });
                        let indices = match lod_buffer.and_then(Option::as_ref) {
                            Some((b, ranges)) => (b.buffer, ranges[level as usize - 1].0, ranges[level as usize - 1].1),
                            None => (gpu_p.indices.buffer, 0, gpu_p.count),
                        };
                        let group = instanced.then(|| InstanceKey {
                            program: Rc::as_ptr(&program) as usize,
                            model: Rc::as_ptr(gpu_model) as usize,
                            mesh: m,
                            prim: pi,
                            cut: cut.to_bits(),
                            rough: changed.and_then(|c| c.roughness).map_or(u32::MAX, f32::to_bits),
                            coat: changed.and_then(|c| c.clearcoat).map_or([u32::MAX; 2], |c| c.map(f32::to_bits)),
                            aniso: changed.and_then(|c| c.anisotropy).map_or([u32::MAX; 2], |c| c.map(f32::to_bits)),
                            image: changed.and_then(|c| c.image.as_ref()).map_or(0, |image| Rc::as_ptr(&image.0) as usize),
                            // A slot's `iMaterialImage` is made from the color: there it is shared too.
                            color: if key.is_empty() { [0; 4] } else { color.map(f32::to_bits) },
                            mouse: item.mouse.map(f32::to_bits),
                            field: std::array::from_fn(|k| item.field.to_cols_array()[k].to_bits()),
                            lod: indices.1,
                        });
                        let row = |data: &mut Vec<f32>| {
                            for k in 0..3 {
                                data.extend_from_slice(&model.row(k).to_array());
                            }
                            data.extend_from_slice(&color);
                            data.extend_from_slice(&item.field.w_axis.to_array());
                            let before = match (motion && render.pick == 0 && render.map.is_none(), item.before.and_then(|b| b.get(i))) {
                                (false, _) => Mat4::IDENTITY,
                                (true, Some(was)) => camera_before.unwrap_or(render.view_proj) * *was,
                                (true, None) => render.view_proj * model,
                            };
                            data.extend_from_slice(&before.to_cols_array());
                        };
                        if let Some((_, data)) = group.as_ref().and_then(|g| groups.get_mut(g)) {
                            row(data);
                            continue;
                        }
                        let key = (Rc::as_ptr(&program) as usize, r);
                        let (t, pushed) = templates.entry(key).or_insert_with(|| (template(&program, render), None));
                        // The surface's draw block; its own stage blocks only when it changes them (picked lights).
                        let mut draw = t[2].clone();
                        let mut own: Option<[Vec<u8>; 2]> = None;
                        let mut set = |name: &str, v: &[f32]| {
                            if let Some(m) = program.blocks[DRAW].get(name) {
                                vk_glsl::write(&mut draw, m, v);
                            }
                            for k in [VS_BLOCK, FS_BLOCK] {
                                if let Some(m) = program.blocks[k].get(name) {
                                    vk_glsl::write(&mut own.get_or_insert_with(|| [t[0].clone(), t[1].clone()])[k], m, v);
                                }
                            }
                        };
                        set("u_instanced", &[instanced as i32 as f32]);
                        if let Some((weights, _)) = &morph {
                            set("u_morph_count", &[weights.len().min(8) as f32]);
                            set("u_morph_weights", &crate::morph::eight(weights));
                        }
                        let texture = match changed.and_then(|c| c.image.as_ref()) {
                            Some(image) => view_of(image),
                            None => material.and_then(|m| m.texture).and_then(|t| gpu_model.textures.get(t)).and_then(Option::as_ref).map(|t| t.view),
                        };
                        let maps = material.map_or_else(Default::default, |m| m.maps);
                        let map_view = |image: Option<usize>| image.and_then(|i| gpu_model.textures.get(i)).and_then(Option::as_ref).map(|t| t.view);
                        let map_views = [map_view(maps.normal.map(|n| n.0)), map_view(maps.metal_rough), map_view(maps.emissive_map), map_view(maps.occlusion.map(|o| o.0))];
                        let on = if render.pick == 0 { map_views.iter().enumerate().fold((maps.unlit as i32) << 4, |bits, (k, v)| bits | ((v.is_some() as i32) << k)) } else { 0 };
                        set("u_model", &model.to_cols_array());
                        set("u_color", &color);
                        set("u_rough", &[changed.and_then(|c| c.roughness).unwrap_or(material.map_or(1.0, |m| m.roughness))]);
                        set("u_cut", &[cut]);
                        // Bit 32: the maps read their own texture points (`DUI_UV`).
                        let own_points = program.extra && !prim.map_uvs[0].is_empty() && render.pick == 0;
                        set("u_maps", &[(on | (own_points as i32) << 5) as f32]);
                        set("u_normal_scale", &[maps.normal.map_or(1.0, |n| n.1)]);
                        set("u_metal", &[maps.metallic]);
                        let mut trans = changed.and_then(|c| c.transmission).unwrap_or(maps.transmission);
                        // As GL: the mirror floor's pass, picks and shadow maps draw glass as clear as its alpha says.
                        if glass_from.is_none() || render.mirror || render.pick != 0 || render.map.is_some() || !render.blend {
                            trans[0] = 0.0;
                        }
                        set("u_transmission", &trans);
                        set("u_transmit_vp", &render.view_proj.to_cols_array());
                        set("u_clearcoat", &changed.and_then(|c| c.clearcoat).unwrap_or(maps.clearcoat));
                        let aniso = changed.and_then(|c| c.anisotropy).unwrap_or(maps.anisotropy);
                        set("u_anisotropy", &[aniso[0], aniso[1].cos(), aniso[1].sin()]);
                        set("u_emissive", &maps.emissive);
                        set("u_occlusion_strength", &[maps.occlusion.map_or(1.0, |o| o.1)]);
                        set("u_textured", &[texture.is_some() as i32 as f32]);
                        set("iMouse", &item.mouse);
                        set("u_field", &item.field.to_cols_array());
                        set("u_field_one", &item.field.to_cols_array());
                        set("iMaterialIndex", &[prim.material.map_or(-1.0, |m| m as f32)]);
                        let material_image_size = match changed.and_then(|c| c.image.as_ref()) {
                            Some(image) => (image.0.1, image.0.2),
                            None => material.and_then(|m| m.texture).and_then(|t| scene.images.get(t)).map_or((1, 1), |i| (i.1, i.2)),
                        };
                        set("iMaterialImageResolution", &[material_image_size.0 as f32, material_image_size.1 as f32]);
                        if many && render.pick == 0 && render.map.is_none() {
                            let values = picks.surface(shaders.lights, casters, item, item.pose[i], scene.sphere(m, pi));
                            for (name, v) in &values.uniforms {
                                set(name, v);
                            }
                            if !values.shadow_light.is_empty() {
                                set("u_shadow_light", &values.shadow_light.iter().map(|&l| l as f32).collect::<Vec<_>>());
                            }
                        }
                        if second_out != 0 && render.pick == 0 && render.map.is_none() {
                            if motion {
                                // Where the node was the frame before: its camera, its matrix then (a
                                // new object: where it is now, no blur).
                                let was = if skin.is_some() { Some(Mat4::IDENTITY) } else { item.before.and_then(|b| b.get(i)).copied() };
                                let before = match was {
                                    Some(m) => camera_before.unwrap_or(render.view_proj) * m,
                                    None => render.view_proj * model,
                                };
                                set("u_before", &before.to_cols_array());
                            }
                            // A blended surface leaves what is under it.
                            set("u_velocity", &[if render.blend { 0.0 } else { second_out as f32 }]);
                        }
                        if render.pick == 1 {
                            surfaces.push((item.key, i, pi));
                            set("u_pick_id", &[surfaces.len() as f32]);
                        }
                        let [vs_at, fs_at] = match own {
                            Some([vs, fs]) => [push(&mut staging, &vs, align_to), push(&mut staging, &fs, align_to)],
                            None => *pushed.get_or_insert_with(|| [push(&mut staging, &t[0], align_to), push(&mut staging, &t[1], align_to)]),
                        };
                        let offsets = [vs_at, fs_at, joints, if draw.is_empty() { 0 } else { push(&mut staging, &draw, align_to) }];
                        // The textures the program declares, from what this surface has.
                        let start = images.len();
                        for x in &program.textures {
                            let (view, layout, sampler) = match x.name.as_str() {
                                "u_texture" => (texture.unwrap_or(blank.0), blank.1, context.prep.sampler),
                                "u_env" => (env.map_or(blank.0, |e| e.1), blank.1, context.prep.env_sampler),
                                // The bands are read clamped inside each band by the shader.
                                "u_env_rough" => (env.map_or(blank.0, |e| e.2), blank.1, context.prep.env_sampler),
                                "u_normal_map" => (map_views[0].unwrap_or(blank.0), blank.1, context.prep.sampler),
                                "u_mr_map" => (map_views[1].unwrap_or(blank.0), blank.1, context.prep.sampler),
                                "u_emissive_map" => (map_views[2].unwrap_or(blank.0), blank.1, context.prep.sampler),
                                "u_occlusion_map" => (map_views[3].unwrap_or(blank.0), blank.1, context.prep.sampler),
                                "u_morph_data" => (morph.as_ref().map_or(blank.0, |m| m.1), blank.1, context.prep.sampler),
                                "u_transmit_map" => (behind_view.filter(|_| trans[0] > 0.0).unwrap_or(blank.0), blank.1, context.prep.behind_sampler),
                                "u_shadow0" => (if render.map.is_none() && render.pick == 0 { shadow_view(0) } else { context.blank_depth.view }, read_only_depth, context.prep.shadow_sampler),
                                "u_shadow1" => (if render.map.is_none() && render.pick == 0 { shadow_view(1) } else { context.blank_depth.view }, read_only_depth, context.prep.shadow_sampler),
                                "iMaterialImage" => {
                                    let own = texture.or_else(|| context.color_textures.get(&super::gl::srgb8(color)).map(|t| t.view));
                                    (own.unwrap_or(blank.0), blank.1, context.prep.child_sampler)
                                }
                                name => {
                                    let child = shaders.images.iter().find(|(n, _)| n == name).and_then(|(_, i)| view_of(i));
                                    (child.unwrap_or(blank.0), blank.1, context.prep.child_sampler)
                                }
                            };
                            images.push(vk::DescriptorImageInfo::default().image_view(view).image_layout(layout));
                            images.push(vk::DescriptorImageInfo::default().sampler(sampler));
                        }
                        let (pass, pick) = match (render.map, render.pick) {
                            (Some(_), _) => (Pass::Shadow, 0),
                            (None, 0) => (Pass::Main(samples.as_raw(), kind), 0),
                            (None, p) => (Pass::Pick, p),
                        };
                        let blend = blend && pick == 0;
                        if let Some(g) = group {
                            let mut data = Vec::new();
                            row(&mut data);
                            groups.insert(g, (draws.len(), data));
                        }
                        draws.push(Draw { program, map: render.map, pick, pass, blend, cull, mirrored: render.mirror, offsets, textures: start..images.len(), mesh: Some(gpu_p), corners: 0, instances: (one_row, 1), indices, cut: cut > 0.0, twin: None });
                    }
                }
            }
            for (d, data) in groups.into_values() {
                draws[d].instances = (push(&mut staging, bytes(&data), 16), (data.len() / 36) as u32);
            }
            // The depth pre-pass: the frame's opaque surfaces again, before them, depth only (the
            // same uniforms and rows).
            if prepass() && !render.mirror && !render.outline && !render.blend && render.pick == 0 && render.map.is_none() {
                let depth: Vec<Draw> = draws[first..]
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| matches!(d.pass, Pass::Main(..)) && !d.cut)
                    .map(|(k, d)| Draw { pass: if let Pass::Main(s, f) = d.pass { Pass::Depth(s, f) } else { d.pass }, twin: Some(first + k), ..d.clone() })
                    .collect();
                let n = depth.len();
                draws.splice(first..first, depth.into_iter().map(|d| Draw { twin: d.twin.map(|t| t + n), ..d }));
            }
            if render.mirror {
                mirror_end = draws.len();
            }
        }
        // The floor showing the shadows, over what is drawn, under nothing that stands on it.
        // The floor's program for this filter, made the first time one asks for it.
        let ground = shadows.filter(|s| s.ground > 0.0).and_then(|s| {
            let slot = &mut context.ground[s.grid as usize - 1];
            if slot.is_none() {
                *slot = Program::build(&context.prep.dev, super::gl::GROUND_VS, &super::gl::ground_fs(s.grid), false, true).map(Rc::new).map_err(|e| fail!("SkiaModel3D shaders: {e}")).ok();
            }
            Some((s, slot.clone()?))
        });
        if let Some((s, g)) = ground {
            let mut b = blocks_of(&g);
            put(&g, &mut b, "u_view_proj", &view_proj.to_cols_array());
            put(&g, &mut b, "u_ground_to_world", &s.ground_to_world.to_cols_array());
            put(&g, &mut b, "u_ground", &[s.ground]);
            shadow_values(&g, &mut b, true);
            let offsets = push_blocks(&mut staging, &b, no_joints, align_to);
            // GL's fan 0 1 2 3 as a strip.
            let q = &s.ground_quad;
            let corners: Vec<f32> = [q[0], q[1], q[3], q[2]].iter().flat_map(|v| v.to_array()).collect();
            let corners = push(&mut staging, bytes(&corners), 16);
            let start = images.len();
            for x in &g.textures {
                let k = if x.name == "u_shadow1" { 1 } else { 0 };
                images.push(vk::DescriptorImageInfo::default().image_view(shadow_view(k)).image_layout(read_only_depth));
                images.push(vk::DescriptorImageInfo::default().sampler(context.prep.shadow_sampler));
            }
            draws.push(Draw { program: g, map: None, pick: 0, pass: Pass::Ground(samples.as_raw(), kind), blend: true, cull: vk::CullModeFlags::NONE, mirrored: false, offsets, textures: start..images.len(), mesh: None, corners, instances: (0, 4), indices: (vk::Buffer::null(), 0, 0), cut: false, twin: None });
        }
        // Blob shadows, as the floor: over what is drawn, under nothing that stands on them.
        if let Some(b) = style.blobs.as_ref().filter(|b| !b.strip.is_empty()) {
            let g = context.blob.clone();
            let mut v = blocks_of(&g);
            put(&g, &mut v, "u_view_proj", &view_proj.to_cols_array());
            put(&g, &mut v, "u_ground_to_world", &b.ground_to_world.to_cols_array());
            put(&g, &mut v, "u_blob_z", &[b.z]);
            let offsets = push_blocks(&mut staging, &v, no_joints, align_to);
            let corners = push(&mut staging, bytes(&b.strip), 16);
            let start = images.len();
            draws.push(Draw { program: g, map: None, pick: 0, pass: Pass::Ground(samples.as_raw(), kind), blend: true, cull: vk::CullModeFlags::NONE, mirrored: false, offsets, textures: start..start, mesh: None, corners, instances: (0, (b.strip.len() / 3) as u32), indices: (vk::Buffer::null(), 0, 0), cut: false, twin: None });
        }
        // The environment behind everything: first in the frame, no depth written.
        if let (Some(b), Some((e, view, _))) = (env_background, env) {
            let mut v = blocks_of(&b);
            put(&b, &mut v, "u_env_look", &e.look());
            put(&b, &mut v, "u_inverse", &view_proj.inverse().to_cols_array());
            put(&b, &mut v, "u_hdr", &[hdr as i32 as f32]);
            put(&b, &mut v, "u_tone", &[(style.tone.0 == crate::ToneMapping::AcesFilmic) as i32 as f32]);
            put(&b, &mut v, "u_exposure", &[style.tone.1]);
            let offsets = push_blocks(&mut staging, &v, no_joints, align_to);
            let corners: [f32; 12] = [-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, -1.0, 1.0, 0.0, 1.0, 1.0, 0.0];
            let corners = push(&mut staging, bytes(&corners), 16);
            let start = images.len();
            for _ in &b.textures {
                images.push(vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL));
                images.push(vk::DescriptorImageInfo::default().sampler(context.prep.env_sampler));
            }
            let pass = if mirror_end > 0 { Pass::Under(samples.as_raw(), kind) } else { Pass::Ground(samples.as_raw(), kind) };
            draws.insert(mirror_end, Draw { program: b, map: None, pick: 0, pass, blend: true, cull: vk::CullModeFlags::NONE, mirrored: false, offsets, textures: start..images.len(), mesh: None, corners, instances: (0, 4), indices: (vk::Buffer::null(), 0, 0), cut: false, twin: None });
            if let Some(k) = glass_from.as_mut() {
                *k += 1;
            }
        }
        // Bloom: the chain down from the scene, the glow back up, then the scene plus its glow into
        // the control's image (the GL path's `bloom_passes`).
        let mut post_draws: Vec<PostDraw> = Vec::new();
        if let (Some([down, up, last]), Some(p)) = (post_programs.as_ref(), t.post.as_ref()) {
            let linear = context.prep.child_sampler;
            let mut pass = |name: &'static str, program: &Rc<Program>, level: bool, frame: vk::Framebuffer, at: ISize, values: &[(&str, &[f32])], textures: &[(&str, vk::ImageView)]| {
                let mut b = blocks_of(program);
                for (name, v) in values {
                    put(program, &mut b, name, v);
                }
                let offsets = push_blocks(&mut staging, &b, no_joints, align_to);
                let start = images.len();
                for x in &program.textures {
                    let view = textures.iter().find(|(n, _)| x.name == *n).map_or(blank.0, |t| t.1);
                    images.push(vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL));
                    images.push(vk::DescriptorImageInfo::default().sampler(linear));
                }
                post_draws.push(PostDraw { name, program: program.clone(), level, frame, size: at, offsets, textures: start..images.len() });
            };
            // The scene the glow and the last pass read, as drawn; with motion blur, the blurred
            // scene (half size) and the tiles' moves the last pass picks by.
            let scene = p.scene;
            let mut blurred_views = None;
            if let (Some(blur), Some([tiles, near, gather]), Some([blurred, block_max, tile_max, near_max]), Some(velocity)) = (style.motion_blur, motion_programs.as_ref(), p.motion.as_ref(), p.second) {
                let shutter = blur.shutter.clamp(0.0, 2.0);
                let full = [size.width as f32, size.height as f32];
                let (tile, block) = (super::BLUR_TILE, super::BLUR_BLOCK);
                let max = [tile as f32];
                let px = |s: ISize| [s.width as f32, s.height as f32];
                let scale = [full[0] * shutter, full[1] * shutter];
                let (blocks_px, side) = (px(block_max.size), [(tile / block) as f32]);
                let values: [(&str, &[f32]); 5] = [("u_scale", &scale), ("u_size", &full), ("u_tile", &[block as f32]), ("u_step", &[2.0]), ("u_max", &max)];
                pass("blur blocks", tiles, true, block_max.frame, block_max.size, &values, &[("u_velocity", velocity)]);
                let values: [(&str, &[f32]); 5] = [("u_scale", &[1.0, 1.0]), ("u_size", &blocks_px), ("u_tile", &side), ("u_step", &[1.0]), ("u_max", &max)];
                pass("blur tiles", tiles, true, tile_max.frame, tile_max.size, &values, &[("u_velocity", block_max.img.view)]);
                pass("blur near", near, true, near_max.frame, near_max.size, &[], &[("u_tiles", tile_max.img.view)]);
                let samples = blur.samples.clamp(2, 32) as f32;
                let values: [(&str, &[f32]); 3] = [("u_shutter", &[shutter]), ("u_samples", &[samples]), ("u_size", &full)];
                if !super::debug_flag("nogather") {
                    pass("blur gather", gather, true, blurred.frame, blurred.size, &values, &[("u_scene", p.scene), ("u_velocity", velocity), ("u_near", near_max.img.view)]);
                }
                blurred_views = Some((blurred.img.view, near_max.img.view));
            }
            // Ambient occlusion from the depth in the second target (`.ba` after the velocity), then
            // blurred with the depth kept apart.
            let mut ao_view = None;
            if let (Some((a, radius)), Some([shade, blur]), Some([raw, blurred]), Some(second)) = (style.ambient_occlusion, ao_programs.as_ref(), p.ao.as_ref(), p.second) {
                let radius = radius.max(1e-6);
                let inverse = view_proj.inverse().to_cols_array();
                let values: [(&str, &[f32]); 4] = [("u_inverse", &inverse), ("u_radius", &[radius]), ("u_intensity", &[a.intensity.max(0.0)]), ("u_ba", &[p.motion.is_some() as i32 as f32])];
                pass("ao", shade, true, raw.frame, raw.size, &values, &[("u_depth", second)]);
                // Along the rows into `blurred`, then along its columns back into `raw`.
                let apart = [radius * 0.5];
                pass("ao blur", blur, true, blurred.frame, blurred.size, &[("u_apart", &apart), ("u_dir", &[1.0, 0.0])], &[("u_ao", raw.img.view)]);
                pass("ao blur", blur, true, raw.frame, raw.size, &[("u_apart", &apart), ("u_dir", &[0.0, 1.0])], &[("u_ao", blurred.img.view)]);
                ao_view = Some(raw.img.view);
            }
            // Light shafts: the sun's light along each ray toward it, then smoothed along the ray.
            let mut shafts_view = None;
            if let (Some(s), Some(program), Some([raw, smooth]), Some(second)) = (style.light_shafts.filter(|s| s.seen), shafts_program.as_ref(), p.shafts.as_ref(), p.second) {
                let aspect = [size.width as f32 / size.height.max(1) as f32];
                let common = |pass_index: f32| [("u_ba", vec![p.motion.is_some() as i32 as f32]), ("u_sun", s.sun.to_vec()), ("u_disc", vec![s.disc]), ("u_aspect", aspect.to_vec()), ("u_length", vec![s.length]), ("u_pass", vec![pass_index])];
                let values = common(0.0);
                let values: Vec<(&str, &[f32])> = values.iter().map(|(n, v)| (*n, &v[..])).collect();
                pass("shafts", program, true, raw.frame, raw.size, &values, &[("u_depth", second), ("u_src", second)]);
                let values = common(1.0);
                let values: Vec<(&str, &[f32])> = values.iter().map(|(n, v)| (*n, &v[..])).collect();
                pass("shafts smooth", program, true, smooth.frame, smooth.size, &values, &[("u_depth", second), ("u_src", raw.img.view)]);
                shafts_view = Some((smooth.img.view, s.color));
            }
            // Depth of field: the scene gathered over each pixel's blur circle, at half size (GL's).
            let dof_values = style.depth_of_field.map(|d| (view_proj.inverse().to_cols_array(), [d.focus_distance.max(0.0), d.focus_range.max(0.0), d.aperture.max(0.0), d.max_blur.max(0.0)]));
            let ba = [p.motion.is_some() as i32 as f32];
            let mut dof_view = None;
            if let (Some((inverse, values)), Some(program), Some(half), Some(second)) = (dof_values.as_ref(), dof_program.as_ref(), p.dof.as_ref(), p.second) {
                let v: [(&str, &[f32]); 3] = [("u_dof_ba", &ba), ("u_dof_inverse", inverse), ("u_dof", values)];
                pass("dof", program, true, half.frame, half.size, &v, &[("u_scene", scene), ("u_dof_depth", second)]);
                dof_view = Some(half.img.view);
            }
            // Without bloom: no chain, the last pass adds no glow.
            let n = if style.bloom.is_some() && !super::debug_flag("nochain") { p.down.len() } else { 0 };
            let bloom = style.bloom.unwrap_or(crate::Bloom { strength: 0.0, ..Default::default() });
            let radius = bloom.radius.clamp(0.0, 1.0);
            let factor = |i: usize| {
                let f = super::BLOOM_FACTORS[i];
                f + (1.2 - 2.0 * f) * radius
            };
            let texel = |s: ISize| [1.0 / s.width as f32, 1.0 / s.height as f32];
            if n >= 2 {
                for (i, l) in p.down.iter().enumerate() {
                    let (from, from_size) = if i == 0 { (scene, size) } else { (p.down[i - 1].img.view, p.down[i - 1].size) };
                    let threshold = if i == 0 { bloom.threshold.max(0.0) } else { -1.0 };
                    let values: [(&str, &[f32]); 2] = [("u_texel", &texel(from_size)), ("u_threshold", &[threshold])];
                    pass(if i == 0 { "bloom bright" } else { "bloom down" }, down, true, l.frame, l.size, &values, &[("u_src", from)]);
                }
                for i in (0..n - 1).rev() {
                    // The smallest level's own bright parts, or the glow gathered below this level.
                    let (from, gain) = if i == n - 2 { (&p.down[n - 1], factor(n - 1)) } else { (&p.up[i + 1], 1.0) };
                    let values: [(&str, &[f32]); 3] = [("u_texel", &texel(from.size)), ("u_small_gain", &[gain]), ("u_level_gain", &[factor(i)])];
                    pass("bloom up", up, true, p.up[i].frame, p.up[i].size, &values, &[("u_small", from.img.view), ("u_level", p.down[i].img.view)]);
                }
            }
            // A control too small for the chain shows the scene alone.
            let glow = p.up.first().filter(|_| n >= 2).map_or(scene, |l| l.img.view);
            let strength = if p.up.is_empty() || n < 2 { 0.0 } else { bloom.strength.max(0.0) };
            let tone = (style.tone.0 == crate::ToneMapping::AcesFilmic) as i32 as f32;
            let blur_on = blurred_views.is_some() as i32 as f32;
            // Smoothing asked but the scene drawn single sampled: FXAA in the last pass.
            let aa = (t.samples == vk::SampleCountFlags::TYPE_1 && style.samples.0 > 0 && !super::debug_flag("noaa")) as i32 as f32;
            let ao_on = match ao_view {
                Some(_) if super::debug_flag("aoshow") => 2.0,
                Some(_) => 1.0,
                None => 0.0,
            };
            let shafts_on = match shafts_view {
                Some(_) if super::debug_flag("shaftsshow") => 2.0,
                Some(_) => 1.0,
                None => 0.0,
            };
            let shafts_color = shafts_view.map_or([0.0; 3], |s| s.1);
            let dof_on = [dof_view.is_some() as i32 as f32];
            // Clip space to world: the depth of field's and the app's post shaders' (`dui_world`).
            let inverse = view_proj.inverse().to_cols_array();
            let dof_params = dof_values.map_or([0.0; 4], |d| d.1);
            let values: [(&str, &[f32]); 12] = [("u_strength", &[strength]), ("u_tone", &[tone]), ("u_exposure", &[style.tone.1]), ("u_blur", &[blur_on]), ("u_aa", &[aa]), ("u_ao_on", &[ao_on]), ("u_shafts_on", &[shafts_on]), ("u_shafts_color", &shafts_color), ("u_dof_on", &dof_on), ("u_dof_ba", &ba), ("u_dof_inverse", &inverse), ("u_dof", &dof_params)];
            let (blurred_view, near_view) = blurred_views.unwrap_or((scene, scene));
            // The app's post chain: intermediate passes in linear space, each reading the scene, the
            // depth, the pass before it and its routed input (GL's).
            let app_values = |at: ISize| -> Vec<(&str, Vec<f32>)> {
                // The first two are the last pass's own already.
                let mut v = vec![("u_dof_ba", ba.to_vec()), ("u_dof_inverse", inverse.to_vec()), ("iTime", vec![style.shaders.time]), ("iResolution", vec![at.width as f32, at.height as f32])];
                v.extend(style.shaders.uniforms.iter().filter(|(n, _)| !STANDARD.contains(&n.as_str())).map(|(n, x)| (n.as_str(), x.clone())));
                v
            };
            let depth = p.second.unwrap_or(scene);
            let (mut previous, mut input) = (scene, scene);
            if let (Some(c), Some(stages)) = (style.post_chain, chain_programs.as_ref()) {
                let plan = &c.0;
                for (i, &slot) in plan.outputs.iter().enumerate() {
                    let out = &p.extra[slot];
                    let tap = plan.inputs[i].map_or(scene, |j| p.extra[j].img.view);
                    let v = app_values(out.size);
                    let v: Vec<(&str, &[f32])> = v.iter().map(|(n, x)| (*n, &x[..])).collect();
                    pass("post stage", &stages[i], true, out.frame, out.size, &v, &[("u_scene", scene), ("u_dof_depth", depth), ("u_previous", previous), ("u_input", tap)]);
                    previous = out.img.view;
                }
                input = plan.inputs.last().copied().flatten().map_or(scene, |j| p.extra[j].img.view);
            }
            let depth_view = if dof_view.is_some() || custom_last.is_some() { depth } else { scene };
            let textures = [("u_scene", scene), ("u_bloom", glow), ("u_blurred", blurred_view), ("u_near", near_view), ("u_ao", ao_view.unwrap_or(scene)), ("u_shafts", shafts_view.map_or(scene, |s| s.0)), ("u_dofed", dof_view.unwrap_or(scene)), ("u_dof_depth", depth_view), ("u_previous", previous), ("u_input", input)];
            match &custom_last {
                Some(program) => {
                    let mut v: Vec<(&str, Vec<f32>)> = values.iter().map(|(n, x)| (*n, x.to_vec())).collect();
                    v.extend(app_values(size).into_iter().skip(2));
                    let v: Vec<(&str, &[f32])> = v.iter().map(|(n, x)| (*n, &x[..])).collect();
                    pass("last", program, false, t.framebuffer, size, &v, &textures);
                }
                None => pass("last", last, false, t.framebuffer, size, &values, &textures),
            }
        }
        // Room for the last block's whole bound range.
        let bytes_needed = staging.len() as u64 + BLOCK_RANGE.max(JOINT_BYTES);

        let maps = if draw_maps { t.shadow_maps.len().min(casters.len()) } else { 0 };
        let recorded = record(context, t, &draws, &post_draws, &images, &staging, bytes_needed, maps, samples, pick.is_some(), glass_from);
        context.staging = staging;
        recorded?;
        if let Some(request) = pick {
            t.pending = Some(Picking { request, surfaces, serial });
            super::PICKS.with_borrow_mut(|r| r.taken = Some(true));
        }
        Some(t.color)
    })?;
    import(gpu, color_image, family, size)
}

fn import(gpu:&mut Gpu,color_image:vk::Image,family:u32,size:ISize)->Option<Image>{
    // SAFETY: the image is the control's, of Skia's device, in SHADER_READ_ONLY_OPTIMAL after the
    // render pass submitted above on Skia's queue; it lives until the GPU finished this frame.
    let info = unsafe {
        let mut info = skia_vk::ImageInfo::new(
            color_image.as_raw() as skia_vk::Image,
            skia_vk::Alloc::default(),
            skia_vk::ImageTiling::OPTIMAL,
            skia_vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            skia_vk::Format::R8G8B8A8_UNORM,
            1,
            Some(family),
            None,
            None,
            None,
        );
        info.image_usage_flags = COLOR_USAGE.as_raw();
        info.sample_count = 1;
        info
    };
    // SAFETY: as above.
    unsafe { gpu.import_vulkan_image(&info, size, SurfaceOrigin::BottomLeft, ColorType::RGBA8888) }
}
