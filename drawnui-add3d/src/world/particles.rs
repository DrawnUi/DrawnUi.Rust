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
/// The same with `ParticleSystem3D::lit`: light is worked out per vertex.
pub(crate) const ROUND_LIT: (&str, &str) = (
    concat!("#version 330 core\n#define PARTICLE_LIT\n", include_str!("particles.vert")),
    ROUND.1,
);
pub(crate) const SHEET_LIT: (&str, &str) = (
    concat!("#version 330 core\n#define PARTICLE_SHEET\n#define PARTICLE_LIT\n", include_str!("particles.vert")),
    SHEET.1,
);
/// Set on the material of a lit emitter: `lit` and `exposure`.
pub(crate) const LIGHT: &str = "particleLight";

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
/// Continuous emitter, in its own space or the world's (`world_space`). Geometry uploaded once,
/// trajectories evaluated on GPU.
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
    /// Particles stay where they were born while the emitter moves on: tire smoke, dust, exhaust.
    /// Between two frames births are spread along the way of the emitter; a sudden jump (a respawn)
    /// leaves no line. Position, rotation and the parents' transforms are read every frame, the
    /// acceleration is along the world's axes, and the opacity of `set_particle_state` is the
    /// strength of what is born from now on: at 0 the emitter stops and what is in the air lives
    /// on. The air is empty at the start.
    pub world_space: bool,
    /// How much of the scene's light the particles take, 0 to 1: the fill of the sky
    /// (`World3D::set_sky`, or its two colors), the sun and the point and spot lights in reach, as
    /// on a soft ball, brighter on the side of the light and darker in the shadow of the sun
    /// (`World3D::shadow`). 0 = the plain color, for flames and sparks.
    pub lit: f32,
    /// Tone mapping of lit particles, as `Material3D::exposure`: take the value of the ground.
    pub exposure: f32,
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
            world_space: false,
            lit: 0.,
            exposure: 0.,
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
            || !(0. ..=1.).contains(&p.lit)
            || !(p.exposure >= 0. && p.exposure.is_finite())
        {
            return Err("Invalid particle settings");
        }
        if let Some(s) = &p.sheet {
            self.check_sheet(s)?;
        }
        let mut random = noise(p.seed);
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
        self.set_particle_space(id, p);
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
        m.vertex = Some(if m.uniforms.contains_key(LIGHT) { SHEET_LIT.0 } else { SHEET.0 });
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

    /// `world_space`, `lit` and `exposure` of a new emitter; `p` as it was added.
    pub(crate) fn set_particle_space(&mut self, id: NodeId, p: ParticleSystem3D) {
        let Some((mesh, mat)) = self.node(id).geometry else { return };
        let m = self.material_mut(mat);
        if p.lit > 0. {
            m.uniforms.insert(LIGHT.into(), Uniform::Vec2([p.lit, p.exposure]));
            m.vertex = Some(if m.textures.contains_key("baseMap") { SHEET_LIT.0 } else { ROUND_LIT.0 });
        }
        m.uniforms.insert("particleWorld".into(), Uniform::Float(p.world_space as u32 as f32));
        if p.world_space {
            self.emitters.push(Emitter { node: id, mesh, p, last: None, speed: 0., until: f32::MIN });
        }
    }

    /// Explicit simulation clock avoids jumps on pause. Negative clock uses World3D::time.
    /// With `world_space`, `opacity` counts for particles born from now on.
    pub fn set_particle_state(&mut self, id: NodeId, position: Vec3, clock: f32, opacity: f32) {
        let stays = self.emitters.iter().any(|e| e.node == id);
        let n = self.node(id);
        n.local = Mat4::from_translation(position);
        n.visible = opacity > 0. || stays;
        n.data = Vec4::new(clock, opacity.clamp(0., 1.), 1., 0.);
    }
}

/// -1 to 1, the same row for the same seed.
fn noise(seed: u32) -> impl FnMut() -> f32 {
    let mut state = seed;
    move || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 8388608. - 1.
    }
}

/// An emitter whose particles stay in the world. They are born one after the other around the
/// vertex buffer, so a frame writes only the few new ones.
#[derive(Clone, Debug)]
pub(crate) struct Emitter {
    node: NodeId,
    mesh: MeshId,
    p: ParticleSystem3D,
    /// Clock and place at the last frame.
    last: Option<(f32, Vec3)>,
    /// Its speed lately, to tell a respawn from fast driving.
    speed: f32,
    /// When the last particle in the air is gone.
    until: f32,
}

impl World3D {
    /// Once per drawn frame, after the app moved its nodes: what was born since the last one.
    pub(crate) fn advance_particles(&mut self) {
        let mut emitters = std::mem::take(&mut self.emitters);
        for e in &mut emitters {
            let n = &self.nodes[e.node.0];
            let own = n.data.z > 0.5;
            let now = if own && n.data.x >= 0. { n.data.x } else { self.time };
            let strength = if own { n.data.y } else { 1. };
            let mut matrix = n.local;
            let mut parent = n.parent;
            while let Some(id) = parent {
                matrix = self.nodes[id.0].local * matrix;
                parent = self.nodes[id.0].parent;
            }
            let strength = if matrix.is_finite() { strength } else { 0. };
            e.advance(&mut self.meshes[e.mesh.0], matrix, now, strength);
            // Nothing in the air: not drawn (`list`).
            self.nodes[e.node.0].data.w = (now >= e.until) as u32 as f32;
        }
        self.emitters = emitters;
    }
}

impl Emitter {
    fn advance(&mut self, mesh: &mut Geometry, matrix: Mat4, now: f32, strength: f32) {
        let p = &self.p;
        let at = matrix.w_axis.truncate();
        let count = p.count as i64;
        let born = |t: f32| (t as f64 * count as f64 / p.lifetime as f64).floor() as i64;
        let Some((before, from)) = self.last.filter(|(t, _)| *t <= now) else {
            // The first frame, or a clock set back: nothing is in the air.
            if self.last.is_some() {
                mesh.edit(0..p.count as usize * 4, |v| v.iter_mut().for_each(|v| v.attributes[0] = [0.; 4]));
            }
            (self.last, self.until) = (Some((now, at)), f32::MIN);
            return;
        };
        self.last = Some((now, at));
        let dt = now - before;
        if dt <= 0. {
            return;
        }
        let step = at.distance(from);
        let speed = step / dt;
        // Four times faster than lately and further than four particles: put there, not driven.
        let jumped = step > 4. * p.size[0].max(p.size[1]) && speed > 4. * self.speed;
        let from = if jumped { at } else { from };
        self.speed = (self.speed * 0.9).max(if jumped { 0. } else { speed });
        let (a, b) = (born(before) + 1, born(now));
        for n in a.max(b - count + 1)..=b {
            let time = (n as f64 * p.lifetime as f64 / count as f64) as f32;
            let place = from.lerp(at, ((time - before) / dt).clamp(0., 1.));
            // A row of its own for every birth: no cloud looks like the one before.
            let mut random = noise(p.seed ^ (n as u32).wrapping_mul(0x9E3779B9));
            random();
            let spawn = p.extent * Vec3::new(random(), random(), random());
            let velocity = p.velocity + p.spread * Vec3::new(random(), random(), random());
            let (spawn, velocity) = (place + matrix.transform_vector3(spawn), matrix.transform_vector3(velocity));
            let i = n.rem_euclid(count) as usize * 4;
            let cycle = n.div_euclid(count).rem_euclid(1024) as f32;
            // ponytail: `edit` keeps one dirty span, so the frame where the ring starts over uploads
            // the whole buffer once per lifetime; keep two spans if big emitters show it.
            mesh.edit(i..i + 4, |v| {
                for v in v {
                    v.position = spawn.to_array();
                    v.normal = velocity.to_array();
                    v.attributes[0] = [time, strength, cycle, 0.];
                }
            });
            if strength > 0. {
                self.until = time + p.lifetime;
            }
        }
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

/// Particles in the air: where they were born, when, how strong.
#[cfg(test)]
fn air(w: &World3D, now: f32) -> Vec<(Vec3, f32, f32)> {
    let e = &w.emitters[0];
    w.meshes[e.mesh.0].vertices.iter().step_by(4).filter(|v| v.attributes[0][1] > 0. && now - v.attributes[0][0] < e.p.lifetime)
        .map(|v| (Vec3::from(v.position), v.attributes[0][0], v.attributes[0][1])).collect()
}

#[test]
fn particles_stay_in_the_world() {
    let mut w = World3D::new(Camera3D::perspective(55., 0.1, 100.));
    let car = w.group(None, Mat4::IDENTITY);
    let id = w.add_particles(Some(car), Vec3::Y, ParticleSystem3D {
        count: 100, spread: Vec3::ZERO, velocity: Vec3::Z, lifetime: 1., world_space: true, ..Default::default()
    }).unwrap();
    let mut frame = |w: &mut World3D, t: f32, x: f32, opacity: f32| {
        w.node(car).local = Mat4::from_translation(Vec3::X * x) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        w.set_particle_state(id, Vec3::Y, t, opacity);
        w.advance_particles();
    };
    frame(&mut w, 5., 0., 1.);
    assert!(air(&w, 5.).is_empty() && w.node(id).data.w == 1.);
    // 40 units per second, frames of uneven length: births lie evenly on the way, at the time they belong to.
    let mut t = 5.;
    for i in 0..30 {
        t += if i % 3 == 0 { 0.03 } else { 0.008 };
        frame(&mut w, t, (t - 5.) * 40., 1.);
    }
    let all = air(&w, t);
    assert!((all.len() as f32 - (t - 5.) * 100.).abs() < 2., "{}", all.len());
    // The first step, from rest to full speed, counts as a jump.
    for (p, born, _) in all.iter().filter(|a| a.1 > 5.03) {
        assert!(p.distance(Vec3::new((born - 5.) * 40., 1., 0.)) < 0.01, "{p} {born}");
    }
    // The emitter's rotation turns the velocity.
    let mesh = w.emitters[0].mesh;
    let v = w.meshes[mesh.0].vertices.iter().find(|v| v.attributes[0][1] > 0.).unwrap();
    assert!(Vec3::from(v.normal).distance(Vec3::X) < 1e-5);
    // A respawn 300 units away: nothing is born on the way there.
    let end = (t - 5.) * 40.;
    t += 0.016;
    frame(&mut w, t, end + 300., 1.);
    assert!(air(&w, t).iter().all(|(p, ..)| p.x < end + 0.1 || p.x > end + 299.));
    // Switched off, what is in the air lives on; then the emitter is not drawn.
    let last = air(&w, t).len();
    frame(&mut w, t + 0.1, end + 300., 0.);
    let left = air(&w, t + 0.1).len();
    assert!(left > 0 && left == last && w.node(id).visible && w.node(id).data.w == 0.);
    frame(&mut w, t + 1.1, end + 300., 0.);
    assert!(air(&w, t + 1.1).is_empty() && w.node(id).data.w == 1.);
    // A pause does nothing; a clock set back starts with empty air.
    frame(&mut w, t + 1.5, end, 1.);
    let n = air(&w, t + 1.5).len();
    frame(&mut w, t + 1.5, end, 1.);
    assert_eq!(air(&w, t + 1.5).len(), n);
    frame(&mut w, 0., end, 1.);
    assert!(w.meshes[mesh.0].vertices.iter().all(|v| v.attributes[0][1] == 0.));
    // A long gap fills the air once, never more than `count`.
    frame(&mut w, 60., end, 1.);
    assert_eq!(air(&w, 60.).len(), 100);
}
