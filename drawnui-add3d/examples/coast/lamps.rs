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

// Anchor additive billboards just ahead of Shaka's emitting surfaces in
// car space. World3D applies facing independently for each mirror and camera.
pub(super) struct FrontGlow {
    projectors: [[NodeId; 2]; 2],
    guides: [[NodeId; 7]; 2],
}

impl FrontGlow {
    pub fn new(w: &mut World3D, car: NodeId) -> Self {
        let mut source = |side: f32, p: Vec3, outward: f32, size, pixels, power, range| {
            w.add_glow(Some(car), v(side * (p.x + outward * 0.018), p.y, p.z - 0.015), Glow3D {
                size,
                min_pixels: pixels,
                direction: v(side * outward, 0., -1.),
                power,
                fade_start: range * 0.65,
                max_distance: range,
                ..Default::default()
            })
        };
        let projectors = [-1., 1.].map(|side| [
            source(side, v(0.589, 0.556, -2.243), 0., 0.46, 18., 1.85, 250.),
            source(side, v(0.687, 0.586, -2.199), 0.42, 0.29, 15., 0.85, 135.),
        ]);
        // Short range only. At distance running strip and outer projector merge.
        let guides = [-1., 1.].map(|side| [
            v(0.524, 0.541, -2.266), v(0.557, 0.582, -2.247),
            v(0.611, 0.613, -2.220), v(0.673, 0.634, -2.188),
            v(0.743, 0.636, -2.146), v(0.786, 0.619, -2.112),
            v(0.817, 0.592, -2.079),
        ].map(|p| {
            // Guide wraps around fender. Face its halo along local lens
            // normal so it stays visible in oblique finish and garage views.
            let outward = 0.3 + (p.x - 0.52) * 2.;
            source(side, p, outward, 0.19, 10., 0.85, 19.)
        }));
        Self { projectors, guides }
    }

    pub fn update(&self, w: &mut World3D, beam: f32, visibility: f32, distance: f32) {
        let ice = v(0.59, 0.79, 1.);
        for [low, running] in self.projectors {
            w.node(low).visible = beam > 0.;
            w.node(low).tint = ice.extend(1.32 * beam * visibility);
            w.node(running).tint = ice.extend((1.08 + 0.14 * beam) * visibility);
        }
        // Near camera resolves actual continuous LED mesh. Fade in helper
        // sprites only as strip narrows, avoiding isolated dots on bodywork.
        let guide = ((distance - 3.0) / 2.0).clamp(0., 1.);
        for strip in self.guides {
            for id in strip {
                let node = w.node(id);
                node.visible = guide > 0. && distance < 20.;
                node.tint = ice.extend((0.37 + 0.04 * beam) * visibility * guide);
            }
        }
    }
}

#[test]
fn front_glows_follow_low_beams_without_extinguishing_running_lamps() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    let root = w.group(None, Mat4::IDENTITY);
    let glow = FrontGlow::new(&mut w, root);
    for beam in [0., 0.5, 1., 0.] {
        glow.update(&mut w, beam, 1., 4.);
        for [low, running] in glow.projectors {
            assert_eq!(w.node(low).visible, beam > 0.);
            assert_eq!(w.node(low).tint.w, 1.32 * beam);
            assert!(w.node(running).tint.w >= 1.);
            assert!(w.node(running).data.w >= 15.);
            assert!(w.node(low).data.z < 0.);
        }
        for (side, strip) in [-1., 1.].into_iter().zip(glow.guides) {
            for id in strip {
                let n = w.node(id);
                assert!(n.visible && n.tint.w > 0. && n.data.w >= 10.);
                assert!(n.data.x * side > 0. && n.data.z < 0.);
            }
        }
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
