#[cfg(all(feature = "coast-sksl", not(feature = "coast-tuned")))]
macro_rules! coast_types {
    () => {
        include_str!("shared/types.glsl")
    };
}
#[cfg(feature = "coast-tuned")]
macro_rules! coast_types {
    () => {
        concat!("#define COAST_TUNED\n", include_str!("shared/types.glsl"))
    };
}
// Keep original shader path available for controlled comparisons.
#[cfg(not(feature = "coast-sksl"))]
macro_rules! coast_stage {
    ($legacy:literal, $kernel:tt) => {
        include_str!(concat!("bak/", $legacy))
    };
}
#[cfg(feature = "coast-sksl")]
macro_rules! coast_stage {
    ("headlights.glsl", $kernel:tt) => {
        concat!(
            coast_types!(),
            coast_kernel!($kernel),
            include_str!("shared/beam.glsl")
        )
    };
    ($legacy:literal, $kernel:tt) => {
        concat!(
            "#version 330 core\n",
            coast_types!(),
            coast_kernel!($kernel),
            include_str!(concat!("shared/", $kernel, ".glsl"))
        )
    };
}
#[cfg(all(feature = "coast-sksl", not(feature = "coast-tuned")))]
macro_rules! coast_kernel {
    ($kernel:tt) => {
        include_str!(concat!("shared/", $kernel, ".sksl"))
    };
}
#[cfg(feature = "coast-tuned")]
macro_rules! coast_kernel {
    ("sky") => {
        include_str!("shared/sky.sksl")
    };
    ("paint") => {
        include_str!("shared/paint.sksl")
    };
    ($kernel:tt) => {
        include_str!(concat!("shared/tuned/", $kernel, ".sksl"))
    };
}
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use std::{cell::Cell, f32::consts::FRAC_PI_2, rc::Rc};
fn rgb(c: u32) -> Vec3 {
    Vec3::new((c >> 16) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32) / 255.
}
fn tint(c: u32) -> Vec4 {
    rgb(c).powf(2.2).extend(1.)
}
fn tr(p: Vec3, s: Vec3) -> Mat4 {
    Mat4::from_scale_rotation_translation(s, Quat::IDENTITY, p)
}
fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
const GRID: usize = 16;
const LAP: f32 = 1536.;
const STAND_END: i32 = 108;
const GRID_FRONT: f32 = 2.83;
const STRIPE_OFFSET: f32 = 0.63;
// Leave three metres between pole position marking and timing line.
const START_LINE: f32 = drive::GRID_ORIGIN + drive::grid_slot(GRID - 1).0 + GRID_FRONT + 3.;
const SPEED: f32 = 39.;
const SUN_POWER: f32 = 0.85;
mod drive;
mod sparks;
mod suspension;
use drive::{heading, point};
fn noise(i: i32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9e3779b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85ebca6b);
    (x ^ (x >> 13)) as f32 / u32::MAX as f32
}
fn quad() -> Mesh3D {
    Mesh3D::from_indexed(
        vec![
            [-0.5, -0.5, 0.],
            [0.5, -0.5, 0.],
            [0.5, 0.5, 0.],
            [-0.5, 0.5, 0.],
        ],
        vec![[0., 0., 1.]; 4],
        vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        vec![0, 1, 2, 0, 2, 3],
    )
    .unwrap()
}
fn ribbon(x: f32, width: f32, y: f32) -> Mesh3D {
    let (mut p, mut uv, mut idx) = (vec![], vec![], vec![]);
    for i in 0..=LAP as u32 {
        let d = i as f32;
        for u in [0., 1.] {
            p.push(point(d, x + width * (u - 0.5), y).to_array());
            uv.push([u, d / 12.]);
        }
        let a = i * 2;
        if i != LAP as u32 {
            idx.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }
    Mesh3D::from_indexed(p, vec![[0., 1., 0.]; uv.len()], uv, idx).unwrap()
}
mod circuit;
mod coupe;
mod harbor;
mod hud;
mod landscape;
mod tunnel;
fn tex(side: i32, f: impl Fn(i32, i32) -> [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for y in 0..side {
        for x in 0..side {
            bytes.extend(f(x, y));
        }
    }
    bytes
}
#[derive(Default, Clone)]
struct App {
    controls: drive::Controls,
    pause: Rc<Cell<bool>>,
    fullscreen: bool,
    hidden: bool,
    shadow_off: Rc<Cell<bool>>,
    adaptive: Rc<Cell<bool>>,
    scene_size: Rc<Cell<(i32, i32)>>,
    sharp: Rc<Cell<bool>>,
}
fn colored(
    w: &mut World3D,
    parent: Option<NodeId>,
    mesh: MeshId,
    mat: MaterialId,
    m: Mat4,
    color: u32,
) -> NodeId {
    let id = w.add(parent, mesh, mat, m);
    w.node(id).tint = tint(color);
    // Keep terrain chunks and silhouettes in view through the whole circuit.
    // Only opt into a finite distance together with a gradual fade.
    id
}
fn scene(app: App) -> Build<SkiaWorld3D> {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    #[cfg(all(target_os = "android", feature = "coast-tuned"))]
    // SAFETY: dev/coast-shaders compiled these exact Vulkan sources with NDK
    // glslc and validated each module with spirv-val before packaging.
    unsafe {
        w.set_vulkan_shader_pack(include_bytes!("shared/coast.vkpack"));
    }
    w.sun_direction = v(0.45, 0.287, -0.89).normalize();
    w.sun_color = v(1.43, 1.405, 1.36) * SUN_POWER;
    w.sky_light = v(0.69, 0.81, 0.96);
    w.ground_light = v(0.22, 0.19, 0.24);
    w.fog = Some((v(0.34, 0.46, 0.62), 44., 450.));
    let cube = w.mesh(Mesh3D::cuboid(1., 1., 1.));
    let billboard = w.mesh(quad());
    let mat = w.material(Material3D::default());
    let roadside = w.material(Material3D {
        scenery: true,
        reflected: true,
        ..Default::default()
    });
    let (paint, glass) = circuit::finish(&mut w);
    let lamp = w.material(Material3D {
        shading: Shading::Unlit,
        ..Default::default()
    });
    let mut sponsor = Material3D {
        fragment: Some(circuit::BRAND),
        color: Vec4::new(1.74, 1.74, 1.74, 1.),
        ..Default::default()
    };
    sponsor.textures.insert(
        "baseMap".into(),
        w.texture(Texture::decode(include_bytes!("sponsor.jpg"), false).unwrap()),
    );
    let sponsor = w.material(sponsor);
    circuit::gantry(&mut w, cube, billboard, roadside);
    let mirror = w.material(Material3D {
        shading: Shading::MetallicRoughness,
        metallic: 0.97,
        roughness: 0.115,
        reflectivity: 1.0,
        exposure: 0.76,
        ..Default::default()
    });
    let coupe = coupe::Coupe::new(&mut w, paint, glass, mat, lamp, sponsor, mirror, false);

    let traffic = coupe::Coupe::new(&mut w, paint, glass, mat, lamp, sponsor, mirror, true);
    let curb = circuit::grandstand(&mut w, cube, roadside);
    let sky = w.material(Material3D {
        fragment: Some(concat!(
            coast_stage!("atmosphere.glsl", "sky"),
            include_str!("sky.frag")
        )),
        order: 90,
        double_sided: true,
        depth_write: false,
        ..Default::default()
    });
    let sky_id = w.add(None, cube, sky, Mat4::IDENTITY);
    w.node(sky_id).casts_shadow = false;
    w.mirror_y = Some(-4.5);
    let ripples = w.texture(Texture::rgba(256, 256, landscape::water_normals(), true));
    let mut sea = Material3D {
        order: 80,
        fragment: Some(concat!(
            coast_stage!("atmosphere.glsl", "sky"),
            include_str!("sea.frag")
        )),
        ..Default::default()
    };
    sea.textures.insert("waveMap".into(), ripples);
    let sea = w.material(sea);
    for id in [sky, sea, coupe.tire, traffic.tire] {
        w.material_mut(id)
            .uniforms
            .insert("sunPower".into(), Uniform::Float(SUN_POWER));
    }
    let ocean = w.add(None, cube, sea, tr(v(130., -5., 0.), v(1200., 1., 1400.)));
    w.node(ocean).casts_shadow = false;
    let asphalt = w.texture(Texture::rgba(512, 512, tex(512, landscape::asphalt), true));
    let ao = w.texture(Texture::rgba(
        64,
        64,
        tex(64, |x, _| {
            let b = if !(4..=59).contains(&x) { 130 } else { 245 };
            [b, b, b, 255]
        }),
        true,
    ));
    let mut m = Material3D::default();
    m.shading = Shading::MetallicRoughness;
    m.roughness = 0.84;
    m.shadow_ambient = 0.48;
    m.reflectivity = 0.18;
    for (name, bytes) in [
        (
            "detailMap",
            include_bytes!("asphalt_05_diff.jpg").as_slice(),
        ),
        (
            "normalMap",
            include_bytes!("asphalt_05_nor_gl.jpg").as_slice(),
        ),
    ] {
        m.textures.insert(
            name.into(),
            w.texture(Texture::decode(bytes, true).expect("Asphalt JPEG")),
        );
    }
    // Three repeats across 12 m. Detail gain and bias normalize scanned aggregate.
    m.uniforms.insert(
        "detailParams".into(),
        Uniform::Vec4(Vec4::new(3., 3., 5.1, -0.45)),
    );
    m.textures
        .insert("wearMap".into(), w.texture(landscape::wear()));
    m.uniforms
        .insert("wearRepeat".into(), Uniform::Vec2([1., 12. / LAP]));
    m.textures.insert("baseMap".into(), asphalt);
    m.textures.insert("aoMap".into(), ao);
    let asphalt_mat = w.material(m);
    for (x, width, y, color, material) in [
        (0., 12., 0., 0xffffff, asphalt_mat),
        (0., 15., -0.08, 0xc8ae8a, mat),
        (0., 16., -0.19, 0x49575d, mat),
    ] {
        let strip = w.mesh(ribbon(x, width, y));
        let id = colored(&mut w, None, strip, material, Mat4::IDENTITY, color);
        w.node(id).casts_shadow = false;
    }
    circuit::braking_zones(&mut w);
    landscape::build(&mut w);
    tunnel::build(
        &mut w,
        &[
            asphalt_mat,
            curb,
            paint,
            glass,
            mat,
            roadside,
            sponsor,
            mirror,
            coupe.tire,
            traffic.tire,
        ],
        [paint, glass, mirror],
    );
    let mut finish = Material3D::default();
    finish.textures.insert(
        "baseMap".into(),
        w.texture(Texture::rgba(
            128,
            128,
            tex(128, |x, y| {
                let c = if (x / 4 + y / 64) % 2 == 0 { 231 } else { 6 };
                [c, c, c, 255]
            }),
            false,
        )),
    );
    let finish = w.material(finish);
    let line = w.add(
        None,
        billboard,
        finish,
        Mat4::from_scale_rotation_translation(
            v(11.8, 0.74, 1.),
            Quat::from_rotation_y(heading(START_LINE)) * Quat::from_rotation_x(-FRAC_PI_2),
            point(START_LINE, 0., 0.004),
        ),
    );
    w.node(line).casts_shadow = false;
    // Separate paint geometry leaves aggregate density and road UVs unchanged.
    let mut stripe = |s: f32, x: f32, width: f32, length: f32| {
        let id = colored(
            &mut w,
            None,
            billboard,
            mat,
            Mat4::from_scale_rotation_translation(
                v(width, length, 1.),
                Quat::from_rotation_y(heading(s)) * Quat::from_rotation_x(-FRAC_PI_2),
                point(s, x, 0.008),
            ),
            0xe8e9e0,
        );
        w.node(id).casts_shadow = false;
    };
    for s in [-STRIPE_OFFSET, STRIPE_OFFSET] {
        stripe(START_LINE + s, 0., 11.85, 0.16);
    }
    for i in 0..GRID {
        let (s, x) = drive::grid_slot(i);
        let s = s + drive::GRID_ORIGIN;
        let front = s + GRID_FRONT;
        stripe(front, x, 2.83, 0.16);
        for k in [-1., 1.] {
            stripe(front - 0.76, x + k * 1.34, 0.15, 1.56);
            stripe(s - 2.38, x + k * 1.34, 0.15, 0.84);
        }
    }
    let flag_mat = Material3D {
        scenery: true,
        reflected: true,
        vertex: Some(include_str!("flag.vert")),
        fragment: Some(include_str!("flag.frag")),
        double_sided: true,
        ..Default::default()
    };
    let flag_mat = w.material(flag_mat);
    w.material_mut(flag_mat)
        .uniforms
        .insert("sunPower".into(), Uniform::Float(SUN_POWER));
    let flag = w.mesh(landscape::fabric());
    let (post, steel) = circuit::rail_post(&mut w, mirror);
    for i in 0..(LAP as usize / 2) {
        let d = i as f32 * 2.;

        for k in [-1., 1.] {
            let p = point(d, k * 6.65, 0.);
            let delta = point(d + 2., k * 6.65, 0.) - p;
            let beam = |y: f32, x: f32, h: f32| {
                Mat4::from_scale_rotation_translation(
                    v(x, h, delta.length() + 0.035),
                    Quat::from_rotation_y((-delta.x).atan2(-delta.z)),
                    p + delta * 0.5 + Vec3::Y * y,
                )
            };
            colored(
                &mut w,
                None,
                cube,
                roadside,
                beam(0.52, 0.18, 0.48),
                if i % 4 < 2 { 0xf05536 } else { 0xfff4cd },
            );
            colored(
                &mut w,
                None,
                cube,
                roadside,
                beam(0.93, 0.14, 0.09),
                0xd3e1de,
            );
            colored(
                &mut w,
                None,
                post,
                steel,
                Mat4::from_rotation_translation(Quat::from_rotation_y(heading(d)), p),
                0x667481,
            );
            if i % 3 == 0 && !(tunnel::ENTRY..tunnel::EXIT).contains(&d) {
                colored(
                    &mut w,
                    None,
                    cube,
                    roadside,
                    tr(p - Vec3::Y * 4., v(0.6, 8., 0.66)),
                    0x566176,
                );
            }
            if i % 24 == 0
                && !(tunnel::ENTRY - 12.0..tunnel::EXIT + 12.).contains(&d)
                && (i / 24) % 2 == (k > 0.) as usize
            {
                let pole = colored(
                    &mut w,
                    None,
                    cube,
                    roadside,
                    tr(p + Vec3::Y * 2.45, v(0.078, 4.95, 0.078)),
                    0xd1e3ed,
                );
                let id = colored(
                    &mut w,
                    None,
                    flag,
                    flag_mat,
                    Mat4::from_scale_rotation_translation(
                        v(2.24, 1.29, 1.),
                        Quat::from_rotation_y(
                            heading(d)
                                + if k > 0. {
                                    -0.64
                                } else {
                                    std::f32::consts::PI + 0.64
                                },
                        ),
                        p + v(0., 4.17, 0.),
                    ),
                    [0xf02229, 0x0b4baa, 0xffb405, 0x008d87][(i / 24) % 4],
                );
                w.node(id).data.x = d.rem_euclid(LAP) * 0.43 + k;
                for part in [pole, id] {
                    w.node(part).fade_start = 112.;
                    w.node(part).max_distance = 240.;
                }
            }
        }
    }
    let wing_materials = [paint, mat].map(|id| {
        let mut m = w.material_mut(id).clone();
        m.vertex = Some(include_str!("wing.vert"));
        w.material(m)
    });
    let cars: Vec<_> = (0..GRID)
        .map(|i| {
            (if i < 4 { &coupe } else { &traffic }).spawn(
                &mut w,
                [
                    0xf61928, 0x0082bd, 0xf5b119, 0xeee8da, 0x263d7c, 0x32c598, 0xe03236,
                ][i % 7],
                i % 4,
                wing_materials,
            )
        })
        .collect();
    let glow = w.texture(Texture::rgba(
        32,
        32,
        tex(32, |x, y| {
            let d = ((x as f32 - 15.5).powi(2) + (y as f32 - 15.5).powi(2)).sqrt() / 16.;
            [255, 61, 9, (140. * (1. - d).max(0.).powi(2)) as u8]
        }),
        false,
    ));
    let mut glowmat = Material3D {
        shading: Shading::Unlit,
        blend: Blend::Additive,
        depth_write: false,
        billboard: true,
        double_sided: true,
        ..Default::default()
    };
    glowmat.textures.insert("baseMap".into(), glow);
    let gm = w.material(glowmat);
    let halos = cars
        .iter()
        .map(|car| {
            let id = car.id;
            [-1., 1.].map(|k| {
                let n = w.add(
                    Some(id),
                    billboard,
                    gm,
                    tr(v(k * 0.593, 0.719, 2.23), v(1.12, 0.46, 1.)),
                );
                w.node(n).casts_shadow = false;
                w.node(n).fade_start = 75.;
                w.node(n).max_distance = 135.;
                n
            })
        })
        .collect();
    animate(w, app, cars, sky_id, asphalt_mat, halos)
}

fn animate(
    mut w: World3D,
    app: App,
    cars: Vec<coupe::Car>,
    sky: NodeId,
    asphalt: MaterialId,
    halos: Vec<[NodeId; 2]>,
) -> Build<SkiaWorld3D> {
    let mobile = mobile_profile();
    let adaptive = if mobile { Quality3D::Mobile } else { Quality3D::Desktop };
    // Keep fixed-resolution capture runs comparable across builds.
    app.adaptive.set(mobile || std::env::var_os("COAST_TEST").is_none());
    let mut quality = if app.adaptive.get() { adaptive } else { Quality3D::Full };
    w.set_quality(quality);
    let harbor = harbor::Harbor::new(&mut w);
    let embers = sparks::Sparks::nodes(&mut w);
    let contacts = tunnel::contact_shadows(&mut w);
    let shafts = tunnel::shafts(&mut w);
    let mut last_speed = [None::<f32>; GRID];
    let mut braking_time = [0f32; GRID];
    let mut was_manual = false;
    let mut suspension = [suspension::Ride::default(); GRID];
    let mut motors: Vec<f32> = (0..cars.len()).map(|i| i as f32 * 2.41).collect();
    let mut travel = vec![(None::<Vec3>, 0f32); cars.len()];
    let mut t = 0f32;
    let mut drive = drive::Drive::rolling_start();
    let mut pace = 0f32;
    let mut motor_gain = 1f32;

    let mut frame = 0;
    let mut intervals = vec![];
    let mut costs = vec![];
    // Optional fixed route for like-for-like backend measurements on Android.
    let bench = cfg!(target_os = "android") && option_env!("COAST_BENCH") == Some("1");
    let mut mark = std::time::Instant::now();
    let test = std::env::var_os("COAST_TEST").is_some();
    let path = std::env::var_os("COAST_CAPTURE").map(std::path::PathBuf::from);
    SkiaWorld3D::animated_observed(w, move |w, dt| {
        frame += 1;
        if !mobile {
            let stats = w.stats.get();
            app.scene_size.set((stats.width, stats.height));
        }
        let dt = if bench {
            let s = w.stats.get();
            let now = std::time::Instant::now();
            let elapsed = now.duration_since(mark).as_secs_f32() * 1000.;
            mark = now;
            if frame % 30 == 1 {
                eprintln!("CoastBench {} {s:?}", frame);
            }
            if frame > 1 {
                eprintln!("CoastSample {} {:.3} {:.3}", frame, elapsed, s.cpu_ms);
            }
            app.adaptive.set(frame <= 210 || frame > 300);
            1. / 30.
        } else {
            dt
        };
        if !app.pause.get() {
            // Filter isolated scheduling jitter and cap catch-up after a suspended frame.
            let interval = dt.min(0.05);
            pace = if pace == 0. {
                interval
            } else {
                pace + (interval - pace) * 0.12
            };
            t += pace;
            if !app.controls.manual.get() {
                app.controls.clear();
            }
            drive.update(&app.controls, pace);
            motor_gain = 1. - ((pace - 0.019) * 67.).clamp(0., 0.88);
        } else {
            pace = 0.;
        }
        let d = drive.progress.rem_euclid(LAP as f64) as f32;
        #[cfg(target_os = "android")]
        if option_env!("COAST_TRACE") == Some("1") && frame > 1 && frame < 2400 && !bench {
            let now = std::time::Instant::now();
            let ms = now.duration_since(mark).as_secs_f32() * 1000.;
            mark = now;
            let stats = w.stats.get();
            let inside = (tunnel::ENTRY..tunnel::EXIT).contains(&d);
            eprintln!("CoastLive {} {:.3} {} {} {} {} {:.1}", frame, ms, stats.width, stats.height, inside, app.adaptive.get(), d);
        }
        w.time = t;
        harbor.update(w, t);
        w.shutter = if app.pause.get() || app.sharp.get() {
            0.
        } else {
            1. / 165.
        };
        let shutter = if app.pause.get() || app.sharp.get() {
            0.
        } else {
            drive.speed / 150.
        };
        w.material_mut(asphalt).uv_motion = [0., shutter / 12.];
        let x = drive.x;
        let manual = app.controls.manual.get();
        if manual && !was_manual && app.controls.camera.get() != 3 {
            app.controls.camera.set(2);
        }
        was_manual = manual;
        let center = point(d, x, 0.);
        let mode = app.controls.camera.get();
        // Keep wide view fixed. Shift both eye and aim into turns in chase views.
        let shift = if mode == 1 { 0. } else { drive.camera_shift };
        w.camera.fov_y_degrees = if mode == 3 { 66. } else { 57. };
        if mode == 3 {
            // Windshield view follows driver heading, not track tangent.
            // Keep the horizon stable while suspension moves the hood.
            let rot = Quat::from_rotation_y(drive.yaw);
            w.camera.eye = center + rot * v(shift * 0.075, 1.23, -0.34);
            w.camera.target = w.camera.eye + rot * v(shift * 0.46, -0.84, -12.);
        } else {
            let (dist, height, side) = match mode {
                1 => (14., 7., 0.),
                2 => (6.6, 2.48, 0.),
                _ => (5.85, 1.94, 1.44 * (1. - (x / 5.2).powi(2))),
            };
            let rot = Quat::from_rotation_y(if mode == 2 { drive.yaw } else { heading(d) });
            let back = rot * v(side + shift, height, dist);
            // Pull camera inward near walls while keeping sight line behind player.
            let cross = Quat::from_rotation_y(heading(d)) * Vec3::X;
            let off = x + back.dot(cross);
            w.camera.eye = center + back + cross * (off.clamp(-6.25, 6.25) - off);
            w.camera.target = center + rot * v(shift * 1.25, 0.86, -3.1);
        }
        drive.sparks.draw(
            w,
            &embers,
            Quat::from_rotation_y(drive.yaw) * v(0., 0., -drive.speed),
        );
        w.node(sky).local = tr(w.camera.eye, Vec3::splat(820.));
        let requested = if app.adaptive.get() { adaptive } else { Quality3D::Full };
        if quality != requested {
            quality = requested;
            w.set_quality(quality);
            #[cfg(target_os = "emscripten")]
            if mobile {
                unsafe extern "C" {
                    fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
                }
                let script = if quality == Quality3D::Mobile {
                    c"globalThis.coastCanvas?.(true);0"
                } else {
                    c"globalThis.coastCanvas?.(false);0"
                };
                // Schedule canvas resize after current draw returns.
                unsafe { emscripten_run_script_int(script.as_ptr()); }
            }
        }
        w.shadow = (!app.shadow_off.get()).then_some(ShadowMap3D {
            resolution: quality.shadow_size(),
            span: 105.,
            center: point(d + 26., 0., 0.),
            bias: 0.00015,
            normal_bias: 0.033,
        });
        if bench {
            w.resolution.target_ms = None;
            w.resolution.scale = if quality == Quality3D::Mobile { 0.6 } else { 1. };
        }
        let mut poses = [(Vec3::ZERO, Vec3::ZERO); GRID];
        for (
            i,
            coupe::Car {
                id,
                axles,
                front_right,
                roof,
                rear,
                exhaust,
                wing,
            },
        ) in cars.iter().enumerate()
        {
            // Exterior canopy intersects deck at windshield base.
            w.node(*roof).visible = i != 0 || mode != 3;
            let (z, lane, yaw, speed) = if i == 0 {
                (d, x, drive.yaw, drive.speed)
            } else {
                let r = drive.traffic[i];
                let z = r.s.rem_euclid(LAP as f64) as f32;
                (z, r.x, heading(z) - r.vx.atan2(r.speed.max(5.)), r.speed)
            };
            // Brake pedal drives player LEDs immediately. For AI, ignore small
            // cruise variations and bridge brief gaps in deceleration.
            let previous = last_speed[i].replace(speed).unwrap_or(speed);
            if i == 0 && manual {
                braking_time[i] = if app.controls.braking() { 0.14 } else { 0. };
            } else if pace > 0. {
                braking_time[i] = if previous - speed > pace * 2.4 {
                    0.14
                } else {
                    (braking_time[i] - pace).max(0.)
                };
            }
            let braking = braking_time[i] > 0.;
            // Running strip already saturates red. Lift warm core and glow under braking.
            w.node(*rear).tint = if braking {
                Vec4::new(1., 0.98, 0.76, 1.)
            } else {
                tint(0xffc4ae)
            };
            for halo in halos[i] {
                w.node(halo).tint = if braking {
                    Vec4::new(2.6, 1.8, 1.2, 1.)
                } else {
                    Vec4::new(1., 1., 1., 0.66)
                };
            }
            // Integrate firing vibration continuously across shifts, independent of road position.
            let (_, revs) = drive::rev_band((speed * 3.6).round() as u32);
            let hz = 11. + revs * 11. + noise(i as i32 + 52) * 1.7;
            let motor = &mut motors[i];
            *motor = (*motor + pace * std::f32::consts::TAU * hz) % std::f32::consts::TAU;
            let vibration = (0.41 + 0.59 * revs) * motor_gain;
            if i == 0 {
                app.controls.needle.set(0.0034 * vibration * motor.sin());
            }
            // Rubber mounts isolate exhaust from chassis and wheel hubs.
            w.node(*exhaust).local =
                Mat4::from_translation(v(0.003 * motor.cos(), 0.009 * motor.sin(), 0.) * vibration);
            // Air load increases with speed squared. Per-car phase prevents lockstep flutter.
            let load = (speed / 60.).powi(2).min(1.25);
            let gust = t * (82. + noise(i as i32 + 18) * 17.) + i as f32 * 4.71;
            let flex = 0.0058 * vibration * motor.sin()
                + load * (0.0085 * gust.sin() * motor_gain - 0.003);
            let twist = 0.004 * load * (gust * 1.21 + 0.82).cos() * motor_gain;
            for part in wing {
                let data = &mut w.node(*part).data;
                data.z = flex;
                data.w = twist;
            }
            let here = point(z, lane, 0.);
            poses[i] = (here, Quat::from_rotation_y(yaw) * Vec3::NEG_Z);
            // Use road pose before suspension and engine motion.
            let opacity = tunnel::enclosure(z);
            w.node(shafts[i]).tint.w = opacity;
            let shadows = w.shadow.is_some();
            let contact = w.node(contacts[i]);
            contact.visible = shadows && (cfg!(feature = "coast-tuned") || opacity > 0.);
            if contact.visible {
                // Outdoor map handles car shadow, short tire occlusion remains at ground.
                contact.tint = if cfg!(feature = "coast-tuned") {
                    Vec4::new(opacity, 1., 1., 0.86 + 0.14 * opacity)
                } else {
                    Vec4::new(1., 1., 1., opacity)
                };
                contact.local = Mat4::from_scale_rotation_translation(
                    v(3.2, 5.6, 1.),
                    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-FRAC_PI_2),
                    here + Vec3::Y * 0.012,
                );
            }
            let (previous, phase) = &mut travel[i];
            if let Some(last) = previous.replace(here) {
                let delta = here - last;
                let ds = delta.length();
                if ds < 10. {
                    *phase = (*phase - ds / 0.367) % std::f32::consts::TAU;
                }
            }
            // Isolate hubs from engine tremor as well as suspension travel.
            let tremor = Mat4::from_rotation_translation(
                Quat::from_rotation_z(0.00092 * vibration * motor.cos()),
                v(0.00085 * motor.cos(), 0.00265 * motor.sin(), 0.) * vibration,
            );
            let body = suspension[i].step(z, lane, yaw - heading(z), pace) * tremor;
            let mounts = body.inverse();
            let spin = Quat::from_rotation_x(*phase);
            let mut wheel = |axis, x, z, rotation| {
                w.node(axis).data.x = speed / 0.367 * w.shutter;
                w.node(axis).local = mounts
                    * Mat4::from_rotation_translation(rotation, v(x, 0.359, z));
            };
            wheel(axles[1], 0., 1.32, spin);
            if let Some(right) = *front_right {
                let x = coupe::front_hub_x();
                let angle = if i == 0 { drive.front_angle() } else { 0. };
                let rotation = Quat::from_rotation_y(angle) * spin;
                wheel(axles[0], -x, -1.32, rotation);
                wheel(right, x, -1.32, rotation);
            } else {
                wheel(axles[0], 0., -1.32, spin);
            }
            w.node(*id).local =
                Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), here) * body;
            if i == 0 && mode == 3 {
                w.heat_haze = [None; 2];
            } else if i == 0 {
                let pipes = w.node(*id).local * w.node(*exhaust).local;
                w.heat_haze = [-0.69, 0.69].map(|x| {
                    let start = pipes.transform_point3(v(x, 0.281, 2.245));
                    let length = 0.88 + 0.68 * revs;
                    Some(HeatHaze {
                        start,
                        end: start + pipes.transform_vector3(v(0., 0.12, length)),
                        radius: 0.106,
                        strength: 0.64 + 0.65 * revs,
                        flow_speed: 0.56 * speed,
                    })
                });
            }
        }
        tunnel::headlights(w, &poses, &shafts);
        if frame == 35
            && let Some(p) = path.as_ref()
        {
            w.capture_jpeg(p);
        }
        if test {
            let s = w.stats.get();
            if frame == 40 {
                eprintln!("warm {s:?}");
                assert!(s.batches > 0 && s.shadow_batches > 0 && s.visible > 40 && s.culled > 0);
            }
            if frame > 45 && frame <= 225 {
                intervals.push(dt * 1000.);
                costs.push(s.cpu_ms);
            }
            if frame == 226 {
                intervals.sort_by(f32::total_cmp);
                costs.sort_by(f32::total_cmp);
                eprintln!(
                    "180 intervals median {:.3} ms p95 {:.3} ms, submission median {:.3} ms p95 {:.3} ms; {s:?}",
                    intervals[89], intervals[170], costs[89], costs[170]
                );
                app.controls.camera.set(1);
                app.shadow_off.set(true);
                app.adaptive.set(true);
                w.resolution.scale = 0.7;
                w.msaa = false;
            }
            if frame == 232
                && let Some(p) = path.as_ref()
            {
                w.capture_jpeg(p.with_file_name("coast-wide.jpg"));
            }
            if frame == 237 {
                eprintln!("scaled {s:?}");
                assert_eq!(s.shadow_batches, 0);
                app.controls.camera.set(0);
                app.shadow_off.set(false);
                app.adaptive.set(false);
                w.msaa = true;
            }
            if frame == 252 {
                assert!(s.shadow_batches > 0);
                eprintln!("restored {s:?}");
                std::process::exit(0);
            }
        }
        frame % 3 == 0
    })
}
// Optional diagnostic capture of final Skia composition, including overlay controls.
struct Capture(Cell<u32>, std::path::PathBuf);
impl drawnui::Control for Capture {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        use drawnui::skia::{AlphaType, ColorType, Data, EncodedImageFormat, ImageInfo, images};
        self.0.set(self.0.get().saturating_add(1));
        if self.0.get() != 245 {
            return;
        }
        let size = (
            cx.rect.width().round() as i32,
            cx.rect.height().round() as i32,
        );
        let info = ImageInfo::new(size, ColorType::RGBA8888, AlphaType::Opaque, None);
        let stride = size.0 as usize * 4;
        let mut data = vec![0; stride * size.1 as usize];
        if cx.canvas.read_pixels(&info, &mut data, stride, (0, 0)) {
            let im = images::raster_from_data(&info, Data::new_copy(&data), stride).unwrap();
            let jpg = im.encode(None, EncodedImageFormat::JPEG, 94).unwrap();
            std::fs::write(self.1.with_file_name("coast-ui.jpg"), jpg.as_bytes()).unwrap();
        }
    }
}
fn mobile_profile() -> bool {
    #[cfg(all(feature = "coast-tuned", target_os = "emscripten"))]
    let mobile = {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        // Read once at startup. HUD remains at native resolution.
        unsafe { emscripten_run_script_int(c"globalThis.coastMobile ? 1 : 0".as_ptr()) != 0 }
    };
    #[cfg(not(all(feature = "coast-tuned", target_os = "emscripten")))]
    let mobile = cfg!(all(feature = "coast-tuned", target_os = "android"));
    mobile
}

fn build(a: &mut App) -> Build<SkiaLayout> {
    let compact = mobile_profile() || cfg!(target_os = "android");
    let mut last_size = (0, 0);
    let toggle = |state: Rc<Cell<bool>>, off: &'static str, on: &'static str| {
        let watch = state.clone();
        SkiaButton::new(off)
            .corner_radius(18)
            .font_size(13)
            .height_request(38)
            .width_request(if compact {
                103
            } else {
                126
            })
            .background_color(Color::from_argb(230, 16, 31, 44))
            .text_color(Color::WHITE)
            .observe(move |me, _: &App| me.set_text(if watch.get() { on } else { off }))
            .on_tapped(move |_, _: &mut App, _| state.set(!state.get()))
    };
    SkiaLayout::new().fill().children((
        scene(a.clone()).fill(),
        SkiaLayout::new()
            .fill()
            .observe(|me, a: &App| me.set_is_visible(!a.hidden))
            .children((
                SkiaLabel::new("Build 3")
                    .observe(move |me, a: &App| {
                        let size = a.scene_size.get();
                        if !compact && size != last_size && size.0 > 0 {
                            last_size = size;
                            me.set_text(format!("Build 3  ·  3D {} × {}", size.0, size.1));
                        }
                    })
                    .horizontal_options(LayoutOptions::End)
                    .margin((0., if cfg!(target_os = "android") { 64. } else { 105. }, 20., 0.))
                    .padding((8, 3, 8, 3))
                    .font_size(11)
                    .text_color(Color::from_rgb(225, 235, 242))
                    .background_color(Color::from_argb(165, 11, 30, 45))
                    .input_transparent(true)
                    .z_index(1),
                SkiaLabelFps::new()
                    .horizontal_options(LayoutOptions::End)
                    .margin(20)
                    .padding((13, 9, 13, 9))
                    .font_size(14)
                    .text_color(Color::from_rgb(112, 239, 209))
                    .background_color(Color::from_argb(225, 11, 30, 45))
                    .z_index(1),
                Build::new(hud::Instruments(a.controls.clone()))
                    .fill()
                    .input_transparent(true)
                    .z_index(1),
                SkiaButton::new("Fullscreen")
                    .width_request(108)
                    .height_request(35)
                    .corner_radius(16)
                    .font_size(13)
                    .horizontal_options(LayoutOptions::End)
                    .margin((0., 64., 20., 0.))
                    .text_color(Color::WHITE)
                    .background_color(Color::from_argb(220, 11, 30, 45))
                    .observe(|me, a: &App| {
                        me.set_is_visible(!cfg!(target_os = "android"));
                        me.set_text(if a.fullscreen {
                            "Windowed"
                        } else {
                            "Fullscreen"
                        })
                    })
                    .on_tapped(|_, _: &mut App, cx| cx.set_fullscreen(!cx.is_fullscreen())),
                SkiaLayout::row()
                    .horizontal_options(LayoutOptions::Center)
                    .vertical_options(LayoutOptions::End)
                    .margin(18)
                    .spacing(8)
                    .children((
                        toggle(a.controls.manual.clone(), "Take wheel", "Autopilot"),
                        toggle(a.pause.clone(), "Pause", "Play"),
                        SkiaButton::new("Camera")
                            .width_request(if compact {
                                103
                            } else {
                                126
                            })
                            .height_request(38)
                            .font_size(13)
                            .corner_radius(18)
                            .text_color(Color::WHITE)
                            .background_color(Color::from_argb(230, 16, 31, 44))
                            .observe(move |me, a: &App| {
                                me.set_text(
                                    (if compact {
                                        ["Offset", "Wide", "Rear", "Driver"]
                                    } else {
                                        ["Offset  /  C", "Wide  /  C", "Rear  /  C", "Driver  /  C"]
                                    })[a.controls.camera.get() as usize],
                                )
                            })
                            .on_tapped(|_, a: &mut App, _| a.controls.cycle_view()),
                        toggle(
                            a.shadow_off.clone(),
                            if compact {
                                "Shade on"
                            } else {
                                "Shadows on"
                            },
                            if compact {
                                "Shade off"
                            } else {
                                "Shadows off"
                            },
                        ),
                        toggle(
                            a.adaptive.clone(),
                            if compact {
                                "Full res"
                            } else {
                                "Full resolution"
                            },
                            "Adaptive",
                        ),
                        toggle(a.sharp.clone(), "Blur on", "Blur off"),
                    )),
            )),
        std::env::var_os("COAST_CAPTURE")
            .map(|p| {
                Build::new(Capture(Cell::new(0), p.into()))
                    .fill()
                    .input_transparent(true)
                    .z_index(10)
            })
            .into_iter()
            .collect::<Vec<_>>(),
    ))
}
fn ui() -> Ui<App> {
    let ui = Ui::new(App::default(), build);
    ui.on_fullscreen_changed(|a, on, _| a.fullscreen = on)
        .on_window_focus(|a, focus, _| {
            if !focus {
                a.controls.clear();
            }
        })
        .on_key_down(|a, e, cx| {
            if e.key == "KeyH" && !e.repeat && !e.modifiers().ctrl && !e.modifiers().meta {
                a.hidden = !a.hidden;
                return true;
            }
            if e.key == "KeyF" && !e.repeat && !e.modifiers().ctrl && !e.modifiers().meta {
                cx.set_fullscreen(!cx.is_fullscreen());
                return true;
            }
            !e.modifiers().ctrl
                && !e.modifiers().meta
                && a.controls.key(e.key, true, &a.pause, e.repeat)
        })
        .on_key_up(|a, e, _| a.controls.key(e.key, false, &a.pause, false))
        .font_bytes(
            "Default",
            include_bytes!("../../../examples/model3d/assets/OpenSans-Regular.ttf"),
        )
}
pub fn run() {
    drawnui::run_sized("Coast / DrawnUI World3D", 1152., 648., || Box::new(ui()));
}

#[cfg(test)]
#[test]
fn fullscreen_round_trip() {
    let mut host = drawnui::testing::Headless::new(ui(), 1152, 648, 1.);
    for state in [true, false] {
        assert!(host.key_down("KeyF", Default::default()));
        assert_eq!(host.take_fullscreen_request(), Some(state));
        host.fullscreen(state);
        host.key_up("KeyF", Default::default());
    }
}

#[cfg(all(test, feature = "coast-sksl"))]
#[test]
fn shared_kernels_compile_as_sksl() {
    for source in [
        coast_kernel!("beam"),
        coast_kernel!("shaft"),
        coast_kernel!("contact"),
        coast_kernel!("paint"),
        coast_kernel!("sky"),
        coast_kernel!("wheel"),
    ] {
        let code = format!("{source}\nhalf4 main(float2 p) {{ return half4(1); }}");
        drawnui::skia::RuntimeEffect::make_for_shader(&code, None).unwrap();
    }
}
