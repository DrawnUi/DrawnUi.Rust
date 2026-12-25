use super::*;
use std::f32::consts::TAU;

// Station, offshore distance and yaw relative to road. Keep hulls clear
// of seawall while framing each yacht from approach to right-hand bend.
pub(super) const START_YACHT: (f32, f32, f32) = (121., 27., -1.04);
const BAY_YACHT: (f32, f32, f32) = (560., 29., 0.97);

pub struct Harbor {
    boats: [(NodeId, NodeId); 3],
    birds: Vec<(NodeId, [NodeId; 2], [NodeId; 2])>,
    /// Fenders, globes, mast lights and gull bodies with their plain far sphere
    /// (graphics::Scenery::far).
    pub far: Vec<(NodeId, MeshId, MaterialId, f32)>,
}

// Superelliptical waterlines, swept bow, tucked stern and rising gunwale.
fn hull(upper: bool) -> Mesh3D {
    let mut pos = vec![];
    let mut n = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    // Meet at one shared boot stripe. Scaling a second complete hull made
    // both shells cross each other near bow and stern.
    const STRIPE: (f32, f32, f32) = (0.22, 0.90, 0.08);
    let levels = if upper {
        &[
            STRIPE,
            (1.31, 1., 0.81),
            (1.48, 1., 0.81),
            (1.49, 0.001, 0.81),
        ][..]
    } else {
        &[(-1.35, 0.08, 0.), (-0.55, 0.76, 0.), STRIPE][..]
    };
    for (j, &(y, r, sheer)) in levels.iter().enumerate() {
        for i in 0..=64u32 {
            let (sn, cs) = ((i % 64) as f32 * TAU / 64.).sin_cos();
            let z = cs.signum() * cs.abs().powf(0.62);
            let x = sn.signum() * sn.abs().powf(0.66) * (1. - 0.69 * (-z).max(0.).powi(2));
            pos.push([
                x * r * 2.94,
                y + sheer * (-z).max(0.).powi(3),
                z * (8.2 + r * 2.4),
            ]);
            n.push(
                v(sn, if upper && j >= 2 { 1. } else { -0.21 }, cs * 0.34)
                    .normalize()
                    .to_array(),
            );
            uv.push([i as f32 / 64., j as f32 / (levels.len() - 1) as f32]);
            if i < 64 && j + 1 < levels.len() {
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
    pub fn roots(&self) -> [NodeId; 3] { self.boats.map(|(id, _)| id) }
    pub fn new(w: &mut World3D, fabric: MeshId, flag_mat: MaterialId) -> Self {
        let mat = w.material(Material3D {
            shading: Shading::MetallicRoughness,
            roughness: 0.74,
            reflected: true,
            double_sided: true,
            ..Default::default()
        });
        let shell = w.mesh(hull(false));
        let topsides = w.mesh(hull(true));
        let cube = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let ball = w.mesh(Mesh3D::sphere(1.));
        // The same ball for 60 m and beyond, where the largest (0.4 m) is a few pixels across.
        let plain = w.mesh(Mesh3D::lathe(&(0..=6).map(|i| std::f32::consts::PI * (i as f32 / 6. - 0.5)).map(|a| (a.cos(), a.sin())).collect::<Vec<_>>(), 12));
        // Shaded round as `ball`: every normal points away from the center.
        let count = w.geometry(plain).vertices().len();
        w.geometry(plain).edit(0..count, |vertices| {
            for v in vertices { v.normal = Vec3::from(v.position).normalize_or_zero().to_array(); }
        });
        let mut far = Vec::new();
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
                if mesh == ball {
                    far.push((item, plain, mat, 60.));
                }
            };
            let white = 0xf4f1e9;
            let navy = 0x102538;
            add(
                shell,
                Vec3::ZERO,
                Vec3::ONE,
                if i == 0 { navy } else { 0x306276 },
            );
            add(topsides, Vec3::ZERO, Vec3::ONE, white);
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
                        v(side * (2.88 - 0.018 * z.min(0.).powi(2)), 1.14, z),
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
            far.push((bulb, plain, mast_light, 60.));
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
        let birds = (0..28)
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
                far.push((body, plain, mat, 60.));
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
        Self { boats, birds, far }
    }
    pub fn update(&self, w: &mut World3D, t: f32, air: u8) -> [Vec3; 3] {
        let mut callers = [Vec3::ZERO; 3];
        for (i, (s, x, yaw)) in [START_YACHT, BAY_YACHT, (crossing::MID, 0., 0.)]
            .into_iter()
            .enumerate()
        {
            let a = t * 1.08 + i as f32 * 3.7;
            let (boat, flag) = self.boats[i];
            // Long elliptical course follows channel axis through both bridge spans.
            let (pos, angle) = if i == 2 {
                let (sn, cs) = (t * 0.032 + 0.45).sin_cos();
                let mut p = point(s, 0., 0.) + Quat::from_rotation_y(heading(s))
                    * v(152. * sn, 0., 34. * cs);
                p.y = -4.5 + 0.09 * a.sin();
                (p, heading(s) + (-152. * cs).atan2(34. * sn))
            } else {
                (point(s, x, -4.5 + 0.09 * a.sin()), heading(s) + yaw)
            };
            let rotation = Quat::from_rotation_y(angle)
                * Quat::from_rotation_z(0.021 * a.sin())
                * Quat::from_rotation_x(0.009 * (a * 0.7).sin());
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
            w.node(*id).visible = air < 5;
            if air >= 5 { continue; }
            let k = i as f32;
            let s = match i {
                0..=6 => START_YACHT.0 + 35.,
                20.. => START_YACHT.0 - 14.,
                7..=12 => BAY_YACHT.0 + 27.,
                _ => crossing::MID,
            };
            let a = t * (0.23 + 0.045 * noise(i as i32)) + k * 0.27;
            let path = Quat::from_rotation_y(heading(s));
            let center = point(s, if (13..20).contains(&i) { 0. } else { 23. }, 8.)
                + path
                    * v(
                        21. * a.cos() + 4. * (k * 7.).sin(),
                        4. * (k * 8.).sin() + 1.9 * (a * 2.).cos(),
                        34. * a.sin(),
                    );
            // Follow 1 high-flying caller in each flock.
            if matches!(i, 1 | 8 | 14) {
                callers[i / 7] = center;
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

// Flocks roost after sundown. Keep both daylight callers anchored to their birds.
pub(super) fn gull_gain(air: u8, weather: Weather) -> f32 {
    let activity = match air {
        5.. => 0.,
        4 => 0.40,
        1 | 2 => 1.,
        _ => 0.88,
    };
    activity * if weather.storm() { 0.45 } else { 1. }
}

#[test]
fn roost_after_sundown() {
    for mode in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow] {
        assert_eq!(gull_gain(5, mode), 0.);
        assert_eq!(gull_gain(6, mode), 0.);
        assert!(gull_gain(2, mode) > gull_gain(4, mode));
    }
}
