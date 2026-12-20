use super::*;

// One moving anchor per collision burst, with GPU spread inside each group.
const COUNT: usize = 12;
const PUFFS: usize = 36;
const FLAMES: usize = COUNT + PUFFS;
const LAYERS: usize = 4;
const EXHAUST_SMOKE: usize = FLAMES + 2 * LAYERS;
const WAKE_PUFFS: usize = 3;
const TOTAL: usize = EXHAUST_SMOKE + 2 * WAKE_PUFFS;

// Axial flame profile. The same additive gradient as impact sparks fades
// across each section, with its brightest band just past the base.
fn jet_profile() -> Mesh3D {
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut indices = Vec::new();
    for (depth, radius, heat_uv) in [
        (0., 0.46, 0.23),
        (0.16, 0.5, 0.44),
        (0.38, 0.39, 0.55),
        (0.68, 0.21, 0.61),
        (0.90, 0.08, 0.68),
        (1., 0.004, 0.79),
    ] {
        let n = pos.len() as u32;
        pos.extend([[-radius, depth, 0.], [radius, depth, 0.]]);
        uv.extend([[0., heat_uv], [1., heat_uv]]);
        if n > 0 {
            indices.extend([n - 2, n - 1, n, n, n - 1, n + 1]);
        }
    }
    Mesh3D::from_indexed(pos, vec![[0., 0., 1.]; uv.len()], uv, indices).unwrap()
}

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
    ground: f32,
    pos: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    energy: f32,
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
        let jet = w.mesh(jet_profile());
        let mat = w.material(Material3D {
            blend: Blend::Additive,
            order: 1,
            depth_write: false,
            double_sided: true,
            shading: Shading::Unlit,
            fragment: Some(include_str!("spark.frag")),
            ..Default::default()
        });
        std::array::from_fn(|i| {
            if i < FLAMES || i >= EXHAUST_SMOKE {
                let hot = i < COUNT;
                let exhaust = i >= EXHAUST_SMOKE;
                let id = w
                    .add_particles(
                        None,
                        Vec3::ZERO,
                        ParticleSystem3D {
                            count: if hot { 16 } else { 10 },
                            seed: 47 + i as u32 * 37,
                            extent: Vec3::splat(if hot { 0.07 } else { 0.09 }),
                            velocity: Vec3::ZERO,
                            spread: if hot {
                                v(3., 1.7, 4.)
                            } else {
                                v(0.68, 0.48, 0.68)
                            },
                            lifetime: if hot { 0.23 } else { 0.58 },
                            size: if hot {
                                [0.049, 0.018]
                            } else if exhaust {
                                [0.12, 0.32]
                            } else {
                                [0.24, 0.74]
                            },
                            aspect: if hot { 2.3 } else { 0.91 },
                            additive: hot,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                w.node(id).visible = false;
                return id;
            }
            let tapered = (FLAMES..EXHAUST_SMOKE).contains(&i) && (i - FLAMES) % LAYERS != 0;
            let id = w.add(None, if tapered { jet } else { mesh }, mat, Mat4::IDENTITY);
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
            if e.pos.y < e.ground + 0.075 {
                e.pos.y = e.ground + 0.075;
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
        let basis = road_rotation(s, heading(s));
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
        self.serial = self.serial.wrapping_add(1);
        self.particles[self.serial as usize % COUNT] = Ember {
            ground: altitude(s),
            pos: origin,
            velocity: basis
                * v(
                    inward * if impact { 4. } else { 2. },
                    1.1 + if impact { energy * 2.8 } else { seed },
                    -speed * (0.22 + seed * 0.20),
                ),
            life: 0.17 + energy * 0.11,
            age: 0.,
            energy,
        };
    }
    pub fn draw(&self, w: &mut World3D, nodes: &[NodeId; TOTAL]) {
        for (e, &id) in self.smoke.iter().zip(&nodes[COUNT..]) {
            if e.age >= e.life {
                w.node(id).visible = false;
                continue;
            }
            let age = e.age / e.life;
            let size = 0.42 + age * (1.8 + e.seed);
            let density = e.density * (1. - age).powi(2);
            w.set_particle_state(id, e.pos, e.age, density);
            let node = w.node(id);
            node.local = tr(e.pos, Vec3::splat(size));
            node.tint = v(0.69, 0.68, 0.66)
                .lerp(v(0.14, 0.13, 0.12), e.soot)
                .extend(0.19);
        }
        for (e, &id) in self.particles.iter().zip(nodes) {
            if e.age >= e.life {
                w.node(id).visible = false;
                continue;
            }
            let age = e.age / e.life;
            w.set_particle_state(id, e.pos, e.age, (1. - age) * (0.48 + 0.52 * e.energy));
            let node = w.node(id);
            let radius = 0.21 + age * 1.6;
            node.local = tr(e.pos, v(radius, radius.min(e.pos.y * 1.9), radius));
            node.tint = Vec4::new(1.8, 1.12 - 0.75 * age, 0.24 * (1. - age), 1.);
        }
    }
    #[cfg(test)]
    pub fn active(&self) -> bool {
        self.particles.iter().any(|e| e.age < e.life)
    }
}

#[test]
fn collision_emitters_expire() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    let nodes = Sparks::nodes(&mut w);
    let mut fx = Sparks::default();
    fx.impact(120., 0., 1., 24., 15., 1.);
    fx.draw(&mut w, &nodes);
    assert!(nodes[..COUNT].iter().any(|&id| w.node(id).visible));
    assert!(nodes[COUNT..FLAMES].iter().any(|&id| w.node(id).visible));
    fx.step(0.35);
    fx.draw(&mut w, &nodes);
    assert!(nodes[..COUNT].iter().all(|&id| !w.node(id).visible));
    assert!(nodes[COUNT..FLAMES].iter().any(|&id| w.node(id).visible));
    fx.step(0.5);
    fx.draw(&mut w, &nodes);
    assert!(nodes[..FLAMES].iter().all(|&id| !w.node(id).visible));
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

// Separate from collisions: exhaust stays attached to vibrating pipe mounts
// and uses existing additive ember and soft smoke materials.
#[derive(Default)]
pub(super) struct Afterfire {
    coast: f64,
    age: Option<f32>,
}

impl Afterfire {
    const REARM_SECONDS: f64 = 3.;

    // Return ignition edge once so sound and both exhaust jets share timing.
    pub fn step(&mut self, dt: f32, press: bool, held: bool) -> bool {
        if dt <= 0. {
            return false;
        }
        self.age = self.age.map(|a| a + dt).filter(|&a| a < 0.38);
        let ignite = press && self.coast >= Self::REARM_SECONDS;
        if ignite {
            self.age = Some(0.);
        }
        self.coast = if press || held {
            0.
        } else {
            (self.coast + f64::from(dt)).min(Self::REARM_SECONDS)
        };
        ignite
    }

    pub fn draw(
        &self,
        w: &mut World3D,
        nodes: &[NodeId; TOTAL],
        pipes: Mat4,
        speed: f32,
        driver: bool,
    ) {
        for &id in &nodes[FLAMES..] {
            w.node(id).visible = false;
        }
        let Some(t) = self.age.filter(|_| !driver) else {
            return;
        };
        let eye = w.camera.eye;
        for (i, x) in [-0.69, 0.69].into_iter().enumerate() {
            let origin = pipes.transform_point3(v(x, 0.281, 2.256));
            let axis = pipes.transform_vector3(Vec3::Z).normalize();
            let side = axis.cross(eye - origin).normalize_or(Vec3::X);
            let phase = t * 113. + i as f32 * 2.7;
            let flicker = phase.sin();
            if t < 0.18 {
                // Ignite inside the bore, push through the lip, then let the
                // tail catch the front. Distances are relative to chrome rim.
                let travel = (t / 0.074).min(1.);
                let decay = ((t - 0.074) / 0.106).max(0.);
                let surge = travel * (2. - travel);
                let pulse = (1. - decay * decay) * (0.9 + 0.1 * flicker);
                let base = -0.046 + 0.041 * surge + 0.12 * decay * decay;
                let tip = -0.012 + surge * (0.255 + 0.013 * flicker) + 0.045 * decay;
                let start = FLAMES + LAYERS * i;
                let bore = w.node(nodes[start]);
                bore.visible = true;
                bore.local = pipes * tr(v(x, 0.281, 2.210), v(0.31, 0.248, 1.));
                bore.data.x = 0.34 * pulse * (1. - decay);

                // Soft orange sheath, shorter yellow core and an uneven tongue.
                // Only width faces camera. Thrust always follows the exhaust.
                for (j, (width, length, heat, curl)) in [
                    (0.282, 1., 0.50, 0.035),
                    (0.156, 0.76, 1., 0.018),
                    (0.095, 0.88, 0.46, 0.145),
                ]
                .into_iter()
                .enumerate()
                {
                    let node = w.node(nodes[start + 1 + j]);
                    let wave = (phase * 0.71 + j as f32 * 2.1).sin();
                    let direction =
                        axis + Vec3::Y * (0.035 + 0.032 * flicker) + side * (curl * wave);
                    node.visible = true;
                    node.local = Mat4::from_cols(
                        (side * width * (1. - 0.64 * decay)).extend(0.),
                        (direction * (tip - base) * length * (1. + 0.07 * wave)).extend(0.),
                        side.cross(axis).extend(0.),
                        (origin + axis * base).extend(1.),
                    );
                    node.data.x = heat * pulse;
                }
            }
            // Smoke trails each pulse in the slipstream. Keep travel in car
            // space so switching cameras cannot reverse the direction of drift.
            let wake = pipes.transform_vector3(Vec3::X).normalize();
            let flow = 2.2 + 0.115 * speed.min(65.);
            for j in 0..WAKE_PUFFS {
                let elapsed = t - j as f32 * 0.044;
                if !(0.0..0.29).contains(&elapsed) {
                    continue;
                }
                let age = elapsed / 0.29;
                let id = nodes[EXHAUST_SMOKE + i * WAKE_PUFFS + j];
                let distance = 0.09 + flow * elapsed;
                let seed = 0.31 + i as f32 * 0.4 + j as f32 * 0.173;
                let offset = (seed * 24.).sin() * age * 0.15;
                let pos = origin + axis * distance + wake * offset;
                let width = 0.22 + age * 0.79;
                w.set_particle_state(id, pos, elapsed, (1. - age) * (0.94 - 0.17 * j as f32));
                let node = w.node(id);
                node.local = tr(pos, v(width, 0.19 + age * 0.40, width));
                node.tint = Vec4::new(0.21, 0.19, 0.17, 0.14);
            }
        }
    }
}

#[test]
fn exhaust_requires_three_seconds_off_gas_and_new_press() {
    let mut fx = Afterfire::default();
    fx.step(2.99, false, false);
    fx.step(0.016, true, true);
    assert!(fx.age.is_none());
    for _ in 0..180 {
        fx.step(1. / 60., false, false);
    }
    assert!(fx.step(0.016, true, true));
    assert_eq!(fx.age, Some(0.));
    assert!(!fx.step(0., false, false));
    assert_eq!(fx.age, Some(0.));
    assert!(!fx.step(0.4, false, true));
    fx.step(6., false, true);
    fx.step(0.016, true, true);
    assert!(fx.age.is_none());
}
