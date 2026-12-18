use super::*;
use std::f32::consts::TAU;

pub struct Harbor {
    boats: [(NodeId, NodeId); 2],
    birds: Vec<(NodeId, [NodeId; 2], [NodeId; 2])>,
}

// Superelliptical waterlines, swept bow, tucked stern and rising gunwale.
fn hull() -> Mesh3D {
    let mut pos = vec![];
    let mut n = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    let levels = [
        (-1.35, 0.08),
        (-0.55, 0.76),
        (0., 0.88),
        (1.31, 1.),
        (1.48, 1.),
        (1.49, 0.001),
    ];
    for (j, (y, r)) in levels.into_iter().enumerate() {
        for i in 0..=64u32 {
            let (sn, cs) = (i as f32 * TAU / 64.).sin_cos();
            let z = cs.signum() * cs.abs().powf(0.62);
            let x = sn.signum() * sn.abs().powf(0.66) * (1. - 0.69 * (-z).max(0.).powi(2));
            pos.push([
                x * r * 2.94,
                y + 0.81 * (-z).max(0.).powi(3),
                z * (8.2 + r * 2.4),
            ]);
            n.push(
                v(sn, if j > 3 { 1. } else { -0.21 }, cs * 0.34)
                    .normalize()
                    .to_array(),
            );
            uv.push([i as f32 / 64., j as f32 / 5.]);
            if i < 64 && j < 5 {
                let a = j as u32 * 65 + i;
                idx.extend([a, a + 1, a + 65, a + 65, a + 1, a + 66]);
            }
        }
    }
    Mesh3D::from_indexed(pos, n, uv, idx).unwrap()
}
// Loft elliptical waterlines. Each ring describes height, beam, bow and stern.
fn loft(rings: &[(f32, f32, f32, f32)]) -> Mesh3D {
    let (mut pos, mut normals, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    let sample = |j: usize, a: f32| {
        let (height, beam, bow, stern) = rings[j];
        let (sn, cs) = a.sin_cos();
        let z = cs.signum() * cs.abs().powf(0.79);
        v(
            beam * sn.signum() * sn.abs().powf(0.79) * (1. + 0.19 * z),
            height + 0.24 * z * z - 0.15 * z - 0.09 * sn * sn,
            (bow + stern + (stern - bow) * z) * 0.5,
        )
    };
    for j in 0..rings.len() {
        for i in 0..=96 {
            let a = i as f32 * TAU / 96.;
            let tangent = sample(j, a + 0.012) - sample(j, a - 0.012);
            let rise = sample((j + 1).min(rings.len() - 1), a) - sample(j.saturating_sub(1), a);
            pos.push(sample(j, a).to_array());
            normals.push(tangent.cross(rise).normalize_or_zero().to_array());
            uv.push([i as f32 / 96., j as f32]);
            if i < 96 && j + 1 < rings.len() {
                let k = (j * 97 + i) as u32;
                idx.extend([k, k + 1, k + 97, k + 97, k + 1, k + 98]);
            }
        }
    }
    Mesh3D::from_indexed(pos, normals, uv, idx).unwrap()
}
fn wing(tip: bool) -> Mesh3D {
    let pts = if tip {
        vec![
            [0., 0., -0.135],
            [0., 0., 0.14],
            [0.32, 0.02, 0.05],
            [0.30, 0., 0.25],
            [0.73, -0.09, 0.47],
        ]
    } else {
        vec![
            [0., 0., -0.11],
            [0., 0., 0.16],
            [0.23, 0.052, -0.15],
            [0.23, 0.05, 0.15],
            [0.55, 0.12, -0.135],
            [0.55, 0.12, 0.14],
        ]
    };
    let ix = if tip {
        vec![0, 1, 2, 1, 3, 2, 2, 3, 4]
    } else {
        vec![0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4]
    };
    let l = pts.len();
    Mesh3D::from_indexed(pts, vec![[0., 1., 0.]; l], vec![[0., 0.]; l], ix).unwrap()
}
impl Harbor {
    pub fn new(w: &mut World3D, fabric: MeshId, flag_mat: MaterialId) -> Self {
        let mat = w.material(Material3D {
            reflected: true,
            double_sided: true,
            ..Default::default()
        });
        let shell = w.mesh(hull());
        let cube = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let ball = w.mesh(Mesh3D::sphere(1.));
        let deck = w.mesh(loft(&[
            (1.4, 2.58, -8.4, 8.9),
            (1.72, 2.86, -8.6, 9.2),
            (1.86, 2.84, -8.55, 9.15),
            (1.94, 2.55, -8., 8.7),
            (1.95, 0.01, 0., 0.04),
        ]));
        let base = w.mesh(loft(&[
            (1.76, 2.5, -7.5, 7.),
            (2.15, 2.52, -6.9, 6.6),
            (2.42, 2.43, -6., 6.1),
        ]));
        let glass = w.mesh(loft(&[
            (2.4, 2.44, -6.04, 6.14),
            (2.57, 2.39, -5.62, 5.94),
            (3.32, 2.04, -3.43, 5.4),
            (3.46, 1.95, -3., 5.2),
        ]));
        let canopy = w.mesh(loft(&[
            (3.29, 2.02, -3.5, 5.45),
            (3.43, 2.36, -4.26, 7.04),
            (3.52, 2.38, -4.3, 7.12),
            (3.65, 2.15, -3.8, 6.4),
            (3.81, 1.18, -2.1, 4.2),
            (3.88, 0.01, 1., 1.05),
        ]));
        let glazing = w.material(Material3D {
            reflected: true,
            shading: Shading::MetallicRoughness,
            roughness: 0.19,
            metallic: 0.46,
            reflectivity: 1.22,
            ..Default::default()
        });
        let mast_light = w.material(Material3D {
            reflected: true,
            shading: Shading::Unlit,
            ..Default::default()
        });
        let boats = std::array::from_fn(|i| {
            let id = w.group(None, Mat4::IDENTITY);
            let mut add = |mesh, p, size, c| {
                let item = colored(w, Some(id), mesh, mat, tr(p, size), c);
                w.node(item).casts_shadow = false;
            };
            let white = 0xf4f1e9;
            let navy = 0x102538;
            add(
                shell,
                Vec3::ZERO,
                Vec3::ONE,
                if i == 0 { navy } else { 0x306276 },
            );
            add(shell, v(0., 0.38, 0.), v(1.015, 0.91, 1.012), white);
            add(deck, Vec3::ZERO, Vec3::ONE, white);
            for (p, size) in [
                (Vec3::ZERO, Vec3::ONE),
                (v(0., 2.24, 0.85), v(0.78, 0.73, 0.64)),
            ] {
                add(base, p, size, white);
                add(canopy, p, size, white);
            }
            for side in [-1., 1.] {
                for j in -2..=2 {
                    let z = j as f32 * 1.13;
                    add(
                        ball,
                        v(side * (2.94 + 0.18 * z - 0.025 * z * z), 1.14, z),
                        v(0.105, 0.134, 0.42),
                        navy,
                    );
                }
            }
            for side in [-1., 1.] {
                for j in -3..=3 {
                    add(
                        cube,
                        v(side * 2.53, 2.04, j as f32 * 1.76),
                        v(0.049, 0.7, 0.049),
                        white,
                    );
                }
                add(cube, v(side * 2.53, 2.38, 0.), v(0.052, 0.05, 10.62), white);
                add(ball, v(side * 1.09, 5.25, 1.3), v(0.38, 0.43, 0.38), white);
            }
            add(cube, v(0., 6.1, 2.), v(0.13, 2.91, 0.15), white);
            add(cube, v(0., 6.31, 2.), v(1.87, 0.14, 0.24), white);
            add(cube, v(0., 6.04, 3.8), v(0.053, 2.22, 0.053), navy);
            let flag = colored(w, Some(id), fabric, flag_mat, Mat4::IDENTITY, 0xffffff);
            w.node(flag).casts_shadow = false;
            let bulb = colored(
                w,
                Some(id),
                ball,
                mast_light,
                tr(v(0., 7.21, 3.8), v(0.12, 0.14, 0.12)),
                0xffffff,
            );
            w.node(bulb).casts_shadow = false;
            for (p, size) in [
                (Vec3::ZERO, Vec3::ONE),
                (v(0., 2.24, 0.85), v(0.78, 0.73, 0.64)),
            ] {
                let window = colored(w, Some(id), glass, glazing, tr(p, size), 0x10283c);
                w.node(window).casts_shadow = false;
            }
            (id, flag)
        });
        let arm = w.mesh(wing(false));
        let tip = w.mesh(wing(true));
        let birds = (0..13)
            .map(|_| {
                let id = w.group(None, Mat4::IDENTITY);
                let body = colored(
                    w,
                    Some(id),
                    ball,
                    mat,
                    tr(Vec3::ZERO, v(0.091, 0.096, 0.31)),
                    0xf4f0de,
                );
                w.node(body).casts_shadow = false;
                let arms = std::array::from_fn(|_| {
                    colored(w, Some(id), arm, mat, Mat4::IDENTITY, 0xfaf9f5)
                });
                let tips = arms.map(|a| colored(w, Some(a), tip, mat, Mat4::IDENTITY, 0x545b62));
                for n in arms.into_iter().chain(tips) {
                    w.node(n).casts_shadow = false;
                }
                (id, arms, tips)
            })
            .collect();
        Self { boats, birds }
    }
    pub fn update(&self, w: &mut World3D, t: f32) -> [Vec3; 2] {
        let mut callers = [Vec3::ZERO; 2];
        for (i, (s, x, yaw)) in [(121., 27., -1.04), (560., 29., 0.97)]
            .into_iter()
            .enumerate()
        {
            let a = t * 1.08 + i as f32 * 3.7;
            let (boat, flag) = self.boats[i];
            let rotation = Quat::from_rotation_y(heading(s) + yaw)
                * Quat::from_rotation_z(0.021 * a.sin())
                * Quat::from_rotation_x(0.009 * (a * 0.7).sin());
            let pos = point(s, x, -4.5 + 0.09 * a.sin());
            w.node(boat).local = Mat4::from_scale_rotation_translation(
                Vec3::splat(if i == 0 { 1.62 } else { 1.78 }), rotation, pos,
            );
            // Move with mast but cancel hull heading and roll for shared wind.
            w.node(flag).local = Mat4::from_scale_rotation_translation(
                v(1.04, 0.55, 0.5), rotation.inverse() * wind_rotation(), v(0., 6.84, 3.8),
            );
            w.node(flag).data = Vec4::new(wind_phase(pos), 0.85, 0.005, 0.016);
        }
        for (i, (id, arms, tips)) in self.birds.iter().enumerate() {
            let k = i as f32;
            let s = if i < 7 { 156. } else { 587. };
            let a = t * (0.23 + 0.045 * noise(i as i32)) + k * 0.27;
            let path = Quat::from_rotation_y(heading(s));
            let center = point(s, 23., 8.)
                + path
                    * v(
                        21. * a.cos() + 4. * (k * 7.).sin(),
                        4. * (k * 8.).sin() + 1.9 * (a * 2.).cos(),
                        34. * a.sin(),
                    );
            // Follow 1 high-flying caller in each flock.
            if i == 1 || i == 8 {
                callers[usize::from(i == 8)] = center;
            }
            w.node(*id).local = Mat4::from_rotation_translation(
                path * Quat::from_rotation_y((21. * a.sin()).atan2(-34. * a.cos()))
                    * Quat::from_rotation_z(0.27),
                center,
            );
            let phase = t * (13. + noise(i as i32) * 3.) + k * 7.3;
            let stroke = 0.1 + 0.49 * (t * 1.51 + k).cos().max(0.);
            for j in 0..2 {
                let side = 2. * j as f32 - 1.;
                w.node(arms[j]).local = Mat4::from_scale_rotation_translation(
                    v(side, 1., 1.),
                    Quat::from_rotation_z(side * stroke * phase.sin()),
                    Vec3::ZERO,
                );
                w.node(tips[j]).local = Mat4::from_rotation_translation(
                    Quat::from_rotation_z(stroke * 0.61 * (phase - 0.88).sin()),
                    v(0.55, 0.12, 0.),
                );
            }
        }
        callers
    }
}
