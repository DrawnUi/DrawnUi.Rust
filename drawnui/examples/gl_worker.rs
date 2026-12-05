//! GL worker check (`Gpu::gl_worker`), desktop OpenGL: a job on the worker makes a 4 x 4 red texture
//! and takes 200 ms; frames go on meanwhile. Once its ticket is done, the frame's context draws the
//! texture (`import_gl_texture`) and reads the pixel back. Prints PASS or FAIL and exits with 0 or 1.
//!
//! `cargo run --release -p drawnui --example gl_worker --features designer`
use drawnui::prelude::*;
use drawnui::skia::{ColorType, ISize, Rect, gpu::SurfaceOrigin, Paint};
use drawnui::{GlTarget, GlTicket};
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};

#[derive(Default)]
struct App;

fn main() {
    drawnui::run("glw", || {
        let mut ticket: Option<GlTicket> = None;
        let tex = Arc::new(AtomicU32::new(0));
        let started = std::time::Instant::now();
        let mut frames = 0u32;
        Box::new(Ui::new(App, |_app: &mut App| SkiaLayout::new().fill().background_color(Color::BLACK).children((SkiaLabelFps::new().force_refresh(true),))).on_after_frame(move |_ui, frame| {
            frames += 1;
            if ticket.is_none() {
                let t0 = std::time::Instant::now();
                let Some(worker) = frame.gpu.gl_worker() else { println!("FAIL no worker"); std::process::exit(1) };
                println!("worker made in {:?}", t0.elapsed());
                let tex = tex.clone();
                ticket = Some(worker.submit(move |load| unsafe {
                    let gen_textures: extern "system" fn(i32, *mut u32) = std::mem::transmute(load("glGenTextures"));
                    let bind: extern "system" fn(u32, u32) = std::mem::transmute(load("glBindTexture"));
                    let param: extern "system" fn(u32, u32, i32) = std::mem::transmute(load("glTexParameteri"));
                    let image: extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const u8) = std::mem::transmute(load("glTexImage2D"));
                    let mut id = 0u32;
                    gen_textures(1, &mut id);
                    bind(0x0DE1, id);
                    param(0x0DE1, 0x2801, 0x2601);
                    param(0x0DE1, 0x2800, 0x2601);
                    let red: Vec<u8> = (0..16).flat_map(|_| [255u8, 0, 0, 255]).collect();
                    image(0x0DE1, 0, 0x8058, 4, 4, 0, 0x1908, 0x1401, red.as_ptr());
                    bind(0x0DE1, 0);
                    std::thread::sleep(std::time::Duration::from_millis(200)); // a slow job: frames must go on
                    tex.store(id, Ordering::Release);
                }));
                return;
            }
            let t = ticket.as_ref().unwrap();
            if !t.is_done() {
                if started.elapsed().as_secs() > 5 { println!("FAIL not done"); std::process::exit(1) }
                return;
            }
            frame.gpu.reset_gl_state();
            let id = tex.load(Ordering::Acquire);
            let image = unsafe { frame.gpu.import_gl_texture(id, GlTarget::Texture2D, 0x8058, ISize::new(4, 4), SurfaceOrigin::TopLeft, ColorType::RGBA8888) };
            let Some(image) = image else { println!("FAIL import"); std::process::exit(1) };
            frame.surface.canvas().draw_image_rect(&image, None, Rect::from_xywh(0.0, 0.0, 100.0, 100.0), &Paint::default());
            let mut px = [0u8; 4];
            let info = drawnui::skia::ImageInfo::new((1, 1), ColorType::RGBA8888, drawnui::skia::AlphaType::Premul, None);
            let ok = frame.surface.read_pixels(&info, &mut px, 4, (50, 50));
            let pass = ok && px[0] > 240 && px[1] < 15 && px[2] < 15;
            println!("{} pixel {:?} after {} frames (frames kept coming while the job ran)", if pass { "PASS" } else { "FAIL" }, px, frames);
            std::process::exit(if pass { 0 } else { 1 });
        }))
    });
}
