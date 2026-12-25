//! Roadside furniture that never moves (rails, toe boards, supports, bridge lamps) merged into
//! one mesh per material and stretch of ground (`CELL` metres square): a few dozen nodes
//! instead of ten thousand whose instance data is uploaded every frame. Each piece's tint goes
//! into its vertex colors. Plants stay instanced (`graphics::Scenery::plant`): they are many
//! copies of few meshes, one draw each already, and end with distance one by one.
use super::*;
use std::collections::HashMap;

/// Side of one stretch, metres. The furniture is light, so long stretches: fewer draws.
const CELL: f32 = 256.;

/// How a scenery piece is shown (`graphics::Scenery`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    /// Always drawn.
    Fixed,
    /// Far version of something (the two-card spruces): drawn only while far scenery is reduced.
    Far,
}

struct Piece {
    mesh: MeshId,
    model: Mat4,
    tint: Vec4,
}

#[derive(Default)]
pub(super) struct Merge {
    groups: HashMap<(MaterialId, bool, (i32, i32)), Vec<Piece>>,
}

impl Merge {
    /// A piece placed like `colored(w, None, mesh, mat, model, color)`.
    pub fn add(&mut self, mesh: MeshId, mat: MaterialId, model: Mat4, color: u32, shadow: bool) {
        let at = model.w_axis;
        let cell = ((at.x / CELL).floor() as i32, (at.z / CELL).floor() as i32);
        self.groups.entry((mat, shadow, cell)).or_default().push(Piece { mesh, model, tint: tint(color) });
    }

    /// The merged nodes and meshes, and the far version of each stretch `far` has pieces for
    /// (node, far mesh around the same middle, material).
    pub fn build_with_far(self, w: &mut World3D, mut far: Merge) -> (Vec<(NodeId, MeshId)>, Vec<(NodeId, MeshId, MaterialId)>) {
        let keys: Vec<_> = { let mut k: Vec<_> = self.groups.keys().copied().collect(); k.sort(); k };
        let centers: Vec<_> = keys.iter().map(|k| {
            let p = &self.groups[k];
            p.iter().map(|p| p.model.w_axis.truncate()).sum::<Vec3>() / p.len() as f32
        }).collect();
        let near = self.build(w);
        if near.len() != keys.len() {
            return (near, Vec::new());
        }
        let far = keys.iter().zip(&centers).zip(&near).filter_map(|((k, &center), &(node, _))| {
            far.groups.remove(k).map(|pieces| (node, merged(w, &pieces, center), k.0))
        }).collect();
        (near, far)
    }

    /// The merged nodes and meshes.
    pub fn build(self, w: &mut World3D) -> Vec<(NodeId, MeshId)> {
        let mut groups: Vec<_> = self.groups.into_iter().collect();
        // Same node order every start.
        groups.sort_by_key(|(k, _)| *k);
        // `COAST_NOMERGE` (at build time or run time): every piece its own node, as before the merge.
        if option_env!("COAST_NOMERGE").is_some() || std::env::var_os("COAST_NOMERGE").is_some() {
            for ((mat, shadow, _), pieces) in groups {
                for p in pieces {
                    let node = w.add(None, p.mesh, mat, p.model);
                    w.node(node).tint = p.tint;
                    w.node(node).casts_shadow = shadow;
                }
            }
            return Vec::new();
        }
        groups.into_iter().map(|((mat, shadow, _), pieces)| {
            let center = pieces.iter().map(|p| p.model.w_axis.truncate()).sum::<Vec3>() / pieces.len() as f32;
            let mesh = merged(w, &pieces, center);
            let node = w.add(None, mesh, mat, Mat4::from_translation(center));
            w.node(node).casts_shadow = shadow;
            (node, mesh)
        }).collect()
    }
}

/// The pieces in one mesh around `center`.
fn merged(w: &mut World3D, pieces: &[Piece], center: Vec3) -> MeshId {
    let (mut pos, mut norm, mut uv, mut idx, mut colors) = (vec![], vec![], vec![], vec![], vec![]);
    for p in pieces {
        let g = w.geometry(p.mesh);
        let base = pos.len() as u32;
        let place = Mat4::from_translation(-center) * p.model;
        // Normals of unevenly scaled pieces: the inverse transpose.
        let turn = p.model.inverse().transpose();
        for v in g.vertices() {
            pos.push(place.transform_point3(Vec3::from(v.position)).to_array());
            norm.push(turn.transform_vector3(Vec3::from(v.normal)).normalize_or_zero().to_array());
            uv.push(v.uv);
            colors.push((Vec4::from(v.color) * p.tint).to_array());
        }
        // A mirrored piece keeps its front faces outside.
        let mirrored = p.model.determinant() < 0.;
        for t in g.indices().chunks_exact(3) {
            let [a, b, c] = [t[0] + base, t[1] + base, t[2] + base];
            idx.extend(if mirrored { [a, c, b] } else { [a, b, c] });
        }
    }
    let mesh = w.mesh(Mesh3D::from_indexed(pos, norm, uv, idx).unwrap());
    let g = w.geometry(mesh);
    g.edit(0..colors.len(), |vertices| {
        for (v, c) in vertices.iter_mut().zip(colors) {
            v.color = c;
        }
    });
    mesh
}

#[cfg(test)]
#[test]
fn merge_keeps_world_places_tints_and_winding() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    let cube = w.mesh(Mesh3D::cuboid(1., 1., 1.));
    let mat = w.material(Material3D::default());
    let mut m = Merge::default();
    let a = Mat4::from_scale_rotation_translation(v(2., 3., 1.), Quat::from_rotation_y(0.7), v(5., 1., 7.));
    let b = Mat4::from_scale_rotation_translation(v(-1., 1., 1.), Quat::IDENTITY, v(9., 0., 3.));
    m.add(cube, mat, a, 0xff0000, true);
    m.add(cube, mat, b, 0x00ff00, true);
    let out = m.build(&mut w);
    assert_eq!(out.len(), 1);
    let (node, mesh) = out[0];
    let place = w.node(node).local;
    let source: Vec<_> = w.geometry(cube).vertices().iter().map(|v| Vec3::from(v.position)).collect();
    let source_idx = w.geometry(cube).indices().to_vec();
    let g = w.geometry(mesh);
    let n = source.len();
    assert!((place.transform_point3(Vec3::from(g.vertices()[3].position)) - a.transform_point3(source[3])).length() < 1e-4);
    assert_eq!(g.vertices()[n].color[1], tint(0x00ff00).y);
    let k = source_idx.len();
    assert_eq!(g.indices()[k..k + 3], [source_idx[0] + n as u32, source_idx[2] + n as u32, source_idx[1] + n as u32]);
}
