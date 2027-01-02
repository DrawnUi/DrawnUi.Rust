//! On a real device: `dev/android-tests.ps1` runs them on a connected phone.
use super::*;
use crate::world::effect_scenes;

/// A device of its own, with nothing of Skia or a window.
fn context() -> Box<Context> {
    unsafe {
        let entry = ash::Entry::load().unwrap();
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
        let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).unwrap();
        let physical = instance.enumerate_physical_devices().unwrap()[0];
        let family = instance.get_physical_device_queue_family_properties(physical).iter()
            .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS)).unwrap() as u32;
        let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.])];
        let device = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues), None).unwrap();
        let queue = device.get_device_queue(family, 0);
        let c = Context::from_handles(drawnui::VulkanHandles {
            instance: instance.handle().as_raw(),
            physical_device: physical.as_raw(),
            device: device.handle().as_raw(),
            queue: queue.as_raw(),
            queue_family: family,
            hardware_buffers: false,
            sampler_ycbcr_conversion: false,
            sampler_anisotropy: false,
        }, 1);
        Box::new(c.expect("a Vulkan context"))
    }
}

/// A drawn picture as rows of RGBA, top row first.
fn read(c: &Context, image: vk::Image, size: ISize) -> Vec<u8> {
    let bytes = (size.width * size.height * 4) as usize;
    let buffer = c.buffer_with(vk::BufferUsageFlags::TRANSFER_DST, &vec![0; bytes]).unwrap();
    c.once(|cmd| unsafe {
        let d = &c.prep.dev.device;
        let to = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let step = |old, new| vk::ImageMemoryBarrier::default().image(image).subresource_range(range).old_layout(old).new_layout(new)
            .src_access_mask(A::MEMORY_WRITE).dst_access_mask(A::MEMORY_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED).dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        let all = S::ALL_COMMANDS;
        d.cmd_pipeline_barrier(cmd, all, all, vk::DependencyFlags::empty(), &[], &[], &[step(READ, to)]);
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width: size.width as u32, height: size.height as u32, depth: 1 });
        d.cmd_copy_image_to_buffer(cmd, image, to, buffer.buffer, &[region]);
        d.cmd_pipeline_barrier(cmd, all, all, vk::DependencyFlags::empty(), &[], &[], &[step(to, READ)]);
    }).unwrap();
    // SAFETY: a mapped, coherent buffer of that size, written by finished commands.
    let data = unsafe { std::slice::from_raw_parts(buffer.mapped as *const u8, bytes) };
    let rows = data.chunks_exact(size.width as usize * 4).rev().flatten().copied().collect();
    c.free_buffer(&buffer);
    rows
}

/// A world's second frame. Checked on the way: what is drawn was warmed up, still frames are the
/// same, and shadow maps that did not change are kept, the ones of the frames that warm up too.
fn shoot(c: &mut Context, w: &mut World3D, name: &str) -> Vec<u8> {
    let size = ISize::new(960, 640);
    let mut r = Resources::default();
    let mut serial = 0;
    let mut frame = |r: &mut Resources, c: &mut Context, w: &World3D| {
        serial += 1;
        let mut s = Stats::default();
        let image = r.frame(c, w, size, 1.5, &mut s, serial, false).unwrap();
        (image.map(|i| read(c, i, size)), s.shadow_batches)
    };
    w.warm_up_shaders();
    let w = &*w;
    let started = std::time::Instant::now();
    let mut all = 0;
    while w.warming_shaders() {
        all += frame(&mut r, c, w).1;
        assert!(started.elapsed().as_secs() < 120, "{name}: the warm-up never ends");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let pipelines = |r: &Resources| r.programs.values().map(|p| p.pipelines.len()).sum::<usize>();
    let warmed = pipelines(&r);
    let (first, drawn) = frame(&mut r, c, w);
    all += drawn;
    let (second, again) = frame(&mut r, c, w);
    assert!(first.is_some() && first == second, "{name}: two still frames are the same");
    // A caster that moves its own points can change without its node moving: its map is drawn every frame.
    let moves = w.materials.iter().any(|m| m.own_vertex());
    assert!(w.shadow.is_none() || (all > 0 && (moves || again == 0)), "{name}: still shadow maps are drawn once ({all}, then {again} draws)");
    assert_eq!(pipelines(&r), warmed, "{name}: everything was warmed up");
    assert!(!w.refused.any(), "{name}: the driver took every shader");
    unsafe { c.prep.dev.device.device_wait_idle().unwrap() };
    r.free(c);
    let first = first.unwrap();
    if let Some(dir) = std::env::var_os("ADD3D_SHOTS") {
        std::fs::write(std::path::Path::new(&dir).join(format!("vulkan-{}x-{name}.rgba", w.msaa_samples as u32)), &first).unwrap();
    }
    first
}

#[test]
fn effects_on_vulkan() {
    let mut c = context();
    for samples in [1, 4] {
        effect_scenes::check_corner(samples, |w, name| shoot(&mut c, w, name));
        effect_scenes::check_haze(samples, |w, name| shoot(&mut c, w, name));
        effect_scenes::check_smoke(samples, |w, name| shoot(&mut c, w, name));
        effect_scenes::check_hooks(samples, |w, name| shoot(&mut c, w, name));
        effect_scenes::check_neon(samples, |w, name| shoot(&mut c, w, name));
    }
}
