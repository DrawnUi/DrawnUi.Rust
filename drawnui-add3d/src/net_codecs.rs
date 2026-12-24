//! .NET asset decoders: EXT/KHR meshopt buffers and (feature `ktx2`) KTX2 Basis textures, the same
//! kernels the Rust importer uses. Input comes from outside: every failure returns 0.
use super::codecs;

/// Largest input and output a call accepts.
const LIMIT: u32 = 256 * 1024 * 1024;
/// dui_decode_v1's answer to a KTX2 texture (kind 0): decode it with dui_decode_ktx2_v1, which
/// only libraries built with the `ktx2` feature have.
pub const KTX2_ELSEWHERE: u32 = 2;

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
            // KTX2 lives in its own export, so a library or app without it links no Basis decoder.
            0 => return KTX2_ELSEWHERE,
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

/// KTX2 (Basis ETC1S / UASTC LDR, level 0) to RGBA8, `capacity` = width * height * 4. 1 on
/// success, 0 for anything else.
///
/// # Safety
/// Input and output point to separate pinned slices valid for indicated lengths.
#[cfg(feature = "ktx2")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_decode_ktx2_v1(src: *const u8, len: u32, dst: *mut u8, capacity: u32) -> u32 {
    std::panic::catch_unwind(|| {
        if src.is_null() || dst.is_null() || len == 0 || len > LIMIT || capacity == 0 || capacity > LIMIT {
            return 0;
        }
        let data = unsafe { std::slice::from_raw_parts(src, len as usize) };
        match codecs::decode(data) {
            Some((rgba, _, _)) if rgba.len() == capacity as usize => {
                unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr(), dst, rgba.len()) };
                1
            }
            _ => 0,
        }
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
        assert_eq!(call(0, &noise, 1024, 0, 0), super::KTX2_ELSEWHERE);
        for kind in 1..=4 {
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
        {
            let ktx2 = |src: &[u8], capacity: usize| {
                let mut out = vec![0u8; capacity.max(1)];
                unsafe { super::dui_decode_ktx2_v1(src.as_ptr(), src.len() as u32, out.as_mut_ptr(), capacity as u32) }
            };
            assert_eq!(ktx2(&ktx, 4096), 0);
            for len in [1, 64, 4096] {
                assert_eq!(ktx2(&noise[..len], 4096), 0);
            }
        }
    }
}
