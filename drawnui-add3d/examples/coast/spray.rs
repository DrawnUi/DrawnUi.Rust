// Rear tire paths stay on the pavement. Each spray sample carries part of
// the car velocity at release, so plumes lag through turns and under braking.
use super::*;

const STEPS: usize = 11;
const INTERVAL: f32 = 0.045;
const LIMIT: usize = 5;
const TRACK_LIFE: f32 = 8.;
const TRACK_SPAN: f32 = 2.4;

#[derive(Clone, Copy)]
struct Rut {
    from: Sample,
    to: Sample,
}

#[derive(Clone, Copy, Default)]
struct Sample {
    pos: Vec3,
    forward: Vec3,
    speed: f32,
    load: [f32; 2],
    time: f32,
}
impl Sample {
    fn wheel(self, side: f32) -> Vec3 {
        self.pos - self.forward * 1.32 + self.forward.cross(Vec3::Y) * (side * 0.91)
    }
}

#[derive(Default)]
struct Trail {
    samples: [Sample; STEPS],
    len: usize,
}

#[derive(Default)]
pub(super) struct Spray {
    trails: [Trail; GRID],
    nodes: Vec<[NodeId; 2]>,
    used: usize,
    drops: Vec<NodeId>,
    snow_heads: [Option<Sample>; GRID],
    ruts: std::collections::VecDeque<Rut>,
    ink: Vec<NodeId>,
    track_mesh: Option<(MeshId, MaterialId)>,
    drawn: usize,
}

fn intensity(weather: Weather, speed: f32, water: f32) -> f32 {
    if speed <= 0.5 {
        return 0.;
    }
    let film = match weather {
        Weather::Wet => 0.09 + 0.85 * water,
        Weather::Rain => 0.31 + 0.69 * water,
        Weather::Snow => return 0.38 + 0.62 * (speed / 45.).min(1.),
        _ => return 0.,
    };
    film * ((speed - 3.) / 37.).clamp(0., 1.)
}

impl Spray {
    /// Makes the spray's nodes, materials and textures now (they are otherwise made at the first
    /// wet frame), so a prepared weather state can list their programs.
    pub(super) fn prepare(&mut self, w: &mut World3D) {
        if self.nodes.is_empty() {
            self.allocate(w);
        }
    }

    /// One node of each kind shown, for a prepared state's listing only.
    pub(super) fn show_kinds(&self, w: &mut World3D) {
        for &id in self.nodes.iter().take(1).flatten().chain(self.drops.iter().step_by(2).take(2)) {
            w.node(id).visible = true;
        }
    }

    fn allocate(&mut self, w: &mut World3D) {
        // One emitter per rear tire near camera. Older samples still carry
        // diffuse mist around bends and keep their footprints on pavement.
        for i in 0..LIMIT * 2 {
            let id = w
                .add_particles(
                    None,
                    Vec3::ZERO,
                    ParticleSystem3D {
                        count: if i < 2 { 560 } else { 112 },
                        seed: 301 + i as u32,
                        extent: v(0.105, 0.024, 0.002),
                        velocity: v(1.35, 3.75, 0.46),
                        spread: v(2.1, 2.1, 0.14),
                        acceleration: v(0., -11., 0.),
                        lifetime: 0.38,
                        size: if i < 2 {
                            [0.008, 0.023]
                        } else {
                            [0.026, 0.065]
                        },
                        aspect: 1.45,
                        ..Default::default()
                    },
                )
                .unwrap();
            w.node(id).visible = false;
            self.drops.push(id);
        }
        let mesh = w.mesh(quad());
        let materials = [false, true].map(|mist| {
            // Small shared masks. Fine specks ride above softer dirty water.
            let pixels = tex(64, |x, y| {
                let u = (x as f32 - 31.5) / 32.;
                let v = (y as f32 - 31.5) / 32.;
                let grit = noise(x + y * 64);
                let alpha = if mist {
                    let soft = (1. - u * u - v * v).max(0.);
                    soft * (0.36 + 0.34 * grit + 0.30 * noise(x / 5 + y / 5 * 16))
                        + if grit > 0.967 { soft.sqrt() * 0.9 } else { 0. }
                } else {
                    ((1. - u.abs()) * 4.).min(1.) * (0.52 + 0.27 * noise(x) + 0.21 * grit)
                };
                [255, 255, 255, (255. * alpha) as u8]
            });
            let mask = w.texture(Texture::rgba(64, 64, pixels, false));
            let mut m = Material3D {
                shading: Shading::Unlit,
                blend: Blend::Alpha,
                billboard: mist,
                depth_write: false,
                double_sided: true,
                ..Default::default()
            };
            m.textures.insert("baseMap".into(), mask);
            w.material(m)
        });
        self.track_mesh = Some((mesh, materials[0]));
        for _ in 0..LIMIT * STEPS * 2 {
            self.nodes.push(materials.map(|m| {
                let id = w.add(None, mesh, m, Mat4::IDENTITY);
                w.node(id).visible = false;
                w.node(id).casts_shadow = false;
                id
            }));
        }
    }

    pub(super) fn update(
        &mut self,
        w: &mut World3D,
        weather: Weather,
        time: f32,
        poses: &[(Vec3, Vec3); GRID],
        roads: &[(f32, f32, f32); GRID],
        mobile: bool,
    ) {
        for pair in &self.nodes[..self.used] {
            for &node in pair {
                w.node(node).visible = false;
            }
        }
        self.used = 0;
        for &id in &self.drops {
            w.node(id).visible = false;
        }
        for &id in &self.ink[..self.drawn] {
            w.node(id).visible = false;
        }
        self.drawn = 0;
        if weather == Weather::Snow {
            self.snow_tracks(w, time, poses, roads, mobile);
        } else if !self.ruts.is_empty() || self.snow_heads.iter().any(Option::is_some) {
            self.ruts.clear();
            self.snow_heads.fill(None);
        }
        if !matches!(weather, Weather::Wet | Weather::Rain | Weather::Snow) {
            for trail in &mut self.trails {
                trail.len = 0;
            }
            return;
        }
        let mut order: [usize; GRID] = std::array::from_fn(|i| i);
        let distance = |i: usize| poses[i].0.distance_squared(poses[0].0);
        order.sort_unstable_by(|&a, &b| distance(a).total_cmp(&distance(b)));
        // Reserve both tires for every sample, even if some are currently dry.
        let limit = if mobile { 3 } else { LIMIT };
        for (rank, i) in order.into_iter().enumerate() {
            if rank >= limit {
                self.trails[i].len = 0;
                continue;
            }
            let (station, lane, speed) = roads[i];
            self.car(
                w,
                i,
                rank,
                weather,
                time,
                poses[i],
                station,
                lane,
                speed,
                distance(i).sqrt(),
                mobile,
            );
        }
    }

    // Compressed snow stays on road after spray settles, even when source
    // car leaves near group. Store both tire paths in world space.
    fn snow_tracks(
        &mut self,
        w: &mut World3D,
        time: f32,
        poses: &[(Vec3, Vec3); GRID],
        roads: &[(f32, f32, f32); GRID],
        mobile: bool,
    ) {
        let range = if mobile { 45. } else { 75. };
        let mut live = [None; GRID];
        for (i, &(pos, forward)) in poses.iter().enumerate() {
            let (s, _, speed) = roads[i];
            if pos.distance_squared(poses[0].0) > (range + 12.) * (range + 12.) {
                self.snow_heads[i] = None;
                continue;
            }
            let load = tunnel::road_exposure(s - 1.32);
            let to = Sample {
                pos,
                forward,
                time,
                speed,
                load: [load; 2],
            };
            let Some(from) = self.snow_heads[i] else {
                self.snow_heads[i] = Some(to);
                continue;
            };
            let distance = pos.distance(from.pos);
            if distance > 9. || time < from.time || distance < 0.01 {
                self.snow_heads[i] = Some(to);
                continue;
            }
            let rut = Rut { from, to };
            if distance >= TRACK_SPAN || speed <= 0.5 || time - from.time > 0.22 {
                self.snow_heads[i] = Some(to);
                if load > 0. || from.load[0] > 0. {
                    self.ruts.push_back(rut);
                }
            } else {
                live[i] = Some(rut);
            }
        }
        while self
            .ruts
            .front()
            .is_some_and(|r| time - r.to.time >= TRACK_LIFE || self.ruts.len() > 1024)
        {
            self.ruts.pop_front();
        }
        if self.ruts.is_empty() && live.iter().all(Option::is_none) {
            return;
        }
        if self.nodes.is_empty() {
            self.allocate(w);
        }
        let (mesh, material) = self.track_mesh.unwrap();
        let budget = if mobile { 192 } else { 384 };
        let view = (w.camera.target - w.camera.eye).normalize_or_zero();
        for rut in live.iter().flatten().chain(self.ruts.iter().rev()) {
            if self.drawn >= budget {
                break;
            }
            // Do not spend visible track budget on segments behind camera.
            if view.dot(rut.to.pos - w.camera.eye) < -5. {
                continue;
            }
            let d = rut.to.pos.distance(poses[0].0);
            let age = time - rut.to.time;
            let fade = ((range - d) / 12.).clamp(0., 1.) * ((TRACK_LIFE - age) / 4.).clamp(0., 1.);
            let alpha = fade * (rut.from.load[0] + rut.to.load[0]) * 0.39;
            if alpha < 0.005 {
                continue;
            }
            for side in [-1., 1.] {
                let start = rut.from.wheel(side);
                let delta = rut.to.wheel(side) - start;
                if self.drawn == self.ink.len() {
                    let id = w.add(None, mesh, material, Mat4::IDENTITY);
                    w.node(id).casts_shadow = false;
                    self.ink.push(id);
                }
                let node = w.node(self.ink[self.drawn]);
                self.drawn += 1;
                node.visible = true;
                node.local = Mat4::from_scale_rotation_translation(
                    v(0.36, delta.length() + 0.012, 1.),
                    Quat::from_rotation_y((-delta.x).atan2(-delta.z))
                        * Quat::from_rotation_x((delta.y / delta.length()).clamp(-1., 1.).asin() - FRAC_PI_2),
                    start + delta * 0.5 + Vec3::Y * 0.016,
                );
                node.tint = Vec4::new(0.10, 0.13, 0.17, alpha);
            }
        }
    }

    fn car(
        &mut self,
        w: &mut World3D,
        i: usize,
        rank: usize,
        weather: Weather,
        time: f32,
        pose: (Vec3, Vec3),
        station: f32,
        lane: f32,
        speed: f32,
        distance: f32,
        mobile: bool,
    ) {
        let powder = weather == Weather::Snow;
        let range = if mobile { 38. } else { 65. };
        if distance >= range {
            self.trails[i].len = 0;
            return;
        }
        let (pos, forward) = pose;
        if self.trails[i].len == 0 && speed <= 0.5 {
            return;
        }
        if self.nodes.is_empty() {
            self.allocate(w);
        }
        let trail = &mut self.trails[i];
        let head = trail.samples[0];
        if time - head.time > 0.12 || head.pos.distance_squared(pos) > 100. {
            trail.len = 0;
        }
        let mut current = Sample {
            pos,
            forward,
            speed,
            time,
            load: head.load,
        };
        if trail.len == 0 || time - head.time >= INTERVAL {
            let road_right = Quat::from_rotation_y(heading(station)) * Vec3::X;
            current.load = [-1., 1.].map(|side| {
                let offset = current.wheel(side) - pos;
                let s = station + offset.dot(Vec3::Y.cross(road_right));
                let water = if powder {
                    0.
                } else {
                    landscape::tire_water(lane + offset.dot(road_right), s)
                };
                intensity(weather, speed, water) * tunnel::road_exposure(s)
            });
            trail.samples.rotate_right(1);
            trail.samples[0] = current;
            trail.len = (trail.len + 1).min(STEPS);
        }
        let fade = ((range - distance) / 18.).min(1.);
        // Velocity in wheel space. Scale trail length with road speed and
        // reflect outward throw across axle without rotating billboard quads.
        if !powder && speed > 3. {
            let rush = (speed / 52.).min(1.25);
            for (k, side) in [-1., 1.].into_iter().enumerate() {
                let id = self.drops[2 * rank + k];
                let start = current.wheel(side) + Vec3::Y * 0.072;
                let amount = current.load[k] * fade;
                w.set_particle_state(id, start, time, amount.sqrt());
                let node = w.node(id);
                node.local = Mat4::from_cols(
                    (forward.cross(Vec3::Y) * side * rush).extend(0.),
                    (Vec3::Y * rush).extend(0.),
                    (-forward * speed).extend(0.),
                    start.extend(1.),
                );
                node.tint = Vec4::new(0.81, 0.88, 0.96, 0.52);
            }
        }
        let mut end = current;
        for sample in &trail.samples[..trail.len] {
            let age = time - sample.time;
            let life = age / (STEPS as f32 * 0.05);
            for (k, side) in [-1., 1.].into_iter().enumerate() {
                let amount = sample.load[k] * fade * (1. - life).max(0.);
                if amount < 0.005 {
                    continue;
                }
                let [track, spray] = self.nodes[self.used];
                self.used += 1;
                let start = sample.wheel(side);
                let delta = end.wheel(side) - start;
                let length = delta.length();
                if !powder && length > 0.005 {
                    let node = w.node(track);
                    node.visible = true;
                    node.local = Mat4::from_scale_rotation_translation(
                        v(0.36, length + 0.006, 1.),
                        Quat::from_rotation_y((-delta.x).atan2(-delta.z))
                            * Quat::from_rotation_x((delta.y / delta.length()).clamp(-1., 1.).asin() - FRAC_PI_2),
                        start + delta * 0.5 + Vec3::Y * 0.016,
                    );
                    node.tint = Vec4::new(0.009, 0.015, 0.019, amount * 0.76);
                }
                let rush = (sample.speed / 55.).min(1.3);
                let seed = noise((sample.time * 1000.) as i32 + (i * 29 + k) as i32);
                let lift = (rush * (3.4 + seed * 2.) * age - 4.9 * age * age).max(0.);
                let drift = sample.forward.cross(Vec3::Y) * (side * rush * age * (1.4 + 2. * seed));
                let center = start
                    + sample.forward * (sample.speed * age * 0.52)
                    + drift
                    + Vec3::Y * (0.055 + lift);
                let size = 0.18 + rush * (0.44 + if powder { 6.8 } else { 4.8 } * age);
                let detail = if i == 0 && !powder {
                    ((11. - center.distance(w.camera.eye)) / 6.).clamp(0., 1.)
                } else {
                    0.
                };
                let node = w.node(spray);
                node.visible = true;
                node.local = tr(center, v(size * 1.25, size, 1.));
                let color =
                    Vec3::new(0.22, 0.18, 0.13).lerp(Vec3::splat(0.64), (life * 3.).min(1.));
                let density = if powder {
                    (rush * 1.18).min(0.91)
                } else {
                    0.85
                };
                let color = if powder {
                    Vec3::new(0.78, 0.85, 0.95)
                } else {
                    color
                };
                node.tint =
                    color.extend(amount * (age * 17.).min(1.) * density * (1. - 0.66 * detail));
            }
            end = *sample;
        }
    }
}

#[test]
fn spray_needs_precipitation_and_motion() {
    assert_eq!(intensity(Weather::Dry, 55., 1.), 0.);
    assert_eq!(intensity(Weather::Snow, 0., 0.), 0.);
    assert!(intensity(Weather::Snow, 40., 0.) > intensity(Weather::Snow, 8., 0.));
    for mode in [Weather::Wet, Weather::Rain] {
        assert_eq!(intensity(mode, 0., 1.), 0.);
        assert!(intensity(mode, 12., 1.) < intensity(mode, 40., 1.));
        assert!(intensity(mode, 40., 0.) < intensity(mode, 40., 1.));
    }
}

#[test]
fn dense_spray_budget_and_stop() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    let mut spray = Spray::default();
    for mobile in [false, true] {
        let budget = if mobile { 3 } else { LIMIT } * STEPS * 2;
        for frame in 0..50 {
            let time = frame as f32 / 60.;
            w.camera.eye = v(0., 2., 5. - 40. * time);
            let poses = std::array::from_fn(|i| (v(i as f32, 0., -40. * time), Vec3::NEG_Z));
            let roads = [(40. * time, 0., 40.); GRID];
            spray.update(&mut w, Weather::Rain, time, &poses, &roads, mobile);
            assert!(spray.used <= budget);
        }
        assert_eq!(spray.used, budget);
        assert_eq!(spray.drops.len(), LIMIT * 2);
        assert!(spray.drops.iter().any(|&id| w.node(id).visible));
        let poses = [(v(0., 0., -33.), Vec3::NEG_Z); GRID];
        for frame in 50..100 {
            spray.update(
                &mut w,
                Weather::Rain,
                frame as f32 / 60.,
                &poses,
                &[(33., 0., 0.); GRID],
                mobile,
            );
        }
        assert_eq!(spray.used, 0);
        assert!(spray.drops.iter().all(|&id| !w.node(id).visible));
        assert!(spray.nodes.iter().flatten().all(|&id| !w.node(id).visible));
    }
}

#[test]
fn snow_tracks_outlast_powder_then_clear() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    let mut spray = Spray::default();
    for (time, z, speed) in [
        (0., 0., 20.),
        (0.15, -3., 20.),
        (1., -3., 0.),
        (4., -3., 0.),
        (7., -3., 0.),
        (9., -3., 0.),
    ] {
        let mut poses = [(v(200., 0., 0.), Vec3::NEG_Z); GRID];
        poses[0].0 = v(0., 0., z);
        spray.update(
            &mut w,
            Weather::Snow,
            time,
            &poses,
            &[(10., 0., speed); GRID],
            true,
        );
        if time >= 1. {
            assert_eq!(spray.used, 0);
        }
        if time > 0. && time < 8. {
            assert_eq!(spray.drawn, 2);
            let alpha = w.node(spray.ink[0]).tint.w;
            if time <= 4. {
                assert!(alpha > 0.7);
            } else {
                assert!(alpha > 0. && alpha < 0.3);
            }
        }
    }
    assert_eq!(spray.drawn, 0);
    assert!(spray.ink.iter().all(|&id| !w.node(id).visible));
}
