use super::{NodeId, World3D};

/// Select opaque subtrees to reflect at constant world Y on GL/WebGL2 and Android Vulkan.
/// Independent of mirror_y. Requires screen reflections and a planar_receiver.
#[derive(Clone, Debug)]
pub struct PlanarReflection {
    pub(crate) y: f32,
    pub(crate) divisor: i32,
    pub(crate) roots: Vec<NodeId>,
}
impl PlanarReflection {
    /// Divisor 2 captures at half width and height.
    pub fn new(y: f32, divisor: u32) -> Result<Self, &'static str> {
        if !y.is_finite() || !(1..=4).contains(&divisor) {
            return Err("invalid reflection height or divisor");
        }
        Ok(Self {
            y,
            divisor: divisor as i32,
            roots: Vec::new(),
        })
    }
    pub fn include(&mut self, root: NodeId) {
        if !self.roots.contains(&root) {
            self.roots.push(root);
        }
    }
    pub fn clear(&mut self) {
        self.roots.clear();
    }
}
impl World3D {
    pub fn set_planar_reflection(&mut self, plane: Option<PlanarReflection>) {
        self.planar_reflection = plane;
    }
    pub fn planar_reflection_mut(&mut self) -> Option<&mut PlanarReflection> {
        self.planar_reflection.as_mut()
    }
}
