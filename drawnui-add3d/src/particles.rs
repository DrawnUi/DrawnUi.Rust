//! Snow, rain, confetti, fire and smoke (`particles` on `SkiaModel3D` and `SkiaScene3D`): many small shapes falling
//! through a box, placed every frame on the GPU from time alone, as games do weather. One mesh
//! holds them all (`Mesh3D::particles`), one quad each, known by its texture coordinate; a movement
//! slot places it (fall, wind, sway, wrapping inside the box) and turns it to the camera (a flake)
//! or along its fall (a drop), confetti also flipping and spinning, and an alpha slot shapes it and fades it in at the top, out at the
//! bottom and at the sides it wraps over. No state per particle, two vectors per frame from the
//! CPU, and the same on every renderer that runs slots.

use std::rc::Rc;

use drawnui::skia::Color;
use glam::{Mat3, Mat4, Vec3};

use super::scene::{MaterialOverride, Scene};
use super::shaders::Slot;
use super::shapes::{Mesh3D, Model3D, particle_grid};

/// What falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    /// Flakes drifting down, swaying.
    Snow,
    /// Thin streaks falling fast, leaning with the wind.
    Rain,
    /// Strips of colored paper fluttering down, flipping and spinning.
    Confetti,
    /// Flames rising from the bottom of the box, turning to smoke near its top.
    Fire,
    /// Puffs rising from the bottom of the box, growing and thinning out.
    Smoke,
}

impl ParticleKind {
    /// Rises from the bottom of its box (fire, smoke) instead of falling through it.
    fn rises(self) -> bool {
        matches!(self, ParticleKind::Fire | ParticleKind::Smoke)
    }
}

/// Snow, rain, confetti, fire or smoke over a 3D control (`particles`): how many, where, how fast, the wind.
///
/// ```ignore
/// SkiaModel3D::from_url("assets/city.glb").particles(Particles3D::snow(4000).wind(20.0, 0.0))
/// ```
///
/// Units are the scene's own (a model's units; a layer's points). By default the particles fill
/// the box around the scene, raised a quarter of its height, and their size and speed follow
/// that box: give `area`, `size` and `speed` to set them.
#[derive(Clone, Debug, PartialEq)]
pub struct Particles3D {
    kind: ParticleKind,
    count: u32,
    area: Option<([f32; 3], [f32; 3])>,
    speed: Option<f32>,
    wind: [f32; 2],
    size: Option<f32>,
    color: Color,
    opacity: f32,
    /// Other kinds drawn with these (`and`), each with its own settings.
    more: Vec<Particles3D>,
}

/// Kinds one control draws at once (`Particles3D::and`); more are left out, with a log.
pub const MAX_PARTICLE_KINDS: usize = 8;

impl Particles3D {
    fn new(kind: ParticleKind, count: u32, color: Color, opacity: f32) -> Particles3D {
        Particles3D { kind, count, area: None, speed: None, wind: [0.0, 0.0], size: None, color, opacity, more: Vec::new() }
    }

    /// Draws `other` together with these: fire and smoke, rain and snow, each with its own
    /// settings (set them on each before joining). Up to `MAX_PARTICLE_KINDS` sets.
    ///
    /// ```ignore
    /// Particles3D::fire(300).area(lo, hi).and(Particles3D::smoke(150).area(lo, top))
    /// ```
    pub fn and(mut self, mut other: Particles3D) -> Self {
        let more = std::mem::take(&mut other.more);
        self.more.push(other);
        self.more.extend(more);
        self
    }

    /// These and the sets joined with `and`, in order, at most `MAX_PARTICLE_KINDS`.
    pub(super) fn sets(&self) -> impl Iterator<Item = &Particles3D> {
        std::iter::once(self).chain(&self.more).take(MAX_PARTICLE_KINDS)
    }

    /// `count` snowflakes, white.
    pub fn snow(count: u32) -> Particles3D {
        Particles3D::new(ParticleKind::Snow, count, Color::WHITE, 0.95)
    }

    /// `count` raindrops, pale blue grey streaks.
    pub fn rain(count: u32) -> Particles3D {
        Particles3D::new(ParticleKind::Rain, count, Color::from_rgb(190, 205, 225), 0.45)
    }

    /// `count` strips of paper in bright colors (pink, yellow, green, blue, violet).
    pub fn confetti(count: u32) -> Particles3D {
        Particles3D::new(ParticleKind::Confetti, count, Color::WHITE, 1.0)
    }

    /// `count` flames rising from the bottom of the box (its area), narrowing as they climb and
    /// turning to dark smoke near the top. The flames glow: they stay bright in the dark.
    pub fn fire(count: u32) -> Particles3D {
        Particles3D::new(ParticleKind::Fire, count, Color::BLACK, 0.9)
    }

    /// `count` puffs of grey smoke rising from the bottom of the box (its area), growing and
    /// thinning out; `color` tints them.
    pub fn smoke(count: u32) -> Particles3D {
        Particles3D::new(ParticleKind::Smoke, count, Color::from_rgb(150, 150, 155), 0.45)
    }

    /// The box they fall through (fire and smoke: rise in, from the footprint of its bottom), lowest corner and highest; they come in at the top and wrap
    /// around its sides.
    pub fn area(mut self, min: [f32; 3], max: [f32; 3]) -> Self {
        self.area = Some((min, max));
        self
    }

    /// How fast they fall, units per second (each particle a little faster or slower).
    pub fn speed(mut self, units_per_second: f32) -> Self {
        self.speed = Some(units_per_second.max(0.0));
        self
    }

    /// The wind along x and z, units per second: snow drifts with it, rain leans into it.
    pub fn wind(mut self, x: f32, z: f32) -> Self {
        self.wind = [x, z];
        self
    }

    /// A flake's width or a drop's length, in units.
    pub fn size(mut self, units: f32) -> Self {
        self.size = Some(units.max(0.0));
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// 0 to 1.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn kind(&self) -> ParticleKind {
        self.kind
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    /// The box they fall through, given or made from the scene's.
    fn area_in(&self, bounds: (Vec3, Vec3)) -> (Vec3, Vec3) {
        if let Some((lo, hi)) = self.area {
            return (Vec3::from(lo), Vec3::from(hi));
        }
        let (lo, hi) = bounds;
        let size = hi - lo;
        if self.kind.rises() {
            // a column on the middle of the scene's floor, a fifth as wide as the scene
            let c = (lo + hi) * 0.5;
            let r = size.x.max(size.z).max(1e-3) * 0.1;
            let height = size.y.max(size.x.max(size.z) * 0.5).max(1e-3) * if self.kind == ParticleKind::Fire { 1.6 } else { 1.5 };
            return (Vec3::new(c.x - r, lo.y, c.z - r), Vec3::new(c.x + r, lo.y + height, c.z + r));
        }
        let height = size.y.max(size.x.max(size.z) * 0.5).max(1e-3);
        (lo, Vec3::new(hi.x, lo.y + height * 1.25, hi.z))
    }

    /// Size and speed: given, or from the box.
    fn size_speed(&self, (lo, hi): (Vec3, Vec3)) -> (f32, f32) {
        let span = hi - lo;
        match self.kind {
            ParticleKind::Snow => (self.size.unwrap_or(span.x.max(span.z) / 160.0), self.speed.unwrap_or(span.y / 9.0)),
            ParticleKind::Rain => (self.size.unwrap_or(span.y / 14.0), self.speed.unwrap_or(span.y / 0.8)),
            ParticleKind::Confetti => (self.size.unwrap_or(span.x.max(span.z) / 60.0), self.speed.unwrap_or(span.y / 6.0)),
            // a fire's life takes about two seconds: a short flame (its first fifth), then smoke rising
            // high; a smoke puff climbs its column in four
            ParticleKind::Fire => (self.size.unwrap_or(span.x.max(span.z) * 0.7), self.speed.unwrap_or(span.y / 2.2)),
            ParticleKind::Smoke => (self.size.unwrap_or(span.x.max(span.z) * 0.8), self.speed.unwrap_or(span.y / 4.0)),
        }
    }
}

// Every slot hashes a particle's id the same way and must get the same numbers in the vertex and
// the fragment stage: a sine hash does not (Mali's fragment sin of large arguments differs), so the
// hash is the sine-free one (Dave Hoskins), multiplies, adds and fract only.

/// The slot that places a particle: from its id (its texture coordinate), time and the box.
const MOVE: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float3 iParticleLow;
uniform float3 iParticleBox;
uniform float4 iParticleMotion;
uniform float3 iParticleVary;
uniform float3 iParticleRight;
uniform float3 iParticleUp;
uniform float2 iParticleLook;
float hash(float2 p) { float3 q = fract(float3(p.xyx) * float3(443.897, 441.423, 437.195)); q += dot(q, q.yzx + 19.19); return fract((q.x + q.y) * q.z); }
half4 main(float2 fragCoord) {
    float2 cell = fragCoord / iResolution * iParticleVary.z;
    float2 id = (floor(cell) + 0.5) / iParticleVary.z;
    // the corner, -1 to 1 across the particle (v down)
    float2 p = (fract(cell) - 0.5) / 0.45;
    float h = hash(id);
    float k = hash(id.yx + 0.31);
    float kind = iParticleLook.y;
    if (kind > 1.5 && kind < 2.5) {
        // confetti: the strip flips about its length and spins in view
        float flip = iTime * (3.0 + 5.0 * hash(id + 0.71)) + h * 6.2832;
        float spin = iTime * (0.6 + 1.6 * k) * (k > 0.5 ? 1.0 : -1.0) + k * 6.2832;
        p.y *= cos(flip);
        p = float2(p.x * cos(spin) - p.y * sin(spin), p.x * sin(spin) + p.y * cos(spin));
    }
    float t = iTime * (iParticleVary.x + iParticleVary.y * k);
    float fall = fract(h + t * iParticleMotion.x / iParticleBox.y);
    float sx = t * iParticleMotion.y + iParticleMotion.w * sin(t * 1.7 + h * 6.2832);
    float sz = t * iParticleMotion.z + iParticleMotion.w * cos(t * 1.3 + k * 6.2832);
    float3 at = iParticleLow + float3(fract(hash(id + 0.17) + sx / iParticleBox.x) * iParticleBox.x, (1.0 - fall) * iParticleBox.y,
        fract(hash(id + 0.53) + sz / iParticleBox.z) * iParticleBox.z);
    if (kind > 2.5) {
        // fire and smoke: born on the floor of the box, rising (life 0 to 1), carried by the wind;
        // a flame narrows and shrinks, then (fire's top, all of smoke) a puff spreads and grows
        float life = fall;
        float puff = kind > 3.5 ? 1.0 : smoothstep(0.15, 0.3, life);
        // a flame starts anywhere on a round hearth and leans in to a tip
        // fire's smoke spreads wider than a smoke column as it rises high
        float grow = kind > 3.5 ? 1.0 : 2.0;
        float spread = mix(max(1.0 - 3.8 * life, 0.12), 0.3 + 1.2 * grow * life, puff);
        float ang = hash(id + 0.17) * 6.2832;
        float2 off = float2(cos(ang), sin(ang)) * sqrt(hash(id + 0.53)) * 0.5 * iParticleBox.xz * spread;
        float2 drift = iParticleMotion.yz * life * iParticleBox.y / max(iParticleMotion.x, 1e-3)
            + iParticleMotion.w * life * float2(sin(t * 1.7 + h * 6.2832), cos(t * 1.3 + k * 6.2832));
        float2 xz = iParticleLow.xz + iParticleBox.xz * 0.5 + off + drift;
        at = float3(xz.x, iParticleLow.y + life * iParticleBox.y, xz.y);
        p *= mix(1.0 - 1.35 * life, 0.4 + 1.6 * mix(1.0, 1.5, grow - 1.0) * life, puff);
    }
    // the corner, spread across the camera's view (a flake) or along the fall (a drop)
    return half4(at + iParticleRight * p.x - iParticleUp * p.y, 0.0);
}";

/// The slot that shapes a particle (a soft round flake, a streak thinning at its ends) and fades it
/// in at the top, out at the bottom and where it wraps around a side.
const FADE: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float3 iParticleBox;
uniform float4 iParticleMotion;
uniform float3 iParticleVary;
uniform float2 iParticleLook;
float hash(float2 p) { float3 q = fract(float3(p.xyx) * float3(443.897, 441.423, 437.195)); q += dot(q, q.yzx + 19.19); return fract((q.x + q.y) * q.z); }
half4 main(float2 fragCoord) {
    float2 cell = fragCoord / iResolution * iParticleVary.z;
    float2 id = (floor(cell) + 0.5) / iParticleVary.z;
    // the place on the particle, -1 to 1 across it
    float2 p = (fract(cell) - 0.5) / 0.45;
    float h = hash(id);
    float k = hash(id.yx + 0.31);
    float t = iTime * (iParticleVary.x + iParticleVary.y * k);
    float fall = fract(h + t * iParticleMotion.x / iParticleBox.y);
    float sx = t * iParticleMotion.y + iParticleMotion.w * sin(t * 1.7 + h * 6.2832);
    float sz = t * iParticleMotion.z + iParticleMotion.w * cos(t * 1.3 + k * 6.2832);
    float ex = fract(hash(id + 0.17) + sx / iParticleBox.x);
    float ez = fract(hash(id + 0.53) + sz / iParticleBox.z);
    float edge = min(min(ex, 1.0 - ex), min(ez, 1.0 - ez));
    float kind = iParticleLook.y;
    if (kind > 2.5) {
        // fire and smoke: a soft round puff, in as it is born, out as it reaches the top; fire's
        // smoke is thinner than its flame and thins on as it rises
        float life = fall;
        float smoke = kind > 3.5 ? 1.0 : 0.0;
        float puff = kind > 3.5 ? 1.0 : smoothstep(0.15, 0.3, life);
        float soft = 1.0 - smoothstep(0.0, 1.0, length(p));
        float flame = kind > 3.5 ? 1.0 : 1.0 - 0.55 * smoothstep(0.07, 0.2, life);
        float thin = mix(mix(1.0, 0.45, puff) * (1.0 - 0.6 * smoothstep(0.25, 0.8, life)), 1.0, smoke);
        return half4(iParticleLook.x * soft * soft * flame * thin
            * smoothstep(0.0, mix(0.04, 0.08, smoke), life) * (1.0 - smoothstep(mix(0.75, 0.55, smoke), 1.0, life)));
    }
    // a flake: round, soft at its rim; a streak: soft across, thinning toward both ends;
    // confetti: a strip with crisp edges
    float shape = kind > 1.5 ? 1.0 - smoothstep(0.85, 1.0, max(abs(p.x), abs(p.y)))
        : kind > 0.5 ? (1.0 - smoothstep(0.2, 1.0, abs(p.x))) * (1.0 - smoothstep(0.3, 1.0, abs(p.y)))
        : 1.0 - smoothstep(0.35, 1.0, length(p));
    float a = iParticleLook.x * shape * smoothstep(0.0, 0.05, fall) * (1.0 - smoothstep(0.9, 1.0, fall)) * smoothstep(0.0, 0.03, edge);
    return half4(a);
}";

/// The slot that colors confetti: one of five bright colors per strip, darker while it turns its
/// edge to the viewer.
const COLOR: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float3 iParticleBox;
uniform float4 iParticleMotion;
uniform float3 iParticleVary;
float hash(float2 p) { float3 q = fract(float3(p.xyx) * float3(443.897, 441.423, 437.195)); q += dot(q, q.yzx + 19.19); return fract((q.x + q.y) * q.z); }
half4 main(float2 fragCoord) {
    float2 id = (floor(fragCoord / iResolution * iParticleVary.z) + 0.5) / iParticleVary.z;
    float h = hash(id);
    float flip = iTime * (3.0 + 5.0 * hash(id + 0.71)) + h * 6.2832;
    float n = floor(hash(id + 0.91) * 5.0);
    half3 c = n < 1.0 ? half3(1.0, 0.39, 0.52) : n < 2.0 ? half3(1.0, 0.77, 0.24) : n < 3.0 ? half3(0.30, 0.79, 0.55)
        : n < 4.0 ? half3(0.36, 0.55, 1.0) : half3(0.70, 0.40, 1.0);
    return half4(c * (0.55 + 0.45 * abs(cos(flip))), 1.0);
}";

/// The slot that draws fire on its black particles: a flame white-yellow at its birth, orange, then
/// deep red, brighter at its heart, then thin grey smoke. Added after the scene's light and tone, so
/// fire glows in the dark. The whole look lives in this one slot (no color slot): one life per
/// fragment, the same on every GPU.
const GLOW: &str = "
uniform float iTime;
uniform float2 iResolution;
uniform float3 iParticleBox;
uniform float4 iParticleMotion;
uniform float3 iParticleVary;
float hash(float2 p) { float3 q = fract(float3(p.xyx) * float3(443.897, 441.423, 437.195)); q += dot(q, q.yzx + 19.19); return fract((q.x + q.y) * q.z); }
half4 main(float2 fragCoord) {
    float2 cell = fragCoord / iResolution * iParticleVary.z;
    float2 id = (floor(cell) + 0.5) / iParticleVary.z;
    float2 p = (fract(cell) - 0.5) / 0.45;
    float h = hash(id);
    float k = hash(id.yx + 0.31);
    float life = fract(h + iTime * (iParticleVary.x + iParticleVary.y * k) * iParticleMotion.x / iParticleBox.y);
    half3 c = mix(half3(1.0, 0.92, 0.6), half3(1.0, 0.55, 0.12), smoothstep(0.02, 0.15, life));
    c = mix(c, half3(0.7, 0.12, 0.03), smoothstep(0.09, 0.2, life));
    float heart = 1.0 - 0.35 * smoothstep(0.0, 1.0, length(p));
    // then thin grey smoke
    float smoke = smoothstep(0.15, 0.3, life);
    return half4(mix(c * heart, half3(0.46 + 0.1 * k), smoke), 1.0);
}";

/// The particles made ready for a control: their scene (rebuilt when count, look or size change),
/// its pose, the material with the two slots, and the slots' inputs for the box.
pub(super) struct BuiltParticles {
    key: (u32, [u8; 4], ParticleKind),
    pub(super) scene: Rc<Scene>,
    /// The node holding the mesh, half the width and height, the fall in mesh units (`face`).
    node: usize,
    half: (f32, f32),
    fall: Option<Vec3>,
    pub(super) pose: Vec<Mat4>,
    pub(super) hidden: Vec<bool>,
    pub(super) materials: Vec<MaterialOverride>,
    pub(super) uniforms: [(&'static str, [f32; 4], usize); 7],
}

impl BuiltParticles {
    /// Turns the quads for this frame's camera: a flake faces it, a drop lies along its fall and
    /// turns about it toward the camera. `pose` must be set first.
    pub(super) fn face(&mut self, view_proj: Mat4) {
        let to_world = Mat3::from_mat4(self.pose.get(self.node).copied().unwrap_or(Mat4::IDENTITY));
        let to_mesh = to_world.inverse();
        // the screen's right and up in the world, and the way toward the viewer
        let right = view_proj.row(0).truncate().normalize_or(Vec3::X);
        let up = view_proj.row(1).truncate().normalize_or(Vec3::Y);
        let toward = right.cross(up);
        let (r, u) = match self.fall {
            Some(fall) => {
                let along = (to_world * -fall).normalize_or(up);
                let mut side = along.cross(toward).normalize_or(right);
                // the same turn as right and up, so the quad faces the camera
                if side.cross(along).dot(toward) < 0.0 {
                    side = -side;
                }
                (side, along)
            }
            None => (right, up),
        };
        let (r, u) = (to_mesh * r * self.half.0, to_mesh * u * self.half.1);
        self.uniforms[5].1 = [r.x, r.y, r.z, 0.0];
        self.uniforms[6].1 = [u.x, u.y, u.z, 0.0];
    }
}

/// The material of the particles: the movement and fade slots, and confetti's colors (programs
/// shared by every control).
pub(super) fn materials(kind: ParticleKind, index: usize) -> Vec<MaterialOverride> {
    // A set after the first reads its own inputs (`iParticle2Low`...): every set's values go to the
    // renderer at once, as slot inputs, and each set's program reads its own.
    let text = |t: &str| -> Rc<str> { if index == 0 { Rc::from(t) } else { Rc::from(t.replace("iParticle", &format!("iParticle{}", index + 1))) } };
    let mut m = MaterialOverride::default();
    m.shaders.0[Slot::Movement as usize] = Some(text(MOVE));
    m.shaders.0[Slot::Alpha as usize] = Some(text(FADE));
    if kind == ParticleKind::Confetti {
        m.shaders.0[Slot::Color as usize] = Some(text(COLOR));
    }
    if kind == ParticleKind::Fire {
        m.shaders.0[Slot::Glow as usize] = Some(text(GLOW));
    }
    m.own_slots = true;
    vec![m]
}

impl Particles3D {
    /// Ready to draw over a scene whose box is `bounds`; `old` is kept when its mesh still fits.
    pub(super) fn build(&self, bounds: (Vec3, Vec3), old: Option<BuiltParticles>, index: usize) -> BuiltParticles {
        let area = self.area_in(bounds);
        let (size, speed) = self.size_speed(area);
        let c = self.color;
        let key = (self.count, [c.r(), c.g(), c.b(), c.a()], self.kind);
        let (lo, hi) = area;
        let box_ = (hi - lo).max(Vec3::splat(1e-3));
        let (vary, sway) = match self.kind {
            ParticleKind::Snow => ([0.6, 0.8], size * 4.0),
            ParticleKind::Rain => ([0.9, 0.2], 0.0),
            ParticleKind::Confetti => ([0.7, 0.6], size * 3.0),
            ParticleKind::Fire => ([0.8, 0.4], size * 0.15),
            ParticleKind::Smoke => ([0.7, 0.6], size * 0.3),
        };
        let n = &NAMES[index.min(MAX_PARTICLE_KINDS - 1)];
        let uniforms = [
            (n[0], [lo.x, lo.y, lo.z, 0.0], 3),
            (n[1], [box_.x, box_.y, box_.z, 0.0], 3),
            (n[2], [speed, self.wind[0], self.wind[1], sway], 4),
            (n[3], [vary[0], vary[1], particle_grid(self.count) as f32, 0.0], 3),
            (n[4], [self.opacity, self.kind as u8 as f32, 0.0, 0.0], 2),
            (n[5], [0.0; 4], 3),
            (n[6], [0.0; 4], 3),
        ];
        let (half, fall) = match self.kind {
            ParticleKind::Snow => ((size * 0.5, size * 0.5), None),
            ParticleKind::Rain => ((size * 0.04, size * 0.5), Some(Vec3::new(self.wind[0], -speed, self.wind[1]).normalize_or(Vec3::NEG_Y))),
            ParticleKind::Confetti => ((size * 0.5, size * 0.22), None),
            ParticleKind::Fire | ParticleKind::Smoke => ((size * 0.5, size * 0.5), None),
        };
        if let Some(mut old) = old
            && old.key == key
        {
            (old.uniforms, old.half, old.fall) = (uniforms, half, fall);
            return old;
        }
        let scene = Rc::new(Model3D::new().part("particles", Mesh3D::particles(self.count), c).to_scene());
        let pose = scene.world(&scene.rest());
        let hidden = vec![false; scene.nodes.len()];
        let node = scene.nodes.iter().position(|n| n.mesh.is_some()).unwrap_or(0);
        BuiltParticles { key, scene, node, half, fall, pose, hidden, materials: materials(self.kind, index), uniforms }
    }
}

/// Builds every set of `p` into `built` (kept per place while it fits), then `ready` on each.
pub(super) fn build_sets(built: &mut Vec<BuiltParticles>, p: &Particles3D, bounds: impl Fn(usize) -> (Vec3, Vec3), mut ready: impl FnMut(&mut BuiltParticles)) {
    let sets: Vec<&Particles3D> = p.sets().collect();
    if p.more.len() + 1 > MAX_PARTICLE_KINDS && built.len() != sets.len() {
        crate::log_line(&format!("add3d: {} particle kinds on one control, {MAX_PARTICLE_KINDS} are drawn", p.more.len() + 1));
    }
    built.truncate(sets.len());
    let mut old: Vec<Option<BuiltParticles>> = built.drain(..).map(Some).collect();
    old.resize_with(sets.len(), || None);
    for (i, (s, o)) in sets.iter().zip(old).enumerate() {
        let mut b = s.build(bounds(i), o, i);
        ready(&mut b);
        built.push(b);
    }
}

/// The slot inputs of each set: `iParticleLow`... for the first, `iParticle2Low`... for the second.
static NAMES: std::sync::LazyLock<Vec<[&'static str; 7]>> = std::sync::LazyLock::new(|| {
    (0..MAX_PARTICLE_KINDS)
        .map(|i| {
            ["Low", "Box", "Motion", "Vary", "Look", "Right", "Up"].map(|n| -> &'static str {
                if i == 0 { Box::leak(format!("iParticle{n}").into_boxed_str()) } else { Box::leak(format!("iParticle{}{n}", i + 1).into_boxed_str()) }
            })
        })
        .collect()
});

/// The app's slot inputs with the particles' added, kept in `cache` (rebuilt only when names change).
pub(super) fn merged_uniforms<'a>(cache: &'a mut Vec<(String, Vec<f32>)>, app: &[(String, Vec<f32>)], sets: &[BuiltParticles]) -> &'a [(String, Vec<f32>)] {
    let ours = || sets.iter().flat_map(|b| &b.uniforms);
    let fits = cache.len() == app.len() + sets.len() * 7
        && cache.iter().zip(app.iter()).all(|(a, b)| a.0 == b.0)
        && cache[app.len()..].iter().zip(ours()).all(|(a, b)| a.0 == b.0);
    if !fits {
        cache.clear();
        cache.extend(app.iter().cloned());
        cache.extend(ours().map(|(n, v, k)| (n.to_string(), v[..*k].to_vec())));
        return cache;
    }
    for (a, b) in cache.iter_mut().zip(app.iter()) {
        a.1.clear();
        a.1.extend_from_slice(&b.1);
    }
    for (a, (_, v, k)) in cache[app.len()..].iter_mut().zip(ours()) {
        a.1.clear();
        a.1.extend_from_slice(&v[..*k]);
    }
    cache
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_is_kept_while_only_motion_changes() {
        let bounds = (Vec3::ZERO, Vec3::new(100.0, 50.0, 100.0));
        let a = Particles3D::snow(10).build(bounds, None, 0);
        let scene = Rc::clone(&a.scene);
        let b = Particles3D::snow(10).wind(5.0, 0.0).build(bounds, Some(a), 0);
        assert!(Rc::ptr_eq(&scene, &b.scene));
        assert_eq!(b.uniforms[2].1[1], 5.0);
        let mut c = Particles3D::rain(10).build(bounds, Some(b), 0);
        assert!(!Rc::ptr_eq(&scene, &c.scene));
        // a drop straight down, seen from the front: across the screen and up it
        c.face(Mat4::IDENTITY);
        assert!(c.uniforms[5].1[0] > 0.0 && c.uniforms[6].1[1] > 0.0);
        let mut s = Particles3D::snow(10).size(2.0).build(bounds, None, 0);
        s.face(Mat4::IDENTITY);
        assert_eq!((s.uniforms[5].1, s.uniforms[6].1), ([1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]));
        // 10 particles on a 4 x 4 grid of cells
        assert_eq!(c.uniforms[3].1[2], 4.0);
    }

    #[test]
    fn confetti_has_its_own_mesh_colors_and_flat_strips() {
        let bounds = (Vec3::ZERO, Vec3::new(100.0, 50.0, 100.0));
        let snow = Particles3D::snow(10).build(bounds, None, 0);
        let scene = Rc::clone(&snow.scene);
        // same count and color as the snow: a new mesh all the same, with the color slot
        let mut c = Particles3D::confetti(10).build(bounds, Some(snow), 0);
        assert!(!Rc::ptr_eq(&scene, &c.scene));
        assert!(c.materials[0].shaders.0[Slot::Color as usize].is_some());
        assert!(materials(ParticleKind::Snow, 0)[0].shaders.0[Slot::Color as usize].is_none());
        assert_eq!(c.uniforms[4].1[1], 2.0);
        // a strip, wider than tall, facing the camera
        c.face(Mat4::IDENTITY);
        assert!(c.uniforms[5].1[0] > c.uniforms[6].1[1] * 2.0);
    }

    #[test]
    fn fire_rises_from_a_column_on_the_floor_and_glows() {
        let bounds = (Vec3::ZERO, Vec3::new(100.0, 50.0, 100.0));
        let f = Particles3D::fire(10).build(bounds, None, 0);
        // a column a fifth of the scene wide, on its floor, in the middle
        assert_eq!(f.uniforms[0].1[..3], [40.0, 0.0, 40.0]);
        assert_eq!(f.uniforms[1].1[0], 20.0);
        assert_eq!(f.uniforms[4].1[1], ParticleKind::Fire as u8 as f32);
        let m = &f.materials[0].shaders.0;
        assert!(m[Slot::Glow as usize].is_some() && m[Slot::Color as usize].is_none());
        // smoke keeps its own color: no color slot, no glow
        let s = &materials(ParticleKind::Smoke, 0)[0].shaders.0;
        assert!(s[Slot::Glow as usize].is_none() && s[Slot::Color as usize].is_none());
    }

    #[test]
    fn merged_uniforms_update_in_place() {
        let bounds = (Vec3::ZERO, Vec3::splat(10.0));
        let app = vec![("iTint".to_string(), vec![1.0])];
        let mut cache = Vec::new();
        let one = [Particles3D::snow(10).opacity(0.5).build(bounds, None, 0)];
        assert_eq!(merged_uniforms(&mut cache, &app, &one).len(), 8);
        let one = [Particles3D::snow(10).opacity(0.7).build(bounds, None, 0)];
        let merged = merged_uniforms(&mut cache, &app, &one);
        assert_eq!(merged[5], ("iParticleLook".to_string(), vec![0.7, 0.0]));
    }

    #[test]
    fn joined_kinds_keep_their_settings_and_read_their_own_inputs() {
        let p = Particles3D::fire(30).wind(1.0, 0.0).and(Particles3D::smoke(20).and(Particles3D::rain(10)));
        let sets: Vec<_> = p.sets().map(|s| (s.kind(), s.count(), s.wind)).collect();
        assert_eq!(sets, vec![(ParticleKind::Fire, 30, [1.0, 0.0]), (ParticleKind::Smoke, 20, [0.0, 0.0]), (ParticleKind::Rain, 10, [0.0, 0.0])]);
        let bounds = (Vec3::ZERO, Vec3::splat(10.0));
        let built: Vec<_> = p.sets().enumerate().map(|(i, s)| s.build(bounds, None, i)).collect();
        assert_eq!(built[0].uniforms[0].0, "iParticleLow");
        assert_eq!(built[1].uniforms[2].0, "iParticle2Motion");
        assert_eq!(built[2].uniforms[6].0, "iParticle3Up");
        let text = |b: &BuiltParticles| b.materials[0].shaders.0[Slot::Movement as usize].clone().unwrap();
        assert!(text(&built[0]).contains("iParticleLow") && !text(&built[0]).contains("iParticle2"));
        assert!(text(&built[1]).contains("iParticle2Low") && !text(&built[1]).contains("iParticleLow"));
        let mut cache = Vec::new();
        let merged = merged_uniforms(&mut cache, &[], &built);
        assert_eq!(merged.len(), 21);
        let names: std::collections::HashSet<_> = merged.iter().map(|m| m.0.as_str()).collect();
        assert_eq!(names.len(), 21, "every set's inputs have names of their own");
        let many = (0..10).fold(Particles3D::snow(1), |p, _| p.and(Particles3D::rain(1)));
        assert_eq!(many.sets().count(), MAX_PARTICLE_KINDS);
    }
}
