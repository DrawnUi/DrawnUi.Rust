//! The GL ES 3.0 programs of `mod gl` (with their slots and lights) as Vulkan SPIR-V, so every
//! backend but Metal draws from one shader text. A text pass makes the GLSL Vulkan's, then naga
//! compiles it while the app runs (slots are app SkSL: there is no fixed set to compile ahead):
//! - `#ifdef` resolved, object macros expanded (SkSL's type names), precision qualifiers dropped;
//! - loose uniforms into one std140 block per stage (`bool` as `int`), the joints into their own;
//! - `sampler2D` / `sampler2DShadow` split into a texture and a sampler (naga reads no combined
//!   samplers, nor a sampler as a function argument: `dui_eval` takes both parts);
//! - varyings located by name, the color output at location 0;
//! - GL's depth (-1..1) moved into Vulkan's (0..1) at the end of the vertex shader; clip space
//!   stays GL's otherwise (the image comes out bottom-up, as on GL).
//!
//! Set 0: the vertex block (`VS_BLOCK`), the fragment block (`FS_BLOCK`) and the joints (`JOINTS`),
//! dynamic uniform buffers. Set 1: the program's textures, each a texture at an even binding and its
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
/// Metal: the buffer index of the vertex block, the fragment block and the joints, in both stages.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(super) const MSL_BUFFERS: [u8; 3] = [8, 9, 10];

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
    /// The member a GL uniform became.
    pub(super) fn get(&self, name: &str) -> Option<&Member> {
        self.members.get(name).or_else(|| self.members.get(&format!("{name}_b")))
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
#[cfg(any(test, target_os = "android"))]
pub(super) struct Translated {
    pub(super) vs: Vec<u32>,
    pub(super) fs: Vec<u32>,
    pub(super) blocks: [Block; 3],
    pub(super) textures: Vec<Tex>,
}

/// A program for Metal: both stages' MSL and the names of their functions; the blocks and textures
/// as for Vulkan (see the module for where Metal binds them).
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(super) struct TranslatedMsl {
    pub(super) vs: String,
    pub(super) fs: String,
    pub(super) vs_entry: String,
    pub(super) fs_entry: String,
    pub(super) blocks: [Block; 3],
    pub(super) textures: Vec<Tex>,
}

/// The floats as the little-endian bytes a block holds; both the devices this runs on are
/// little-endian, so it is the values as they already lie in memory.
fn bytemuck_le(values: &[f32]) -> &[u8] {
    // SAFETY: `f32` has no padding and no invalid bit pattern, and the slice keeps its lifetime.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast::<u8>(), std::mem::size_of_val(values)) }
}

/// Writes GL-style values (as `glUniform*v`: column-major matrices, packed arrays; ints as floats)
/// into a block's bytes.
pub(super) fn write(out: &mut [u8], m: &Member, values: &[f32]) {
    let per = (m.rows * m.columns).max(1) as usize;
    // The shapes a draw writes most — a float, a vec2, a vec3, a vec4, a mat4 — lie tight in the
    // block, so they go in with one copy instead of an address worked out for every component.
    if !m.int && m.count == 1 && (m.columns == 1 || m.rows == 4) && values.len() <= per {
        let at = m.offset as usize;
        if let Some(dst) = out.get_mut(at..at + values.len() * 4) {
            dst.copy_from_slice(bytemuck_le(values));
        }
        return;
    }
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

/// The GL program `vs` + `fs` for Vulkan; `Err` = the compiler's message.
#[cfg(any(test, target_os = "android"))]
pub(super) fn translate(vs: &str, fs: &str) -> Result<Translated, String> {
    let (vs, fs, textures) = texts(vs, fs, false);
    let (vs, fs) = (parse(&vs, naga::ShaderStage::Vertex)?, parse(&fs, naga::ShaderStage::Fragment)?);
    Ok(Translated { vs: spv(&vs, "vertex")?, fs: spv(&fs, "fragment")?, blocks: blocks(&vs.0, &fs.0), textures })
}

/// The GL program `vs` + `fs` for Metal; `Err` = the compiler's message.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(super) fn translate_msl(vs: &str, fs: &str) -> Result<TranslatedMsl, String> {
    use naga::back::msl;
    let (vs, fs, textures) = texts(vs, fs, true);
    let (vs, fs) = (parse(&vs, naga::ShaderStage::Vertex)?, parse(&fs, naga::ShaderStage::Fragment)?);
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
    Ok(TranslatedMsl { vs: vs_text, fs: fs_text, vs_entry, fs_entry, blocks: blocks_msl(&vs.0, &fs.0), textures })
}

/// Both stages' texts for Vulkan (`metal`: for Metal) and the program's textures.
fn texts(vs: &str, fs: &str, metal: bool) -> (String, String, Vec<Tex>) {
    let (vs, fs) = (preprocess(vs), preprocess(fs));
    let varyings = varyings(&vs, &fs);
    let mut textures: Vec<Tex> = Vec::new();
    for (name, shadow) in samplers(&vs).into_iter().chain(samplers(&fs)) {
        if !textures.iter().any(|t| t.name == name) {
            textures.push(Tex { name, binding: 2 * textures.len() as u32, shadow });
        }
    }
    let vs_text = vulkanize(&vs, true, &varyings, &textures, metal);
    let fs_text = vulkanize(&fs, false, &varyings, &textures, metal);
    (vs_text, fs_text, textures)
}

/// The uniform blocks of set 0 as the two stages declare them.
fn blocks(vs: &naga::Module, fs: &naga::Module) -> [Block; 3] {
    let mut blocks: [Block; 3] = Default::default();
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

/// The uniform blocks as naga's Metal backend really writes them. The backend pads up to each
/// member's offset, but an array it writes tight while still counting it as the std140 stride the
/// GLSL front end gave it: after `float u_shadow_bias[2]` the struct on the GPU runs 48 bytes
/// below where the module says, and everything the app wrote past that point reads as zero. So
/// each block is walked here the way the backend writes it, and the app writes by these offsets.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
fn blocks_msl(vs: &naga::Module, fs: &naga::Module) -> [Block; 3] {
    let mut blocks: [Block; 3] = Default::default();
    for module in [vs, fs] {
        for (_, var) in module.global_variables.iter() {
            let (naga::AddressSpace::Uniform, Some(binding)) = (var.space, var.binding.as_ref()) else { continue };
            let naga::TypeInner::Struct { members, span } = &module.types[var.ty].inner else { continue };
            let Some(block) = blocks.get_mut(binding.binding as usize) else { continue };
            // `at` is where the member lands in the struct the backend writes; `told` is where the
            // backend believes it ended, which is what its padding is measured from.
            let (mut at, mut told, mut most) = (0u32, 0u32, 1u32);
            for (i, m) in members.iter().enumerate() {
                at += m.offset.saturating_sub(told);
                let counted = m.offset + counted_size(module, m.ty);
                // A vec3 is `packed_float3` (four-byte aligned, twelve long) when the member after it
                // is tight against it, and `float3` (sixteen and sixteen) when it is not, which the
                // backend counts as four more than it declared.
                let next = members.get(i + 1).map_or(*span, |n| n.offset);
                let tri = matches!(&module.types[m.ty].inner, naga::TypeInner::Vector { size: naga::VectorSize::Tri, scalar } if matches!(scalar.width, 2 | 4));
                let loose = tri && next != counted;
                let (align, bytes) = msl_layout(module, m.ty);
                // Past the padding naga writes itself, the Metal compiler aligns the member: a
                // `packed_float3` to four, everything else to what its type asks for.
                let align = if tri && !loose { 4 } else { align };
                at = at.div_ceil(align) * align;
                most = most.max(align);
                if let (Some(name), Some(member)) = (m.name.as_ref(), member_msl(module, m.ty, at)) {
                    block.members.insert(name.clone(), member);
                }
                at += bytes + if loose { 4 } else { 0 };
                told = counted + if loose { 4 } else { 0 };
            }
            block.size = (at + span.saturating_sub(told)).div_ceil(most) * most;
        }
    }
    blocks
}

/// Where the values of a uniform sit in the struct the Metal backend writes.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
fn member_msl(module: &naga::Module, ty: naga::Handle<naga::Type>, offset: u32) -> Option<Member> {
    match &module.types[ty].inner {
        naga::TypeInner::Array { base, size: naga::ArraySize::Constant(n), .. } => {
            let element = member_msl(module, *base, offset)?;
            let (align, bytes) = msl_layout(module, *base);
            Some(Member { count: n.get(), stride: bytes.div_ceil(align) * align, ..element })
        }
        _ => member(module, ty, offset),
    }
}

/// The bytes naga counts a type as taking when it measures a struct, which for an array is the
/// std140 stride times the count — more than the backend then writes.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
fn counted_size(module: &naga::Module, ty: naga::Handle<naga::Type>) -> u32 {
    match &module.types[ty].inner {
        naga::TypeInner::Array { size: naga::ArraySize::Constant(n), stride, .. } => stride * n.get(),
        naga::TypeInner::Struct { span, .. } => *span,
        _ => msl_layout(module, ty).1,
    }
}

/// What the Metal backend gives a type: what it aligns to, and the bytes it fills. A `vec3` fills
/// twelve, as `packed_float3`; a matrix's columns are its rows rounded up to a power of two, so
/// sixteen bytes apart for three or four rows, which is what `write` lays its columns out at.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
fn msl_layout(module: &naga::Module, ty: naga::Handle<naga::Type>) -> (u32, u32) {
    let vector = |n: u32, width: u32| ((if n == 3 { 4 } else { n }) * width, n * width);
    match &module.types[ty].inner {
        naga::TypeInner::Scalar(s) => (s.width as u32, s.width as u32),
        naga::TypeInner::Vector { size, scalar } => vector(*size as u32, scalar.width as u32),
        naga::TypeInner::Matrix { columns, rows, scalar } => {
            let align = vector(*rows as u32, scalar.width as u32).0;
            (align, align * *columns as u32)
        }
        naga::TypeInner::Array { base, size: naga::ArraySize::Constant(n), .. } => {
            let (align, bytes) = msl_layout(module, *base);
            (align, bytes.div_ceil(align) * align * n.get())
        }
        naga::TypeInner::Struct { members, span } => (members.iter().map(|m| msl_layout(module, m.ty).0).max().unwrap_or(1), *span),
        _ => (1, 0),
    }
}

/// One stage's Vulkan GLSL parsed and validated.
fn parse(text: &str, stage: naga::ShaderStage) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
    let kind = if stage == naga::ShaderStage::Vertex { "vertex" } else { "fragment" };
    let module = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(stage), text)
        .map_err(|e| format!("{kind} shader: {}", e.emit_to_string(text)))?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| format!("{kind} shader: {}", e.emit_to_string(text)))?;
    Ok((module, info))
}

#[cfg(any(test, target_os = "android"))]
fn spv((module, info): &(naga::Module, naga::valid::ModuleInfo), kind: &str) -> Result<Vec<u32>, String> {
    // No coordinate adjustment: the text already says what Vulkan should do.
    let options = naga::back::spv::Options { lang_version: (1, 0), flags: naga::back::spv::WriterFlags::empty(), ..Default::default() };
    naga::back::spv::write_vec(module, info, &options, None).map_err(|e| format!("{kind} shader: {e}"))
}

/// `#ifdef` / `#ifndef` / `#else` / `#endif` of names defined without a value resolved; `#version`
/// and `precision` lines dropped. Other lines (valued macros included) stay.
fn preprocess(src: &str) -> String {
    let mut defined: HashSet<&str> = HashSet::new();
    // Per open block: (the block around it is on, this branch is on).
    let mut stack: Vec<(bool, bool)> = Vec::new();
    let mut out = String::new();
    for line in src.lines() {
        let t = line.trim();
        let on = stack.last().is_none_or(|s| s.0 && s.1);
        if let Some(n) = t.strip_prefix("#ifdef ") {
            stack.push((on, defined.contains(n.trim())));
            continue;
        }
        if let Some(n) = t.strip_prefix("#ifndef ") {
            stack.push((on, !defined.contains(n.trim())));
            continue;
        }
        if t == "#else" {
            if let Some(s) = stack.last_mut() {
                s.1 = !s.1;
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
            if let (Some(name), None) = (parts.next(), parts.next())
                && !name.contains('(')
            {
                defined.insert(name);
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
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
        .filter(|(ty, _)| matches!(*ty, "sampler2D" | "sampler2DShadow"))
        .map(|(ty, name)| (name.to_string(), ty == "sampler2DShadow"))
        .collect()
}

/// Locations of the varyings: the vertex outputs and fragment inputs, by sorted name.
fn varyings(vs: &str, fs: &str) -> BTreeMap<String, u32> {
    let names = |src: &str, q: &str| -> Vec<String> { src.lines().filter_map(|l| declaration(l.trim(), q)).map(|(_, n)| n.to_string()).collect() };
    let mut all = names(vs, "out ");
    all.extend(names(fs, "in "));
    all.sort();
    all.dedup();
    all.into_iter().enumerate().map(|(i, n)| (n, i as u32)).collect()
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
fn vulkanize(src: &str, vertex: bool, varyings: &BTreeMap<String, u32>, textures: &[Tex], metal: bool) -> String {
    let mut macros: HashMap<String, String> = ["highp", "mediump", "lowp"].iter().map(|w| (w.to_string(), String::new())).collect();
    let (mut block, mut joints, mut body) = (String::new(), String::new(), String::new());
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
                "sampler2D" | "sampler2DShadow" => {
                    let b = textures.iter().find(|x| x.name == name).map_or(0, |x| x.binding);
                    let sampler = if ty == "sampler2D" { "sampler" } else { "samplerShadow" };
                    body.push_str(&format!("layout(set = 1, binding = {b}) uniform texture2D {name}_t;\nlayout(set = 1, binding = {}) uniform {sampler} {name}_s;\n", b + 1));
                    macros.insert(name.to_string(), format!("{ty}({name}_t, {name}_s)"));
                }
                "bool" => {
                    block.push_str(&format!("    int {name}_b;\n"));
                    macros.insert(name.to_string(), format!("({name}_b != 0)"));
                }
                _ if name == "u_joints" => joints.push_str(&format!("    {decl}\n")),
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
            let (_, name) = declaration(t, q)?;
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
        if vertex && t == "void main() {" {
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
    out.push_str(&body);
    if wrapped {
        // Metal's first row is clip y = +1, GL's and Vulkan's (as drawn here) y = -1.
        let flip = if metal { "    gl_Position.y = -gl_Position.y;\n" } else { "" };
        out.push_str(&format!("void main() {{\n    dui_vk_main();\n    gl_Position.z = 0.5 * (gl_Position.z + gl_Position.w);\n{flip}}}\n"));
    }
    out
}

/// `translate`, kept in `dir` by a hash of the texts and of this translator: a second launch reads
/// the program instead of compiling it. `None` = no cache. A file that does not read back is
/// compiled again and written over.
#[cfg(any(test, target_os = "android"))]
pub(super) fn translate_cached(vs: &str, fs: &str, dir: Option<&std::path::Path>) -> Result<Translated, String> {
    let Some(dir) = dir else { return translate(vs, fs) };
    let path = dir.join(format!("{}.spv", cache_name(vs, fs)));
    if let Some(t) = std::fs::read(&path).ok().and_then(|b| Translated::decode(&b)) {
        return Ok(t);
    }
    let t = translate(vs, fs)?;
    write_file(&path, &t.encode());
    Ok(t)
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

#[cfg(any(test, target_os = "android"))]
impl Translated {
    const MAGIC: u32 = 0x5649_5544; // "DUIV"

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

#[cfg(any(test, target_os = "macos", target_os = "ios"))]
impl TranslatedMsl {
    const MAGIC: u32 = 0x4d49_5544; // "DUIM"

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

/// `translate_msl`, kept in `dir` as `translate_cached` keeps the Vulkan program.
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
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
fn encode_layout(out: &mut Vec<u8>, blocks: &[Block; 3], textures: &[Tex]) {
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
    #[cfg(any(test, target_os = "android"))] // only the SPIR-V side reads the modules back
    fn words(&mut self) -> Option<Vec<u32>> {
        let n = self.u()? as usize;
        (n <= self.0.len() / 4).then_some(())?;
        (0..n).map(|_| self.u()).collect()
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn layout(&mut self) -> Option<([Block; 3], Vec<Tex>)> {
        let mut blocks: [Block; 3] = Default::default();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cached_program_reads_back_as_compiled() {
        let (vs, fs, _) = super::super::programs::slot_texts(&Default::default());
        let dir = std::env::temp_dir().join(format!("add3d-vk-test-{}", std::process::id()));
        let first = translate_cached(&vs, &fs, Some(&dir)).expect("compiles");
        let files: Vec<_> = std::fs::read_dir(&dir).expect("written").collect();
        assert_eq!(files.len(), 1);
        let second = translate_cached(&vs, &fs, Some(&dir)).expect("reads back");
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
        assert_eq!(t.textures, vec![Tex { name: "u_tex".into(), binding: 0, shadow: false }]);
        assert_eq!(t.blocks[VS_BLOCK].get("u_m").map(|m| (m.offset, m.columns)), Some((0, 4)));
        assert!(t.blocks[VS_BLOCK].get("u_on").is_some_and(|m| m.int && m.offset == 64));
        assert_eq!(t.blocks[FS_BLOCK].get("u_color").map(|m| (m.count, m.stride)), Some((2, 16)));
        let text = vulkanize(&preprocess(vs), true, &varyings(&preprocess(vs), &preprocess(fs)), &t.textures, false);
        assert!(text.contains("layout(location = 0) out vec3 v_a;") && text.contains("layout(location = 1) out vec2 v_b;"));
        assert!(text.contains("gl_Position.z = 0.5 * (gl_Position.z + gl_Position.w)"));
    }

    #[test]
    fn metal_uniforms_land_where_the_backend_puts_them() {
        // naga's Metal backend pads up to the offset each member was given, then writes an array
        // tight while still counting it at the std140 stride, and a `vec3` it counts four bytes
        // longer than the `packed_float3` it writes. On top of that the Metal compiler aligns each
        // member itself. Every uniform after an array or a vec3 therefore sits somewhere the module
        // does not say, and `blocks_msl` has to arrive at the same place the GPU does.
        let vs = "#version 300 es\nlayout(location=0) in vec3 a_pos;\nuniform mat4 u_m;\nvoid main() { gl_Position = u_m * vec4(a_pos, 1.0); }";
        let fs = "#version 300 es\nprecision highp float;\nuniform float u_bias[2];\nuniform vec3 u_tint;\nuniform vec2 u_size;\nuniform int u_count[2];\nuniform float u_last;\nout vec4 o_color;\nvoid main() { o_color = vec4(u_tint * (u_bias[0] + u_bias[1] + u_last), u_size.x + float(u_count[0] + u_count[1])); }";
        let t = translate_msl(vs, fs).expect("compiles for Metal");
        // The struct the backend wrote, which the offsets below are the C layout of:
        //   type_2 u_bias;          two floats tight, four each      0
        //   metal::float3 u_tint;   aligned to sixteen              16
        //   metal::float2 u_size;                                   32
        //   char _pad3[8];
        //   type_7 u_count;         two ints tight                  48
        //   float u_last;                                           56
        //   char _pad5[12];                                         size 80
        let b = &t.blocks[FS_BLOCK];
        let at = |name: &str| b.get(name).map(|m| (m.offset, m.stride));
        assert!(t.fs.contains("float inner[2];") && t.fs.contains("int inner[2];"), "the backend writes both arrays tight");
        assert_eq!(at("u_bias"), Some((0, 4)), "a float array is tight, not std140's sixteen a step");
        assert_eq!(at("u_tint"), Some((16, 0)), "a vec3 after it, at the sixteen Metal aligns it to");
        assert_eq!(at("u_size"), Some((32, 0)));
        assert_eq!(at("u_count"), Some((48, 4)));
        assert_eq!(at("u_last"), Some((56, 0)));
        assert_eq!(b.size, 80);
    }
}
