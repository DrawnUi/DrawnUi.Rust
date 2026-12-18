use super::*;

const COUNT: usize = 80;
const PUFFS: usize = 36;
const TOTAL: usize = COUNT + PUFFS;

#[derive(Clone, Copy, Default)]
struct Puff {
    pos: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    soot: f32,
    seed: f32,
    density: f32,
}

#[derive(Clone, Copy, Default)]
struct Ember {
    pos: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    width: f32,
}

pub(super) struct Sparks {
    particles: [Ember; COUNT],
    smoke: [Puff; PUFFS],
    next: usize,
    contact: [f32; 2],
    gap: [f32; 2],
    serial: i32,
    cooldown: [f32; 2],
    bumper: [f32; 2],
}
impl Default for Sparks {
    fn default() -> Self {
        Self {
            particles: [Ember::default(); COUNT],
            smoke: [Puff::default(); PUFFS],
            next: 0,
            contact: [0.; 2],
            gap: [1.; 2],
            serial: 0,
            cooldown: [0.; 2],
            bumper: [0.; 2],
        }
    }
}
impl Sparks {
    pub fn nodes(w: &mut World3D) -> [NodeId; TOTAL] {
        let mesh = w.mesh(quad());
        let mat = w.material(Material3D {
            blend: Blend::Additive,
            order: 1,
            depth_write: false,
            double_sided: true,
            shading: Shading::Unlit,
            fragment: Some(include_str!("spark.frag")),
            ..Default::default()
        });
        let smoke = w.material(Material3D {
            blend: Blend::Alpha,
            depth_write: false,
            billboard: true,
            double_sided: true,
            shading: Shading::Unlit,
            fragment: Some(include_str!("smoke.frag")),
            ..Default::default()
        });
        std::array::from_fn(|i| {
            let mat = if i < COUNT { mat } else { smoke };
            let id = w.add(None, mesh, mat, Mat4::IDENTITY);
            w.node(id).casts_shadow = false;
            id
        })
    }
    pub fn step(&mut self, dt: f32) {
        for gap in &mut self.gap {
            *gap += dt;
        }
        for e in &mut self.smoke {
            if e.age >= e.life {
                continue;
            }
            e.age += dt;
            e.pos += e.velocity * dt;
            e.velocity *= (-2.4 * dt).exp();
            e.velocity.y += 3. * dt;
        }
        for timer in self.cooldown.iter_mut().chain(self.bumper.iter_mut()) {
            *timer = (*timer - dt).max(0.);
        }
        for e in &mut self.particles {
            if e.age >= e.life {
                continue;
            }
            e.age += dt;
            e.velocity.y -= 17. * dt;
            e.pos += e.velocity * dt;
            if e.pos.y < 0.075 {
                e.pos.y = 0.075;
                e.velocity.y = e.velocity.y.abs() * 0.42;
            }
        }
    }
    // Positive inward points toward driver's right. Rate limit per side, not per frame.
    pub fn scrape(&mut self, s: f32, edge: f32, inward: f32, speed: f32, slip: f32) {
        let side = (inward > 0.) as usize;
        let timer = &mut self.cooldown[side];
        if *timer > 0. || slip < 1.5 {
            return;
        }
        let energy = (slip / 22.).min(1.);
        *timer = 0.068 - 0.036 * energy;

        let gap = self.gap[side];
        self.contact[side] = if gap > 0.12 {
            0.
        } else {
            self.contact[side] + gap
        };
        self.gap[side] = 0.;
        let soot = ((self.contact[side] - 0.10) / 0.65).clamp(0., 1.);
        self.emit(s, edge, inward, speed, energy, soot, false);
    }
    pub fn impact(&mut self, s: f32, x: f32, half_width: f32, speed: f32, closing: f32, sign: f32) {
        let timer = &mut self.bumper[(sign > 0.) as usize];
        if closing < 2. || *timer > 0. {
            return;
        }
        *timer = 0.20;
        let energy = (closing / 18.).min(1.);
        for side in [-1., 1.] {
            self.emit(
                s,
                x + side * half_width * 0.74,
                side,
                speed,
                energy,
                0.22 * energy,
                true,
            );
        }
    }
    fn emit(
        &mut self,
        s: f32,
        edge: f32,
        inward: f32,
        speed: f32,
        energy: f32,
        soot: f32,
        impact: bool,
    ) {
        let basis = Quat::from_rotation_y(heading(s));
        let origin = point(s, edge, if impact { 0.56 } else { 0.34 });
        let seed = noise(self.serial);
        self.smoke[self.next] = Puff {
            pos: origin + basis * v(0., 0.09 + seed * 0.09, 0.),
            velocity: basis
                * v(
                    inward * (0.55 + seed),
                    0.74 + seed * 0.62,
                    -speed * (0.52 + 0.20 * seed),
                ),
            age: 0.,
            life: 0.48 + seed * 0.20,
            soot,
            seed,
            density: (0.45 + 0.55 * energy) * (1. - 0.4 * tunnel::enclosure(s)),
        };
        self.next = (self.next + 1) % PUFFS;
        for _ in 0..(5 + (energy * 13.) as usize) {
            self.serial = self.serial.wrapping_add(1);
            let seed = self.serial.wrapping_mul(11);
            let n = |i| noise(seed.wrapping_add(i));
            self.particles[self.serial as usize % COUNT] = Ember {
                pos: origin + basis * v(0., n(0) * 0.24, n(1) * 0.24),
                velocity: basis
                    * v(
                        inward * (0.4 + n(2) * 4.8) * if impact { 1.9 } else { 1. },
                        -2.7 + n(3) * 6.2 + if impact { energy * 3.6 } else { 0. },
                        -speed * (0.16 + 0.46 * n(4)) + n(5) * 6.,
                    ),
                life: 0.09 + n(6) * 0.21,
                age: 0.,
                width: 0.027 + n(7) * 0.036,
            };
        }
    }
    pub fn draw(&self, w: &mut World3D, nodes: &[NodeId; TOTAL], velocity: Vec3) {
        let eye = w.camera.eye;
        for (e, &id) in self.smoke.iter().zip(&nodes[COUNT..]) {
            let node = w.node(id);
            node.visible = e.age < e.life;
            if !node.visible {
                continue;
            }
            let age = e.age / e.life;
            let size = 0.42 + age * (1.8 + e.seed);
            node.local = tr(e.pos, v(size * 1.15, size, 1.));
            node.data = Vec4::new(age, e.soot, e.seed, e.density);
        }
        for (e, &id) in self.particles.iter().zip(nodes) {
            let node = w.node(id);
            node.visible = e.age < e.life;
            if !node.visible {
                continue;
            }
            let trail = (e.velocity - velocity) * 0.013;
            let axis = trail.normalize_or(Vec3::Y);
            let side = axis.cross(eye - e.pos).normalize_or(Vec3::X);
            node.local = Mat4::from_cols(
                (side * e.width).extend(0.),
                (axis * trail.length().clamp(0.075, 0.54)).extend(0.),
                side.cross(axis).extend(0.),
                e.pos.extend(1.),
            );
            node.data.x = 1. - e.age / e.life;
        }
    }
    #[cfg(test)]
    pub fn active(&self) -> bool {
        self.particles.iter().any(|e| e.age < e.life)
    }
}

#[test]
fn soot_tracks_continuous_contact_per_side() {
    let mut fx = Sparks::default();
    for _ in 0..120 {
        fx.step(1. / 120.);
        fx.scrape(0., 6.3, -1., 39., 39.);
    }
    assert_eq!(fx.smoke[fx.next - 1].soot, 1.);
    fx.scrape(0., -6.3, 1., 39., 39.);
    assert_eq!(fx.smoke[fx.next - 1].soot, 0.);
    fx.step(0.2);
    fx.scrape(0., 6.3, -1., 39., 39.);
    assert_eq!(fx.smoke[fx.next - 1].soot, 0.);
    fx.step(0.8);
    assert!(fx.smoke.iter().all(|p| p.age >= p.life));
}
