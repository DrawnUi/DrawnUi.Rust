//! Projected marks: dirt, cracks, paint and grime on surfaces that are already there. Placing one
//! cuts the triangles of the receivers inside its box and keeps them as a mesh of its own, so a
//! mark follows curved ground exactly and drawing it reads no depth.
use super::*;
use glam::Mat3;

/// One mark, a picture projected like a slide onto the surfaces inside its box.
#[derive(Clone, Copy, Debug)]
pub struct Mark3D {
    /// Middle of the box, in the world.
    pub position: Vec3,
    /// The way the picture is thrown, into the surface: down for a road.
    pub direction: Vec3,
    /// Where the top of the picture points: along the road, up on a wall.
    pub up: Vec3,
    /// Width and height, world units.
    pub size: [f32; 2],
    /// How far the box reaches along `direction`, half of it to either side of `position`. Surfaces
    /// beyond it stay clean: more for bumpy ground, less near a second surface behind the first.
    pub depth: f32,
    /// Multiplies the picture; alpha is the strength of the mark.
    pub color: Vec4,
    /// The part of the picture to use, for several marks on one picture: left, top, width and
    /// height as shares of it.
    pub cell: [f32; 4],
}

impl Default for Mark3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            direction: Vec3::NEG_Y,
            up: Vec3::NEG_Z,
            size: [1.; 2],
            depth: 1.,
            color: Vec4::ONE,
            cell: [0., 0., 1., 1.],
        }
    }
}

impl Mark3D {
    /// The axes of the box: right, top and the way it is thrown.
    fn axes(&self) -> Result<[Vec3; 3], &'static str> {
        let positive = |v: f32| v > 0. && v.is_finite();
        if !self.position.is_finite() || !self.color.is_finite() || !self.cell.iter().all(|v| v.is_finite())
            || !self.size.iter().all(|v| positive(*v)) || !positive(self.depth) || !self.up.is_finite()
        {
            return Err("Invalid mark");
        }
        let front = self.direction.try_normalize().ok_or("Invalid mark direction")?;
        let right = front.cross(self.up).try_normalize().unwrap_or_else(|| front.any_orthonormal_vector());
        Ok([right, right.cross(front), front])
    }

    pub(crate) fn check(&self) -> Result<(), &'static str> {
        self.axes().map(|_| ())
    }
}

/// Marks that share a material: one draw for all of them. They can be placed, faded and removed at
/// any time, without new shaders or buffers.
pub struct Marks {
    node: NodeId,
    mesh: MeshId,
    material: MaterialId,
    capacity: usize,
    /// Number, first vertex and vertices of each, oldest first: later ones lie on top.
    list: Vec<(u32, usize, usize)>,
    last: u32,
}

/// A corner of a cut triangle: in the world, in the box (inside from -0.5 to 0.5) and its normal.
type Corner = (Vec3, Vec3, Vec3);

/// The part of a convex polygon inside the box.
fn cut(polygon: &mut Vec<Corner>, spare: &mut Vec<Corner>) {
    for side in 0..6 {
        let inside = |c: &Corner| 0.5 - c.1[side / 2] * if side % 2 == 0 { 1. } else { -1. };
        spare.clear();
        for i in 0..polygon.len() {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            let (da, db) = (inside(&a), inside(&b));
            if da >= 0. {
                spare.push(a);
            }
            if (da >= 0.) != (db >= 0.) {
                let t = da / (da - db);
                spare.push((a.0.lerp(b.0, t), a.1.lerp(b.1, t), a.2.lerp(b.2, t)));
            }
        }
        std::mem::swap(polygon, spare);
    }
}

impl World3D {
    /// Room for marks of one `material`, `triangles` in all. Make it with the scene; place marks
    /// whenever you like. `parent` carries the marks: None for the ground, the body of a car for
    /// dirt on that car. `Blend::Opaque` becomes `Blend::Alpha`. Give the picture transparent edges.
    pub fn marks(&mut self, parent: Option<NodeId>, mut material: Material3D, triangles: usize) -> Marks {
        assert!((1..=1_000_000).contains(&triangles));
        if material.blend == Blend::Opaque {
            material.blend = Blend::Alpha;
        }
        material.depth_write = false;
        material.polygon_offset = material.polygon_offset.or(Some((-1., -4.)));
        // Under smoke, glass and glows.
        material.order = if material.order == 0 { -4 } else { material.order };
        let n = triangles * 3;
        let mesh = self.mesh(Mesh3D::from_indexed(vec![[0.; 3]; n], vec![[0.; 3]; n], vec![[0.; 2]; n], (0..n as u32).collect()).unwrap());
        // One empty triangle while there is no mark, so warm-up meets the material.
        self.geometry(mesh).set_draw_range(0..3);
        let material = self.material(material);
        let node = self.add(parent, mesh, material, Mat4::IDENTITY);
        self.node(node).casts_shadow = false;
        self.node(node).mark = true;
        Marks { node, mesh, material, capacity: n, list: vec![], last: 0 }
    }
}

impl Marks {
    /// Fade or hide all of them through it.
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// Their material, to change with the surface under them: a road that gets wet, a new sky.
    pub fn material(&self) -> MaterialId {
        self.material
    }

    /// Marks there now.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Put a mark on the nodes of `on` and everything under them, as they stand now; nothing else
    /// takes it, so a car on the road stays clean. Returns its number for `set_opacity` and
    /// `remove`. When the room is used up the oldest marks go, an
    /// eighth of the room at a time. Receivers are opaque meshes without
    /// a skeleton or a vertex shader of their own, at the detail drawn near by.
    pub fn place(&mut self, world: &mut World3D, mark: &Mark3D, on: &[NodeId]) -> Result<u32, &'static str> {
        mark.check()?;
        let id = self.reserve();
        self.place_as(world, id, mark, on)?;
        Ok(id)
    }

    pub(crate) fn reserve(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1).max(1);
        self.last
    }

    pub(crate) fn place_as(&mut self, world: &mut World3D, id: u32, mark: &Mark3D, on: &[NodeId]) -> Result<(), &'static str> {
        let [right, up, front] = mark.axes()?;
        let size = Vec3::new(mark.size[0], mark.size[1], mark.depth);
        let own = world.world_transform(self.node).inverse();
        if !own.is_finite() {
            return Err("The marks' parent has no size");
        }
        let into_box = (Mat4::from_translation(mark.position) * Mat4::from_mat3(Mat3::from_cols(right, up, front)) * Mat4::from_scale(size)).inverse();
        let turn = Mat3::from_mat4(own).inverse().transpose();
        let mut out: Vec<Vertex> = vec![];
        let (mut polygon, mut spare) = (vec![], vec![]);
        // Parents come before their children, so one pass finds everything under `on`.
        let mut taken = vec![false; world.nodes.len()];
        for i in 0..world.nodes.len() {
            let n = &world.nodes[i];
            taken[i] = on.contains(&NodeId(i)) || n.parent.is_some_and(|p| taken[p.0]);
            let Some((mesh, material)) = n.geometry.filter(|_| taken[i] && n.skin.is_none() && i != self.node.0) else {
                continue;
            };
            let m = &world.materials[material.0];
            if m.blend != Blend::Opaque || m.vertex.is_some() || m.billboard {
                continue;
            }
            let matrix = world.world_transform(NodeId(i));
            let linear = Mat3::from_mat4(matrix);
            let flip = linear.determinant();
            if !matrix.is_finite() || flip == 0. {
                continue;
            }
            let g = &world.meshes[mesh.0];
            let scale = linear.x_axis.length_squared().max(linear.y_axis.length_squared()).max(linear.z_axis.length_squared()).sqrt();
            // A sphere around the box; a sheared matrix can stretch by up to sqrt(3) more.
            if matrix.transform_point3(g.center).distance(mark.position) > g.radius * scale * 1.74 + size.length() * 0.5 {
                continue;
            }
            let normals = linear.inverse().transpose();
            let into_box = into_box * matrix;
            // The box as the mesh sees it: most triangles are far from it, two compares tell.
            let from_box = into_box.inverse();
            let (middle, reach) = (from_box.w_axis.truncate(), (from_box.x_axis.abs() + from_box.y_axis.abs() + from_box.z_axis.abs()).truncate() * 0.5001);
            let (lo, hi) = (middle - reach, middle + reach);
            // ponytail: walks every triangle of a mesh in reach; keep a tree per mesh if a road made
            // of one huge mesh takes many marks a second.
            for t in g.indices[g.range.clone()].chunks_exact(3) {
                let v = [t[0], t[1], t[2]].map(|i| &g.vertices[i as usize]);
                let q = v.map(|v| Vec3::from(v.position));
                if q[0].min(q[1]).min(q[2]).cmpgt(hi).any() || q[0].max(q[1]).max(q[2]).cmplt(lo).any() {
                    continue;
                }
                let b = v.map(|v| into_box.transform_point3(Vec3::from(v.position)));
                if b[0].min(b[1]).min(b[2]).max_element() > 0.5 || b[0].max(b[1]).max(b[2]).min_element() < -0.5 {
                    continue;
                }
                let p = v.map(|v| matrix.transform_point3(Vec3::from(v.position)));
                // Only what faces the slide.
                if (p[1] - p[0]).cross(p[2] - p[0]).dot(front) * flip.signum() >= 0. {
                    continue;
                }
                polygon.clear();
                polygon.extend((0..3).map(|i| (p[i], b[i], (normals * Vec3::from(v[i].normal)).normalize_or_zero())));
                cut(&mut polygon, &mut spare);
                for i in 2..polygon.len() {
                    out.extend([0, i - 1, i].map(|i| {
                        let (p, b, n) = polygon[i];
                        // Steep sides would show the picture stretched: it fades out from 60 to 80 degrees.
                        let facing = ((-n.normalize_or_zero().dot(front) - 0.17) / 0.33).clamp(0., 1.);
                        let mut color = mark.color.to_array();
                        color[3] *= facing;
                        Vertex {
                            position: own.transform_point3(p).to_array(),
                            normal: (turn * n).normalize_or_zero().to_array(),
                            uv: [mark.cell[0] + (b.x + 0.5) * mark.cell[2], mark.cell[1] + (0.5 - b.y) * mark.cell[3]],
                            color,
                            // `set_opacity` starts from here.
                            attributes: [[0.; 4], [facing, 0., 0., 0.], [0.; 4], [0.; 4]],
                        }
                    }));
                }
            }
        }
        if out.is_empty() {
            return Err("No surface in the mark's box");
        }
        if out.len() > self.capacity {
            return Err("The mark needs more triangles than there is room for");
        }
        let used = self.used();
        if used + out.len() > self.capacity {
            // An eighth at a time: closing the gap writes every mark again.
            let room = out.len().max(self.capacity / 8);
            let n = self.list.iter().take_while(|m| used - m.1 + room > self.capacity).count();
            self.take(world, 0..n);
        }
        let start = self.used();
        world.meshes[self.mesh.0].edit(start..start + out.len(), |v| v.copy_from_slice(&out));
        self.list.push((id, start, out.len()));
        self.fit(world);
        Ok(())
    }

    /// Strength of one mark, 0 to 1. False when it is gone.
    pub fn set_opacity(&mut self, world: &mut World3D, id: u32, opacity: f32) -> bool {
        let Some(&(_, start, n)) = self.list.iter().find(|m| m.0 == id) else { return false };
        world.meshes[self.mesh.0].edit(start..start + n, |v| v.iter_mut().for_each(|v| v.color[3] = opacity.clamp(0., 1.) * v.attributes[1][0]));
        true
    }

    /// False when it is gone already.
    pub fn remove(&mut self, world: &mut World3D, id: u32) -> bool {
        let Some(i) = self.list.iter().position(|m| m.0 == id) else { return false };
        self.take(world, i..i + 1);
        self.fit(world);
        true
    }

    pub fn clear(&mut self, world: &mut World3D) {
        self.list.clear();
        self.fit(world);
    }

    fn used(&self) -> usize {
        self.list.last().map_or(0, |m| m.1 + m.2)
    }

    /// Drops the marks `gone` and closes the gap, so all of them stay one range.
    fn take(&mut self, world: &mut World3D, gone: Range<usize>) {
        let used = self.used();
        let start = self.list[gone.start].1;
        let n: usize = self.list.drain(gone.clone()).map(|m| m.2).sum();
        if start + n < used {
            world.meshes[self.mesh.0].edit(start..used, |v| v.copy_within(n.., 0));
        }
        self.list[gone.start..].iter_mut().for_each(|m| m.1 -= n);
    }

    fn fit(&self, world: &mut World3D) {
        let g = &mut world.meshes[self.mesh.0];
        let used = self.used();
        if used == 0 {
            g.edit(0..3, |v| v.iter_mut().for_each(|v| v.position = [0.; 3]));
        }
        g.set_draw_range(0..used.max(3));
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for v in &g.vertices[..used.max(3)] {
            lo = lo.min(v.position.into());
            hi = hi.max(v.position.into());
        }
        g.center = (lo + hi) * 0.5;
        g.half_extents = (hi - lo) * 0.5;
        g.radius = hi.distance(g.center);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hill of 40 x 40 units: y = x * x / 40.
    fn hill(w: &mut World3D) -> NodeId {
        let n = 40u32;
        let (mut p, mut m, mut i) = (vec![], vec![], vec![]);
        for z in 0..=n {
            for x in 0..=n {
                let (x, z) = (x as f32 - 20., z as f32 - 20.);
                p.push([x, x * x / 40., z]);
                m.push(Vec3::new(-x / 20., 1., 0.).normalize().to_array());
            }
        }
        for z in 0..n {
            for x in 0..n {
                let a = z * (n + 1) + x;
                i.extend([a, a + n + 1, a + 1, a + 1, a + n + 1, a + n + 2]);
            }
        }
        let count = p.len();
        let mesh = w.mesh(Mesh3D::from_indexed(p, m, vec![[0.; 2]; count], i).unwrap());
        let mat = w.material(Material3D::default());
        w.add(None, mesh, mat, Mat4::IDENTITY)
    }

    fn drawn<'a>(w: &'a World3D, m: &Marks) -> &'a [Vertex] {
        let g = &w.meshes[m.mesh.0];
        &g.vertices[g.range.clone()]
    }

    fn area(v: &[Vertex]) -> f32 {
        v.chunks_exact(3).map(|t| {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(t[i].position));
            (b - a).cross(c - a).y * 0.5
        }).sum()
    }

    #[test]
    fn a_mark_follows_the_ground_and_only_what_it_is_put_on() {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 100.));
        let ground = hill(&mut w);
        let car = w.group(None, Mat4::from_translation(Vec3::new(5., 1.6, 0.)));
        let (cube, paint) = (w.mesh(Mesh3D::cuboid(1., 1., 1.)), w.material(Material3D::default()));
        w.add(Some(car), cube, paint, Mat4::from_rotation_y(0.4));
        let mut marks = w.marks(None, Material3D::default(), 400);
        assert_eq!(w.meshes[marks.mesh.0].range, 0..3, "warm-up meets the material");
        let mark = Mark3D { position: Vec3::new(5., 0.7, 0.), size: [3., 5.], depth: 4., ..Default::default() };
        let id = marks.place(&mut w, &mark, &[ground]).unwrap();
        let v = drawn(&w, &marks);
        for v in v {
            // On the flat triangles of the hill, up to 1/160 above the curve.
            let [x, y, z] = v.position;
            assert!((-1e-4..0.0064).contains(&(y - x * x / 40.)), "{x} {y}");
            assert!((3.499..6.501).contains(&x) && (-2.501..2.501).contains(&z));
            // Seen from above, the top of the picture is at -z and its left at -x.
            assert!((v.uv[0] - (x - 3.5) / 3.).abs() < 1e-4 && (v.uv[1] - (z + 2.5) / 5.).abs() < 1e-4, "{:?}", v.uv);
            assert_eq!(v.color[3], 1.);
        }
        assert!((area(v) - 15.).abs() < 1e-2, "no gap, nothing twice: {}", area(v));
        // On the car only: its top, facing the slide; its sides and the ground stay clean.
        let mut dirt = w.marks(Some(car), Material3D::default(), 100);
        dirt.place(&mut w, &Mark3D { size: [9.; 2], depth: 9., ..mark }, &[car]).unwrap();
        assert!((area(drawn(&w, &dirt)) - 1.).abs() < 1e-3);
        assert!(drawn(&w, &dirt).iter().all(|v| (v.position[1] - 0.5).abs() < 1e-5), "in the car's own space");
        assert!(marks.set_opacity(&mut w, id, 0.25) && drawn(&w, &marks)[0].color[3] == 0.25);
        // Nothing in reach, a mark without a size, a mark too big for the room.
        assert!(marks.place(&mut w, &Mark3D { position: Vec3::Y * 90., ..mark }, &[ground]).is_err());
        assert!(marks.place(&mut w, &Mark3D { depth: 0., ..mark }, &[ground]).is_err());
        assert!(marks.place(&mut w, &Mark3D { size: [40.; 2], depth: 40., ..mark }, &[ground]).is_err());
        assert_eq!(marks.len(), 1);
    }

    #[test]
    fn the_oldest_marks_make_room_and_the_rest_stays_whole() {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 100.));
        let ground = hill(&mut w);
        let mut marks = w.marks(None, Material3D::default(), 60);
        let at = |x: f32| Mark3D { position: Vec3::new(x, x * x / 40., 0.3), size: [1.5; 2], depth: 2., ..Default::default() };
        let ids: Vec<u32> = (0..9).map(|i| marks.place(&mut w, &at(i as f32 - 4.), &[ground]).unwrap()).collect();
        assert!(marks.len() < 9 && !marks.remove(&mut w, ids[0]) && marks.used() <= 180);
        let check = |w: &World3D, marks: &Marks| {
            for &(id, start, n) in &marks.list {
                let x = (id - ids[0]) as f32 - 4.;
                let v = &w.meshes[marks.mesh.0].vertices[start..start + n];
                assert!((area(v) - 2.25).abs() < 1e-3 && v.iter().all(|v| (v.position[0] - x).abs() < 0.751), "mark {id}");
            }
        };
        check(&w, &marks);
        let (n, middle) = (marks.len(), marks.list[1].0);
        assert!(marks.remove(&mut w, middle) && marks.len() == n - 1);
        check(&w, &marks);
        assert_eq!(w.meshes[marks.mesh.0].range, 0..marks.used());
        marks.clear(&mut w);
        assert!(marks.is_empty() && area(drawn(&w, &marks)) == 0.);
    }
}
