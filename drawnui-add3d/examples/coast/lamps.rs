use super::*;

// One instanced glow material. Lamp positions also drive light on nearby
// surfaces, including both moving boats. Keep fragment work spatially bounded.
pub(super) struct Lamps {
    stands: Vec<Vec3>,
    boats: [NodeId; 3],
    lights: Vec<(NodeId, Option<NodeId>, Vec3, f32)>,
    enabled: bool,
    fogged: bool,
    sources: Vec<PointLight3D>,
}

impl Lamps {
    pub fn new(w: &mut World3D, boats: [NodeId; 3]) -> Self {
        let mut lights = Vec::new();
        let mut add = |parent, p, size: f32, color: u32| {
            let id = w.add_glow(
                parent,
                p,
                Glow3D {
                    size,
                    color: tint(color).truncate(),
                    intensity: 1.08,
                    min_pixels: if size > 3. { 16. } else { 9. },
                    fade_start: 215.,
                    max_distance: 390.,
                    ..Default::default()
                },
            );
            w.node(id).visible = false;
            lights.push((id, parent, p, size));
        };
        let mut stands = Vec::new();
        for (start, end) in circuit::GRANDSTANDS {
            for d in (start + 4..end).step_by(12) {
                let p = point(d as f32, -7.87, 8.13);
                stands.push(p);
                add(None, p, 5.6, 0xffefce);
                for offset in [-0.46, 0.46] {
                    add(None, point(d as f32 + offset, -7.87, 8.13), 2.35, 0xfff7df);
                }
            }
        }
        for boat in boats {
            for side in [-1., 1.] {
                for z in [-2., 0., 2., 4.] {
                    add(Some(boat), v(side * 2.55, 2.47, z), 1.72, 0xffcc86);
                }
                add(
                    Some(boat),
                    v(side * 1.25, 5.71, 1.3),
                    2.3,
                    if side < 0. { 0xff3026 } else { 0x48ffb0 },
                );
            }
            add(Some(boat), v(0., 7.21, 3.8), 2.9, 0xd6eeff);
        }
        Self {
            stands,
            boats,
            lights,
            enabled: false,
            fogged: false,
            sources: Vec::with_capacity(12),
        }
    }

    /// The lamps of a prepared state (World3D::prepare_state's copy): on or off, with the stands'
    /// point lights when on, so the copy asks for the lit programs the night frames use.
    pub fn show(&self, w: &mut World3D, enabled: bool) {
        for &(id, ..) in &self.lights {
            w.node(id).visible = enabled;
        }
        let lights: Vec<_> = if enabled {
            self.stands.iter().take(8).map(|&position| PointLight3D {
                position,
                color: v(1., 0.81, 0.57),
                intensity: 1.37,
                radius: 20.,
            }).collect()
        } else {
            Vec::new()
        };
        w.set_point_lights(&lights);
    }

    /// Point lights sent to the shaders this frame (each lit pixel evaluates all of them).
    pub fn count(&self) -> usize {
        if self.enabled { self.sources.len() } else { 0 }
    }

    pub fn update(
        &mut self,
        w: &mut World3D,
        enabled: bool,
        lightweight: bool,
        fog: bool,
        cars: &[(Vec3, Vec3); GRID],
        brakes: &[f32; GRID],
    ) {
        if self.enabled != enabled {
            self.enabled = enabled;
            for &(id, ..) in &self.lights {
                w.node(id).visible = enabled;
            }
            if !enabled {
                w.set_point_lights(&[]);
            }
        }
        if !enabled {
            return;
        }
        let eye = w.camera.eye;
        if fog || self.fogged {
            self.fogged = fog;
            for &(id, parent, local, size) in &self.lights {
                let position =
                    parent.map_or(local, |boat| w.node(boat).local.transform_point3(local));
                let light = if fog {
                    weather::transmission(w.atmosphere, eye, position).sqrt()
                } else {
                    1.
                };
                let node = w.node(id);
                node.tint.w = 1.08 * light;
                node.local = tr(local, Vec3::splat(size * (1. + 1.7 * (1. - light))));
            }
        }
        let focus = eye + (w.camera.target - eye).normalize_or_zero() * 29.;
        self.stands.sort_unstable_by(|a, b| {
            a.distance_squared(focus)
                .total_cmp(&b.distance_squared(focus))
        });
        let lights = &mut self.sources;
        lights.clear();
        for &position in self.stands.iter().take(8) {
            let weight = ((48. - position.distance(focus)) / 13.).clamp(0., 1.);
            if weight > 0. {
                lights.push(PointLight3D {
                    position,
                    color: v(1., 0.81, 0.57),
                    intensity: 1.37 * weight,
                    radius: 20.,
                });
            }
        }
        for id in self.boats {
            let position = w.node(id).local.transform_point3(v(0., 4.8, 1.));
            let weight = ((130. - position.distance(eye)) / 45.).clamp(0., 1.);
            if weight > 0. {
                lights.push(PointLight3D {
                    position,
                    color: v(1., 0.58, 0.25),
                    intensity: 1.12 * weight,
                    radius: 14.,
                });
            }
        }
        // Use last slots for nearby red spill. Distant lamps remain visible
        // through their glow nodes independently of this shading budget.
        let mut near: [usize; GRID] = std::array::from_fn(|i| i);
        let distance = |i: usize| cars[i].0.distance_squared(eye);
        near.sort_unstable_by(|&a, &b| distance(a).total_cmp(&distance(b)));
        for i in near {
            let (p, forward) = cars[i];
            if lights.len() == 12 || distance(i) > 36. * 36. {
                break;
            }
            if (p - eye).dot(forward) < 0. {
                continue;
            }
            let weight = ((36. - distance(i).sqrt()) / 16.).min(1.);
            lights.push(PointLight3D {
                position: p - forward * 2.45 + Vec3::Y * 0.68,
                color: v(1., 0.016, 0.005),
                intensity: weight * if brakes[i] > 0. { 1.65 } else { 0.38 },
                radius: 2.35,
            });
        }
        // Keep all visible emitters. Bound per-fragment spill on smaller GPUs.
        if lightweight {
            lights.sort_by(|a, b| {
                let score = |p: &PointLight3D| p.position.distance_squared(eye) / (p.radius * p.radius);
                score(a).total_cmp(&score(b))
            });
            lights.truncate(3);
        }
        w.set_point_lights(lights);
    }
}

pub(super) fn rear(w: &mut World3D, parent: NodeId) -> [NodeId; 2] {
    [-1., 1.].map(|side| {
        w.add_glow(
            Some(parent),
            coupe::rear_emitter(side),
            Glow3D {
                size: 1.08,
                min_pixels: 12.,
                direction: Vec3::Z,
                power: 1.55,
                fade_start: 190.,
                max_distance: 335.,
                ..Default::default()
            },
        )
    })
}

pub(super) fn rear_tint(distance: f32, braking: bool, night: bool, rain: bool) -> Vec4 {
    let far = ((distance - 9.) / 38.).clamp(0., 1.);
    let visible = if night {
        0.38 + far * 0.69
    } else {
        0.16 + far * 0.16
    };
    let mist = if rain { 1.18 } else { 1. };
    let color = if braking {
        v(1., 0.13, 0.045)
    } else {
        v(1., 0.035, 0.012)
    };
    color.extend(visible * mist * if braking { 2.25 } else { 1. })
}

#[test]
fn distant_rear_lights_keep_brake_contrast() {
    let mut world = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    let car = world.group(None, Mat4::IDENTITY);
    for id in rear(&mut world, car) {
        let light = world.node(id);
        assert!(light.fade_start >= 180. && light.max_distance >= 300.);
        assert!(light.data.w >= 8. && light.data.z > 0.);
    }
    for distance in [6., 50., 160.] {
        let running = rear_tint(distance, false, true, true);
        assert!(rear_tint(distance, true, true, true).w > running.w * 1.5);
        assert!(running.w > rear_tint(distance, false, false, false).w);
    }
}
