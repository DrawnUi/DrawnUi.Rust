//! .NET asset decoders: EXT/KHR meshopt buffers and (feature `ktx2`) KTX2 Basis textures, the same
//! kernels the Rust importer uses. Input comes from outside: every failure returns 0.
use super::codecs;

/// Largest input and output a call accepts.
const LIMIT: u32 = 256 * 1024 * 1024;
/// dui_decode_v1's answer to a KTX2 texture (kind 0) in a library built without `ktx2`. Both
/// library variants export the same names, so an app links against either.
#[cfg(not(feature = "ktx2"))]
pub const NO_KTX2: u32 = 2;

/// # Safety
/// Input and output point to separate pinned slices valid for indicated lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_decode_v1(
    kind: u32,
    src: *const u8,
    len: u32,
    dst: *mut u8,
    capacity: u32,
    stride: u32,
    filter: u32,
    khr: u32,
) -> u32 {
    std::panic::catch_unwind(|| {
        if src.is_null()
            || dst.is_null()
            || len == 0
            || len > LIMIT
            || capacity == 0
            || capacity > LIMIT
        {
            return 0;
        }
        let data = unsafe { std::slice::from_raw_parts(src, len as usize) };
        let result = match kind {
            // Only libraries built with `ktx2` carry the Basis decoder; the others say so.
            #[cfg(feature = "ktx2")]
            0 => codecs::decode(data).map(|x| x.0),
            #[cfg(not(feature = "ktx2"))]
            0 => return NO_KTX2,
            1..=3 if stride != 0 && capacity % stride == 0 => {
                let mode = ["", "ATTRIBUTES", "TRIANGLES", "INDICES"][kind as usize];
                let Some(filter) = ["NONE", "OCTAHEDRAL", "QUATERNION", "EXPONENTIAL", "COLOR"]
                    .get(filter as usize)
                else {
                    return 0;
                };
                codecs::mesh(
                    data,
                    (capacity / stride) as usize,
                    stride as usize,
                    mode,
                    filter,
                    khr != 0,
                )
                .ok()
            }
            _ => None,
        };
        if let Some(bytes) = result.filter(|v| v.len() == capacity as usize) {
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            }
            return 1;
        }
        0
    })
    .unwrap_or(0)
}

/// Every level of a KTX2 picture in a GPU's block format: 0 RGBA, 1 ASTC 4x4, 2 BC7, 3 ETC2 RGBA,
/// 4 ETC2 RGB, 5 BC1, 6 BC3, one level after another, `capacity` bytes in all. Target u32::MAX
/// writes five u32 instead: width, height, levels, ETC1S, alpha. 1 = done, 0 = refused.
///
/// # Safety
/// Input and output point to separate pinned slices valid for indicated lengths.
#[cfg(feature = "ktx2")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_transcode_v1(src: *const u8, len: u32, target: u32, dst: *mut u8, capacity: u32) -> u32 {
    std::panic::catch_unwind(|| {
        if src.is_null() || dst.is_null() || len == 0 || len > LIMIT || capacity == 0 || capacity > LIMIT {
            return 0;
        }
        // SAFETY: as the caller says.
        let (data, out) = unsafe { (std::slice::from_raw_parts(src, len as usize), std::slice::from_raw_parts_mut(dst, capacity as usize)) };
        let done = if target != u32::MAX {
            codecs::transcode(data, target, out)
        } else if out.len() == 20 {
            codecs::describe(data).map(|info| {
                for (o, v) in out.chunks_exact_mut(4).zip(info) {
                    o.copy_from_slice(&v.to_le_bytes());
                }
            })
        } else {
            None
        };
        done.is_some() as u32
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::dui_decode_v1;

    fn call(kind: u32, src: &[u8], capacity: usize, stride: u32, filter: u32) -> u32 {
        let mut out = vec![0u8; capacity.max(1)];
        unsafe { dui_decode_v1(kind, src.as_ptr(), src.len() as u32, out.as_mut_ptr(), capacity as u32, stride, filter, 1) }
    }

    #[test]
    fn broken_or_oversized_input_returns_0() {
        let noise: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        #[cfg(not(feature = "ktx2"))]
        assert_eq!(call(0, &noise, 1024, 0, 0), super::NO_KTX2);
        for kind in 0..=4 {
            #[cfg(not(feature = "ktx2"))]
            if kind == 0 { continue; }
            for len in [1, 7, 64, 4096] {
                for filter in [0, 1, 2, 3, 4, 9] {
                    assert_eq!(call(kind, &noise[..len], 1024, 8, filter), 0, "kind {kind} len {len} filter {filter}");
                }
            }
        }
        // Stride that does not divide the output, zero sizes, null pointers, over the limit.
        assert_eq!(call(1, &noise, 1000, 12, 0), 0);
        assert_eq!(call(1, &noise, 0, 4, 0), 0);
        assert_eq!(unsafe { dui_decode_v1(1, std::ptr::null(), 4, [0u8; 4].as_mut_ptr(), 4, 4, 0, 1) }, 0);
        let mut one = [0u8; 4];
        assert_eq!(unsafe { dui_decode_v1(1, noise.as_ptr(), 4, one.as_mut_ptr(), super::LIMIT + 4, 4, 0, 1) }, 0);
        // A KTX2 header that claims a huge image is refused before any decode.
        let mut ktx = b"\xabKTX 20\xbb\r\n\x1a\n".to_vec();
        ktx.resize(256, 0);
        ktx[20..24].copy_from_slice(&65536u32.to_le_bytes());
        ktx[24..28].copy_from_slice(&65536u32.to_le_bytes());
        #[cfg(feature = "ktx2")]
        assert_eq!(call(0, &ktx, 4096, 0, 0), 0);
    }
}
