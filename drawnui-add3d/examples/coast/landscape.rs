use super::*;
use std::f32::consts::TAU;

// Smooth lattice noise periodic along track, with independent seeds across octaves.
pub(super) fn field(x: f32, y: f32, period: i32) -> f32 {
    let a = x.floor() as i32;
    let b = y.floor() as i32;
    let smooth = |t: f32| t * t * (3. - 2. * t);
    let u = smooth(x - x.floor());
    let t = smooth(y - y.floor());
    let sample = |i: i32, j: i32| noise(i * 7919 + j.rem_euclid(period) * 173 + period * 29);
    let row = |k| sample(a, k) * (1. - u) + sample(a + 1, k) * u;
    row(b) * (1. - t) + row(b + 1) * t
}
pub(super) fn asphalt(x: i32, y: i32) -> [u8; 4] {
    let u = (x as f32 + 0.5) / 512.;
    let v = (y as f32 + 0.5) / 512.;
    let grit = noise(x + y * 512);
    let coarse = field(u * 42., v * 42., 42);
    // Base layer carries lane paint and broad shade only. Aggregate has independent UV scale.
    let a = (19. + field(u * 6., v * 6., 6) * 5. + coarse * 3.) as u8;
    if ((x - 256).abs() < 3 && (3. * v).fract() < 1.8 * 3. / ROAD_TILE) || x < 5 || x > 506 {
        let chip = (0.58 * coarse + 0.42 * grit - 0.62).max(0.);
        let paint = (165. + 58. * grit + 18. * coarse - 360. * chip) as u8;
        [paint, paint, paint - 9, 255]
    } else {
        [a, a + 2, a + 5, 255]
    }
}

pub(super) fn fabric() -> Mesh3D {
    let mut pos = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    for j in 0..=8u32 {
        for i in 0..=24u32 {
            let u = i as f32 / 24.;
            let t = j as f32 / 8.;
            pos.push([u, t - 0.5, 0.]);
            uv.push([u, t]);
            let a = j * 25 + i;
            if j < 8 && i < 24 {
                idx.extend([a, a + 1, a + 25, a + 25, a + 1, a + 26]);
            }
        }
    }
    Mesh3D::from_indexed(pos, vec![[0., 0., 1.]; uv.len()], uv, idx).unwrap()
}

pub(super) fn elevation(k: f32, x: f32, d: f32) -> f32 {
    // Keep terrain noise at pre-extension coordinates on both sides of insert.
    let s = d.rem_euclid(LAP);
    let coast = s - 768. * ((s - 560.) / (tunnel::ENTRY - 560.)).clamp(0., 1.);
    let t = coast / 1536.;
    let f = |n: i32| field(x * n as f32 / 384. + 11. * k, t * n as f32 * 4., n * 4);
    let ridge = |n| 1. - (2. * f(n) - 1.).abs();
    let rock = 0.42 * f(5)
        + 0.27 * ridge(9)
        + 0.16 * ridge(17)
        + 0.095 * ridge(39)
        + 0.055 * ridge(82)
        + 0.03 * ridge(157);
    if k < 0. {
        let coast = ((d - crossing::MID).abs() - 126. - x * 0.42 + 9. * rock) / 38.;
        if coast <= 0. { return -12. - altitude(d); }
        let z = d.rem_euclid(384.);
        let border = ((z - 54.).abs() - 54.)
            .min((z - 288.).abs() - 32.)
            .min(384. - z);
        let foot = 20. - 12. * (border / 18.).clamp(0., 1.);
        let climb = (x - foot).max(0.);
        let land = -0.35
            + climb.min(82.)
                * (0.16 + 0.92 * rock + 0.58 * ((x - 28.) / 45.).clamp(0., 1.) * ridge(7));
        // Return exposed headlands to sea level beyond outer ridge.
        let shore = ((110. - x + 10. * rock) / 44.).clamp(0.,1.);
        let fall = shore.max((((d - crossing::MID).abs() - 280.) / 110.).clamp(0.,1.));
        land - (1. - coast.min(1.) * fall) * (land + altitude(d) + 12.)
    } else {
        -8. + (x - 66.).clamp(0., 86.) * (0.11 + 1.18 * rock) * ((211. - x) / 54.).clamp(0., 1.)
    }
}
fn mountain(w: &mut World3D, mat: MaterialId, k: f32, start: i32) {
    let mut pos = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    let mut normals = vec![];

    let n = if k < 0. { 63 } else { 68 };
    for j in 0..=48u32 {
        let d = start as f32 + 2. * j as f32;
        for i in 0..=n {
            let x = if k < 0. {
                7.5 + i as f32 * 1.8
            } else {
                58. + i as f32 * 2.25
            };
            let y = elevation(k, x, d);
            let p = point(d, k * x, y);
            let dx = elevation(k, x + 0.8, d) - elevation(k, x - 0.8, d);
            let dz = elevation(k, x, d + 0.8) - elevation(k, x, d - 0.8);
            let normal = Quat::from_rotation_y(heading(d)) * v(-k * dx, 1.6, dz).normalize();
            pos.push(p.to_array());
            normals.push(normal.to_array());
            uv.push([(x + y * 0.63) / 12., d / 12.]);
            let a = j * (n + 1) + i;
            let b = a + n + 1;
            if j < 48 && i < n {
                if k > 0. {
                    idx.extend([a, a + 1, b, b, a + 1, b + 1]);
                } else {
                    idx.extend([a, b, a + 1, b, b + 1, a + 1]);
                }
            }
        }
    }
    let mesh = w.mesh(Mesh3D::from_indexed(pos, normals, uv, idx).unwrap());
    let id = w.add(None, mesh, mat, Mat4::IDENTITY);
    w.node(id).casts_shadow = false;
}

// Rasterize layered conifer branches into alpha-tested foliage once at startup.
fn pine(seed: i32) -> Vec<u8> {
    let mut pixels = vec![0u8; 256 * 512 * 4];
    let mut dab = |x: i32, y: i32, r: i32, c: [u8; 4]| {
        for j in (y - r).max(0)..=(y + r).min(511) {
            for i in (x - r).max(0)..=(x + r).min(255) {
                if (i - x).pow(2) + (j - y).pow(2) <= r * r {
                    let a = ((j * 256 + i) * 4) as usize;
                    pixels[a..a + 4].copy_from_slice(&c);
                }
            }
        }
    };
    for y in 0..499 {
        dab(128, y, 5 - y / 110, [28, 17, 10, 255]);
    }
    for i in 0..680 {
        let s = seed + i * 461;
        let h = 0.15 + 0.84 * noise(s);
        let radius = (1. - h).powf(0.71) * 127. * (0.55 + noise(s + 1) * 0.45);
        let dir = if noise(s + 2) > 0.5 { 1. } else { -1. };
        let lit = (0.23 + noise(s + 3) * 0.56) * (0.52 + h);
        for j in 0..=radius as i32 {
            let f = j as f32 / radius;
            let x = 128. + dir * j as f32;
            let y = h * 501. - j as f32 * (0.22 + noise(s + 6) * 0.34) + f * f * 12.;
            let l = lit * (0.42 + 0.76 * f) * (0.55 + noise(s + j + 19) * 0.65);
            let c = [(44. * l) as u8, (103. * l) as u8, (25. * l) as u8, 255];
            dab(x as i32, y as i32, 3, c);
            let length = ((1. - f * 0.75) * (4. + 17. * noise(s + j + 55))) as i32;
            for u in 0..length {
                dab(
                    x as i32 + (dir * u as f32 * 0.55) as i32,
                    y as i32 + u,
                    if u < length / 2 { 2 } else { 1 },
                    c,
                );
            }
        }
    }
    pixels
}

// One branch silhouette with side shoots. Reserve left strip for trunk bark.
fn frond() -> Vec<u8> {
    let mut pixels = vec![0; 256 * 256 * 4];
    let mut ink = |x: i32, y: i32, wood: bool, light: f32| {
        if !(0..256).contains(&x) || !(0..256).contains(&y) {
            return;
        }
        let i = ((y * 256 + x) * 4) as usize;
        let l = light * (0.64 + 0.59 * noise(x + 256 * y));
        let rgb = if wood {
            [43., 27., 15.]
        } else {
            [42., 76., 34.]
        };
        for k in 0..3 {
            pixels[i + k] = (rgb[k] * l) as u8;
        }
        pixels[i + 3] = 255;
    };
    for y in 0..256 {
        for x in 0..16 {
            ink(x, y, true, 0.76);
        }
        for x in -2..=2 {
            ink(136 + x, y, y < 80, 0.54);
        }
    }
    for i in 0..112 {
        let t = noise(i * 71 + 1);
        let dir = if i % 2 == 0 { 1. } else { -1. };
        let len = (1. - t).powf(0.61) * (58. + noise(i * 31) * 57.);
        for j in 0..len as i32 {
            let u = j as f32 / len;
            let x = 136. + dir * j as f32;
            let y = t * 237. + (0.38 + u * 0.43) * j as f32;
            let light = (0.37 + noise(i * 181) * 0.55) * (0.52 + t * 0.52 + u * 0.45);
            let count = (3. + noise(i * 131 + j) * 15.) as i32;
            for m in 0..count {
                let xx = x + dir * m as f32 * (noise(i * 457 + j) * 1.9 - 0.54);
                ink(xx as i32, y as i32 + m, false, light);
                ink(xx as i32 + 1, y as i32 + m, false, light);
            }
        }
    }
    pixels
}

// Folded boughs spiral around tapered trunk. One instanced mesh per species.
fn spruce(seed: i32) -> Mesh3D {
    let (mut pos, mut normals, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    let mut strip = |left: Vec3, right: Vec3, tip: Vec3, end: Vec3, n: Vec3, bark: bool| {
        let a = pos.len() as u32;
        pos.extend([
            left.to_array(),
            right.to_array(),
            tip.to_array(),
            end.to_array(),
        ]);
        normals.extend([n.to_array(); 4]);
        let (l, r) = if bark { (0.014, 0.043) } else { (0.075, 0.997) };
        uv.extend([[l, 0.], [r, 0.], [l, 1.], [r, 1.]]);
        idx.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
    };
    let radial = |a: f32| v(a.cos(), 0., a.sin());
    for i in 0..6 {
        let n = radial(i as f32 * TAU / 6.);
        let m = radial((i + 1) as f32 * TAU / 6.);
        strip(
            n * 0.014,
            m * 0.014,
            Vec3::Y * 0.98 + n * 0.003,
            Vec3::Y * 0.98 + m * 0.003,
            n,
            true,
        );
    }
    for i in 0..94 {
        let k = i * 119 + seed;
        let h = 0.19 + i as f32 * 0.0085 + noise(k + 5) * 0.021;
        let dir = radial(2.4 * i as f32 + noise(k) * 1.36);
        let lateral = dir.cross(Vec3::Y);
        let length = (1. - h).powf(0.72) * (0.126 + noise(k + 1) * 0.159);
        let base = Vec3::Y * h;
        let tip = base + dir * length + Vec3::Y * (0.034 - length * (0.23 + noise(k + 2) * 0.56));
        let roll = noise(k + 3) - 0.5;
        let half = (lateral + Vec3::Y * roll) * length * 0.48;
        let n = (dir * 0.72 + Vec3::Y).normalize();
        strip(
            base - half + Vec3::Y * length * 0.08,
            base + half + Vec3::Y * length * 0.08,
            tip - half,
            tip + half,
            n,
            false,
        );
        strip(
            base - (Vec3::Y + lateral * roll) * length * 0.52,
            base + (Vec3::Y + lateral * roll) * length * 0.38,
            tip - (Vec3::Y + lateral * roll) * length * 0.43,
            tip + (Vec3::Y + lateral * roll) * length * 0.30,
            dir,
            false,
        );
    }
    Mesh3D::from_indexed(pos, normals, uv, idx).unwrap()
}

fn offshore(w: &mut World3D, rock: MaterialId, center: Vec3, radius: f32, height: f32) -> Vec<Vec3> {
    const N: u32 = 48;
    let (mut pts,mut idx)=(vec![],vec![]);
    let mut normals=vec![Vec3::ZERO; ((N+1)*(N+1)) as usize];
    for j in 0..=N {
        for i in 0..=N {
            let x = 2.*i as f32/N as f32-1.;
            let z = 2.*j as f32/N as f32-1.;
            let ridge = |scale| 1.-(2.*field(x*scale+center.x,z*scale,331)-1.).abs();
            let foot = (1.-x*x-z*z).max(0.);
            let y = height * foot * (0.21+0.53*ridge(3.)+0.19*ridge(8.)+0.13*ridge(17.))-10.;
            pts.push(center+v(radius*x,y,radius*z));
            if i<N && j<N {
                let a = j*(N+1)+i;
                let b = a+N+1;
                idx.extend([a,b,a+1,b,b+1,a+1]);
            }
        }
    }
    for tri in idx.chunks_exact(3) {
        let [a,b,c]=[tri[0] as usize,tri[1] as usize,tri[2] as usize];
        let n=(pts[b]-pts[a]).cross(pts[c]-pts[a]);
        for k in [a,b,c] { normals[k]+=n; }
    }
    let trees=pts.iter().copied().enumerate().filter_map(|(i,p)| {
        (p.y>0.5 && p.y<64. && noise(i as i32 * 11)>0.71).then_some(p)
    }).collect();
    let uv=vec![[0.,0.];pts.len()];
    let mesh=w.mesh(Mesh3D::from_indexed(pts.into_iter().map(|p|p.to_array()).collect(),
        normals.into_iter().map(|n|n.normalize().to_array()).collect(),uv,idx).unwrap());
    let id=w.add(None,mesh,rock,Mat4::IDENTITY);
    w.node(id).casts_shadow=false;
    trees
}

/// Reach of the detailed spruces on Low (where they end), the scale of their far version's switch.
pub(super) const SPRUCE_REACH: f32 = 320.;

pub(super) fn build(w: &mut World3D, detail: &mut graphics::Scenery) -> Vec<Vec3> {
    use merge::Kind::{Far, Fixed};
    let mut rocky = Material3D {
        reflected: true,
        fragment: Some(include_str!("ridge.frag")),
        double_sided: true,
        ..Default::default()
    };
    for (name, bytes) in [
        (
            "grass",
            include_bytes!("aerial_grass_rock_diff.jpg").as_slice(),
        ),
        (
            "grassNormal",
            include_bytes!("aerial_grass_rock_nor_gl.jpg").as_slice(),
        ),
        ("cliff", include_bytes!("cliff_side_diff.jpg").as_slice()),
        (
            "cliffNormal",
            include_bytes!("cliff_side_nor_gl.jpg").as_slice(),
        ),
    ] {
        rocky.textures.insert(
            name.into(),
            w.texture(Texture::decode(bytes, true).expect("Coast terrain JPEG")),
        );
    }
    rocky.flat = super::coast_probe().contains("flatcliff");
    let rock = w.material(rocky);
    w.material_mut(rock)
        .uniforms
        .insert("sunPower".into(), Uniform::Float(SUN_POWER));
    massif(w, rock);
    // Leave channel axis open between rocky points. Keep peaks independent
    // of road stations so ridgelines do not echo each turn.
    let mut slopes=vec![];
    for (x,z,radius,height) in [(-164.,225.,81.,76.),(-246.,-166.,159.,157.),(899.,225.,133.,89.),
        (930.,-224.,88.,59.),(811.,192.,58.,36.)] {
        let sites=offshore(w,rock,v(x,0.,z),radius,height);
        if x == -164. { slopes=sites; }
    }
    for i in 0..(LAP as i32 / 96) {
        mountain(w, rock, -1., i * 96);
    }
    // Clusters of broadleaf crowns between exposed rock and taller pines.
    let grove = slopes.iter().copied().filter(|p| p.y < 53.
        && field(p.x * 0.047, p.z * 0.047, 331) > 0.53).collect();
    let tree = w.mesh(quad());
    let mut branches = Material3D {
        scenery: true,
        reflected: true,
        alpha_cutoff: 0.45,
        vertex: Some(include_str!("scenery.vert")),
        fragment: Some(concat!("#version 330 core\n", include_str!("scenery.glsl"), include_str!("branch.frag"))),
        double_sided: true,
        order: 3,
        ..Default::default()
    };
    branches.textures.insert(
        "baseMap".into(),
        w.texture(Texture::rgba(256, 256, frond(), false).with_alpha_coverage(0.45)),
    );
    branches
        .uniforms
        .insert("sunPower".into(), Uniform::Float(SUN_POWER));
    let forest = w.material(branches);
    for variant in 0..3 {
        let detailed = w.mesh(spruce(variant * 541));
        let mut leaves = Material3D {
            scenery: true,
            reflected: true,
            alpha_cutoff: 0.39,
            vertex: Some(include_str!("scenery.vert")),
            fragment: Some(concat!("#version 330 core\n", include_str!("scenery.glsl"), include_str!("foliage.frag"))),
            order: 3,
            double_sided: true,
            ..Default::default()
        };
        leaves.textures.insert(
            "baseMap".into(),
            w.texture(Texture::rgba(256, 512, pine(91835 * variant), false).with_alpha_coverage(0.39)),
        );
        let mat = w.material(leaves);
        for (i,p) in slopes.iter().enumerate().skip(variant as usize).step_by(3) {
            let h=4.2+noise(i as i32+4)*8.;
            for yaw in [0.47,2.04] {
                let model=Mat4::from_scale_rotation_translation(
                    v(h*0.55,h,1.),Quat::from_rotation_y(yaw+noise(i as i32)),*p+Vec3::Y*(h*0.5-1.4));
                detail.plant(w, tree,mat,model,[0x93b6a4,0xcaecbd,0x8fa495,0xa9c594][i%4],Vec4::ZERO,false,Fixed,0.);
            }
        }
        for i in 0..680 {
            let key = variant * 4000 + i * 7;
            // Original seeds stay tied to their old metre marks.
            let old = noise(key) * 1536.;
            let local = if i >= 510 { 560. + noise(key) * 768. }
                else if old >= 560. { old + 768. } else { old };
            let x = 10.5 + noise(key + 1) * 48.;
            if (local - crossing::MID).abs() < 170. + x * 0.42 { continue; }
            if (tunnel::ENTRY - 6.0..tunnel::EXIT + 6.).contains(&local) && x < 46. {
                continue;
            }
            if circuit::stands(local) && x < 21. {
                continue;
            }
            let h = 4. + noise(key + 2) * 9.;
            let y = elevation(-1., x, local) - 0.77;
            if x < 32. {
                let model = Mat4::from_scale_rotation_translation(
                    v(h, h, h),
                    Quat::from_rotation_y(noise(key + 4) * TAU),
                    point(local, -x, y),
                );
                detail.plant(w, detailed, forest, model, [0xcce6e2, 0xc4ccc4, 0xb0d1c8, 0xfff2b5][i as usize % 4],
                    Vec4::ZERO, x < 25., Fixed, SPRUCE_REACH);
                // The back rows' two-card tree, shown past the detailed one's reach on phones.
                for yaw in [-0.47, 1.10] {
                    let card = Mat4::from_scale_rotation_translation(
                        v(h * 0.46, h, 1.),
                        Quat::from_rotation_y(heading(local) + yaw + noise(key + 3) * 0.31),
                        point(local, -x, y + h * 0.5),
                    );
                    detail.plant(w, tree, mat, card, [0x97c3a6, 0xecffcc, 0x80a696, 0xffee99][i as usize % 4],
                        Vec4::ZERO, false, Far, -SPRUCE_REACH);
                }
                continue;
            }
            if y > 29. {
                continue;
            }
            {
                let d = local;
                for yaw in [-0.47, 1.10] {
                    let model = Mat4::from_scale_rotation_translation(
                        v(h * 0.46, h, 1.),
                        Quat::from_rotation_y(heading(d) + yaw + noise(key + 3) * 0.31),
                        point(d, -x, y + h * 0.5),
                    );
                    detail.plant(w, tree, mat, model, [0x97c3a6, 0xecffcc, 0x80a696, 0xffee99][i as usize % 4],
                        Vec4::ZERO, x < 25., Fixed, 0.);
                }
            }
        }
    }
    grove
}

// Sum periodic, wind-oriented waves in slope space. Integer frequencies
// make both edges continuous, including all downsampled mip levels.
pub(super) fn water_normals() -> Vec<u8> {
    let waves: Vec<_> = (0..36)
        .map(|i| {
            let angle = (noise(91 * i + 13) - 0.5) * 2.6;
            let rate = 3. + (i as f32 * 0.87).powf(1.22);
            let (a, b) = angle.sin_cos();
            (
                (rate * a).round() * TAU / 256.,
                (rate * b).round() * TAU / 256.,
                noise(521 + i) * TAU,
                a,
                b,
                1. / rate.sqrt(),
            )
        })
        .collect();
    tex(256, |x, y| {
        let mut dx = 0.;
        let mut dy = 0.;
        for &(u, v, phase, a, b, strength) in &waves {
            let s = (x as f32 * u + y as f32 * v + phase).cos() * strength;
            dx += s * a;
            dy += s * b;
        }
        [(128. + dx * 59.) as u8, (128. + dy * 48.) as u8, 255, 255]
    })
}

// Sweep one continuous surface from entry arch over ridgeline and down to exit arch.
// Open bottom edges run below lake bed. End faces share vertices with upper slopes.
fn massif(w: &mut World3D, rock: MaterialId) {
    const N: usize = 66;
    const FACE: usize = 26;
    const SPAN: usize = ((tunnel::EXIT - tunnel::ENTRY) as usize) / 2;
    const END: usize = 2 * FACE + SPAN;
    let mut pos = Vec::new();
    let mut indices = Vec::new();

    for j in 0..=END {
        let t = (j.min(END - j) as f32 / FACE as f32).min(1.);
        let longitudinal = j.clamp(FACE, FACE + SPAN) - FACE;
        let s = tunnel::ENTRY + longitudinal as f32 * 2.;
        let side = if j < END / 2 { 1. } else { -1. };
        for i in 0..=N {
            let a = ((i as f32 - 33.) / 32.).clamp(-1., 1.) * FRAC_PI_2;
            let foot = i == 0 || i == N;
            let (sn, cs) = a.sin_cos();
            let x = sn * (7.24 + t * 49.);
            let f = |scale: f32| field(x / scale + 25., (s + t * 17.) / scale, 1049);
            let crag = |scale| 1. - (2. * f(scale) - 1.).abs();
            let detail = crag(13.) * 6. + crag(5.) * 3. + crag(2.) * 1.4;
            let span = 43. + f(53.) * 15. + detail * 0.67;
            let ridge = 34. + 30. * crag(48.) + 14. * crag(19.) + detail;
            let shift = t * cs * (f(43.) - 0.72) * 20.;
            let outer_x = sn * (7.24 + (span - 7.24) * t) + shift;
            let outer_y = if foot {
                -9.
            } else {
                3.4 + 6.1 * cs + t * ((ridge - 6.1) * cs * (1. - 0.38 * sn) - 8. * sn.abs().powi(3))
            };
            let depth = (1. - t) * (t * 4.) * (11. + (f(7.) - 0.5) * 6. + (f(2.) - 0.5) * 2.);
            let d = s + side * depth;
            pos.push(point(d, outer_x, outer_y));

            if i < N && j < END {
                let k = (j * (N + 1) + i) as u32;
                let b = k + (N + 1) as u32;
                indices.extend([k, k + 1, b, b, k + 1, b + 1]);
            }
        }
    }
    let mut normals = vec![Vec3::ZERO; pos.len()];
    for f in indices.chunks_exact(3) {
        let (a, b, c) = (f[0] as usize, f[1] as usize, f[2] as usize);
        let n = (pos[b] - pos[a]).cross(pos[c] - pos[a]).normalize_or_zero();
        for k in [a, b, c] {
            normals[k] += n;
        }
    }
    let mesh = w.mesh(
        Mesh3D::from_indexed(
            pos.iter().map(|p| p.to_array()).collect(),
            normals
                .iter()
                .map(|n| n.normalize_or_zero().to_array())
                .collect(),
            vec![[0., 0.]; pos.len()],
            indices,
        )
        .unwrap(),
    );
    let id = w.add(None, mesh, rock, Mat4::IDENTITY);
    w.node(id).casts_shadow = false;
    // Solid concrete rims overlap tunnel lining and seat against rock faces.
    let rim = w.material(Material3D {
        double_sided: true,
        scenery: true,
        reflected: true,
        ..Default::default()
    });
    for (s, dir) in [(tunnel::ENTRY, 1.), (tunnel::EXIT, -1.)] {
        let mut p = vec![];
        let mut n = vec![];
        let mut idx = vec![];
        let turn = Quat::from_rotation_y(heading(s));
        for (row, (offset, thickness)) in [
            (0.45, 0.),
            (-0.82, 0.),
            (-1., 0.17),
            (-1., 0.69),
            (-0.76, 0.88),
            (3., 0.88),
        ]
        .into_iter()
        .enumerate()
        {
            for i in 0..=34 {
                let a = ((i as f32 - 17.) / 16.).clamp(-1., 1.) * FRAC_PI_2;
                let (sn, cs) = a.sin_cos();
                let y = if i == 0 || i == 34 {
                    -0.6
                } else {
                    3.4 + (6.1 + thickness) * cs
                };
                p.push(point(s + offset * dir, (7.24 + thickness) * sn, y).to_array());
                let slope = match row {
                    0 | 1 => -1.,
                    2 | 3 => 0.,
                    _ => 1.,
                };
                n.push((turn * v(sn * slope, cs * slope, dir * 0.65).normalize()).to_array());
                if i < 34 && row < 5 {
                    let k = row as u32 * 35 + i;
                    idx.extend([k, k + 1, k + 35, k + 35, k + 1, k + 36]);
                }
            }
        }
        let mesh = w.mesh(Mesh3D::from_indexed(p, n, vec![[0., 0.]; 210], idx).unwrap());
        let id = colored(w, None, mesh, rim, Mat4::IDENTITY, 0x87919c);
        w.node(id).casts_shadow = false;
    }
}

fn repair_at(s: f32) -> Option<(f32, f32, f32)> {
    let key = (s / 48.).floor() as i32;
    (noise(key + 201) > 0.59).then(|| {
        (
            noise(key + 205) * 8. - 4.,
            6. + noise(key + 207) * 36.,
            0.47 + noise(key + 210) * 1.4,
        )
    })
}

pub(super) fn repair_height(s: f32, x: f32) -> f32 {
    let s = s.rem_euclid(LAP);
    let Some((offset, start, half)) = repair_at(s) else {
        return 0.;
    };
    let edge = (half - (x - offset).abs()).min(1.85 - (s % 48. - start).abs());
    // Raised joint on both edges, shallow crown across resurfaced section.
    let joint = (1. - edge.abs() / 0.34).max(0.);
    0.024 * edge.clamp(0., 0.35) / 0.35 + 0.032 * joint * joint
}

// Water collects in low spots between worn tire paths. Evaluate in track
// coordinates once so reflections stay on asphalt through turns and lap wrap.
fn water_film(x: f32, s: f32, line: f32, coarse: f32, streak: f32, grit: f32) -> u8 {
    let smooth = |v: f32| {
        let t = v.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let t = s / LAP;
    let basin = field(0.55 * x + 17. + 0.42 * coarse, t * 386., 386);
    let broken = field(1.75 * x + 3. * basin, t * 1097., 1097);
    let channel = ((x - line).abs() - 0.86).abs();
    let swept = 1. - smooth((channel - 0.055) / 0.45);
    let shoulder = smooth((x.abs() - 3.45) / 1.85);
    // Continuous damp film around shallow pools. Sharpest reflections remain
    // in still water. Shelter and drainage gradually dry tunnel interior.
    // Bridge gutters collect broad pools, with drier crown and wheel paths.
    let deck = smooth((174. - (s-crossing::MID).abs()) / 34.);
    let level = 0.53 * basin + 0.24 * coarse + 0.17 * broken + 0.06 * grit
        + deck * (0.045 + 0.065 * shoulder) + shoulder * 0.076 - swept * (0.14 + 0.09 * streak);
    let film = 0.44 * smooth((level - 0.27) / 0.30);
    // Keep small changes in water depth across a basin instead of clipping
    // its whole centre to a perfect mirror. Bake once into wear alpha.
    let relief = 0.055 * (1. - grit) + 0.035 * (1. - broken);
    let pool = (0.56 - relief) * smooth((level - 0.56) / 0.095);
    let drainage = tunnel::road_exposure(s);
    // Drain only at seam. Wider margins leave a pale dry stripe beside wet curbs.
    let margin = smooth((6. - x.abs()) / 0.025);
    (255. * (film + pool) * drainage * margin).round() as u8
}

#[test]
fn water_film_wraps_and_drains() {
    let water = |x, s| water_film(x, s, 0., 0.8, 0.5, 0.6);
    for i in -60..=60 {
        let x = i as f32 / 10.;
        assert_eq!(water(x, 0.), water(x, LAP));
        assert_eq!(water(x, tunnel::ENTRY + 120.), 0);
    }
    assert_eq!(water(-6., 200.), 0);
    assert_eq!(water(6., 200.), 0);
    for x in [-5.9765625, 5.9765625] {
        assert!((0..256).any(|i| water(x, i as f32) > 200));
    }
    let samples = (0..256).map(|i| water(2.1, i as f32)).collect::<Vec<_>>();
    assert!(samples.iter().any(|v| *v < 64));
    assert!(samples.iter().any(|v| *v > 224));
}

fn racing_line(s: f32) -> f32 {
    let bend = (heading(s + 35.) - heading(s)).sin();
    1.7 * bend + 1.1 * (s * std::f32::consts::TAU * 13. / LAP).sin()
}

// Match nearest wear texel at a tire contact without GPU readback.
pub(super) fn tire_water(x: f32, station: f32) -> f32 {
    let j = (station.rem_euclid(LAP) * 4096. / LAP).floor().min(4095.);
    let i = ((x + 6.) * 256. / 12.).floor().clamp(0., 255.);
    let s = (j + 0.5) * LAP / 4096.;
    let x = (i + 0.5) * 12. / 256. - 6.;
    let f = |rate: f32, n: i32| field(x * rate, j * n as f32 / 4096., n);
    water_film(x, s, racing_line(s), f(0.46, 72), f(5.4, 131), f(12., 1471)) as f32 / 255.
}

// One lap per map. Slow changes in binder, dust, tire polish and isolated cut repairs.
// Neutral multiplier is 128. Fine aggregate remains independent of this map.
pub(super) fn wear() -> Texture {
    let mut bytes = Vec::with_capacity(256 * 4096 * 4);
    for j in 0..4096 {
        let s = (j as f32 + 0.5) * LAP / 4096.;
        let f = |x: f32, n: i32| field(x, j as f32 * n as f32 / 4096., n);
        let damp = ((s - tunnel::ENTRY).min(tunnel::EXIT - s) / 18.).clamp(0., 1.);
        let bend = (heading(s + 35.) - heading(s)).sin();
        let line = racing_line(s);
        let repair = repair_at(s);
        for i in 0..256 {
            let x = (i as f32 + 0.5) * 12. / 256. - 6.;
            let coarse = f(x * 0.46, 72);
            let streak = f(x * 5.4, 131);
            let dirt = f(x * 12., 1471);
            let edges = ((x.abs() - 4.2 + 0.4 * coarse) / 1.75).clamp(0., 1.);
            let rut = (((x - line).abs() - 0.83).abs() * 1.4).min(1.);
            let polish = (1. - rut) * (0.26 + 0.74 * streak) * (0.12 + bend.abs());
            let mut y = 119. + 20. * (coarse - 0.5) + 13. * streak + 14. * (dirt - 0.5)
                - 39. * polish
                - 9. * damp
                - edges * (20. + 42. * streak);
            if let Some((offset, start, half)) = repair {
                let u = (x - offset).abs();
                let t = (s % 48. - start).abs();
                let bound = (u - half).max(t - 1.85) + 0.09 * (dirt - 0.5);
                if bound < 0. {
                    y *= if bound > -0.12 { 0.48 } else { 0.76 };
                }
            }
            if crossing::span(s) && (x.abs()-5.71).abs()<0.066 {
                y = 230. + 23. * dirt;
            }
            let dust = edges * (dirt * 0.6 + streak * 0.4);
            let contact = 0.64 + 0.36 * ((6. - x.abs()) / 0.105).clamp(0., 1.);
            bytes.extend([
                ((y + 34. * dust) * contact) as u8,
                ((y + 14. * dust) * contact) as u8,
                ((y - 6. * dust) * contact) as u8,
                water_film(x, s, line, coarse, streak, dirt),
            ]);
        }
    }
    Texture::rgba(256, 4096, bytes, true)
}

// Lane paint remains faintly visible under traffic-packed snow.
pub(super) fn packed_snow(x: i32, y: i32) -> [u8; 4] {
    let paint = asphalt(x * 2, y * 2)[0] > 90;
    let shade = if paint { 220 } else { 147 + (noise(x + 256 * y) * 19.) as u8 };
    [shade, shade + 3, shade + 8, 255]
}

// One lap, same UVs as wear. Windblown shoulders, paired compacted ruts
// along racing line, bare pavement under cover. No water in alpha.
pub(super) fn snow_cover() -> Texture {
    let mut bytes = Vec::with_capacity(128 * 2048 * 4);
    for j in 0..2048 {
        let t = (j as f32 + 0.5) / 2048.;
        let s = t * LAP;
        let line = racing_line(s);
        let shelter = 1. - tunnel::road_exposure(s);
        for i in 0..128 {
            let x = (i as f32 + 0.5) * 12. / 128. - 6.;
            let wind = field(0.65 * x, 117. * t, 117);
            let grain = field(4. * x, 739. * t, 739);
            let rut = ((x - line + 0.21 * (wind - 0.5)).abs() - 0.91).abs();
            let packed = (1. - rut / 0.52).clamp(0., 1.);
            let exposed = 91. + wind * 38. + grain * 19. + x.abs() * 6. - packed * 69.;
            let shade = (exposed * (1. - shelter) + 19. * shelter) as u8;
            bytes.extend([shade, shade, shade + 4, 0]);
        }
    }
    Texture::rgba(128, 2048, bytes, true)
}
