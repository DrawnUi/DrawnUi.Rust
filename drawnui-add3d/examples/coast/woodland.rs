//! Roadside forest. Scatter coordinates are lateral offset and lap station.
use super::*;
use std::f32::consts::TAU;

const CUT: f32 = 0.39;

// Offline-simplified glTF primitives, little endian. 1 u16 vertex count,
// 8 signed Q14 components per vertex (position, normal, UV), then u16 indices.
fn scan(bytes: &[u8]) -> Mesh3D {
    let mut words = bytes
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]));
    let count = words.next().unwrap();
    let mut p = Vec::new();
    let mut n = Vec::new();
    let mut uv = Vec::new();
    let mut read = || words.next().unwrap() as i16 as f32 / 16384.;
    for _ in 0..count {
        p.push([read(), read(), read()]);
        n.push([read(), read(), read()]);
        uv.push([read(), read()]);
    }
    Mesh3D::from_indexed(p, n, uv, words.map(u32::from).collect()).unwrap()
}

#[derive(Default)]
struct Crown {
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
}
fn radial(angle: f32) -> Vec3 {
    v(angle.cos(), 0., angle.sin())
}
impl Crown {
    fn quad(&mut self, p: [Vec3; 4], a: Vec3, b: Vec3, uv: [f32; 4]) {
        let i = self.p.len() as u32;
        self.p.extend(p.map(|v| v.to_array()));
        self.n.extend([a, b, a, b].map(|v| v.to_array()));
        let [l, t, r, d] = uv;
        self.uv.extend([[l, d], [r, d], [l, t], [r, t]]);
        self.indices.extend([i, i + 1, i + 2, i + 2, i + 1, i + 3]);
    }
    // Bark UVs stay inside opaque portion of leaf mask for shadow pass.
    fn limb(&mut self, base: Vec3, end: Vec3, r: f32, tip: f32, sides: i32) {
        let axis = (end - base).normalize();
        let x = axis.any_orthonormal_vector();
        let z = axis.cross(x);
        let dir = |i: i32| {
            let (s, c) = (i as f32 * TAU / sides as f32).sin_cos();
            x * c + z * s
        };
        for i in 0..sides {
            let a = dir(i);
            let b = dir(i + 1);
            self.quad(
                [base + a * r, base + b * r, end + a * tip, end + b * tip],
                a,
                b,
                [0.76, 0.72, 0.9, 0.89],
            );
        }
    }
    fn foliage(&mut self, center: Vec3, out: Vec3, size: f32, seed: i32, cards: i32) {
        for i in 0..cards {
            let k = seed + i * 71;
            let side = radial(i as f32 * 2.40 + noise(k) * 1.2);
            // Roll each spray around its own plane normal. Horizontal UV rows
            // across hundreds of sprays otherwise read as parallel shelves.
            let normal = (side.cross(Vec3::Y) + Vec3::Y * (noise(k + 3) - 0.5) * 1.6).normalize();
            let rotation = Quat::from_axis_angle(normal, (noise(k + 1) - 0.5) * 2.45);
            let width = rotation * side * size * 0.43;
            let up = rotation * normal.cross(side) * size;
            let base = center + side * (noise(k + 4) - 0.5) * size * 0.9 - up * 0.37;
            let end = base + up;
            let normal = (out + normal * 0.64 + Vec3::Y * 0.46).normalize();
            self.quad(
                [base - width, base + width, end - width, end + width],
                (normal - side * 0.61).normalize(),
                (normal + side * 0.61).normalize(),
                [0.001, 0.002, 0.469, 0.998],
            );
        }
    }
    /// `far`: the same tree for 150 m and beyond (graphics::Scenery::twin): a thin trunk, no
    /// twigs, one spray per fork standing for its seven, so the outline and the leaf coverage stay.
    fn grow(seed: i32, bush: bool, far: bool) -> Mesh3D {
        let mut tree = Self::default();
        let lean = radial(noise(seed) * TAU) * 0.115;
        let mut base = Vec3::ZERO;
        let levels = if bush { 3 } else { 7 };
        for i in 0..levels {
            let k = seed + i * 113;
            let h = (i + 1) as f32 / levels as f32;
            let end = Vec3::Y * h * 0.86 + lean * h + radial(noise(k + 1) * TAU) * 0.025;
            let radius = |t: f32| (1. - t) * 0.023 + 0.004;
            tree.limb(base, end, radius(i as f32 / levels as f32), radius(h), if far { 3 } else { 7 });
            if bush || i >= 2 {
                for j in 0..3 {
                    let key = k + j * 2307;
                    let dir = radial((i * 3 + j) as f32 * 2.4 + noise(key + 2) * 0.97);
                    let origin = base.lerp(end, noise(key + 3));
                    let span = if bush { 0.59 } else { 0.39 - 0.20 * h * h };
                    let elbow =
                        origin + dir * span * (0.32 + noise(key + 5) * 0.36) + Vec3::Y * 0.10;
                    if !far {
                        tree.limb(origin, elbow, 0.011, 0.006, 4);
                    }
                    for f in 0..3 {
                        let m = key + f * 401;
                        let fork = (dir + dir.cross(Vec3::Y) * (f as f32 - 1.) * 1.17).normalize();
                        let tip = elbow
                            + fork * span * (0.22 + noise(m + 6) * 0.44)
                            + Vec3::Y * (0.02 + noise(m + 7) * 0.17);
                        let size = if bush {
                            0.52
                        } else {
                            0.155 + noise(m + 8) * 0.088
                        };
                        if far {
                            // One spray for the fork's seven. Its size and place matched by eye to the
                            // full tree on phone pictures past 150 m (the seven overlap a lot).
                            tree.foliage(elbow.lerp(tip, 0.55), fork, size * 1.3, m + 9, 1);
                            continue;
                        }
                        tree.limb(elbow, tip, 0.006, 0.001, 3);
                        tree.foliage(tip, fork, size, m + 9, if bush { 3 } else { 5 });
                        if !bush {
                            tree.foliage(elbow.lerp(tip, 0.38), dir, size * 0.85, m + 57, 2);
                        }
                    }
                }
            }
            base = end;
        }
        Mesh3D::from_indexed(tree.p, tree.n, tree.uv, tree.indices).unwrap()
    }
}

fn surface(w: &mut World3D, kind: f32, color: &[u8], alpha: Option<&[u8]>) -> MaterialId {
    let texture = if let Some(mask) = alpha {
        Texture::decode_with_alpha(color, mask, false)
            .unwrap()
            .with_alpha_coverage(CUT)
    } else {
        Texture::decode(color, false).unwrap()
    };
    let mut mat = Material3D {
        scenery: true,
        reflected: kind != 2.,
        double_sided: alpha.is_some(),
        alpha_cutoff: if alpha.is_some() { CUT } else { 0. },
        order: if alpha.is_some() { 3 } else { 0 },
        vertex: Some(include_str!("scenery.vert")),
        fragment: Some(concat!(
            "#version 330 core\n",
            include_str!("scenery.glsl"),
            include_str!("shared/types.glsl"),
            "\n",
            include_str!("shared/woodland.sksl"),
            "\n",
            include_str!("woodland.frag")
        )),
        ..Default::default()
    };
    mat.textures.insert("baseMap".into(), w.texture(texture));
    mat.uniforms
        .insert("plantKind".into(), Uniform::Float(kind));
    w.material(mat)
}

fn clear(p: &ScatterPoint) -> bool {
    !crossing::span(p.z) && !(tunnel::ENTRY - 9. ..tunnel::EXIT + 9.).contains(&p.z)
        && (p.x > 23. || !(-5..=5).any(|i| circuit::stands(p.z + i as f32)))
}

pub(super) fn build(w: &mut World3D, detail: &mut graphics::Scenery, grove: &[Vec3]) {
    use merge::Kind::Fixed;
    let rocks = [
        include_bytes!("nature/rock_moss_set_01-0.mesh").as_slice(),
        include_bytes!("nature/rock_moss_set_01-2.mesh").as_slice(),
        include_bytes!("nature/rock_moss_set_01-3.mesh").as_slice(),
    ]
    .map(|b| w.mesh(scan(b)));
    let rock = surface(
        w,
        0.,
        include_bytes!("nature/rock_moss_set_01_diff_1k.jpg"),
        None,
    );
    let leaf = surface(
        w,
        1.,
        include_bytes!("nature/tree_small_02_leaves_diff_1k.jpg"),
        Some(include_bytes!("nature/tree_small_02_leaves_alpha_1k.jpg")),
    );
    let fern = surface(
        w,
        2.,
        include_bytes!("nature/fern_02_diff_1k.jpg"),
        Some(include_bytes!("nature/fern_02_alpha_1k.jpg")),
    );
    let ferns = w.mesh(scan(include_bytes!("nature/fern_02-2.mesh")));
    let trees = [19, 321, 6781].map(|seed| w.mesh(Crown::grow(seed, false, false)));
    let far = [19, 321, 6781].map(|seed| w.mesh(Crown::grow(seed, false, true)));
    let bush = w.mesh(Crown::grow(509, true, false));
    for (i, &site) in grove.iter().enumerate() {
        let h = 5. + noise(i as i32 * 27) * 6.;
        let center = site - Vec3::Y * 1.45;
        let model = Mat4::from_scale_rotation_translation(
            v(h, h, h), Quat::from_rotation_y(i as f32 * 2.4), center,
        );
        let near = detail.plant(w, trees[i % 3], leaf, model, [0xb1cf90, 0x92b899, 0xd6dd94, 0x9fb466][i % 4],
            Vec4::new(center.y, h, 0.87, 0.), false, Fixed, 0.);
        detail.twin(w, near, far[i % 3], leaf, 0.);
    }
    // Place detail once. All layers keep their original geometry as camera
    // moves, including reflections. Limit density here instead of fading
    // individual crowns and branches into view over distant conifers.
    for (layer, lo, hi, gap, budget) in [
        (0, 10.8, 22., 3.8, 880),
        (1, 15., 26., 12., 102),
        (2, 10.1, 16., 2.8, 420),
        (3, 9.45, 13., 1.1, 760),
    ] {
        // Keep original coast scatter independent from the bridge approach.
        let sampler = Scatter2D::new(511 + layer, [lo, 0.], [hi, 1536.], gap).unwrap();
        let shifted = |mut p: ScatterPoint| {
            if p.z >= 560. { p.z += 768.; }
            p
        };
        let original = sampler.generate(budget, |p| clear(&shifted(*p)));
        let approach = Scatter2D::new(1511 + layer, [lo, 560. + gap], [hi, 1328. - gap], gap).unwrap();
        for p in original.into_iter().map(shifted).chain(approach.generate(budget / 2, clear)) {
            let scale = p.random(1);
            let choice = p.index % 3;
            let (mesh, mat, height, width, burial, color) = match layer {
                0 => {
                    let r = 1.55 + scale * 3.2;
                    (
                        rocks[choice],
                        rock,
                        r,
                        (r * 0.93).min((p.x - 7.7) / 1.72),
                        0.17 * r,
                        0xffffff,
                    )
                }
                1 => {
                    let h = 5.5 + scale * 4.5;
                    (
                        trees[choice],
                        leaf,
                        h,
                        h * (0.64 + p.random(2) * 0.19),
                        0.45,
                        [0xc9e4aa, 0xeff3bb, 0x97ceb0, 0xffdc8a][p.index % 4],
                    )
                }
                2 => {
                    let h = 1.14 + scale * 1.96;
                    (bush, leaf, h, h * 0.85, 0.28, 0xc5dc92)
                }
                _ => {
                    let h = 4.6 + scale * 4.2;
                    (
                        ferns,
                        fern,
                        h,
                        h.min((p.x - 7.85) / 0.4),
                        0.075,
                        0xe7efad,
                    )
                }
            };
            let y = landscape::elevation(-1., p.x, p.z) - burial;
            let center = point(p.z, -p.x, y);
            let model = Mat4::from_scale_rotation_translation(
                v(width, height, width),
                Quat::from_rotation_y(TAU * p.random(3)),
                center,
            );
            // Reach: where Low ends each layer.
            let reach = [135., 290., 105., 82.][layer as usize];
            let near = detail.plant(w, mesh, mat, model, color, Vec4::new(center.y, height, 0.72 + 0.41 * p.random(4), 0.),
                layer != 3 && p.x < 22., Fixed, reach);
            if layer == 1 {
                detail.twin(w, near, far[choice], leaf, reach);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn woodland_geometry_and_clearances() {
    for bush in [true, false] {
        Crown::grow(19, bush, false);
    }
    scan(include_bytes!("nature/fern_02-2.mesh"));
    scan(include_bytes!("nature/rock_moss_set_01-0.mesh"));
    for p in Scatter2D::new(5, [10., 0.], [16., LAP], 2.)
        .unwrap()
        .generate(500, clear)
    {
        assert!(!circuit::stands(p.z));
        assert!(!(tunnel::ENTRY..tunnel::EXIT).contains(&p.z));
    }
}
