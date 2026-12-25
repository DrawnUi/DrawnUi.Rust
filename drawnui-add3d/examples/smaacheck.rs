//! The WorldCheck combined scene on the desktop (the MAUI World3DSmoke combined mode), frame 120
//! saved as PNG. SMAACHECK = none | smaa | msaa, SMAACHECK_OUT = png path, SMAACHECK_OFF = any of
//! post, fog, ssr, motion, planar to leave that effect out.
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Vec3};
use std::{cell::Cell, rc::Rc};

fn main() {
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
                let hand = w.add(None, mesh, mat, pose(0));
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
                    let floor = textured(&mut w, Texture::decode(include_bytes!("coast/asphalt_05_diff.jpg"), false).unwrap());
                    let mesh = w.mesh(Mesh3D::cuboid(2.5, 0.02, 2.5));
                    w.add(None, mesh, floor, Mat4::from_translation(Vec3::new(0., -0.12, -0.9)));
                    let plate = textured(&mut w, Texture::decode(include_bytes!("coast/sponsor.jpg"), false).unwrap());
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
                w.warm_up_shaders();
                let mut i = 0;
                let count = count.clone();
                let dial = SkiaWorld3D::animated(w, move |w, _| {
                    if w.warming_shaders() {
                        return;
                    }
                    // Holds at frame 120 so the saved frame is the same in every run.
                    let f = i.min(120);
                    w.time = f as f32 / 60.;
                    w.node(hand).local = pose(f);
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
