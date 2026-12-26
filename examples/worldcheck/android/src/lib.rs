//! Matches net.drawnui.worldsmoke --ez combined true on BV8800 at 3x.
#![cfg(target_os = "android")]
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Vec3};

/// `adb shell setprop debug.drawnui.zone 0|1`: a still frame (the hand held at update 120), and
/// with 1 a local environment zone around the dial (green sky, red ground), for zone pictures.
fn zone_prop() -> Option<bool> {
    prop(c"debug.drawnui.zone").map(|v| v == 1)
}

/// The first digit of a system property, `None` when it is not set.
fn prop(name: &std::ffi::CStr) -> Option<u8> {
    unsafe extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }
    let mut v = [0 as std::ffi::c_char; 92];
    let n = unsafe { __system_property_get(name.as_ptr(), v.as_mut_ptr()) };
    (n > 0).then(|| (v[0] as u8).wrapping_sub(b'0'))
}

// DrawnUi.Net World3DSmoke PostScene: depth edges in red, a line across the scene in green.
const EDGES: &str = "uniform float2 iResolution;
uniform float uSweep;
half4 post(float2 uv, half4 color) {
    float depth = dui_depth(uv);
    if (depth > 10000.0) return half4(0.0);
    float2 dx = float2(1.0 / iResolution.x, 0.0);
    float2 dy = float2(0.0, 1.0 / iResolution.y);
    float ex = abs(dui_depth(uv + dx) + dui_depth(uv - dx) - 2.0 * depth);
    float ey = abs(dui_depth(uv + dy) + dui_depth(uv - dy) - 2.0 * depth);
    float cut = dui_world(uv).x - uSweep;
    return half4(smoothstep(0.02, 0.2, max(ex, ey)), exp(-abs(cut) * 40.0), 0.0, 1.0);
}
";
const BLUR: &str = "uniform float2 iResolution;
half4 post(float2 uv, half4 color) {
    float2 a = float2(1.4, 0.0) / iResolution;
    float2 b = float2(0.0, 1.4) / iResolution;
    return color * 0.2 + 0.2 * (dui_previous(uv + a) + dui_previous(uv - a) + dui_previous(uv + b) + dui_previous(uv - b));
}
";
const FINISH: &str = "uniform float uSweep;
half4 post(float2 uv, half4 color) {
    if (dui_depth(uv) > 10000.0) return color;
    float2 soft = dui_previous(uv).rg;
    float edge = dui_input(uv).r;
    float left = step(dui_world(uv).x, uSweep);
    float gray = dot(color.rgb, float3(0.2126, 0.7152, 0.0722));
    float3 result = mix(color.rgb, float3(0.1, 0.35, 0.6) * (0.3 + gray), left);
    result += float3(0.6, 0.9, 1.0) * edge + float3(0.2, 0.4, 0.6) * soft.x + float3(1.0, 0.45, 0.1) * soft.y;
    return half4(result * color.a, color.a);
}
";

/// `adb shell setprop debug.drawnui.post 1..6`: PostScene's numbered picture, 512 x 512 pixels at 3x.
fn post_picture(n: u8) -> Build<SkiaLayout> {
    use drawnui::skia::Color;
    use drawnui_add3d::*;
    let hex = |v: u32| Color::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let shapes = || {
        Model3D::new()
            .part("floor", Mesh3D::cuboid(9., 0.1, 14.), hex(0x8A94A6)).at(0., -0.65, -3.)
            .part("near", Mesh3D::rounded_cuboid(0.7, 0.7, 0.7, 0.1, false), hex(0xD94A38)).at(0.9, -0.2, 2.1).turned(0., 25., 0.)
            .part("middle", Mesh3D::sphere(0.6), hex(0xE8B23A))
            .part("ring", Mesh3D::torus(0.45, 0.14), hex(0x3A9B6B)).at(-1.4, 0., -1.6).turned(70., 0., 20.).emissive(hex(0x3AFFA0), 1.5)
            .part("far", Mesh3D::cylinder(0.5, 1.6), hex(0x5B6BD6)).at(1.3, 0.2, -5.)
    };
    let lens = DepthOfField { focus_distance: 4.2, focus_range: 0.3, aperture: 0.12, max_blur: 0.03 };
    let chain = || PostChain3D::new([
        PostPass3D::new("edges", EDGES),
        PostPass3D::new("soft", BLUR).divisor(2),
        PostPass3D::new("softer", BLUR).divisor(2),
        PostPass3D::new("finish", FINISH).input("edges"),
    ]).expect("PostScene's chain");
    let eye = Camera3D::new([1.2, 1.6, 5.], [0., 0.1, 0.], 40., 0.1, 60.);
    let side = 512. / 3.;
    let holder = SkiaLayout::new().width_request(side).height_request(side).center();
    if n == 6 {
        let placed = std::cell::Cell::new(false);
        let layer = SkiaScene3D::new()
            .model_from("shapes", &shapes())
            .model_from("ball", &Model3D::new().part("ball", Mesh3D::sphere(0.3), hex(0xF2F2F2)))
            .camera(eye)
            .antialias(false)
            .depth_of_field(lens)
            .post_chain(chain())
            .shader_uniform("uSweep", &[0.1])
            .fill()
            .observe(move |me, _: &()| {
                if !placed.replace(true) {
                    me.add_xyz("shapes", "shapes", [0., 0., 0.]);
                    me.add_xyz("ball", "ball", [-0.8, -0.3, 1.4]);
                }
            });
        return holder.children(layer);
    }
    {
        let mut m = SkiaModel3D::from_model(&shapes()).camera(eye).antialias(false).shader_uniform("uSweep", &[0.1]);
        if matches!(n, 2 | 4 | 5) {
            m = m.depth_of_field(lens);
        }
        if matches!(n, 3 | 4 | 5) {
            m = m.post_chain(chain());
        }
        if n == 5 {
            m = m.bloom(Bloom { strength: 0.8, radius: 0.4, threshold: 0.7 });
        }
        holder.children(m.fill())
    }
}

#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    drawnui::run_sized("WorldCheck", 360., 715., || {
        Box::new(Ui::new((), |_| {
            if let Some(n) = prop(c"debug.drawnui.post").filter(|n| (1..=6).contains(n)) {
                eprintln!("WorldCheck post {n}");
                return SkiaLayout::new().fill().background_color(drawnui::skia::Color::BLACK).children(post_picture(n));
            }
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
