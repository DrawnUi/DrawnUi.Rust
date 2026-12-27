// Start bridge. Positive local Z faces approaching drivers.
use super::*;
use std::f32::consts::{PI, TAU};

const LOWER: f32 = 4.55;
const UPPER: f32 = 6.85;
const FRONT: f32 = 0.46;
const TIES: usize = 20;

#[derive(Default)]
struct Tubes {
    pos: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl Tubes {
    // All ends terminate in other members or in fabric fasteners.
    fn tube(&mut self, a: Vec3, b: Vec3, r: f32) {
        let axis = (b - a).normalize();
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let start = self.pos.len() as u32;
        let sides = if r > 0.05 { 10 } else { 6 };
        for i in 0..sides {
            let (s, c) = (TAU * i as f32 / sides as f32).sin_cos();
            let n = u * c + v * s;
            for p in [a, b] {
                self.pos.push((p + n * r).to_array());
                self.normals.push(n.to_array());
            }
            let j = start + i * 2;
            let k = start + (i + 1) % sides * 2;
            self.indices.extend([j, k, j + 1, k, k + 1, j + 1]);
        }
    }

    fn truss(&mut self, a: Vec3, b: Vec3, width: Vec3, bays: usize) {
        let corners = [
            -width - Vec3::Z * FRONT,
            width - Vec3::Z * FRONT,
            width + Vec3::Z * FRONT,
            -width + Vec3::Z * FRONT,
        ];
        for i in 0..4 {
            let u = corners[i];
            let v = corners[(i + 1) % 4];
            self.tube(a + u, b + u, 0.079);
            for j in 0..=bays {
                let p = a.lerp(b, j as f32 / bays as f32);
                if j % 2 == 0 || j == bays {
                    self.tube(p + u, p + v, 0.046);
                }
                if j < bays {
                    let q = a.lerp(b, (j + 1) as f32 / bays as f32);
                    let (l, r) = if j % 2 == 0 { (u, v) } else { (v, u) };
                    self.tube(p + l, q + r, 0.037);
                }
            }
        }
    }
}

// Artwork starts at upper left. Tension peaks at ties with shallow gathering
// between them. Keep cloth in front of cross braces even at deepest fold.
fn cloth(u: f32, t: f32) -> Vec3 {
    let span = (PI * u).sin();
    let middle = (PI * t).sin();
    let phase = TIES as f32 * TAU * u;
    let gather = 0.5 - 0.5 * phase.cos();
    let sag = span * (0.074 + 0.031 * t);
    let fold = 0.035 * (phase * 0.39 + t * 2.).sin() + 0.018 * (phase + 3. * t).sin();
    v(
        (u - 0.5) * 13.66,
        6.60 - 1.71 * t - sag - 0.032 * gather * (1. - 2. * t),
        FRONT + 0.14 + middle * (0.12 * span + fold) + 0.045 * gather * (1. - middle),
    )
}

fn fabric() -> Mesh3D {
    const X: usize = TIES * 6;
    const Y: usize = 12;
    let mut pos = vec![];
    let mut normals = vec![];
    let mut uv = vec![];
    let mut idx = vec![];
    for j in 0..=Y {
        for i in 0..=X {
            let u = i as f32 / X as f32;
            let t = j as f32 / Y as f32;
            let dx = cloth(u + 0.001, t) - cloth(u - 0.001, t);
            let dy = cloth(u, t - 0.001) - cloth(u, t + 0.001);
            pos.push(cloth(u, t).to_array());
            normals.push(dx.cross(dy).normalize().to_array());
            uv.push([u, t]);
            if i < X && j < Y {
                let a = (j * (X + 1) + i) as u32;
                let b = a + X as u32 + 1;
                idx.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    Mesh3D::from_indexed(pos, normals, uv, idx).unwrap()
}

pub(super) fn build(w: &mut World3D, steel: MaterialId) {
    let mut frame = Tubes::default();
    for side in [-6.66, 6.66] {
        frame.truss(v(side, 0., 0.), v(side, LOWER, 0.), Vec3::X * 0.36, 6);
    }
    let center = (UPPER + LOWER) * 0.5;
    frame.truss(
        v(-7.02, center, 0.),
        v(7.02, center, 0.),
        Vec3::Y * (UPPER - center),
        12,
    );
    for i in 0..=TIES {
        for (t, y) in [(0., UPPER), (1., LOWER)] {
            let p = cloth(i as f32 / TIES as f32, t);
            frame.tube(v(p.x, y, FRONT), p + Vec3::Z * 0.012, 0.018);
            frame.tube(p - Vec3::Z * 0.03, p + Vec3::Z * 0.03, 0.033);
        }
    }
    let uv = vec![[0., 0.]; frame.pos.len()];
    let tubes = w.mesh(Mesh3D::from_indexed(frame.pos, frame.normals, uv, frame.indices).unwrap());
    let cloth = w.mesh(fabric());
    let mut print = Material3D {
        shading: Shading::MetallicRoughness,
        roughness: 0.94,
        metallic: 0.,
        double_sided: true,
        scenery: true,
        fragment: Some(circuit::BRAND),
        ..Default::default()
    };
    print.textures.insert(
        "baseMap".into(),
        w.texture(Texture::decode(include_bytes!("gantry.jpg"), false).unwrap()),
    );
    let print = w.material(print);
    let transform = Mat4::from_rotation_translation(
        Quat::from_rotation_y(heading(START_LINE)),
        point(START_LINE, 0., 0.),
    );
    for (mesh, mat, color) in [(tubes, steel, 0xd4dbe1), (cloth, print, 0xffffff)] {
        let id = colored(w, None, mesh, mat, transform, color);
        w.node(id).fade_start = 155.;
        w.node(id).max_distance = 265.;
    }
}
