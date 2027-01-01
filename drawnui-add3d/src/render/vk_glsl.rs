//! The GL ES 3.0 programs of `mod gl` (with their slots and lights) as Vulkan SPIR-V, so every
//! backend but Metal draws from one shader text. A text pass makes the GLSL Vulkan's, then naga
//! compiles it while the app runs (slots are app SkSL: there is no fixed set to compile ahead):
//! - `#ifdef` resolved, object macros expanded (SkSL's type names), precision qualifiers dropped;
//! - loose uniforms into one std140 block per stage (`bool` as `int`), the joints into their own;
//! - `sampler2D` / `sampler2DShadow` and cube samplers split into texture and sampler (naga reads no combined
//!   samplers, nor a sampler as a function argument: `dui_eval` takes both parts);
//! - varyings located by name, the color output at location 0;
//! - GL's depth (-1..1) moved into Vulkan's (0..1) at the end of the vertex shader; clip space
//!   stays GL's otherwise (the image comes out bottom-up, as on GL).
//!
//! Set 0: the vertex block (`VS_BLOCK`), the fragment block (`FS_BLOCK`), the joints (`JOINTS`)
//! and the draw block (`DRAW`), dynamic uniform buffers. A program drawn once per object (it reads
//! `u_model`) keeps the values each surface changes (`DRAW_NAMES`) in the draw block, which both
//! stages declare alike: a pass writes the stage blocks once and each surface only its draw block. Set 1: the program's textures, each a texture at an even binding and its
//! sampler at the next.
//!
//! Metal (`translate_msl`, Apple builds) takes the same text through naga's MSL writer: the blocks
//! at buffers `MSL_BUFFERS` of both stages (the vertex streams before them, as `[[attribute(n)]]`
//! at buffer n), texture `binding / 2` with its sampler at the same index. The vertex shader also
//! turns y over, so the image comes out bottom-up as on GL and Vulkan and every texture the
//! program draws and reads (the shadow maps) keeps GL's rows: front faces are then clockwise.

use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const VS_BLOCK: usize = 0;
pub(super) const FS_BLOCK: usize = 1;
pub(super) const JOINTS: usize = 2;
pub(super) const DRAW: usize = 3;
/// The uniforms of an object's program that each surface sets: they go in the draw block.
pub(super) const DRAW_NAMES: [&str; 19] = [
    "u_instanced", "u_model", "u_color", "u_rough", "u_cut", "u_maps", "u_normal_scale", "u_metal", "u_emissive", "u_occlusion_strength",
    "u_textured", "iMouse", "u_field", "u_field_one", "iMaterialIndex", "iMaterialImageResolution", "u_before", "u_velocity", "u_pick_id",
];
/// Marks where the draw block goes in a stage's text until both stages are read.
const DRAW_MARK: &str = "//dui-draw-block\n";
/// Metal: the buffer index of the vertex block, the fragment block, the joints and the draw block,
/// in both stages.
#[allow(dead_code)]
// Metal only: build.rs and the tests (the Android binary has no MSL writer).
#[cfg(any(test, not(target_os = "android")))]
pub(super) const MSL_BUFFERS: [u8; 4] = [8, 9, 10, 11];

/// Where a uniform sits in its block and how its values are written: `rows` x `columns` values per
/// element (columns 16 bytes apart), `count` elements `stride` bytes apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Member {
    pub(super) offset: u32,
    pub(super) int: bool,
    pub(super) rows: u32,
    pub(super) columns: u32,
    pub(super) count: u32,
    pub(super) stride: u32,
}

/// One uniform block: its size and its members by their GL names (a GL `bool` is `<name>_b`).
#[derive(Clone, Debug, Default)]
pub(super) struct Block {
    pub(super) size: u32,
    pub(super) members: HashMap<String, Member>,
}

impl Block {
    /// The member a GL uniform became. Asked per uniform per program every frame: no allocation.
    pub(super) fn get(&self, name: &str) -> Option<&Member> {
        if let Some(m) = self.members.get(name) {
            return Some(m);
        }
        // `<name>_b` built on the stack
        let mut buffer = [0u8; 128];
        let n = name.len();
        if n + 2 > buffer.len() {
            return self.members.get(&format!("{name}_b"));
        }
        buffer[..n].copy_from_slice(name.as_bytes());
        buffer[n..n + 2].copy_from_slice(b"_b");
        std::str::from_utf8(&buffer[..n + 2]).ok().and_then(|b| self.members.get(b))
    }
}

/// A texture of set 1: its GL name, its binding (the sampler is at the next) and whether it is a
/// shadow map (a comparing sampler).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tex {
    pub(super) name: String,
    pub(super) binding: u32,
    pub(super) shadow: bool,
}

/// A program for Vulkan: both stages' SPIR-V, the blocks of set 0 and the textures of set 1.
pub(super) struct Translated {
    pub(super) vs: Vec<u32>,
    pub(super) fs: Vec<u32>,
    pub(super) blocks: [Block; 4],
    pub(super) textures: Vec<Tex>,
}

/// A program for Metal: both stages' MSL and the names of their functions; the blocks and textures
/// as for Vulkan (see the module for where Metal binds them).
// Metal only: build.rs and the tests (the Android binary has no MSL writer).
#[cfg(any(test, not(target_os = "android")))]
#[allow(dead_code)]
pub(super) struct TranslatedMsl {
    pub(super) vs: String,
    pub(super) fs: String,
    pub(super) vs_entry: String,
    pub(super) fs_entry: String,
    pub(super) blocks: [Block; 4],
    pub(super) textures: Vec<Tex>,
}

/// Writes GL-style values (as `glUniform*v`: column-major matrices, packed arrays; ints as floats)
/// into a block's bytes.
pub(super) fn write(out: &mut [u8], m: &Member, values: &[f32]) {
    let per = (m.rows * m.columns).max(1) as usize;
    for (i, v) in values.iter().enumerate() {
        let (e, k) = ((i / per) as u32, (i % per) as u32);
        if e >= m.count {
            break;
        }
        let at = (m.offset + e * m.stride + (k / m.rows) * 16 + (k % m.rows) * 4) as usize;
        let bytes = if m.int { (*v as i32).to_le_bytes() } else { v.to_le_bytes() };
        if let Some(dst) = out.get_mut(at..at + 4) {
            dst.copy_from_slice(&bytes);
        }
    }
}

// Adapt World3D matrix attributes and filtered material sampling for Naga.
/// SMAA passes its textures to its functions; naga takes no sampler parameters. Each pass binds
/// them in fixed roles (`sourceTex`, `tableA`, `tableB`), so the parameters and arguments are taken
/// out and the functions read those uniforms directly.
fn smaa_textures(src: &str) -> String {
    const ROLES: [(&str, &str); 10] = [
        ("colorTex", "sourceTex"), ("edgesTex", "sourceTex"), ("gatherTex", "sourceTex"), ("depthTex", "sourceTex"),
        ("predicationTex", "sourceTex"), ("velocityTex", "sourceTex"), ("currentColorTex", "sourceTex"),
        ("previousColorTex", "sourceTex"), ("areaTex", "tableA"), ("blendTex", "tableA"),
    ];
    let mut roles: HashMap<String, String> = ROLES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    // The predicated edge pass reads the depth as its second texture: its neighbour gather is
    // used only on the depth there.
    if src.contains("#define SMAA_PREDICATION 1") {
        roles.insert("predicationTex".into(), "tableA".into());
        roles.insert("gatherTex".into(), "tableA".into());
    }
    roles.insert("searchTex".into(), "tableB".into());
    // Empty hints (HLSL's [flatten] / [branch]): the flag defines never reach the compiler.
    roles.insert("SMAA_FLATTEN".into(), String::new());
    roles.insert("SMAA_BRANCH".into(), String::new());
    // HLSL's type names, which the translator's own macro pass would leave in macro bodies.
    for n in 2..=4 {
        roles.insert(format!("float{n}"), format!("vec{n}"));
        roles.insert(format!("int{n}"), format!("ivec{n}"));
        roles.insert(format!("bool{n}"), format!("bvec{n}"));
    }
    let mut out = String::new();
    // Parameter lists over several lines become one line, so `out float4 offset[3])` is not
    // read as a stage output.
    let mut joined = Vec::new();
    let mut open = String::new();
    for line in src.lines() {
        let t = line.trim();
        if !open.is_empty() {
            open.push(' ');
            open.push_str(t);
        } else {
            open.push_str(line);
        }
        if !(t.ends_with(',') && !t.starts_with('#')) {
            joined.push(std::mem::take(&mut open));
        }
    }
    for line in joined {
        let t = line.trim_start();
        let alias = ["float", "int", "bool"].iter().any(|ty| t.strip_prefix("#define ").and_then(|r| r.strip_prefix(ty)).is_some_and(|r| r.starts_with(['2', '3', '4'])));
        if alias || t.starts_with("#define SMAATexture") || t.starts_with("#define SMAA_FLATTEN") || t.starts_with("#define SMAA_BRANCH") {
            continue;
        }
        let mut line = line.to_string();
        for mark in ["SMAATexture2D(", "SMAATexturePass2D("] {
            while let Some(at) = line.find(mark) {
                let Some(close) = line[at..].find(')').map(|i| i + at + 1) else { break };
                // The list separator next to it goes too: the one before, else the one after.
                let before = line[..at].trim_end();
                let (start, end) = if before.ends_with(',') {
                    (before.len() - 1, close)
                } else {
                    let after = line[close..].trim_start();
                    (at, if after.starts_with(',') { line.len() - after.len() + 1 } else { close })
                };
                line.replace_range(start..end, "");
            }
        }
        out += &words(&line, &roles);
        out.push('\n');
    }
    out
}

fn prepare(src: &str) -> String {
    if src.contains("SMAATexture2D(") {
        return smaa_textures(src);
    }
    let mut out = String::new();
    for line in src.lines() {
        let t = line.trim();
        if t == "layout(location=8) in mat4 model;" {
            for j in 0..4 {
                out += &format!("layout(location={}) in vec4 model{j};\n", 8 + j);
            }
            out += "#define model mat4(model0,model1,model2,model3)\n";
            continue;
        }
        out += line;
        out.push('\n');
    }
    // Naga MSL does not implement inverse(mat3). Cofactors retain nonuniform scales.
    out=out.replace("transpose(inverse(mat3(model)))*normal", "(mat3(cross(model1.xyz,model2.xyz),cross(model2.xyz,model0.xyz),cross(model0.xyz,model1.xyz))*normal)/dot(model0.xyz,cross(model1.xyz,model2.xyz))");
    // Combined samplers cannot be function arguments. Specialize by map.
    if let Some(start) = out.find("vec4 movingSample(sampler2D src,") {
        let end = start + out[start..].find("\n}").unwrap() + 2;
        let helper = &out[start..end];
        let mut expanded = String::new();
        for name in ["baseMap", "detailMap", "normalMap"] {
            expanded += &helper
                .replace(
                    "movingSample(sampler2D src,",
                    &format!("movingSample_{name}("),
                )
                .replace("src,", &format!("{name},"));
            expanded.push('\n');
        }
        out.replace_range(start..end, &expanded);
        for name in ["baseMap", "detailMap", "normalMap"] {
            out = out.replace(
                &format!("movingSample({name},"),
                &format!("movingSample_{name}("),
            );
        }
    }
    out
}
/// Exact input for Vulkan compiler comparisons. Keep preparation shared with runtime.
pub(super) fn vulkan_sources(vs: &str, fs: &str) -> (String, String, Vec<Tex>) {
    texts(&prepare(vs), &prepare(fs), false)
}

/// The GL program `vs` + `fs` for Vulkan; `Err` = the compiler's message.
pub(super) fn translate(vs: &str, fs: &str) -> Result<Translated, String> {
    translate_with_pack(vs, fs, &[])
}

/// Optional build-time stages use exactly the same generated source and block layout.
/// Match full source bytes, including binding declarations. No stale or hash-only hits.
fn packed_stage(pack: &[u8], stage: u8, source: &str) -> Option<Vec<u32>> {
    let mut reader = Reader(pack.strip_prefix(b"DUI-SPV1")?);
    while !reader.0.is_empty() {
        let kind = reader.take(1)?[0];
        let len = reader.u()? as usize;
        let matches = reader.take(len)? == source.as_bytes();
        let size = reader.u()? as usize;
        let bytes = reader.take(size)?;
        if kind == stage && matches {
            if size < 20 || size % 4 != 0 || !bytes.starts_with(&0x07230203u32.to_le_bytes()) {
                return None;
            }
            return Some(bytes.chunks_exact(4).map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap())).collect());
        }
    }
    None
}

pub(super) fn translate_with_pack(vs: &str, fs: &str, pack: &[u8]) -> Result<Translated, String> {
    let (vert, frag, textures) = vulkan_sources(vs, fs);
    let vs = parse(&vert, naga::ShaderStage::Vertex, false)?;
    let fs = parse(&frag, naga::ShaderStage::Fragment, false)?;
    let vertex = packed_stage(pack, 0, &vert);
    let fragment = packed_stage(pack, 1, &frag);
    if !pack.is_empty() && (vertex.is_none() || fragment.is_none()) {
        eprintln!("Add3D Vulkan shader pack miss (vertex {}, fragment {}), compiling missing stages", vertex.is_none(), fragment.is_none());
    }
    Ok(Translated {
        vs: match vertex { Some(v) => v, None => spv(&vs, "vertex")? },
        fs: match fragment { Some(f) => f, None => spv(&fs, "fragment")? },
        blocks: blocks(&vs.0, &fs.0),
        textures,
    })
}

/// The GL program `vs` + `fs` for Metal; `Err` = the compiler's message.
// Metal only: build.rs and the tests (the Android binary has no MSL writer).
#[cfg(any(test, not(target_os = "android")))]
#[allow(dead_code)]
pub(super) fn translate_msl(vs: &str, fs: &str) -> Result<TranslatedMsl, String> {
    use naga::back::msl;
    let (vs, fs, textures) = texts(&prepare(vs), &prepare(fs), true);
    let (vs, fs) = (parse(&vs, naga::ShaderStage::Vertex, true)?, parse(&fs, naga::ShaderStage::Fragment, true)?);
    let mut resources = msl::BindingMap::new();
    for (binding, buffer) in MSL_BUFFERS.iter().enumerate() {
        resources.insert(naga::ResourceBinding { group: 0, binding: binding as u32 }, msl::BindTarget { buffer: Some(*buffer), ..Default::default() });
    }
    for t in &textures {
        let slot = (t.binding / 2) as u8;
        resources.insert(naga::ResourceBinding { group: 1, binding: t.binding }, msl::BindTarget { texture: Some(slot), ..Default::default() });
        resources.insert(naga::ResourceBinding { group: 1, binding: t.binding + 1 }, msl::BindTarget { sampler: Some(msl::BindSamplerTarget::Resource(slot)), ..Default::default() });
    }
    let options = msl::Options {
        // MSL 2.1: iOS 12 and macOS 10.14, below every OS the add-on runs on.
        lang_version: (2, 1),
        per_entry_point_map: [("main".to_string(), msl::EntryPointResources { resources, ..Default::default() })].into(),
        fake_missing_bindings: false,
        // The GL text's loops all have constant bounds.
        force_loop_bounding: false,
        ..Default::default()
    };
    let write = |(module, info): &(naga::Module, naga::valid::ModuleInfo), kind: &str| -> Result<(String, String), String> {
        let (text, t) = msl::write_string(module, info, &options, &msl::PipelineOptions::default()).map_err(|e| format!("{kind} shader: {e}"))?;
        let entry = t.entry_point_names.into_iter().next().ok_or_else(|| format!("{kind} shader: no entry point"))?.map_err(|e| format!("{kind} shader: {e}"))?;
        Ok((text, entry))
    };
    let ((vs_text, vs_entry), (fs_text, fs_entry)) = (write(&vs, "vertex")?, write(&fs, "fragment")?);
    Ok(TranslatedMsl { vs: vs_text, fs: fs_text, vs_entry, fs_entry, blocks: blocks(&vs.0, &fs.0), textures })
}

/// Both stages' texts for Vulkan (`metal`: for Metal) and the program's textures.
fn texts(vs: &str, fs: &str, metal: bool) -> (String, String, Vec<Tex>) {
    // Vulkan draws equal surfaces of many objects in one call, as GL (`DUI_INSTANCING`).
    let instancing = |s: &str| if metal { s.to_string() } else { s.replacen("#version 300 es
", "#version 300 es
#define DUI_INSTANCING
", 1) };
    let (vs, fs) = (preprocess(&instancing(vs)), preprocess(&instancing(fs)));
    let varyings = varyings(&vs, &fs);
    let mut textures: Vec<Tex> = Vec::new();
    for (name, shadow) in samplers(&vs).into_iter().chain(samplers(&fs)) {
        if !textures.iter().any(|t| t.name == name) {
            textures.push(Tex { name, binding: 2 * textures.len() as u32, shadow });
        }
    }
    let per_object = vs.lines().any(|l| matches!(declaration(l.trim(), "uniform "), Some((_, "u_model"))));
    // A name the stages declare differently stays in each stage's block.
    let mut apart: HashSet<String> = HashSet::new();
    loop {
        let draw = |name: &str| per_object && DRAW_NAMES.contains(&name) && !apart.contains(name);
        let (vs_text, vs_draw) = vulkanize(&vs, true, &varyings, &textures, metal, &draw);
        let (fs_text, fs_draw) = vulkanize(&fs, false, &varyings, &textures, metal, &draw);
        let mut members: Vec<(String, String)> = vs_draw;
        let mut differ = false;
        for (name, decl) in fs_draw {
            match members.iter().find(|(n, _)| *n == name) {
                Some((_, d)) if *d != decl => {
                    apart.insert(name);
                    differ = true;
                }
                Some(_) => {}
                None => members.push((name, decl)),
            }
        }
        if differ {
            continue;
        }
        let block = if members.is_empty() {
            String::new()
        } else {
            let body: String = members.iter().map(|(_, d)| format!("    {d}\n")).collect();
            format!("layout(std140, set = 0, binding = {DRAW}) uniform DuiDraw {{\n{body}}};\n")
        };
        return (vs_text.replacen(DRAW_MARK, &block, 1), fs_text.replacen(DRAW_MARK, &block, 1), textures);
    }
}

/// The uniform blocks of set 0 as the two stages declare them.
fn blocks(vs: &naga::Module, fs: &naga::Module) -> [Block; 4] {
    let mut blocks: [Block; 4] = Default::default();
    for module in [vs, fs] {
        for (_, var) in module.global_variables.iter() {
            let (naga::AddressSpace::Uniform, Some(binding)) = (var.space, var.binding.as_ref()) else { continue };
            let naga::TypeInner::Struct { members, span } = &module.types[var.ty].inner else { continue };
            let Some(block) = blocks.get_mut(binding.binding as usize) else { continue };
            block.size = *span;
            for m in members {
                if let (Some(name), Some(member)) = (m.name.as_ref(), member(module, m.ty, m.offset)) {
                    block.members.insert(name.clone(), member);
                }
            }
        }
    }
    blocks
}

fn member(module: &naga::Module, ty: naga::Handle<naga::Type>, offset: u32) -> Option<Member> {
    let one = |int: bool, rows: u32, columns: u32| Member { offset, int, rows, columns, count: 1, stride: 0 };
    let int = |s: &naga::Scalar| s.kind != naga::ScalarKind::Float;
    match &module.types[ty].inner {
        naga::TypeInner::Scalar(s) => Some(one(int(s), 1, 1)),
        naga::TypeInner::Vector { size, scalar } => Some(one(int(scalar), *size as u32, 1)),
        naga::TypeInner::Matrix { columns, rows, scalar } => Some(one(int(scalar), *rows as u32, *columns as u32)),
        naga::TypeInner::Array { base, size: naga::ArraySize::Constant(n), stride } => {
            let element = member(module, *base, offset)?;
            Some(Member { count: n.get(), stride: *stride, ..element })
        }
        _ => None,
    }
}

/// `f(s.color)` with an `inout` parameter: SPIR-V's writer takes a whole variable there, so a part
/// of one goes in and comes back through a variable of its own (GLSL copies in and out anyway).
fn whole_variables(module: &mut naga::Module) {
    use naga::{Block, Expression, LocalVariable, Span, Statement, TypeInner};
    // Per function, what each pointer parameter points at.
    let pointed: HashMap<naga::Handle<naga::Function>, Vec<Option<naga::Handle<naga::Type>>>> = module
        .functions
        .iter()
        .map(|(h, f)| (h, f.arguments.iter().map(|a| if let TypeInner::Pointer { base, .. } = module.types[a.ty].inner { Some(base) } else { None }).collect()))
        .collect();
    fn block(b: &mut Block, f: (&mut naga::Arena<Expression>, &mut naga::Arena<LocalVariable>), pointed: &HashMap<naga::Handle<naga::Function>, Vec<Option<naga::Handle<naga::Type>>>>) {
        let (expressions, locals) = f;
        let mut out = Block::with_capacity(b.len());
        for (mut statement, span) in std::mem::take(b).span_into_iter() {
            let mut after = Vec::new();
            match &mut statement {
                Statement::Block(inner) => block(inner, (expressions, locals), pointed),
                Statement::If { accept, reject, .. } => {
                    block(accept, (expressions, locals), pointed);
                    block(reject, (expressions, locals), pointed);
                }
                Statement::Switch { cases, .. } => cases.iter_mut().for_each(|c| block(&mut c.body, (expressions, locals), pointed)),
                Statement::Loop { body, continuing, .. } => {
                    block(body, (expressions, locals), pointed);
                    block(continuing, (expressions, locals), pointed);
                }
                Statement::Call { function, arguments, .. } => {
                    for (argument, ty) in arguments.iter_mut().zip(&pointed[function]) {
                        let Some(ty) = *ty else { continue };
                        if !matches!(expressions[*argument], Expression::Access { .. } | Expression::AccessIndex { .. }) {
                            continue;
                        }
                        let part = *argument;
                        let whole = expressions.append(Expression::LocalVariable(locals.append(LocalVariable { name: None, ty, init: None }, Span::default())), Span::default());
                        for (from, to, list) in [(part, whole, None), (whole, part, Some(&mut after))] {
                            let value = expressions.append(Expression::Load { pointer: from }, Span::default());
                            let copy = [Statement::Emit(naga::Range::new_from_bounds(value, value)), Statement::Store { pointer: to, value }];
                            match list {
                                Some(list) => list.extend(copy),
                                None => copy.into_iter().for_each(|s| out.push(s, Span::default())),
                            }
                        }
                        *argument = whole;
                    }
                }
                _ => {}
            }
            out.push(statement, span);
            after.into_iter().for_each(|s| out.push(s, Span::default()));
        }
        *b = out;
    }
    for f in module.functions.iter_mut().map(|(_, f)| f).chain(module.entry_points.iter_mut().map(|e| &mut e.function)) {
        block(&mut f.body, (&mut f.expressions, &mut f.local_variables), &pointed);
    }
}

/// One stage's Vulkan GLSL parsed and validated. `metal`: for the Metal writer.
fn parse(text: &str, stage: naga::ShaderStage, metal: bool) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
    let kind = if stage == naga::ShaderStage::Vertex { "vertex" } else { "fragment" };
    let mut module = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(stage), text)
        .map_err(|e| format!("{kind} shader: {}", e.emit_to_string(text)))?;
    if !metal {
        whole_variables(&mut module);
    }
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| format!("{kind} shader: {}", e.emit_to_string(text)))?;
    Ok((module, info))
}

fn spv((module, info): &(naga::Module, naga::valid::ModuleInfo), kind: &str) -> Result<Vec<u32>, String> {
    // No coordinate adjustment: the text already says what Vulkan should do.
    let options = naga::back::spv::Options { lang_version: (1, 0), flags: naga::back::spv::WriterFlags::empty(), ..Default::default() };
    naga::back::spv::write_vec(module, info, &options, None).map_err(|e| format!("{kind} shader: {e}"))
}

/// `#ifdef` / `#ifndef` / `#else` / `#endif` of names defined without a value resolved; `#version`
/// and `precision` lines dropped; `//` comments removed, so every later pass reads a declaration as
/// it ends (`uniform vec4 drops; // how strong`). Other lines (valued macros included) stay.
fn preprocess(src: &str) -> String {
    // Defined names and their values ("" for a flag).
    let mut defined: HashMap<&str, &str> = HashMap::new();
    // Per open block: (the block around it is on, this branch is on, a branch was taken).
    let mut stack: Vec<(bool, bool, bool)> = Vec::new();
    let mut out = String::new();
    for line in src.lines() {
        // GLSL has no string literals: the first `//` starts the comment.
        let line = line.split_once("//").map_or(line, |(code, _)| code).trim_end();
        let t = line.trim();
        let on = stack.last().is_none_or(|s| s.0 && s.1);
        let opened = if let Some(n) = t.strip_prefix("#ifdef ") {
            Some(defined.contains_key(n.trim()))
        } else if let Some(n) = t.strip_prefix("#ifndef ") {
            Some(!defined.contains_key(n.trim()))
        } else {
            t.strip_prefix("#if ").map(|e| condition(e, &defined))
        };
        if let Some(c) = opened {
            stack.push((on, c, c));
            continue;
        }
        if let Some(e) = t.strip_prefix("#elif ") {
            if let Some(s) = stack.last_mut() {
                s.1 = !s.2 && condition(e, &defined);
                s.2 |= s.1;
            }
            continue;
        }
        if t == "#else" {
            if let Some(s) = stack.last_mut() {
                s.1 = !s.2;
                s.2 = true;
            }
            continue;
        }
        if t == "#endif" {
            stack.pop();
            continue;
        }
        if !on || t.starts_with("#version") || t.starts_with("precision ") {
            continue;
        }
        if let Some(d) = t.strip_prefix("#define ") {
            let mut parts = d.split_whitespace();
            if let Some(name) = parts.next().filter(|n| !n.contains('(')) {
                let value = parts.next();
                defined.insert(name, value.unwrap_or(""));
                // A flag ends here; a value (`#define DUI_SHADOWS 1`) goes on to the compiler.
                if value.is_none() {
                    continue;
                }
            }
        }
        // Stage interfaces and block members must each have their own declaration.
        if t.ends_with(';') && t.contains(',') && !t.contains(['(', '{', '=']) {
            let mut parts = t.split_whitespace().filter(|word| !matches!(*word, "highp" | "mediump" | "lowp"));
            if let (Some(q @ ("in" | "out" | "uniform")), Some(ty)) = (parts.next(), parts.next()) {
                let names = parts.collect::<String>();
                for name in names.trim_end_matches(';').split(',') {
                    out.push_str(&format!("{q} {ty} {name};\n"));
                }
                continue;
            }
        }
        // GL ES names the vertex's index gl_VertexID, Vulkan GLSL gl_VertexIndex.
        out.push_str(&line.replace("gl_VertexID", "gl_VertexIndex"));
        out.push('\n');
    }
    out
}

/// An `#if` / `#elif` expression: terms joined by `||` or `&&` (not mixed), each `defined(X)`,
/// `!defined(X)`, a number or a defined name's number (an undefined name is 0).
fn condition(e: &str, defined: &HashMap<&str, &str>) -> bool {
    let term = |t: &str| {
        let t = t.trim();
        let (not, t) = t.strip_prefix('!').map_or((false, t), |r| (true, r.trim()));
        let on = match t.strip_prefix("defined").map(|r| r.trim().trim_start_matches('(').trim_end_matches(')').trim()) {
            Some(name) => defined.contains_key(name),
            None => defined.get(t).copied().unwrap_or(t).parse::<f64>().is_ok_and(|v| v != 0.0),
        };
        on != not
    };
    if e.contains("||") { e.split("||").any(term) } else { e.split("&&").all(term) }
}

/// A declaration line `<qualifier> <type> <name>[n];`: its type and name (without the array).
fn declaration<'a>(t: &'a str, qualifier: &str) -> Option<(&'a str, &'a str)> {
    let rest = t.strip_prefix(qualifier)?.strip_suffix(';')?;
    if rest.contains(['(', '{', ',', '=']) {
        return None;
    }
    let words: Vec<&str> = rest.split_whitespace().filter(|w| !matches!(*w, "highp" | "mediump" | "lowp")).collect();
    let [ty, name] = words[..] else { return None };
    Some((ty, name.split('[').next().unwrap_or(name)))
}

/// The sampler uniforms of a stage, in order: name, shadow sampler.
fn samplers(src: &str) -> Vec<(String, bool)> {
    src.lines()
        .filter_map(|l| declaration(l.trim(), "uniform "))
        .filter(|(ty, _)| matches!(*ty, "sampler2D" | "sampler2DShadow" | "sampler2DArrayShadow" | "samplerCube"))
        .map(|(ty, name)| (name.to_string(), ty.ends_with("Shadow")))
        .collect()
}

/// Locations of the varyings: the vertex outputs and fragment inputs, by sorted name.
fn varyings(vs: &str, fs: &str) -> BTreeMap<String, u32> {
    let names = |src: &str, q: &str| -> Vec<String> { src.lines().filter_map(|l| declaration(unflat(l.trim()), q)).map(|(_, n)| n.to_string()).collect() };
    let mut all = names(vs, "out ");
    all.extend(names(fs, "in "));
    all.sort();
    all.dedup();
    all.into_iter().enumerate().map(|(i, n)| (n, i as u32)).collect()
}

/// A declaration without its `flat` or `centroid` qualifier (kept in the text, read past here).
fn unflat(t: &str) -> &str {
    t.strip_prefix("flat ").or_else(|| t.strip_prefix("centroid ")).unwrap_or(t)
}

/// `line` with whole words replaced by `map`.
fn words(line: &str, map: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            out.push_str(map.get(word.as_str()).map_or(word.as_str(), String::as_str));
            word.clear();
        }
    };
    for c in line.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// One stage's text for Vulkan (see the module).
/// A uniform the translation renames: also in the macros defined before it (GLSL expands a macro
/// where it is used, so `#define u_field (u_instanced ? ...)` may come before `uniform bool u_instanced`).
fn renamed(macros: &mut HashMap<String, String>, name: &str, value: String) {
    let one = HashMap::from([(name.to_string(), value.clone())]);
    for v in macros.values_mut() {
        *v = words(v, &one);
    }
    macros.insert(name.to_string(), value);
}

/// One stage's text for Vulkan, without its draw block (`DRAW_MARK` where it goes), and the draw
/// block's members it declares (`draw`: whether a uniform goes there), by name.
fn vulkanize(src: &str, vertex: bool, varyings: &BTreeMap<String, u32>, textures: &[Tex], metal: bool, draw: &dyn Fn(&str) -> bool) -> (String, Vec<(String, String)>) {
    let mut macros: HashMap<String, String> = ["highp", "mediump", "lowp"].iter().map(|w| (w.to_string(), String::new())).collect();
    let (mut block, mut joints, mut body) = (String::new(), String::new(), String::new());
    let mut draws: Vec<(String, String)> = Vec::new();
    let mut eval_body = false;
    let mut wrapped = false;
    for line in src.lines() {
        let t = line.trim();
        if let Some(d) = t.strip_prefix("#define ") {
            let (name, value) = d.split_once(char::is_whitespace).unwrap_or((d, ""));
            if !name.contains('(') && !value.trim().is_empty() {
                let value = words(value.trim(), &macros);
                macros.insert(name.to_string(), value);
                continue;
            }
        }
        if let Some(n) = t.strip_prefix("#undef ")
            && macros.remove(n.trim()).is_some()
        {
            continue;
        }
        let t = words(t, &macros);
        if let Some((ty, name)) = declaration(&t, "uniform ") {
            let decl = t.trim_start_matches("uniform ").split_whitespace().collect::<Vec<_>>().join(" ");
            match ty {
                "sampler2D" | "sampler2DShadow" | "sampler2DArrayShadow" | "samplerCube" => {
                    let b = textures.iter().find(|x| x.name == name).map_or(0, |x| x.binding);
                    let sampler = if ty.ends_with("Shadow") { "samplerShadow" } else { "sampler" };
                    let image = match ty {
                        "samplerCube" => "textureCube",
                        "sampler2DArrayShadow" => "texture2DArray",
                        _ => "texture2D",
                    };
                    body.push_str(&format!("layout(set = 1, binding = {b}) uniform {image} {name}_t;\nlayout(set = 1, binding = {}) uniform {sampler} {name}_s;\n", b + 1));
                    renamed(&mut macros, name, format!("{ty}({name}_t, {name}_s)"));
                }
                "bool" => {
                    if draw(name) {
                        draws.push((name.to_string(), format!("int {name}_b;")));
                    } else {
                        block.push_str(&format!("    int {name}_b;\n"));
                    }
                    renamed(&mut macros, name, format!("({name}_b != 0)"));
                }
                _ if name == "u_joints" => joints.push_str(&format!("    {decl}\n")),
                _ if draw(name) => draws.push((name.to_string(), decl)),
                _ => block.push_str(&format!("    {decl}\n")),
            }
            continue;
        }
        // SkSL's `child.eval(p)`: the texture and the sampler go in separately.
        if t.starts_with("vec4 dui_eval(sampler2D s, vec2 p)") {
            body.push_str("vec4 dui_eval(texture2D s_t, sampler s_s, vec2 p) {\n");
            eval_body = true;
            continue;
        }
        if eval_body {
            let mut local = HashMap::new();
            local.insert("s".to_string(), "sampler2D(s_t, s_s)".to_string());
            body.push_str(&words(line, &local));
            body.push('\n');
            eval_body = t != "}";
            continue;
        }
        let mut line = words(line, &macros);
        // dui_eval(X, p) -> dui_eval(X_t, X_s, p), X a sampler expanded above.
        let mut from = 0;
        while let Some(at) = line[from..].find("dui_eval(sampler2D(").map(|i| i + from) {
            let open = at + "dui_eval(".len();
            let Some(close) = line[open..].find(')').map(|i| i + open) else { break };
            let parts = line[open + "sampler2D(".len()..close].to_string();
            line.replace_range(open..=close, &parts);
            from = open;
        }
        let t = line.trim();
        let located = |q: &str| -> Option<String> {
            let (_, name) = declaration(unflat(t), q)?;
            Some(format!("layout(location = {}) {t}\n", varyings.get(name)?))
        };
        if let Some(l) = located(if vertex { "out " } else { "in " }) {
            body.push_str(&l);
            continue;
        }
        if !vertex && t.starts_with("out vec4 ") && !t.contains("layout") {
            body.push_str(&format!("layout(location = 0) {t}\n"));
            continue;
        }
        if vertex && matches!(t, "void main() {" | "void main(){") {
            body.push_str("void dui_vk_main() {\n");
            wrapped = true;
            continue;
        }
        body.push_str(&line);
        body.push('\n');
    }
    let mut out = String::from("#version 450\n");
    let (name, binding) = if vertex { ("DuiVs", VS_BLOCK) } else { ("DuiFs", FS_BLOCK) };
    if !block.is_empty() {
        out.push_str(&format!("layout(std140, set = 0, binding = {binding}) uniform {name} {{\n{block}}};\n"));
    }
    if !joints.is_empty() {
        out.push_str(&format!("layout(std140, set = 0, binding = {JOINTS}) uniform DuiJoints {{\n{joints}}};\n"));
    }
    out.push_str(DRAW_MARK);
    out.push_str(&body);
    if wrapped {
        // Metal's first row is clip y = +1, GL's and Vulkan's (as drawn here) y = -1.
        let flip = if metal { "    gl_Position.y = -gl_Position.y;\n" } else { "" };
        out.push_str(&format!("void main() {{\n    dui_vk_main();\n    gl_Position.z = 0.5 * (gl_Position.z + gl_Position.w);\n{flip}}}\n"));
    }
    (out, draws)
}

/// `translate`, kept in `dir` by a hash of the texts and of this translator: a second launch reads
/// the program instead of compiling it. `None` = no cache. A file that does not read back is
/// compiled again and written over. `relaxed`: the fragment stage's floats at `RelaxedPrecision`
/// (GL ES mediump, which naga drops: see `relax`).
pub(super) fn translate_cached(vs: &str, fs: &str, dir: Option<&std::path::Path>, relaxed: bool) -> Result<Translated, String> {
    let built = || {
        translate(vs, fs).map(|mut t| {
            if relaxed {
                t.fs = relax(&t.fs);
            }
            t
        })
    };
    let Some(dir) = dir else { return built() };
    let path = dir.join(format!("{}{}.spv", cache_name(vs, fs), if relaxed { "r" } else { "" }));
    if let Some(t) = std::fs::read(&path).ok().and_then(|b| Translated::decode(&b)) {
        return Ok(t);
    }
    let t = built()?;
    write_file(&path, &t.encode());
    Ok(t)
}

/// SPIR-V `spv` with every 32-bit float value its functions compute (loads, arithmetic, built-ins,
/// texture reads, composites) decorated `RelaxedPrecision`: GPUs with half-float ALUs (Mali, Adreno)
/// may then compute them at 16 bits, as GL ES mediump. The decorations go before the first type.
pub(super) fn relax(spv: &[u32]) -> Vec<u32> {
    // Opcodes whose words are (result type, result id, ...) and that compute a value.
    const VALUES: &[u32] = &[
        12, 57, 61, 79, 80, 81, 84, 87, 88, 111, 112, 127, 129, 131, 133, 136, 140, 141, 142, 143, 144, 145, 146, 148, 169, 207, 208, 209, 245,
    ];
    let mut floats = HashSet::new();
    let (mut at, mut first_type, mut ids) = (5, None, Vec::new());
    while at < spv.len() {
        let (count, op) = ((spv[at] >> 16) as usize, spv[at] & 0xffff);
        if count == 0 || at + count > spv.len() {
            return spv.to_vec();
        }
        let w = &spv[at..at + count];
        if (19..=39).contains(&op) && first_type.is_none() {
            first_type = Some(at);
        }
        match op {
            22 if w[2] == 32 => {
                floats.insert(w[1]);
            }
            23 | 24 if floats.contains(&w[2]) => {
                floats.insert(w[1]);
            }
            _ if count >= 3 && VALUES.contains(&op) && floats.contains(&w[1]) => ids.push(w[2]),
            _ => {}
        }
        at += count;
    }
    let Some(first_type) = first_type else { return spv.to_vec() };
    let mut out = Vec::with_capacity(spv.len() + ids.len() * 3);
    out.extend_from_slice(&spv[..first_type]);
    for id in ids {
        // OpDecorate %id RelaxedPrecision
        out.extend([3 << 16 | 71, id, 0]);
    }
    out.extend_from_slice(&spv[first_type..]);
    out
}

/// A cached program's file name: a hash of the texts and of whatever changes the output (this file,
/// the text pass, and naga's version).
fn cache_name(vs: &str, fs: &str) -> String {
    let fnv = |basis: u64| {
        [include_str!("vk_glsl.rs"), "naga 27", vs, fs].iter().flat_map(|t| t.bytes().chain([0])).fold(basis, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
    };
    format!("{:016x}{:016x}", fnv(0xcbf29ce484222325), fnv(0x84222325cbf29ce4))
}

/// Writes `bytes` to `path` whole or not at all (a temporary file renamed over it); errors are
/// ignored: a cache that cannot be written only costs the compile next time.
pub(super) fn write_file(path: &std::path::Path, bytes: &[u8]) {
    let Some(dir) = path.parent() else { return };
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&temp, bytes).is_ok() && std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

impl Translated {
    /// "DUI4": four blocks (the draw block came after "DUIV", which had three).
    const MAGIC: u32 = 0x3449_5544;

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        u(&mut out, Self::MAGIC);
        for words in [&self.vs, &self.fs] {
            u(&mut out, words.len() as u32);
            words.iter().for_each(|w| u(&mut out, *w));
        }
        encode_layout(&mut out, &self.blocks, &self.textures);
        out
    }

    fn decode(bytes: &[u8]) -> Option<Translated> {
        let mut r = Reader(bytes);
        if r.u()? != Self::MAGIC {
            return None;
        }
        let (vs, fs) = (r.words()?, r.words()?);
        let (blocks, textures) = r.layout()?;
        r.0.is_empty().then_some(Translated { vs, fs, blocks, textures })
    }
}

#[allow(dead_code)]
// Metal only: build.rs and the tests (the Android binary has no MSL writer).
#[cfg(any(test, not(target_os = "android")))]
impl TranslatedMsl {
    /// "DUM4": four blocks (the draw block came after "DUIM", which had three).
    const MAGIC: u32 = 0x344d_5544;

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&Self::MAGIC.to_le_bytes());
        for t in [&self.vs, &self.fs, &self.vs_entry, &self.fs_entry] {
            text(&mut out, t);
        }
        encode_layout(&mut out, &self.blocks, &self.textures);
        out
    }

    fn decode(bytes: &[u8]) -> Option<TranslatedMsl> {
        let mut r = Reader(bytes);
        if r.u()? != Self::MAGIC {
            return None;
        }
        let [vs, fs, vs_entry, fs_entry] = [r.text()?, r.text()?, r.text()?, r.text()?];
        let (blocks, textures) = r.layout()?;
        r.0.is_empty().then_some(TranslatedMsl { vs, fs, vs_entry, fs_entry, blocks, textures })
    }
}

// Metal only: build.rs and the tests (the Android binary has no MSL writer).
#[cfg(any(test, not(target_os = "android")))]
/// `translate_msl`, kept in `dir` as `translate_cached` keeps the Vulkan program.
#[allow(dead_code)]
pub(super) fn translate_msl_cached(vs: &str, fs: &str, dir: Option<&std::path::Path>) -> Result<TranslatedMsl, String> {
    let Some(dir) = dir else { return translate_msl(vs, fs) };
    let path = dir.join(format!("{}.msl", cache_name(vs, fs)));
    if let Some(t) = std::fs::read(&path).ok().and_then(|b| TranslatedMsl::decode(&b)) {
        return Ok(t);
    }
    let t = translate_msl(vs, fs)?;
    write_file(&path, &t.encode());
    Ok(t)
}

fn u(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn text(out: &mut Vec<u8>, t: &str) {
    u(out, t.len() as u32);
    out.extend_from_slice(t.as_bytes());
}

/// The blocks and the textures, after a program's code.
fn encode_layout(out: &mut Vec<u8>, blocks: &[Block; 4], textures: &[Tex]) {
    for b in blocks {
        u(out, b.size);
        u(out, b.members.len() as u32);
        for (name, m) in &b.members {
            text(out, name);
            for v in [m.offset, m.int as u32, m.rows, m.columns, m.count, m.stride] {
                u(out, v);
            }
        }
    }
    u(out, textures.len() as u32);
    for t in textures {
        text(out, &t.name);
        u(out, t.binding);
        u(out, t.shadow as u32);
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (head, rest) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = rest;
        Some(head)
    }
    fn u(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn words(&mut self) -> Option<Vec<u32>> {
        let n = self.u()? as usize;
        (n <= self.0.len() / 4).then_some(())?;
        (0..n).map(|_| self.u()).collect()
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn layout(&mut self) -> Option<([Block; 4], Vec<Tex>)> {
        let mut blocks: [Block; 4] = Default::default();
        for b in &mut blocks {
            b.size = self.u()?;
            for _ in 0..self.u()? {
                let name = self.text()?;
                let [offset, int, rows, columns, count, stride] = [self.u()?, self.u()?, self.u()?, self.u()?, self.u()?, self.u()?];
                b.members.insert(name, Member { offset, int: int != 0, rows, columns, count, stride });
            }
        }
        let mut textures = Vec::new();
        for _ in 0..self.u()? {
            textures.push(Tex { name: self.text()?, binding: self.u()?, shadow: self.u()? != 0 });
        }
        Some((blocks, textures))
    }
}

// The GL text it translates comes from `mod gl`, which macOS and iOS do not build.
#[cfg(all(test, not(any(target_os = "macos", target_os = "ios"))))]
mod tests {
    use super::*;

    #[test]
    fn pack_matches_stage_and_source_and_handles_truncation() {
        let mut data = b"DUI-SPV1".to_vec();
        data.push(1);
        text(&mut data, "test");
        u(&mut data, 20);
        for word in [0x07230203, 0x10000, 0, 1, 0] { u(&mut data, word); }
        assert!(packed_stage(&data, 1, "test").is_some());
        assert!(packed_stage(&data, 0, "test").is_none());
        assert!(packed_stage(&data, 1, "changed").is_none());
        for n in 0..data.len() { assert!(packed_stage(&data[..n], 1, "test").is_none()); }
    }

    #[test]
    fn smaa_passes_translate_for_vulkan_and_metal() {
        use crate::world::gpu::smaa::{EDGE_DEPTH, STAGES};
        for (i, (vs, fs)) in STAGES.into_iter().chain([EDGE_DEPTH]).enumerate() {
            let vk = translate(vs, fs).unwrap_or_else(|e| panic!("Vulkan pass {i}: {e}"));
            translate_msl(vs, fs).unwrap_or_else(|e| panic!("Metal pass {i}: {e}"));
            if i == 3 {
                // The predicated edge pass reads the depth in its second texture role.
                assert!(vk.textures.iter().any(|t| t.name == "tableA"), "edge depth roles");
            }
        }
    }

    #[test]
    fn local_environment_program_translates_with_its_zone_uniforms() {
        use crate::world::{LocalEnvironment, Material3D, Shading, World3D, Camera3D, gpu};
        let mut w = World3D::new(Camera3D::perspective(45., 0.1, 100.));
        w.set_local_environment(Some(LocalEnvironment::new(glam::Vec3::ZERO, glam::Vec3::ONE, 0.5, glam::Vec3::ZERO, glam::Vec3::ONE).unwrap()));
        let m = Material3D { shading: Shading::MetallicRoughness, ..Default::default() };
        let key = gpu::material_key(&w, &m, false);
        let (vs, fs) = (gpu::world_fragment(key.0), gpu::fragment_variant(key.1, false));
        let vk = translate(&vs, &fs).unwrap();
        assert!(vk.blocks.iter().any(|b| b.get("zoneCenter").is_some()), "Vulkan zone uniforms");
        translate_msl(&vs, &fs).unwrap();
    }

    #[test]
    fn a_part_of_a_variable_goes_to_an_inout_parameter() {
        let vs = "layout(location=0) in vec3 p;\nvoid main(){gl_Position=vec4(p,1.);}";
        let fs = "struct S{vec3 a;float b[2];};\nout vec4 color;\nfloat two(inout vec3 a,inout float b){\na*=2.;b+=a.x;return b;\n}\nvoid main(){\nS s;s.a=vec3(.1);s.b[1]=0.;\nfor(int i=0;i<2;++i)if(two(s.a,s.b[i])>9.)discard;\ncolor=vec4(s.a,s.b[1]);\n}";
        translate(vs, fs).expect("compiles for Vulkan");
        translate_msl(vs, fs).expect("compiles for Metal");
    }

    #[test]
    fn cube_and_compact_stage_declarations() {
        let vs = "out vec3 uv, n;\nvoid main(){\nuv=vec3(1.);n=vec3(0.);gl_Position=vec4(1.);\n}";
        let fs = "in vec3 n,uv;\nuniform samplerCube sky;\nout vec4 color;\nvoid main(){\ncolor=textureLod(sky,uv+n,0.);\n}";
        let (v, _, _) = texts(&prepare(vs), &prepare(fs), false);
        assert!(v.contains("dui_vk_main();"));
        let vk = translate(vs, fs).unwrap();
        assert_eq!(vk.textures[0].name, "sky");
        assert!(!vk.textures[0].shadow);
        #[cfg(any(test, not(target_os = "android")))]
        assert!(translate_msl(vs, fs).unwrap().fs.contains("texturecube"));
    }

    #[test]
    fn uniforms_with_a_comment_go_in_the_block() {
        let vs = "layout(location=0) in vec3 p;\nuniform mat4 vp; // camera\nvoid main(){gl_Position=vp*vec4(p,1.);}";
        let fs = "uniform vec4 drops; // how strong\nuniform float a, b; // two\nout vec4 color;\nvoid main(){color=drops*a*b;}";
        let vk = translate(vs, fs).expect("compiles for Vulkan");
        assert!(vk.blocks.iter().any(|b| b.get("drops").is_some()));
        #[cfg(any(test, not(target_os = "android")))]
        translate_msl(vs, fs).expect("compiles for Metal");
    }

    #[test]
    fn defines_with_a_value_count_as_defined() {
        let text = preprocess("#version 300 es
#define DUI_SHADOWS 1
#ifndef DUI_SHADOWS
#define DUI_SHADOWS 0
#endif
const int n = DUI_SHADOWS;
");
        assert_eq!(text, "#define DUI_SHADOWS 1
const int n = DUI_SHADOWS;
");
    }

    #[test]
    #[cfg(any(test, not(target_os = "android")))]
    fn a_cached_program_reads_back_as_compiled() {
        let vs = "layout(location=0) in vec3 p;\nuniform mat4 vp;\nvoid main(){gl_Position=vp*vec4(p,1.);}";
        let fs = "uniform vec4 tint;\nout vec4 color;\nvoid main(){color=tint;}";
        let dir = std::env::temp_dir().join(format!("add3d-vk-test-{}", std::process::id()));
        let first = translate_cached(&vs, &fs, Some(&dir), false).expect("compiles");
        let files: Vec<_> = std::fs::read_dir(&dir).expect("written").collect();
        assert_eq!(files.len(), 1);
        let second = translate_cached(&vs, &fs, Some(&dir), false).expect("reads back");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((first.vs, first.fs, first.textures), (second.vs, second.fs, second.textures));
        for (a, b) in first.blocks.iter().zip(&second.blocks) {
            assert_eq!((a.size, &a.members), (b.size, &b.members));
        }
        assert!(Translated::decode(&[1, 2, 3]).is_none());

        let dir = dir.join("msl");
        let first = translate_msl_cached(&vs, &fs, Some(&dir)).expect("compiles for Metal");
        let second = translate_msl_cached(&vs, &fs, Some(&dir)).expect("reads back");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap_or(&dir));
        assert_eq!((first.vs, first.fs, first.vs_entry, first.fs_entry, first.textures), (second.vs, second.fs, second.vs_entry, second.fs_entry, second.textures));
        assert!(TranslatedMsl::decode(&[1, 2, 3]).is_none());
    }

    #[test]
    fn values_land_where_std140_puts_them() {
        // vec3 array: 16 bytes per element; mat3: three 16-byte columns; ints written as ints.
        let arr = Member { offset: 32, int: false, rows: 3, columns: 1, count: 2, stride: 16 };
        let mat = Member { offset: 0, int: false, rows: 3, columns: 3, count: 1, stride: 0 };
        let int = Member { offset: 64, int: true, rows: 1, columns: 1, count: 1, stride: 0 };
        let mut out = vec![0u8; 80];
        write(&mut out, &arr, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        write(&mut out, &int, &[3.0]);
        let f = |at: usize| f32::from_le_bytes(out[at..at + 4].try_into().unwrap());
        assert_eq!([f(32), f(36), f(40), f(48), f(52), f(56)], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(i32::from_le_bytes(out[64..68].try_into().unwrap()), 3);
        let mut m = vec![0u8; 48];
        write(&mut m, &mat, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        let g = |at: usize| f32::from_le_bytes(m[at..at + 4].try_into().unwrap());
        assert_eq!([g(0), g(8), g(16), g(24), g(32), g(40)], [1.0, 3.0, 4.0, 6.0, 7.0, 9.0]);
    }

    #[test]
    fn a_program_shares_its_varyings_and_textures_between_stages() {
        let vs = "#version 300 es\nlayout(location=0) in vec3 a_pos;\nuniform mat4 u_m;\nuniform bool u_on;\nout vec2 v_b;\nout vec3 v_a;\nvoid main() {\n    v_a = a_pos; v_b = a_pos.xy;\n    gl_Position = u_on ? u_m * vec4(a_pos, 1.0) : vec4(0.0);\n}";
        let fs = "#version 300 es\nprecision mediump float;\nin vec3 v_a;\nin vec2 v_b;\nuniform highp sampler2D u_tex;\nuniform vec4 u_color[2];\nout vec4 o_color;\nvoid main() { o_color = texture(u_tex, v_b) * u_color[1] + vec4(v_a, 0.0); }";
        let t = translate(vs, fs).expect("compiles");
        assert!(t.vs.len() > 10 && t.fs.len() > 10);
        // mediump: the fragment values decorated RelaxedPrecision, every instruction still whole.
        let r = relax(&t.fs);
        let decorations = (r.len() - t.fs.len()) / 3;
        assert!(decorations >= 4, "{decorations}");
        let (mut at, mut relaxed) = (5, 0);
        while at < r.len() {
            let (count, op) = ((r[at] >> 16) as usize, r[at] & 0xffff);
            assert!(count > 0 && at + count <= r.len());
            relaxed += usize::from(op == 71 && count == 3 && r[at + 2] == 0);
            at += count;
        }
        assert_eq!(at, r.len());
        assert_eq!(relaxed, decorations);
        assert_eq!(t.textures, vec![Tex { name: "u_tex".into(), binding: 0, shadow: false }]);
        assert_eq!(t.blocks[VS_BLOCK].get("u_m").map(|m| (m.offset, m.columns)), Some((0, 4)));
        assert!(t.blocks[VS_BLOCK].get("u_on").is_some_and(|m| m.int && m.offset == 64));
        assert_eq!(t.blocks[FS_BLOCK].get("u_color").map(|m| (m.count, m.stride)), Some((2, 16)));
        let (text, _) = vulkanize(&preprocess(vs), true, &varyings(&preprocess(vs), &preprocess(fs)), &t.textures, false, &|_| false);
        assert!(text.contains("layout(location = 0) out vec3 v_a;") && text.contains("layout(location = 1) out vec2 v_b;"));
        assert!(text.contains("gl_Position.z = 0.5 * (gl_Position.z + gl_Position.w)"));
    }

    #[test]
    fn an_objects_surface_values_share_one_draw_block() {
        let vs = "#version 300 es\nlayout(location=0) in vec3 a_pos;\nuniform mat4 u_model;\nuniform mat4 u_view_proj;\nuniform bool u_instanced;\nvoid main() { gl_Position = u_instanced ? vec4(0.0) : u_view_proj * u_model * vec4(a_pos, 1.0); }";
        let fs = "#version 300 es\nprecision mediump float;\nuniform vec4 u_color;\nuniform vec3 u_light;\nuniform bool u_instanced;\nout vec4 o_color;\nvoid main() { o_color = u_instanced ? u_color : vec4(u_light, 1.0); }";
        let t = translate(vs, fs).expect("compiles");
        for name in ["u_model", "u_instanced", "u_color"] {
            assert!(t.blocks[DRAW].get(name).is_some(), "{name}");
        }
        assert!(t.blocks[VS_BLOCK].get("u_view_proj").is_some() && t.blocks[VS_BLOCK].get("u_model").is_none());
        assert!(t.blocks[FS_BLOCK].get("u_light").is_some() && t.blocks[FS_BLOCK].get("u_color").is_none());
        // A program that draws no object keeps every value in its stage's block.
        let t = translate(&vs.replace("u_model", "u_m"), fs).expect("compiles");
        assert_eq!(t.blocks[DRAW].size, 0);
        assert!(t.blocks[FS_BLOCK].get("u_color").is_some());
    }
}
