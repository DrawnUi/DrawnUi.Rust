//! SkiaScene3D: a 3D layer over a 2D game field. Many objects, each a model with its own place,
//! size, facing and animations, are drawn in one pass into one texture; each model is read and
//! uploaded once however many objects use it. Objects are placed in the layer's own points, like
//! sprites: (x, y) is where an object stands (the bottom center of its model), `size` its height.
//! An object lower on the field is drawn in front. The view is straight on, tilted forward by
//! `tilt` degrees on each object, so a game moves them as it moves 2D sprites.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use glam::{Mat4, Quat, Vec3};
use drawnui::skia::{Color, ISize, Paint, Rect, SamplingOptions};

use super::pick::{PickKind, Picker};
use super::player::Player;
use super::render;
use super::scene::{self, MaterialOverride, Scene};
use super::shaders::{ShaderState, Slot};
use drawnui::{Build, Control, ControlId, Cx, Dirty, FrameTick, Gesture, GestureCx, GestureKind, Gpu, Handled, IdleGpu, IdleGpuCx, LayoutCx, Mut, PaintCx, downcast_state};

/// What a tap on the layer hit (`SkiaScene3D::on_tapped_3d`): the object by its name, and the node
/// and material of its model under the finger.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneHit {
    pub object: String,
    pub node: String,
    pub material: String,
    /// The surface's direction there, facing the viewer.
    pub normal: [f32; 3],
    /// The texture coordinate there (glTF: 0..1, v down); slots see the tap as `iMouse` there.
    pub uv: [f32; 2],
}

type EndedHandler = Box<dyn FnMut(&mut Mut<'_, SkiaScene3D>, &mut dyn Any, &mut Cx<'_>, &str, &str)>;
type TappedHandler = Box<dyn FnMut(&mut Mut<'_, SkiaScene3D>, &mut dyn Any, &mut Cx<'_>, &SceneHit)>;

/// A model the layer can place: its scene, the point it stands on and its height at rest.
struct Model {
    name: String,
    scene: Rc<Scene>,
    anchor: Vec3,
    height: f32,
}

// A field object pays only for one optional pointer. A world object keeps its
// original model origin and scale so independently authored parts line up.
struct Spatial {
    local: Mat4,
    parent: Option<(String, Option<usize>)>,
}

struct Object {
    spatial: Option<Box<Spatial>>,
    name: String,
    model: usize,
    x: f32,
    y: f32,
    size: f32,
    facing: f32,
    visible: bool,
    player: Player,
    offsets: Vec<(usize, Option<Vec3>, Option<Quat>)>,
    materials: scene::Looks,
    /// `iMouse` of its slots (`fragCoord` units).
    mouse: [f32; 4],
    /// A blob shadow under it in place of its shadow in the maps (`set_blob_shadow`).
    blob: bool,
}

enum Event {
    Ended(String, String),
    Tapped(SceneHit),
}

/// A 3D layer over a 2D game field (see the module docs).
pub struct SkiaScene3D {
    id: ControlId,
    models: Vec<Model>,
    objects: Vec<Object>,
    camera_3d: Option<super::Camera3D>,
    /// Where each object is in `objects`, by name: rebuilt when a lookup finds it stale.
    places: std::cell::RefCell<std::collections::HashMap<String, usize>>,
    target: RefCell<Option<render::Target>>,
    /// It rendered once (on screen or ahead): its models and images are on the GPU.
    gpu_ready: Cell<bool>,
    /// The last frame left objects out: their programs were still being built off the UI thread.
    left_out: Cell<bool>,
    /// Its environment is still being read: drawn again once it is.
    env_waiting: Cell<bool>,
    /// The last environment that was read: shown until the one set after it is.
    env_read: RefCell<Option<super::Environment>>,
    /// Its last render, shown again while nothing it draws changed.
    last: super::LastImage,
    /// Redraws it once those programs are built.
    waker: Option<drawnui::Waker>,
    /// Follows the app's lights (`app_lights`): the `Cx::lights_revision` taken last.
    app_lights: Option<u64>,
    /// Waiting to render ahead (`LayoutCx::request_idle_gpu`).
    prefetch_queued: bool,
    /// Forward tilt of every object, degrees: how much of its top the player sees.
    tilt: f32,
    playing: bool,
    last_ms: Option<f64>,
    ticking: bool,
    /// Nothing of it is on screen: animations stand still and no frames are asked for, until a
    /// scroll brings it back.
    off_screen: bool,
    events: Vec<Event>,
    /// What taps and the pointer met, asked and answered in order (`pick`).
    picks: Picker<SceneHit>,
    /// The object a press on its surfaces holds `iMouse` of.
    pressed: Option<String>,
    on_ended: Option<EndedHandler>,
    on_tapped: Option<TappedHandler>,
    /// Files that could not be read: the model name and why.
    errors: Vec<(String, String)>,
    /// Models asked for by url and not requested yet: name, url.
    urls: Vec<(String, String)>,
    /// Models requested and being read: name, url (`scene::take_url`).
    waiting_urls: Vec<(String, String)>,
    look: super::Look,
    tone: (super::ToneMapping, f32),
    fog: super::Fog,
    bloom: Option<super::Bloom>,
    depth_of_field: Option<super::DepthOfField>,
    post_chain: Option<crate::PostChain3D>,
    post_shader: Option<String>,
    motion_blur: Option<super::MotionBlur>,
    ambient_occlusion: Option<super::AmbientOcclusion>,
    light_shafts: Option<super::LightShafts>,
    /// A mirror floor under the objects (`mirror_floor`), `None` = none.
    mirror_floor: Option<super::MirrorFloor>,
    environment: Option<super::Environment>,
    /// The camera and each object's pose of the frame before, by its place in `objects` and its
    /// model, for motion blur.
    before: RefCell<Option<(Mat4, Vec<(u32, usize, Vec<Mat4>)>)>>,
    /// Outline width in points (0 = none) and color.
    outline: (f32, Color),
    // Named object survives compaction of objects after removal of a sibling.
    selection: Option<(String, Option<usize>, f32, Color)>,
    /// Smooth edges: its own choice, `None` = the app's level (see `SkiaModel3D`).
    antialias: Option<bool>,
    shadows: super::ShadowSettings,
    lod: bool,
    /// Pixels per point the frame is drawn at (`pixel_ratio`), `None` = the device density.
    pixel_ratio: Option<f32>,
    /// The kind of shadows (`shadow_quality`), `None` = the app's (`set_shadow_quality`).
    shadow_quality: Option<super::ShadowQuality3D>,
    /// The kind the last props change saw: a new one drops the last image.
    drawn_quality: Cell<super::ShadowQuality3D>,
    /// The SkSL slots of every object (each object's materials may set their own) and their inputs.
    shaders: ShaderState,
    /// Snow or rain over the field (`particles`): see `SkiaModel3D`'s.
    particles: Option<super::Particles3D>,
    particle_materials: Vec<MaterialOverride>,
    built_particles: RefCell<Vec<super::particles::BuiltParticles>>,
    particle_uniforms: RefCell<Vec<(String, Vec<f32>)>>,
}

impl Drop for SkiaScene3D {
    fn drop(&mut self) {
        if self.waker.is_some() {
            super::unfollow_antialias(self.id);
        }
    }
}

impl SkiaScene3D {
    /// An empty layer: give it models with `model`, then place objects with `add`.
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> Build<SkiaScene3D> {
        let layer = SkiaScene3D {
            id: ControlId::from_bits(0),
            models: Vec::new(),
            objects: Vec::new(),
            camera_3d: None,
            places: Default::default(),
            target: RefCell::new(None),
            gpu_ready: Cell::new(false),
            left_out: Cell::new(false),
            env_waiting: Cell::new(false),
            env_read: RefCell::default(),
            last: super::LastImage::default(),
            waker: None,
            app_lights: None,
            prefetch_queued: false,
            tilt: 15.0,
            playing: true,
            last_ms: None,
            ticking: false,
            off_screen: false,
            events: Vec::new(),
            picks: Picker::default(),
            pressed: None,
            on_ended: None,
            on_tapped: None,
            errors: Vec::new(),
            urls: Vec::new(),
            waiting_urls: Vec::new(),
            look: super::Look::Lit,
            tone: (super::ToneMapping::None, 1.0),
            fog: super::Fog::None,
            bloom: None,
            depth_of_field: None,
            post_chain: None,
            post_shader: None,
            motion_blur: None,
            ambient_occlusion: None,
            light_shafts: None,
            mirror_floor: None,
            environment: None,
            before: RefCell::new(None),
            outline: (0.0, Color::BLACK),
            selection: None,
            antialias: None,
            shadows: super::ShadowSettings::default(),
            lod: true,
            pixel_ratio: None,
            shadow_quality: None,
            drawn_quality: Cell::new(super::ShadowQuality3D::Off),
            shaders: ShaderState::default(),
            particles: None,
            particle_materials: Vec::new(),
            built_particles: RefCell::new(Vec::new()),
            particle_uniforms: RefCell::new(Vec::new()),
        };
        let mut build = Build::new(layer);
        let id = build.id();
        build.control_mut().id = id;
        build
    }

    /// The objects' names, in the order they were added.
    pub fn object_names(&self) -> Vec<String> {
        self.objects.iter().map(|o| o.name.clone()).collect()
    }

    /// Models whose files could not be read: the model name and why.
    pub fn errors(&self) -> &[(String, String)] {
        &self.errors
    }

    /// Why SkSL slots or lights did not compile: one line per program, named by its object and
    /// material (the layer's own slots unnamed). Known once the programs are built.
    pub fn shader_error(&self) -> Option<&str> {
        self.shaders.error()
    }

    fn outline_style(&self) -> (Option<(u32, Option<usize>)>, f32, Color) {
        if let Some((name, node, width, color)) = &self.selection {
            if let Some(index) = self.place(name) {
                return (Some((index as u32, *node)), *width, *color);
            }
        }
        (None, self.outline.0, self.outline.1)
    }

    /// Where object `name` is in `objects`: by its name's place, checked (an add, remove or
    /// clear since leaves it stale; it is then made again), so a frame that moves thousands of
    /// objects by name does not search the list for each.
    fn place(&self, name: &str) -> Option<usize> {
        // `add`, `remove` and `clear` keep the places in step with `objects`.
        self.places.borrow().get(name).copied()
    }

    fn effective_visibility<'a>(&'a self, mut o: &'a Object) -> bool {
        loop {
            if !o.visible { return false; }
            let Some((name, _)) = o.spatial.as_ref().and_then(|s| s.parent.as_ref()) else { return true };
            let Some(i) = self.place(name) else { return false };
            o = &self.objects[i];
        }
    }

    /// World transform, including all animated parent nodes, in column-major order.
    pub fn world_transform(&self, name: &str) -> Option<[f32; 16]> {
        Some(self.placement(&self.objects[self.place(name)?]).to_cols_array())
    }

    /// Model node's current world matrix, including animation and parent attachments.
    /// Translation occupies elements 12..15. Useful for camera focus and annotations.
    pub fn node_world_transform(&self, object: &str, node: &str) -> Option<[f32; 16]> {
        let o = &self.objects[self.place(object)?];
        let scene = &self.models[o.model].scene;
        let index = scene.nodes.iter().position(|n| n.name == node)?;
        Some((self.placement(o) * Self::anchor_pose(o, scene, index)).to_cols_array())
    }

    fn detach_children(&mut self, name: &str) {
        for i in 0..self.objects.len() {
            let o = &self.objects[i];
            if o.spatial.as_ref().and_then(|s| s.parent.as_ref()).is_some_and(|(p, _)| p == name) {
                let local = self.placement(o);
                self.objects[i].spatial = Some(Box::new(Spatial { local, parent: None }));
            }
        }
    }

    /// The main animation of an object, by name.
    pub fn current_animation(&self, object: &str) -> Option<&str> {
        let o = &self.objects[self.place(object)?];
        Some(self.models[o.model].scene.animations.get(o.player.main?.animation)?.name.as_str())
    }

    /// Starts loading the models asked for by url, each shared with every control of that url, and
    /// takes the ones read since (their thread woke this control).
    fn load_urls(&mut self, cx: &mut Cx) {
        for (name, url) in std::mem::take(&mut self.urls) {
            match scene::load_url(cx, &url, self.id) {
                Some(read) => self.add_model(name, read),
                None => self.waiting_urls.push((name, url)),
            }
        }
        for (name, url) in std::mem::take(&mut self.waiting_urls) {
            match scene::take_url(&url, self.id) {
                Some(read) => {
                    self.add_model(name, read);
                    self.last.stale();
                }
                None => self.waiting_urls.push((name, url)),
            }
        }
    }

    fn add_model(&mut self, name: String, read: Result<Rc<Scene>, String>) {
        match read {
            Ok(scene) => {
                let (lo, hi) = scene.bounds;
                let model = Model { name: name.clone(), anchor: Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5), height: (hi.y - lo.y).max(1e-3), scene };
                match self.models.iter_mut().find(|m| m.name == name) {
                    Some(old) => *old = model,
                    None => self.models.push(model),
                }
            }
            Err(why) => self.errors.push((name, why)),
        }
    }

    fn wants_frames(&self) -> bool {
        !self.events.is_empty() || self.picks.busy() || (!self.off_screen && ((self.playing && self.objects.iter().any(|o| o.visible && o.player.busy())) || self.shaders_animate()))
    }

    /// A slot moves with time: its SkSL reads `iTime`.
    fn shaders_animate(&self) -> bool {
        self.shaders.animates(self.objects.iter().flat_map(|o| o.materials.iter()).chain(&self.particle_materials))
    }

    fn set_particles(&mut self, particles: Option<super::Particles3D>) {
        if self.particles == particles {
            return;
        }
        self.particle_materials = particles.iter().flat_map(|p| p.sets().enumerate().flat_map(|(i, s)| super::particles::materials(s.kind(), i))).collect();
        if particles.is_none() {
            self.built_particles.get_mut().clear();
        }
        self.particles = particles;
        self.shaders.changed();
    }

    /// A ground point (x, y) and a height to the world: an object standing at (x, y) has its foot
    /// at (x, -y, y), its up tilted with the layer.
    fn ground_to_world(&self) -> Mat4 {
        if self.camera_3d.is_some() { return Self::world_axes(); }
        let t = self.tilt.to_radians();
        Mat4::from_cols(glam::Vec4::X, glam::Vec4::new(0.0, -1.0, 1.0, 0.0), glam::Vec4::new(0.0, t.cos(), t.sin(), 0.0), glam::Vec4::W)
    }

    /// Follows `Cx::set_lights` (`app_lights`): watches them, and takes them when they changed.
    fn follow_lights(&mut self, cx: &mut Cx) {
        let Some(seen) = self.app_lights else { return };
        cx.watch_lights(self.id);
        let revision = cx.lights_revision();
        if seen != revision {
            self.app_lights = Some(revision);
            self.last.stale();
            self.shaders.set_lights(cx.lights());
        }
    }

    fn update_ticking(&mut self, cx: &mut Cx) {
        if self.wants_frames() {
            if !std::mem::replace(&mut self.ticking, true) {
                self.last_ms = None;
                cx.start_frame_loop(self.id, tick);
            }
        } else if std::mem::take(&mut self.ticking) {
            cx.stop_frame_loop(self.id);
        }
    }

    fn advance(&mut self, delta: f32) {
        if !self.playing {
            return;
        }
        for o in &mut self.objects {
            let scene = &self.models[o.model].scene;
            if let Some(ended) = o.player.advance(scene, delta) {
                self.events.push(Event::Ended(o.name.clone(), scene.animations[ended].name.clone()));
            }
        }
    }

    /// The object's place in the layer: points, y down on the field, nearer the lower it stands.
    fn placement(&self, o: &Object) -> Mat4 {
        if let Some(spatial) = &o.spatial {
            let mut result = spatial.local;
            let mut edge = spatial.parent.as_ref();
            while let Some((name, node)) = edge {
                let parent = &self.objects[self.place(name).expect("attached parent")];
                let data = parent.spatial.as_ref().expect("spatial parent");
                if let Some(index) = node {
                    let scene = &self.models[parent.model].scene;
                    result = Self::anchor_pose(parent, scene, *index) * result;
                }
                result = data.local * result;
                edge = data.parent.as_ref();
            }
            return result;
        }
        let model = &self.models[o.model];
        let scale = o.size / model.height;
        Mat4::from_translation(Vec3::new(o.x, -o.y, o.y))
            * Mat4::from_quat(Quat::from_rotation_x(self.tilt.to_radians()) * Quat::from_rotation_y(o.facing.to_radians()))
            * Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_translation(-model.anchor)
    }

    /// Every object's material overrides with the object's and the material's names, for messages.
    fn labeled_materials(&self) -> impl Iterator<Item = (String, &MaterialOverride)> {
        self.objects.iter().flat_map(|o| {
            let names = self.models[o.model].scene.materials.iter().map(move |m| format!("object '{}', material '{}'", o.name, m.name));
            names.zip(o.materials.iter())
        })
        .chain(self.particle_materials.iter().map(|m| ("particles".to_string(), m)))
    }

    /// The lights' (field) space back to world, for directions: what every object's field space
    /// turns (the translations left out).
    fn world_axes() -> Mat4 {
        Mat4::from_cols(glam::Vec4::X, glam::Vec4::Z, glam::Vec4::Y, glam::Vec4::W)
    }

    fn lights_to_world(&self) -> Mat4 {
        if self.camera_3d.is_some() { return Self::world_axes(); }
        let swap = Mat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        (swap * Mat4::from_quat(Quat::from_rotation_x(-self.tilt.to_radians()))).inverse()
    }

    /// World to field space around an object (see `lights`): its tilted frame back to the ground,
    /// its own up as height, its forward as down the field.
    fn field_space(&self, o: &Object) -> Mat4 {
        if self.camera_3d.is_some() { return Self::world_axes(); }
        let swap = Mat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        // swap * tilt, then the two translations folded in: every object every frame, one product.
        let mut m = swap * Mat4::from_quat(Quat::from_rotation_x(-self.tilt.to_radians()));
        m.w_axis = (m.transform_vector3(-Vec3::new(o.x, -o.y, o.y)) + Vec3::new(o.x, o.y, 0.0)).extend(1.0);
        m
    }

    /// The kind of shadows it draws: its own (`shadow_quality`) or the app's, `Off` without
    /// `shadows(true)`.
    fn quality(&self) -> super::ShadowQuality3D {
        if !self.shadows.on || render::debug_flag("noshadow") {
            return super::ShadowQuality3D::Off;
        }
        self.shadow_quality.unwrap_or_else(super::shadow_quality)
    }

    /// The object gets a blob shadow: every object under `Blob`, under `Maps` those set so
    /// (`set_blob_shadow`), none under `Off`.
    fn blobbed(&self, o: &Object) -> bool {
        match self.quality() {
            super::ShadowQuality3D::Off => false,
            super::ShadowQuality3D::Blob => true,
            super::ShadowQuality3D::Maps => o.blob,
        }
    }

    /// The shadows of these objects (`shadows`), all standing on the layer's one ground. `None`
    /// without objects.
    fn shadows_of(&self, objects: &[(u32, &Object)], size: ISize, view_proj: Mat4) -> Option<render::Shadows> {
        // Blob objects draw nothing into the maps: without any other caster there are none.
        if self.quality() != super::ShadowQuality3D::Maps || objects.iter().all(|(_, o)| self.blobbed(o)) {
            return None;
        }
        let (lo, hi) = self.ground_bounds(objects)?;
        let (_, o) = objects.first()?;
        let own = self.field_space(o).transform_vector3(Vec3::from(render::OWN_LIGHT));
        // A ground point (x, y) is where an object standing there has its foot: the world point
        // (x, -y, y); height goes along an object's tilted up.
        let ground_to_world = self.ground_to_world();
        let reach = (self.shadows.reach > 0.0).then_some((view_proj, self.shadows.reach));
        Some(render::shadows(&self.shaders.lights, own, (lo, hi), self.shadows.soft, self.shadows.samples, self.shadows.ground, ground_to_world, size, reach))
    }

    /// The box around these objects on the layer's ground (x across, y down the field, z height);
    /// `None` without objects.
    fn ground_bounds(&self, objects: &[(u32, &Object)]) -> Option<(Vec3, Vec3)> {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for (_, o) in objects {
            let (a, b) = super::moved_bounds(self.field_space(o) * self.placement(o), self.models[o.model].scene.bounds);
            lo = lo.min(a);
            hi = hi.max(b);
        }
        (!objects.is_empty()).then_some((lo, hi))
    }

    /// The blob shadows of these objects' blob casters (`set_blob_shadow`), on the ground the
    /// lowest object stands on: a disc as wide as an object's footprint, smaller and lighter as the
    /// object rises above it. Discs outside the view (`view_proj`) are left out.
    fn blobs_of(&self, objects: &[(u32, &Object)], view_proj: Mat4) -> Option<render::Blobs> {
        if self.shadows.ground <= 0.0 || !objects.iter().any(|(_, o)| self.blobbed(o)) {
            return None;
        }
        let bounds: Vec<(Vec3, Vec3, &Object)> = objects
            .iter()
            .map(|(_, o)| {
                let (a, b) = super::moved_bounds(self.field_space(o) * self.placement(o), self.models[o.model].scene.bounds);
                (a, b, *o)
            })
            .collect();
        let z = bounds.iter().map(|b| b.0.z).fold(f32::MAX, f32::min);
        let ground_to_world = self.ground_to_world();
        let planes = render::frustum(view_proj);
        let mut strip = Vec::new();
        // `blob13` flag: discs at 1.3 x the footprint in place of 1.6 (measurement, dense crowds).
        let wide = if render::debug_flag("blob13") { 1.3 } else { 1.6 };
        for (lo, hi, o) in bounds.iter().filter(|b| self.blobbed(b.2)) {
            // The footprint's width across (field y also holds the height an object leans toward the viewer).
            // ponytail: x extent only; a long model turned sideways gets a round disc of its depth.
            let r = (hi.x - lo.x) * 0.5;
            if r <= 0.0 {
                continue;
            }
            // Height over the ground, in disc radii: at two the shadow is gone.
            let up = ((lo.z - z) / (2.0 * r)).clamp(0.0, 1.0);
            // Under its foot: the field point it stands on (`field_space`).
            let (x, y) = if o.spatial.is_some() {
                ((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5)
            } else { (o.x, o.y) };
            let radius = r * wide * (1.0 - 0.4 * up);
            let at = ground_to_world.transform_point3(Vec3::new(x, y, z));
            if planes.iter().any(|p| p.truncate().dot(at) + p.w < -radius * 1.5) {
                continue;
            }
            render::push_blob(&mut strip, x, y, radius, self.shadows.ground * 1.6 * (1.0 - up));
        }
        Some(render::Blobs { strip, z, ground_to_world })
    }

    // Procedural assemblies have no clips. Walk only anchor ancestors instead
    // of allocating and evaluating every node separately for each attachment.
    fn anchor_pose(o: &Object, scene: &Scene, index: usize) -> Mat4 {
        if !scene.animations.is_empty() {
            return Self::model_pose(o, scene)[index];
        }
        let mut result = Mat4::IDENTITY;
        let mut next = Some(index);
        while let Some(i) = next {
            let n = &scene.nodes[i];
            let (mut t, mut r) = (n.translation, n.rotation);
            if let Some((_, xyz, rotation)) = o.offsets.iter().find(|entry| entry.0 == i) {
                t = xyz.unwrap_or(t);
                r = rotation.unwrap_or(r);
            }
            result = Mat4::from_scale_rotation_translation(n.scale, r, t) * result;
            next = n.parent;
        }
        result
    }

    fn model_pose(o: &Object, scene: &Scene) -> Vec<Mat4> {
        let mut locals = o.player.locals(scene);
        for &(i, position, rotation) in &o.offsets {
            if let Some(v) = position { locals[i].0 = v; }
            if let Some(q) = rotation { locals[i].1 = q; }
        }
        scene.world(&locals)
    }

    /// Every node's world matrix of an object, its place included.
    fn pose(&self, o: &Object) -> Vec<Mat4> {
        let scene = &self.models[o.model].scene;
        let place = self.placement(o);
        Self::model_pose(o, scene).into_iter().map(|m| place * m).collect()
    }

    /// A straight-on view of the layer in points (`size`), deep enough for any object.
    fn camera(&self, size: (f32, f32)) -> Mat4 {
        if let Some(camera) = self.camera_3d {
            return camera.view_proj(size.0 / size.1.max(0.001));
        }
        let depth = (size.0 + size.1) * 4.0 + 10_000.0;
        Mat4::orthographic_rh_gl(0.0, size.0, -size.1, 0.0, -depth, depth)
    }

    /// A movement slot moves surfaces and the layer has drawn on a GPU: picks wait for it.
    fn picks_on_gpu(&self) -> bool {
        self.gpu_ready.get() && self.shaders.moves(self.objects.iter().flat_map(|o| o.materials.iter()))
    }

    /// What is under this point (points from the corner): asked of the GPU (`picks_on_gpu`) or the CPU ray now.
    fn ask(&self, kind: PickKind, x: f32, y: f32, size: (f32, f32)) {
        let (fx, fy) = (x / size.0, y / size.1);
        if self.picks_on_gpu() {
            self.picks.ask(kind, fx, fy);
        } else {
            self.picks.answer(kind, if kind == PickKind::Release { None } else { self.hit(x, y, size) }, fx, fy);
        }
    }

    /// The nearest object surface under a point of the layer (points from its corner).
    fn hit(&self, x: f32, y: f32, size: (f32, f32)) -> Option<SceneHit> {
        let (from, dir) = scene::ray(self.camera(size), x / size.0, y / size.1);
        let mut best: Option<(f32, SceneHit)> = None;
        for o in self.objects.iter().filter(|o| self.effective_visibility(o)) {
            let scene = &self.models[o.model].scene;
            let hidden = vec![false; scene.nodes.len()];
            let Some(h) = scene.ray_hit(&o.player.morphs(scene), &self.pose(o), &hidden, &o.materials, from, dir) else { continue };
            if best.as_ref().is_none_or(|(d, _)| h.t < *d) {
                let (node, material) = (scene.nodes[h.node].name.clone(), scene.material_of(h.node, h.primitive));
                best = Some((h.t, SceneHit { object: o.name.clone(), node, material, normal: h.normal.to_array(), uv: h.uv }));
            }
        }
        best.map(|(_, hit)| hit)
    }
}

/// One frame: the objects' animations advance, then the app hears what happened.
fn tick(id: ControlId, time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let off_screen = cx.visible_rect(id).is_empty();
    cx.with_control::<SkiaScene3D, _>(id, state, |me, state, cx| {
        let layer = me.control_mut();
        let delta = layer.last_ms.map_or(0.0, |last| ((time_ms - last) / 1000.0) as f32);
        layer.last_ms = Some(time_ms);
        layer.off_screen = off_screen;
        if !off_screen {
            layer.advance(delta);
            if layer.shaders_animate() {
                layer.shaders.time = cx.shader_time(time_ms);
            }
        }
        for (kind, hit) in layer.picks.take() {
            // Only the touched object's slots see the pointer.
            let at = hit.as_ref().map(|h| (layer.shaders.mouse_at(h.uv), h.object.clone()));
            match (kind, hit, at) {
                (PickKind::Tap, Some(hit), _) => layer.events.push(Event::Tapped(hit)),
                (PickKind::Press, _, Some(([x, y], name))) => {
                    if let Some(i) = layer.place(&name) {
                        layer.objects[i].mouse = [x, y, x, y];
                        layer.pressed = Some(name);
                    }
                }
                (PickKind::Move, _, Some(([x, y], name))) if layer.pressed.as_ref() == Some(&name) => {
                    if let Some(i) = layer.place(&name) {
                        layer.objects[i].mouse[..2].copy_from_slice(&[x, y]);
                    }
                }
                (PickKind::Release, ..) => {
                    if let Some(name) = layer.pressed.take()
                        && let Some(i) = layer.place(&name)
                    {
                        layer.objects[i].mouse[2..].copy_from_slice(&[0.0, 0.0]);
                    }
                }
                _ => {}
            }
        }
        let events = std::mem::take(&mut layer.events);
        let mut touched = false;
        for event in events {
            match event {
                Event::Ended(object, animation) => {
                    if let Some(mut handler) = me.control_mut().on_ended.take() {
                        handler(me, state, cx, &object, &animation);
                        me.control_mut().on_ended.get_or_insert(handler);
                        touched = true;
                    }
                }
                Event::Tapped(hit) => {
                    if let Some(mut handler) = me.control_mut().on_tapped.take() {
                        handler(me, state, cx, &hit);
                        me.control_mut().on_tapped.get_or_insert(handler);
                        touched = true;
                    }
                }
            }
        }
        let layer = me.control_mut();
        let keep = layer.wants_frames();
        layer.ticking = keep;
        redraw(me, Dirty::DRAW);
        FrameTick { keep, state_touched: touched }
    })
    .unwrap_or_default()
}

impl Control for SkiaScene3D {
    fn on_props_changed(&mut self, cx: &mut Cx) {
        render::start_program();
        if self.waker.is_none() {
            let waker = cx.waker();
            super::follow_antialias(self.id, &waker);
            self.waker = Some(waker);
        }
        // A new kind of shadows (its own or the app's, `set_shadow_quality`) draws again.
        if self.drawn_quality.replace(self.quality()) != self.quality() {
            self.last.stale();
        }
        self.load_urls(cx);
        self.update_ticking(cx);
        self.follow_lights(cx);
    }

    fn on_lights_changed(&mut self, cx: &mut Cx) {
        self.follow_lights(cx);
    }

    fn arrange(&mut self, cx: &mut LayoutCx) {
        // A scroll moving it back into view starts its time again.
        cx.track_viewport();
        if self.off_screen && !cx.visible_rect().is_empty() {
            self.off_screen = false;
            self.update_ticking(&mut cx.cx());
        }
        // Laid out and not drawn yet: it renders ahead once it is near the screen.
        // Programs of slots or lights set since are built after a frame too (see `idle_gpu`).
        let maps = if self.quality() == super::ShadowQuality3D::Maps { render::shadow_variant(render::shadow_maps(&self.shaders.lights), render::shadow_grid(self.shadows.samples)) } else { 0 };
        self.shaders.set_variants(self.models.iter().any(|m| !m.scene.skins.is_empty()), maps, self.objects.iter().any(|o| self.blobbed(o)), self.mirror_floor.is_some());
        if !self.prefetch_queued && (!self.gpu_ready.get() || self.shaders.in_use(self.objects.iter().flat_map(|o| o.materials.iter())) || self.environment.as_ref().is_some_and(|e| e.image.stepping()) || self.models.iter().any(|m| m.scene.lods.stepping())) {
            self.prefetch_queued = true;
            cx.request_idle_gpu();
        }
    }

    fn idle_gpu(&mut self, cx: &mut IdleGpuCx) -> IdleGpu {
        // An environment read between frames (the browser): a step in the time left of this one.
        if self.environment.as_ref().is_some_and(|e| e.image.step((drawnui::FRAME_BUDGET_MS - cx.frame_ms).max(2.0))) {
            return IdleGpu::Later;
        }
        // Levels of detail made between frames (the browser): a primitive at a time.
        if self.models.iter().any(|m| m.scene.lods.step(drawnui::FRAME_BUDGET_MS - cx.frame_ms)) {
            return IdleGpu::Later;
        }
        // The slots' programs first, after the first frames (see `SkiaModel3D::idle_gpu`).
        if self.shaders.prepare(cx.gpu, self.labeled_materials()) {
            return IdleGpu::Later;
        }
        // A frame that left objects out because their programs were still building is drawn
        // again once they are. The draw after the invalidation can find them building still â€” on
        // a phone a program takes longer than one frame â€” so the control stays in the idle loop
        // until a frame leaves nothing out. Without this a still model that was left out twice
        // was never asked for again, and stood empty until something else redrew it.
        if self.left_out.take() {
            if let Some(waker) = &self.waker {
                self.last.stale();
                waker.invalidate(self.id, Dirty::DRAW);
            }
            return IdleGpu::Later;
        }
        if self.gpu_ready.get() {
            // Slots or lights set later (an object added, a material given a slot) are built
            // after a frame too: such a control keeps being asked.
            if self.shaders.in_use(self.objects.iter().flat_map(|o| o.materials.iter())) {
                return IdleGpu::Wait;
            }
            self.prefetch_queued = false;
            return IdleGpu::Done;
        }
        if self.objects.is_empty() || !super::prefetch_near(cx) {
            return IdleGpu::Wait;
        }
        let (size, scale) = super::drawn_at(ISize::new(cx.rect.width().round() as i32, cx.rect.height().round() as i32), cx.scale, self.pixel_ratio);
        if !cx.fits(super::prefetch_cost_ms(size)) {
            return IdleGpu::Later;
        }
        self.prefetch_queued = false;
        if self.image(cx.gpu, size, scale).is_some() { IdleGpu::Worked } else { IdleGpu::Done }
    }

    fn on_gesture(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        // Hit-tested for the app (taps) and for slots reading `iMouse` (the press, drag and release).
        let reads_mouse = self.shaders.reads_mouse(self.objects.iter().flat_map(|o| o.materials.iter()));
        if self.on_tapped.is_none() && !reads_mouse {
            return Handled::No;
        }
        let (rect, scale) = (cx.base().rect, cx.base().scale.max(0.1));
        let size = (rect.width() / scale, rect.height() / scale);
        let (x, y) = ((cx.point.x - rect.left) / scale, (cx.point.y - rect.top) / scale);
        let pointer = match gesture.kind {
            GestureKind::Down => Some(PickKind::Press),
            GestureKind::Panning => Some(PickKind::Move),
            GestureKind::Up => Some(PickKind::Release),
            _ => None,
        };
        if let Some(kind) = pointer.filter(|_| reads_mouse) {
            self.ask(kind, x, y, size);
            self.update_ticking(&mut cx.cx());
        }
        match gesture.kind {
            GestureKind::Tapped if self.on_tapped.is_some() => {
                // Drawn on a GPU before: a host without one keeps the CPU ray.
                if self.picks_on_gpu() {
                    // Picked after the next frame, where the movement slots drew the surfaces.
                    self.picks.ask(PickKind::Tap, x / size.0, y / size.1);
                    self.update_ticking(&mut cx.cx());
                    return Handled::Tapped;
                }
                match self.hit(x, y, size) {
                    Some(hit) => {
                        self.events.push(Event::Tapped(hit));
                        self.update_ticking(&mut cx.cx());
                        Handled::Tapped
                    }
                    None => Handled::No,
                }
            }
            _ => Handled::No,
        }
    }

    fn paint(&self, cx: &mut PaintCx) {
        let rect = cx.rect;
        let size = ISize::new(rect.width().round() as i32, rect.height().round() as i32);
        let (canvas, scale) = (cx.canvas, cx.scale);
        let Some(gpu) = cx.gpu() else { return };
        let (drawn, drawn_scale) = super::drawn_at(size, scale, self.pixel_ratio);
        let Some(image) = self.image(gpu, drawn, drawn_scale) else { return };
        // At another pixel ratio the frame is scaled to the control, smoothly (as a browser scales a canvas).
        let sampling = if drawn == size { SamplingOptions::default() } else { SamplingOptions::new(drawnui::skia::FilterMode::Linear, drawnui::skia::MipmapMode::None) };
        canvas.draw_image_rect_with_sampling_options(&image, None, Rect::from_xywh(rect.left, rect.top, size.width as f32, size.height as f32), sampling, &Paint::default());
    }
}

/// Marks the layer for a new frame; a frame that draws it again renders it (`LastImage`).
fn redraw(me: &mut Mut<'_, SkiaScene3D>, dirty: Dirty) {
    if dirty.contains(Dirty::DRAW) {
        me.last.stale();
    }
    me.mark(dirty);
}

impl SkiaScene3D {
    /// The visible objects at `size` pixels: the last render again while nothing it draws changed.
    fn image(&self, gpu: &mut Gpu, size: ISize, scale: f32) -> Option<drawnui::skia::Image> {
        // The environment read since the last render (its reader woke this control).
        if self.env_waiting.get() && self.environment.as_ref().is_some_and(|e| e.image.ready() || e.image.failed()) {
            self.last.stale();
        }
        self.last.get(gpu, size, scale, super::antialias_samples(self.antialias, self.bloom.is_some() || self.depth_of_field.is_some() || (self.post_shader.is_some() || self.post_chain.is_some()) || self.motion_blur.is_some() || self.ambient_occlusion.is_some() || self.light_shafts.is_some()), |gpu| self.render(gpu, size, scale))
    }

    /// The visible objects at `size` pixels, into its own target: on screen and ahead (`idle_gpu`).
    fn render(&self, gpu: &mut Gpu, size: ISize, scale: f32) -> Option<drawnui::skia::Image> {
        if size.width <= 0 || size.height <= 0 || (self.objects.is_empty() && self.particles.is_none()) {
            return None;
        }
        let scale = scale.max(0.1);
        let view_proj = self.camera((size.width as f32 / scale, size.height as f32 / scale));
        // With their place in `objects`: picks are answered frames later, by that key.
        let visible: Vec<(u32, &Object)> = self.objects.iter().enumerate().filter(|(_, o)| self.effective_visibility(o)).map(|(i, o)| (i as u32, o)).collect();
        let poses: Vec<Vec<Mat4>> = visible.iter().map(|(_, o)| self.pose(o)).collect();
        let hidden: Vec<Vec<bool>> = visible.iter().map(|(_, o)| vec![false; self.models[o.model].scene.nodes.len()]).collect();
        // Motion blur: where each object was the frame before, if it was there (same place, same model).
        let before = self.motion_blur.and_then(|_| self.before.borrow_mut().take());
        let was = |key: u32, model: usize| before.as_ref().and_then(|(_, b)| b.iter().find(|(k, m, _)| *k == key && *m == model)).map(|b| &b.2[..]);
        let mut items: Vec<render::Item> = visible
            .iter()
            .zip(&poses)
            .zip(&hidden)
            .map(|((&(key, o), pose), hidden)| render::Item { scene: &self.models[o.model].scene, pose, before: was(key, o.model), hidden, materials: &o.materials, field: self.field_space(o), mouse: o.mouse, key, casts: !self.blobbed(o), morphs: o.player.morphs(&self.models[o.model].scene), skinned: Default::default() })
            .collect();
        let moved = before.as_ref().is_some_and(|(vp, _)| *vp != view_proj) || items.iter().any(|i| i.before.is_some_and(|b| b != i.pose));
        // Taps and the pointer on moved surfaces: picked on the GPU after this frame, where they were drawn.
        let pick = self.picks.next((size.width as f32, size.height as f32));
        let shown = self.last.shown.borrow();
        let shadows = self.shadows_of(&visible, size, view_proj);
        let (environment, waiting) = render::Env::of(self.environment.as_ref(), &self.env_read, self.id, self.waker.as_ref());
        self.env_waiting.set(waiting);
        let (outline_target, width, color) = self.outline_style();
        let mut style = render::Style { shown: &shown, fragment: None, look: self.look, tone: self.tone, fog: self.fog, bloom: self.bloom, motion_blur: self.motion_blur, ambient_occlusion: self.ambient_occlusion.map(|a| (a, a.radius * (size.width as f32).hypot(size.height as f32) / scale)), light_shafts: self.light_shafts.map(|s| render::shafts_of(s, &self.shaders.lights, self.lights_to_world(), view_proj)), depth_of_field: self.depth_of_field, post_shader: self.post_shader.as_deref(), post_chain: self.post_chain.as_ref(), mirror: self.mirror_floor.and_then(|m| self.ground_bounds(&visible).map(|b| render::mirror_of(m, b, self.ground_to_world()))), environment, before: before.as_ref().map(|b| b.0), outline_target, outline: width * scale, outline_color: super::outline_color(color), samples: super::antialias(self.antialias, self.bloom.is_some() || self.depth_of_field.is_some() || (self.post_shader.is_some() || self.post_chain.is_some()) || self.motion_blur.is_some() || self.ambient_occlusion.is_some() || self.light_shafts.is_some()), shaders: self.shaders.inputs(), pick, shadows, lod: self.lod, blobs: self.blobs_of(&visible, view_proj) };
        // An environment lights from all around in place of the lights' sky.
        let sky_off = style.environment.as_ref().map(|_| render::without_sky(&style.shaders));
        if let Some((uniforms, lights)) = &sky_off {
            (style.shaders.uniforms, style.shaders.lights) = (uniforms, lights);
        }
        let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
        let mut built = self.built_particles.borrow_mut();
        let mut uniforms = self.particle_uniforms.borrow_mut();
        if let Some(p) = &self.particles {
            // Snow or rain over the field: x across, y the height over the ground, z down the field
            // (points). By default from a height of half the layer, over every ground point that
            // shows, those whose fall ends past the bottom edge included.
            let ground = self.ground_to_world();
            let height = h * 0.5 / 1.25;
            let bounds = (Vec3::ZERO, Vec3::new(w, height, h + height * 1.25 * self.tilt.to_radians().cos()));
            // x, height, ground y to the world; the lights' space is the ground's (x, y, height)
            let swap = Mat4::from_cols(glam::Vec4::X, glam::Vec4::Z, glam::Vec4::Y, glam::Vec4::W);
            super::particles::build_sets(&mut built, p, |_| bounds, |b| {
                b.pose.iter_mut().for_each(|m| *m = ground * swap);
                b.face(view_proj);
            });
            style.shaders.uniforms = super::particles::merged_uniforms(&mut uniforms, &self.shaders.uniforms, &built);
            let field = ground.inverse();
            items.extend(built.iter().map(|b| render::Item { scene: &b.scene, pose: &b.pose, before: None, hidden: &b.hidden, materials: &b.materials, field, mouse: [0.0; 4], key: super::PARTICLES, casts: true, morphs: Default::default(), skinned: Default::default() }));
        }
        let (image, late) = render::draw_looks(&mut self.target.borrow_mut(), gpu, &mut items, |key| self.objects.get(key as usize).map(|o| &o.materials), &style, view_proj, size);
        self.picks.after_draw(
            pick.is_some(),
            (size.width as f32, size.height as f32),
            // ponytail: an object removed or added at a lower place between a pick and its answer
            // (a frame or two) shifts the key; key by a per-object id if games do that mid-tap.
            |p| {
                let o = self.objects.get(p.item as usize)?;
                let scene = &self.models[o.model].scene;
                Some(SceneHit { object: o.name.clone(), node: scene.nodes.get(p.node)?.name.clone(), material: scene.material_of(p.node, p.primitive), normal: p.normal, uv: p.uv })
            },
            // No GPU pick here: the CPU ray, where the surfaces were before moving.
            |fx, fy| self.hit(fx * w, fy * h, (w, h)),
        );
        self.shaders.drawn(self.labeled_materials());
        drop(items);
        if self.motion_blur.is_some() {
            *self.before.borrow_mut() = Some((view_proj, visible.iter().zip(poses).map(|(&(key, o), p)| (key, o.model, p)).collect()));
            // A move blurred this frame: one more once it stops, so the still image is sharp.
            if moved {
                self.last.stale();
                if let Some(waker) = &self.waker {
                    waker.invalidate(self.id, Dirty::DRAW);
                }
            }
        } else {
            self.before.borrow_mut().take();
        }
        if image.is_none() && !render::kept() {
            if render::pending()
                && let Some(waker) = &self.waker
            {
                waker.invalidate(self.id, Dirty::DRAW);
            }
            return None;
        }
        self.left_out.set(late || render::waiting() || render::kept());
        // Left out with no idle pass queued (the program was asked for by a change that drew
        // without a layout, such as the mirror floor turned on): draw again next frame, until
        // the programs are in.
        if self.left_out.get()
            && !self.prefetch_queued
            && let Some(waker) = &self.waker
        {
            self.last.stale();
            waker.invalidate(self.id, Dirty::DRAW);
        }
        if image.is_some() {
            self.gpu_ready.set(true);
        }
        image
    }
}

/// Building a `SkiaScene3D` (`use drawnui_add3d::prelude::*`).
pub trait Scene3DBuild: Sized {
    /// Perspective camera in world units, Y up. Use add_xyz for model-space origins.
    fn camera(self, camera: super::Camera3D) -> Self;
    /// A model objects can be made of, by name, from the bytes of a `.glb`. The same bytes used by
    /// other layers or `SkiaModel3D` controls are read once.
    fn model(self, name: impl Into<String>, glb: &[u8]) -> Self;
    /// Register a decoded glTF asset, sharing meshes and textures.
    fn model_asset(self, name: impl Into<String>, asset: &super::GltfAsset3D) -> Self;


    /// A model from a url (the browser fetches it; desktop reads it as a file path), named as with
    /// `model`. `add` places objects of it once it is loaded; until then `add` returns false.
    fn model_url(self, name: impl Into<String>, url: impl Into<String>) -> Self;

    /// A model made in code (`Model3D`) objects can be made of, by name.
    fn model_from(self, name: impl Into<String>, model: &super::Model3D) -> Self;

    /// How objects are drawn: `Look::Lit` (default), `Look::Toon` or `Look::Flat`.
    fn look(self, look: super::Look) -> Self;

    /// An outline around every shape, `width` points, like an illustration's stroke.
    fn outline(self, width: f32, color: Color) -> Self;

    /// Smooth edges for this layer only, on or off (see `Model3DBuild::antialias`).
    fn antialias(self, on: bool) -> Self;

    /// Shadows (off by default): objects shadow each other and, with `ground_shadow`, the ground
    /// they stand on, from the look's own light or the app's first directional light and first
    /// spot (see `Model3DBuild::shadows`).
    fn shadows(self, on: bool) -> Self;

    /// Levels of detail (on by default): far from the camera a surface draws a simpler version of
    /// itself, made when its model loads, whose difference stays under a pixel on screen; shadows
    /// draw a simpler one as long as it stays clear of the surface. Skinned meshes always draw in full. Off: every surface in full.
    fn lod(self, on: bool) -> Self;

    /// Pixels per point the 3D frame is drawn at (`None`, the default: every pixel the control
    /// covers on screen), as three.js's `setPixelRatio`: the frame and its glow and blur passes
    /// are drawn at the control's size in points times the ratio, then scaled to the control with
    /// a bilinear filter. Fewer pixels are the main saving of 3D on phones: cap it as three.js apps
    /// do, `Some(density.min(1.5))`. The ratio counts the control's own points, before any scale
    /// of its parents: inside a parent drawn at a third of its size on a 3x screen, `None` draws
    /// about one pixel per point and 2.0 four times the pixels that show.
    fn pixel_ratio(self, ratio: Option<f32>) -> Self;

    /// The kind of shadows it draws with `shadows(true)`, in place of the app's
    /// (`set_shadow_quality`: blob shadows on phones, shadow maps elsewhere by default).
    fn shadow_quality(self, level: super::ShadowQuality3D) -> Self;

    /// Snow or rain over the field: see `Particles3D` (units: points; x across, y the height
    /// over the ground, z down the field).
    fn particles(self, particles: super::Particles3D) -> Self;

    /// How dark full shadows on the ground are, 0 (none) to 1; 0.35 by default. The ground shows
    /// nothing but shadows: the 2D field under the layer stays as it is.
    fn ground_shadow(self, darkness: f32) -> Self;

    /// Shadow edges, 0 (hard) to 1 (very soft); 0.5 by default.
    fn shadow_softness(self, softness: f32) -> Self;

    /// Taps of the soft shadow filter per pixel: 1 (hard edge), 4, 9 or 16 (softest); other numbers
    /// take the nearest. By default the platform's: 4 on Android, iPhone, iPad and Mac, 16 elsewhere.
    fn shadow_samples(self, samples: u8) -> Self;

    /// How far from the camera the sun's shadows go, in points (0, the default = every object):
    /// for a big field seen from close, the sun's shadow map covers only what the camera sees up
    /// to `distance`, so those shadows are sharper and objects past it cast none (see
    /// `Model3DBuild::shadow_reach`).
    fn shadow_reach(self, distance: f32) -> Self;

    /// How lit colors become screen colors (see `Model3DBuild::tone_mapping`).
    fn tone_mapping(self, mapping: super::ToneMapping) -> Self;

    /// How bright the lit image is before tone mapping, 1 by default.
    fn exposure(self, exposure: f32) -> Self;

    /// Distance fog toward a color (see `Model3DBuild::fog`).
    fn fog(self, fog: super::Fog) -> Self;

    /// A glow around the bright parts of the image (see `Model3DBuild::bloom`).
    fn bloom(self, bloom: super::Bloom) -> Self;
    /// SkSL half4 post(float2 uv, half4 color) on GL/WebGL2. Check dui_depth(uv) for
    /// background before reading dui_world(uv). UV origin is bottom left.
    fn post_shader(self, sksl: &str) -> Self;
    /// Replace custom post shader with ordered SkSL passes (GL/WebGL2).
    fn post_chain(self, chain: crate::PostChain3D) -> Self;
    /// Optional lens blur on GL/WebGL2, using scene distances.
    fn depth_of_field(self, depth_of_field: super::DepthOfField) -> Self;

    /// Motion blur on what moves between frames (see `Model3DBuild::motion_blur`).
    fn motion_blur(self, blur: super::MotionBlur) -> Self;

    /// Shade in creases, corners and under objects (see `Model3DBuild::ambient_occlusion`).
    fn ambient_occlusion(self, ao: super::AmbientOcclusion) -> Self;

    /// The sun's light streaming between objects (see `Model3DBuild::light_shafts`).
    fn light_shafts(self, shafts: super::LightShafts) -> Self;

    /// The objects reflected in a glossy floor under them, on the ground the lowest one stands on
    /// (`None` by default): see `MirrorFloor`.
    fn mirror_floor(self, mirror: super::MirrorFloor) -> Self;

    /// Light and reflections from an HDR panorama (`None` by default): see `Environment`.
    fn environment(self, environment: super::Environment) -> Self;

    /// Forward tilt of every object, degrees (15 by default): how much of its top the player sees.
    fn tilt(self, degrees: f32) -> Self;

    /// SkSL slots of every object, and their inputs: see `Model3DBuild::glow_shader` and the
    /// slots after it.
    fn glow_shader(self, sksl: impl Into<String>) -> Self;
    fn color_shader(self, sksl: impl Into<String>) -> Self;
    fn normal_shader(self, sksl: impl Into<String>) -> Self;
    fn movement_shader(self, sksl: impl Into<String>) -> Self;
    fn alpha_shader(self, sksl: impl Into<String>) -> Self;
    fn shader_size(self, width: f32, height: f32) -> Self;
    fn shader_uniform(self, name: &str, values: &[f32]) -> Self;
    fn shader_image(self, name: &str, image: super::Texture3D) -> Self;

    /// Lit by the app's lights in field space: the layer's points, x right, y down the field, z =
    /// height (see `Model3DBuild::lights`).
    fn lights(self, lights: &[super::Light]) -> Self;

    /// Lit by the app's lights set with `Cx::set_lights`, followed whenever the app sets them again
    /// (see `Model3DBuild::app_lights`).
    fn app_lights(self, on: bool) -> Self;

    /// Runs when an object's animation played with `play_once` or `hold` ended: the object's name
    /// and the animation's.
    fn on_animation_ended<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaScene3D>, &mut S, &mut Cx<'_>, &str, &str) + 'static) -> Self;

    /// Runs when a tap lands on an object (the nearest one under the finger), with what it hit. Taps
    /// on empty field fall through to what is behind the layer.
    fn on_tapped_3d<S: Any>(self, f: impl FnMut(&mut Mut<'_, SkiaScene3D>, &mut S, &mut Cx<'_>, &SceneHit) + 'static) -> Self;
}

impl Scene3DBuild for Build<SkiaScene3D> {
    fn camera(mut self, camera: super::Camera3D) -> Self {
        self.control_mut().camera_3d = Some(camera);
        self
    }
    fn model(mut self, name: impl Into<String>, glb: &[u8]) -> Self {
        self.control_mut().add_model(name.into(), scene::shared(glb));
        self
    }

    fn model_url(mut self, name: impl Into<String>, url: impl Into<String>) -> Self {
        self.control_mut().urls.push((name.into(), url.into()));
        self
    }
    /// Register a decoded glTF asset, sharing meshes and textures.
    fn model_asset(mut self, name: impl Into<String>, asset: &super::GltfAsset3D) -> Self {
        self.control_mut().add_model(name.into(), Ok(asset.0.clone()));
        self
    }


    fn model_from(mut self, name: impl Into<String>, model: &super::Model3D) -> Self {
        self.control_mut().add_model(name.into(), Ok(Rc::new(model.to_scene())));
        self
    }

    fn look(mut self, look: super::Look) -> Self {
        self.control_mut().look = look;
        self
    }

    fn outline(mut self, width: f32, color: Color) -> Self {
        self.control_mut().outline = (width.max(0.0), color);
        self
    }

    fn antialias(mut self, on: bool) -> Self {
        self.control_mut().antialias = Some(on);
        self
    }

    fn shadows(mut self, on: bool) -> Self {
        self.control_mut().shadows.on = on;
        self
    }

    fn lod(mut self, on: bool) -> Self {
        self.control_mut().lod = on;
        self
    }

    fn pixel_ratio(mut self, ratio: Option<f32>) -> Self {
        self.control_mut().pixel_ratio = ratio;
        self
    }

    fn shadow_quality(mut self, level: super::ShadowQuality3D) -> Self {
        self.control_mut().shadow_quality = Some(level);
        self
    }

    fn particles(mut self, particles: super::Particles3D) -> Self {
        self.control_mut().set_particles(Some(particles));
        self
    }

    fn ground_shadow(mut self, darkness: f32) -> Self {
        self.control_mut().shadows.ground = darkness.clamp(0.0, 1.0);
        self
    }

    fn shadow_softness(mut self, softness: f32) -> Self {
        self.control_mut().shadows.soft = softness.clamp(0.0, 1.0);
        self
    }

    fn shadow_samples(mut self, samples: u8) -> Self {
        self.control_mut().shadows.samples = Some(super::shadow_samples_of(samples));
        self
    }

    fn shadow_reach(mut self, distance: f32) -> Self {
        self.control_mut().shadows.reach = distance.max(0.0);
        self
    }

    fn tone_mapping(mut self, mapping: super::ToneMapping) -> Self {
        self.control_mut().tone.0 = mapping;
        self
    }

    fn exposure(mut self, exposure: f32) -> Self {
        self.control_mut().tone.1 = exposure.max(0.0);
        self
    }

    fn fog(mut self, fog: super::Fog) -> Self {
        self.control_mut().fog = fog;
        self
    }

    fn bloom(mut self, bloom: super::Bloom) -> Self {
        self.control_mut().bloom = Some(bloom);
        self
    }

    fn post_chain(mut self, chain: crate::PostChain3D) -> Self {
        self.control_mut().post_shader = None;
        self.control_mut().post_chain = Some(chain);
        self
    }

    fn post_shader(mut self, sksl: &str) -> Self {
        self.control_mut().post_chain = None;
        self.control_mut().post_shader = (!sksl.trim().is_empty()).then(|| sksl.to_owned());
        self
    }

    fn depth_of_field(mut self, depth_of_field: super::DepthOfField) -> Self {
        self.control_mut().depth_of_field = Some(depth_of_field);
        self
    }

    fn motion_blur(mut self, blur: super::MotionBlur) -> Self {
        self.control_mut().motion_blur = Some(blur);
        self
    }

    fn ambient_occlusion(mut self, ao: super::AmbientOcclusion) -> Self {
        self.control_mut().ambient_occlusion = Some(ao);
        self
    }

    fn light_shafts(mut self, shafts: super::LightShafts) -> Self {
        self.control_mut().light_shafts = Some(shafts);
        self
    }

    fn mirror_floor(mut self, mirror: super::MirrorFloor) -> Self {
        self.control_mut().mirror_floor = Some(mirror);
        self
    }

    fn environment(mut self, environment: super::Environment) -> Self {
        self.control_mut().environment = Some(environment);
        self
    }

    fn tilt(mut self, degrees: f32) -> Self {
        self.control_mut().tilt = degrees;
        self
    }

    fn glow_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Glow, sksl.into())
    }

    fn color_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Color, sksl.into())
    }

    fn normal_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Normal, sksl.into())
    }

    fn movement_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Movement, sksl.into())
    }

    fn alpha_shader(self, sksl: impl Into<String>) -> Self {
        with_slot(self, Slot::Alpha, sksl.into())
    }

    fn shader_size(mut self, width: f32, height: f32) -> Self {
        self.control_mut().shaders.size = (width, height);
        self
    }

    fn shader_uniform(mut self, name: &str, values: &[f32]) -> Self {
        self.control_mut().shaders.set_uniform(name, values);
        self
    }

    fn shader_image(mut self, name: &str, image: super::Texture3D) -> Self {
        self.control_mut().shaders.set_image(name, Some(image));
        self
    }

    fn lights(mut self, lights: &[super::Light]) -> Self {
        self.control_mut().shaders.set_lights(lights);
        self
    }

    fn app_lights(mut self, on: bool) -> Self {
        self.control_mut().app_lights = on.then_some(u64::MAX);
        self
    }

    fn on_animation_ended<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaScene3D>, &mut S, &mut Cx<'_>, &str, &str) + 'static) -> Self {
        self.control_mut().on_ended = Some(Box::new(move |me, state, cx, object, animation| f(me, downcast_state::<S>(state), cx, object, animation)));
        self
    }

    fn on_tapped_3d<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaScene3D>, &mut S, &mut Cx<'_>, &SceneHit) + 'static) -> Self {
        self.control_mut().on_tapped = Some(Box::new(move |me, state, cx, hit| f(me, downcast_state::<S>(state), cx, hit)));
        self
    }
}

/// Driving a `SkiaScene3D` from handlers (`cx.get_mut(handle)`), `use drawnui_add3d::prelude::*`.
pub trait Scene3DSet {
    /// Override a node after clip evaluation. None uses authored or animated value.
    fn set_node_pose(&mut self, object: &str, node: &str, xyz: Option<[f32; 3]>, degrees: Option<[f32; 3]>) -> bool;
    /// Directional material highlights. Strength 0..1, rotation in radians.
    fn set_material_anisotropy(&mut self, name: &str, material: &str, value: Option<(f32, f32)>) -> bool;
    /// Override thin transmission (amount, index of refraction, world thickness). None restores model defaults.
    fn set_material_transmission(&mut self, name: &str, material: &str, value: Option<(f32, f32, f32)>) -> bool;
    /// None restores orthographic field projection. Objects keep their transforms.
    fn set_camera(&mut self, camera: Option<super::Camera3D>);
    /// Create an independent model instance in world units, with its authored origin.
    fn add_xyz(&mut self, name: &str, model: &str, position: [f32; 3]) -> bool;
    /// Position, XYZ Euler degrees, scale relative to parent or world. Reject invalid transforms.
    fn set_transform(&mut self, name: &str, position: [f32; 3], degrees: [f32; 3], scale: [f32; 3]) -> bool;
    /// Interpret child's local transform relative to parent origin or named node. Reject cycles.
    fn attach(&mut self, child: &str, parent: &str, node: Option<&str>) -> bool;
    /// Preserve world placement. Removing or replacing a parent also detaches its children.
    fn detach(&mut self, child: &str) -> bool;
    /// Scalar clear coat on one material of one object, independent of other instances.
    fn set_material_clearcoat(&mut self, name: &str, material: &str, coat: Option<(f32, f32)>) -> bool;
    /// How objects are drawn from now on (see `Scene3DBuild::look`); objects and their places stay.
    fn set_look(&mut self, look: super::Look);

    /// An outline around every shape, `width` points (0 = none), from now on.
    fn set_outline(&mut self, width: f32, color: Color);
    /// Limit outline to one opaque object or named mesh node. Invalid names preserve selection.
    /// With None restore scene-wide outline. Uses depth-tested backfaces, not a screen-space mask.
    fn set_selection_outline(&mut self, target: Option<(&str, Option<&str>)>, width: f32, color: Color) -> bool;

    /// Shadows on or off from now on (see `Scene3DBuild::shadows`): for a graphics setting.
    fn set_shadows(&mut self, on: bool);

    /// How far from the camera the sun's shadows go from now on (see `Scene3DBuild::shadow_reach`).
    fn set_shadow_reach(&mut self, distance: f32);

    /// Levels of detail on or off from now on (see `Scene3DBuild::lod`).
    fn set_lod(&mut self, on: bool);

    /// The pixels per point the 3D frame is drawn at from now on (see `Scene3DBuild::pixel_ratio`).
    fn set_pixel_ratio(&mut self, ratio: Option<f32>);

    /// The glow around bright parts from now on (`None` = none): see `Bloom`.
    fn set_bloom(&mut self, bloom: Option<super::Bloom>);
    /// Replace or clear final scene shader. Animate parameters through set_shader_uniform.
    fn set_post_shader(&mut self, sksl: Option<&str>);
    /// Replace custom post processing. None clears single shaders and chains.
    fn set_post_chain(&mut self, chain: Option<crate::PostChain3D>);
    /// Optional lens blur on GL/WebGL2, using scene distances.
    fn set_depth_of_field(&mut self, depth_of_field: Option<super::DepthOfField>);

    /// Motion blur from now on (`None` = none): see `MotionBlur`.
    fn set_motion_blur(&mut self, blur: Option<super::MotionBlur>);

    /// Ambient occlusion from now on (`None` = none): see `AmbientOcclusion`.
    fn set_ambient_occlusion(&mut self, ao: Option<super::AmbientOcclusion>);

    /// Light shafts from now on (`None` = none): see `LightShafts`.
    fn set_light_shafts(&mut self, shafts: Option<super::LightShafts>);

    /// The mirror floor from now on (`None` = none): see `MirrorFloor`.
    fn set_mirror_floor(&mut self, mirror: Option<super::MirrorFloor>);

    /// The environment from now on (`None` = the sky of the lights): see `Environment`.
    fn set_environment(&mut self, environment: Option<super::Environment>);

    /// Snow or rain over the field (`None` = none): see `Particles3D`.
    fn set_particles(&mut self, particles: Option<super::Particles3D>);

    /// Places an object made of `model` (a name given to `model`), standing at (x, y) of the layer
    /// in points, `size` points tall; it loops its model's first animation. The same name replaces
    /// an object. False when there is no such model.
    fn add(&mut self, name: &str, model: &str, x: f32, y: f32, size: f32) -> bool;

    /// Removes an object; false when there is none such.
    fn remove(&mut self, name: &str) -> bool;

    /// Removes every object.
    fn clear(&mut self);

    /// Moves an object: where it stands, in the layer's points.
    fn set_position(&mut self, name: &str, x: f32, y: f32) -> bool;

    /// Turns an object around its vertical axis, degrees (0 = facing the player, 90 = to the right).
    fn set_facing(&mut self, name: &str, degrees: f32) -> bool;

    /// A blob shadow for one object under `ShadowQuality3D::Maps` (with `shadows` on): a soft dark
    /// disc on the ground under it, smaller and lighter as it rises, in place of its shadow from
    /// the lights. Under `Blob` every object has one, under `Off` none.
    fn set_blob_shadow(&mut self, name: &str, on: bool) -> bool;

    /// An object's height in points.
    fn set_size(&mut self, name: &str, size: f32) -> bool;

    /// Shows or hides an object (a hidden one asks for no frames).
    fn set_visible(&mut self, name: &str, visible: bool) -> bool;

    /// Loops an object's animation by name, blending into it.
    fn play(&mut self, name: &str, animation: &str) -> bool;

    /// Plays an object's animation once, then back to the loop it played before.
    fn play_once(&mut self, name: &str, animation: &str) -> bool;

    /// Plays an object's animation once and holds its last frame.
    fn hold(&mut self, name: &str, animation: &str) -> bool;
    /// Freeze object's main clip at seconds, clamped to clip range. Other objects keep playing.
    fn pose_at(&mut self, name: &str, animation: &str, seconds: f32) -> bool;

    /// An object's animation speed, 1 = as authored (vary it so a crowd does not move in step).
    fn set_speed(&mut self, name: &str, speed: f32) -> bool;

    /// Recolors one material of one object; `None` = the file's color.
    fn set_material_color(&mut self, name: &str, material: &str, color: Option<Color>) -> bool;

    /// Puts an image on one material of one object (see `Model3DSet::set_material_image`); `None` =
    /// the file's again.
    fn set_material_image(&mut self, name: &str, material: &str, image: Option<super::Texture3D>) -> bool;

    /// Stops or resumes every animation of the layer.
    fn set_playing(&mut self, on: bool);

    /// Smooth edges on or off for this layer only.
    fn set_antialias(&mut self, on: bool);

    /// The layer's SkSL slots (see `Model3DBuild::glow_shader`); `None` = the plain surface again.
    fn set_glow_shader(&mut self, sksl: Option<&str>);
    fn set_color_shader(&mut self, sksl: Option<&str>);
    fn set_normal_shader(&mut self, sksl: Option<&str>);
    fn set_movement_shader(&mut self, sksl: Option<&str>);
    fn set_alpha_shader(&mut self, sksl: Option<&str>);

    /// A slot for one material of one object, over the layer's; `None` = the layer's again. False
    /// when there is no such object or material.
    fn set_material_glow_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_color_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_normal_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_movement_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool;
    fn set_material_alpha_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool;

    /// See `Model3DBuild::shader_size`, `shader_uniform`, `shader_image`.
    fn set_shader_size(&mut self, width: f32, height: f32);
    fn set_shader_uniform(&mut self, name: &str, values: &[f32]);
    fn set_shader_image(&mut self, name: &str, image: Option<super::Texture3D>);

    /// See `Scene3DBuild::lights`; an empty list = the look's own light again.
    fn set_lights(&mut self, lights: &[super::Light]);
}

impl Scene3DSet for Mut<'_, SkiaScene3D> {
    fn set_node_pose(&mut self, object: &str, node: &str, xyz: Option<[f32; 3]>, degrees: Option<[f32; 3]>) -> bool {
        if xyz.into_iter().chain(degrees).any(|v| !Vec3::from(v).is_finite()) { return false; }
        with_object(self, object, Dirty::DRAW, |o, scene| {
            let Some(i) = scene.nodes.iter().position(|n| n.name == node) else { return false };
            let rotation = degrees.map(|v| {
                let [x,y,z] = v.map(f32::to_radians);
                Quat::from_euler(glam::EulerRot::XYZ, x, y, z)
            });
            let value = (i, xyz.map(Vec3::from), rotation);
            if let Some(j) = o.offsets.iter().position(|entry| entry.0 == i) {
                if xyz.is_none() && degrees.is_none() { o.offsets.swap_remove(j); }
                else { o.offsets[j] = value; }
            } else if xyz.is_some() || degrees.is_some() { o.offsets.push(value); }
            true
        })
    }

    fn set_material_anisotropy(&mut self, name: &str, material: &str, value: Option<(f32, f32)>) -> bool {
        with_object(self, name, Dirty::DRAW, |o, scene| {
            let Some(i) = scene.materials.iter().position(|m| m.name == material) else { return false };
            o.materials[i].anisotropy = value.map(|(s,r)| [s.clamp(0.,1.), r]);
            true
        })
    }

    fn set_material_transmission(&mut self, name: &str, material: &str, value: Option<(f32, f32, f32)>) -> bool {
        if value.is_some_and(|(a, i, t)| !a.is_finite() || !i.is_finite() || !t.is_finite()) { return false }
        with_object(self, name, Dirty::DRAW, |o, scene| {
            let Some(i) = scene.materials.iter().position(|m| m.name == material) else { return false };
            o.materials[i].transmission = value.map(|(a, ior, t)| [a.clamp(0., 1.), ior.max(1.), t.max(0.)]);
            true
        })
    }

    fn set_camera(&mut self, camera: Option<super::Camera3D>) {
        if self.control_mut().camera_3d != camera {
            self.control_mut().camera_3d = camera;
            redraw(self, Dirty::DRAW);
        }
    }

    fn add_xyz(&mut self, name: &str, model: &str, position: [f32; 3]) -> bool {
        if !Vec3::from(position).is_finite() || !self.add(name, model, 0., 0., 1.) { return false; }
        self.set_transform(name, position, [0.; 3], [1.; 3])
    }

    fn set_transform(&mut self, name: &str, position: [f32; 3], degrees: [f32; 3], scale: [f32; 3]) -> bool {
        let [x, y, z] = degrees.map(f32::to_radians);
        let scale = Vec3::from(scale);
        if !scale.is_finite() || scale.abs().min_element() < 1e-8 || !Vec3::from(position).is_finite()
            || !degrees.iter().all(|d| d.is_finite()) { return false; }
        let local = Mat4::from_scale_rotation_translation(scale, Quat::from_euler(glam::EulerRot::XYZ, x, y, z), position.into());
        with_object(self, name, Dirty::DRAW, |o, _| {
            o.spatial.get_or_insert_with(|| Box::new(Spatial { local, parent: None })).local = local;
            true
        })
    }

    fn attach(&mut self, child: &str, parent: &str, node: Option<&str>) -> bool {
        let l = self.control_mut();
        let (Some(i), Some(j)) = (l.place(child), l.place(parent)) else { return false };
        if l.objects[i].spatial.is_none() || l.objects[j].spatial.is_none() { return false; }
        let mut cursor = j;
        loop {
            if cursor == i { return false; }
            let Some((name, _)) = l.objects[cursor].spatial.as_ref().and_then(|s| s.parent.as_ref()) else { break };
            let Some(next) = l.place(name) else { return false };
            cursor = next;
        }
        let index = if let Some(name) = node {
            let scene = &l.models[l.objects[j].model].scene;
            let Some(index) = scene.nodes.iter().position(|n| n.name == name) else { return false };
            Some(index)
        } else { None };
        l.objects[i].spatial.as_mut().unwrap().parent = Some((parent.to_owned(), index));
        redraw(self, Dirty::DRAW);
        true
    }

    fn detach(&mut self, child: &str) -> bool {
        let l = self.control_mut();
        let Some(i) = l.place(child) else { return false };
        if l.objects[i].spatial.as_ref().is_none_or(|s| s.parent.is_none()) { return false; }
        let local = l.placement(&l.objects[i]);
        l.objects[i].spatial = Some(Box::new(Spatial { local, parent: None }));
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_material_clearcoat(&mut self, name: &str, material: &str, coat: Option<(f32, f32)>) -> bool {
        with_object(self, name, Dirty::DRAW, |o, s| {
            let Some(i) = s.materials.iter().position(|m| m.name == material) else { return false };
            o.materials[i].clearcoat = coat.map(|(a,b)| [a.clamp(0.,1.),b.clamp(0.,1.)]);
            true
        })
    }

    fn set_look(&mut self, look: super::Look) {
        self.control_mut().look = look;
        redraw(self, Dirty::DRAW);
    }

    fn set_selection_outline(&mut self, target: Option<(&str, Option<&str>)>, width: f32, color: Color) -> bool {
        let layer = self.control_mut();
        layer.selection = if let Some((name, node)) = target {
            if !width.is_finite() || width <= 0. { return false }
            let Some(key) = layer.place(name) else { return false };
            let scene = &layer.models[layer.objects[key].model].scene;
            let node = if let Some(label) = node {
                let Some(index) = scene.nodes.iter().position(|n| n.name == label && n.mesh.is_some()) else { return false };
                Some(index)
            } else { None };
            Some((name.to_owned(), node, width, color))
        } else { None };
        redraw(self, Dirty::DRAW);
        true
    }

    fn set_outline(&mut self, width: f32, color: Color) {
        self.control_mut().outline = (width.max(0.0), color);
        redraw(self, Dirty::DRAW);
    }

    fn set_shadows(&mut self, on: bool) {
        self.control_mut().shadows.on = on;
        redraw(self, Dirty::DRAW);
    }

    fn set_shadow_reach(&mut self, distance: f32) {
        self.control_mut().shadows.reach = distance.max(0.0);
        redraw(self, Dirty::DRAW);
    }

    fn set_lod(&mut self, on: bool) {
        self.control_mut().lod = on;
        redraw(self, Dirty::DRAW);
    }

    fn set_pixel_ratio(&mut self, ratio: Option<f32>) {
        self.control_mut().pixel_ratio = ratio;
        redraw(self, Dirty::DRAW);
    }

    fn set_post_chain(&mut self, chain: Option<crate::PostChain3D>) {
        let control = self.control_mut();
        if control.post_shader.take().is_some() || control.post_chain != chain {
            self.control_mut().post_chain = chain;
            redraw(self, Dirty::DRAW);
        }
    }

    fn set_post_shader(&mut self, sksl: Option<&str>) {
        let source = sksl.filter(|s| !s.trim().is_empty());
        if self.control_mut().post_chain.take().is_some() || self.control_mut().post_shader.as_deref() != source {
            self.control_mut().post_shader = source.map(str::to_owned);
            redraw(self, Dirty::DRAW);
        }
    }

    fn set_depth_of_field(&mut self, lens: Option<super::DepthOfField>) {
        if self.control_mut().depth_of_field != lens {
            self.control_mut().depth_of_field = lens;
            redraw(self, Dirty::DRAW);
        }
    }

    fn set_bloom(&mut self, bloom: Option<super::Bloom>) {
        self.control_mut().bloom = bloom;
        redraw(self, Dirty::DRAW);
    }

    fn set_motion_blur(&mut self, blur: Option<super::MotionBlur>) {
        self.control_mut().motion_blur = blur;
        redraw(self, Dirty::DRAW);
    }

    fn set_ambient_occlusion(&mut self, ao: Option<super::AmbientOcclusion>) {
        self.control_mut().ambient_occlusion = ao;
        redraw(self, Dirty::DRAW);
    }

    fn set_light_shafts(&mut self, shafts: Option<super::LightShafts>) {
        self.control_mut().light_shafts = shafts;
        redraw(self, Dirty::DRAW);
    }

    fn set_mirror_floor(&mut self, mirror: Option<super::MirrorFloor>) {
        self.control_mut().mirror_floor = mirror;
        redraw(self, Dirty::DRAW);
    }

    fn set_environment(&mut self, environment: Option<super::Environment>) {
        let me = self.control_mut();
        me.environment = environment;
        // One read between frames (the browser) asks for idle time from `arrange`.
        let mut dirty = Dirty::DRAW;
        if me.environment.as_ref().is_some_and(|e| e.image.stepping()) {
            dirty |= Dirty::MEASURE;
        }
        redraw(self, dirty);
    }

    fn set_particles(&mut self, particles: Option<super::Particles3D>) {
        self.control_mut().set_particles(particles);
        // APPLY: the frame loop starts or stops with their fall.
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn add(&mut self, name: &str, model: &str, x: f32, y: f32, size: f32) -> bool {
        let layer = self.control_mut();
        let Some(m) = layer.models.iter().position(|m| m.name == model) else { return false };
        let scene = &layer.models[m].scene;
        let object = Object {
            spatial: None,
            name: name.to_owned(),
            model: m,
            x,
            y,
            size,
            facing: 0.0,
            visible: true,
            player: Player::new(Some(scene)),
            offsets: Vec::new(),
            mouse: [0.0; 4],
            materials: scene::Looks::new(scene.materials.len()),
            blob: false,
        };
        match layer.place(name) {
            Some(i) => {
                layer.detach_children(name);
                if layer.selection.as_ref().is_some_and(|s| s.0 == name) { layer.selection = None; }
                layer.objects[i] = object;
            }
            None => {
                layer.places.get_mut().insert(name.to_owned(), layer.objects.len());
                layer.objects.push(object);
            }
        }
        redraw(self, Dirty::DRAW_APPLY);
        true
    }

    fn remove(&mut self, name: &str) -> bool {
        let layer = self.control_mut();
        let before = layer.objects.len();
        layer.detach_children(name);
        if layer.selection.as_ref().is_some_and(|s| s.0 == name) { layer.selection = None; }
        layer.objects.retain(|o| o.name != name);
        let removed = layer.objects.len() != before;
        if removed {
            *layer.places.get_mut() = layer.objects.iter().enumerate().map(|(i, o)| (o.name.clone(), i)).collect();
        }
        redraw(self, Dirty::DRAW_APPLY);
        removed
    }

    fn clear(&mut self) {
        let layer = self.control_mut();
        layer.selection = None;
        layer.objects.clear();
        layer.places.get_mut().clear();
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn set_position(&mut self, name: &str, x: f32, y: f32) -> bool {
        with_object(self, name, Dirty::DRAW, |o, _| {
            if o.spatial.is_some() { return false; }
            (o.x, o.y) = (x, y);
            true
        })
    }

    fn set_facing(&mut self, name: &str, degrees: f32) -> bool {
        with_object(self, name, Dirty::DRAW, |o, _| {
            if o.spatial.is_some() { return false; }
            o.facing = degrees;
            true
        })
    }

    fn set_blob_shadow(&mut self, name: &str, on: bool) -> bool {
        with_object(self, name, Dirty::DRAW, |o, _| {
            o.blob = on;
            true
        })
    }

    fn set_size(&mut self, name: &str, size: f32) -> bool {
        with_object(self, name, Dirty::DRAW, |o, _| {
            if o.spatial.is_some() { return false; }
            o.size = size;
            true
        })
    }

    fn set_visible(&mut self, name: &str, visible: bool) -> bool {
        with_object(self, name, Dirty::DRAW_APPLY, |o, _| {
            o.visible = visible;
            true
        })
    }

    fn play(&mut self, name: &str, animation: &str) -> bool {
        with_object(self, name, Dirty::DRAW_APPLY, |o, s| s.animation_named(animation).map(|a| o.player.play(a)).is_some())
    }

    fn play_once(&mut self, name: &str, animation: &str) -> bool {
        with_object(self, name, Dirty::DRAW_APPLY, |o, s| s.animation_named(animation).map(|a| o.player.play_once(a)).is_some())
    }

    fn hold(&mut self, name: &str, animation: &str) -> bool {
        with_object(self, name, Dirty::DRAW_APPLY, |o, s| s.animation_named(animation).map(|a| o.player.hold(a)).is_some())
    }

    fn pose_at(&mut self, name: &str, animation: &str, seconds: f32) -> bool {
        seconds.is_finite() && with_object(self, name, Dirty::DRAW_APPLY, |o,s| {
            s.animation_named(animation).map(|a| o.player.pose_at(a, seconds)).is_some()
        })
    }

    fn set_speed(&mut self, name: &str, speed: f32) -> bool {
        with_object(self, name, Dirty::NONE, |o, _| {
            o.player.speed = speed;
            true
        })
    }

    fn set_material_color(&mut self, name: &str, material: &str, color: Option<Color>) -> bool {
        with_object(self, name, Dirty::DRAW, |o, s| match s.materials.iter().position(|m| m.name == material) {
            Some(i) => {
                o.materials[i].color = color.map(super::linear);
                true
            }
            None => false,
        })
    }

    fn set_material_image(&mut self, name: &str, material: &str, image: Option<super::Texture3D>) -> bool {
        with_object(self, name, Dirty::DRAW, |o, s| match s.materials.iter().position(|m| m.name == material) {
            Some(i) => {
                o.materials[i].image = image;
                true
            }
            None => false,
        })
    }

    fn set_playing(&mut self, on: bool) {
        self.control_mut().playing = on;
        redraw(self, Dirty::DRAW_APPLY);
    }

    fn set_antialias(&mut self, on: bool) {
        self.control_mut().antialias = Some(on);
        redraw(self, Dirty::DRAW);
    }

    fn set_glow_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Glow, sksl)
    }

    fn set_color_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Color, sksl)
    }

    fn set_normal_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Normal, sksl)
    }

    fn set_movement_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Movement, sksl)
    }

    fn set_alpha_shader(&mut self, sksl: Option<&str>) {
        set_slot(self, Slot::Alpha, sksl)
    }

    fn set_material_glow_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, name, material, Slot::Glow, sksl)
    }

    fn set_material_color_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, name, material, Slot::Color, sksl)
    }

    fn set_material_normal_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, name, material, Slot::Normal, sksl)
    }

    fn set_material_movement_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, name, material, Slot::Movement, sksl)
    }

    fn set_material_alpha_shader(&mut self, name: &str, material: &str, sksl: Option<&str>) -> bool {
        set_material_slot(self, name, material, Slot::Alpha, sksl)
    }

    fn set_shader_size(&mut self, width: f32, height: f32) {
        self.control_mut().shaders.size = (width, height);
        redraw(self, Dirty::DRAW);
    }

    fn set_shader_uniform(&mut self, name: &str, values: &[f32]) {
        self.control_mut().shaders.set_uniform(name, values);
        redraw(self, Dirty::DRAW);
    }

    fn set_shader_image(&mut self, name: &str, image: Option<super::Texture3D>) {
        self.control_mut().shaders.set_image(name, image);
        redraw(self, Dirty::DRAW);
    }

    fn set_lights(&mut self, lights: &[super::Light]) {
        self.control_mut().shaders.set_lights(lights);
        redraw(self, Dirty::DRAW);
    }
}

fn with_slot(mut build: Build<SkiaScene3D>, slot: Slot, sksl: String) -> Build<SkiaScene3D> {
    build.control_mut().shaders.set_slot(slot, Some(&sksl));
    build
}

fn set_slot(me: &mut Mut<'_, SkiaScene3D>, slot: Slot, sksl: Option<&str>) {
    me.control_mut().shaders.set_slot(slot, sksl);
    // APPLY: the frame loop starts or stops with `iTime`.
    redraw(me, Dirty::DRAW_APPLY);
}

fn set_material_slot(me: &mut Mut<'_, SkiaScene3D>, name: &str, material: &str, slot: Slot, sksl: Option<&str>) -> bool {
    let done = with_object(me, name, Dirty::DRAW_APPLY, |o, s| match s.materials.iter().position(|m| m.name == material) {
        Some(i) => {
            o.materials[i].shaders.0[slot as usize] = sksl.map(std::rc::Rc::from);
            true
        }
        None => false,
    });
    if done {
        me.control_mut().shaders.changed();
    }
    done
}

fn with_object(me: &mut Mut<'_, SkiaScene3D>, name: &str, dirty: Dirty, f: impl FnOnce(&mut Object, &Scene) -> bool) -> bool {
    let layer = me.control_mut();
    let Some(i) = layer.place(name) else { return false };
    let o = &mut layer.objects[i];
    let done = f(o, &layer.models[o.model].scene);
    redraw(me, dirty);
    done
}

#[cfg(test)]
mod tests {
    use super::super::{Mesh3D, Model3D, SHADOW_QUALITY_DEFAULT, ShadowQuality3D as Q, set_shadow_quality, shadow_quality};
    use super::*;
    use drawnui::prelude::*;
    use drawnui::testing::Headless;

    #[test]
    fn selection_tracks_object_after_removal_and_restores_global_outline() {
        #[derive(Default)]
        struct App { field: Handle<SkiaScene3D> }
        let shape = Model3D::new().part("part", Mesh3D::cuboid(1., 1., 1.), Color::WHITE);
        let mut ui = Ui::new(App::default(), |app: &mut App| {
            SkiaScene3D::new().model_from("shape", &shape)
                .outline(1., Color::BLACK).assign(&mut app.field)
        });
        let field = ui.state.field;
        let mut cx = ui.tree.cx();
        let mut m = cx.get_mut(field).unwrap();
        assert!(m.add_xyz("left", "shape", [-1.,0.,0.]));
        assert!(m.add_xyz("right", "shape", [1.,0.,0.]));
        let pass = "half4 post(float2 uv, half4 color) { return color; }";
        m.set_post_shader(Some(pass));
        assert_eq!(m.control_mut().post_shader.as_deref(), Some(pass));
        let chain = crate::PostChain3D::new([crate::PostPass3D::new("a",pass),crate::PostPass3D::new("b",pass)]).unwrap();
        m.set_post_chain(Some(chain));
        assert!(m.control_mut().post_shader.is_none());
        assert_eq!(m.control_mut().post_chain.as_ref().unwrap().target_count(), 1);
        m.set_post_shader(Some("  "));
        assert!(m.control_mut().post_chain.is_none());
        assert!(m.control_mut().post_shader.is_none());
        m.set_post_shader(Some(pass));
        m.set_post_shader(None);
        assert!(m.control_mut().post_shader.is_none());
        assert!(m.set_selection_outline(Some(("right",Some("part"))), 2., Color::WHITE));
        assert!(!m.set_selection_outline(Some(("right",Some("bad"))), 2., Color::BLACK));
        assert_eq!(m.control_mut().outline_style(), (Some((1,Some(0))),2.,Color::WHITE));
        assert!(m.remove("left"));
        assert_eq!(m.control_mut().outline_style().0, Some((0,Some(0))));
        assert!(m.set_node_pose("right","part",Some([2.,0.,0.]),None));
        assert_eq!(m.control_mut().node_world_transform("right","part").unwrap()[12],3.);
        assert!(m.add_xyz("right", "shape", [0.;3]));
        assert_eq!(m.control_mut().outline_style(), (None,1.,Color::BLACK));
        assert!(m.set_selection_outline(Some(("right",None)), 2., Color::WHITE));
        assert!(m.set_selection_outline(None, 0., Color::BLACK));
        assert_eq!(m.control_mut().outline_style(), (None,1.,Color::BLACK));
    }

    #[test]
    fn assembly_uses_shared_camera_depth_and_animated_anchors() {
        #[derive(Default)]
        struct App { field: Handle<SkiaScene3D> }
        let base = Model3D::new().part("socket", Mesh3D::cuboid(1., 1., 0.2), Color::WHITE).at(1., 0., 0.);
        let strap = Model3D::new().part("link", Mesh3D::cuboid(0.5, 0.5, 0.2), Color::WHITE);
        let camera = crate::Camera3D::new([0.,0.,5.], [0.;3], 45., 0.1, 100.);
        let ui = Ui::new(App::default(), |app: &mut App| {
            SkiaScene3D::new().model_from("base", &base).model_from("strap", &strap)
                .camera(camera).width_request(100).height_request(100).assign(&mut app.field)
        });
        let mut host = Headless::new(ui, 100, 100, 1.);
        host.settle();
        let field = host.ui.state.field;
        let mut cx = host.ui.tree.cx();
        let mut m = cx.get_mut(field).unwrap();
        assert!(m.add_xyz("band","strap",[0.,0.,0.5]));
        assert!(m.add_xyz("watch","base",[-1.,0.,0.]));
        assert!(!m.set_material_transmission("band", "bad", Some((1., 1.5, 0.1))));
        assert!(!m.set_material_transmission("band", "link", Some((1., f32::NAN, 0.1))));
        assert!(m.set_material_transmission("band", "link", Some((1., 1.77, 0.1))));
        assert!(m.set_material_transmission("band", "link", None));
        assert!(!m.attach("band","watch",Some("unknown")));
        assert!(m.attach("band","watch",Some("socket")));
        assert!(!m.attach("watch","band",None));
        assert!(!m.set_transform("band",[0.;3],[0.;3],[0.;3]));
        assert_eq!(m.control_mut().hit(50.,50.,(100.,100.)).unwrap().object, "band");
        m.set_visible("watch",false);
        assert!(m.control_mut().hit(50.,50.,(100.,100.)).is_none());
        m.set_visible("watch",true);
        assert!(m.set_node_pose("watch","socket",Some([2.,0.,0.]),None));
        assert_eq!(m.control_mut().world_transform("band").unwrap()[12], 1.);
        m.set_transform("watch",[0.;3],[0.,0.,90.],[2.;3]);
        let before = m.control_mut().world_transform("band").unwrap();
        assert!((before[13] - 4.).abs() < 1e-5);
        assert!(m.remove("watch"));
        assert_eq!(m.control_mut().world_transform("band").unwrap(), before);
        assert!(!m.detach("band"));
        assert!(m.add_xyz("watch","base",[0.;3]));
        assert!(m.attach("band","watch",None));
        assert!(m.detach("band"));
        assert!(m.attach("band","watch",Some("socket")));
        assert!(m.add_xyz("watch","strap",[0.;3]));
        assert!(!m.detach("band"));
        assert!(m.control_mut().world_transform("band").is_some());
    }

    #[test]
    fn shadows_follow_the_app_level_a_layer_choice_and_blob_objects() {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        assert_eq!(SHADOW_QUALITY_DEFAULT, Q::Blob, "phones: blob shadows");
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        assert_eq!(SHADOW_QUALITY_DEFAULT, Q::Maps, "desktops and browsers: shadow maps");
        assert_eq!(shadow_quality(), SHADOW_QUALITY_DEFAULT);
        #[derive(Default)]
        struct App {
            app: Handle<SkiaScene3D>,
            own: Handle<SkiaScene3D>,
        }
        let ball = Model3D::new().part("ball", Mesh3D::sphere(0.5), Color::WHITE);
        let ui = Ui::new(App::default(), move |app: &mut App| {
            SkiaLayout::row().children((
                SkiaScene3D::new().model_from("ball", &ball).shadows(true).width_request(50).height_request(50).assign(&mut app.app),
                SkiaScene3D::new().model_from("ball", &ball).shadows(true).shadow_quality(Q::Blob).width_request(50).height_request(50).assign(&mut app.own),
            ))
        });
        set_shadow_quality(Q::Maps);
        let mut host = Headless::new(ui, 120, 60, 1.0);
        host.settle();
        let (app, own) = (host.ui.state.app, host.ui.state.own);
        for h in [app, own] {
            let mut cx = host.ui.tree.cx();
            let mut layer = cx.get_mut(h).expect("there");
            layer.add("a", "ball", 10.0, 10.0, 10.0);
            layer.add("b", "ball", 30.0, 10.0, 10.0);
            layer.set_blob_shadow("b", true);
        }
        host.frame();
        // The kind each layer draws (and last saw), and which objects get a blob.
        let kinds = |host: &mut Headless<App>, h: Handle<SkiaScene3D>| {
            let mut cx = host.ui.tree.cx();
            let mut layer = cx.get_mut(h).expect("there");
            let l = layer.control_mut();
            (l.quality(), l.drawn_quality.get(), l.objects.iter().map(|o| l.blobbed(o)).collect::<Vec<_>>())
        };
        assert_eq!(kinds(&mut host, app), (Q::Maps, Q::Maps, vec![false, true]), "maps; set_blob_shadow gives one object a blob");
        assert_eq!(kinds(&mut host, own), (Q::Blob, Q::Blob, vec![true, true]), "its own choice wins");
        set_shadow_quality(Q::Blob);
        host.frame();
        assert_eq!(kinds(&mut host, app), (Q::Blob, Q::Blob, vec![true, true]), "the app's switch reached the layer");
        set_shadow_quality(Q::Off);
        host.frame();
        assert_eq!(kinds(&mut host, app), (Q::Off, Q::Off, vec![false, false]));
        assert_eq!(kinds(&mut host, own).0, Q::Blob, "still its own");
        set_shadow_quality(SHADOW_QUALITY_DEFAULT);
    }

    #[test]
    fn the_mirror_floor_and_the_shadow_reach_stand_on_the_layers_ground() {
        #[derive(Default)]
        struct App {
            field: Handle<SkiaScene3D>,
        }
        let ball = Model3D::new().part("ball", Mesh3D::sphere(0.5), Color::WHITE);
        let ui = Ui::new(App::default(), move |app: &mut App| {
            SkiaScene3D::new().model_from("ball", &ball).shadows(true).shadow_quality(Q::Maps).mirror_floor(crate::MirrorFloor::default()).width_request(100).height_request(100).assign(&mut app.field)
        });
        let mut host = Headless::new(ui, 120, 120, 1.0);
        host.settle();
        let field = host.ui.state.field;
        {
            let mut cx = host.ui.tree.cx();
            let mut layer = cx.get_mut(field).expect("there");
            layer.add("near", "ball", 10.0, 10.0, 10.0);
            layer.add("far", "ball", 600.0, 400.0, 30.0);
        }
        host.frame();
        let mut cx = host.ui.tree.cx();
        let mut layer = cx.get_mut(field).expect("there");
        let l = layer.control_mut();
        let objects: Vec<(u32, &Object)> = l.objects.iter().enumerate().map(|(i, o)| (i as u32, o)).collect();
        let (lo, hi) = l.ground_bounds(&objects).expect("two objects");
        assert!((hi.x - lo.x) > 500.0, "both objects: {lo} {hi}");
        // The floor passes through every object's foot, its normal along their up.
        let mirror = render::mirror_of(l.mirror_floor.expect("set"), (lo, hi), l.ground_to_world());
        for (x, y) in [(10.0, 10.0), (600.0, 400.0)] {
            let foot = l.ground_to_world().transform_point3(Vec3::new(x, y, lo.z));
            let off = mirror.plane[0] * foot.x + mirror.plane[1] * foot.y + mirror.plane[2] * foot.z + mirror.plane[3];
            assert!(off.abs() < 1e-3, "the foot at ({x}, {y}) is {off} off the floor");
        }
        // A camera close to the near ball: with a reach the sun's map covers far less than both objects.
        let near = l.ground_to_world().transform_point3(Vec3::new(10.0, 10.0, lo.z));
        let camera = Mat4::perspective_rh_gl(45f32.to_radians(), 1.0, 1.0, 5000.0) * Mat4::look_at_rh(near + Vec3::new(0.0, 40.0, 60.0), near, Vec3::Y);
        let extent = |s: render::Shadows| 1.0 / s.casters[0].view_proj.row(0).truncate().length();
        let whole = extent(l.shadows_of(&objects, ISize::new(100, 100), camera).expect("maps"));
        l.shadows.reach = 50.0;
        let reached = extent(l.shadows_of(&objects, ISize::new(100, 100), camera).expect("maps"));
        assert!(reached < whole * 0.25, "the reach's map {reached} against the whole field's {whole}");
    }

    #[test]
    fn objects_are_found_by_name_after_add_remove_replace_and_clear() {
        #[derive(Default)]
        struct App {
            field: Handle<SkiaScene3D>,
        }
        let ball = Model3D::new().part("ball", Mesh3D::sphere(0.5), Color::WHITE);
        let ui = Ui::new(App::default(), move |app: &mut App| SkiaScene3D::new().model_from("ball", &ball).width_request(50).height_request(50).assign(&mut app.field));
        let mut host = Headless::new(ui, 60, 60, 1.0);
        host.settle();
        let mut cx = host.ui.tree.cx();
        let mut field = cx.get_mut(host.ui.state.field).expect("there");
        for name in ["a", "b", "c"] {
            assert!(field.add(name, "ball", 1.0, 1.0, 5.0));
        }
        assert!(field.remove("b"));
        assert!(!field.set_facing("b", 1.0), "removed");
        assert!(field.set_position("c", 7.0, 8.0), "moved down a place, still found");
        let l = field.control_mut();
        assert_eq!((l.objects.len(), l.objects[1].name.as_str(), l.objects[1].x), (2, "c", 7.0));
        assert!(field.add("a", "ball", 3.0, 3.0, 5.0), "the same name replaces");
        assert_eq!(field.control_mut().objects.len(), 2);
        field.clear();
        assert!(!field.set_facing("a", 1.0), "cleared");
        assert!(field.add("c", "ball", 1.0, 1.0, 5.0));
        assert!(field.set_facing("c", 90.0));
        assert_eq!(field.control_mut().objects.len(), 1);
    }
}
