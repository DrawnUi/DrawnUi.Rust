//! Dynamic thick lines and trails built from ordinary indexed triangles.
use super::{Mesh3D, MeshId, Vec3, World3D};

/// Fixed capacity strip. Attach mesh with World3D::add, then update before drawing.
/// Supply points in mesh-local space from tail to head. Use a double-sided material
/// for paths that double back. Widths are in local units, not screen pixels.
pub struct Ribbon {
    mesh: MeshId,
    capacity: usize,
    path: Vec<(Vec3, f32)>,
}

impl World3D {
    /// Allocate once. Unused segments are excluded from draw range.
    pub fn ribbon(&mut self, capacity: usize) -> Ribbon {
        assert!((2..=i32::MAX as usize / 6).contains(&capacity));
        let mut indices = Vec::with_capacity((capacity - 1) * 6);
        for i in 0..capacity as u32 - 1 {
            let a = i * 2;
            indices.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
        }
        let n = capacity * 2;
        let mesh = self.mesh(
            Mesh3D::from_indexed(
                vec![[0.; 3]; n],
                vec![[0.; 3]; n],
                vec![[0.; 2]; n],
                indices,
            )
            .unwrap(),
        );
        self.geometry(mesh).set_draw_range(0..0);
        Ribbon {
            mesh,
            capacity,
            path: Vec::with_capacity(capacity),
        }
    }
}

impl Ribbon {
    pub fn mesh(&self) -> MeshId {
        self.mesh
    }

    /// Use camera eye minus target for camera-facing lines or ground normal for tire trails.
    /// Width interpolates along arc length. Excess oldest points are dropped.
    /// Zero or one distinct point hides the strip. UV runs from (0,0) to (1,1).
    pub fn update(&mut self, world: &mut World3D, points: &[Vec3], normal: Vec3, widths: [f32; 2]) {
        let normal = normal
            .try_normalize()
            .expect("expected finite nonzero normal");
        assert!(widths.iter().all(|x| x.is_finite() && *x >= 0.));
        let path = &mut self.path;
        path.clear();
        for &p in &points[points.len().saturating_sub(self.capacity)..] {
            assert!(p.is_finite());
            let mut length = 0.;
            if let Some(&(prev, d)) = path.last() {
                let step = p.distance(prev);
                if step <= 1e-6 {
                    continue;
                }
                length = d + step;
            }
            path.push((p, length));
        }
        let geo = world.geometry(self.mesh);
        geo.set_draw_range(0..path.len().saturating_sub(1) * 6);
        if path.len() < 2 {
            return;
        }
        let total = path.last().unwrap().1;
        let mut prev = normal.any_orthonormal_vector();
        let mut last = [Vec3::ZERO; 2];
        geo.edit(0..path.len() * 2, |vertices| {
            for (i, &(p, d)) in path.iter().enumerate() {
                let t = d / total;
                let next = path
                    .get(i + 1)
                    .and_then(|q| normal.cross(q.0 - p).try_normalize())
                    .unwrap_or(prev);
                if i == 0 {
                    prev = next;
                }
                let side = (prev + next).try_normalize().unwrap_or(next);
                // Bound miter length at tight corners.
                let offset =
                    side * (0.5 * (widths[0] * (1. - t) + widths[1] * t) / side.dot(next).max(0.5));
                for j in 0..2 {
                    let mut at = if j == 0 { p - offset } else { p + offset };
                    // On the inner side of a turn tighter than the strip, the edge would run
                    // backwards and flip its triangles: it pivots on its last vertex instead.
                    if i > 0 && (at - last[j]).dot(p - path[i - 1].0) < 0. {
                        at = last[j];
                    }
                    last[j] = at;
                    let v = &mut vertices[2 * i + j];
                    v.position = at.to_array();
                    v.normal = normal.to_array();
                    v.uv = [t, j as f32];
                }
                prev = next;
            }
        });
        // Ignore stale tail vertices when shrinking or moving a trail.
        let active = &geo.vertices[..path.len() * 2];
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for v in active {
            let p = Vec3::from(v.position);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        geo.center = (lo + hi) * 0.5;
        geo.half_extents = (hi - geo.center).max(geo.center - lo);
        geo.radius = hi.distance(geo.center);
    }
}

#[test]
fn dynamic_strip() {
    let mut w = World3D::new(super::Camera3D::perspective(60., 0.1, 100.));
    let mut r = w.ribbon(4);
    r.update(
        &mut w,
        &[Vec3::Y, Vec3::ZERO, Vec3::X, Vec3::X, Vec3::X * 4.],
        Vec3::Z,
        [0., 2.],
    );
    let g = w.geometry(r.mesh());
    assert_eq!(g.range, 0..12);
    assert_eq!(g.vertices[2].uv, [0.25, 0.]);
    assert_eq!(g.vertices[5].position, [4., 1., 0.]);
    r.update(
        &mut w,
        &[Vec3::ZERO, Vec3::Z, Vec3::ZERO],
        Vec3::Z,
        [1., 1.],
    );
    assert!(w.geometry(r.mesh()).radius < 1.);
    r.update(&mut w, &[], Vec3::Z, [1., 1.]);
    assert!(w.geometry(r.mesh()).range.is_empty());
}

#[cfg(test)]
fn reversed(w: &mut World3D, r: &Ribbon, normal: Vec3) -> (usize, usize) {
    let g = w.geometry(r.mesh());
    let (mut front, mut back) = (0, 0);
    for t in g.indices[g.range.clone()].chunks(3) {
        let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(g.vertices[t[k] as usize].position));
        let s = (b - a).cross(c - a).dot(normal);
        if s > 1e-6 {
            front += 1;
        } else if s < -1e-6 {
            back += 1;
        }
    }
    (front, back)
}

#[test]
fn a_hairpin_keeps_every_triangle_facing_one_way() {
    let mut w = World3D::new(super::Camera3D::perspective(60., 0.1, 100.));
    let mut r = w.ribbon(64);
    // Out along x, a turn of radius 0.1 (the strip is 1 wide), back along x.
    let mut points: Vec<Vec3> = (0..20).map(|i| Vec3::new(i as f32 * 0.1, 0., 0.)).collect();
    for k in 1..12 {
        let a = std::f32::consts::PI * k as f32 / 12.;
        points.push(Vec3::new(1.9 + 0.1 * a.sin(), 0.1 - 0.1 * a.cos(), 0.));
    }
    points.extend((0..20).map(|i| Vec3::new(1.9 - i as f32 * 0.1, 0.2, 0.)));
    r.update(&mut w, &points, Vec3::Z, [1., 1.]);
    let (front, back) = reversed(&mut w, &r, Vec3::Z);
    assert!(front > 40, "{front} front");
    assert_eq!(back, 0, "{back} of {} triangles face the other way", front + back);
}
