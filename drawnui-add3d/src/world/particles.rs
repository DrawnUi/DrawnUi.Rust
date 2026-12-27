use super::*;

/// Vertex and fragment stage of round particles and of `ParticleSheet3D`.
pub(crate) const ROUND: (&str, &str) = (
    concat!("#version 330 core\n", include_str!("particles.vert")),
    concat!("#version 330 core\n", include_str!("particles.frag")),
);
pub(crate) const SHEET: (&str, &str) = (
    concat!("#version 330 core\n#define PARTICLE_SHEET\n", include_str!("particles.vert")),
    concat!("#version 330 core\n#define PARTICLE_SHEET\n", include_str!("particles.frag")),
);

/// Pictures for particles: smoke, fire, dust or debris, one picture or the frames of an animation
/// on a sheet, first frame top left, row by row. Straight alpha; `ParticleSystem3D::color`
/// multiplies the picture, so a white or gray sheet takes any tint.
#[derive(Clone, Copy, Debug)]
pub struct ParticleSheet3D {
    /// From `World3D::texture`; emitters can share one.
    pub image: TextureId,
    pub columns: u32,
    pub rows: u32,
    /// Frames in use, 0 = every cell. Each blends into the next one.
    pub frames: u32,
    /// Times through the frames in one life. At 1 the last frame stays until the end.
    pub loops: f32,
    /// Each particle starts at a frame of its own and goes around.
    pub random_start: bool,
    /// Largest random turn at the start, radians either way; PI = any direction.
    pub rotation: f32,
    /// Fastest random spin, radians per second either way.
    pub spin: f32,
    /// Shares of the life spent fading in and out.
    pub fade: [f32; 2],
}
impl ParticleSheet3D {
    pub fn new(image: TextureId, columns: u32, rows: u32) -> Self {
        Self { image, columns, rows, frames: 0, loops: 1., random_start: false, rotation: 0., spin: 0., fade: [0.05, 0.3] }
    }
}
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
    /// units; 0 = off. Leave it off on phones, where reading the depth costs most.
    pub depth_fade: f32,
    /// Pictures in place of soft round dots.
    pub sheet: Option<ParticleSheet3D>,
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
            sheet: None,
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
        if let Some(s) = &p.sheet {
            self.check_sheet(s)?;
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
            vertex: Some(ROUND.0),
            fragment: Some(ROUND.1),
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
        if let Some(s) = p.sheet {
            self.set_particle_sheet(id, s)?;
        }
        Ok(id)
    }

    fn check_sheet(&self, s: &ParticleSheet3D) -> Result<(), &'static str> {
        let cells = s.columns.checked_mul(s.rows).filter(|c| (1..=4096).contains(c));
        if s.image.0 >= self.textures.len()
            || cells.is_none_or(|c| s.frames > c)
            || ![s.loops, s.rotation, s.spin, s.fade[0], s.fade[1]].iter().all(|v| v.is_finite())
            || s.loops < 0.
            || s.fade.iter().any(|f| !(0. ..=1.).contains(f))
        {
            return Err("Invalid particle sheet");
        }
        Ok(())
    }

    pub(crate) fn set_particle_sheet(&mut self, id: NodeId, s: ParticleSheet3D) -> Result<(), &'static str> {
        self.check_sheet(&s)?;
        let (_, mat) = self.node(id).geometry.ok_or("Not a particle emitter")?;
        let m = self.material_mut(mat);
        m.vertex = Some(SHEET.0);
        m.fragment = Some(SHEET.1);
        m.textures.insert("baseMap".into(), s.image);
        let (columns, rows) = (s.columns as f32, s.rows as f32);
        let frames = if s.frames == 0 { columns * rows } else { s.frames as f32 };
        for (name, value) in [
            ("sheetGrid", Uniform::Vec4(Vec4::new(columns, rows, frames, s.loops))),
            ("sheetMotion", Uniform::Vec4(Vec4::new(s.rotation, s.spin, s.fade[0], s.fade[1]))),
            ("sheetStart", Uniform::Float(s.random_start as u32 as f32)),
            ("sheetCells", Uniform::Vec2([columns, rows])),
        ] {
            m.uniforms.insert(name.into(), value);
        }
        Ok(())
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
fn a_sheet_is_checked_and_shared() {
    let mut w = World3D::new(Camera3D::perspective(55., 0.1, 100.));
    let image = w.texture(Texture::rgba(4, 2, vec![255; 32], false));
    let sheet = ParticleSheet3D::new(image, 2, 1);
    let wrong = [
        ParticleSheet3D { columns: 0, ..sheet },
        ParticleSheet3D { frames: 3, ..sheet },
        ParticleSheet3D { loops: -1., ..sheet },
        ParticleSheet3D { spin: f32::NAN, ..sheet },
        ParticleSheet3D { fade: [0., 2.], ..sheet },
        ParticleSheet3D { image: TextureId(9), ..sheet },
    ];
    let nodes = w.nodes.len();
    for s in wrong {
        assert!(w.add_particles(None, Vec3::ZERO, ParticleSystem3D { sheet: Some(s), ..Default::default() }).is_err());
    }
    assert_eq!(w.nodes.len(), nodes);
    for _ in 0..2 {
        let id = w.add_particles(None, Vec3::ZERO, ParticleSystem3D { sheet: Some(sheet), ..Default::default() }).unwrap();
        let (_, m) = w.node(id).geometry.unwrap();
        assert_eq!(w.material_mut(m).textures["baseMap"], image);
    }
    assert_eq!(w.textures.len(), 1);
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
