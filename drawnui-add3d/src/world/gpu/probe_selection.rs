//! Collect probe subjects before main-camera culling. Reuse live world transforms.
//! Only explicit root choices are cached. Inheritance, visibility and LOD are live.
use super::*;
use std::rc::Rc;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Rule {
    #[default]
    Inherit,
    Include,
    Exclude,
}

#[derive(Default)]
pub(crate) struct Selection {
    identity: Option<Rc<()>>,
    rules: Vec<Rule>,
    inherited: Vec<Rule>,
    pub(crate) objects: Vec<(Draw, Vec3, f32)>,
}

impl Selection {
    pub(super) fn initialized(&self) -> bool {
        self.identity.is_some()
    }
    pub(super) fn gather(
        &mut self,
        w: &World3D,
        p: &ReflectionProbe,
        view: Mat4,
        light: Option<Mat4>,
        stats: &mut Stats,
        extra: Option<ExtraView<'_>>,
    ) -> (Vec<Draw>, Vec<Draw>) {
        let count = w.nodes.len();
        if self.rules.len() != count
            || self
                .identity
                .as_ref()
                .is_none_or(|id| !Rc::ptr_eq(id, &p.identity))
        {
            self.identity = Some(p.identity.clone());
            self.rules.clear();
            self.rules.resize(count, Rule::Inherit);
            for id in &p.roots {
                if let Some(rule) = self.rules.get_mut(id.0) {
                    *rule = Rule::Include;
                }
            }
            for id in &p.excluded {
                if let Some(rule) = self.rules.get_mut(id.0) {
                    *rule = Rule::Exclude;
                }
            }
            self.inherited.resize(count, Rule::Inherit);
        }
        self.objects.clear();
        let main = collect_with(w, view, light, stats, extra, |i, n, matrix, visible| {
            let parent = n.parent.map_or(Rule::Inherit, |id| self.inherited[id.0]);
            let rule = match (parent, self.rules[i]) {
                (Rule::Exclude, _) | (_, Rule::Exclude) => Rule::Exclude,
                (Rule::Include, _) | (_, Rule::Include) => Rule::Include,
                _ => Rule::Inherit,
            };
            self.inherited[i] = rule;
            if visible && rule == Rule::Include {
                self.consider(w, p, n, matrix,NodeId(i));
            }
            true
        });
        self.objects
            .sort_unstable_by_key(|(d, _, _)| (d.mat, d.mesh));
        main
    }

    fn consider(&mut self, w: &World3D, p: &ReflectionProbe, n: &Node, matrix: Mat4,node:NodeId) {
        let Some((mesh, mat)) = n.geometry_at(matrix, p.center) else {
            return;
        };
        let geo = &w.meshes[mesh.0];
        let m = &w.materials[mat.0];
        if geo.range.is_empty() || m.blend != Blend::Opaque || !m.depth_test {
            return;
        }
        let center = matrix.transform_point3(geo.center);
        let radius = geo.radius
            * (matrix.x_axis.length_squared()
                + matrix.y_axis.length_squared()
                + matrix.z_axis.length_squared())
            .sqrt();
        let distance = center.distance_squared(p.center);
        if distance > (radius + p.radius.min(n.max_distance)).powi(2) {
            return;
        }
        let mut instance = [0.; 24];
        instance[..16].copy_from_slice(&matrix.to_cols_array());
        instance[16..20].copy_from_slice(&n.tint.to_array());
        instance[20..].copy_from_slice(&n.data.to_array());
        self.objects.push((
            Draw {
                node,
                mesh,
                mat,
                instance,
                distance,
                opacity: 255,
                lights: w.active_lights().reaching(n, m, matrix, center, radius, geo.half_extents),
            },
            center,
            radius,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_tracks_scene_and_membership_changes() {
        let mut w = World3D::new(Camera3D::perspective(60., 0.1, 50.));
        let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        let mat = w.material(Material3D::default());
        let root = w.group(None, Mat4::from_translation(Vec3::Z * 4.));
        let mut p = ReflectionProbe::new(Vec3::ZERO, 10., 64, 2).unwrap();
        p.include(root);
        let mut selected = Selection::default();
        let vp = w.camera.view_projection(1.);
        let refresh = |cache: &mut Selection, w: &World3D, p: &ReflectionProbe| {
            let mut stats = Stats::default();
            let main = cache.gather(w, p, vp, None, &mut stats, None);
            assert_eq!(
                main.0.len(),
                collect(w, vp, None, &mut Stats::default()).0.len()
            );
            cache.objects.len()
        };
        assert_eq!(refresh(&mut selected, &w, &p), 0);
        let child = w.add(Some(root), mesh, mat, Mat4::IDENTITY);
        assert_eq!(refresh(&mut selected, &w, &p), 1);
        let storage = selected.objects.as_ptr();
        w.node(root).visible = false;
        assert_eq!(refresh(&mut selected, &w, &p), 0);
        w.node(root).visible = true;
        w.node(root).local = Mat4::from_translation(Vec3::X * 3.);
        assert_eq!(refresh(&mut selected, &w, &p), 1);
        assert_eq!(selected.objects[0].1, Vec3::X * 3.);
        assert_eq!(selected.objects.as_ptr(), storage);
        p.exclude(child);
        assert_eq!(refresh(&mut selected, &w, &p), 0);
        p.include(child);
        assert_eq!(refresh(&mut selected, &w, &p), 1);
        w.set_reflection_probe(Some(p));
        w.clear();
        assert!(w.reflection_probe_mut().is_none());
    }
}
