//! Opt-in Catalyst WorldCheck timing hooks. Ordinary builds never retain or wait on a command buffer.
use super::*;
use crate::Mesh3D;
use crate::world::*;
use glam::{Mat4, Vec3};
type Commands = Retained<ProtocolObject<dyn MTLCommandBuffer>>;
thread_local! {
    static LAST: RefCell<Option<(Commands,usize)>> = const { RefCell::new(None) };
    static NATIVE: RefCell<Option<(MetalHost, World3D, NodeId)>> = const { RefCell::new(None) };
}

pub(super) fn record(cmd: &Commands, samples: usize) {
    LAST.with_borrow_mut(|last| *last = Some((cmd.clone(), samples)));
}

/// Wait for exactly the frame just submitted. Return GPU duration in milliseconds.
#[unsafe(no_mangle)]
pub extern "C" fn dui_bench_wait(samples: usize) -> f64 {
    let Some((cmd, actual)) = LAST.take() else {
        return -1.;
    };
    cmd.waitUntilCompleted();
    if cmd.status() != MTLCommandBufferStatus::Completed || actual != samples {
        return -1.;
    }
    (cmd.GPUEndTime() - cmd.GPUStartTime()) * 1000.
}

/// SAFETY: Metal handles must belong to the same live device and queue.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dui_bench_begin(device: *const c_void, queue: *const c_void) -> usize {
    let Some(mut host) = (unsafe { MetalHost::new(device, queue) }) else {
        return 0;
    };
    // Same dimensions, materials and effect settings as examples/worldcheck/android.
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
        Mat4::from_rotation_y(f as f32 * 0.022) * Mat4::from_translation(Vec3::new(0., 0.20, 0.34))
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

    let Ok(warm) = host.renderer.warm_now(&host.context, &w) else {
        return 0;
    };
    NATIVE.set(Some((host, w, hand)));
    warm.ready
}

#[unsafe(no_mangle)]
pub extern "C" fn dui_bench_draw(i: u32, width: i32, height: i32, reset: u8) -> *const c_void {
    if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
        return std::ptr::null();
    }
    NATIVE.with_borrow_mut(|slot| {
        let Some((host, w, hand)) = slot else {
            return std::ptr::null();
        };
        if reset != 0 {
            w.reset_motion_history();
            w.shutter = 0.;
            w.set_object_motion(*hand, false);
            w.set_reflection_probe(None);
            w.set_planar_reflection(None);
            w.screen_reflections = None;
            w.post_processing = None;
            w.volumetric_fog = None;
        }
        w.time = i as f32 / 60.;
        w.node(*hand).local = Mat4::from_rotation_y(i as f32 * 0.022)
            * Mat4::from_translation(Vec3::new(0., 0.2, 0.34));
        host.frame(
            w,
            ISize::new(width, height),
            width as f32 / height as f32,
            &mut Stats::default(),
        )
        .unwrap_or(std::ptr::null())
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn dui_bench_end() {
    NATIVE.take();
    LAST.take();
}
