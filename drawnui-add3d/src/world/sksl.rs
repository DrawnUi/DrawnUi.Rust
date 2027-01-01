//! Materials of a World3D written in SkSL alone (`Material3D::shader`). The app's texts hold
//! functions with fixed names (`surface`, `light`, `mirror`, `added`, `finish`, `vertex`, `place`);
//! the stage around them is the library's: the standard one with calls at its places for a lit
//! material, a short one for an unlit material. What comes out is a stage text like any other, so
//! variants, warm-up, the Vulkan and Metal translations and shader packs take it as they are.
use super::gpu;
use super::{Material3D, Shading};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// What the library calls, in the order of `Hook`.
const HOOKS: [&str; 7] = ["surface", "light", "mirror", "added", "finish", "vertex", "place"];
const SURFACE: usize = 0;
const LIGHT: usize = 1;
const MIRROR: usize = 2;
const ADDED: usize = 3;
const FINISH: usize = 4;
const VERTEX: usize = 5;
const PLACE: usize = 6;

const STRUCTS: &str = include_str!("material.sksl");
/// Shared SkSL an app's text may call, with the line that brings it into a stage.
const SHARED: [(&str, &str); 3] = [
    ("//!include world/reflection.sksl", include_str!("reflection.sksl")),
    ("//!include world/wetness.sksl", include_str!("wetness.sksl")),
    ("//!include world/clearcoat.sksl", include_str!("clearcoat.sksl")),
];

/// The inputs a text declares as uniforms, and what they are in the stage of a surface and of a
/// vertex ("" = not there).
const INPUTS: [(&str, &str, &str, &str); 17] = [
    ("iPosition", "float3", "P", ""),
    ("iNormal", "float3", "dui_normal", ""),
    ("iSide", "float", "dui_side", ""),
    ("iViewDirection", "float3", "dui_view", ""),
    ("iUV", "float2", "UV", "uv"),
    ("iColor", "float4", "C", "color"),
    ("iData", "float4", "D", "instanceData"),
    ("iAttribute0", "float4", "A", "attribute0"),
    ("iCustom", "float4", "dui_custom", ""),
    ("iLightField", "float4", "dui_field", ""),
    ("iFragCoord", "float4", "gl_FragCoord", ""),
    ("iEye", "float3", "eye", "eye"),
    ("iSun", "float3", "sun", "sun"),
    ("iSunColor", "float3", "sunColor", "sunColor"),
    ("iSkyLight", "float3", "skyLight", "skyLight"),
    ("iTime", "float", "time", "time"),
    ("iModel", "float4x4", "", "model"),
];

/// Names that are free in SkSL and taken in GLSL.
const TAKEN: [&str; 40] = [
    "active", "asm", "cast", "centroid", "class", "common", "default", "double", "enum", "extern", "external", "filter", "fixed", "flat", "goto",
    "input", "interface", "invariant", "long", "namespace", "noinline", "output", "packed", "partition", "patch", "precise", "public", "sample",
    "shared", "short", "sizeof", "smooth", "static", "superp", "template", "texture", "typedef", "union", "using", "volatile",
];

/// A World3D material's own look, written in SkSL: the same text on OpenGL, WebGL2, Vulkan and
/// Metal. Settings, pictures and scene values stay where they are (`Material3D::uniforms`,
/// `Material3D::textures`, `World3D::scene_uniforms`) and are read by declaring them
/// (`uniform float4 tint;`, `uniform shader waves;`). Pictures count from 0 to 1 here:
/// `waves.eval(uv)`, not in pixels as in a 2D effect.
///
/// ```
/// use drawnui_add3d::world::{Blend, Material3D, MaterialShader3D, Shading};
/// let glow = Material3D {
///     shading: Shading::Unlit,
///     blend: Blend::Additive,
///     shader: Some(MaterialShader3D::new(["
///         uniform float2 iUV;
///         void surface(inout Surface3D s) {
///             float2 p = iUV * 2. - 1.;
///             s.color = float3(1., .5, .1) * exp(-6. * dot(p, p));
///         }"])),
///     ..Default::default()
/// };
/// glow.shader.unwrap().check().unwrap();
/// ```
#[derive(Clone, Debug)]
pub struct MaterialShader3D {
    /// The texts in order, each with the picture it depends on.
    texts: Vec<(Cow<'static, str>, Option<String>)>,
    fixed: BTreeMap<String, String>,
    raw: bool,
    /// Which hooks the texts have, a bit each, and the pictures they read.
    hooks: u32,
    pictures: Vec<String>,
    /// The stages made last, for what (`Asked`).
    made: RefCell<Vec<(Asked, Result<Stages, ()>)>>,
}

/// What the stages depend on besides the texts: the base fragment text, lit or not, with a base
/// picture or not, and the pictures the texts read that are set, a bit each.
type Asked = (usize, bool, bool, u64);
/// Vertex and fragment text.
type Stages = (&'static str, &'static str);

impl PartialEq for MaterialShader3D {
    fn eq(&self, other: &Self) -> bool {
        self.texts == other.texts && self.fixed == other.fixed && self.raw == other.raw
    }
}

/// A value `MaterialShader3D::fixed` builds into the program.
pub trait FixedValue {
    fn sksl(self) -> String;
}

impl FixedValue for bool {
    fn sksl(self) -> String {
        self.to_string()
    }
}

impl FixedValue for i32 {
    fn sksl(self) -> String {
        self.to_string()
    }
}

impl FixedValue for f32 {
    fn sksl(self) -> String {
        format!("{self:?}")
    }
}

impl MaterialShader3D {
    /// The texts are read as one: they share helper functions and uniforms. Only the hooks may
    /// repeat, and run in this order.
    pub fn new<T: Into<Cow<'static, str>>>(texts: impl IntoIterator<Item = T>) -> Self {
        let mut me = Self { texts: Vec::new(), fixed: BTreeMap::new(), raw: false, hooks: 0, pictures: Vec::new(), made: RefCell::new(Vec::new()) };
        for text in texts {
            me = me.with(text);
        }
        me
    }

    /// One more text, after the ones before.
    pub fn with(self, text: impl Into<Cow<'static, str>>) -> Self {
        self.add(text.into(), None)
    }

    /// One more text that is there only while the material has this picture: taken off, neither
    /// its code nor its reads are in the program.
    pub fn when(self, picture: &str, text: impl Into<Cow<'static, str>>) -> Self {
        self.add(text.into(), Some(picture.to_string()))
    }

    fn add(mut self, text: Cow<'static, str>, when: Option<String>) -> Self {
        for item in items(&text) {
            if item.kind == Kind::Function
                && item.body
                && let Some(i) = HOOKS.iter().position(|h| *h == item.name)
            {
                self.hooks |= 1 << i;
            }
            if let Kind::Uniform(ty, _) = &item.kind
                && ty == "shader"
                && !self.pictures.contains(&item.name)
            {
                self.pictures.push(item.name.clone());
            }
        }
        if let Some(p) = &when
            && !self.pictures.contains(p)
        {
            self.pictures.push(p.clone());
        }
        self.texts.push((text, when));
        self.made.take();
        self
    }

    /// Gives `const bool NAME = false;` (or a number) of the texts another value: what it turns off
    /// is not in the program. One text can then serve several materials.
    pub fn fixed(mut self, name: &str, value: impl FixedValue) -> Self {
        self.fixed.insert(name.to_string(), value.sksl());
        self.made.take();
        self
    }

    /// An unlit material's color and alpha go out exactly as `surface` sets them: no haze, no
    /// display encoding, no multiplying by alpha.
    pub fn raw(mut self) -> Self {
        self.raw = true;
        self.made.take();
        self
    }

    /// Whether the texts compile, with the reason, the text's number (from 1) and its line.
    /// A world draws the plain surface for texts that do not, and logs the reason once.
    pub fn check(&self) -> Result<(), String> {
        // With every picture, and with none: a text of `when` is checked alone with the others.
        for set in [u64::MAX, 0] {
            self.compile(set)?;
        }
        let unlit = self.stages_of(gpu::standard(), false, true, u64::MAX).and_then(|_| self.stages_of(gpu::standard(), false, false, 0));
        let lit = self.stages_of(gpu::standard(), true, true, u64::MAX).and_then(|_| self.stages_of(gpu::standard(), true, true, 0));
        // Texts for a lit material need not fit an unlit one, and the other way round.
        lit.or(unlit).map(|_| ())
    }

    /// The surface moves, or its depth does: what the library knows of the mesh alone does not hold.
    pub(crate) fn moves(&self) -> bool {
        self.hooks & (1 << VERTEX | 1 << PLACE) != 0
    }

    /// The stages for a material: `None` = the plain ones (the texts do not compile, said once).
    pub(crate) fn stages(&self, m: &Material3D, base: &'static str) -> Option<Stages> {
        let set = self.pictures.iter().take(64).enumerate().filter(|(_, p)| m.textures.contains_key(*p)).fold(0, |all, (i, _)| all | 1 << i);
        let asked = (base.as_ptr() as usize, m.shading != Shading::Unlit, m.textures.contains_key("baseMap"), set);
        if let Some((_, made)) = self.made.borrow().iter().find(|(a, _)| *a == asked) {
            return made.ok();
        }
        let both = m.fragment.is_some() || m.vertex.is_some() && self.moves();
        let made = if both { Err("the material has `vertex` or `fragment` too: one of them only".into()) } else { self.compile(set) };
        let made = made.and_then(|()| self.stages_of(base, asked.1, asked.2, set)).map_err(|why| {
            crate::log_failure(&format!("Add3D World3D: a material's SkSL is not used, its plain surface is drawn: {why}"));
        });
        self.made.borrow_mut().push((asked, made));
        made.ok()
    }

    fn has(&self, set: u64, picture: &str) -> bool {
        self.pictures.iter().position(|p| p == picture).is_some_and(|i| i < 64 && set >> i & 1 == 1)
    }

    /// The texts of this set of pictures, with their number in the list.
    fn used(&self, set: u64) -> Vec<(usize, &str)> {
        let on = |when: &Option<String>| when.as_ref().is_none_or(|p| self.has(set, p));
        self.texts.iter().enumerate().filter(|(_, (_, when))| on(when)).map(|(i, (t, _))| (i, &**t)).collect()
    }

    /// What Skia's compiler is given: the texts of this set as one effect. With the lines before the
    /// texts, and the line each text starts at after them.
    pub(crate) fn effect(&self, set: u64) -> (String, usize, Vec<(usize, usize)>) {
        let (mut head, mut body) = (STRUCTS.to_string() + &SHARED.map(|(_, t)| t).concat(), String::new());
        let mut calls = String::new();
        let mut declared = BTreeSet::new();
        // Where each text starts in `body`, in lines.
        let mut starts = Vec::new();
        for (n, text) in self.used(set) {
            let mut own = text.to_string();
            for item in items(text).iter().rev() {
                match &item.kind {
                    Kind::Uniform(ty, array) => {
                        if declared.insert(item.name.clone()) {
                            head.push_str(&format!("uniform {ty} {}{array};\n", item.name));
                        }
                        blank(&mut own, item.start, item.end);
                    }
                    // Hooks may repeat.
                    Kind::Function if HOOKS.contains(&item.name.as_str()) => {
                        own.insert_str(item.at + item.name.len(), &format!("_{n}"));
                        let with = ["s", "s,l", "s,l,m", "s,l,c", "s,l,c", "v", "c,q"][HOOKS.iter().position(|h| *h == item.name).unwrap_or(0)];
                        calls.push_str(&format!("{}_{n}({with});", item.name));
                    }
                    _ => {}
                }
            }
            starts.push((body.lines().count(), n));
            body.push_str(&own);
            body.push('\n');
        }
        let before = head.lines().count();
        let text = format!("{head}{body}half4 main(float2 p) {{ Surface3D s; Light3D l; Mirror3D m; Vertex3D v; float3 c = float3(0.); float4 q = float4(0.); {calls} return half4(1.); }}\n");
        (text, before, starts)
    }

    /// Skia's message about `effect`, its lines named as the lines of the app's texts.
    pub(crate) fn told(&self, set: u64, log: &str) -> String {
        let (_, before, starts) = self.effect(set);
        let mut out = String::new();
        for line in log.lines() {
            let at = line.strip_prefix("error: ").and_then(|r| r.split_once(": ")).and_then(|(l, why)| Some((l.parse::<usize>().ok()?, why)));
            match at.filter(|(l, _)| *l > before) {
                Some((l, why)) => {
                    let l = l - before - 1;
                    let (start, n) = starts.iter().rev().find(|(s, _)| *s <= l).copied().unwrap_or_default();
                    out.push_str(&format!("text {}, line {}: {why}\n", n + 1, l - start + 1));
                }
                None => out.push_str(&format!("{line}\n")),
            }
        }
        out.trim_end().to_string()
    }

    /// Skia's own SkSL compiler reads the texts, as it reads a 2D effect.
    #[cfg(not(feature = "net-world"))]
    fn compile(&self, set: u64) -> Result<(), String> {
        drawnui::skia::RuntimeEffect::make_for_shader(self.effect(set).0, None).map(|_| ()).map_err(|log| self.told(set, &log))
    }

    /// The native library of DrawnUI for .NET has no Skia: the app's SkiaSharp checks `effect`
    /// (`dui_material_shader_text_v1`).
    #[cfg(feature = "net-world")]
    fn compile(&self, _set: u64) -> Result<(), String> {
        Ok(())
    }

    fn stages_of(&self, base: &'static str, lit: bool, base_map: bool, set: u64) -> Result<Stages, String> {
        let app = App::read(self, set)?;
        if lit && self.raw {
            return Err("raw() is for an Unlit material: a lit surface goes through the library's light and haze".into());
        }
        let vs = if app.calls[VERTEX].is_empty() && app.calls[PLACE].is_empty() { gpu::standard_vertex() } else { app.vertex()? };
        let custom = vs != gpu::standard_vertex() && !app.calls[VERTEX].is_empty();
        let fs = match lit {
            _ if app.calls[..VERTEX].iter().all(Vec::is_empty) => base,
            true => keep(app.lit(base, custom)?),
            false => keep(app.unlit(base, custom, self.raw, base_map)?),
        };
        Ok((vs, fs))
    }
}

/// Every text once, for the life of the app, as the programs' keys want it.
fn keep(text: String) -> &'static str {
    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = kept.get(text.as_str()) {
        return t;
    }
    let t: &'static str = Box::leak(text.into_boxed_str());
    kept.insert(t);
    t
}

/// The skinned version of each vertex text made here, by address: without and with motion.
static SKINNED: Mutex<BTreeMap<usize, Stages>> = Mutex::new(BTreeMap::new());

/// The vertex text with these hooks for a skinned mesh.
pub(crate) fn skinned_vertex(vs: &'static str, motion: bool) -> Option<&'static str> {
    let all = SKINNED.lock().unwrap_or_else(|e| e.into_inner());
    all.get(&(vs.as_ptr() as usize)).map(|(still, moving)| if motion { *moving } else { *still })
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// Type and `[n]`.
    Uniform(String, String),
    Function,
    Constant,
    Struct,
}

/// One top-level item of a text.
#[derive(Clone, Debug)]
struct Item {
    kind: Kind,
    name: String,
    start: usize,
    end: usize,
    /// Where its name is written.
    at: usize,
    /// It has a `{ }`: a function without one only says that it comes later.
    body: bool,
}

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// A text with its comments blanked, lines and places kept.
fn bare(text: &str) -> String {
    let mut out = text.as_bytes().to_vec();
    let mut i = 0;
    while i + 1 < out.len() {
        let end = match (out[i], out[i + 1]) {
            (b'/', b'/') => text[i..].find('\n').map_or(text.len(), |n| i + n),
            (b'/', b'*') => text[i + 2..].find("*/").map_or(text.len(), |n| i + n + 4),
            _ => {
                i += 1;
                continue;
            }
        };
        for b in &mut out[i..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
        i = end;
    }
    String::from_utf8(out).unwrap_or_default()
}

fn blank(text: &mut String, start: usize, end: usize) {
    let lines = "\n".repeat(text[start..end].matches('\n').count());
    // Spaces in front: the places after it stay.
    text.replace_range(start..end, &format!("{}{lines}", " ".repeat(end - start - lines.len())));
}

/// The top-level items of a text. What does not read as one is left to the compiler to refuse.
fn items(text: &str) -> Vec<Item> {
    let code = bare(text);
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let (mut depth, mut start, mut open) = (0i32, 0, None);
    for i in 0..bytes.len() {
        let end = match bytes[i] {
            b'{' | b'(' | b'[' => {
                if depth == 0 && bytes[i] == b'{' {
                    open = Some(i);
                }
                depth += 1;
                continue;
            }
            b')' | b']' => {
                depth -= 1;
                continue;
            }
            b'}' => {
                depth -= 1;
                // A struct, or a constant made of braces, ends at its `;`.
                depth == 0 && !code[start..i].trim_start().starts_with("struct")
            }
            b';' => depth == 0,
            _ => continue,
        };
        if !end {
            continue;
        }
        let first = start + code[start..=i].len() - code[start..=i].trim_start().len();
        item(&code, first, i + 1, open.take(), &mut out);
        start = i + 1;
    }
    out
}

fn item(code: &str, start: usize, end: usize, open: Option<usize>, out: &mut Vec<Item>) {
    let text = &code[start..end];
    let head = &code[start..open.unwrap_or(end)];
    if let Some(rest) = text.strip_prefix("uniform").filter(|r| r.starts_with(char::is_whitespace)) {
        let rest = rest.trim().trim_end_matches(';');
        let (ty, names) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        for one in names.split(',') {
            let one: String = one.split_whitespace().collect();
            let cut = one.find('[').unwrap_or(one.len());
            out.push(Item { kind: Kind::Uniform(ty.to_string(), one[cut..].to_string()), name: one[..cut].to_string(), start, end, at: start, body: false });
        }
        return;
    }
    let (kind, cut) = match (text.starts_with("struct"), head.find('('), head.find('=')) {
        (true, ..) => (Kind::Struct, head.trim_end().len()),
        (_, Some(p), e) if e.is_none_or(|e| p < e) => (Kind::Function, p),
        (_, _, Some(e)) => (Kind::Constant, head[..e].find('[').unwrap_or(e)),
        _ => return,
    };
    let named = head[..cut].trim_end();
    let from = named.bytes().rposition(|c| !word(c)).map_or(0, |i| i + 1);
    out.push(Item { kind, name: named[from..].to_string(), start, end, at: start + from, body: open.is_some() });
}

/// The words of a text, each once.
fn words_of(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect()
}

/// `text` with whole words put in place of others. `field`: a word after a dot too.
fn replaced(text: &str, field: bool, with: &dyn Fn(&str) -> Option<String>) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (String::with_capacity(text.len()), 0);
    while i < bytes.len() {
        if !word(bytes[i]) {
            let next = bytes[i..].iter().position(|c| word(*c)).map_or(bytes.len(), |n| i + n);
            out.push_str(&text[i..next]);
            i = next;
            continue;
        }
        let end = bytes[i..].iter().position(|c| !word(*c)).map_or(bytes.len(), |n| i + n);
        let after_dot = i > 0 && bytes[i - 1] == b'.' && !bytes[i].is_ascii_digit();
        match with(&text[i..end]).filter(|_| field || !after_dot) {
            Some(new) => out.push_str(&new),
            None => out.push_str(&text[i..end]),
        }
        i = end;
    }
    out
}

/// The closing bracket of the one at `open`.
fn closing(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in text.bytes().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The app's texts taken apart.
struct App {
    /// Functions, constants and structs in order: name, GLSL text.
    items: Vec<(String, String)>,
    /// Uniforms: type, `[n]`.
    uniforms: BTreeMap<String, (String, String)>,
    /// Pictures the material has.
    pictures: BTreeSet<String>,
    /// Per hook, the functions to call in order.
    calls: [Vec<String>; 7],
}

impl App {
    fn read(shader: &MaterialShader3D, set: u64) -> Result<App, String> {
        let mut me = App { items: Vec::new(), uniforms: BTreeMap::new(), pictures: BTreeSet::new(), calls: Default::default() };
        let mut left: BTreeSet<&str> = shader.fixed.keys().map(String::as_str).collect();
        for (n, text) in shader.used(set) {
            let code = bare(text);
            let own = items(text);
            let line = |at: usize| format!("text {}, line {}", n + 1, code[..at].matches('\n').count() + 1);
            for item in &own {
                let Kind::Uniform(ty, array) = &item.kind else { continue };
                let value = (ty.clone(), array.clone());
                if TAKEN.contains(&item.name.as_str()) {
                    return Err(format!("{}: {} is a word of GLSL: give the uniform another name", line(item.start), item.name));
                }
                if let Some((_, want, ..)) = INPUTS.iter().find(|i| i.0 == item.name)
                    && (ty != want || !array.is_empty())
                {
                    return Err(format!("{}: {} is a {want}", line(item.start), item.name));
                }
                match me.uniforms.get(&item.name) {
                    Some(before) if *before != value => {
                        return Err(format!("{}: uniform {} has another type in an earlier text", line(item.start), item.name));
                    }
                    _ => me.uniforms.insert(item.name.clone(), value),
                };
                if ty == "shader" && shader.has(set, &item.name) {
                    me.pictures.insert(item.name.clone());
                }
            }
            for item in &own {
                let mut body = code[item.start..item.end].to_string();
                let mut name = if TAKEN.contains(&item.name.as_str()) { format!("app_{}", item.name) } else { item.name.clone() };
                match item.kind {
                    Kind::Uniform(..) => continue,
                    Kind::Constant => {
                        if let Some(value) = shader.fixed.get(&item.name) {
                            left.remove(item.name.as_str());
                            let from = body.find('=').unwrap_or(0);
                            body = format!("{}= {value};", &body[..from]);
                        }
                    }
                    Kind::Function => {
                        if let Some(hook) = HOOKS.iter().position(|h| *h == item.name) {
                            name = format!("dui_{}_{n}", item.name);
                            let at = item.at - item.start;
                            body.replace_range(at..at + item.name.len(), &name);
                            if item.body {
                                me.calls[hook].push(name.clone());
                            }
                        }
                    }
                    Kind::Struct => {}
                }
                let body = reads(&body, &me).map_err(|(at, why)| format!("{}: {why}", line(item.start + at)))?;
                me.items.push((name, body));
            }
        }
        match left.first() {
            Some(name) => Err(format!("fixed(\"{name}\"): the texts have no constant of this name")),
            None => Ok(me),
        }
    }

    /// The code `hooks` need in a stage: the app's functions they reach and the uniforms those
    /// read, in GLSL. `stage` = the library's text, whose names stay its own; `whole` = the stage
    /// has all of it, so its uniforms are declared. `vertex`: the vertex stage's inputs.
    fn code(&self, hooks: std::ops::Range<usize>, stage: &str, whole: bool, vertex: bool, custom: bool) -> Result<(String, BTreeSet<String>), String> {
        let mut need: BTreeSet<&str> = self.calls[hooks].iter().flatten().map(String::as_str).collect();
        // One line may make several constants; an unused one costs nothing.
        need.extend(self.items.iter().filter(|(_, body)| body.starts_with("const")).map(|(n, _)| n.as_str()));
        loop {
            let more: Vec<&str> = self.items.iter().filter(|(n, _)| need.contains(n.as_str())).flat_map(|(_, body)| words_of(body)).filter(|w| !need.contains(w)).collect();
            if more.is_empty() {
                break;
            }
            need.extend(more);
        }
        let taken = words_of(stage);
        // A function or a constant of the app named as something in the stage.
        let clash: BTreeSet<&str> = self.items.iter().map(|(n, _)| n.as_str()).filter(|n| taken.contains(n) && !n.starts_with("dui_")).collect();
        let (mut head, mut body) = (String::new(), String::new());
        let mut inputs = BTreeSet::new();
        for (name, (ty, array)) in self.uniforms.iter().filter(|(n, _)| need.contains(n.as_str())) {
            if let Some((_, _, surface, at_vertex)) = INPUTS.iter().find(|i| i.0 == *name) {
                let to = if vertex { at_vertex } else { surface };
                if to.is_empty() {
                    return Err(format!("{name} is not there in {}", if vertex { "`vertex` and `place`" } else { "the hooks of the surface: hand it over in `v.custom`" }));
                }
                if name == "iCustom" && !custom {
                    return Err("iCustom is what a `vertex` function writes into `v.custom`, and there is none".into());
                }
                inputs.insert(name.clone());
                continue;
            }
            if name == "iViewProjection" {
                inputs.insert(name.clone());
                continue;
            }
            if ty == "shader" {
                if vertex {
                    return Err(format!("{name}: pictures are read by the surface, not by `vertex` or `place`"));
                }
                if !self.pictures.contains(name) {
                    continue;
                }
            }
            let ty = if ty == "shader" { "sampler2D".to_string() } else { glsl_type(ty) };
            if !declares(stage, &ty, name)? || !whole {
                head.push_str(&format!("uniform {ty} {name}{array};\n"));
            }
        }
        for (_, code) in self.items.iter().filter(|(n, _)| need.contains(n.as_str())) {
            body.push_str(code);
            body.push('\n');
        }
        let body = replaced(&body, false, &|w| {
            if let Some((_, _, surface, at_vertex)) = INPUTS.iter().find(|i| i.0 == w && inputs.contains(w)) {
                return Some(if vertex { at_vertex } else { surface }.to_string());
            }
            match w {
                "iViewProjection" if inputs.contains(w) => Some("vp".into()),
                "changeX" => Some("dFdx".into()),
                "changeY" => Some("dFdy".into()),
                "pixelWidth" => Some("fwidth".into()),
                "sunShadow" => Some("visibility".into()),
                // A macro there on Vulkan and Metal.
                "model" if vertex => Some("app_model".into()),
                _ if clash.contains(w) => Some(format!("app_{w}")),
                _ => None,
            }
        });
        // What the library gives on call.
        let all = words_of(&body);
        let mut library = String::new();
        for (marker, text) in SHARED {
            if items(text).iter().any(|i| all.contains(i.name.as_str())) && !(whole && stage.contains(marker)) {
                library.push_str(&format!("{marker}\n"));
            }
        }
        if all.contains("saturate") {
            for t in ["float", "vec2", "vec3", "vec4"] {
                library.push_str(&format!("{t} saturate({t} x){{return clamp(x,0.,1.);}}\n"));
            }
        }
        let inputs = inputs.into_iter().chain(all.iter().filter(|w| LIBRARY.contains(w)).map(|w| w.to_string())).collect();
        Ok((format!("{head}{library}\0{body}"), inputs))
    }

    /// `standard.vert` with `vertex` and `place`, and the same for skinned meshes.
    fn vertex(&self) -> Result<&'static str, String> {
        let make = |stage: &str| -> Result<String, String> {
            let mut t = stage.replace("\r\n", "\n");
            let (code, inputs) = self.code(VERTEX..HOOKS.len(), &t, true, true, false)?;
            let mut head = String::new();
            for name in ["eye", "sun", "sunColor", "skyLight"] {
                if INPUTS.iter().any(|i| i.3 == name && inputs.contains(i.0)) {
                    head.push_str(&format!("uniform vec3 {name};\n"));
                }
            }
            if inputs.contains("iTime") && !declares(&t, "float", "time")? {
                head.push_str("uniform float time;\n");
            }
            let code = code.replace('\0', &structs());
            let moves = !self.calls[VERTEX].is_empty();
            let (before, main) = t.split_once("void main(){\n").ok_or("standard.vert changed")?;
            let mut main = main.to_string();
            let mut before = before.to_string();
            if moves {
                // A skinned mesh: the hook moves the mesh at rest, its joints carry that.
                before = before.replace("vec4 p=vec4(position,1.);", "vec4 p=vec4(dui_rest,1.);");
                let calls: String = self.calls[VERTEX].iter().map(|f| format!("    {f}(dui_v);\n")).collect();
                let rest = if before.contains("dui_rest") { "    dui_rest=dui_v.position;\n" } else { "" };
                if !rest.is_empty() {
                    before = before.replacen("vec4 jointRow(", "vec3 dui_rest;\nvec4 jointRow(", 1);
                }
                let custom = self.uniforms.contains_key("iCustom");
                if custom {
                    head.push_str("out vec4 dui_custom;\n");
                }
                main = format!("    Vertex3D dui_v=Vertex3D(position,normal,uv,color,instanceData,attribute0,vec4(0.));\n{calls}{rest}    vec3 position=dui_v.position,normal=dui_v.normal;\n    vec2 uv=dui_v.uv;\n    vec4 color=dui_v.color,instanceData=dui_v.data,attribute0=dui_v.attribute0;\n{main}");
                let custom = if custom { "    dui_custom=dui_v.custom;\n" } else { "" };
                main = once(&main, "    gl_Position=", &format!("    N=normalize(N);\n{custom}    gl_Position="))?;
            }
            if !self.calls[PLACE].is_empty() {
                let end = main.rfind('}').ok_or("standard.vert changed")?;
                let calls: String = self.calls[PLACE].iter().map(|f| format!("    {f}(P,dui_clip);\n")).collect();
                main.insert_str(end, &format!("    vec4 dui_clip=gl_Position;\n{calls}    gl_Position=dui_clip;\n"));
            }
            t = format!("{before}{head}{code}void main(){{\n{main}");
            Ok(t)
        };
        let plain = keep(make(gpu::standard_vertex())?);
        let skinned = (keep(make(gpu::skinned_vertex(false))?), keep(make(gpu::skinned_vertex(true))?));
        SKINNED.lock().unwrap_or_else(|e| e.into_inner()).insert(plain.as_ptr() as usize, skinned);
        Ok(plain)
    }

    /// The standard stage with the hooks at their places.
    fn lit(&self, base: &str, custom: bool) -> Result<String, String> {
        let t = base.replace("\r\n", "\n");
        let (code, inputs) = self.code(0..VERTEX, &t, true, false, custom)?;
        let on = |name: &str| inputs.contains(name);
        let calls = |hook: usize, with: &str| -> String { self.calls[hook].iter().map(|f| format!("    {f}({with});\n")).collect() };
        let mut globals = String::new();
        // What the point itself gives, before the first hook.
        let mut first = String::new();
        if on("iNormal") || on("iViewDirection") || on("iLightField") || on("iSide") {
            globals.push_str("vec3 dui_normal,dui_view;\nvec4 dui_field;\nfloat dui_side;\n");
            first.push_str("    dui_normal=coatNormal;\n    dui_side=gl_FrontFacing?1.:-1.;\n    dui_view=normalize(eye-P);\n");
            if on("iLightField") {
                first.push_str("    dui_field=vec4(.5,.5,.5,1.);\n    if(hasLightField)dui_field=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);\n");
            }
        }
        if custom && on("iCustom") {
            globals.push_str("in vec4 dui_custom;\n");
        }
        for (input, line) in [("iTime", "uniform float time;\n"), ("iViewProjection", "uniform mat4 vp;\n")] {
            if on(input) && !code.contains(line) {
                globals.push_str(line);
            }
        }
        let cut = if self.cuts() { "    if(dui_s.cut)discard;\n" } else { "" };
        let mut t = t;
        let mut put = |from: &str, to: &str| -> Result<(), String> {
            t = once(&t, from, to)?;
            Ok(())
        };
        put("    vec2 tile=hasDetail?", "    vec3 dui_base=diffuse.rgb;\n    vec2 tile=hasDetail?")?;
        put(
            "#ifdef MATERIAL_SURFACE\n    materialSurface(P,UV,A,D,diffuse.rgb,n,coatNormal);\n#endif\n",
            &format!(
                "    vec2 dui_mr=surfaceParams.xy;\n    if(hasMR)dui_mr*=texture(metalRoughMap,UV).bg;\n{first}    Surface3D dui_s=Surface3D(diffuse.rgb,diffuse.a,dui_base,n,coatNormal,dui_mr.x,dui_mr.y,wet,false,vec4(0.));\n{}    diffuse=vec4(dui_s.color,opaqueMask?1.:dui_s.alpha);\n#ifdef WORLD_GLASS\n    body=diffuse.a/max(pane,.0001);\n    through=1.-body;\n#endif\n    n=dui_s.normal;\n    coatNormal=dui_s.coat;\n    wet=dui_s.wet;\n{cut}    Light3D dui_l=Light3D(vec3(0.),1.,vec4(.5,.5,.5,1.),vec3(0.),1.,vec4(0.));\n",
                calls(SURFACE, "dui_s")
            ),
        )?;
        if on("iLightField") {
            put("    vec4 field=vec4(.5,.5,.5,1.);\n    if(hasLightField)field=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);\n", "    vec4 field=dui_field;\n")?;
        }
        let light = "#ifdef LOCAL_REFLECTION\n        float fill=reflectionFill(A.z,field,direct,n);\n        vec3 bounce;\n        roadLighting(P,n,view,field.rgb*2.,hemi,direct,bounce);\n        localSpecular=bounce*fill;\n#else\n";
        put(
            light,
            &format!(
                "        dui_l.fill=hemi;\n        dui_l.sun=direct;\n        dui_l.place=field;\n{}        hemi=dui_l.fill;\n        direct=dui_l.sun;\n        field=dui_l.place;\n        localSpecular=dui_l.extra;\n#ifndef LOCAL_REFLECTION\n",
                calls(LIGHT, "dui_s,dui_l")
            ),
        )?;
        put("            vec2 mr=surfaceParams.xy;\n            if(hasMR)mr*=texture(metalRoughMap,UV).bg;\n", "            vec2 mr=vec2(dui_s.metallic,dui_s.roughness);\n")?;
        if !self.calls[MIRROR].is_empty() {
            put(
                "#ifdef LOCAL_REFLECTION\n                vec3 emitters=localReflection(",
                &format!(
                    "                Mirror3D dui_m=Mirror3D(reflect(-view,n),rough,fresnel,env,vec3(0.),false);\n{}                env=dui_m.color;\n                localSpecular=dui_l.extra+dui_m.added;\n#ifdef LOCAL_REFLECTION\n                vec3 emitters=localReflection(",
                    calls(MIRROR, "dui_s,dui_l,dui_m")
                ),
            )?;
            put(
                "#ifdef LOCAL_REFLECTION\n                    vec3 lamps=localReflection(",
                &format!(
                    "                    Mirror3D dui_c=Mirror3D(ray,cr,vec3(cf),radiance,vec3(0.),true);\n{}                    radiance=dui_c.color;\n                    layer+=dui_c.added;\n#ifdef LOCAL_REFLECTION\n                    vec3 lamps=localReflection(",
                    calls(MIRROR, "dui_s,dui_l,dui_c")
                ),
            )?;
        }
        put("                beamDiffuse*=transmission;\n", "                dui_l.through*=transmission;\n")?;
        if !self.calls[ADDED].is_empty() {
            put("    rgb+=localSpecular;\n", &format!("#ifdef WORLD_GLASS\n    dui_l.through*=body;\n#endif\n{}    rgb+=localSpecular;\n", calls(ADDED, "dui_s,dui_l,rgb")))?;
        }
        if !self.calls[FINISH].is_empty() {
            let fog = "    else if(fogRange.y>fogRange.x)rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,P)));\n";
            put(fog, &format!("{fog}{}", calls(FINISH, "dui_s,dui_l,rgb")))?;
        }
        let helpers = helpers(&inputs, &code);
        let code = code.replace('\0', &format!("{}{globals}{helpers}", structs()));
        once(&t, "void main(){\n", &format!("{code}void main(){{\n"))
    }

    /// A short stage of its own: the tint and base picture, `surface`, haze and encoding.
    fn unlit(&self, base: &str, custom: bool, raw: bool, base_map: bool) -> Result<String, String> {
        if let Some(h) = (LIGHT..VERTEX).find(|h| *h != FINISH && !self.calls[*h].is_empty()) {
            return Err(format!("`{}` is for a lit material: this one is Unlit, `surface` is its whole effect", HOOKS[h]));
        }
        let full = base.replace("\r\n", "\n");
        let (own, inputs) = self.code(0..VERTEX, &full, false, false, custom)?;
        let mut head = String::from("#version 330 core\n");
        let mut text = String::new();
        let words = words_of(&own);
        let on = |name: &str| inputs.contains(name);
        let between = |from: &str, to: &str| -> Result<String, String> {
            let a = full.find(from).ok_or_else(|| format!("standard.frag changed: {from}"))?;
            let b = full[a..].find(to).ok_or_else(|| format!("standard.frag changed: {to}"))?;
            Ok(full[a..a + b].to_string())
        };
        let declared = |name: &str| own.contains(&format!(" {name};\n"));
        let add = |line: &str, name: &str, out: &mut String| {
            if !declared(name) && !out.contains(line) {
                out.push_str(line);
            }
        };
        let shadow = words.contains("visibility") || on("sunShadowOnce");
        let haze = !raw || on("haze") || on("hazeTo");
        let moving = own.contains("dui_moving_");
        let sky = on("dui_sky");
        let field = on("iLightField") || on("dui_field_at");
        for (line, name, wanted) in [
            ("in vec3 P;\n", "P", haze || shadow || moving || on("iPosition") || on("iViewDirection") || on("iLightField")),
            ("in vec3 N;\n", "N", on("iNormal")),
            ("in vec2 UV;\n", "UV", true),
            ("in vec4 C;\n", "C", true),
            ("in vec4 D;\n", "D", on("iData")),
            ("in vec4 A;\n", "A", on("iAttribute0")),
            ("in vec4 dui_custom;\n", "dui_custom", custom && on("iCustom")),
            ("uniform vec4 baseColor;\n", "baseColor", true),
            ("uniform sampler2D baseMap;\n", "baseMap", base_map),
            ("uniform bool opaqueMask;\n", "opaqueMask", !raw),
            ("uniform bool scenery;\n", "scenery", !raw),
            ("uniform vec3 eye;\n", "eye", haze || moving || on("iEye") || on("iViewDirection")),
            ("uniform vec3 sun;\n", "sun", haze || on("iSun")),
            ("uniform vec3 sunColor;\n", "sunColor", on("iSunColor")),
            ("uniform vec3 skyLight;\n", "skyLight", on("iSkyLight")),
            ("uniform float time;\n", "time", on("iTime")),
            ("uniform mat4 vp;\n", "vp", on("iViewProjection")),
            ("uniform vec3 fogColor;\n", "fogColor", haze),
            ("uniform vec2 fogRange;\n", "fogRange", haze),
            ("uniform sampler2D lightField;\n", "lightField", field),
            ("uniform vec4 lightBounds;\n", "lightBounds", field),
            ("uniform bool hasLightField;\n", "hasLightField", field),
            ("uniform bool hasShadow;\n", "hasShadow", shadow),
            ("uniform mat4 lightVP;\n", "lightVP", shadow),
            ("uniform vec3 shadowSettings;\n", "shadowSettings", shadow),
            ("uniform sampler2DShadow shadowMap;\n", "shadowMap", shadow),
            ("uniform samplerCube environmentMap;\n", "environmentMap", sky),
            ("uniform bool hasCube;\n", "hasCube", sky),
            ("uniform vec4 surfaceParams;\n", "surfaceParams", sky || !raw),
        ] {
            if wanted {
                add(line, name, &mut head);
            }
        }
        head.push_str(&between("#ifdef WORLD_DEPTH_FADE\n", "#ifdef WORLD_HDR\n")?);
        if !raw {
            head.push_str("#ifdef WORLD_HDR\n//!include world/range.sksl\n#endif\n");
        }
        if sky {
            head.push_str(&between("#ifdef WORLD_SKY\n", "bool environmentActive(){")?);
        }
        if shadow {
            head.push_str("#define WORLD_AIR_SHADOW_INPUTS\n");
            if !haze {
                head.push_str("//!include world/shadow_edge.sksl\n");
            }
        }
        if haze {
            head.push_str("//!include world/atmosphere.glsl\n");
        }
        if words.contains("visibility") {
            head.push_str(&between("#ifdef WORLD_NEAR_SHADOWS\n// The near shadow maps", "#ifdef WORLD_DEPTH_FADE\n")?);
            head.push_str(&between("#ifndef WORLD_SHADOW_GRID\n", "#define WORLD_AIR_SHADOW_INPUTS\n")?);
            head.push_str(&between("#ifdef WORLD_NEAR_SHADOWS\n#define visibility farVisibility", "// Integrate along texture motion")?);
        }
        let mut first = String::new();
        if on("iNormal") || on("iSide") {
            head.push_str("vec3 dui_normal;\nfloat dui_side;\n");
            first.push_str("    dui_side=gl_FrontFacing?1.:-1.;\n");
            if on("iNormal") {
                first.push_str("    dui_normal=normalize(N)*dui_side;\n");
            }
        }
        if on("iViewDirection") {
            head.push_str("vec3 dui_view;\n");
            first.push_str("    dui_view=normalize(eye-P);\n");
        }
        if on("iLightField") {
            head.push_str("vec4 dui_field;\n");
            first.push_str("    dui_field=vec4(.5,.5,.5,1.);\n    if(hasLightField)dui_field=textureLod(lightField,(P.xz-lightBounds.xy)*lightBounds.zw,0.);\n");
        }
        head.push_str("out vec4 outputColor;\n");
        text.push_str(&own.replace('\0', &format!("{}{}", structs(), helpers(&inputs, &own))));
        let calls: String = self.calls[SURFACE].iter().map(|f| format!("    {f}(dui_s);\n")).collect();
        let cut = if self.cuts() { "    if(dui_s.cut)discard;\n" } else { "" };
        let picture = if base_map { "    dui_tint*=texture(baseMap,UV);\n" } else { "" };
        text.push_str(&format!(
            "void main(){{\n    vec4 dui_tint=baseColor*C;\n{picture}{opaque}{first}    Surface3D dui_s=Surface3D(dui_tint.rgb,dui_tint.a,dui_tint.rgb,{n},{n},0.,1.,0.,false,vec4(0.));\n{calls}{cut}",
            opaque = if raw { "" } else { "    if(opaqueMask)dui_tint.a=1.;\n" },
            n = if on("iNormal") { "dui_normal" } else { "vec3(0.,1.,0.)" }
        ));
        if raw {
            text.push_str("    outputColor=vec4(dui_s.color,dui_s.alpha);\n");
        } else {
            text.push_str("    vec3 rgb=dui_s.color;\n    if(surfaceParams.z>0.){\n        rgb*=surfaceParams.z;\n#ifdef WORLD_HDR\n        rgb=worldWide(rgb);\n#else\n        rgb=clamp((rgb*(2.51*rgb+.03))/(rgb*(2.43*rgb+.59)+.14),0.,1.);\n#endif\n    }\n    if(airControl.x>0.)rgb=worldAtmosphere(rgb,eye,P,sun);\n    else if(fogRange.y>fogRange.x)rgb=mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,P)));\n");
            if !self.calls[FINISH].is_empty() {
                text.push_str("    Light3D dui_l=Light3D(vec3(0.),1.,vec4(.5,.5,.5,1.),vec3(0.),1.,vec4(0.));\n");
                text.extend(self.calls[FINISH].iter().map(|f| format!("    {f}(dui_s,dui_l,rgb);\n")));
            }
            text.push_str("    if(opaqueMask)dui_s.alpha=1.;\n    outputColor=vec4(pow(max(rgb,vec3(0.)),vec3(1./2.2))*dui_s.alpha,dui_s.alpha);\n");
        }
        text.push_str("#ifdef WORLD_DEPTH_FADE\n    if(depthFade>0.)outputColor*=worldDepthFade(gl_FragCoord);\n#endif\n");
        text.push_str(if raw { "}\n" } else { "    if(scenery)outputColor.a=1.-min(.99,gl_FragCoord.w*3.);\n}\n" });
        Ok(head + &text)
    }

    /// A text writes `s.cut`: only then the program has a discard, which slows phones down.
    fn cuts(&self) -> bool {
        self.items.iter().any(|(_, body)| body.contains(".cut"))
    }
}

/// Functions of the library a text may call, written out only when it does.
const LIBRARY: [&str; 5] = ["haze", "hazeTo", "dui_field_at", "dui_sky", "sunShadowOnce"];

fn helpers(used: &BTreeSet<String>, code: &str) -> String {
    let on = |name: &str| used.contains(name);
    let mut out = String::new();
    if on("haze") || on("hazeTo") {
        out.push_str("vec3 hazeTo(vec3 rgb,vec3 at){\n    if(airControl.x>0.)return worldAtmosphere(rgb,eye,at,sun);\n    return fogRange.y>fogRange.x?mix(rgb,fogColor,smoothstep(fogRange.x,fogRange.y,distance(eye,at))):rgb;\n}\nvec3 haze(vec3 rgb){return hazeTo(rgb,P);}\n");
    }
    if on("dui_field_at") {
        out.push_str("vec4 dui_field_at(vec3 at){\n    return hasLightField?textureLod(lightField,(at.xz-lightBounds.xy)*lightBounds.zw,0.):vec4(.5,.5,.5,1.);\n}\n");
    }
    if on("dui_sky") {
        // `skyRadiance` itself is the sky picture's, in a world that has one.
        out.push_str("vec3 dui_sky(vec3 ray,float rough){\n#ifdef WORLD_SKY\n    return skyRadiance(ray,rough);\n#else\n    return hasCube?textureLod(environmentMap,ray,rough*rough*7.).rgb*surfaceParams.w:vec3(0.);\n#endif\n}\n");
    }
    if on("sunShadowOnce") {
        out.push_str("float sunShadowOnce(vec3 n){\n    if(!hasShadow)return 1.;\n    vec3 q=(lightVP*vec4(P+n*shadowSettings.y,1.)).xyz*.5+.5;\n    if(any(lessThan(q,vec3(0.)))||any(greaterThan(q,vec3(1.))))return 1.;\n    return mix(1.,texture(shadowMap,vec3(q.xy,q.z-shadowSettings.x)),worldShadowCoverage(q.x,q.y,q.z));\n}\n");
    }
    // The motion filter, once per picture: no GPU API but GL passes a picture to a function.
    let filter = gpu::moving_sample();
    for name in code.split("dui_moving_").skip(1).filter_map(|t| t.split('(').next()).collect::<BTreeSet<_>>() {
        out.push_str(&filter.replace("movingSample(sampler2D src,", &format!("dui_moving_{name}(")).replace("src,", &format!("{name},")));
        out.push('\n');
    }
    out
}

/// `from` put in place of its one occurrence: the standard stage is the library's own file.
fn once(text: &str, from: &str, to: &str) -> Result<String, String> {
    if !text.contains(from) {
        return Err(format!("the standard stage changed: {from}"));
    }
    Ok(text.replacen(from, to, 1))
}

/// The structs of the hooks, in GLSL.
fn structs() -> String {
    let all = items(STRUCTS);
    let code = bare(STRUCTS);
    let plain = |i: &Item| to_glsl(&code[i.start..i.end]).lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{l}\n")).collect::<String>();
    all.iter().filter(|i| i.kind == Kind::Struct).map(plain).collect()
}

fn glsl_type(ty: &str) -> String {
    match ty {
        "half" => "float".into(),
        "float2x2" | "half2x2" => "mat2".into(),
        "float3x3" | "half3x3" => "mat3".into(),
        "float4x4" | "half4x4" => "mat4".into(),
        _ => {
            for (from, to) in [("float", "vec"), ("half", "vec"), ("int", "ivec"), ("bool", "bvec")] {
                if let Some(n @ ("2" | "3" | "4")) = ty.strip_prefix(from) {
                    return format!("{to}{n}");
                }
            }
            ty.into()
        }
    }
}

/// SkSL's type names and the names GLSL keeps for itself.
fn to_glsl(code: &str) -> String {
    let code = replaced(code, true, &|w| TAKEN.contains(&w).then(|| format!("app_{w}")));
    replaced(&code, false, &|w| {
        let ty = glsl_type(w);
        if ty != w { Some(ty) } else { (w == "inverseSqrt").then(|| "inversesqrt".into()) }
    })
}

/// A piece of an app's text in GLSL: its types, and its reads of pictures. The place of an error
/// with it.
fn reads(body: &str, app: &App) -> Result<String, (usize, String)> {
    let mut out = String::new();
    let mut rest = 0;
    while let Some(dot) = body[rest..].find(".eval").map(|i| i + rest) {
        let from = body[..dot].bytes().rposition(|c| !word(c)).map_or(0, |i| i + 1);
        let name = &body[from..dot];
        let open = dot + ".eval".len();
        let open = open + (body[open..].len() - body[open..].trim_start().len());
        let close = Some(open).filter(|o| body[*o..].starts_with('(')).and_then(|o| closing(body, o)).ok_or((dot, "`eval` without its brackets".to_string()))?;
        if app.uniforms.get(name).is_none_or(|(ty, _)| ty != "shader") {
            return Err((from, format!("{name} is no picture: declare `uniform shader {name};` in this text or one before it")));
        }
        out.push_str(&piece(&body[rest..from], rest)?);
        let inside = body[open + 1..close].trim();
        let shift = open + 1 + (body[open + 1..close].len() - body[open + 1..close].trim_start().len());
        if app.pictures.contains(name) {
            let marked = [("atLevel", "textureLod("), ("withSteps", "textureGrad("), ("moving", "")].into_iter().find_map(|(marker, call)| {
                let after = inside.strip_prefix(marker)?;
                let at = marker.len() + after.len() - after.trim_start().len();
                (after.trim_start().starts_with('(') && closing(inside, at) == Some(inside.len() - 1)).then(|| (call, at + 1, &inside[at + 1..inside.len() - 1]))
            });
            let (call, at, args) = marked.unwrap_or(("texture(", 0, inside));
            out.push_str(&if call.is_empty() { format!("dui_moving_{name}(") } else { format!("{call}{name},") });
            out.push_str(&reads(args, app).map_err(|(i, why)| (shift + at + i, why))?);
            out.push(')');
        } else {
            // The material has no such picture: nothing is read.
            out.push_str("vec4(0.)");
        }
        rest = close + 1;
    }
    out.push_str(&piece(&body[rest..], rest)?);
    Ok(out)
}

/// A piece between two reads in GLSL. `atLevel` and the like say how a picture is read: outside
/// `eval` they would be lost silently.
fn piece(part: &str, at: usize) -> Result<String, (usize, String)> {
    for marker in ["atLevel", "withSteps", "moving"] {
        let found = part.match_indices(marker).find(|(i, _)| {
            let bytes = part.as_bytes();
            (*i == 0 || !word(bytes[i - 1]) && bytes[i - 1] != b'.') && part[i + marker.len()..].trim_start().starts_with('(')
        });
        if let Some((i, _)) = found {
            return Err((at + i, format!("`{marker}` works only directly inside `eval(...)`")));
        }
    }
    let mut out = to_glsl(part);
    for (name, to) in [("skyRadiance(", "dui_sky("), ("lightField(", "dui_field_at(")] {
        let found: Vec<usize> = out.match_indices(name).map(|(i, _)| i).filter(|i| *i == 0 || !word(out.as_bytes()[i - 1])).collect();
        for i in found.into_iter().rev() {
            out.replace_range(i..i + name.len(), to);
        }
    }
    Ok(out)
}

/// Whether the stage has this uniform already: then the text reads the library's value.
fn declares(stage: &str, ty: &str, name: &str) -> Result<bool, String> {
    for line in stage.lines() {
        let Some(rest) = line.trim().strip_prefix("uniform ") else { continue };
        let Some((has, names)) = rest.trim().trim_end_matches(';').split_once(' ') else { continue };
        if names.split(',').any(|n| n.trim() == name) {
            return if has == ty { Ok(true) } else { Err(format!("{name} is the library's, a {has}")) };
        }
    }
    Ok(false)
}

#[cfg(test)]
#[path = "sksl_tests.rs"]
mod tests;
