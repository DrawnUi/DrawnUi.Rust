//! World3D shares the Model/Scene Metal device, queue and target allocator.
//! Meshes, material maps and pipelines belong to one world and one GPU epoch.
//! Commands retain their inputs. Edits replace buffers instead of overwriting
//! storage a previous frame might still be reading.
use super::*;
use crate::render::vk_glsl::{self, MSL_BUFFERS, TranslatedMsl};
use crate::world::{
    Blend, Stats, Uniform, Vertex, World3D,
    gpu::{self, Key, ProgramId},
};
use drawnui::skia;
use objc2_metal::{MTLFunction, MTLVertexDescriptor, MTLVertexFormat, MTLVertexStepFunction};

type Result<T> = std::result::Result<T, String>;
type Encoder = ProtocolObject<dyn MTLRenderCommandEncoder>;
type Sampler = Retained<ProtocolObject<dyn MTLSamplerState>>;
type Function = Retained<ProtocolObject<dyn MTLFunction>>;
fn alloc<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| "Metal allocation failed".into())
}

fn layout() -> Retained<MTLVertexDescriptor> {
    let desc = MTLVertexDescriptor::new();
    // SAFETY: slots 0..13 are valid attributes. World vertices and instance
    // rows match the same two packed streams consumed by GL and Vulkan.
    unsafe {
        for (i, offset) in [0, 12, 24, 32, 48, 64, 80, 96, 0, 16, 32, 48, 64, 80]
            .into_iter()
            .enumerate()
        {
            let a = desc.attributes().objectAtIndexedSubscript(i);
            a.setBufferIndex(usize::from(i >= 8));
            a.setOffset(offset);
            a.setFormat(match i {
                0 | 1 => MTLVertexFormat::Float3,
                2 => MTLVertexFormat::Float2,
                _ => MTLVertexFormat::Float4,
            });
        }
        let v = desc.layouts().objectAtIndexedSubscript(0);
        v.setStride(size_of::<Vertex>());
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

struct Shader {
    code: TranslatedMsl,
    vs: Function,
    fs: Function,
    pipes: HashMap<(Mode, usize), Pipeline>,
}
impl Shader {
    fn new(d: &Device, key: Key) -> Result<Self> {
        let code =
            vk_glsl::translate_msl(&gpu::world_fragment(key.0), &gpu::world_fragment(key.1))?;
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
        let desc = MTLRenderPipelineDescriptor::new();
        desc.setVertexFunction(Some(&self.vs));
        desc.setFragmentFunction(Some(&self.fs));
        desc.setRasterSampleCount(samples);
        if mode != Mode::Post {
            desc.setVertexDescriptor(Some(&layout()));
            desc.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);
        }
        if mode != Mode::Shadow {
            // SAFETY: every color pass has attachment zero.
            let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
            color.setPixelFormat(MTLPixelFormat::RGBA8Unorm);
            use MTLBlendFactor as F;
            let factors = match mode {
                Mode::Alpha => Some((
                    F::One,
                    F::OneMinusSourceAlpha,
                    F::One,
                    F::OneMinusSourceAlpha,
                )),
                Mode::Additive => Some((F::One, F::One, F::One, F::One)),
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
        let pipe = d
            .newRenderPipelineStateWithDescriptor_error(&desc)
            .map_err(|e| e.localizedDescription().to_string())?;
        Ok(entry.or_insert(pipe))
    }
    fn uniforms(&self, device: &Device, enc: &Encoder, values: &[(&str, Uniform)]) -> Result<()> {
        for (block, slot) in self.code.blocks.iter().zip(MSL_BUFFERS) {
            if block.size == 0 {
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

pub(crate) struct Renderer {
    epoch: u32,
    shaders: HashMap<ProgramId, Shader>,
    meshes: Vec<(Buffer, Buffer)>,
    maps: Vec<Texture>,
    cube: Option<(u64, Texture)>,
    shadow: Option<Texture>,
    targets: [Option<Target>; 2],
    post: Option<Texture>,
    motion_epoch: u64,
    previous: Option<(Mat4, Vec3, f32)>,
    clamp: Sampler,
    compare: Sampler,
    depth: Vec<Retained<ProtocolObject<dyn MTLDepthStencilState>>>,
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
            shadow: None,
            targets: [None, None],
            post: None,
            motion_epoch: 0,
            previous: None,
            clamp,
            compare,
            depth,
        })
    }
    fn prepare(&mut self, c: &Context, w: &World3D, size: ISize, s: &mut Stats) -> Result<()> {
        let d = c.device();
        for (i, m) in w.meshes.iter().enumerate() {
            if i == self.meshes.len() || m.dirty.get().is_some() {
                let v = bytes(&m.vertices);
                let vb = alloc(buffer(d, if v.is_empty() { &[0; 4] } else { v }))?;
                s.uploads += v.len();
                if i == self.meshes.len() {
                    let ix = bytes(&m.indices);
                    self.meshes.push((
                        vb,
                        alloc(buffer(d, if ix.is_empty() { &[0; 4] } else { ix }))?,
                    ));
                    s.uploads += ix.len();
                } else {
                    self.meshes[i].0 = vb;
                }
                m.dirty.set(None);
            }
        }
        for (i, t) in w.textures.iter().enumerate() {
            if i == self.maps.len() || t.dirty.get().is_some() {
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
        alloc(c.target(
            &mut self.targets[0],
            size,
            if w.msaa {
                (c.program.max as usize).clamp(1, 4)
            } else {
                1
            },
        ))?;
        if w.mirror_y.is_some_and(|y| w.camera.eye.y > y) {
            alloc(c.target(
                &mut self.targets[1],
                ISize::new((size.width / 3).max(1), (size.height / 3).max(1)),
                1,
            ))?;
        } else {
            self.targets[1] = None;
        }
        Ok(())
    }
    fn frame(
        &mut self,
        c: &Context,
        w: &World3D,
        size: ISize,
        aspect: f32,
        s: &mut Stats,
    ) -> Result<Texture> {
        self.prepare(c, w, size, s)?;
        if self.motion_epoch != w.motion_epoch {
            self.motion_epoch = w.motion_epoch;
            self.previous = None;
        }
        let vp = w.camera.view_projection(aspect);
        let light = w.shadow.map(|sh| sh.matrix(w.sun_direction.normalize()));
        let (objects, casters) = gpu::collect(w, vp, light, s);
        let post = (w.shutter > 0. || w.heat_haze.iter().any(Option::is_some))
            && w.camera.ortho_height.is_none();
        if post
            && self.post.as_ref().is_none_or(|t| {
                t.width() != size.width as usize || t.height() != size.height as usize
            })
        {
            self.post = Some(alloc(render_texture(
                c.device(),
                MTLPixelFormat::RGBA8Unorm,
                size,
                1,
                true,
            ))?);
        } else if !post {
            self.post = None;
        }
        let scene = self.targets[0].as_ref().unwrap();
        let mirror = self.targets[1].as_ref();
        let shadow = self.shadow.as_ref().unwrap();
        let cmd = alloc(c.queue.commandBuffer())?;
        for pass in [Pass::Shadow, Pass::Mirror, Pass::Main, Pass::Post] {
            let is_shadow = pass == Pass::Shadow;
            let reflected = pass == Pass::Mirror;
            let fullscreen = pass == Pass::Post;
            if (is_shadow && light.is_none())
                || (reflected && mirror.is_none())
                || (fullscreen && !post)
            {
                continue;
            }
            let desc = MTLRenderPassDescriptor::renderPassDescriptor();
            let depth = desc.depthAttachment();
            let mut samples = 1;
            if !fullscreen {
                depth.setLoadAction(MTLLoadAction::Clear);
                depth.setClearDepth(1.);
                depth.setStoreAction(if is_shadow {
                    MTLStoreAction::Store
                } else {
                    MTLStoreAction::DontCare
                });
            }
            if is_shadow {
                depth.setTexture(Some(shadow));
            } else {
                let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
                color.setClearColor(MTLClearColor {
                    red: w.clear.x as f64,
                    green: w.clear.y as f64,
                    blue: w.clear.z as f64,
                    alpha: 1.,
                });
                color.setLoadAction(MTLLoadAction::Clear);
                color.setStoreAction(MTLStoreAction::Store);
                if fullscreen {
                    color.setTexture(self.post.as_deref());
                } else {
                    let t = if reflected { mirror.unwrap() } else { scene };
                    if let Some((ms, dep)) = &t.msaa {
                        samples = ms.sampleCount();
                        color.setTexture(Some(ms));
                        color.setResolveTexture(Some(&t.color));
                        color.setStoreAction(MTLStoreAction::MultisampleResolve);
                        depth.setTexture(Some(dep));
                    } else {
                        color.setTexture(Some(&t.color));
                        depth.setTexture(Some(&t.depth));
                    }
                }
            }
            let enc = alloc(cmd.renderCommandEncoderWithDescriptor(&desc))?;
            enc.setFrontFacingWinding(if reflected {
                MTLWinding::CounterClockwise
            } else {
                MTLWinding::Clockwise
            });
            let mut last_binding = None;
            let mut encode = |key: Key,
                              values: &[(&str, Uniform)],
                              batch: Option<&gpu::Batch>,
                              stats: &mut Stats|
             -> Result<()> {
                let m = batch.map(|b| &w.materials[b.mat.0]);
                let mode = if fullscreen {
                    Mode::Post
                } else if is_shadow {
                    Mode::Shadow
                } else if batch.unwrap().opacity < 255 {
                    Mode::Fade
                } else {
                    Mode::from(m.unwrap().blend)
                };
                let shader = match self.shaders.entry(key.into()) {
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(Shader::new(c.device(), key)?)
                    }
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                };
                enc.setRenderPipelineState(shader.pipeline(c.device(), mode, samples)?);
                // Mesh and distance fade changes leave per-material uniforms intact.
                let binding = (ProgramId::from(key), batch.map(|b| b.mat.0));
                if last_binding != Some(binding) {
                    last_binding = Some(binding);
                    shader.uniforms(c.device(), &enc, values)?;
                    for t in &shader.code.textures {
                        let (tex, sampler) = match t.name.as_str() {
                            "environmentMap" => (&self.cube.as_ref().unwrap().1, &self.clamp),
                            "shadowMap" if !is_shadow => (shadow, &self.compare),
                            "planarMap" if !reflected => {
                                (mirror.map_or(&c.blank, |v| &v.color), &self.clamp)
                            }
                            "sourceImage" if fullscreen => (&scene.color, &self.clamp),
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
                enc.setDepthStencilState(Some(&self.depth[2 * test as usize + write as usize]));
                enc.setCullMode(if mat.double_sided {
                    MTLCullMode::None
                } else {
                    MTLCullMode::Back
                });
                let (slope, bias) = if is_shadow {
                    (0., 0.)
                } else {
                    mat.polygon_offset.unwrap_or_default()
                };
                enc.setDepthBias_slopeScale_clamp(bias, slope, 0.);
                if mode == Mode::Fade {
                    enc.setBlendColorRed_green_blue_alpha(0., 0., 0., b.opacity as f32 / 255.);
                }
                let (vb, ib) = &self.meshes[b.mesh.0];
                let data = bytes(b.instances);
                stats.uploads += data.len();
                let instances = alloc(buffer(c.device(), data))?;
                // SAFETY: the vertex layout matches Vertex and the six instance
                // vectors. Geometry::set_draw_range bounds the uint32 index span.
                unsafe {
                    enc.setVertexBuffer_offset_atIndex(Some(vb), 0, 0);
                    enc.setVertexBuffer_offset_atIndex(Some(&instances), 0, 1);
                    enc.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset_instanceCount(MTLPrimitiveType::Triangle,range.len(),MTLIndexType::UInt32,ib,range.start*4,b.instances.len());
                }
                Ok(())
            };
            let result = if fullscreen {
                let mut uniforms = Vec::new();
                gpu::motion(w, self.previous, vp, aspect, |k, v| {
                    uniforms.push((k.to_owned(), v.clone()))
                });
                let refs: Vec<_> = uniforms
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.clone()))
                    .collect();
                encode(gpu::MOTION, &refs, None, s)
            } else {
                let mut reflected_objects;
                let (draws, matrix) = if is_shadow {
                    (&casters, light.unwrap())
                } else if reflected {
                    let m = gpu::mirror_projection(vp, w.mirror_y.unwrap());
                    reflected_objects = gpu::collect(w, m, None, &mut Stats::default()).0;
                    reflected_objects.retain(|o| {
                        let m = &w.materials[o.mat.0];
                        m.reflected && m.blend == Blend::Opaque
                    });
                    (&reflected_objects, m)
                } else {
                    (&objects, vp)
                };
                gpu::batches(
                    w,
                    draws,
                    matrix,
                    light.unwrap_or_default(),
                    is_shadow,
                    reflected,
                    s,
                    |b, s| encode(b.key, b.values, Some(&b), s),
                )
            };
            enc.endEncoding();
            result?;
        }
        let output = self.post.as_ref().unwrap_or(&scene.color);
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
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Shadow,
    Mirror,
    Main,
    Post,
}

pub(crate) fn draw(
    w: &World3D,
    gpu: &mut Gpu,
    size: ISize,
    aspect: f32,
    s: &mut Stats,
) -> Option<Image> {
    with_context(gpu, |c, gpu| {
        let mut slot = w.renderer.borrow_mut();
        if slot.as_ref().is_none_or(|r| r.epoch != c.epoch) {
            *slot = Some(
                Renderer::new(c)
                    .map_err(|e| eprintln!("World3D Metal: {e}"))
                    .ok()?,
            );
        }
        let renderer = slot.as_mut()?;
        if w.warming_shaders() {
            let result = renderer.warm(c, w);
            let failed = result.is_err();
            *w.warmup.borrow_mut() = Some(result);
            if failed {
                return None;
            }
        }
        let color = renderer
            .frame(c, w, size, aspect, s)
            .map_err(|e| eprintln!("World3D Metal: {e}"))
            .ok()?;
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
        let mut main = Shader::new(&device, (vertex, fragment)).unwrap();
        for mode in [Mode::Opaque, Mode::Alpha, Mode::Additive, Mode::Fade] {
            main.pipeline(&device, mode, 1).unwrap();
        }
        Shader::new(&device, (vertex, depth))
            .unwrap()
            .pipeline(&device, Mode::Shadow, 1)
            .unwrap();
        Shader::new(&device, gpu::MOTION)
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
    pub(crate) fn cancel_queue(&mut self) {}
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
        let tex = self.renderer.frame(&self.context, w, size, aspect, stats)?;
        let ptr = Retained::as_ptr(&tex).cast::<c_void>();
        self.output = Some(tex);
        Ok(ptr)
    }
}
impl Renderer {
    fn warm(&mut self, c: &Context, w: &World3D) -> Result<crate::world::ShaderWarmup> {
        let mut programs = std::collections::HashSet::new();
        let samples = if w.msaa {
            (c.program.max as usize).clamp(1, 4)
        } else {
            1
        };
        let mut build = |key: Key, mode: Mode, samples: usize| -> Result<()> {
            let id = ProgramId::from(key);
            programs.insert(id);
            let shader = match self.shaders.entry(id) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(Shader::new(c.device(), key)?)
                }
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            };
            shader.pipeline(c.device(), mode, samples)?;
            Ok(())
        };
        for (mat, casts_shadow) in gpu::material_uses(w) {
            let key = gpu::material_key(w, mat, false);
            build(key, mat.blend.into(), samples)?;
            if w.mirror_y.is_some() && samples > 1 {
                build(key, mat.blend.into(), 1)?;
            }
            if casts_shadow {
                build(gpu::material_key(w, mat, true), Mode::Shadow, 1)?;
            }
        }
        // Match Vulkan: only opaque materials used by distance-faded LODs need this state.
        for id in gpu::fade_materials(w) {
            let key = gpu::material_key(w, &w.materials[id.0], false);
            build(key, Mode::Fade, samples)?;
            if w.mirror_y.is_some() && samples > 1 {
                build(key, Mode::Fade, 1)?;
            }
        }
        if w.shutter > 0. || w.heat_haze.iter().any(Option::is_some) {
            build(gpu::MOTION, Mode::Post, 1)?;
        }
        let total = programs.len();
        Ok(crate::world::ShaderWarmup {
            ready: total,
            total,
            complete: true,
            parallel: false,
        })
    }
}
