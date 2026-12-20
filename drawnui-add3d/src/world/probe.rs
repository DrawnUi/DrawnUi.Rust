//! One local capture for nearby opaque objects. Empty directions retain baked lighting.
use super::{Camera3D, Material3D, NodeId, Vec3, World3D};
use std::{collections::BTreeSet, rc::Rc};

/// GPU cubemap on GL/WebGL2. Vulkan keeps existing environment lighting.
/// Include roots explicitly. All other nodes are absent, including occluders.
/// Move center in place. Replacing probe invalidates all faces.
#[derive(Clone, Debug)]
pub struct ReflectionProbe {
    pub center: Vec3,
    pub(super) radius: f32,
    pub(super) size: i32,
    pub(super) budget: u8,
    pub(super) roots: BTreeSet<NodeId>,
    pub(super) excluded: BTreeSet<NodeId>,
    pub(super) identity: Rc<()>,
}

impl ReflectionProbe {
    /// Radius is far clip distance and spatial falloff limit in world units.
    /// Resolution is power of 2 from 16 to 512. Budget is 1..=6 faces/frame.
    pub fn new(
        center: Vec3,
        radius: f32,
        resolution: u32,
        faces_per_frame: u8,
    ) -> Result<Self, &'static str> {
        if !center.is_finite()
            || !radius.is_finite()
            || radius <= 0.05
            || !resolution.is_power_of_two()
            || !(16..=512).contains(&resolution)
            || !(1..=6).contains(&faces_per_frame)
        {
            return Err("invalid reflection probe bounds, size or face budget");
        }
        Ok(Self {
            center,
            radius,
            size: resolution as i32,
            budget: faces_per_frame,
            roots: BTreeSet::new(),
            excluded: BTreeSet::new(),
            identity: Rc::new(()),
        })
    }
    /// Include this subtree. Excluded ancestors still take precedence.
    pub fn include(&mut self, root: NodeId) {
        if self.excluded.remove(&root) | self.roots.insert(root) {
            self.invalidate();
        }
    }
    /// Omit entire subtree, for example receiver itself.
    pub fn exclude(&mut self, root: NodeId) {
        if self.roots.remove(&root) | self.excluded.insert(root) {
            self.invalidate();
        }
    }
    pub fn invalidate(&mut self) {
        self.identity = Rc::new(());
    }
    pub(super) fn camera(&self, face: u8) -> Camera3D {
        // OpenGL cubemap order +X,-X,+Y,-Y,+Z,-Z. Render directly into each face.
        let (dir, up) = [
            (Vec3::X, Vec3::NEG_Y),
            (Vec3::NEG_X, Vec3::NEG_Y),
            (Vec3::Y, Vec3::Z),
            (Vec3::NEG_Y, Vec3::NEG_Z),
            (Vec3::Z, Vec3::NEG_Y),
            (Vec3::NEG_Z, Vec3::NEG_Y),
        ][face as usize];
        let mut cam = Camera3D::perspective(90., 0.05, self.radius);
        cam.eye = self.center;
        cam.target = self.center + dir;
        cam.up = up;
        cam
    }
}
impl Material3D {
    /// Blend with baked reflections on MetallicRoughness materials. Default 0.
    pub fn set_probe_strength(&mut self, strength: f32) {
        self.probe_strength = if strength.is_finite() {
            strength.clamp(0., 1.)
        } else {
            0.
        };
    }
}
impl World3D {
    pub fn set_reflection_probe(&mut self, mut probe: Option<ReflectionProbe>) {
        if let Some(p) = &mut probe {
            p.invalidate();
        }
        self.reflection_probe = probe;
    }
    pub fn reflection_probe_mut(&mut self) -> Option<&mut ReflectionProbe> {
        self.reflection_probe.as_mut()
    }
}
