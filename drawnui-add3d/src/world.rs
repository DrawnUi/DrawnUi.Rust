//! World coordinates and retained GPU resources for Apple Metal, Windows OpenGL, Android Vulkan / GLES and Emscripten WebGL2.
//! One control, one depth buffer. Use ordinary DrawnUI children above it for HUD.
pub(crate) mod gpu;
/// Perspective screen-space reflections. Choose distance and allowable depth error in world units.
#[derive(Clone, Copy, Debug)]
pub struct ScreenReflections {
    /// Ray samples before refinement, clamped to 4..=64.
    pub steps: u8,
    pub distance: f32,
    pub thickness: f32,
}
impl Default for ScreenReflections {
    fn default() -> Self {
        Self { steps: 24, distance: 25., thickness: 0.35 }
    }
}

mod rain;
pub use rain::Rain3D;
pub(crate) mod particles;
pub use particles::{ParticleSheet3D, ParticleSystem3D};
mod post_processing;
pub use post_processing::PostProcessing3D;
mod ambient;
pub(crate) mod near_shadows;
pub use ambient::AmbientOcclusion3D;
pub(crate) mod look;
pub use look::ColorLook3D;
mod features;
mod sksl;
pub use sksl::{FixedValue, MaterialShader3D};
mod refused;
pub use features::WorldFeatures3D;
mod lights;
pub use lights::{PointLight3D,SpotLight3D,Glow3D};
mod coverage;
pub(crate) mod packed;
mod scatter;
pub use scatter::{Scatter2D, ScatterPoint};
mod probe;
mod planar;
pub use planar::PlanarReflection;
pub use probe::ReflectionProbe;
mod volume;
pub use volume::VolumetricFog3D;
mod atmosphere;
pub use atmosphere::Atmosphere;
mod environment;
pub use environment::{LocalEnvironment, ReflectedStrip};
mod sky;
pub use sky::Sky3D;
mod ribbon;
pub use ribbon::Ribbon;
mod marks;
pub use marks::{Mark3D, Marks};
mod stretches;
pub use stretches::Stretches3D;
use crate::Mesh3D;
use drawnui::{Build, Control, ControlId, Cx, Dirty, FrameTick, PaintCx};
pub use glam::{Mat4, Quat, Vec3, Vec4};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ops::Range,
};

#[derive(Clone, Copy, Debug)]
pub struct Camera3D {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y_degrees: f32,
    pub near: f32,
    pub far: f32,
    pub ortho_height: Option<f32>,
}
impl Camera3D {
    pub fn perspective(fov: f32, near: f32, far: f32) -> Self {
        assert!(fov > 0. && fov < 180. && near > 0. && far > near);
        Self {
            eye: Vec3::Z,
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y_degrees: fov,
            near,
            far,
            ortho_height: None,
        }
    }
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let p = match self.ortho_height {
            Some(h) => Mat4::orthographic_rh_gl(
                -h * aspect / 2.,
                h * aspect / 2.,
                -h / 2.,
                h / 2.,
                self.near,
                self.far,
            ),
            None => Mat4::perspective_rh_gl(
                self.fov_y_degrees.to_radians(),
                aspect,
                self.near,
                self.far,
            ),
        };
        p * Mat4::look_at_rh(self.eye, self.target, self.up)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct ShadowMap3D {
    pub resolution: i32,
    pub span: f32,
    pub center: Vec3,
    pub bias: f32,
    pub normal_bias: f32,
}
impl ShadowMap3D {
    pub fn matrix(&self, sun: Vec3) -> Mat4 {
        let r = self.span * 0.5;
        let up = if sun.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let rotation = Mat4::look_at_rh(Vec3::ZERO, -sun, up);
        let c = rotation.transform_point3(self.center);
        let texel = self.span / self.resolution as f32;
        let center = Vec3::new(
            (c.x / texel).round() * texel,
            (c.y / texel).round() * texel,
            c.z + self.span,
        );
        Mat4::orthographic_rh_gl(-r, r, -r, r, 0.01, 2. * self.span)
            * Mat4::from_translation(-center)
            * rotation
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Opaque,
    Alpha,
    Additive,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    Unlit,
    Lambert,
    Phong,
    MetallicRoughness,
}
/// A value of a shader. More kinds may come: a `match` needs a `_`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Uniform {
    Int(i32),
    Float(f32),
    Vec2([f32; 2]),
    Vec3(Vec3),
    Vec4(Vec4),
    Matrix(Mat4),
    /// An array, `uniform float4 lamps[16];` in SkSL.
    Vectors(Vec<Vec4>),
}
#[derive(Clone, Debug)]
pub struct Material3D {
    pub shading: Shading,
    pub color: Vec4,
    pub emissive: Vec3,
    pub metallic: f32,
    pub roughness: f32,
    /// Strength and roughness. Prefer [Self::set_clearcoat] for validated input.
    pub clearcoat: [f32; 2],
    /// Wear alpha response. Configure with set_wetness.
    pub wetness: Vec4,
    /// Opt into dynamic reflections. See [Material3D::set_probe_strength].
    pub probe_strength: f32,
    /// Screen-space reflection weight (0..1). Requires standard vertex stage,
    /// opaque depth-writing geometry without cutouts and World3D::screen_reflections.
    pub screen_reflection: f32,
    /// Composite selected planar subjects in this SSR receiver. What a selected subject hides
    /// has no data on screen: give such a floor its own reflection there too, an environment
    /// cube with `reflectivity` above 0 or a reflection probe with `probe_strength` above 0
    /// (both default to 0, which shows the floor's own color).
    pub planar_receiver: bool,
    /// Normal-map distortion for screen reflections. 0 disables, 1 default, 2 maximum.
    pub screen_normal_strength: f32,
    /// Positive exposure enables ACES filmic fit on this material. Zero preserves legacy output.
    pub exposure: f32,
    pub gloss: f32,
    pub reflectivity: f32,
    pub blend: Blend,
    pub alpha_cutoff: f32,
    pub depth_test: bool,
    pub depth_write: bool,
    pub double_sided: bool,
    pub polygon_offset: Option<(f32, f32)>,
    pub order: i32,
    /// Soft edges where a blended surface (Alpha or Additive) meets the scene behind it: it fades
    /// out over this many world units in front of the opaque surface, so smoke, beams and water
    /// show no hard line where they cut into walls and ground. 0 = off.
    pub depth_fade: f32,
    /// Fraction of hemisphere fill retained in directional shadow.
    pub shadow_ambient: f32,
    pub receives_shadow: bool,
    /// Apply instance data as UV offset (xy) and scale (zw) in built-in vertex stage.
    pub instance_uv: bool,
    /// Read aoMap at the second UV set (`Vertex::attributes[0]` xy), as baked occlusion or a baked
    /// shadow needs. It dims fill light only, never the sun. Every other map keeps the first set.
    pub occlusion_uv2: bool,
    /// baseMap and emissiveMap hold sRGB colors, as image files and glTF do: they are decoded to
    /// linear before lighting. Imported materials set it. False uses the texels as they are.
    pub srgb_maps: bool,
    /// Thin glass on a MetallicRoughness material with Blend::Alpha: the alpha of `color` and baseMap
    /// dims only the tint and what is seen through. Sun and lamp highlights, sky reflection
    /// (`reflectivity`) and clear coat keep full strength, stronger at grazing angles. A node's
    /// tint alpha still fades the whole pane. One blended draw: no refraction, no blur behind.
    pub thin_glass: bool,
    /// Texture travel during exposure in UV units. Zero keeps single-sample filtering.
    pub uv_motion: [f32; 2],
    /// Tag opaque scenery for camera motion blur.
    pub scenery: bool,
    /// Include opaque geometry in horizontal reflection pass.
    pub reflected: bool,
    pub billboard: bool,
    /// A look of its own in SkSL, on every GPU API: see [MaterialShader3D].
    pub shader: Option<MaterialShader3D>,
    /// Full GLSL 330 stages. None selects built-in stage.
    pub vertex: Option<&'static str>,
    pub fragment: Option<&'static str>,
    pub uniforms: BTreeMap<String, Uniform>,
    /// Built-in sampler names are baseMap, aoMap, emissiveMap, decalMap, normalMap and metalRoughMap. Up to six 2D maps.
    pub textures: BTreeMap<String, TextureId>,
}
impl Material3D {
    /// A vertex stage that is not the built-in one: where its points go is not known here.
    pub(crate) fn own_vertex(&self) -> bool {
        self.vertex.is_some() || self.shader.as_ref().is_some_and(|s| s.moves())
    }

    /// Replace linear RGB emission, multiplied by emissiveMap when present.
    /// Zero strength turns emission off. Invalid inputs preserve previous value.
    pub fn set_emissive(&mut self, color: Vec3, strength: f32) -> Result<(), &'static str> {
        let emission = color * strength;
        if !color.is_finite() || color.min_element() < 0. || !strength.is_finite()
            || strength < 0. || !emission.is_finite()
        {
            return Err("Emission requires finite nonnegative RGB, strength and product");
        }
        self.emissive = emission;
        Ok(())
    }

    /// Wear alpha drives (strength, target roughness, darkening, normal flattening).
    /// None or nonfinite inputs disable wetness. Set wearRepeat on wearMap materials.
    pub fn set_wetness(&mut self, wet: Option<(f32, f32, f32, f32)>) {
        self.wetness = match wet {
            Some((s, r, d, n)) if [s,r,d,n].iter().all(|x| x.is_finite()) && s > 0. =>
                Vec4::new(s, r, d, n).clamp(Vec4::ZERO, Vec4::ONE),
            _ => Vec4::ZERO,
        };
    }

    /// Set dielectric coating (strength, perceptual roughness) on metallic-roughness surfaces.
    /// Values clamp to 0..1. None, zero strength or non-finite input disables coating.
    /// Custom fragments receive the same pair as uniform vec2 clearcoatParams.
    pub fn set_clearcoat(&mut self, coat: Option<(f32, f32)>) {
        self.clearcoat = match coat {
            Some((s, r)) if s.is_finite() && r.is_finite() && s > 0.0 => {
                [s.min(1.0), r.clamp(0.0, 1.0)]
            }
            _ => [0.0; 2],
        };
    }
}
impl Default for Material3D {
    fn default() -> Self {
        Self {
            shading: Shading::Lambert,
            color: Vec4::ONE,
            emissive: Vec3::ZERO,
            metallic: 0.,
            roughness: 0.5,
            clearcoat: [0.; 2],
            wetness: Vec4::ZERO,
            probe_strength: 0.,
            screen_reflection: 0.,
            planar_receiver: false,
            screen_normal_strength: 1.,
            exposure: 0.,
            gloss: 48.,
            reflectivity: 0.,
            blend: Blend::Opaque,
            alpha_cutoff: 0.,
            depth_test: true,
            depth_write: true,
            double_sided: false,
            polygon_offset: None,
            order: 0,
            depth_fade: 0.,
            shadow_ambient: 1.,
            receives_shadow: true,
            instance_uv: false,
            occlusion_uv2: false,
            srgb_maps: false,
            thin_glass: false,
            uv_motion: [0.; 2],
            scenery: false,
            reflected: false,
            billboard: false,
            shader: None,
            vertex: None,
            fragment: None,
            uniforms: BTreeMap::new(),
            textures: BTreeMap::new(),
        }
    }
}
macro_rules! id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub(crate) usize);
    };
}
id!(MeshId);
id!(TextureId);
id!(MaterialId);
id!(NodeId);

#[derive(Clone, Debug)]
pub struct Node {
    effect: WorldFeatures3D,
    parent: Option<NodeId>,
    geometry: Option<(MeshId, MaterialId)>,
    distant: Option<Box<DistanceLod>>,
    /// What a planar reflection shows instead (`set_planar_mesh`).
    planar: Option<(MeshId, MaterialId)>,
    pub local: Mat4,
    pub tint: Vec4,
    pub data: Vec4,
    pub casts_shadow: bool,
    pub visible: bool,
    pub cull: bool,
    pub max_distance: f32,
    /// Color pass fades from this center distance to max_distance when culling is enabled.
    /// Non-opaque shaders must honor tint alpha.
    /// Keep shadow range inside fade_start. Disabled by default.
    pub fade_start: f32,
    /// Its joints (`World3D::skins`).
    skin: Option<usize>,
    /// Lies on other surfaces (`World3D::marks`).
    mark: bool,
}
#[derive(Clone, Debug)]
struct DistanceLod {
    geometry: (MeshId, MaterialId),
    near2: f32,
    far2: f32,
    /// From the node's origin to its farthest point where distances count from the surface (stretches).
    margin: f32,
    active: Cell<bool>,
}

impl Node {
    /// Replace mesh and material beyond far distance in world units. Switch back
    /// inside near distance to avoid flicker. Both meshes must share a local origin.
    /// Main, reflection and shadow passes use distance from camera to node origin.
    pub fn set_distant_lod(&mut self, near: f32, far: f32, mesh: MeshId, material: MaterialId) {
        assert!(self.geometry.is_some(), "LOD requires a mesh node");
        assert!(near > 0. && near <= far && far.is_finite());
        self.distant = Some(Box::new(DistanceLod {
            geometry: (mesh, material),
            near2: near * near,
            far2: far * far,
            margin: 0.,
            active: Cell::new(false),
        }));
    }

    /// Moves the distances of the far version it has (`set_distant_lod`, `World3D::add_stretches`),
    /// for a quality setting. Infinity: always the near one. Nothing on a node without one.
    pub fn set_distant_range(&mut self, near: f32, far: f32) {
        assert!(near > 0. && near <= far);
        if let Some(lod) = &mut self.distant {
            (lod.near2, lod.far2) = ((near + lod.margin).powi(2), (far + lod.margin).powi(2));
        }
    }

    #[cfg(feature = "net-world")]
    pub(crate) fn has_distant(&self) -> bool {
        self.distant.is_some()
    }

    pub fn clear_distant_lod(&mut self) {
        self.distant = None;
    }

    /// Mesh and material a planar reflection shows for this node, near or far: its picture is
    /// smaller and blurred, so a lighter mesh looks the same there. Both meshes must share a
    /// local origin. `None`: what the camera sees. Nothing on a skinned node.
    pub fn set_planar_mesh(&mut self, version: Option<(MeshId, MaterialId)>) {
        assert!(self.geometry.is_some(), "a planar mesh requires a mesh node");
        self.planar = version;
    }

    fn geometry_at(&self, matrix: Mat4, eye: Vec3) -> Option<(MeshId, MaterialId)> {
        if let Some(lod) = &self.distant {
            let threshold = if lod.active.get() { lod.near2 } else { lod.far2 };
            let distant = matrix.w_axis.truncate().distance_squared(eye) >= threshold;
            lod.active.set(distant);
            if distant {
                return Some(lod.geometry);
            }
        }
        self.geometry
    }
}

/// Interleaved vertex. Locations 0..3 position/normal/UV/color, 4..7 custom streams.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub attributes: [[f32; 4]; 4],
}
pub struct Geometry {
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) range: Range<usize>,
    pub(crate) dirty: Cell<Option<(usize, usize)>>,
    center: Vec3,
    half_extents: Vec3,
    radius: f32,
    /// What each joint moves (`skin::joint_spheres`); `None` = not skinned.
    spheres: Option<std::rc::Rc<[(Vec3, f32)]>>,
}
impl From<Mesh3D> for Geometry {
    fn from(m: Mesh3D) -> Self {
        m.into_world()
    }
}
impl Geometry {
    /// Ranges and bounds without vertex or index data (`World3D::prepare_state`'s copy).
    pub(crate) fn shape_copy(&self) -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            range: self.range.clone(),
            dirty: Cell::new(None),
            center: self.center,
            half_extents: self.half_extents,
            radius: self.radius,
            spheres: self.spheres.clone(),
        }
    }
    pub(crate) fn from_parts(
        pos: Vec<[f32; 3]>,
        norm: Vec<[f32; 3]>,
        uv: Vec<[f32; 2]>,
        idx: Vec<u32>,
    ) -> Self {
        assert!(
            !pos.is_empty()
                && !idx.is_empty()
                && idx.len() <= i32::MAX as usize
                && idx.iter().all(|i| (*i as usize) < pos.len())
        );
        let vertices: Vec<_> = pos
            .into_iter()
            .enumerate()
            .map(|(i, p)| Vertex {
                position: p,
                normal: norm[i],
                uv: uv.get(i).copied().unwrap_or([0.; 2]),
                color: [1.; 4],
                attributes: [[0.; 4]; 4],
            })
            .collect();
        Self::from_vertices(vertices, idx)
    }
    fn from_vertices(vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        let mut mesh = Self {
            vertices,
            range: 0..indices.len(),
            indices,
            dirty: Cell::new(None),
            center: Vec3::ZERO,
            half_extents: Vec3::ZERO,
            radius: 0.,
            spheres: None,
        };
        mesh.rebound();
        mesh
    }
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    /// The triangles: a list, three indices per triangle, each pointing into `vertices()`.
    /// Counter-clockwise triangles (seen from outside) are front faces.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    pub fn set_draw_range(&mut self, range: Range<usize>) {
        assert!(
            range.start <= range.end && range.end <= self.indices.len() && range.len() % 3 == 0
        );
        self.range = range;
    }
    pub fn edit(&mut self, r: Range<usize>, f: impl FnOnce(&mut [Vertex])) {
        f(&mut self.vertices[r.clone()]);
        if r.is_empty() {
            return;
        }
        let (lo, hi) = self.dirty.get().unwrap_or((r.start, r.end));
        self.dirty.set(Some((lo.min(r.start), hi.max(r.end))));
        // Conservatively grow bounds on partial edits. Rebound after a large deformation.
        for v in &self.vertices[r] {
            self.half_extents = self.half_extents.max((Vec3::from(v.position) - self.center).abs());
            self.radius = self
                .radius
                .max(self.center.distance(Vec3::from(v.position)));
        }
    }
    pub fn rebound(&mut self) {
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for v in &self.vertices {
            let p = Vec3::from(v.position);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        self.center = (lo + hi) * 0.5;
        self.half_extents = (hi - self.center).max(self.center - lo);
        self.radius = hi.distance(self.center);
    }
}
pub struct Texture {
    pub(crate) w: i32,
    pub(crate) h: i32,
    pub(crate) rgba: Vec<u8>,
    pub(crate) dirty: Cell<Option<[i32; 4]>>,
    pub(crate) repeat: bool,
    pub(crate) coverage: Option<u8>,
    /// A KTX2 file in place of `rgba` (packed.rs).
    pub(crate) packed: Option<packed::Packed>,
    /// Turned from blocks to pixels after its upload: the GPU texture is made anew.
    pub(crate) reformed: Cell<bool>,
}
impl Texture {
    /// Size and switches without pixels (`World3D::prepare_state`'s copy).
    pub(crate) fn size_copy(&self) -> Self {
        Self { w: self.w, h: self.h, rgba: Vec::new(), dirty: Cell::new(None), repeat: self.repeat, coverage: self.coverage, packed: None, reformed: Cell::new(false) }
    }
    pub fn rgba(w: i32, h: i32, rgba: Vec<u8>, repeat: bool) -> Self {
        assert!(w > 0 && h > 0 && rgba.len() == w as usize * h as usize * 4);
        Self {
            w,
            h,
            rgba,
            repeat,
            coverage: None,
            packed: None,
            reformed: Cell::new(false),
            dirty: Cell::new(None),
        }
    }
    pub fn update(&mut self, x: i32, y: i32, w: i32, h: i32, pixels: &[u8]) {
        assert!(
            x >= 0
                && y >= 0
                && w > 0
                && h > 0
                && x <= self.w - w
                && y <= self.h - h
                && pixels.len() == w as usize * h as usize * 4
        );
        self.unpack();
        for (j, line) in pixels.chunks_exact(w as usize * 4).enumerate() {
            let i = ((y as usize + j) * self.w as usize + x as usize) * 4;
            self.rgba[i..i + line.len()].copy_from_slice(line);
        }
        let [l, t, r, b] = self.dirty.get().unwrap_or([x, y, x + w, y + h]);
        self.dirty
            .set(Some([l.min(x), t.min(y), r.max(x + w), b.max(y + h)]));
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub visible: usize,
    pub culled: usize,
    pub batches: usize,
    pub shadow_batches: usize,
    pub reflection_batches: usize,
    /// Additional opaque batches drawn for screen-space reflections.
    pub ssr_batches: usize,
    /// Selected mirror draws including SSR exclusion mask.
    pub planar_batches: usize,
    /// Cubemap faces refreshed and draw batches submitted for them in this frame.
    pub probe_faces: usize,
    pub probe_batches: usize,
    pub triangles: usize,
    pub width: i32,
    pub height: i32,
    pub uploads: usize,
    pub cpu_ms: f32,
}
/// Rendering defaults for World3D. Scale applies only to 3D, never to DrawnUI controls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Quality3D {
    Desktop,
    Mobile,
    Full,
}

impl Default for Quality3D {
    fn default() -> Self {
        #[cfg(target_os = "emscripten")]
        {
            unsafe extern "C" {
                // src/web.c: Android, or a coarse pointer on a dense screen.
                fn dui_add3d_mobile() -> i32;
            }
            // Runs once per world, on the browser thread.
            if unsafe { dui_add3d_mobile() } != 0 {
                return Self::Mobile;
            }
        }
        if cfg!(any(target_os = "android", all(target_os = "ios", not(target_abi = "macabi")))) { Self::Mobile } else { Self::Desktop }
    }
}

impl Quality3D {
    /// Suggested size for optional directional shadow maps.
    pub fn shadow_size(self) -> i32 {
        if self == Self::Mobile { 1024 } else { 2048 }
    }

    fn resolution(self) -> Resolution {
        let mobile = self == Self::Mobile;
        let auto_ms = 1000. / Resolution::auto_target_fps(drawnui::display_refresh_rate());
        Resolution {
            scale: if mobile { 0.65 } else { 1. },
            minimum: if mobile { 0.55 } else { 0.6 },
            maximum: if mobile { 0.8 } else { 1. },
            target_ms: (self != Self::Full).then_some(auto_ms),
            auto_ms,
            density: None,
            density_state: None,
            minimum_pixels: if mobile { 520_000 } else { 0 },
            reference_pixels: if mobile { 1_800_000 } else { 0 },
            timing: AdaptiveTiming3D::default(),
            feedback: AdaptiveFeedback::default(),
        }
    }
}

/// Optional adaptive start density and recovery budget, in physical scene pixels.
/// Explicit minimum scale takes precedence over budget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Density3D {
    pub pixels_per_point: f32,
    pub pixel_budget: u32,
}

/// Continuous pressure and recovery delays, in milliseconds. Both must be finite and positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdaptiveTiming3D {
    pub downshift_ms: f32,
    pub upshift_ms: f32,
}

impl Default for AdaptiveTiming3D {
    fn default() -> Self {
        Self { downshift_ms: 250., upshift_ms: 6000. }
    }
}

#[derive(Default)]
struct AdaptiveFeedback {
    elapsed_ms: f64,
    cost_ms: f64,
    budget_ms: f64,
    slow_ms: f64,
    fast_ms: f64,
}

pub struct Resolution {
    pub density: Option<Density3D>,
    density_state: Option<(Density3D, f32, f32, f32, f32)>,
    pub scale: f32,
    pub minimum: f32,
    pub maximum: f32,
    /// None disables adaptation. Use set_auto_refresh to resume following display refresh.
    pub target_ms: Option<f32>,
    auto_ms: f32,
    /// Lower bound for adaptive detail on smaller displays. Never supersample.
    pub minimum_pixels: u32,
    /// Adaptive scale uses at most this many reference pixels before scaling.
    /// Zero uses full viewport. HUD and fixed-resolution draws are unaffected.
    pub reference_pixels: u32,
    timing: AdaptiveTiming3D,
    feedback: AdaptiveFeedback,
}
impl Resolution {
    /// Half of display refresh. Unknown rates use DrawnUI's 60 Hz fallback.
    pub fn auto_target_fps(hz: f32) -> f32 {
        if hz.is_finite() && hz > 0. { hz * 0.5 } else { 30. }
    }
    /// Supply current host refresh, retaining learned scale on a display change.
    pub fn set_auto_refresh(&mut self, hz: f32) {
        let ms = 1000. / Self::auto_target_fps(hz);
        if self.target_ms != Some(ms) {
            self.reset();
            self.target_ms = Some(ms);
        }
        self.auto_ms = ms;
    }
    fn follow_display(&mut self, hz: f32) {
        if self.target_ms == Some(self.auto_ms) {
            self.set_auto_refresh(hz);
        }
    }
    fn reset(&mut self) {
        self.feedback = AdaptiveFeedback::default();
    }
    pub fn adaptive_timing(&self) -> AdaptiveTiming3D {
        self.timing
    }
    /// Changing delays clears accumulated timing but preserves current scale.
    pub fn set_adaptive_timing(&mut self, timing: AdaptiveTiming3D) -> Result<(), &'static str> {
        if ![timing.downshift_ms, timing.upshift_ms].iter().all(|x| x.is_finite() && *x > 0.) {
            return Err("Adaptive delays must be finite positive milliseconds");
        }
        if self.timing != timing {
            self.timing = timing;
            self.reset();
        }
        Ok(())
    }
    /// Hosted controls supply viewport automatically. Direct callers pass physical
    /// dimensions and actual canvas pixels per logical point before sampling.
    pub fn update_viewport(&mut self, width: f32, height: f32, rendering_scale: f32) {
        self.fit_density(width * height, rendering_scale);
    }

    fn fit_density(&mut self, area: f32, rendering_scale: f32) {
        let Some(policy) = self.density.filter(|d| self.target_ms.is_some()
            && d.pixels_per_point.is_finite() && d.pixels_per_point > 0. && d.pixel_budget > 0)
        else {
            self.density_state = None;
            return;
        };
        if !area.is_finite() || area <= 0. || !rendering_scale.is_finite() || rendering_scale <= 0. {
            return;
        }
        let state = (policy, area, rendering_scale, self.minimum, self.maximum);
        if self.density_state == Some(state) { return; }
        self.density_state = Some(state);
        self.scale = (policy.pixels_per_point / rendering_scale)
            .clamp(self.minimum.clamp(0.25, 1.), self.ceiling());
        self.reset();
    }

    fn ceiling(&self) -> f32 {
        let mut limit = self.maximum;
        if let Some((d, area, ..)) = self.density_state {
            limit = limit.min((d.pixel_budget as f32 / area).sqrt());
        }
        limit.clamp(self.minimum.clamp(0.25, 1.), 1.)
    }

    pub(super) fn effective_scale(&self, width: f32, height: f32) -> f32 {
        let scale = self.scale.clamp(0.25, 1.);
        if self.target_ms.is_none() || self.density_state.is_some() {
            return scale;
        }
        let area = (width * height).max(1.);
        let reference = if self.reference_pixels == 0 {
            area
        } else {
            area.min(self.reference_pixels as f32)
        };
        let pixels = (reference * scale * scale).max(self.minimum_pixels as f32);
        (pixels / area).min(1.).sqrt()
    }
    // Keep learned pixel budget on large viewport jumps. Do this before
    // render target allocation, never override fixed resolution or the floor.
    fn resize(&mut self, old: f32, new: f32) {
        if self.target_ms.is_none() || old <= 0. || new <= 0. { return; }
        let cap = if self.reference_pixels == 0 { f32::INFINITY } else { self.reference_pixels as f32 };
        let (before, after) = (old.min(cap), new.min(cap));
        if after < before * 1.25 && before < after * 1.25 { return; }
        let floor = self.minimum.clamp(0.25, 1.);
        let ceiling = self.maximum.clamp(floor, 1.);
        let budget = (before * self.scale * self.scale).max(self.minimum_pixels as f32);
        self.scale = (((budget / after).sqrt() * 20.).ceil() / 20.).clamp(floor, ceiling);
        self.reset();
    }
    pub fn sample(&mut self, ms: f32) {
        let Some(target) = self.target_ms.filter(|v| v.is_finite() && *v > 0.) else {
            self.reset();
            return;
        };
        if !ms.is_finite() || ms <= 0. || ms > 250. {
            self.reset();
            return;
        }
        // Use actual elapsed time for both delays. Cap only cost attributed to a single stall.
        let down = f64::from(self.timing.downshift_ms);
        let up = f64::from(self.timing.upshift_ms);
        let ceiling = self.ceiling();
        let f = &mut self.feedback;
        f.elapsed_ms += f64::from(ms);
        f.cost_ms += f64::from(ms.min(target * 2.));
        f.budget_ms += f64::from(target);
        // Average mixed refresh intervals. Shorten final window to respect custom delays.
        let window = 250_f64.min(down - f.slow_ms).min(up - f.fast_ms);
        const EPS_MS: f64 = 0.001;
        if f.elapsed_ms + EPS_MS < window { return; }
        let ratio = (f.cost_ms / f.budget_ms) as f32;
        let elapsed = f.elapsed_ms;
        f.elapsed_ms = 0.;
        f.cost_ms = 0.;
        f.budget_ms = 0.;
        // Vsync can hide spare capacity at full speed.
        let recovery = if target <= 17. { 1.01 } else { 0.97 };
        f.slow_ms = if ratio > 1.08 { f.slow_ms + elapsed } else { 0. };
        f.fast_ms = if ratio < recovery { f.fast_ms + elapsed } else { 0. };
        if ratio > 1.08 && f.slow_ms + EPS_MS >= down {
            let step = (self.scale * (1. - ratio.sqrt().recip()) * 20.).round().clamp(1., 2.);
            self.scale = (self.scale - step * 0.05).clamp(self.minimum.clamp(0.25, 1.), ceiling);
            f.slow_ms = 0.;
        } else if ratio < recovery && f.fast_ms + EPS_MS >= up {
            self.scale = (self.scale + 0.05).min(ceiling);
            f.fast_ms = 0.;
        }
    }
}
#[test]
fn parent_changes_preserve_order_and_local_pose() {
    let mut w = World3D::new(Camera3D::perspective(45., 0.05, 500.));
    let root = w.group(None, Mat4::IDENTITY);
    let pose = Mat4::from_translation(Vec3::X);
    let child = w.group(None, pose);
    assert!(w.set_parent(child, Some(root)));
    let epoch = w.motion_epoch;
    assert!(!w.set_parent(root, Some(child)));
    assert!(!w.set_parent(child, Some(child)));
    assert!(!w.set_parent(NodeId(99), None));
    assert!(w.set_parent(child, Some(root)));
    assert_eq!(w.motion_epoch, epoch);
    assert_eq!(w.node(child).parent, Some(root));
    assert!(w.set_parent(child, None));
    assert_ne!(w.motion_epoch, epoch);
    assert_eq!(w.node(child).parent, None);
    assert_eq!(w.node(child).local, pose);
}

#[cfg(test)]
#[test]
fn a_state_copy_keeps_smaa_auto() {
    let mut w = World3D::new(Camera3D::perspective(45., 0.1, 100.));
    assert!(w.smaa_auto && !w.smaa && !w.msaa, "SMAA smooths edges by default");
    let copy = w.state_copy();
    assert!(copy.smaa_auto && copy.smaa_on(1) == w.smaa_on(1) && copy.smaa_on(4) == w.smaa_on(4));
}

#[cfg(test)]
#[test]
fn density_budget_preserves_feedback_and_manual_limits() {
    let mut r = Quality3D::Mobile.resolution();
    r.minimum = 0.25;
    r.maximum = 1.;
    r.density = Some(Density3D { pixels_per_point: 1.65, pixel_budget: 1_300_000 });
    for (w,h,d,expected) in [(1280.,720.,1.,1.), (1920.,1080.,1.,0.7918),
        (2622.,1206.,3.,0.55), (2800.,1260.,3.5,0.47143)] {
        r.update_viewport(w,h,d);
        assert!((r.effective_scale(w,h) - expected).abs() < 0.001);
    }
    let ms = r.target_ms.unwrap();
    for _ in 0..16 { r.update_viewport(2800.,1260.,3.5); r.sample(ms * 1.5); }
    assert!(r.scale < 0.47);
    for _ in 0..((60000. / (ms * 0.5)).ceil() as usize) { r.sample(ms * 0.5); }
    assert!((r.scale - (1_300_000f32 / (2800.*1260.)).sqrt()).abs() < 0.0001);
    r.update_viewport(1280.,720.,3.);
    assert!((r.scale - 0.55).abs() < 0.001);
    r.update_viewport(1280.,720.,1.);
    assert_eq!(r.scale, 1.);
    r.minimum = 0.7;
    r.maximum = 0.7;
    r.update_viewport(3840.,2160.,3.);
    assert_eq!(r.scale, 0.7);
    r.target_ms = None;
    r.scale = 1.;
    r.update_viewport(3840.,2160.,3.);
    assert_eq!(r.effective_scale(3840.,2160.), 1.);
}

#[test]
fn auto_budget_tracks_display_not_quality() {
    for q in [Quality3D::Desktop, Quality3D::Mobile] {
        let mut r = q.resolution();
        for hz in [30., 59.94, 60., 90., 120., 144., 165., 240.] {
            r.follow_display(hz);
            assert_eq!(r.target_ms, Some(1000. / (hz * 0.5)));
        }
        r.follow_display(120.);
        r.scale = 0.8;
        for _ in 0..16 { r.sample(1000. / 45.); }
        assert!(r.scale < 0.8);
        for _ in 0..875 { r.sample(1000. / 70.); }
        assert_eq!(r.scale, 0.8);
        r.target_ms = Some(25.);
        r.follow_display(60.);
        assert_eq!(r.target_ms, Some(25.));
        r.target_ms = None;
        r.follow_display(120.);
        assert_eq!(r.target_ms, None);
    }
    assert_eq!(Resolution::auto_target_fps(f32::NAN), 30.);
}

#[test]
fn fullscreen_preserves_adaptive_budget_and_recovers() {
    let mut r = Quality3D::Desktop.resolution();
    r.scale = 0.8;
    r.resize(0., 1260000.);
    assert_eq!(r.scale, 0.8);
    r.resize(1260000., 3686400.);
    assert_eq!(r.scale, 0.6);
    for _ in 0..375 { r.sample(16.); }
    assert!(r.scale > 0.6);
    r.resize(3686400., 1260000.);
    assert_eq!(r.scale, 1.);
    r.target_ms = None;
    r.resize(1260000., 3686400.);
    assert_eq!(r.scale, 1.);
    let mut m = Quality3D::Mobile.resolution();
    m.resize(2100000., 8000000.);
    assert_eq!(m.scale, 0.65);
}
/// Hot air along a world-space segment: what is behind it bends, what stands in front of it does
/// not. Needs a perspective camera (an orthographic one draws without it) and a scene that fills the
/// picture: a transparent background comes out opaque.
#[derive(Clone, Copy, Debug)]
pub struct HeatHaze {
    /// Where the air leaves its source, in world units. Its effect fades out towards `end`.
    pub start: Vec3,
    pub end: Vec3,
    /// Half the width of the air at `start`, in world units. It is about 2.5 times as wide at `end`.
    pub radius: f32,
    /// 1 moves what is behind by up to about 0.4 % of the picture's height, less where the air is
    /// thin on screen. Start with 1.
    pub strength: f32,
    /// Apparent downstream speed in world units per second; the picture smears along it while
    /// `World3D::shutter` is open. Zero keeps the shimmer sharp.
    pub flow_speed: f32,
}

/// Snapshot of GL programs or Vulkan pipeline variants. Does not include Skia composition or texture uploads.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct ShaderWarmup {
    pub ready: usize,
    pub total: usize,
    pub parallel: bool,
    pub complete: bool,
}
impl World3D {
    /// Call after scene setup and before mounting. Paint drives preparation on active GL context or Vulkan device.
    pub fn warm_up_shaders(&mut self) {
        if !self.warming_shaders(){*self.warmup.get_mut()=Some(Ok(ShaderWarmup::default()));}
    }
    pub fn shader_warmup(&self)->Option<Result<ShaderWarmup,String>>{self.warmup.borrow().clone()}
    pub fn warming_shaders(&self)->bool{matches!(&*self.warmup.borrow(),Some(Ok(s)) if !s.complete)}
    /// Abandon outstanding links on next render. Already prepared programs remain cached.
    pub fn cancel_shader_warmup(&mut self){ self.warmup.take(); }

    /// Prepares, in the background, what the world will need after `change`, so that applying the
    /// same change later draws its first frame without building anything: shader programs,
    /// pipelines and render targets. The game keeps drawing at full rate meanwhile; the live world
    /// is not touched (`change` runs on a copy of its settings, materials, lights and nodes).
    ///
    /// `change` may set switches, materials and their uniforms, lights, effects (fog, reflections,
    /// post processing, shadows) and which nodes are visible. It must not add meshes or textures:
    /// those are not part of the copy. A fade between two states can need both at once: prepare
    /// the fade (the mix) as well as its end.
    ///
    /// Check with `is_state_ready`; states are prepared in the order asked. What is built stays
    /// built when the `PreparedState` is dropped. Vulkan and Metal build on workers; OpenGL and
    /// WebGL2 with parallel shader compile on the driver's threads, without it one program per
    /// frame on the render thread while the current state keeps drawing: that frame takes as long
    /// as the program's compile (100 to 200 ms for a post pass on an Intel driver, the first time
    /// on a PC; the driver keeps it on disk after that), so prepare such states behind a loading
    /// screen.
    pub fn prepare_state(&mut self, change: impl FnOnce(&mut World3D)) -> PreparedState {
        let started = std::time::Instant::now();
        let mut copy = self.state_copy();
        change(&mut copy);
        log!("Add3D World3D: state copy and change in {:.2} ms", started.elapsed().as_secs_f32() * 1000.);
        self.push_prepared(copy)
    }

    /// Queues a changed copy (`state_copy`) for preparation. Entries of dropped states go.
    pub(crate) fn push_prepared(&self, copy: World3D) -> PreparedState {
        let mut list = self.prepared.borrow_mut();
        list.retain(|p| p.owner.strong_count() > 0);
        let id = self.next_state.get() + 1;
        self.next_state.set(id);
        let owner = std::rc::Rc::new(id);
        list.push(Prepared {
            id,
            owner: std::rc::Rc::downgrade(&owner),
            copy: Some(Box::new(copy)),
            asked: std::time::Instant::now(),
            stage: PreparedStage::Listing,
            key: None,
            targets_only: false,
        });
        PreparedState(owner)
    }

    /// Whether everything a state asked for with `prepare_state` needs is built. True as well on
    /// backends that do not prepare, and `PREPARE_LIMIT` after the call (logged), so the app
    /// never waits forever.
    pub fn is_state_ready(&self, state: &PreparedState) -> bool {
        self.prepares_states.get() == Some(false) || self.state_ready(*state.0)
    }

    /// `is_state_ready` by the state's number (the .NET bridge keeps the `PreparedState`).
    pub(crate) fn state_ready(&self, id: u64) -> bool {
        let mut list = self.prepared.borrow_mut();
        let Some(p) = list.iter_mut().find(|p| p.id == id) else { return true };
        p.check_limit();
        matches!(p.stage, PreparedStage::Ready | PreparedStage::Late)
    }

    /// The copy `prepare_state` changes: everything the frame reads to decide programs, pipelines
    /// and targets. Meshes keep their ranges and bounds without vertex data; textures their size
    /// without pixels (neither is uploaded from a copy).
    pub(crate) fn state_copy(&self) -> World3D {
        let mut copy = World3D::new(self.camera.clone());
        copy.disabled_features = self.disabled_features;
        copy.refused = self.refused.clone();
        // A copy is listed the way warm-up lists: every program its frame would ask for, for
        // every visible node, in view or not.
        copy.list_all = true;
        *copy.warmup.get_mut() = Some(Ok(ShaderWarmup::default()));
        copy.visibility_distance = self.visibility_distance;
        copy.sun_direction = self.sun_direction;
        copy.sun_color = self.sun_color;
        copy.sky_light = self.sky_light;
        copy.ground_light = self.ground_light;
        copy.fog = self.fog;
        copy.atmosphere = self.atmosphere.clone();
        copy.volumetric_fog = self.volumetric_fog.clone();
        copy.clear = self.clear;
        copy.shadow = self.shadow;
        copy.msaa = self.msaa;
        copy.msaa_samples = self.msaa_samples;
        copy.shutter = self.shutter;
        copy.motion_roots = self.motion_roots.clone();
        copy.motion_epoch = self.motion_epoch;
        copy.post_processing = self.post_processing.clone();
        copy.color_look = self.color_look;
        copy.heat_haze = self.heat_haze.clone();
        copy.scene_uniforms = self.scene_uniforms.clone();
        copy.ambient_occlusion = self.ambient_occlusion;
        copy.hdr = self.hdr;
        copy.near_shadows = self.near_shadows;
        copy.smaa = self.smaa;
        copy.smaa_auto = self.smaa_auto;
        copy.sharpen = self.sharpen;
        copy.specialized_shaders = self.specialized_shaders;
        copy.shadow_samples = self.shadow_samples;
        copy.mirror_y = self.mirror_y;
        copy.mirror_divisor = self.mirror_divisor;
        copy.time = self.time;
        copy.nodes = self.nodes.clone();
        // The copy's emitters add nothing: its meshes have no vertices.
        copy.skins = self.skins.clone();
        copy.meshes = self.meshes.iter().map(Geometry::shape_copy).collect();
        copy.materials = self.materials.clone();
        copy.textures = self.textures.iter().map(Texture::size_copy).collect();
        copy.cube_version = self.cube_version;
        copy.sky = self.sky.as_ref().map(|s| Box::new(s.look()));
        copy.environment_intensity = self.environment_intensity;
        copy.cube_range = self.cube_range;
        copy.lighting = self.lighting.clone();
        copy.local_environment = self.local_environment.clone();
        copy.screen_reflections = self.screen_reflections.clone();
        copy.reflection_probe = self.reflection_probe.clone();
        copy.planar_reflection = self.planar_reflection.clone();
        #[cfg(target_os = "android")]
        { copy.vulkan_pack = self.vulkan_pack; }
        copy
    }
}

/// A state asked for with `World3D::prepare_state`. Dropping it ends its preparation; what was
/// built stays built.
#[derive(Debug)]
pub struct PreparedState(pub(crate) std::rc::Rc<u64>);

impl PreparedState {
    /// The state's number (unique in its world).
    pub fn id(&self) -> u64 {
        *self.0
    }
}

/// How long `World3D::is_state_ready` waits for a prepared state at most.
pub const PREPARE_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg_attr(not(any(target_os = "android", world_metal)), allow(dead_code))]
pub(crate) struct Prepared {
    pub(crate) id: u64,
    /// The app's `PreparedState`: the entry goes when it is dropped.
    pub(crate) owner: std::rc::Weak<u64>,
    /// The changed copy; `None` while the backend lists it (taken out for that frame).
    pub(crate) copy: Option<Box<World3D>>,
    /// When it was asked for, or listed again: `PREPARE_LIMIT` counts from here.
    pub(crate) asked: std::time::Instant,
    pub(crate) stage: PreparedStage,
    /// What the list was made for (samples, SMAA, device epoch, size): listed again when it changes.
    pub(crate) key: Option<(u32, bool, u32, i32, i32)>,
    /// Listed again for a new size only: its programs are built, only targets are made.
    pub(crate) targets_only: bool,
}

impl World3D {
    pub(crate) fn node_total(&self) -> usize { self.nodes.len() }

    /// Nodes per material: (visible, hidden). For listing logs.
    pub(crate) fn material_visibility(&self) -> BTreeMap<usize, (usize, usize)> {
        let mut per = BTreeMap::<usize, (usize, usize)>::new();
        for n in &self.nodes {
            if let Some((_, m)) = n.geometry {
                let e = per.entry(m.0).or_default();
                if n.visible { e.0 += 1 } else { e.1 += 1 }
            }
        }
        per
    }

    /// Whether a visible node (its parents visible too) draws with a material that passes `test`:
    /// a listed copy decides "is there a receiver" for the whole copy, not one slice.
    pub(crate) fn any_drawn(&self, test: impl Fn(&Material3D) -> bool) -> bool {
        let mut shown = Vec::with_capacity(self.nodes.len());
        let mut found = false;
        for n in &self.nodes {
            let on = n.visible && n.parent.is_none_or(|p| shown.get(p.0).copied().unwrap_or(false));
            shown.push(on);
            if on && self.feature_enabled(n.effect) {
                if let Some((_, m)) = n.geometry {
                    found |= test(&self.materials[m.0]);
                }
            }
        }
        found
    }
}

impl Prepared {
    /// Past `PREPARE_LIMIT` and not ready: logged once, then reported ready.
    pub(crate) fn check_limit(&mut self) {
        if matches!(self.stage, PreparedStage::Listing | PreparedStage::Building) && self.asked.elapsed() >= PREPARE_LIMIT {
            fail!("Add3D World3D: a prepared state was not ready after {} s, it is used as it is", PREPARE_LIMIT.as_secs());
            self.stage = PreparedStage::Late;
        }
    }
}

#[cfg_attr(not(any(target_os = "android", world_metal)), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreparedStage {
    /// Targets being made (one per frame), then the programs listed.
    Listing,
    /// Programs and pipelines building in the background.
    Building,
    Ready,
    /// Past `PREPARE_LIMIT`: reported ready.
    Late,
}

pub struct World3D {
    disabled_features: WorldFeatures3D,
    /// What the GPU driver would not take (`refused.rs`).
    pub(crate) refused: std::rc::Rc<refused::Refused>,
    pub(crate) warmup: RefCell<Option<Result<ShaderWarmup,String>>>,
    pub camera: Camera3D,
    /// Optional view-depth cap in world units for main camera and sea mirror.
    /// Ignored when nonfinite or at/below near. Does not extend camera.far.
    pub visibility_distance: Option<f32>,
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub sky_light: Vec3,
    pub ground_light: Vec3,
    pub fog: Option<(Vec3, f32, f32)>,
    /// Some replaces legacy fog. Fade strength to zero indoors. None restores fog.
    pub atmosphere: Option<Atmosphere>,
    pub volumetric_fog: Option<VolumetricFog3D>,
    pub clear: Vec3,
    pub shadow: Option<ShadowMap3D>,
    pub resolution: Resolution,
    /// MSAA of the main pass. Off by default: `smaa_auto` smooths the edges. `true` smooths them with
    /// MSAA instead, where the device has it.
    pub msaa: bool,
    /// Main pass sample ceiling. 4 by default, 2 requests exact 2x or single sampling.
    /// Values below 2 disable MSAA. The msaa switch always takes priority.
    pub msaa_samples: u32,
    /// Seconds of camera exposure for fully opaque perspective worlds. Zero disables motion blur.
    pub shutter: f32,
    motion_roots: std::collections::BTreeSet<NodeId>,
    pub(crate) motion_epoch: u64,
    pub post_processing: Option<PostProcessing3D>,
    pub(crate) color_look: Option<ColorLook3D>,
    /// Two optional plumes share motion pass in opaque perspective scenes.
    pub heat_haze: [Option<HeatHaze>; 2],
    /// Shared uniforms for custom scene shaders. Material values take precedence.
    pub scene_uniforms: BTreeMap<String, Uniform>,
    /// Soft shade in corners and under objects, on the fill light only. `None`
    /// (default): nothing is drawn or built for it. Set it before the shaders warm up.
    pub ambient_occlusion: Option<AmbientOcclusion3D>,
    /// Keeps light above white until the end of the frame: bloom, lens blur and
    /// exposure then tell a lamp from a white wall. Without them the picture stays the same. Off by
    /// default. Set it before the shaders warm up.
    pub hdr: bool,
    /// One or two sharper shadow maps near the camera: the width of each in world
    /// units, 0 = none (default). They follow the camera inside `shadow`, share its resolution and
    /// blend into it without a line. About a quarter of the next one each: `[12., 50.]` in a
    /// `shadow` of 200. Set them before the shaders warm up.
    pub near_shadows: [f32; 2],
    /// SMAA edge antialiasing on the finished image (OpenGL, WebGL2, Vulkan, Metal). Use it
    /// with `msaa` off: over an MSAA picture it only softens. Off by default: `smaa_auto` turns it on
    /// where it is needed.
    /// Without MSAA it reads the main pass's depth (no extra draw): edges are found where colour
    /// and depth step, so texture detail on one surface (a crowd, small letters) mostly keeps its
    /// pixels. With MSAA it finds edges from colour alone.
    pub smaa: bool,
    /// SMAA only when the main pass really draws with one sample (MSAA off, or not available on
    /// this device), so edges are smoothed once, by MSAA where it runs and by SMAA where it does
    /// not. `smaa = true` turns SMAA on always. On by default; off together with `smaa` and `msaa`: no
    /// edge smoothing.
    pub smaa_auto: bool,
    /// Sharpens the finished picture, 0 (default, no such pass) to 1. For a world drawn below the
    /// screen's resolution, which looks soft once scaled up. Contrast adaptive: soft detail gains
    /// most, an edge that is strong already gains little and gets no halo. One pass over the
    /// picture after post-processing and SMAA; what `blur_pixels` blurs stays blurred. OpenGL,
    /// WebGL2, Vulkan, Metal. Set it before the shaders warm up; changing the amount is free.
    pub sharpen: f32,
    /// Specialised shader programs (Vulkan, Metal, OpenGL): during play, programs of
    /// the standard material shader with each material's switches (textures, shading, shadow,
    /// clearcoat, lights, wetness) built in as constants, made one at a time on a worker thread
    /// and used only once ready, for the exact state they were made for. Start and warm-up use
    /// the general programs. OpenGL without parallel shader compile, such as some phone browsers,
    /// makes them in `warm_up_shaders` instead (longer loading) and never while drawing: a state
    /// not warmed up draws with the general ones there. Off by default.
    pub specialized_shaders: bool,
    /// Taps of the soft shadow filter per pixel: 1 (hard edge), 4, 9 or 16 (softest); other
    /// numbers take the nearest. `None` (the default) follows the app-wide `set_shadow_samples`.
    pub shadow_samples: Option<u8>,
    /// Optional horizontal mirror (world Y). Sampler planarMap uses texture unit 8.
    pub mirror_y: Option<f32>,
    /// The mirror's size is the picture's divided by this: 1 is the sharpest, 10 a soft blur for
    /// choppy water. 3 by default.
    pub mirror_divisor: u8,
    pub time: f32,
    pub stats: Cell<Stats>,
    nodes: Vec<Node>,
    pub(crate) skins: Vec<skin::Skin>,
    pub(crate) palette: RefCell<skin::Palette>,
    animators: Vec<Animator3D>,
    /// Particles that stay in the world (`ParticleSystem3D::world_space`).
    emitters: Vec<particles::Emitter>,
    pub(crate) meshes: Vec<Geometry>,
    pub(crate) materials: Vec<Material3D>,
    pub(crate) textures: Vec<Texture>,
    pub(crate) cube: Option<(i32, [Vec<u8>; 6])>,
    pub(crate) cube_version: u64,
    pub(crate) sky: Option<Box<sky::Skies>>,
    /// Multiplier for reflected environment radiance, independent of sky background.
    pub environment_intensity: f32,
    cube_range: f32,
    lighting: lights::Lighting,
    local_environment: Option<LocalEnvironment>,
    pub screen_reflections: Option<ScreenReflections>,
    pub(crate) reflection_probe: Option<ReflectionProbe>,
    planar_reflection: Option<PlanarReflection>,
    pub(crate) capture: RefCell<Option<std::path::PathBuf>>,
    #[cfg(target_os="android")]
    pub(crate) lifetime: std::rc::Rc<()>,
    #[cfg(target_os = "android")]
    pub(crate) vulkan_pack: &'static [u8],
    pub(crate) renderer: RefCell<Option<gpu::Renderer>>,
    /// States asked for with `prepare_state`, in the order asked.
    pub(crate) prepared: RefCell<Vec<Prepared>>,
    /// Whether the backend that draws this world prepares states (`None` before its first frame).
    pub(crate) prepares_states: Cell<Option<bool>>,
    /// The last `PreparedState` number given.
    next_state: Cell<u64>,
    /// A `prepare_state` copy: culling by view and distance is off, so every visible node is listed.
    pub(crate) list_all: bool,
    /// While a prepared copy is listed: the nodes of this frame's slice.
    pub(crate) list_range: Option<std::ops::Range<usize>>,
}
impl World3D {
    /// Whether SMAA runs over a main pass drawn with `samples` (the backend's real count).
    pub(crate) fn smaa_on(&self, samples: u32) -> bool {
        self.feature_enabled(WorldFeatures3D::SMAA) && (self.smaa || (self.smaa_auto && samples <= 1))
    }

    pub(crate) fn requested_samples(&self) -> u32 {
        // Measuring switch `msaa1` (DRAWNUI_3D_DEBUG / debug.drawnui.3d): no multisampling.
        if !self.msaa || crate::render::debug_flag("msaa1") { 1 }
        else if self.msaa_samples < 2 { 1 }
        else if self.msaa_samples < 4 { 2 } else { 4 }
    }

    /// Supply precompiled Vulkan stages before first draw. Missing stages use Naga.
    ///
    /// # Safety
    /// Only embed trusted build output. Each SPIR-V module must be validated for
    /// this device and compiled from its paired stage source with identical bindings.
    #[cfg(target_os = "android")]
    pub unsafe fn set_vulkan_shader_pack(&mut self, pack: &'static [u8]) {
        self.vulkan_pack = pack;
        self.lifetime = std::rc::Rc::new(());
    }

    /// Reset sampling history and apply rendering defaults when switching modes.
    /// Configure custom scale bounds after calling this method.
    pub fn set_quality(&mut self, quality: Quality3D) {
        let timing = self.resolution.timing;
        self.resolution = quality.resolution();
        self.resolution.timing = timing;
        self.msaa &= quality != Quality3D::Mobile;
        if let Some(shadow) = &mut self.shadow {
            shadow.resolution = quality.shadow_size();
        }
    }

    /// Effective camera used for projection, depth reconstruction and culling.
    pub fn render_camera(&self) -> Camera3D {
        let mut c = self.camera;
        if let Some(d) = self.visibility_distance.filter(|d| d.is_finite() && *d > c.near) {
            c.far = c.far.min(d);
        }
        c
    }

    pub fn new(camera: Camera3D) -> Self {
        let quality = Quality3D::default();
        Self {
            camera,
            disabled_features: WorldFeatures3D::NONE,
            refused: Default::default(),
            visibility_distance: None,
            sun_direction: Vec3::new(0.6, 0.8, 0.4).normalize(),
            sun_color: Vec3::splat(1.),
            sky_light: Vec3::splat(0.52),
            ground_light: Vec3::splat(0.22),
            fog: None,
            atmosphere: None,
            volumetric_fog: None,
            clear: Vec3::new(0.5, 0.8, 1.),
            shadow: None,
            resolution: quality.resolution(),
            msaa: false,
            msaa_samples: 4,
            shutter: 0.,
            motion_roots: Default::default(),
            motion_epoch: 0,
            post_processing: None,
            color_look: None,
            heat_haze: [None; 2],
            scene_uniforms: BTreeMap::new(),
            ambient_occlusion: None,
            hdr: false,
            near_shadows: [0.; 2],
            smaa: false,
            smaa_auto: true,
            sharpen: 0.,
            specialized_shaders: false,
            shadow_samples: None,
            mirror_y: None,
            mirror_divisor: 3,
            time: 0.,
            stats: Cell::default(),
            nodes: vec![],
            skins: vec![],
            palette: RefCell::default(),
            animators: vec![],
            emitters: vec![],
            meshes: vec![],
            materials: vec![],
            textures: vec![],
            cube: None,
            sky: None,
            cube_version: 0,
            environment_intensity: 1.,
            cube_range: 1.,
            lighting: lights::Lighting::default(),
            local_environment: None,
            screen_reflections: None,
            reflection_probe: None,
            planar_reflection: None,
            capture: RefCell::default(),
            #[cfg(target_os="android")]
            lifetime: std::rc::Rc::new(()),
            #[cfg(target_os = "android")]
            vulkan_pack: &[],
            renderer: RefCell::default(),
            prepared: RefCell::new(Vec::new()),
            prepares_states: Cell::new(None),
            next_state: Cell::new(0),
            list_all: false,
            list_range: None,
            warmup: RefCell::default(),
        }
    }
    pub fn mesh(&mut self, m: Mesh3D) -> MeshId {
        self.geometry_mesh(m.into_world())
    }
    fn geometry_mesh(&mut self, g: Geometry) -> MeshId {
        let id = MeshId(self.meshes.len());
        self.meshes.push(g);
        id
    }
    pub fn geometry(&mut self, id: MeshId) -> &mut Geometry {
        &mut self.meshes[id.0]
    }
    pub fn texture(&mut self, t: Texture) -> TextureId {
        let id = TextureId(self.textures.len());
        self.textures.push(t);
        id
    }
    pub fn texture_mut(&mut self, id: TextureId) -> &mut Texture {
        &mut self.textures[id.0]
    }
    /// Six RGBA8 faces, +X -X +Y -Y +Z -Z.
    pub fn environment(&mut self, side: i32, faces: [Vec<u8>; 6]) {
        assert!(
            side > 0
                && faces
                    .iter()
                    .all(|p| p.len() == side as usize * side as usize * 4)
        );
        self.cube_range = 1.;
        self.cube = Some((side, faces));
        self.cube_version += 1;
    }
    /// Linear radiance. Normalize by shared peak before filtering to retain values above one on WebGL2.
    pub fn environment_hdr(&mut self, side: i32, faces: [Vec<[f32; 3]>; 6]) {
        let peak = faces
            .iter()
            .flatten()
            .flatten()
            .copied()
            .fold(1f32, f32::max);
        let bytes = faces.map(|face| {
            face.into_iter()
                .flat_map(|rgb| {
                    let [r, g, b] = rgb.map(|c| (c.clamp(0., peak) * 255. / peak).round() as u8);
                    [r, g, b, 255]
                })
                .collect()
        });
        self.environment(side, bytes);
        self.cube_range = peak;
    }
    /// Light the world from one HDR sky picture: reflections, blurred by roughness, and daylight
    /// fill in place of `sky_light` and `ground_light`. The change starts when the picture is read
    /// and takes `fade_seconds`; a sky set during a fade goes on from the light of that moment. `None` goes back to the
    /// world without a sky. Set the first one before `warm_up_shaders`. The picture does not move
    /// `sun_direction`: choose one that fits.
    pub fn set_sky(&mut self, sky: Option<Sky3D>, fade_seconds: f32) {
        self.sky.get_or_insert_default().set(sky, fade_seconds);
    }

    /// A sky is being read, made or faded in.
    pub fn sky_busy(&self) -> bool {
        self.sky.as_ref().is_some_and(|s| s.busy())
    }

    /// Once per drawn frame.
    pub(crate) fn advance_sky(&mut self) {
        if let Some(s) = &mut self.sky {
            s.advance(crate::env::now_ms());
        }
    }

    pub(crate) fn sky_uniforms(&self) -> Option<[Mat4; 2]> {
        let base = if self.cube.is_some() { self.cube_range } else { 0. };
        self.sky.as_ref().map(|s| s.uniforms(self.sky_light, self.ground_light, base, self.environment_intensity.max(0.)))
    }

    /// The skies of the two cube slots, `None` in one for the cube of `environment_hdr`.
    pub(crate) fn sky_slots(&self) -> Option<[Option<&sky::SkyCube>; 2]> {
        self.sky.as_ref().map(|s| s.slots())
    }

    pub fn material(&mut self, m: Material3D) -> MaterialId {
        let id = MaterialId(self.materials.len());
        self.materials.push(m);
        id
    }
    pub fn material_mut(&mut self, id: MaterialId) -> &mut Material3D {
        &mut self.materials[id.0]
    }
    pub fn group(&mut self, parent: Option<NodeId>, local: Mat4) -> NodeId {
        let id = NodeId(self.nodes.len());
        assert!(parent.is_none_or(|p| p.0 < id.0));
        self.nodes.push(Node {
            parent,
            local,
            effect: WorldFeatures3D::NONE,
            geometry: None,
            distant: None,
            planar: None,
            tint: Vec4::ONE,
            data: Vec4::ZERO,
            casts_shadow: true,
            visible: true,
            cull: true,
            max_distance: f32::INFINITY,
            fade_start: f32::INFINITY,
            skin: None,
            mark: false,
        });
        id
    }
    pub fn add(
        &mut self,
        parent: Option<NodeId>,
        mesh: MeshId,
        material: MaterialId,
        local: Mat4,
    ) -> NodeId {
        let id = self.group(parent, local);
        self.nodes[id.0].geometry = Some((mesh, material));
        id
    }
    /// Attach to an earlier node or detach with None, retaining local transform.
    /// Invalid edges leave hierarchy unchanged. Forward traversal requires parent first.
    pub fn set_parent(&mut self, child: NodeId, parent: Option<NodeId>) -> bool {
        if child.0 >= self.nodes.len() || parent.is_some_and(|p| p.0 >= child.0) {
            return false;
        }
        if self.nodes[child.0].parent != parent {
            self.nodes[child.0].parent = parent;
            self.reset_motion_history();
        }
        true
    }
    /// Where a node is in the world: its `local` under every parent's.
    pub fn world_transform(&self, id: NodeId) -> Mat4 {
        let node = &self.nodes[id.0];
        node.parent.map_or(node.local, |p| self.world_transform(p) * node.local)
    }
    /// Take a node out of its parent and leave it where it is in the world, its children with it:
    /// a bumper that comes off a car. Move it from there through `node(id).local`.
    pub fn detach(&mut self, id: NodeId) {
        self.nodes[id.0].local = self.world_transform(id);
        self.set_parent(id, None);
    }
    pub fn node(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0]
    }
    /// Release scene assets, instances and GPU caches. Discard all previously issued IDs.
    pub fn clear(&mut self) {
        self.renderer.take();
        self.warmup.take();
        #[cfg(target_os="android")]
        { self.lifetime=std::rc::Rc::new(()); }
        self.reflection_probe = None;
        self.planar_reflection = None;
        self.local_environment = None;
        self.lighting = lights::Lighting::default();
        self.nodes.clear();
        self.skins.clear();
        self.palette.get_mut().clear();
        self.animators.clear();
        self.meshes.clear();
        self.textures.clear();
        self.materials.clear();
        self.cube = None;
        self.sky = None;
        self.stats.set(Stats::default());
    }
    /// Schedule one diagnostic JPEG readback on next draw.
    pub fn capture_jpeg(&self, path: impl Into<std::path::PathBuf>) {
        self.capture.replace(Some(path.into()));
    }
}

pub(crate) fn planes(m: Mat4) -> [Vec4; 6] {
    let w = m.row(3);
    [
        w + m.row(0),
        w - m.row(0),
        w + m.row(1),
        w - m.row(1),
        w + m.row(2),
        w - m.row(2),
    ]
    .map(|p| p / p.truncate().length())
}
pub(crate) fn inside(p: &[Vec4; 6], center: Vec3, r: f32) -> bool {
    p.iter().all(|v| v.dot(center.extend(1.)) >= -r)
}

pub struct SkiaWorld3D {
    pub world: World3D,
    offscreen: bool,
    viewport_area: f32,
    viewport_density: f32,
    id: ControlId,
    last: Option<f64>,
    animate: Option<Box<dyn FnMut(&mut World3D, f32) -> bool>>,
    /// Set once it follows the app-wide settings (`set_shadow_samples` redraws it).
    waker: Option<drawnui::Waker>,
}
impl SkiaWorld3D {
    pub fn fixed(world: World3D) -> Build<Self> {
        Self::build(world, None)
    }
    pub fn animated(
        world: World3D,
        mut step: impl FnMut(&mut World3D, f32) + 'static,
    ) -> Build<Self> {
        Self::build(
            world,
            Some(Box::new(move |w, dt| {
                step(w, dt);
                false
            })),
        )
    }
    /// Return true on ticks that need to refresh observed HUD state.
    pub fn animated_observed(
        world: World3D,
        step: impl FnMut(&mut World3D, f32) -> bool + 'static,
    ) -> Build<Self> {
        Self::build(world, Some(Box::new(step)))
    }
    fn build(
        world: World3D,
        animate: Option<Box<dyn FnMut(&mut World3D, f32) -> bool>>,
    ) -> Build<Self> {
        let mut b = Build::new(Self {
            world,
            offscreen: false,
            viewport_area: 0.,
            viewport_density: 1.,
            id: ControlId::from_bits(0),
            last: None,
            animate,
            waker: None,
        });
        b.control_mut().id = b.id();
        b
    }
}
fn tick(id: ControlId, time: f64, state: &mut dyn std::any::Any, cx: &mut Cx) -> FrameTick {
    let mut touched = false;
    let mut active=false;
    let hidden = cx.visible_rect(id).is_empty();
    cx.with_control::<SkiaWorld3D, _>(id, state, |me, _, _| {
        let s = me.control_mut();
        active=s.animate.is_some() || s.world.warming_shaders() || s.world.sky_busy();
        if hidden {
            s.last = None;
            s.world.resolution.reset();
            s.offscreen = true;
            return;
        }
        s.world.advance_sky();
        if s.world.warming_shaders() {
            if let Some(step)=s.animate.as_mut(){touched=step(&mut s.world,0.);}
            s.last=None;
            me.mark(Dirty::DRAW);
            return;
        }
        if s.animate.is_none() {
            if active {
                me.mark(Dirty::DRAW);
            }
            return;
        }
        let ms = s
            .last
            .replace(time)
            .map_or(0., |t| (time - t).max(0.) as f32);
        s.world.resolution.follow_display(drawnui::display_refresh_rate());
        s.world.resolution.sample(ms);
        let dt = ms.min(80.) * 0.001;
        s.world.time += dt;
        if let Some(step) = s.animate.as_mut() {
            touched = step(&mut s.world, dt);
        }
        s.world.advance_particles();
        s.world.resolution.fit_density(s.viewport_area, s.viewport_density);
        me.mark(Dirty::DRAW);
    });
    FrameTick {
        keep: !hidden && active,
        state_touched: touched,
    }
}
impl Drop for SkiaWorld3D {
    fn drop(&mut self) {
        if self.waker.is_some() {
            crate::unfollow_antialias(self.id);
        }
    }
}
impl Control for SkiaWorld3D {
    fn on_props_changed(&mut self, cx: &mut Cx) {
        if self.waker.is_none() {
            let waker = cx.waker();
            crate::follow_antialias(self.id, &waker);
            self.waker = Some(waker);
        }
        if self.animate.is_some() || self.world.warming_shaders() || self.world.sky_busy() {
            cx.start_frame_loop(self.id, tick);
        }
    }
    fn arrange(&mut self, cx: &mut drawnui::LayoutCx) {
        cx.track_viewport();
        let rect = cx.base().rect;
        let area = rect.width() * rect.height();
        if area > 0. {
            if self.animate.is_some() {
                if self.world.resolution.density.is_none() {
                    self.world.resolution.resize(self.viewport_area, area);
                }
            }
            self.viewport_area = area;
            self.viewport_density = cx.base().scale;
            self.world.resolution.fit_density(area, self.viewport_density);
        }
        if self.offscreen && !cx.visible_rect().is_empty() {
            self.offscreen = false;
            cx.cx().start_frame_loop(self.id, tick);
        }
    }
    fn paint(&self, cx: &mut PaintCx) {
        use drawnui::skia::{FilterMode, MipmapMode, Paint, SamplingOptions};
        let (c, r) = (cx.canvas, cx.rect);
        let Some(gpu) = cx.gpu() else { return };
        if r.width() < 1. || r.height() < 1. {
            return;
        }
        if let Some(image) = self.world.render(gpu, r.width(), r.height()) {
            c.draw_image_rect_with_sampling_options(
                &image,
                None,
                r,
                SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
                &Paint::default(),
            );
        }
    }
}
impl World3D {
    /// GL/WebGL2 and Android Vulkan: inherit rigid velocity from this root for opaque, standard-vertex descendants.
    /// Closest marked ancestor wins. Removing a root restores ancestor inheritance.
    pub fn set_object_motion(&mut self,root:NodeId,enabled:bool){
        let changed=if enabled {self.motion_roots.insert(root)} else {self.motion_roots.remove(&root)};
        if changed {self.reset_motion_history();}
    }
    /// Invalidate camera and object history on scene jumps, camera changes and teleports.
    pub fn reset_motion_history(&mut self){self.motion_epoch=self.motion_epoch.wrapping_add(1);}
}

pub use gpu::picking::WorldHit3D;

mod import;
pub(crate) mod skin;
pub use skin::{Animator3D, AnimatorId, Clip3D};
pub use import::{GlbFile3D, GlbReading3D, ImportedModel3D, ImportedPart3D};

#[cfg(test)]
mod interaction_tests;
#[cfg(all(test, any(windows, target_os = "android", world_metal)))]
pub(crate) mod effect_scenes;
#[cfg(test)]
mod skin_tests;
