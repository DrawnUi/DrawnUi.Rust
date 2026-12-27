//! 3D made in code: smooth shapes (turned profiles, spheres, rings, boxes, any 2D path pushed into
//! depth) put together as named, colored parts. A part is a node and a material of its own name, so
//! `set_node_*` and `set_material_color` drive it like a part of a model file. Every shape has
//! texture coordinates, so `set_material_image` can wrap an image around it.

use std::f32::consts::TAU;

use glam::{Quat, Vec2, Vec3};
use drawnui::skia::{Color, Path, PathFillType, PathVerb};

use super::scene::{Material, Node, Primitive, Scene};

/// A mesh made in code (see the constructors).
#[derive(Clone, Default)]
pub struct Mesh3D {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    /// Analytic tangent along increasing U for turned surfaces.
    tangents: Vec<[f32; 4]>,
    /// Texture coordinates per vertex, (0, 0) = the image's top left.
    uvs: Vec<[f32; 2]>,
    /// Outline directions per vertex; empty = the normals averaged per position.
    outline: Vec<[f32; 3]>,
}

/// The side of the square of cells `Mesh3D::particles` gives its particles.
pub(super) fn particle_grid(count: u32) -> u32 {
    ((count.max(1) as f64).sqrt().ceil() as u32).max(1)
}

impl Mesh3D {
    #[cfg(any(windows, target_os = "android", target_os = "emscripten", target_os = "macos", target_os = "ios", target_os = "linux"))]
    pub(super) fn into_world(self) -> crate::world::Geometry {
        crate::world::Geometry::from_parts(self.positions,self.normals,self.uvs,self.indices)
    }
    /// Indexed triangles with one normal and UV per position. CCW front faces.
    /// Attributes stay unmodified so callers can reproduce external vertex buffers.
    pub fn from_indexed(positions: Vec<[f32; 3]>, normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>, indices: Vec<u32>) -> Result<Self, &'static str> {
        let count = positions.len();
        if count == 0 || normals.len() != count || uvs.len() != count {
            return Err("expected one normal and UV per position");
        }
        if indices.is_empty() || indices.len() % 3 != 0 || indices.len() > i32::MAX as usize {
            return Err("expected nonempty triangle list within GL draw limit");
        }
        if indices.iter().any(|&i| i as usize >= count) {
            return Err("vertex index out of bounds");
        }
        if !positions.iter().chain(&normals).flatten().chain(uvs.iter().flatten()).all(|v| v.is_finite()) {
            return Err("non-finite vertex attribute");
        }
        Ok(Self { positions, normals, uvs, indices, tangents: Vec::new(), outline: Vec::new() })
    }

    /// A quad from its bottom left corner counter-clockwise, seen from outside; `uvs` in that order.
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, normal: Vec3, uvs: [[f32; 2]; 4]) {
        let base = self.positions.len() as u32;
        for p in [a, b, c, d] {
            self.positions.push(p.to_array());
            self.normals.push(normal.to_array());
        }
        self.uvs.extend(uvs);
        self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// `count` particles for `Particles3D`: one quad each, its four corners all at 0 and facing
    /// up (all lit alike); the movement slot spreads them toward the camera (`particles`). The
    /// texture coordinates hold both the particle and the corner: particle i owns the cell
    /// (i % grid, i / grid) of a `grid` x `grid` square (`particle_grid`), its corners inside it.
    pub(super) fn particles(count: u32) -> Mesh3D {
        let mut mesh = Mesh3D::default();
        let grid = particle_grid(count);
        // Inside the cell, clear of its edges: the cell is found again with floor() on the GPU.
        let (lo, hi) = (0.05, 0.95);
        for i in 0..count {
            let (cx, cy) = ((i % grid) as f32, (i / grid) as f32);
            let at = |u: f32, v: f32| [(cx + u) / grid as f32, (cy + v) / grid as f32];
            // bottom left, bottom right, top right, top left (v down)
            mesh.quad(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::Y, [at(lo, hi), at(hi, hi), at(hi, lo), at(lo, lo)]);
        }
        mesh
    }

    /// Turn a continuous curved profile, smoothing shading between adjacent bands.
    /// For domes, end at radius zero to make normals meet on axis. Use lathe for hard edges.
    pub fn lathe_smooth(profile: &[(f32, f32)], segments: usize) -> Mesh3D {
        let mut mesh = Self::lathe(profile, segments);
        let stride = 2 * (segments.max(3) + 1);
        let mut remaining = mesh.normals.as_mut_slice();
        for (i, &(radius, _)) in profile.iter().enumerate() {
            if remaining.is_empty() { break }
            let (band, next) = remaining.split_at_mut(stride);
            for j in (0..stride).step_by(2) {
                if i == 0 && radius == 0.0 {
                    band[j] = [0., band[j][1].signum(), 0.];
                }
                if profile[i+1].0 == 0.0 {
                    band[j+1] = [0., band[j+1][1].signum(), 0.];
                }
                if !next.is_empty() {
                    let n = Vec3::from(band[j+1]) + Vec3::from(next[j]);
                    if let Some(unit) = n.try_normalize() {
                        band[j+1] = unit.to_array();
                        next[j] = unit.to_array();
                    }
                }
            }
            remaining = next;
        }
        mesh
    }

    /// A profile turned around the vertical axis: `(radius, height)` points from bottom to top (a
    /// cup, a vase, a coin's rim). Each step of the profile is its own band, so corners stay sharp.
    /// An image wraps once around and runs from the top of the profile to its bottom, by length
    /// along it.
    pub fn lathe(profile: &[(f32, f32)], segments: usize) -> Mesh3D {
        let segments = segments.max(3);
        let mut mesh = Mesh3D::default();
        let lengths: Vec<f32> = profile.windows(2).map(|p| Vec2::new(p[1].0 - p[0].0, p[1].1 - p[0].1).length()).collect();
        let total = lengths.iter().sum::<f32>().max(1e-6);
        let mut along = 0.0;
        for (pair, length) in profile.windows(2).zip(&lengths) {
            let ((r0, y0), (r1, y1)) = (pair[0], pair[1]);
            // The band's outward normal in the profile plane.
            let (dr, dy) = (r1 - r0, y1 - y0);
            let (nr, ny) = Vec2::new(dy, -dr).normalize_or_zero().into();
            let base = mesh.positions.len() as u32;
            let (v0, v1) = (1.0 - along / total, 1.0 - (along + length) / total);
            along += length;
            for s in 0..=segments {
                let u = s as f32 / segments as f32;
                let (sin, cos) = (u * TAU).sin_cos();
                for ((r, y), v) in [((r0, y0), v0), ((r1, y1), v1)] {
                    mesh.positions.push([r * cos, y, r * sin]);
                    mesh.normals.push([nr * cos, ny, nr * sin]);
                    mesh.uvs.push([1.0 - u, v]);
                    // U decreases with azimuth and V decreases along profile.
                    // Interpolate around rim instead of deriving one direction per triangle.
                    mesh.tangents.push([sin, 0., -cos, -1.]);
                }
            }
            for s in 0..segments as u32 {
                let (a, b, c, d) = (base + s * 2, base + s * 2 + 1, base + s * 2 + 3, base + s * 2 + 2);
                mesh.indices.extend([a, b, c, a, c, d]);
            }
        }
        mesh
    }

    /// A disc or a short cylinder (a coin, a button, a medal), `height` thick, centered.
    pub fn cylinder(radius: f32, height: f32) -> Mesh3D {
        let h = height / 2.0;
        Mesh3D::lathe(&[(0.0, -h), (radius, -h), (radius, h), (0.0, h)], 64)
    }

    /// A sphere (a ball, a dot of a loader, a gem's round cousin).
    pub fn sphere(radius: f32) -> Mesh3D {
        let steps = 24;
        let profile: Vec<(f32, f32)> = (0..=steps).map(|i| std::f32::consts::PI * (i as f32 / steps as f32 - 0.5)).map(|a| (radius * a.cos(), radius * a.sin())).collect();
        // Shaded round, not band by band: every normal points away from the center.
        Mesh3D::lathe(&profile, 48).smooth(|p| p)
    }

    /// A ring (a torus): `radius` to the middle of the tube, `tube` the tube's radius.
    pub fn torus(radius: f32, tube: f32) -> Mesh3D {
        let steps = 24;
        let profile: Vec<(f32, f32)> = (0..=steps).map(|i| i as f32 / steps as f32 * TAU).map(|a| (radius + tube * a.cos(), tube * a.sin())).collect();
        // Every normal points away from the middle of the tube.
        Mesh3D::lathe(&profile, 64).smooth(|p| p - Vec3::new(p.x, 0.0, p.z).normalize_or_zero() * radius)
    }

    /// Normals from the surface's own shape: `away(position)` points outward from it.
    fn smooth(mut self, away: impl Fn(Vec3) -> Vec3) -> Mesh3D {
        for (n, p) in self.normals.iter_mut().zip(&self.positions) {
            *n = away(Vec3::from(*p)).normalize_or_zero().to_array();
        }
        self
    }

    /// A box, centered. An image covers each face whole, upright on the sides.
    pub fn cuboid(width: f32, height: f32, depth: f32) -> Mesh3D {
        let (x, y, z) = (width / 2.0, height / 2.0, depth / 2.0);
        let v = |a: f32, b: f32, c: f32| Vec3::new(a * x, b * y, c * z);
        let mut mesh = Mesh3D::default();
        mesh.quad(v(-1., -1., 1.), v(1., -1., 1.), v(1., 1., 1.), v(-1., 1., 1.), Vec3::Z, WHOLE);
        mesh.quad(v(1., -1., -1.), v(-1., -1., -1.), v(-1., 1., -1.), v(1., 1., -1.), -Vec3::Z, WHOLE);
        mesh.quad(v(1., -1., 1.), v(1., -1., -1.), v(1., 1., -1.), v(1., 1., 1.), Vec3::X, WHOLE);
        mesh.quad(v(-1., -1., -1.), v(-1., -1., 1.), v(-1., 1., 1.), v(-1., 1., -1.), -Vec3::X, WHOLE);
        mesh.quad(v(-1., 1., 1.), v(1., 1., 1.), v(1., 1., -1.), v(-1., 1., -1.), Vec3::Y, WHOLE);
        mesh.quad(v(-1., -1., -1.), v(1., -1., -1.), v(1., -1., 1.), v(-1., -1., 1.), -Vec3::Y, WHOLE);
        mesh
    }

    /// A box with rounded edges and corners (a die, a soap bar, a phone, a cushion), centered;
    /// `radius` in the box's units, at most half its smallest side. An image covers each face whole,
    /// upright on the sides, as on `cuboid`; with `atlas` each face takes its own cell of one image
    /// split 3 x 2, in the order +X, -X, +Y on the top row and -Y, +Z, -Z on the bottom row (a die's
    /// six faces in one image).
    pub fn rounded_cuboid(width: f32, height: f32, depth: f32, radius: f32, atlas: bool) -> Mesh3D {
        const STEPS: usize = 6; // per 45 degrees of an edge's curve
        let e = Vec3::new(width / 2.0, height / 2.0, depth / 2.0);
        let r = radius.clamp(0.0, e.x.min(e.y).min(e.z));
        let inner = e - Vec3::splat(r);
        let mut mesh = Mesh3D::default();
        // A face's coordinates along one axis: the curve at each edge in even angles, flat between.
        let along = |half: f32| {
            let mut c = vec![0.0f32; 2 * STEPS + 2];
            for k in 0..=STEPS {
                let off = (half - r) + r * ((STEPS - k) as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_4).tan();
                c[k] = -off;
                c[2 * STEPS + 1 - k] = off;
            }
            c
        };
        // Face normal, right and up as seen from outside (as `cuboid` lays its images).
        let faces = [(Vec3::X, -Vec3::Z, Vec3::Y), (-Vec3::X, Vec3::Z, Vec3::Y), (Vec3::Y, Vec3::X, -Vec3::Z), (-Vec3::Y, Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X, Vec3::Y), (-Vec3::Z, -Vec3::X, Vec3::Y)];
        for (f, (n, u, v)) in faces.into_iter().enumerate() {
            let (en, eu, ev) = (n.dot(e).abs(), u.dot(e).abs(), v.dot(e).abs());
            let (cu, cv) = (along(eu), along(ev));
            let at = mesh.positions.len() as u32;
            for &t in &cv {
                for &s in &cu {
                    let p = n * en + u * s + v * t;
                    let core = p.clamp(-inner, inner);
                    let dir = (p - core).try_normalize().unwrap_or(n);
                    mesh.positions.push((core + dir * r).to_array());
                    mesh.normals.push(dir.to_array());
                    let uv = [(s / eu + 1.0) / 2.0, 1.0 - (t / ev + 1.0) / 2.0];
                    mesh.uvs.push(if atlas { [((f % 3) as f32 + uv[0]) / 3.0, ((f / 3) as f32 + uv[1]) / 2.0] } else { uv });
                }
            }
            let row = cu.len() as u32;
            for j in 0..cv.len() as u32 - 1 {
                for i in 0..row - 1 {
                    let a = at + j * row + i;
                    mesh.indices.extend([a, a + 1, a + 1 + row, a, a + 1 + row, a + row]);
                }
            }
        }
        mesh
    }

    /// A 2D path pushed into depth (a star, a heart, a check mark, a logo, a digit, text), `depth`
    /// thick, facing the viewer, centered on the path's bounds; path units, y down as in Skia. The
    /// path's fill type decides what is solid, as Skia fills it (nonzero or even-odd): a contour
    /// around a hole (the inside of an O, a D, a ring) cuts it through the front and the back and
    /// gives it its own inner walls. An image lies on the front over the path's bounds (mirrored on
    /// the back) and runs once around each contour's walls.
    pub fn extrude(path: &Path, depth: f32) -> Mesh3D {
        let bounds = path.bounds();
        let center = Vec2::new(bounds.center_x(), bounds.center_y());
        let even_odd = matches!(path.fill_type(), PathFillType::EvenOdd | PathFillType::InverseEvenOdd);
        let mut all: Vec<Vec<Vec2>> = contours(path);
        for contour in &mut all {
            for p in contour.iter_mut() {
                *p = Vec2::new(p.x - center.x, center.y - p.y);
            }
        }
        all.retain(|c| c.len() >= 3 && signed_area(c).abs() > 1e-9);
        // Which side of each contour is filled: winding of the others at its first point, plus its
        // own turn just inside it. Solid inside only = an outline, outside only = a hole's edge;
        // the same on both sides = no edge at all (a contour inside another, turning the same way).
        let filled = |w: i32| if even_odd { w % 2 != 0 } else { w != 0 };
        let mut outlines: Vec<Vec<Vec2>> = Vec::new();
        let mut holes: Vec<Vec<Vec2>> = Vec::new();
        for (i, c) in all.iter().enumerate() {
            let around: i32 = all.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| winding(c[0], o)).sum();
            let turn = if signed_area(c) > 0.0 { 1 } else { -1 };
            let mut c = c.clone();
            match (filled(around + turn), filled(around)) {
                (true, false) => {
                    // Counter-clockwise: each wall's outward side is to its right.
                    if signed_area(&c) < 0.0 {
                        c.reverse();
                    }
                    outlines.push(c);
                }
                (false, true) => {
                    // Clockwise: the hole's walls face into the hole.
                    if signed_area(&c) > 0.0 {
                        c.reverse();
                    }
                    holes.push(c);
                }
                _ => {}
            }
        }
        // Each hole belongs to the smallest outline around it.
        let mut owned: Vec<Vec<usize>> = vec![Vec::new(); outlines.len()];
        for (h, hole) in holes.iter().enumerate() {
            let owner = (0..outlines.len()).filter(|&o| winding(hole[0], &outlines[o]) != 0).min_by(|&a, &b| signed_area(&outlines[a]).total_cmp(&signed_area(&outlines[b])));
            if let Some(o) = owner {
                owned[o].push(h);
            }
        }
        let mut mesh = Mesh3D::default();
        let (front, back) = (depth / 2.0, -depth / 2.0);
        let size = Vec2::new(bounds.width(), bounds.height()).max(Vec2::splat(1e-6));
        // The outline follows the 2D shape: at each corner, between its two edges' normals.
        let corners = |c: &[Vec2]| -> Vec<[f32; 3]> {
            let n = c.len();
            let edge_normal = |i: usize| {
                let e = c[(i + 1) % n] - c[i];
                Vec2::new(e.y, -e.x).normalize_or_zero()
            };
            (0..n).map(|i| (edge_normal((i + n - 1) % n) + edge_normal(i)).normalize_or_zero()).map(|v| [v.x, v.y, 0.0]).collect()
        };
        for (o, outline) in outlines.iter().enumerate() {
            let rings: Vec<&Vec<Vec2>> = std::iter::once(outline).chain(owned[o].iter().map(|&h| &holes[h])).collect();
            let points: Vec<Vec2> = rings.iter().flat_map(|r| r.iter().copied()).collect();
            let order = bridged(&rings);
            let polygon: Vec<Vec2> = order.iter().map(|&k| points[k]).collect();
            let triangles = ear_clip(&polygon);
            let outline_of: Vec<[f32; 3]> = rings.iter().flat_map(|r| corners(r)).collect();
            for (z, normal, flip) in [(front, Vec3::Z, false), (back, -Vec3::Z, true)] {
                let base = mesh.positions.len() as u32;
                for (k, p) in points.iter().enumerate() {
                    mesh.positions.push([p.x, p.y, z]);
                    mesh.normals.push(normal.to_array());
                    mesh.outline.push(outline_of[k]);
                    mesh.uvs.push([p.x / size.x + 0.5, 0.5 - p.y / size.y]);
                }
                for [a, b, c] in &triangles {
                    let [a, b, c] = [a, b, c].map(|&i| order[i as usize] as u32);
                    let (b, c) = if flip { (c, b) } else { (b, c) };
                    mesh.indices.extend([base + a, base + b, base + c]);
                }
            }
            for ring in rings {
                let n = ring.len();
                let corner = corners(ring);
                let perimeter = (0..n).map(|i| ring[i].distance(ring[(i + 1) % n])).sum::<f32>().max(1e-6);
                let mut along = 0.0;
                for i in 0..n {
                    let (a, b) = (ring[i], ring[(i + 1) % n]);
                    let edge = b - a;
                    if edge.length_squared() < 1e-12 {
                        continue;
                    }
                    let normal = Vec3::new(edge.y, -edge.x, 0.0).normalize();
                    let (u0, u1) = (along / perimeter, (along + edge.length()) / perimeter);
                    along += edge.length();
                    mesh.quad(Vec3::new(a.x, a.y, back), Vec3::new(b.x, b.y, back), Vec3::new(b.x, b.y, front), Vec3::new(a.x, a.y, front), normal, [[u0, 1.0], [u1, 1.0], [u1, 0.0], [u0, 0.0]]);
                    let (ca, cb) = (corner[i], corner[(i + 1) % n]);
                    mesh.outline.extend([ca, cb, cb, ca]);
                }
            }
        }
        mesh
    }
}

/// How many times `polygon` turns around `p` (counter-clockwise positive); 0 = outside.
fn winding(p: Vec2, polygon: &[Vec2]) -> i32 {
    let n = polygon.len();
    let mut w = 0;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        let side = (b - a).perp_dot(p - a);
        if a.y <= p.y {
            if b.y > p.y && side > 0.0 {
                w += 1;
            }
        } else if b.y <= p.y && side < 0.0 {
            w -= 1;
        }
    }
    w
}

/// One polygon walking `rings` (an outline, counter-clockwise, then its holes, clockwise) as
/// indices into their points laid end to end: each hole joined to the outline by a slit from its
/// rightmost point to the nearest point it sees, walked there and back, so ear clipping fills
/// around it.
fn bridged(rings: &[&Vec<Vec2>]) -> Vec<usize> {
    let mut starts = vec![0];
    for r in rings {
        starts.push(starts.last().unwrap() + r.len());
    }
    let point = |k: usize| {
        let r = starts.iter().rposition(|&s| s <= k).unwrap();
        rings[r][k - starts[r]]
    };
    let mut order: Vec<usize> = (0..rings[0].len()).collect();
    // Holes from the right: a later hole's slit never crosses an earlier one's walk.
    let mut holes: Vec<usize> = (1..rings.len()).collect();
    holes.sort_by(|&a, &b| rings[b].iter().map(|p| p.x).fold(f32::MIN, f32::max).total_cmp(&rings[a].iter().map(|p| p.x).fold(f32::MIN, f32::max)));
    let crosses = |p: Vec2, q: Vec2, a: Vec2, b: Vec2| {
        let d = |o: Vec2, x: Vec2, y: Vec2| (x - o).perp_dot(y - o);
        let shared = [a, b].iter().any(|e| e.distance_squared(p) < 1e-12 || e.distance_squared(q) < 1e-12);
        !shared && d(p, q, a) * d(p, q, b) < 0.0 && d(a, b, p) * d(a, b, q) < 0.0
    };
    for (done, &h) in holes.iter().enumerate() {
        let hole = rings[h];
        let m = (0..hole.len()).max_by(|&a, &b| hole[a].x.total_cmp(&hole[b].x)).unwrap();
        let from = hole[m];
        let edges_clear = |to: Vec2| {
            let walls = |ring: &[Vec2]| (0..ring.len()).all(|i| !crosses(from, to, ring[i], ring[(i + 1) % ring.len()]));
            let walked = (0..order.len()).all(|i| !crosses(from, to, point(order[i]), point(order[(i + 1) % order.len()])));
            walked && holes[done..].iter().all(|&o| walls(rings[o]))
        };
        let mid_inside = |to: Vec2| {
            let mid = (from + to) / 2.0;
            winding(mid, rings[0]) != 0 && rings[1..].iter().all(|r| winding(mid, r) == 0)
        };
        let mut candidates: Vec<usize> = (0..order.len()).collect();
        candidates.sort_by(|&a, &b| point(order[a]).distance_squared(from).total_cmp(&point(order[b]).distance_squared(from)));
        let at = candidates.iter().copied().find(|&i| {
            let to = point(order[i]);
            edges_clear(to) && mid_inside(to)
        });
        // ponytail: no point seen (a degenerate path): the nearest one, which may leave a sliver.
        let at = at.unwrap_or(candidates[0]);
        let walk: Vec<usize> = (0..=hole.len()).map(|i| starts[h] + (m + i) % hole.len()).collect();
        let back = order[at];
        order.splice(at + 1..at + 1, walk.into_iter().chain(std::iter::once(back)));
    }
    order
}

/// A quad's texture coordinates when the image covers it whole, upright.
const WHOLE: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// The path's contours as polygons: lines as they are, curves in short straight steps.
fn contours(path: &Path) -> Vec<Vec<Vec2>> {
    let (mut out, mut current): (Vec<Vec<Vec2>>, Vec<Vec2>) = (Vec::new(), Vec::new());
    let v = |p: drawnui::skia::Point| Vec2::new(p.x, p.y);
    // Each record's last points are its own (the start of a segment is the contour's last point).
    for rec in path.iter() {
        let points = rec.points();
        let last = |k: usize| v(points[points.len() - k]);
        match rec.verb() {
            PathVerb::Move => {
                if current.len() > 2 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
                current.push(last(1));
            }
            PathVerb::Line => current.push(last(1)),
            PathVerb::Quad | PathVerb::Conic => {
                let (a, b, c) = (current.last().copied().unwrap_or(last(2)), last(2), last(1));
                current.extend((1..=12).map(|i| i as f32 / 12.0).map(|t| a * (1.0 - t) * (1.0 - t) + b * 2.0 * t * (1.0 - t) + c * t * t));
            }
            PathVerb::Cubic => {
                let (a, b, c, d) = (current.last().copied().unwrap_or(last(3)), last(3), last(2), last(1));
                current.extend((1..=16).map(|i| i as f32 / 16.0).map(|t| {
                    let u = 1.0 - t;
                    a * u * u * u + b * 3.0 * u * u * t + c * 3.0 * u * t * t + d * t * t * t
                }));
            }
            PathVerb::Close => {
                if current.len() > 2 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
    }
    if current.len() > 2 {
        out.push(current);
    }
    // A closing point equal to the first one is dropped.
    for c in &mut out {
        if c.len() > 3 && c[0].distance_squared(c[c.len() - 1]) < 1e-8 {
            c.pop();
        }
    }
    out
}

fn signed_area(polygon: &[Vec2]) -> f32 {
    polygon.iter().zip(polygon.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f32>() / 2.0
}

/// Triangles of a simple counter-clockwise polygon, by clipping ears.
fn ear_clip(polygon: &[Vec2]) -> Vec<[u32; 3]> {
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    // Inside, or on the cut `c` to `a` (cutting there would pinch the outline): blocks an ear. A point
    // on the outline's own edges `a b`, `b c` does not, nor one on top of a corner (a hole's slit).
    let inside = |p: Vec2, a: Vec2, b: Vec2, c: Vec2| {
        ![a, b, c].iter().any(|q| q.distance_squared(p) < 1e-12) && cross(a, b, p) > 1e-9 && cross(b, c, p) > 1e-9 && cross(c, a, p) >= -1e-9
    };
    let mut left: Vec<usize> = (0..polygon.len()).collect();
    let mut out = Vec::new();
    let mut guard = 0;
    while left.len() > 3 && guard < polygon.len() * polygon.len() {
        guard += 1;
        let n = left.len();
        // A point on top of its neighbour or on the straight line through both encloses nothing
        // and is never an ear: it leaves without a triangle.
        let flat = (0..n).find(|&i| {
            let (a, b, c) = (polygon[left[(i + n - 1) % n]], polygon[left[i]], polygon[left[(i + 1) % n]]);
            cross(a, b, c).abs() <= 1e-9 && (b - a).dot(c - b) >= 0.0
        });
        if let Some(i) = flat {
            left.remove(i);
            continue;
        }
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (polygon[left[(i + n - 1) % n]], polygon[left[i]], polygon[left[(i + 1) % n]]);
            cross(a, b, c) > 1e-9 && left.iter().all(|&j| [left[(i + n - 1) % n], left[i], left[(i + 1) % n]].contains(&j) || !inside(polygon[j], a, b, c))
        });
        // None found (a pinched outline): the most convex corner goes anyway, so no hole is left.
        let Some(i) = ear.or_else(|| {
            (0..n).max_by(|&i, &j| {
                let c = |i: usize| cross(polygon[left[(i + n - 1) % n]], polygon[left[i]], polygon[left[(i + 1) % n]]);
                c(i).total_cmp(&c(j))
            })
        }) else {
            break;
        };
        out.push([left[(i + n - 1) % n] as u32, left[i] as u32, left[(i + 1) % n] as u32]);
        left.remove(i);
    }
    if left.len() == 3 {
        out.push([left[0] as u32, left[1] as u32, left[2] as u32]);
    }
    out
}

struct Part {
    name: String,
    mesh: Mesh3D,
    color: Color,
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
    parent: Option<String>,
    /// Light it gives off, linear (glTF `emissiveFactor` times `emissive_strength`).
    emissive: [f32; 3],
    /// glTF metallic and roughness.
    metallic: f32,
    roughness: f32,
}

/// A 3D model made in code: named, colored parts, each a mesh with its own place (`at`, `turned`,
/// `scaled`) and optionally hung under another part (`inside`), for `SkiaModel3D::from_model` and
/// `SkiaScene3D`'s `model_from`. The calls after `part` change the part just added.
#[derive(Default)]
pub struct Model3D {
    parts: Vec<Part>,
}

impl Model3D {
    pub fn new() -> Model3D {
        Model3D::default()
    }

    /// Adds a part: a mesh in one color. Its name is its node's and its material's.
    pub fn part(mut self, name: impl Into<String>, mesh: Mesh3D, color: Color) -> Model3D {
        self.parts.push(Part { name: name.into(), mesh, color, translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE, parent: None, emissive: [0.0; 3], metallic: 0.0, roughness: 1.0 });
        self
    }

    fn last(&mut self) -> Option<&mut Part> {
        self.parts.last_mut()
    }

    /// Places the last part (in its parent's units).
    pub fn at(mut self, x: f32, y: f32, z: f32) -> Model3D {
        if let Some(p) = self.last() {
            p.translation = Vec3::new(x, y, z);
        }
        self
    }

    /// Turns the last part: degrees around x, y, z (in that order).
    pub fn turned(mut self, x: f32, y: f32, z: f32) -> Model3D {
        if let Some(p) = self.last() {
            p.rotation = Quat::from_euler(glam::EulerRot::XYZ, x.to_radians(), y.to_radians(), z.to_radians());
        }
        self
    }

    /// Scales the last part.
    pub fn scaled(mut self, x: f32, y: f32, z: f32) -> Model3D {
        if let Some(p) = self.last() {
            p.scale = Vec3::new(x, y, z);
        }
        self
    }

    /// Makes the last part give off light in `color`, `strength` times as bright (glTF
    /// `emissiveFactor` and `KHR_materials_emissive_strength`): a lamp, a screen, embers. Over 1 it
    /// is brighter than white, which `bloom` turns into a glow.
    pub fn emissive(mut self, color: Color, strength: f32) -> Model3D {
        if let Some(p) = self.last() {
            let linear = |v: u8| (v as f32 / 255.0).powf(2.2) * strength.max(0.0);
            p.emissive = [linear(color.r()), linear(color.g()), linear(color.b())];
        }
        self
    }

    /// The last part's surface, as glTF says it: `metallic` 0 (paint, plastic, stone) to 1 (bare
    /// metal, in its own color), `roughness` 0 (polished, mirrors what is around it) to 1 (matte,
    /// the default).
    pub fn surface(mut self, metallic: f32, roughness: f32) -> Model3D {
        if let Some(p) = self.last() {
            (p.metallic, p.roughness) = (metallic.clamp(0.0, 1.0), roughness.clamp(0.0, 1.0));
        }
        self
    }

    /// Hangs the last part under another one by name: it moves, turns and hides with it.
    pub fn inside(mut self, parent: impl Into<String>) -> Model3D {
        if let Some(p) = self.last() {
            p.parent = Some(parent.into());
        }
        self
    }

    /// Combine selected fixed, opaque leaves with matching surface settings and vertex
    /// layout under the same parent. First part keeps its name and pivot. Picking and
    /// material changes then address that whole group. Call after constructing all parts.
    /// Absorbed names disappear. Exclude parts accessed independently by name, including
    /// animated or recolored parts. Nonuniform and reflected scales stay separate.
    pub fn batch_static(mut self, select: impl Fn(&str) -> bool) -> Self {
        use std::collections::{HashMap, HashSet};
        let parents: HashSet<_> = self.parts.iter().filter_map(|p| p.parent.clone()).collect();
        let mut groups = HashMap::new();
        let mut output: Vec<Part> = Vec::with_capacity(self.parts.len());
        for p in self.parts {
            let n = p.mesh.positions.len();
            if p.mesh.normals.len() != n || p.mesh.uvs.len() != n
                || (!p.mesh.tangents.is_empty() && p.mesh.tangents.len() != n)
                || (!p.mesh.outline.is_empty() && p.mesh.outline.len() != n)
                || !select(&p.name) || parents.contains(&p.name) || p.color.a() != 255
                || p.mesh.positions.is_empty() || !p.scale.is_finite() || p.scale.x <= 0.
                || p.scale != Vec3::splat(p.scale.x) {
                output.push(p);
                continue;
            }
            let key = (p.parent.clone(), [p.color.r(),p.color.g(),p.color.b()], p.metallic.to_bits(), p.roughness.to_bits(),
                p.emissive.map(f32::to_bits), p.mesh.tangents.is_empty(), p.mesh.outline.is_empty());
            let index = *groups.entry(key).or_insert(output.len());
            if index == output.len() {
                output.push(p);
                continue;
            }
            let first = &mut output[index];
            let inv = first.rotation.conjugate();
            let rotation = inv * p.rotation;
            let shift = inv * (p.translation - first.translation) / first.scale.x;
            let scale = p.scale.x / first.scale.x;
            let mesh = &mut first.mesh;
            let base = mesh.positions.len() as u32;
            mesh.positions.extend(p.mesh.positions.into_iter().map(|v|
                (shift + rotation * Vec3::from_array(v) * scale).to_array()));
            let turn = |v| (rotation * Vec3::from_array(v)).to_array();
            mesh.normals.extend(p.mesh.normals.into_iter().map(turn));
            mesh.outline.extend(p.mesh.outline.into_iter().map(turn));
            mesh.tangents.extend(p.mesh.tangents.into_iter().map(|[x,y,z,w]| {
                let [x,y,z] = turn([x,y,z]);
                [x,y,z,w]
            }));
            mesh.uvs.extend(p.mesh.uvs);
            mesh.indices.extend(p.mesh.indices.into_iter().map(|i| i + base));
        }
        self.parts = output;
        self
    }

    pub(super) fn to_scene(&self) -> Scene {
        let linear = |v: u8| (v as f32 / 255.0).powf(2.2);
        let nodes = self
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| Node {
                name: p.name.clone(),
                parent: p.parent.as_ref().and_then(|name| self.parts.iter().position(|q| &q.name == name)).filter(|j| *j != i),
                translation: p.translation,
                rotation: p.rotation,
                scale: p.scale,
                mesh: Some(i),
                skin: None,
            })
            .collect();
        let meshes = self
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let n = p.mesh.positions.len();
                vec![Primitive {
                    positions: p.mesh.positions.clone(),
                    normals: p.mesh.normals.clone(),
                    // Only a mesh that gave one for every vertex keeps its own outline directions.
                    outline_normals: if p.mesh.outline.len() == n { p.mesh.outline.clone() } else { Vec::new() },
                    map_uvs: Default::default(),
                    uv2: Vec::new(),
                    uvs: if p.mesh.uvs.len() == n { p.mesh.uvs.clone() } else { vec![[0.0, 0.0]; n] },
                    tangents: p.mesh.tangents.clone(),
                    joints: Vec::new(),
                    weights: Vec::new(),
                    colors: Vec::new(),
                    indices: p.mesh.indices.clone(),
                    material: Some(i),
                }]
            })
            .collect();
        let materials = self
            .parts
            .iter()
            .map(|p| Material {
                name: p.name.clone(),
                color: [linear(p.color.r()), linear(p.color.g()), linear(p.color.b()), p.color.a() as f32 / 255.0],
                roughness: p.roughness,
                texture: None,
                double_sided: false,
                blend: p.color.a() < 255,
                mask: None,
                texture_alpha: 255,
                maps: super::scene::Maps { emissive: p.emissive, metallic: p.metallic, ..Default::default() },
            })
            .collect();
        Scene::assemble(nodes, meshes, materials)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_batch_keeps_incomplete_vertex_channels_separate() {
        let shape = Mesh3D::cuboid(1., 1., 1.);
        let mut missing_uv = shape.clone();
        missing_uv.uvs.clear();
        let mut missing_normal = shape.clone();
        missing_normal.normals.clear();
        let m = Model3D::new()
            .part("textured", shape.clone(), Color::WHITE)
            .part("no-uv", missing_uv, Color::WHITE)
            .part("no-normal", missing_normal, Color::WHITE)
            .batch_static(|_| true);
        assert_eq!(m.parts.len(), 3);
        assert_eq!(m.parts[0].mesh.uvs, shape.uvs);
    }

    #[test]
    fn static_batch_preserves_world_vertices_indices_and_named_controls() {
        let shape = || Mesh3D::cylinder(0.2, 0.1);
        let model = Model3D::new()
            .part("pin", shape(), Color::WHITE).at(1.,2.,3.).turned(0.,0.,45.).scaled(2.,2.,2.)
            .part("other", shape(), Color::WHITE).at(5.,1.,2.).turned(30.,0.,0.)
            .part("driver", shape(), Color::WHITE)
            .part("leaf", shape(), Color::WHITE).inside("driver")
            .part("glass", shape(), Color::from_argb(90,255,255,255))
            .part("finish", shape(), Color::WHITE).surface(0.5,0.7)
            .part("animated", shape(), Color::WHITE)
            .part("scaled", shape(), Color::WHITE).scaled(2.,1.,1.);
        let n = model.parts[0].mesh.positions.len();
        let point = |p: &Part, i| p.translation + p.rotation * (p.scale * Vec3::from_array(p.mesh.positions[i]));
        let expected = point(&model.parts[1], 3);
        let m = model.batch_static(|s| s != "animated");
        assert_eq!(m.parts.len(), 7);
        let p = &m.parts[0];
        assert_eq!(p.name, "pin");
        assert!((point(p,n+3)-expected).length() < 1e-5);
        assert_eq!(p.mesh.tangents.len(), n*2);
        assert_eq!(p.mesh.uvs.len(), n*2);
        assert!(p.mesh.indices.iter().all(|&i| (i as usize) < n*2));
        assert_eq!(m.parts[1].name,"driver");
        assert_eq!(m.parts[2].parent.as_deref(), Some("driver"));
    }

    fn star() -> Path {
        let mut b = drawnui::skia::PathBuilder::new();
        for i in 0..10 {
            let (r, a) = (if i % 2 == 0 { 50.0 } else { 20.0 }, i as f32 * TAU / 10.0 - TAU / 4.0);
            let p = (50.0 + r * a.cos(), 50.0 + r * a.sin());
            if i == 0 { b.move_to(p) } else { b.line_to(p) };
        }
        b.close();
        b.detach()
    }

    /// Every triangle faces the way its vertices' normals say (outward, seen from outside).
    /// Every vertex's normal points away from the shape's middle (a convex shape, or a ring's tube).
    fn normals_point_out(mesh: &Mesh3D, middle: impl Fn(Vec3) -> Vec3) -> bool {
        mesh.positions.iter().zip(&mesh.normals).all(|(p, n)| (Vec3::from(*p) - middle(Vec3::from(*p))).dot(Vec3::from(*n)) > 0.0)
    }

    fn faces_outward(mesh: &Mesh3D) -> bool {
        mesh.indices.chunks(3).all(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(mesh.positions[i as usize]));
            let face = (b - a).cross(c - a);
            face.length() < 1e-9 || face.dot(Vec3::from(mesh.normals[t[0] as usize])) > 0.0
        })
    }

    #[test]
    fn shapes_face_outward() {
        for (name, mesh) in [("sphere", Mesh3D::sphere(1.0)), ("cylinder", Mesh3D::cylinder(1.0, 0.3)), ("torus", Mesh3D::torus(1.0, 0.2)), ("box", Mesh3D::cuboid(1.0, 2.0, 0.5)), ("star", Mesh3D::extrude(&star(), 10.0))] {
            assert!(!mesh.indices.is_empty(), "{name}");
            assert!(faces_outward(&mesh), "{name}");
        }
    }

    #[test]
    fn round_shapes_point_their_normals_out() {
        assert!(normals_point_out(&Mesh3D::sphere(1.0), |_| Vec3::ZERO));
        assert!(normals_point_out(&Mesh3D::cylinder(1.0, 0.3), |_| Vec3::ZERO));
        assert!(normals_point_out(&Mesh3D::torus(1.0, 0.2), |p| Vec3::new(p.x, 0.0, p.z).normalize()));
    }

    #[test]
    fn a_shape_with_points_in_a_line_is_cut_without_holes() {
        // A heart: its top dip and its bottom tip share x = 50.
        let mut b = drawnui::skia::PathBuilder::new();
        b.move_to((50.0, 88.0));
        b.cubic_to((20.0, 65.0), (0.0, 45.0), (0.0, 28.0));
        b.cubic_to((0.0, 12.0), (12.0, 0.0), (27.0, 0.0));
        b.cubic_to((38.0, 0.0), (46.0, 7.0), (50.0, 15.0));
        b.cubic_to((54.0, 7.0), (62.0, 0.0), (73.0, 0.0));
        b.cubic_to((88.0, 0.0), (100.0, 12.0), (100.0, 28.0));
        b.cubic_to((100.0, 45.0), (80.0, 65.0), (50.0, 88.0));
        b.close();
        let outline = contours(&b.detach()).remove(0);
        let triangles = ear_clip(&outline);
        assert_eq!(triangles.len(), outline.len() - 2, "every corner but two is cut off once");
        let area: f32 = triangles.iter().map(|[a, b, c]| (outline[*b as usize] - outline[*a as usize]).perp_dot(outline[*c as usize] - outline[*a as usize]).abs() / 2.0).sum();
        assert!((area - signed_area(&outline).abs()).abs() < 1.0, "the triangles cover the shape: {area}");
        let flipped: Vec<_> = triangles.iter().filter(|[a, b, c]| (outline[*b as usize] - outline[*a as usize]).perp_dot(outline[*c as usize] - outline[*a as usize]) < 0.0).collect();
        assert!(flipped.is_empty(), "triangles turned the wrong way: {flipped:?} of {}", outline.len());
    }

    #[test]
    fn every_shape_has_texture_coordinates_inside_the_image() {
        for (name, mesh) in [("sphere", Mesh3D::sphere(1.0)), ("cylinder", Mesh3D::cylinder(1.0, 0.3)), ("torus", Mesh3D::torus(1.0, 0.2)), ("box", Mesh3D::cuboid(1.0, 2.0, 0.5)), ("star", Mesh3D::extrude(&star(), 10.0))] {
            assert_eq!(mesh.uvs.len(), mesh.positions.len(), "{name}");
            assert!(mesh.uvs.iter().flatten().all(|c| (-1e-4..=1.0 + 1e-4).contains(c)), "{name}");
            let (lo, hi) = mesh.uvs.iter().fold(([1f32; 2], [0f32; 2]), |(lo, hi), uv| ([lo[0].min(uv[0]), lo[1].min(uv[1])], [hi[0].max(uv[0]), hi[1].max(uv[1])]));
            assert!(lo[0] < 0.01 && lo[1] < 0.01 && hi[0] > 0.99 && hi[1] > 0.99, "{name} uses the whole image: {lo:?} {hi:?}");
        }
        // A sphere: the top of the image at the top.
        let sphere = Mesh3D::sphere(1.0);
        let top = sphere.positions.iter().zip(&sphere.uvs).max_by(|a, b| a.0[1].total_cmp(&b.0[1])).unwrap();
        assert!(top.1[1] < 0.01, "{:?}", top.1);
    }

    #[test]
    fn a_star_extrudes_into_caps_and_walls() {
        let mesh = Mesh3D::extrude(&star(), 10.0);
        // Two caps of 10 - 2 triangles, ten walls of two triangles.
        assert_eq!(mesh.indices.len() / 3, 2 * 8 + 10 * 2);
    }

    /// A polygon path: a circle of `steps` corners, turning counter-clockwise on screen or not.
    fn ring(b: &mut drawnui::skia::PathBuilder, r: f32, ccw: bool) {
        for i in 0..48 {
            let a = i as f32 * TAU / 48.0 * if ccw { -1.0 } else { 1.0 };
            let p = (50.0 + r * a.cos(), 50.0 + r * a.sin());
            if i == 0 { b.move_to(p) } else { b.line_to(p) };
        }
        b.close();
    }

    /// The front face covers exactly what Skia fills: points on a grid, away from the edges,
    /// are under a front triangle when the path contains them, and only then.
    fn front_matches_fill(path: &Path, depth: f32) -> Result<(), String> {
        let mesh = Mesh3D::extrude(path, depth);
        let b = path.bounds();
        let c = Vec2::new(b.center_x(), b.center_y());
        let front: Vec<[Vec2; 3]> = mesh
            .indices
            .chunks(3)
            .map(|t| [0, 1, 2].map(|k| mesh.positions[t[k] as usize]))
            .filter(|t| t.iter().all(|p| (p[2] - depth / 2.0).abs() < 1e-5))
            .map(|t| t.map(|p| Vec2::new(p[0], p[1])))
            .collect();
        let covered = |q: Vec2| front.iter().any(|[a, b, c]| {
            let d = |o: Vec2, x: Vec2| (x - o).perp_dot(q - o);
            let (s1, s2, s3) = (d(*a, *b), d(*b, *c), d(*c, *a));
            (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
        });
        let (mut bad, mut solid) = (Vec::new(), 0);
        for i in 0..120 {
            for j in 0..120 {
                let p = (b.left + b.width() * (i as f32 + 0.5) / 120.0, b.top + b.height() * (j as f32 + 0.5) / 120.0);
                // Points near an edge differ by the curves' steps: skipped.
                let e = 0.012 * b.width().max(b.height());
                let near = [(-e, 0.0), (e, 0.0), (0.0, -e), (0.0, e)].iter().any(|(dx, dy)| path.contains((p.0 + dx, p.1 + dy)) != path.contains(p));
                if near {
                    continue;
                }
                let want = path.contains(p);
                solid += want as usize;
                if covered(Vec2::new(p.0 - c.x, c.y - p.1)) != want {
                    bad.push((p, want));
                }
            }
        }
        if solid == 0 || !bad.is_empty() { Err(format!("{} of the grid points differ (first {:?}), {solid} solid", bad.len(), bad.first())) } else { Ok(()) }
    }

    #[test]
    fn an_o_is_cut_through_by_either_fill_rule() {
        // Nonzero: the inner circle turns the other way. Even-odd: either way.
        for (fill, inner_ccw) in [(PathFillType::Winding, true), (PathFillType::EvenOdd, false), (PathFillType::EvenOdd, true)] {
            let mut b = drawnui::skia::PathBuilder::new();
            ring(&mut b, 40.0, false);
            ring(&mut b, 22.0, inner_ccw);
            let path = b.detach().with_fill_type(fill);
            front_matches_fill(&path, 10.0).unwrap_or_else(|e| panic!("{fill:?}: {e}"));
            let mesh = Mesh3D::extrude(&path, 10.0);
            assert!(faces_outward(&mesh), "{fill:?}");
            // Walls inside the hole face its middle.
            let mut inner_walls = mesh.positions.iter().zip(&mesh.normals).filter(|(p, n)| n[2] == 0.0 && Vec2::new(p[0], p[1]).length() < 30.0);
            assert!(inner_walls.clone().count() >= 48 * 4, "the hole has its walls");
            assert!(inner_walls.all(|(p, n)| Vec2::new(p[0], p[1]).dot(Vec2::new(n[0], n[1])) < 0.0));
        }
        // Nonzero with both circles turning the same way: one filled disc, no inner walls.
        let mut b = drawnui::skia::PathBuilder::new();
        ring(&mut b, 40.0, false);
        ring(&mut b, 22.0, false);
        let disc = b.detach();
        front_matches_fill(&disc, 10.0).unwrap();
        assert_eq!(Mesh3D::extrude(&disc, 10.0).indices.len() / 3, 2 * 46 + 48 * 2);
    }

    #[test]
    fn the_drawnui_wordmark_keeps_its_letters_open() {
        let path = Path::from_svg(include_str!("../tests/drawnui_wordmark.svgpath").trim()).expect("the wordmark parses");
        front_matches_fill(&path, 4.0).unwrap();
        assert!(faces_outward(&Mesh3D::extrude(&path, 4.0)));
    }

    #[test]
    fn smooth_dome_shares_normals_across_bands_and_at_pole() {
        let p = [(1., 0.), (0.7, 0.7), (0., 1.)];
        let lens = Mesh3D::lathe_smooth(&p, 8);
        assert_ne!(Mesh3D::lathe(&p, 8).normals[1], lens.normals[1]);
        for j in (0..18).step_by(2) {
            assert_eq!(lens.normals[j+1], lens.normals[j+18]);
            assert_eq!(lens.normals[j+19], [0.,1.,0.]);
        }
    }

    #[test]
    fn turned_surfaces_have_continuous_uv_tangents() {
        let mesh = Mesh3D::lathe(&[(0.5, 0.), (1., 0.), (1., 1.)], 16);
        assert_eq!(mesh.positions.len(), mesh.tangents.len());
        for (n, t) in mesh.normals.iter().zip(&mesh.tangents) {
            let axis = Vec3::new(t[0], t[1], t[2]);
            assert!(axis.is_normalized() && axis.dot(Vec3::from(*n)).abs() < 1e-5);
            assert_eq!(t[3], -1.);
        }
        for band in mesh.tangents.chunks_exact(34) {
            assert!((band[0][0] - band[32][0]).abs() < 1e-5);
            assert_eq!(band[0][2], -1.);
        }
    }

    #[test]
    fn parts_become_named_nodes_and_materials() {
        let scene = Model3D::new()
            .part("disc", Mesh3D::cylinder(1.0, 0.2), Color::from_rgb(245, 184, 46))
            .turned(90.0, 0.0, 0.0)
            .part("star", Mesh3D::extrude(&star(), 10.0), Color::WHITE)
            .inside("disc")
            .to_scene();
        assert_eq!(scene.nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["disc", "star"]);
        assert_eq!(scene.nodes[1].parent, Some(0));
        assert_eq!(scene.materials[1].name, "star");
        let (lo, hi) = scene.bounds;
        assert!((hi - lo).min_element() > 0.0);
    }
}

#[cfg(test)]
mod rounded_cuboid_tests {
    use super::*;

    #[test]
    fn its_points_stay_inside_the_box_and_its_corners_are_round() {
        let mesh = Mesh3D::rounded_cuboid(2.0, 1.0, 1.0, 0.2, false);
        assert!(!mesh.indices.is_empty());
        for p in &mesh.positions {
            assert!(p[0].abs() <= 1.0001 && p[1].abs() <= 0.5001 && p[2].abs() <= 0.5001, "{p:?}");
            // No point at a sharp corner: the corner is cut by the rounding.
            assert!(!(p[0].abs() > 0.99 && p[1].abs() > 0.49 && p[2].abs() > 0.49), "{p:?}");
        }
        // Every normal is a unit vector pointing out.
        for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
            let (p, n) = (Vec3::from(*p), Vec3::from(*n));
            assert!((n.length() - 1.0).abs() < 1e-3 && p.dot(n) > 0.0);
        }
        // The top face is flat out to where its edges start to curve, and faces up.
        let top: Vec<_> = mesh.positions.iter().zip(&mesh.normals).filter(|(p, _)| p[0].abs() <= 0.8001 && p[2].abs() <= 0.3001 && p[1] > 0.4999).collect();
        assert!(!top.is_empty());
        assert!(top.iter().all(|(_, n)| (n[1] - 1.0).abs() < 1e-4));
    }

    #[test]
    fn an_atlas_gives_each_face_its_own_cell() {
        let mesh = Mesh3D::rounded_cuboid(1.0, 1.0, 1.0, 0.1, true);
        let per_face = mesh.uvs.len() / 6;
        for f in 0..6 {
            let (col, row) = ((f % 3) as f32, (f / 3) as f32);
            for uv in &mesh.uvs[f * per_face..(f + 1) * per_face] {
                assert!(uv[0] >= col / 3.0 - 1e-4 && uv[0] <= (col + 1.0) / 3.0 + 1e-4);
                assert!(uv[1] >= row / 2.0 - 1e-4 && uv[1] <= (row + 1.0) / 2.0 + 1e-4);
            }
        }
    }
}

#[cfg(test)]
mod indexed_mesh_tests {
    use super::Mesh3D;

    #[test]
    fn validates_buffers_and_preserves_normals() {
        let make = |indices: Vec<u32>, value: f32, n: usize| Mesh3D::from_indexed(
            vec![[0.,0.,0.],[1.,0.,0.],[0.,1.,0.]], vec![[0.,0.,value];n],
            vec![[0.,0.],[1.,0.],[0.,1.]], indices);
        assert_eq!(make(vec![0,1,2], 2., 3).unwrap().normals[1][2], 2.);
        assert!(make(vec![0,1,2], 1., 2).is_err());
        assert!(make(vec![0,1,3], 1., 3).is_err());
        assert!(make(vec![0,1], 1., 3).is_err());
        assert!(make(vec![], 1., 3).is_err());
        assert!(make(vec![0,1,2], f32::NAN, 3).is_err());
    }
}
