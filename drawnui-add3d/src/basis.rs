//! KHR_texture_basisu and EXT_texture_webp. Route image sources before core glTF validation.
//! Optional transcoder expands level 0 to ordinary unpremultiplied RGBA8.
const EXT: &str = "KHR_texture_basisu";
const WEBP: &str = "EXT_texture_webp";

/// The picture decoder of this build reads WebP: SkiaSharp's in .NET apps does.
pub(super) const WEBP_READ: bool = cfg!(feature = "net-world");

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ImageKind {
    Normal,
    Unused,
    Basis,
}

pub(super) fn select(root: &mut gltf::json::Root) -> Result<Vec<ImageKind>, String> {
    let required = root.extensions_required.iter().any(|name| name == EXT);
    if required && !super::world::packed::available() {
        #[cfg(feature = "net-world")]
        return Err("This model's pictures are KTX2. Add the NuGet package DrawnUi.Add3d.Ktx2.".into());
        #[cfg(not(feature = "net-world"))]
        return Err(format!("{EXT} requires drawnui-add3d feature ktx2"));
    }
    let mut plan = vec![ImageKind::Normal; root.images.len()];
    for (i, texture) in root.textures.iter_mut().enumerate() {
        let source = |name: &str| match texture.extensions.as_ref().and_then(|e| e.others.get(name)) {
            None => Ok(None),
            Some(extension) => extension
                .get("source")
                .and_then(|v| v.as_u64())
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| (n as usize) < plan.len())
                .map(Some)
                .ok_or_else(|| format!("{name} texture {i} has invalid image source")),
        };
        let (basis, webp) = (source(EXT)?, source(WEBP)?);
        if basis.is_none() && webp.is_none() {
            continue;
        }
        let core = texture.source.value();
        if core != u32::MAX as usize && core >= plan.len() {
            return Err(format!("invalid fallback source for texture {i}"));
        }
        let pick = match (basis, webp) {
            (Some(n), _) if super::world::packed::available() => Some((n, ImageKind::Basis)),
            (_, Some(n)) if WEBP_READ => Some((n, ImageKind::Normal)),
            _ => None,
        };
        for other in [Some(core as u32), basis, webp].into_iter().flatten() {
            if let Some(slot) = plan.get_mut(other as usize).filter(|slot| **slot != ImageKind::Basis) {
                *slot = ImageKind::Unused;
            }
        }
        if let Some((n, kind)) = pick {
            texture.source = gltf::json::Index::new(n);
            plan[n as usize] = kind;
        }
    }
    // Another texture can still use a skipped fallback. Keep original image indices stable.
    for t in &root.textures {
        if let Some(slot @ ImageKind::Unused) = plan.get_mut(t.source.value()) {
            *slot = ImageKind::Normal;
        }
    }
    root.extensions_required.retain(|s| s != EXT && !(WEBP_READ && s == WEBP));
    Ok(plan)
}

pub(super) use super::codecs::decode;

pub(super) fn charge(data: &[u8], remaining: &mut usize, share: u32) -> Result<(), String> {
    if let Some([w, h, ..]) = super::world::packed::describe(data) {
        *remaining = remaining
            .checked_sub((w * h * 4 / share) as usize)
            .ok_or("KTX2 decoded image budget exceeded")?;
        return Ok(());
    }
    Err(format!("invalid or unsupported {EXT} image"))
}

#[cfg(test)]
mod tests {
    use super::super::asset::GltfAsset3D;
    const OPTIONAL: &[u8] = br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_texture_basisu"],"images":[{"uri":"core.jpg"},{"uri":"test.ktx2","mimeType":"image/ktx2"}],"textures":[{"source":0,"extensions":{"KHR_texture_basisu":{"source":1}}}]}"#;
    const TINY: &[u8] = include_bytes!("../examples/atelier/test-uastc.ktx2");

    #[test]
    fn optional_extension_fetches_only_selected_image() {
        let mut calls = Vec::new();
        let result = GltfAsset3D::resolve(OPTIONAL, |uri| {
            calls.push(uri.to_owned());
            (uri == "test.ktx2").then_some(TINY)
        });
        if cfg!(feature = "ktx2") {
            assert_eq!(calls, ["test.ktx2"]);
            assert_eq!(result.unwrap().0.images[1].1, 8);
        } else {
            assert_eq!(calls, ["core.jpg"]);
            assert!(result.err().unwrap().contains("core.jpg"));
        }
    }

    #[test]
    fn webp_is_taken_where_it_can_be_read() {
        const DOC: &str = r#"{"asset":{"version":"2.0"},"extensionsUsed":["EXT_texture_webp"],"images":[{"uri":"core.jpg"},{"uri":"test.webp","mimeType":"image/webp"}],"textures":[{"source":0,"extensions":{"EXT_texture_webp":{"source":1}}}]}"#;
        let mut calls = Vec::new();
        let _ = GltfAsset3D::resolve(DOC.as_bytes(), |uri| {
            calls.push(uri.to_owned());
            None
        });
        assert_eq!(calls, [if super::WEBP_READ { "test.webp" } else { "core.jpg" }]);
        // Without a fallback only the WebP is there.
        let only = r#"{"asset":{"version":"2.0"},"extensionsUsed":["EXT_texture_webp"],"extensionsRequired":["EXT_texture_webp"],"images":[{"uri":"test.webp","mimeType":"image/webp"}],"textures":[{"extensions":{"EXT_texture_webp":{"source":0}}}]}"#;
        let error = GltfAsset3D::resolve(only.as_bytes(), |_| None).err().unwrap();
        assert!(error.contains(if super::WEBP_READ { "test.webp" } else { "EXT_texture_webp" }), "{error}");
    }

    #[test]
    fn required_extension_resolves_without_core_source() {
        let doc=br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_texture_basisu"],"extensionsRequired":["KHR_texture_basisu"],"images":[{"uri":"test.ktx2","mimeType":"image/ktx2"}],"textures":[{"extensions":{"KHR_texture_basisu":{"source":0}}}]}"#;
        let result = GltfAsset3D::resolve(doc, |_| Some(TINY));
        if cfg!(feature = "ktx2") {
            assert_eq!(result.unwrap().0.images[0].0.len(), 256);
        } else {
            assert!(result.err().unwrap().to_lowercase().contains("ktx2"));
        }
    }

    #[cfg(feature = "ktx2")]
    #[test]
    fn reference_rgba_for_etc1s_and_uastc_zstd() {
        // FNV-1a over RGBA32 from Basis Universal WASM KTX2File transcoder, format 13.
        for (bytes, expected) in [
            (TINY, 2204139038u32),
            (
                &include_bytes!("../examples/atelier/leather.ktx2")[..],
                2782787438,
            ),
        ] {
            let (pixels, w, h) = super::decode(bytes).unwrap();
            assert_eq!(pixels.len(), (w * h * 4) as usize);
            assert_eq!(
                pixels
                    .iter()
                    .fold(2166136261u32, |s, &v| (s ^ v as u32).wrapping_mul(16777619)),
                expected
            );
        }
    }

    #[cfg(feature = "ktx2")]
    #[test]
    fn rejects_truncation_bad_shape_and_over_budget() {
        for end in 0..TINY.len() {
            assert!(super::decode(&TINY[..end]).is_none());
        }
        for (offset, value) in [
            (20, 16384u32),
            (24, 0),
            (32, 1),
            (36, 6),
            (48, u32::MAX),
            (96, u32::MAX),
        ] {
            let mut bad = TINY.to_vec();
            bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(super::decode(&bad).is_none());
        }
        let mut budget = 255;
        assert!(super::charge(TINY, &mut budget, 1).is_err());
        assert_eq!(budget, 255);
    }
}
