//! EXT_meshopt_compression and KHR_meshopt_compression. Decode before glTF readers consume ordinary buffer views.
const KHR: &str = "KHR_meshopt_compression";
const EXT: &str = "EXT_meshopt_compression";
// Bound additional storage from compressed, untrusted documents.
const MAX_EXPANSION: usize = 256 * 1024 * 1024;

#[cfg(test)]
fn parse(bytes: &[u8]) -> Result<gltf::Gltf, String> {
    parse_images(bytes).map(|p| p.0)
}

pub(super) fn parse_images(
    bytes: &[u8],
) -> Result<(gltf::Gltf, Vec<super::basis::ImageKind>), String> {
    let mut file = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| e.to_string())?;
    let mut root = file.document.into_json();
    // Extensions gltf-rs doesn't recognize but this crate reads itself. Validate all core fields
    // and other requirements.
    const OWN: [&str; 7] = ["KHR_materials_variants", "KHR_texture_transform", "KHR_materials_clearcoat", "KHR_materials_anisotropy",
        "KHR_materials_transmission", "KHR_materials_ior", "KHR_materials_volume"];
    root.extensions_required.retain(|ext| ext != EXT && ext != KHR && !OWN.contains(&ext.as_str()));
    let plan = super::basis::select(&mut root)?;
    file.document = gltf::Document::from_json(root).map_err(|e| e.to_string())?;
    Ok((file, plan))
}

pub(super) fn placeholder(doc: &gltf::Document, b: &gltf::Buffer) -> bool {
    if !doc.extensions_used().any(|s| s == EXT || s == KHR) {
        return false;
    }
    let mut used = false;
    for view in doc.views() {
        if view.buffer().index() == b.index() {
            if view.extension_value(EXT).is_none() && view.extension_value(KHR).is_none() {
                return false;
            }
            used = true;
        }
        if [EXT, KHR].iter().any(|name| {
            view.extension_value(name)
                .and_then(|e| e["buffer"].as_u64())
                == Some(b.index() as u64)
        }) {
            return false;
        }
    }
    used
}

pub(super) fn expand(doc: &gltf::Document, buffers: &mut [Vec<u8>]) -> Result<(), String> {
    let mut budget = MAX_EXPANSION;
    for view in doc.views() {
        let (name, ext) = match (view.extension_value(KHR), view.extension_value(EXT)) {
            (Some(_), Some(_)) => return Err(format!("ambiguous meshopt view {}", view.index())),
            (Some(e), None) => (KHR, e),
            (None, Some(e)) => (EXT, e),
            (None, None) => continue,
        };
        let err = |why: &str| format!("{name} view {}: {why}", view.index());
        let number = |key: &str| {
            ext[key]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| err(key))
        };
        let start = if ext.get("byteOffset").is_some() {
            number("byteOffset")?
        } else {
            0
        };
        let length = number("byteLength")?;
        let end = start
            .checked_add(length)
            .ok_or_else(|| err("compressed range overflow"))?;
        let stride = number("byteStride")?;
        let count = number("count")?;
        if count == 0
            || stride == 0
            || stride > 256
            || count.checked_mul(stride) != Some(view.length())
            || view.stride().is_some_and(|s| s != stride)
        {
            return Err(err("inconsistent stride or count"));
        }
        let src = number("buffer")?;
        let dst = view.buffer().index();
        let end_dst = view
            .offset()
            .checked_add(view.length())
            .ok_or_else(|| err("decoded range overflow"))?;
        let range = view.offset()..end_dst;
        let total = view.buffer().length();
        if end_dst > total {
            return Err(err("decoded range exceeds buffer"));
        }
        budget = budget
            .checked_sub(view.length())
            .ok_or_else(|| err("decoded size limit"))?;
        if buffers[dst].is_empty() {
            budget = budget
                .checked_sub(total)
                .ok_or_else(|| err("placeholder size limit"))?;
            buffers[dst].resize(total, 0);
        }
        let input = buffers
            .get(src)
            .and_then(|b| b.get(start..end))
            .ok_or_else(|| err("truncated compressed data"))?;
        let mode = ext["mode"].as_str().ok_or_else(|| err("missing mode"))?;
        let filter = match ext.get("filter") {
            Some(f) => f.as_str().ok_or_else(|| err("invalid filter"))?,
            None => "NONE",
        };
        let out = super::codecs::mesh(input, count, stride, mode, filter, name == KHR).map_err(err)?;
        buffers[dst]
            .get_mut(range)
            .ok_or_else(|| err("decoded range exceeds buffer"))?
            .copy_from_slice(&out);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn document(mode: &str, length: usize) -> gltf::Gltf {
        let text = format!(
            r#"{{
            "asset":{{"version":"2.0"}},
            "extensionsUsed":["EXT_meshopt_compression"], "extensionsRequired":["EXT_meshopt_compression"],
            "buffers":[{{"byteLength":{length},"uri":"source.bin"}},{{"byteLength":12}}],
            "bufferViews":[{{"buffer":1,"byteLength":12,"extensions":{{"EXT_meshopt_compression":{{
                "buffer":0,"byteLength":{length},"byteStride":4,"count":3,"mode":"{mode}"}}}}}}]
        }}"#
        );
        parse(text.as_bytes()).unwrap()
    }
    #[test]
    fn restores_index_sequences_and_checks_bounds() {
        let mut raw = vec![0; 128];
        let len = meshoptimizer::encode_index_sequence(&mut raw, 128, &[2u32, 19, 7], 3).unwrap();
        let doc = document("INDICES", len);
        let mut buffers = [raw[..len].to_vec(), vec![]];
        assert!(placeholder(&doc.document, &doc.buffers().nth(1).unwrap()));
        expand(&doc.document, &mut buffers).unwrap();
        assert_eq!(
            buffers[1],
            [2u32, 19, 7]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>()
        );
        buffers[0].pop();
        assert!(expand(&doc.document, &mut buffers).is_err());
    }
    // Generated and decoded independently with meshoptimizer 1.3.0 JS/WASM.
    #[test]
    fn khr_v1_reference_filters() {
        #[rustfmt::skip]
        let cases = [
        ("OCTAHEDRAL", 4, &[161,239,0,253,0,0,254,253,0,0,204,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,127,0,127,0,0][..], &[127,0,0,0,0,127,0,0,0,0,127,102][..]),
        ("QUATERNION", 8, &[161,170,191,0,0,109,0,0,12,0,2,4,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,252,7,0,0][..], &[255,127,0,0,0,0,0,0,0,0,255,127,0,0,0,0,0,0,0,0,205,76,101,102][..]),
        ("EXPONENTIAL", 12, &[161,238,238,238,0,64,15,0,2,2,0,32,31,0,2,2,0,0,47,0,2,2,0,0,0,0,0,0,0,0,0,0,32,0,243,0,64,0,243,0,96,0,243,0,0,0][..], &[0,0,128,63,0,0,0,64,0,0,64,64,0,0,128,64,0,0,160,64,0,0,192,64,0,0,224,64,0,0,0,65,0,0,16,65][..]),
        ("COLOR", 4, &[161,255,0,126,175,0,253,151,0,131,182,0,0,204,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,127,193,128,0][..], &[254,1,0,0,0,254,0,0,1,1,153,204][..]),
        ("COLOR", 8, &[161,255,255,0,1,208,0,6,9,0,2,104,0,13,9,0,3,201,0,22,19,0,0,204,0,0,12,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,4,255,7,1,252,0,8,0,0][..], &[239,255,16,0,0,0,0,0,0,0,239,255,0,0,0,0,16,0,16,0,153,153,204,204][..]),
        ];
        for (filter, stride, compressed, expected) in cases {
            let len = compressed.len();
            let size = 3 * stride;
            let json = format!(
                r#"{{
                "asset":{{"version":"2.0"}},
                "extensionsUsed":["{KHR}"], "extensionsRequired":["{KHR}"],
                "buffers":[{{"byteLength":{len},"uri":"source.bin"}},{{"byteLength":{size}}}],
                "bufferViews":[{{"buffer":1,"byteLength":{size},"extensions":{{"{KHR}":{{
                    "buffer":0,"byteLength":{len},"byteStride":{stride},"count":3,
                    "mode":"ATTRIBUTES","filter":"{filter}"}}}}}}]
            }}"#
            );
            let file = parse(json.as_bytes()).unwrap();
            assert!(placeholder(&file.document, &file.buffers().nth(1).unwrap()));
            let mut data = [compressed.to_vec(), vec![]];
            expand(&file.document, &mut data).unwrap();
            assert_eq!(data[1], expected, "{filter}/{stride}");
            if filter == "COLOR" {
                let legacy = parse(json.replace(KHR, EXT).as_bytes()).unwrap();
                assert!(expand(&legacy.document, &mut data).is_err());
            }
        }
    }
    #[test]
    fn destination_bounds_are_checked() {
        let file = document("INDICES", 12);
        let mut root = file.document.into_json();
        root.buffers[1].byte_length.0 = 4;
        let doc = gltf::Document::from_json_without_validation(root);
        assert!(
            expand(&doc, &mut [vec![0; 12], vec![]])
                .unwrap_err()
                .contains("decoded range")
        );
    }
    #[test]
    fn required_finishes_load() {
        for ext in ["KHR_materials_clearcoat", "KHR_materials_anisotropy"] {
            let doc = format!(r#"{{"asset":{{"version":"2.0"}},"extensionsUsed":["{ext}"],"extensionsRequired":["{ext}"]}}"#);
            assert!(parse(doc.as_bytes()).is_ok(), "{ext}");
        }
    }
    #[test]
    fn unknown_requirements_still_fail_validation() {
        assert!(
            parse(br#"{"asset":{"version":"2.0"},"extensionsRequired":["EXT_not_implemented"]}"#)
                .is_err()
        );
    }
}
