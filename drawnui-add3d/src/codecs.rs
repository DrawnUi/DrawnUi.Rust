//! Shared decoding kernels for native Rust import and optional .NET asset bridge.
pub(super) fn mesh(
    input: &[u8],
    count: usize,
    stride: usize,
    mode: &str,
    filter: &str,
    khr: bool,
) -> Result<Vec<u8>, &'static str> {
    if count == 0
        || stride == 0
        || stride > 256
        || count
            .checked_mul(stride)
            .is_none_or(|n| n > 256 * 1024 * 1024)
    {
        return Err("invalid decoded size");
    }
    let err = |message: &'static str| message;
    if mode == "TRIANGLES" && count % 3 != 0 {
        return Err(err("incomplete triangle"));
    }
    let mut out = vec![0u8; count * stride];
    match mode {
        "ATTRIBUTES" if stride % 4 == 0 => {
            meshoptimizer::decode_vertex_buffer(&mut out, count, stride, input, input.len())
                .map_err(|_| err("attribute data"))?;
            match filter {
                "NONE" => Ok(()),
                "OCTAHEDRAL" if matches!(stride, 4 | 8) => {
                    meshoptimizer::decode_filter_oct(&mut out, count, stride)
                }
                "QUATERNION" if stride == 8 => {
                    meshoptimizer::decode_filter_quat(&mut out, count, stride)
                }
                "COLOR" if khr && matches!(stride, 4 | 8) => {
                    meshoptimizer::decode_filter_color(&mut out, count, stride)
                }
                "EXPONENTIAL" => meshoptimizer::decode_filter_exp(&mut out, count, stride),
                _ => return Err(err("unsupported filter or stride")),
            }
            .map_err(|_| err("filter failed"))?;
        }
        "TRIANGLES" | "INDICES" if matches!(stride, 2 | 4) && filter == "NONE" => {
            let mut indices = vec![0u32; count];
            if mode == "TRIANGLES" {
                meshoptimizer::decode_index_buffer(&mut indices, count, input, input.len())
            } else {
                meshoptimizer::decode_index_sequence(&mut indices, count, input, input.len())
            }
            .map_err(|_| err("index data"))?;
            for (chunk, index) in out.chunks_exact_mut(stride).zip(indices) {
                if stride == 2 && index > 65535 {
                    return Err(err("index exceeds u16"));
                }
                chunk.copy_from_slice(&index.to_le_bytes()[..stride]);
            }
        }
        _ => return Err(err("unsupported mode, stride or filter")),
    }
    Ok(out)
}

#[cfg(feature = "ktx2")]
pub(super) fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if !data.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n") || data.len() < 104 {
        return None;
    }
    let read = |n: usize| u32::from_le_bytes(data[n..n + 4].try_into().unwrap());
    let (w, h) = (read(20), read(24));
    if read(12) != 0
        || read(16) != 1
        || read(28) != 0
        || read(32) != 0
        || read(36) != 1
        || !(4..=8192).contains(&w)
        || !(4..=8192).contains(&h)
        || w % 4 != 0
        || h % 4 != 0
        || read(40) > w.max(h).ilog2() + 1
        || read(44) > 2
    {
        return None;
    }
    let dfd = read(48) as usize;
    let info = data.get(dfd..dfd.checked_add(16)?)?;
    if !matches!((info[12], read(44)), (163, 1) | (166, 0 | 2)) || info[15] & 1 != 0 {
        return None;
    }
    // UASTC level 0 is exactly 16 bytes per 4x4 block.
    if info[12] == 166 && u64::from_le_bytes(data[96..104].try_into().ok()?) != u64::from(w * h) {
        return None;
    }
    let mut meta = read(56) as usize;
    let end = meta.checked_add(read(60) as usize)?;
    if end > data.len() {
        return None;
    }
    while meta < end {
        let len =
            u32::from_le_bytes(data.get(meta..meta.checked_add(4)?)?.try_into().ok()?) as usize;
        meta += 4;
        let entry = data.get(meta..meta.checked_add(len)?)?;
        let n = entry.iter().position(|&b| b == 0)?;
        let value = &entry[n + 1..];
        let value = value.strip_suffix(&[0]).unwrap_or(value);
        match &entry[..n] {
            b"KTXorientation" if value != b"rd" => return None,
            b"KTXswizzle" if value != b"rgba" => return None,
            _ => {}
        }
        meta = meta.checked_add(len.checked_add(3)? & !3)?;
    }
    if meta != end {
        return None;
    }
    Some((w, h))
}

#[cfg(feature = "ktx2")]
fn open(data: &[u8]) -> Option<(basisu::Transcoder<'_>, u32, u32)> {
    let (w, h) = dimensions(data)?;
    let tex = basisu::Transcoder::new(data).ok()?;
    (matches!(tex.source_format(), basisu::SourceFormat::Etc1s | basisu::SourceFormat::UastcLdr) && !tex.is_video()).then_some((tex, w, h))
}

/// Width, height, levels, ETC1S, alpha of a KTX2 picture.
#[cfg(feature = "ktx2")]
pub(super) fn describe(data: &[u8]) -> Option<[u32; 5]> {
    let (tex, w, h) = open(data)?;
    let etc1s = tex.source_format() == basisu::SourceFormat::Etc1s;
    Some([w, h, tex.level_count().max(1), etc1s as u32, tex.has_alpha() as u32])
}

/// Every level of a KTX2 picture, one after another, as `world::packed::Format` numbers them.
/// `out` has exactly their size.
#[cfg(feature = "ktx2")]
pub(super) fn transcode(data: &[u8], target: u32, out: &mut [u8]) -> Option<()> {
    use basisu::TargetFormat::*;
    let target = *[Rgba32, Astc4x4Rgba, Bc7Rgba, Etc2Rgba, Etc1Rgb, Bc1Rgb, Bc3Rgba].get(target as usize)?;
    let (tex, ..) = open(data)?;
    let mut rest = out;
    for level in 0..tex.level_count().max(1) {
        let size = tex.output_size(level, target).ok()?;
        let (now, next) = rest.split_at_mut_checked(size)?;
        tex.transcode_into(level, target, basisu::DecodeFlags::NONE, now).ok()?;
        rest = next;
    }
    rest.is_empty().then_some(())
}

pub(super) fn decode(data: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    #[cfg(not(feature = "ktx2"))]
    {
        let _ = data;
        None
    }
    #[cfg(feature = "ktx2")]
    {
        use basisu::{DecodeFlags, TargetFormat};
        let (tex, w, h) = open(data)?;
        if !tex.supports(TargetFormat::Rgba32)
            || tex.output_size(0, TargetFormat::Rgba32).ok()? != (w * h * 4) as usize
        {
            return None;
        }
        let rgba = tex
            .transcode(0, TargetFormat::Rgba32, DecodeFlags::NONE)
            .ok()?;
        (rgba.len() == (w * h * 4) as usize).then_some((rgba, w, h))
    }
}
