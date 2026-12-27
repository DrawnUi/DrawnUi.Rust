//! Resolve product finishes before uploading geometry. Runtime draws and picking share UVs.
use super::{GltfAsset3D, scene::Scene};
use gltf::json::Value;
use std::rc::Rc;
const VAR: &str = "KHR_materials_variants";
const TX: &str = "KHR_texture_transform";

impl GltfAsset3D {
    /// Names in author order. Does not decode any images or load external files.
    pub fn variant_names(bytes: &[u8]) -> Result<Vec<String>, String> {
        names(&super::meshopt::parse_images(bytes)?.0)
    }
    /// Resolve a named finish once. Cache assets outside draw loop. Use resolve for default.
    pub fn resolve_variant<'a>(
        bytes: &[u8],
        name: &str,
        mut resource: impl FnMut(&str) -> Option<&'a [u8]>,
    ) -> Result<Self, String> {
        Scene::with_finish(bytes, Some(name), &mut resource).map(|s| Self(Rc::new(s)))
    }
}
fn names(g: &gltf::Gltf) -> Result<Vec<String>, String> {
    let Some(ext) = g.extension_value(VAR) else {
        return Ok(vec![]);
    };
    let mut seen = std::collections::HashSet::new();
    ext["variants"]
        .as_array()
        .ok_or("invalid variants")?
        .iter()
        .map(|item| {
            let s = item["name"].as_str().ok_or("missing variant name")?;
            if !seen.insert(s) {
                return Err(format!("ambiguous variant {s}"));
            }
            Ok(s.to_owned())
        })
        .collect()
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Uv {
    pub set: u32,
    m: [f32; 6],
}
impl Uv {
    pub fn apply(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d, u, v] = self.m;
        [a * x + b * y + u, c * x + d * y + v]
    }
    fn read(set: u32, ext: Option<&Value>) -> Result<Self, String> {
        let Some(e) = ext else {
            return Ok(Self {
                set,
                m: [1., 0., 0., 1., 0., 0.],
            });
        };
        if !e.is_object() {
            return Err("invalid UV transform".into());
        }
        fn num(v: &Value) -> Result<f32, String> {
            v.as_f64()
                .map(|f| f as f32)
                .filter(|v| v.is_finite())
                .ok_or_else(|| "invalid UV component".into())
        }
        let pair = |key: &str, default: f32| -> Result<[f32; 2], String> {
            let Some(v) = e.get(key) else {
                return Ok([default; 2]);
            };
            if v.as_array().map(Vec::len) != Some(2) {
                return Err("expected UV pair".into());
            }
            Ok([num(&v[0])?, num(&v[1])?])
        };
        let [x, y] = pair("scale", 1.)?;
        let [u, v] = pair("offset", 0.)?;
        let (s, c) = e
            .get("rotation")
            .map(num)
            .transpose()?
            .unwrap_or(0.)
            .sin_cos();
        let set = match e.get("texCoord") {
            Some(n) => n
                .as_u64()
                .and_then(|i| i.try_into().ok())
                .ok_or("invalid texCoord")?,
            None => set,
        };
        Ok(Self {
            set,
            m: [x * c, -y * s, x * s, y * c, u, v],
        })
    }
}
pub(super) type Plan = Vec<Vec<(Option<usize>, [Uv; 5])>>;
pub(super) fn plan(g: &gltf::Gltf, name: Option<&str>) -> Result<Plan, String> {
    let list = names(g)?;
    let chosen = name
        .map(|s| {
            list.iter()
                .position(|v| v == s)
                .ok_or_else(|| format!("unknown variant {s}"))
        })
        .transpose()?;
    let coords = g
        .materials()
        .map(|m| {
            let p = m.pbr_metallic_roughness();
            let mut maps = [None; 5];
            macro_rules! map {
                ($slot:expr,$t:expr) => {
                    if let Some(t) = $t {
                        maps[$slot] = Some(Uv::read(t.tex_coord(), t.extension_value(TX))?);
                    }
                };
            }
            map!(0, p.base_color_texture());
            map!(1, m.normal_texture());
            map!(2, p.metallic_roughness_texture());
            map!(3, m.emissive_texture());
            map!(4, m.occlusion_texture());
            Ok(maps)
        })
        .collect::<Vec<Result<[Option<Uv>; 5], String>>>();
    g.meshes()
        .map(|mesh| {
            mesh.primitives()
                .map(|p| {
                    let mut material = p.material().index();
                    if let Some(ext) = p.extension_value(VAR) {
                        let mut assigned = std::collections::HashSet::new();
                        for mapping in ext["mappings"].as_array().ok_or("invalid mappings")? {
                            let index = mapping["material"]
                                .as_u64()
                                .filter(|&i| i < coords.len() as u64)
                                .ok_or("invalid variant material")?
                                as usize;
                            for id in mapping["variants"].as_array().ok_or("missing variants")? {
                                let v = id
                                    .as_u64()
                                    .filter(|&i| i < list.len() as u64)
                                    .ok_or("invalid variant index")?
                                    as usize;
                                if !assigned.insert(v) {
                                    return Err("duplicate variant mapping".into());
                                }
                                if Some(v) == chosen {
                                    material = Some(index)
                                }
                            }
                        }
                    }
                    let coords = material
                        .map(|i| coords[i].clone())
                        .transpose()?
                        .unwrap_or([None; 5]);
                    for uv in coords.iter().flatten() {
                        let Some(attr) = p.get(&gltf::Semantic::TexCoords(uv.set)) else {
                            if uv.set == 0 {
                                continue;
                            }
                            return Err(format!("missing TEXCOORD_{}", uv.set));
                        };
                        if p.get(&gltf::Semantic::Positions)
                            .is_some_and(|pos| pos.count() != attr.count())
                        {
                            return Err("UV count differs from POSITION".into());
                        }
                    }
                    let base = coords[0].unwrap_or(Uv::read(0, None)?);
                    Ok((material, coords.map(|c| c.unwrap_or(base))))
                })
                .collect()
        })
        .collect()
}

#[test]
fn finish_import() {
    let file=br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_materials_variants","KHR_texture_transform"],"extensionsRequired":["KHR_materials_variants","KHR_texture_transform"],"extensions":{"KHR_materials_variants":{"variants":[{"name":"Cobalt"},{"name":"Gold"}]}},"buffers":[{"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAIA/","byteLength":60}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24}],"accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":3,"min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"type":"VEC2","count":3}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0,"images":[{"uri":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFgAI/ScL6WQAAAABJRU5ErkJggg=="}],"textures":[{"source":0}],"materials":[{"name":"Original"},{"name":"Blue","pbrMetallicRoughness":{"baseColorTexture":{"index":0,"extensions":{"KHR_texture_transform":{"texCoord":1,"rotation":1.5707963,"offset":[0.2,0.3],"scale":[0.5,0.25]}}}}}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_1":1},"material":0,"extensions":{"KHR_materials_variants":{"mappings":[{"material":1,"variants":[0]}]}}},{"attributes":{"POSITION":0},"material":0}]}]}"#;
    assert_eq!(
        GltfAsset3D::variant_names(file).unwrap(),
        ["Cobalt", "Gold"]
    );
    let mixed = std::str::from_utf8(file).unwrap().replace(
        r#""name":"Blue""#,
        r#""name":"Blue","normalTexture":{"index":0,"texCoord":1}"#,
    );
    let asset = GltfAsset3D::resolve_variant(mixed.as_bytes(), "Cobalt", |_| None).unwrap();
    let mesh = &asset.0.meshes[0][0];
    assert_eq!(&mesh.map_uvs[0][1][..2], &[1., 0.]);
    assert_eq!(&mesh.map_uvs[0][1][2..], &mesh.uvs[1]);
    let blue = GltfAsset3D::resolve_variant(file, "Cobalt", |_| None).unwrap();
    let original = GltfAsset3D::resolve_variant(file, "Gold", |_| None).unwrap();
    assert_eq!(original.0.meshes[0][0].material, Some(0));
    assert_eq!(blue.0.meshes[0][1].material, Some(0));
    let p = &blue.0.meshes[0][0];
    assert_eq!(p.material, Some(1));
    for (a, b) in p.uvs.iter().zip([[0.2, 0.3], [0.2, 0.8], [-0.05, 0.3]]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5,
            "{a:?}"
        );
    }
    assert!(GltfAsset3D::resolve_variant(file, "unknown", |_| None).is_err());
}
