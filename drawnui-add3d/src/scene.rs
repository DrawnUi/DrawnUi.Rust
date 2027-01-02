//! A glTF scene on the CPU: read from a `.glb`, posed by its animations, hit by rays. One read
//! per file, shared by every control that shows it.
// Some of it is read by the GPU side only, which is the browser's for now.
#![cfg_attr(not(target_os = "emscripten"), allow(dead_code))]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use glam::{Mat4, Quat, Vec3};
#[cfg(any(not(feature = "net-world"), test))]
use drawnui::skia::Data;
use drawnui::{ControlId, Dirty};

/// An animation playing: its index and seconds into it.
#[derive(Clone, Copy)]
pub(super) struct Track {
    pub(super) animation: usize,
    pub(super) time: f32,
    pub(super) looped: bool,
}

/// A material changed from code (`set_material_color`, `set_material_visible`, `set_material_image`).
#[derive(Clone, Default)]
pub(super) struct MaterialOverride {
    pub(super) color: Option<[f32; 4]>,
    pub(super) hidden: bool,
    pub(super) image: Option<Texture3D>,
    pub(super) roughness: Option<f32>,
    /// `set_material_clearcoat`: the lacquer's strength and roughness.
    pub(super) clearcoat: Option<[f32; 2]>,
    /// `set_material_anisotropy`: strength and the direction's turn in radians.
    pub(super) anisotropy: Option<[f32; 2]>,
    /// `set_material_transmission`: amount, index of refraction, thickness.
    pub(super) transmission: Option<[f32; 3]>,
    /// SkSL slots of this material, over the control's (`set_material_glow_shader`, ...).
    pub(super) shaders: super::shaders::Slots,
    /// Only these slots, never the control's (snow and rain keep their own look).
    pub(super) own_slots: bool,
}

impl MaterialOverride {
    /// The slots this material draws with: its own over the control's, or its own alone.
    pub(super) fn slots_over(&self, control: &super::shaders::Slots) -> super::shaders::Slots {
        if self.own_slots { super::shaders::Slots(self.shaders.0.clone(), control.1, control.2, control.3, control.4) } else { control.with(&self.shaders) }
    }
}

/// The materials of an object as the app wants them, and as they were in the last picture while the
/// new ones are on their way (`before`). Changing one keeps the look that is on screen.
pub(super) struct Looks {
    now: Vec<MaterialOverride>,
    before: Vec<MaterialOverride>,
    /// `now` is in the last picture, or `before` is (both false: neither was ever drawn).
    drawn: std::cell::Cell<bool>,
    changed: std::cell::Cell<bool>,
}

impl Looks {
    pub(super) fn new(count: usize) -> Self {
        Self { now: vec![MaterialOverride::default(); count], before: Vec::new(), drawn: false.into(), changed: false.into() }
    }

    /// The look of the last picture, when it is another than the one wanted now.
    pub(super) fn before(&self) -> Option<&[MaterialOverride]> {
        self.changed.get().then_some(&self.before)
    }

    /// A picture shows the wanted look.
    pub(super) fn drawn(&self) {
        self.drawn.set(true);
        self.changed.set(false);
    }
}

impl std::ops::Deref for Looks {
    type Target = Vec<MaterialOverride>;
    fn deref(&self) -> &Self::Target {
        &self.now
    }
}

impl std::ops::DerefMut for Looks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if self.drawn.replace(false) {
            self.before.clone_from(&self.now);
            self.changed.set(true);
        }
        &mut self.now
    }
}

/// An image to put on a material (`set_material_image`): a PNG or JPEG file, or any Skia
/// image (a photo, a pattern drawn in code). Cheap to clone: the GPU keeps one copy of it however
/// many materials and controls show it. It wraps by the surface's texture coordinates (glTF's, or
/// those of the shapes made in code) and is multiplied by the material's color.
#[derive(Clone)]
pub struct Texture3D(pub(super) Rc<(Vec<u8>, u32, u32)>, pub(super) u8);

impl Texture3D {
    /// From encoded bytes (PNG, JPEG); `None` when they are not an image.
    pub fn decode(encoded: &[u8]) -> Option<Texture3D> {
        decode_image(encoded).map(|i| {
            let low = min_alpha(&i.0);
            Texture3D(Rc::new(i), low)
        })
    }

    /// From a Skia image in memory (decoded, or drawn on a raster surface); `None` for an image that
    /// lives on the GPU only.
    pub fn from_image(image: &drawnui::skia::Image) -> Option<Texture3D> {
        pixels(image).map(|i| {
            let low = min_alpha(&i.0);
            Texture3D(Rc::new(i), low)
        })
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.0.1, self.0.2)
    }
}

thread_local! {
    /// Files read, by their bytes' address and length: every control showing the same bytes
    /// (an `include_bytes!` constant) shares one scene, and the GPU keeps one copy of it.
    static SCENES: RefCell<HashMap<(usize, usize), Weak<Scene>>> = RefCell::new(HashMap::new());
}

/// A url being read, shared with the thread reading it: the controls waiting (it wakes them) and
/// the scene once read.
#[derive(Default)]
struct Reading {
    waiting: Vec<ControlId>,
    read: Option<Result<Scene, String>>,
}

type Waiting = std::sync::Arc<std::sync::Mutex<Reading>>;

/// Where a url's scene stands.
enum UrlEntry {
    /// Fetched or being read; its controls are woken (`Dirty::DRAW_APPLY`) once it is read.
    Loading(Waiting),
    /// Read, kept here until each waiting control took it (`take_url`).
    Ready(Result<Rc<Scene>, String>, Vec<ControlId>),
    /// Held by controls: shared while any holds it.
    Loaded(Weak<Scene>),
}

thread_local! {
    /// Scenes from urls: one fetch and one copy per url while any control holds it.
    static URLS: RefCell<HashMap<String, UrlEntry>> = RefCell::new(HashMap::new());
}

/// Asks for the scene of `url` for control `me`: at once when a control holds it already
/// (`Some`), else `me` is woken with `Dirty::DRAW_APPLY` once it is read and takes it with
/// `take_url` (call it on every props change while waiting). Every control asking for a url while
/// it loads waits for the same fetch, and they share the one copy read from it. The file is read
/// on a thread of its own, never on the UI thread (a city's textures take most of a second on a
/// phone); in the browser the pictures are decoded beside the page (`page`). A failure is not remembered: the next request fetches again.
pub(super) fn load_url(cx: &mut drawnui::Cx<'_>, url: &str, me: ControlId) -> Option<Result<Rc<Scene>, String>> {
    let fetch = URLS.with_borrow_mut(|urls| {
        match urls.get_mut(url) {
            Some(UrlEntry::Loaded(scene)) => {
                if let Some(scene) = scene.upgrade() {
                    return Err(scene);
                }
            }
            Some(UrlEntry::Loading(waiting)) => {
                waiting.lock().unwrap_or_else(|e| e.into_inner()).waiting.push(me);
                return Ok(None);
            }
            Some(UrlEntry::Ready(_, waiting)) => {
                waiting.push(me);
                return Ok(None);
            }
            None => {}
        }
        urls.retain(|_, entry| !matches!(entry, UrlEntry::Loaded(scene) if scene.strong_count() == 0));
        let waiting: Waiting = std::sync::Arc::new(std::sync::Mutex::new(Reading { waiting: vec![me], read: None }));
        urls.insert(url.to_owned(), UrlEntry::Loading(waiting.clone()));
        Ok(Some(waiting))
    });
    let waiting = match fetch {
        Err(scene) => return Some(Ok(scene)),
        Ok(None) => return None,
        Ok(Some(waiting)) => waiting,
    };
    let key = url.to_owned();
    cx.fetch_bytes(url, move |cx, bytes| {
        let key = key;
        let waker = cx.waker();
        let started = std::time::Instant::now();
        let size = bytes.len();
        let finish = move |read: Result<Scene, String>| {
            let read = read.map(|scene| Scene { name: key.clone(), ..scene });
            // A model that does not come leaves its view empty and quiet: said once per fetch.
            if let Err(why) = &read {
                fail!("SkiaModel3D: {key} could not be read: {why}");
            }
            if super::render::debug_flag("firstlog") {
                measure!("SkiaModel3D: {key} ({} KB) read in {:.0} ms", size / 1024, started.elapsed().as_secs_f32() * 1000.0);
            }
            // Handed over and the controls woken under one lock: one that joins later finds it
            // already there (`take_url` right after `load_url`).
            let mut reading = waiting.lock().unwrap_or_else(|e| e.into_inner());
            reading.read = Some(read);
            for id in &reading.waiting {
                waker.invalidate(*id, Dirty::DRAW_APPLY);
            }
        };
        if bytes.is_empty() {
            return finish(Err("the url could not be loaded".to_owned()));
        }
        // The browser has no threads here: its own decoder reads the pictures beside the page.
        #[cfg(target_os = "emscripten")]
        page::read(&bytes, finish);
        #[cfg(not(target_os = "emscripten"))]
        std::thread::spawn(move || finish(Scene::load(&bytes)));
    });
    None
}

/// Reading a model in the browser while the page goes on: a web worker decodes the pictures
/// (`src/web.c`), and the scene is made once the last one is there.
#[cfg(target_os = "emscripten")]
mod page {
    use super::{DecodedImage, OpenGltf, Scene};
    use std::{cell::RefCell, collections::HashMap};

    struct Job {
        file: OpenGltf,
        /// `None` = not there yet.
        pictures: Vec<Option<DecodedImage>>,
        left: usize,
        finish: Box<dyn FnOnce(Result<Scene, String>)>,
    }

    thread_local! {
        static JOBS: RefCell<(i32, HashMap<i32, Job>)> = RefCell::default();
    }

    unsafe extern "C" {
        /// Asks for picture `image` of `job`; 0 when the page cannot answer.
        fn dui_add3d_decode(job: i32, image: i32, file: *const u8, length: i32) -> i32;
    }

    pub(super) fn read(bytes: &[u8], finish: impl FnOnce(Result<Scene, String>) + 'static) {
        let file = match OpenGltf::open(bytes, None, &mut |_| None, true) {
            Ok(file) => file,
            Err(why) => return finish(Err(why)),
        };
        // The answers come later, never from inside the call.
        let pictures: Vec<_> = file.encoded.iter().enumerate().map(|(i, (kind, _))| (*kind == crate::basis::ImageKind::Unused).then(|| file.decode(i))).collect();
        let left = pictures.iter().filter(|p| p.is_none()).count();
        if left == 0 {
            return finish(file.scene(pictures.into_iter().flatten().collect()));
        }
        let job = JOBS.with_borrow_mut(|(last, _)| {
            *last += 1;
            *last
        });
        for (i, (_, encoded)) in file.encoded.iter().enumerate().filter(|(i, _)| pictures[*i].is_none()) {
            // SAFETY: the page copies the bytes before it returns.
            if unsafe { dui_add3d_decode(job, i as i32, encoded.as_ptr(), encoded.len() as i32) } == 0 {
                return finish(Scene::load(bytes));
            }
        }
        JOBS.with_borrow_mut(|(_, jobs)| jobs.insert(job, Job { file, pictures, left, finish: Box::new(finish) }));
    }

    /// Room for a picture the page decoded, `width` x `height` RGBA; null for a job that is gone.
    #[unsafe(no_mangle)]
    extern "C" fn dui_add3d_picture(job: i32, image: i32, width: i32, height: i32) -> *mut u8 {
        JOBS.with_borrow_mut(|(_, jobs)| {
            let Some(slot) = jobs.get_mut(&job).and_then(|j| j.pictures.get_mut(image as usize)) else { return std::ptr::null_mut() };
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            let at = pixels.as_mut_ptr();
            *slot = Some(Some(((pixels, width as u32, height as u32), None)));
            at
        })
    }

    /// Picture `image` is filled in, or the page has none: then it is decoded here, one per call.
    #[unsafe(no_mangle)]
    extern "C" fn dui_add3d_picture_done(job: i32, image: i32) {
        let done = JOBS.with_borrow_mut(|(_, jobs)| {
            let j = jobs.get_mut(&job)?;
            let slot = j.pictures.get_mut(image as usize)?;
            if slot.is_none() {
                *slot = Some(j.file.decode(image as usize));
            }
            j.left -= 1;
            if j.left == 0 { jobs.remove(&job) } else { None }
        });
        if let Some(j) = done {
            (j.finish)(j.file.scene(j.pictures.into_iter().flatten().collect()));
        }
    }
}

/// The scene of `url` once read, for a control waiting for it (`load_url`): `Some` once, then it
/// is shared as any loaded scene.
pub(super) fn take_url(url: &str, me: ControlId) -> Option<Result<Rc<Scene>, String>> {
    URLS.with_borrow_mut(|urls| {
        if let Some(UrlEntry::Loading(reading)) = urls.get(url) {
            let mut reading = reading.lock().unwrap_or_else(|e| e.into_inner());
            let read = reading.read.take()?;
            let waiting = std::mem::take(&mut reading.waiting);
            drop(reading);
            urls.insert(url.to_owned(), UrlEntry::Ready(read.map(Rc::new), waiting));
        }
        let Some(UrlEntry::Ready(read, waiting)) = urls.get_mut(url) else { return None };
        let at = waiting.iter().position(|id| *id == me)?;
        waiting.swap_remove(at);
        let read = read.clone();
        // ponytail: a waiting control removed before it took the scene keeps it here until the url
        // is asked for again; a removal hook would let it go at once.
        if waiting.is_empty() {
            match &read {
                Ok(scene) => urls.insert(url.to_owned(), UrlEntry::Loaded(Rc::downgrade(scene))),
                Err(_) => urls.remove(url),
            };
        }
        Some(read)
    })
}

/// The scene of these bytes, read once while any control holds it.
pub(super) fn shared(bytes: &[u8]) -> Result<Rc<Scene>, String> {
    let key = (bytes.as_ptr() as usize, bytes.len());
    if let Some(scene) = SCENES.with_borrow(|s| s.get(&key).and_then(Weak::upgrade)) {
        return Ok(scene);
    }
    let scene = Rc::new(Scene::load(bytes)?);
    SCENES.with_borrow_mut(|s| {
        s.retain(|_, w| w.strong_count() > 0);
        s.insert(key, Rc::downgrade(&scene));
    });
    Ok(scene)
}


pub(super) struct Node {
    pub(super) name: String,
    pub(super) parent: Option<usize>,
    pub(super) translation: Vec3,
    pub(super) rotation: Quat,
    pub(super) scale: Vec3,
    pub(super) mesh: Option<usize>,
    pub(super) skin: Option<usize>,
}

#[derive(Clone)]
pub(super) struct Primitive {
    pub(super) positions: Vec<[f32; 3]>,
    pub(super) normals: Vec<[f32; 3]>,
    /// The directions an outline pushes each vertex along; empty = the normals averaged per position.
    pub(super) outline_normals: Vec<[f32; 3]>,
    pub(super) uvs: Vec<[f32; 2]>,
    /// Additional UVs only when maps disagree. XY/ZW pair normal + MR, emissive + AO.
    pub(super) map_uvs: [Vec<[f32; 4]>; 2],
    /// glTF TEXCOORD_1 as the file gives it, read for a world only; empty = none.
    pub(super) uv2: Vec<[f32; 2]>,
    /// glTF TANGENT (xyz, w = the bitangent's sign); empty = none, the normal map takes its frame
    /// from the texture coordinates on screen.
    pub(super) tangents: Vec<[f32; 4]>,
    pub(super) joints: Vec<[f32; 4]>,
    pub(super) weights: Vec<[f32; 4]>,
    /// glTF COLOR_0 as linear RGBA (RGB files get alpha 1); empty = white.
    pub(super) colors: Vec<[f32; 4]>,
    pub(super) indices: Vec<u32>,
    pub(super) material: Option<usize>,
}

pub(super) struct Material {
    pub(super) name: String,
    pub(super) color: [f32; 4],
    /// glTF roughness: 1 = matte (no shine), toward 0 = a tighter, brighter highlight.
    pub(super) roughness: f32,
    pub(super) texture: Option<usize>,
    pub(super) double_sided: bool,
    pub(super) blend: bool,
    /// glTF MASK: the alpha under which the surface is cut away.
    pub(super) mask: Option<f32>,
    /// The lowest alpha of its base texture (255 without one): whether a texel can cut it away.
    pub(super) texture_alpha: u8,
    pub(super) maps: Maps,
}

/// The lowest alpha of RGBA pixels (255 for none).
pub(super) fn min_alpha(rgba: &[u8]) -> u8 {
    rgba.iter().skip(3).step_by(4).copied().min().unwrap_or(255)
}

/// A glTF material's maps besides its base color: images by index in `Scene::images`, all read
/// at the first texture coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Maps {
    /// Tangent-space normal map and its scale.
    pub(super) normal: Option<(usize, f32)>,
    /// Metallic (blue) and roughness (green), times `metallic` and the material's roughness.
    pub(super) metal_rough: Option<usize>,
    pub(super) metallic: f32,
    /// Light the surface gives off, linear, times `emissive_map` (sRGB) when there is one.
    pub(super) emissive: [f32; 3],
    pub(super) emissive_map: Option<usize>,
    /// Ambient occlusion (red) and how much of it shows.
    pub(super) occlusion: Option<(usize, f32)>,
    /// glTF KHR_materials_unlit: the base color as it is (light already in it, as a photoscan's),
    /// no light, shadow or glow; tone and fog still apply. Drawn as map bit 16.
    pub(super) unlit: bool,
    /// glTF KHR_materials_clearcoat: a clear lacquer over the surface, its strength (0 = none) and
    /// roughness.
    pub(super) clearcoat: [f32; 2],
    /// glTF KHR_materials_anisotropy: its strength (0 = none) and the direction's turn from the
    /// tangent, in radians.
    pub(super) anisotropy: [f32; 2],
    /// glTF KHR_materials_transmission, KHR_materials_ior and KHR_materials_volume: how much
    /// light goes through (0 = none), the index of refraction, the thickness in scene units.
    pub(super) transmission: [f32; 3],
}

impl Default for Maps {
    fn default() -> Self {
        Maps { normal: None, metal_rough: None, metallic: 0.0, emissive: [0.0; 3], emissive_map: None, occlusion: None, unlit: false, clearcoat: [0.0; 2], anisotropy: [0.0; 2], transmission: [0.0, 1.5, 0.0] }
    }
}

/// glTF KHR_materials_transmission, ior and volume: amount, index of refraction (1.5 by default)
/// and thickness (0 by default: no bend). Their textures are not read.
fn transmission(m: &gltf::Material) -> [f32; 3] {
    let num = |ext: &str, key: &str| m.extension_value(ext).and_then(|e| e.get(key)).and_then(|v| v.as_f64()).map(|v| v as f32);
    [
        num("KHR_materials_transmission", "transmissionFactor").unwrap_or(0.0).clamp(0.0, 1.0),
        num("KHR_materials_ior", "ior").unwrap_or(1.5).max(1.0),
        num("KHR_materials_volume", "thicknessFactor").unwrap_or(0.0).max(0.0),
    ]
}

/// glTF KHR_materials_anisotropy: strength and rotation in radians (the direction texture is not
/// read).
fn anisotropy(m: &gltf::Material) -> [f32; 2] {
    let Some(a) = m.extension_value("KHR_materials_anisotropy") else { return [0.0; 2] };
    let f = |key: &str| a.get(key).and_then(|v| v.as_f64()).map_or(0.0, |v| v as f32);
    [f("anisotropyStrength").clamp(0.0, 1.0), f("anisotropyRotation")]
}

/// glTF KHR_materials_clearcoat: strength and roughness (textures are not read).
fn clearcoat(m: &gltf::Material) -> [f32; 2] {
    let Some(c) = m.extension_value("KHR_materials_clearcoat") else { return [0.0; 2] };
    let f = |key: &str| c.get(key).and_then(|v| v.as_f64()).map_or(0.0, |v| (v as f32).clamp(0.0, 1.0));
    [f("clearcoatFactor"), f("clearcoatRoughnessFactor")]
}

pub(super) struct Skin {
    pub(super) joints: Vec<usize>,
    pub(super) inverse_bind: Vec<Mat4>,
}

pub(super) enum Path {
    Translation,
    Rotation,
    Scale,
    Weights,
}

pub(super) struct Channel {
    pub(super) node: usize,
    pub(super) path: Path,
    pub(super) step: bool,
    /// glTF CUBICSPLINE: each key holds its in tangent, value and out tangent.
    pub(super) cubic: bool,
    pub(super) times: Vec<f32>,
    /// 3 or 4 floats per key (three times that for a cubic spline).
    pub(super) values: Vec<f32>,
}

pub(super) struct Animation {
    pub(super) name: String,
    pub(super) duration: f32,
    pub(super) channels: Vec<Channel>,
}

pub(super) struct Scene {
    pub(super) nodes: Vec<Node>,
    pub(super) meshes: Vec<Vec<Primitive>>,
    pub(super) materials: Vec<Material>,
    /// Decoded RGBA, width, height.
    pub(super) images: Vec<(Vec<u8>, u32, u32)>,
    /// For a world: the KTX2 images, by index, still compressed; their `images` have no pixels.
    pub(super) packed: std::collections::HashMap<usize, crate::world::packed::Packed>,
    pub(super) skins: Vec<Skin>,
    pub(super) animations: Vec<Animation>,
    pub(super) morphs: crate::morph::Clips,
    /// The scene's box at rest.
    pub(super) bounds: (Vec3, Vec3),
    /// The box and the outline turned around the vertical (`Profile`) at rest (0) and through each
    /// animation (1 + its index), sampled, worked out when a viewer first frames them.
    extents: Vec<std::cell::OnceCell<Extent>>,
    /// Per mesh, per primitive: the middle and radius of its box at rest (`sphere`).
    spheres: std::cell::OnceCell<Vec<Vec<(Vec3, f32)>>>,
    /// Per primitive its simpler versions for far away, made off the frame (`lod`).
    pub(super) lods: crate::lod::Lods,
    /// What the logs call it: its url, else the glTF scene's name.
    pub(super) name: String,
}

/// The box around a model at rest or through one animation, and its outline turned around the vertical.
pub(super) struct Extent {
    pub(super) min: Vec3,
    pub(super) max: Vec3,
    pub(super) profile: Profile,
}

/// A model's outline turned around its vertical axis: for each height band, the farthest it reaches
/// from the axis. What a camera that may turn the model any way around the vertical keeps in view
/// (tighter than the box: the top of a head and the tip of a punch are not one corner).
pub(super) struct Profile {
    pub(super) axis: glam::Vec2,
    y0: f32,
    step: f32,
    /// Per band: reach, lowest and highest point (reach < 0: empty).
    bands: [(f32, f32, f32); PROFILE_BANDS],
}

const PROFILE_BANDS: usize = 48;

impl Profile {
    fn new(axis: glam::Vec2, y0: f32, y1: f32) -> Profile {
        Profile { axis, y0, step: (y1 - y0).max(1e-3) / PROFILE_BANDS as f32, bands: [(-1.0, 0.0, 0.0); PROFILE_BANDS] }
    }

    fn add(&mut self, p: Vec3) {
        let band = (((p.y - self.y0) / self.step) as i32).clamp(0, PROFILE_BANDS as i32 - 1) as usize;
        let reach = glam::Vec2::new(p.x - self.axis.x, p.z - self.axis.y).length();
        let b = &mut self.bands[band];
        *b = if b.0 < 0.0 { (reach, p.y, p.y) } else { (b.0.max(reach), b.1.min(p.y), b.2.max(p.y)) };
    }

    /// Its points (reach, height): each band's reach at the band's lowest and highest point.
    pub(super) fn points(&self, into: &mut Vec<glam::Vec2>) {
        for &(reach, low, high) in self.bands.iter().filter(|b| b.0 >= 0.0) {
            into.push(glam::Vec2::new(reach, low));
            into.push(glam::Vec2::new(reach, high));
        }
    }
}

/// Poses sampled along each animation for its box: the view fits what the model does, not only its rest.
const BOUNDS_SAMPLES: usize = 8;
/// The vertical field of view of a viewer.
const FOV_DEGREES: f32 = 35.0;
/// A little air around a fitted model: it never touches the edges of its view.
const AIR: f32 = 1.1;

impl Scene {
    /// The sphere around primitive `prim` of mesh `mesh` at rest (its box's middle and half
    /// diagonal), in the mesh's own space.
    pub(super) fn sphere(&self, mesh: usize, prim: usize) -> (Vec3, f32) {
        let all = self.spheres.get_or_init(|| {
            self.meshes
                .iter()
                .map(|m| {
                    m.iter()
                        .map(|p| {
                            let (lo, hi) = p.positions.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), v| (lo.min(Vec3::from(*v)), hi.max(Vec3::from(*v))));
                            if p.positions.is_empty() { (Vec3::ZERO, 0.0) } else { ((lo + hi) * 0.5, (hi - lo).length() * 0.5) }
                        })
                        .collect()
                })
                .collect()
        });
        all.get(mesh).and_then(|m| m.get(prim)).copied().unwrap_or((Vec3::ZERO, 0.0))
    }

    pub(super) fn load(bytes: &[u8]) -> Result<Scene, String> {
        Self::with_resources(bytes, &mut |_| None)
    }

    pub(super) fn with_resources<'a>(bytes: &[u8], resolve: &mut dyn FnMut(&str) -> Option<&'a [u8]>) -> Result<Scene, String> {
        Self::with_finish(bytes, None, resolve)
    }

    pub(super) fn with_finish<'a>(bytes: &[u8], variant: Option<&str>, resolve: &mut dyn FnMut(&str) -> Option<&'a [u8]>) -> Result<Scene, String> {
        Self::read_scene(bytes, variant, resolve, true)
    }

    // Temporary source for static import only. Avoid scheduling viewer LOD jobs
    // or traversing poses for a viewer that will never be created.
    pub(super) fn for_world(bytes: &[u8]) -> Result<Scene, String> {
        Self::read_scene(bytes, None, &mut |_| None, false)
    }

    fn read_scene<'a>(bytes: &[u8], variant: Option<&str>, resolve: &mut dyn FnMut(&str) -> Option<&'a [u8]>, viewer: bool) -> Result<Scene, String> {
        let file = OpenGltf::open(bytes, variant, resolve, viewer)?;
        // The textures are decoded side by side (most of a big file's read time), except in the
        // browser, which has no threads here.
        #[cfg(target_os = "emscripten")]
        let decoded = (0..file.encoded.len()).map(|i| file.decode(i)).collect();
        #[cfg(not(target_os = "emscripten"))]
        let decoded = std::thread::scope(|scope| {
            let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(file.encoded.len().max(1));
            let chunk = file.encoded.len().div_ceil(workers).max(1);
            let all: Vec<usize> = (0..file.encoded.len()).collect();
            let file = &file;
            let parts: Vec<_> = all.chunks(chunk).map(|part| {
                let part = part.to_vec();
                scope.spawn(move || part.into_iter().map(|i| file.decode(i)).collect::<Vec<_>>())
            }).collect();
            parts.into_iter().flat_map(|part| part.join().unwrap_or_default()).collect()
        });
        file.scene(decoded)
    }
}

/// A picture of a file: its pixels (or its size alone) and, in a world, its compressed blocks.
pub(super) type DecodedImage = Option<((Vec<u8>, u32, u32), Option<crate::world::packed::Packed>)>;

/// A glTF file on its way to a `Scene`: checked and its buffers unpacked, then its pictures one by
/// one, then the rest.
pub(super) struct OpenGltf {
    gltf: gltf::Gltf,
    image_plan: Vec<super::basis::ImageKind>,
    finishes: super::finishes::Plan,
    buffers: Vec<Vec<u8>>,
    encoded: Vec<(super::basis::ImageKind, Vec<u8>)>,
    viewer: bool,
}

impl OpenGltf {
    /// How many pictures `scene` wants.
    pub(super) fn images(&self) -> usize {
        self.encoded.len()
    }

    pub(super) fn for_world(bytes: &[u8]) -> Result<Self, String> {
        Self::open(bytes, None, &mut |_| None, false)
    }

    fn open<'a>(bytes: &[u8], variant: Option<&str>, resolve: &mut dyn FnMut(&str) -> Option<&'a [u8]>, viewer: bool) -> Result<Self, String> {
        use super::basis::ImageKind;
        let (gltf, image_plan) = super::meshopt::parse_images(bytes)?;
        let finishes = super::finishes::plan(&gltf, variant)?;
        let mut resource = |uri: &str| -> Result<Vec<u8>, String> {
            if uri.starts_with("data:") {
                data_uri(uri).ok_or_else(|| "expected base64 glTF data URI".to_owned())
            } else {
                resolve(uri).map(<[u8]>::to_vec).ok_or_else(|| format!("missing glTF resource {uri} (provide via GltfAsset3D::resolve)"))
            }
        };
        let mut buffers = Vec::new();
        for buffer in gltf.buffers() {
            if super::meshopt::placeholder(&gltf.document, &buffer) {
                buffers.push(Vec::new());
                continue;
            }
            let data = match buffer.source() {
                gltf::buffer::Source::Bin => gltf.blob.clone().ok_or_else(|| "no binary chunk".to_owned())?,
                gltf::buffer::Source::Uri(uri) => resource(uri)?,
            };
            if data.len() < buffer.length() {
                return Err(format!("glTF buffer {} needs {} bytes, got {}", buffer.index(), buffer.length(), data.len()));
            }
            buffers.push(data);
        }
        for view in gltf.views() {
            if view.offset().checked_add(view.length()).is_none_or(|end| end > view.buffer().length()) {
                return Err(format!("glTF buffer view {} exceeds declared buffer", view.index()));
            }
        }
        super::asset::validate_ranges(&gltf.document)?;
        super::meshopt::expand(&gltf.document, &mut buffers)?;
        let mut budget = 256 * 1024 * 1024;
        let encoded: Vec<_> = gltf.images().map(|image| -> Result<_,String> {
            let kind = image_plan[image.index()];
            if kind == ImageKind::Unused { return Ok((kind, Vec::new())); }
            let bytes = match image.source() {
            gltf::image::Source::View { view, .. } => {
                let data = &buffers[view.buffer().index()];
                data[view.offset()..view.offset() + view.length()].to_vec()
            }
            gltf::image::Source::Uri { uri, .. } => resource(uri)?,
            };
            // A world keeps them compressed, at most a third of a pixel's four bytes with all levels.
            if kind == ImageKind::Basis { super::basis::charge(&bytes, &mut budget, if viewer { 1 } else { 3 })?; }
            Ok((kind,bytes))
        }).collect::<Result<_, String>>()?;
        Ok(Self { gltf, image_plan, finishes, buffers, encoded, viewer })
    }

    pub(super) fn decode(&self, image: usize) -> DecodedImage {
        use super::basis::ImageKind;
        let (kind, bytes) = &self.encoded[image];
        match kind {
            ImageKind::Normal => decode_image(bytes).map(|i| (i, None)),
            ImageKind::Unused => Some(((vec![255;4],1,1), None)),
            ImageKind::Basis if self.viewer => super::basis::decode(bytes).map(|i| (i, None)),
            ImageKind::Basis => crate::world::packed::Packed::read(bytes).map(|p| ((Vec::new(), p.w, p.h), Some(p))),
        }
    }

    /// The scene, with every picture `decode`d, in order.
    pub(super) fn scene(self, decoded: Vec<DecodedImage>) -> Result<Scene, String> {
        use super::basis::ImageKind;
        let Self { gltf, image_plan, finishes, buffers, encoded, viewer } = self;
        let get = |b: gltf::Buffer| buffers.get(b.index()).map(|v| v.as_slice());
        if decoded.len() != encoded.len() {
            return Err("glTF image decoder stopped before completing all images".to_owned());
        }
        let mut packed = std::collections::HashMap::new();
        let images = gltf.images().zip(decoded).map(|(image, pixels)| match (pixels, image.source()) {
            (Some((rgba, blocks)), _) => {
                packed.extend(blocks.map(|b| (image.index(), b)));
                Ok(rgba)
            }
            (None, _) if image_plan[image.index()] == ImageKind::Basis =>
                Err(format!("cannot decode KHR_texture_basisu image {}",image.index())),
            (None, gltf::image::Source::Uri { uri, .. }) if !uri.starts_with("data:") =>
                Err(format!("cannot decode external glTF image {uri}")),
            // Keep legacy fallback for unsupported embedded formats.
            _ => Ok((vec![255; 4], 1, 1)),
        }).collect::<Result<Vec<_>, String>>()?;

        let materials = gltf
            .materials()
            .map(|m| {
                let pbr = m.pbr_metallic_roughness();
                Material {
                    name: m.name().unwrap_or_default().to_owned(),
                    color: pbr.base_color_factor(),
                    roughness: pbr.roughness_factor(),
                    texture: pbr.base_color_texture().map(|t| t.texture().source().index()),
                    double_sided: m.double_sided(),
                    // Seen-through surfaces draw with the blended ones, over what is behind them.
                    blend: m.alpha_mode() == gltf::material::AlphaMode::Blend || transmission(&m)[0] > 0.0,
                    mask: (m.alpha_mode() == gltf::material::AlphaMode::Mask).then(|| m.alpha_cutoff().unwrap_or(0.5)),
                    // A JPEG holds no transparency: nothing to look for.
                    texture_alpha: pbr.base_color_texture().map(|t| t.texture().source().index()).filter(|i| !encoded[*i].1.starts_with(&[0xff, 0xd8]))
                        .and_then(|i| images.get(i)).map_or(255, |i: &(Vec<u8>, u32, u32)| min_alpha(&i.0)),
                    maps: Maps {
                        normal: m.normal_texture().map(|t| (t.texture().source().index(), t.scale())),
                        metal_rough: pbr.metallic_roughness_texture().map(|t| t.texture().source().index()),
                        metallic: pbr.metallic_factor(),
                        emissive: m.emissive_factor().map(|v| v * m.emissive_strength().unwrap_or(1.0)),
                        emissive_map: m.emissive_texture().map(|t| t.texture().source().index()),
                        occlusion: m.occlusion_texture().map(|t| (t.texture().source().index(), t.strength())),
                        unlit: m.unlit(),
                        clearcoat: clearcoat(&m),
                        anisotropy: anisotropy(&m),
                        transmission: transmission(&m),
                    },
                }
            })
            .collect();

        let mut meshes: Vec<Vec<Primitive>> = gltf
            .meshes()
            .map(|mesh| {
                mesh.primitives()
                    .filter(|p| p.mode() == gltf::mesh::Mode::Triangles)
                    .filter_map(|p| {
                        let reader = p.reader(get);
                        let positions: Vec<[f32; 3]> = reader.read_positions()?.collect();
                        let n = positions.len();
                        let normals = reader.read_normals().map_or_else(|| vec![[0.0, 1.0, 0.0]; n], |r| r.collect());
                        let (material, uv) = finishes[mesh.index()][p.index()];
                        let read = |t: super::finishes::Uv| reader.read_tex_coords(t.set)
                            .map_or_else(|| vec![[0.0, 0.0]; n], |r| r.into_f32().map(|v| t.apply(v)).collect::<Vec<_>>());
                        let uvs = read(uv[0]);
                        let map_uvs = if uv[1..].iter().all(|t| *t == uv[0]) {
                            Default::default()
                        } else {
                            [1, 3].map(|i| read(uv[i]).into_iter().zip(read(uv[i+1]))
                                .map(|([x,y],[u,v])| [x,y,u,v]).collect())
                        };
                        let uv2 = reader.read_tex_coords(1).filter(|_| !viewer).map_or_else(Vec::new, |r| r.into_f32().collect::<Vec<_>>());
                        let uv2 = if uv2.len() == n { uv2 } else { Vec::new() };
                        let tangents = reader.read_tangents().map_or_else(Vec::new, |r| r.collect::<Vec<_>>());
                        let tangents = if tangents.len() == n { tangents } else { Vec::new() };
                        let joints = reader.read_joints(0).map_or_else(Vec::new, |r| r.into_u16().map(|j| j.map(f32::from)).collect());
                        let weights = reader.read_weights(0).map_or_else(Vec::new, |r| r.into_f32().collect());
                        let colors = reader.read_colors(0).map_or_else(Vec::new, |r| r.into_rgba_f32().collect::<Vec<_>>());
                        let colors = if colors.len() == n { colors } else { Vec::new() };
                        let indices = reader.read_indices().map_or_else(|| (0..n as u32).collect(), |r| r.into_u32().collect());
                        let mut primitive = Primitive { positions, normals, outline_normals: Vec::new(), uvs, map_uvs, uv2, tangents, joints, weights, colors, indices, material };
                        if primitive.joints.len() != n || primitive.weights.len() != n {
                            (primitive.joints, primitive.weights) = (Vec::new(), Vec::new());
                        }
                        // Made here, on the reading thread: a big surface takes milliseconds.
                        // The browser reads on the page's own thread and makes them at the upload.
                        if viewer && !cfg!(target_os = "emscripten") {
                            primitive.outline_normals = super::render::outline_normals(&primitive);
                        }
                        Some(primitive)
                    })
                    .collect()
            })
            .collect();

        let skins = gltf
            .skins()
            .map(|skin| {
                let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
                let inverse_bind = skin
                    .reader(get)
                    .read_inverse_bind_matrices()
                    .map_or_else(|| vec![Mat4::IDENTITY; joints.len()], |r| r.map(|m| Mat4::from_cols_array_2d(&m)).collect());
                Skin { joints, inverse_bind }
            })
            .collect();

        let mut nodes: Vec<Node> = gltf
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Node {
                    name: n.name().unwrap_or_default().to_owned(),
                    parent: None,
                    translation: Vec3::from(t),
                    rotation: Quat::from_array(r),
                    scale: Vec3::from(s),
                    mesh: n.mesh().map(|m| m.index()),
                    skin: n.skin().map(|s| s.index()),
                }
            })
            .collect();
        for n in gltf.nodes() {
            for child in n.children() {
                nodes[child.index()].parent = Some(n.index());
            }
        }

        super::morph::bake(&gltf.document, &buffers, &mut meshes, &mut nodes)?;

        let animations: Vec<Animation> = gltf
            .animations()
            .enumerate()
            .map(|(i, a)| {
                let mut duration: f32 = 0.0;
                let channels = a
                    .channels()
                    .filter_map(|c| {
                        let reader = c.reader(get);
                        let times: Vec<f32> = reader.read_inputs()?.collect();
                        duration = duration.max(times.last().copied().unwrap_or(0.0));
                        let (path, values): (Path, Vec<f32>) = match reader.read_outputs()? {
                            gltf::animation::util::ReadOutputs::Translations(v) => (Path::Translation, v.flatten().collect()),
                            gltf::animation::util::ReadOutputs::Rotations(v) => (Path::Rotation, v.into_f32().flatten().collect()),
                            gltf::animation::util::ReadOutputs::Scales(v) => (Path::Scale, v.flatten().collect()),
                            gltf::animation::util::ReadOutputs::MorphTargetWeights(v) => (Path::Weights, v.into_f32().collect()),
                        };
                        let interpolation = c.sampler().interpolation();
                        let cubic = interpolation == gltf::animation::Interpolation::CubicSpline;
                        Some(Channel { node: c.target().node().index(), path, step: interpolation == gltf::animation::Interpolation::Step, cubic, times, values })
                    })
                    .collect();
                Animation { name: a.name().map_or_else(|| format!("Animation {}", i + 1), str::to_owned), duration, channels }
            })
            .collect();

        let morphs = crate::morph::Clips::load(&gltf.document, &buffers, &nodes, &meshes, &animations)?;
        let extents = (0..=animations.len()).map(|_| Default::default()).collect();
        let lods = crate::lod::Lods::start(if viewer { &meshes } else { &[] });
        let name = gltf.scenes().next().and_then(|s| s.name()).unwrap_or("a glTF model").to_owned();
        let mut scene = Scene { nodes, meshes, materials, images, packed, skins, animations, morphs, bounds: (Vec3::ZERO, Vec3::ZERO), extents, spheres: Default::default(), lods, name };
        if viewer { scene.bounds = scene.rest_bounds(); }
        Ok(scene)
    }
}

impl Scene {
    /// A scene from parts made in code (`Model3D`): no skins, no animations, no images.
    pub(super) fn assemble(nodes: Vec<Node>, meshes: Vec<Vec<Primitive>>, materials: Vec<Material>) -> Scene {
        let extents = vec![Default::default()];
        let lods = crate::lod::Lods::start(&meshes);
        let mut scene = Scene { nodes, meshes, materials, images: Vec::new(), packed: Default::default(), skins: Vec::new(), animations: Vec::new(), morphs: Default::default(), bounds: (Vec3::ZERO, Vec3::ZERO), extents, spheres: Default::default(), lods, name: "a model made in code".to_owned() };
        scene.bounds = scene.rest_bounds();
        scene
    }

    /// The animation with this name.
    pub(super) fn animation_named(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|a| a.name == name)
    }

    /// Nodes hidden: those `hidden` says, with everything under them.
    pub(super) fn hidden_by(&self, hidden: impl Fn(usize) -> bool) -> Vec<bool> {
        (0..self.nodes.len()).map(|i| std::iter::successors(Some(i), |n| self.nodes[*n].parent).any(&hidden)).collect()
    }

    /// The name of the material a node's primitive is drawn with ("" when none).
    pub(super) fn material_of(&self, node: usize, primitive: usize) -> String {
        let material = self.nodes[node].mesh.and_then(|m| self.meshes[m].get(primitive)).and_then(|p| p.material);
        material.and_then(|m| self.materials.get(m)).map_or(String::new(), |m| m.name.clone())
    }

    /// Every node's own transform as the file gives it.
    pub(super) fn rest(&self) -> Vec<(Vec3, Quat, Vec3)> {
        self.nodes.iter().map(|n| (n.translation, n.rotation, n.scale)).collect()
    }

    /// Writes an animation's values at its time into the nodes it moves; a looped one wraps, a
    /// once-only one stops at its end.
    pub(super) fn apply(&self, track: Track, local: &mut [(Vec3, Quat, Vec3)]) {
        let Some(a) = self.animations.get(track.animation) else { return };
        let t = match (a.duration > 0.0, track.looped) {
            (false, _) => 0.0,
            (true, true) => track.time.rem_euclid(a.duration),
            (true, false) => track.time.clamp(0.0, a.duration),
        };
        for c in &a.channels {
            let Some(l) = local.get_mut(c.node) else { continue };
            let (mut three, mut four) = ([0.0; 3], [0.0; 4]);
            match c.path {
                Path::Translation => {
                    sample_into(c, t, &mut three);
                    l.0 = three.into();
                }
                Path::Rotation => {
                    sample_into(c, t, &mut four);
                    l.1 = Quat::from_array(four).normalize();
                }
                Path::Weights => {}
                Path::Scale => {
                    sample_into(c, t, &mut three);
                    l.2 = three.into();
                }
            }
        }
    }

    /// Every node's world matrix from the local transforms.
    pub(super) fn world(&self, local: &[(Vec3, Quat, Vec3)]) -> Vec<Mat4> {
        let mut world = vec![None; self.nodes.len()];
        fn resolve(i: usize, nodes: &[Node], local: &[(Vec3, Quat, Vec3)], world: &mut [Option<Mat4>]) -> Mat4 {
            if let Some(m) = world[i] {
                return m;
            }
            let (t, r, s) = local[i];
            let own = Mat4::from_scale_rotation_translation(s, r, t);
            let m = match nodes[i].parent {
                Some(p) => resolve(p, nodes, local, world) * own,
                None => own,
            };
            world[i] = Some(m);
            m
        }
        (0..self.nodes.len()).map(|i| resolve(i, &self.nodes, local, &mut world)).collect()
    }

    /// The world matrices with one looped animation at this time (bounds, tests).
    pub(super) fn pose(&self, animation: Option<usize>, time: f32) -> Vec<Mat4> {
        let mut local = self.rest();
        if let Some(animation) = animation {
            self.apply(Track { animation, time, looped: true }, &mut local);
        }
        self.world(&local)
    }

    /// A primitive's vertices in the scene as posed: skinned by its joints, else moved by its node.
    pub(super) fn posed_positions(&self, node: usize, pi:usize, primitive: &Primitive, pose: &[Mat4], weights:&crate::morph::Weights) -> Vec<Vec3> {
        let morph = weights.get(&node).and_then(|w| self.morphs.surfaces.get(&(self.nodes[node].mesh?,pi)).map(|data|(w,data)));
        let joints: Option<Vec<Mat4>> = self.nodes[node].skin.and_then(|s| self.skins.get(s)).map(|skin| skin.joints.iter().zip(&skin.inverse_bind).map(|(j, ibm)| pose[*j] * *ibm).collect());
        primitive
            .positions
            .iter()
            .enumerate()
            .map(|(v, position)| {
                let mut at = Vec3::from(*position);
                if let Some((w,data))=morph {
                    for (k,&f) in w.iter().enumerate(){at+=Vec3::from_slice(&data[(v*w.len()+k)*3])*f;}
                }
                match (&joints, primitive.joints.get(v), primitive.weights.get(v)) {
                    (Some(joints), Some(j), Some(w)) => (0..4).fold(Vec3::ZERO, |sum, k| match joints.get(j[k] as usize) {
                        Some(m) => sum + m.transform_point3(at) * w[k],
                        None => sum,
                    }),
                    _ => pose[node].transform_point3(at),
                }
            })
            .collect()
    }

    /// The nearest surface a ray meets. Hidden nodes and materials are passed through.
    pub(super) fn ray_hit(&self, weights:&crate::morph::Weights, pose: &[Mat4], hidden: &[bool], materials: &[MaterialOverride], from: Vec3, dir: Vec3) -> Option<RayHit> {
        let mut best: Option<RayHit> = None;
        for (i, node) in self.nodes.iter().enumerate() {
            let Some(mesh) = node.mesh.and_then(|m| self.meshes.get(m)).filter(|_| !hidden[i]) else { continue };
            for (p, primitive) in mesh.iter().enumerate() {
                if primitive.material.and_then(|m| materials.get(m)).is_some_and(|m| m.hidden) {
                    continue;
                }
                let at = self.posed_positions(i, p, primitive, pose, weights);
                for tri in primitive.indices.chunks_exact(3) {
                    let (Some(a), Some(b), Some(c)) = (at.get(tri[0] as usize), at.get(tri[1] as usize), at.get(tri[2] as usize)) else { continue };
                    if let Some((t, u, v)) = ray_triangle(from, dir, *a, *b, *c)
                        && best.as_ref().is_none_or(|h| t < h.t)
                    {
                        let n = (*b - *a).cross(*c - *a).normalize_or_zero();
                        let uv = |k: usize| primitive.uvs.get(tri[k] as usize).copied().unwrap_or([0.0; 2]);
                        let (ua, ub, uc) = (uv(0), uv(1), uv(2));
                        let w = 1.0 - u - v;
                        best = Some(RayHit {
                            node: i,
                            primitive: p,
                            t,
                            normal: if n.dot(dir) > 0.0 { -n } else { n },
                            uv: [ua[0] * w + ub[0] * u + uc[0] * v, ua[1] * w + ub[1] * u + uc[1] * v],
                        });
                    }
                }
            }
        }
        best
    }

    pub(super) fn rest_bounds(&self) -> (Vec3, Vec3) {
        let (lo, hi) = self.sweep(None, &mut |_| {});
        if lo.x > hi.x { (Vec3::splat(-1.0), Vec3::splat(1.0)) } else { (lo, hi) }
    }

    /// Every vertex of the model at rest (`None`) or through one animation (sampled) to `each`;
    /// returns their box (empty: min above max).
    fn sweep(&self, animation: Option<usize>, each: &mut dyn FnMut(Vec3)) -> (Vec3, Vec3) {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let mut add = |pose: Vec<Mat4>, weights:crate::morph::Weights| {
            for (i, node) in self.nodes.iter().enumerate() {
                let Some(mesh) = node.mesh.and_then(|m| self.meshes.get(m)) else { continue };
                for (pi,p) in mesh.iter().enumerate() {
                    for v in self.posed_positions(i, pi, p, &pose, &weights) {
                        (lo, hi) = (lo.min(v), hi.max(v));
                        each(v);
                    }
                }
            }
        };
        match animation {
            None => add(self.pose(None, 0.0),Default::default()),
            Some(a) => {
                let duration = self.animations[a].duration;
                for s in 0..=BOUNDS_SAMPLES {
                    let t=duration * s as f32 / BOUNDS_SAMPLES as f32 * 0.999;
                    add(self.pose(Some(a),t),self.morphs.offsets(&self.animations,Track{animation:a,time:t,looped:true}));
                }
            }
        }
        (lo, hi)
    }

    /// The box and outline at rest (`None`) or through one animation, worked out once.
    pub(super) fn extent(&self, animation: Option<usize>) -> &Extent {
        let slot = animation.map_or(0, |a| a + 1);
        self.extents[slot].get_or_init(|| {
            let (lo, hi) = self.bounds;
            let height = (hi.y - lo.y).max(1e-3);
            let mut profile = Profile::new(glam::Vec2::new((lo.x + hi.x) / 2.0, (lo.z + hi.z) / 2.0), lo.y - height, hi.y + height);
            let (min, max) = self.sweep(animation, &mut |v| profile.add(v));
            let (min, max) = if min.x > max.x { self.bounds } else { (min, max) };
            Extent { min, max, profile }
        })
    }

    /// View and projection for a view nobody turns: the box `min..max` (`margin` scene units
    /// around it) fitted exactly as it is seen from this yaw and pitch.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn camera_as_seen(min: Vec3, max: Vec3, yaw: f32, pitch: f32, zoom: f32, aspect: f32, margin: f32) -> Mat4 {
        let center = (min + max) * 0.5;
        let half = (max - min) * 0.5 + Vec3::splat(margin.max(0.0));
        let tan_v = (FOV_DEGREES.to_radians() * 0.5).tan();
        let tan_h = tan_v * aspect;
        let rotation = turn(yaw, pitch);
        let (right, upward, back) = (rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z);
        let mut fit = 1e-3f32;
        for i in 0..8 {
            let corner = Vec3::new(if i & 1 == 0 { -half.x } else { half.x }, if i & 2 == 0 { -half.y } else { half.y }, if i & 4 == 0 { -half.z } else { half.z });
            let near = corner.dot(back);
            fit = fit.max((near + corner.dot(right).abs() / tan_h).max(near + corner.dot(upward).abs() / tan_v));
        }
        Scene::camera_at(center, half.length(), fit * AIR * zoom, yaw, pitch, aspect)
    }

    /// How far the camera stands (before zoom) so an outline turned around the vertical (`Profile`
    /// points: reach from the axis, height) stays in view at any yaw and at every pitch from
    /// `pitch_from` to `pitch_to`: across, each band's widest turn; up and down, the band tilted.
    pub(super) fn outline_fit(outline: &[glam::Vec2], center_y: f32, pitch_from: f32, pitch_to: f32, aspect: f32, margin: f32) -> f32 {
        let tan_v = (FOV_DEGREES.to_radians() * 0.5).tan();
        let tan_h = tan_v * aspect;
        let mut fit = 1e-3f32;
        let steps = (((pitch_to - pitch_from) / 10.0).ceil() as i32).max(1);
        for k in 0..=steps {
            let tilt = (pitch_from + (pitch_to - pitch_from) * k as f32 / steps as f32).to_radians();
            let (sin, cos) = tilt.sin_cos();
            let across = (cos * cos + 1.0 / (tan_h * tan_h)).sqrt();
            for point in outline {
                // A margin around the box widens the reach by up to the margin's diagonal.
                let reach = point.x + margin * 1.415;
                let mut y = point.y - center_y;
                y += y.signum() * margin;
                // Up and down: the point swung to the front and to the back of the axis.
                for side in [-1.0, 1.0] {
                    let c = side * reach;
                    let (near, up) = (c * cos + y * sin, y * cos - c * sin);
                    fit = fit.max(near + up.abs() / tan_v);
                }
                // Across: swung to the side, at its nearest.
                fit = fit.max(reach * across + y * sin);
            }
        }
        fit * AIR
    }

    /// View and projection looking at `center` from `distance`, turned by yaw / pitch.
    pub(super) fn camera_at(center: Vec3, radius: f32, distance: f32, yaw: f32, pitch: f32, aspect: f32) -> Mat4 {
        let radius = radius.max(1e-3);
        let eye = center + turn(yaw, pitch) * Vec3::new(0.0, 0.0, distance);
        let view = Mat4::look_at_rh(eye, center, Vec3::Y);
        let proj = Mat4::perspective_rh_gl(FOV_DEGREES.to_radians(), aspect, (distance - radius * 2.0).max(distance * 0.01), distance + radius * 2.0);
        proj * view
    }

}

/// glam: from_rotation_y(yaw) * from_rotation_x(-pitch), applied to (0, 0, distance).
fn turn(yaw: f32, pitch: f32) -> Quat {
    Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-pitch.to_radians())
}

/// The ray through a point of the view (`fx`, `fy` from 0 to 1, from the top left): its start on
/// the near plane and its direction.
pub(super) fn ray(view_proj: Mat4, fx: f32, fy: f32) -> (Vec3, Vec3) {
    let inverse = view_proj.inverse();
    let (nx, ny) = (fx * 2.0 - 1.0, 1.0 - fy * 2.0);
    let (near, far) = (inverse.project_point3(Vec3::new(nx, ny, -1.0)), inverse.project_point3(Vec3::new(nx, ny, 1.0)));
    (near, (far - near).normalize())
}

/// Where a ray meets a triangle, both sides (Moller-Trumbore): the distance along the ray.
/// Where a ray meets a surface (`Scene::ray_hit`): the normal faces the ray's start, the texture
/// coordinate is the triangle's at that point.
pub(super) struct RayHit {
    pub(super) node: usize,
    pub(super) primitive: usize,
    pub(super) t: f32,
    pub(super) normal: Vec3,
    pub(super) uv: [f32; 2],
}

/// Distance along the ray and the point's weights of `b` and `c` (Moller-Trumbore).
pub(super) fn ray_triangle(from: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<(f32, f32, f32)> {
    let (e1, e2) = (b - a, c - a);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = from - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 0.0).then_some((t, u, v))
}

/// The value of a channel at `t`, `width` floats.
pub(super) fn sample(c: &Channel, t: f32, width: usize) -> Vec<f32> {
    let mut out = vec![0.0; width];
    sample_into(c, t, &mut out);
    out
}

/// `sample` without an allocation: a rig asks for hundreds of channels per frame.
fn sample_into(c: &Channel, t: f32, out: &mut [f32]) {
    let width = out.len();
    let keys = c.times.len();
    // A cubic spline key: in tangent, value, out tangent.
    let stride = if c.cubic { width * 3 } else { width };
    if keys == 0 || c.values.len() < keys * stride {
        return out.fill(0.0);
    }
    let next = c.times.partition_point(|k| *k <= t);
    let off = if c.cubic { width } else { 0 };
    let at = |k: usize| &c.values[k * stride + off..k * stride + off + width];
    if next == 0 {
        return out.copy_from_slice(at(0));
    }
    if next >= keys {
        return out.copy_from_slice(at(keys - 1));
    }
    let (k0, k1) = (next - 1, next);
    if c.step {
        return out.copy_from_slice(at(k0));
    }
    let span = (c.times[k1] - c.times[k0]).max(1e-6);
    let f = ((t - c.times[k0]) / span).clamp(0.0, 1.0);
    if c.cubic {
        // Hermite between the two values, the tangents scaled by the keys' interval (glTF spec,
        // Appendix C); a rotation comes out normalized.
        let out0 = &c.values[k0 * stride + 2 * width..k0 * stride + 3 * width];
        let in1 = &c.values[k1 * stride..k1 * stride + width];
        let (f2, f3) = (f * f, f * f * f);
        let (h00, h10, h01, h11) = (2.0 * f3 - 3.0 * f2 + 1.0, f3 - 2.0 * f2 + f, -2.0 * f3 + 3.0 * f2, f3 - f2);
        for (i, v) in out.iter_mut().enumerate() {
            *v = h00 * at(k0)[i] + h10 * span * out0[i] + h01 * at(k1)[i] + h11 * span * in1[i];
        }
        if matches!(c.path, Path::Rotation) {
            out.copy_from_slice(&Quat::from_slice(out).normalize().to_array());
        }
        return;
    }
    if matches!(c.path, Path::Rotation) {
        let (a, b) = (Quat::from_slice(at(k0)), Quat::from_slice(at(k1)));
        return out.copy_from_slice(&a.slerp(b, f).to_array());
    }
    for (v, (a, b)) in out.iter_mut().zip(at(k0).iter().zip(at(k1))) {
        *v = a + (b - a) * f;
    }
}

/// `data:...;base64,` contents.
pub(super) fn data_uri(uri: &str) -> Option<Vec<u8>> {
    let encoded = uri.strip_prefix("data:")?.split_once(";base64,")?.1;
    let mut out = Vec::with_capacity(encoded.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in encoded.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        (acc, bits) = ((acc << 6) | v as u32, bits + 6);
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The .NET build has no picture decoder of its own: the app's SkiaSharp decodes, called back from here.
#[cfg(feature = "net-world")]
pub(crate) mod decoder {
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Decodes `file` to unpremultiplied RGBA, on any thread: writes width and height to `size`, and with `out` not
    /// null the pixels, `capacity` bytes. 1 = done, 0 = no picture it reads.
    pub type Decode = unsafe extern "C" fn(file: *const u8, length: u32, out: *mut u8, capacity: u32, size: *mut [u32; 2]) -> u32;
    static DECODE: AtomicUsize = AtomicUsize::new(0);

    pub fn set(f: Decode) {
        DECODE.store(f as usize, Ordering::Release);
    }

    pub fn get() -> Option<Decode> {
        let f = DECODE.load(Ordering::Acquire);
        // SAFETY: only `set` writes it.
        (f != 0).then(|| unsafe { std::mem::transmute::<usize, Decode>(f) })
    }

    /// The longest side of a picture, in pixels.
    const LONGEST: u32 = 16384;

    pub fn read(f: Decode, file: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
        let length = u32::try_from(file.len()).ok().filter(|&n| n > 0)?;
        let mut size = [0; 2];
        // SAFETY: the file and the size live through the call; no pixels are asked for.
        if unsafe { f(file.as_ptr(), length, std::ptr::null_mut(), 0, &mut size) } != 1 {
            return None;
        }
        let [w, h] = size;
        if !(1..=LONGEST).contains(&w) || !(1..=LONGEST).contains(&h) {
            return None;
        }
        let bytes = (w * h * 4) as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(bytes).ok()?;
        pixels.resize(bytes, 0u8);
        // SAFETY: as above, and `pixels` holds the capacity given.
        let done = unsafe { f(file.as_ptr(), length, pixels.as_mut_ptr(), bytes as u32, &mut size) } == 1;
        (done && size == [w, h]).then_some((pixels, w, h))
    }

    #[cfg(test)]
    mod tests {
        use super::read;

        /// A file is width, height, what the second call answers, then the pixels' value.
        unsafe extern "C" fn fake(file: *const u8, length: u32, out: *mut u8, capacity: u32, size: *mut [u32; 2]) -> u32 {
            let file = unsafe { std::slice::from_raw_parts(file, length as usize) };
            let &[w, h, answer, value] = file else { return 0 };
            unsafe { *size = [if w == 255 { 1 << 20 } else { w as u32 }, h as u32] };
            if out.is_null() {
                return 1;
            }
            assert_eq!(capacity, w as u32 * h as u32 * 4);
            unsafe { std::slice::from_raw_parts_mut(out, capacity as usize) }.fill(value);
            answer as u32
        }

        #[test]
        fn a_picture_comes_through_the_callback_or_is_refused() {
            assert_eq!(read(fake, &[2, 3, 1, 7]), Some((vec![7; 24], 2, 3)));
            assert_eq!(read(fake, &[2, 3, 0, 7]), None, "broken while decoding");
            assert_eq!(read(fake, &[1, 2, 3]), None, "not a picture");
            assert_eq!(read(fake, &[]), None);
            assert_eq!(read(fake, &[0, 3, 1, 7]), None);
            assert_eq!(read(fake, &[255, 3, 1, 7]), None, "larger than any GPU takes");
        }
    }
}

/// PNG, JPEG and WebP through the app's decoder, as unpremultiplied RGBA.
#[cfg(all(feature = "net-world", not(test)))]
pub(super) fn decode_image(encoded: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if encoded.starts_with(b"\xabKTX 20\xbb") {
        return super::basis::decode(encoded);
    }
    decoder::read(decoder::get()?, encoded)
}

#[cfg(any(not(feature = "net-world"), test))]
/// PNG and JPEG through Skia's codecs, as unpremultiplied RGBA.
pub(super) fn decode_image(encoded: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    #[cfg(feature="ktx2")]
    if encoded.starts_with(b"\xabKTX 20\xbb") { return super::basis::decode(encoded); }
    let data = Data::new_copy(encoded);
    straight_pixels(data.clone()).or_else(|| pixels(&drawnui::skia::images::deferred_from_encoded_data(data, None)?))
}

/// A picture with transparency, its colors as the file holds them: read through an image, a fully
/// transparent pixel turns black and darkens the edge next to it. `None` for one without
/// transparency, or turned by its camera orientation, which only the image applies.
#[cfg(any(not(feature = "net-world"), test))]
fn straight_pixels(data: Data) -> Option<(Vec<u8>, u32, u32)> {
    use drawnui::skia::{AlphaType, Codec, ColorType, EncodedOrigin, ImageInfo, codec::Result};
    let mut codec = Codec::from_data(data)?;
    if codec.info().alpha_type() == AlphaType::Opaque || codec.origin() != EncodedOrigin::TopLeft {
        return None;
    }
    let size = codec.dimensions();
    let info = ImageInfo::new(size, ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut pixels = vec![0u8; info.compute_min_byte_size()];
    // A cut-off file shows what it has, as the image does.
    matches!(codec.get_pixels_with_options(&info, &mut pixels, info.min_row_bytes(), None), Result::Success | Result::IncompleteInput | Result::ErrorInInput)
        .then_some((pixels, size.width as u32, size.height as u32))
}

/// An image's pixels as unpremultiplied RGBA.
fn pixels(image: &drawnui::skia::Image) -> Option<(Vec<u8>, u32, u32)> {
    let (w, h) = (image.width(), image.height());
    let info = drawnui::skia::ImageInfo::new((w, h), drawnui::skia::ColorType::RGBA8888, drawnui::skia::AlphaType::Unpremul, None);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    image.read_pixels(&info, &mut pixels, (w * 4) as usize, (0, 0), drawnui::skia::image::CachingHint::Disallow).then_some((pixels, w as u32, h as u32))
}

#[cfg(test)]
mod tests {
    use super::{Channel, Path};
    use glam::Quat;

    /// Yellow in every pixel: transparent, almost transparent, half and solid.
    const YELLOW: [u8; 16] = [255, 217, 26, 0, 255, 217, 26, 3, 255, 217, 26, 128, 255, 217, 26, 255];

    fn yellow_png() -> Vec<u8> {
        use drawnui::skia::{AlphaType, ColorType, Data, EncodedImageFormat, ImageInfo, images};
        let info = ImageInfo::new((4, 1), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let image = images::raster_from_data(&info, Data::new_copy(&YELLOW), 16).unwrap();
        image.encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec()
    }

    #[test]
    fn transparent_pixels_keep_the_color_the_file_gives_them() {
        let (pixels, w, h) = super::decode_image(&yellow_png()).unwrap();
        assert_eq!((w, h), (4, 1));
        assert_eq!(pixels, YELLOW);
    }

    #[test]
    fn a_picture_inside_a_glb_keeps_the_color_of_its_transparent_pixels() {
        let mut bin: Vec<u8> = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.].iter().flat_map(|v| v.to_le_bytes()).collect();
        let png = yellow_png();
        bin.extend(&png);
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut json = format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":{}}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}],"images":[{{"bufferView":1,"mimeType":"image/png"}}],"textures":[{{"source":0}}],"materials":[{{"alphaMode":"BLEND","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#,
            bin.len(),
            png.len()
        )
        .into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        for n in [2, 28 + json.len() + bin.len(), json.len()] {
            glb.extend((n as u32).to_le_bytes());
        }
        glb.extend(b"JSON");
        glb.extend(&json);
        glb.extend((bin.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(&bin);
        let scene = super::Scene::load(&glb).expect("loads");
        assert_eq!(scene.images[0].0, YELLOW);
    }

    #[test]
    fn vertex_colors_come_as_linear_rgba() {
        let json = br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":48,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA/wAA/wD/AIAAAP//"}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"COLOR_0":1}},{"attributes":{"POSITION":0}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}"#;
        let scene = super::Scene::load(json).expect("loads");
        let (colored, plain) = (&scene.meshes[0][0], &scene.meshes[0][1]);
        assert_eq!(colored.colors[0], [1.0, 0.0, 0.0, 1.0]);
        assert!((colored.colors[1][3] - 128.0 / 255.0).abs() < 1e-6);
        assert!(plain.colors.is_empty());
    }

    #[test]
    fn a_cubic_spline_follows_its_tangents() {
        // Two keys 2 s apart, value 0 then 1, out tangent of the first 1 per second, in tangent of the second 0.
        let c = Channel { node: 0, path: Path::Translation, step: false, cubic: true, times: vec![0.0, 2.0],
            values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, /**/ 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0] };
        // Hermite at the middle: h00 0.5 * 0 + h10 0.125 * 2 * 1 + h01 0.5 * 1 + h11 -0.125 * 2 * 0 = 0.75.
        assert!((super::sample(&c, 1.0, 3)[0] - 0.75).abs() < 1e-5);
        assert_eq!(super::sample(&c, 0.0, 3), vec![0.0; 3]);
        assert_eq!(super::sample(&c, 5.0, 3), vec![1.0, 0.0, 0.0]);
        // A rotation between two quarter turns comes out of unit length.
        let q0 = Quat::IDENTITY.to_array();
        let q1 = Quat::from_rotation_y(1.5).to_array();
        let z = [0.0f32; 4];
        let r = Channel { node: 0, path: Path::Rotation, step: false, cubic: true, times: vec![0.0, 1.0], values: [z, q0, z, z, q1, z].concat() };
        let q = Quat::from_slice(&super::sample(&r, 0.5, 4));
        assert!((q.length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_clearcoat_material_keeps_its_lacquer() {
        let json = br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_materials_clearcoat"],"materials":[{"extensions":{"KHR_materials_clearcoat":{"clearcoatFactor":0.8,"clearcoatRoughnessFactor":0.1}}},{}]}"#;
        let scene = super::Scene::load(json).expect("loads");
        assert_eq!(scene.materials[0].maps.clearcoat, [0.8, 0.1]);
        assert_eq!(scene.materials[1].maps.clearcoat, [0.0, 0.0]);
    }

    #[test]
    fn a_brushed_material_keeps_its_direction() {
        let json = br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_materials_anisotropy"],"materials":[{"extensions":{"KHR_materials_anisotropy":{"anisotropyStrength":0.6,"anisotropyRotation":1.5}}},{}]}"#;
        let scene = super::Scene::load(json).expect("loads");
        assert_eq!(scene.materials[0].maps.anisotropy, [0.6, 1.5]);
        assert_eq!(scene.materials[1].maps.anisotropy, [0.0, 0.0]);
    }

    #[test]
    fn a_glass_material_draws_with_the_blended_ones() {
        let json = br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_materials_transmission","KHR_materials_ior","KHR_materials_volume"],"materials":[{"extensions":{"KHR_materials_transmission":{"transmissionFactor":1.0},"KHR_materials_ior":{"ior":1.77},"KHR_materials_volume":{"thicknessFactor":0.002}}},{}]}"#;
        let scene = super::Scene::load(json).expect("loads");
        assert_eq!(scene.materials[0].maps.transmission, [1.0, 1.77, 0.002]);
        assert!(scene.materials[0].blend && !scene.materials[1].blend);
        assert_eq!(scene.materials[1].maps.transmission, [0.0, 1.5, 0.0]);
    }

    #[test]
    fn an_unlit_material_keeps_its_color_as_it_is() {
        let json = br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_materials_unlit"],"materials":[{"extensions":{"KHR_materials_unlit":{}}},{}]}"#;
        let scene = super::Scene::load(json).expect("loads");
        assert!(scene.materials[0].maps.unlit && !scene.materials[1].maps.unlit);
    }
}
