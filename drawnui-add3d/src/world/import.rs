use super::*;
use crate::scene::{OpenGltf, Scene};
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
    /// The file's animations, in its order.
    pub clips: Vec<Clip3D>,
    /// Plays them on this copy: `World3D::animator(id)`. `None` = the file has none.
    pub animator: Option<AnimatorId>,
    pub warnings: Vec<String>,
}
/// A GLB with its meshes, images and clips already unpacked: the slow part of an import, done on
/// any thread while the world draws on.
///
/// ```ignore
/// let car = std::thread::spawn(move || GlbFile3D::read(bytes));
/// // Later, on the world's thread:
/// let models = world.import_file(car.join().unwrap()?, 12)?;
/// ```
pub struct GlbFile3D {
    bytes: Vec<u8>,
    scene: Scene,
}

impl GlbFile3D {
    #[cfg(feature = "net-world")]
    pub(crate) fn parts(self) -> (Vec<u8>, Scene) {
        (self.bytes, self.scene)
    }

    pub fn read(bytes: Vec<u8>) -> Result<Self, String> {
        let scene = Scene::for_world(&bytes)?;
        Ok(Self { bytes, scene })
    }

    /// `read` a step at a time, for the browser, which has no threads: the page goes on between
    /// the steps.
    ///
    /// ```ignore
    /// let mut car = GlbFile3D::open(bytes)?;
    /// // Then every frame, for about 4 ms, until it is there:
    /// if let Some(file) = car.step(4.)? {
    ///     let models = world.import_file(file, 1)?;
    /// }
    /// ```
    pub fn open(bytes: Vec<u8>) -> Result<GlbReading3D, String> {
        let file = OpenGltf::for_world(&bytes)?;
        Ok(GlbReading3D { bytes, images: Vec::with_capacity(file.images()), file: Some(file) })
    }
}

/// A GLB being read a step at a time (`GlbFile3D::open`).
pub struct GlbReading3D {
    bytes: Vec<u8>,
    file: Option<OpenGltf>,
    images: Vec<crate::scene::DecodedImage>,
}

impl GlbReading3D {
    /// Works for about `budget_ms`, at least one picture, or the meshes and clips once all pictures
    /// are there; the file when it is done. `None` after that too.
    // ponytail: a picture is one piece (up to 70 ms for a 1K KTX2 one), as the decoder takes it;
    // read in a web worker if a game loads while the player drives.
    pub fn step(&mut self, budget_ms: f32) -> Result<Option<GlbFile3D>, String> {
        let started = crate::env::now_ms();
        while let Some(file) = self.file.as_ref().filter(|f| self.images.len() < f.images()) {
            self.images.push(file.decode(self.images.len()));
            if (crate::env::now_ms() - started) as f32 >= budget_ms {
                return Ok(None);
            }
        }
        let Some(file) = self.file.take() else { return Ok(None) };
        let scene = file.scene(std::mem::take(&mut self.images))?;
        Ok(Some(GlbFile3D { bytes: std::mem::take(&mut self.bytes), scene }))
    }

    /// Pictures read, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        (self.images.len(), self.file.as_ref().map_or(0, |f| f.images()))
    }
}

impl World3D {
    /// `import_glb_copies` of a file read ahead.
    pub fn import_file(&mut self, file: GlbFile3D, copies: usize) -> Result<Vec<ImportedModel3D>, String> {
        self.import_static(&file.bytes, Some(file.scene), copies, 1_000_000)
    }

    /// Import a self-contained GLB of triangles: opaque, cut out (alpha mask) and see-through
    /// (alpha blend, transmission) materials, occlusion on its own UV set, skins and animations
    /// (`ImportedModel3D::animator`). A second UV set of the file is in `Vertex::attributes[0]`
    /// xy, joints and weights are in `attributes[2]` and `[3]`. A file that cannot be read returns an
    /// error and leaves the world as it was. Geometry, images and materials are shared by the
    /// instances within this import.
    pub fn import_glb(&mut self, bytes: &[u8]) -> Result<ImportedModel3D, String> {
        Ok(self.import_glb_copies(bytes, 1)?.remove(0))
    }
    /// Register multiple independent transforms, tints, poses and clip times while sharing
    /// geometry, images and materials. Each returned root may be hidden separately.
    pub fn import_glb_copies(
        &mut self,
        bytes: &[u8],
        copies: usize,
    ) -> Result<Vec<ImportedModel3D>, String> {
        self.import_static(bytes, None, copies, 1_000_000)
    }
    /// `read`: the scene of `bytes`, when it is read already.
    pub(crate) fn import_static(
        &mut self,
        bytes: &[u8],
        read: Option<Scene>,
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
            ) && !(ext == "KHR_texture_basisu" && super::packed::available())
                && !(ext == "EXT_texture_webp" && crate::basis::WEBP_READ)
            {
                warnings.push(format!("Optional extension {ext} may be ignored"))
            }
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
        let mut s = match read {
            Some(s) => s,
            None => Scene::for_world(bytes)?,
        };
        for (i, skin) in s.skins.iter().enumerate() {
            if skin.joints.is_empty() || skin.joints.iter().any(|&j| !seen[j]) {
                return Err(format!("Skin {i}: joints missing from the scene"));
            }
            if skin.joints.len() > skin::MAX_JOINTS {
                return Err(format!("Skin {i}: {} joints, at most {}", skin.joints.len(), skin::MAX_JOINTS));
            }
            if skin.inverse_bind.len() < skin.joints.len() || skin.inverse_bind.iter().any(|m| !m.is_finite()) {
                return Err(format!("Skin {i}: invalid inverse bind matrices"));
            }
        }
        for a in &s.animations {
            let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
            if !a.channels.iter().all(|c| finite(&c.times) && finite(&c.values)) {
                return Err(format!("Animation {}: invalid keys", a.name));
            }
        }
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
                for (v, (joints, weights)) in geo.vertices.iter_mut().zip(p.joints.iter().zip(&p.weights)) {
                    let sum: f32 = weights.iter().sum();
                    if !sum.is_finite() || weights.iter().any(|w| *w < 0.) {
                        return Err(format!("Node {i}: invalid joint weights"));
                    }
                    // A vertex without weights follows the first joint.
                    let w = if sum > 0. { weights.map(|w| w / sum) } else { [1., 0., 0., 0.] };
                    v.attributes[2] = std::array::from_fn(|k| if weights[k] > 0. { joints[k] } else { 0. });
                    v.attributes[3] = w;
                }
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
                if !p.joints.is_empty() {
                    geo.spheres = Some(skin::joint_spheres(&geo.vertices));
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
                    // Transmission is thin glass here: no refraction, sky and lamps at full strength.
                    m.color.w *= 1. - 0.85 * maps.transmission[0];
                    if maps.transmission[0] > 0. && src.blend {
                        m.thin_glass = true;
                        m.reflectivity = 1.;
                    }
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
                                        match s.packed.remove(&index) {
                                            Some(p) => Texture::packed(p, true),
                                            None => Texture::rgba(*w as i32, *h as i32, std::mem::take(rgba), true),
                                        },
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
        }
        for &(i, ..) in &order {
            let joints = s.nodes[i].skin.map(|k| {
                let skin = &s.skins[k];
                skin.joints.iter().zip(&skin.inverse_bind).map(|(&j, bind)| placed[j] * *bind).collect::<Vec<_>>()
            });
            for (geo, _) in s.nodes[i].mesh.iter().flat_map(|mi| &pending[mi]) {
                let joints = joints.as_ref().filter(|_| geo.spheres.is_some());
                if joints.is_some_and(|j| geo.spheres.as_ref().unwrap().len() > j.len()) {
                    return Err(format!("Node {i}: vertices use joints its skin does not have"));
                }
                for v in &geo.vertices {
                    let at: Vec3 = v.position.into();
                    let at = joints.map_or_else(
                        || placed[i].transform_point3(at),
                        |m| (0..4).map(|k| m[v.attributes[2][k] as usize].transform_point3(at) * v.attributes[3][k]).sum(),
                    );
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
        let binds: Vec<std::rc::Rc<[Mat4]>> = s.skins.iter().map(|k| k.inverse_bind.as_slice().into()).collect();
        let clips: Vec<_> = s.animations.iter().map(|a| Clip3D { name: a.name.clone(), seconds: a.duration }).collect();
        // The copies' clip players share the nodes and keys.
        (s.meshes, s.materials, s.images) = Default::default();
        let s = std::rc::Rc::new(s);
        let mut result = Vec::with_capacity(copies);
        let mut groups = vec![None; seen.len()];
        for _ in 0..copies {
            let root = self.group(None, Mat4::IDENTITY);
            let first_skin = self.skins.len();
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
                        self.node(part).skin = s.nodes[i].skin.map(|k| first_skin + k);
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
            for (skin, bind) in s.skins.iter().zip(&binds) {
                let joints = skin.joints.iter().map(|&j| groups[j].expect("joints checked above")).collect();
                self.skins.push(skin::Skin { joints, inverse_bind: bind.clone() });
            }
            let animator = (!clips.is_empty()).then(|| {
                self.animators.push(Animator3D::new(s.clone(), |i| groups[i]));
                AnimatorId(self.animators.len() - 1)
            });
            result.push(ImportedModel3D {
                root,
                bounds,
                parts,
                clips: clips.clone(),
                animator,
                warnings: warnings.clone(),
            });
        }
        Ok(result)
    }
}
