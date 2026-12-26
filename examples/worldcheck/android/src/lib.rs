//! Matches net.drawnui.worldsmoke --ez combined true on BV8800 at 3x.
#![cfg(target_os = "android")]
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Vec3};

/// `adb shell setprop debug.drawnui.zone 0|1`: a still frame (the hand held at update 120), and
/// with 1 a local environment zone around the dial (green sky, red ground), for zone pictures.
fn zone_prop() -> Option<bool> {
    unsafe extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }
    let mut v = [0 as std::ffi::c_char; 92];
    let n = unsafe { __system_property_get(c"debug.drawnui.zone".as_ptr(), v.as_mut_ptr()) };
    (n > 0).then(|| v[0] == b'1' as std::ffi::c_char)
}

#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    drawnui::run_sized("WorldCheck", 360., 715., || {
        Box::new(Ui::new((), |_| {
            let mut camera = Camera3D::perspective(45., 0.05, 100.);
            camera.eye = Vec3::new(0.3, 1.8, 2.2);
            camera.target = Vec3::ZERO;
            let mut w = World3D::new(camera);
            w.resolution.target_ms = None;
            w.resolution.scale = 1.;
            w.msaa = true;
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
            let pose = |f: u32| {
                Mat4::from_rotation_y(f as f32 * 0.022)
                    * Mat4::from_translation(Vec3::new(0., 0.20, 0.34))
            };
            let hand = w.add(None, mesh, mat, pose(0));
            w.sun_direction = Vec3::new(-1., 0.8, 0.1).normalize();
            w.sun_color = Vec3::splat(3.);
            w.sky_light = Vec3::splat(0.22);
            w.ground_light = Vec3::splat(0.09);
            w.clear = Vec3::new(0.1, 0.21, 0.35);
            w.shadow = Some(ShadowMap3D {
                resolution: 512,
                span: 3.,
                center: Vec3::ZERO,
                bias: 0.65 / 512.,
                normal_bias: 4.5 / 512.,
            });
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
            w.volumetric_fog = Some(VolumetricFog3D {
                density: 0.04,
                start: 0.,
                distance: 8.,
                scale: 2.,
                divisor: 3,
                ..Default::default()
            });
            let zone = zone_prop();
            if zone == Some(true) {
                w.set_local_environment(Some(LocalEnvironment::new(Vec3::ZERO, Vec3::new(1.5, 1., 1.5), 0.2, Vec3::new(2., 0., 0.), Vec3::new(0., 2., 0.)).unwrap()));
            }
            eprintln!("WorldCheck zone {zone:?}");
            w.warm_up_shaders();
            let mut i = 0;
            let dial = SkiaWorld3D::animated(w, move |w, _| {
                if w.warming_shaders() {
                    return;
                }
                if i % 60 == 0 {
                    eprintln!(
                        "WorldCheck {} {:?} {:?}",
                        i,
                        w.shader_warmup(),
                        w.stats.get()
                    );
                }
                let f = if zone.is_some() { i.min(120) } else { i };
                w.time = f as f32 / 60.;
                w.node(hand).local = pose(f);
                i += 1;
            })
            .width_request(360.)
            .height_request(715.)
            .center();
            SkiaLayout::new().fill().children(dial)
        }))
    });
}
