//! The scenes the OpenGL, Metal and Vulkan renderers are tested with, and what has to be seen in them.
//! Pictures are 960 x 640 RGBA rows, top row first.
use super::*;

/// How many values of `a` are at least `by` above those of `b`.
pub(crate) fn above(a: &[u8], b: &[u8], by: i32) -> usize {
    a.iter().zip(b).filter(|(a, b)| **a as i32 - **b as i32 >= by).count()
}

fn lit(v: f32) -> Material3D {
    Material3D { shading: Shading::MetallicRoughness, color: Vec4::new(v, v, v, 1.), roughness: 0.8, exposure: 1., ..Default::default() }
}

fn start(samples: u32) -> World3D {
    let mut world = World3D::new(Camera3D::perspective(50., 0.1, 400.));
    world.camera.eye = Vec3::new(1., 2.2, 7.);
    world.camera.target = Vec3::new(0., 0.8, 0.);
    world.sun_direction = Vec3::new(0.5, 0.8, 0.35).normalize();
    world.sun_color = Vec3::splat(1.2);
    world.sky_light = Vec3::splat(0.5);
    world.ground_light = Vec3::splat(0.4);
    world.clear = Vec3::new(0.1, 0.2, 0.4);
    world.msaa = samples > 1;
    world.msaa_samples = samples as _;
    // The checks count pixels of the effect itself, without smoothed edges.
    world.smaa_auto = false;
    world.shutter = 0.;
    world
}

/// A box in a corner, a lamp and a row of thin posts: for ambient occlusion, HDR and near shadows.
pub(crate) fn corner(samples: u32) -> World3D {
    let mut world = start(samples);
    world.shadow = Some(ShadowMap3D { resolution: 1024, span: 150., center: Vec3::ZERO, bias: 0.0006, normal_bias: 0.2 });
    world.screen_reflections = Some(Default::default());
    world.post_processing = Some(PostProcessing3D { bloom: 0.5, blur_pixels: 0.5, focus_distance: 7., focus_range: 40., ..Default::default() });
    let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
    let ground = world.material(Material3D { roughness: 0.15, screen_reflection: 0.8, ..lit(0.35) });
    let wall = world.material(lit(0.9));
    let lamp = world.material(Material3D { emissive: Vec3::new(12., 3., 1.), ..lit(0.1) });
    let mut put = |m, size: [f32; 3], at: [f32; 3]| world.add(None, mesh, m, Mat4::from_scale_rotation_translation(size.into(), glam::Quat::IDENTITY, at.into()));
    put(ground, [120., 0.2, 120.], [0., -0.1, 0.]);
    put(wall, [8., 3., 0.3], [0., 1.5, -2.]);
    put(wall, [1.2, 1.2, 1.2], [-1.6, 0.6, -1.]);
    put(lamp, [0.3, 0.3, 0.3], [1.8, 1.6, -1.6]);
    for i in 0..12 {
        put(wall, [0.05, 1., 0.05], [-1. + i as f32 * 0.3, 0.5, 2.]);
    }
    world
}

/// Draws `corner` plain, with each effect alone and with all; `shoot` gives the picture of a world.
pub(crate) fn check_corner(samples: u32, mut shoot: impl FnMut(&mut World3D, &str) -> Vec<u8>) {
    let mut world = corner(samples);
    let mut shoot = |name: &str, ao: bool, hdr: bool, near: [f32; 2]| {
        world.ambient_occlusion = ao.then_some(AmbientOcclusion3D { radius: 0.6, intensity: 2. });
        world.hdr = hdr;
        world.near_shadows = near;
        shoot(&mut world, name)
    };
    let plain = shoot("plain", false, false, [0.; 2]);
    let ao = shoot("ambient", true, false, [0.; 2]);
    assert!(above(&plain, &ao, 15) > 1500, "corners are darker: {}", above(&plain, &ao, 15));
    assert!(above(&ao, &plain, 15) < 200, "nothing gets brighter: {}", above(&ao, &plain, 15));
    let hdr = shoot("hdr", false, true, [0.; 2]);
    assert!(above(&hdr, &plain, 15) > 1500 || above(&plain, &hdr, 15) > 1500, "the lamp glows on its own");
    let near = shoot("near", false, false, [12., 45.]);
    assert!(above(&plain, &near, 25) > 500, "thin shadows are darker: {}", above(&plain, &near, 25));
    shoot("all", true, true, [12., 45.]);
}

/// A striped wall without any red, with a red box in front of half of it.
pub(crate) fn haze_wall(samples: u32) -> World3D {
    let mut world = start(samples);
    world.shutter = 0.012;
    let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
    let flat = |r, g, b| Material3D { shading: Shading::Unlit, color: Vec4::new(r, g, b, 1.), ..Default::default() };
    let (dark, light, red) = (world.material(flat(0., 0.05, 0.1)), world.material(flat(0., 0.8, 0.9)), world.material(flat(0.9, 0., 0.)));
    let mut put = |m, size: [f32; 3], at: [f32; 3]| world.add(None, mesh, m, Mat4::from_scale_rotation_translation(size.into(), glam::Quat::IDENTITY, at.into()));
    put(dark, [12., 8., 0.2], [0., 1., -2.2]);
    for i in 0..50 {
        put(light, [0.06, 8., 0.1], [-3. + i as f32 * 0.12, 1., -2.]);
    }
    put(red, [0.5, 0.9, 0.3], [0.4, 1.3, 2.]);
    world.time = 0.4;
    world
}

/// Hot air between the wall and the box.
pub(crate) fn check_haze(samples: u32, mut shoot: impl FnMut(&mut World3D, &str) -> Vec<u8>) {
    let mut world = haze_wall(samples);
    let plain = shoot(&mut world, "haze-off");
    world.heat_haze[0] = Some(HeatHaze { start: Vec3::new(-1.2, 1., 0.), end: Vec3::new(1.6, 1., 0.), radius: 0.35, strength: 12., flow_speed: 12. });
    let hazed = shoot(&mut world, "haze-on");
    let is_red = |p: &[u8]| p[0] > 60;
    let (mut bent, mut changed, mut boxed) = (0, 0, 0);
    for (a, b) in plain.chunks_exact(4).zip(hazed.chunks_exact(4)) {
        boxed += is_red(a) as usize;
        if a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 8) {
            bent += 1;
            changed += (is_red(a) || is_red(b)) as usize;
        }
    }
    assert!(bent > 4000, "the stripes behind the air bend: {bent} pixels");
    assert!(boxed > 3000, "the box is in the picture: {boxed} pixels");
    // Edges smoothed by MSAA mix box and wall in one pixel.
    assert!(changed * 50 < boxed, "the box in front of the air stays as it is: {changed} of {boxed} pixels changed");
    // The wall has no red: beside the box none may appear, not even from its smoothed edge.
    let jet = |strength, flow_speed| Some(HeatHaze { start: Vec3::new(-1.2, 1., 0.), end: Vec3::new(1.6, 1., 0.), radius: 0.35, strength, flow_speed });
    let back = HeatHaze { start: Vec3::new(1.9, 1.3, 0.), end: Vec3::new(-0.9, 1.3, 0.), radius: 0.35, strength: 3., flow_speed: 12. };
    for (name, haze) in [
        ("haze-1", [jet(1., 0.), None]),
        ("haze-3", [jet(3., 0.), None]),
        ("haze-12", [jet(12., 0.), None]),
        ("haze-flow", [jet(3., 12.), None]),
        ("haze-second", [None, Some(back)]),
        ("haze-both", [jet(3., 12.), Some(back)]),
    ] {
        world.heat_haze = haze;
        let hazed = shoot(&mut world, name);
        let leaked = plain.chunks_exact(4).zip(hazed.chunks_exact(4)).filter(|(a, b)| a[0] <= 2 && b[0] > 8).count();
        let bent = plain.chunks_exact(4).zip(hazed.chunks_exact(4)).filter(|(a, b)| a[1].abs_diff(b[1]) > 8).count();
        println!("{samples}x {name}: {leaked} red pixels beside the box, {bent} bent");
        assert!(bent > 1000, "{name}: the wall bends, {bent} pixels");
        assert!(leaked == 0, "{name}: the box gives the air no color, {leaked} pixels");
    }
    // The same with the camera's own blur on top: both pictures are the second frame of one move.
    let (eye, target, time) = (world.camera.eye, world.camera.target, world.time);
    let moved = [[None; 2], [jet(3., 0.), Some(back)]].map(|haze| {
        world.heat_haze = haze;
        for (step, name) in [(0., "haze-still"), (1., if haze[0].is_some() { "haze-moving" } else { "haze-off-moving" })] {
            world.time = time + step * 0.016;
            world.camera.eye = eye + Vec3::X * 0.06 * step;
            world.camera.target = target + Vec3::X * 0.06 * step;
            if step > 0. { return shoot(&mut world, name); }
            shoot(&mut world, name);
        }
        unreachable!()
    });
    let leaked = moved[0].chunks_exact(4).zip(moved[1].chunks_exact(4)).filter(|(a, b)| a[0] <= 2 && b[0] > 8).count();
    println!("{samples}x haze-moving: {leaked} red pixels beside the box");
    assert!(leaked == 0, "haze-moving: the box gives the air no color, {leaked} pixels");
    (world.camera.eye, world.camera.target, world.time) = (eye, target, time);
    world.heat_haze = [None; 2];
    assert!(shoot(&mut world, "haze-off-again") == plain, "without the air the picture is the first one again");
}

/// Lit smoke on both sides of a wall: the sun reaches the right one, the left one is in the wall's shadow.
pub(crate) fn smoke(samples: u32) -> (World3D, [MaterialId; 2]) {
    let mut world = start(samples);
    world.shadow = Some(ShadowMap3D { resolution: 1024, span: 24., center: Vec3::ZERO, bias: 0.0006, normal_bias: 0.05 });
    world.time = 0.7;
    let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
    let (ground, wall) = (world.material(lit(0.35)), world.material(lit(0.7)));
    for (m, size, at) in [(ground, [40., 0.2, 40.], [0., -0.1, 0.]), (wall, [0.3, 3., 6.], [0., 1.5, 0.])] {
        world.add(None, mesh, m, Mat4::from_scale_rotation_translation(size.into(), glam::Quat::IDENTITY, at.into()));
    }
    let plume = ParticleSystem3D {
        count: 60, extent: Vec3::new(0.15, 0.05, 0.15), velocity: Vec3::Y * 1.2, spread: Vec3::new(0.2, 0.15, 0.2), lifetime: 2., size: [0.4, 1.1],
        color: Vec4::new(0.8, 0.8, 0.8, 0.35), lit: 1., exposure: 1., ..Default::default()
    };
    let materials = [-1.3, 1.7].map(|x| {
        let id = world.add_particles(None, Vec3::new(x, 0.1, 1.), plume).unwrap();
        world.node(id).geometry.unwrap().1
    });
    (world, materials)
}

pub(crate) fn check_smoke(samples: u32, mut shoot: impl FnMut(&mut World3D, &str) -> Vec<u8>) {
    let (mut world, materials) = smoke(samples);
    let shaded = shoot(&mut world, "smoke-shaded");
    for m in materials {
        world.material_mut(m).receives_shadow = false;
    }
    let plain = shoot(&mut world, "smoke-plain");
    let (mut left, mut right, mut brighter) = (0, 0, 0);
    for (i, (a, b)) in plain.chunks_exact(4).zip(shaded.chunks_exact(4)).enumerate() {
        let darker = a[1] as i32 - b[1] as i32;
        *if i % 960 < 430 { &mut left } else { &mut right } += (darker > 12) as usize;
        brighter += (darker < -3) as usize;
    }
    assert!(left > 4000, "smoke behind the wall is darker: {left} pixels");
    assert!(right * 50 < left, "smoke in the sun stays as it is: {right} pixels changed");
    assert!(brighter == 0, "nothing gets brighter: {brighter}");
    world.shadow = None;
    shoot(&mut world, "smoke-no-map");
}

/// Objects with a look of their own in SkSL (`MaterialShader3D`) beside the library's material
/// that gives the same picture: every hook, a picture, an array, a moved point and its shadow.
pub(crate) fn check_hooks(samples: u32, mut shoot: impl FnMut(&mut World3D, &str) -> Vec<u8>) {
    let scene = |hooks: bool| {
        let mut world = start(samples);
        world.shadow = Some(ShadowMap3D { resolution: 1024, span: 24., center: Vec3::ZERO, bias: 0.0006, normal_bias: 0.05 });
        world.set_local_environment(Some(LocalEnvironment::new(Vec3::ZERO, Vec3::splat(30.), 1., Vec3::new(0.1, 0.05, 0.), Vec3::new(0.3, 0.6, 1.)).unwrap()));
        let pixels = (0..64 * 64).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, if (i / 8 + i / 512) % 2 == 0 { 220 } else { 30 }, 255]).collect();
        let art = world.texture(Texture::rgba(64, 64, pixels, true));
        let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
        let mut put = |plain: Material3D, own: Material3D, sksl: &'static str, rise: f32, size: [f32; 3], at: [f32; 3]| {
            let mut m = plain;
            let mut at = Vec3::from(at);
            if hooks {
                m = own;
                let shader = MaterialShader3D::new([sksl]);
                m.shader = Some(if sksl.contains("RAW") { shader.raw() } else { shader });
                m.shader.as_ref().unwrap().check().unwrap();
            } else {
                at.y += rise;
            }
            let m = world.material(m);
            world.add(None, mesh, m, Mat4::from_scale_rotation_translation(size.into(), glam::Quat::IDENTITY, at));
        };
        let unlit = |r, g, b| Material3D { shading: Shading::Unlit, color: Vec4::new(r, g, b, 1.), ..Default::default() };
        let glow = Vec3::new(0.3, 0.1, 0.02);
        let vectors = Uniform::Vectors(vec![Vec4::ZERO, glow.extend(0.), glow.extend(0.) * 0.5]);
        let pictured = |name: &str| Material3D { textures: [(name.to_string(), art)].into(), ..unlit(1., 1., 1.) };
        // The ground: `surface`.
        put(lit(0.35), lit(0.7), "void surface(inout Surface3D s) { s.color *= .5; }", 0., [40., 0.2, 40.], [0., -0.1, 0.]);
        // Light of its own in `added`, from an array read in a loop.
        put(
            Material3D { emissive: glow, ..lit(0.5) },
            Material3D { uniforms: [("glows".to_string(), vectors.clone())].into(), ..lit(0.5) },
            "uniform float4 glows[3]; void added(inout Surface3D s, inout Light3D l, inout float3 rgb) { for (int i = 1; i < 2; i++) rgb += glows[i].rgb; }",
            0., [0.9, 0.9, 0.9], [-2.4, 0.45, 0.],
        );
        // The same light through `light`, and half the mirror through `mirror`.
        let shiny = |reflectivity| Material3D { metallic: 0.5, roughness: 0.3, reflectivity, ..lit(0.5) };
        put(
            Material3D { emissive: glow, ..shiny(0.4) },
            Material3D { uniforms: [("glows".to_string(), vectors)].into(), ..shiny(0.8) },
            "uniform float4 glows[3]; void light(inout Surface3D s, inout Light3D l) { l.extra = glows[2].rgb * 2.; } void mirror(inout Surface3D s, inout Light3D l, inout Mirror3D m) { m.color *= .5; }",
            0., [0.9, 0.9, 0.9], [-1.1, 0.45, 0.],
        );
        // Raised by its points, with its shadow; the surface gets a value from them.
        put(
            lit(0.6), lit(1.),
            "uniform float4 iCustom; void vertex(inout Vertex3D v) { v.position.y += .8; v.custom.x = .6; } void surface(inout Surface3D s) { s.color *= iCustom.x; }",
            0.72, [0.9, 0.9, 0.9], [0.2, 0.45, 0.],
        );
        // A picture on an unlit wall, `finish` after it, and a glow as it is written.
        put(pictured("baseMap"), pictured("art"), "uniform shader art; uniform float2 iUV; void surface(inout Surface3D s) { s.color = art.eval(iUV).rgb; }", 0., [2., 2., 0.2], [-1.5, 1.6, -2.]);
        put(unlit(0.1, 0.3, 0.2), unlit(0.2, 0.6, 0.4), "void finish(inout Surface3D s, inout Light3D l, inout float3 rgb) { rgb *= .5; }", 0., [1.2, 2., 0.2], [0.6, 1.6, -2.]);
        let light = |r, g, b| Material3D { blend: Blend::Additive, ..unlit(r, g, b) };
        put(light(0.2, 0.1, 0.05), light(1., 1., 1.), "/* RAW */ void surface(inout Surface3D s) { s.color = pow(float3(.2, .1, .05), float3(1. / 2.2)); s.alpha = 1.; }", 0., [0.8, 0.8, 0.8], [1.8, 1.2, 0.5]);
        world
    };
    let (plain, own) = (shoot(&mut scene(false), "hooks-library"), shoot(&mut scene(true), "hooks-sksl"));
    let apart = plain.iter().zip(&own).filter(|(a, b)| a.abs_diff(**b) > 3).count();
    // A moved corner can land one pixel beside on an edge.
    assert!(apart < 400, "the hooks draw what the library draws: {apart} values differ");
}

/// Two neon signs, strength 7 and 20, over a dark wet road in an HDR frame: in the planar mirror
/// (`mirror`), else in plain screen reflections.
pub(crate) fn neon(samples: u32, mirror: bool) -> World3D {
    let mut world = start(samples);
    world.sun_color = Vec3::splat(0.05);
    world.sky_light = Vec3::splat(0.02);
    world.ground_light = Vec3::splat(0.02);
    world.clear = Vec3::splat(0.01);
    world.hdr = true;
    world.screen_reflections = Some(Default::default());
    let mesh = world.mesh(crate::Mesh3D::cuboid(1., 1., 1.));
    let road = world.material(Material3D { roughness: 0.05, screen_reflection: 0.6, planar_receiver: mirror, ..lit(0.1) });
    world.add(None, mesh, road, Mat4::from_scale_rotation_translation(Vec3::new(40., 0.2, 40.), glam::Quat::IDENTITY, Vec3::new(0., -0.1, 0.)));
    let mut plane = PlanarReflection::new(0., 1).unwrap();
    for (strength, x) in [(7., -1.5), (20., 1.5)] {
        let sign = world.material(Material3D { emissive: Vec3::new(1., 0.15, 0.4) * strength, ..lit(0.) });
        plane.include(world.add(None, mesh, sign, Mat4::from_scale_rotation_translation(Vec3::new(1.2, 1., 0.2), glam::Quat::IDENTITY, Vec3::new(x, 1.2, -1.))));
    }
    world.set_planar_reflection(mirror.then_some(plane));
    world
}

/// A mirrored lamp keeps its color (`neon`).
pub(crate) fn check_neon(samples: u32, mut shoot: impl FnMut(&mut World3D, &str) -> Vec<u8>) {
    for (mirror, name) in [(true, "neon-mirror"), (false, "neon-screen")] {
        let picture = shoot(&mut neon(samples, mirror), name);
        // The road below the signs, left and right half.
        for half in 0..2 {
            let (mut sum, mut count) = ([0u32; 3], 0);
            for y in 370..600 {
                for x in half * 480..(half + 1) * 480 {
                    let p = &picture[(y * 960 + x) * 4..][..3];
                    if p[0] > 60 {
                        count += 1;
                        sum.iter_mut().zip(p).for_each(|(s, v)| *s += *v as u32);
                    }
                }
            }
            assert!(count > 2000, "{name}: sign {half} is in the road: {count} pixels");
            let [r, g, b] = sum.map(|s| s / count);
            println!("{samples}x {name} sign {half}: {r} {g} {b}");
            assert!(r > 200 && g + 12 < r && g + 8 < b, "{name}: sign {half} keeps its pink in the road: {r} {g} {b}");
        }
    }
    // A grainy road: the lines stay whole and bright.
    let picture = shoot(&mut neon_lines(samples, true), "neon-lines");
    let bright = picture[150 * 960 * 4..].chunks_exact(4).filter(|p| p[0] > 200).count();
    println!("{samples}x neon-lines: {bright} bright pixels");
    assert!(bright > 3000, "the lines are in the road: {bright} pixels");
}

/// Thin neon lines over a wet road with the grain of asphalt, seen from a camera that moves a few
/// pixels a frame (`neon_step`).
pub(crate) fn neon_lines(samples: u32, mirror: bool) -> World3D {
    let mut world = neon(samples, mirror);
    world.materials.iter_mut().for_each(|m| m.emissive = Vec3::ZERO);
    let noise = |x: usize, y: usize| {
        let h = (x as u32 % 1024).wrapping_mul(374761393) ^ (y as u32 % 1024).wrapping_mul(668265263);
        ((h ^ (h >> 13)).wrapping_mul(1274126177) >> 24) as f32 / 255. - 0.5
    };
    let bump = |x: usize, y: usize| {
        let wide: f32 = (0..16).map(|i| noise(x / 8 + i % 4, y / 8 + i / 4)).sum();
        (127.5 + 90. * (wide / 4. + 0.5 * noise(x, y))) as u8
    };
    let grain = (0..1024 * 1024).flat_map(|i| {
        let (x, y) = (i % 1024, i / 1024);
        [bump(x, y), bump(x + 77, y + 31), 230, 255]
    });
    let normal = world.texture(Texture::rgba(1024, 1024, grain.collect(), true));
    let mut road = Material3D { roughness: 0.12, screen_reflection: 0.8, planar_receiver: mirror, screen_normal_strength: 1.2, ..lit(0.1) };
    road.textures.insert("normalMap".into(), normal);
    let (mesh, road) = (world.mesh(crate::Mesh3D::cuboid(1., 1., 1.)), world.material(road));
    let boxed = |size: Vec3, at: Vec3| Mat4::from_scale_rotation_translation(size, glam::Quat::IDENTITY, at);
    world.add(None, mesh, road, boxed(Vec3::new(10., 0.2, 10.), Vec3::new(0., -0.05, 2.)));
    let mut plane = PlanarReflection::new(0.05, 2).unwrap();
    let (pink, warm) = (Vec3::new(7., 1.5, 2.), Vec3::new(7., 5.5, 2.5));
    for (light, x, y, w, h) in [(pink, -0.9, 1.2, 0.09, 1.2), (pink, -0.5, 1.2, 0.6, 0.09), (warm, 0.4, 1.2, 0.09, 1.4), (warm, 1., 1.9, 1.2, 0.09), (warm, 1.6, 1.2, 0.09, 1.4)] {
        let line = world.material(Material3D { emissive: light, ..lit(0.) });
        plane.include(world.add(None, mesh, line, boxed(Vec3::new(w, h, 0.05), Vec3::new(x, y, -1.))));
    }
    world.set_planar_reflection(mirror.then_some(plane));
    neon_step(&mut world, 0);
    world
}

pub(crate) fn neon_step(world: &mut World3D, frame: usize) {
    let t = frame as f32;
    world.camera.eye = Vec3::new(0.013 * t, 4., 3.2 - 0.021 * t);
    world.camera.target = Vec3::new(0.013 * t, 0., 0.5 - 0.021 * t);
}

/// Frames of `neon_lines` (960 x 640 RGBA, top row first): how far a pixel of the mirrored lines
/// stands out from the frame before and the frame after, as a share of their light.
pub(crate) fn sparkle(frames: &[Vec<u8>]) -> f32 {
    let top = |f: &[u8], i: usize| f[i * 4..][..3].iter().copied().max().unwrap() as f32;
    let (mut bright, mut jump) = (0f32, 0f32);
    for three in frames.windows(3) {
        // The road, without the signs above it.
        for i in 150 * 960..640 * 960 {
            let [a, b, c] = [0, 1, 2].map(|k| top(&three[k], i));
            // The dark road shows about 15.
            bright += (b - 15.).max(0.);
            jump += if (b - a) * (b - c) > 0. { (b - a).abs().min((b - c).abs()) } else { 0. };
        }
    }
    assert!(bright > 0., "the lines are in the road");
    jump / bright
}
