//! The SkSL slots of a surface (`glow_shader`, `color_shader`, `normal_shader`, `movement_shader`,
//! `alpha_shader`): each takes the unchanged text of a DrawnUI `SkiaShaderEffect`
//! (`half4 main(float2 fragCoord)`), with its uniforms set from the app (`set_shader_uniform`) and
//! its `uniform shader` children given as images (`set_shader_image`). Here: what a model or a
//! layer keeps for them, and the SkSL text made ready for GLSL.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use drawnui::Gpu;

use drawnui::lights::Light;
use super::render;
use super::scene::{MaterialOverride, Texture3D};

/// A slot, in the order of `Slots`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Glow,
    Color,
    Normal,
    Movement,
    Alpha,
}

impl Slot {
    pub(super) fn name(self) -> &'static str {
        ["glow", "color", "normal", "movement", "alpha"][self as usize]
    }
}

/// The SkSL text of each slot (`None` = the plain surface for that slot), whether the surfaces
/// are lit by the app's lights (`set_lights`), whether they cut (`cut`) and whether their meshes
/// are skinned (`skinned`: its own program, so meshes without joints never pay for them) and how
/// many shadow maps they read (`shadows`, 0 to 2, fixed per program for the same reason).
#[derive(Clone, Default, Debug, PartialEq, Eq, Hash)]
pub(super) struct Slots(pub(super) [Option<Rc<str>>; 5], pub(super) bool, pub(super) bool, pub(super) bool, pub(super) u8);

impl Slots {
    pub(super) fn get(&self, slot: Slot) -> Option<&Rc<str>> {
        self.0[slot as usize].as_ref()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none) && !self.1 && !self.2 && !self.3 && self.4 == 0
    }

    /// These slots in the program that cuts surfaces away (`discard` under `u_cut`), or the one
    /// that never does (see `render::cut_of`).
    pub(super) fn cut(&self, on: bool) -> Slots {
        Slots(self.0.clone(), self.1, on, self.3, self.4)
    }

    /// These slots in the program variant for skinned meshes or not, reading `shadows` maps.
    pub(super) fn variant(&self, skinned: bool, shadows: u8) -> Slots {
        Slots(self.0.clone(), self.1, self.2, skinned, shadows)
    }

    /// These slots with the ones `over` sets in their place (a material's over its model's).
    pub(super) fn with(&self, over: &Slots) -> Slots {
        if over.is_empty() {
            return self.clone();
        }
        Slots(std::array::from_fn(|i| over.0[i].clone().or_else(|| self.0[i].clone())), self.1, self.2, self.3, self.4)
    }

    /// A slot reads `iTime`: the surface moves with time.
    fn animates(&self) -> bool {
        self.reads("iTime")
    }

    fn reads(&self, name: &str) -> bool {
        self.0.iter().flatten().any(|s| s.contains(name))
    }
}

/// What a model (or a 3D layer) keeps for its slots.
pub(super) struct ShaderState {
    pub(super) slots: Slots,
    pub(super) size: (f32, f32),
    /// `iTime` now: the app's shader time (`Cx::shader_time`), written while a slot reads it.
    pub(super) time: f32,
    pub(super) uniforms: Vec<(String, Vec<f32>)>,
    pub(super) images: Vec<(String, Texture3D)>,
    /// The app's lights as set (`set_lights`), for the shadows they cast.
    pub(super) lights: Vec<Light>,
    /// Why programs did not compile (filled after a draw or `prepare` tried them).
    error: OnceCell<String>,
    /// Every program its slots need is built (ahead in `idle_gpu`, or by a draw).
    ready: Cell<bool>,
    /// A model drawn has skinned meshes, and the shadow maps surfaces read: the program variants
    /// they need (`Slots::variant`) are built ahead with the others.
    skinned: bool,
    shadow_maps: u8,
    /// A mirror floor is drawn: its pass's programs are built ahead too.
    mirror: bool,
    /// Objects with blob shadows: the variant reading no map is built too (`set_variants`).
    blobs: bool,
}

impl Default for ShaderState {
    fn default() -> Self {
        ShaderState {
            slots: Slots::default(),
            size: (512.0, 512.0),
            time: 0.0,
            uniforms: Vec::new(),
            images: Vec::new(),
            lights: Vec::new(),
            error: OnceCell::new(),
            ready: Cell::new(false),
            skinned: false,
            shadow_maps: 0,
            mirror: false,
            blobs: false,
        }
    }
}

impl ShaderState {
    pub(super) fn set_slot(&mut self, slot: Slot, sksl: Option<&str>) {
        self.slots.0[slot as usize] = sksl.map(Rc::from);
        self.changed();
    }

    /// A slot changed somewhere (here or on a material): its programs are built and checked again.
    pub(super) fn changed(&mut self) {
        self.error = OnceCell::new();
        self.ready.set(false);
    }

    /// Whether a model drawn has skinned meshes, and how many shadow maps its surfaces read
    /// (`render::shadow_maps`): the program variants they need are built ahead.
    /// With `blobs` (objects with blob shadows) both counts are built: the last light caster
    /// turning into a blob switches the surfaces to the program reading no map, never compiled then.
    /// With `mirror` (a mirror floor) the mirror pass's programs too.
    pub(super) fn set_variants(&mut self, skinned: bool, shadow_maps: u8, blobs: bool, mirror: bool) {
        if (skinned, shadow_maps, blobs, mirror) != (self.skinned, self.shadow_maps, self.blobs, self.mirror) {
            (self.skinned, self.shadow_maps, self.blobs, self.mirror) = (skinned, shadow_maps, blobs, mirror);
            self.changed();
        }
    }

    /// DrawnUI SetUniform: 1 float for `float`, 2 for `float2`, n x 2 for `float2[n]`, 16 for
    /// `float4x4`. A name the slots do not declare is skipped.
    pub(super) fn set_uniform(&mut self, name: &str, values: &[f32]) {
        match self.uniforms.iter_mut().find(|(n, _)| n == name) {
            Some((_, v)) => {
                v.clear();
                v.extend_from_slice(values);
            }
            None => self.uniforms.push((name.to_string(), values.to_vec())),
        }
    }

    /// Lit by the app's lights.
    #[cfg(test)]
    pub(super) fn lit(&self) -> bool {
        self.slots.1
    }

    /// The app's lights (see `lights`); none = the look's own light again.
    pub(super) fn set_lights(&mut self, lights: &[Light]) {
        let on = !lights.is_empty();
        self.lights = lights.to_vec();
        if on != self.slots.1 {
            self.slots.1 = on;
            self.changed();
        }
        for (name, values) in drawnui::lights::light_uniforms(lights) {
            self.set_uniform(name, &values);
        }
    }

    pub(super) fn set_image(&mut self, name: &str, image: Option<Texture3D>) {
        self.images.retain(|(n, _)| n != name);
        if let Some(image) = image {
            self.images.push((name.to_string(), image));
        }
    }

    /// The slots of every surface drawn: the model's, and each material's over them, with who
    /// asked for them first (`None` = the control).
    fn programs<'a>(&self, materials: impl Iterator<Item = (String, &'a MaterialOverride)>) -> Vec<(Slots, Option<String>)> {
        let mut all: Vec<(Slots, Option<String>)> = Vec::new();
        if !self.slots.is_empty() {
            all.push((self.slots.clone(), None));
        }
        for (label, m) in materials.filter(|(_, m)| !m.shaders.is_empty()) {
            let slots = m.slots_over(&self.slots);
            if !all.iter().any(|(s, _)| *s == slots) {
                all.push((slots, Some(label)));
            }
        }
        // Each in the variants drawn: skinned meshes, the shadow maps read (the plain program too).
        let skins: &[bool] = if self.skinned { &[false, true] } else { &[false] };
        let mut variants: Vec<(Slots, Option<String>)> = Vec::new();
        for (s, label) in std::iter::once((Slots::default(), None)).chain(all) {
            for &skinned in skins {
                // The view's own shadow filter, then the 4 and 9 taps ahead (`SHADOW_GRIDS_AHEAD`).
                let own = self.shadow_maps;
                let count = own & !super::render::SHADOW_GRID_BITS;
                let mut shadowed = vec![own];
                shadowed.extend(super::render::SHADOW_GRIDS_AHEAD.map(|g| super::render::shadow_variant(count, g)).into_iter().filter(|v| *v != own));
                for maps in if self.blobs && own > 0 { shadowed.iter().copied().chain([0]).collect() } else { shadowed.clone() } {
                    for maps in if self.mirror { vec![maps, maps | super::render::MIRROR_VARIANT] } else { vec![maps] } {
                        let v = s.variant(skinned, maps);
                        if !v.is_empty() && !variants.iter().any(|(o, _)| *o == v) {
                            variants.push((v, label.clone()));
                        }
                    }
                }
            }
        }
        variants
    }

    pub(super) fn animates<'a>(&self, mut materials: impl Iterator<Item = &'a MaterialOverride>) -> bool {
        self.slots.animates() || materials.any(|m| m.shaders.animates())
    }

    /// A slot reads `iMouse`: the press, drag and release are hit-tested for it.
    pub(super) fn reads_mouse<'a>(&self, mut materials: impl Iterator<Item = &'a MaterialOverride>) -> bool {
        self.slots.reads("iMouse") || materials.any(|m| m.shaders.reads("iMouse"))
    }

    /// A texture coordinate in the slots' pixels (`fragCoord` units), as `iMouse` gives it.
    pub(super) fn mouse_at(&self, uv: [f32; 2]) -> [f32; 2] {
        [uv[0] * self.size.0, uv[1] * self.size.1]
    }

    /// A movement slot moves the surfaces (the control's or a material's): taps are picked on the GPU.
    pub(super) fn moves<'a>(&self, mut materials: impl Iterator<Item = &'a MaterialOverride>) -> bool {
        self.slots.get(Slot::Movement).is_some() || materials.any(|m| m.shaders.get(Slot::Movement).is_some())
    }

    /// Slots or lights on the control or a material: its programs are watched for after frames.
    pub(super) fn in_use<'a>(&self, mut materials: impl Iterator<Item = &'a MaterialOverride>) -> bool {
        !self.slots.is_empty() || ((self.skinned || self.shadow_maps > 0) && !self.ready.get()) || materials.any(|m| !m.shaders.is_empty())
    }

    /// Every program not built yet is built now; true when one was.
    pub(super) fn prepare<'a>(&self, gpu: &mut Gpu, materials: impl Iterator<Item = (String, &'a MaterialOverride)>) -> bool {
        if self.ready.get() {
            return false;
        }
        let programs = self.programs(materials);
        for (slots, _) in &programs {
            render::prepare_slots(gpu, slots);
        }
        self.checked(&programs);
        !programs.is_empty()
    }

    /// After a draw: the programs it built exist on the GPU now; the compile errors are kept for
    /// `error`. Programs of surfaces not drawn (hidden objects) are left to `prepare`.
    pub(super) fn drawn<'a>(&self, materials: impl Iterator<Item = (String, &'a MaterialOverride)>) {
        if !self.ready.get() {
            self.checked(&self.programs(materials));
        }
    }

    /// Ready once every program is built; then the errors of all that failed, each named.
    fn checked(&self, programs: &[(Slots, Option<String>)]) {
        let states: Vec<_> = programs.iter().map(|(slots, _)| render::slots_state(slots)).collect();
        if !states.iter().all(Option::is_some) {
            return;
        }
        self.ready.set(true);
        let why: Vec<String> = programs
            .iter()
            .zip(&states)
            .filter_map(|((_, label), state)| match state {
                Some(Err(log)) => Some(label.as_ref().map_or_else(|| log.trim().to_string(), |l| format!("{l}: {}", log.trim()))),
                _ => None,
            })
            .collect();
        if !why.is_empty() {
            let _ = self.error.set(why.join("
"));
        }
    }

    /// Why programs did not compile: one line per program, named by its material.
    pub(super) fn error(&self) -> Option<&str> {
        self.error.get().map(String::as_str)
    }

    pub(super) fn inputs(&self) -> render::Shaders<'_> {
        render::Shaders { slots: &self.slots, size: [self.size.0, self.size.1], time: self.time, uniforms: &self.uniforms, images: &self.images, lights: &self.lights }
    }
}

/// A uniform an SkSL slot declares, hoisted out of its text: declared once for all slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Decl {
    /// The SkSL type as written (`float2`, `half4`, `shader`).
    pub(super) ty: String,
    pub(super) name: String,
    /// `[n]` when it is an array.
    pub(super) array: String,
}

/// A slot's SkSL made ready for a shading language: its uniforms taken out (`decls`), its own
/// top-level names (`main`, helpers, constants, structs) renamed around it with `#define`s, so
/// several slots live in one shader; `child.eval(p)` becomes `dui_eval(child, p)`. The text itself
/// is left as written: GLSL takes it with `SKSL_PRELUDE`, Metal with `MSL_PRELUDE`.
pub(super) fn slot_code(slot: Slot, sksl: &str, decls: &mut Vec<Decl>) -> String {
    glsl(Some(slot), sksl, decls)
}

/// A library's SkSL (`lights::LIGHTS_SKSL`): its uniforms taken out, its names kept.
pub(super) fn library_code(sksl: &str, decls: &mut Vec<Decl>) -> String {
    glsl(None, sksl, decls)
}

fn glsl(slot: Option<Slot>, sksl: &str, decls: &mut Vec<Decl>) -> String {
    let bytes = sksl.as_bytes();
    let mut out: Vec<u8> = bytes.to_vec();
    let mut names: Vec<String> = Vec::new();
    let mut children: Vec<String> = Vec::new();
    // Top-level items: from the end of the last one to a `;` or a `}` at depth 0.
    let (mut i, mut depth, mut start) = (0, 0i32, 0);
    let mut clean = String::new();
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if c == b'#' && depth == 0 && clean.trim().is_empty() {
            // A preprocessor line stays as it is.
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            start = i;
            continue;
        }
        if depth == 0 {
            clean.push(c as char);
        }
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    item(&clean, start, i + 1, &mut out, &mut names, &mut children, decls);
                    clean.clear();
                    start = i + 1;
                }
            }
            b';' if depth == 0 => {
                item(&clean, start, i + 1, &mut out, &mut names, &mut children, decls);
                clean.clear();
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let mut body = String::from_utf8(out).unwrap_or_default();
    for child in &children {
        body = body.replace(&format!("{child}.eval("), &format!("dui_eval({child}, "));
    }
    let Some(slot) = slot else {
        return format!("#line 1 9
{body}
");
    };
    let prefix = format!("dui_{}", slot.name());
    let mut code = String::new();
    for name in &names {
        let to = if name == "main" { prefix.clone() } else { format!("{prefix}_{name}") };
        code.push_str(&format!("#define {name} {to}\n"));
    }
    code.push_str(&format!("#line 1 {}\n{body}\n", slot as usize + 1));
    for name in &names {
        code.push_str(&format!("#undef {name}\n"));
    }
    code
}

/// One top-level item (`clean`: its text at depth 0 without comments, `start..end` in the source):
/// a uniform is taken out, a function, constant or struct gives its name.
fn item(clean: &str, start: usize, end: usize, out: &mut [u8], names: &mut Vec<String>, children: &mut Vec<String>, decls: &mut Vec<Decl>) {
    let text = clean.trim();
    let words: Vec<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    let mut add = |name: &str| {
        if !name.is_empty() && !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    };
    match words.first().copied() {
        None => {}
        Some("uniform") => {
            let rest = text["uniform".len()..].trim().trim_end_matches(';');
            let (ty, list) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            for one in list.split(',') {
                let one: String = one.chars().filter(|c| !c.is_whitespace()).collect();
                let (name, array) = match one.find('[') {
                    Some(at) => (one[..at].to_string(), one[at..].to_string()),
                    None => (one, String::new()),
                };
                if name.is_empty() {
                    continue;
                }
                if ty == "shader" && !children.contains(&name) {
                    children.push(name.clone());
                }
                if !decls.iter().any(|d| d.name == name) {
                    decls.push(Decl { ty: ty.to_string(), name, array });
                }
            }
            // Blanked, lines kept: errors still point at the line written.
            for b in &mut out[start..end] {
                if *b != b'\n' {
                    *b = b' ';
                }
            }
        }
        Some("struct") => add(words.get(1).copied().unwrap_or("")),
        Some(_) => {
            // A function: the name before its `(`; a constant or variable: the name before its
            // `=`, `[` or `;`.
            let paren = text.find('(');
            let assign = text.find(['=', '[', ';']);
            let cut = match (paren, assign) {
                (Some(p), Some(a)) if a < p => a,
                (Some(p), _) => p,
                (None, Some(a)) => a,
                (None, None) => text.len(),
            };
            let head = text[..cut].trim_end();
            let name = head.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
            add(name);
        }
    }
}

/// `uniform` lines for `decls`, SkSL children as GLSL samplers.
/// The 3D inputs: declared as uniforms in a slot's text, the surface point's own values in 3D.
pub(super) const INPUTS: [&str; 3] = ["iPosition", "iNormal", "iViewDirection"];

#[cfg_attr(any(target_os = "macos", target_os = "ios"), allow(dead_code))] // the GL path reads it
pub(super) fn glsl_declarations(decls: &[Decl]) -> String {
    decls
        .iter()
        .filter(|d| !INPUTS.contains(&d.name.as_str()))
        .map(|d| format!("uniform {} {}{};\n", if d.ty == "shader" { "sampler2D" } else { d.ty.as_str() }, d.name, d.array))
        .collect()
}

/// Names a slot may declare that change per surface: they live in the Metal path's `Object`, not in
/// its uniform buffer, so a surface changes them without writing the buffer again.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))] // the Metal path reads it
pub(super) const PER_SURFACE: [(&str, &str); 3] = [("iMouse", "mouse"), ("iMaterialIndex", "material"), ("iMaterialImageResolution", "material_image_resolution")];

/// Where one hoisted uniform sits in the Metal path's uniform buffer, and how its values are
/// written there (`components` and `ints` as `kind`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))] // the Metal path reads it
pub(super) struct Binding {
    pub(super) name: String,
    pub(super) offset: usize,
    pub(super) components: i32,
    pub(super) ints: bool,
    /// Elements: 1 when it is not an array.
    pub(super) len: usize,
    /// Bytes from one element to the next.
    pub(super) stride: usize,
    /// Bytes from one column to the next, for a matrix (0 otherwise).
    pub(super) column: usize,
}

/// The MSL of the hoisted uniforms: the fields of the uniform struct, the `#define`s that make a
/// slot's text read them (`iTime` -> `u.iTime`, a per-surface name -> `o.mouse`), the `#undef`s
/// that close them again, and where each one is written.
#[derive(Default, Debug)]
#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))] // the Metal path reads it
pub(super) struct MslUniforms {
    pub(super) fields: String,
    pub(super) defines: String,
    pub(super) undefs: String,
    pub(super) bindings: Vec<Binding>,
    /// The whole struct's size in bytes.
    pub(super) size: usize,
}

/// The MSL type of a uniform with `components` floats per element (`-n` for an n x n matrix), its
/// alignment, the bytes one element takes and the bytes one matrix column takes.
///
/// A three-component uniform inside an array is `packed_float3`, 12 bytes with no padding, so the
/// app's values go in exactly as GL takes them (`glUniform3fv`: 3 floats per element). A single
/// one is a plain `float3`, which MSL pads to 16: there is only one element, so nothing shifts.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))] // the Metal path reads it
fn msl_type(components: i32, ints: bool, array: bool) -> (String, usize, usize, usize) {
    let scalar = if ints { "int" } else { "float" };
    match components {
        1 => (scalar.to_string(), 4, 4, 0),
        2 => (format!("{scalar}2"), 8, 8, 0),
        3 if array => (format!("packed_{scalar}3"), 4, 12, 0),
        3 => (format!("{scalar}3"), 16, 16, 0),
        4 => (format!("{scalar}4"), 16, 16, 0),
        -2 => ("float2x2".to_string(), 8, 16, 8),
        -3 => ("float3x3".to_string(), 16, 48, 16),
        _ => ("float4x4".to_string(), 16, 64, 16),
    }
}

/// The uniform struct and its `#define`s for these declarations. The 3D inputs and the
/// `uniform shader` children are left out: they are members of `DuiCtx` under their own names.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))] // the Metal path reads it
pub(super) fn msl_uniforms(decls: &[Decl]) -> MslUniforms {
    let mut out = MslUniforms::default();
    let mut align = 4;
    for d in decls {
        if INPUTS.contains(&d.name.as_str()) || d.ty == "shader" {
            continue;
        }
        if let Some((_, field)) = PER_SURFACE.iter().find(|(n, _)| *n == d.name) {
            out.defines.push_str(&format!("#define {} o.{field}\n", d.name));
            out.undefs.push_str(&format!("#undef {}\n", d.name));
            continue;
        }
        let Some((components, ints)) = kind(&d.ty) else { continue };
        let len: usize = d.array.trim_matches(['[', ']']).parse().unwrap_or(1);
        let (ty, field_align, stride, column) = msl_type(components, ints, !d.array.is_empty());
        out.size = out.size.next_multiple_of(field_align);
        align = align.max(field_align);
        out.fields.push_str(&format!("    {ty} {}{};\n", d.name, d.array));
        out.defines.push_str(&format!("#define {} u.{}\n", d.name, d.name));
        out.undefs.push_str(&format!("#undef {}\n", d.name));
        out.bindings.push(Binding { name: d.name.clone(), offset: out.size, components, ints, len, stride, column });
        out.size += stride * len.max(1);
    }
    out.size = out.size.next_multiple_of(align).max(4);
    out
}

/// How the values of a hoisted uniform are written: float components per element (`-n` for an
/// n x n matrix), ints when `true`; `None` = not written from the app (a child, a struct).
pub(super) fn kind(ty: &str) -> Option<(i32, bool)> {
    Some(match ty {
        "float" | "half" => (1, false),
        "float2" | "half2" | "vec2" => (2, false),
        "float3" | "half3" | "vec3" => (3, false),
        "float4" | "half4" | "vec4" => (4, false),
        "float2x2" | "half2x2" | "mat2" => (-2, false),
        "float3x3" | "half3x3" | "mat3" => (-3, false),
        "float4x4" | "half4x4" | "mat4" => (-4, false),
        "int" | "bool" => (1, true),
        "int2" | "ivec2" => (2, true),
        "int3" | "ivec3" => (3, true),
        "int4" | "ivec4" => (4, true),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_4_and_9_tap_shadow_filters_are_built_ahead() {
        use crate::render::shadow_variant;
        let mut s = ShaderState::default();
        s.set_variants(false, shadow_variant(1, 4), false, false);
        let built: Vec<u8> = s.programs(std::iter::empty()).iter().map(|(v, _)| v.4).collect();
        assert_eq!(built, [shadow_variant(1, 4), shadow_variant(1, 2), shadow_variant(1, 3)]);
        // Already one of them: built once.
        s.set_variants(false, shadow_variant(1, 2), false, false);
        assert_eq!(s.programs(std::iter::empty()).len(), 2);
    }

    #[test]
    fn hoists_uniforms_and_renames_top_level_names() {
        let sksl = "uniform float iTime; // the clock\nuniform float2 iResolution, a[3];\nuniform shader iImage1;\n\
                    const half K = 2.0;\nstruct S { float x; };\n/* a { brace */ float hash(float2 p) { return fract(p.x * K); }\n\
                    half4 main(float2 fragCoord) { return iImage1.eval(fragCoord) * hash(fragCoord) * iTime; }";
        let mut decls = Vec::new();
        let code = slot_code(Slot::Glow, sksl, &mut decls);
        let names: Vec<_> = decls.iter().map(|d| (d.ty.as_str(), d.name.as_str(), d.array.as_str())).collect();
        assert_eq!(names, [("float", "iTime", ""), ("float2", "iResolution", ""), ("float2", "a", "[3]"), ("shader", "iImage1", "")]);
        assert!(!code.contains("uniform"));
        for (from, to) in [("K", "dui_glow_K"), ("S", "dui_glow_S"), ("hash", "dui_glow_hash"), ("main", "dui_glow")] {
            assert!(code.contains(&format!("#define {from} {to}\n")), "{from} in {code}");
            assert!(code.contains(&format!("#undef {from}\n")));
        }
        assert!(code.contains("dui_eval(iImage1, fragCoord)"));
        // Lines kept for error messages.
        assert_eq!(code.matches('\n').count(), sksl.matches('\n').count() + 2 + 2 * 4);
        let mut again = decls.clone();
        slot_code(Slot::Color, "uniform float iTime;\nhalf4 main(float2 p) { return half4(iTime); }", &mut again);
        assert_eq!(again, decls, "a uniform two slots declare is declared once");
        assert_eq!(kind("float4x4"), Some((-4, false)));
        assert_eq!(kind("shader"), None);
    }

    #[test]
    fn msl_uniform_struct_and_layout() {
        let sksl = "uniform float iTime;\nuniform float2 iResolution;\nuniform float3 uTint;\n\
                    uniform float3 iLightColor[8];\nuniform float3x3 uRot;\nuniform int iMaterialIndex;\n\
                    uniform float4 iMouse;\nuniform shader iImage1;\nuniform float3 iNormal;\n\
                    half4 main(float2 p) { return half4(iTime); }";
        let mut decls = Vec::new();
        slot_code(Slot::Glow, sksl, &mut decls);
        let u = msl_uniforms(&decls);
        let at = |name: &str| u.bindings.iter().find(|b| b.name == name).unwrap_or_else(|| panic!("{name} in {:?}", u.bindings));
        // Each one aligned as MSL wants it, in the order written.
        assert_eq!(at("iTime").offset, 0);
        assert_eq!(at("iResolution").offset, 8);
        // A single float3 is a padded float3: 16-byte aligned, 16 wide.
        assert_eq!((at("uTint").offset, at("uTint").stride), (16, 16));
        // An array of them is packed_float3: 12 bytes each, exactly as glUniform3fv sends them.
        assert_eq!((at("iLightColor").offset, at("iLightColor").stride, at("iLightColor").len), (32, 12, 8));
        assert!(u.fields.contains("packed_float3 iLightColor[8];"), "{}", u.fields);
        assert!(u.fields.contains("float3 uTint;") && !u.fields.contains("packed_float3 uTint"), "{}", u.fields);
        // A 3 x 3 matrix: three 16-byte columns.
        assert_eq!((at("uRot").stride, at("uRot").column), (48, 16));
        // The slot reads its uniforms off the struct, the per-surface ones off the object.
        assert!(u.defines.contains("#define iTime u.iTime\n"));
        assert!(u.defines.contains("#define iMouse o.mouse\n"), "{}", u.defines);
        assert!(u.defines.contains("#define iMaterialIndex o.material\n"));
        for name in ["iTime", "iMouse", "iMaterialIndex"] {
            assert!(u.undefs.contains(&format!("#undef {name}\n")), "{name} in {}", u.undefs);
        }
        // Per-surface names, the 3D inputs and the children are not in the buffer.
        for name in ["iMouse", "iMaterialIndex", "iNormal", "iImage1"] {
            assert!(!u.bindings.iter().any(|b| b.name == name), "{name} in {:?}", u.bindings);
            assert!(!u.fields.contains(&format!(" {name};")), "{name} in {}", u.fields);
        }
        // Rounded up to the widest member's alignment.
        assert_eq!(u.size % 16, 0);
    }
}
