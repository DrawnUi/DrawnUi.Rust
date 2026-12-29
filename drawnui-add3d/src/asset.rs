use super::scene::Scene;
use std::rc::Rc;

/// Decoded glTF resources shared by model viewers and multi-object scenes.
/// Keep this handle to reuse meshes, decoded pixels and clips across controls.
#[derive(Clone)]
pub struct GltfAsset3D(pub(super) Rc<Scene>);

impl GltfAsset3D {
    /// Resolve external buffers and images by exact URI, synchronously.
    /// Embedded resources bypass callback. No network or filesystem access is implied.
    /// Match known names or use preloaded data. Never join untrusted URIs to local paths.
    /// Separate calls can supply different resources for identical documents.
    pub fn resolve<'a>(
        bytes: &[u8],
        mut resource: impl FnMut(&str) -> Option<&'a [u8]>,
    ) -> Result<Self, String> {
        Scene::with_resources(bytes, &mut resource).map(|scene| Self(Rc::new(scene)))
    }
}

// Check ranges before handing slices to gltf-rs, including sparse-only accessors.
pub(super) fn validate_ranges(doc: &gltf::Document) -> Result<(), String> {
    for a in doc.accessors() {
        let check = |view: gltf::buffer::View, offset: usize, count: usize, size: usize| {
            let stride = view.stride().unwrap_or(size);
            let end = count
                .checked_sub(1)
                .and_then(|n| n.checked_mul(stride))
                .and_then(|n| n.checked_add(offset))
                .and_then(|n| n.checked_add(size));
            if stride < size || end.is_none_or(|n| n > view.length()) {
                Err(format!(
                    "glTF accessor {} outside view {}",
                    a.index(),
                    view.index()
                ))
            } else {
                Ok(())
            }
        };
        if let Some(view) = a.view() {
            check(view, a.offset(), a.count(), a.size())?;
        }
        if let Some(sparse) = a.sparse() {
            if sparse.count() > a.count()
                || a.count()
                    .checked_mul(a.size())
                    .is_none_or(|n| n > 256 * 1024 * 1024)
            {
                return Err(format!(
                    "invalid or oversized sparse accessor {}",
                    a.index()
                ));
            }
            let indices = sparse.indices();
            let values = sparse.values();
            check(
                indices.view(),
                indices.offset(),
                sparse.count(),
                indices.index_type().size(),
            )?;
            check(values.view(), values.offset(), sparse.count(), a.size())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const DOC: &[u8] = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"body.bin","byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,1,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0}"#;

    #[test]
    fn rejects_out_of_range_accessor_before_reading_geometry() {
        let bad = std::str::from_utf8(DOC)
            .unwrap()
            .replace(r#""count":3"#, r#""count":4"#);
        let error = GltfAsset3D::resolve(bad.as_bytes(), |_| Some(&[0; 36]))
            .err()
            .unwrap();
        assert!(error.contains("accessor 0 outside view 0"), "{error}");
    }

    #[test]
    fn resources_belong_to_each_asset() {
        let make = |x: f32| {
            let bytes: Vec<_> = [0., 0., 0., x, 0., 0., 0., 1., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect();
            GltfAsset3D::resolve(DOC, |name| (name == "body.bin").then_some(bytes.as_slice()))
                .unwrap()
        };
        let a = make(1.);
        let b = make(2.);
        assert!(Rc::ptr_eq(&a.0, &a.clone().0));
        assert_eq!(a.0.meshes[0][0].positions[1][0], 1.);
        assert_eq!(b.0.meshes[0][0].positions[1][0], 2.);
    }

    #[test]
    fn missing_and_short_resources_report_errors() {
        assert!(
            GltfAsset3D::resolve(DOC, |_| None)
                .err()
                .unwrap()
                .contains("body.bin")
        );
        assert!(
            GltfAsset3D::resolve(DOC, |_| Some(&[0; 12]))
                .err()
                .unwrap()
                .contains("36 bytes")
        );
        let image = br#"{"asset":{"version":"2.0"},"images":[{"uri":"grain.jpg"}]}"#;
        assert!(
            GltfAsset3D::resolve(image, |_| Some(b"broken"))
                .err()
                .unwrap()
                .contains("cannot decode")
        );
        assert!(
            GltfAsset3D::resolve(image, |_| None)
                .err()
                .unwrap()
                .contains("grain.jpg")
        );
    }
    #[test]
    fn sparse_positions_start_at_zero_and_apply_substitutions() {
        let doc = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"s.bin","byteLength":28}],
            "bufferViews":[{"buffer":0,"byteLength":2},{"buffer":0,"byteOffset":4,"byteLength":24}],
            "accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,1,0],
            "sparse":{"count":2,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":1}}}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0}"#;
        let mut bytes = vec![1, 2, 0, 0];
        bytes.extend(
            [2., 0., 0., 0., 1., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        let asset = GltfAsset3D::resolve(doc, |_| Some(bytes.as_slice())).unwrap();
        assert_eq!(
            asset.0.meshes[0][0].positions,
            [[0.; 3], [2., 0., 0.], [0., 1., 0.]]
        );
    }
}
