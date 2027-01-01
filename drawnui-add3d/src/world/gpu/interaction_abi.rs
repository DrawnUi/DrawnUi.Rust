use super::*;

// SAFETY: caller provides len readable bytes and writable pointer for the
// result. Returned buffer belongs to Host until its next import or disposal.
// All lengths and slots are u32 LE. Matrices use same layout as frame_v1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_import_glb_copies_v2(
    id: u64,
    data: *const u8,
    len: u32,
    copies: u32,
    out: *mut *const u8,
) -> u32 {
    if len == 0 || len > i32::MAX as u32 || data.is_null() || out.is_null() {
        return 0;
    }
    unsafe { import(id, std::slice::from_raw_parts(data, len as usize), None, copies, out) }
}

/// A GLB read ahead, or why it could not be; the second is one being read in steps.
pub struct GlbRead(Result<crate::world::GlbFile3D, String>, Option<crate::world::GlbReading3D>);

/// Reads a GLB on the calling thread, any one. Never null for valid arguments: ask
/// dui_glb_error_v1, then give it to dui_world_import_file_v1 or dui_glb_free_v1.
///
/// # Safety
/// `data` points at `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glb_read_v1(data: *const u8, len: u32) -> *mut GlbRead {
    if len == 0 || len > i32::MAX as u32 || data.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: as the caller says.
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) }.to_vec();
    let read = std::panic::catch_unwind(|| crate::world::GlbFile3D::read(bytes)).unwrap_or_else(|_| Err("The file could not be read".into()));
    Box::into_raw(Box::new(GlbRead(read, None)))
}

/// dui_glb_read_v1 in steps, for the browser: call dui_glb_step_v1 until it returns 1, then go on
/// as with dui_glb_read_v1.
///
/// # Safety
/// `data` points at `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glb_open_v1(data: *const u8, len: u32) -> *mut GlbRead {
    if len == 0 || len > i32::MAX as u32 || data.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: as the caller says.
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) }.to_vec();
    let file = match std::panic::catch_unwind(|| crate::world::GlbFile3D::open(bytes)) {
        Ok(Ok(reading)) => GlbRead(Err("The file is not read yet".into()), Some(reading)),
        Ok(Err(e)) => GlbRead(Err(e), None),
        Err(_) => GlbRead(Err("The file could not be read".into()), None),
    };
    Box::into_raw(Box::new(file))
}

/// Reads on for about `budget_ms`; 1 = done, well or not (dui_glb_error_v1 tells).
///
/// # Safety
/// `file` comes from dui_glb_open_v1 and is not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glb_step_v1(file: *mut GlbRead, budget_ms: f32) -> u32 {
    // SAFETY: as the caller says.
    let Some(GlbRead(result, reading)) = (unsafe { file.as_mut() }) else { return 1 };
    let Some(open) = reading else { return 1 };
    let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| open.step(budget_ms))).unwrap_or_else(|_| Err("The file could not be read".into()));
    if matches!(step, Ok(None)) {
        return 0;
    }
    *result = step.map(Option::unwrap);
    *reading = None;
    1
}

/// UTF-8 text of why reading failed, owned by `file`; 0 = it did not.
///
/// # Safety
/// `file` comes from dui_glb_read_v1 and is not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glb_error_v1(file: *const GlbRead, out: *mut *const u8) -> u32 {
    // SAFETY: as the caller says.
    match unsafe { file.as_ref() } {
        Some(GlbRead(Err(e), _)) if !out.is_null() => {
            unsafe { *out = e.as_ptr() };
            e.len() as u32
        }
        _ => 0,
    }
}

/// # Safety
/// `file` comes from dui_glb_read_v1 and is used no more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_glb_free_v1(file: *mut GlbRead) {
    if !file.is_null() {
        // SAFETY: as the caller says.
        drop(unsafe { Box::from_raw(file) });
    }
}

/// dui_world_import_glb_copies_v2 of a file read ahead. Takes `file` in every case.
///
/// # Safety
/// `file` comes from dui_glb_read_v1 and is used no more; `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_import_file_v1(id: u64, file: *mut GlbRead, copies: u32, out: *mut *const u8) -> u32 {
    if file.is_null() || out.is_null() {
        return 0;
    }
    // SAFETY: as the caller says.
    let Ok(file) = unsafe { Box::from_raw(file) }.0 else { return 0 };
    let (bytes, scene) = file.parts();
    unsafe { import(id, &bytes, Some(scene), copies, out) }
}

/// KTX2 textures in a library built without them: dui_transcode_v1 of the one that has them.
#[cfg(not(feature = "ktx2"))]
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_transcoder_v1(f: crate::world::packed::external::Transcode) {
    crate::world::packed::external::set(f);
}

/// Pictures: this library decodes none itself, it calls the app's decoder (SkiaSharp), from any thread. Set before
/// the first file or picture is read.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_decoder_v1(f: crate::scene::decoder::Decode) {
    crate::scene::decoder::set(f);
}

/// This library's log lines (a refused shader, always; the rest as `DRAWNUI_ADD3D_LOG` asks) go to the app's own log,
/// from any thread: UTF-8 text and its length.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_log_v1(f: unsafe extern "C" fn(text: *const u8, length: u32)) {
    _ = crate::APP_LOG.set(f);
}

unsafe fn import(id: u64, bytes: &[u8], read: Option<crate::scene::Scene>, copies: u32, out: *mut *const u8) -> u32 {
    let mut read = Some(read);
    access(id, |h| {
        if h.live.is_some() {
            return 0;
        }
        let mut buf = Vec::new();
        fn string(buf: &mut Vec<u8>, s: &str) {
            buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
        }
        match h.w.import_static(
            bytes,
            read.take().flatten(),
            copies as usize,
            1_000_000usize.saturating_sub(h.nodes.len()),
        ) {
            Ok(mut models) => {
                // Copies are numbered one after another, players too.
                let animator = models[0].animator.map_or(-1, |a| a.0 as i32);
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
                    buf.extend_from_slice(&p.material_id.map_or(-1, |m| m.0 as i32).to_le_bytes());
                    for f in p.local.to_cols_array() {
                        buf.extend_from_slice(&f.to_le_bytes());
                    }
                }
                for f in [model.bounds.0, model.bounds.1].iter().flat_map(|v| v.to_array()) {
                    buf.extend_from_slice(&f.to_le_bytes());
                }
                buf.extend_from_slice(&animator.to_le_bytes());
                buf.extend_from_slice(&(model.clips.len() as u32).to_le_bytes());
                for clip in &model.clips {
                    string(&mut buf, &clip.name);
                    buf.extend_from_slice(&clip.seconds.to_le_bytes());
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

/// One frame of time for every clip. Their nodes are placed in the frame call, over its matrices.
#[unsafe(no_mangle)]
pub extern "C" fn dui_world_animate_v1(id: u64, seconds: f32) -> u32 {
    access(id, |h| {
        if h.live.is_some() || !seconds.is_finite() {
            return 0;
        }
        for a in &mut h.w.animators {
            a.tick(seconds);
        }
        1
    })
}

/// Controls one clip player: 0 only reads, 1 play, 2 play once, 3 hold, 4 stop, 5 blend `clip` by
/// `value`, 6 speed, 7 crossfade seconds, 8 playing (0 or 1), 9 clip time, 10 takes the ended clip.
// SAFETY: caller supplies writable storage for 5 floats: the clip that plays (-1 = none), its time,
// whether it moves, the speed, the ended clip of op 10 (-1 = none).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_animator_v1(id: u64, animator: u32, op: u32, clip: u32, value: f32, out: *mut [f32; 5]) -> u32 {
    access(id, |h| {
        if h.live.is_some() || out.is_null() || !value.is_finite() {
            return 0;
        }
        let Some(a) = h.w.animators.get_mut(animator as usize) else { return 0 };
        let clip = clip as usize;
        if matches!(op, 1..=3 | 5) && clip >= a.clips() || op == 7 && value < 0. {
            return 0;
        }
        let mut ended = None;
        match op {
            0 => {}
            1 => a.play(clip),
            2 => a.play_once(clip),
            3 => a.hold(clip),
            4 => a.stop(),
            5 => a.blend(clip, value),
            6 => a.set_speed(value),
            7 => a.set_crossfade(value),
            8 => a.set_playing(value != 0.),
            9 => a.set_time(value),
            10 => ended = a.take_ended(),
            _ => return 0,
        }
        let number = |c: Option<usize>| c.map_or(-1., |c| c as f32);
        let playing = a.playing();
        unsafe {
            *out = [number(playing.map(|p| p.0)), playing.map_or(0., |p| p.1), a.is_playing() as u8 as f32, a.speed(), number(ended)];
        }
        1
    })
}

/// Where a node is in the world, as the last frame placed it.
// SAFETY: caller supplies writable storage for a matrix.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_transform_v1(id: u64, index: u32, out: *mut [f32; 16]) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else { return 0 };
        if out.is_null() {
            return 0;
        }
        unsafe { *out = h.w.world_transform(node).to_cols_array() };
        1
    })
}

/// Changes the material a node draws with: linear RGBA, metallic, roughness. NaN keeps a value.
// SAFETY: caller supplies 6 readable floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_world_material_v1(id: u64, index: u32, values: *const [f32; 6]) -> u32 {
    access(id, |h| {
        let Some(&node) = h.nodes.get(index as usize) else { return 0 };
        let Some((_, mat)) = h.w.node(node).geometry else { return 0 };
        if values.is_null() {
            return 0;
        }
        let v = unsafe { *values };
        if v.iter().any(|x| x.is_infinite() || *x < 0.) {
            return 0;
        }
        let m = h.w.material_mut(mat);
        let keep = |new: f32, old: f32| if new.is_nan() { old } else { new };
        m.color = Vec4::from_array(std::array::from_fn(|i| keep(v[i], m.color[i])));
        m.metallic = keep(v[4], m.metallic);
        m.roughness = keep(v[5], m.roughness);
        1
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
        let surface = h.stretches.iter().find(|s| s.1.contains(&hit.node)).map(|s| s.0);
        let Some(slot) = surface.or_else(|| h.nodes.iter().position(|&n| n == hit.node)) else {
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
