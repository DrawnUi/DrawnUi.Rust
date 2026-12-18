use super::*;

const NAVY: [u8; 4] = [2, 5, 18, 255];
const GOLD: [u8; 4] = [255, 153, 2, 255];
const WHITE: [u8; 4] = [247, 247, 239, 255];

// Four UV regions cover hood/roof, bumper, flanks and wing.
fn vinyl(x: i32, y: i32) -> [u8; 4] {
    let index = (x / 512 + 2 * (y / 512)) as usize;
    let mut ink = panel(2 * (x % 512), 2 * (y % 512), index);
    if ink == GOLD {
        ink = [
            GOLD,
            [6, 228, 202, 255],
            [222, 6, 30, 255],
            [16, 48, 204, 255],
        ][index]
    }
    ink
}
fn number(index: usize, x: i32, y: i32) -> [u8; 4] {
    // Ten digits in five rows, high bit on left.
    let digits = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 2, 2],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let id = [[7, 5], [2, 6], [9, 3], [4, 8]][index][(x / 4) as usize];
    if x % 4 != 3 && digits[id][y as usize] & (4 >> (x % 4)) != 0 {
        WHITE
    } else {
        NAVY
    }
}
fn panel(x: i32, y: i32, index: usize) -> [u8; 4] {
    let row = y / 256;
    let y = y % 256;
    let u = (x - 512).abs();
    let speed = |q: i32| match q {
        0..=9 => WHITE,
        10..=41 => NAVY,
        42..=53 => WHITE,
        54..=100 => GOLD,
        _ => [0; 4],
    };
    match row {
        0 => {
            if u < 236 && (98..156).contains(&y) {
                let dx = x - 316 + (y - 127) * 2;
                if (0..392).contains(&dx) {
                    return number(index, dx * 8 / 392, (y - 98) * 5 / 58);
                }
            }
            speed(u - 130 - (y - 128).abs() / 2)
        }
        1 => {
            if y > 128 && y < 178 && u > 165 && u < 419 {
                return if (u + y) % 51 < 14 { GOLD } else { NAVY };
            }
            if y < 47 { speed(u - 180) } else { [0; 4] }
        }
        2 => {
            let a = x + (y - 128) / 3;
            if (425..600).contains(&a) && (30..204).contains(&y) {
                return number(index, (a - 425) * 8 / 175, (y - 30) * 5 / 174);
            }
            if y > 185 {
                return if y > 218 { NAVY } else { GOLD };
            }
            speed((x + 2 * y - 755).abs() - 6)
        }
        _ => {
            if u < 151 {
                if (x + y / 3) % 68 < 28 { GOLD } else { NAVY }
            } else if u < 342 {
                WHITE
            } else if u < 370 {
                NAVY
            } else if u < 427 {
                GOLD
            } else {
                NAVY
            }
        }
    }
}
fn probe(face: usize, x: i32, y: i32, sun: Vec3) -> [f32; 3] {
    let u = (x as f32 + 0.5) / 128. - 1.;
    let t = (y as f32 + 0.5) / 128. - 1.;
    let ray = match face {
        0 => v(1., -t, -u),
        1 => v(-1., -t, u),
        2 => v(u, 1., t),
        3 => v(u, -1., -t),
        4 => v(u, -t, 1.),
        _ => v(-u, -t, -1.),
    }
    .normalize();
    let h = ray.y;
    let az = ray.x.atan2(ray.z);
    let sky = v(0.13, 0.44, 1.12).lerp(v(1.45, 1.68, 1.85), (1. - h.max(0.)).powi(4));
    let cloud =
        ((az * 9. + h * 18.).sin() + (az * 13. - h * 41.).sin() + 0.5 * (az * 27. + h * 72.).sin()
            - 0.75)
            .max(0.);
    let col = if h < -0.1 {
        v(0.075, 0.082, 0.113)
    } else if h < 0.13 + 0.08 * (az * 9.).sin().abs() {
        if h < 0. && (az * 23.).sin() > 0. {
            v(1.9, 1.9, 1.7)
        } else if (az * 25.).sin() > 0.91 {
            v(0.96, 1.05, 1.17)
        } else {
            v(0.018, 0.045, 0.085)
        }
    } else {
        sky + Vec3::splat(cloud * 0.81)
    };
    let alignment = ray.dot(sun).clamp(0., 1.);
    (col + SUN_POWER
        * v(1., 0.975, 0.93)
        * (0.65 * alignment.powi(38) + 4. * alignment.powi(550) + 18. * alignment.powi(6800)))
    .to_array()
}
pub(super) fn finish(w: &mut World3D) -> (MaterialId, MaterialId) {
    let sun = w.sun_direction.normalize();
    w.environment_hdr(
        256,
        std::array::from_fn(|i| {
            (0..65536)
                .map(|j| probe(i, j % 256, j / 256, sun))
                .collect()
        }),
    );
    let mut paint = Material3D {
        shading: Shading::MetallicRoughness,
        instance_uv: true,
        metallic: 0.21,
        roughness: 0.455,
        reflectivity: 0.82,
        exposure: 0.93,
        ..Default::default()
    };
    paint.textures.insert(
        "decalMap".into(),
        w.texture(Texture::rgba(1024, 1024, tex(1024, vinyl), false)),
    );
    paint.textures.insert(
        "metalRoughMap".into(),
        w.texture(Texture::rgba(
            256,
            256,
            tex(256, |x, y| {
                if vinyl(x * 4, y * 4)[3] > 0 {
                    [0, 245, 36, 255]
                } else {
                    [0, 196, 255, 255]
                }
            }),
            false,
        )),
    );
    let mut glass = Material3D {
        shading: Shading::MetallicRoughness,
        metallic: 0.5,
        roughness: 0.135,
        reflectivity: 2.35,
        exposure: 0.83,
        ..Default::default()
    };
    glass.textures.insert(
        "decalMap".into(),
        w.texture(Texture::rgba(
            512,
            512,
            tex(512, |x, y| {
                let y = y % 128;
                if x < 12 || x > 499 || y < 4 || y > 123 {
                    NAVY
                } else if (x - 4 * y).abs() < 5 || (511 - x - 4 * y).abs() < 5 {
                    [73, 91, 128, 165]
                } else if (x - 256).abs() < 54 && y > 112 {
                    [236, 3, 1, 255]
                } else if y % 13 == 0 {
                    [4, 5, 8, 76]
                } else {
                    [0; 4]
                }
            }),
            false,
        )),
    );
    (w.material(paint), w.material(glass))
}

pub(super) fn stands(d: f32) -> bool {
    (0.0..108.).contains(&d.rem_euclid(384.)) || (256.0..320.).contains(&d.rem_euclid(384.))
}

// Follow bends with continuous UVs along each bank of seats and fence.
fn strip(
    w: &mut World3D,
    mat: MaterialId,
    start: i32,
    end: i32,
    a: (f32, f32),
    b: (f32, f32),
    repeat: f32,
) {
    let mut pos = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    for d in start..=end {
        for (t, (x, y)) in [(0., a), (1., b)] {
            pos.push(point(d as f32, x, y).to_array());
            uv.push([d as f32 / repeat, t]);
        }
        let n = 2 * (d - start) as u32;
        if d < end {
            idx.extend([n, n + 2, n + 1, n + 1, n + 2, n + 3]);
        }
    }
    let n = v(b.1 - a.1, a.0 - b.0, 0.).normalize().to_array();
    let mesh = w.mesh(Mesh3D::from_indexed(pos, vec![n; uv.len()], uv, idx).unwrap());
    let id = w.add(None, mesh, mat, Mat4::IDENTITY);
    w.node(id).casts_shadow = false;
}
pub(super) const GRANDSTANDS: [(i32, i32); 5] = [
    (0, STAND_END),
    (256, 320),
    (384, 492),
    (640, 704),
    (768, 876),
];

pub(super) fn grandstand(w: &mut World3D, cube: MeshId, mat: MaterialId) -> MaterialId {
    let mut surface = |size, bytes, cut| {
        let tex = w.texture(Texture::rgba(size, size, bytes, true));
        let mut m = Material3D {
            double_sided: true,
            scenery: true,
            reflected: true,
            alpha_cutoff: cut,
            ..Default::default()
        };
        m.textures.insert("baseMap".into(), tex);
        w.material(m)
    };
    let crowd = surface(
        512,
        tex(512, |x, y| {
            let row = y / 24;
            let col = (x + row % 2 * 5) / 12;
            let seed = row * 73 + col;
            let u = (x + row % 2 * 5) % 12;
            let t = y % 24;
            if x < 20 || x > 492 {
                return if t < 4 {
                    [50, 55, 68, 255]
                } else {
                    [126, 135, 142, 255]
                };
            }
            if t < 4 || u < 2 || noise(seed) < 0.12 {
                return [10, 16, 31, 255];
            }
            if t > 15 && u > 3 && u < 10 {
                return if t > 21 { NAVY } else { [145, 87, 49, 255] };
            }
            if t > 15 {
                return NAVY;
            }
            [
                [191, 18, 4, 255],
                [4, 35, 134, 255],
                WHITE,
                [9, 18, 33, 255],
                GOLD,
                [9, 62, 81, 255],
            ][(noise(seed + 981) * 5.99) as usize]
        }),
        0.,
    );
    let fence = surface(
        256,
        tex(256, |x, y| {
            if (x + y) % 16 < 2 || (x - y).rem_euclid(16) < 2 || y < 3 || y > 252 {
                [43, 49, 56, 255]
            } else {
                [0; 4]
            }
        }),
        0.46,
    );
    let curb = surface(
        128,
        tex(128, |x, y| {
            if y < 6 || y > 122 {
                NAVY
            } else if x < 64 {
                WHITE
            } else {
                [226, 6, 5, 255]
            }
        }),
        0.,
    );
    let banner = surface(
        256,
        tex(256, |x, y| {
            if !(14..242).contains(&y) {
                return GOLD;
            }
            let z = (x + y / 8) % 128;
            if z < 32 {
                if z % 10 < 5 { WHITE } else { [203, 7, 16, 255] }
            } else if z < 65 {
                [203, 7, 16, 255]
            } else {
                NAVY
            }
        }),
        0.,
    );
    for (start, end) in GRANDSTANDS {
        strip(w, crowd, start, end, (-8.4, 0.6), (-18., 6.7), 12.);
        strip(w, fence, start, end, (-6.85, 0.71), (-6.85, 3.1), 3.);
        strip(w, banner, start, end, (-8., 8.35), (-8., 9.12), 8.);
        for d in (start..end).step_by(4) {
            let p = point(d as f32, -6.85, 1.73);
            colored(w, None, cube, mat, tr(p, v(0.058, 2.92, 0.058)), 0x354556);

            let roof = |x, y, size| {
                Mat4::from_scale_rotation_translation(
                    size,
                    Quat::from_rotation_y(heading(d as f32 + 2.)),
                    point(d as f32 + 2., x, y),
                )
            };
            colored(
                w,
                None,
                cube,
                mat,
                roof(-13.25, 8.66, v(10.45, 0.17, 5.25)),
                0xdde4f1,
            );
            colored(
                w,
                None,
                cube,
                mat,
                roof(-13.25, 8.41, v(10.45, 0.28, 0.15)),
                0x506073,
            );
            colored(
                w,
                None,
                cube,
                mat,
                roof(-17.75, 4.24, v(0.22, 8.85, 0.22)),
                0x7a8894,
            );
        }
    }
    for k in [-1., 1.] {
        strip(w, curb, 0, LAP as i32, (k * 6., 0.01), (k * 6.58, 0.07), 3.);
    }
    curb
}

// Paired deposits follow three individual braking trajectories. UV.y carries
// lap distance so streaks do not reset at road texture boundaries.
pub(super) fn braking_zones(w: &mut World3D) {
    let mat = w.material(Material3D {
        fragment: Some(include_str!("rubber.frag")),
        blend: Blend::Alpha,
        depth_write: false,
        double_sided: true,
        ..Default::default()
    });
    for (start, length, origin, cut, strength) in [
        (221., 48., -3.5, 2.11, 0.31),
        (272., 21., -1.7, 1.21, 0.21),
        (521., 37., 2.5, -1.35, 0.25),
        (977., 54., -3.3, 2.54, 0.23),
        (1295., 28., 0.3, 1.03, 0.18),
    ] {
        let mut pos = vec![];
        let mut uv = vec![];
        let mut idx = vec![];
        let mut opacity = vec![];
        for side in [-1., 1.] {
            for j in 0..=length as usize * 2 {
                let t = j as f32 * 0.5 / length;
                let s = start + t * length;
                let x = origin + cut * t * t + side * 0.855 + 0.066 * (s * 0.41).sin();
                let fade = (t * 7.).min(1.) * ((1. - t) * 3.7).min(1.);
                let amount = strength * fade * (0.87 + 0.12 * (0.84 * s + side).sin());
                let a = pos.len() as u32;
                for u in [0., 1.] {
                    pos.push(point(s, x + (u - 0.5) * 0.315, 0.005).to_array());
                    uv.push([u, s]);
                    opacity.push(amount);
                }
                if j < length as usize * 2 {
                    idx.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
                }
            }
        }
        let mesh =
            w.mesh(Mesh3D::from_indexed(pos, vec![[0., 1., 0.]; uv.len()], uv, idx).unwrap());
        w.geometry(mesh).edit(0..opacity.len(), |vs| {
            for (vertex, a) in vs.iter_mut().zip(opacity) {
                vertex.color[3] = a;
            }
        });
        let id = w.add(None, mesh, mat, Mat4::IDENTITY);
        w.node(id).casts_shadow = false;
        w.node(id).max_distance = 135.;
    }
}

// Start bridge faces approaching drivers. Positive local Z points back along track.
pub(super) fn gantry(w: &mut World3D, cube: MeshId, quad: MeshId, frame: MaterialId) {
    let mut face = Material3D {
        shading: Shading::Unlit,
        scenery: true,
        double_sided: true,
        fragment: Some(BRAND),
        ..Default::default()
    };
    face.textures.insert(
        "baseMap".into(),
        w.texture(Texture::decode(include_bytes!("gantry.jpg"), false).unwrap()),
    );
    let face = w.material(face);
    let root = w.group(
        None,
        Mat4::from_rotation_translation(
            Quat::from_rotation_y(heading(START_LINE)),
            point(START_LINE, 0., 0.),
        ),
    );
    let mut part = |mesh, mat, pos, size, color| {
        let id = colored(w, Some(root), mesh, mat, tr(pos, size), color);
        w.node(id).fade_start = 155.;
        w.node(id).max_distance = 265.;
        id
    };
    for k in [-1., 1.] {
        for z in [-0.34, 0.34] {
            part(
                cube,
                frame,
                v(k * 6.64, 3.19, z),
                v(0.24, 6.38, 0.22),
                0x415164,
            );
        }
        part(
            cube,
            frame,
            v(k * 6.64, 0.87, 0.),
            v(0.66, 1.74, 1.18),
            0x232f44,
        );
        for y in [1.84, 3.06, 4.28] {
            part(
                cube,
                frame,
                v(k * 6.64, y, 0.),
                v(0.29, 0.13, 0.96),
                0xec1c27,
            );
        }
    }
    part(cube, frame, v(0., 5.68, 0.), v(13.94, 1.88, 0.96), 0x273549);
    let sign = part(quad, face, v(0., 5.68, 0.50), v(13.78, -1.72, 1.), 0xffffff);
    w.node(sign).casts_shadow = false;
}

// Brand artwork is encoded in sRGB. Existing procedural livery maps use linear RGB.
pub(super) const BRAND: &str = concat!(
    "#version 330 core\n#define SRGB_BASE_MAP\n",
    coast_stage!("headlights.glsl", "beam"),
    "\n",
    include_str!("../../src/world/standard.frag")
);

// One rail post shared by both sides. Rounded vertical edges and a rolled
// upper rim provide changing reflection angles as the camera passes.
pub(super) fn rail_post(w: &mut World3D, probe: MaterialId) -> (MeshId, MaterialId) {
    let mut steel = w.material_mut(probe).clone();
    steel.scenery = true;
    steel.reflected = true;
    steel.metallic = 0.91;
    steel.roughness = 0.215;
    steel.reflectivity = 0.91;
    steel.exposure = 0.84;

    const SIDES: u32 = 12;
    let mut positions = vec![];
    let mut normals = vec![];
    let mut idx = vec![];
    for (row, (y, r, tilt)) in [
        (-0.13, 0.024, 0.),
        (0.974, 0.024, 0.),
        (0.987, 0.018, 0.78),
        (0.993, 0.006, FRAC_PI_2),
    ]
    .into_iter()
    .enumerate()
    {
        for i in 0..SIDES {
            let corner = (i / 3) as f32 * FRAC_PI_2;
            let angle = corner + (i % 3) as f32 * FRAC_PI_2 * 0.5;
            let (sn, cs) = angle.sin_cos();
            let (z, x) = (corner + FRAC_PI_2 * 0.5).sin_cos();
            positions.push([0.088 * x.signum() + cs * r, y, 0.071 * z.signum() + sn * r]);
            normals.push([cs * tilt.cos(), tilt.sin(), sn * tilt.cos()]);
            if row > 0 {
                let a = (row as u32 - 1) * SIDES + i;
                let b = (row as u32 - 1) * SIDES + (i + 1) % SIDES;
                idx.extend([a, a + SIDES, b, b, a + SIDES, b + SIDES]);
            }
        }
    }
    let top = 3 * SIDES;
    for i in 1..SIDES - 1 {
        idx.extend([top, top + i + 1, top + i]);
    }
    let count = positions.len();
    let mesh =
        w.mesh(Mesh3D::from_indexed(positions, normals, vec![[0., 0.]; count], idx).unwrap());
    w.geometry(mesh).edit(0..count, |vs| {
        for vertex in vs {
            vertex.attributes[0][2] = 0.78;
        }
    });
    (mesh, w.material(steel))
}
