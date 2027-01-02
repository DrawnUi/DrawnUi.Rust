//! The WorldCheck combined scene on the desktop (the MAUI World3DSmoke combined mode), frame 120
//! saved as PNG. SMAACHECK = none | smaa | msaa, SMAACHECK_OUT = png path, SMAACHECK_OFF = any of
//! post, fog, ssr, motion, planar to leave that effect out. SMAACHECK_ADD = any of lamps (12 point
//! lights, most of them out of reach), spots (a spot light with a shaft), fade (a see-through plane
//! with soft depth edges), refused (a box over the hand whose own shader the driver does not take:
//! the picture stays as without the box),
//! ambient (ambient occlusion), hdr, near (two near shadow maps), or instead of the scene:
//! stripes (a red box before a striped wall), haze (the same with hot air between them). SMAACHECK_GLB = a .glb shown instead of the dial and the hand, seen from
//! the front and above (every effect of the scene off): SMAACHECK_COPIES of them in a row, each
//! playing the file's clip SMAACHECK_CLIP (a name) from its own time; SMAACHECK_ADD=studio adds a sky
//! and a lamp strip to reflect; SMAACHECK_ADD=effects puts
//! them on a wet floor with motion blur, bloom and fog. SMAACHECK_SKY = a .hdr lighting that scene,
//! with five balls (matte, then metal from polished to rough); "a.hdr;b.hdr" fades into the second
//! over SMAACHECK_FADE seconds. SMAACHECK_SHARPEN = 0 to 1 (`World3D::sharpen`).
use drawnui::prelude::*;
use drawnui_add3d::{EnvironmentImage, Mesh3D, world::*};
use glam::{Mat4, Vec3};
use std::{cell::Cell, rc::Rc};

fn main() {
    drawnui_add3d::set_log_enabled(true);
    drawnui::run_sized("SmaaCheck", 360., 715., || {
        let mode = std::env::var("SMAACHECK").unwrap_or("smaa".into());
        let out = std::env::var("SMAACHECK_OUT").unwrap_or("smaacheck.png".into());
        let shown = Rc::new(Cell::new(0u32));
        let count = shown.clone();
        let mut saved = false;
        Box::new(
            Ui::new((), move |_| {
                let mut camera = Camera3D::perspective(45., 0.05, 100.);
                camera.eye = Vec3::new(0.3, 1.8, 2.2);
                camera.target = Vec3::ZERO;
                let mut w = World3D::new(camera);
                w.resolution.target_ms = None;
                w.resolution.scale = 1.;
                w.msaa = mode == "msaa";
                w.smaa = mode == "smaa";
                w.smaa_auto = false;
                w.sharpen = std::env::var("SMAACHECK_SHARPEN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.);
                let mut dial = Material3D {
                    shading: Shading::MetallicRoughness,
                    color: Vec3::new(0.46, 0.49, 0.52).extend(1.),
                    metallic: 0.94,
                    roughness: 0.08,
                    reflectivity: 1.,
                    screen_reflection: 1.,
                    planar_receiver: true,
                    ..Default::default()
                };
                dial.set_clearcoat(Some((0.9, 0.1)));
                dial.set_probe_strength(0.8);
                let mat = w.material(dial);
                let mesh = w.mesh(Mesh3D::cylinder(0.94, 0.1));
                w.add(None, mesh, mat, Mat4::IDENTITY);
                let mat = w.material(Material3D {
                    shading: Shading::MetallicRoughness,
                    color: Vec3::new(0.95, 0.07, 0.01).extend(1.),
                    metallic: 0.,
                    roughness: 0.5,
                    ..Default::default()
                });
                let mesh = w.mesh(Mesh3D::cuboid(0.05, 0.09, 0.72));
                let pose = |f: u32| Mat4::from_rotation_y(f as f32 * 0.022) * Mat4::from_translation(Vec3::new(0., 0.20, 0.34));
                let mut hand = w.add(None, mesh, mat, pose(0));
                w.sun_direction = Vec3::new(-1., 0.8, 0.1).normalize();
                w.sun_color = Vec3::splat(3.);
                w.sky_light = Vec3::splat(0.22);
                w.ground_light = Vec3::splat(0.09);
                w.clear = Vec3::new(0.1, 0.21, 0.35);
                w.shadow = Some(ShadowMap3D { resolution: 512, span: 3., center: Vec3::ZERO, bias: 0.65 / 512., normal_bias: 4.5 / 512. });
                let mut probe = ReflectionProbe::new(Vec3::new(0., 0.05, 0.52), 2., 64, 2).unwrap();
                probe.include(hand);
                w.set_reflection_probe(Some(probe));
                let mut plane = PlanarReflection::new(0.05, 2).unwrap();
                plane.include(hand);
                w.set_planar_reflection(Some(plane));
                w.screen_reflections = Some(ScreenReflections::default());
                w.set_object_motion(hand, true);
                w.shutter = 0.012;
                w.post_processing = Some(PostProcessing3D {
                    bloom: 0.35,
                    threshold: 0.7,
                    focus_distance: 2.55,
                    focus_range: 0.25,
                    blur_pixels: 4.,
                    ..Default::default()
                });
                w.volumetric_fog = Some(VolumetricFog3D { density: 0.04, start: 0., distance: 8., scale: 2., divisor: 3, ..Default::default() });
                // Sun strength: lower it to bring the bar's lit top against its dark front into the
                // 0.12-0.2 brightness range.
                if let Some(sun) = std::env::var("SMAACHECK_SUN").ok().and_then(|v| v.parse::<f32>().ok()) {
                    w.sun_color = Vec3::splat(sun);
                }
                if std::env::var_os("SMAACHECK_DETAIL").is_some() {
                    // Texture detail that must stay sharp: a floor seen flat, a fine plate, a crowd.
                    let textured = |w: &mut World3D, t: Texture| {
                        let mut m = Material3D { shading: Shading::MetallicRoughness, color: Vec3::ONE.extend(1.), roughness: 0.8, ..Default::default() };
                        m.textures.insert("baseMap".into(), w.texture(t));
                        w.material(m)
                    };
                    let floor = textured(&mut w, Texture::decode(include_bytes!("../../examples/gallery3d/assets/linen.jpg"), false).unwrap());
                    let mesh = w.mesh(Mesh3D::cuboid(2.5, 0.02, 2.5));
                    w.add(None, mesh, floor, Mat4::from_translation(Vec3::new(0., -0.12, -0.9)));
                    let plate = textured(&mut w, Texture::decode(include_bytes!("../../examples/gallery3d/assets/earth.jpg"), false).unwrap());
                    let mesh = w.mesh(Mesh3D::cuboid(0.45, 0.15, 0.01));
                    w.add(None, mesh, plate, Mat4::from_translation(Vec3::new(-0.45, 0.25, 0.95)) * Mat4::from_rotation_x(-0.5));
                    let mut seed = 7u32;
                    let mut rnd = move || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed };
                    let mut px = Vec::with_capacity(256 * 256 * 4);
                    for y in 0..256 { for x in 0..256 {
                        // 4x6 px spectators on a dark stand.
                        let c = if x % 4 == 0 || y % 6 == 0 { [40, 38, 36, 255] } else { let v = rnd(); if (x + y) % 3 == 0 { [(v & 255) as u8, (v >> 8 & 255) as u8, (v >> 16 & 255) as u8, 255] } else { [200, 160, 130, 255] } };
                        let _ = (x, y);
                        px.extend(c);
                    }}
                    let crowd = textured(&mut w, Texture::rgba(256, 256, px, false));
                    let mesh = w.mesh(Mesh3D::cuboid(1.2, 0.6, 0.01));
                    w.add(None, mesh, crowd, Mat4::from_translation(Vec3::new(0.2, 0.35, -1.6)) * Mat4::from_rotation_x(-0.3));
                }
                let off = std::env::var("SMAACHECK_OFF").unwrap_or_default();
                if off.contains("post") { w.post_processing = None; }
                if off.contains("fog") { w.volumetric_fog = None; }
                if off.contains("ssr") { w.screen_reflections = None; }
                if off.contains("motion") { w.set_object_motion(hand, false); w.shutter = 0.; }
                if off.contains("planar") { w.set_planar_reflection(None); }
                let add = std::env::var("SMAACHECK_ADD").unwrap_or_default();
                if add.contains("lamps") {
                    let lamp = |i: usize| PointLight3D {
                        position: Vec3::new(i as f32 * 0.7 - 1.4, 0.35, 0.3),
                        color: if i % 2 == 0 { Vec3::new(1., 0.6, 0.2) } else { Vec3::new(0.2, 0.5, 1.) },
                        intensity: 4.,
                        radius: 0.6,
                    };
                    w.set_point_lights(&std::array::from_fn::<_, 12, _>(lamp));
                }
                if add.contains("spots") {
                    w.set_spot_lights(&[SpotLight3D {
                        position: Vec3::new(-0.8, 1.2, 0.6),
                        direction: Vec3::new(0.7, -1.1, -0.4),
                        color: Vec3::new(0.3, 1., 0.4),
                        intensity: 12.,
                        range: 4.,
                        inner_angle: 10.,
                        outer_angle: 16.,
                        fog_scatter: 16.,
                    }]);
                }
                if add.contains("fade") {
                    let mat = w.material(Material3D {
                        shading: Shading::Unlit,
                        color: Vec3::new(1., 1., 0.2).extend(0.6),
                        blend: Blend::Alpha,
                        depth_write: false,
                        double_sided: true,
                        depth_fade: 0.25,
                        ..Default::default()
                    });
                    let mesh = w.mesh(Mesh3D::cuboid(1.2, 0.9, 0.002));
                    w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(0., 0.2, 0.2)));
                }
                if add.contains("ambient") { w.ambient_occlusion = Some(AmbientOcclusion3D::default()); }
                if add.contains("hdr") { w.hdr = true; }
                if add.contains("near") { w.near_shadows = [1.5, 4.]; }
                if add.contains("refused") {
                    let mat = w.material(Material3D { fragment: Some("#version 330 core\nout vec4 color;\nvoid main(){ color = missing; }\n"), ..Default::default() });
                    let mesh = w.mesh(Mesh3D::cuboid(0.8, 0.8, 0.8));
                    w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(0., 0.5, 0.2)));
                }
                if add.contains("stripes") || add.contains("haze") {
                    // Hot air in front of a striped wall, a red box nearer than the air.
                    w = World3D::new(Camera3D::perspective(50., 0.1, 400.));
                    w.camera.eye = Vec3::new(0., 1.2, 7.);
                    w.camera.target = Vec3::new(0., 1., 0.);
                    w.resolution.target_ms = None;
                    w.resolution.scale = 1.;
                    w.msaa = mode == "msaa";
                    w.smaa_auto = false;
                    w.shutter = 0.012;
                    let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
                    let paint = [[0., 0.05, 0.1], [0., 0.8, 0.9], [0.9, 0., 0.]].map(|c| w.material(Material3D { shading: Shading::Unlit, color: Vec3::from(c).extend(1.), ..Default::default() }));
                    let put = |size: [f32; 3], at: [f32; 3]| Mat4::from_translation(at.into()) * Mat4::from_scale(size.into());
                    w.add(None, mesh, paint[0], put([12., 12., 0.2], [0., 1., -2.2]));
                    for i in 0..50 {
                        w.add(None, mesh, paint[1], put([0.06, 12., 0.1], [i as f32 * 0.12 - 3., 1., -2.]));
                    }
                    w.add(None, mesh, paint[2], put([0.5, 0.9, 0.3], [0.2, 1., 2.]));
                    if add.contains("haze") {
                        w.heat_haze[0] = Some(HeatHaze { start: Vec3::new(-1.4, 1., 0.), end: Vec3::new(1.5, 1., 0.), radius: 0.35, strength: 12., flow_speed: 12. });
                    }
                    hand = w.group(None, Mat4::IDENTITY);
                }
                let mut animators = vec![];
                let mut skies: Vec<Sky3D> = vec![];
                let mut fade = None;
                if let Ok(file) = std::env::var("SMAACHECK_GLB") {
                    let clear = w.clear;
                    w = World3D::new(w.camera);
                    w.clear = clear;
                    w.sun_direction = Vec3::new(0.5, 0.8, 0.6).normalize();
                    w.resolution.target_ms = None;
                    w.resolution.scale = 1.;
                    w.msaa = true;
                    let copies = std::env::var("SMAACHECK_COPIES").map_or(1, |n| n.parse().unwrap());
                    let read = std::time::Instant::now();
                    let models = w.import_glb_copies(&std::fs::read(file).unwrap(), copies).unwrap_or_else(|e| panic!("{e}"));
                    eprintln!("import {:.1} ms", read.elapsed().as_secs_f64() * 1000.);
                    let model = &models[0];
                    let (lo, mut hi) = model.bounds;
                    let step = (hi.x - lo.x) * 1.1;
                    for (k, m) in models.iter().enumerate() {
                        w.node(m.root).local = Mat4::from_translation(Vec3::X * step * k as f32);
                        if let (Ok(clip), Some(id)) = (std::env::var("SMAACHECK_CLIP"), m.animator) {
                            let a = w.animator(id);
                            let clip = a.clip(&clip).unwrap_or_else(|| panic!("clips: {:?}", m.clips));
                            a.play(clip);
                            a.set_time(k as f32 * 0.23);
                            animators.push(id);
                        }
                    }
                    hi.x += step * (copies - 1) as f32;
                    let (mid, size) = ((lo + hi) * 0.5, (hi - lo).length());
                    println!("bounds {lo} {hi}, {} parts, {:?}", model.parts.len(), model.warnings);
                    w.camera.target = mid;
                    w.camera.eye = mid + Vec3::new(0.35, 0.55, 1.).normalize() * size * 1.5;
                    w.camera.far = size * 10.;
                    w.shadow = Some(ShadowMap3D { resolution: 2048, span: size * 1.2, center: mid, bias: 0.002, normal_bias: size * 0.002 });
                    hand = w.group(None, Mat4::IDENTITY);
                    // Two skies as "a.hdr" or "a.hdr;b.hdr": the second fades in over SMAACHECK_FADE seconds.
                    if let Ok(files) = std::env::var("SMAACHECK_SKY") {
                        skies = files.split(';').map(|f| Sky3D::new(EnvironmentImage::from_hdr(std::fs::read(f).unwrap(), 1024))).collect();
                        w.set_sky(Some(skies.remove(0)), 0.);
                        for i in 0..5 {
                            let ball = w.mesh(Mesh3D::sphere(size * 0.09));
                            let mat = w.material(Material3D {
                                shading: Shading::MetallicRoughness,
                                metallic: (i > 0) as i32 as f32,
                                roughness: [1., 0., 0.25, 0.5, 1.][i],
                                reflectivity: (i > 0) as i32 as f32,
                                ..Default::default()
                            });
                            w.add(None, ball, mat, Mat4::from_translation(Vec3::new(mid.x + (i as f32 - 2.) * size * 0.2, hi.y + size * 0.15, mid.z)));
                        }
                    }
                    if std::env::var("SMAACHECK_ADD").is_ok_and(|v| v.contains("studio")) {
                        let mut room = LocalEnvironment::new(mid, Vec3::splat(size * 4.), size, Vec3::splat(0.05), Vec3::new(0.35, 0.5, 0.8)).unwrap();
                        let strip = ReflectedStrip::new(mid + Vec3::Y * size * 2., Vec3::X * size * 1.5, Vec3::Z * size * 0.15, Vec3::splat(4.)).unwrap();
                        room.set_strip(0, Some(strip)).unwrap();
                        w.set_local_environment(Some(room));
                    }
                    if std::env::var("SMAACHECK_ADD").is_ok_and(|v| v.contains("effects")) {
                        let mat = w.material(Material3D {
                            shading: Shading::MetallicRoughness,
                            color: Vec3::splat(0.2).extend(1.),
                            roughness: 0.05,
                            reflectivity: 1.,
                            screen_reflection: 1.,
                            planar_receiver: true,
                            ..Default::default()
                        });
                        let mesh = w.mesh(Mesh3D::cuboid(size * 3., size * 0.02, size * 3.));
                        w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(mid.x, lo.y - size * 0.01, mid.z)));
                        let mut plane = PlanarReflection::new(lo.y, 1).unwrap();
                        plane.include(models[0].root);
                        w.set_planar_reflection(Some(plane));
                        w.screen_reflections = Some(ScreenReflections { distance: size, thickness: size * 0.1, ..Default::default() });
                        for m in &models {
                            w.set_object_motion(m.root, true);
                        }
                        w.shutter = 0.03;
                        w.post_processing = Some(PostProcessing3D { bloom: 0.2, threshold: 0.8, ..Default::default() });
                    }
                }
                w.warm_up_shaders();
                let mut held = std::collections::HashMap::new();
                let mut i = 0;
                let count = count.clone();
                let dial = SkiaWorld3D::animated(w, move |w, _| {
                    if w.warming_shaders() || w.sky_busy() && skies.is_empty() && fade.is_none() {
                        return;
                    }
                    // The second sky, once the first one shows; the picture is taken after `seconds`.
                    if !skies.is_empty() && !w.sky_busy() {
                        let seconds: f32 = std::env::var("SMAACHECK_FADE").map_or(2., |s| s.parse().unwrap());
                        w.set_sky(Some(skies.remove(0)), seconds);
                        fade = Some(());
                    }
                    // Holds at frame 120 so the saved frame is the same in every run.
                    let f = i.min(120);
                    // Motion blur needs time to go on.
                    w.time = if w.shutter > 0. && !animators.is_empty() { i } else { f } as f32 / 60.;
                    w.node(hand).local = pose(f);
                    // From frame 120 the clips swing by one frame, so that a blurred picture is the same in every run.
                    let swing = w.shutter > 0. && i % 2 == 1;
                    if i < 120 {
                        w.advance_animations(1. / 60.);
                    } else {
                        for &id in &animators {
                            let a = w.animator(id);
                            if let Some((_, time)) = a.playing() {
                                let start = *held.entry(id).or_insert(time);
                                a.set_time(start + swing as u32 as f32 / 30.);
                            }
                        }
                        w.advance_animations(0.);
                    }
                    i += 1;
                    count.set(i);
                })
                .width_request(360.)
                .height_request(715.)
                .center();
                SkiaLayout::new().fill().children(dial)
            })
            .on_canvas_resized(move |_, _, cx| {
                if !saved {
                    saved = true;
                    shoot(cx, shown.clone(), out.clone());
                }
            }),
        )
    });
}

/// Asks for the next frame's picture until the scene has held frame 120 for a while.
fn shoot(cx: &mut Cx<'_>, shown: Rc<Cell<u32>>, out: String) {
    cx.take_screenshot::<()>(move |_, shot, cx| {
        if shown.get() < 160 {
            return shoot(cx, shown, out);
        }
        std::fs::write(&out, shot.encode_png().unwrap()).unwrap();
        eprintln!("SmaaCheck saved {out} {}x{}", shot.width, shot.height);
        std::process::exit(0);
    });
}
