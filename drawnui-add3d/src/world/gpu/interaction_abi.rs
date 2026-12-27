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
