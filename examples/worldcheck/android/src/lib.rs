//! Matches net.drawnui.worldsmoke --ez combined true on BV8800 at 3x.
#![cfg(target_os = "android")]
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Vec3};

fn prop(name: &std::ffi::CStr) -> String {
    unsafe extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }
    let mut value = [0u8; 92];
    let n = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr().cast()) };
    String::from_utf8_lossy(&value[..n.max(0) as usize]).trim().to_string()
}

#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    drawnui_add3d::set_log_enabled(true);
    drawnui::run_sized("WorldCheck", 360., 715., || {
        Box::new(Ui::new((), |_| {
            let mut camera = Camera3D::perspective(45., 0.05, 100.);
            camera.eye = Vec3::new(0.3, 1.8, 2.2);
            camera.target = Vec3::ZERO;
            let mut w = World3D::new(camera);
            w.resolution.target_ms = None;
            // Comparison switches: debug.worldcheck.aa = smaa | msaa (4x) | none, debug.worldcheck.scale.
            let aa = prop(c"debug.worldcheck.aa");
            w.resolution.scale = prop(c"debug.worldcheck.scale").parse().unwrap_or(1.);
            w.msaa = aa == "msaa";
            w.msaa_samples = 4;
            w.smaa = aa == "smaa";
            eprintln!("WorldCheck aa {aa} scale {}", w.resolution.scale);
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
                w.time = i as f32 / 60.;
                w.node(hand).local = pose(i);
                i += 1;
            })
            .fill();
            SkiaLayout::new().fill().children(dial)
        }))
    });
}
