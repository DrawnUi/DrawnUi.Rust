use super::*;

pub(crate) static KEY: Key = (VS, include_str!("../object_motion.frag"));
#[derive(Default)]
pub(crate) struct History {
    epoch: u64,
    roots: HashMap<NodeId, Mat4>,
    reprojection: HashMap<NodeId, Mat4>,
    /// Each with what takes its `P` to the last frame's view.
    active: Vec<(Mat4, Draw)>,
    exposure: f32,
}

fn root_pose(w: &World3D, id: NodeId) -> Option<Mat4> {
    let mut matrix = Mat4::IDENTITY;
    let mut current = Some(id);
    while let Some(next) = current {
        let n = &w.nodes[next.0];
        if !n.visible {
            return None;
        }
        matrix = n.local * matrix;
        current = n.parent;
    }
    matrix.is_finite().then_some(matrix)
}

fn moving(w: &World3D, d: &Draw, vp: Mat4, old: Mat4, size: Vec3, scale: f32) -> bool {
    // Center plus radius samples catch expansion when approaching along optical axis.
    let mesh = &w.meshes[d.mesh.0];
    let model = Mat4::from_cols_slice(&d.instance[..16]);
    let center = model.transform_point3(mesh.center);
    [
        Vec3::ZERO,
        model.x_axis.truncate() * mesh.radius,
        model.z_axis.truncate() * mesh.radius,
    ]
    .iter()
    .any(|p| {
        let point = (center + *p).extend(1.);
        let a = vp * point;
        let b = old * point;
        a.w > 0.01
            && b.w > 0.01
            && (((a.truncate() / a.w - b.truncate() / b.w) * size) * scale).length_squared() > 0.7
    })
}

/// `moving` for a skinned draw: any of its joints.
fn joints_moving(w: &World3D, d: &Draw, vp: Mat4, last: Mat4, size: Vec3, scale: f32) -> bool {
    let mut found = false;
    w.joint_steps(d.node, d.mesh, |now, before| {
        let (a, b) = (vp * now.extend(1.), last * before.extend(1.));
        found |= a.w > 0.01
            && b.w > 0.01
            && (((a.truncate() / a.w - b.truncate() / b.w) * size) * scale).length_squared() > 0.7;
    });
    found
}

impl History {
    pub(crate) fn update(
        &mut self,
        w: &World3D,
        draws: &[Draw],
        vp: Mat4,
        previous: &mut Option<(Mat4, Vec3, f32)>,
        size: (i32, i32),
    ) {
        self.reprojection.clear();
        self.active.clear();
        if self.epoch != w.motion_epoch {
            self.epoch = w.motion_epoch;
            self.roots.clear();
            *previous = None;
        }
        if !w.has_object_motion()
            || w.shutter <= 0.
            || !w.shutter.is_finite()
            || w.camera.ortho_height.is_some()
        {
            self.roots.clear();
            return;
        }
        let (last, eye, stamp) = previous.unwrap_or((vp, w.camera.eye, w.time));
        let dt = w.time - stamp;
        let valid = dt > 0.0001 && dt < 0.1 && eye.distance(w.camera.eye) < 5.;
        self.exposure = if valid { (w.shutter / dt).min(1.) } else { 0. };
        for &root in &w.motion_roots {
            let Some(now) = root_pose(w, root) else {
                self.roots.remove(&root);
                continue;
            };
            let Some(old) = self.roots.insert(root, now) else {
                continue;
            };
            if !valid
                || old.w_axis.distance(now.w_axis) > (dt * 170.).max(4.)
                || now.determinant().abs() < 1e-10
            {
                continue;
            }
            let reproject = last * old * now.inverse();
            if reproject.is_finite() {
                self.reprojection.insert(root, reproject);
            }
        }
        if self.reprojection.is_empty() {
            return;
        }
        let pixels = Vec3::new(size.0 as f32 * 0.5, size.1 as f32 * 0.5, 0.);
        for d in draws {
            let m = &w.materials[d.mat.0];
            if d.opacity != 255
                || m.blend != Blend::Opaque
                || m.vertex.is_some()
                || !m.depth_write
                || !m.depth_test
                || m.billboard
                || m.polygon_offset.is_some()
            {
                continue;
            }
            let mut next = Some(d.node);
            while let Some(id) = next {
                if w.motion_roots.contains(&id) {
                    if let Some(&mat) = self.reprojection.get(&id) {
                        // A skin that keeps its last pose brings its own path; one without
                        // moves with its root.
                        let own = d.skin > 0 && w.keeps_pose(d.node);
                        let mat = if own { last } else { mat };
                        let moves = if own {
                            joints_moving(w, d, vp, last, pixels, self.exposure)
                        } else {
                            moving(w, d, vp, mat, pixels, self.exposure)
                        };
                        if moves {
                            self.active.push((mat, *d));
                        }
                    }
                    break;
                }
                next = w.nodes[id.0].parent;
            }
        }
    }
    #[cfg(any(target_os = "android",world_metal))]
    pub(crate) fn requested(w: &World3D) -> bool {
        w.has_object_motion() && w.shutter > 0. && w.camera.ortho_height.is_none()
    }
    #[cfg(any(target_os = "android",world_metal))]
    pub(crate) fn projected(&self) -> impl Iterator<Item = (&Draw, Mat4, f32)> {
        self.active.iter().map(|(prior, draw)| (draw, *prior, self.exposure))
    }
    pub(crate) fn enabled(&self) -> bool {
        !self.active.is_empty()
    }
}

#[cfg(not(world_metal))]
impl Resources {
    pub(super) unsafe fn blur_objects(
        &mut self,
        g: &Context,
        w: &World3D,
        vp: Mat4,
        ssr: bool,
        s: &mut Stats,
    ) -> Result<(), String> {
        unsafe {
            if !self.objects.enabled() {
                return Ok(());
            }
            let t = self.target.as_mut().unwrap();
            let (x, y, _) = t.size;
            let main = t.ms.map_or(t.fbo, |ms| ms.0);
            g.active_texture(gl::TEXTURE0);
            if t.scene_copy.is_none() {
                t.scene_copy = Some(ssr::SceneCopy::new(g, x, y, t.format)?);
            }
            let copy = t.scene_copy.as_ref().unwrap();
            if !ssr {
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
            }
            g.bind_framebuffer(gl::FRAMEBUFFER, Some(main));
            g.enable(gl::DEPTH_TEST);
            g.depth_func(gl::EQUAL);
            g.depth_mask(false);
            g.disable(gl::POLYGON_OFFSET_FILL);
            g.disable(gl::BLEND);
            let result = [false, true].into_iter().try_for_each(|skins| -> Result<(), String> {
                if !self.objects.active.iter().any(|(_, d)| (d.skin > 0) == skins) {
                    return Ok(());
                }
                let key = skinned(KEY, skins);
                let p = match self.programs.entry(key.into()) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(program(g, key)?),
                };
                g.use_program(Some(p.0));
                for (unit, name, tex) in [
                    (0, "sourceImage", copy.color),
                    (1, "opaqueDepth", copy.depth),
                ] {
                    g.active_texture(gl::TEXTURE0 + unit);
                    g.bind_texture(gl::TEXTURE_2D, Some(tex));
                    uniform(g, p, name, &Uniform::Int(unit as i32));
                }
                uniform(g, p, "vp", &Uniform::Matrix(vp));
                uniform(
                    g,
                    p,
                    "pixel",
                    &Uniform::Vec2([1. / x as f32, 1. / y as f32]),
                );
                uniform(g, p, "exposure", &Uniform::Float(self.objects.exposure));
                for (prior, d) in self.objects.active.iter().filter(|(_, d)| (d.skin > 0) == skins) {
                    bind_joints(g, self.joints, d.skin);
                    let m = &w.materials[d.mat.0];
                    if m.double_sided {
                        g.disable(gl::CULL_FACE)
                    } else {
                        g.enable(gl::CULL_FACE)
                    }
                    uniform(g, p, "prior", &Uniform::Matrix(*prior));
                    let b = &mut self.meshes[d.mesh.0];
                    b.draw_instances(
                        g,
                        w,
                        d.mesh,
                        d.mat,
                        false,
                        std::slice::from_ref(&d.instance),
                        s,
                    )?;
                    s.batches += 1;
                }
                Ok(())
            });
            g.depth_mask(true);
            g.depth_func(gl::LEQUAL);
            g.active_texture(gl::TEXTURE0);
            result
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rigid_history_accounts_for_camera_and_cuts() {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 150.));
        w.camera.eye = Vec3::Z * 8.;
        w.camera.target = Vec3::ZERO;
        w.shutter = 0.016;
        let parent = w.group(None, Mat4::IDENTITY);
        let id = w.group(Some(parent), Mat4::IDENTITY);
        w.set_object_motion(id, true);
        let mut hist = History::default();
        let mut last = None;
        for i in 0..7 {
            w.time = i as f32 / 60.;
            if i == 1 {
                w.node(parent).local = Mat4::from_translation(Vec3::X);
                w.camera.eye.x += 1.;
                w.camera.target.x += 1.;
            }
            if i == 2 {
                w.node(id).local = Mat4::from_translation(Vec3::X);
            }
            if i == 3 {
                w.reset_motion_history();
            }
            if i == 4 {
                w.node(id).local = Mat4::from_translation(Vec3::X * 50.);
            }
            if i == 5 {
                w.shutter = 0.;
            }
            if i == 6 {
                w.shutter = 0.01;
            }
            let vp = w.camera.view_projection(1.);
            hist.update(&w, &[], vp, &mut last, (720, 720));
            if i == 1 {
                assert!(hist.reprojection[&id].abs_diff_eq(vp, 0.0001));
            } else if i == 2 {
                assert!(!hist.reprojection[&id].abs_diff_eq(vp, 0.0001));
            } else {
                assert!(hist.reprojection.is_empty());
            }
            last = Some((vp, w.camera.eye, w.time));
        }
    }
}
