use super::*;
use crate::scene::Scene;
use std::collections::BTreeMap;

/// A named primitive or transform group. Indices, not names, are unique.
#[derive(Debug)]
pub struct ImportedPart3D {
    pub node: NodeId,
    pub name: String,
    pub material: Option<String>,
    /// The material this part draws with, for `World3D::material_mut`. Parts (and copies) that
    /// share a material in the file give the same id: a change shows on all of them.
    pub material_id: Option<MaterialId>,
    pub local: Mat4,
}
#[derive(Debug)]
pub struct ImportedModel3D {
    pub root: NodeId,
    /// Lowest and highest corner of the model in its own space (as `root` holds it, parts where
    /// the file puts them).
    pub bounds: (Vec3, Vec3),
    pub parts: Vec<ImportedPart3D>,
    pub warnings: Vec<String>,
}
impl World3D {
    /// Import a self-contained static GLB of triangles: opaque, cut out (alpha mask) and
    /// see-through (alpha blend, transmission) materials, occlusion on its own UV set. A second
    /// UV set of the file is in `Vertex::attributes[0]` xy. A file that cannot be read returns an
    /// error and leaves the world as it was. Geometry, images and materials are shared by the
    /// instances within this import.
    pub fn import_glb(&mut self, bytes: &[u8]) -> Result<ImportedModel3D, String> {
        Ok(self.import_glb_copies(bytes, 1)?.remove(0))
    }
    /// Register multiple independent transforms and tints while sharing geometry,
    /// images and materials. Each returned root may be hidden separately.
    pub fn import_glb_copies(
        &mut self,
        bytes: &[u8],
        copies: usize,
    ) -> Result<Vec<ImportedModel3D>, String> {
        self.import_static(bytes, copies, 1_000_000)
    }
    pub(crate) fn import_static(
        &mut self,
        bytes: &[u8],
        copies: usize,
        limit: usize,
    ) -> Result<Vec<ImportedModel3D>, String> {
        if self.list_all || !bytes.starts_with(b"glTF") {
            return Err("Expected GLB in a live world".into());
        }
        // Refuses required extensions neither gltf nor this crate reads.
        let glb = crate::meshopt::parse_images(bytes)?.0;
        if glb.buffers().any(|b|matches!(b.source(),gltf::buffer::Source::Uri(s) if !s.starts_with("data:"))) ||
            glb.images().any(|i| matches!(i.source(),gltf::image::Source::Uri{uri,..} if !uri.starts_with("data:"))){
            return Err("Embed buffers and images in GLB before import".into());
        }
        let mut warnings = Vec::new();
        if glb.samplers().any(|s| {
            s.wrap_s() != gltf::texture::WrappingMode::Repeat
                || s.wrap_t() != gltf::texture::WrappingMode::Repeat
        }) {
            warnings.push("World textures use repeat wrapping".into());
        }
        for ext in glb.extensions_used() {
            if !matches!(
                ext,
                "KHR_materials_unlit"
                    | "KHR_materials_emissive_strength"
                    | "KHR_texture_transform"
                    | "KHR_materials_clearcoat"
                    | "KHR_materials_transmission"
                    | "KHR_materials_ior"
                    | "KHR_materials_volume"
                    | "EXT_meshopt_compression"
                    | "KHR_meshopt_compression"
            ) {
                warnings.push(format!("Optional extension {ext} may be ignored"))
            }
        }
        if glb.animations().len() != 0 || glb.skins().len() != 0 {
            return Err("Static GLB only. Use model viewer for animations or skins".into());
        }
        let scene = glb
            .default_scene()
            .or_else(|| glb.scenes().next())
            .ok_or("No scene")?;
        let mut stack: Vec<_> = scene.nodes().map(|n| (n, None)).collect();
        let mut seen = vec![false; glb.nodes().len()];
        let mut order = Vec::new();
        let mut size = 1usize;
        while let Some((node, parent)) = stack.pop() {
            let i = node.index();
            if std::mem::replace(&mut seen[i], true) {
                return Err("Cyclic or repeated scene node".into());
            }
            stack.extend(node.children().map(|child| (child, Some(i))));
            let local = Mat4::from_cols_array_2d(&node.transform().matrix());
            if !local.is_finite() {
                return Err("Invalid node transform".into());
            }
            if let Some(mesh) = node.mesh() {
                for p in mesh.primitives() {
                    if p.mode() != gltf::mesh::Mode::Triangles {
                        return Err(format!("Node {i}: expected triangles"));
                    }
                    if p.morph_targets().next().is_some() {
                        warnings.push(format!("Node {i}: morph targets stay at rest"))
                    }
                    if p.get(&gltf::Semantic::Normals).is_none() {
                        warnings.push(format!(
                            "Node {i}: missing normals, generated flat face normals"
                        ))
                    }
                    size += 1;
                }
            }
            size += 1;
            order.push((i, parent, local));
        }
        if size == order.len() + 1 || copies == 0 || size > limit / copies {
            return Err("No geometry or world capacity exceeded".into());
        }
        let mut s = Scene::for_world(bytes)?;
        let mut pending = BTreeMap::new();
        let mut pixels = BTreeMap::new();
        // One per file material (and per UV set of its occlusion map), whatever parts use it.
        let mut looks = BTreeMap::new();
        for &(i, _, _) in &order {
            let Some(mi) = s.nodes[i].mesh else { continue };
            if pending.contains_key(&mi) {
                continue;
            }
            let mut prims = vec![];
            if s.meshes[mi].len() != glb.meshes().nth(mi).unwrap().primitives().len() {
                return Err("Missing primitive positions".into());
            }
            for (p, source) in std::mem::take(&mut s.meshes[mi])
                .into_iter()
                .zip(glb.meshes().nth(mi).unwrap().primitives())
            {
                // Occlusion has an UV set of its own in the shader, every other map shares one.
                let base = |v: usize| p.uvs[v];
                let differs = |pair: usize, at: usize| {
                    p.map_uvs[pair].iter().enumerate().any(|(v, m)| [m[at], m[at + 1]] != base(v))
                };
                if differs(0, 0) || differs(0, 2) || differs(1, 0) {
                    warnings.push(format!(
                        "Node {i}: normal, roughness and emissive maps use the base map's UVs"
                    ));
                }
                let occlusion_uv2 = differs(1, 2);
                let second: Vec<[f32; 2]> = if occlusion_uv2 {
                    p.map_uvs[1].iter().map(|m| [m[2], m[3]]).collect()
                } else {
                    p.uv2
                };
                let mesh = Mesh3D::from_indexed(p.positions, p.normals, p.uvs, p.indices)?;
                let mut geo = mesh.into_world();
                for (v, c) in geo.vertices.iter_mut().zip(&p.colors) {
                    v.color = *c
                }
                for (v, [x, y]) in geo.vertices.iter_mut().zip(second) {
                    v.attributes[0] = [x, y, 0., 0.]
                }
                if source.get(&gltf::Semantic::Normals).is_none() {
                    // glTF calls for flat faces. Split shared corners after index validation,
                    // preserving triangle order, vertex colors and texture coordinates.
                    let mut vertices = Vec::new();
                    vertices
                        .try_reserve_exact(geo.indices.len())
                        .map_err(|_| "Insufficient memory for flat normals")?;
                    for face in geo.indices.chunks_exact_mut(3) {
                        let [a, b, c] =
                            [0, 1, 2].map(|i| Vec3::from(geo.vertices[face[i] as usize].position));
                        let normal = (b - a).cross(c - a).normalize_or_zero().to_array();
                        for index in face {
                            let mut v = geo.vertices[*index as usize];
                            v.normal = normal;
                            *index = vertices.len() as u32;
                            vertices.push(v);
                        }
                    }
                    geo.vertices = vertices;
                }
                let look = (p.material, occlusion_uv2);
                prims.push((geo, look));
                if looks.contains_key(&look) {
                    continue;
                }
                let mut m = Material3D::default();
                m.occlusion_uv2 = occlusion_uv2;
                m.srgb_maps = true;
                m.shading = Shading::MetallicRoughness;
                m.metallic = 1.;
                m.roughness = 1.;
                let mut name = String::new();
                if let Some(j) = p.material {
                    let src = &s.materials[j];
                    let maps = &src.maps;
                    name = src.name.clone();
                    m.color = Vec4::from(src.color);
                    // ponytail: transmission shows as plain alpha; thin glass with full highlights
                    // replaces it (ADD3D-SPEC A2).
                    m.color.w *= 1. - 0.85 * maps.transmission[0];
                    if src.blend {
                        m.blend = Blend::Alpha;
                        m.depth_write = false;
                    } else if let Some(cutoff) = src.mask {
                        m.alpha_cutoff = cutoff;
                    } else {
                        m.color.w = 1.;
                    }
                    m.metallic = maps.metallic;
                    m.roughness = src.roughness;
                    m.emissive = Vec3::from(maps.emissive);
                    m.double_sided = src.double_sided;
                    m.clearcoat = maps.clearcoat;
                    if maps.unlit {
                        m.shading = Shading::Unlit
                    }
                    if maps.normal.is_some_and(|(_, scale)| scale != 1.)
                        || maps.occlusion.is_some_and(|(_, strength)| strength != 1.)
                    {
                        warnings.push(format!(
                            "{name}: normal and occlusion strengths use world defaults"
                        ));
                    }
                    for (key, index) in [
                        ("baseMap", src.texture),
                        ("metalRoughMap", maps.metal_rough),
                        ("normalMap", maps.normal.map(|a| a.0)),
                        ("emissiveMap", maps.emissive_map),
                        ("aoMap", maps.occlusion.map(|a| a.0)),
                    ] {
                        if let Some(index) = index {
                            let (rgba, w, h) = s.images.get_mut(index).ok_or("Missing image")?;
                            let next = TextureId(self.textures.len() + pixels.len());
                            let id = pixels
                                .entry(index)
                                .or_insert_with(|| {
                                    (
                                        next,
                                        Texture::rgba(
                                            *w as i32,
                                            *h as i32,
                                            std::mem::take(rgba),
                                            true,
                                        ),
                                    )
                                })
                                .0;
                            m.textures.insert(key.into(), id);
                            let cut = m.alpha_cutoff / m.color.w;
                            if key == "baseMap" && cut > 0. && cut <= 1. {
                                // Cutouts keep their share of solid pixels in the distance.
                                let (id, t) = pixels.remove(&index).ok_or("Missing image")?;
                                pixels.insert(index, (id, t.with_alpha_coverage(cut)));
                            }
                        }
                    }
                }
                looks.insert(look, (m, name));
            }
            pending.insert(mi, prims);
        }
        let mut bounds = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let mut placed = vec![Mat4::IDENTITY; seen.len()];
        for &(i, parent, local) in &order {
            placed[i] = parent.map_or(Mat4::IDENTITY, |j: usize| placed[j]) * local;
            for (geo, _) in s.nodes[i].mesh.iter().flat_map(|mi| &pending[mi]) {
                for v in &geo.vertices {
                    let at = placed[i].transform_point3(v.position.into());
                    bounds = (bounds.0.min(at), bounds.1.max(at));
                }
            }
        }
        if !(bounds.0.is_finite() && bounds.1.is_finite()) {
            return Err("Invalid vertex positions".into());
        }
        let mut textures: Vec<_> = pixels.into_values().collect();
        textures.sort_by_key(|x| x.0);
        for (_, t) in textures {
            self.texture(t);
        }
        let looks: BTreeMap<_, _> = looks
            .into_iter()
            .map(|(look, (m, name))| (look, (m.blend == Blend::Opaque, self.material(m), name)))
            .collect();
        let mut resources = BTreeMap::new();
        for (mi, prims) in pending {
            let mut ids = vec![];
            for (geo, look) in prims {
                let id = MeshId(self.meshes.len());
                self.meshes.push(geo);
                ids.push((id, &looks[&look]))
            }
            resources.insert(mi, ids);
        }
        let mut result = Vec::with_capacity(copies);
        let mut groups = vec![None; seen.len()];
        for _ in 0..copies {
            let root = self.group(None, Mat4::IDENTITY);
            let mut parts = Vec::with_capacity(size - 1);
            for &(i, parent, local) in &order {
                let node = self.group(Some(parent.and_then(|j| groups[j]).unwrap_or(root)), local);
                groups[i] = Some(node);
                let name = s.nodes[i].name.clone();
                parts.push(ImportedPart3D {
                    node,
                    name: name.clone(),
                    material: None,
                    material_id: None,
                    local,
                });
                if let Some(mi) = s.nodes[i].mesh {
                    for (mesh, (solid, mat, material)) in &resources[&mi] {
                        let part = self.add(Some(node), *mesh, *mat, Mat4::IDENTITY);
                        self.node(part).casts_shadow = *solid;
                        parts.push(ImportedPart3D {
                            node: part,
                            name: name.clone(),
                            material: Some(material.clone()),
                            material_id: Some(*mat),
                            local: Mat4::IDENTITY,
                        });
                    }
                }
            }
            result.push(ImportedModel3D {
                root,
                bounds,
                parts,
                warnings: warnings.clone(),
            });
        }
        Ok(result)
    }
}
