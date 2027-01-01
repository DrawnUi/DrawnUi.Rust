//! The scenes the Metal and the Vulkan renderer are tested with, and what has to be seen in them.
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

/// Hot air over a striped wall, with a red box in front of half of it.
pub(crate) fn check_haze(samples: u32, mut shoot: impl FnMut(&mut World3D, &str) -> Vec<u8>) {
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
}
