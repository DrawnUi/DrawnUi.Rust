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

/// `KEY` for what the world draws: an HDR frame mixes its reflections as light.
pub(crate) fn key(w: &World3D) -> Key {
    (KEY.0, variant(KEY.1, 2, if w.active_hdr() { HDR } else { 0 }))
}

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
        && !m.own_vertex()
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
        || !(if w.list_range.is_some() {
            w.any_drawn(receiver)
        } else {
            draws.iter().any(|d| d.opacity == 255 && receiver(&w.materials[d.mat.0]))
        })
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
    pub(super) unsafe fn new(g: &Context, x: i32, y: i32, format: u32) -> Result<Self, String> {
        unsafe {
            let fb = g.create_framebuffer()?;
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
            let color = texture(g, x, y, format, false, None)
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
            if let Err(e) = complete(g, (format, true, 1), (x, y)) {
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
pub(crate) static MASK: Key = (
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
                    && if w.list_range.is_some() {
                        w.any_drawn(|m| m.planar_receiver && receiver(m))
                    } else {
                        draws.iter().any(|d| {
                            let m = &w.materials[d.mat.0];
                            d.opacity == 255 && m.planar_receiver && receiver(m)
                        })
                    }
            })
}

pub(crate) static DEPTH_MASK: Key = (VS, "#version 330 core
uniform sampler2D opaqueDepth;
out vec4 frag;
//!include world/receiver_depth.sksl
void main(){
    if(!sameReceiver(gl_FragCoord.z,texelFetch(opaqueDepth,ivec2(gl_FragCoord.xy),0).r)) discard;
    frag=vec4(1.);
}");

pub(crate) fn subjects(
    w: &World3D,
    plane: &PlanarReflection,
    vp: Mat4,
    reflected: Mat4,
) -> (Vec<Draw>, Vec<Draw>) {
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
    if objects.iter().any(|o| w.nodes[o.node.0].planar.is_some()) {
        for o in objects.iter_mut().filter(|o| o.skin == 0) {
            if let Some(version) = w.nodes[o.node.0].planar {
                (o.mesh, o.mat) = version;
            }
        }
        sort_view(w, &mut objects);
    }
    let eligible = |o: &Draw| {
        let m = &w.materials[o.mat.0];
        m.blend == Blend::Opaque
            && m.depth_test
            && m.depth_write
            && !m.planar_receiver
            && !m.billboard
            && o.opacity == 255
    };
    // Marks come along: dirt on a car shows in its mirror image too.
    objects.retain(|o| eligible(o) || (o.opacity == 255 && w.nodes[o.node.0].mark));
    mask.retain(eligible);
    mask.sort_unstable_by_key(|d| (d.mat, d.mesh, d.skin));
    (objects, mask)
}

#[cfg(not(world_metal))]
pub(super) struct PlanarPass {
    objects: Vec<Draw>,
    mask: Vec<Draw>,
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
            let (objects, mask) = subjects(w, plane, vp, reflected);
            if objects.is_empty() && mask.is_empty() {
                return Ok(None);
            }
            // The mirror image is antialiased like the view it reflects into, and holds light above
            // white where that view does (`World3D::hdr`).
            let (samples, format) = self.target.as_ref().map_or((1, gl::RGBA8), |t| (t.size.2, t.format));
            let dims = ((x / plane.divisor).max(1), (y / plane.divisor).max(1), samples);
            if self.planar.as_ref().is_none_or(|t| t.size != dims || t.format != format) {
                if let Some(t) = self.planar.take() {
                    t.free(g);
                }
                self.planar = Some(Target::new(g, dims, format)?);
                g.bind_texture(gl::TEXTURE_2D, None);
            }
            Ok(Some(PlanarPass { objects, mask, reflected, height: plane.y }))
        }
    }

    pub(super) unsafe fn capture_planar(
        &mut self, g: &Context, w: &World3D, pass: Option<PlanarPass>, light: Mat4, s: &mut Stats,
    ) -> Result<Option<Vec<Draw>>, String> {
        let Some(PlanarPass { objects, mask, reflected, height }) = pass else { return Ok(None) };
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
            let result = self.pass(g, w, &objects, reflected, light, false, Some(height), s);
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
            let masked = |on| subjects.is_some_and(|list| list.iter().any(|d| (d.skin > 0) == on));
            let received = |on| draws.iter().any(|d| (d.skin > 0) == on && receiver(&w.materials[d.mat.0]));
            let own = key(w);
            for (key, used) in [(MASK, masked(false)), (skinned(MASK, true), masked(true)),
                (own, true), (skinned(own, true), received(true))]
            {
                if used {
                    built(g, w, &mut self.programs, key, false)?;
                }
            }

            let target = self.target.as_mut().unwrap();
            let (x, y, _) = target.size;
            let main = target.ms.map_or(target.fbo, |ms| ms.0);
            g.active_texture(gl::TEXTURE0);
            let copy = match &mut target.scene_copy {
                Some(c) => c,
                slot => slot.insert(SceneCopy::new(g, x, y, target.format)?),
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
                    let mut bound = None;
                    for group in subjects.chunk_by(Draw::joins) {
                        let Draw { mesh, mat, skin, .. } = group[0];
                        if bound.replace(skin > 0) != Some(skin > 0) {
                            let mask = self.programs.get_mut(&skinned(MASK, skin > 0).into()).unwrap();
                            g.use_program(Some(mask.0));
                            uniform(g, mask, "vp", &Uniform::Matrix(vp));
                        }
                        bind_joints(g, self.joints, skin);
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
            for skins in [false, true] {
                if skins && !received(true) {
                    break;
                }
                let p = self.programs.get_mut(&skinned(own, skins).into()).unwrap();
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
                for group in draws.chunk_by(Draw::joins) {
                    let Draw { mat, mesh, skin, .. } = group[0];
                    let m = &w.materials[mat.0];
                    if !receiver(m) || (skin > 0) != skins {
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
                    bind_joints(g, self.joints, skin);
                    let buffers = &mut self.meshes[mesh.0];
                    instances.clear();
                    instances.extend(group.iter().map(|d| d.instance));
                    buffers.draw_instances(g, w, mesh, mat, false, &instances, s)?;
                    s.ssr_batches += 1;
                }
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
    fn only_an_hdr_world_mixes_reflections_as_light() {
        let mut w = World3D::new(crate::world::Camera3D::perspective(45., 0.1, 100.));
        assert!(std::ptr::eq(key(&w).1, KEY.1));
        w.hdr = true;
        assert!(key(&w).1.contains("#define WORLD_HDR"));
    }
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
        let (mirrored, mask) = subjects(&w, &p, far, Mat4::IDENTITY);
        assert_eq!((mirrored.len(), mask.len()), (1, 0));
        let (mirrored, mask) = subjects(&w, &p, Mat4::IDENTITY, far);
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
    fn planar_mesh_replaces_only_the_mirrored_version() {
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 100.));
        let (full, simple) = (w.mesh(Mesh3D::cuboid(1., 1., 1.)), w.mesh(Mesh3D::cuboid(1., 1., 1.)));
        let mut m = Material3D::default();
        m.reflected = false;
        let (own, plain) = (w.material(m.clone()), w.material(m));
        let root = w.add(None, full, own, Mat4::IDENTITY);
        let mut p = PlanarReflection::new(0., 2).unwrap();
        p.include(root);
        let drawn = |w: &World3D| {
            let (mirrored, mask) = subjects(w, &p, Mat4::IDENTITY, Mat4::IDENTITY);
            [&mirrored[0], &mask[0]].map(|d| (d.mesh, d.mat))
        };
        assert!(drawn(&w) == [(full, own); 2]);
        w.node(root).set_planar_mesh(Some((simple, plain)));
        // The mask follows what the main picture draws.
        assert!(drawn(&w) == [(simple, plain), (full, own)]);
        w.node(root).set_planar_mesh(None);
        assert!(drawn(&w) == [(full, own); 2]);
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
