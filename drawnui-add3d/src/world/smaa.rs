use super::*;
macro_rules! pass {
    ($p:literal) => { pass!("", $p) };
    ($head:expr, $p:literal) => {
        (
            include_str!("motion.vert"),
            concat!(
                "#version 330 core\n",
                $head,
                include_str!("smaa/kernel.glsl"),
                "\n",
                include_str!($p)
            ),
        )
    };
}
pub(crate) static STAGES: [Key; 3] = [
    pass!("smaa/edge.glsl"),
    pass!("smaa/weight.glsl"),
    pass!("smaa/blend.glsl"),
];
/// The edge pass with depth predication (SMAA's own): the luma threshold is raised where the depth
/// does not step and lowered where it does, so texture detail on one surface (a crowd, letters)
/// keeps its pixels while geometry edges are smoothed. Used where a one-sample depth texture of
/// the main pass exists anyway; plain luma edges elsewhere. The depth is compared as the logarithm
/// of the view distance, so steps far away count as much as near ones. `depthRange` = near, far,
/// 1 for an orthographic camera. Threshold and scale are SMAA's reference values; the strength
/// is raised from 0.4 to 0.85, so where the depth steps the luma threshold falls to 0.03 and dark
/// outlines on dark ground (a wall top against a night sky) are smoothed too. A bend in depth (the
/// slope turns by more than half, away from any step) counts as a depth edge, so a convex corner
/// (a bar's lit top against its dark front, luma step 0.12-0.2) is smoothed like an outline, while
/// texture on one surface (a plate, a crowd, a floor seen flat) keeps the raised threshold.
pub(crate) static EDGE_DEPTH: Key = pass!(
    concat!(
        "#define SMAA_PREDICATION 1\n",
        "#define SMAA_PREDICATION_THRESHOLD 0.01\n",
        "#define SMAA_PREDICATION_SCALE 2.0\n",
        "#define SMAA_PREDICATION_STRENGTH 0.85\n",
        "#define SMAA_PREDICATION_BEND 0.5\n",
        "uniform vec3 depthRange;\n",
        "vec3 SMAAPredicationDepth(vec3 d){float n=depthRange.x,f=depthRange.y;",
        "vec3 z=depthRange.z>0.5?n+d*(f-n):2.*n*f/(f+n-(2.*d-1.)*(f-n));",
        "return log(max(z,vec3(1e-6)));}\n",
        "#define SMAA_PREDICATION_DEPTH 1\n"
    ),
    "smaa/edge_depth.glsl"
);
/// `depthRange` for [`EDGE_DEPTH`].
pub(crate) fn depth_range(c: &Camera3D) -> Uniform {
    Uniform::Vec3(Vec3::new(c.near, c.far, if c.ortho_height.is_some() { 1. } else { 0. }))
}
/// SMAA's precomputed area (160x560, RG) and search (64x16, R) tables.
pub(crate) static AREA: &[u8] = include_bytes!("smaa/Area.bin");
pub(crate) static SEARCH: &[u8] = include_bytes!("smaa/Search.bin");
#[cfg(not(world_metal))]
pub(super) struct Buffers {
    edge: Post,
    weight: Post,
    area: gl::Texture,
    search: gl::Texture,
}
#[cfg(not(world_metal))]
unsafe fn drop_post(g: &Context, p: Post) {
    unsafe {
        g.delete_vertex_array(p.vao);
        g.delete_framebuffer(p.fbo);
        g.delete_texture(p.texture);
    }
}
#[cfg(not(world_metal))]
unsafe fn table(
    g: &Context,
    w: i32,
    h: i32,
    internal: u32,
    format: u32,
    data: &[u8],
) -> Result<gl::Texture, String> {
    unsafe {
        let t = g.create_texture()?;
        g.bind_texture(gl::TEXTURE_2D, Some(t));
        for k in [gl::TEXTURE_MIN_FILTER, gl::TEXTURE_MAG_FILTER] {
            g.tex_parameter_i32(gl::TEXTURE_2D, k, gl::LINEAR as i32);
        }
        for k in [gl::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_T] {
            g.tex_parameter_i32(gl::TEXTURE_2D, k, gl::CLAMP_TO_EDGE as i32);
        }
        g.tex_image_2d(
            gl::TEXTURE_2D,
            0,
            internal as i32,
            w,
            h,
            0,
            format,
            gl::UNSIGNED_BYTE,
            Slice(Some(data)),
        );
        Ok(t)
    }
}
#[cfg(not(world_metal))]
impl Buffers {
    pub(super) unsafe fn new(g: &Context, x: i32, y: i32) -> Result<Self, String> {
        unsafe {
            let area = table(
                g,
                160,
                560,
                gl::RG8,
                gl::RG,
                AREA,
            )?;
            let search = table(
                g,
                64,
                16,
                gl::R8,
                gl::RED,
                SEARCH,
            )
            .inspect_err(|_| g.delete_texture(area))?;
            let edge = finish::surface(g, x, y).inspect_err(|_| {
                g.delete_texture(area);
                g.delete_texture(search);
            })?;
            let weight = match finish::surface(g, x, y) {
                Ok(p) => p,
                Err(e) => {
                    drop_post(g, edge);
                    g.delete_texture(area);
                    g.delete_texture(search);
                    return Err(e);
                }
            };
            Ok(Self {
                edge,
                weight,
                area,
                search,
            })
        }
    }
    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            drop_post(g, self.edge);
            drop_post(g, self.weight);
            g.delete_texture(self.area);
            g.delete_texture(self.search);
        }
    }
    pub(super) unsafe fn draw(
        &self,
        g: &Context,
        programs: &mut HashMap<ProgramId, Program>,
        input: gl::Texture,
        depth: Option<gl::Texture>,
        camera: &Camera3D,
        x: i32,
        y: i32,
        s: &mut Stats,
    ) -> Result<(gl::Texture, gl::Framebuffer), String> {
        unsafe {
            g.disable(gl::BLEND);
            g.disable(gl::DEPTH_TEST);
            g.disable(gl::CULL_FACE);
            g.viewport(0, 0, x, y);
            let metrics =
                Uniform::Vec4(Vec4::new(1. / x as f32, 1. / y as f32, x as f32, y as f32));
            // Final blend reads weights only, so edge storage can hold final color.
            // With the main pass's one-sample depth: the predicated edge pass.
            let edge = depth.map_or((STAGES[0], self.area), |d| (EDGE_DEPTH, d));
            for (i, (target, textures)) in [
                (&self.edge, [input, edge.1, self.search]),
                (&self.weight, [self.edge.texture, self.area, self.search]),
                (&self.edge, [input, self.weight.texture, self.search]),
            ]
            .into_iter()
            .enumerate()
            {
                let key = if i == 0 { edge.0 } else { STAGES[i] };
                let p = match programs.entry(key.into()) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, key)?),
                };
                g.bind_framebuffer(gl::FRAMEBUFFER, Some(target.fbo));
                g.bind_vertex_array(Some(target.vao));
                if i == 0 {
                    g.clear_color(0., 0., 0., 0.);
                    g.clear(gl::COLOR_BUFFER_BIT);
                }
                g.use_program(Some(p.0));
                uniform(g, p, "metrics", &metrics);
                if i == 0 && depth.is_some() {
                    uniform(g, p, "depthRange", &depth_range(camera));
                }
                for (unit, (name, tex)) in ["sourceTex", "tableA", "tableB"]
                    .into_iter()
                    .zip(textures)
                    .enumerate()
                {
                    g.active_texture(gl::TEXTURE0 + unit as u32);
                    g.bind_texture(gl::TEXTURE_2D, Some(tex));
                    uniform(g, p, name, &Uniform::Int(unit as i32));
                }
                g.draw_arrays(gl::TRIANGLES, 0, 3);
                s.batches += 1;
            }
            g.active_texture(gl::TEXTURE0);
            Ok((self.edge.texture, self.edge.fbo))
        }
    }
}
