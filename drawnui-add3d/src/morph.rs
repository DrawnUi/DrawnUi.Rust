//! Bake initial glTF morph state before bounds, picking, LOD and GPU upload.
//! GL renderers read deltas from immutable textures. CPU hit tests use identical samples.
use super::scene::{Node, Primitive};
use glam::Vec3;
use std::collections::HashMap;

fn add<const N: usize>(
    dst: &mut [[f32; N]],
    src: Option<gltf::Accessor<'_>>,
    weight: f32,
    buffers: &[Vec<u8>],
) -> Result<(), String> {
    let Some(a) = src else { return Ok(()) };
    if a.count() != dst.len()
        || a.dimensions() != gltf::accessor::Dimensions::Vec3
        || a.data_type() != gltf::accessor::DataType::F32
    {
        return Err(format!("invalid morph accessor {}", a.index()));
    }
    let values =
        gltf::accessor::Iter::<[f32; 3]>::new(a, |b| buffers.get(b.index()).map(Vec::as_slice))
            .ok_or("missing morph data")?;
    for (vertex, delta) in dst.iter_mut().zip(values) {
        for i in 0..3 {
            vertex[i] += delta[i] * weight;
            if !vertex[i].is_finite() {
                return Err("non-finite morph result".into());
            }
        }
    }
    Ok(())
}

pub(super) fn bake(
    doc: &gltf::Document,
    buffers: &[Vec<u8>],
    meshes: &mut Vec<Vec<Primitive>>,
    nodes: &mut [Node],
) -> Result<(), String> {
    let mut variants = HashMap::new();
    let mut budget = 256usize * 1024 * 1024;
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        let Some(weights) = node.weights().or_else(|| mesh.weights()) else {
            continue;
        };
        if weights.iter().all(|&w| w == 0.) {
            continue;
        }
        let id = mesh.index();
        let key = (id, weights.iter().map(|n| n.to_bits()).collect::<Vec<_>>());
        if let Some(&index) = variants.get(&key) {
            nodes[node.index()].mesh = Some(index);
            continue;
        }
        let primitives = mesh
            .primitives()
            .filter(|p| p.mode() == gltf::mesh::Mode::Triangles);
        if primitives.clone().count() != meshes[id].len() {
            return Err("missing morph base mesh".into());
        }
        for p in &meshes[id] {
            budget = budget
                .checked_sub(p.positions.len().saturating_mul(128))
                .and_then(|b| b.checked_sub(p.indices.len().saturating_mul(4)))
                .ok_or("morph variants exceed memory budget")?;
        }
        let mut shape = meshes[id].clone();
        for (p, src) in shape.iter_mut().zip(primitives) {
            if src.morph_targets().count() != weights.len() {
                return Err("morph weight count mismatch".into());
            }
            for (target, &weight) in src.morph_targets().zip(weights) {
                if weight == 0. {
                    continue;
                }
                add(&mut p.positions, target.positions(), weight, buffers)?;
                add(&mut p.normals, target.normals(), weight, buffers)?;
                add(&mut p.tangents, target.tangents(), weight, buffers)?;
            }
            for n in &mut p.normals {
                *n = Vec3::from(*n).normalize_or_zero().to_array();
            }
            for t in &mut p.tangents {
                let v = Vec3::new(t[0], t[1], t[2]).normalize_or_zero();
                t[..3].copy_from_slice(&v.to_array());
            }
        }
        nodes[node.index()].mesh = Some(meshes.len());
        variants.insert(key, meshes.len());
        meshes.push(shape);
    }
    // Avoid uploading base meshes when every instance uses baked geometry.
    if !variants.is_empty() {
        let mut replaced: std::collections::HashSet<_> =
            variants.keys().map(|(mesh, _)| *mesh).collect();
        for node in nodes.iter() {
            if let Some(i) = node.mesh {
                replaced.remove(&i);
            }
        }
        for i in replaced {
            meshes[i].clear();
        }
    }
    Ok(())
}

// Dynamic deltas are packed like GPU texels. Only nodes with weight tracks allocate storage.
use super::scene::{Animation, Path, Track, sample};
pub(super) type Weights = std::collections::HashMap<usize, Vec<f32>>;

/// A surface's weights as the shaders take them: 8 values (two vec4), zeros past its targets.
pub(super) fn eight(weights: &[f32]) -> [f32; 8] {
    std::array::from_fn(|k| weights.get(k).copied().unwrap_or(0.0))
}
#[derive(Default)]
pub(super) struct Clips {
    pub rest: Weights,
    pub surfaces: HashMap<(usize, usize), Vec<[f32; 4]>>,
}

impl Clips {
    pub fn load(
        doc: &gltf::Document,
        buffers: &[Vec<u8>],
        nodes: &[Node],
        meshes: &[Vec<Primitive>],
        animations: &[Animation],
    ) -> Result<Self, String> {
        let mut out = Self::default();
        let mut budget = 128usize * 1024 * 1024;
        let indexed: Vec<_> = doc.nodes().collect();
        for c in animations
            .iter()
            .flat_map(|a| &a.channels)
            .filter(|c| matches!(c.path, Path::Weights))
        {
            let source = &indexed[c.node];
            let mesh = source.mesh().ok_or("morph channel without mesh")?;
            let count = mesh
                .primitives()
                .next()
                .ok_or("missing morph primitive")?
                .morph_targets()
                .count();
            if !(1..=8).contains(&count)
                || c.values.len() != count * c.times.len() * if c.cubic { 3 } else { 1 }
            {
                return Err("expected 1..8 morph targets and matching animation output".into());
            }
            let id = nodes[c.node].mesh.unwrap();
            let rest = source
                .weights()
                .or_else(|| mesh.weights())
                .map_or_else(|| vec![0.; count], |w| w.to_vec());
            if rest.len() != count {
                return Err("invalid morph defaults".into());
            }
            out.rest.insert(c.node, rest);
            for (pi, src) in mesh
                .primitives()
                .filter(|p| p.mode() == gltf::mesh::Mode::Triangles)
                .enumerate()
            {
                if out.surfaces.contains_key(&(id, pi)) {
                    continue;
                }
                let p = meshes[id].get(pi).ok_or("missing animation base")?;
                let n = p.positions.len();
                if n == 0 || n > 2048 * 2048 / (count * 3) || src.morph_targets().count() != count {
                    return Err("invalid or oversized morph surface".into());
                }
                budget = budget
                    .checked_sub(n * count * 48)
                    .ok_or("morph stream budget exceeded")?;
                let mut data = vec![[0.; 4]; n * count * 3];
                for (j, target) in src.morph_targets().enumerate() {
                    for (a, attr) in [target.positions(), target.normals(), target.tangents()]
                        .into_iter()
                        .enumerate()
                    {
                        if attr.is_none() {
                            continue;
                        }
                        let mut delta = vec![[0.; 3]; n];
                        add(&mut delta, attr, 1., buffers)?;
                        for (v, d) in delta.iter().enumerate() {
                            data[(v * count + j) * 3 + a][..3].copy_from_slice(d);
                        }
                    }
                }
                out.surfaces.insert((id, pi), data);
            }
        }
        Ok(out)
    }

    pub fn offsets(&self, animations: &[Animation], track: Track) -> Weights {
        let mut result = Weights::new();
        if self.rest.is_empty() {
            return result;
        }
        let Some(a) = animations.get(track.animation) else {
            return result;
        };
        let t = if track.looped && a.duration > 0. {
            track.time.rem_euclid(a.duration)
        } else {
            track.time.clamp(0., a.duration)
        };
        for c in &a.channels {
            if !matches!(c.path, Path::Weights) {
                continue;
            }
            let rest = &self.rest[&c.node];
            let mut weights = sample(c, t, rest.len());
            for (w, r) in weights.iter_mut().zip(rest) {
                *w -= r;
            }
            result.insert(c.node, weights);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::GltfAsset3D;
    #[test]
    fn rolled_strap_reuses_baked_geometry_and_drops_unused_base() {
        let asset = strap();
        assert_eq!(asset.nodes[0].mesh, asset.nodes[1].mesh);
        assert!(asset.meshes[0].is_empty());
        let p = &asset.meshes[asset.nodes[0].mesh.unwrap()][0];
        let i = 24 * 33 + 26;
        assert!(p.positions[i][2] > 0.051);
        assert!((glam::Vec3::from(p.normals[i]).length() - 1.).abs() < 1e-5);
    }

    fn strap() -> std::rc::Rc<crate::scene::Scene> {
        GltfAsset3D::resolve(
            include_bytes!("../examples/atelier/packed.gltf"),
            |name| match name {
                "packed.bin" => Some(include_bytes!("../examples/atelier/packed.bin")),
                "leather.jpg" => Some(include_bytes!(
                    "../../examples/gallery3d/assets/leather.jpg"
                )),
                "leather.ktx2" => Some(include_bytes!("../examples/atelier/leather.ktx2")),
                _ => None,
            },
        )
        .unwrap()
        .0
    }

    #[test]
    fn different_players_keep_independent_morph_hits() {
        use crate::player::Player;
        use glam::Vec3;
        let asset = strap();
        let player = |name: &str| {
            let mut p = Player::new(Some(&asset));
            p.fade = 0.;
            p.hold(asset.animation_named(name).unwrap());
            p.main.as_mut().unwrap().time = 1.7;
            p
        };
        let a = player("Pressed");
        let b = player("Flex");
        let hit = |p: &Player| {
            let pose = asset.world(&p.locals(&asset));
            let from = pose[1].transform_point3(Vec3::new(0.2, 0., 1.));
            let dir = pose[1].transform_vector3(-Vec3::Z);
            asset
                .ray_hit(&p.morphs(&asset), &pose, &[false; 2], &[], from, dir)
                .unwrap()
                .t
        };
        let flat = hit(&a);
        let raised = hit(&b);
        assert!(flat - raised > 0.015);
        assert_eq!(hit(&a), flat);
    }
    #[test]
    fn only_resting_surfaces_skip_dynamic_streams() {
        use crate::player::Player;
        let scene = strap();
        let mut p = Player::new(Some(&scene));
        let flex = scene.animation_named("Flex").unwrap();
        p.pose_at(flex, 0.42);
        assert!(p.morphs(&scene).is_empty());
        p.pose_at(flex, 0.96);
        assert_eq!(p.morphs(&scene)[&0], [-1.]);
        p.advance(&scene, 1.);
        assert_eq!(p.morphs(&scene)[&1], [-1.]);
        p.pose_at(flex, 1.32);
        assert!(p.morphs(&scene)[&1][0] > 0.);
        p.pose_at(flex, 1.6);
        assert!(p.morphs(&scene).is_empty());
        // A cross-fade ending at rest still needs its intermediate shape.
        p.pose_at(flex, 0.96);
        p.hold(flex);
        assert_eq!(p.morphs(&scene)[&0], [-1.]);
        p.advance(&scene, 0.125);
        assert!(p.morphs(&scene)[&0][0] < 0.);
        p.advance(&scene, 0.125);
        assert!(p.morphs(&scene).is_empty());
    }

    #[test]
    fn four_weights_are_not_quaternions() {
        use crate::scene::{Channel, Path, sample};
        let mut c = Channel {
            node: 0,
            path: Path::Weights,
            step: false,
            cubic: false,
            times: vec![0., 1.],
            values: vec![0., 0., 0., 0., 1., 2., 3., 4.],
        };
        assert_eq!(sample(&c, 0.5, 4), [0.5, 1., 1.5, 2.]);
        c.step = true;
        assert_eq!(sample(&c, 0.5, 4), [0.; 4]);
        c.step = false;
        c.cubic = true;
        c.values = vec![0.; 24];
        c.values[16..20].copy_from_slice(&[1., 2., 3., 4.]);
        assert_eq!(sample(&c, 0.5, 4), [0.5, 1., 1.5, 2.]);
    }

    #[test]
    fn defaults_overrides_and_shared_shapes() {
        let doc=br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"p.bin","byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],"meshes":[{"weights":[0.5],"primitives":[{"attributes":{"POSITION":0},"targets":[{"POSITION":0}]}]}],"nodes":[{"mesh":0},{"mesh":0,"weights":[0]},{"mesh":0,"weights":[-0.25]},{"mesh":0,"weights":[0.5]}],"scenes":[{"nodes":[0,1,2,3]}],"scene":0}"#;
        let bytes: Vec<_> = [0., 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let a = GltfAsset3D::resolve(doc, |_| Some(&bytes)).unwrap().0;
        let x = |i: usize| a.meshes[a.nodes[i].mesh.unwrap()][0].positions[1][0];
        assert_eq!([x(0), x(1), x(2), x(3)], [1.5, 1., 0.75, 1.5]);
        assert_eq!(a.nodes[0].mesh, a.nodes[3].mesh);
        assert_eq!(a.bounds.1.x, 1.5);
        let bad = std::str::from_utf8(doc)
            .unwrap()
            .replace("[0.5]", "[0.5,1]");
        assert!(GltfAsset3D::resolve(bad.as_bytes(), |_| Some(&bytes)).is_err());
    }
}
