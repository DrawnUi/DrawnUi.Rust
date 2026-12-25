use super::*;

const NAVY: [u8; 4] = [2, 5, 18, 255];
const GOLD: [u8; 4] = [255, 153, 2, 255];
const WHITE: [u8; 4] = [247, 247, 239, 255];

// Four UV regions cover hood/roof, bumper, flanks and wing.
fn vinyl(x: i32, y: i32) -> [u8; 4] {
    let index = (x / 512 + 2 * (y / 512)) as usize;
    let mut ink = panel(2 * (x % 512), 2 * (y % 512));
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
fn panel(x: i32, y: i32) -> [u8; 4] {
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
            speed(u - 130 - (y - 128).abs() / 2)
        }
        1 => {
            if y > 128 && y < 178 && u > 165 && u < 419 {
                return if (u + y) % 51 < 14 { GOLD } else { NAVY };
            }
            if y < 47 { speed(u - 180) } else { [0; 4] }
        }
        2 => {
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
// Same planar projection, lattice hash and octaves as shared/sky.sksl.
// Only evaluated when baking environment, never on driving frames.
fn cloud_cover(ray: Vec3) -> f32 {
    if ray.y <= 0.025 { return 0.; }
    let fract = |x: f32| x - x.floor();
    let hash = |x: f32, y: f32| {
        let q = v(fract(x * 0.1031), fract(y * 0.1030), fract(x * 0.0973));
        let q = q + Vec3::splat(q.dot(v(q.y, q.z, q.x) + Vec3::splat(33.33)));
        fract((q.x + q.y) * q.z)
    };
    let ease = |x: f32| x * x * (3. - 2. * x);
    let octave = |scale: f32| {
        let x = (ray.x / ray.y * 1.4 + 1.45) * scale;
        let y = (ray.z / ray.y * 1.4 + 1.) * scale;
        let (u, t) = (ease(fract(x)), ease(fract(y)));
        let (x, y) = (x.floor(), y.floor());
        let row = |j| hash(x, j) * (1. - u) + hash(x + 1., j) * u;
        row(y) * (1. - t) + row(y + 1.) * t
    };
    let n = octave(1.) * 0.59 + octave(2.3) * 0.26 + octave(5.) * 0.11 + octave(11.) * 0.04;
    ease(((n - 0.48) / 0.28).clamp(0., 1.)) * ease(((ray.y - 0.025) / 0.155).min(1.))
}
fn probe(face: usize, x: i32, y: i32, sun: Vec3, weather: Weather, air: u8) -> [f32; 3] {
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
    let (zenith, horizon, light) = if weather.overcast() && air == 3 {
        (v(0.16, 0.21, 0.29), v(0.44, 0.53, 0.65), Vec3::ZERO)
    } else if air == 4 {
        (v(0.058, 0.066, 0.21), v(1.24, 0.43, 0.24), v(1., 0.43, 0.16))
    } else if matches!(air, 1 | 2) {
        (v(0.15, 0.31, 0.57), v(1.19, 1.15, 1.04), v(1., 0.72, 0.44))
    } else {
        (v(0.13, 0.44, 1.12), v(1.45, 1.68, 1.85), v(1., 0.975, 0.93))
    };
    let sky = zenith.lerp(horizon, (1. - h.max(0.)).powi(4));
    let cover = cloud_cover(ray);
    let cloud = if weather.overcast() { horizon } else { horizon * 0.55 + light * 0.97 };
    let sky = sky.lerp(cloud, cover * 0.87);
    // Low-angle rays on wet roads magnify sharp discontinuities in the
    // environment. Keep a continuous ridgeline behind real SSR geometry.
    let ridge = 0.16 + 0.045 * (az * 5.).sin() + 0.023 * (az * 13.).sin()
        + 0.009 * (az * 39.).sin();
    let t = ((h - ridge + 0.09) / 0.21).clamp(0., 1.);
    let bank = v(0.062, 0.078, 0.091) * (0.92 + 0.22 * (az * 8.).cos());
    let col = bank.lerp(sky, t * t * (3. - 2. * t));
    if air >= 5 {
        let level = if air == 6 { 0.024 } else { 0.064 };
        return (col * v(0.62, 0.74, 1.) * level).to_array();
    }
    let light = if weather.overcast() { light * 0.14 } else { light };
    let alignment = ray.dot(sun).clamp(0., 1.);
    (col + SUN_POWER
        * light
        * (0.65 * alignment.powi(38) + 4. * alignment.powi(550) + 18. * alignment.powi(6800)))
    .to_array()
}
pub(super) fn environment(w: &mut World3D, weather: Weather, air: u8) {
    w.environment_hdr(256, environment_faces(w.sun_direction, weather, air));
}
/// The sky cube's six 256 x 256 faces (CPU only; a worker thread can make them).
pub(super) fn environment_faces(sun: Vec3, weather: Weather, air: u8) -> [Vec<[f32; 3]>; 6] {
    let sun = sun.normalize();
    std::array::from_fn(|i| {
        (0..65536)
            .map(|j| probe(i, j % 256, j / 256, sun, weather, air))
            .collect()
    })
}
pub(super) fn finish(w: &mut World3D) -> (MaterialId, MaterialId) {
    let mut paint = Material3D {
        shading: Shading::MetallicRoughness,
        instance_uv: true,
        metallic: 0.21,
        roughness: 0.455,
        // paint_finish sets reflectivity together with coat strength.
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
        // Tinted dielectric over dark interior. Let standard Fresnel and
        // tunnel light probes drive highlights instead of metallic blue tint.
        metallic: 0.,
        roughness: 0.088,
        reflectivity: 1.44,
        exposure: 0.82,
        ..Default::default()
    };
    glass.textures.insert(
        "decalMap".into(),
        w.texture(Texture::rgba(
            512, 512,
            tex(512, |x, row| {
                let y = row % 128;
                let edge = (x.min(511-x) as f32 * 0.58).min(y.min(127-y) as f32);
                if edge < 4. { return [3, 5, 6, 255]; }
                if edge < 8. && (x+y*2)%4 == 0 { return [5, 6, 6, 185]; }
                if row < 128 && y%11 == 0 { return [54, 43, 34, 20]; }
                let light = ((1.-y as f32/128.)*11.) as u8;
                [6+light,10+light,12+light,255]
            }),
            false,
        )),
    );
    (w.material(paint), w.material(glass))
}

pub(super) fn stands(d: f32) -> bool {
    let station = d.rem_euclid(LAP);
    GRANDSTANDS.iter().any(|&(start,end)| (start as f32..end as f32).contains(&station))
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
    let spectator = |x: i32, y: i32| -> [u8; 4] {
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
    };
    // Fixed canopy occlusion, independent of moving shadow-map bounds.
    // Front rows face open sky, rear rows sit deep under roof.
    let crowd = surface(
        512,
        tex(512, |x, y| {
            let mut color = spectator(x, y);
            let open = (1. - y as f32 / 511.).powi(2);
            for (channel, shade) in color[..3].iter_mut().zip([0.48, 0.54, 0.63]) {
                *channel = (*channel as f32 * (shade + 0.32 * open)) as u8;
            }
            color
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
            if y > 122 {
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
    let seats = w.material_mut(crowd);
    seats.shading = Shading::Unlit;
    seats.receives_shadow = false;
    // Roof beams and fascia keep directional lighting, but never self-shadow
    // from the approaching near-field map. Roof still casts onto track.
    let canopy = w.material(Material3D {
        shading: Shading::MetallicRoughness,
        roughness: 0.74,
        receives_shadow: false,
        scenery: true,
        reflected: true,
        ..Default::default()
    });
    w.material_mut(banner).receives_shadow = false;
    for (start, end) in GRANDSTANDS {
        strip(w, crowd, start, end, (-8.4, 0.6), (-18., 6.7), 12.);
        strip(w, fence, start, end, (-6.85, 0.71), (-6.85, 3.1), 3.);
        strip(w, banner, start, end, (-8., 8.35), (-8., 9.12), 8.);
        for d in (start..end).step_by(4) {
            let p = point(d as f32, -6.85, 1.73);
            colored(w, None, cube, mat, tr(p, v(0.058, 2.92, 0.058)), 0x354556);

            if altitude(d as f32 + 2.) > 0. {
                // Terrace footings follow sloping approaches, outside bridge spans.
                let s = d as f32 + 2.;
                let depth = altitude(s) + 7.;
                colored(w, None, cube, canopy, Mat4::from_scale_rotation_translation(
                    v(10., depth, 4.5), Quat::from_rotation_y(heading(s)),
                    point(s, -13.25, 0.56 - depth * 0.5)), 0x656974);
            }
            let roof = |x, y, size| {
                Mat4::from_scale_rotation_translation(
                    size,
                    road_rotation(d as f32 + 2., heading(d as f32 + 2.)),
                    point(d as f32 + 2., x, y),
                )
            };
            colored(
                w,
                None,
                cube,
                canopy,
                roof(-13.25, 8.66, v(10.45, 0.17, 5.25)),
                0xdde4f1,
            );
            colored(
                w,
                None,
                cube,
                canopy,
                roof(-13.25, 8.41, v(10.45, 0.28, 0.15)),
                0x506073,
            );
            colored(
                w,
                None,
                cube,
                canopy,
                roof(-17.75, 4.24, v(0.22, 8.85, 0.22)),
                0x7a8894,
            );
        }
    }
    let coping = w.material(Material3D {
        roughness: 0.86, scenery: true, reflected: true, double_sided: true,
        ..Default::default()
    });
    for k in [-1., 1.] {
        // Match asphalt edge vertex-for-vertex. Return both faces below
        // road base so low cameras and reflected views cannot see daylight.
        let mut vertices = vec![];
        let mut normals = vec![];
        let mut uv = vec![];
        let mut indices = vec![];
        let mut stone = vec![];
        for i in 0..=LAP as u32 {
            let s = i as f32;
            let rotation = road_rotation(s, heading(s));
            for (x, y, t, normal) in [
                (6., -0.10, 0.10, -Vec3::X * k),
                (6., 0., 0.10, -Vec3::X * k),
                (6., 0., 0.10, v(-k * 0.04, 0.58, 0.).normalize()),
                (6.58, 0.04, 0.93, v(-k * 0.04, 0.58, 0.).normalize()),
                (6.58, 0.04, 0.93, Vec3::X * k),
                (6.58, -0.10, 1., Vec3::X * k),
            ] {
                vertices.push(point(s, k * x, y).to_array());
                normals.push((rotation * normal).to_array());
                uv.push([s / 3., t]);
            }
            if i < LAP as u32 {
                let indices = if crossing::span(s) { &mut stone } else { &mut indices };
                for n in [6*i,6*i+2,6*i+4] {
                    if k > 0. {
                        indices.extend([n,n+1,n+6,n+6,n+1,n+7]);
                    } else {
                        indices.extend([n,n+6,n+1,n+6,n+7,n+1]);
                    }
                }
            }
        }
        let first = stone.iter().copied().min().unwrap();
        let last = stone.iter().copied().max().unwrap();
        let range = first as usize..=last as usize;
        for i in &mut stone { *i -= first; }
        let coping_mesh = w.mesh(Mesh3D::from_indexed(vertices[range.clone()].to_vec(),
            normals[range.clone()].to_vec(),uv[range].to_vec(),stone).unwrap());
        let lip = colored(w,None,coping_mesh,coping,Mat4::IDENTITY,0x9c9487);
        w.node(lip).casts_shadow = false;
        let mesh = w.mesh(Mesh3D::from_indexed(vertices,normals,uv,indices).unwrap());
        let id = w.add(None, mesh, curb, Mat4::IDENTITY);
        w.node(id).casts_shadow = false;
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
    }
}

// Brand artwork is encoded in sRGB. Existing procedural livery maps use linear RGB.
pub(super) const BRAND: &str = concat!(
    "#version 330 core\n#define SRGB_BASE_MAP\n",
    coast_stage!("headlights.glsl", "beam"),
    "\n",
    include_str!("../../src/world/standard.frag")
);

// Unit pipe along Z. End rings sit inside posts. Smooth radial normals
// carry continuous steel highlights between stations.
pub(super) fn guard_pipe() -> Mesh3D {
    let mut pos = vec![];
    let mut normals = vec![];
    let mut indices = vec![];
    const N: u32 = 16;
    for i in 0..N {
        let (y,x) = (std::f32::consts::TAU * i as f32 / N as f32).sin_cos();
        for z in [-0.5, 0.5] {
            pos.push([x*0.5,y*0.5,z]);
            normals.push([x,y,0.]);
        }
        let a = 2*i;
        let b = 2*((i+1)%N);
        indices.extend([a,b,a+1,a+1,b,b+1]);
    }
    Mesh3D::from_indexed(pos,normals,vec![[0.,0.];2*N as usize],indices).unwrap()
}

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
