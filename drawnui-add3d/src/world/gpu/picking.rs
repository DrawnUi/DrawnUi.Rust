use super::*;

/// Exact opaque triangle hit. UV origin is top left. Distance is measured along
/// the ray from its near-plane origin, including for orthographic cameras.
#[derive(Clone, Debug)]
pub struct WorldHit3D {
    pub node: NodeId,
    pub triangle: usize,
    pub point: Vec3,
    pub uv: [f32; 2],
    pub distance: f32,
}

impl World3D {
    /// Normalized top-left viewport coordinates. CPU geometry only, no GPU readback.
    /// Call on demand. Skips blended, alpha-tested, billboard and custom vertex draws.
    pub fn pick(&self, x: f32, y: f32, aspect: f32) -> Option<WorldHit3D> {
        if !(0.0..=1.).contains(&x)
            || !(0.0..=1.).contains(&y)
            || !aspect.is_finite()
            || aspect <= 0.
            || self.list_all
        {
            return None;
        }
        self.pose_skins(false);
        let vp = self.render_camera().view_projection(aspect);
        let inv = vp.inverse();
        let at = |z| inv.project_point3(Vec3::new(x * 2. - 1., 1. - y * 2., z));
        let start = at(-1.);
        let delta = at(1.) - start;
        let dir = delta.try_normalize()?;
        let mut best = delta.length();
        let mut hit = None;
        let (draws, _) = collect_with(self, vp, None, &mut Stats::default(), None, |_, _, _, _| {
            true
        });
        for d in draws {
            let mat = &self.materials[d.mat.0];
            if mat.blend != Blend::Opaque
                || mat.vertex.is_some()
                || mat.billboard
                || mat.alpha_cutoff > 0.
            {
                continue;
            }
            let mesh = &self.meshes[d.mesh.0];
            // A skinned mesh is tested where its joints put it, in the world.
            let posed = (d.skin > 0).then(|| self.posed_vertices(d.node, d.mesh));
            let m = if posed.is_some() { Mat4::IDENTITY } else { Mat4::from_cols_slice(&d.instance[..16]) };
            let det = m.determinant();
            if !det.is_finite() || det == 0. {
                continue;
            }
            let mi = m.inverse();
            let o = mi.transform_point3(start);
            let v = mi.transform_vector3(dir);
            // Slab test in mesh space. Keep v unnormalized so t stays in world units.
            let mut lo = 0f32;
            let mut hi = best;
            let (center, half) = posed.as_ref().map_or((mesh.center, mesh.half_extents), |points| {
                let lo = points.iter().copied().reduce(Vec3::min).unwrap_or_default();
                let hi = points.iter().copied().reduce(Vec3::max).unwrap_or_default();
                ((lo + hi) * 0.5, (hi - lo) * 0.5)
            });
            let p = o - center;
            for i in 0..3 {
                let h = half[i];
                if v[i] == 0. {
                    if p[i].abs() > h {
                        hi = -1.;
                    }
                    continue;
                }
                let a = (-h - p[i]) / v[i];
                let b = (h - p[i]) / v[i];
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
            }
            if lo > hi + 1e-5 {
                continue;
            }
            for (i, tri) in mesh.indices[mesh.range.clone()].chunks_exact(3).enumerate() {
                let vert = |j: usize| &mesh.vertices[tri[j] as usize];
                let pos = |j: usize| posed.as_ref().map_or_else(|| Vec3::from(vert(j).position), |p| p[tri[j] as usize]);
                let a = pos(0);
                let e = pos(1) - a;
                let f = pos(2) - a;
                let q = v.cross(f);
                let denom = e.dot(q);
                if denom == 0. || (!mat.double_sided && denom.signum() != det.signum()) {
                    continue;
                }
                let r = o - a;
                let u = r.dot(q) / denom;
                if !(0.0..=1.).contains(&u) {
                    continue;
                }
                let s = r.cross(e);
                let b = v.dot(s) / denom;
                if b < 0. || u + b > 1. {
                    continue;
                }
                let t = f.dot(s) / denom;
                if !t.is_finite() || t < 0. || t >= best {
                    continue;
                }
                best = t;
                hit = Some(WorldHit3D {
                    node: d.node,
                    triangle: mesh.range.start / 3 + i,
                    point: start + dir * t,
                    uv: std::array::from_fn(|j| {
                        let uv =
                            vert(0).uv[j] * (1. - u - b) + vert(1).uv[j] * u + vert(2).uv[j] * b;
                        if mat.instance_uv {
                            uv * d.instance[22 + j] + d.instance[20 + j]
                        } else {
                            uv
                        }
                    }),
                    distance: t,
                });
            }
        }
        hit
    }
}
