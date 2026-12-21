use super::*;
pub const ENTRY: f32 = 1728.;
pub const EXIT: f32 = 2208.;

pub const APPROACH: f32 = ENTRY - 72.;
const LENGTH: u32 = (EXIT - ENTRY) as u32;
const SIDE: usize = 1024;

// Bake floor illumination in world space. Moving bodywork samples same light pools.
pub fn build(
    w: &mut World3D,
    receivers: &[MaterialId],
    cars: [MaterialId; 3],
    wheels: [MaterialId; 2],
) -> [NodeId; 2] {
    let center = point((ENTRY + EXIT) * 0.5, 0., 0.);
    let mut data = [128, 128, 128, 255].repeat(SIDE * SIDE);
    let mut coords = vec![0u8; SIDE * SIDE * 4];
    for j in 0..=LENGTH * 10 {
        let s = ENTRY + j as f32 * 0.1;
        let fade = enclosure(s);
        let pulse = ((s * std::f32::consts::TAU / 12.).cos() * 0.5 + 0.5).powi(3);
        let gap = ((s + 6.).rem_euclid(12.) - 6.).abs();
        let t = ((gap - 1.8) / 3.2).clamp(0., 1.);
        let fill = 1. - 0.60 * t * t * (3. - 2. * t);
        for i in -85..=85 {
            let x = i as f32 * 0.1;
            let p = (point(s, x, 0.) - center) * 2. + Vec3::splat(SIDE as f32 * 0.5);
            let idx = (p.z as usize * SIDE + p.x as usize) * 4;
            // Signed cross-track position, longitudinal high/low bytes and tangent.
            let along = ((s - ENTRY) * 100.).round() as u16;
            coords[idx..idx + 4].copy_from_slice(&[
                (along >> 8) as u8,
                along as u8,
                ((x + 9.) * 14.).round() as u8,
                ((-heading(s) - 3.) * 70.).round() as u8,
            ]);
            let pool = pulse * (1. - 0.018 * (x.abs() - 3.).powi(2)).max(0.);
            let warm = (x.abs() / 7.).powi(6).min(1.);
            let rgb = Vec3::splat(128.).lerp(
                (v(23., 36., 60.) + v(102., 106., 106.) * pool) * fill + v(37., 12., 0.) * warm,
                fade,
            );
            data[idx + 3] = ((1. - fade) * 255.).round() as u8;
            for k in 0..3 {
                data[idx + k] = rgb[k] as u8;
            }
        }
    }
    let field = w.texture(Texture::rgba(SIDE as i32, SIDE as i32, data, false));
    let steel = w.material(Material3D {
        scenery: true,
        ..Default::default()
    });
    for id in receivers.iter().copied().chain([steel]) {
        let m = w.material_mut(id);
        m.textures.insert("lightField".into(), field);
        if m.fragment.is_none() {
            m.fragment = Some(concat!(
                "#version 330 core\n",
                coast_stage!("headlights.glsl", "beam"),
                "\n",
                lit_stage!()
            ));
        }
        m.uniforms.insert(
            "lightBounds".into(),
            Uniform::Vec4(Vec4::new(
                center.x - SIDE as f32 * 0.25,
                center.z - SIDE as f32 * 0.25,
                2. / SIDE as f32,
                2. / SIDE as f32,
            )),
        );
    }
    let probe = w.texture(Texture::rgba(SIDE as i32, SIDE as i32, coords, false));
    // World-space lookup for track right, exposed grass bank and tunnel enclosure.
    // Two metres per texel. Average around stands to avoid hard lighting transitions.
    let mut ambient = vec![0u8; 512 * 512 * 4];
    let origin = point(LAP * 0.5, 0., 0.) * 0.5;
    for j in 0..(LAP as i32 * 2) {
        let s = j as f32 * 0.5;
        let (sn, cs) = heading(s).sin_cos();
        let green = (-8..=8).filter(|k| !circuit::stands(s + *k as f32)).count() as f32 / 17.;
        let inside = ((s - ENTRY + 2.).min(EXIT - s + 2.) / 10.).clamp(0., 1.);
        for i in -24..=24 {
            let x = i as f32 * 0.5;
            let p = (point(s, x, 0.) - origin) * 0.5 + Vec3::splat(256.);
            let idx = (p.z as usize * 512 + p.x as usize) * 4;
            ambient[idx..idx + 4].copy_from_slice(&[
                (127.5 + 127.5 * cs) as u8,
                (127.5 - 127.5 * sn) as u8,
                (green * (0.62 - 0.068 * x).clamp(0., 1.) * 255.) as u8,
                (inside * 255.) as u8,
            ]);
        }
    }
    let bounce = w.texture(Texture::rgba(512, 512, ambient, false));
    for id in cars
        .into_iter()
        .chain(wheels.into_iter().filter(|_| cfg!(feature = "coast-sksl")))
    {
        let m = w.material_mut(id);
        m.textures.insert("tunnelCoordinates".into(), probe);
        m.uniforms
            .insert("probeRange".into(), Uniform::Vec2([LENGTH as f32, 1.]));
    }
    for id in cars {
        let m = w.material_mut(id);
        if id != cars[2] {
            // Rigid panels use same stage as wing, with zero flex.
            m.vertex = Some(include_str!("wing.vert"));
        }
        m.uniforms.insert("raceMark".into(), Uniform::Float(0.));
        m.uniforms.insert("useVinyl".into(), Uniform::Float(if id == cars[0] { 1. } else { 0. }));
        m.uniforms.insert("windowPane".into(), Uniform::Float(if id == cars[1] { 1. } else { 0. }));
        for (name, s) in [("portalA", crossing::MID - 60.), ("portalB", crossing::MID + 60.)] {
            let p = point(s, 0., 0.);
            let (sin, cos) = heading(s).sin_cos();
            m.uniforms.insert(name.into(), Uniform::Vec4(Vec4::new(p.x, p.z, cos, -sin)));
        }
        // Shared program also draws glass and mirrors. Only paint_finish opts in.
        m.uniforms.insert("lacquer".into(), Uniform::Float(0.));
        m.textures.insert("roadAmbient".into(), bounce);
        m.uniforms
            .insert("roadCenter".into(), Uniform::Vec2([origin.x, origin.z]));
        m.fragment = Some(concat!(
            coast_stage!("reflections.glsl", "paint"),
            "\n",
            include_str!("shared/types.glsl"),
            "\n",
            include_str!("shared/surface.sksl"),
            include_str!("shared/vinyl.sksl"),
            "\n",
            include_str!("shared/vinyl.glsl"),
            include_str!("shared/surface.glsl"),
            "\n",
            coast_stage!("headlights.glsl", "beam"),
            "\n",
            lit_stage!()
        ));
    }
    let mut interior = Material3D {
        double_sided: true,
        scenery: true,
        reflected: true,
        fragment: Some(concat!(
            "#version 330 core\n",
            coast_stage!("headlights.glsl", "beam"),
            "\n",
            include_str!("shared/tunnel_air.glsl"),
            include_str!("tunnel.frag")
        )),
        ..Default::default()
    };
    interior
        .uniforms
        .insert("limits".into(), Uniform::Vec2([ENTRY, EXIT]));
    let grime = tex(512, |x, y| {
        let f = |n: i32, m: i32| {
            landscape::field(x as f32 * n as f32 / 512., y as f32 * m as f32 / 512., m)
        };
        let a = 0.36 * f(11, 7) + 0.31 * f(31, 19) + 0.21 * f(92, 78) + 0.12 * noise(x + y * 512);
        let b = f(185, 4) * 0.5 + f(65, 6) * 0.3 + f(21, 2) * 0.2;
        [
            (255. * a) as u8,
            (255. * b) as u8,
            (255. * noise(x * 131 + y)) as u8,
            255,
        ]
    });
    interior.textures.insert(
        "residue".into(),
        w.texture(Texture::rgba(512, 512, grime, true)),
    );
    let lining = w.material(interior);
    services(w, steel);
    let channels = light_channels(w);
    // Extrude barrel vault along same spline as track. UV.x is signed arch position.
    let mut pos = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    for j in 0..=LENGTH {
        let d = ENTRY + j as f32;
        for i in 0..=34u32 {
            let u = (i as f32 - 17.) / 16.;
            let a = u.clamp(-1., 1.) * FRAC_PI_2;
            let y = if i == 0 || i == 34 {
                -0.35
            } else {
                3.4 + 6.1 * a.cos()
            };
            pos.push(point(d, 7.24 * a.sin(), y).to_array());
            uv.push([
                if i == 0 || i == 34 {
                    u.signum() * 1.44
                } else {
                    u
                },
                d,
            ]);
            let b = j * 35 + i;
            if j < LENGTH && i < 34 {
                idx.extend([b, b + 1, b + 35, b + 35, b + 1, b + 36]);
            }
        }
    }
    let mesh = w.mesh(Mesh3D::from_indexed(pos, vec![[0., -1., 0.]; uv.len()], uv, idx).unwrap());
    let id = w.add(None, mesh, lining, Mat4::IDENTITY);
    w.node(id).casts_shadow = false;
    [id, channels]
}

// Cross section runs from wall to beveled bezel, inset diffuser and lower lip.
// One static mesh follows both sides of the vault. UV.x selects profile face.
fn light_channels(w: &mut World3D) -> NodeId {
    let mat = w.material(Material3D {
        scenery: true,
        double_sided: true,
        fragment: Some(concat!(
            "#version 330 core\n",
            include_str!("shared/tunnel_air.glsl"),
            include_str!("channel.frag")
        )),
        ..Default::default()
    });
    let mut pos = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    let profile = [
        (-0.035, 0.15),
        (0.119, 0.15),
        (0.15, 0.12),
        (0.15, 0.086),
        (0.135, 0.074),
        (0.135, -0.074),
        (0.15, -0.086),
        (0.15, -0.12),
        (0.119, -0.15),
        (-0.035, -0.15),
    ];
    for side in [-1., 1.] {
        let door = if side < 0. { 120 } else { 360 };
        for j in 0..=LENGTH {
            let d = ENTRY + j as f32;
            let base = pos.len() as u32;
            for (i, &(depth, h)) in profile.iter().enumerate() {
                let cross = 7.24 - depth;
                pos.push(point(d, side * cross, 1.40 + h).to_array());
                uv.push([i as f32, d]);
                if i == 0 || j == 0 || (j > door - 3 && j <= door + 2) {
                    continue;
                }
                let b = base + i as u32;
                let k = b - profile.len() as u32;
                idx.extend([k - 1, k, b, b, b - 1, k - 1]);
            }
        }
    }
    let normals = vec![[0., 1., 0.]; pos.len()];
    let mesh = w.mesh(Mesh3D::from_indexed(pos, normals, uv, idx).unwrap());
    let id = w.add(None, mesh, mat, Mat4::IDENTITY);
    w.node(id).casts_shadow = false;
    id
}

fn services(w: &mut World3D, steel: MaterialId) {
    let cube = w.mesh(Mesh3D::cuboid(1., 1., 1.));
    let board = w.mesh(quad());
    let bulb = w.material(Material3D {
        scenery: true,
        shading: Shading::Unlit,
        ..Default::default()
    });
    let icon = w.material(Material3D {
        scenery: true,
        double_sided: true,
        fragment: Some(concat!(
            "#version 330 core\n",
            include_str!("shared/tunnel_air.glsl"),
            include_str!("sign.frag")
        )),
        ..Default::default()
    });
    for i in 0..2 {
        let d = ENTRY + 120. + 240. * i as f32;
        let side = if i % 2 == 0 { -1. } else { 1. };
        let rot = Quat::from_rotation_y(heading(d));
        let at = |x: f32, y: f32, z: f32| point(d, 0., 0.) + rot * v(x * side, y, z);
        let mut part = |x, y, z, size, color, mat| {
            let id = colored(
                w,
                None,
                cube,
                mat,
                Mat4::from_scale_rotation_translation(size, rot, at(x, y, z)),
                color,
            );
            w.node(id).casts_shadow = false;
            w.node(id).max_distance = 205.;
            w.node(id).fade_start = 85.;
        };
        // Recessed steel door behind raised jambs, crash bar and vent slats.
        part(7.16, 1.95, 0., v(0.18, 2.94, 2.15), 0x131f28, steel);
        part(7.054, 1.95, 0., v(0.055, 2.66, 1.74), 0x24625d, steel);
        for k in [-1., 1.] {
            part(7.01, 1.96, k * 0.98, v(0.26, 2.93, 0.17), 0x63727a, steel);
            part(6.98, 1.9, k * 0.81, v(0.13, 2.51, 0.046), 0x182a31, steel);
        }
        part(6.96, 1.83, 0., v(0.14, 0.10, 1.35), 0xb1b6ad, steel);
        part(7.01, 2.64, 0., v(0.07, 0.69, 0.77), 0x121d26, steel);
        for j in 0..6 {
            part(
                6.96,
                2.39 + 0.1 * j as f32,
                0.,
                v(0.07, 0.038, 0.73),
                0x52626c,
                steel,
            );
        }
        part(6.96, 3.44, 0., v(0.37, 0.15, 2.35), 0x444c51, steel);
        part(6.81, 3.35, 0., v(0.14, 0.056, 1.77), 0xc8ffff, bulb);
        // Orange emergency call box with handset, speaker and push button.
        part(7.04, 1.93, 2.02, v(0.32, 1.42, 0.77), 0xff6d0c, steel);
        part(6.86, 2.00, 2.02, v(0.06, 0.91, 0.55), 0x24242a, steel);
        part(6.79, 2.02, 2.15, v(0.1, 0.55, 0.075), 0xe6e9da, steel);
        for k in [-1., 1.] {
            part(
                6.78,
                2.02 + 0.24 * k,
                2.15,
                v(0.13, 0.12, 0.17),
                0xe6e9da,
                steel,
            );
        }
        part(6.79, 1.81, 1.92, v(0.08, 0.13, 0.12), 0xf54415, bulb);
        for (z, phone) in [(0., false), (2.03, true)] {
            let (x, y, size) = if phone {
                (6.72, 3., 0.68)
            } else {
                (6.5, 3.99, 0.98)
            };
            let id = w.add(
                None,
                board,
                icon,
                Mat4::from_scale_rotation_translation(
                    v(size, size, 1.),
                    rot * Quat::from_rotation_y(-side * 0.44),
                    at(x, y, z),
                ),
            );
            let n = w.node(id);
            n.casts_shadow = false;
            n.max_distance = 205.;
            n.fade_start = 85.;
            n.data.x = phone as u8 as f32;
        }
    }
}

pub(super) fn low_beam(s: f32, night: bool) -> f32 {
    if night { 1. } else { enclosure(s) }
}

#[test]
fn low_beams_follow_each_car_through_portals() {
    for (s, level) in [(ENTRY-2.,0.),(ENTRY+6.,0.5),(ENTRY+20.,1.),(EXIT-6.,0.5),(EXIT+2.,0.)] {
        assert!((low_beam(s, false)-level).abs() < 0.001);
        assert_eq!(low_beam(s, true), 1.);
    }
}

pub(super) fn enclosure(s: f32) -> f32 {
    ((s - ENTRY).min(EXIT - s) / 12.).clamp(0., 1.)
}

// Flecks of water or snow carried through portals dry out over 12 m.
// These traces are visual only. Covered pavement has dry grip.
pub(super) fn road_exposure(s: f32) -> f32 {
    let t = enclosure(s.rem_euclid(LAP));
    1. - t * t * (3. - 2. * t)
}

// One instanced footprint for diffuse occlusion under overhead strips.
pub(super) fn contact_shadows(w: &mut World3D) -> [NodeId; GRID] {
    let mesh = w.mesh(quad());
    let mat = w.material(Material3D {
        blend: Blend::Alpha,
        depth_write: false,
        shading: Shading::Unlit,
        // Keep tire contacts in one batch, below additive lamps.
        order: if cfg!(feature = "coast-tuned") { -2 } else { 0 },
        fragment: Some(coast_stage!("contact.frag", "contact")),
        ..Default::default()
    });
    std::array::from_fn(|_| {
        let id = w.add(None, mesh, mat, Mat4::IDENTITY);
        w.node(id).casts_shadow = false;
        id
    })
}

// Depth-tested bounds for integrating both cones in one instanced draw.
pub(super) fn shafts(w: &mut World3D) -> [NodeId; GRID] {
    let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
    let mat = w.material(Material3D {
        blend: Blend::Additive,
        depth_write: false,
        shading: Shading::Unlit,
        order: if cfg!(feature = "coast-tuned") { -1 } else { 0 },
        fragment: Some(coast_stage!("shaft.frag", "shaft")),
        ..Default::default()
    });
    std::array::from_fn(|_| {
        let id = w.add(None, mesh, mat, Mat4::IDENTITY);
        w.node(id).casts_shadow = false;
        id
    })
}

pub(super) fn headlights(
    w: &mut World3D,
    poses: &[(Vec3, Vec3); GRID],
    shafts: &[NodeId; GRID],
    budget: usize,
) {
    // beam.glsl packs 4 groups of 4 beams. Grid can exceed shader capacity.
    const BEAMS: usize = 16;
    let budget = budget.min(BEAMS);
    let mut columns = [Vec4::ZERO; BEAMS];
    let mut ranges = [0.; BEAMS];
    let mut heights = [0.; BEAMS];
    let mut slopes = [0.; BEAMS];
    let mut count = 0;
    // Only limit projected light and volumetric shafts. Keep all visible
    // lamp meshes and all occluders, including cars outside this budget.
    let mut order: [usize; GRID] = std::array::from_fn(|i| i);
    if budget < GRID {
        let distance = |i: usize| poses[i].0.distance_squared(w.camera.eye);
        order[1..].sort_unstable_by(|&a, &b| distance(a).total_cmp(&distance(b)));
    }
    for i in order {
        let (center, forward) = poses[i];
        let id = shafts[i];
        w.node(id).visible = false;
        if w.node(id).tint.w <= 0. || count >= budget || center.distance_squared(w.camera.eye) > 150. * 150. {
            continue;
        }
        let origin = center + forward * 2.22;
        let mut range = 31f32;
        let right = forward.cross(Vec3::Y);
        for &(other, _) in poses {
            let delta = other - origin;
            let ahead = delta.dot(forward);
            if ahead > 1. && ahead < range && delta.dot(right).abs() < 1.6 {
                range = ahead;
            }
        }
        let shaft = w.node(id);
        if shaft.tint.w > 0. {
            let length = (range - 2.1).clamp(0., 11.);
            shaft.visible = length > 0.3;
            let right = forward.cross(Vec3::Y);
            // Place volume at projector plane. Match extent in coastShaft.
            let start = center + forward * 2.24;
            shaft.local = Mat4::from_cols(
                (right * (1.8 + length * 0.87)).extend(0.),
                Vec3::Y.extend(0.),
                (-forward * length).extend(0.),
                (start + forward * (length * 0.5) + Vec3::Y * 0.5).extend(1.),
            );
            shaft.data = Vec4::new(start.x, start.z, forward.x, forward.z);
            shaft.tint.x = length;
            shaft.tint.y = start.y;
            shaft.tint.z = forward.y;
        }
        columns[count] = Vec4::new(origin.x, origin.z, forward.x, forward.z);
        heights[count] = origin.y;
        slopes[count] = forward.y;
        ranges[count] = range;
        count += 1;
    }
    let uniforms = &mut w.scene_uniforms;
    for (name, c) in ["lamps0", "lamps1", "lamps2", "lamps3"]
        .into_iter()
        .zip(columns.chunks_exact(4))
    {
        let value = Uniform::Matrix(Mat4::from_cols(c[0], c[1], c[2], c[3]));
        if let Some(v) = uniforms.get_mut(name) {
            *v = value;
        } else {
            uniforms.insert(name.into(), value);
        }
    }
    for (name, value) in [
        ("beamHeight", Uniform::Matrix(Mat4::from_cols_array(&heights))),
        ("beamSlope", Uniform::Matrix(Mat4::from_cols_array(&slopes))),
        ("beamRange", Uniform::Matrix(Mat4::from_cols_array(&ranges))),
        ("beamCount", Uniform::Float(count as f32)),
    ] {
        if let Some(v) = uniforms.get_mut(name) {
            *v = value;
        } else {
            uniforms.insert(name.into(), value);
        }
    }
}
