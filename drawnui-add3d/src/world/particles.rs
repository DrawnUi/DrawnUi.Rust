use super::*;
/// Continuous local-space emitter. Geometry uploaded once, trajectories evaluated on GPU.
/// One draw per visible emitter. Color and opacity use display RGB and straight alpha.
#[derive(Clone, Copy, Debug)]
pub struct ParticleSystem3D {
    pub count: u32,
    pub seed: u32,
    pub extent: Vec3,
    pub velocity: Vec3,
    pub spread: Vec3,
    pub acceleration: Vec3,
    pub lifetime: f32,
    pub size: [f32; 2],
    pub aspect: f32,
    pub color: Vec4,
    pub additive: bool,
    /// Soft edges where particles cut into walls and ground (Material3D::depth_fade), in world
    /// units; 0 = off.
    pub depth_fade: f32,
}
impl Default for ParticleSystem3D {
    fn default() -> Self {
        Self {
            count: 256,
            seed: 1,
            extent: Vec3::ZERO,
            velocity: Vec3::Y,
            spread: Vec3::splat(0.2),
            acceleration: Vec3::ZERO,
            lifetime: 1.,
            size: [0.1, 0.2],
            aspect: 1.,
            color: Vec4::ONE,
            additive: false,
            depth_fade: 0.,
        }
    }
}
impl World3D {
    pub fn add_particles(
        &mut self,
        parent: Option<NodeId>,
        origin: Vec3,
        p: ParticleSystem3D,
    ) -> Result<NodeId, &'static str> {
        if !(1..=16384).contains(&p.count)
            || !origin.is_finite()
            || !p.extent.is_finite()
            || !p.velocity.is_finite()
            || !p.spread.is_finite()
            || !p.acceleration.is_finite()
            || !p.color.is_finite()
            || ![p.lifetime, p.aspect, p.size[0], p.size[1]]
                .iter()
                .all(|v| v.is_finite())
            || !(p.depth_fade >= 0. && p.depth_fade.is_finite())
            || p.lifetime <= 0.
            || p.aspect <= 0.
            || p.size.iter().any(|v| *v < 0.)
        {
            return Err("Invalid particle settings");
        }
        let mut state = p.seed;
        let mut random = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 8388608. - 1.
        };
        let mut pos = Vec::new();
        let mut vel = Vec::new();
        let mut uv = Vec::new();
        let mut indices = Vec::new();
        for i in 0..p.count {
            let spawn = p.extent * Vec3::new(random(), random(), random());
            let speed = p.velocity + p.spread * Vec3::new(random(), random(), random());
            // Seed attributes in position and normal slots. No normal transform in particle vertex.
            pos.extend([spawn.to_array(); 4]);
            vel.extend([speed.to_array(); 4]);
            uv.extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            let k = i * 4;
            indices.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
        }
        let mesh = self.mesh(Mesh3D::from_indexed(pos, vel, uv, indices)?);
        let mut m = Material3D {
            shading: Shading::Unlit,
            blend: if p.additive {
                Blend::Additive
            } else {
                Blend::Alpha
            },
            depth_test: true,
            depth_write: false,
            order: 3,
            double_sided: true,
            reflected: false,
            depth_fade: p.depth_fade,
            vertex: Some(concat!(
                "#version 330 core\n",
                include_str!("particles.vert")
            )),
            fragment: Some(include_str!("particles.frag")),
            ..Default::default()
        };
        m.uniforms.insert(
            "accelLife".into(),
            Uniform::Vec4(p.acceleration.extend(p.lifetime)),
        );
        m.uniforms.insert(
            "sizes".into(),
            Uniform::Vec3(Vec3::new(p.size[0], p.size[1], p.aspect)),
        );
        let mat = self.material(m);
        let id = self.add(parent, mesh, mat, Mat4::from_translation(origin));
        self.node(id).effect = WorldFeatures3D::PARTICLES;
        let n = self.node(id);
        n.casts_shadow = false;
        n.cull = false;
        n.tint = p.color;
        n.data = Vec4::new(0., 0., 0., 0.);
        Ok(id)
    }
    /// Explicit simulation clock avoids jumps on pause. Negative clock uses World3D::time.
    pub fn set_particle_state(&mut self, id: NodeId, position: Vec3, clock: f32, opacity: f32) {
        let n = self.node(id);
        n.local = Mat4::from_translation(position);
        n.visible = opacity > 0.;
        n.data = Vec4::new(clock, opacity.clamp(0., 1.), 1., 0.);
    }
}
#[test]
fn particle_validation() {
    let mut w = World3D::new(Camera3D::perspective(55., 0.1, 100.));
    let mut p = ParticleSystem3D::default();
    p.count = 0;
    assert!(w.add_particles(None, Vec3::ZERO, p).is_err());
    p.count = 5;
    let n = w.add_particles(None, Vec3::ZERO, p).unwrap();
    w.set_particle_state(n, Vec3::X, 2., 0.);
    assert!(!w.node(n).visible);
    w.set_particle_state(n, Vec3::Y, 3., 1.);
    assert!(w.node(n).visible);
}
