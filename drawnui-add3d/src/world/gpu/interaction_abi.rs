use super::*;

// SAFETY: caller provides len readable bytes and writable pointer for the
// result. Returned buffer belongs to Host until its next import or disposal.
// All lengths and slots are u32 LE. Matrices use same layout as frame_v1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_import_glb_copies_v1(
    id: u64,
    data: *const u8,
    len: u32,
    copies: u32,
    out: *mut *const u8,
) -> u32 {
    access(id, |h| {
        if h.live.is_some() || len == 0 || len > i32::MAX as u32 || data.is_null() || out.is_null()
        {
            return 0;
        }
        let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
        let mut buf = Vec::new();
        fn string(buf: &mut Vec<u8>, s: &str) {
            buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
        }
        match h.w.import_static(
            bytes,
            copies as usize,
            1_000_000usize.saturating_sub(h.nodes.len()),
        ) {
            Ok(mut models) => {
                for model in &models {
                    h.nodes.push(model.root);
                    h.nodes.extend(model.parts.iter().map(|p| p.node));
                }
                let model = models.swap_remove(0);
                buf.push(1);
                buf.extend_from_slice(&(model.parts.len() as u32).to_le_bytes());
                for p in model.parts {
                    string(&mut buf, &p.name);
                    buf.push(p.material.is_some() as u8);
                    if let Some(s) = p.material {
                        string(&mut buf, &s);
                    }
                    for f in p.local.to_cols_array() {
                        buf.extend_from_slice(&f.to_le_bytes());
                    }
                }
                buf.extend_from_slice(&(model.warnings.len() as u32).to_le_bytes());
                for warning in model.warnings {
                    string(&mut buf, &warning)
                }
            }
            Err(e) => {
                buf.push(0);
                string(&mut buf, &e);
            }
        }
        h.import_info = buf;
        unsafe {
            *out = h.import_info.as_ptr();
        }
        h.import_info.len() as u32
    })
}

// SAFETY: caller supplies writable slots for 2 u32 and 6 floats. No GPU calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_pick_v1(
    id: u64,
    x: f32,
    y: f32,
    aspect: f32,
    ids: *mut [u32; 2],
    values: *mut [f32; 6],
) -> u32 {
    access(id, |h| {
        if h.live.is_some() || ids.is_null() || values.is_null() {
            return 0;
        }
        let Some(hit) = h.w.pick(x, y, aspect) else {
            return 1;
        };
        let Some(slot) = h.nodes.iter().position(|&n| n == hit.node) else {
            return 1;
        };
        unsafe {
            *ids = [slot as u32, hit.triangle as u32];
            *values = [
                hit.point.x,
                hit.point.y,
                hit.point.z,
                hit.uv[0],
                hit.uv[1],
                hit.distance,
            ];
        }
        2
    })
}
