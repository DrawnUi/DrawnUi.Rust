//! Render each requested face into reusable color scratch. Copy only that face
//! and regenerate its mip chain before any main-view receiver reads the cube.
use super::*;

pub(super) struct Probe {
    pub image: Img,
    pub size: i32,
    pub identity: Rc<()>,
    pub center: Vec3,
    pub next: u8,
    pub valid: bool,
}

impl Probe {
    pub fn prepare(
        slot: &mut Option<Self>,
        c: &Context,
        probe: Option<&crate::world::ReflectionProbe>,
    ) -> Result<()> {
        if slot.as_ref().map(|p| p.size) == probe.map(|p| p.size) {
            return Ok(());
        }
        if let Some(old) = slot.take() {
            check(unsafe { c.prep.dev.device.queue_wait_idle(c.prep.queue) })?;
            c.free_image(&old.image);
        }
        if let Some(p) = probe {
            let size = p.size;
            let image = ok(c.upload_rgba(
                &vec![0; (size * size * 24) as usize],
                size as u32,
                size as u32,
                6,
            ))?;
            *slot = Some(Self {
                image,
                size,
                identity: p.identity.clone(),
                center: p.center,
                next: 0,
                valid: false,
            });
        }
        Ok(())
    }

    // SAFETY: callers record on owning queue outside render pass. Both images
    // start and finish shader-readable. Source has only one level and layer.
    pub unsafe fn store(
        &self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        src: vk::Image,
        face: u8,
        clear: bool,
    ) {
        const DST: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        const SRC: vk::ImageLayout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        let side = self.size;
        let levels = 32 - (side as u32).leading_zeros();
        let cube = self.image.image;
        let aspect = vk::ImageAspectFlags::COLOR;
        let region = |level, count, base, n| {
            vk::ImageSubresourceRange::default()
                .aspect_mask(aspect)
                .base_mip_level(level)
                .level_count(count)
                .base_array_layer(base)
                .layer_count(n)
        };
        let layer = |level, base| {
            vk::ImageSubresourceLayers::default()
                .aspect_mask(aspect)
                .mip_level(level)
                .base_array_layer(base)
                .layer_count(1)
        };
        let sync = |image, range, before, after, src_access, dst_access, src_stage, dst_stage| {
            let barrier = vk::ImageMemoryBarrier::default()
                .image(image)
                .subresource_range(range)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .old_layout(before)
                .new_layout(after)
                .src_access_mask(src_access)
                .dst_access_mask(dst_access);
            unsafe {
                d.cmd_pipeline_barrier(
                    cmd,
                    src_stage,
                    dst_stage,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier],
                )
            }
        };
        let index = face as u32;
        let scratch = region(0, 1, 0, 1);
        let to_dst = |r| {
            sync(
                cube,
                r,
                READ,
                DST,
                A::SHADER_READ,
                A::TRANSFER_WRITE,
                S::FRAGMENT_SHADER,
                S::TRANSFER,
            )
        };
        let done = |r| {
            sync(
                cube,
                r,
                DST,
                READ,
                A::TRANSFER_WRITE,
                A::SHADER_READ,
                S::TRANSFER,
                S::FRAGMENT_SHADER,
            )
        };
        if clear {
            // Unvisited faces must contribute zero coverage after replacement or teleport.
            for i in 0..6 {
                if i == index {
                    continue;
                }
                let r = region(0, levels, i, 1);
                to_dst(r);
                unsafe {
                    d.cmd_clear_color_image(
                        cmd,
                        cube,
                        DST,
                        &vk::ClearColorValue { float32: [0.; 4] },
                        &[r],
                    )
                };
                done(r);
            }
        }
        to_dst(region(0, levels, index, 1));
        sync(
            src,
            scratch,
            READ,
            SRC,
            A::COLOR_ATTACHMENT_WRITE,
            A::TRANSFER_READ,
            S::COLOR_ATTACHMENT_OUTPUT,
            S::TRANSFER,
        );
        let copy = vk::ImageCopy::default()
            .src_subresource(layer(0, 0))
            .dst_subresource(layer(0, index))
            .extent(vk::Extent3D {
                width: side as u32,
                height: side as u32,
                depth: 1,
            });
        unsafe { d.cmd_copy_image(cmd, src, SRC, cube, DST, &[copy]) };
        sync(
            src,
            scratch,
            SRC,
            READ,
            A::TRANSFER_READ,
            A::COLOR_ATTACHMENT_WRITE,
            S::TRANSFER,
            S::COLOR_ATTACHMENT_OUTPUT,
        );
        let offsets = |level: u32| {
            [
                vk::Offset3D::default(),
                vk::Offset3D {
                    x: side >> level,
                    y: side >> level,
                    z: 1,
                },
            ]
        };
        for n in 1..levels {
            let prev = region(n - 1, 1, index, 1);
            sync(
                cube,
                prev,
                DST,
                SRC,
                A::TRANSFER_WRITE,
                A::TRANSFER_READ,
                S::TRANSFER,
                S::TRANSFER,
            );
            let blit = vk::ImageBlit::default()
                .src_subresource(layer(n - 1, index))
                .dst_subresource(layer(n, index))
                .src_offsets(offsets(n - 1))
                .dst_offsets(offsets(n));
            unsafe { d.cmd_blit_image(cmd, cube, SRC, cube, DST, &[blit], vk::Filter::LINEAR) };
            sync(
                cube,
                prev,
                SRC,
                READ,
                A::TRANSFER_READ | A::TRANSFER_WRITE,
                A::SHADER_READ,
                S::TRANSFER,
                S::FRAGMENT_SHADER,
            );
        }
        done(region(levels - 1, 1, index, 1));
    }
}
