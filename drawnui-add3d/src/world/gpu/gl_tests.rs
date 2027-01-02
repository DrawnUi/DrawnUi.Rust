//! The scenes of `effect_scenes` on this PC's OpenGL driver, in a window nobody sees.
use super::*;
use crate::world::effect_scenes;
use std::ffi::{CString, c_char, c_void};

type Ptr = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct PixelFormat {
    size: u16,
    version: u16,
    flags: u32,
    kind: u8,
    color_bits: u8,
    rest: [u8; 30],
}

#[link(name = "user32")]
unsafe extern "system" {
    #[allow(clippy::too_many_arguments)]
    fn CreateWindowExA(ex: u32, class: *const c_char, name: *const c_char, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Ptr, menu: Ptr, instance: Ptr, param: Ptr) -> Ptr;
    fn DestroyWindow(window: Ptr) -> i32;
    fn GetDC(window: Ptr) -> Ptr;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn ChoosePixelFormat(dc: Ptr, format: *const PixelFormat) -> i32;
    fn SetPixelFormat(dc: Ptr, index: i32, format: *const PixelFormat) -> i32;
}
#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglCreateContext(dc: Ptr) -> Ptr;
    fn wglMakeCurrent(dc: Ptr, context: Ptr) -> i32;
    fn wglDeleteContext(context: Ptr) -> i32;
    fn wglGetProcAddress(name: *const c_char) -> *const c_void;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> Ptr;
    fn GetProcAddress(module: Ptr, name: *const c_char) -> *const c_void;
}

struct Window(Ptr, Ptr);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            wglMakeCurrent(std::ptr::null_mut(), std::ptr::null_mut());
            wglDeleteContext(self.1);
            DestroyWindow(self.0);
        }
    }
}

/// `None` where the machine has no OpenGL 3.3.
fn context() -> Option<(Window, Renderer)> {
    let none = std::ptr::null_mut();
    unsafe {
        let window = CreateWindowExA(0, c"STATIC".as_ptr(), c"".as_ptr(), 0, 0, 0, 16, 16, none, none, none, none);
        let dc = GetDC(window);
        // Draws to a window with OpenGL, double buffered.
        let format = PixelFormat { size: 40, version: 1, flags: 4 | 32 | 1, color_bits: 32, ..Default::default() };
        SetPixelFormat(dc, ChoosePixelFormat(dc, &format), &format);
        let made = wglCreateContext(dc);
        let window = Window(window, made);
        if made.is_null() || wglMakeCurrent(dc, made) == 0 {
            return None;
        }
        let library = GetModuleHandleA(c"opengl32.dll".as_ptr());
        let ctx = Context::from_loader_function(|name| {
            let name = CString::new(name).unwrap();
            let found = wglGetProcAddress(name.as_ptr());
            if (found as isize) > 3 { found } else { GetProcAddress(library, name.as_ptr()) }
        });
        let v = ctx.version();
        if (v.major, v.minor) < (3, 3) {
            return None;
        }
        println!("{} {}", ctx.get_parameter_string(gl::RENDERER), ctx.get_parameter_string(gl::VERSION));
        let samples = ctx.get_parameter_i32(gl::MAX_SAMPLES).clamp(1, 4);
        let renderer = Renderer {
            ctx,
            #[cfg(feature = "net-world")]
            egl_current: None,
            epoch: 0,
            handle: current(),
            res: Resources::default(),
            failed: false,
            samples,
            exact_two: None,
            float_frames: None,
            check: true,
        };
        Some((window, renderer))
    }
}

/// The world's next frame, 960 x 640 RGBA, top row first.
fn frame(r: &mut Renderer, w: &World3D, name: &str) -> Vec<u8> {
    let size = ISize::new(960, 640);
    // SAFETY: the context made in `context` is current.
    unsafe {
        let id = r.frame(w, size, 1.5, &mut Stats::default()).unwrap();
        let g = &r.ctx;
        reset_after_frame(g);
        let mut rows = vec![0; 960 * 640 * 4];
        g.pixel_store_i32(gl::PACK_ALIGNMENT, 1);
        g.bind_texture(gl::TEXTURE_2D, std::num::NonZeroU32::new(id).map(gl::NativeTexture));
        g.get_tex_image(gl::TEXTURE_2D, 0, gl::RGBA, gl::UNSIGNED_BYTE, gl::PixelPackData::Slice(Some(&mut rows)));
        g.bind_texture(gl::TEXTURE_2D, None);
        assert_eq!(g.get_error(), 0, "{name}");
        rows.chunks_exact(960 * 4).rev().flatten().copied().collect::<Vec<u8>>()
    }
}

/// A world's second frame as rows of RGBA, top row first.
fn shoot(r: &mut Renderer, w: &mut World3D, name: &str) -> Vec<u8> {
    let size = ISize::new(960, 640);
    // Each scene is a world of its own.
    unsafe { std::mem::take(&mut r.res).free(&r.ctx) };
    w.warm_up_shaders();
    let w = &*w;
    let started = std::time::Instant::now();
    while unsafe { !r.advance_warmup(w) } || w.warming_shaders() {
        assert!(started.elapsed().as_secs() < 120, "{name}: the warm-up never ends");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (first, second) = (frame(r, w, name), frame(r, w, name));
    assert!(first == second, "{name}: two still frames are the same");
    assert!(!w.refused.any(), "{name}: the driver took every shader");
    if let Some(dir) = std::env::var_os("ADD3D_SHOTS") {
        let info = drawnui::skia::ImageInfo::new(size, ColorType::RGBA8888, drawnui::skia::AlphaType::Opaque, None);
        let image = drawnui::skia::images::raster_from_data(&info, drawnui::skia::Data::new_copy(&first), 960 * 4).unwrap();
        let jpeg = image.encode(None, drawnui::skia::EncodedImageFormat::JPEG, 95).unwrap();
        std::fs::write(std::path::Path::new(&dir).join(format!("gl-{}x-{name}.jpg", w.msaa_samples as u32)), jpeg.as_bytes()).unwrap();
    }
    first
}

#[test]
fn effects_on_opengl() {
    let Some((_window, mut r)) = context() else { return };
    for samples in [1, 4] {
        effect_scenes::check_corner(samples, |w, name| shoot(&mut r, w, name));
        effect_scenes::check_haze(samples, |w, name| shoot(&mut r, w, name));
        effect_scenes::check_smoke(samples, |w, name| shoot(&mut r, w, name));
        effect_scenes::check_hooks(samples, |w, name| shoot(&mut r, w, name));
        effect_scenes::check_neon(samples, |w, name| shoot(&mut r, w, name));
    }
}

#[test]
fn a_kept_program_comes_back_the_same() {
    let Some((_window, r)) = context() else { return };
    let g = &r.ctx;
    let v = g.version();
    // SAFETY: the context is current; program binaries are part of OpenGL from 4.1 on.
    if (v.major, v.minor) < (4, 1) || unsafe { g.get_parameter_i32(gl::NUM_PROGRAM_BINARY_FORMATS) } < 1 {
        return;
    }
    let file = std::env::temp_dir().join(format!("drawnui-add3d-{}", std::process::id())).join("one.program");
    let w = effect_scenes::corner(4);
    unsafe {
        for (key, probe) in warmup::variants(&w) {
            let (built, uniforms) = finish_program(g, submit_program(g, key, probe).unwrap(), key, probe).unwrap();
            kept::save(g, file.clone(), built);
            let started = std::time::Instant::now();
            while !file.exists() {
                assert!(started.elapsed().as_secs() < 20, "the program is not written");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let back = kept::load(g, &file).expect("the driver takes its own program");
            let (_, again) = finish_program(g, back, key, probe).unwrap();
            let names = |u: &Uniforms| u.keys().cloned().collect::<std::collections::BTreeSet<_>>();
            assert_eq!(names(&uniforms), names(&again));
            // Damaged: dropped, and built again.
            std::fs::write(&file, b"not a program").unwrap();
            assert!(kept::load(g, &file).is_none() && !file.exists());
            // Whole, and not taken by the driver, as after an update of it: dropped the same way.
            kept::write(&file, 1, &[7; 500]);
            assert!(kept::load(g, &file).is_none() && !file.exists());
        }
        assert_eq!(g.get_error(), 0);
    }
    let _ = std::fs::remove_dir(file.parent().unwrap());
}

/// A lamp mirrored in grainy asphalt stays calm while the camera moves.
#[test]
fn mirrored_neon_does_not_sparkle() {
    let Some((_window, mut r)) = context() else { return };
    let mut w = effect_scenes::neon_lines(4, true);
    let mut frames = vec![shoot(&mut r, &mut w, "neon-lines")];
    for i in 1..10 {
        effect_scenes::neon_step(&mut w, i);
        frames.push(frame(&mut r, &w, "neon-lines"));
    }
    let sparkle = effect_scenes::sparkle(&frames);
    println!("sparkle {sparkle:.3}");
    assert!(sparkle < 0.25, "the mirrored lines sparkle: {sparkle}");
}
