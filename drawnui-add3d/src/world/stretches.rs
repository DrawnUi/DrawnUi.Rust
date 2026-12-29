//! Big still surfaces cut into stretches of ground: the ones out of sight are skipped, the far ones
//! show a simple version, made here with meshoptimizer's simplifier.
use super::{Geometry, MaterialId, NodeId, Vertex, World3D};
use glam::{Mat4, Vec3};
use meshoptimizer::{SIMPLIFY_ERROR_ABSOLUTE, SIMPLIFY_VERTEX_LOCK, simplify_with_attributes};
use std::collections::{BTreeMap, HashMap};

/// How `World3D::add_stretches` cuts a surface. Lengths are in the surface's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretches3D {
    /// Side of one stretch on the ground (X and Z). Infinity: one stretch.
    pub size: f32,
    /// Distance from the camera to the nearest point of a stretch at which it turns simple. Infinity: no simple versions.
    pub far: f32,
    /// How far the simple version may leave the true surface. About one pixel at `far` stays unseen.
    pub error: f32,
    /// Material of the simple versions, for one that reads fewer pictures; `None` keeps the material.
    pub far_material: Option<MaterialId>,
}

impl Default for Stretches3D {
    fn default() -> Self {
        Self { size: 128., far: 250., error: 0.4, far_material: None }
    }
}

/// What a change of normal, picture place or color by 1 counts as, in units of length.
const WEIGHTS: [f32; 8] = [0.25; 8];

impl World3D {
    /// Adds a big surface that never bends (terrain, road, walls) as one node per stretch of ground, so
    /// only the stretches in view are drawn, and far ones as a simple version. Points two stretches
    /// share stay in place, so a simple one meets a full one without a gap. Make it while loading:
    /// the simple versions are made in this call. `Node::set_distant_range` moves the distance later.
    pub fn add_stretches(&mut self, parent: Option<NodeId>, surface: impl Into<Geometry>, material: MaterialId, local: Mat4, cut: Stretches3D) -> Vec<NodeId> {
        assert!(cut.size > 0. && cut.far > 0. && cut.error >= 0. && cut.error.is_finite());
        let surface = surface.into();
        let v = &surface.vertices;
        let mut stretches: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        // Which stretch owns a point, `None` = several.
        let mut owners: HashMap<[u32; 3], Option<(i32, i32)>> = HashMap::new();
        let bits = |i: u32| v[i as usize].position.map(f32::to_bits);
        for t in surface.indices[surface.range.clone()].chunks_exact(3) {
            let middle = t.iter().map(|&i| Vec3::from(v[i as usize].position)).sum::<Vec3>() / 3. / cut.size;
            let cell = (middle.x.floor() as i32, middle.z.floor() as i32);
            stretches.entry(cell).or_default().extend(t);
            for &i in t {
                owners.entry(bits(i)).and_modify(|o| if *o != Some(cell) { *o = None }).or_insert(Some(cell));
            }
        }
        stretches.into_values().map(|part| {
            let (indices, used) = compact(&part);
            let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for &i in &used {
                (lo, hi) = (lo.min(v[i as usize].position.into()), hi.max(v[i as usize].position.into()));
            }
            let middle = (lo + hi) * 0.5;
            let mut vertices: Vec<Vertex> = used.iter().map(|&i| v[i as usize]).collect();
            vertices.iter_mut().for_each(|p| p.position = (Vec3::from(p.position) - middle).to_array());
            let simple = cut.far.is_finite().then(|| {
                let shared: Vec<u8> = used.iter().map(|&i| if owners[&bits(i)].is_none() { SIMPLIFY_VERTEX_LOCK } else { 0 }).collect();
                simplified(&vertices, &indices, &shared, cut.error)
            });
            let simple = simple.map(|s| {
                let (indices, used) = compact(&s);
                Geometry::from_vertices(used.iter().map(|&i| vertices[i as usize]).collect(), indices)
            });
            let mesh = self.geometry_mesh(Geometry::from_vertices(vertices, indices));
            let node = self.add(parent, mesh, material, local * Mat4::from_translation(middle));
            if let Some(simple) = simple {
                let far = self.geometry_mesh(simple);
                let scale = local.to_scale_rotation_translation().0.abs().max_element();
                let margin = self.meshes[mesh.0].radius * scale;
                let node = self.node(node);
                node.set_distant_lod(cut.far, cut.far, far, cut.far_material.unwrap_or(material));
                node.distant.as_mut().unwrap().margin = margin;
                node.set_distant_range(cut.far * 0.95, cut.far);
            }
            node
        }).collect()
    }
}

fn simplified(vertices: &[Vertex], indices: &[u32], shared: &[u8], error: f32) -> Vec<u32> {
    let positions: Vec<f32> = vertices.iter().flat_map(|p| p.position).collect();
    let looks: Vec<f32> = vertices.iter()
        .flat_map(|p| [p.normal[0], p.normal[1], p.normal[2], p.uv[0], p.uv[1], p.color[0], p.color[1], p.color[2]]).collect();
    let mut out = vec![0; indices.len()];
    let count = simplify_with_attributes(&mut out, indices, indices.len(), &positions, vertices.len(), 12,
        &looks, 32, &WEIGHTS, WEIGHTS.len(), Some(shared), 0, error, SIMPLIFY_ERROR_ABSOLUTE, None).unwrap_or(0);
    out.truncate(count);
    // Smaller than the error itself: whole, so that nothing disappears.
    if out.is_empty() { indices.to_vec() } else { out }
}

/// Indices into the vertices in use only, and which those are.
fn compact(indices: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let (mut used, mut place) = (Vec::new(), HashMap::new());
    let indices = indices.iter().map(|&i| *place.entry(i).or_insert_with(|| { used.push(i); used.len() as u32 - 1 })).collect();
    (indices, used)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Camera3D, Material3D, Mesh3D};

    /// Rolling ground, 96 x 48, points 2 apart.
    fn ground() -> Mesh3D {
        let (mut p, mut n, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
        for z in 0..=48u32 {
            for x in 0..=24u32 {
                p.push([x as f32 * 2., (x as f32 * 0.4).sin() + (z as f32 * 0.21).cos() * 2., z as f32 * 2.]);
                n.push([0., 1., 0.]);
                uv.push([x as f32 * 0.1, z as f32 * 0.1]);
                if x < 24 && z < 48 {
                    let a = z * 25 + x;
                    idx.extend([a, a + 25, a + 1, a + 1, a + 25, a + 26]);
                }
            }
        }
        Mesh3D::from_indexed(p, n, uv, idx).unwrap()
    }

    fn world() -> (World3D, MaterialId) {
        let mut w = World3D::new(Camera3D::perspective(50., 0.1, 900.));
        let m = w.material(Material3D::default());
        (w, m)
    }

    #[test]
    fn stretches_keep_every_triangle_and_far_ones_meet_without_gaps() {
        let (mut w, m) = world();
        let nodes = w.add_stretches(None, ground(), m, Mat4::IDENTITY, Stretches3D { size: 48., error: 0.5, ..Default::default() });
        assert_eq!(nodes.len(), 2);
        let mut full = 0;
        let mut seams = vec![];
        for &id in &nodes {
            let place = w.node(id).local;
            let near = w.nodes[id.0].geometry.unwrap().0;
            let far = w.nodes[id.0].distant.as_ref().unwrap().geometry.0;
            let (n, f) = (&w.meshes[near.0], &w.meshes[far.0]);
            full += n.indices.len() / 3;
            assert!(f.indices.len() * 3 < n.indices.len(), "{} of {}", f.indices.len(), n.indices.len());
            let seam = |g: &Geometry| {
                let mut s: Vec<_> = g.vertices.iter().map(|v| place.transform_point3(v.position.into()))
                    .filter(|p| (p.z - 48.).abs() < 1e-3).map(|p| (p * 100.).round().as_ivec3().to_array()).collect();
                s.sort();
                s
            };
            assert_eq!(seam(n), seam(f));
            seams.push(seam(f));
        }
        assert_eq!(full, 24 * 48 * 2);
        assert_eq!(seams[0].len(), 25);
        assert_eq!(seams[0], seams[1]);
    }

    #[test]
    fn a_stretch_turns_simple_by_its_nearest_point() {
        let (mut w, m) = world();
        let far = w.material(Material3D::default());
        let id = w.add_stretches(None, ground(), m, Mat4::IDENTITY, Stretches3D { size: 1000., far: 100., far_material: Some(far), ..Default::default() })[0];
        let local = w.node(id).local;
        let middle = local.w_axis.truncate();
        let near = w.nodes[id.0].geometry.unwrap().0;
        let radius = w.meshes[near.0].radius;
        let at = |w: &World3D, d: f32| w.nodes[id.0].geometry_at(local, middle + Vec3::Y * d).unwrap().1;
        assert_eq!(at(&w, radius + 99.), m);
        assert_eq!(at(&w, radius + 101.), far);
        w.node(id).set_distant_range(380., 400.);
        assert_eq!(at(&w, radius + 379.), m);
        assert_eq!(at(&w, radius + 399.), m);
        assert_eq!(at(&w, radius + 401.), far);
        w.node(id).set_distant_range(f32::INFINITY, f32::INFINITY);
        assert_eq!(at(&w, 1e6), m);
    }
}
