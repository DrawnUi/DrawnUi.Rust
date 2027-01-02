//! The GPU side: one shader program and one copy of each model per GPU context, shared by every
//! control; each control draws its objects in one pass into its own texture, which Skia shows.
//! OpenGL (WebGL2 in the browser; desktop GL and GL ES on Windows, Linux and Android on GL),
//! Vulkan (Android, its default) and Metal (macOS, iOS).

use std::collections::HashMap;
use std::rc::{Rc, Weak};

use glam::Mat4;
#[allow(unused_imports)]
use drawnui::skia::{ISize, Image};

use super::scene::{MaterialOverride, Scene, Texture3D};
use super::shaders::Slots;
#[allow(unused_imports)]
use drawnui::Gpu;

/// The alpha under which a surface's fragments are cut away (`discard`): its glTF MASK cutoff,
/// 0.02 where a fragment can come out (nearly) transparent, 0 where none can. Surfaces at 0 draw
/// through programs without `discard`, which keep the GPU's early depth test: on tiled mobile GPUs
/// (Mali, Adreno, Apple) a `discard` anywhere in a program turns it off for all its pixels. Errs
/// toward cutting: a surface whose fragments might cut keeps the program that does.
pub(super) fn cut_of(material: Option<&super::scene::Material>, changed: Option<&MaterialOverride>, slots: &Slots) -> f32 {
    const LOW: f32 = 0.02;
    if let Some(cutoff) = material.and_then(|m| m.mask) {
        return cutoff;
    }
    if material.is_some_and(|m| m.blend) || slots.get(super::shaders::Slot::Color).is_some() || slots.get(super::shaders::Slot::Alpha).is_some() {
        return LOW;
    }
    let alpha = changed.and_then(|c| c.color).or(material.map(|m| m.color)).map_or(1.0, |c| c[3]);
    let texel = match changed.and_then(|c| c.image.as_ref()) {
        Some(image) => image.1,
        None => material.map_or(255, |m| m.texture_alpha),
    };
    if alpha * texel as f32 / 255.0 < LOW { LOW } else { 0.0 }
}

/// Per object, per material of its scene: the slots of its program (a material's over the
/// control's, marked when it cuts) and its cut (`cut_of`), flat, with each object's first index.
/// `None` when every surface draws through the control's own program (plain models, no
/// material slots, nothing cut): nothing is made per frame then.
pub(super) fn material_programs(items: &[Item], slots: &Slots) -> Option<(Vec<(Slots, f32)>, Vec<usize>)> {
    let key = |item: &Item, i: usize, m: &super::scene::Material| {
        let changed = item.materials.get(i);
        let own = changed.filter(|c| !c.shaders.is_empty()).map(|c| c.slots_over(slots));
        let s = own.unwrap_or_else(|| slots.clone());
        let cut = cut_of(Some(m), changed, &s);
        (if cut > 0.0 { s.cut(true) } else { s }, cut)
    };
    let any = items.iter().any(|item| {
        item.scene.materials.iter().enumerate().any(|(i, m)| item.materials.get(i).is_some_and(|c| !c.shaders.is_empty()) || cut_of(Some(m), item.materials.get(i), slots) > 0.0)
    });
    if !any {
        return None;
    }
    let mut keys = Vec::new();
    let mut starts = Vec::with_capacity(items.len());
    for item in items {
        starts.push(keys.len());
        keys.extend(item.scene.materials.iter().enumerate().map(|(i, m)| key(item, i, m)));
    }
    Some((keys, starts))
}

/// One object to draw: its scene, every node's world matrix (the object's place included), the
/// nodes hidden and the materials changed.
pub(super) struct Item<'a> {
    pub(super) morphs: crate::morph::Weights,
    pub(super) scene: &'a Rc<Scene>,
    pub(super) pose: &'a [Mat4],
    /// Its pose the frame before, for motion blur (`None` = it was not there: no blur).
    pub(super) before: Option<&'a [Mat4]>,
    pub(super) hidden: &'a [bool],
    pub(super) materials: &'a [MaterialOverride],
    /// World to the lights' space (`lights`): field space for a layer's object, the model's own
    /// axes renamed for a model.
    pub(super) field: Mat4,
    /// `iMouse` of its slots (`fragCoord` units).
    pub(super) mouse: [f32; 4],
    /// The control's own key for it, given back in `Picked::item`.
    pub(super) key: u32,
    /// It draws into the shadow maps (false: a blob shadow under it instead, `Blobs`).
    pub(super) casts: bool,
    /// Each skinned node's sphere in this pose (`skinned_sphere`), made the first time a pass asks.
    pub(super) skinned: std::cell::OnceCell<Vec<Option<(glam::Vec3, f32)>>>,
}

impl Style<'_> {
    fn outlines(&self, key: u32, node: usize) -> bool {
        self.outline_target.is_none_or(|(object, index)| object == key && index.is_none_or(|i| i == node))
    }
}

/// How a control draws its objects: the look, and an outline around every shape.
pub(super) struct Style<'a> {
    /// The objects in the control's last picture, their keys in order; empty = it has none at this size.
    pub(super) shown: &'a [u32],
    pub(super) fragment: Option<(&'static str, [f32; 4])>,
    pub(super) look: super::Look,
    /// Tone mapping and exposure.
    pub(super) tone: (super::ToneMapping, f32),
    /// Distance fog.
    pub(super) fog: super::Fog,
    /// Glow around the bright parts: drawn in a half-float target, then tone mapped in a last pass.
    pub(super) bloom: Option<super::Bloom>,
    /// Motion blur: a velocity image drawn with the scene, the scene blurred along it before the glow.
    pub(super) motion_blur: Option<super::MotionBlur>,
    /// Ambient occlusion and its radius in world units: the depth drawn with the scene (a second
    /// color target), darkened at half size, blurred and multiplied in the last pass.
    pub(super) ambient_occlusion: Option<(super::AmbientOcclusion, f32)>,
    /// Light shafts from the sun (`shafts_of`): drawn from the depth (the same second target) at
    /// half size and added in the last pass, in the frames where the sun is seen.
    pub(super) light_shafts: Option<Shafts>,
    /// Depth of field: drawn from the depth (the same second target) at half size and mixed in the
    /// last pass by each pixel's blur circle. GL and WebGL2.
    pub(super) depth_of_field: Option<super::DepthOfField>,
    /// The app's post shader (SkSL `half4 post(float2 uv, half4 color)`): run in the last pass on
    /// the scene with its depth, before the glow and tone mapping. GL and WebGL2.
    pub(super) post_shader: Option<&'a str>,
    pub(super) post_chain: Option<&'a crate::PostChain3D>,
    /// The mirror floor (`mirror_of`): the scene drawn once more, mirrored across the floor, first.
    pub(super) mirror: Option<Mirror>,
    /// Light and reflections from a panorama, once it is read (`None` = the lights' sky).
    pub(super) environment: Option<Env>,
    /// The camera of the frame before (`None` = no frame before: no blur this frame).
    pub(super) before: Option<Mat4>,
    /// Outline width in pixels (0 = none).
    pub(super) outline_target: Option<(u32, Option<usize>)>,
    pub(super) outline: f32,
    /// Outline color, sRGB, premultiplied by the shader.
    pub(super) outline_color: [f32; 4],
    /// Samples a pixel for smooth edges (0 = none, 2, 4), as near as the device has: drawn
    /// multisampled, then resolved into the control's texture. With `true` (the HDR cap lowered
    /// it) a device without that count takes fewer, never more.
    pub(super) samples: (u32, bool),
    /// The SkSL slots of the surfaces and their inputs (`glow_shader`, `set_shader_uniform`, ...).
    pub(super) shaders: Shaders<'a>,
    /// A point to pick on the GPU after the frame: what a movement slot moved is where the GPU
    /// drew it, not where the CPU ray finds it. See `take_picks`.
    pub(super) pick: Option<PickRequest>,
    /// Shadows cast by the lights (`shadows(true)`), with the floor that shows them.
    pub(super) shadows: Option<Shadows>,
    /// Far surfaces draw simpler versions of themselves (`lod`).
    pub(super) lod: bool,
    /// Soft dark discs on the ground under objects that cast no map shadow (`ShadowQuality3D::Blob`, `set_blob_shadow`).
    pub(super) blobs: Option<Blobs>,
}

/// Blob shadows: one triangle strip of every disc on the ground, in field space (x, y, then the
/// disc's corner and darkness packed as `corner + darkness * 0.999`), the ground's height in field
/// space and field space to the world (as the shadow floor's).
pub(super) struct Blobs {
    pub(super) strip: Vec<f32>,
    pub(super) z: f32,
    pub(super) ground_to_world: Mat4,
}

#[cfg(test)]
mod blob_tests {
    /// What `BLOB_VS` reads from a corner: its corner offset and its disc's darkness.
    fn decode(z: f32) -> ([f32; 2], f32) {
        let c = z.floor();
        ([(c % 2.0) * 2.0 - 1.0, if c >= 1.5 { 1.0 } else { -1.0 }], z.fract() / 0.999)
    }

    #[test]
    fn blobs_join_in_one_strip_and_each_corner_says_where_it_is() {
        let mut strip = Vec::new();
        super::push_blob(&mut strip, 10.0, 20.0, 2.0, 0.5);
        super::push_blob(&mut strip, -5.0, 0.0, 1.0, 1.0);
        // 4 corners, 2 joining (repeated) vertices, 4 corners.
        assert_eq!(strip.len(), 10 * 3);
        let v = |i: usize| (strip[i * 3], strip[i * 3 + 1], decode(strip[i * 3 + 2]));
        for (i, (x, y, r, dark)) in [(0, (10.0, 20.0, 2.0, 0.5)), (6, (-5.0, 0.0, 1.0, 1.0))] .iter().flat_map(|(s, b)| (0..4).map(move |c| (s + c, *b))) {
            let (vx, vy, (d, k)) = v(i);
            assert!((vx - (x + d[0] * r)).abs() < 1e-4 && (vy - (y + d[1] * r)).abs() < 1e-4, "corner {i}");
            assert!((k - dark).abs() < 2e-3, "darkness {i}: {k}");
        }
        // The joining vertices repeat the first disc's last corner and the second's first.
        assert_eq!((v(4).0, v(4).1), (v(3).0, v(3).1));
        assert_eq!((v(5).0, v(5).1), (v(6).0, v(6).1));
    }
}

/// Adds a blob shadow to `strip` (see `Blobs`): a disc of `radius` around field point (`x`, `y`),
/// `darkness` at its middle; discs join through two repeated vertices.
pub(super) fn push_blob(strip: &mut Vec<f32>, x: f32, y: f32, radius: f32, darkness: f32) {
    let dark = darkness.clamp(0.0, 1.0) * 0.999;
    let corner = |c: usize| [x + if c % 2 == 1 { radius } else { -radius }, y + if c >= 2 { radius } else { -radius }, c as f32 + dark];
    if strip.len() >= 3 {
        let last = [strip[strip.len() - 3], strip[strip.len() - 2], strip[strip.len() - 1]];
        strip.extend(last);
        strip.extend(corner(0));
    }
    for c in 0..4 {
        strip.extend(corner(c));
    }
}

/// An environment ready to draw with (`crate::Environment` whose panorama is read).
pub(super) struct Env {
    pub(super) data: std::sync::Arc<crate::env::EnvData>,
    pub(super) intensity: f32,
    pub(super) rotation: f32,
    pub(super) background: bool,
}

impl Env {
    /// The control's environment, and whether its panorama is still being read (`control` is redrawn
    /// when it is). Until then `read`, the last one that was, stays.
    pub(super) fn of(e: Option<&crate::Environment>, read: &std::cell::RefCell<Option<crate::Environment>>, control: drawnui::ControlId, waker: Option<&drawnui::Waker>) -> (Option<Env>, bool) {
        let data = e.and_then(|e| e.image.data(control, waker));
        let waiting = data.is_none() && e.is_some_and(|e| !e.image.failed());
        let mut read = read.borrow_mut();
        if !waiting {
            *read = e.filter(|_| data.is_some()).cloned();
        }
        let env = read.as_ref().and_then(|e| Some(Env { data: e.image.peek()?, intensity: e.intensity.max(0.0), rotation: e.rotation, background: e.background }));
        (env, waiting)
    }

    /// The shaders' `u_env_look`: intensity, the turn's cosine and sine, the level 64 wide.
    pub(super) fn look(&self) -> [f32; 4] {
        let a = -self.rotation.to_radians();
        [self.intensity, a.cos(), a.sin(), self.data.rough_mip as f32]
    }

    /// The shaders' `u_env_sh`: 9 x vec4 (Metal takes `data.sh` as it is).
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    pub(super) fn sh(&self) -> Vec<f32> {
        self.data.sh.iter().flatten().copied().collect()
    }
}

/// The lights' uniforms and the lights without their sky: an environment lights from all around
/// in its place.
pub(super) fn without_sky(s: &Shaders) -> (Vec<(String, Vec<f32>)>, Vec<drawnui::lights::Light>) {
    let uniforms = s.uniforms.iter().map(|(n, v)| (n.clone(), if n == "iSkyTop" || n == "iSkyBottom" { vec![0.0; v.len()] } else { v.clone() })).collect();
    let lights = s.lights.iter().filter(|l| !matches!(l, drawnui::lights::Light::Sky { .. })).copied().collect();
    (uniforms, lights)
}

/// Lights casting shadows at most, per control: the first sun and the first spot.
pub(super) const MAX_CASTERS: usize = 2;

/// A control's shadows: the lights casting them, how soft their edges are, and the floor under the
/// objects that shows only their shadows. Everything in field space (the lights' space), where every
/// object of a layer stands on one ground, however each is tilted toward the viewer.
pub(super) struct Shadows {
    pub(super) casters: Vec<Caster>,
    /// The side of each depth map, texels: about 1.5 per pixel of the control, 512 to 2048.
    pub(super) map: i32,
    /// Edge softness: the depth map read at 4 x 4 points this many texels apart.
    pub(super) soft: f32,
    /// Compared taps per side of the filter (`shadow_grid`): 1 to 4, built into the programs.
    pub(super) grid: u8,
    /// The floor's darkness under a full shadow (0 = no floor), its corners in field space, and
    /// field space to the world the camera sees, for points of the floor.
    pub(super) ground: f32,
    pub(super) ground_quad: [glam::Vec3; 4],
    pub(super) ground_to_world: Mat4,
}

/// What the depth maps of `casters` show: the lights' matrices, and per object its scene, the
/// places of its nodes, what is hidden and whether it waits for its programs.
pub(super) fn shadow_key(casters: &[Caster], items: &[Item], waiting: &[bool]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let matrix = |h: &mut std::collections::hash_map::DefaultHasher, m: &Mat4| m.to_cols_array().iter().for_each(|v| v.to_bits().hash(h));
    for c in casters {
        matrix(&mut h, &c.view_proj);
    }
    for (item, wait) in items.iter().zip(waiting) {
        (Rc::as_ptr(item.scene) as usize, wait, item.hidden, item.casts).hash(&mut h);
        item.pose.iter().for_each(|m| matrix(&mut h, m));
        // Hash in node order, independent of per-frame map iteration.
        if !item.morphs.is_empty() {
            for i in 0..item.scene.nodes.len() {
                if let Some(ws)=item.morphs.get(&i) {
                    i.hash(&mut h);
                    for w in ws {w.to_bits().hash(&mut h);}
                }
            }
        }
        item.materials.iter().for_each(|m| m.hidden.hash(&mut h));
    }
    h.finish()
}

/// A light casting shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Caster {
    /// Its index among the app's lights as the light library counts them (`Sky` not counted);
    /// -1 = the look's own key light.
    pub(super) light: i32,
    /// Field space to its depth map's clip space.
    pub(super) view_proj: Mat4,
    /// How far a point moves along its normal before the test, field units: about a texel and a
    /// half of the map there, so a surface does not shadow itself in stripes.
    pub(super) bias: f32,
}

impl Caster {
    /// A sun's map: depth is even along the light's way (a spot's is not). Its depth offset is the
    /// same on every GPU API, 4 steps of Vulkan's 16-bit map.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub(super) fn even(&self) -> bool {
        self.view_proj.row(3).truncate() == glam::Vec3::ZERO
    }
}

/// The shadows of objects within `bounds` (field space) lit by `lights` (field space; empty = the
/// look's own key light, `own_light` toward it): a shadow map for the first directional light and
/// the first spot. `soft` 0 (hard) to 1 (soft); `ground` the floor's darkness, 0 = none. `reach`:
/// the camera (`view_proj`) and how far from it the sun's shadows go (`shadow_reach`), None = the
/// sun's map covers the whole model.
pub(super) fn shadows(lights: &[drawnui::lights::Light], own_light: glam::Vec3, bounds: (glam::Vec3, glam::Vec3), soft: f32, samples: Option<u8>, ground: f32, ground_to_world: Mat4, size: ISize, reach: Option<(Mat4, f32)>) -> Shadows {
    use drawnui::lights::Light;
    use glam::Vec3;
    let (lo, hi) = bounds;
    let center = (lo + hi) * 0.5;
    let radius = ((hi - lo).length() * 0.5).max(1e-4);
    // With a reach the sun's map covers what the camera sees up to it, when that is less than the model.
    let near = reach.and_then(|(vp, d)| reach_sphere(vp, d, ground_to_world.inverse())).filter(|s| s.1 < radius);
    // A reach's map covers far less than the model: 1024 is already sharper, and a quarter of the fill.
    let map = ((size.width.max(size.height) as u32 * 3 / 2).next_power_of_two() as i32).clamp(512, if debug_flag("map1024") || near.is_some() { 1024 } else { 2048 });
    let bias = |extent: f32| extent / map as f32 * 1.5;
    let up = |d: Vec3| if d.z.abs() < 0.95 { Vec3::Z } else { Vec3::Y };
    let sun = |to_light: Vec3, light: i32| {
        let l = to_light.normalize_or(Vec3::Z);
        let (mut at, r) = near.unwrap_or((center, radius));
        if near.is_some() {
            // On whole texels of the map across the light: the shadows' edges hold still while the camera moves.
            let turn = Mat4::look_at_rh(Vec3::ZERO, -l, up(l));
            let (texel, c) = (2.0 * r / map as f32, turn.transform_point3(at));
            at = turn.inverse().transform_point3(Vec3::new((c.x / texel).round() * texel, (c.y / texel).round() * texel, c.z));
        }
        // Back far enough toward the light to keep every caster of the model in the map.
        let back = (r * 3.0).max((center - at).dot(l) + radius + r * 0.5);
        let view = Mat4::look_at_rh(at + l * back, at, up(l));
        // Deep enough to reach the floor where long shadows fall.
        Caster { light, view_proj: Mat4::orthographic_rh_gl(-r, r, -r, r, r * 0.5, back + r * 11.0) * view, bias: bias(2.0 * r) }
    };
    let spot = |position: Vec3, direction: Vec3, range: f32, outer: f32, light: i32| {
        let d = direction.normalize_or(-Vec3::Z);
        let distance = (center - position).length();
        let far = if range > 0.0 { range } else { distance + radius * 8.0 };
        // Near the model, not at the light: a 16-bit map (Vulkan) keeps its depth steps where the
        // casters are. Not up to the model itself: these are its bounds at rest, animated and moved
        // parts reach out of them.
        let gap = (center - position).dot(d) - radius;
        let near = (radius * 0.01).max(gap * 0.25).clamp(far * 0.002, far * 0.1);
        let fov = (outer * 2.0 + 4.0).clamp(10.0, 160.0).to_radians();
        let view = Mat4::look_at_rh(position, position + d, up(d));
        Caster { light, view_proj: Mat4::perspective_rh_gl(fov, 1.0, near, far) * view, bias: bias(2.0 * distance.max(radius) * (fov * 0.5).tan()) }
    };
    let mut casters = Vec::new();
    let (mut have_sun, mut have_spot, mut index) = (false, false, 0);
    for light in lights {
        match *light {
            Light::Sky { .. } => continue,
            Light::Directional { direction, .. } if !have_sun => {
                have_sun = true;
                casters.push(sun(-Vec3::from(direction), index));
            }
            Light::Spot { position, direction, range, outer, .. } if !have_spot => {
                have_spot = true;
                casters.push(spot(Vec3::from(position), Vec3::from(direction), range, outer, index));
            }
            _ => {}
        }
        index += 1;
    }
    if lights.is_empty() {
        casters.push(sun(own_light, -1));
    }
    let (x, y, z, r) = (center.x, center.y, lo.z, radius * 6.0);
    Shadows {
        casters,
        map,
        // Reads up to 3 texels apart stay smooth (each is itself a 2 x 2 comparison); farther, steps show.
        soft: 0.5 + 2.5 * soft.clamp(0.0, 1.0),
        grid: shadow_grid(samples),
        ground,
        ground_quad: [Vec3::new(x - r, y - r, z), Vec3::new(x + r, y - r, z), Vec3::new(x + r, y + r, z), Vec3::new(x - r, y + r, z)],
        ground_to_world,
    }
}

/// Compared taps per side of the shadow filter for `samples` (`shadow_samples`), `None` = the
/// app-wide value (`set_shadow_samples`), else the platform's: 2 x 2 on Android and Apple (iPhone, iPad,
/// Mac), as DrawnUI for .NET and phone engines do (City on a Mali-G57: +27%), 4 x 4 elsewhere; the `taps16` / `taps4` debug flags pick one
/// (measurement).
pub(super) fn shadow_grid(samples: Option<u8>) -> u8 {
    match samples.or_else(|| super::shadow_samples().map(|n| n as u8)) {
        Some(n) => (super::shadow_samples_of(n) as f32).sqrt() as u8,
        None if debug_flag("taps4") => 2,
        None if cfg!(any(target_os = "android", target_vendor = "apple")) && !debug_flag("taps16") => 2,
        None => 4,
    }
}

/// The shadow filters built ahead besides a view's own (`shadow_grid`): 4 and 9 taps, so an app
/// switching between them never builds a shader in a frame.
pub(super) const SHADOW_GRIDS_AHEAD: [u8; 2] = [2, 3];

/// The bits of `Slots`' shadow count holding the filter's taps per side minus one
/// (`shadow_variant`): one program per value, so its loops unroll.
pub(super) const SHADOW_GRID_BITS: u8 = 0x30;

/// A program variant reading `maps` shadow maps with `grid` taps per side (`shadow_grid`); no maps,
/// no grid.
pub(super) fn shadow_variant(maps: u8, grid: u8) -> u8 {
    if maps == 0 { 0 } else { maps | ((grid.clamp(1, 4) - 1) << 4) }
}

/// The defines of a shadow filter with `grid` taps per side (`shaders/shadow.glsl`).
pub(super) fn shadow_grid_defines(grid: u8) -> String {
    format!("#define DUI_SHADOW_GRID {grid}\n#define DUI_SHADOW_GRID_{grid}\n")
}

/// The sphere (field space, `field` from the camera's world) around what `view_proj` sees up to
/// `reach` from its camera; None for a camera without a place.
fn reach_sphere(view_proj: Mat4, reach: f32, field: Mat4) -> Option<(glam::Vec3, f32)> {
    use glam::Vec3;
    let e = eye(view_proj);
    if e.w == 0.0 || reach <= 0.0 {
        return None;
    }
    let (inverse, eye) = (view_proj.inverse(), e.truncate());
    let at = |x: f32, y: f32, z: f32| inverse.project_point3(Vec3::new(x, y, z));
    let ahead = (at(0.0, 0.0, 1.0) - eye).normalize_or_zero();
    let depth = |p: Vec3| (p - eye).dot(ahead);
    let end = reach.min(depth(at(0.0, 0.0, 1.0)));
    let center = field.transform_point3(eye + ahead * end * 0.5);
    let mut radius = 0.0f32;
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let (n, f) = (at(x, y, -1.0), at(x, y, 1.0));
        let t = ((end - depth(n)) / (depth(f) - depth(n)).max(1e-6)).clamp(0.0, 1.0);
        for p in [n, n.lerp(f, t)] {
            radius = radius.max(field.transform_point3(p).distance(center));
        }
    }
    Some((center, radius))
}

/// How many shadow maps `shadows` makes for these lights: the program variant surfaces read.
pub(super) fn shadow_maps(lights: &[drawnui::lights::Light]) -> u8 {
    use drawnui::lights::Light;
    if lights.is_empty() {
        return 1;
    }
    lights.iter().any(|l| matches!(l, Light::Directional { .. })) as u8 + lights.iter().any(|l| matches!(l, Light::Spot { .. })) as u8
}

/// The look's own key light, toward it, in world space (the GL program's `u_light`).
pub(super) const OWN_LIGHT: [f32; 3] = [0.4, 0.8, 0.6];

/// A point to pick (pixels from the control's corner) and the control's tag for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PickRequest {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) tag: u32,
}

/// What became of a pick: found (or nothing there), or the CPU has to answer it (no GPU pick here,
/// or the GPU context was lost while it waited).
#[derive(Clone, Copy, Debug)]
pub(super) enum PickOutcome {
    Found(Option<Picked>),
    Cpu,
}

/// After a `draw`: whether it took `Style::pick` (`None` = this backend does not pick: answer it on
/// the CPU; `Some(false)` = busy with an earlier one, ask again), and the picks answered since.
#[derive(Default)]
pub(super) struct PickReport {
    pub(super) taken: Option<bool>,
    pub(super) answered: Vec<(PickRequest, PickOutcome)>,
}

/// What the GPU found under a pick (`Style::pick`): the item (its `key`), its node and primitive, and
/// the surface there (world point, normal facing the viewer, texture coordinate).
#[derive(Clone, Copy, Debug)]
pub(super) struct Picked {
    pub(super) item: u32,
    pub(super) node: usize,
    pub(super) primitive: usize,
    pub(super) point: [f32; 3],
    pub(super) normal: [f32; 3],
    pub(super) uv: [f32; 2],
}

/// The two pixels a pick pass wrote, as what the GPU found there: the surface they name (the
/// first pixel's signed id), the point, the normal and the texture coordinate. Both backends read
/// the same encoding, written by the fragment shaders' pick block.
pub(super) fn picked(surfaces: &[(u32, usize, usize)], read: [[f32; 4]; 2]) -> Option<Picked> {
    let [[id, u, v, nx], [x, y, z, ny]] = read;
    let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt() * id.signum();
    surfaces.get((id.abs().round() as usize).wrapping_sub(1)).map(|&(item, node, primitive)| Picked { item, node, primitive, point: [x, y, z], normal: [nx, ny, nz], uv: [u, v] })
}

thread_local! {
    static PICKS: std::cell::RefCell<PickReport> = std::cell::RefCell::new(PickReport::default());
}

/// What the last `draw` did with picks, once.
pub(super) fn take_picks() -> PickReport {
    PICKS.take()
}

/// The slots of a control (each material may set its own over them) and what they read: the
/// virtual size (`fragCoord` = uv * size, `iResolution` = size), `iTime` in seconds, the app's
/// uniforms and the images given for `uniform shader` children. Every backend reads them.
pub(super) struct Shaders<'a> {
    pub(super) slots: &'a Slots,
    pub(super) size: [f32; 2],
    pub(super) time: f32,
    pub(super) uniforms: &'a [(String, Vec<f32>)],
    pub(super) images: &'a [(String, Texture3D)],
    /// The app's lights, all of them (`uniforms` holds the first `MAX_LIGHTS`).
    pub(super) lights: &'a [drawnui::lights::Light],
}

/// More lights than a surface reads (`MAX_LIGHTS` that are not `Sky`): each surface then reads the
/// ones that light it most (`LightPicks`).
pub(super) fn many_lights(lights: &[drawnui::lights::Light]) -> bool {
    lights.iter().filter(|l| !matches!(l, drawnui::lights::Light::Sky { .. })).count() > drawnui::lights::MAX_LIGHTS
}

/// The lights that light a sphere (lights' space) most, by their places among the lights that are
/// not `Sky`, in their order: every directional light, then the points and spots by how much of
/// them reaches the sphere's nearest point (their fall-off, `range` 0 = no fall-off).
pub(super) fn nearest_lights(lights: &[drawnui::lights::Light], center: glam::Vec3, radius: f32) -> Vec<u16> {
    use drawnui::lights::Light;
    let luma = |c: drawnui::skia::Color, i: f32| (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0 * i.max(0.0);
    let reach = |p: [f32; 3], range: f32| {
        let d = (glam::Vec3::from(p).distance(center) - radius).max(0.0);
        if range > 0.0 { (1.0 - d / range).clamp(0.0, 1.0).powi(2) } else { 1.0 }
    };
    let mut scored: Vec<(f32, u16)> = Vec::new();
    for (n, light) in lights.iter().filter(|l| !matches!(l, Light::Sky { .. })).enumerate() {
        // ponytail: a spot is scored as a point (its cone ignored); good enough to rank.
        let score = match *light {
            Light::Directional { .. } => f32::INFINITY,
            Light::Point { position, color, intensity, range } | Light::Spot { position, color, intensity, range, .. } => luma(color, intensity) * reach(position, range),
            Light::Sky { .. } => continue,
        };
        if score > 0.0 {
            scored.push((score, n as u16));
        }
    }
    let max = drawnui::lights::MAX_LIGHTS;
    if scored.len() > max {
        scored.select_nth_unstable_by(max - 1, |a, b| b.0.total_cmp(&a.0));
        scored.truncate(max);
    }
    let mut chosen: Vec<u16> = scored.into_iter().map(|(_, n)| n).collect();
    chosen.sort_unstable();
    chosen
}

/// The light uniforms of a surface when there are many lights: per choice of lights, made once a
/// frame. `shadow_light` = each shadow caster's light among the chosen (-2 = not among them).
pub(super) struct LightValues {
    pub(super) uniforms: [(&'static str, Vec<f32>); 9],
    pub(super) shadow_light: Vec<i32>,
}

#[derive(Default)]
pub(super) struct LightPicks {
    made: std::collections::HashMap<Vec<u16>, Rc<LightValues>>,
}

impl LightPicks {
    /// The values for a surface of `item` placed by `model`, sphere `sphere` in its mesh's space.
    pub(super) fn surface(&mut self, lights: &[drawnui::lights::Light], casters: &[Caster], item: &Item, model: Mat4, sphere: (glam::Vec3, f32)) -> Rc<LightValues> {
        use drawnui::lights::Light;
        let to_lights = item.field * model;
        let center = to_lights.transform_point3(sphere.0);
        let scale = to_lights.x_axis.truncate().length().max(to_lights.y_axis.truncate().length()).max(to_lights.z_axis.truncate().length());
        let chosen = nearest_lights(lights, center, sphere.1 * scale);
        self.made
            .entry(chosen)
            .or_insert_with_key(|chosen| {
                let plain: Vec<&Light> = lights.iter().filter(|l| !matches!(l, Light::Sky { .. })).collect();
                let mut list: Vec<Light> = chosen.iter().map(|&n| *plain[n as usize]).collect();
                list.extend(lights.iter().filter(|l| matches!(l, Light::Sky { .. })).last().copied());
                let shadow_light = casters.iter().map(|c| if c.light < 0 { c.light } else { chosen.iter().position(|&n| n as i32 == c.light).map_or(-2, |k| k as i32) }).collect();
                Rc::new(LightValues { uniforms: drawnui::lights::light_uniforms(&list), shadow_light })
            })
            .clone()
    }
}

/// Compiles the program of these slots on the GPU context now, ahead of the frame that first draws it.
pub(super) fn prepare_slots(gpu: &mut Gpu, slots: &Slots) {
    #[cfg(target_os = "android")]
    if uses_vulkan(gpu) {
        return vulkan::prepare_slots(gpu, slots);
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    gl::prepare_slots(gpu, slots);
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    metal::prepare_slots(gpu, slots);
}

/// Builds the bloom passes' programs on this GPU context now (OpenGL, WebGL and Vulkan; Metal
/// nothing yet). False = call again after the next frame.
pub(super) fn prepare_bloom(gpu: &mut Gpu) -> bool {
    #[cfg(target_os = "android")]
    if uses_vulkan(gpu) {
        vulkan::prepare_bloom(gpu);
        return true;
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    return gl::prepare_bloom(gpu);
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let _ = gpu;
        true
    }
}

/// The program of these slots on this GPU context: `None` = not built yet, `Some(Err)` = why it
/// did not compile. Backends without slots have nothing to build: `Some(Ok)`.
pub(super) fn slots_state(slots: &Slots) -> Option<Result<(), String>> {
    #[cfg(target_os = "android")]
    if vulkan::active() {
        return vulkan::slots_state(slots);
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    return gl::slots_state(slots);
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return metal::slots_state(slots);
}

/// The last `draw` gave no image because the backend is still making its own shaders on their
/// thread while a World3D draws: the control asks for the next frame.
pub(super) fn pending() -> bool {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return metal::pending();
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    false
}

thread_local! {
    static KEPT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What the last `draw` put into its picture (`take_shown`).
    static SHOWN: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The objects on screen the last `draw` gave no picture for (`keeps`): their new looks are being built.
    static LATE: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// When this frame's pieces began, and when the last one ended (`upload_left`).
    static UPLOADS: std::cell::Cell<Option<(std::time::Instant, std::time::Instant)>> = const { std::cell::Cell::new(None) };
    /// The same for levels of detail, apart from the models: a crowd is drawn in them from its first picture on.
    static LEVELS: std::cell::Cell<Option<(std::time::Instant, std::time::Instant)>> = const { std::cell::Cell::new(None) };
    /// A level had to wait in this picture (`level_now`).
    static LEVELS_WAIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One more piece of what the GPU gets for the first time (a picture's rows, a surface, a program)
/// goes into this frame: about 3 ms for all views together, the rest goes into the next ones.
fn upload_left() -> bool {
    time_left(&UPLOADS)
}

/// Makes the levels of detail of one more surface for the GPU, as far as this picture has time. Once
/// some had to wait, all others wait too: every pass of a picture draws a surface in the same level.
fn level_now<'a, T>(slot: &'a std::cell::OnceCell<T>, make: impl FnOnce() -> T) -> Option<&'a T> {
    if slot.get().is_none() {
        if LEVELS_WAIT.get() || !time_left(&LEVELS) {
            LEVELS_WAIT.set(true);
            return None;
        }
        let _ = slot.set(make());
        LEVELS.set(LEVELS.get().map(|(start, _)| (start, std::time::Instant::now())));
    }
    slot.get()
}

fn time_left(pieces: &'static std::thread::LocalKey<std::cell::Cell<Option<(std::time::Instant, std::time::Instant)>>>) -> bool {
    // Tests look at the first frame: everything goes into it, unless one asks for the pieces.
    #[cfg(test)]
    if !IN_PIECES.get() {
        return true;
    }
    // 120 frames a second leave 8.3 ms; a pause of 4 tells the next frame from the next view.
    let now = std::time::Instant::now();
    match pieces.get() {
        Some((start, last)) if (now - last).as_micros() <= 4000 => (now - start).as_micros() < 3000,
        _ => {
            pieces.set(Some((now, now)));
            true
        }
    }
}

#[cfg(test)]
thread_local! {
    static IN_PIECES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `piece` as far as this frame has time; true = it said it was the last.
fn in_portions(mut piece: impl FnMut() -> bool) -> bool {
    while upload_left() {
        let last = piece();
        upload_done();
        if last {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod pieces_tests {
    use super::*;

    /// Notes what it is given; takes pictures two rows at a time and refuses one morph.
    #[derive(Default)]
    struct Notes(Vec<String>);

    impl Upload for Notes {
        type Picture = u32;
        type Surface = usize;
        type Morph = usize;
        type Part = u32;
        fn picture(&mut self, (_, _, h): &(Vec<u8>, u32, u32), part: &mut Option<u32>) -> Option<u32> {
            let row = part.take().unwrap_or(0);
            self.0.push(format!("row {row} of {h}"));
            if row + 2 < *h {
                *part = Some(row + 2);
                return None;
            }
            Some(*h)
        }
        fn surface(&mut self, p: &crate::scene::Primitive) -> usize {
            self.0.push("surface".into());
            p.indices.len()
        }
        fn morph(&mut self, deltas: &Vec<[f32; 4]>) -> Option<usize> {
            self.0.push("morph".into());
            (deltas.len() > 1).then_some(deltas.len())
        }
    }

    /// Every picture, surface and shape goes over once, a mesh without surfaces is passed, and a
    /// shape the GPU refuses does not hold the model up; another frame goes on where this one ended.
    #[test]
    fn a_model_goes_over_piece_by_piece() {
        let mut scene = crate::shapes::Model3D::new().part("a", crate::shapes::Mesh3D::sphere(1.0), drawnui::prelude::Color::WHITE).part("b", crate::shapes::Mesh3D::cylinder(0.3, 1.0), drawnui::prelude::Color::WHITE).to_scene();
        scene.meshes.insert(1, Vec::new());
        scene.meshes.push(Vec::new());
        scene.images = vec![(vec![0; 4 * 5], 1, 5), (vec![0; 4], 1, 1)];
        scene.morphs.surfaces.insert((0, 0), vec![[0.0; 4]; 3]);
        scene.morphs.surfaces.insert((2, 0), vec![[0.0; 4]]);
        let (scene, mut gpu) = (Rc::new(scene), Notes::default());
        let mut all = HashMap::new();
        for pieces in 1.. {
            let mut c = coming(&mut all, &scene);
            if c.piece(&scene, &mut gpu) {
                assert_eq!(pieces, 4 + 2 + 2 + 1);
                assert_eq!(c.textures, [5, 1]);
                assert_eq!(c.meshes.iter().map(Vec::len).collect::<Vec<_>>(), [1, 0, 1, 0]);
                assert_eq!(c.morphs.into_iter().collect::<Vec<_>>(), [((0, 0), 3)]);
                break;
            }
            all.insert(Rc::as_ptr(&scene) as usize, c);
        }
        assert_eq!(gpu.0[..4], ["row 0 of 5", "row 2 of 5", "row 4 of 5", "row 0 of 1"]);
    }

    /// A frame takes pieces for about 3 ms, a later one goes on.
    #[test]
    fn a_frame_takes_pieces_for_a_few_milliseconds() {
        IN_PIECES.set(true);
        let mut left = 12;
        let mut frames = 1;
        while !in_portions(|| {
            std::thread::sleep(std::time::Duration::from_millis(1));
            left -= 1;
            left == 0
        }) {
            frames += 1;
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
        IN_PIECES.set(false);
        assert!((4..=12).contains(&frames), "{frames} frames");
    }
}

/// How many rows of a picture `w` pixels wide are one piece: 2 MB, about a millisecond on a phone.
fn rows_a_piece(w: u32) -> u32 {
    ((1 << 21) / (w.max(1) * 4)).max(1)
}

/// How a GPU API takes the pieces of a model (`Coming`).
trait Upload {
    type Picture;
    type Surface;
    type Morph;
    /// A picture under way.
    type Part;
    /// The next rows of a picture; `None` = more are to come.
    fn picture(&mut self, image: &(Vec<u8>, u32, u32), part: &mut Option<Self::Part>) -> Option<Self::Picture>;
    fn surface(&mut self, p: &super::scene::Primitive) -> Self::Surface;
    /// A shape's deltas; `None` = the GPU did not take them.
    fn morph(&mut self, deltas: &Vec<[f32; 4]>) -> Option<Self::Morph>;
}

/// A model on its way to the GPU: its pictures in order, the one under way by rows, then its
/// surfaces, then its morphs.
struct Coming<U: Upload> {
    scene: Weak<Scene>,
    textures: Vec<U::Picture>,
    part: Option<U::Part>,
    meshes: Vec<Vec<U::Surface>>,
    morphs: HashMap<(usize, usize), U::Morph>,
    /// How many of the scene's morphs went over (`morphs` has those the GPU took).
    morphs_done: usize,
}

impl<U: Upload> Coming<U> {
    fn new(scene: &Rc<Scene>) -> Self {
        Self { scene: Rc::downgrade(scene), textures: Vec::new(), part: None, meshes: Vec::new(), morphs: HashMap::new(), morphs_done: 0 }
    }

    /// Uploads the next piece; true = there was none left.
    fn piece(&mut self, scene: &Scene, gpu: &mut U) -> bool {
        if let Some(image) = scene.images.get(self.textures.len()) {
            self.textures.extend(gpu.picture(image, &mut self.part));
            return false;
        }
        loop {
            // The mesh under way is the last one started.
            if let Some(done) = self.meshes.len().checked_sub(1)
                && let Some(p) = scene.meshes[done].get(self.meshes[done].len())
            {
                self.meshes[done].push(gpu.surface(p));
                return false;
            }
            if self.meshes.len() == scene.meshes.len() {
                break;
            }
            self.meshes.push(Vec::new());
        }
        let Some((&key, deltas)) = scene.morphs.surfaces.iter().nth(self.morphs_done) else { return true };
        self.morphs_done += 1;
        self.morphs.extend(gpu.morph(deltas).map(|m| (key, m)));
        false
    }
}

/// The model of `scene` under way in `coming`, or a new one.
fn coming<U: Upload>(all: &mut HashMap<usize, Coming<U>>, scene: &Rc<Scene>) -> Coming<U> {
    all.remove(&(Rc::as_ptr(scene) as usize)).filter(|c| c.scene.upgrade().is_some_and(|s| Rc::ptr_eq(&s, scene))).unwrap_or_else(|| Coming::new(scene))
}

/// A piece went over.
fn upload_done() {
    if let Some((start, _)) = UPLOADS.get() {
        UPLOADS.set(Some((start, std::time::Instant::now())));
    }
}

/// The objects in the picture the last `draw` gave, in order; `shown` comes back empty for the next.
pub(super) fn take_shown(shown: &mut Vec<u32>) {
    SHOWN.with_borrow_mut(|s| std::mem::swap(s, shown));
}

/// The last `draw` gave no image because the control's last picture stays (`keeps`).
pub(super) fn kept() -> bool {
    KEPT.get()
}

/// `draw`, where an object on screen whose new look is still being built is drawn in the one it had, and
/// everything goes on moving. `looks`: the look of an item's key. True = some object waits in its old look.
pub(super) fn draw_looks<'a>(target: &mut Option<Target>, gpu: &mut Gpu, items: &mut [Item<'a>], looks: impl Fn(u32) -> Option<&'a super::scene::Looks>, style: &Style, view_proj: Mat4, size: ISize) -> (Option<Image>, bool) {
    let mut image = draw(target, gpu, items, style, view_proj, size);
    let mut late = Vec::new();
    if image.is_none() && kept() {
        late = LATE.take();
        let old = !late.is_empty() && late.iter().all(|&key| looks(key).is_some_and(|l| l.before().is_some()));
        if old {
            for item in items.iter_mut().filter(|i| late.contains(&i.key)) {
                item.materials = looks(item.key).and_then(|l| l.before()).expect("asked above");
            }
            // Nothing was drawn yet: the look on screen has its programs, or the picture stays after all.
            image = draw(target, gpu, items, style, view_proj, size);
        }
    }
    if image.is_some() {
        SHOWN.with_borrow(|shown| shown.iter().filter(|key| !late.contains(key)).filter_map(|&key| looks(key)).for_each(|l| l.drawn()));
    }
    (image, !late.is_empty())
}

/// An object on screen whose look changed to programs still being built (`waiting`): the control's
/// last picture stays as it is until they are. An object not shown yet is left out instead.
/// `all`: what the whole frame needs (its post passes, its floor) is still being built.
fn keeps(shown: &[u32], pick: bool, all: bool, items: &[Item], waiting: &[bool]) -> bool {
    let keep = LATE.with_borrow_mut(|late| {
        late.clear();
        late.extend(items.iter().zip(waiting).filter(|(i, wait)| **wait && i.key != crate::PARTICLES && shown.binary_search(&i.key).is_ok()).map(|(i, _)| i.key));
        let keep = all || !late.is_empty();
        if all {
            late.clear();
        }
        keep
    });
    KEPT.set(keep);
    if keep {
        if pick {
            PICKS.with_borrow_mut(|r| r.taken = Some(false));
        }
        return true;
    }
    SHOWN.with_borrow_mut(|s| {
        s.clear();
        s.extend(items.iter().zip(waiting).filter(|(_, wait)| !**wait).map(|(i, _)| i.key));
        s.sort_unstable();
    });
    false
}

/// The last `draw` left objects out: their programs are still being built on the GL worker.
pub(super) fn waiting() -> bool {
    #[cfg(target_os = "android")]
    if vulkan::active() {
        return vulkan::waiting();
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    return gl::WAITING.get();
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return metal::waiting();
}

/// The sample count a device with the counts `has` (1, 2, 4) takes for `asked` (0 = none):
/// itself, else the other multisampled one it has, else 1. `down` (the HDR cap lowered it):
/// never more than asked (Mali has 1 and 4: 2 gives 1).
#[cfg(any(target_os = "android", test))]
pub(super) fn sample_choice(has: impl Fn(u32) -> bool, asked: u32, down: bool) -> u32 {
    let (asked, other) = match asked {
        0 | 1 => return 1,
        2 => (2, if down { 1 } else { 4 }),
        _ => (4, 2),
    };
    [asked, other].into_iter().find(|&n| has(n)).unwrap_or(1)
}

/// Samples for smooth edges at `asked` (0, 2, 4), at most what the device has; 0 = none.
pub(super) fn msaa_level(asked: u32, max: i32) -> i32 {
    if asked < 2 || max < 2 { 0 } else { (asked as i32).min(max) }
}

/// One normal per position, the average of the normals there: an outline pushed along them
/// stays closed at hard edges (a coin's rim, a box's corner).
pub(super) fn outline_normals(p: &super::scene::Primitive) -> Vec<[f32; 3]> {
    if !p.outline_normals.is_empty() {
        return p.outline_normals.clone();
    }
    let key = |v: &[f32; 3]| v.map(|c| (c * 10_000.0).round() as i32);
    let mut sums: std::collections::HashMap<[i32; 3], glam::Vec3> = std::collections::HashMap::new();
    for (v, n) in p.positions.iter().zip(&p.normals) {
        *sums.entry(key(v)).or_insert(glam::Vec3::ZERO) += glam::Vec3::from(*n);
    }
    p.positions.iter().map(|v| sums[&key(v)].normalize_or_zero().to_array()).collect()
}

/// The six planes of a view-projection's frustum, each scaled so its normal has length 1 (a point
/// inside is on the positive side of all of them).
pub(super) fn frustum(vp: Mat4) -> [glam::Vec4; 6] {
    let (x, y, z, w) = (vp.row(0), vp.row(1), vp.row(2), vp.row(3));
    [w + x, w - x, w + y, w - y, w + z, w - z].map(|p| p / p.truncate().length().max(1e-12))
}

/// The level of detail a surface draws in a pass (0 = in full, see `lod::choose`), measured with
/// the frame's camera (`camera`: its view-projection and size in pixels); `bias` > 0: a shadow
/// map's pass, see `lod::choose_shadow`. `on` = the control's `lod` and no `nolod` flag.
pub(super) fn lod_level(on: bool, item: &Item, node: usize, mesh: usize, prim: usize, camera: (Mat4, ISize), bias: f32) -> u8 {
    let levels = item.scene.lods.of(mesh, prim);
    // A shape-changing (morph) surface draws whole: its texture is read by the vertex index.
    if !on || levels.is_empty() || item.scene.nodes[node].skin.is_some() || item.morphs.contains_key(&node) {
        return 0;
    }
    let (vp, size) = camera;
    let pose = item.pose[node];
    let scale = pose.x_axis.truncate().length().max(pose.y_axis.truncate().length()).max(pose.z_axis.truncate().length());
    if bias > 0.0 {
        return crate::lod::choose_shadow(levels, scale, bias);
    }
    let at = vp * pose.transform_point3(item.scene.sphere(mesh, prim).0).extend(1.0);
    let per_unit = 0.5 * (size.width as f32 * vp.row(0).truncate().length()).max(size.height as f32 * vp.row(1).truncate().length()) / at.w.abs().max(1e-6);
    // ponytail: levels held by (scene, object key, node, primitive), never pruned: a few bytes per surface ever drawn.
    let key = (Rc::as_ptr(item.scene) as usize, item.key, node, prim);
    LOD_HELD.with_borrow_mut(|held| {
        let level = crate::lod::choose(levels, per_unit * scale, held.get(&key).copied().unwrap_or(0));
        held.insert(key, level);
        level
    })
}

thread_local! {
    /// The level of detail each surface drew last (`lod::choose` keeps it near a boundary).
    static LOD_HELD: std::cell::RefCell<std::collections::HashMap<(usize, u32, usize, usize), u8>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Whether primitive `prim` of mesh `mesh` on `item`'s node `node` may show inside `planes` (its
/// sphere at rest against the frustum). A skinned mesh is placed by its joints: its sphere around
/// where its joints take it (`skinned_sphere`).
/// A shadow map's pass places objects in the lights' space (`Item::field`, as the vertex shader
/// does): its planes are tested there.
/// Says once per skin that it has more joints than this renderer holds: the joints past `cap` stay at rest.
// ponytail: keyed by the skin's address, a later model at a freed one's address is not told again.
fn over_joints(scene: &crate::scene::Scene, skin: &crate::scene::Skin, cap: usize) -> bool {
    if skin.joints.len() <= cap {
        return false;
    }
    thread_local!(static TOLD: std::cell::RefCell<std::collections::HashSet<usize>> = Default::default());
    let first = TOLD.with_borrow_mut(|told| told.insert(skin as *const _ as usize));
    if first {
        fail!("add3d: {} has a skin of {} joints, this GPU moves {}: the joints past them stay at rest", scene.name, skin.joints.len(), cap);
    }
    first
}

#[cfg(test)]
mod over_joints_tests {
    #[test]
    fn a_skin_over_the_cap_is_told_once() {
        let mut scene = crate::scene::Scene::assemble(Vec::new(), Vec::new(), Vec::new());
        scene.skins.push(crate::scene::Skin { joints: vec![0; 300], inverse_bind: Vec::new() });
        scene.skins.push(crate::scene::Skin { joints: vec![0; 88], inverse_bind: Vec::new() });
        assert!(super::over_joints(&scene, &scene.skins[0], 256));
        assert!(!super::over_joints(&scene, &scene.skins[0], 256), "told once");
        assert!(!super::over_joints(&scene, &scene.skins[1], 256), "under the cap: nothing to tell");
    }
}

/// Whether a frame of `items` may draw a seen-through surface (glTF transmission): its main view's
/// blended pass then starts with a copy of the frame drawn so far.
fn has_glass(items: &[Item]) -> bool {
    items.iter().any(|item| {
        item.materials.iter().any(|m| m.transmission.is_some_and(|t| t[0] > 0.0)) || item.scene.materials.iter().any(|m| m.maps.transmission[0] > 0.0)
    })
}

fn may_show(planes: &[glam::Vec4; 6], item: &Item, node: usize, mesh: usize, prim: usize, shadow: bool) -> bool {
    if item.morphs.contains_key(&node) {return true;}
    let ((center, radius), pose) = if item.scene.nodes[node].skin.is_some() {
        // Placed by its joints, in the world: the shadow pass's field space around it.
        let Some(sphere) = skinned_sphere(item, node) else { return true };
        (sphere, if shadow { item.field } else { Mat4::IDENTITY })
    } else {
        (item.scene.sphere(mesh, prim), if shadow { item.field * item.pose[node] } else { item.pose[node] })
    };
    let at = pose.transform_point3(center);
    let r = radius * pose.x_axis.truncate().length().max(pose.y_axis.truncate().length()).max(pose.z_axis.truncate().length());
    planes.iter().all(|p| p.truncate().dot(at) + p.w >= -r)
}

/// The world sphere around skinned node `node`'s mesh in `item`'s pose; None = unknown (keep it).
/// A skinned vertex is a weighted mean of its joints' moves of it, so it lies in the box around the
/// mesh's sphere at rest moved by each joint of the skin.
// ponytail: every joint of the skin for every primitive of the mesh; per-primitive joint sets if bounds prove too loose.
fn skinned_sphere(item: &Item, node: usize) -> Option<(glam::Vec3, f32)> {
    use glam::Vec3;
    let all = item.skinned.get_or_init(|| {
        let scene = item.scene;
        scene
            .nodes
            .iter()
            .map(|n| {
                let (mesh, skin) = (n.mesh?, scene.skins.get(n.skin?)?);
                // Past every renderer's joints some stay at rest: where, no sphere says.
                if skin.joints.is_empty() || skin.joints.len() > 256 {
                    return None;
                }
                let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for prim in 0..scene.meshes.get(mesh)?.len() {
                    let (c, r) = scene.sphere(mesh, prim);
                    lo = lo.min(c - r);
                    hi = hi.max(c + r);
                }
                let (c, r) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
                let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for (joint, ibm) in skin.joints.iter().zip(&skin.inverse_bind) {
                    let m = *item.pose.get(*joint)? * *ibm;
                    let at = m.transform_point3(c);
                    let r = r * m.x_axis.truncate().length().max(m.y_axis.truncate().length()).max(m.z_axis.truncate().length());
                    lo = lo.min(at - r);
                    hi = hi.max(at + r);
                }
                (lo.x <= hi.x).then(|| ((lo + hi) * 0.5, (hi - lo).length() * 0.5))
            })
            .collect()
    });
    all.get(node).copied().flatten()
}

/// Where the camera is (w 1), or the way it looks for a camera without a place (w 0).
fn eye(view_proj: Mat4) -> glam::Vec4 {
    let toward = view_proj.inverse() * glam::Vec4::new(0.0, 0.0, 1.0, 0.0);
    if toward.w.abs() > 1e-6 { (toward.truncate() / toward.w).extend(1.0) } else { (-toward.truncate()).normalize_or_zero().extend(0.0) }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
use gl::{draw as backend_draw, start_program as backend_start};
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
pub(super) use gl::Target;

#[cfg(target_os = "android")]
use android::{draw as backend_draw, start_program as backend_start};
#[cfg(target_os = "android")]
pub(super) use android::Target;

/// When the first 3D control of the process asked for its programs (`start_program`).
static FIRST_CONTROL: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Builds the programs ahead (`backend_start`), the first time noting when (for `firstlog`).
pub(super) fn start_program() {
    FIRST_CONTROL.get_or_init(std::time::Instant::now);
    backend_start();
}

/// Draws one 3D control. With the `firstlog` flag, says once how long after the first 3D control
/// the first image came (a cold start: programs built, pipelines made, textures read).
pub(super) fn draw(target: &mut Option<Target>, gpu: &mut Gpu, items: &[Item], style: &Style, view_proj: Mat4, size: ISize) -> Option<Image> {
    KEPT.set(false);
    LEVELS_WAIT.set(false);
    let image = backend_draw(target, gpu, items, style, view_proj, size);
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if image.is_some() && debug_flag("firstlog") && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let ms = FIRST_CONTROL.get().map_or(0.0, |t| t.elapsed().as_secs_f32() * 1000.0);
        measure!("SkiaModel3D: first 3D image {ms:.0} ms after the first 3D control");
    }
    image
}

/// A surface's streams as the GPU reads them (positions, normals, texture points, joints, weights,
/// outline normals, tangents), and glTF COLOR_0 and the maps' own texture points where it has any.
/// Missing ones get GL's defaults: no normal, texture point 0, no joints, all weight on the first, no
/// tangent (the normal map's frame then comes from the screen), white.
#[cfg(any(target_os = "android", target_os = "macos", target_os = "ios"))]
fn streams(p: &super::scene::Primitive) -> ([Vec<u8>; 7], Option<[Vec<u8>; 3]>) {
    fn all<T: Copy>(v: &[T], n: usize, default: T) -> Vec<u8> {
        let fill;
        let v = if v.is_empty() {
            fill = vec![default; n];
            &fill
        } else {
            v
        };
        // SAFETY: plain f32 arrays.
        unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }.to_vec()
    }
    let n = p.positions.len();
    let own = [
        all(&p.positions, n, [0f32; 3]),
        all(&p.normals, n, [0f32; 3]),
        all(&p.uvs, n, [0f32; 2]),
        all(&p.joints, n, [0f32; 4]),
        all(&p.weights, n, [1f32, 0.0, 0.0, 0.0]),
        all(&outline_normals(p), n, [0f32; 3]),
        all(&p.tangents, n, [0f32; 4]),
    ];
    let extra = !p.colors.is_empty() || !p.map_uvs[0].is_empty();
    (own, extra.then(|| [all(&p.colors, n, [1f32; 4]), all(&p.map_uvs[0], n, [0f32; 4]), all(&p.map_uvs[1], n, [0f32; 4])]))
}

/// Where a level of detail lies in the one buffer its surface's levels share: its streams (`streams`,
/// with `extra` after them), its first index and how many it has.
#[cfg(any(target_os = "android", target_os = "macos", target_os = "ios"))]
#[derive(Default)]
struct LevelAt {
    streams: [usize; 10],
    first: usize,
    count: usize,
}

/// The levels of detail of `p` in one buffer, and where each lies in it.
#[cfg(any(target_os = "android", target_os = "macos", target_os = "ios"))]
fn level_bytes(p: &super::scene::Primitive, levels: &[crate::lod::Level]) -> (Vec<u8>, Vec<LevelAt>) {
    let mut all: Vec<u8> = Vec::new();
    let at = levels.iter().map(|l| {
        let surface = l.surface(p);
        let (own, extra) = streams(&surface);
        let mut at = LevelAt { count: surface.indices.len(), ..Default::default() };
        for (to, data) in at.streams.iter_mut().zip(own.iter().chain(extra.iter().flatten())) {
            *to = all.len();
            all.extend_from_slice(data);
            all.resize(all.len().next_multiple_of(16), 0);
        }
        at.first = all.len() / 4;
        all.extend(surface.indices.iter().flat_map(|i| i.to_ne_bytes()));
        all.resize(all.len().next_multiple_of(16), 0);
        at
    });
    let at = at.collect();
    (all, at)
}

#[cfg(target_os = "android")]
pub(crate) mod vulkan;

#[cfg(target_os = "android")]
pub(crate) fn uses_vulkan(gpu: &Gpu) -> bool {
    gpu.backend() == Some(drawnui::GpuApi::Vulkan)
}

/// GPU times per pass, logged every 120 frames: on with the environment variable
/// `DRAWNUI_GPU_TIMES` (Android: `adb shell setprop debug.drawnui.gputimes 1` before the start).
#[allow(dead_code)]
/// What the surfaces write into the scene's second target (`u_velocity`): 1 the velocity (motion
/// blur), `DEPTH_OUT` the depth (ambient occlusion), 3 both, 0 nothing. The depth is 1 - z (0 =
/// nothing drawn) as two half floats, the value cut to 8 bits and the rest relative to it: about 19
/// bits, kept whole when a multisampled edge averages two neighbours.
pub(super) const DEPTH_OUT: i32 = 2;

pub(super) fn second_out(motion: bool, ao: bool) -> i32 {
    motion as i32 | (ao as i32) << 1
}

/// The second target's format: two half floats for the velocity or the depth, four for both.
/// The light shafts' frames: a quarter of the control's size each way (soft light, the cost of a
/// sixteenth of its pixels).
pub(super) fn shafts_size(size: ISize) -> ISize {
    ISize::new((size.width / 4).max(1), (size.height / 4).max(1))
}

pub(super) fn second_format<F: Default>(motion: bool, ao: bool, two: F, four: F) -> F {
    if motion && ao {
        four
    } else if motion || ao {
        two
    } else {
        F::default()
    }
}

/// Light shafts as a frame draws them: the sun on screen (uv, 0 at the bottom left as GL draws;
/// Metal flips y), its light (linear, times the strength and how near the screen it is; `None`
/// this frame while no sun is seen), the shafts' length and the sun's radius as a part of the height.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shafts {
    pub(super) seen: bool,
    pub(super) sun: [f32; 2],
    pub(super) color: [f32; 3],
    pub(super) length: f32,
    pub(super) disc: f32,
}

/// The light shafts of a frame: the first directional light of `lights` (the lights' space,
/// `to_world` turns its direction into what `view_proj` takes) is the sun, seen on screen where its
/// rays come from. Not `seen` while it is behind the camera or far off screen, or without a sun:
/// the targets stay, the pass is left out.
pub(super) fn shafts_of(s: super::LightShafts, lights: &[drawnui::lights::Light], to_world: Mat4, view_proj: Mat4) -> Shafts {
    let none = Shafts { seen: false, sun: [0.0; 2], color: [0.0; 3], length: 0.0, disc: 1.0 };
    sun_shafts(s, lights, to_world, view_proj).unwrap_or(none)
}

fn sun_shafts(s: super::LightShafts, lights: &[drawnui::lights::Light], to_world: Mat4, view_proj: Mat4) -> Option<Shafts> {
    use drawnui::lights::Light;
    let (direction, color, intensity) = lights.iter().find_map(|l| match *l {
        Light::Directional { direction, color, intensity } => Some((direction, color, intensity)),
        _ => None,
    })?;
    // The rays shine toward `direction`: the sun is the other way, at the end of the view.
    let toward = -to_world.transform_vector3(glam::Vec3::from(direction)).normalize_or_zero();
    let clip = view_proj * toward.extend(0.0);
    if clip.w <= 1e-4 || s.strength <= 0.0 {
        return None;
    }
    let ndc = glam::Vec2::new(clip.x, clip.y) / clip.w;
    // Full while the sun is within half a screen of the edge, none from two screens out.
    let off = (ndc.abs().max_element() - 1.5).max(0.0);
    let near = 1.0 - (off / 2.5).min(1.0);
    if near <= 0.0 {
        return None;
    }
    let f = |v: u8| (v as f32 / 255.0).powf(2.2) * intensity.max(0.0) * s.strength * near;
    Some(Shafts { seen: true, sun: [ndc.x * 0.5 + 0.5, ndc.y * 0.5 + 0.5], color: [f(color.r()), f(color.g()), f(color.b())], length: s.length.clamp(0.0, 1.0), disc: s.sun_size.max(1e-3) })
}

/// A mirror floor as a frame draws it: the reflection across the floor in the world (`matrix`),
/// the floor's plane in the world (a point's height above it = `plane.xyz . p + plane.w`) and the
/// fade (`strength`, 1 / the height where the reflection is gone, world units).
#[derive(Clone, Copy, Debug)]
pub(super) struct Mirror {
    pub(super) matrix: Mat4,
    pub(super) plane: [f32; 4],
    pub(super) fade: [f32; 2],
}

/// The mirror floor under objects within `bounds` (ground space, z up): the bottom of their box,
/// `ground_to_world` taking ground space to the world the camera sees. The objects show flipped
/// along their own up (a layer's objects lean toward the viewer: their up is not the floor's
/// normal), the floor's plane is the ground's, and the fade is a part of the objects' height.
pub(super) fn mirror_of(m: super::MirrorFloor, (lo, hi): (glam::Vec3, glam::Vec3), ground_to_world: Mat4) -> Mirror {
    use glam::Vec3;
    let reflect = Mat4::from_translation(Vec3::new(0.0, 0.0, 2.0 * lo.z)) * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
    let c = (lo + hi) * 0.5;
    let foot = ground_to_world.transform_point3(Vec3::new(c.x, c.y, lo.z));
    let up = ground_to_world.transform_point3(Vec3::new(c.x, c.y, hi.z)) - foot;
    let n = ground_to_world.x_axis.truncate().cross(ground_to_world.y_axis.truncate()).normalize_or(up.normalize_or(Vec3::Z));
    let n = if n.dot(up) < 0.0 { -n } else { n };
    Mirror {
        matrix: ground_to_world * reflect * ground_to_world.inverse(),
        plane: [n.x, n.y, n.z, -n.dot(foot)],
        fade: [m.strength.clamp(0.0, 1.0), 1.0 / (m.fade.max(0.01) * up.dot(n).max(1e-4))],
    }
}

impl Mirror {
    /// The mirror pass's camera when the camera is above the floor (below it the floor hides the
    /// reflection), and nothing to draw at strength 0.
    pub(super) fn view_proj(&self, view_proj: Mat4) -> Option<Mat4> {
        let e = eye(view_proj);
        let above = self.plane[0] * e.x + self.plane[1] * e.y + self.plane[2] * e.z + self.plane[3] * e.w > 0.0;
        (above && self.fade[0] > 0.0).then(|| view_proj * self.matrix)
    }
}

pub(super) fn gpu_times_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        #[cfg(target_os = "android")]
        {
            unsafe extern "C" {
                fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
            }
            let mut value = [0u8; 92];
            // SAFETY: the value buffer is PROP_VALUE_MAX (92) bytes.
            unsafe { __system_property_get(c"debug.drawnui.gputimes".as_ptr(), value.as_mut_ptr().cast()) > 0 && value[0] == b'1' }
        }
        #[cfg(not(target_os = "android"))]
        std::env::var_os("DRAWNUI_GPU_TIMES").is_some()
    })
}

/// A measuring switch named in `DRAWNUI_3D_DEBUG` (Android: `adb shell setprop debug.drawnui.3d
/// nochain,msaa1` before the start): `nochain` = bloom without its chain, `msaa1` = no
/// multisampling, `msaa4` = 4x even in HDR (Vulkan), `noaa` = no FXAA in the last pass, `noshadow` =
/// no shadows, `taps4` = 4 shadow taps instead of 16 (the Android default; `taps16` = all 16 there), `map1024` = shadow maps at most 1024 px, `mediump` = surface fragments at GL ES mediump (Vulkan: RelaxedPrecision), `notiles` / `nogather` = motion blur without that pass (Vulkan), `smaaluma` = SMAA without depth predication. Only to find what a pass costs by leaving it out.
#[allow(dead_code)]
pub(super) fn debug_flag(name: &str) -> bool {
    static FLAGS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FLAGS
        .get_or_init(|| {
            #[cfg(target_os = "android")]
            {
                unsafe extern "C" {
                    fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
                }
                let mut value = [0u8; 92];
                // SAFETY: the value buffer is PROP_VALUE_MAX (92) bytes.
                let n = unsafe { __system_property_get(c"debug.drawnui.3d".as_ptr(), value.as_mut_ptr().cast()) };
                String::from_utf8_lossy(&value[..n.max(0) as usize]).into_owned()
            }
            #[cfg(not(target_os = "android"))]
            std::env::var("DRAWNUI_3D_DEBUG").unwrap_or_default()
        })
        .split(',')
        .any(|f| f.trim() == name)
}

/// The passes' GPU times summed until they are logged: per name, total ns and count; frames.
#[allow(dead_code)]
#[derive(Default)]
pub(super) struct GpuTimes {
    sums: Vec<(&'static str, f64, u32)>,
    frames: u32,
}

impl GpuTimes {
    /// Timestamps (ticks): one before the first pass and one after each.
    #[allow(dead_code)]
    pub(super) fn add_stamps(&mut self, names: &[&'static str], stamps: &[u64], period_ns: f32, valid_bits: u32) {
        let mask = if valid_bits >= 64 { u64::MAX } else { (1u64 << valid_bits) - 1 };
        let ns: Vec<f64> = (0..names.len()).map(|k| ((stamps[k + 1] & mask).wrapping_sub(stamps[k] & mask) & mask) as f64 * period_ns as f64).collect();
        self.add(names, &ns);
    }

    /// Each pass's own time, ns.
    pub(super) fn add(&mut self, names: &[&'static str], times_ns: &[f64]) {
        for (name, &ns) in names.iter().zip(times_ns) {
            match self.sums.iter_mut().find(|s| s.0 == *name) {
                Some(s) => (s.1, s.2) = (s.1 + ns, s.2 + 1),
                None => self.sums.push((name, ns, 1)),
            }
        }
        self.frames += 1;
        if self.frames == 120 {
            // Per draw: a pass drawn several times (the chain's levels) sums.
            let total: f64 = self.sums.iter().map(|s| s.1).sum::<f64>() / 120.0 / 1e6;
            let parts: Vec<String> = self.sums.iter().map(|s| format!("{} {:.2}", s.0, s.1 / 120.0 / 1e6)).collect();
            measure!("SkiaModel3D gpu ms per draw: {} | total {total:.2}", parts.join(" | "));
            *self = Self::default();
        }
    }
}

/// How the post passes cut the frame up, shared by every backend.
///
/// Levels of the bloom chain at most (from a quarter of the size), and how much each adds
/// (three.js UnrealBloomPass): with `radius` 0 the large levels count most (a tight glow), with 1
/// the small ones (a wide haze).
pub(super) const BLOOM_LEVELS: usize = 4;
pub(super) const BLOOM_FACTORS: [f32; BLOOM_LEVELS] = [1.0, 0.8, 0.6, 0.4];
/// Tile side, pixels: the longest smear motion blur draws.
pub(super) const BLUR_TILE: i32 = 32;
/// The first step of the tiles' moves: blocks of this side.
pub(super) const BLUR_BLOCK: i32 = 8;

/// The size of `size` cut in blocks of `side`.
pub(super) fn blocks(size: ISize, side: i32) -> ISize {
    ISize::new((size.width + side - 1) / side, (size.height + side - 1) / side)
}

#[cfg(any(target_os = "android", target_os = "macos", target_os = "ios", test))]
#[allow(dead_code)]
mod vk_glsl;

/// Whether a program compiles for Vulkan and for Metal.
#[cfg(test)]
pub(crate) fn translates(vs: &str, fs: &str) -> Result<(), String> {
    vk_glsl::translate(vs, fs).map_err(|e| format!("Vulkan: {e}"))?;
    vk_glsl::translate_msl(vs, fs).map(|_| ()).map_err(|e| format!("Metal: {e}"))
}

// The .NET model viewer translates with the library World3D is in: one translator in the app.
#[cfg(all(feature = "net-world", target_os = "android"))]
mod glsl_c;

/// Whether a world program translates for Vulkan as the device would build it (tests).
#[cfg(test)]
pub(crate) fn vulkan_translates(vs: &str, fs: &str) -> Result<(), String> {
    vk_glsl::translate_with_pack(
        &crate::world::gpu::world_fragment(vs),
        &crate::world::gpu::fragment_variant(fs, false),
        &[],
    )
    .map(|_| ())
}

/// Android draws with whichever API the host made its context with: Vulkan, or GL ES.
#[cfg(target_os = "android")]
mod android {
    use super::*;

    pub(in super::super) enum Target {
        Gl(super::gl::Target),
        Vulkan(super::vulkan::Target),
    }

    pub(in super::super) fn draw(target: &mut Option<Target>, gpu: &mut Gpu, items: &[Item], style: &Style, view_proj: Mat4, size: ISize) -> Option<Image> {
        if uses_vulkan(gpu) {
            let mut own = match target.take() {
                Some(Target::Vulkan(t)) => Some(t),
                _ => None,
            };
            let image = super::vulkan::draw(&mut own, gpu, items, style, view_proj, size);
            *target = own.map(Target::Vulkan);
            image
        } else {
            let mut own = match target.take() {
                Some(Target::Gl(t)) => Some(t),
                _ => None,
            };
            let image = super::gl::draw(&mut own, gpu, items, style, view_proj, size);
            *target = own.map(Target::Gl);
            image
        }
    }

    pub(in super::super) fn start_program() {
        super::gl::start_program();
        super::vulkan::start_program();
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
use metal::{draw as backend_draw, start_program as backend_start};
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) use metal::Target;

/// The bit of `Slots`' shadow count that asks for the mirror floor pass's program (GL). The other
/// programs leave the mirror's code out: its `discard`, even never reached, turns off the early
/// depth test on many GPUs, and every hidden pixel of a crowd is then shaded in full.
pub(super) const MIRROR_VARIANT: u8 = 0x80;
/// The bit in `Slots`' shadow count of a GL program built without the per-copy inputs
/// (`DUI_INSTANCING`), for surfaces drawn one at a time: ANGLE (D3D11) fetches every declared
/// input for each vertex, even a disabled one, so a draw of one object paid for them per vertex.
pub(super) const NOINST_VARIANT: u8 = 0x40;
/// The bit in `Slots`' shadow count of a GL program that draws into a shadow map and declares no
/// color: ANGLE (D3D11) builds a fragment shader for its first color target when it links, on its
/// own threads; drawn into a frame without color it is built again inside that draw (seconds).
pub(super) const DEPTH_VARIANT: u8 = 0x08;
/// The bit in `Slots`' shadow count of a GL program that writes the second image alone: how far the
/// surfaces moved, and their depth. For the same reason: ANGLE builds a fragment shader again inside
/// the first draw into two color targets, so with motion blur the surfaces write their color there,
/// and this image is drawn by itself.
pub(super) const MOVES_VARIANT: u8 = 0x04;

// The post pass text every backend builds the app's post shaders from (GL, Vulkan, Metal).
/// SkSL's names in GLSL, for the slots: their text compiles as written. Each slot's own names
/// are renamed around it (`shaders::slot_code`); add3d's own start with `u_`, `v_`, `a_`, `o_` or
/// `dui_`. `half` is full float: SkSL only promises "at least mediump".
const SKSL_PRELUDE: &str = "
#define half float
#define half2 vec2
#define half3 vec3
#define half4 vec4
#define float2 vec2
#define float3 vec3
#define float4 vec4
#define int2 ivec2
#define int3 ivec3
#define int4 ivec4
#define bool2 bvec2
#define bool3 bvec3
#define bool4 bvec4
#define float2x2 mat2
#define float3x3 mat3
#define float4x4 mat4
#define half2x2 mat2
#define half3x3 mat3
#define half4x4 mat4
float saturate(float x) { return clamp(x, 0.0, 1.0); }
vec2 saturate(vec2 x) { return clamp(x, 0.0, 1.0); }
vec3 saturate(vec3 x) { return clamp(x, 0.0, 1.0); }
vec4 saturate(vec4 x) { return clamp(x, 0.0, 1.0); }
uniform vec2 u_shader_size;
// The 3D inputs a slot reads by declaring them as uniforms (`uniform float3 iPosition;`): in 2D they
// stay uniforms the app sets, on a 3D surface they are the point's own (see main).
#define DUI_INPUTS
vec3 iPosition;
vec3 iNormal;
vec3 iViewDirection;
// SkSL `child.eval(p)`: p in the image's pixels, y down, clamped to its edge, linear, premultiplied.
vec4 dui_eval(sampler2D s, vec2 p) {
vec2 size = max(vec2(textureSize(s, 0)), vec2(1.0));
vec4 t = texture(s, clamp(p, vec2(0.5), size - 0.5) / size);
return vec4(t.rgb * t.a, t.a);
}
";

pub(crate) const POST_VS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_vs.glsl"));

/// The scene plus its glow, tone mapped and in sRGB, premultiplied as the plain path draws:
/// glow over empty pixels shows as light over what is behind the control. With motion blur
/// (`u_blur`), the half-size blurred scene where the tile's neighbourhood moves.
pub(crate) const POST_LAST_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_last_fs.glsl"));

/// The last pass with the app's post shader `text` (SkSL `half4 post(float2 uv, half4 color)`),
/// built the first time it is drawn; `None` when it does not compile (logged once; the plain last
/// pass draws).
// ponytail: compiled on the frame that first needs it (one hitch per text); hand it to the GL
// worker as slot programs are when apps swap post shaders while animating.
pub(crate) fn post_last_text(text: &str) -> (String, Vec<super::shaders::Decl>) {
    let mut decls = Vec::new();
    let code = super::shaders::library_code(text, &mut decls);
    let fs = format!("{SKSL_PRELUDE}{}{code}", super::shaders::glsl_declarations(&decls));
    (POST_LAST_FS.replacen("//DUI_POST_BEGIN", "#define DUI_POST", 1).replacen("//DUI_POST\n", &fs, 1), decls)
}

/// `post_last_text` for a backend whose post passes run with the first row at the top (Metal): the
/// app's shader still sees `uv.y` = 0 at the bottom of the picture, as on GL, and every `dui_`
/// helper it calls takes that `uv`.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios", test)), allow(dead_code))]
pub(crate) fn post_last_text_y_down(text: &str) -> (String, Vec<super::shaders::Decl>) {
    const NAMES: [&str; 5] = ["dui_scene", "dui_previous", "dui_input", "dui_depth", "dui_world"];
    let mut wrap = String::from("vec2 dui_flip(vec2 uv) { return vec2(uv.x, 1.0 - uv.y); }\n");
    for (name, ty) in NAMES.iter().zip(["vec4", "vec4", "vec4", "float", "vec3"]) {
        wrap.push_str(&format!("{ty} {name}_up(vec2 uv) {{ return {name}(dui_flip(uv)); }}\n#define {name} {name}_up\n"));
    }
    let undef: String = NAMES.iter().map(|n| format!("#undef {n}\n")).collect();
    let mut decls = Vec::new();
    let code = super::shaders::library_code(text, &mut decls);
    let fs = format!("{SKSL_PRELUDE}{}{wrap}{code}\n{undef}", super::shaders::glsl_declarations(&decls));
    let out = POST_LAST_FS.replacen("//DUI_POST_BEGIN", "#define DUI_POST", 1).replacen("//DUI_POST\n", &fs, 1).replace("post(v_uv,", "post(dui_flip(v_uv),");
    (out, decls)
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod gl {
    pub(super) use super::{POST_VS, POST_LAST_FS, post_last_text};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Weak;

    use glam::Vec3;
    use drawnui::skia::{ColorType, gpu::SurfaceOrigin};

    use super::*;
    use super::super::shaders::{self, Slot};
    use drawnui::GlTarget;

    /// Joint matrices a skinned mesh may use: as many as the device's vertex uniforms hold past the
    /// other uniforms (128 vectors kept for them), 64 at least, 256 at most (desktop GL and WebGL2
    /// with 4096 vectors take 256, 1024 vectors give 224). Read once, from the first context.
    fn max_joints() -> usize {
        thread_local!(static MAX: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
        MAX.with(|max| {
            if max.get() == 0 {
                let mut components = 0;
                // SAFETY: a GL query on the current context.
                unsafe { glGetIntegerv(0x8B4A, &mut components) }; // MAX_VERTEX_UNIFORM_COMPONENTS
                max.set((components.max(0) as usize / 4).saturating_sub(128).div_euclid(4).clamp(64, 256));
            }
            max.get()
        })
    }

    /// Floats per object in the instance buffer: its matrix's 3 rows, its color, its field space's
    /// place (`u_field`, and one unused), its matrix the frame before.
    const INSTANCE_FLOATS: usize = 36;
    /// The texture unit of the joint rows, read by the vertex shader (above the shadow maps).
    const JOINT_UNIT: u32 = 16;
    const MORPH_UNIT: u32 = 17;
    /// Texels a row of the joint texture holds (a joint matrix is 4 of them).
    const JOINT_ROW: usize = 1024;
    /// Rows the joint texture may have: the least every GL ES 3 device has.
    const JOINT_ROWS: usize = 2048;

    /// The skinned objects' joint matrices of the frame for instanced draws: where each (item,
    /// skin) starts (in joints), the matrices, and how many floats the texture already holds.
    #[derive(Default)]
    struct JointRows {
        at: HashMap<(usize, usize), usize>,
        data: Vec<f32>,
        sent: usize,
    }


    /// What surfaces drawn in one instanced call share (all but their place and color).
    #[derive(Hash, PartialEq, Eq)]
    struct BatchKey {
        scene: usize,
        mesh: usize,
        prim: usize,
        program: usize,
        cut: u32,
        rough: u32,
        coat: [u32; 2],
        aniso: [u32; 2],
        trans: [u32; 3],
        image: usize,
        /// A slot's `iMaterialImage` is made from the color: there the color is shared too.
        color: [u32; 4],
        skin: Option<usize>,
        lights: usize,
        mouse: [u32; 4],
        /// The field space's turn (its place goes per copy).
        field: [u32; 12],
        /// Its level of detail: the same indices for all.
        lod: u8,
    }

    fn surface_color(material: Option<&crate::scene::Material>, changed: Option<&MaterialOverride>) -> [f32; 4] {
        changed.and_then(|c| c.color).unwrap_or(material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.color))
    }

    /// The surfaces of one opaque pass drawn instanced: per leading surface (item, node, primitive)
    /// its objects' place in the instance buffer (first, count), the others `None` (their leader
    /// draws them). Surfaces alone in their group are not listed. Fills the instance buffer and the
    /// joint rows texture (bound on `JOINT_UNIT`). Same skips as the draw loop; `lights` gives a
    /// surface's many-lights values (0 = none).
    #[allow(clippy::too_many_arguments)]
    unsafe fn batch(
        context: &Context,
        items: &[Item],
        models: &[Rc<Model>],
        waiting: &[bool],
        starts: Option<&Vec<usize>>,
        programs: &[(Option<&SlotProgram>, Option<&SlotProgram>, f32)],
        base: (Option<&SlotProgram>, Option<&SlotProgram>),
        pass_blend: bool,
        pick: i32,
        motion: bool,
        vp: Mat4,
        camera_before: Option<Mat4>,
        rows: &RefCell<JointRows>,
        planes: &[glam::Vec4; 6],
        kept: &[bool],
        lod: (bool, Mat4, ISize),
        bias: f32,
        lights: &mut dyn FnMut(&Item, usize, usize, usize) -> usize,
    ) -> HashMap<(usize, usize, usize), Option<(usize, usize, u8)>> {
        let mut groups: Vec<(u8, Vec<(usize, usize, usize)>)> = Vec::new();
        let mut by_key: HashMap<BatchKey, usize> = HashMap::new();
        for (n, (item, gl)) in items.iter().zip(models).enumerate() {
            if waiting[n] || (pick > 0 && item.key == crate::PARTICLES) || (pick == 3 && !item.casts) {
                continue;
            }
            let first = starts.map_or(0, |s| s[n]);
            let scene = item.scene;
            for (i, node) in scene.nodes.iter().enumerate() {
                let Some(m) = node.mesh.filter(|&m| gl.meshes.get(m).is_some()) else { continue };
                if item.hidden.get(i).copied().unwrap_or(false) {
                    continue;
                }
                for (pi, p) in scene.meshes[m].iter().enumerate() {
                    let material = p.material.and_then(|i| scene.materials.get(i));
                    let changed = p.material.and_then(|i| item.materials.get(i));
                    let (plain, skinned, cut) = p.material.and_then(|m| programs.get(first + m)).copied().unwrap_or((base.0, base.1, 0.0));
                    let program = if node.skin.is_some() && !p.joints.is_empty() { skinned } else { plain };
                    let blend = material.is_some_and(|m| m.blend) || program.is_some_and(|p| p.blend) || changed.is_some_and(|c| c.transmission.is_some_and(|t| t[0] > 0.0));
                    if changed.is_some_and(|c| c.hidden) || blend != pass_blend {
                        continue;
                    }
                    if !kept[n] && !super::may_show(planes, item, i, m, pi, pick == 3) {
                        continue;
                    }
                    // Authored rest geometry lives in static buffers. Only live
                    // offsets need separate uniforms and individual draws.
                    if item.morphs.contains_key(&i) { continue; }
                    let key = BatchKey {
                        scene: Rc::as_ptr(scene) as usize,
                        mesh: m,
                        prim: pi,
                        program: program.map_or(0, |p| p as *const SlotProgram as usize),
                        cut: cut.to_bits(),
                        rough: changed.and_then(|c| c.roughness).map_or(u32::MAX, f32::to_bits),
                        coat: changed.and_then(|c| c.clearcoat).map_or([u32::MAX; 2], |c| c.map(f32::to_bits)),
                        aniso: changed.and_then(|c| c.anisotropy).map_or([u32::MAX; 2], |c| c.map(f32::to_bits)),
                        trans: changed.and_then(|c| c.transmission).map_or([u32::MAX; 3], |c| c.map(f32::to_bits)),
                        image: changed.and_then(|c| c.image.as_ref()).map_or(0, |image| Rc::as_ptr(&image.0) as usize),
                        color: if program.is_some() { surface_color(material, changed).map(f32::to_bits) } else { [0; 4] },
                        skin: node.skin,
                        lights: lights(item, i, m, pi),
                        mouse: item.mouse.map(f32::to_bits),
                        field: std::array::from_fn(|k| item.field.to_cols_array()[k].to_bits()),
                        lod: super::lod_level(lod.0, item, i, m, pi, (lod.1, lod.2), bias),
                    };
                    let level = key.lod;
                    // On ANGLE (Direct3D) an instanced draw of a dense mesh costs more than the same
                    // copies drawn one at a time (Intel Arc, 5000 barrels of 9000 indices: 22 vs 60 fps;
                    // at 1700 indices instanced holds 60): those stay single there.
                    // Vertex colors only exist in the program for one surface at a time.
                    if !p.colors.is_empty() || !p.map_uvs[0].is_empty() || (level_count(scene, m, pi, level) > ANGLE_BATCH_MAX && angle_d3d()) {
                        continue;
                    }
                    let g = *by_key.entry(key).or_insert_with(|| {
                        groups.push((level, Vec::new()));
                        groups.len() - 1
                    });
                    groups[g].1.push((n, i, pi));
                }
            }
        }
        let mut out = HashMap::new();
        let mut data: Vec<f32> = Vec::new();
        let mut rows = rows.borrow_mut();
        let JointRows { at, data: joints, sent } = &mut *rows;
        for (level, group) in groups.iter().filter(|g| g.1.len() >= 2) {
            let start = data.len() / INSTANCE_FLOATS;
            for (k, &(n, i, pi)) in group.iter().enumerate() {
                let item = &items[n];
                let scene = item.scene;
                let node = &scene.nodes[i];
                let Some(p) = node.mesh.and_then(|m| scene.meshes[m].get(pi)) else { continue };
                let skin = node.skin.and_then(|s| scene.skins.get(s).map(|k| (s, k)));
                // As the draw loop: a skinned mesh is placed by its joints, its blur is the camera's.
                let mut model = if skin.is_some() { Mat4::IDENTITY } else { item.pose[i] };
                let earlier = match (motion && pick == 0, skin.is_some()) {
                    (false, _) => Mat4::IDENTITY,
                    (true, true) => camera_before.unwrap_or(vp),
                    (true, false) => item.before.and_then(|b| b.get(i)).map_or(vp * model, |&was| camera_before.unwrap_or(vp) * was),
                };
                if let (Some((s, skin)), false) = (skin, p.joints.is_empty()) {
                    let row = *at.entry((n, s)).or_insert_with(|| {
                        let row = joints.len() / 16;
                        for (joint, ibm) in skin.joints.iter().zip(&skin.inverse_bind) {
                            joints.extend_from_slice(&(item.pose[*joint] * *ibm).to_cols_array());
                        }
                        row
                    });
                    // The first value of an identity matrix carries where its joints start.
                    model.x_axis.x = row as f32;
                }
                out.insert((n, i, pi), (k == 0).then_some((start, group.len(), *level)));
                let material = p.material.and_then(|i| scene.materials.get(i));
                let changed = p.material.and_then(|i| item.materials.get(i));
                for r in 0..3 {
                    data.extend_from_slice(&model.row(r).to_array());
                }
                data.extend_from_slice(&surface_color(material, changed));
                data.extend_from_slice(&item.field.w_axis.to_array());
                data.extend_from_slice(&earlier.to_cols_array());
            }
        }
        // ponytail: more joints than one texture of JOINT_ROWS rows holds draws one at a time.
        if out.is_empty() || joints.len() / 4 > JOINT_ROW * JOINT_ROWS {
            return HashMap::new();
        }
        // SAFETY: GL calls on the current context, with valid pointers and sizes.
        unsafe {
            let (mut buffer, mut texture, mut height) = context.instancing.get();
            if buffer == 0 {
                glGenBuffers(1, &mut buffer);
            }
            glBindBuffer(ARRAY_BUFFER, buffer);
            glBufferData(ARRAY_BUFFER, (data.len() * 4) as isize, data.as_ptr().cast(), 0x88E0); // STREAM_DRAW
            glBindBuffer(ARRAY_BUFFER, 0);
            if *sent < joints.len() {
                let need = (joints.len() / 4).div_ceil(JOINT_ROW);
                let mut up = joints.clone();
                up.resize(need * JOINT_ROW * 4, 0.0);
                if texture == 0 {
                    glGenTextures(1, &mut texture);
                }
                glActiveTexture(TEXTURE0 + JOINT_UNIT);
                glBindTexture(TEXTURE_2D, texture);
                if need as i32 > height {
                    height = (need.next_power_of_two().min(JOINT_ROWS)) as i32;
                    glTexImage2D(TEXTURE_2D, 0, 0x8814, JOINT_ROW as i32, height, 0, RGBA, FLOAT, std::ptr::null()); // RGBA32F
                    glTexParameteri(TEXTURE_2D, 0x2801, NEAREST as i32);
                    glTexParameteri(TEXTURE_2D, 0x2800, NEAREST as i32);
                }
                glTexSubImage2D(TEXTURE_2D, 0, 0, 0, JOINT_ROW as i32, need as i32, RGBA, FLOAT, up.as_ptr().cast());
                *sent = joints.len();
            }
            if texture != 0 {
                glActiveTexture(TEXTURE0 + JOINT_UNIT);
                unbind_sampler(JOINT_UNIT);
                glBindTexture(TEXTURE_2D, texture);
            }
            glActiveTexture(TEXTURE0);
            context.instancing.set((buffer, texture, height));
        }
        out
    }

    /// A control's frame: the texture it draws into, with its depth buffer.
    pub(in super::super) struct Target {
        /// A pick read back without waiting: its request, fence and surfaces (`Picking`), and the
        /// buffer its pixels go to.
        pending: Option<Picking>,
        pick_buffer: u32,
        epoch: u32,
        frame: u32,
        color: u32,
        depth: u32,
        size: ISize,
        /// With `antialias`: the multisampled frame drawn into, its color and depth buffers, its
        /// samples and size; resolved into `color` after each draw.
        msaa: Option<Msaa>,
        /// With shadows: per casting light, a frame and its depth texture, and their side.
        shadow_maps: Vec<(u32, u32)>,
        shadow_map_size: i32,
        /// What the depth maps show (`shadow_key`); `None` = to draw.
        shadow_key: Option<u64>,
        /// With bloom: the half-float frame the scene is drawn into and the bloom chain.
        post: Option<Post>,
        /// The size `depth` has, attached to `frame`; `None` = detached, its storage given back
        /// (with bloom only the last pass draws into `frame`: `ensure_depth`).
        depth_for: Option<ISize>,
    }

    struct Msaa {
        frame: u32,
        color: u32,
        depth: u32,
        /// The second target (velocity, depth: `Post::second`), 0 = none, and its format.
        velocity: u32,
        second: u32,
        size: ISize,
        samples: i32,
        /// RGBA8, or RGBA16F with bloom.
        format: u32,
    }

    /// With bloom: the scene drawn with light brighter than white kept (half-float color, its
    /// depth), then its bright parts at half size, a quarter, ... (`down`) and the glow gathered
    /// back up from the smallest (`up`, one fewer; `up[0]` is the glow added in the last pass).
    struct Post {
        size: ISize,
        frame: u32,
        color: u32,
        depth: u32,
        extra: Vec<Level>,
        down: Vec<Level>,
        up: Vec<Level>,
        /// The second color target of `frame` (0 = none) and its format: how far each pixel's surface
        /// moved since the frame before (motion blur) and its depth (ambient occlusion, `DEPTH_OUT`);
        /// two half floats for either, four for both.
        second: u32,
        second_format: u32,
        /// The scene's depth buffer copied into a texture, from which `second` is filled in a frame
        /// of its own; with motion blur the depth the surfaces' moves are drawn with there
        /// (`MOVES_VARIANT`). 0 = the surfaces write it with their color. (Its frame, its texture,
        /// `second`'s frame.)
        from_depth: (u32, u32, u32),
        /// With motion blur: the scene blurred along the velocity.
        motion: Option<Motion>,
        /// With ambient occlusion: the light reaching each pixel at half size, then blurred.
        ao: Option<(Level, Level)>,
        /// With light shafts: the sun's light reaching each pixel through the air at a quarter of the size, then
        /// smoothed along the rays.
        shafts: Option<(Level, Level)>,
        /// With depth of field: the scene gathered over each pixel's blur circle, at half size.
        dof: Option<Level>,
    }

    /// Motion blur's images: the velocity (full size, the scene frame's second target), the blurred
    /// scene, and the largest move per tile and per tile's neighbourhood (McGuire's reconstruction
    /// filter, 2012: a moving edge smears over the still pixels next to it).
    #[derive(Clone, Copy)]
    struct Motion {
        blurred: Level,
        blocks: Level,
        tiles: Level,
        near: Level,
    }


    #[derive(Clone, Copy)]
    struct Level {
        frame: u32,
        texture: u32,
        size: ISize,
    }


    /// A half-float texture of `size`, filtered linearly, clamped, and a frame drawing into it.
    fn half_float_level(size: ISize) -> Level {
        float_level(size, RGBA16F, RGBA)
    }

    /// Whether the bound half-float frame can be drawn into. Browsers finish all earlier GPU work
    /// before they answer, so there an answer also holds for later frames of its kind up to that size.
    fn drawable(depth: bool, size: ISize) -> bool {
        use crate::world::gpu::{FrameKind, answered};
        thread_local!(static ANSWERS: RefCell<Vec<(FrameKind, (i32, i32))>> = const { RefCell::new(vec![]) });
        let (kind, size) = ((RGBA16F, depth, 1), (size.width, size.height));
        let browser = cfg!(target_os = "emscripten");
        if browser && ANSWERS.with_borrow(|a| answered(a, kind, size)) {
            return true;
        }
        // SAFETY: asks about the bound frame of the current context.
        let yes = unsafe { glCheckFramebufferStatus(FRAMEBUFFER) } == 0x8CD5;
        if browser && yes {
            ANSWERS.with_borrow_mut(|a| a.push((kind, size)));
        }
        yes
    }

    /// The same with only two channels (motion blur's velocity): half the bytes.
    fn float_level(size: ISize, internal: u32, format: u32) -> Level {
        let (mut frame, mut texture) = (0, 0);
        // SAFETY: as `shader`; the frame is left bound, the caller binds its own next.
        unsafe {
            glGenTextures(1, &mut texture);
            glBindTexture(TEXTURE_2D, texture);
            glTexImage2D(TEXTURE_2D, 0, internal as i32, size.width, size.height, 0, format, HALF_FLOAT, std::ptr::null());
            for (name, value) in [(0x2801, 0x2601), (0x2800, 0x2601), (0x2802, 0x812F), (0x2803, 0x812F)] {
                glTexParameteri(TEXTURE_2D, name, value);
            }
            glGenFramebuffers(1, &mut frame);
            glBindFramebuffer(FRAMEBUFFER, frame);
            glFramebufferTexture2D(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0);
        }
        Level { frame, texture, size }
    }

    /// A panorama's textures: half floats, its levels as mipmaps, and the rough bands; around in x,
    /// clamped in y.
    fn env_texture(data: &crate::env::EnvData) -> (u32, u32) {
        let upload = |levels: &[(u32, u32, Vec<u16>)]| {
            let mut texture = 0;
            // SAFETY: as `shader`; the levels hold w * h * 4 half floats each.
            unsafe {
                glGenTextures(1, &mut texture);
                glBindTexture(TEXTURE_2D, texture);
                for (level, (w, h, px)) in levels.iter().enumerate() {
                    glTexImage2D(TEXTURE_2D, level as i32, RGBA16F as i32, *w as i32, *h as i32, 0, RGBA, HALF_FLOAT, px.as_ptr().cast());
                }
                // Min: linear between levels; mag linear; repeat in x (the seam), clamp in y (the poles).
                let min = if levels.len() > 1 { 0x2703 } else { 0x2601 };
                for (name, value) in [(0x2801, min), (0x2800, 0x2601), (0x2802, 0x2901), (0x2803, 0x812F), (0x813D, levels.len() as i32 - 1)] {
                    glTexParameteri(TEXTURE_2D, name, value);
                }
                glBindTexture(TEXTURE_2D, 0);
            }
            texture
        };
        (upload(&data.levels), upload(std::slice::from_ref(&data.rough)))
    }

    fn prepare_levels(p: &mut Post, chain: Option<&crate::PostChain3D>) {
        let scales = chain.map_or(&[][..], |c| c.0.scales.as_slice());
        let size = |d: u8| ISize::new((p.size.width / d as i32).max(1), (p.size.height / d as i32).max(1));
        if p.extra.len() == scales.len() && p.extra.iter().zip(scales).all(|(l,d)| l.size == size(*d)) { return; }
        // SAFETY: only this target owns these images, current context is active.
        unsafe {
            for l in p.extra.drain(..) {
                glDeleteFramebuffers(1, &l.frame);
                glDeleteTextures(1, &l.texture);
            }
            for d in scales {
                p.extra.push(half_float_level(size(*d)));
                if !drawable(false, size(*d)) {
                    fail!("Add3D: incomplete post target, skipping custom passes");
                    for l in p.extra.drain(..) {
                        glDeleteFramebuffers(1,&l.frame);
                        glDeleteTextures(1,&l.texture);
                    }
                    break;
                }
            }
        }
    }

    fn free_post(post: Post) {
        // SAFETY: as `shader`; these objects belong to this target only.
        unsafe {
            for l in post.down.iter().chain(&post.up).chain(&post.extra) {
                glDeleteFramebuffers(1, &l.frame);
                glDeleteTextures(1, &l.texture);
            }
            glDeleteFramebuffers(1, &post.frame);
            glDeleteTextures(1, &post.color);
            glDeleteRenderbuffers(1, &post.depth);
            if post.second != 0 {
                glDeleteTextures(1, &post.second);
            }
            let (depth_frame, depth_texture, second_frame) = post.from_depth;
            if depth_frame != 0 {
                glDeleteFramebuffers(2, [depth_frame, second_frame].as_ptr());
                glDeleteTextures(1, &depth_texture);
            }
            for l in [post.ao, post.shafts].into_iter().flatten().flat_map(|(a, b)| [a, b]).chain(post.dof) {
                glDeleteFramebuffers(1, &l.frame);
                glDeleteTextures(1, &l.texture);
            }
            if let Some(m) = post.motion {
                for l in [m.blurred, m.blocks, m.tiles, m.near] {
                    glDeleteFramebuffers(1, &l.frame);
                    glDeleteTextures(1, &l.texture);
                }
            }
        }
    }

    thread_local! {
        /// The GL cannot draw into half-float targets (WebGL2 without EXT_color_buffer_float): bloom
        /// stays off, said once.
        static NO_HALF_FLOAT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A depth texture the multisampled or plain scene's depth is copied into, and its frame.
    fn depth_copy(size: ISize) -> (u32, u32) {
        let (mut frame, mut texture) = (0, 0);
        // SAFETY: as `shader`; the frame is left bound, the caller binds its own next.
        unsafe {
            glGenTextures(1, &mut texture);
            glBindTexture(TEXTURE_2D, texture);
            glTexImage2D(TEXTURE_2D, 0, DEPTH_COMPONENT24 as i32, size.width, size.height, 0, 0x1902, UNSIGNED_INT, std::ptr::null());
            for (name, value) in [(0x2801, NEAREST as i32), (0x2800, NEAREST as i32), (0x2802, 0x812F), (0x2803, 0x812F)] {
                glTexParameteri(TEXTURE_2D, name, value);
            }
            glBindTexture(TEXTURE_2D, 0);
            glGenFramebuffers(1, &mut frame);
            glBindFramebuffer(FRAMEBUFFER, frame);
            glFramebufferTexture2D(FRAMEBUFFER, DEPTH_ATTACHMENT, TEXTURE_2D, texture, 0);
            glDrawBuffers(1, [0u32].as_ptr());
        }
        (frame, texture)
    }

    /// The bloom frames of `size` (made or re-made here), `None` without bloom or where the GL
    /// cannot draw half floats; frees them when bloom goes off.
    fn ensure_post(target: &mut Option<Target>, on: bool, motion: bool, ao: bool, shafts: bool, dof: bool, read_depth: bool, size: ISize) -> Option<&Post> {
        let target = target.as_mut()?;
        if !on || NO_HALF_FLOAT.get() || target.post.as_ref().is_some_and(|p| p.size != size || p.motion.is_some() != motion || p.ao.is_some() != ao || p.shafts.is_some() != shafts || p.dof.is_some() != dof || p.second_format != super::second_format(motion, ao || shafts || dof || read_depth, RG16F, RGBA16F)) {
            if let Some(p) = target.post.take() {
                free_post(p);
            }
            if !on || NO_HALF_FLOAT.get() {
                return None;
            }
        }
        if target.post.is_none() {
            let scene = half_float_level(size);
            let mut depth = 0;
            // SAFETY: as `shader`; `scene.frame` is bound by `half_float_level`.
            let complete = unsafe {
                glGenRenderbuffers(1, &mut depth);
                glBindRenderbuffer(RENDERBUFFER, depth);
                glRenderbufferStorage(RENDERBUFFER, DEPTH_COMPONENT24, size.width, size.height);
                glFramebufferRenderbuffer(FRAMEBUFFER, DEPTH_ATTACHMENT, RENDERBUFFER, depth);
                drawable(true, size)
            };
            let mut down = Vec::new();
            // The chain starts at a quarter of the size: the bright pass's 4 reads cover 4 x 4.
            let mut s = ISize::new(size.width / 2, size.height / 2);
            while down.len() < BLOOM_LEVELS && s.width >= 4 && s.height >= 4 {
                s = ISize::new(s.width / 2, s.height / 2);
                down.push(half_float_level(s));
            }
            let up = down.iter().take(down.len().saturating_sub(1)).map(|l| half_float_level(l.size)).collect();
            // The velocity or the depth (two half floats), both (four).
            let second_format = super::second_format(motion, ao || shafts || dof || read_depth, RG16F, RGBA16F);
            // ANGLE builds a shader for its first target only (`DEPTH_VARIANT`): there the surfaces keep
            // one, and the depth is read from the depth buffer after the scene, or with motion blur
            // drawn by itself with the surfaces' moves (`MOVES_VARIANT`).
            let mut from_depth = (0, 0, 0);
            let second = (second_format != 0).then(|| {
                if angle_d3d() {
                    let second = if second_format == RGBA16F { float_level(size, RGBA16F, RGBA) } else { float_level(size, RG16F, RG) };
                    let (frame, texture) = depth_copy(size);
                    from_depth = (frame, texture, second.frame);
                    if motion {
                        // SAFETY: as `shader`.
                        unsafe {
                            glBindFramebuffer(FRAMEBUFFER, second.frame);
                            glFramebufferTexture2D(FRAMEBUFFER, DEPTH_ATTACHMENT, TEXTURE_2D, texture, 0);
                        }
                    }
                    return second.texture;
                }
                let second = if second_format == RGBA16F { float_level(size, RGBA16F, RGBA) } else { float_level(size, RG16F, RG) };
                // SAFETY: as `shader`; the texture goes on the scene frame as its second target, its
                // own frame is not needed.
                unsafe {
                    glDeleteFramebuffers(1, &second.frame);
                    glBindFramebuffer(FRAMEBUFFER, scene.frame);
                    glFramebufferTexture2D(FRAMEBUFFER, COLOR_ATTACHMENT0 + 1, TEXTURE_2D, second.texture, 0);
                    glDrawBuffers(2, [COLOR_ATTACHMENT0, COLOR_ATTACHMENT0 + 1].as_ptr());
                }
                second.texture
            });
            let motion = motion.then(|| {
                let blurred = half_float_level(ISize::new((size.width / 2).max(1), (size.height / 2).max(1)));
                let tiles = ISize::new((size.width + BLUR_TILE - 1) / BLUR_TILE, (size.height + BLUR_TILE - 1) / BLUR_TILE);
                Motion { blurred, blocks: half_float_level(blocks(size, BLUR_BLOCK)), tiles: half_float_level(tiles), near: half_float_level(tiles) }
            });
            let half = ISize::new((size.width / 2).max(1), (size.height / 2).max(1));
            let ao = ao.then(|| (half_float_level(half), half_float_level(half)));
            // Soft light: a quarter of the size is enough, and a quarter of the half's cost.
            let quarter = super::shafts_size(size);
            let shafts = shafts.then(|| (half_float_level(quarter), half_float_level(quarter)));
            let dof = dof.then(|| half_float_level(half));
            let post = Post { extra: Vec::new(), size, frame: scene.frame, color: scene.texture, depth, down, up, second: second.unwrap_or(0), second_format, from_depth, motion, ao, shafts, dof };
            if !complete {
                fail!("SkiaModel3D: this GPU cannot draw into half-float targets; bloom is off");
                NO_HALF_FLOAT.set(true);
                free_post(post);
                return None;
            }
            target.post = Some(post);
        }
        target.post.as_ref()
    }

    const VS: &str = include_str!(concat!(env!("OUT_DIR"), "/main_vs.glsl"));




    /// The floor under a control's objects that shows only their shadows (`Shadows::ground`):
    /// field-space corners in, black out as dark as the shadow there.
    pub(super) const GROUND_VS: &str = "#version 300 es
layout(location=0) in vec3 a_pos;
uniform mat4 u_view_proj;
uniform mat4 u_ground_to_world;
out vec3 v_field;
void main() {
    v_field = a_pos;
    gl_Position = u_view_proj * (u_ground_to_world * vec4(a_pos, 1.0));
}";

    pub(super) const GROUND_FS: &str = concat!("#version 300 es
precision highp float;
in vec3 v_field;
uniform float u_ground;
layout(location=0) out vec4 o_color;
// With motion blur: nothing (alpha 0 under its blending), the floor keeps what is under it.
layout(location=1) out vec4 o_velocity;
#define DUI_SHADOW_COUNT_UNIFORM
", include_str!("../shaders/shadow.glsl"), "
void main() {
    o_velocity = vec4(0.0);
    float k = 1.0;
    for (int s = 0; s < 2; s++) {
        if (s >= u_shadow_count) break;
        k = min(k, dui_shadow_map(s, u_shadow_vp[s] * vec4(v_field, 1.0), vec3(0.0, 0.0, 1.0)));
    }
    o_color = vec4(0.0, 0.0, 0.0, (1.0 - k) * u_ground);
}");

    /// Blob shadows (`Blobs`): each corner places itself on the ground and gives its disc's darkness.
    pub(super) const BLOB_VS: &str = "#version 300 es
layout(location=0) in vec3 a_pos;
uniform mat4 u_view_proj;
uniform mat4 u_ground_to_world;
uniform float u_blob_z;
out vec2 v_d;
out float v_dark;
void main() {
    float c = floor(a_pos.z);
    v_d = vec2(mod(c, 2.0) * 2.0 - 1.0, step(1.5, c) * 2.0 - 1.0);
    v_dark = fract(a_pos.z) / 0.999;
    gl_Position = u_view_proj * (u_ground_to_world * vec4(a_pos.xy, u_blob_z, 1.0));
}";

    pub(super) const BLOB_FS: &str = "#version 300 es
precision mediump float;
in vec2 v_d;
in float v_dark;
layout(location=0) out vec4 o_color;
// With motion blur: nothing (alpha 0 under its blending), as the shadow floor.
layout(location=1) out vec4 o_velocity;
void main() {
    o_velocity = vec4(0.0);
    float k = 1.0 - smoothstep(0.4, 1.0, length(v_d));
    o_color = vec4(0.0, 0.0, 0.0, k * v_dark);
}";

    const FS: &str = include_str!(concat!(env!("OUT_DIR"), "/main_fs.glsl"));



    /// `base` (VS or FS) with these slots: the SkSL prelude, their uniforms declared once, each
    /// slot's function, `DUI_<SLOT>` defined for each; the uniforms it declares go into `decls`.
    fn with_slots(base: &str, slots: &[(Slot, &str)], lights: bool, cut: bool, skinned: bool, decls: &mut Vec<shaders::Decl>) -> String {
        if slots.is_empty() && !lights && !cut && !skinned {
            return base.to_string();
        }
        let mut own = Vec::new();
        let mut code: String = slots.iter().map(|(slot, sksl)| shaders::slot_code(*slot, sksl, &mut own)).collect();
        if lights {
            // The library's shadow hook (1 in 2D) reads this surface's shadow maps, at the surface: only the program's
            // own lighting calls it, a slot has its own copy of the library.
            let lib = drawnui::lights::LIGHTS_SKSL.replacen(drawnui::lights::LIGHT_SHADOW_SKSL, "float lightShadow(int i, float3 position) { return dui_light_shadow(i, normalize(mat3(u_field) * v_nrm)); }", 1);
            code.push_str(&shaders::library_code(&lib, &mut own));
        }
        let mut insert: String = slots.iter().map(|(slot, _)| format!("#define DUI_{}\n", slot.name().to_uppercase())).collect();
        if lights {
            insert.push_str("#define DUI_LIGHTS\n");
        }
        if cut {
            insert.push_str("#define DUI_CUT\n");
        }
        if skinned {
            insert.push_str("#define DUI_SKINNED\n");
        }
        insert.push_str(SKSL_PRELUDE);
        let mut seen = std::collections::HashSet::new();
        own.retain(|d| seen.insert(d.name.clone()));
        insert.push_str(&shaders::glsl_declarations(&own));
        insert.push_str(&code);
        for d in own {
            if !decls.iter().any(|e| e.name == d.name) {
                decls.push(d);
            }
        }
        // `mediump` flag: the surface text's own default precision stays (GL ES; Vulkan drops precision).
        let base = if super::debug_flag("mediump") { base.to_string() } else { base.replacen("precision mediump float;", "precision highp float;", 1) };
        base.replacen("//DUI_SLOTS\n", &insert, 1)
    }

    /// The GL functions: linked in on the web, loaded from the context elsewhere
    /// (`Gpu::gl_proc_address`) into a table the same names call through.
    macro_rules! gl_api {
        ($( fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?; )*) => {
            #[cfg(target_os = "emscripten")]
            #[allow(non_snake_case)]
            unsafe extern "C" {
                $( fn $name($($arg: $ty),*) $(-> $ret)?; )*
            }

            #[cfg(not(target_os = "emscripten"))]
            #[allow(non_snake_case)]
            struct Api {
                $( $name: unsafe extern "system" fn($($ty),*) $(-> $ret)?, )*
            }

            #[cfg(not(target_os = "emscripten"))]
            impl Api {
                /// Every function from the context, or `None` (with the missing one logged).
                fn load(gpu: &Gpu) -> Option<Self> {
                    Some(Self {
                        $( $name: {
                            let at = gpu.gl_proc_address(stringify!($name));
                            if at.is_null() {
                                fail!("SkiaModel3D: no GL function {}", stringify!($name));
                                return None;
                            }
                            // SAFETY: the context's own function of that name, with the GL signature.
                            unsafe { std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn($($ty),*) $(-> $ret)?>(at) }
                        }, )*
                    })
                }
            }

            $(
                #[cfg(not(target_os = "emscripten"))]
                #[allow(non_snake_case)]
                unsafe fn $name($($arg: $ty),*) $(-> $ret)? {
                    let api = API.get().expect("GL functions loaded");
                    // SAFETY: loaded for the current context (`load_api`) before any GL call.
                    unsafe { (api.$name)($($arg),*) }
                }
            )*
        };
    }

    /// glGenSamplers and glSamplerParameteri.
    #[cfg(not(target_os = "emscripten"))]
    type MakeSampler = (unsafe extern "system" fn(i32, *mut u32), unsafe extern "system" fn(u32, u32, i32));

    #[cfg(not(target_os = "emscripten"))]
    thread_local! {
        /// The GL functions of the current context, and that context's epoch.
        static API: std::cell::Cell<Option<&'static Api>> = const { std::cell::Cell::new(None) };
        static API_EPOCH: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
        /// glBindSampler of the current context, when it has sampler objects (GL 3.3+, GL ES 3).
        static BIND_SAMPLER: std::cell::Cell<Option<unsafe extern "system" fn(u32, u32)>> = const { std::cell::Cell::new(None) };
        /// glInvalidateFramebuffer of the current context, when it has one (GL 4.3+, GL ES 3).
        static INVALIDATE: std::cell::Cell<Option<unsafe extern "system" fn(u32, i32, *const u32)>> = const { std::cell::Cell::new(None) };
        /// glGenSamplers and glSamplerParameteri of the current context, when it has them.
        static MAKE_SAMPLER: std::cell::Cell<Option<MakeSampler>> = const { std::cell::Cell::new(None) };
    }

    /// Loads the GL functions for `gpu`'s context when it is another one than last time; false
    /// when it is no GL context (Android on Vulkan) or a function is missing.
    #[cfg(not(target_os = "emscripten"))]
    fn load_api(gpu: &Gpu) -> bool {
        if API_EPOCH.get() == Some(gpu.epoch()) {
            return API.get().is_some();
        }
        API_EPOCH.set(Some(gpu.epoch()));
        // ponytail: one table leaked per GL context made (a handful per run: GPU resets).
        API.set(Api::load(gpu).map(|api| &*Box::leak(Box::new(api))));
        load_async_read(gpu);
        load_timer(gpu);
        let at = gpu.gl_proc_address("glInvalidateFramebuffer");
        // SAFETY: the context's glInvalidateFramebuffer(target, count, attachments), when it has one.
        INVALIDATE.set((!at.is_null()).then(|| unsafe { std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(u32, i32, *const u32)>(at) }));
        let at = gpu.gl_proc_address("glBindSampler");
        // SAFETY: the context's glBindSampler(unit, sampler), when it has one.
        BIND_SAMPLER.set((!at.is_null()).then(|| unsafe { std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(u32, u32)>(at) }));
        let (make, set) = (gpu.gl_proc_address("glGenSamplers"), gpu.gl_proc_address("glSamplerParameteri"));
        // SAFETY: the context's glGenSamplers(n, out) and glSamplerParameteri(sampler, name, value).
        MAKE_SAMPLER.set((!make.is_null() && !set.is_null()).then(|| unsafe {
            (
                std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(i32, *mut u32)>(make),
                std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(u32, u32, i32)>(set),
            )
        }));
        API.get().is_some()
    }

    #[cfg(target_os = "emscripten")]
    fn load_api(_gpu: &Gpu) -> bool {
        true
    }

    /// The sampler slots read their children with: linear, no mipmaps, clamped, as 2D effects
    /// sample (a texture shared with a material keeps its own mipmaps and repeat). 0 when the
    /// context has no sampler objects. Makes no binding.
    fn child_sampler() -> u32 {
        const PARAMS: [(u32, i32); 4] = [(0x2801, 0x2601), (0x2800, 0x2601), (0x2802, 0x812F), (0x2803, 0x812F)];
        let mut sampler = 0;
        #[cfg(target_os = "emscripten")]
        {
            unsafe extern "C" {
                fn glGenSamplers(n: i32, out: *mut u32);
                fn glSamplerParameteri(sampler: u32, name: u32, value: i32);
            }
            // SAFETY: WebGL2 has sampler objects; one made and set up.
            unsafe {
                glGenSamplers(1, &mut sampler);
                for (name, value) in PARAMS {
                    glSamplerParameteri(sampler, name, value);
                }
            }
        }
        #[cfg(not(target_os = "emscripten"))]
        if let Some((make, set)) = MAKE_SAMPLER.get() {
            // SAFETY: loaded with this context's functions (`load_api`); one made and set up.
            unsafe {
                make(1, &mut sampler);
                for (name, value) in PARAMS {
                    set(sampler, name, value);
                }
            }
        }
        sampler
    }

    /// Binds `sampler` on texture unit `unit` (0 = none), when the context has sampler objects.
    /// The most samples `format` takes as a renderbuffer, at most `asked`; 0 = none. A GPU may
    /// store a count it lacks with more samples (Mali: 2 as 4), so the HDR cap asks the list.
    fn counts_below(format: u32, asked: i32) -> i32 {
        const SAMPLES: u32 = 0x80A9;
        const NUM_SAMPLE_COUNTS: u32 = 0x9380;
        let mut n = 0;
        let mut counts = [0i32; 8];
        // SAFETY: as `shader`; at most 8 counts written.
        unsafe {
            glGetInternalformativ(RENDERBUFFER, format, NUM_SAMPLE_COUNTS, 1, &mut n);
            glGetInternalformativ(RENDERBUFFER, format, SAMPLES, n.clamp(0, 8), counts.as_mut_ptr());
        }
        let counts = &counts[..n.clamp(0, 8) as usize];
        if counts.is_empty() {
            return asked;
        }
        counts.iter().copied().filter(|&c| c <= asked).max().unwrap_or(0)
    }

    /// Tells the GPU the bound draw framebuffer's `attachments` need not be kept: a tiling GPU
    /// then never writes them to memory.
    fn invalidate(attachments: &[u32]) {
        #[cfg(target_os = "emscripten")]
        {
            unsafe extern "C" {
                fn glInvalidateFramebuffer(target: u32, count: i32, attachments: *const u32);
            }
            // SAFETY: WebGL2 has it; the slice lives through the call.
            unsafe { glInvalidateFramebuffer(DRAW_FRAMEBUFFER, attachments.len() as i32, attachments.as_ptr()) };
        }
        #[cfg(not(target_os = "emscripten"))]
        if let Some(invalidate) = INVALIDATE.get() {
            // SAFETY: loaded with this context's functions (`load_api`); the slice lives through the call.
            unsafe { invalidate(DRAW_FRAMEBUFFER, attachments.len() as i32, attachments.as_ptr()) };
        }
    }

    fn bind_sampler(unit: u32, sampler: u32) {
        #[cfg(target_os = "emscripten")]
        {
            unsafe extern "C" {
                fn glBindSampler(unit: u32, sampler: u32);
            }
            // SAFETY: WebGL2 has sampler objects; a sampler of this context or none.
            unsafe { glBindSampler(unit, sampler) };
        }
        #[cfg(not(target_os = "emscripten"))]
        if let Some(bind) = BIND_SAMPLER.get() {
            // SAFETY: loaded with this context's functions (`load_api`); a sampler of this context or none.
            unsafe { bind(unit, sampler) };
        }
    }

    /// Unbinds the sampler object on texture unit `unit`: Skia draws its images through
    /// sampler objects and leaves one bound, and a bound sampler overrides the texture's own
    /// filtering, so the models' mipmaps, trilinear filter and anisotropy were ignored (Skia's
    /// nearest sampling: stepped edges inside textures). Skia binds its own again after our pass.
    /// A context without sampler objects (GL before 3.3) has nothing bound.
    fn unbind_sampler(unit: u32) {
        bind_sampler(unit, 0);
    }

    /// GPU times per pass on GL (`super::gpu_times_on`): each pass between two glFinish calls,
    /// timed on the CPU. Time-elapsed queries are no use on tiled GPUs (Mali reports a frame's
    /// waits inside them); finishing each pass serializes the GPU, so the times hold, plus a
    /// finish's own cost, measured and shown as "finish".
    #[cfg(not(target_os = "emscripten"))]
    struct Timer {
        finish: unsafe extern "system" fn(),
        names: Vec<&'static str>,
        times: Vec<f64>,
        at: Option<f64>,
        sums: super::GpuTimes,
    }

    #[cfg(not(target_os = "emscripten"))]
    thread_local! {
        static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    }

    #[cfg(not(target_os = "emscripten"))]
    fn load_timer(gpu: &Gpu) {
        let at = gpu.gl_proc_address("glFinish");
        let timer = (super::gpu_times_on() && !at.is_null()).then(|| {
            measure!("SkiaModel3D gpu times: each pass between glFinish calls (slower frames while on)");
            Timer {
                // SAFETY: the context's glFinish.
                finish: unsafe { std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn()>(at) },
                names: Vec::new(),
                times: Vec::new(),
                at: None,
                sums: super::GpuTimes::default(),
            }
        });
        TIMER.set(timer);
    }

    #[cfg(not(target_os = "emscripten"))]
    fn timer_now() -> f64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1e9
    }

    /// A draw starts: the GPU emptied, a finish's own cost measured.
    fn timer_draw() {
        #[cfg(not(target_os = "emscripten"))]
        TIMER.with_borrow_mut(|t| {
            let Some(t) = t else { return };
            // SAFETY: glFinish of the current context.
            unsafe {
                (t.finish)();
                let start = timer_now();
                (t.finish)();
                t.names = vec!["finish"];
                t.times = vec![timer_now() - start];
            }
            t.at = None;
        });
    }

    /// The pass named `name` starts (the one before ends).
    fn timer_pass(name: &'static str) {
        #[cfg(not(target_os = "emscripten"))]
        TIMER.with_borrow_mut(|t| {
            let Some(t) = t else { return };
            // SAFETY: glFinish of the current context.
            unsafe { (t.finish)() };
            let now = timer_now();
            if let Some(at) = t.at {
                t.times.push(now - at);
            }
            t.names.push(name);
            t.at = Some(now);
        });
        #[cfg(target_os = "emscripten")]
        let _ = name;
    }

    /// The draw's last pass ended.
    fn timer_done() {
        #[cfg(not(target_os = "emscripten"))]
        TIMER.with_borrow_mut(|t| {
            let Some(t) = t else { return };
            let Some(at) = t.at.take() else { return };
            // SAFETY: glFinish of the current context.
            unsafe { (t.finish)() };
            t.times.push(timer_now() - at);
            let (names, times) = (std::mem::take(&mut t.names), std::mem::take(&mut t.times));
            t.sums.add(&names, &times);
        });
    }

    /// A pick being read back: what it asked, the fence after its reads, its surfaces by id.
    pub(in super::super) struct Picking {
        request: PickRequest,
        fence: *const std::ffi::c_void,
        surfaces: Vec<(u32, usize, usize)>,
    }

    /// The pick's two pixels (see the FS) as what it found.
    /// A linear color as 8-bit sRGB (how images are stored), alpha as it is.
    pub(super) fn srgb8(c: [f32; 4]) -> [u8; 4] {
        let e = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
        [e(c[0]), e(c[1]), e(c[2]), (c[3].clamp(0.0, 1.0) * 255.0).round() as u8]
    }

    const PIXEL_PACK_BUFFER: u32 = 0x88EB;

    #[cfg(target_os = "emscripten")]
    unsafe extern "C" {
        fn glFenceSync(condition: u32, flags: u32) -> *const std::ffi::c_void;
        fn glClientWaitSync(sync: *const std::ffi::c_void, flags: u32, timeout: u64) -> u32;
        fn glDeleteSync(sync: *const std::ffi::c_void);
        fn glGetBufferSubData(target: u32, offset: isize, size: isize, data: *mut u8);
    }

    /// glFenceSync, glClientWaitSync, glDeleteSync, glMapBufferRange, glUnmapBuffer.
    #[cfg(not(target_os = "emscripten"))]
    #[allow(clippy::type_complexity)]
    struct AsyncRead {
        fence: unsafe extern "system" fn(u32, u32) -> *const std::ffi::c_void,
        wait: unsafe extern "system" fn(*const std::ffi::c_void, u32, u64) -> u32,
        delete: unsafe extern "system" fn(*const std::ffi::c_void),
        map: unsafe extern "system" fn(u32, isize, isize, u32) -> *const u8,
        unmap: unsafe extern "system" fn(u32) -> u8,
    }

    #[cfg(not(target_os = "emscripten"))]
    thread_local! {
        /// The context's functions for reading pixels without waiting (GL 3.2+, GL ES 3), when it has them.
        static ASYNC_READ: std::cell::Cell<Option<&'static AsyncRead>> = const { std::cell::Cell::new(None) };
    }

    /// Looks the functions up for this context (`load_api`).
    #[cfg(not(target_os = "emscripten"))]
    fn load_async_read(gpu: &Gpu) {
        let at = |name: &str| gpu.gl_proc_address(name);
        let (fence, wait, delete, map, unmap) = (at("glFenceSync"), at("glClientWaitSync"), at("glDeleteSync"), at("glMapBufferRange"), at("glUnmapBuffer"));
        let all = [fence, wait, delete, map, unmap].iter().all(|p| !p.is_null());
        // SAFETY: the context's own functions of those names, with the GL signatures.
        // ponytail: one table leaked per GL context made, as `Api`.
        ASYNC_READ.set(all.then(|| unsafe {
            &*Box::leak(Box::new(AsyncRead {
                fence: std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(u32, u32) -> *const std::ffi::c_void>(fence),
                wait: std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(*const std::ffi::c_void, u32, u64) -> u32>(wait),
                delete: std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(*const std::ffi::c_void)>(delete),
                map: std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(u32, isize, isize, u32) -> *const u8>(map),
                unmap: std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(u32) -> u8>(unmap),
            }))
        }));
    }

    /// Picks can be read back without waiting on this context.
    fn read_async() -> bool {
        #[cfg(target_os = "emscripten")]
        return true;
        #[cfg(not(target_os = "emscripten"))]
        ASYNC_READ.get().is_some()
    }

    /// A fence after the commands so far (`read_async` contexts only).
    fn fence_sync() -> *const std::ffi::c_void {
        const SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
        // SAFETY: a context with fences (`read_async`).
        #[cfg(target_os = "emscripten")]
        return unsafe { glFenceSync(SYNC_GPU_COMMANDS_COMPLETE, 0) };
        #[cfg(not(target_os = "emscripten"))]
        ASYNC_READ.get().map_or(std::ptr::null(), |f| unsafe { (f.fence)(SYNC_GPU_COMMANDS_COMPLETE, 0) })
    }

    /// The pick's pixels once `fence` has passed (asked with no timeout: never waits), the fence then deleted.
    fn read_back(fence: *const std::ffi::c_void, buffer: u32) -> Option<[[f32; 4]; 2]> {
        const ALREADY_SIGNALED: u32 = 0x911A;
        const CONDITION_SATISFIED: u32 = 0x911C;
        let mut read = [[0f32; 4]; 2];
        // SAFETY: `fence` and `buffer` belong to this context (the target is remade with a new one).
        unsafe {
            #[cfg(target_os = "emscripten")]
            {
                let done = glClientWaitSync(fence, 0, 0);
                if done != ALREADY_SIGNALED && done != CONDITION_SATISFIED {
                    return None;
                }
                glBindBuffer(PIXEL_PACK_BUFFER, buffer);
                glGetBufferSubData(PIXEL_PACK_BUFFER, 0, 32, read.as_mut_ptr().cast());
                glBindBuffer(PIXEL_PACK_BUFFER, 0);
                glDeleteSync(fence);
            }
            #[cfg(not(target_os = "emscripten"))]
            {
                let f = ASYNC_READ.get()?;
                let done = (f.wait)(fence, 0, 0);
                if done != ALREADY_SIGNALED && done != CONDITION_SATISFIED {
                    return None;
                }
                (f.delete)(fence);
                glBindBuffer(PIXEL_PACK_BUFFER, buffer);
                let at = (f.map)(PIXEL_PACK_BUFFER, 0, 32, 0x0001); // MAP_READ_BIT
                if !at.is_null() {
                    std::ptr::copy_nonoverlapping(at, read.as_mut_ptr().cast::<u8>(), 32);
                    (f.unmap)(PIXEL_PACK_BUFFER);
                }
                glBindBuffer(PIXEL_PACK_BUFFER, 0);
            }
        }
        Some(read)
    }

    /// The context's 1 x 1 pick target: a float color (points and normals as they are) and a depth.
    /// `None` where the GL cannot draw into floats (GL ES and WebGL2 without color_buffer_float).
    fn pick_target(context: &Context) -> Option<u32> {
        if let Some(fbo) = context.pick_target.get() {
            return (fbo != 0).then_some(fbo);
        }
        let floats = cfg!(not(any(target_os = "emscripten", target_os = "android"))) || has_extension("color_buffer_float");
        let mut fbo = 0;
        if floats {
            // SAFETY: as `shader`; the frame's draw rebinds its own framebuffer after.
            unsafe {
                let (mut color, mut depth) = (0, 0);
                glGenRenderbuffers(1, &mut color);
                glBindRenderbuffer(RENDERBUFFER, color);
                glRenderbufferStorage(RENDERBUFFER, 0x8814, 1, 1); // RGBA32F
                glGenRenderbuffers(1, &mut depth);
                glBindRenderbuffer(RENDERBUFFER, depth);
                glRenderbufferStorage(RENDERBUFFER, DEPTH_COMPONENT24, 1, 1);
                glGenFramebuffers(1, &mut fbo);
                glBindFramebuffer(FRAMEBUFFER, fbo);
                glFramebufferRenderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, color);
                glFramebufferRenderbuffer(FRAMEBUFFER, DEPTH_ATTACHMENT, RENDERBUFFER, depth);
                if glCheckFramebufferStatus(FRAMEBUFFER) != 0x8CD5 {
                    fbo = 0;
                }
                glBindRenderbuffer(RENDERBUFFER, 0);
            }
        }
        context.pick_target.set(Some(fbo));
        (fbo != 0).then_some(fbo)
    }

    gl_api! {
        fn glPolygonOffset(factor: f32, units: f32);
        fn glDrawArrays(mode: u32, first: i32, count: i32);
        fn glDrawBuffers(n: i32, buffers: *const u32);
        fn glReadBuffer(source: u32);
        fn glDeleteTextures(n: i32, textures: *const u32);
        fn glCreateShader(kind: u32) -> u32;
        fn glDeleteShader(shader: u32);
        fn glDetachShader(program: u32, shader: u32);
        fn glDeleteProgram(program: u32);
        fn glShaderSource(shader: u32, count: i32, strings: *const *const u8, lengths: *const i32);
        fn glCompileShader(shader: u32);
        fn glGetShaderiv(shader: u32, name: u32, out: *mut i32);
        fn glGetShaderInfoLog(shader: u32, size: i32, length: *mut i32, log: *mut u8);
        fn glGetProgramInfoLog(program: u32, size: i32, length: *mut i32, log: *mut u8);
        fn glCreateProgram() -> u32;
        fn glAttachShader(program: u32, shader: u32);
        fn glLinkProgram(program: u32);
        fn glGetProgramiv(program: u32, name: u32, out: *mut i32);
        fn glGetUniformLocation(program: u32, name: *const u8) -> i32;
        fn glUseProgram(program: u32);
        fn glGenVertexArrays(n: i32, out: *mut u32);
        fn glBindVertexArray(vao: u32);
        fn glGenBuffers(n: i32, out: *mut u32);
        fn glBindBuffer(target: u32, buffer: u32);
        fn glBufferData(target: u32, size: isize, data: *const u8, usage: u32);
        fn glEnableVertexAttribArray(index: u32);
        fn glDisableVertexAttribArray(index: u32);
        fn glVertexAttribPointer(index: u32, size: i32, kind: u32, normalized: u8, stride: i32, offset: usize);
        fn glVertexAttrib4f(index: u32, x: f32, y: f32, z: f32, w: f32);
        fn glGenTextures(n: i32, out: *mut u32);
        fn glBindTexture(target: u32, texture: u32);
        fn glTexImage2D(target: u32, level: i32, internal: i32, w: i32, h: i32, border: i32, format: u32, kind: u32, data: *const u8);
        fn glTexParameteri(target: u32, name: u32, value: i32);
        fn glTexParameterf(target: u32, name: u32, value: f32);
        fn glGetString(name: u32) -> *const u8;
        fn glGetStringi(name: u32, index: u32) -> *const u8;
        fn glGetFloatv(name: u32, out: *mut f32);
        fn glGenerateMipmap(target: u32);
        fn glActiveTexture(unit: u32);
        fn glGenFramebuffers(n: i32, out: *mut u32);
        fn glBindFramebuffer(target: u32, frame: u32);
        fn glFramebufferTexture2D(target: u32, attachment: u32, tex_target: u32, texture: u32, level: i32);
        fn glGenRenderbuffers(n: i32, out: *mut u32);
        fn glBindRenderbuffer(target: u32, buffer: u32);
        fn glRenderbufferStorage(target: u32, format: u32, w: i32, h: i32);
        fn glRenderbufferStorageMultisample(target: u32, samples: i32, format: u32, w: i32, h: i32);
        fn glBlitFramebuffer(x0: i32, y0: i32, x1: i32, y1: i32, dx0: i32, dy0: i32, dx1: i32, dy1: i32, mask: u32, filter: u32);
        fn glDeleteFramebuffers(n: i32, frames: *const u32);
        fn glDeleteRenderbuffers(n: i32, buffers: *const u32);
        fn glGetIntegerv(name: u32, out: *mut i32);
        fn glGetInternalformativ(target: u32, format: u32, name: u32, count: i32, out: *mut i32);
        fn glReadPixels(x: i32, y: i32, w: i32, h: i32, format: u32, kind: u32, out: *mut u8);
        fn glCheckFramebufferStatus(target: u32) -> u32;
        fn glFramebufferRenderbuffer(target: u32, attachment: u32, rb_target: u32, buffer: u32);
        fn glViewport(x: i32, y: i32, w: i32, h: i32);
        fn glClearColor(r: f32, g: f32, b: f32, a: f32);
        fn glClearDepthf(d: f32);
        fn glClear(mask: u32);
        fn glEnable(cap: u32);
        fn glDisable(cap: u32);
        fn glDepthMask(on: u8);
        fn glColorMask(r: u8, g: u8, b: u8, a: u8);
        fn glDepthFunc(func: u32);
        fn glCullFace(face: u32);
        fn glFrontFace(mode: u32);
        fn glBlendFunc(src: u32, dst: u32);
        fn glUniformMatrix4fv(location: i32, count: i32, transpose: u8, value: *const f32);
        fn glUniform4fv(location: i32, count: i32, value: *const f32);
        fn glUniform3fv(location: i32, count: i32, value: *const f32);
        fn glUniform1i(location: i32, value: i32);
        fn glUniform1f(location: i32, value: f32);
        fn glUniform2f(location: i32, x: f32, y: f32);
        fn glUniform1fv(location: i32, count: i32, value: *const f32);
        fn glUniform2fv(location: i32, count: i32, value: *const f32);
        fn glUniform1iv(location: i32, count: i32, value: *const i32);
        fn glUniform2iv(location: i32, count: i32, value: *const i32);
        fn glUniform3iv(location: i32, count: i32, value: *const i32);
        fn glUniform4iv(location: i32, count: i32, value: *const i32);
        fn glUniformMatrix2fv(location: i32, count: i32, transpose: u8, value: *const f32);
        fn glUniformMatrix3fv(location: i32, count: i32, transpose: u8, value: *const f32);
        fn glDrawElements(mode: u32, count: i32, kind: u32, offset: usize);
        fn glDrawElementsInstanced(mode: u32, count: i32, kind: u32, offset: usize, instances: i32);
        fn glVertexAttribDivisor(index: u32, divisor: u32);
        fn glTexSubImage2D(target: u32, level: i32, x: i32, y: i32, w: i32, h: i32, format: u32, kind: u32, data: *const u8);
        fn glPixelStorei(name: u32, value: i32);
    }

    const ARRAY_BUFFER: u32 = 0x8892;
    const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
    const STATIC_DRAW: u32 = 0x88E4;
    const FLOAT: u32 = 0x1406;
    const UNSIGNED_BYTE: u32 = 0x1401;
    const UNSIGNED_INT: u32 = 0x1405;
    const TEXTURE_2D: u32 = 0x0DE1;
    const RGBA: u32 = 0x1908;
    const RGBA8: u32 = 0x8058;
    const RGBA16F: u32 = 0x881A;
    const RG16F: u32 = 0x822F;
    const RG: u32 = 0x8227;
    const HALF_FLOAT: u32 = 0x140B;
    const FRAMEBUFFER: u32 = 0x8D40;
    const RENDERBUFFER: u32 = 0x8D41;
    const COLOR_ATTACHMENT0: u32 = 0x8CE0;
    const DEPTH_ATTACHMENT: u32 = 0x8D00;
    const DEPTH_COMPONENT24: u32 = 0x81A6;
    const READ_FRAMEBUFFER: u32 = 0x8CA8;
    const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
    const MAX_SAMPLES: u32 = 0x8D57;
    const COLOR_BUFFER_BIT: u32 = 0x4000;
    const NEAREST: u32 = 0x2600;
    const DEPTH_BUFFER_BIT: u32 = 0x0100;
    const DEPTH_TEST: u32 = 0x0B71;
    const POLYGON_OFFSET_FILL: u32 = 0x8037;
    const CULL_FACE: u32 = 0x0B44;
    const BLEND: u32 = 0x0BE2;
    const SCISSOR_TEST: u32 = 0x0C11;
    const STENCIL_TEST: u32 = 0x0B90;
    const TRIANGLES: u32 = 0x0004;
    const LESS: u32 = 0x0201;
    const LEQUAL: u32 = 0x0203;

    /// The frame's opaque surfaces write their depth first, then each pixel is lit once, as the Vulkan
    /// renderer does: a tiled phone GPU otherwise lights every surface behind the nearest one. Desktop
    /// and browser GPUs draw in one step. The `prepass` / `noprepass` debug flags pick one (measurement).
    fn prepass() -> bool {
        super::debug_flag("prepass") || cfg!(target_os = "android") && !super::debug_flag("noprepass")
    }
    const BACK: u32 = 0x0405;
    const FRONT: u32 = 0x0404;
    const CW: u32 = 0x0900;
    const CCW: u32 = 0x0901;
    const ONE: u32 = 1;
    const ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
    const ONE_MINUS_DST_ALPHA: u32 = 0x0305;
    const TEXTURE0: u32 = 0x84C0;
    const UNPACK_ALIGNMENT: u32 = 0x0CF5;

    /// What desktop GLSL 3.30 lacks of GLSL ES 3.00. Half-float packing came with GLSL 4.20: drivers
    /// that keep strictly to the version (Mesa on Linux) offer it as an extension, and where there
    /// is none (macOS) the two functions are written out, for the normal range the shaders pack.
    const DESKTOP_HEADER: &str = "#version 330
#extension GL_ARB_shading_language_packing : enable
#ifndef GL_ARB_shading_language_packing
uint dui_half(float f) {
    uint bits = floatBitsToUint(f);
    uint sign = (bits >> 16) & 0x8000u;
    int e = int((bits >> 23) & 0xFFu) - 112;
    if (e <= 0) return sign;
    if (e >= 31) return sign | 0x7C00u;
    return sign | (uint(e) << 10) | ((bits >> 13) & 0x3FFu);
}
float dui_unhalf(uint h) {
    uint e = (h >> 10) & 31u;
    if (e == 0u) return 0.0;
    return uintBitsToFloat(((h & 0x8000u) << 16) | ((e + 112u) << 23) | ((h & 0x3FFu) << 13));
}
uint packHalf2x16(vec2 v) { return dui_half(v.x) | (dui_half(v.y) << 16); }
vec2 unpackHalf2x16(uint p) { return vec2(dui_unhalf(p & 0xFFFFu), dui_unhalf(p >> 16)); }
#endif";

    /// A shader in the context's language: WebGL2 and GL ES take the sources as they are, desktop
    /// GL takes them as GLSL 3.30 (the same language there).
    fn source(source: &str, instancing: bool) -> std::borrow::Cow<'_, str> {
        // SAFETY: GL_VERSION is a NUL-terminated string the GL keeps.
        let es = unsafe {
            let version = glGetString(0x1F02);
            version.is_null() || std::ffi::CStr::from_ptr(version.cast()).to_string_lossy().starts_with("OpenGL ES")
        };
        // GL draws equal surfaces of many objects in one call (`DUI_INSTANCING`); Vulkan not yet.
        let version = if es { "#version 300 es" } else { DESKTOP_HEADER };
        let copies = if instancing { "#define DUI_INSTANCING\n" } else { "#define DUI_MAP_UV\n" };
        source.replacen("#version 300 es", &format!("{version}\n{copies}#define DUI_MAX_JOINTS {}\n#define DUI_MORPH", max_joints()), 1).into()
    }

    /// A shader handed to the GL to compile; its status is not asked (asking waits for the compile).
    fn compile(kind: u32, source: &str) -> u32 {
        // Slot programs arrive already prepared (`slot_sources`), with or without the per-copy inputs.
        // (their first lines set the joint count; the plain texts only have it as a fallback further down).
        let prepared = source.lines().take(3).any(|l| l.starts_with("#define DUI_MAX_JOINTS"));
        let source = if prepared { source.into() } else { self::source(source, true) };
        // SAFETY: GL calls on the current context, with valid pointers.
        unsafe {
            let s = glCreateShader(kind);
            let (ptr, len) = (source.as_ptr(), source.len() as i32);
            glShaderSource(s, 1, &ptr, &len);
            glCompileShader(s);
            s
        }
    }

    /// Logs a shader that did not compile.
    fn check(s: u32) -> u32 {
        if let Some(log) = failed(s) {
            fail!("SkiaModel3D shader: {log}");
        }
        s
    }

    /// Why a shader did not compile; `None` when it did.
    fn failed(s: u32) -> Option<String> {
        // SAFETY: as `compile`.
        unsafe {
            let mut ok = 0;
            glGetShaderiv(s, 0x8B81, &mut ok);
            if ok != 0 {
                return None;
            }
            let mut log = vec![0u8; 1024];
            let mut n = 0;
            glGetShaderInfoLog(s, 1024, &mut n, log.as_mut_ptr());
            Some(String::from_utf8_lossy(&log[..n.max(0) as usize]).into_owned())
        }
    }

    fn buffer(target: u32, bytes: &[u8]) -> u32 {
        // SAFETY: as `shader`.
        unsafe {
            let mut b = 0;
            glGenBuffers(1, &mut b);
            glBindBuffer(target, b);
            glBufferData(target, bytes.len() as isize, bytes.as_ptr(), STATIC_DRAW);
            b
        }
    }

    fn bytes<T>(v: &[T]) -> &[u8] {
        // SAFETY: plain f32 / u32 arrays.
        unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
    }

    fn attribute(index: u32, data: &[u8], size: i32) {
        if data.is_empty() {
            return;
        }
        buffer(ARRAY_BUFFER, data);
        // SAFETY: as `shader`; the buffer just bound.
        unsafe {
            glEnableVertexAttribArray(index);
            glVertexAttribPointer(index, size, FLOAT, 0, 0, 0);
        }
    }

    struct Uniforms {
        instanced: i32,
        joint_rows: i32,
        morph_data: i32,
        morph_count: i32,
        morph_weights: i32,
        model: i32,
        view_proj: i32,
        joints: i32,
        color: i32,
        textured: i32,
        texture: i32,
        light: i32,
        rough: i32,
        cut: i32,
        eye: i32,
        look: i32,
        tone: i32,
        exposure: i32,
        hdr: i32,
        before: i32,
        velocity: i32,
        mirror: i32,
        mirror_fade: i32,
        env: i32,
        env_on: i32,
        env_sh: i32,
        env_look: i32,
        env_rough: i32,
        fog: i32,
        fog_color: i32,
        fog_range: i32,
        outline: i32,
        viewport: i32,
        outline_pass: i32,
        params: i32,
        outline_color: i32,
        field: i32,
        pick: i32,
        pick_id: i32,
        /// What a slot declares of: `iMaterialIndex` (the surface's material index), `iMaterialImage`
        /// (its base texture as a child), `iMouse` (per object).
        material: i32,
        material_image: i32,
        material_image_resolution: i32,
        mouse: i32,
        /// The shadow maps a surface reads (`shaders/shadow.glsl`).
        shadow_count: i32,
        shadow_vp: i32,
        shadow_light: i32,
        shadow_bias: i32,
        shadow_soft: i32,
        shadow0: i32,
        shadow1: i32,
        /// The material's maps (`scene::Maps`), on units `MAP_UNIT` and after.
        maps: i32,
        normal_map: i32,
        normal_scale: i32,
        mr_map: i32,
        metal: i32,
        clearcoat: i32,
        anisotropy: i32,
        transmission: i32,
        transmit_map: i32,
        transmit_vp: i32,
        emissive: i32,
        emissive_map: i32,
        occlusion_map: i32,
        occlusion_strength: i32,
    }

    /// The first texture unit of a material's maps: normal, metallic-roughness, emissive, occlusion.
    const MAP_UNIT: u32 = 10;
    /// The environment's panorama (`u_env`) and its rough bands (`u_env_rough`), under the maps
    /// and over the slots' children.
    const ENV_UNIT: u32 = 9;
    pub(super) const ENV_ROUGH_UNIT: u32 = 8;
    /// The units under the environment's, from 1, for the slots' children: their images, then an
    /// empty unit (a child without an image), then `iMaterialImage` when a slot reads it.
    const CHILD_UNITS: u32 = ENV_ROUGH_UNIT - 1;
    // Every fixed unit keeps its own place within GL ES 3's 16 fragment units.
    const _: () = assert!(CHILD_UNITS + 1 == ENV_ROUGH_UNIT && ENV_UNIT == ENV_ROUGH_UNIT + 1 && MAP_UNIT == ENV_UNIT + 1);
    const _: () = assert!(MAP_UNIT + 4 <= SHADOW_UNIT && SHADOW_UNIT + MAX_CASTERS as u32 <= 16);

    /// How many of a slot's `images` get a unit: as many as fit under the environment's units
    /// with the empty one and, when a slot reads `iMaterialImage`, its unit (5, else 6). Glass reserves 1 further unit. The
    /// others read the empty unit, said once in the log.
    pub(super) fn child_images(images: usize, reads_material: bool, glass: bool) -> u32 {
        let fit = CHILD_UNITS - 1 - reads_material as u32 - glass as u32;
        if images as u32 > fit {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                fail!("SkiaModel3D: a shader slot reads {images} images; {fit} fit with OpenGL (iMaterialImage takes one), the others read nothing");
            }
        }
        (images as u32).min(fit)
    }

    /// A surface on the GPU: its vertex array and index count, and those of its levels of detail
    /// (`lod`), uploaded the first time one is drawn.
    type Surface = (u32, i32, std::cell::OnceCell<Vec<(u32, i32)>>);

    /// One model on the GPU: per mesh its surfaces; its textures.
    struct Model {
        morphs: HashMap<(usize,usize),u32>,
        meshes: Vec<Vec<Surface>>,
        textures: Vec<u32>,
    }

    /// The most indices a primitive's level may have to be drawn instanced on ANGLE (Direct3D).
    // ponytail: one cut between the two measured meshes (1700 fine, 9000 slow); measure more GPUs to move it.
    const ANGLE_BATCH_MAX: usize = 4096;

    /// The index count of a primitive's level (0 = the full mesh).
    fn level_count(scene: &Scene, mesh: usize, prim: usize, level: u8) -> usize {
        match scene.lods.of(mesh, prim).get((level as usize).wrapping_sub(1)) {
            Some(l) => l.indices.len(),
            None => scene.meshes[mesh].get(prim).map_or(0, |p| p.indices.len()),
        }
    }

    /// The context is ANGLE on Direct3D (`GL_RENDERER` "ANGLE (... Direct3D11 ...)").
    fn angle_d3d() -> bool {
        thread_local! { static ANGLE: std::cell::OnceCell<bool> = const { std::cell::OnceCell::new() }; }
        ANGLE.with(|a| {
            *a.get_or_init(|| {
                // WebGL masks GL_RENDERER ("WebKit WebGL"): the browser's unmasked renderer
                // (WEBGL_debug_renderer_info) tells ANGLE on Direct3D there, from a context of its own.
                #[cfg(target_os = "emscripten")]
                {
                    unsafe extern "C" {
                        // src/web.c
                        fn dui_add3d_angle_d3d() -> i32;
                    }
                    return unsafe { dui_add3d_angle_d3d() } != 0;
                }
                // SAFETY: GL_RENDERER is a NUL-terminated string the GL keeps.
                #[allow(unreachable_code)]
                let r = unsafe { glGetString(0x1F01) };
                !r.is_null() && unsafe { std::ffi::CStr::from_ptr(r.cast()) }.to_string_lossy().contains("Direct3D")
            })
        })
    }

    /// The vertex array and index count a primitive draws with at its level, uploaded the first time.
    fn level_surface(scene: &Scene, mesh: usize, prim: usize, gl: &Surface, level: u8) -> (u32, i32) {
        let full = (gl.0, gl.1);
        if level == 0 {
            return full;
        }
        let p = &scene.meshes[mesh][prim];
        let made = super::level_now(&gl.2, || scene.lods.of(mesh, prim).iter().map(|l| surface(&l.surface(p))).map(|s| (s.0, s.1)).collect());
        made.and_then(|l| l.get(level as usize - 1)).copied().unwrap_or(full)
    }

    /// A program with SkSL slots, and where its SkSL's inputs are (-1: not declared).
    struct SlotProgram {
        program: u32,
        uniforms: Uniforms,
        size: i32,
        time: i32,
        resolution: i32,
        image_resolution: i32,
        offset: i32,
        /// The app's uniforms the slots declare: name, location, how written (`shaders::kind`),
        /// array length.
        values: Vec<(String, i32, (i32, bool), i32)>,
        /// The `uniform shader` children: name, location.
        children: Vec<(String, i32)>,
        /// An alpha slot: drawn with the blended surfaces.
        blend: bool,
    }

    /// The GL objects of one context: the program and the models uploaded to it.
    struct Context {
        /// The copy of the frame behind seen-through surfaces (`copy_behind`): texture, framebuffer,
        /// size, half float. Made with the context, gone with it.
        behind: std::cell::Cell<(u32, u32, i32, i32, bool)>,
        epoch: u32,
        program: u32,
        uniforms: Uniforms,
        /// The shadow floor's program per filter (`grid` - 1), made the first time a control asks for one.
        ground: [Option<Ground>; 4],
        /// Blob shadows' program (`Blobs`), made the first time a frame has blobs.
        blob: Option<Ground>,
        /// A 1 x 1 compared depth texture on the shadow units when no map is there: a shadow sampler
        /// must always find a depth texture (WebGL refuses the draw otherwise, read or not).
        no_shadow: u32,
        /// Programs with SkSL slots, by their texts; `Err` = why it did not compile.
        fragments: HashMap<(&'static str, bool), Result<SlotProgram, String>>,
        slotted: HashMap<Slots, Result<SlotProgram, String>>,
        // ponytail: a model whose scene is gone keeps its GL objects until the context goes; delete
        // them when apps load and drop many different models.
        models: HashMap<usize, (Weak<Scene>, Rc<Model>)>,
        /// Images put on materials from code (`set_material_image`), by their pixels' address.
        images: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, u32)>,
        /// Models and images only a part of which is on the GPU, by the same keys; an image's texture and next row.
        models_coming: HashMap<usize, super::Coming<Pieces>>,
        images_coming: HashMap<usize, (Weak<(Vec<u8>, u32, u32)>, Option<(u32, u32)>)>,
        /// How slots sample their children, as 2D effects do: linear, no mipmaps, clamped
        /// (a texture shared with a material keeps its own mipmaps and repeat).
        child_sampler: u32,
        /// The 1 x 1 float target of picks (0 = the GL cannot render floats: picks on the CPU).
        pick_target: std::cell::Cell<Option<u32>>,
        /// 1 x 1 textures of material colors, for `iMaterialImage` on surfaces without a texture.
        color_textures: HashMap<[u8; 4], u32>,
        /// Instanced draws: the per-object buffer, the joint rows texture and its height.
        instancing: std::cell::Cell<(u32, u32, i32)>,
        /// Programs being built on the GL worker, off the UI thread.
        building: HashMap<Slots, Building>,
        /// The worker could not make its context current: programs are built in the frame.
        worker_lost: bool,
        /// The bloom passes' programs, made the first time a control draws with bloom.
        post: std::cell::OnceCell<PostPrograms>,
        /// Programs the GL builds while frames go on (`soon`): the post passes', the app's post
        /// shaders by text, the floors' by taps (0 = blobs).
        post_links: RefCell<Vec<Link>>,
        /// How many of `post_links` are linked.
        post_linked: std::cell::Cell<usize>,
        custom_links: RefCell<Vec<(String, bool, Link)>>,
        floor_links: RefCell<HashMap<u8, Link>>,
        /// The last pass with an app's post shader, by its text; `None` = it did not compile.
        post_custom: RefCell<std::collections::VecDeque<(String, bool, Option<Rc<PostProgram>>)>>,
        // ponytail: a panorama's texture stays until the context goes; free it with its image when
        // apps switch between many.
        /// Environment panoramas with their levels, by `EnvData::id`.
        envs: HashMap<u64, (u32, u32)>,
    }

    /// A program built off the UI thread; its uniforms are looked up on the frame's context once
    /// it is linked.
    struct Building {
        job: Job,
        decls: Vec<shaders::Decl>,
    }

    enum Job {
        /// Compiled and linked by the GL worker (`drawnui::GlWorker`), desktop GL.
        Worker { ticket: drawnui::GlTicket, result: std::sync::Arc<std::sync::Mutex<Option<Result<u32, String>>>> },
        /// Handed to the browser, which compiles it in its GPU process; asked whether it is done
        /// with KHR_parallel_shader_compile, which never waits.
        Parallel { program: u32, vs: u32, fs: u32 },
    }

    impl Job {
        fn finished(&self) -> bool {
            match self {
                Job::Worker { ticket, .. } => ticket.is_done() || ticket.is_lost(),
                Job::Parallel { program, .. } => {
                    let mut done = 0;
                    // SAFETY: as `compile`; COMPLETION_STATUS_KHR never blocks.
                    unsafe { glGetProgramiv(*program, 0x91B1, &mut done) };
                    done != 0
                }
            }
        }
    }

    /// The GL compiles programs on its own threads and tells when one is linked without waiting
    /// for it (KHR / ARB_parallel_shader_compile): browsers, and desktop drivers that have it.
    fn parallel_compile() -> bool {
        has_extension("parallel_shader_compile")
    }

    /// The context has an extension whose name contains `part`. Read once (GL 3 / ES 3 / WebGL2
    /// list them one by one: a core profile answers GL_EXTENSIONS as one string with nothing).
    fn has_extension(part: &str) -> bool {
        thread_local! {
            static LIST: std::cell::OnceCell<Vec<String>> = const { std::cell::OnceCell::new() };
        }
        LIST.with(|list| {
            list.get_or_init(|| {
                // SAFETY: as `shader`; each name is a NUL-terminated string the GL keeps.
                unsafe {
                    let mut n = 0;
                    glGetIntegerv(0x821D, &mut n); // NUM_EXTENSIONS
                    (0..n.max(0) as u32)
                        .filter_map(|i| {
                            let name = glGetStringi(0x1F03, i);
                            (!name.is_null()).then(|| std::ffi::CStr::from_ptr(name.cast()).to_string_lossy().into_owned())
                        })
                        .collect()
                }
            })
            .iter()
            .any(|name| name.contains(part))
        })
    }

    thread_local! {
        /// See `super::waiting`.
        pub(super) static WAITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    thread_local! {
        static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
    }

    thread_local! {
        /// The program handed to the GL early (`start_program`), with its two shaders.
        static STARTED: std::cell::Cell<Option<(u32, u32, u32)>> = const { std::cell::Cell::new(None) };
    }

    /// Hands the program to the GL to compile and link, without waiting: the browser compiles it
    /// in its GPU process while the page loads, and the first 3D frame only collects it (on Chrome
    /// for Windows the link takes about 180 ms). Called when a 3D control gets its properties,
    /// before anything is laid out; nothing when the program is there or started.
    pub(in super::super) fn start_program() {
        // Desktop: the functions come with the first draw, and a desktop GL compiles in the call.
        #[cfg(not(target_os = "emscripten"))]
        if API.get().is_none() {
            return;
        }
        // The browser: no WebGL context before the first frame (an app's `prepare_shaders` in `run`).
        #[cfg(target_os = "emscripten")]
        {
            unsafe extern "C" {
                fn emscripten_webgl_get_current_context() -> usize;
            }
            // SAFETY: asks which context is current; changes nothing.
            if unsafe { emscripten_webgl_get_current_context() } == 0 {
                return;
            }
        }
        if CONTEXT.with_borrow(|c| c.is_some()) || STARTED.get().is_some() {
            return;
        }
        // SAFETY: as `compile`; creating, compiling and linking change no binding.
        unsafe {
            let (vs, fs) = (compile(0x8B31, VS), compile(0x8B30, &without_mirror(FS)));
            let program = glCreateProgram();
            glAttachShader(program, vs);
            glAttachShader(program, fs);
            glLinkProgram(program);
            STARTED.set(Some((program, vs, fs)));
        }
    }

    fn program() -> (u32, Uniforms) {
        // SAFETY: as `compile`.
        unsafe {
            let (program, vs, fs) = STARTED.take().unwrap_or_else(|| {
                let (vs, fs) = (compile(0x8B31, VS), compile(0x8B30, &without_mirror(FS)));
                let program = glCreateProgram();
                glAttachShader(program, vs);
                glAttachShader(program, fs);
                glLinkProgram(program);
                (program, vs, fs)
            });
            check(vs);
            check(fs);
            let mut ok = 0;
            glGetProgramiv(program, 0x8B82, &mut ok);
            if ok == 0 {
                let mut l = vec![0u8; 2048];
                let mut n = 0;
                glGetProgramInfoLog(program, 2048, &mut n, l.as_mut_ptr());
                fail!("SkiaModel3D: the shader program did not link: {}", String::from_utf8_lossy(&l[..n.max(0) as usize]));
            }
            (program, uniforms(program))
        }
    }

    fn location(program: u32, name: &str) -> i32 {
        // SAFETY: as `compile`; a NUL-terminated name.
        unsafe { glGetUniformLocation(program, format!("{name}\0").as_ptr()) }
    }

    fn uniforms(program: u32) -> Uniforms {
        let loc = |name: &str| location(program, name);
        {
            Uniforms {
                instanced: loc("u_instanced"),
                joint_rows: loc("u_joint_rows"),
                morph_data: loc("u_morph_data"),
                morph_count: loc("u_morph_count"),
                morph_weights: loc("u_morph_weights[0]"),
                model: loc("u_model"),
                view_proj: loc("u_view_proj"),
                joints: loc("u_joints"),
                color: loc("u_color"),
                textured: loc("u_textured"),
                texture: loc("u_texture"),
                light: loc("u_light"),
                rough: loc("u_rough"),
                cut: loc("u_cut"),
                eye: loc("u_eye"),
                look: loc("u_look"),
                tone: loc("u_tone"),
                exposure: loc("u_exposure"),
                hdr: loc("u_hdr"),
                before: loc("u_before"),
                velocity: loc("u_velocity"),
                mirror: loc("u_mirror"),
                mirror_fade: loc("u_mirror_fade"),
                env: loc("u_env"),
                env_on: loc("u_env_on"),
                env_sh: loc("u_env_sh"),
                env_look: loc("u_env_look"),
                env_rough: loc("u_env_rough"),
                fog: loc("u_fog"),
                fog_color: loc("u_fog_color"),
                fog_range: loc("u_fog_range"),
                outline: loc("u_outline"),
                viewport: loc("u_viewport"),
                outline_pass: loc("u_outline_pass"),
                params: loc("u_params"),
                outline_color: loc("u_outline_color"),
                // GL builds take its place per copy when instanced (`DUI_INSTANCING`).
                field: loc("u_field_one"),
                pick: loc("u_pick"),
                pick_id: loc("u_pick_id"),
                material: loc("iMaterialIndex"),
                material_image: loc("iMaterialImage"),
                material_image_resolution: loc("iMaterialImageResolution"),
                mouse: loc("iMouse"),
                shadow_count: loc("u_shadow_count"),
                shadow_vp: loc("u_shadow_vp"),
                shadow_light: loc("u_shadow_light"),
                shadow_bias: loc("u_shadow_bias"),
                shadow_soft: loc("u_shadow_soft"),
                shadow0: loc("u_shadow0"),
                shadow1: loc("u_shadow1"),
                maps: loc("u_maps"),
                normal_map: loc("u_normal_map"),
                normal_scale: loc("u_normal_scale"),
                mr_map: loc("u_mr_map"),
                metal: loc("u_metal"),
                clearcoat: loc("u_clearcoat"),
                anisotropy: loc("u_anisotropy"),
                transmission: loc("u_transmission"),
                transmit_map: loc("u_transmit_map"),
                transmit_vp: loc("u_transmit_vp"),
                emissive: loc("u_emissive"),
                emissive_map: loc("u_emissive_map"),
                occlusion_map: loc("u_occlusion_map"),
                occlusion_strength: loc("u_occlusion_strength"),
            }
        }
    }

    /// The program with these SkSL slots, compiled and linked now; `Err` = the GL's log.
    /// The vertex and fragment sources of these slots, in the context's language, and the uniforms
    /// they declare.
    fn slot_sources(slots: &Slots) -> (String, String, Vec<shaders::Decl>) {
        let (vs, fs, decls) = slot_texts(slots);
        let fs = if slots.4 & super::MIRROR_VARIANT != 0 { fs } else { without_mirror(&fs) };
        let fs = if slots.4 & super::DEPTH_VARIANT != 0 { without_color(&fs) } else { fs };
        let fs = if slots.4 & super::MOVES_VARIANT != 0 { moves_only(&fs) } else { fs };
        let instancing = slots.4 & super::NOINST_VARIANT == 0;
        (source(&vs, instancing).into_owned(), source(&fs, instancing).into_owned(), decls)
    }


    /// `fs` without the mirror floor's fade and cut (`main_fs.glsl`): for every pass but the mirror's.
    fn without_mirror(fs: &str) -> String {
        fs.replacen("if (u_mirror_fade.x > 0.0)", "if (false)", 1)
    }

    /// `fs` declaring no color target (`DEPTH_VARIANT`).
    fn without_color(fs: &str) -> String {
        fs.replacen("layout(location=0) out vec4 o_color;", "vec4 o_color;", 1).replacen("layout(location=1) out vec4 o_velocity;", "vec4 o_velocity;", 1)
    }

    /// `fs` writing the second image alone (`MOVES_VARIANT`). Cut surfaces keep their holes; the
    /// compiler drops what comes after.
    pub(super) fn moves_only(fs: &str) -> String {
        fs.replacen("layout(location=0) out vec4 o_color;", "vec4 o_color;", 1)
            .replacen("layout(location=1) out vec4 o_velocity;", "layout(location=0) out vec4 o_velocity;", 1)
            .replacen("if (u_pick == 3) { o_color = vec4(0.0); return; }", "o_color = vec4(0.0); return;", 1)
    }

    /// The GL ES vertex and fragment texts of these slots (none: the plain program), and the
    /// uniforms the slots declare. The Vulkan path draws from the same texts.
    pub(super) fn slot_texts(slots: &Slots) -> (String, String, Vec<shaders::Decl>) {
        let stage = |list: &[Slot]| list.iter().filter_map(|&s| Some((s, &**slots.get(s)?))).collect::<Vec<_>>();
        let mut decls = Vec::new();
        let vs = with_slots(VS, &stage(&[Slot::Movement]), false, false, slots.3, &mut decls);
        let fs = with_slots(FS, &stage(&[Slot::Color, Slot::Alpha, Slot::Normal, Slot::Glow]), slots.1, slots.2, false, &mut decls);
        // The shadow maps it reads, before the shadow code (`shaders/shadow.glsl`).
        let (vs, fs) = match slots.4 & !(super::MIRROR_VARIANT | super::NOINST_VARIANT | super::DEPTH_VARIANT | super::MOVES_VARIANT | super::SHADOW_GRID_BITS) {
            0 => (vs, fs),
            n => {
                let grid = ((slots.4 & super::SHADOW_GRID_BITS) >> 4) + 1;
                let define = format!("#version 300 es\n#define DUI_SHADOWS {n}\n{}", if n > 1 { "#define DUI_SHADOWS_2\n" } else { "" });
                (vs.replacen("#version 300 es\n", &define, 1), fs.replacen("#version 300 es\n", &(define + &super::shadow_grid_defines(grid)), 1))
            }
        };
        (vs, fs, decls)
    }

    /// The shadow floor's fragment text (`GROUND_FS`) with `grid` taps per side.
    pub(super) fn ground_fs(grid: u8) -> String {
        GROUND_FS.replacen("#version 300 es\n", &format!("#version 300 es\n{}", super::shadow_grid_defines(grid)), 1)
    }

    /// The program of these slots, built on the frame's context now.
    fn slot_program(slots: &Slots, fragment: Option<&str>) -> Result<SlotProgram, String> {
        let (vs_source, fs_source, decls) = slot_sources(slots);
        // SAFETY: as `compile`.
        unsafe {
            let (vs, fs) = (compile(0x8B31, &vs_source), compile(0x8B30, fragment.unwrap_or(&fs_source)));
            let program = glCreateProgram();
            glAttachShader(program, vs);
            glAttachShader(program, fs);
            glLinkProgram(program);
            let mut ok = 0;
            glGetProgramiv(program, 0x8B82, &mut ok);
            if let Some(log) = failed(vs).or_else(|| failed(fs)).or_else(|| (ok == 0).then(|| "the slots' program did not link".to_string())) {
                fail!("SkiaModel3D SkSL: {log}");
                return Err(log);
            }
            Ok(slot_finish(program, &decls, slots))
        }
    }

    /// A linked program of these slots (of this context's share group), with its uniforms looked
    /// up on the frame's context.
    fn slot_finish(program: u32, decls: &[shaders::Decl], slots: &Slots) -> SlotProgram {
        {
            let loc = |name: &str| location(program, name);
            const STANDARD: [&str; 10] = ["iTime", "iResolution", "iImageResolution", "iOffset", "iMouse", "iPosition", "iNormal", "iViewDirection", "iMaterialIndex", "iMaterialImageResolution"];
            let values = decls
                .iter()
                .filter(|d| !STANDARD.contains(&d.name.as_str()))
                .filter_map(|d| Some((d.name.clone(), loc(&d.name), shaders::kind(&d.ty)?, d.array.trim_matches(['[', ']']).parse().unwrap_or(1))))
                .collect();
            let children = decls.iter().filter(|d| d.ty == "shader").map(|d| (d.name.clone(), loc(&d.name))).collect();
            SlotProgram {
                uniforms: uniforms(program),
                size: loc("u_shader_size"),
                time: loc("iTime"),
                resolution: loc("iResolution"),
                image_resolution: loc("iImageResolution"),
                offset: loc("iOffset"),
                values,
                children,
                blend: slots.get(Slot::Alpha).is_some(),
                program,
            }
        }
    }

    /// Hands the program of these slots to the GL worker; false when there is none to take it.
    fn submit(gpu: &Gpu, context: &mut Context, slots: &Slots) -> bool {
        if parallel_compile() {
            let (vs, fs, decls) = slot_sources(slots);
            // SAFETY: as `compile`; nothing here waits for the compiler.
            let job = unsafe {
                let (vs, fs) = (compile(0x8B31, &vs), compile(0x8B30, &fs));
                let program = glCreateProgram();
                glAttachShader(program, vs);
                glAttachShader(program, fs);
                glLinkProgram(program);
                Job::Parallel { program, vs, fs }
            };
            context.building.insert(slots.clone(), Building { job, decls });
            return true;
        }
        if context.worker_lost {
            return false;
        }
        let Some(worker) = gpu.gl_worker() else { return false };
        if worker.epoch() != gpu.epoch() {
            return false;
        }
        let (vs, fs, decls) = slot_sources(slots);
        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let out = result.clone();
        let ticket = worker.submit(move |load| {
            let built = build_on_worker(load, &vs, &fs);
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(built);
        });
        context.building.insert(slots.clone(), Building { job: Job::Worker { ticket, result }, decls });
        true
    }

    /// On the worker's context: compiles and links, and waits for both there, off the UI thread.
    fn build_on_worker(load: drawnui::GlLoad<'_>, vs: &str, fs: &str) -> Result<u32, String> {
        macro_rules! gl {
            ($name:literal: $ty:ty) => {{
                let at = load($name);
                if at.is_null() {
                    return Err(concat!($name, " is missing").to_string());
                }
                // SAFETY: the worker context's function of that name, with this signature.
                unsafe { std::mem::transmute::<*const std::ffi::c_void, $ty>(at) }
            }};
        }
        let create_shader = gl!("glCreateShader": unsafe extern "system" fn(u32) -> u32);
        let shader_source = gl!("glShaderSource": unsafe extern "system" fn(u32, i32, *const *const u8, *const i32));
        let compile_shader = gl!("glCompileShader": unsafe extern "system" fn(u32));
        let shader_iv = gl!("glGetShaderiv": unsafe extern "system" fn(u32, u32, *mut i32));
        let shader_log = gl!("glGetShaderInfoLog": unsafe extern "system" fn(u32, i32, *mut i32, *mut u8));
        let create_program = gl!("glCreateProgram": unsafe extern "system" fn() -> u32);
        let attach = gl!("glAttachShader": unsafe extern "system" fn(u32, u32));
        let link = gl!("glLinkProgram": unsafe extern "system" fn(u32));
        let program_iv = gl!("glGetProgramiv": unsafe extern "system" fn(u32, u32, *mut i32));
        // SAFETY: GL calls on the worker's current context, with valid pointers.
        unsafe {
            let shader = |kind: u32, text: &str| {
                let s = create_shader(kind);
                let (ptr, len) = (text.as_ptr(), text.len() as i32);
                shader_source(s, 1, &ptr, &len);
                compile_shader(s);
                s
            };
            let failed = |s: u32| {
                let mut ok = 0;
                shader_iv(s, 0x8B81, &mut ok);
                (ok == 0).then(|| {
                    let mut log = vec![0u8; 1024];
                    let mut n = 0;
                    shader_log(s, 1024, &mut n, log.as_mut_ptr());
                    String::from_utf8_lossy(&log[..n.max(0) as usize]).into_owned()
                })
            };
            let (v, f) = (shader(0x8B31, vs), shader(0x8B30, fs));
            let program = create_program();
            attach(program, v);
            attach(program, f);
            link(program);
            let mut ok = 0;
            program_iv(program, 0x8B82, &mut ok);
            match failed(v).or_else(|| failed(f)).or_else(|| (ok == 0).then(|| "the slots' program did not link".to_string())) {
                Some(log) => Err(log),
                None => Ok(program),
            }
        }
    }

    /// Programs the worker finished become the context's; a lost worker hands its programs back
    /// to the frame.
    fn poll_building(context: &mut Context, epoch: u32) {
        let finished: Vec<Slots> = context.building.iter().filter(|(_, b)| b.job.finished()).map(|(s, _)| s.clone()).collect();
        for slots in finished {
            if soon() && !super::upload_left() {
                break;
            }
            let Some(b) = context.building.remove(&slots) else { continue };
            let built = match b.job {
                Job::Worker { ticket, .. } if ticket.is_lost() => {
                    context.worker_lost = true;
                    continue;
                }
                Job::Worker { ticket, .. } if ticket.epoch() != epoch => continue,
                Job::Worker { result, .. } => result.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_else(|| Err("the GL worker built nothing".to_string())),
                Job::Parallel { program, vs, fs } => {
                    let mut ok = 0;
                    // SAFETY: as `compile`; the browser finished compiling and linking.
                    unsafe { glGetProgramiv(program, 0x8B82, &mut ok) };
                    match failed(vs).or_else(|| failed(fs)).or_else(|| (ok == 0).then(|| "the slots' program did not link".to_string())) {
                        Some(log) => Err(log),
                        None => Ok(program),
                    }
                }
            };
            let program = built.map(|p| slot_finish(p, &b.decls, &slots));
            if let Err(log) = &program {
                fail!("SkiaModel3D SkSL: {log}");
            }
            context.slotted.insert(slots, program);
            super::upload_done();
        }
    }

    /// The program of these slots asked for: on the GL worker when there is one, else built now.
    /// False = this frame has no time left for it (`soon`).
    fn request_slots(gpu: &Gpu, context: &mut Context, slots: &Slots) -> bool {
        let asked = request_one(gpu, context, slots);
        // Each program comes with its twin for surfaces drawn one at a time, built ahead with it.
        asked & (slots.4 & super::NOINST_VARIANT != 0
            || request_one(gpu, context, &Slots(slots.0.clone(), slots.1, slots.2, slots.3, slots.4 | super::NOINST_VARIANT)))
    }

    fn request_one(gpu: &Gpu, context: &mut Context, slots: &Slots) -> bool {
        if slots.is_empty() || context.slotted.contains_key(slots) || context.building.contains_key(slots) {
            return true;
        }
        // Its text and handing it over take a few milliseconds.
        let soon = soon();
        if soon && (!super::upload_left() || context.building.len() + waiting_passes(context) >= AT_ONCE) {
            return false;
        }
        if !submit(gpu, context, slots) {
            ensure_slots(context, slots);
        }
        super::upload_done();
        true
    }

    /// The context's GL objects, made at its first use (a new context after a GPU reset).
    /// The shadow floor's program (`GROUND_VS`, `GROUND_FS`) and its four corners' buffer.
    struct Ground {
        program: u32,
        uniforms: Uniforms,
        to_world: i32,
        darkness: i32,
        vao: u32,
        vbo: u32,
    }

    /// The bloom passes (`bloom_passes`): a triangle over the whole frame, made from the vertex
    /// index (no buffer), and three fragment programs with their uniforms.
    struct PostPrograms {
        vao: u32,
        down: (u32, [i32; 3]),
        up: (u32, [i32; 5]),
        last: (u32, [i32; 20]),
        dof: (u32, [i32; 5]),
        shafts: (u32, [i32; 8]),
        blur: (u32, [i32; 6]),
        ao: (u32, [i32; 5]),
        ao_blur: (u32, [i32; 3]),
        tiles: (u32, [i32; 6]),
        near: (u32, [i32; 1]),
        env: (u32, [i32; 6]),
        depth: (u32, [i32; 1]),
    }

    /// The depth buffer written as the surfaces write it (`DEPTH_OUT`, main_fs.glsl).
    const POST_DEPTH_FS: &str = "#version 300 es
precision highp float;
uniform highp sampler2D u_depth;
out vec4 o_color;
void main() {
    float far = 1.0 - texelFetch(u_depth, ivec2(gl_FragCoord.xy), 0).r;
    float far_hi = unpackHalf2x16(packHalf2x16(vec2(far, 0.0)) & 0xFFFCu).x;
    o_color = vec4(far_hi, far_hi > 0.0 ? (far - far_hi) / far_hi * 256.0 : 0.0, 0.0, 1.0);
}";


    /// A level of the chain from the one twice its size. The first (u_threshold >= 0) reads the
    /// full-size scene: 4 linear reads (a 4 x 4 box), the bright parts only, as the prefilter of
    /// Unity URP and Unreal mobile. The others: 13 reads, as Jimenez's downsample (Call of Duty,
    /// SIGGRAPH 2014).
    pub(super) const POST_DOWN_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_down_fs.glsl"));

    /// A level's glow: its own bright parts plus the smaller level's glow spread over it (a 3 x 3
    /// tent), each times its factor.
    pub(super) const POST_UP_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_up_fs.glsl"));


    /// Motion blur, 1: the largest move (pixels, times the shutter, at most a tile) in each block
    /// of `u_tile` x `u_tile` source pixels, read every `u_step`: first the velocity image into
    /// blocks of 8 (every other pixel), then those into tiles of 32. Two small steps keep many
    /// fragments at work; one step of 256 reads per tile left a phone's GPU mostly waiting.
    pub(super) const POST_TILES_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_tiles_fs.glsl"));

    /// Motion blur, 2: the largest move among a tile and its 8 neighbours.
    pub(super) const POST_NEAR_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_near_fs.glsl"));

    /// The environment behind the scene on Vulkan, drawn as the shadow floor is (four corners,
    /// `a_pos` in clip space, at the far end of the depth range).
    #[cfg(any(target_os = "android", test))]
    pub(super) const ENV_BACKGROUND_VS: &str = include_str!(concat!(env!("OUT_DIR"), "/env_background_vs.glsl"));

    /// The environment behind the scene: the panorama along each pixel's ray (`u_inverse` = clip to
    /// world), as the surfaces show light: linear in the half-float frame, else tone mapped and sRGB.
    pub(super) const ENV_BACKGROUND_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/env_background_fs.glsl"));

    /// Motion blur, 3, at half size: the scene read at `u_samples` points along the neighbourhood's
    /// largest move,
    /// each weighted by whether its own move reaches this pixel or this pixel's move reaches it
    /// (McGuire et al., "A Reconstruction Filter for Plausible Motion Blur", 2012, without depth):
    /// a moving ball smears over the still floor next to it, the floor does not smear over the ball.
    pub(super) const POST_BLUR_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_blur_fs.glsl"));

    /// Ambient occlusion, 1, at half size: the light reaching each pixel from the depth around it
    /// (scalable ambient obscurance), with its distance for the blur.
    pub(super) const POST_AO_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_ao_fs.glsl"));

    /// Ambient occlusion, 2: blurred over the 4 x 4 pattern, within one surface.
    pub(super) const POST_AO_BLUR_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_ao_blur_fs.glsl"));

    /// Light shafts at a quarter of the size: the sun's light each pixel gathers on its way toward the sun
    /// where nothing is drawn (screen-space light scattering).
    pub(super) const POST_SHAFTS_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_shafts_fs.glsl"));

    /// Depth of field at half size: the scene gathered over each pixel's blur circle (`dof.glsl`).
    pub(super) const POST_DOF_FS: &str = include_str!(concat!(env!("OUT_DIR"), "/post_dof_fs.glsl"));

    /// The last pass's uniforms, in the order `PostPrograms::last` holds them.
    const LAST_NAMES: &[&str] = &["u_scene", "u_bloom", "u_strength", "u_tone", "u_exposure", "u_blur", "u_blurred", "u_near", "u_aa", "u_ao_on", "u_ao", "u_shafts_on", "u_shafts", "u_shafts_color", "u_dof_on", "u_dofed", "u_dof_depth", "u_dof_ba", "u_dof_inverse", "u_dof"];


    type PostProgram = (u32, [i32; 20], SlotProgram, [i32; 2]);

    /// The fragment text of the app's post shader, and the uniforms it declares.
    fn custom_text(text: &str, intermediate: bool) -> (String, Vec<shaders::Decl>) {
        let (fs, decls) = post_last_text(text);
        (if intermediate { fs.replacen("#define DUI_POST", "#define DUI_INTERMEDIATE\n#define DUI_POST", 1) } else { fs }, decls)
    }

    fn post_custom(context: &Context, text: &str, intermediate: bool) -> Option<Rc<PostProgram>> {
        // Programs belong to this GL context. Retain only recent sources, including failures.
        let mut cache = context.post_custom.borrow_mut();
        if let Some(index) = cache.iter().position(|(source, stage, _)| *stage == intermediate && source == text) {
            let entry = cache.remove(index).unwrap();
            let program = entry.2.clone();
            cache.push_front(entry);
            return program;
        }
        let (fs, decls) = custom_text(text, intermediate);
        let mut links = context.custom_links.borrow_mut();
        let asked = links.iter().position(|(source, stage, _)| *stage == intermediate && source == text).map(|at| links.remove(at).2);
        drop(links);
        let Link { program, vs, fs: f } = asked.unwrap_or_else(|| Link::new(POST_VS, &fs));
        check(vs);
        // SAFETY: as `compile`.
        let built = unsafe {
            if let Some(why) = failed(f) {
                glDeleteProgram(program);
                glDeleteShader(vs);
                glDeleteShader(f);
                fail!("SkiaModel3D post shader: {why}");
                None
            } else {
                let mut ok = 0;
                glGetProgramiv(program, 0x8B82, &mut ok);
                for stage in [vs, f] {
                    glDetachShader(program, stage);
                    glDeleteShader(stage);
                }
                if ok == 0 {
                    glDeleteProgram(program);
                    fail!("SkiaModel3D post shader: the program did not link");
                    None
                } else {
                    let locs: [i32; 20] = LAST_NAMES.iter().map(|n| location(program, n)).collect::<Vec<_>>().try_into().expect("20");
                    Some(Rc::new((program, locs, slot_finish(program, &decls, &Slots::default()), [location(program, "u_previous"), location(program, "u_input") ])))
                }
            }
        };
        cache.push_front((text.to_owned(), intermediate, built.clone()));
        if cache.len() > 16 {
            if let Some((_, _, Some(old))) = cache.pop_back() {
                // SAFETY: same active GL context. Previous draws retain their own GL references.
                unsafe { glDeleteProgram(old.0); }
            }
        }
        built
    }

    /// A program handed to the GL: compiling and linking, its status not asked yet.
    #[derive(Clone, Copy)]
    struct Link {
        program: u32,
        vs: u32,
        fs: u32,
    }

    impl Link {
        fn new(vs: &str, fs: &str) -> Self {
            // SAFETY: as `compile`; creating, compiling and linking change no binding.
            unsafe {
                let (vs, fs) = (compile(0x8B31, vs), compile(0x8B30, fs));
                let program = glCreateProgram();
                glAttachShader(program, vs);
                glAttachShader(program, fs);
                glLinkProgram(program);
                Self { program, vs, fs }
            }
        }

        /// Asking for its status will not wait.
        fn ready(&self) -> bool {
            Job::Parallel { program: self.program, vs: self.vs, fs: self.fs }.finished()
        }

        /// The program, its shaders checked; waits for it when it is not `ready`.
        fn end(self) -> u32 {
            check(self.vs);
            check(self.fs);
            self.program
        }
    }

    /// Programs given to the GL at a time. A browser compiles all it is given at once: on Direct3D on
    /// every core, so the page gets no time and stands still; Safari answers nothing until it is through.
    const AT_ONCE: usize = 4;

    /// Frames go on while the GL builds what a control needs (the control keeps its last picture or
    /// shows up once it is there): browsers, and ANGLE, where a build takes long enough to see.
    fn soon() -> bool {
        (cfg!(target_os = "emscripten") || angle_d3d()) && parallel_compile()
    }

    /// The plain program is there, or `program()` will not wait for it.
    fn main_ready(epoch: u32) -> bool {
        CONTEXT.with_borrow_mut(|c| {
            if c.as_ref().is_some_and(|c| c.epoch != epoch) {
                *c = None;
            }
        });
        start_program();
        STARTED.get().is_none_or(|(program, vs, fs)| Link { program, vs, fs }.ready())
    }

    /// The post passes' programs are there, or linked; asks for the next ones while the GL has room
    /// (`AT_ONCE`).
    fn passes_ready(context: &Context) -> bool {
        if context.post.get().is_some() {
            return true;
        }
        let waiting = waiting_passes(context);
        let mut links = context.post_links.borrow_mut();
        let room = AT_ONCE.saturating_sub(context.building.len() + waiting);
        let next = links.len()..(links.len() + room).min(POST_TEXTS.len());
        links.extend(next.map(|n| Link::new(POST_VS, POST_TEXTS[n])));
        waiting == 0 && room > 0 && links.len() == POST_TEXTS.len() && links.last().is_some_and(Link::ready)
    }

    /// Post programs asked for and not linked yet. They are built in order: only the oldest is asked
    /// about, each question is a wait of its own in some browsers.
    fn waiting_passes(context: &Context) -> usize {
        let links = context.post_links.borrow();
        let mut linked = context.post_linked.get().min(links.len());
        while linked < links.len() && links[linked].ready() {
            linked += 1;
        }
        context.post_linked.set(linked);
        links.len() - linked
    }

    /// The same for the app's post shader `text`.
    fn custom_ready(context: &Context, text: &str, intermediate: bool) -> bool {
        if context.post_custom.borrow().iter().any(|(source, stage, _)| *stage == intermediate && source == text) {
            return true;
        }
        let mut links = context.custom_links.borrow_mut();
        if !links.iter().any(|(source, stage, _)| *stage == intermediate && source == text) {
            // Texts changed again before they were drawn: not more than a few chains of them.
            if links.len() >= 32 {
                let (_, _, old) = links.remove(0);
                // SAFETY: as `compile`; nothing draws with it.
                unsafe {
                    glDeleteProgram(old.program);
                    glDeleteShader(old.vs);
                    glDeleteShader(old.fs);
                }
            }
            links.push((text.to_owned(), intermediate, Link::new(POST_VS, &custom_text(text, intermediate).0)));
        }
        links.iter().find(|(source, stage, _)| *stage == intermediate && source == text).is_some_and(|l| l.2.ready())
    }

    /// The floor program `key` (0 = the blobs', else the shadow floor's taps per side) is linked; asks for it.
    fn floor_ready(context: &Context, key: u8) -> bool {
        context.floor_links.borrow_mut().entry(key).or_insert_with(|| if key == 0 { Link::new(BLOB_VS, BLOB_FS) } else { Link::new(GROUND_VS, &ground_fs(key)) }).ready()
    }

    /// In `post_programs`' order.
    const POST_TEXTS: [&str; 12] = [POST_DOWN_FS, POST_UP_FS, POST_LAST_FS, POST_BLUR_FS, POST_TILES_FS, POST_NEAR_FS, ENV_BACKGROUND_FS, POST_AO_FS, POST_AO_BLUR_FS, POST_SHAFTS_FS, POST_DOF_FS, POST_DEPTH_FS];

    fn post_programs(context: &Context) -> PostPrograms {
        // Those not asked for yet are built now.
        let asked = context.post_links.take();
        context.post_linked.set(0);
        let links: [Link; 12] = std::array::from_fn(|n| asked.get(n).copied().unwrap_or_else(|| Link::new(POST_VS, POST_TEXTS[n])));
        let [down, up, last, blur, tiles, near, env, ao, ao_blur, shafts, dof, depth] = links.map(Link::end);
        let locs = |p: u32, names: &[&str]| names.iter().map(|n| location(p, n)).collect::<Vec<_>>();
        let mut vao = 0;
        // SAFETY: as `shader`.
        unsafe { glGenVertexArrays(1, &mut vao) };
        PostPrograms {
            vao,
            down: (down, locs(down, &["u_src", "u_texel", "u_threshold"]).try_into().expect("3")),
            up: (up, locs(up, &["u_small", "u_texel", "u_small_gain", "u_level", "u_level_gain"]).try_into().expect("5")),
            last: (last, locs(last, LAST_NAMES).try_into().expect("20")),
            dof: (dof, locs(dof, &["u_scene", "u_dof_depth", "u_dof_ba", "u_dof_inverse", "u_dof"]).try_into().expect("5")),
            shafts: (shafts, locs(shafts, &["u_depth", "u_ba", "u_sun", "u_disc", "u_aspect", "u_length", "u_pass", "u_src"]).try_into().expect("8")),
            ao: (ao, locs(ao, &["u_depth", "u_inverse", "u_radius", "u_intensity", "u_ba"]).try_into().expect("5")),
            ao_blur: (ao_blur, locs(ao_blur, &["u_ao", "u_apart", "u_dir"]).try_into().expect("3")),
            blur: (blur, locs(blur, &["u_scene", "u_velocity", "u_near", "u_shutter", "u_samples", "u_size"]).try_into().expect("6")),
            tiles: (tiles, locs(tiles, &["u_velocity", "u_scale", "u_size", "u_tile", "u_step", "u_max"]).try_into().expect("6")),
            near: (near, locs(near, &["u_tiles"]).try_into().expect("1")),
            env: (env, locs(env, &["u_env", "u_env_look", "u_inverse", "u_hdr", "u_tone", "u_exposure"]).try_into().expect("6")),
            depth: (depth, locs(depth, &["u_depth"]).try_into().expect("1")),
        }
    }

    /// After the scene is drawn into `p.frame` (resolved): motion blur along the velocity image, the
    /// glow's chain down and back up, then the scene plus its glow, tone mapped, into `output`.
    /// `aa`: smooth the edges in the last pass (the scene drawn without multisampling).
    /// `ao`: ambient occlusion, its radius in world units and clip space to world.
    fn post_passes(context: &Context, p: &Post, bloom: Option<crate::Bloom>, blur: Option<crate::MotionBlur>, ao: Option<(crate::AmbientOcclusion, f32, Mat4)>, shafts: Option<super::Shafts>, dof: Option<(crate::DepthOfField, Mat4)>, mut custom: Option<(Rc<PostProgram>, &Shaders, Mat4)>, chain: Option<&crate::PostChain3D>, tone: (crate::ToneMapping, f32), output: u32, aa: bool) {
        let pp = context.post.get_or_init(|| post_programs(context));
        // Without bloom: no chain, the last pass adds no glow.
        let n = if bloom.is_some() { p.down.len() } else { 0 };
        let bloom = bloom.unwrap_or(crate::Bloom { strength: 0.0, ..Default::default() });
        let radius = bloom.radius.clamp(0.0, 1.0);
        let factor = |i: usize| {
            let f = BLOOM_FACTORS[i];
            f + (1.2 - 2.0 * f) * radius
        };
        let texel = |s: ISize| [1.0 / s.width as f32, 1.0 / s.height as f32];
        // SAFETY: as `shader`; the frames and textures belong to this target, and units 0 and 1
        // are left with no texture and no sampler.
        unsafe {
            glDisable(DEPTH_TEST);
            glDisable(CULL_FACE);
            glDisable(BLEND);
            glBindVertexArray(pp.vao);
            for unit in 0..8 {
                unbind_sampler(unit);
            }
            let draw_into = |l: &Level| {
                glBindFramebuffer(FRAMEBUFFER, l.frame);
                glViewport(0, 0, l.size.width, l.size.height);
            };
            let bind = |unit: u32, texture: u32| {
                glActiveTexture(TEXTURE0 + unit);
                glBindTexture(TEXTURE_2D, texture);
            };
            if p.from_depth.0 != 0 && p.motion.is_none() {
                let (prog, [depth]) = pp.depth;
                glUseProgram(prog);
                glBindFramebuffer(FRAMEBUFFER, p.from_depth.2);
                glViewport(0, 0, p.size.width, p.size.height);
                bind(0, p.from_depth.1);
                glUniform1i(depth, 0);
                glDrawArrays(TRIANGLES, 0, 3);
            }
            // Motion blur: the blurred scene (half size) and the tiles' moves the last pass picks by.
            let blurred = match (blur, p.motion) {
                (Some(blur), Some(m)) => {
                    let shutter_scale = blur.shutter.clamp(0.0, 2.0);
                    let size = [p.size.width as f32, p.size.height as f32];
                    // The largest move in each tile, then in each tile's neighbourhood.
                    let (prog, [vel, scale, from_size, tile, step, max]) = pp.tiles;
                    timer_pass("blur tiles");
                    glUseProgram(prog);
                    glUniform1i(vel, 0);
                    glUniform1f(max, BLUR_TILE as f32);
                    for (into, from, from_px, side, every, factor) in [
                        (&m.blocks, p.second, p.size, BLUR_BLOCK, 2, [size[0] * shutter_scale, size[1] * shutter_scale]),
                        (&m.tiles, m.blocks.texture, m.blocks.size, BLUR_TILE / BLUR_BLOCK, 1, [1.0, 1.0]),
                    ] {
                        draw_into(into);
                        bind(0, from);
                        glUniform2f(scale, factor[0], factor[1]);
                        glUniform2f(from_size, from_px.width as f32, from_px.height as f32);
                        glUniform1i(tile, side);
                        glUniform1i(step, every);
                        glDrawArrays(TRIANGLES, 0, 3);
                    }
                    let (prog, [tiles]) = pp.near;
                    timer_pass("blur near");
                    glUseProgram(prog);
                    draw_into(&m.near);
                    bind(0, m.tiles.texture);
                    glUniform1i(tiles, 0);
                    glDrawArrays(TRIANGLES, 0, 3);
                    let (prog, [scene, vel, near, shutter, samples, full]) = pp.blur;
                    timer_pass("blur gather");
                    glUseProgram(prog);
                    draw_into(&m.blurred);
                    bind(0, p.color);
                    bind(1, p.second);
                    bind(2, m.near.texture);
                    glUniform1i(scene, 0);
                    glUniform1i(vel, 1);
                    glUniform1i(near, 2);
                    glUniform1f(shutter, shutter_scale);
                    glUniform1i(samples, blur.samples.clamp(2, 32) as i32);
                    glUniform2f(full, size[0], size[1]);
                    glDrawArrays(TRIANGLES, 0, 3);
                    bind(2, 0);
                    glActiveTexture(TEXTURE0);
                    Some((m.blurred.texture, m.near.texture))
                }
                _ => None,
            };
            // Ambient occlusion: the light reaching each pixel at half size, then blurred.
            let occlusion = match (ao, p.ao) {
                (Some((a, radius, inverse)), Some((raw, blurred))) if p.second != 0 => {
                    let radius = radius.max(1e-6);
                    let (prog, [depth, inverse_at, radius_at, intensity, ba]) = pp.ao;
                    timer_pass("ao");
                    glUseProgram(prog);
                    draw_into(&raw);
                    bind(0, p.second);
                    glUniform1i(ba, p.motion.is_some() as i32);
                    glUniform1i(depth, 0);
                    glUniformMatrix4fv(inverse_at, 1, 0, inverse.to_cols_array().as_ptr());
                    glUniform1f(radius_at, radius);
                    glUniform1f(intensity, a.intensity.max(0.0));
                    glDrawArrays(TRIANGLES, 0, 3);
                    // Along the rows into `blurred`, then along its columns back into `raw`.
                    let (prog, [src, apart, dir]) = pp.ao_blur;
                    timer_pass("ao blur");
                    glUseProgram(prog);
                    glUniform1i(src, 0);
                    glUniform1f(apart, radius * 0.5);
                    for (from, into, d) in [(&raw, &blurred, [1.0, 0.0]), (&blurred, &raw, [0.0, 1.0])] {
                        draw_into(into);
                        bind(0, from.texture);
                        glUniform2f(dir, d[0], d[1]);
                        glDrawArrays(TRIANGLES, 0, 3);
                    }
                    Some(raw.texture)
                }
                _ => None,
            };
            // Light shafts: the sun's light through the gaps, at a quarter of the size.
            let rays = match (shafts, p.shafts) {
                (Some(s), Some((raw, smooth))) if s.seen && p.second != 0 => {
                    let (prog, [depth, ba, sun, disc, aspect, length, pass, src]) = pp.shafts;
                    timer_pass("shafts");
                    glUseProgram(prog);
                    glUniform1i(depth, 0);
                    glUniform1i(src, 1);
                    glUniform1i(ba, p.motion.is_some() as i32);
                    glUniform2f(sun, s.sun[0], s.sun[1]);
                    glUniform1f(disc, s.disc);
                    glUniform1f(aspect, p.size.width as f32 / p.size.height.max(1) as f32);
                    glUniform1f(length, s.length);
                    // The sky's light along each ray, then smoothed along it.
                    draw_into(&raw);
                    bind(0, p.second);
                    glUniform1i(pass, 0);
                    glDrawArrays(TRIANGLES, 0, 3);
                    draw_into(&smooth);
                    bind(1, raw.texture);
                    glUniform1i(pass, 1);
                    glDrawArrays(TRIANGLES, 0, 3);
                    bind(1, 0);
                    Some((smooth.texture, s.color))
                }
                _ => None,
            };
            // Depth of field: the scene gathered over each pixel's blur circle, at half size.
            let dof_values = dof.map(|(d, inverse)| (inverse, [d.focus_distance.max(0.0), d.focus_range.max(0.0), d.aperture.max(0.0), d.max_blur.max(0.0)]));
            let dofed = match (dof_values, p.dof) {
                (Some((inverse, values)), Some(half)) if p.second != 0 => {
                    let (prog, [scene, depth, ba, inverse_at, values_at]) = pp.dof;
                    timer_pass("dof");
                    glUseProgram(prog);
                    draw_into(&half);
                    bind(0, p.color);
                    bind(1, p.second);
                    glUniform1i(scene, 0);
                    glUniform1i(depth, 1);
                    glUniform1i(ba, p.motion.is_some() as i32);
                    glUniformMatrix4fv(inverse_at, 1, 0, inverse.to_cols_array().as_ptr());
                    glUniform4fv(values_at, 1, values.as_ptr());
                    glDrawArrays(TRIANGLES, 0, 3);
                    bind(1, 0);
                    Some(half.texture)
                }
                _ => None,
            };
            // The glow reads the scene as drawn.
            let scene_color = p.color;
            if n >= 2 {
                let (prog, [src, tex, threshold]) = pp.down;
                glUseProgram(prog);
                glUniform1i(src, 0);
                for (i, l) in p.down.iter().enumerate() {
                    let (from, size) = if i == 0 { (scene_color, p.size) } else { (p.down[i - 1].texture, p.down[i - 1].size) };
                    timer_pass(if i == 0 { "bloom bright" } else { "bloom down" });
                    draw_into(l);
                    bind(0, from);
                    let t = texel(size);
                    glUniform2f(tex, t[0], t[1]);
                    glUniform1f(threshold, if i == 0 { bloom.threshold.max(0.0) } else { -1.0 });
                    glDrawArrays(TRIANGLES, 0, 3);
                }
                let (prog, [small, tex, small_gain, level, level_gain]) = pp.up;
                glUseProgram(prog);
                glUniform1i(small, 0);
                glUniform1i(level, 1);
                for i in (0..n - 1).rev() {
                    // The smallest level's own bright parts, or the glow gathered below this level.
                    let (from, gain) = if i == n - 2 { (p.down[n - 1], factor(n - 1)) } else { (p.up[i + 1], 1.0) };
                    timer_pass("bloom up");
                    draw_into(&p.up[i]);
                    bind(0, from.texture);
                    bind(1, p.down[i].texture);
                    let t = texel(from.size);
                    glUniform2f(tex, t[0], t[1]);
                    glUniform1f(small_gain, gain);
                    glUniform1f(level_gain, factor(i));
                    glDrawArrays(TRIANGLES, 0, 3);
                }
            }
            // Intermediate passes run in linear space. Built-in compositing and tone
            // mapping happen once in final pass. Abort entire chain on compile failure.
            let mut previous = scene_color;
            let mut input = scene_color;
            if let (Some(plan), Some((_, shaders, inverse))) = (chain.map(|c| &c.0), &custom) {
                unbind_sampler(8);
                unbind_sampler(9);
                let mut valid = p.extra.len() == plan.scales.len();
                if valid {
                    for (i, &slot) in plan.outputs.iter().enumerate() {
                        let Some(pass) = post_custom(context, &plan.passes[i].source, true) else {
                            valid = false;
                            break;
                        };
                        let out = &p.extra[slot];
                        let tap = plan.inputs[i].map_or(scene_color, |j| p.extra[j].texture);
                        debug_assert!(out.texture != previous && out.texture != tap);
                        timer_pass("post stage");
                        draw_into(out);
                        glUseProgram(pass.0);
                        bind(0, scene_color);
                        bind(7, p.second);
                        bind(8, previous);
                        bind(9, tap);
                        glUniform1i(pass.1[0], 0);
                        glUniform1i(pass.1[16], 7);
                        glUniform1i(pass.1[17], p.motion.is_some() as i32);
                        glUniformMatrix4fv(pass.1[18], 1, 0, inverse.to_cols_array().as_ptr());
                        glUniform1i(pass.3[0], 8);
                        glUniform1i(pass.3[1], 9);
                        glUniform1f(pass.2.time, shaders.time);
                        glUniform2f(pass.2.resolution, out.size.width as f32, out.size.height as f32);
                        write_values(&pass.2, shaders.uniforms);
                        glDrawArrays(TRIANGLES, 0, 3);
                        previous = out.texture;
                    }
                    input = plan.inputs.last().copied().flatten().map_or(scene_color, |j| p.extra[j].texture);
                }
                if !valid { custom = None; }
            }
            let (prog, [scene, glow, strength, tone_at, exposure, blur_on, blurred_at, near_at, aa_at, ao_on, ao_at, shafts_on, shafts_at, shafts_color, dof_on, dofed_at, dof_depth, dof_ba, dof_inverse, dof_at]) = custom.as_ref().map_or(pp.last, |c| (c.0.0, c.0.1));
            timer_pass("last");
            glUseProgram(prog);
            if let Some((c, shaders, _)) = &custom {
                if chain.is_some() {
                    bind(8, previous);
                    bind(9, input);
                    glUniform1i(c.3[0], 8);
                    glUniform1i(c.3[1], 9);
                }
                let sp = &c.2;
                glUniform1f(sp.time, shaders.time);
                glUniform2f(sp.resolution, p.size.width as f32, p.size.height as f32);
                write_values(sp, shaders.uniforms);
            }
            glBindFramebuffer(FRAMEBUFFER, output);
            glViewport(0, 0, p.size.width, p.size.height);
            bind(0, scene_color);
            // A control too small for the chain shows the scene alone.
            bind(1, p.up.first().filter(|_| n >= 2).map_or(scene_color, |l| l.texture));
            glUniform1i(scene, 0);
            glUniform1i(glow, 1);
            glUniform1f(strength, if p.up.is_empty() || n < 2 { 0.0 } else { bloom.strength.max(0.0) });
            glUniform1i(tone_at, (tone.0 == crate::ToneMapping::AcesFilmic) as i32);
            glUniform1f(exposure, tone.1);
            glUniform1i(blur_on, blurred.is_some() as i32);
            bind(2, blurred.map_or(0, |b| b.0));
            bind(3, blurred.map_or(0, |b| b.1));
            glUniform1i(blurred_at, 2);
            glUniform1i(near_at, 3);
            glUniform1i(aa_at, aa as i32);
            bind(4, occlusion.unwrap_or(0));
            glUniform1i(ao_at, 4);
            // DRAWNUI_3D_DEBUG=aoshow: the occlusion alone, gray.
            glUniform1i(ao_on, if occlusion.is_none() { 0 } else if super::debug_flag("aoshow") { 2 } else { 1 });
            bind(5, rays.map_or(0, |r| r.0));
            glUniform1i(shafts_at, 5);
            // DRAWNUI_3D_DEBUG=shaftsshow: the shafts alone, gray.
            glUniform1i(shafts_on, if rays.is_none() { 0 } else if super::debug_flag("shaftsshow") { 2 } else { 1 });
            let c = rays.map_or([0.0; 3], |r| r.1);
            glUniform3fv(shafts_color, 1, c.as_ptr());
            glUniform1i(dof_on, dofed.is_some() as i32);
            bind(6, dofed.unwrap_or(0));
            // The depth: for the depth of field and for the app's post shader.
            let depth_read = dofed.is_some() || custom.is_some();
            bind(7, if depth_read { p.second } else { 0 });
            glUniform1i(dofed_at, 6);
            glUniform1i(dof_depth, 7);
            glUniform1i(dof_ba, p.motion.is_some() as i32);
            if let Some((inverse, values)) = dof_values {
                glUniformMatrix4fv(dof_inverse, 1, 0, inverse.to_cols_array().as_ptr());
                glUniform4fv(dof_at, 1, values.as_ptr());
            } else if let Some((_, _, inverse)) = &custom {
                glUniformMatrix4fv(dof_inverse, 1, 0, inverse.to_cols_array().as_ptr());
            }
            glDrawArrays(TRIANGLES, 0, 3);
            if chain.is_some() { bind(9, 0); bind(8, 0); }
            for unit in [7, 6, 5, 4, 3, 2, 1, 0] {
                bind(unit, 0);
            }
            glBindVertexArray(0);
            glUseProgram(0);
        }
    }

    fn ground_program(context: &Context, grid: u8) -> Ground {
        let link = context.floor_links.borrow_mut().remove(&grid);
        floor_program(link.unwrap_or_else(|| Link::new(GROUND_VS, &ground_fs(grid))), "u_ground")
    }

    /// A program drawing points of the ground (`a_pos`, 3 floats): the shadow floor's, the blobs'
    /// (`darkness` names its float uniform).
    fn floor_program(link: Link, darkness: &str) -> Ground {
        let program = link.end();
        // SAFETY: as `compile`; the vertex array is unbound again before returning.
        unsafe {
            let (mut vao, mut vbo) = (0, 0);
            glGenVertexArrays(1, &mut vao);
            glGenBuffers(1, &mut vbo);
            glBindVertexArray(vao);
            glBindBuffer(ARRAY_BUFFER, vbo);
            glEnableVertexAttribArray(0);
            glVertexAttribPointer(0, 3, FLOAT, 0, 12, 0);
            glBindVertexArray(0);
            glBindBuffer(ARRAY_BUFFER, 0);
            Ground { program, uniforms: uniforms(program), to_world: location(program, "u_ground_to_world"), darkness: location(program, darkness), vao, vbo }
        }
    }


    /// A `size` square depth texture that `texture()` compares (`sampler2DShadow`, linear: a 2 x 2
    /// comparison per read), and the frame drawing into it.
    fn shadow_map(size: i32) -> (u32, u32) {
        let depth = depth_texture(size);
        let mut frame = 0;
        // SAFETY: as `shader`; the frame is left bound, the caller binds its own next.
        unsafe {
            glGenFramebuffers(1, &mut frame);
            glBindFramebuffer(FRAMEBUFFER, frame);
            glFramebufferTexture2D(FRAMEBUFFER, DEPTH_ATTACHMENT, TEXTURE_2D, depth, 0);
            // Depth only: no color to draw into (desktop GL calls a frame without one incomplete otherwise).
            glDrawBuffers(1, [0u32].as_ptr());
        }
        (frame, depth)
    }

    /// A `size` square depth texture that `texture()` compares, linear: unbound again after.
    fn depth_texture(size: i32) -> u32 {
        let (mut depth, format) = (0, if crate::coarse_shadows() { 0x81A5 } else { DEPTH_COMPONENT24 });
        // SAFETY: as `shader`.
        unsafe {
            glGenTextures(1, &mut depth);
            glBindTexture(TEXTURE_2D, depth);
            glTexImage2D(TEXTURE_2D, 0, format as i32, size, size, 0, 0x1902, UNSIGNED_INT, std::ptr::null());
            glTexParameteri(TEXTURE_2D, 0x2801, 0x2601); // MIN_FILTER LINEAR
            glTexParameteri(TEXTURE_2D, 0x2800, 0x2601); // MAG_FILTER LINEAR
            glTexParameteri(TEXTURE_2D, 0x2802, 0x812F); // WRAP_S CLAMP_TO_EDGE
            glTexParameteri(TEXTURE_2D, 0x2803, 0x812F); // WRAP_T CLAMP_TO_EDGE
            glTexParameteri(TEXTURE_2D, 0x884C, 0x884E); // COMPARE_MODE COMPARE_REF_TO_TEXTURE
            glTexParameteri(TEXTURE_2D, 0x884D, 0x0203); // COMPARE_FUNC LEQUAL
            glBindTexture(TEXTURE_2D, 0);
        }
        depth
    }

    /// The shadow maps a program reads (units `SHADOW_UNIT` and after); none = no shadows.
    unsafe fn shadow_uniforms(u: &Uniforms, shadows: Option<&Shadows>) {
        let casters = shadows.map_or(&[][..], |s| &s.casters[..]);
        // SAFETY: as `shader`; locations of the program in use (-1 = not read: ignored).
        unsafe {
            glUniform1i(u.shadow_count, casters.len() as i32);
            glUniform1i(u.shadow0, SHADOW_UNIT as i32);
            glUniform1i(u.shadow1, SHADOW_UNIT as i32 + 1);
            if let Some(s) = shadows.filter(|_| !casters.is_empty()) {
                let n = casters.len() as i32;
                let vp: Vec<f32> = casters.iter().flat_map(|c| c.view_proj.to_cols_array()).collect();
                let light: Vec<i32> = casters.iter().map(|c| c.light).collect();
                let bias: Vec<f32> = casters.iter().map(|c| c.bias).collect();
                glUniformMatrix4fv(u.shadow_vp, n, 0, vp.as_ptr());
                glUniform1iv(u.shadow_light, n, light.as_ptr());
                glUniform1fv(u.shadow_bias, n, bias.as_ptr());
                glUniform1f(u.shadow_soft, s.soft);
            }
        }
    }

    /// The first texture unit of the shadow maps: above the material's, the slots' children and
    /// `iMaterialImage` (GL ES 3 has 16 for a fragment shader).
    const SHADOW_UNIT: u32 = 14;

    fn context(slot: &mut Option<Context>, epoch: u32) -> &mut Context {
        if slot.as_ref().is_some_and(|c| c.epoch != epoch) {
            *slot = None;
        }
        slot.get_or_insert_with(|| {
            let (program, uniforms) = program();
            let child_sampler = child_sampler();
            Context { epoch, program, uniforms, ground: Default::default(), blob: None, no_shadow: depth_texture(1), fragments: HashMap::new(), slotted: HashMap::new(), models: HashMap::new(), images: HashMap::new(), models_coming: HashMap::new(), images_coming: HashMap::new(), child_sampler, pick_target: std::cell::Cell::new(None), color_textures: HashMap::new(), building: HashMap::new(), worker_lost: false, post: std::cell::OnceCell::new(), post_links: RefCell::default(), post_linked: std::cell::Cell::new(0), custom_links: RefCell::default(), floor_links: RefCell::default(), post_custom: RefCell::default(), envs: HashMap::new(), instancing: std::cell::Cell::new((0, 0, 0)), behind: std::cell::Cell::new((0, 0, 0, 0, false)) }
        })
    }

    /// The program of these slots, built once per context.
    fn ensure_slots(context: &mut Context, slots: &Slots) {
        if !slots.is_empty() && !context.slotted.contains_key(slots) {
            context.slotted.insert(slots.clone(), slot_program(slots, None));
        }
    }

    /// The program of these slots compiled and linked now (`super::prepare_slots`). The context's
    /// first use binds textures of its own, and a built program is set up in use: Skia is told.
    pub(in super::super) fn prepare_slots(gpu: &mut Gpu, slots: &Slots) {
        if !load_api(gpu) {
            return;
        }
        let epoch = gpu.epoch();
        if soon() && !main_ready(epoch) {
            return;
        }
        CONTEXT.with_borrow_mut(|slot| {
            let context = context(slot, epoch);
            poll_building(context, epoch);
            request_slots(gpu, context, slots);
        });
        gpu.reset_gl_state();
    }

    pub(in super::super) fn prepare_bloom(gpu: &mut Gpu) -> bool {
        if !load_api(gpu) {
            return true;
        }
        let epoch = gpu.epoch();
        if soon() && !main_ready(epoch) {
            return false;
        }
        CONTEXT.with_borrow_mut(|slot| {
            let context = context(slot, epoch);
            // The first frame with them takes them once linked.
            let done = if soon() {
                passes_ready(context)
            } else {
                let context = &*context;
                context.post.get_or_init(|| post_programs(context));
                true
            };
            gpu.reset_gl_state();
            done
        })
    }

    /// The program of these slots on the current context (`super::slots_state`); no GL context
    /// at all (Android on Vulkan) has nothing to build.
    pub(in super::super) fn slots_state(slots: &Slots) -> Option<Result<(), String>> {
        CONTEXT.with_borrow(|c| match c {
            None if STARTED.get().is_some() => None,
            None => Some(Ok(())),
            Some(c) if c.building.contains_key(slots) => None,
            Some(c) => c.slotted.get(slots).map(|p| p.as_ref().map(|_| ()).map_err(Clone::clone)),
        })
    }

    /// How sharp a texture stays seen at a slant (anisotropic filtering, up to 8 samples); 0 when the
    /// device has no such filtering. Asked once.
    fn anisotropy() -> f32 {
        thread_local! {
            static MAX: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
        }
        MAX.with(|max| {
            *max.get().get_or_insert_with(|| {
                let mut most = 0.0;
                if has_extension("texture_filter_anisotropic") {
                    // SAFETY: as `shader`.
                    unsafe { glGetFloatv(0x84FF, &mut most) }; // MAX_TEXTURE_MAX_ANISOTROPY_EXT
                }
                most.min(8.0)
            })
        })
    }

    /// One RGBA image as a mipmapped texture.
    fn texture((rgba, w, h): &(Vec<u8>, u32, u32)) -> u32 {
        // SAFETY: as `shader`.
        unsafe {
            glPixelStorei(UNPACK_ALIGNMENT, 4);
            let mut t = 0;
            glGenTextures(1, &mut t);
            glBindTexture(TEXTURE_2D, t);
            glTexImage2D(TEXTURE_2D, 0, RGBA8 as i32, *w as i32, *h as i32, 0, RGBA, UNSIGNED_BYTE, rgba.as_ptr());
            texture_sampling();
            t
        }
    }

    /// The bound texture's mipmaps, and how it is read.
    unsafe fn texture_sampling() {
        // SAFETY: as `shader`.
        unsafe {
            glGenerateMipmap(TEXTURE_2D);
            glTexParameteri(TEXTURE_2D, 0x2801, 0x2703); // MIN_FILTER LINEAR_MIPMAP_LINEAR
            glTexParameteri(TEXTURE_2D, 0x2800, 0x2601); // MAG_FILTER LINEAR
            // Text and fine lines on a surface at an angle (a tilted card) stay sharp.
            let most = anisotropy();
            if most > 1.0 {
                glTexParameterf(TEXTURE_2D, 0x84FE, most); // TEXTURE_MAX_ANISOTROPY_EXT
            }
        }
    }

    /// The model pieces of this API (`super::Coming`).
    struct Pieces;

    impl super::Upload for Pieces {
        type Picture = u32;
        type Surface = Surface;
        type Morph = u32;
        /// The texture, made at the first rows, and how many it has.
        type Part = (u32, u32);

        fn picture(&mut self, image: &(Vec<u8>, u32, u32), part: &mut Option<(u32, u32)>) -> Option<u32> {
            let (rgba, w, h) = image;
            let rows = super::rows_a_piece(*w);
            if *h <= rows {
                return Some(texture(image));
            }
            let (mut id, row) = part.take().unwrap_or_default();
            // SAFETY: as `shader`; the rows are inside the image's pixels.
            unsafe {
                glPixelStorei(UNPACK_ALIGNMENT, 4);
                if id == 0 {
                    glGenTextures(1, &mut id);
                    glBindTexture(TEXTURE_2D, id);
                    glTexImage2D(TEXTURE_2D, 0, RGBA8 as i32, *w as i32, *h as i32, 0, RGBA, UNSIGNED_BYTE, std::ptr::null());
                } else {
                    glBindTexture(TEXTURE_2D, id);
                }
                let n = rows.min(h - row);
                let at = row as usize * *w as usize * 4;
                glTexSubImage2D(TEXTURE_2D, 0, 0, row as i32, *w as i32, n as i32, RGBA, UNSIGNED_BYTE, rgba[at..].as_ptr());
                if row + n < *h {
                    *part = Some((id, row + n));
                    return None;
                }
                texture_sampling();
            }
            Some(id)
        }

        fn surface(&mut self, p: &super::super::scene::Primitive) -> Self::Surface {
            surface(p)
        }

        fn morph(&mut self, deltas: &Vec<[f32; 4]>) -> Option<u32> {
            Some(morph_texture(deltas))
        }
    }

    /// The texture of an image put on a material, uploaded the first time it is drawn as far as
    /// this frame has time. True = it can be drawn.
    // ponytail: like models, a texture whose image is gone is deleted only when the context goes.
    fn image_texture(context: &mut Context, image: &super::super::scene::Texture3D) -> bool {
        let key = Rc::as_ptr(&image.0) as usize;
        let same = |weak: &Weak<(Vec<u8>, u32, u32)>| weak.upgrade().is_some_and(|i| Rc::ptr_eq(&i, &image.0));
        if context.images.get(&key).is_some_and(|(weak, _)| same(weak)) {
            return true;
        }
        let mut part = context.images_coming.remove(&key).filter(|(weak, _)| same(weak)).and_then(|(_, part)| part);
        let mut made = None;
        if !super::in_portions(|| {
            made = super::Upload::picture(&mut Pieces, &image.0, &mut part);
            made.is_some()
        }) {
            context.images_coming.insert(key, (Rc::downgrade(&image.0), part));
            return false;
        }
        context.images.retain(|_, (weak, _)| weak.strong_count() > 0);
        context.images.extend(made.map(|t| (key, (Rc::downgrade(&image.0), t))));
        true
    }

    fn surface(p: &super::super::scene::Primitive) -> Surface {
        let mut vao = 0;
        // SAFETY: as `shader`.
        unsafe {
            glGenVertexArrays(1, &mut vao);
            glBindVertexArray(vao);
            attribute(0, bytes(&p.positions), 3);
            attribute(1, bytes(&p.normals), 3);
            attribute(2, bytes(&p.uvs), 2);
            attribute(3, bytes(&p.joints), 4);
            attribute(4, bytes(&p.weights), 4);
            attribute(5, bytes(&super::outline_normals(p)), 3);
            attribute(6, bytes(&p.tangents), 4);
            attribute(7, bytes(&p.colors), 4);
            attribute(8, bytes(&p.map_uvs[0]), 4);
            attribute(9, bytes(&p.map_uvs[1]), 4);
            buffer(ELEMENT_ARRAY_BUFFER, bytes(&p.indices));
            glBindVertexArray(0);
            (vao, p.indices.len() as i32, std::cell::OnceCell::new())
        }
    }

    fn morph_texture(data: &Vec<[f32; 4]>) -> u32 {
        // One-row textures can use exact width. Longer streams use
        // shader row stride, with padding only on last row.
        let width = data.len().min(2048);
        let h = data.len().div_ceil(width);
        let mut padded = std::borrow::Cow::Borrowed(data);
        if data.len() != h * width {
            padded.to_mut().resize(width * h, [0.; 4]);
        }
        let mut tex = 0;
        // SAFETY: as `shader`.
        unsafe {
            glGenTextures(1, &mut tex);
            glBindTexture(TEXTURE_2D, tex);
            glTexParameteri(TEXTURE_2D, 0x2801, NEAREST as i32);
            glTexParameteri(TEXTURE_2D, 0x2800, NEAREST as i32);
            glTexImage2D(TEXTURE_2D, 0, 0x8814, width as i32, h as i32, 0, RGBA, FLOAT, padded.as_ptr().cast());
        }
        tex
    }

    /// The scene's model on this context, uploaded the first time any control draws it as far as
    /// this frame has time; `None` until it is all there.
    fn model(context: &mut Context, scene: &Rc<Scene>) -> Option<Rc<Model>> {
        let key = Rc::as_ptr(scene) as usize;
        if let Some((weak, model)) = context.models.get(&key)
            && weak.upgrade().is_some_and(|s| Rc::ptr_eq(&s, scene))
        {
            return Some(model.clone());
        }
        let mut coming = super::coming(&mut context.models_coming, scene);
        if !super::in_portions(|| coming.piece(scene, &mut Pieces)) {
            context.models_coming.insert(key, coming);
            return None;
        }
        let model = Rc::new(Model { meshes: coming.meshes, textures: coming.textures, morphs: coming.morphs });
        context.models.retain(|_, (weak, old)| {
            if weak.strong_count() > 0 { return true; }
            // Only release in owning context, never on a context-loss Drop.
            for tex in old.morphs.values() { unsafe { glDeleteTextures(1,tex); } }
            false
        });
        context.models.insert(key, (Rc::downgrade(scene), model.clone()));
        Some(model)
    }

    fn ensure_target(slot: &mut Option<Target>, epoch: u32, size: ISize) -> (u32, u32) {
        if slot.as_ref().is_some_and(|t| t.epoch != epoch) {
            // Its context is gone, with a pick it was reading: the CPU answers that one.
            if let Some(p) = slot.take().and_then(|t| t.pending) {
                PICKS.with_borrow_mut(|r| r.answered.push((p.request, PickOutcome::Cpu)));
            }
        }
        let target = slot.get_or_insert_with(|| {
            let (mut frame, mut color, mut depth) = (0, 0, 0);
            // SAFETY: as `shader`.
            unsafe {
                glGenFramebuffers(1, &mut frame);
                glGenTextures(1, &mut color);
                glGenRenderbuffers(1, &mut depth);
            }
            Target { epoch, frame, color, depth, size: ISize::new(0, 0), msaa: None, pick_buffer: 0, pending: None, shadow_maps: Vec::new(), shadow_map_size: 0, shadow_key: None, post: None, depth_for: None }
        });
        if target.size != size {
            // SAFETY: as `shader`.
            unsafe {
                glBindTexture(TEXTURE_2D, target.color);
                glTexImage2D(TEXTURE_2D, 0, RGBA8 as i32, size.width, size.height, 0, RGBA, UNSIGNED_BYTE, std::ptr::null());
                glTexParameteri(TEXTURE_2D, 0x2801, 0x2601);
                glTexParameteri(TEXTURE_2D, 0x2800, 0x2601);
                glBindFramebuffer(FRAMEBUFFER, target.frame);
                glFramebufferTexture2D(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, target.color, 0);
            }
            target.size = size;
        }
        (target.frame, target.color)
    }

    /// The control's frame with its depth buffer (`on`), or without one, its storage given back
    /// (with bloom the scene's depth is in the half-float frame).
    fn ensure_depth(target: &mut Option<Target>, on: bool) {
        let Some(target) = target.as_mut() else { return };
        let want = on.then_some(target.size);
        if target.depth_for == want {
            return;
        }
        let (w, h) = want.map_or((1, 1), |s| (s.width, s.height));
        // SAFETY: as `shader`; the frame is left bound, the caller binds its own next.
        unsafe {
            glBindRenderbuffer(RENDERBUFFER, target.depth);
            glRenderbufferStorage(RENDERBUFFER, DEPTH_COMPONENT24, w, h);
            glBindFramebuffer(FRAMEBUFFER, target.frame);
            glFramebufferRenderbuffer(FRAMEBUFFER, DEPTH_ATTACHMENT, RENDERBUFFER, if on { target.depth } else { 0 });
        }
        target.depth_for = want;
    }

    /// The unit the frame behind seen-through surfaces is read from (`u_transmit_map`).
    pub(super) const TRANSMIT_UNIT: u32 = ENV_ROUGH_UNIT - 1;

    /// Copies the frame drawn so far (`frame`, resolved from its samples) into the texture
    /// seen-through surfaces read, with its mipmaps for rough glass, and binds it on `TRANSMIT_UNIT`.
    /// The frame stays bound for drawing.
    unsafe fn copy_behind(b: &std::cell::Cell<(u32, u32, i32, i32, bool)>, frame: u32, size: (i32, i32), half: bool) {
        {
            let (mut tex, mut fbo, w, h, f) = b.get();
            // SAFETY: GL calls on the context the scene draws with.
            unsafe {
                glActiveTexture(TEXTURE0 + TRANSMIT_UNIT);
                unbind_sampler(TRANSMIT_UNIT);
                if tex == 0 {
                    glGenTextures(1, &mut tex);
                    glGenFramebuffers(1, &mut fbo);
                }
                glBindTexture(TEXTURE_2D, tex);
                if (w, h, f) != (size.0, size.1, half) {
                    let (internal, kind) = if half { (RGBA16F, HALF_FLOAT) } else { (RGBA8, UNSIGNED_BYTE) };
                    glTexImage2D(TEXTURE_2D, 0, internal as i32, size.0, size.1, 0, RGBA, kind, std::ptr::null());
                    // MIN_FILTER linear between mipmaps, MAG_FILTER linear, clamped.
                    for (name, value) in [(0x2801, 0x2703), (0x2800, 0x2601), (0x2802, 0x812F), (0x2803, 0x812F)] {
                        glTexParameteri(TEXTURE_2D, name, value);
                    }
                    glBindFramebuffer(DRAW_FRAMEBUFFER, fbo);
                    glFramebufferTexture2D(DRAW_FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, tex, 0);
                    b.set((tex, fbo, size.0, size.1, half));
                }
                glBindFramebuffer(READ_FRAMEBUFFER, frame);
                glBindFramebuffer(DRAW_FRAMEBUFFER, fbo);
                glBlitFramebuffer(0, 0, size.0, size.1, 0, 0, size.0, size.1, COLOR_BUFFER_BIT, NEAREST);
                glBindFramebuffer(FRAMEBUFFER, frame);
                glGenerateMipmap(TEXTURE_2D);
                glActiveTexture(TEXTURE0);
            }
        }
    }

    /// The multisampled frame to draw into with `asked` samples (made, resized or re-made at
    /// another count here), `None` at 0 or when the device has no multisampling; 0 frees its buffers.
    fn ensure_msaa(target: &mut Option<Target>, (asked, down): (u32, bool), size: ISize, format: u32, second: u32) -> Option<u32> {
        let target = target.as_mut()?;
        let samples = if asked > 0 {
            let mut max = 0;
            // SAFETY: as `shader`.
            unsafe { glGetIntegerv(MAX_SAMPLES, &mut max) };
            let samples = super::msaa_level(asked, max);
            if down && samples > 0 { counts_below(format, samples) } else { samples }
        } else {
            0
        };
        if samples == 0 {
            if let Some(m) = target.msaa.take() {
                // SAFETY: as `shader`; these objects belong to this target only.
                unsafe {
                    glDeleteFramebuffers(1, &m.frame);
                    glDeleteRenderbuffers(3, [m.color, m.depth, m.velocity].as_ptr());
                }
            }
            return None;
        }
        let msaa = target.msaa.get_or_insert_with(|| {
            let (mut frame, mut buffers) = (0, [0u32; 2]);
            // SAFETY: as `shader`.
            unsafe {
                glGenFramebuffers(1, &mut frame);
                glGenRenderbuffers(2, buffers.as_mut_ptr());
            }
            Msaa { frame, color: buffers[0], depth: buffers[1], velocity: 0, second: 0, size: ISize::new(0, 0), samples: 0, format }
        });
        if msaa.size != size || msaa.samples != samples || msaa.format != format || msaa.second != second {
            // SAFETY: as `shader`.
            unsafe {
                glBindRenderbuffer(RENDERBUFFER, msaa.color);
                glRenderbufferStorageMultisample(RENDERBUFFER, samples, format, size.width, size.height);
                glBindRenderbuffer(RENDERBUFFER, msaa.depth);
                glRenderbufferStorageMultisample(RENDERBUFFER, samples, DEPTH_COMPONENT24, size.width, size.height);
                glBindFramebuffer(FRAMEBUFFER, msaa.frame);
                glFramebufferRenderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, msaa.color);
                glFramebufferRenderbuffer(FRAMEBUFFER, DEPTH_ATTACHMENT, RENDERBUFFER, msaa.depth);
                // The second target (velocity, depth), multisampled as the color; averaged on the resolve.
                if second != 0 && msaa.velocity == 0 {
                    glGenRenderbuffers(1, &mut msaa.velocity);
                } else if second == 0 && msaa.velocity != 0 {
                    glFramebufferRenderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0 + 1, RENDERBUFFER, 0);
                    glDeleteRenderbuffers(1, &msaa.velocity);
                    msaa.velocity = 0;
                }
                if second != 0 {
                    glBindRenderbuffer(RENDERBUFFER, msaa.velocity);
                    glRenderbufferStorageMultisample(RENDERBUFFER, samples, second, size.width, size.height);
                    glFramebufferRenderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0 + 1, RENDERBUFFER, msaa.velocity);
                    glDrawBuffers(2, [COLOR_ATTACHMENT0, COLOR_ATTACHMENT0 + 1].as_ptr());
                } else {
                    glDrawBuffers(1, [COLOR_ATTACHMENT0].as_ptr());
                }
            }
            msaa.size = size;
            msaa.samples = samples;
            msaa.format = format;
            msaa.second = second;
        }
        Some(msaa.frame)
    }

    /// Writes what the slots read: the standard inputs, the app's uniforms, the children's units
    /// (`units` = the unit after the images, empty, for a child without one).
    fn slot_inputs(p: &SlotProgram, shaders: &Shaders, image_size: [f32; 2], units: u32) {
        let [w, h] = shaders.size;
        // SAFETY: as `shader`; the program is in use.
        unsafe {
            glUniform2f(p.size, w, h);
            glUniform1f(p.time, shaders.time);
            glUniform2f(p.resolution, w, h);
            glUniform2f(p.image_resolution, image_size[0], image_size[1]);
            glUniform2f(p.offset, 0.0, 0.0);
            write_values(p, shaders.uniforms);
            for (name, at) in &p.children {
                // `iMaterialImage`: the surface's own texture, bound per surface on the unit after the empty one.
                let unit = if name == "iMaterialImage" { units + 1 } else { shaders.images.iter().position(|(n, _)| n == name).map(|k| k as u32).filter(|k| *k < units).unwrap_or(units) };
                glUniform1i(*at, 1 + unit as i32);
            }
        }
    }

    /// Writes the values of `values` the program reads (by name; others are left as they are).
    fn write_values<S: AsRef<str>>(p: &SlotProgram, values: &[(S, Vec<f32>)]) {
        // SAFETY: as `shader`; the program is in use.
        unsafe {
            for (name, at, (n, ints), len) in &p.values {
                let Some((_, v)) = values.iter().find(|(u, _)| u.as_ref() == name) else { continue };
                let per = if *n < 0 { n * n } else { *n } as usize;
                let count = (v.len() / per).min(*len as usize) as i32;
                if count == 0 {
                    continue;
                }
                if *ints {
                    let v: Vec<i32> = v.iter().map(|x| *x as i32).collect();
                    match n {
                        1 => glUniform1iv(*at, count, v.as_ptr()),
                        2 => glUniform2iv(*at, count, v.as_ptr()),
                        3 => glUniform3iv(*at, count, v.as_ptr()),
                        _ => glUniform4iv(*at, count, v.as_ptr()),
                    }
                    continue;
                }
                match n {
                    1 => glUniform1fv(*at, count, v.as_ptr()),
                    2 => glUniform2fv(*at, count, v.as_ptr()),
                    3 => glUniform3fv(*at, count, v.as_ptr()),
                    4 => glUniform4fv(*at, count, v.as_ptr()),
                    -2 => glUniformMatrix2fv(*at, count, 0, v.as_ptr()),
                    -3 => glUniformMatrix3fv(*at, count, 0, v.as_ptr()),
                    _ => glUniformMatrix4fv(*at, count, 0, v.as_ptr()),
                }
            }
        }
    }

    /// Draws the objects into the control's texture in one pass and hands it to Skia as an image.
    pub(in super::super) fn draw(target: &mut Option<Target>, gpu: &mut Gpu, items: &[Item], style: &Style, view_proj: Mat4, size: ISize) -> Option<Image> {
        if !load_api(gpu) {
            return None;
        }
        let epoch = gpu.epoch();
        // Per material: its program's slots and cut, when not every surface takes the control's.
        let own = super::material_programs(items, style.shaders.slots);
        // The shadow maps surfaces read: their programs' variant (`shaders/shadow.glsl`).
        let maps = style.shadows.as_ref().map_or(0, |s| super::shadow_variant(s.casters.len().min(2) as u8, s.grid));
        // A program reads `iMaterialImage` (its own unit, after the children's).
        let reads_image = |s: &Slots| s.0.iter().flatten().any(|t| t.contains("iMaterialImage"));
        let reads_material = reads_image(style.shaders.slots) || items.iter().any(|i| i.materials.iter().any(|m| reads_image(&m.shaders)));
        // What the whole frame needs is still being built: the control keeps its last picture.
        let soon = soon();
        let mut late = false;
        if soon && !main_ready(epoch) {
            super::keeps(style.shown, style.pick.is_some(), true, items, &[]);
            gpu.reset_gl_state();
            return None;
        }
        // On ANGLE shadow maps are drawn with programs of their own (`DEPTH_VARIANT`).
        let casting = angle_d3d() && style.shadows.as_ref().is_some_and(|s| !s.casters.is_empty());
        // And how far surfaces moved is drawn by itself there (`MOVES_VARIANT`).
        let apart = style.motion_blur.is_some() && angle_d3d() && !NO_HALF_FLOAT.get();
        let mirror_moves = super::MOVES_VARIANT | super::MIRROR_VARIANT;
        // Programs this frame had no time to ask for; objects whose model or pictures are not all there.
        let mut unasked = false;
        let mut missing = vec![false; items.len()];
        let models: Vec<Rc<Model>> = CONTEXT.with_borrow_mut(|slot| {
            let context = context(slot, epoch);
            poll_building(context, epoch);
            if soon {
                let chain = style.post_chain.map(|c| &c.0.passes[..]).unwrap_or_default();
                let passes = style.bloom.is_some() || style.motion_blur.is_some() || style.ambient_occlusion.is_some() || style.light_shafts.is_some() || style.depth_of_field.is_some();
                if passes || !chain.is_empty() || style.post_shader.is_some() || style.environment.as_ref().is_some_and(|e| e.background) {
                    late |= !passes_ready(context);
                }
                for (i, pass) in chain.iter().enumerate() {
                    late |= !custom_ready(context, &pass.source, i + 1 < chain.len());
                }
                if let (Some(text), true) = (style.post_shader, chain.is_empty()) {
                    late |= !custom_ready(context, text, false);
                }
            }
            let slots = style.shaders.slots;
            // Each program in the variants drawn: skinned meshes, the shadow maps read.
            let skins: &[bool] = if items.iter().any(|i| !i.scene.skins.is_empty()) { &[false, true] } else { &[false] };
            let variants = [Some(maps), style.mirror.is_some().then_some(maps | super::MIRROR_VARIANT), casting.then_some(super::DEPTH_VARIANT),
                apart.then_some(super::MOVES_VARIANT), (apart && style.mirror.is_some()).then_some(mirror_moves)];
            for &skinned in skins {
                // Legacy GL fragment override uses standard vertex interface.
                if let Some((source, _)) = style.fragment {
                    context.fragments.entry((source, skinned)).or_insert_with(||
                        slot_program(&Slots::default().variant(skinned, 0), Some(source)));
                }
                for maps in variants.into_iter().flatten() {
                    unasked |= !request_slots(gpu, context, &slots.variant(skinned, maps));
                    for (key, _) in own.iter().flat_map(|(keys, _)| keys) {
                        unasked |= !request_slots(gpu, context, &key.variant(skinned, maps));
                    }
                }
            }
            for (_, image) in style.shaders.images {
                late |= !image_texture(context, image);
            }
            for (item, missing) in items.iter().zip(&mut missing) {
                for image in item.materials.iter().filter_map(|m| m.image.as_ref()) {
                    *missing |= !image_texture(context, image);
                }
            }
            // `iMaterialImage` on surfaces without a texture: a 1 x 1 of the color they draw.
            if reads_material {
                for item in items {
                    let colors = item.scene.materials.iter().enumerate().map(|(i, m)| item.materials.get(i).and_then(|c| c.color).unwrap_or(m.color));
                    for color in colors.chain([[0.8, 0.8, 0.8, 1.0]]) {
                        let key = srgb8(color);
                        context.color_textures.entry(key).or_insert_with(|| texture(&(key.to_vec(), 1, 1)));
                    }
                }
            }
            if style.blobs.is_some() && context.blob.is_none() {
                if soon && !floor_ready(context, 0) {
                    late = true;
                } else {
                    let link = context.floor_links.borrow_mut().remove(&0);
                    context.blob = Some(floor_program(link.unwrap_or_else(|| Link::new(BLOB_VS, BLOB_FS)), "u_blob_z"));
                }
            }
            // The floor's program for this filter, with the 4 and 9 taps ahead (`SHADOW_GRIDS_AHEAD`).
            if let Some(s) = style.shadows.as_ref().filter(|s| s.ground > 0.0) {
                for g in std::iter::once(s.grid).chain(super::SHADOW_GRIDS_AHEAD) {
                    if context.ground[g as usize - 1].is_some() {
                        continue;
                    }
                    if soon && !floor_ready(context, g) {
                        late |= g == s.grid;
                        continue;
                    }
                    context.ground[g as usize - 1] = Some(ground_program(context, g));
                }
            }
            if let Some(e) = &style.environment {
                if !context.envs.contains_key(&e.data.id) {
                    if !super::upload_left() {
                        late = true;
                    } else {
                        context.envs.insert(e.data.id, env_texture(&e.data));
                        super::upload_done();
                    }
                }
            }
            let empty = Rc::new(Model { meshes: Vec::new(), textures: Vec::new(), morphs: HashMap::new() });
            items
                .iter()
                .zip(&mut missing)
                .map(|(item, missing)| {
                    model(context, item.scene).unwrap_or_else(|| {
                        *missing = true;
                        empty.clone()
                    })
                })
                .collect()
        });
        let waiting: Vec<bool> = CONTEXT.with_borrow(|context| {
            let context = context.as_ref().expect("made above");
            // Objects whose programs the worker is still building are left out until they are.
            let building = |slots: &Slots| !context.building.is_empty() && context.building.contains_key(slots) || unasked && !slots.is_empty() && !context.slotted.contains_key(slots);
            let building = |slots: &Slots, skinned: bool| building(&slots.variant(skinned, maps)) || casting && building(&slots.variant(skinned, super::DEPTH_VARIANT))
                || apart && building(&slots.variant(skinned, super::MOVES_VARIANT));
            let all_wait = building(style.shaders.slots, false);
            let skin_wait = building(style.shaders.slots, true);
            items
                .iter()
                .enumerate()
                .map(|(n, item)| {
                    let skins = !item.scene.skins.is_empty();
                    missing[n]
                        || all_wait
                        || (skins && skin_wait)
                        || own.as_ref().is_some_and(|(keys, starts)| {
                            keys[starts[n]..starts[n] + item.scene.materials.len()].iter().any(|(k, _)| building(k, false) || (skins && building(k, true)))
                        })
                })
                .collect()
        });
        if super::keeps(style.shown, style.pick.is_some(), late, items, &waiting) {
            // Images and models may have gone to the GPU above.
            gpu.reset_gl_state();
            return None;
        }
        let (output, color) = ensure_target(target, epoch, size);
        // With bloom the scene goes into the half-float frame, the last pass into `output`.
        // Motion blur draws a velocity image with the scene and blurs in the last passes, as bloom.
        let motion = style.motion_blur.is_some();
        // Ambient occlusion reads the scene's depth after it is drawn, then darkens it in the last pass.
        let ao = style.ambient_occlusion.is_some();
        let shafts = style.light_shafts.is_some();
        let dof = style.depth_of_field.is_some();
        let custom = style.post_shader.is_some() || style.post_chain.is_some();
        let post = ensure_post(target, style.bloom.is_some() || motion || ao || shafts || dof || custom, motion, ao, shafts, dof, custom, size).map(|p| (p.frame, p.motion.is_some(), if p.from_depth.0 != 0 { 0 } else { p.second_format }));
        if let Some(p) = target.as_mut().and_then(|t| t.post.as_mut()) {
            prepare_levels(p, style.post_chain);
        }
        let apart = apart && post.is_some();
        let second = post.map_or(0, |p| p.2);
        let motion = post.is_some_and(|p| p.1);
        // What the surfaces write into the second target (`DEPTH_OUT`): the depth for ambient
        // occlusion and light shafts.
        let second_out = if second == 0 { 0 } else { super::second_out(motion, post.is_some() && (ao || shafts || dof || custom)) };
        let moves_out = super::second_out(true, ao || shafts || dof || custom);
        let post = post.map(|p| p.0);
        ensure_depth(target, post.is_none());
        let resolved = post.unwrap_or(output);
        let msaa = ensure_msaa(target, if super::debug_flag("msaa1") { (0, false) } else { style.samples }, size, if post.is_some() { RGBA16F } else { RGBA8 }, second);
        let frame = msaa.unwrap_or(resolved);
        let light = Vec3::from(super::OWN_LIGHT).normalize();
        CONTEXT.with_borrow(|context| {
            let context = context.as_ref().expect("made above");
            let shaders = &style.shaders;
            // More lights than a surface reads: each surface takes the ones that light it most.
            let many = super::many_lights(shaders.lights);
            let picks = std::cell::RefCell::new(super::LightPicks::default());
            let casters = style.shadows.as_ref().map_or(&[][..], |s| &s.casters[..]);
            let slotted = |slots: &Slots| context.slotted.get(slots).and_then(|p| p.as_ref().ok());
            let base = (slotted(&shaders.slots.variant(false, maps)), slotted(&shaders.slots.variant(true, maps)));
            let mirror_maps = maps | super::MIRROR_VARIANT;
            let base_mirror = (slotted(&shaders.slots.variant(false, mirror_maps)), slotted(&shaders.slots.variant(true, mirror_maps)));
            let building = |slots: &Slots| !context.building.is_empty() && context.building.contains_key(slots) || unasked && !slots.is_empty() && !context.slotted.contains_key(slots);
            // The mirror floor's programs still building: the frame without the reflection asks
            // for another one, so a still control draws it once they are ready.
            let wait = |maps: u8| {
                building(&shaders.slots.variant(false, maps))
                    || building(&shaders.slots.variant(true, maps))
                    || own.as_ref().is_some_and(|(keys, _)| keys.iter().any(|(k, _)| building(&k.variant(false, maps)) || building(&k.variant(true, maps))))
            };
            let mirror_wait = style.mirror.is_some() && (wait(mirror_maps) || apart && wait(mirror_moves));
            WAITING.set(waiting.contains(&true) || mirror_wait);
            // Per object, per material: the program of its slots (a material's over the control's)
            // and its cut. Empty when every surface takes the control's program.
            // The skinned variant beside each: `None` where no object has skinned meshes.
            let any_skins = items.iter().any(|i| !i.scene.skins.is_empty());
            let programs_of = |maps: u8| -> Vec<(Option<&SlotProgram>, Option<&SlotProgram>, f32)> {
                own.as_ref().map_or_else(Vec::new, |(keys, _)| {
                    keys.iter()
                        .map(|(k, cut)| {
                            (slotted(&k.variant(false, maps)), if any_skins { slotted(&k.variant(true, maps)) } else { None }, *cut)
                        })
                        .collect()
                })
            };
            let programs = programs_of(maps);
            let programs_mirror = if style.mirror.is_some() { programs_of(mirror_maps) } else { Vec::new() };
            // Their twins without the per-copy inputs, for surfaces drawn one at a time.
            let single = super::NOINST_VARIANT;
            let base_one = (slotted(&shaders.slots.variant(false, maps | single)), slotted(&shaders.slots.variant(true, maps | single)));
            let base_one_mirror = (slotted(&shaders.slots.variant(false, mirror_maps | single)), slotted(&shaders.slots.variant(true, mirror_maps | single)));
            let programs_one = programs_of(maps | single);
            let programs_one_mirror = if style.mirror.is_some() { programs_of(mirror_maps | single) } else { Vec::new() };
            // The shadow maps' programs on ANGLE, the plain ones where they did not compile.
            let depth = if casting { super::DEPTH_VARIANT } else { maps };
            let depth_of = |one: u8, plain: (Option<_>, Option<_>)| {
                (slotted(&shaders.slots.variant(false, depth | one)).or(plain.0), slotted(&shaders.slots.variant(true, depth | one)).or(plain.1))
            };
            let (base_depth, base_one_depth) = (depth_of(0, base), depth_of(single, base_one));
            let depths_of = |one: u8, plain: &[(Option<_>, Option<_>, f32)]| -> Vec<_> {
                if !casting {
                    return plain.to_vec();
                }
                programs_of(depth | one).into_iter().zip(plain).map(|(d, p)| (d.0.or(p.0), d.1.or(p.1), d.2)).collect()
            };
            let (programs_depth, programs_one_depth) = (depths_of(0, &programs), depths_of(single, &programs_one));
            // The surfaces' moves by themselves, in the camera's view and the mirror floor's.
            let moves_of = |maps: u8, plain: (Option<_>, Option<_>), own: &[(Option<_>, Option<_>, f32)]| {
                if !apart {
                    return (plain, Vec::new());
                }
                let base = (slotted(&shaders.slots.variant(false, maps)).or(plain.0), slotted(&shaders.slots.variant(true, maps)).or(plain.1));
                (base, programs_of(maps).into_iter().zip(own).map(|(m, p)| (m.0.or(p.0), m.1.or(p.1), m.2)).collect())
            };
            let programs_moves = moves_of(super::MOVES_VARIANT, base, &programs);
            let programs_one_moves = moves_of(super::MOVES_VARIANT | single, base_one, &programs_one);
            let programs_mirror_moves = moves_of(mirror_moves, base_mirror, &programs_mirror);
            let programs_one_mirror_moves = moves_of(mirror_moves | single, base_one_mirror, &programs_one_mirror);
            // The mirror pass waits for its own programs (the plain ones have no fade and no cut).
            let mirror_ready = !(apart && mirror_wait) && base_mirror.0.is_some() && (!any_skins || base_mirror.1.is_some()) && programs_mirror.iter().all(|p| p.0.is_some() && (!any_skins || p.1.is_some()));
            let starts = own.as_ref().map(|(_, s)| s);
            // Texture units for children only when a slot draws.
            let slotted_draw = !shaders.slots.is_empty() || own.as_ref().is_some_and(|(keys, _)| keys.iter().any(|(k, _)| !k.is_empty()));
            // The children's images on units 1..; a child without one reads the unit after them (empty).
            let image_size = shaders.images.iter().find(|(n, _)| n == "iImage1").map_or(shaders.size, |(_, i)| [i.0.1 as f32, i.0.2 as f32]);
            // SAFETY: as `shader`. Skia's GL state is reset below.
            unsafe {
                glBindFramebuffer(FRAMEBUFFER, frame);
                glViewport(0, 0, size.width, size.height);
                glDisable(SCISSOR_TEST);
                glDisable(STENCIL_TEST);
                glDisable(BLEND);
                glColorMask(1, 1, 1, 1);
                glDepthMask(1);
                glClearColor(0.0, 0.0, 0.0, 0.0);
                glClearDepthf(1.0);
                glClear(0x4000 | 0x0100);
                glEnable(DEPTH_TEST);
                glDepthFunc(LESS);
                glFrontFace(CCW);
                glCullFace(BACK);
                // Only inspect materials when children could reach transmission sampler.
                let count = shaders.images.len();
                let crowded = count >= (TRANSMIT_UNIT - 1 - reads_material as u32) as usize;
                let glass = slotted_draw && crowded && items.iter().any(|item| {
                    item.materials.iter().any(|m| m.transmission.is_some_and(|t| t[0] > 0.))
                        || item.scene.materials.iter().any(|m| m.maps.transmission[0] > 0.)
                });
                let units = child_images(count, reads_material, glass);
                for k in (0..=units).filter(|_| slotted_draw) {
                    glActiveTexture(TEXTURE0 + 1 + k);
                    bind_sampler(1 + k, context.child_sampler);
                    let texture = shaders.images.get(..units as usize).and_then(|images| images.get(k as usize)).and_then(|(_, i)| context.images.get(&(Rc::as_ptr(&i.0) as usize))).map_or(0, |e| e.1);
                    glBindTexture(TEXTURE_2D, texture);
                }
                for k in 0..MAX_CASTERS as u32 {
                    glActiveTexture(TEXTURE0 + SHADOW_UNIT + k);
                    unbind_sampler(SHADOW_UNIT + k);
                    glBindTexture(TEXTURE_2D, context.no_shadow);
                }
                for k in 0..4 {
                    unbind_sampler(MAP_UNIT + k);
                }
                // The environment's panorama, with its own mipmaps (no shared sampler).
                let env = style.environment.as_ref().and_then(|e| context.envs.get(&e.data.id).map(|&t| (e, t)));
                glActiveTexture(TEXTURE0 + ENV_UNIT);
                unbind_sampler(ENV_UNIT);
                glBindTexture(TEXTURE_2D, env.map_or(0, |e| e.1.0));
                glActiveTexture(TEXTURE0 + ENV_ROUGH_UNIT);
                unbind_sampler(ENV_ROUGH_UNIT);
                glBindTexture(TEXTURE_2D, env.map_or(0, |e| e.1.1));
                glActiveTexture(TEXTURE0);
                unbind_sampler(0);
                // A program put in use: what it reads for the whole draw the first time (a program
                // keeps its uniforms), the pass's own values each time.
                // One draw of every item: `pick` 0 = the frame; 1-2 = a pick pass (see the FS)
                // through `vp`, ids appended to `ids` in pass 1.
                // Instancing: the skinned objects' joint matrices, once per frame, by (item, skin).
                let instancing = !super::debug_flag("noinst");
                let lod_on = style.lod && !super::debug_flag("nolod");
                let rows = std::cell::RefCell::new(JointRows::default());
                // Surfaces outside the pass's frustum are not drawn, but for objects whose slots
                // move vertices or cut surfaces (their bounds at rest do not hold) and snow or rain.
                let moving = |s: &Slots| s.get(crate::shaders::Slot::Movement).is_some();
                let kept: Vec<bool> = items
                    .iter()
                    .map(|i| super::debug_flag("nocull") || i.key == crate::PARTICLES || moving(shaders.slots) || i.materials.iter().any(|m| moving(&m.shaders)))
                    .collect();
                // `mirror`: the mirror floor's pass (`vp` already mirrored): the camera seen in the
                // floor, the camera before mirrored too, the fade on.
                // The bias of the shadow map being drawn, 0 outside a shadow map's pass.
                let shadow_bias = std::cell::Cell::new(0.0f32);
                // The second image is being drawn by itself (`MOVES_VARIANT`).
                let moves = std::cell::Cell::new(false);
                let run = |vp: Mat4, pick: i32, ids: &mut Vec<(u32, usize, usize)>, mirror: Option<&super::Mirror>| {
                let (base, programs) = if mirror.is_some() { (base_mirror, &programs_mirror) } else if pick == 3 { (base_depth, &programs_depth) } else { (base, &programs) };
                let (base_one, programs_one) = if mirror.is_some() { (base_one_mirror, &programs_one_mirror) } else if pick == 3 { (base_one_depth, &programs_one_depth) } else { (base_one, &programs_one) };
                let moves = moves.get();
                let (base, programs, base_one, programs_one) = match (moves, mirror.is_some()) {
                    (false, _) => (base, programs, base_one, programs_one),
                    (true, false) => (programs_moves.0, &programs_moves.1, programs_one_moves.0, &programs_one_moves.1),
                    (true, true) => (programs_mirror_moves.0, &programs_mirror_moves.1, programs_one_mirror_moves.0, &programs_one_mirror_moves.1),
                };
                let (motion, second_out) = (motion && apart == moves, if moves { moves_out } else { second_out });
                let planes = super::frustum(vp);
                let camera_before = style.before.map(|b| mirror.map_or(b, |m| b * m.matrix));
                let mut primed: Vec<u32> = Vec::new();
                let mut use_program = |p: Option<&SlotProgram>, u: &Uniforms, outline_pass: bool, depth_only: bool| {
                    let id = p.map_or(context.program, |p| p.program);
                    glUseProgram(id);
                    // 4 = depth only: placed as the lit step places it (3 would place it for a light), the lighting skipped.
                    glUniform1i(u.pick, if depth_only { 4 } else { pick });
                    glUniform1i(u.outline_pass, outline_pass as i32);
                    glUniform1f(u.outline, if outline_pass { style.outline } else { 0.0 });
                    if primed.contains(&id) {
                        return;
                    }
                    primed.push(id);
                    if let Some((_, params)) = style.fragment {
                        glUniform4fv(u.params, 1, params.as_ptr());
                    }
                    glUniform1i(u.joint_rows, JOINT_UNIT as i32);
                    glUniform1i(u.morph_data, MORPH_UNIT as i32);
                    glUniform1i(u.morph_count, 0);
                    glUniformMatrix4fv(u.view_proj, 1, 0, vp.to_cols_array().as_ptr());
                    if u.transmit_map >= 0 {
                        glUniform1i(u.transmit_map, TRANSMIT_UNIT as i32);
                        glUniformMatrix4fv(u.transmit_vp, 1, 0, vp.to_cols_array().as_ptr());
                    }
                    glUniform3fv(u.light, 1, light.to_array().as_ptr());
                    glUniform4fv(u.eye, 1, super::eye(if mirror.is_some() { vp } else { view_proj }).to_array().as_ptr());
                    glUniform4fv(u.mirror, 1, mirror.map_or([0.0; 4], |m| m.plane).as_ptr());
                    glUniform2fv(u.mirror_fade, 1, mirror.map_or([0.0; 2], |m| m.fade).as_ptr());
                    glUniform1i(u.texture, 0);
                    glUniform1i(u.normal_map, MAP_UNIT as i32);
                    glUniform1i(u.mr_map, MAP_UNIT as i32 + 1);
                    glUniform1i(u.emissive_map, MAP_UNIT as i32 + 2);
                    glUniform1i(u.occlusion_map, MAP_UNIT as i32 + 3);
                    glUniform1i(u.look, style.look as i32);
                    glUniform1i(u.tone, (style.tone.0 == crate::ToneMapping::AcesFilmic) as i32);
                    glUniform1f(u.exposure, style.tone.1);
                    glUniform1i(u.hdr, post.is_some() as i32);
                    glUniform1i(u.env, ENV_UNIT as i32);
                    glUniform1i(u.env_rough, ENV_ROUGH_UNIT as i32);
                    glUniform1i(u.env_on, env.is_some() as i32);
                    if let Some((e, _)) = env {
                        glUniform4fv(u.env_sh, 9, e.sh().as_ptr());
                        glUniform4fv(u.env_look, 1, e.look().as_ptr());
                    }
                    let lin = |c: drawnui::skia::Color| [c.r(), c.g(), c.b()].map(|v| (v as f32 / 255.0).powf(2.2));
                    let (fog, color, range) = match style.fog {
                        crate::Fog::None => (0, [0.0; 3], [0.0, 0.0]),
                        crate::Fog::Linear { color, near, far } => (1, lin(color), [near, far]),
                        crate::Fog::Exp2 { color, density } => (2, lin(color), [density, 0.0]),
                    };
                    glUniform1i(u.fog, fog);
                    glUniform3fv(u.fog_color, 1, color.as_ptr());
                    glUniform2f(u.fog_range, range[0], range[1]);
                    glUniform2f(u.viewport, size.width as f32, size.height as f32);
                    glUniform4fv(u.outline_color, 1, style.outline_color.as_ptr());
                    shadow_uniforms(u, style.shadows.as_ref().filter(|_| pick == 0));
                    if let Some(p) = p {
                        slot_inputs(p, shaders, image_size, units);
                    }
                };
                let mut joints = vec![0f32; max_joints() * 16];
                // The frame behind seen-through surfaces is copied once a frame.
                let mut behind_copied = false;
                // The outline first (back faces pushed out), then opaque, then blended, each in tree order.
                let passes: &[(bool, bool)] = if moves {
                    if style.outline > 0.0 { &[(true, false), (false, false)] } else { &[(false, false)] }
                } else if pick == 3 {
                    // A shadow map: what blocks the light, opaque surfaces only.
                    &[(false, false)]
                } else if style.outline > 0.0 && pick == 0 { &[(true, false), (false, false), (false, true)] } else { &[(false, false), (false, true)] };
                for &(outline_pass, pass_blend) in passes {
                    // The first surface of the pass puts its program in use.
                    let mut current = None::<u32>;
                    // What the previous surface of this pass set, so a run of equal surfaces (a crowd of one
                    // model) sends only what changes: the program's values while it stays in use, and the
                    // context's bindings and fixed attributes.
                    let mut seen = Seen::default();
                    let mut u = &context.uniforms;
                    // The many-lights values the program in use holds now.
                    let mut lights_set: Option<Rc<super::LightValues>> = None;
                    glCullFace(if outline_pass { FRONT } else { BACK });
                    if pass_blend && pick == 0 {
                        glEnable(BLEND);
                        glBlendFunc(ONE, ONE_MINUS_SRC_ALPHA);
                        // As DrawnUi.Net: the frame behind seen-through surfaces is copied at the start of
                        // the main view's blended pass, before any blended surface.
                        if mirror.is_none() && !behind_copied && has_glass(items) {
                            behind_copied = true;
                            copy_behind(&context.behind, frame, (size.width, size.height), post.is_some());
                        }
                        glDepthMask(0);
                    }
                    // Equal surfaces of several objects (same model, primitive, program and material
                    // values but the color): one instanced draw, led by the first of them.
                    let batched = if instancing && !(outline_pass && style.outline_target.is_some()) && !pass_blend && (pick == 0 || pick == 3) {
                        batch(context, items, &models, &waiting, starts, &programs, base, pass_blend, pick, motion, vp, camera_before, &rows, &planes, &kept, (lod_on, view_proj, size), shadow_bias.get(), &mut |item, i, m, pi| {
                            (many && pick == 0).then(|| Rc::as_ptr(&picks.borrow_mut().surface(shaders.lights, casters, item, item.pose[i], item.scene.sphere(m, pi))) as usize).unwrap_or(0)
                        })
                    } else {
                        HashMap::new()
                    };
                    // A custom fragment stage does not know the depth step: lit at once.
                    let depth_first = pick == 0 && !moves && !outline_pass && !pass_blend && mirror.is_none() && style.fragment.is_none() && prepass();
                    for depth_only in [true, false] {
                    if depth_only && !depth_first {
                        continue;
                    }
                    if depth_only {
                        glColorMask(0, 0, 0, 0);
                    } else if depth_first {
                        glColorMask(1, 1, 1, 1);
                        glDepthFunc(LEQUAL);
                        // The program in use still skips the lighting: its values for this step go in again.
                        current = None;
                        lights_set = None;
                    }
                    for (n, (item, gl)) in items.iter().zip(&models).enumerate() {
                        if waiting[n] {
                            continue;
                        }
                        // Snow and rain are never picked: a tap goes through them. A blob caster draws no map.
                        if (pick > 0 && item.key == crate::PARTICLES) || (pick == 3 && !item.casts) {
                            continue;
                        }
                        let first = starts.map_or(0, |s| s[n]);
                        let scene = item.scene;
                        for (i, node) in scene.nodes.iter().enumerate() {
                            let (Some(m), Some(vaos)) = (node.mesh, node.mesh.and_then(|m| gl.meshes.get(m))) else { continue };
                            if (outline_pass && !style.outlines(item.key, i)) || item.hidden.get(i).copied().unwrap_or(false) {
                                continue;
                            }
                            let skin = node.skin.and_then(|s| scene.skins.get(s));
                            // A skinned mesh is placed by its joints only (glTF ignores its node's
                            // transform); the object's place is in the joints' world matrices.
                            let model = if skin.is_some() { Mat4::IDENTITY } else { item.pose[i] };
                            // The joints are posed once per node, at its first surface drawn in this pass
                            // (none in a pass that draws none of it, as the blended pass of an opaque crowd).
                            let mut posed = false;
                            // The node's matrices go to the program of its first surface (again
                            // when a surface after it takes another program).
                            let mut node_set = false;
                            for (pi, (p, prim_gl)) in scene.meshes[m].iter().zip(vaos).enumerate() {
                                let material = p.material.and_then(|i| scene.materials.get(i));
                                let changed = p.material.and_then(|i| item.materials.get(i));
                                let (plain, skinned, cut) = p.material.and_then(|m| programs.get(first + m)).copied().unwrap_or((base.0, base.1, 0.0));
                                let program = if skin.is_some() && !p.joints.is_empty() { skinned } else { plain };
                                let blend = material.is_some_and(|m| m.blend) || program.is_some_and(|p| p.blend) || changed.is_some_and(|c| c.transmission.is_some_and(|t| t[0] > 0.0));
                                // A cut surface leaves holes: it writes its depth where it is lit.
                                if changed.is_some_and(|c| c.hidden) || blend != pass_blend || depth_only && cut > 0.0 {
                                    continue;
                                }
                                if !kept[n] && !super::may_show(&planes, item, i, m, pi, pick == 3) {
                                    continue;
                                }
                                let lead = batched.get(&(n, i, pi)).copied();
                                if lead == Some(None) {
                                    continue;
                                }
                                // Drawn alone: its twin without the per-copy inputs, once built.
                                let program = if lead.is_none() {
                                    let (plain, skinned, _) = p.material.and_then(|m| programs_one.get(first + m)).copied().unwrap_or((base_one.0, base_one.1, 0.0));
                                    if skin.is_some() && !p.joints.is_empty() { skinned } else { plain }.or(program)
                                } else {
                                    program
                                };
                                // Keep picking, depth shadows and outlines on built-in programs.
                                let program = if let (Some((source, _)), 0, false) = (style.fragment.filter(|_| !moves), pick, outline_pass) {
                                    let skinned = skin.is_some() && !p.joints.is_empty();
                                    context.fragments.get(&(source, skinned)).and_then(|p| p.as_ref().ok()).or(program)
                                } else { program };
                                let id = program.map_or(context.program, |p| p.program);
                                if current != Some(id) {
                                    current = Some(id);
                                    u = program.map_or(&context.uniforms, |p| &p.uniforms);
                                    use_program(program, u, outline_pass, depth_only);
                                    node_set = false;
                                    lights_set = None;
                                    seen = Seen::default();
                                }
                                // Many lights: this surface's own (the program's first ones were the control's).
                                if let (true, Some(sp)) = (many && pick == 0 && !depth_only && !moves, program) {
                                    let values = picks.borrow_mut().surface(shaders.lights, casters, item, item.pose[i], scene.sphere(m, pi));
                                    if lights_set.as_ref().is_none_or(|v| !Rc::ptr_eq(v, &values)) {
                                        write_values(sp, &values.uniforms);
                                        seen = Seen::default();
                                        if !values.shadow_light.is_empty() {
                                            glUniform1iv(u.shadow_light, values.shadow_light.len() as i32, values.shadow_light.as_ptr());
                                        }
                                        lights_set = Some(values);
                                    }
                                }
                                if !node_set {
                                    node_set = true;
                                    if let Some(skin) = skin {
                                        if !posed {
                                            posed = true;
                                            super::over_joints(scene, skin, max_joints());
                                            for (j, (joint, ibm)) in skin.joints.iter().zip(&skin.inverse_bind).take(max_joints()).enumerate() {
                                                joints[j * 16..j * 16 + 16].copy_from_slice(&(item.pose[*joint] * *ibm).to_cols_array());
                                            }
                                        }
                                        glUniformMatrix4fv(u.joints, skin.joints.len().min(max_joints()) as i32, 0, joints.as_ptr());
                                    }
                                    glUniformMatrix4fv(u.model, 1, 0, model.to_cols_array().as_ptr());
                                    if motion && pick == 0 {
                                        // Where the node was the frame before: its camera, its matrix then
                                        // (a new object: where it is now, no blur).
                                        let was = if skin.is_some() { Some(Mat4::IDENTITY) } else { item.before.and_then(|b| b.get(i)).copied() };
                                        let before = match was {
                                            Some(m) => camera_before.unwrap_or(vp) * m,
                                            None => vp * model,
                                        };
                                        glUniformMatrix4fv(u.before, 1, 0, before.to_cols_array().as_ptr());
                                    }
                                    // Ambient occlusion alone: opaque surfaces write their depth.
                                    let velocity = if motion && pick == 0 { if pass_blend { 0 } else { second_out } } else if pick == 0 && !pass_blend && second_out == super::DEPTH_OUT { second_out } else { 0 };
                                    if seen.velocity != Some(velocity) { seen.velocity = Some(velocity); glUniform1i(u.velocity, velocity); }
                                    if u.mouse >= 0 && seen.mouse != Some(item.mouse) {
                                        seen.mouse = Some(item.mouse);
                                        glUniform4fv(u.mouse, 1, item.mouse.as_ptr());
                                    }
                                    if u.field >= 0 && seen.field != Some(item.field) {
                                        seen.field = Some(item.field);
                                        glUniformMatrix4fv(u.field, 1, 0, item.field.to_cols_array().as_ptr());
                                    }
                                }
                                let color = changed.and_then(|c| c.color).unwrap_or(material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.color));
                                let rough = changed.and_then(|c| c.roughness).unwrap_or(material.map_or(1.0, |m| m.roughness));
                                if seen.rough != Some(rough) { seen.rough = Some(rough); glUniform1f(u.rough, rough); }
                                if seen.cut != Some(cut) { seen.cut = Some(cut); glUniform1f(u.cut, cut); }
                                let texture = match changed.and_then(|c| c.image.as_ref()) {
                                    Some(image) => context.images.get(&(Rc::as_ptr(&image.0) as usize)).map(|e| &e.1),
                                    None => material.and_then(|m| m.texture).and_then(|t| gl.textures.get(t)),
                                };
                                let cull = !(material.is_some_and(|m| m.double_sided) && !outline_pass);
                                if seen.cull != Some(cull) { seen.cull = Some(cull); if cull { glEnable(CULL_FACE) } else { glDisable(CULL_FACE) } }
                                if seen.color != Some(color) { seen.color = Some(color); glUniform4fv(u.color, 1, color.as_ptr()); }
                                if pick == 1 {
                                    ids.push((item.key, i, pi));
                                    glUniform1f(u.pick_id, ids.len() as f32);
                                }
                                if u.material >= 0 {
                                    let v = p.material.map_or(-1, |m| m as i32);
                                    if seen.material != Some(v) { seen.material = Some(v); glUniform1i(u.material, v); }
                                }
                                if u.material_image >= 0 {
                                    // The material's base texture, else a 1 x 1 of its color (sRGB, as images are).
                                    let own = texture.copied().unwrap_or_else(|| context.color_textures.get(&srgb8(color)).copied().unwrap_or(0));
                                    if u.material_image_resolution >= 0 {
                                        let size = match changed.and_then(|c| c.image.as_ref()) {
                                            Some(image) => (image.0.1, image.0.2),
                                            None => material.and_then(|m| m.texture).and_then(|t| item.scene.images.get(t)).map_or((1, 1), |i| (i.1, i.2)),
                                        };
                                        let size = (size.0 as f32, size.1 as f32);
                                        if seen.image_size != Some(size) { seen.image_size = Some(size); glUniform2f(u.material_image_resolution, size.0, size.1); }
                                    }
                                    if seen.own != Some(own) {
                                        seen.own = Some(own);
                                        glActiveTexture(TEXTURE0 + 2 + units);
                                        bind_sampler(2 + units, context.child_sampler);
                                        glBindTexture(TEXTURE_2D, own);
                                        glActiveTexture(TEXTURE0);
                                    }
                                }
                                let maps = material.map_or_else(Default::default, |m| m.maps);
                                let mut map = |unit: u32, image: Option<usize>| -> i32 {
                                    let t = image.and_then(|i| gl.textures.get(i)).copied();
                                    if let Some(t) = t {
                                        if seen.maps_bound[unit as usize] != Some(t) {
                                            seen.maps_bound[unit as usize] = Some(t);
                                            glActiveTexture(TEXTURE0 + MAP_UNIT + unit);
                                            glBindTexture(TEXTURE_2D, t);
                                            glActiveTexture(TEXTURE0);
                                        }
                                    }
                                    (t.is_some() as i32) << unit
                                };
                                let on = if pick == 0 {
                                    map(0, maps.normal.map(|n| n.0)) | map(1, maps.metal_rough) | map(2, maps.emissive_map) | map(3, maps.occlusion.map(|o| o.0)) | (maps.unlit as i32) << 4 | ((!p.map_uvs[0].is_empty() as i32) << 5)
                                } else {
                                    0
                                };
                                let coat = changed.and_then(|c| c.clearcoat).unwrap_or(maps.clearcoat);
                                if u.clearcoat >= 0 && seen.clearcoat != Some(coat) { seen.clearcoat = Some(coat); glUniform2f(u.clearcoat, coat[0], coat[1]); }
                                let mut trans = changed.and_then(|c| c.transmission).unwrap_or(maps.transmission);
                                // The mirror floor's pass and picks draw glass as clear as its alpha says.
                                if mirror.is_some() || pick != 0 || !pass_blend { trans[0] = 0.0; }
                                if u.transmission >= 0 && seen.transmission != Some(trans) { seen.transmission = Some(trans); glUniform3fv(u.transmission, 1, trans.as_ptr()); }
                                let aniso = changed.and_then(|c| c.anisotropy).unwrap_or(maps.anisotropy);
                                if u.anisotropy >= 0 && seen.anisotropy != Some(aniso) { seen.anisotropy = Some(aniso); glUniform3fv(u.anisotropy, 1, [aniso[0], aniso[1].cos(), aniso[1].sin()].as_ptr()); }
                                let values = (on, maps.normal.map_or(1.0, |n| n.1), maps.metallic, maps.emissive, maps.occlusion.map_or(1.0, |o| o.1), texture.is_some() as i32);
                                if seen.values != Some(values) {
                                    seen.values = Some(values);
                                    glUniform1i(u.maps, values.0);
                                    glUniform1f(u.normal_scale, values.1);
                                    glUniform1f(u.metal, values.2);
                                    glUniform3fv(u.emissive, 1, values.3.as_ptr());
                                    glUniform1f(u.occlusion_strength, values.4);
                                    glUniform1i(u.textured, values.5);
                                }
                                let tex0 = texture.copied().unwrap_or(0);
                                if seen.tex0 != Some(tex0) { seen.tex0 = Some(tex0); glBindTexture(TEXTURE_2D, tex0); }
                                if let Some(weights) = item.morphs.get(&i) {
                                    let tex = &gl.morphs[&(m, pi)];
                                    glActiveTexture(TEXTURE0 + MORPH_UNIT);
                                    unbind_sampler(MORPH_UNIT);
                                    glBindTexture(TEXTURE_2D,*tex);
                                    glActiveTexture(TEXTURE0);
                                    glUniform1i(u.morph_count,weights.len().min(8) as i32);
                                    glUniform4fv(u.morph_weights, 2, crate::morph::eight(weights).as_ptr());

                                }
                                let level = match lead {
                                    Some(Some((_, _, level))) => level,
                                    _ => super::lod_level(lod_on, item, i, m, pi, (view_proj, size), shadow_bias.get()),
                                };
                                if level > 0 && prim_gl.2.get().is_none() {
                                    // Uploading its levels unbinds the current vertex array.
                                    seen.vao = None;
                                }
                                let (vao, count) = level_surface(scene, m, pi, prim_gl, level);
                                let new_vao = seen.vao != Some(vao);
                                if new_vao { seen.vao = Some(vao); glBindVertexArray(vao); }
                                if p.colors.is_empty() && !seen.white {
                                    seen.white = true;
                                    glVertexAttrib4f(7, 1.0, 1.0, 1.0, 1.0);
                                }
                                if p.tangents.is_empty() && !seen.no_tangents {
                                    seen.no_tangents = true;
                                    glVertexAttrib4f(6, 0.0, 0.0, 0.0, 0.0);
                                }
                                if p.joints.is_empty() {
                                    // Array state is the vertex array's own, the fixed values the context's.
                                    if new_vao {
                                        glDisableVertexAttribArray(3);
                                        glDisableVertexAttribArray(4);
                                    }
                                    if !seen.no_joints {
                                        seen.no_joints = true;
                                        glVertexAttrib4f(3, 0.0, 0.0, 0.0, 0.0);
                                        glVertexAttrib4f(4, 1.0, 0.0, 0.0, 0.0);
                                    }
                                }
                                match lead {
                                    Some(Some((start, copies, _))) => {
                                        glUniform1i(u.instanced, 1);
                                        glBindBuffer(ARRAY_BUFFER, context.instancing.get().0);
                                        // Per copy: its matrix's 3 rows, its color, and (motion blur only) its
                                        // matrix the frame before; each attribute is fetched per vertex.
                                        // (location, float in the copy): rows 7-9, color 10, field place 15, before 11-14.
                                        let before = [(11, 20), (12, 24), (13, 28), (14, 32)];
                                        let used = [(7u32, 0usize), (8, 4), (9, 8), (10, 12), (15, 16)].into_iter().chain(before.into_iter().filter(|_| motion && pick == 0));
                                        for (at, offset) in used {
                                            glEnableVertexAttribArray(at);
                                            glVertexAttribPointer(at, 4, FLOAT, 0, INSTANCE_FLOATS as i32 * 4, (start * INSTANCE_FLOATS + offset) * 4);
                                            glVertexAttribDivisor(at, 1);
                                        }
                                        glDrawElementsInstanced(TRIANGLES, count, UNSIGNED_INT, 0, copies as i32);
                                        for at in 7..16u32 {
                                            glDisableVertexAttribArray(at);
                                        }
                                        glBindBuffer(ARRAY_BUFFER, 0);
                                        glUniform1i(u.instanced, 0);
                                        seen.vao = None;
                                        seen.white = false;
                                    }
                                    _ => glDrawElements(TRIANGLES, count, UNSIGNED_INT, 0),
                                }
                                if item.morphs.contains_key(&i) { glUniform1i(u.morph_count, 0); }
                            }
                        }
                    }
                    }
                }
                glDepthFunc(LESS);
                };
                timer_draw();
                // Shadows first: each casting light's depth map, the objects seen from the light.
                let casters = style.shadows.as_ref().map_or(&[][..], |s| &s.casters[..]);
                if let Some(map) = style.shadows.as_ref().filter(|_| !casters.is_empty()).map(|s| s.map) {
                    timer_pass("shadows");
                    let t = target.as_mut().expect("made above");
                    if t.shadow_map_size != map {
                        for (frame, depth) in t.shadow_maps.drain(..) {
                            glDeleteFramebuffers(1, &frame);
                            glDeleteTextures(1, &depth);
                        }
                        t.shadow_map_size = map;
                        t.shadow_key = None;
                    }
                    while t.shadow_maps.len() < casters.len() {
                        t.shadow_maps.push(shadow_map(map));
                        t.shadow_key = None;
                    }
                    // The depth maps stay while what they show stays (the lights, the objects' places,
                    // what is hidden): a still scene under a moving camera draws them once. Slot
                    // programs that move vertices or cut surfaces away (movement, alpha slots) can
                    // change them every frame: with those, drawn every frame. Snow and rain cast no
                    // shadow: their slots never redraw the maps.
                    let moving = |s: &Slots| s.get(crate::shaders::Slot::Movement).is_some() || s.get(crate::shaders::Slot::Alpha).is_some();
                    let still = !moving(shaders.slots) && items.iter().filter(|i| i.key != crate::PARTICLES).all(|i| i.materials.iter().all(|m| !moving(&m.shaders)));
                    let key = still.then(|| super::shadow_key(casters, items, &waiting));
                    if key.is_none() || key != t.shadow_key {
                        t.shadow_key = key;
                        glColorMask(0, 0, 0, 0);
                        glEnable(POLYGON_OFFSET_FILL);
                        for (c, &(fbo, _)) in casters.iter().zip(&t.shadow_maps) {
                            glBindFramebuffer(FRAMEBUFFER, fbo);
                            glViewport(0, 0, map, map);
                            glClear(0x0100);
                            // 24 bits here, 16 on Vulkan: 4 of its steps are 4 x 256 of these.
                            // In steps of the map's format: 16 bits take Vulkan's 4.
                            glPolygonOffset(1.5, if c.even() && !crate::coarse_shadows() { 1024.0 } else { 4.0 });
                            shadow_bias.set(c.bias);
                            run(c.view_proj, 3, &mut Vec::new(), None);
                        }
                        shadow_bias.set(0.0);
                        glDisable(POLYGON_OFFSET_FILL);
                        glColorMask(1, 1, 1, 1);
                    }
                    glBindFramebuffer(FRAMEBUFFER, frame);
                    glViewport(0, 0, size.width, size.height);
                    for (k, &(_, depth)) in t.shadow_maps.iter().take(casters.len()).enumerate() {
                        glActiveTexture(TEXTURE0 + SHADOW_UNIT + k as u32);
                        unbind_sampler(SHADOW_UNIT + k as u32);
                        glBindTexture(TEXTURE_2D, depth);
                    }
                    glActiveTexture(TEXTURE0);
                }
                timer_pass("scene");
                if let (true, Some(p)) = (apart, target.as_ref().and_then(|t| t.post.as_ref())) {
                    // The same surfaces at the same places, the nearest one's move and depth.
                    glBindFramebuffer(FRAMEBUFFER, p.from_depth.2);
                    glClear(0x4000 | 0x0100);
                    moves.set(true);
                    if let Some((m, vp)) = style.mirror.as_ref().filter(|_| mirror_ready).and_then(|m| m.view_proj(view_proj).map(|vp| (m, vp))) {
                        glFrontFace(CW);
                        run(vp, 0, &mut Vec::new(), Some(m));
                        glFrontFace(CCW);
                    }
                    run(view_proj, 0, &mut Vec::new(), None);
                    moves.set(false);
                    glBindFramebuffer(FRAMEBUFFER, frame);
                }
                // The mirror floor first: the scene mirrored across the floor (its turn flips the
                // triangles' winding), faded, over nothing; the camera above the floor sees it
                // behind everything that stands on the floor.
                let mirror = style.mirror.as_ref().filter(|_| mirror_ready).and_then(|m| m.view_proj(view_proj).map(|vp| (m, vp)));
                if let Some((m, vp)) = mirror {
                    glFrontFace(CW);
                    run(vp, 0, &mut Vec::new(), Some(m));
                    glFrontFace(CCW);
                    glDisable(BLEND);
                    glDepthMask(1);
                }
                // The environment behind everything: no depth, the scene draws over it (under the
                // reflection, where one is drawn).
                if let Some((e, (texture, _))) = env.filter(|e| e.0.background) {
                    let pp = context.post.get_or_init(|| post_programs(context));
                    let (prog, [env_at, look, inverse, hdr, tone, exposure]) = pp.env;
                    glUseProgram(prog);
                    glBindVertexArray(pp.vao);
                    glDisable(DEPTH_TEST);
                    glDepthMask(0);
                    glActiveTexture(TEXTURE0 + ENV_UNIT);
                    glBindTexture(TEXTURE_2D, texture);
                    glUniform1i(env_at, ENV_UNIT as i32);
                    glUniform4fv(look, 1, e.look().as_ptr());
                    glUniformMatrix4fv(inverse, 1, 0, view_proj.inverse().to_cols_array().as_ptr());
                    glUniform1i(hdr, post.is_some() as i32);
                    glUniform1i(tone, (style.tone.0 == crate::ToneMapping::AcesFilmic) as i32);
                    glUniform1f(exposure, style.tone.1);
                    if mirror.is_some() {
                        // Under the reflection: only what it leaves uncovered.
                        glEnable(BLEND);
                        glBlendFunc(ONE_MINUS_DST_ALPHA, ONE);
                    }
                    glDrawArrays(TRIANGLES, 0, 3);
                    glDisable(BLEND);
                    glActiveTexture(TEXTURE0);
                    glEnable(DEPTH_TEST);
                    glDepthMask(1);
                }
                run(view_proj, 0, &mut Vec::new(), None);
                // The floor showing the shadows, over what is drawn, under nothing that stands on it.
                if let (Some(s), Some(g)) = (style.shadows.as_ref().filter(|s| s.ground > 0.0 && !s.casters.is_empty()), style.shadows.as_ref().and_then(|s| context.ground[s.grid as usize - 1].as_ref())) {
                    glUseProgram(g.program);
                    glUniformMatrix4fv(g.uniforms.view_proj, 1, 0, view_proj.to_cols_array().as_ptr());
                    glUniformMatrix4fv(g.to_world, 1, 0, s.ground_to_world.to_cols_array().as_ptr());
                    glUniform1f(g.darkness, s.ground);
                    shadow_uniforms(&g.uniforms, Some(s));
                    let quad: Vec<f32> = s.ground_quad.iter().flat_map(|v| v.to_array()).collect();
                    glBindVertexArray(g.vao);
                    glBindBuffer(ARRAY_BUFFER, g.vbo);
                    glBufferData(ARRAY_BUFFER, (quad.len() * 4) as isize, quad.as_ptr().cast(), 0x88E8); // DYNAMIC_DRAW
                    glEnable(BLEND);
                    glBlendFunc(ONE, ONE_MINUS_SRC_ALPHA);
                    glDepthMask(0);
                    glDisable(CULL_FACE);
                    glDrawArrays(0x0006, 0, 4); // TRIANGLE_FAN
                    glDepthMask(1);
                    glDisable(BLEND);
                }
                // Blob shadows, as the floor: over what is drawn, under nothing that stands on them.
                if let (Some(b), Some(g)) = (style.blobs.as_ref().filter(|b| !b.strip.is_empty()), context.blob.as_ref()) {
                    glUseProgram(g.program);
                    glUniformMatrix4fv(g.uniforms.view_proj, 1, 0, view_proj.to_cols_array().as_ptr());
                    glUniformMatrix4fv(g.to_world, 1, 0, b.ground_to_world.to_cols_array().as_ptr());
                    glUniform1f(g.darkness, b.z);
                    glBindVertexArray(g.vao);
                    glBindBuffer(ARRAY_BUFFER, g.vbo);
                    glBufferData(ARRAY_BUFFER, (b.strip.len() * 4) as isize, b.strip.as_ptr().cast(), 0x88E8); // DYNAMIC_DRAW
                    glEnable(BLEND);
                    glBlendFunc(ONE, ONE_MINUS_SRC_ALPHA);
                    glDepthMask(0);
                    glDisable(CULL_FACE);
                    glDrawArrays(0x0005, 0, (b.strip.len() / 3) as i32); // TRIANGLE_STRIP
                    glDepthMask(1);
                    glDisable(BLEND);
                }
                let target = target.as_mut().expect("made above");
                // A pick read earlier: answered once the GPU has its pixels (never waited for).
                if let Some(p) = &target.pending
                    && let Some(read) = read_back(p.fence, target.pick_buffer)
                {
                    let p = target.pending.take().expect("checked");
                    PICKS.with_borrow_mut(|r| r.answered.push((p.request, PickOutcome::Found(super::picked(&p.surfaces, read)))));
                }
                if let Some(request) = style.pick {
                    let taken = target.pending.is_none();
                    PICKS.with_borrow_mut(|r| r.taken = Some(taken));
                    match pick_target(context) {
                        _ if !taken => {}
                        None => PICKS.with_borrow_mut(|r| r.answered.push((request, PickOutcome::Cpu))),
                        Some(fbo) => {
                            glDisable(BLEND);
                            glDepthMask(1);
                            glBindFramebuffer(FRAMEBUFFER, fbo);
                            glViewport(0, 0, 1, 1);
                            // The picked pixel made the whole 1 x 1 target.
                            let (w, h) = (size.width as f32, size.height as f32);
                            let (nx, ny) = ((request.x + 0.5) / w * 2.0 - 1.0, 1.0 - (request.y + 0.5) / h * 2.0);
                            let vp = Mat4::from_scale(glam::Vec3::new(w, h, 1.0)) * Mat4::from_translation(glam::Vec3::new(-nx, -ny, 0.0)) * view_proj;
                            let mut surfaces = Vec::new();
                            let fence = read_async().then(|| {
                                if target.pick_buffer == 0 {
                                    glGenBuffers(1, &mut target.pick_buffer);
                                }
                                // Respecified per pick: a fresh store, so the browser's readback copy starts clean.
                                glBindBuffer(PIXEL_PACK_BUFFER, target.pick_buffer);
                                glBufferData(PIXEL_PACK_BUFFER, 32, std::ptr::null(), 0x88E1); // STREAM_READ
                            });
                            let mut read = [[0f32; 4]; 2];
                            for (mode, out) in read.iter_mut().enumerate() {
                                glClearColor(0.0, 0.0, 0.0, 0.0);
                                glClear(0x4000 | 0x0100);
                                run(vp, mode as i32 + 1, &mut surfaces, None);
                                // Into the buffer (offset 0, 16) without waiting, or here and now.
                                let to = if fence.is_some() { (mode * 16) as *mut u8 } else { out.as_mut_ptr().cast() };
                                glReadPixels(0, 0, 1, 1, RGBA, FLOAT, to);
                            }
                            if fence.is_some() {
                                glBindBuffer(PIXEL_PACK_BUFFER, 0);
                                target.pending = Some(Picking { request, fence: fence_sync(), surfaces });
                            } else {
                                PICKS.with_borrow_mut(|r| r.answered.push((request, PickOutcome::Found(super::picked(&surfaces, read)))));
                            }
                            glViewport(0, 0, size.width, size.height);
                        }
                    }
                }
                glBindVertexArray(0);
                for k in (0..=units + reads_material as u32).filter(|_| slotted_draw) {
                    glActiveTexture(TEXTURE0 + 1 + k);
                    glBindTexture(TEXTURE_2D, 0);
                    bind_sampler(1 + k, 0);
                }
                for unit in [TRANSMIT_UNIT].into_iter().chain(MAP_UNIT..MAP_UNIT + 4).chain(SHADOW_UNIT..SHADOW_UNIT + MAX_CASTERS as u32).chain([JOINT_UNIT,MORPH_UNIT]) {
                    glActiveTexture(TEXTURE0 + unit);
                    glBindTexture(TEXTURE_2D, 0);
                }
                glActiveTexture(TEXTURE0);
                glBindTexture(TEXTURE_2D, 0);
                glUseProgram(0);
                glDisable(DEPTH_TEST);
                glDisable(CULL_FACE);
                glDisable(BLEND);
                glDepthMask(1);
                if let Some(p) = target.post.as_ref().filter(|p| p.from_depth.0 != 0 && p.motion.is_none()) {
                    glBindFramebuffer(READ_FRAMEBUFFER, frame);
                    glBindFramebuffer(DRAW_FRAMEBUFFER, p.from_depth.0);
                    glBlitFramebuffer(0, 0, size.width, size.height, 0, 0, size.width, size.height, DEPTH_BUFFER_BIT, NEAREST);
                }
                if let Some(msaa) = msaa {
                    timer_pass("resolve");
                    glBindFramebuffer(READ_FRAMEBUFFER, msaa);
                    glBindFramebuffer(DRAW_FRAMEBUFFER, resolved);
                    if second != 0 {
                        // One target at a time: the color, then the velocity / depth.
                        glReadBuffer(COLOR_ATTACHMENT0);
                        glDrawBuffers(1, [COLOR_ATTACHMENT0].as_ptr());
                        glBlitFramebuffer(0, 0, size.width, size.height, 0, 0, size.width, size.height, COLOR_BUFFER_BIT, NEAREST);
                        glReadBuffer(COLOR_ATTACHMENT0 + 1);
                        glDrawBuffers(2, [0, COLOR_ATTACHMENT0 + 1].as_ptr());
                        glBlitFramebuffer(0, 0, size.width, size.height, 0, 0, size.width, size.height, COLOR_BUFFER_BIT, NEAREST);
                        glReadBuffer(COLOR_ATTACHMENT0);
                        glDrawBuffers(2, [COLOR_ATTACHMENT0, COLOR_ATTACHMENT0 + 1].as_ptr());
                    } else {
                        glBlitFramebuffer(0, 0, size.width, size.height, 0, 0, size.width, size.height, COLOR_BUFFER_BIT, NEAREST);
                    }
                    // The multisampled frame is resolved: its samples and depth never go to memory.
                    glBindFramebuffer(DRAW_FRAMEBUFFER, msaa);
                    invalidate(if second != 0 { &[COLOR_ATTACHMENT0, COLOR_ATTACHMENT0 + 1, DEPTH_ATTACHMENT] } else { &[COLOR_ATTACHMENT0, DEPTH_ATTACHMENT] });
                } else {
                    // Nothing reads the depth after the scene.
                    glBindFramebuffer(DRAW_FRAMEBUFFER, resolved);
                    invalidate(&[DEPTH_ATTACHMENT]);
                }
                if let Some(p) = target.post.as_ref() {
                    let ao = style.ambient_occlusion.map(|(a, radius)| (a, radius, view_proj.inverse()));
                    let dof = style.depth_of_field.map(|d| (d, view_proj.inverse()));
                    let custom = style.post_chain.map(|chain| chain.0.passes.last().unwrap().source.as_str())
                        .or(style.post_shader).and_then(|text| post_custom(context, text, false)).map(|c| (c, &style.shaders, view_proj.inverse()));
                    post_passes(context, p, style.bloom, style.motion_blur, ao, style.light_shafts, dof, custom, style.post_chain, style.tone, output, msaa.is_none() && style.samples.0 > 0 && !super::debug_flag("noaa"));
                }
                timer_done();
                glBindFramebuffer(FRAMEBUFFER, 0);
                glBindBuffer(ARRAY_BUFFER, 0);
            }
        });
        gpu.reset_gl_state();
        // SAFETY: the texture lives with the control's target; the frame drawing it ends before the
        // next draw into it (WebGL runs one queue in order).
        unsafe { gpu.import_gl_texture(color, GlTarget::Texture2D, RGBA8, size, SurfaceOrigin::BottomLeft, ColorType::RGBA8888) }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod metal;

#[cfg(test)]
mod shafts_tests {
    use drawnui::prelude::Color;
    use drawnui::lights::Light;
    use glam::{Mat4, Vec3};

    /// The sun is where its rays come from: ahead of a camera looking into the light, on screen
    /// above the middle for a sun a little over the horizon; behind the camera no shafts; no
    /// directional light, none.
    #[test]
    fn the_sun_is_seen_where_its_rays_come_from() {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let view_proj = Mat4::perspective_rh_gl(50f32.to_radians(), 1.0, 0.1, 100.0) * view;
        let sun = |direction: [f32; 3]| [Light::Sky { top: Color::WHITE, bottom: Color::BLACK }, Light::Directional { direction, color: Color::WHITE, intensity: 1.0 }];
        let shafts = crate::LightShafts::default();
        // Rays toward +z and a little down: the sun ahead of the camera, a little up.
        let s = super::shafts_of(shafts, &sun([0.0, -0.2, 1.0]), Mat4::IDENTITY, view_proj);
        assert!(s.seen, "the sun ahead is seen");
        assert!((s.sun[0] - 0.5).abs() < 1e-3 && s.sun[1] > 0.55 && s.sun[1] < 0.9, "above the middle: {:?}", s.sun);
        assert!(s.color.iter().all(|c| (*c - 0.6).abs() < 1e-3), "white at strength 0.6: {:?}", s.color);
        // The lights' space turned: `to_world` brings the direction back.
        let swap = Mat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let t = super::shafts_of(shafts, &sun([0.0, 1.0, -0.2]), swap, view_proj);
        assert!(t.seen && (t.sun[1] - s.sun[1]).abs() < 1e-4, "the same sun in z-up lights: {:?}", t.sun);
        assert!(!super::shafts_of(shafts, &sun([0.0, -0.2, -1.0]), Mat4::IDENTITY, view_proj).seen, "behind the camera");
        assert!(!super::shafts_of(shafts, &[Light::Sky { top: Color::WHITE, bottom: Color::BLACK }], Mat4::IDENTITY, view_proj).seen, "no sun");
    }
}

#[cfg(test)]
mod mirror_tests {
    use glam::{Mat4, Vec3};

    #[test]
    fn the_floor_mirrors_the_model_under_it() {
        // A model from z 1 to 3 in ground space (z up), ground space turned to y up in the world.
        let to_world = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let m = super::mirror_of(crate::MirrorFloor::default(), (Vec3::new(-1.0, -1.0, 1.0), Vec3::new(1.0, 1.0, 3.0)), to_world);
        let top = to_world.transform_point3(Vec3::new(0.5, 0.0, 3.0));
        let seen = m.matrix.transform_point3(top);
        assert!((seen - to_world.transform_point3(Vec3::new(0.5, 0.0, -1.0))).length() < 1e-5, "mirrored under the floor: {seen}");
        let height = |p: Vec3| m.plane[0] * p.x + m.plane[1] * p.y + m.plane[2] * p.z + m.plane[3];
        assert!((height(top) - 2.0).abs() < 1e-5 && height(seen) < 0.0, "heights {} {}", height(top), height(seen));
        // Gone at half the model's height (2): 1 / 1.
        assert!((m.fade[0] - 0.35).abs() < 1e-6 && (m.fade[1] - 1.0).abs() < 1e-5, "{:?}", m.fade);
        // A camera above the floor sees the reflection, one below it does not.
        let camera = |y: f32| Mat4::perspective_rh_gl(0.8, 1.0, 0.1, 100.0) * Mat4::look_at_rh(Vec3::new(0.0, y, 8.0), Vec3::new(0.0, 2.0, 0.0), Vec3::Y);
        assert!(m.view_proj(camera(4.0)).is_some());
        assert!(m.view_proj(camera(0.5)).is_none());
        assert!(super::mirror_of(crate::MirrorFloor { strength: 0.0, fade: 0.5 }, (Vec3::ZERO, Vec3::ONE), Mat4::IDENTITY).view_proj(camera(4.0)).is_none());
    }
}

#[cfg(test)]
mod shader_text_tests {
    /// A Windows checkout with core.autocrlf=true hands the files in `shaders/` CRLF line ends, so
    /// the composed text keeps `\r\n`. Nothing then fails: `replacen("//DUI_SLOTS\n", ...)` simply
    /// stops matching and every slotted surface quietly draws as its plain material -- black slot
    /// cubes, plain balls, a Glow floor with no colored lights. Caught once on Windows; this is
    /// what stops it coming back.
    #[test]
    fn the_composed_shaders_have_no_carriage_returns() {
        for (name, text) in [
            ("main_vs", include_str!(concat!(env!("OUT_DIR"), "/main_vs.glsl"))),
            ("main_fs", include_str!(concat!(env!("OUT_DIR"), "/main_fs.glsl"))),
            ("post_vs", include_str!(concat!(env!("OUT_DIR"), "/post_vs.glsl"))),
            ("post_down_fs", include_str!(concat!(env!("OUT_DIR"), "/post_down_fs.glsl"))),
            ("post_up_fs", include_str!(concat!(env!("OUT_DIR"), "/post_up_fs.glsl"))),
            ("post_last_fs", include_str!(concat!(env!("OUT_DIR"), "/post_last_fs.glsl"))),
            ("post_tiles_fs", include_str!(concat!(env!("OUT_DIR"), "/post_tiles_fs.glsl"))),
            ("post_near_fs", include_str!(concat!(env!("OUT_DIR"), "/post_near_fs.glsl"))),
            ("post_blur_fs", include_str!(concat!(env!("OUT_DIR"), "/post_blur_fs.glsl"))),
            ("post_shafts_fs", include_str!(concat!(env!("OUT_DIR"), "/post_shafts_fs.glsl"))),
            ("post_dof_fs", include_str!(concat!(env!("OUT_DIR"), "/post_dof_fs.glsl"))),
            ("env_background_vs", include_str!(concat!(env!("OUT_DIR"), "/env_background_vs.glsl"))),
            ("env_background_fs", include_str!(concat!(env!("OUT_DIR"), "/env_background_fs.glsl"))),
        ] {
            assert!(!text.contains('\r'), "{name} kept a carriage return: the slot markers will not match and surfaces will draw plain");
        }
    }

    /// The pieces that were macros are still pulled in: a missing include would leave a program
    /// without `dui_tone` or the shadow lookup, which only the shader compiler would notice.
    #[test]
    fn the_shared_pieces_are_included() {
        let last = include_str!(concat!(env!("OUT_DIR"), "/post_last_fs.glsl"));
        assert!(last.contains("vec3 dui_tone(vec3 c)"), "the last pass carries the tone mapping");
        let main = include_str!(concat!(env!("OUT_DIR"), "/main_fs.glsl"));
        assert!(main.contains("vec3 dui_tone(vec3 c)") && main.contains("dui_env_dir"), "the surface shader carries the tone mapping and the environment helpers");
        assert!(!main.contains("//!include"), "every include is resolved");
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;
    use crate::scene::{Maps, Material};

    fn material(alpha: f32, blend: bool, mask: Option<f32>, texture_alpha: u8) -> Material {
        Material { name: String::new(), color: [1.0, 1.0, 1.0, alpha], roughness: 1.0, texture: None, double_sided: false, blend, mask, texture_alpha, maps: Maps::default() }
    }

    #[test]
    fn only_surfaces_that_can_come_out_transparent_cut() {
        let plain = Slots::default();
        assert_eq!(cut_of(Some(&material(1.0, false, None, 255)), None, &plain), 0.0);
        assert_eq!(cut_of(None, None, &plain), 0.0);
        assert_eq!(cut_of(Some(&material(1.0, false, Some(0.5), 255)), None, &plain), 0.5);
        assert_eq!(cut_of(Some(&material(0.5, true, None, 255)), None, &plain), 0.02);
        assert_eq!(cut_of(Some(&material(0.01, false, None, 255)), None, &plain), 0.02);
        // a texel at alpha 0 cuts; 0.5 color over texels at 10 / 255 or more does not
        assert_eq!(cut_of(Some(&material(1.0, false, None, 0)), None, &plain), 0.02);
        assert_eq!(cut_of(Some(&material(0.5, false, None, 11)), None, &plain), 0.0);
        let over = MaterialOverride { color: Some([1.0, 1.0, 1.0, 0.0]), ..Default::default() };
        assert_eq!(cut_of(Some(&material(1.0, false, None, 255)), Some(&over), &plain), 0.02);
        let mut alpha_slot = Slots::default();
        alpha_slot.0[crate::shaders::Slot::Alpha as usize] = Some("half4 main(float2 p) { return half4(1); }".into());
        assert_eq!(cut_of(Some(&material(1.0, false, None, 255)), None, &alpha_slot), 0.02);
    }
}

#[cfg(test)]
mod shadow_tests {
    use super::*;
    use drawnui::lights::Light;
    use drawnui::skia::Color;
    use glam::Vec3;

    #[test]
    fn a_surface_takes_every_sun_and_the_points_that_reach_it_most() {
        let point = |x: f32| Light::Point { position: [x, 0.0, 0.0], color: Color::WHITE, intensity: 1.0, range: 3.0 };
        let sky = Light::Sky { top: Color::WHITE, bottom: Color::BLACK };
        let sun = Light::Directional { direction: [0.0, 0.0, -1.0], color: Color::WHITE, intensity: 1.0 };
        let lights: Vec<Light> = [sky, sun].into_iter().chain((0..20).map(|x| point(x as f32))).collect();
        assert!(many_lights(&lights) && !many_lights(&lights[..9]));
        // Points 7..=13 reach a ball of radius 0.5 at x = 10; they are lights 8..=14 after the sun.
        assert_eq!(nearest_lights(&lights, Vec3::new(10.0, 0.0, 0.0), 0.5), [0, 8, 9, 10, 11, 12, 13, 14]);
        // Far from all of them: the sun alone.
        assert_eq!(nearest_lights(&lights, Vec3::new(100.0, 0.0, 0.0), 0.5), [0]);
    }

    fn bounds() -> (Vec3, Vec3) {
        (Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 2.0))
    }

    fn spot_casting(height: f32, range: f32) -> Mat4 {
        let spot = Light::Spot { position: [0.0, 0.0, height], direction: [0.0, 0.0, -1.0], color: Color::WHITE, intensity: 1.0, range, inner: 10.0, outer: 20.0 };
        shadows(&[spot], Vec3::Z, (Vec3::splat(-1.0), Vec3::ONE), 0.0, None, 0.0, Mat4::IDENTITY, ISize::new(400, 300), None).casters[0].view_proj
    }

    // A 16-bit map (Vulkan) has its depth steps where the model is, not all in front of the light.
    #[test]
    fn a_spots_map_has_its_near_end_well_before_its_far_end() {
        let cases = [(5.0, 0.0), (5.0, 10.0), (5.0, 3.0), (5.0, 1.0), (5.0, 0.001), (200.0, 10.0), (0.2, 0.0), (0.2, 1.0)];
        for (height, range) in cases {
            let m = spot_casting(height, range);
            let depth = |along: f32| {
                let p = m * Vec3::new(0.0, 0.0, height - along).extend(1.0);
                p.z / p.w
            };
            let far = if range > 0.0 { range } else { height + 3f32.sqrt() * 8.0 };
            assert!((depth(far) - 1.0).abs() < 0.01, "{height} {range}: far {}", depth(far));
            let d = depth(far * 0.101);
            assert!((-1.0..=0.999).contains(&d), "{height} {range}: {d}");
            assert!(depth(far * 0.2) < depth(far * 0.4) && depth(far * 0.4) < depth(far), "{height} {range}");
        }
    }

    #[test]
    fn a_part_that_leaves_the_model_toward_the_spot_still_casts() {
        // Two thirds of the way from the model to the light.
        let p = spot_casting(9.0, 0.0) * Vec3::new(0.0, 0.0, 6.5).extend(1.0);
        assert!((-1.0..=1.0).contains(&(p.z / p.w)), "{}", p.z / p.w);
    }

    #[test]
    fn the_first_sun_and_the_first_spot_cast_counted_as_the_light_library_counts() {
        let spot = Light::Spot { position: [0.0, 0.0, 5.0], direction: [0.0, 0.0, -1.0], color: Color::WHITE, intensity: 1.0, range: 0.0, inner: 20.0, outer: 30.0 };
        let sun = Light::Directional { direction: [0.3, 0.2, -1.0], color: Color::WHITE, intensity: 1.0 };
        let lights = [Light::Sky { top: Color::WHITE, bottom: Color::BLACK }, Light::Point { position: [0.0; 3], color: Color::WHITE, intensity: 1.0, range: 0.0 }, spot, sun, sun, spot];
        let s = shadows(&lights, Vec3::Z, bounds(), 0.5, None, 0.35, Mat4::IDENTITY, ISize::new(300, 200), None);
        // Sky is not counted: point 0, spot 1, sun 2; the second sun and spot cast nothing.
        assert_eq!(s.casters.iter().map(|c| c.light).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(s.map, 512);
        // The objects' center lands inside each map.
        for c in &s.casters {
            let p = c.view_proj * Vec3::new(0.0, 0.0, 1.0).extend(1.0);
            let p = p.truncate() / p.w;
            assert!(p.abs().max_element() < 1.0, "{p:?}");
        }
    }

    /// A new object is left out while its programs are built; one on screen whose look changed keeps the picture.
    #[test]
    fn an_object_on_screen_stays_while_its_new_look_is_built() {
        let scene = Rc::new(crate::shapes::Model3D::new().part("ball", crate::shapes::Mesh3D::cylinder(0.3, 1.0), Color::WHITE).to_scene());
        let items: Vec<Item> = [7, 3].map(|key| Item { scene: &scene, pose: &[], before: None, hidden: &[], materials: &[], field: Mat4::IDENTITY, mouse: [0.0; 4], key, casts: true, morphs: Default::default(), skinned: Default::default() }).into();
        let mut shown = Vec::new();
        let mut frame = |waiting: [bool; 2], all: bool| {
            let keep = super::keeps(&shown, false, all, &items, &waiting);
            if !keep {
                super::take_shown(&mut shown);
            }
            (keep, super::kept(), shown.clone())
        };
        assert_eq!(frame([false, true], false), (false, false, vec![7]), "the new one is left out, the other drawn");
        assert_eq!(frame([false, false], false), (false, false, vec![3, 7]));
        assert_eq!(frame([true, false], false), (true, true, vec![3, 7]), "on screen: the picture stays");
        assert_eq!(super::LATE.take(), vec![7], "the one that waits, to be drawn in its old look");
        assert_eq!(frame([false, false], false), (false, false, vec![3, 7]), "its new look");
        assert_eq!(frame([false, false], true), (true, true, vec![3, 7]), "an effect on its way");
    }

    /// The look on screen is kept from the first change until a picture shows the wanted one.
    #[test]
    fn the_look_on_screen_is_kept_until_the_new_one_is_drawn() {
        let mut looks = crate::scene::Looks::new(1);
        let roughness = |l: Option<&[crate::scene::MaterialOverride]>| l.map(|l| l[0].roughness);
        looks[0].roughness = Some(0.1);
        assert_eq!(roughness(looks.before()), None, "never drawn: no look to keep");
        looks.drawn();
        looks[0].roughness = Some(0.2);
        looks[0].roughness = Some(0.3);
        assert_eq!(roughness(looks.before()), Some(Some(0.1)), "the one on screen, not the one between");
        assert_eq!(looks[0].roughness, Some(0.3));
        looks.drawn();
        assert_eq!(roughness(looks.before()), None);
    }

    /// Culling may only drop what its pass draws nowhere: for the scene pass (the camera, `vp *
    /// pose`) and a shadow map's pass (the light, `vp * field * pose`, as main_vs.glsl places it),
    /// a surface with any vertex inside the pass's clip volume is kept. Random cameras, lights,
    /// fields and poses; a culling change that tests the wrong space fails here.
    #[test]
    fn culling_keeps_every_surface_its_pass_draws() {
        let scene = Rc::new(crate::shapes::Model3D::new().part("barrel", crate::shapes::Mesh3D::cylinder(0.3, 1.0), Color::WHITE).to_scene());
        let node = scene.nodes.iter().position(|n| n.mesh.is_some()).expect("a mesh node");
        let mesh = scene.nodes[node].mesh.expect("mesh");
        let mut seed = 0x9E37_79B9u32;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let (mut kept_draws, mut culled) = (0, 0);
        for _ in 0..4000 {
            let mut r = |a: f32, b: f32| a + (b - a) * random();
            let turn = |r: &mut dyn FnMut(f32, f32) -> f32| glam::Quat::from_euler(glam::EulerRot::XYZ, r(-3.0, 3.0), r(-3.0, 3.0), r(-3.0, 3.0));
            let place = |r: &mut dyn FnMut(f32, f32) -> f32, s: f32| Vec3::new(r(-s, s), r(-s, s), r(-s, s));
            let field = Mat4::from_rotation_translation(turn(&mut r), place(&mut r, 6.0));
            let pose = Mat4::from_scale_rotation_translation(Vec3::splat(r(0.5, 2.0)), turn(&mut r), place(&mut r, 6.0));
            let shadow = r(0.0, 1.0) < 0.5;
            let view = Mat4::look_at_rh(place(&mut r, 12.0) + Vec3::new(0.0, 0.0, 15.0), Vec3::ZERO, Vec3::Y);
            let vp = if shadow { Mat4::orthographic_rh_gl(-4.0, 4.0, -4.0, 4.0, 1.0, 40.0) * view } else { Mat4::perspective_rh_gl(0.8, 1.5, 0.5, 60.0) * view };
            let poses = vec![pose; scene.nodes.len()];
            let hidden = vec![false; scene.nodes.len()];
            let item = Item { scene: &scene, pose: &poses, before: None, hidden: &hidden, materials: &[], field, mouse: [0.0; 4], key: 0, casts: true, morphs: Default::default(), skinned: Default::default() };
            let to_clip = vp * if shadow { field * pose } else { pose };
            let drawn = scene.meshes[mesh][0].positions.iter().any(|p| {
                let c = to_clip * Vec3::from(*p).extend(1.0);
                c.w > 0.0 && c.x.abs() <= c.w && c.y.abs() <= c.w && c.z.abs() <= c.w
            });
            let keep = may_show(&frustum(vp), &item, node, mesh, 0, shadow);
            assert!(!drawn || keep, "culled a surface its {} pass draws", if shadow { "shadow" } else { "scene" });
            if drawn { kept_draws += 1 } else if !keep { culled += 1 }
        }
        // Both cases happen: surfaces drawn, and surfaces culled (the test sees both sides).
        assert!(kept_draws > 200 && culled > 200, "drawn {kept_draws}, culled {culled}");
    }

    /// The same for a skinned mesh, placed by two joints that move apart: every vertex a weighted
    /// mean of its joints' moves of it (as main_vs.glsl skins), the surface kept wherever one lands
    /// inside the pass, and characters off screen culled.
    #[test]
    fn culling_keeps_every_skinned_surface_its_pass_draws() {
        let mut scene = crate::shapes::Model3D::new().part("body", crate::shapes::Mesh3D::cylinder(0.3, 1.0), Color::WHITE).to_scene();
        let node = scene.nodes.iter().position(|n| n.mesh.is_some()).expect("a mesh node");
        let mesh = scene.nodes[node].mesh.expect("mesh");
        let joint = |name: &str| crate::scene::Node { name: name.into(), parent: None, translation: Vec3::ZERO, rotation: glam::Quat::IDENTITY, scale: Vec3::ONE, mesh: None, skin: None };
        let joints = [scene.nodes.len(), scene.nodes.len() + 1];
        scene.nodes.extend([joint("hips"), joint("hand")]);
        scene.skins.push(crate::scene::Skin { joints: joints.to_vec(), inverse_bind: vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::new(0.0, -0.8, 0.0))] });
        scene.nodes[node].skin = Some(0);
        let p = &mut scene.meshes[mesh][0];
        let count = p.positions.len();
        p.joints = vec![[0.0, 1.0, 0.0, 0.0]; count];
        p.weights = p.positions.iter().map(|v| { let w = (v[1] + 0.5).clamp(0.0, 1.0); [1.0 - w, w, 0.0, 0.0] }).collect();
        let scene = Rc::new(scene);
        let mut seed = 0x2545_F491u32;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let (mut kept_draws, mut culled) = (0, 0);
        for _ in 0..4000 {
            let mut r = |a: f32, b: f32| a + (b - a) * random();
            let turn = |r: &mut dyn FnMut(f32, f32) -> f32| glam::Quat::from_euler(glam::EulerRot::XYZ, r(-3.0, 3.0), r(-3.0, 3.0), r(-3.0, 3.0));
            let place = |r: &mut dyn FnMut(f32, f32) -> f32, s: f32| Vec3::new(r(-s, s), r(-s, s), r(-s, s));
            let field = Mat4::from_rotation_translation(turn(&mut r), place(&mut r, 6.0));
            let mut poses = vec![Mat4::IDENTITY; scene.nodes.len()];
            // The node's own place is ignored for a skinned mesh: only its joints count.
            poses[node] = Mat4::from_translation(place(&mut r, 30.0));
            let hips = Mat4::from_scale_rotation_translation(Vec3::splat(r(0.5, 2.0)), turn(&mut r), place(&mut r, 6.0));
            poses[joints[0]] = hips;
            poses[joints[1]] = hips * Mat4::from_rotation_translation(turn(&mut r), place(&mut r, 3.0));
            let shadow = r(0.0, 1.0) < 0.5;
            let view = Mat4::look_at_rh(place(&mut r, 12.0) + Vec3::new(0.0, 0.0, 15.0), Vec3::ZERO, Vec3::Y);
            let vp = if shadow { Mat4::orthographic_rh_gl(-4.0, 4.0, -4.0, 4.0, 1.0, 40.0) * view } else { Mat4::perspective_rh_gl(0.8, 1.5, 0.5, 60.0) * view };
            let hidden = vec![false; scene.nodes.len()];
            let item = Item { scene: &scene, pose: &poses, before: None, hidden: &hidden, materials: &[], field, mouse: [0.0; 4], key: 0, casts: true, morphs: Default::default(), skinned: Default::default() };
            let skin = &scene.skins[0];
            let moves: Vec<Mat4> = skin.joints.iter().zip(&skin.inverse_bind).map(|(j, ibm)| poses[*j] * *ibm).collect();
            let p = &scene.meshes[mesh][0];
            let drawn = p.positions.iter().zip(&p.weights).any(|(v, w)| {
                let v = Vec3::from(*v).extend(1.0);
                let world = moves[0] * v * w[0] + moves[1] * v * w[1];
                let c = vp * if shadow { field * world } else { world };
                c.w > 0.0 && c.x.abs() <= c.w && c.y.abs() <= c.w && c.z.abs() <= c.w
            });
            let keep = may_show(&frustum(vp), &item, node, mesh, 0, shadow);
            assert!(!drawn || keep, "culled a skinned surface its {} pass draws", if shadow { "shadow" } else { "scene" });
            if drawn { kept_draws += 1 } else if !keep { culled += 1 }
        }
        assert!(kept_draws > 200 && culled > 200, "drawn {kept_draws}, culled {culled}");
    }

    /// Each filter is its own program (the grid a define, so the loops unroll): the slots' texts
    /// and the floor's carry it.
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn each_shadow_filter_is_built_into_its_programs() {
        for g in 1..=4u8 {
            let slots = crate::shaders::Slots::default().variant(false, shadow_variant(2, g));
            let (vs, fs, _) = super::gl::slot_texts(&slots);
            // Both stages: the vertex stage gives the point the maps are asked for (`v_shadow0`, `v_shadow1`).
            assert!(vs.contains("#define DUI_SHADOWS 2\n") && vs.contains("centroid out highp vec4 v_shadow1;"));
            assert!(fs.contains("#define DUI_SHADOWS 2\n") && fs.contains(&format!("#define DUI_SHADOW_GRID_{g}\n")), "grid {g}");
            assert!(super::gl::ground_fs(g).contains(&format!("#define DUI_SHADOW_GRID_{g}\n")));
        }
    }

    #[test]
    fn without_app_lights_the_looks_own_light_casts_and_big_controls_get_bigger_maps() {
        let s = shadows(&[], Vec3::new(0.4, 0.8, 0.6), bounds(), 0.0, None, 0.0, Mat4::IDENTITY, ISize::new(1200, 900), None);
        assert_eq!(s.casters.len(), 1);
        assert_eq!(s.casters[0].light, -1);
        assert_eq!(s.map, 2048);
        // The floor sits under the lowest point.
        assert!(s.ground_quad.iter().all(|v| v.z == 0.0));
    }

    #[test]
    fn a_shadow_reach_puts_the_sun_map_around_what_the_camera_sees() {
        let world = (Vec3::new(-100.0, -100.0, 0.0), Vec3::new(100.0, 100.0, 10.0));
        let camera = Mat4::perspective_rh_gl(60f32.to_radians(), 1.5, 0.1, 1000.0) * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 2.0), Vec3::new(10.0, 0.0, 2.0), Vec3::Z);
        let sun = |reach| shadows(&[], Vec3::new(0.3, 0.2, 1.0), world, 0.5, None, 0.0, Mat4::IDENTITY, ISize::new(800, 600), reach).casters[0].view_proj;
        let inside = |vp: Mat4, p: Vec3| {
            let c = vp.project_point3(p);
            c.x.abs() <= 1.0 && c.y.abs() <= 1.0 && c.z.abs() <= 1.0
        };
        let (whole, near) = (sun(None), sun(Some((camera, 30.0))));
        assert!(inside(whole, Vec3::new(90.0, 90.0, 0.0)) && inside(whole, Vec3::new(20.0, 0.0, 0.0)));
        assert!(inside(near, Vec3::new(20.0, 0.0, 0.0)) && inside(near, Vec3::new(1.0, 0.0, 0.0)), "what the camera sees near it");
        assert!(!inside(near, Vec3::new(90.0, 90.0, 0.0)) && !inside(near, Vec3::new(-60.0, 0.0, 0.0)), "far parts and behind the camera are left out");
        assert!(inside(near, Vec3::new(20.0, 0.0, 10.0)), "the tallest caster toward the sun stays in the map's depth");
        assert_eq!(sun(Some((camera, 5000.0))), whole, "a reach past the model: the whole model, as without");
        let map = |reach| shadows(&[], Vec3::new(0.3, 0.2, 1.0), world, 0.5, None, 0.0, Mat4::IDENTITY, ISize::new(1600, 900), reach).map;
        assert_eq!((map(None), map(Some((camera, 30.0)))), (2048, 1024), "a reach's smaller map");
    }
}

#[cfg(test)]
mod sample_tests {
    #[test]
    fn the_hdr_cap_never_rounds_up() {
        let mali = |n: u32| n == 1 || n == 4;
        assert_eq!(super::sample_choice(mali, 2, true), 1, "the HDR cap of 2 on a GPU with 1 and 4 only");
        assert_eq!(super::sample_choice(mali, 2, false), 4, "an app's own 2x stays as before");
        assert_eq!(super::sample_choice(|n| n <= 4, 2, true), 2);
        assert_eq!(super::sample_choice(mali, 4, false), 4);
        assert_eq!(super::sample_choice(|n| n <= 2, 4, false), 2);
    }
}

#[cfg(all(test, not(any(target_os = "macos", target_os = "ios"))))]
mod vk_tests {
    use super::super::shaders::{Slot, Slots};
    use super::vk_glsl::{DRAW, FS_BLOCK, JOINTS, VS_BLOCK, translate, translate_msl};

    #[test]
    fn world_finish_and_fog_translate_with_depth_samplers() {
        use crate::world::gpu::{finish, volume_pass, world_fragment};
        for ((vs, fs), names) in [
            (finish::FINISH, &["imageColor", "imageDepth", "imageBloom", "volumeMap"][..]),
            ((finish::FINISH.0, crate::world::gpu::variant(finish::FINISH.1, 2, crate::world::gpu::HDR | crate::world::gpu::LOOK)), &["imageColor", "imageBloom"][..]),
            (finish::SHARPEN, &["sourceTex", "imageDepth"][..]),
            (volume_pass::RAY, &["sceneDepth", "noiseField"][..]),
            (crate::world::gpu::ambient::shade(), &["u_depth"][..]),
            (crate::world::gpu::ambient::BLUR, &["u_ao"][..]),
            ((volume_pass::RAY.0, crate::world::gpu::variant(volume_pass::RAY.1, 2, crate::world::gpu::SPOTS)), &["sceneDepth", "noiseField"][..]),
            (crate::world::gpu::ssr::DEPTH_MASK, &["opaqueDepth"][..]),
            (crate::world::gpu::ssr::KEY, &["sceneDepth","sceneColor"][..]),
            ((crate::world::gpu::ssr::KEY.0, crate::world::gpu::variant(crate::world::gpu::ssr::KEY.1, 2, crate::world::gpu::HDR)), &["sceneDepth", "sceneColor", "selectedMirror"][..]),
            (crate::world::gpu::object_motion::KEY, &["opaqueDepth","sourceImage"][..]),
        ] {
            let code = translate(&world_fragment(vs), &world_fragment(fs)).unwrap();
            for name in names {
                assert!(code.textures.iter().any(|t| t.name == *name && !t.shadow), "{name}");
            }
        }
    }

    #[test]
    fn world_probe_variant_translates_for_vulkan() {
        let frag = crate::world::gpu::fragment_variant(include_str!("world/standard.frag"), true);
        let code = translate(include_str!("world/standard.vert"), &frag).unwrap();
        assert!(code.textures.iter().any(|t| t.name == "dynamicCube"));
        // Particles (depth fade reads the opaque depth).
        use crate::world::particles::{ROUND, ROUND_LIT, SHEET, SHEET_LIT};
        for (vs, fs) in [ROUND, SHEET, ROUND_LIT, SHEET_LIT] {
            let fs = crate::world::gpu::world_fragment(crate::world::gpu::variant(fs, 2, crate::world::gpu::FADE));
            let code = translate(&crate::world::gpu::world_fragment(vs), &fs).unwrap();
            assert!(code.textures.iter().any(|t| t.name == "opaqueDepthMap"));
            assert_eq!(code.textures.iter().any(|t| t.name == "baseMap"), fs.contains("#define PARTICLE_SHEET"));
            translate_msl(&crate::world::gpu::world_fragment(vs), &fs).unwrap();
        }
        // Every shadow filter of World3D translates too, with and without spots and depth fade.
        for (g, options) in (1..=4).flat_map(|g| [(g, 0), (g, crate::world::gpu::SPOTS | crate::world::gpu::FADE | crate::world::gpu::UV2 | crate::world::gpu::SRGB | crate::world::gpu::GLASS | crate::world::gpu::SKY), (g, crate::world::gpu::LOOK), (g, 255), (g, 4095)]) {
            let fs = crate::world::gpu::variant(include_str!("world/standard.frag"), g, options);
            translate(include_str!("world/standard.vert"), &crate::world::gpu::fragment_variant(fs, false)).unwrap_or_else(|e| panic!("World3D, grid {g}: {e}"));
            translate_msl(include_str!("world/standard.vert"), &crate::world::gpu::fragment_variant(fs, false)).unwrap_or_else(|e| panic!("World3D on Metal, grid {g}: {e}"));
        }
        // Skinned draws: the joints are a block of their own, 16 KB on every backend.
        use crate::world::gpu;
        // The passes of ambient occlusion and of an HDR frame (Metal on a Mac).
        for (vs, fs) in [gpu::ambient::shade(), gpu::ambient::BLUR, gpu::finish::SHARPEN, (gpu::finish::FINISH.0, gpu::variant(gpu::finish::FINISH.1, 2, gpu::HDR)),
            gpu::ssr::KEY, (gpu::ssr::KEY.0, gpu::variant(gpu::ssr::KEY.1, 2, gpu::HDR))] {
            translate_msl(&gpu::world_fragment(vs), &gpu::world_fragment(fs)).unwrap_or_else(|e| panic!("desktop pass on Metal: {e}"));
        }
        // The color look follows every text that writes a color.
        for (vs, fs) in [crate::world::particles::ROUND, crate::world::particles::SHEET, gpu::finish::FINISH,
            (include_str!("world/standard.vert"), include_str!("world/glow.frag")), (include_str!("world/rain.vert"), include_str!("world/rain.frag"))] {
            let fs = gpu::variant(fs, 2, gpu::LOOK | gpu::TABLE);
            assert!(fs.contains("worldMain();"));
            let (vs, fs) = (gpu::world_fragment(vs), gpu::fragment_variant(fs, false));
            translate(&vs, &fs).unwrap_or_else(|e| panic!("look: {e}\n{fs}"));
            translate_msl(&vs, &fs).unwrap_or_else(|e| panic!("look on Metal: {e}"));
        }
        let w = crate::world::World3D::new(crate::world::Camera3D::perspective(45., 0.1, 10.));
        let m = crate::world::Material3D { shading: crate::world::Shading::MetallicRoughness, ..Default::default() };
        for key in [gpu::material_key(&w, &m, false), gpu::material_key(&w, &m, true), gpu::ssr::KEY, gpu::ssr::DEPTH_MASK, gpu::object_motion::KEY] {
            let (vs, fs) = gpu::skinned(key, true);
            let (vs, fs) = (gpu::world_fragment(vs), gpu::fragment_variant(fs, false));
            let code = translate(&vs, &fs).unwrap_or_else(|e| panic!("skinned: {e}\n{vs}"));
            assert_eq!(code.blocks[super::vk_glsl::JOINTS].size, 16384);
            let msl = translate_msl(&vs, &fs).unwrap_or_else(|e| panic!("skinned on Metal: {e}"));
            assert_eq!(msl.blocks[super::vk_glsl::JOINTS].size, 16384);
            assert!(msl.vs.contains("[[buffer(10)]]"), "{}", msl.vs);
        }
    }

    fn slots(list: &[(Slot, &str)], lights: bool) -> Slots {
        let mut s = Slots::default();
        for (slot, text) in list {
            s.0[*slot as usize] = Some((*text).into());
        }
        s.1 = lights;
        s
    }

    /// The program that draws the surfaces' moves alone has one output, and leaves right after the cut.
    #[test]
    fn the_moves_program_writes_the_second_image_alone() {
        let (_, fs, _) = super::gl::slot_texts(&slots(&[], false));
        let moves = super::gl::moves_only(&fs);
        assert!(moves.contains("layout(location=0) out vec4 o_velocity;") && !moves.contains("out vec4 o_color;") && !moves.contains("layout(location=1)"));
        let (cut, leaves) = (moves.find("if (c.a < u_cut) discard;").unwrap(), moves.find("    o_color = vec4(0.0); return;").unwrap());
        assert!(cut < leaves);
    }

    /// A slot's children, `iMaterialImage` and the environment never share a texture unit: 6
    /// images and `iMaterialImage` put it on the environment's rough bands before.
    #[test]
    fn slot_children_stay_under_the_environment_units() {
        for images in 0..10 {
            for material in [false, true] {
                let glass = super::gl::child_images(images, material, true);
                assert!(1 + glass + (material as u32) < super::gl::TRANSMIT_UNIT);
                assert_eq!(glass as usize, images.min(if material { 4 } else { 5 }));
                let units = super::gl::child_images(images, material, false);
                assert!(units as usize <= images);
                // Images on 1..=units, the empty unit after them, then iMaterialImage.
                let top = 1 + units + material as u32;
                assert!(top < super::gl::ENV_ROUGH_UNIT, "{images} images, material {material}: unit {top}");
            }
        }
        assert_eq!(super::gl::child_images(6, false, false), 6, "6 images without iMaterialImage keep their units");
        assert_eq!(super::gl::child_images(6, true, false), 5);
        assert_eq!(super::gl::child_images(5, true, false), 5);
    }

    #[test]
    fn every_gl_program_translates_for_vulkan_and_metal() {
        let glow = "uniform float iTime;\nuniform float2 iResolution;\nuniform shader iImage1;\nhalf4 main(float2 p) { return iImage1.eval(p) * sin(iTime + p.x / iResolution.x); }";
        let color = "uniform float3 uTint[2];\nuniform int uMode;\nuniform float3x3 uMat;\nhalf4 main(float2 p) { return half4(uMode == 1 ? uTint[1] : uMat * uTint[0], 1.0); }";
        let image = "uniform shader iMaterialImage;\nuniform float2 iMaterialImageResolution;\nuniform float iMaterialIndex;\nhalf4 main(float2 p) { return iMaterialImage.eval(p) + iMaterialIndex / iMaterialImageResolution.x; }";
        let normal = "uniform float3 iNormal;\nhalf4 main(float2 p) { return half4(normalize(iNormal + float3(sin(p.x), 0.0, 0.0)) * 0.5 + 0.5, 1.0); }";
        let movement = "uniform float iTime;\nuniform float4 iMouse;\nuniform float3 iPosition;\nhalf4 main(float2 p) { return half4(0.0, 0.05 * sin(p.x * 20.0 + iTime) + iMouse.x + iPosition.y, 0.0, 1.0); }";
        let alpha = "half4 main(float2 uv) { return half4(step(0.5, fract(uv.y * 6.0))); }";
        let sets = [
            slots(&[], false),
            slots(&[], true),
            slots(&[(Slot::Glow, glow)], false),
            slots(&[(Slot::Glow, glow)], true),
            slots(&[(Slot::Color, color), (Slot::Alpha, alpha)], true),
            slots(&[(Slot::Color, image)], false),
            slots(&[(Slot::Normal, normal), (Slot::Movement, movement)], true),
            slots(&[], false).variant(true, 0),
            slots(&[(Slot::Normal, normal), (Slot::Movement, movement)], true).variant(true, 0),
            slots(&[], false).variant(false, 1),
            slots(&[(Slot::Glow, glow)], true).variant(true, 2),
            // Every shadow filter (`shadow_variant`).
            slots(&[], false).variant(false, super::shadow_variant(1, 2)),
            slots(&[], true).variant(false, super::shadow_variant(2, 3)),
            slots(&[(Slot::Glow, glow)], true).variant(true, super::shadow_variant(1, 4)),
        ];
        for s in &sets {
            let (vs, fs, _) = super::gl::slot_texts(s);
            let t = translate(&vs, &fs).unwrap_or_else(|e| panic!("{s:?}: {e}"));
            assert!(t.blocks[JOINTS].get("u_joints").is_some_and(|m| m.count == 64), "{s:?}");
            // An object's program keeps what each surface sets in the draw block, not in the stage blocks.
            assert!(t.blocks[DRAW].get("u_color").is_some() && t.blocks[FS_BLOCK].get("u_color").is_none(), "{s:?}");
            assert!(t.textures.iter().any(|x| x.name == "u_shadow1" && x.shadow));
            if s.1 {
                assert!(t.blocks[FS_BLOCK].members.keys().any(|k| k.starts_with("iLight")), "lights read their uniforms");
            }
            // Metal: the same textures (Vulkan's instanced draws add the joint rows), at most 16
            // samplers a stage.
            let m = translate_msl(&vs, &fs).unwrap_or_else(|e| panic!("metal {s:?}: {e}"));
            let names = |x: &[super::vk_glsl::Tex]| x.iter().filter(|x| x.name != "u_joint_rows").map(|x| (x.name.clone(), x.shadow)).collect::<Vec<_>>();
            assert_eq!((names(&m.textures), m.blocks[FS_BLOCK].size), (names(&t.textures), t.blocks[FS_BLOCK].size), "{s:?}");
            assert!(t.textures.iter().any(|x| x.name == "u_joint_rows") && t.blocks[DRAW].get("u_instanced_b").is_some(), "{s:?}: Vulkan draws instanced");
            assert!(t.textures.len() <= 16, "{s:?}: {} textures", t.textures.len());
            assert!(m.vs.contains(&m.vs_entry) && m.fs.contains("sample_compare"), "{s:?}");
            if let Ok(dir) = std::env::var("DUI_MSL_DUMP") {
                let n = sets.iter().position(|x| std::ptr::eq(x, s)).unwrap_or(0);
                let _ = std::fs::write(format!("{dir}/p{n}.vs.metal"), &m.vs);
                let _ = std::fs::write(format!("{dir}/p{n}.fs.metal"), &m.fs);
            }
        }
        let t = translate(super::gl::ENV_BACKGROUND_VS, super::gl::ENV_BACKGROUND_FS).expect("the environment behind the scene");
        assert!(!t.textures.is_empty());
        for g in 1..=4 {
            translate(super::gl::GROUND_VS, &super::gl::ground_fs(g)).unwrap_or_else(|e| panic!("the shadow floor, grid {g}: {e}"));
            translate_msl(super::gl::GROUND_VS, &super::gl::ground_fs(g)).unwrap_or_else(|e| panic!("the shadow floor on Metal, grid {g}: {e}"));
        }
        let t = translate(super::gl::GROUND_VS, super::gl::GROUND_FS).expect("the shadow floor");
        assert!(t.blocks[FS_BLOCK].get("u_ground").is_some() && t.blocks[VS_BLOCK].get("u_ground_to_world").is_some());
        translate_msl(super::gl::GROUND_VS, super::gl::GROUND_FS).expect("the shadow floor on Metal");
        // The bloom passes: a triangle from the vertex index, the chain's uniforms in the FS block.
        for fs in [super::gl::POST_DOWN_FS, super::gl::POST_UP_FS, super::gl::POST_LAST_FS] {
            let t = translate(super::gl::POST_VS, fs).expect("a bloom pass");
            assert!(t.blocks[FS_BLOCK].get("u_texel").is_some() || t.blocks[FS_BLOCK].get("u_strength").is_some());
        }
        // Motion blur's passes: tile max, neighbour max, the gather.
        for fs in [super::gl::POST_TILES_FS, super::gl::POST_NEAR_FS, super::gl::POST_BLUR_FS] {
            let t = translate(super::gl::POST_VS, fs).expect("a motion blur pass");
            assert!(!t.textures.is_empty());
        }
        // The app's post shader: its SkSL in the last pass, with the depth helpers and its own uniform.
        let (fs, decls) = super::gl::post_last_text("uniform float uBand;\nhalf4 post(float2 uv, half4 color) { float d = dui_depth(uv); float3 w = dui_world(uv); return d > 1e29 ? color : mix(color, dui_scene(uv + float2(0.001, 0.0)), 0.5) * (fract(d / uBand + w.y * 0.0) < 0.5 ? 1.0 : 0.6); }\n");
        assert!(decls.iter().any(|d| d.name == "uBand"));
        let t = translate(super::gl::POST_VS, &fs).expect("a post shader");
        let (stage, _) = super::gl::post_last_text("half4 post(float2 uv, half4 color) { return color + dui_input(uv) * 0.2 + dui_previous(uv) * 0.1; }\n");
        let stage = stage.replacen("#define DUI_POST", "#define DUI_INTERMEDIATE\n#define DUI_POST", 1);
        translate(super::gl::POST_VS, &stage).expect("intermediate pass translation");
        // Metal translates the app's post shaders at runtime the same way.
        translate_msl(super::gl::POST_VS, &fs).expect("a post shader on Metal");
        translate_msl(super::gl::POST_VS, &stage).expect("an intermediate pass on Metal");
        // Metal's text: the app sees uv.y up, as on GL.
        let (up, _) = super::post_last_text_y_down("half4 post(float2 uv, half4 color) { return dui_scene(uv) + dui_input(uv) * dui_depth(uv) + dui_previous(uv) * dui_world(uv).y * uv.y; }\n");
        assert_eq!(up.matches("post(dui_flip(v_uv),").count(), 2);
        let up = up.replacen("#define DUI_POST", "#define DUI_INTERMEDIATE\n#define DUI_POST", 1);
        translate_msl(super::gl::POST_VS, &up).expect("an app post shader on Metal, y up");
        assert!(t.blocks[FS_BLOCK].get("uBand").is_some());
        // Depth of field: the gather reads the scene and the depth, its circle from a 4 x 4 inverse.
        let t = translate(super::gl::POST_VS, super::gl::POST_DOF_FS).expect("the depth of field pass");
        assert_eq!(t.textures.len(), 2);
        assert!(t.blocks[FS_BLOCK].get("u_dof").is_some() && t.blocks[FS_BLOCK].get("u_dof_inverse").is_some());
        translate_msl(super::gl::POST_VS, super::gl::POST_DOF_FS).expect("the depth of field pass on Metal");
        // Ambient occlusion: the shade (a 4 x 4 matrix among its uniforms) and the blur, on both.
        for fs in [super::gl::POST_AO_FS, super::gl::POST_AO_BLUR_FS] {
            let t = translate(super::gl::POST_VS, fs).expect("an ambient occlusion pass");
            let m = translate_msl(super::gl::POST_VS, fs).expect("an ambient occlusion pass on Metal");
            assert_eq!(t.textures.len(), 1);
            assert_eq!(m.blocks[FS_BLOCK].size, t.blocks[FS_BLOCK].size);
        }
        let m = translate_msl(super::gl::POST_VS, super::gl::POST_AO_FS).expect("checked");
        assert!(m.blocks[FS_BLOCK].get("u_inverse").is_some_and(|u| u.rows * u.columns == 16));
    }
}


/// What the previous surface of a pass set (see the pass loop): `None` = unknown, send it.
#[derive(Default)]
struct Seen {
    rough: Option<f32>,
    clearcoat: Option<[f32; 2]>,
    anisotropy: Option<[f32; 2]>,
    transmission: Option<[f32; 3]>,
    cut: Option<f32>,
    cull: Option<bool>,
    color: Option<[f32; 4]>,
    material: Option<i32>,
    image_size: Option<(f32, f32)>,
    own: Option<u32>,
    maps_bound: [Option<u32>; 4],
    values: Option<(i32, f32, f32, [f32; 3], f32, i32)>,
    tex0: Option<u32>,
    vao: Option<u32>,
    no_tangents: bool,
    /// Location 7 holds white, the color of surfaces without COLOR_0.
    white: bool,
    no_joints: bool,
    velocity: Option<i32>,
    mouse: Option<[f32; 4]>,
    field: Option<Mat4>,
}
