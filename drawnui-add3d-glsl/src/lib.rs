//! The 3D add-on's GL ES 3.0 to Vulkan SPIR-V translator (`drawnui-add3d`'s `vk_glsl`, the same
//! file) as a C library: DrawnUI for .NET draws its 3D programs on Android Vulkan through it, so
//! both engines translate the same text the same way.
//!
//! `dui_glsl_translate` takes the vertex and fragment texts and an optional cache folder, and
//! answers 0 with the program (SPIR-V of both stages, the uniform blocks' layout and the textures'
//! bindings, in `vk_glsl`'s cache format) or 1 with the compiler's message in UTF-8. The answer is
//! freed with `dui_glsl_free`.

#[path = "../../drawnui-add3d/src/render/vk_glsl.rs"]
#[allow(dead_code)]
mod vk_glsl;

use std::path::Path;

/// # Safety
///
/// `vs`, `fs` and `cache` point to `*_len` bytes of UTF-8 (`cache` may be null for no cache);
/// `out` and `out_len` are writable. The bytes written to `*out` belong to the caller, who frees
/// them with `dui_glsl_free(*out, *out_len)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glsl_translate(
    vs: *const u8,
    vs_len: usize,
    fs: *const u8,
    fs_len: usize,
    cache: *const u8,
    cache_len: usize,
    out: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    // SAFETY: as documented above.
    let text = |p: *const u8, n: usize| if p.is_null() { None } else { std::str::from_utf8(unsafe { std::slice::from_raw_parts(p, n) }).ok() };
    let answer = match (text(vs, vs_len), text(fs, fs_len)) {
        (Some(vs), Some(fs)) => {
            let dir = text(cache, cache_len).filter(|d| !d.is_empty()).map(Path::new);
            std::panic::catch_unwind(|| vk_glsl::translate_cached(vs, fs, dir)).unwrap_or_else(|_| Err("the translator failed".into()))
        }
        _ => Err("the shader text is not UTF-8".into()),
    };
    let (code, bytes) = match answer {
        Ok(t) => (0, t.encode()),
        Err(e) => (1, e.into_bytes()),
    };
    let bytes = bytes.into_boxed_slice();
    // SAFETY: the caller's pointers are writable.
    unsafe {
        *out_len = bytes.len();
        *out = Box::into_raw(bytes).cast();
    }
    code
}

/// # Safety
///
/// `p` and `len` are exactly what `dui_glsl_translate` wrote, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glsl_free(p: *mut u8, len: usize) {
    if !p.is_null() {
        // SAFETY: a boxed slice of `len` bytes made by `dui_glsl_translate`.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)) });
    }
}
