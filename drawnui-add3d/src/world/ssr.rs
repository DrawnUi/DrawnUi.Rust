//! Resolve once, redraw only marked opaque surfaces with matching depth.
use super::*;

pub(crate) static KEY: Key = (
    VS,
    concat!(
        "#version 330 core\n",
        include_str!("wetness.sksl"),
        include_str!("ssr.sksl"),
        include_str!("ssr.frag")
    ),
);

pub(crate) fn surface_normal(m: &Material3D) -> Option<(TextureId, Vec3)> {
    let strength = m.screen_normal_strength;
    if !strength.is_finite() || strength <= 0. {
        return None;
    }
    let id = *m.textures.get("normalMap")?;
    let (x, y) = match m.uniforms.get("detailParams") {
        Some(Uniform::Vec4(tile)) if m.textures.contains_key("detailMap") => (tile.x, tile.y),
        _ => (1., 1.),
    };
    Some((id, Vec3::new(x, y, strength.min(2.))))
}

pub(crate) fn receiver(m: &Material3D) -> bool {
    m.screen_reflection > 0.
        && m.screen_reflection.is_finite()
        && m.vertex.is_none()
        && m.blend == Blend::Opaque
        && !m.billboard
        && m.depth_test
        && m.depth_write
        && m.polygon_offset.is_none()
        && m.alpha_cutoff == 0.
}

pub(crate) fn active(w: &World3D, draws: &[Draw]) -> Option<ScreenReflections> {
    let mut opts = w.screen_reflections.filter(|_| w.feature_enabled(WorldFeatures3D::SSR))?;
    if w.camera.ortho_height.is_some()
        || !opts.distance.is_finite()
        || opts.distance <= 0.
        || !opts.thickness.is_finite()
        || opts.thickness <= 0.
        || !draws
            .iter()
            .any(|d| d.opacity == 255 && receiver(&w.materials[d.mat.0]))
    {
        return None;
    }
    opts.steps = opts.steps.clamp(4, 64);
    Some(opts)
}

#[cfg(not(world_metal))]
pub(super) struct SceneCopy {
    pub(super) fb: gl::Framebuffer,
    pub(super) color: gl::Texture,
    pub(super) depth: gl::Texture,
}
#[cfg(not(world_metal))]
impl SceneCopy {
    pub(super) unsafe fn new(g: &Context, x: i32, y: i32) -> Result<Self, String> {
        unsafe {
            let fb = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
            let color = texture(g, x, y, gl::RGBA8, false, None)
                .inspect_err(|_| g.delete_framebuffer(fb))?;
            let depth = texture(g, x, y, gl::DEPTH_COMPONENT24, false, None).inspect_err(|_| {
                g.delete_texture(color);
                g.delete_framebuffer(fb);
            })?;
            for filter in [gl::TEXTURE_MIN_FILTER, gl::TEXTURE_MAG_FILTER] {
                g.tex_parameter_i32(gl::TEXTURE_2D, filter, gl::NEAREST as i32);
            }
            for (slot, tex) in [
                (gl::COLOR_ATTACHMENT0, color),
                (gl::DEPTH_ATTACHMENT, depth),
            ] {
                g.framebuffer_texture_2d(gl::FRAMEBUFFER, slot, gl::TEXTURE_2D, Some(tex), 0);
            }
            let result = Self { fb, color, depth };
            if let Err(e) = complete(g) {
                result.free(g);
                return Err(e);
            }
            Ok(result)
        }
    }
    pub(super) unsafe fn free(self, g: &Context) {
        unsafe {
            g.delete_framebuffer(self.fb);
            g.delete_texture(self.depth);
            g.delete_texture(self.color);
        }
    }
}
// Only copied alpha is scratch. Original alpha carries motion depth.
#[cfg(not(world_metal))]
pub(super) static MASK: Key = (
    VS,
    "#version 330 core\nout vec4 frag; void main(){frag=vec4(1.);}",
);

#[cfg(any(test, not(world_metal)))]
fn keep_planar_target(w: &World3D) -> bool {
    w.feature_enabled(WorldFeatures3D::SSR | WorldFeatures3D::PLANAR) && w.screen_reflections.is_some() && w.planar_reflection.is_some()
}

pub(crate) fn selected_plane<'a>(w:&'a World3D,draws:&[Draw],enabled:bool)->Option<&'a PlanarReflection>{
    w.planar_reflection.as_ref().filter(|p| {
                w.feature_enabled(WorldFeatures3D::PLANAR | WorldFeatures3D::SSR) &&
                enabled
                    && !p.roots.is_empty()
                    && w.camera.eye.y > p.y
                    && draws.iter().any(|d| {
                        let m = &w.materials[d.mat.0];
                        d.opacity == 255 && m.planar_receiver && receiver(m)
                    })
            })
}

#[cfg(any(test,target_os="android",world_metal))]
pub(crate) static DEPTH_MASK: Key = (VS, "#version 330 core
uniform sampler2D opaqueDepth;
out vec4 frag;
//!include world/receiver_depth.sksl
void main(){
    if(!sameReceiver(gl_FragCoord.z,texelFetch(opaqueDepth,ivec2(gl_FragCoord.xy),0).r)) discard;
    frag=vec4(1.);
}");

/// What the planar mirror draws behind one group of selected objects, scissored to `rect`:
/// the walls and other opaque things a reflected ray finds behind them.
pub(crate) struct Behind {
    /// Target fraction `[x0, y0, x1, y1]`, rows counted as the target stores them (the same
    /// on GL, Vulkan and Metal: Metal's translated vertex stage flips clip Y).
    pub(crate) rect: [f32; 4],
    pub(crate) draws: Vec<Draw>,
}

/// How far past a selected object's own mirrored rectangle the mirror also draws what lies behind
/// it, in parts of that rectangle's larger side: rays that pass beside it reach the floor there.
const BEHIND_MARGIN: f32 = 0.5;

impl Behind {
    /// The scissor of `rect` on a `x` by `y` target: (x, y, width, height), at least one pixel.
    pub(crate) fn pixels(&self, x: i32, y: i32) -> (i32, i32, i32, i32) {
        let [x0, y0, x1, y1] = self.rect;
        let (a, b) = ((x0 * x as f32).floor() as i32, (y0 * y as f32).floor() as i32);
        let (c, d) = ((x1 * x as f32).ceil() as i32, (y1 * y as f32).ceil() as i32);
        (a.clamp(0, x), b.clamp(0, y), (c.min(x) - a.max(0)).max(1), (d.min(y) - b.max(0)).max(1))
    }
}

/// The rectangle a draw covers in `view`, as target fractions; the whole target when part of it
/// lies behind the camera.
fn screen_rect(w: &World3D, d: &Draw, view: Mat4) -> [f32; 4] {
    let m = &w.meshes[d.mesh.0];
    let matrix = Mat4::from_cols_array(d.instance[..16].try_into().unwrap());
    let center = matrix.transform_point3(m.center);
    let r = m.radius
        * (matrix.x_axis.length_squared() + matrix.y_axis.length_squared() + matrix.z_axis.length_squared()).sqrt();
    let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for i in 0..8 {
        let corner = center + Vec3::new(if i & 1 == 0 { -r } else { r }, if i & 2 == 0 { -r } else { r }, if i & 4 == 0 { -r } else { r });
        let c = view * corner.extend(1.);
        if c.w <= 1e-4 {
            return [0., 0., 1., 1.];
        }
        let (x, y) = (0.5 + 0.5 * c.x / c.w, 0.5 + 0.5 * c.y / c.w);
        rect = [rect[0].min(x), rect[1].min(y), rect[2].max(x), rect[3].max(y)];
    }
    [rect[0].max(0.), rect[1].max(0.), rect[2].min(1.), rect[3].min(1.)]
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The groups: one rectangle per group of selected objects whose widened rectangles touch.
/// One rectangle around all of them would make the walls' draws grow.
fn groups(w: &World3D, objects: &[Draw], view: Mat4) -> Vec<[f32; 4]> {
    let mut groups: Vec<[f32; 4]> = Vec::new();
    for o in objects {
        let [x0, y0, x1, y1] = screen_rect(w, o, view);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let m = BEHIND_MARGIN * (x1 - x0).max(y1 - y0);
        let mut rect = [(x0 - m).max(0.), (y0 - m).max(0.), (x1 + m).min(1.), (y1 + m).min(1.)];
        // Merge with every group it touches, until none is left to merge.
        while let Some(i) = groups.iter().position(|g| overlap(*g, rect)) {
            let g = groups.swap_remove(i);
            rect = [rect[0].min(g[0]), rect[1].min(g[1]), rect[2].max(g[2]), rect[3].max(g[3])];
        }
        groups.push(rect);
    }
    groups
}

/// The four side planes of the part of `view` a group's rectangle covers (inside: >= 0).
fn group_planes(view: Mat4, [x0, y0, x1, y1]: [f32; 4]) -> [Vec4; 4] {
    let row = |i| view.row(i);
    let (u0, u1, v0, v1) = (2. * x0 - 1., 2. * x1 - 1., 2. * y0 - 1., 2. * y1 - 1.);
    [row(0) - row(3) * u0, row(3) * u1 - row(0), row(1) - row(3) * v0, row(3) * v1 - row(1)]
}

/// Whether a sphere may reach into a group's part of the view.
fn sphere_in(planes: &[Vec4; 4], center: Vec3, radius: f32) -> bool {
    planes.iter().all(|p| p.truncate().dot(center) + p.w >= -radius * p.truncate().length())
}

/// The draws a planar pass adds behind its selected objects, and their triangles.
pub(crate) fn behind_cost(w: &World3D, behind: &[Behind]) -> (usize, usize) {
    behind.iter().flat_map(|b| &b.draws).fold((0, 0), |(n, t), d| (n + 1, t + w.meshes[d.mesh.0].range.len() / 3))
}

pub(crate) fn subjects(
    w: &World3D,
    plane: &PlanarReflection,
    vp: Mat4,
    reflected: Mat4,
) -> (Vec<Draw>, Vec<Draw>, Vec<Behind>) {
    let mut selected = vec![false; w.nodes.len()];
    for id in &plane.roots {
        if let Some(v) = selected.get_mut(id.0) {
            *v = true;
        }
    }
    let mut mask = Vec::new();
    let (mut objects, _) = collect_with(
        w,
        reflected,
        None,
        &mut Stats::default(),
        Some(ExtraView::Mask(vp, &mut mask)),
        |i, n, _, _| {
            if n.parent.is_some_and(|p| selected[p.0]) {
                selected[i] = true;
            }
            selected[i]
        },
    );
    let eligible = |o: &Draw| {
        let m = &w.materials[o.mat.0];
        m.blend == Blend::Opaque
            && m.depth_test
            && m.depth_write
            && !m.planar_receiver
            && !m.billboard
            && o.opacity == 255
    };
    objects.retain(eligible);
    mask.retain(eligible);
    mask.sort_unstable_by_key(|d| (d.mat, d.mesh));
    let groups = groups(w, &objects, reflected);
    if groups.is_empty() {
        return (objects, mask, Vec::new());
    }
    // A second walk only for what lies behind: nodes whose sphere reaches into a group's part of
    // the mirrored view, everything else is turned away before any bounds or draw is made.
    let planes: Vec<[Vec4; 4]> = groups.iter().map(|g| group_planes(reflected, *g)).collect();
    let (mut others, _) = collect_with(w, reflected, None, &mut Stats::default(), None, |i, n, matrix, _| {
        if selected[i] {
            return false;
        }
        let Some((mesh, _)) = n.geometry else { return false };
        let m = &w.meshes[mesh.0];
        let center = matrix.transform_point3(m.center);
        let radius = m.radius
            * (matrix.x_axis.length_squared() + matrix.y_axis.length_squared() + matrix.z_axis.length_squared()).sqrt();
        planes.iter().any(|p| sphere_in(p, center, radius))
    });
    others.retain(eligible);
    let behind = groups
        .into_iter()
        .zip(&planes)
        .map(|(rect, p)| {
            let mut draws: Vec<Draw> = others
                .iter()
                .filter(|d| {
                    let m = &w.meshes[d.mesh.0];
                    let matrix = Mat4::from_cols_array(d.instance[..16].try_into().unwrap());
                    let r = m.radius
                        * (matrix.x_axis.length_squared() + matrix.y_axis.length_squared() + matrix.z_axis.length_squared()).sqrt();
                    sphere_in(p, matrix.transform_point3(m.center), r)
                })
                .map(|d| Draw { behind: true, ..*d })
                .collect();
            draws.sort_unstable_by_key(|d| (d.mat, d.mesh));
            Behind { rect, draws }
        })
        .filter(|b| !b.draws.is_empty())
        .collect();
    (objects, mask, behind)
}

#[cfg(not(world_metal))]
pub(super) struct PlanarPass {
    objects: Vec<Draw>,
    mask: Vec<Draw>,
    behind: Vec<Behind>,
    reflected: Mat4,
    height: f32,
}
#[cfg(not(world_metal))]
impl Resources {
    pub(super) unsafe fn prepare_planar(
        &mut self,
        g: &Context,
        w: &World3D,
        draws: &[Draw],
        vp: Mat4,
        (x, y): (i32, i32),
        enabled: bool,
    ) -> Result<Option<PlanarPass>, String> {
        unsafe {
            let Some(plane) = selected_plane(w,draws,enabled) else {
                // Visibility can change every frame. Keep one target while both
                // effects remain configured. Capture clears it before reuse.
                if !keep_planar_target(w) {
                    if let Some(t) = self.planar.take() {
                        t.free(g);
                    }
                }
                return Ok(None);
            };
            let reflected = mirror_projection(vp, plane.y);
            let (objects, mask, behind) = subjects(w, plane, vp, reflected);
            if objects.is_empty() && mask.is_empty() {
                return Ok(None);
            }
            // The mirror image is antialiased like the view it reflects into.
            let samples = self.target.as_ref().map_or(1, |t| t.size.2);
            let dims = ((x / plane.divisor).max(1), (y / plane.divisor).max(1), samples);
            if self.planar.as_ref().is_none_or(|t| t.size != dims) {
                if let Some(t) = self.planar.take() {
                    t.free(g);
                }
                self.planar = Some(Target::new(g, dims)?);
                g.bind_texture(gl::TEXTURE_2D, None);
            }
            Ok(Some(PlanarPass { objects, mask, behind, reflected, height: plane.y }))
        }
    }

    pub(super) unsafe fn capture_planar(
        &mut self, g: &Context, w: &World3D, pass: Option<PlanarPass>, light: Mat4, s: &mut Stats,
    ) -> Result<Option<Vec<Draw>>, String> {
        let Some(PlanarPass { objects, mask, behind, reflected, height }) = pass else { return Ok(None) };
        unsafe {
            let target = self.planar.as_ref().unwrap();
            let dims = target.size;
            let (fbo, ms) = (target.fbo, target.ms.map(|m| m.0));
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(ms.unwrap_or(fbo)));
            g.viewport(0, 0, dims.0, dims.1);
            g.depth_mask(true);
            g.clear_color(0., 0., 0., 0.);
            g.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            g.front_face(gl::CW);
            let before = s.reflection_batches;
            // What lies behind the selected objects first, each group in its own scissor; the
            // shared depth test then hides whatever stands behind something nearer.
            let mut result = Ok(());
            { let (n, t) = behind_cost(w, &behind); s.planar_behind_draws += n; s.planar_behind_triangles += t; }
            for b in &behind {
                let (bx, by, bw, bh) = b.pixels(dims.0, dims.1);
                g.enable(gl::SCISSOR_TEST);
                g.scissor(bx, by, bw, bh);
                result = self.pass(g, w, &b.draws, reflected, light, false, Some(height), s);
                g.disable(gl::SCISSOR_TEST);
                if result.is_err() {
                    break;
                }
            }
            let result = result.and_then(|_| self.pass(g, w, &objects, reflected, light, false, Some(height), s));
            g.front_face(gl::CCW);
            s.planar_batches += s.reflection_batches - before;
            s.reflection_batches = before;
            result?;
            if let Some(ms) = ms {
                // Resolve: edge pixels keep their coverage in alpha (cleared to 0).
                g.bind_framebuffer(gl::READ_FRAMEBUFFER, Some(ms));
                g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(fbo));
                g.blit_framebuffer(0, 0, dims.0, dims.1, 0, 0, dims.0, dims.1, gl::COLOR_BUFFER_BIT, gl::NEAREST);
            }
            Ok(Some(mask))
        }
    }

    pub(super) unsafe fn screen_reflections(
        &mut self,
        g: &Context,
        w: &World3D,
        draws: &[Draw],
        subjects: Option<&[Draw]>,
        vp: Mat4,
        opts: ScreenReflections,
        s: &mut Stats,
    ) -> Result<(), String> {
        unsafe {
            if subjects.is_some() {
                if let std::collections::hash_map::Entry::Vacant(e) =
                    self.programs.entry(MASK.into())
                {
                    e.insert(program(g, MASK)?);
                }
            }
            if let std::collections::hash_map::Entry::Vacant(e) = self.programs.entry(KEY.into()) {
                e.insert(program(g, KEY)?);
            }

            let target = self.target.as_mut().unwrap();
            let (x, y, _) = target.size;
            let main = target.ms.map_or(target.fbo, |ms| ms.0);
            g.active_texture(gl::TEXTURE0);
            let copy = match &mut target.scene_copy {
                Some(c) => c,
                slot => slot.insert(SceneCopy::new(g, x, y)?),
            };
            g.bind_framebuffer(gl::READ_FRAMEBUFFER, Some(main));
            g.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(copy.fb));
            g.blit_framebuffer(
                0,
                0,
                x,
                y,
                0,
                0,
                x,
                y,
                gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT,
                gl::NEAREST,
            );
            if let Some(subjects) = subjects {
                let mask = self.programs.get_mut(&MASK.into()).unwrap();
                g.use_program(Some(mask.0));
                uniform(g, mask, "vp", &Uniform::Matrix(vp));
                g.disable(gl::BLEND);
                g.disable(gl::POLYGON_OFFSET_FILL);
                g.enable(gl::DEPTH_TEST);
                g.depth_func(gl::LEQUAL);
                g.depth_mask(false);
                g.color_mask(false, false, false, true);
                g.clear_color(0., 0., 0., 0.);
                g.clear(gl::COLOR_BUFFER_BIT);
                let mut data = Vec::new();
                let result = (|| -> Result<(), String> {
                    for group in subjects.chunk_by(|a, b| a.mesh == b.mesh && a.mat == b.mat) {
                        let Draw { mesh, mat, .. } = group[0];
                        let m = &w.materials[mat.0];
                        if m.double_sided {
                            g.disable(gl::CULL_FACE)
                        } else {
                            g.enable(gl::CULL_FACE)
                        }
                        let buffers = &mut self.meshes[mesh.0];
                        data.clear();
                        data.extend(group.iter().map(|d| d.instance));
                        buffers.draw_instances(g, w, mesh, mat, false, &data, s)?;
                        s.planar_batches += 1;
                    }
                    Ok(())
                })();
                g.color_mask(true, true, true, true);
                g.depth_mask(true);
                result?;
            }
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(main));
            let p = self.programs.get_mut(&KEY.into()).unwrap();
            g.use_program(Some(p.0));
            for (unit, name, t) in [(0, "sceneColor", copy.color), (1, "sceneDepth", copy.depth)] {
                g.active_texture(gl::TEXTURE0 + unit);
                g.bind_texture(gl::TEXTURE_2D, Some(t));
                uniform(g, p, name, &Uniform::Int(unit as i32));
            }
            if subjects.is_some() {
                g.active_texture(gl::TEXTURE4);
                g.bind_texture(gl::TEXTURE_2D, Some(self.planar.as_ref().unwrap().color));
            }
            uniform(
                g,
                p,
                "selectedMirror",
                &Uniform::Int(if subjects.is_none() { 0 } else { 4 }),
            );
            uniform(g, p, "vp", &Uniform::Matrix(vp));
            uniform(g, p, "eye", &Uniform::Vec3(w.camera.eye));
            uniform(g, p, "steps", &Uniform::Int(opts.steps as i32));
            uniform(
                g,
                p,
                "trace",
                &Uniform::Vec4(Vec4::new(
                    w.camera.near,
                    w.render_camera().far,
                    opts.distance,
                    opts.thickness,
                )),
            );
            g.enable(gl::DEPTH_TEST);
            g.depth_func(gl::EQUAL);
            g.depth_mask(false);
            g.disable(gl::POLYGON_OFFSET_FILL);
            g.enable(gl::BLEND);
            // Preserve motion depth stored in destination alpha.
            g.blend_func_separate(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA, gl::ZERO, gl::ONE);
            let mut instances = Vec::new();
            for group in draws.chunk_by(|a, b| a.mesh == b.mesh && a.mat == b.mat) {
                let Draw { mat, mesh, .. } = group[0];
                let m = &w.materials[mat.0];
                if !receiver(m) {
                    continue;
                }
                uniform(
                    g,
                    p,
                    "useSelected",
                    &Uniform::Int((subjects.is_some() && m.planar_receiver) as i32),
                );
                if m.double_sided {
                    g.disable(gl::CULL_FACE)
                } else {
                    g.enable(gl::CULL_FACE)
                }
                uniform(
                    g,
                    p,
                    "strength",
                    &Uniform::Float(m.screen_reflection.min(1.)),
                );
                uniform(
                    g,
                    p,
                    "roughness",
                    &Uniform::Float(m.roughness.clamp(0., 1.)),
                );
                let mask = m.textures.get("wearMap").filter(|_| w.active_wetness(m).x > 0.);
                uniform(
                    g,
                    p,
                    "wetParams",
                    &Uniform::Vec4(if mask.is_some() {
                        w.active_wetness(m)
                    } else {
                        Vec4::ZERO
                    }),
                );
                uniform(
                    g,
                    p,
                    "wearMap",
                    &Uniform::Int(if mask.is_some() { 2 } else { 0 }),
                );
                uniform(g, p, "instanceUV", &Uniform::Int(m.instance_uv as i32));
                if let Some(id) = mask {
                    g.active_texture(gl::TEXTURE2);
                    g.bind_texture(gl::TEXTURE_2D, Some(self.maps[id.0]));
                    uniform(
                        g,
                        p,
                        "wearRepeat",
                        m.uniforms
                            .get("wearRepeat")
                            .unwrap_or(&Uniform::Vec2([0.; 2])),
                    );
                }
                let bump = surface_normal(m);
                if let Some((id, _)) = bump {
                    g.active_texture(gl::TEXTURE3);
                    g.bind_texture(gl::TEXTURE_2D, Some(self.maps[id.0]));
                }
                uniform(
                    g,
                    p,
                    "normalMap",
                    &Uniform::Int(if bump.is_some() { 3 } else { 0 }),
                );
                uniform(
                    g,
                    p,
                    "bumpParams",
                    &Uniform::Vec3(bump.map_or(Vec3::ZERO, |(_, v)| v)),
                );
                let buffers = &mut self.meshes[mesh.0];
                instances.clear();
                instances.extend(group.iter().map(|d| d.instance));
                buffers.draw_instances(g, w, mesh, mat, false, &instances, s)?;
                s.ssr_batches += 1;
            }
            g.disable(gl::BLEND);
            g.depth_func(gl::LEQUAL);
            g.depth_mask(true);
            for unit in [
                gl::TEXTURE4,
                gl::TEXTURE3,
                gl::TEXTURE2,
                gl::TEXTURE1,
                gl::TEXTURE0,
            ] {
                g.active_texture(unit);
                g.bind_texture(gl::TEXTURE_2D, None);
            }
            Ok(())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn planar_cache_tracks_configuration_not_visibility() {
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        w.screen_reflections = Some(ScreenReflections::default());
        assert!(!keep_planar_target(&w));
        w.set_planar_reflection(Some(PlanarReflection::new(0., 2).unwrap()));
        assert!(selected_plane(&w, &[], false).is_none());
        assert!(keep_planar_target(&w));
        w.screen_reflections = None;
        assert!(!keep_planar_target(&w));
        w.screen_reflections = Some(ScreenReflections::default());
        w.set_planar_reflection(None);
        assert!(!keep_planar_target(&w));
    }

    #[test]
    fn the_mirror_draws_behind_a_sign_only_what_lies_behind_it() {
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        w.camera.eye = Vec3::new(0., 1., 0.);
        w.camera.target = Vec3::new(0., 1., -10.);
        let vp = w.camera.view_projection(1.);
        let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let mat = w.material(Material3D::default());
        let mut p = PlanarReflection::new(0., 2).unwrap();
        let sign = w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(0., 1., -10.)));
        p.include(sign);
        let wall = |x: f32| Mat4::from_translation(Vec3::new(x, 1., -20.)) * Mat4::from_scale(Vec3::new(4., 4., 1.));
        let behind_it = w.add(None, mesh, mat, wall(0.));
        w.add(None, mesh, mat, wall(18.));
        let (objects, _, behind) = subjects(&w, &p, vp, vp);
        assert_eq!(objects.len(), 1);
        assert_eq!(behind.len(), 1);
        let nodes: Vec<_> = behind[0].draws.iter().map(|d| (d.node, d.behind)).collect();
        assert_eq!(nodes, [(behind_it, true)]);
        assert_eq!(behind_cost(&w, &behind), (1, w.meshes[mesh.0].range.len() / 3));
        // Nothing selected on screen: no second walk, nothing behind.
        w.node(sign).visible = false;
        let (objects, _, behind) = subjects(&w, &p, vp, vp);
        assert!(objects.is_empty() && behind.is_empty());
    }

    #[test]
    fn planar_roots_are_live_and_independent_of_sea() {
        assert!(PlanarReflection::new(0., 0).is_err());
        assert!(PlanarReflection::new(0., 5).is_err());
        assert!(PlanarReflection::new(f32::NAN, 2).is_err());
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        w.mirror_y = Some(-4.5);
        let mut p = PlanarReflection::new(0., 2).unwrap();
        let root = w.group(None, Mat4::IDENTITY);
        let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let mut m = Material3D::default();
        m.reflected = false;
        let mat = w.material(m);
        let child = w.add(Some(root), mesh, mat, Mat4::IDENTITY);
        w.add(None, mesh, mat, Mat4::IDENTITY);
        let count = |w: &World3D, p: &PlanarReflection| {
            subjects(w, p, Mat4::IDENTITY, Mat4::IDENTITY).0.len()
        };
        assert_eq!(count(&w, &p), 0);
        p.include(root);
        p.include(child);
        assert_eq!(count(&w, &p), 1);
        let far = Mat4::from_translation(Vec3::X * 100.);
        let (mirrored, mask, _) = subjects(&w, &p, far, Mat4::IDENTITY);
        assert_eq!((mirrored.len(), mask.len()), (1, 0));
        let (mirrored, mask, _) = subjects(&w, &p, Mat4::IDENTITY, far);
        assert_eq!((mirrored.len(), mask.len()), (0, 1));
        w.node(root).visible = false;
        assert_eq!(count(&w, &p), 0);
        w.node(root).visible = true;
        w.materials[mat.0].planar_receiver = true;
        assert_eq!(count(&w, &p), 0);
        w.set_planar_reflection(Some(p));
        w.planar_reflection_mut().unwrap().clear();
        assert!(w.planar_reflection_mut().unwrap().roots.is_empty());
        assert_eq!(w.mirror_y, Some(-4.5));
        w.clear();
        assert!(w.planar_reflection_mut().is_none());
    }
    #[test]
    fn kernel_compiles_as_sksl() {
        let source = include_str!("ssr.sksl");
        let code = format!("{source}\nhalf4 main(float2 p) {{ return half4(1); }}");
        drawnui::skia::RuntimeEffect::make_for_shader(&code, None).unwrap();
    }
    #[test]
    fn receiver_normal_uses_material_tiling_and_resets() {
        let mut m = Material3D::default();
        assert!(surface_normal(&m).is_none());
        m.textures.insert("normalMap".into(), TextureId(1));
        assert_eq!(surface_normal(&m).unwrap().1, Vec3::ONE);
        m.textures.insert("detailMap".into(), TextureId(2));
        m.uniforms.insert(
            "detailParams".into(),
            Uniform::Vec4(Vec4::new(3., 4., 0., 0.)),
        );
        m.screen_normal_strength = 3.;
        assert_eq!(surface_normal(&m).unwrap().1, Vec3::new(3., 4., 2.));
        for bad in [0., -1., f32::NAN] {
            m.screen_normal_strength = bad;
            assert!(surface_normal(&m).is_none());
        }
    }

    #[test]
    fn redraw_requires_matching_opaque_depth() {
        let mut m = Material3D::default();
        assert!(!receiver(&m));
        m.screen_reflection = 0.5;
        assert!(receiver(&m));
        m.depth_write = false;
        assert!(!receiver(&m));
        m.depth_write = true;
        m.vertex = Some("custom");
        assert!(!receiver(&m));
    }
}
