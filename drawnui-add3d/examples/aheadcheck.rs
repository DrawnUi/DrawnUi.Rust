// Changes of weather, time and shadow softness on a still scene of 24 different materials, with
// frame times, for `World3D::prepare_state` and `World3D::specialized_shaders`.
// AHEAD = direct (each change applied at once) | prepared (prepare_state, applied when ready);
// AHEAD_SPEC = 1 turns specialised programs on; AHEAD_OUT = png of the last frame. In the browser
// (examples/ahead) the same names are read from the page address: `?AHEAD=prepared&AHEAD_SPEC=1`.
// Changes at frames 150 (rain: screen reflections, wet surfaces, volumetric fog), 350 (night:
// point lights, bloom, motion blur), 550 (shadow filter of 16 taps); picture at frame 1100.
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Vec3, Vec4};
use std::{cell::Cell, rc::Rc};

const CHANGES: [u32; 3] = [150, 350, 550];
const SHOT: u32 = 1100;

fn change(w: &mut World3D, step: usize, wet: &[MaterialId]) {
    match step {
        0 => {
            w.screen_reflections = Some(ScreenReflections::default());
            w.volumetric_fog = Some(VolumetricFog3D { density: 0.05, start: 0., distance: 10., scale: 2., divisor: 3, ..Default::default() });
            for &id in wet {
                w.material_mut(id).set_wetness(Some((0.8, 0.15, 0.3, 0.5)));
            }
        }
        1 => {
            w.sun_color = Vec3::splat(0.35);
            w.sky_light = Vec3::new(0.03, 0.04, 0.08);
            w.set_point_lights(&[
                PointLight3D { position: Vec3::new(-1.2, 0.6, 0.5), color: Vec3::new(1., 0.7, 0.4), intensity: 4., radius: 3. },
                PointLight3D { position: Vec3::new(1.2, 0.6, -0.5), color: Vec3::new(0.4, 0.6, 1.), intensity: 4., radius: 3. },
            ]);
            w.post_processing = Some(PostProcessing3D { bloom: 0.4, threshold: 0.8, ..Default::default() });
            w.shutter = 0.012;
        }
        _ => w.shadow_samples = Some(16),
    }
}

fn texture(seed: u32, kind: u8) -> Texture {
    let mut s = seed.wrapping_mul(2654435761) | 1;
    let mut px = Vec::with_capacity(64 * 64 * 4);
    for _ in 0..64 * 64 {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        let v = (s & 63) as u8;
        px.extend(match kind {
            0 => [120 + v, 90 + (seed * 37 % 100) as u8, 60 + v, 255],
            1 => [128 + v / 4, 128 - v / 4, 255, 255],
            2 => [255, 100 + v, 40 + v, 255],
            3 => [200 + v / 2, 200 + v / 2, 200 + v / 2, 255],
            _ => [v * 3, v, 0, 255],
        });
    }
    Texture::rgba(64, 64, px, kind == 0)
}

/// A setting: the environment, in the browser the page address.
fn param(key: &str) -> Option<String> {
    #[cfg(target_os = "emscripten")]
    {
        // examples/ahead/src/web.c
        unsafe extern "C" {
            fn ahead_param(key: *const std::ffi::c_char, buf: *mut u8, cap: i32) -> i32;
        }
        let name = std::ffi::CString::new(key).ok()?;
        let mut buf = [0u8; 256];
        // SAFETY: a NUL-terminated key; the call writes at most `cap` bytes into the buffer.
        let n = unsafe { ahead_param(name.as_ptr(), buf.as_mut_ptr(), buf.len() as i32) }.clamp(0, buf.len() as i32 - 1) as usize;
        (n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned())
    }
    #[cfg(not(target_os = "emscripten"))]
    std::env::var(key).ok()
}

fn main() {
    drawnui_add3d::set_log_enabled(true);
    drawnui::run_sized("AheadCheck", 640., 480., || {
        let prepared = param("AHEAD").as_deref() == Some("prepared");
        let spec = param("AHEAD_SPEC").as_deref() == Some("1");
        let out = param("AHEAD_OUT").unwrap_or("aheadcheck.png".into());
        let frames = Rc::new(Cell::new(0u32));
        let count = frames.clone();
        let mut saved = false;
        Box::new(
            Ui::new((), move |_| {
                let mut camera = Camera3D::perspective(45., 0.05, 100.);
                camera.eye = Vec3::new(0., 2.4, 3.6);
                camera.target = Vec3::new(0., 0., -0.2);
                let mut w = World3D::new(camera);
                w.resolution.target_ms = None;
                w.resolution.scale = 1.;
                w.specialized_shaders = spec;
                w.sun_direction = Vec3::new(-0.8, 1., 0.4).normalize();
                w.sun_color = Vec3::splat(2.6);
                w.sky_light = Vec3::splat(0.25);
                w.ground_light = Vec3::splat(0.08);
                w.clear = Vec3::new(0.12, 0.2, 0.32);
                w.shadow = Some(ShadowMap3D { resolution: 1024, span: 6., center: Vec3::ZERO, bias: 0.6 / 1024., normal_bias: 4. / 1024. });
                w.shadow_samples = Some(4);
                let floor = w.material(Material3D { shading: Shading::MetallicRoughness, color: Vec4::new(0.5, 0.5, 0.52, 1.), roughness: 0.6, ..Default::default() });
                let slab = w.mesh(Mesh3D::cuboid(6., 0.05, 6.));
                w.add(None, slab, floor, Mat4::from_translation(Vec3::new(0., -0.05, 0.)));
                let cube = w.mesh(Mesh3D::cuboid(0.36, 0.36, 0.36));
                let ball = w.mesh(Mesh3D::cylinder(0.2, 0.4));
                let mut wet = Vec::new();
                let names = ["baseMap", "normalMap", "metalRoughMap", "aoMap", "emissiveMap"];
                // 24 materials: each a different set of maps, shading and coat, so the specialised
                // programs differ per material.
                for i in 0..24u32 {
                    let shading = [Shading::MetallicRoughness, Shading::Phong, Shading::Lambert][(i % 3) as usize];
                    let mut m = Material3D {
                        shading,
                        color: Vec4::new(0.4 + (i % 4) as f32 * 0.15, 0.5, 0.3 + (i % 5) as f32 * 0.12, 1.),
                        metallic: (i % 2) as f32 * 0.8,
                        roughness: 0.2 + (i % 6) as f32 * 0.12,
                        ..Default::default()
                    };
                    for (k, name) in names.iter().enumerate() {
                        if (i >> k) & 1 == 1 || (k == 0 && i % 7 == 0) {
                            let t = w.texture(texture(i * 5 + k as u32, k as u8));
                            m.textures.insert((*name).into(), t);
                        }
                    }
                    if i % 5 == 1 {
                        m.set_clearcoat(Some((0.8, 0.1)));
                    }
                    let mat = w.material(m);
                    if i % 2 == 0 {
                        wet.push(mat);
                    }
                    let (x, z) = ((i % 6) as f32 * 0.7 - 1.75, (i / 6) as f32 * 0.7 - 1.3);
                    let mesh = if i % 2 == 0 { cube } else { ball };
                    w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(x, 0.2, z)) * Mat4::from_rotation_y(i as f32 * 0.4));
                }
                w.warm_up_shaders();
                let mut frame = 0u32;
                let mut last = std::time::Instant::now();
                let mut pending: Vec<(usize, PreparedState, u32)> = Vec::new();
                let count = count.clone();
                let view = SkiaWorld3D::animated(w, move |w, _| {
                    if w.warming_shaders() {
                        last = std::time::Instant::now();
                        return;
                    }
                    // A still scene: the same picture whatever the frame timing.
                    w.time = 0.;
                    let now = std::time::Instant::now();
                    let ms = now.duration_since(last).as_secs_f32() * 1000.;
                    last = now;
                    if frame > 0 {
                        eprintln!("AheadFrame {frame} {ms:.2}");
                    }
                    if let Some(step) = CHANGES.iter().position(|&f| f == frame) {
                        if prepared {
                            pending.push((step, w.prepare_state(|c| change(c, step, &wet)), frame));
                        } else {
                            change(w, step, &wet);
                            eprintln!("AheadApplied {step} at {frame}");
                        }
                    }
                    pending.retain(|(step, state, asked)| {
                        if !w.is_state_ready(state) {
                            return true;
                        }
                        change(w, *step, &wet);
                        eprintln!("AheadApplied {step} at {frame} ({} frames after asking)", frame - asked);
                        false
                    });
                    frame += 1;
                    count.set(frame);
                })
                .fill();
                SkiaLayout::new().fill().children(view)
            })
            .on_canvas_resized(move |_, _, cx| {
                if !saved {
                    saved = true;
                    shoot(cx, frames.clone(), out.clone());
                }
            }),
        )
    });
}

/// Asks for the next frame's picture until the scene has passed `SHOT`.
fn shoot(cx: &mut Cx<'_>, frames: Rc<Cell<u32>>, out: String) {
    cx.take_screenshot::<()>(move |_, shot, cx| {
        if frames.get() < SHOT {
            return shoot(cx, frames, out);
        }
        let png = shot.encode_png().unwrap();
        // The browser has no files: the picture's checksum stands for it, the page stays.
        #[cfg(target_os = "emscripten")]
        {
            let _ = out;
            let sum = png.iter().fold(0u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
            eprintln!("AheadCheck done {}x{} png {sum:016x}", shot.width, shot.height);
        }
        #[cfg(not(target_os = "emscripten"))]
        {
            std::fs::write(&out, png).unwrap();
            eprintln!("AheadCheck saved {out} {}x{}", shot.width, shot.height);
            std::process::exit(0);
        }
    });
}
