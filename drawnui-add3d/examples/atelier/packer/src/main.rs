use serde_json::{Value, json};
use std::fs;
fn main() {
    let root = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
    let mut doc: Value =
        serde_json::from_slice(&fs::read(root.join("strap.gltf")).unwrap()).unwrap();
    let src = fs::read(root.join("strap.bin")).unwrap();
    let mut buf = Vec::new();
    let ext = "EXT_meshopt_compression";
    doc["extensionsUsed"] = json!([ext]);
    doc["extensionsRequired"] = json!([ext]);
    let mut size = 0;
    meshoptimizer::encode_vertex_version(0).unwrap();
    for (i, v) in doc["bufferViews"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        let start = v["byteOffset"].as_u64().unwrap() as usize;
        let len = v["byteLength"].as_u64().unwrap() as usize;
        let data = &src[start..start + len];
        while buf.len() % 4 != 0 {
            buf.push(0)
        }
        if i >= 7 {
            v["byteOffset"] = json!(buf.len());
            buf.extend(data);
            continue;
        }
        let stride = [12, 12, 8, 4, 2, 12, 12][i];
        let count = len / stride;
        let mut packed = vec![0; len * 2 + 4096];
        let cap = packed.len();
        let written = if i == 4 {
            let idx: Vec<u32> = data
                .chunks_exact(2)
                .map(|t| u16::from_le_bytes([t[0], t[1]]) as u32)
                .collect();
            meshoptimizer::encode_index_buffer(&mut packed, cap, &idx, count).unwrap()
        } else {
            meshoptimizer::encode_vertex_buffer(&mut packed, cap, data, count, stride).unwrap()
        };
        if i == 4 {
            let mut decoded = vec![0u32; count];
            meshoptimizer::decode_index_buffer(&mut decoded, count, &packed[..written], written)
                .unwrap();
            let original: Vec<u32> = data
                .chunks_exact(2)
                .map(|t| u16::from_le_bytes([t[0], t[1]]) as u32)
                .collect();
            let mut rotated = 0;
            for (a, b) in original.chunks_exact(3).zip(decoded.chunks_exact(3)) {
                if a != b {
                    assert!(b == [a[1], a[2], a[0]] || b == [a[2], a[0], a[1]]);
                    rotated += 1;
                }
            }
            println!(
                "{} triangles, {} cyclic rotations, winding preserved",
                count / 3,
                rotated
            );
        } else {
            let mut decoded = vec![0u8; len];
            meshoptimizer::decode_vertex_buffer(
                &mut decoded,
                count,
                stride,
                &packed[..written],
                written,
            )
            .unwrap();
            assert_eq!(data, decoded);
        }
        v["buffer"] = json!(1);
        size = start + len;
        v["extensions"][ext] = json!({"buffer":0,"byteOffset":buf.len(),"byteLength":written,"count":count,"mode":if i==4{"TRIANGLES"}else{"ATTRIBUTES"},"byteStride":stride});
        buf.extend(&packed[..written]);
    }
    doc["buffers"] = json!([{"uri":"packed.bin","byteLength":buf.len()},{"byteLength":size,"extensions":{"EXT_meshopt_compression":{"fallback":true}}}]);
    doc["extensionsUsed"].as_array_mut().unwrap().push(json!("KHR_texture_basisu"));
    doc["images"].as_array_mut().unwrap().push(json!({"uri":"leather.ktx2","mimeType":"image/ktx2"}));
    doc["textures"][0]["extensions"] = json!({"KHR_texture_basisu":{"source":1}});
    println!("{} -> {}", src.len(), buf.len());
    fs::write(
        root.join("packed.gltf"),
        serde_json::to_vec_pretty(&doc).unwrap(),
    )
    .unwrap();
    fs::write(root.join("packed.bin"), buf).unwrap();
}
