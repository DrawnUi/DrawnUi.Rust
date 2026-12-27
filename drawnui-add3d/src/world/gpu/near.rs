//! The near shadow maps (`near_shadows`): the layers of one depth texture.
use super::*;

pub(super) struct Maps {
    fbo: gl::Framebuffer,
    depth: gl::Texture,
    size: (i32, i32),
    /// What each layer shows (`sun_shadow_key`); `None` = draw it.
    keys: [Option<u64>; 2],
    /// Where each lies in the far map (`near_shadows::places`); a map that is not there lies
    /// outside of everything.
    pub places: [Vec3; 2],
}

const NOWHERE: Vec3 = Vec3::new(0., -1., -1.);

impl Maps {
    unsafe fn new(g: &Context, size: i32, layers: i32) -> Result<Self, String> {
        unsafe {
            let depth = g.create_texture()?;
            let ty = gl::TEXTURE_2D_ARRAY;
            g.active_texture(gl::TEXTURE14);
            g.bind_texture(ty, Some(depth));
            g.tex_image_3d(ty, 0, gl::DEPTH_COMPONENT24 as i32, size, size, layers, 0, gl::DEPTH_COMPONENT, gl::UNSIGNED_INT, Slice(None));
            for (name, value) in [
                (gl::TEXTURE_MIN_FILTER, gl::LINEAR),
                (gl::TEXTURE_MAG_FILTER, gl::LINEAR),
                (gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE),
                (gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE),
                (gl::TEXTURE_COMPARE_MODE, gl::COMPARE_REF_TO_TEXTURE),
                (gl::TEXTURE_COMPARE_FUNC, gl::LEQUAL),
            ] {
                g.tex_parameter_i32(ty, name, value as i32);
            }
            let fbo = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            g.draw_buffers(&[gl::NONE]);
            g.read_buffer(gl::NONE);
            Ok(Self { fbo, depth, size: (size, layers), keys: [None; 2], places: [NOWHERE; 2] })
        }
    }

    pub unsafe fn free(self, g: &Context) {
        unsafe {
            g.delete_framebuffer(self.fbo);
            g.delete_texture(self.depth);
        }
    }
}

impl Resources {
    /// Draws the layers that changed and binds them; without near maps nothing is kept.
    pub(super) unsafe fn draw_near(&mut self, g: &Context, w: &World3D, casters: &[Draw], view: Mat4, light: Option<Mat4>, s: &mut Stats) -> Result<(), String> {
        let (Some(spans), Some(light), Some(map)) = (w.active_near_shadows(), light, w.shadow) else {
            if let Some(old) = self.near.take() {
                unsafe { old.free(g) }
            }
            return Ok(());
        };
        let size = (map.resolution, 1 + (spans[1] > 0.) as i32);
        unsafe {
            if self.near.as_ref().is_none_or(|n| n.size != size) {
                if let Some(old) = self.near.take() {
                    old.free(g);
                }
                self.near = Some(Maps::new(g, size.0, size.1)?);
            }
            let places = near_shadows::places(w, view, light);
            for (i, place) in places.into_iter().enumerate() {
                let near = self.near.as_mut().unwrap();
                near.places[i] = place.unwrap_or(NOWHERE);
                let Some(place) = place else { continue };
                let matrix = near_shadows::matrix(light, place);
                let mine: Vec<Draw> = casters.iter().filter(|d| d.near & 1 << i != 0).copied().collect();
                let key = sun_shadow_key(w, matrix, &mine, |m| self.changed_meshes.contains(&m));
                if key.is_some() && key == near.keys[i] && !w.warming_shaders() {
                    continue;
                }
                near.keys[i] = key;
                let (fbo, depth) = (near.fbo, near.depth);
                g.active_texture(gl::TEXTURE14);
                g.bind_texture(gl::TEXTURE_2D_ARRAY, None);
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
                g.framebuffer_texture_layer(gl::FRAMEBUFFER, gl::DEPTH_ATTACHMENT, Some(depth), 0, i as i32);
                g.viewport(0, 0, size.0, size.0);
                g.depth_mask(true);
                g.clear(gl::DEPTH_BUFFER_BIT);
                self.pass(g, w, &mine, matrix, Mat4::IDENTITY, true, None, s)?;
            }
            g.active_texture(gl::TEXTURE14);
            g.bind_texture(gl::TEXTURE_2D_ARRAY, self.near.as_ref().map(|n| n.depth));
        }
        Ok(())
    }
}
