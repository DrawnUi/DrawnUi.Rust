//! Optional asset-only decoder. Does not link Rust UI, graphics or Skia.
#[path = "../../drawnui-add3d/src/codecs.rs"]
mod codecs;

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
            || len > 256 * 1024 * 1024
            || capacity == 0
            || capacity > 256 * 1024 * 1024
        {
            return 0;
        }
        let data = unsafe { std::slice::from_raw_parts(src, len as usize) };
        let result = match kind {
            0 => codecs::decode(data).map(|x| x.0),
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
