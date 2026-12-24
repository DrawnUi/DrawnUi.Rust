//! Matches net.drawnui.worldsmoke --ez combined true on BV8800 at 3x. Runs on Android and as an
//! iOS app (`dev/ios/run-device.sh --example worldcheck-android`).
//!
//! Antialiasing for comparisons: Android `adb shell setprop debug.drawnui.aa msaa4|smaa|none`,
//! elsewhere the `DRAWNUI_AA` environment variable; unset = MSAA as before. Effects can be turned
//! off after it, comma separated: `msaa4,nofog,nossr,noblur,nopost,nomotion`. Modes: msaa4, msaa2, smaa, none.
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Vec3};

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    run();
}

/// The antialiasing asked for: `msaa4`, `smaa` or `none`; empty when not set.
fn aa_mode() -> String {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
        }
        let mut value = [0u8; 92];
        // SAFETY: the value buffer is PROP_VALUE_MAX (92) bytes.
        let n = unsafe { __system_property_get(c"debug.drawnui.aa".as_ptr(), value.as_mut_ptr().cast()) };
        String::from_utf8_lossy(&value[..n.max(0) as usize]).trim().to_string()
    }
    #[cfg(not(target_os = "android"))]
    std::env::var("DRAWNUI_AA").unwrap_or_default()
}

pub fn run() {
    drawnui_add3d::set_log_enabled(true);
    drawnui::run_sized("WorldCheck", 360., 715., || {
        Box::new(Ui::new((), |_| {
            let mut camera = Camera3D::perspective(45., 0.05, 100.);
            camera.eye = Vec3::new(0.3, 1.8, 2.2);
            camera.target = Vec3::ZERO;
            let mut w = World3D::new(camera);
            w.resolution.target_ms = None;
            w.resolution.scale = 1.;
            w.msaa = true;
            let mode = aa_mode();
            let has = |f: &str| mode.split(',').any(|m| m.trim() == f);
            match mode.split(',').next().unwrap_or("").trim() {
                "msaa4" => w.msaa_samples = 4,
                "msaa2" => w.msaa_samples = 2,
                "smaa" => (w.msaa, w.smaa) = (false, true),
                "none" => w.msaa = false,
                _ => {}
            }
            eprintln!("WorldCheck antialiasing: msaa {} ({}), smaa {}", w.msaa, w.msaa_samples, w.smaa);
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
            // Effects off one at a time, to see which one changes the antialiased edges.
            if has("nofog") {
                w.volumetric_fog = None;
            }
            if has("nossr") {
                w.screen_reflections = None;
            }
            if has("noblur") && let Some(p) = w.post_processing.as_mut() {
                p.blur_pixels = 0.;
            }
            if has("nopost") {
                w.post_processing = None;
            }
            if has("nomotion") {
                w.shutter = 0.;
            }
            eprintln!("WorldCheck effects: fog {}, ssr {}, blur {:?}, shutter {}", w.volumetric_fog.is_some(), w.screen_reflections.is_some(), w.post_processing.as_ref().map(|p| p.blur_pixels), w.shutter);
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
            .width_request(360.)
            .height_request(715.)
            .center();
            SkiaLayout::new().fill().children(dial)
        }))
    });
}
