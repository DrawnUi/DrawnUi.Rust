use super::*;

/// Finite support light. Intensity scales linear RGB radiance at center.
#[derive(Clone, Copy, Debug)]
pub struct PointLight3D {
    pub position: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub radius: f32,
}

/// Depth-tested additive billboard. Direction is local to parent. Zero means omnidirectional.
#[derive(Clone, Copy, Debug)]
pub struct Glow3D {
    pub color: Vec3,
    pub intensity: f32,
    /// Full quad diameter in world units before parent scale.
    pub size: f32,
    /// Minimum full diameter in render-target pixels.
    pub min_pixels: f32,
    pub fade_start: f32,
    pub max_distance: f32,
    pub direction: Vec3,
    pub power: f32,
}
impl Default for Glow3D {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            intensity: 1.,
            size: 1.,
            min_pixels: 0.,
            fade_start: 100.,
            max_distance: 150.,
            direction: Vec3::ZERO,
            power: 1.,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Lighting {
    pub glow: Option<(MeshId, MaterialId)>,
    pub count: usize,
    pub positions: [[Vec4; 4]; 3],
    pub colors: [[Vec4; 4]; 3],
}

impl World3D {
    /// Replace list, without allocation. Pass [] to turn off. Caller selects priority.
    pub fn set_point_lights(&mut self, lights: &[PointLight3D]) {
        self.replace_points(lights.iter().copied());
    }

    pub(super) fn replace_points(&mut self, lights: impl Iterator<Item = PointLight3D>) {
        let l = &mut self.lighting;
        l.count = 0;
        for light in lights {
            let color = light.color * light.intensity;
            let radius2 = light.radius * light.radius;
            if !light.position.is_finite()
                || !color.is_finite()
                || color.min_element() < 0.
                || color.max_element() <= 0.
                || light.intensity <= 0.
                || light.radius <= 0.
                || !radius2.is_normal()
            {
                continue;
            }
            let (i, j) = (l.count / 4, l.count % 4);
            l.positions[i][j] = light.position.extend(1. / radius2);
            l.colors[i][j] = color.extend(0.);
            l.count += 1;
            if l.count == 12 {
                break;
            }
        }
    }

    /// Instanced additive glow. Shares one mesh/material per world. Animate via node.tint = color.extend(intensity).
    pub fn add_glow(&mut self, parent: Option<NodeId>, local_position: Vec3, g: Glow3D) -> NodeId {
        let (mesh, mat) = self.lighting.glow.unwrap_or_else(|| {
            let mesh = self.mesh(
                Mesh3D::from_indexed(
                    vec![
                        [-0.5, -0.5, 0.],
                        [0.5, -0.5, 0.],
                        [0.5, 0.5, 0.],
                        [-0.5, 0.5, 0.],
                    ],
                    vec![[0., 0., 1.]; 4],
                    vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
                    vec![0, 1, 2, 0, 2, 3],
                )
                .unwrap(),
            );
            let mat = self.material(Material3D {
                shading: Shading::Unlit,
                blend: Blend::Additive,
                depth_test: true,
                depth_write: false,
                order: 2,
                billboard: true,
                double_sided: true,
                reflected: true,
                fragment: Some(include_str!("glow.frag")),
                ..Default::default()
            });
            self.lighting.glow = Some((mesh, mat));
            (mesh, mat)
        });
        let id = self.add(
            parent,
            mesh,
            mat,
            Mat4::from_translation(local_position) * Mat4::from_scale(Vec3::splat(g.size.max(0.))),
        );
        let n = self.node(id);
        n.casts_shadow = false;
        n.effect = WorldFeatures3D::GLOW;
        n.max_distance = g.max_distance.max(0.);
        n.fade_start = g.fade_start.clamp(0., n.max_distance);
        n.tint = g.color.max(Vec3::ZERO).extend(g.intensity.max(0.));
        n.data = (g.direction.normalize_or_zero() * g.power.max(0.)).extend(g.min_pixels.max(0.));
        id
    }
}

impl Lighting {
    pub fn uniforms(&self, mut set: impl FnMut(&'static str, Uniform)) {
        set("worldLightCount", Uniform::Int(self.count as i32));
        for i in 0..self.count.div_ceil(4) {
            let matrix = |[a, b, c, d]: [Vec4; 4]| Uniform::Matrix(Mat4::from_cols(a, b, c, d));
            set(
                ["worldPos0", "worldPos1", "worldPos2"][i],
                matrix(self.positions[i]),
            );
            set(
                ["worldRgb0", "worldRgb1", "worldRgb2"][i],
                matrix(self.colors[i]),
            );
        }
    }
}

/// Per-view so mirrors use their own facing. Keep source transforms intact for children.
pub(super) fn billboard(data: &mut [f32; 24], eye: Vec3, vp: Mat4, up: Vec3, height: i32) {
    let mut model = Mat4::from_cols_slice(&data[..16]);
    let center = model.w_axis;
    let axis = Vec3::from_slice(&data[20..]);
    if axis.length_squared() > 0. {
        let front = model.transform_vector3(axis).normalize_or_zero();
        let towards = (eye - center.truncate()).normalize_or_zero();
        data[19] *= front.dot(towards).clamp(0., 1.).powf(axis.length());
    }
    if data[23] > 0. && height > 0 {
        let pixels = (vp * up.extend(0.)).y.abs() * height as f32;
        if pixels > 0. {
            let minimum = 2. * data[23] * (vp * center).w.abs() / pixels;
            let size = minimum
                .max(model.x_axis.length())
                .max(model.y_axis.length());
            model.x_axis = Vec4::X * size;
            model.y_axis = Vec4::Y * size;
            data[..16].copy_from_slice(&model.to_cols_array());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world() -> World3D {
        World3D::new(Camera3D::perspective(60., 0.1, 500.))
    }
    #[test]
    fn finite_bounded_lights_and_reset() {
        let mut w = world();
        let source = PointLight3D {
            position: Vec3::Y,
            color: Vec3::ONE,
            intensity: 3.,
            radius: 4.,
        };
        let mut list = [source; 16];
        list[0].radius = f32::NAN;
        list[1].intensity = 0.;
        list[2].position = Vec3::NAN;
        list[3].position = Vec3::X;
        w.set_point_lights(&list);
        assert_eq!(w.lighting.count, 12);
        assert_eq!(w.lighting.positions[0][0], Vec3::X.extend(1. / 16.));
        assert_eq!(w.lighting.colors[2][3], Vec3::splat(3.).extend(0.));
        w.set_point_lights(&[]);
        let mut reset = false;
        w.lighting.uniforms(|k, v| {
            assert_eq!(k, "worldLightCount");
            reset = matches!(v, Uniform::Int(0));
        });
        assert!(reset);
    }
    #[test]
    fn glow_batch_fade_orientation_depth_and_pixels() {
        let mut w = world();
        let parent = w.group(None, Mat4::from_translation(-Vec3::Z * 99.));
        let style = Glow3D {
            direction: Vec3::Z,
            size: 0.1,
            min_pixels: 18.,
            fade_start: 50.,
            max_distance: 150.,
            intensity: 2.,
            ..Default::default()
        };
        let id = w.add_glow(Some(parent), Vec3::ZERO, style);
        let second = w.add_glow(
            Some(parent),
            Vec3::ZERO,
            Glow3D {
                direction: -Vec3::Z,
                ..style
            },
        );
        assert_eq!(w.nodes[id.0].geometry, w.nodes[second.0].geometry);
        assert!(!w.node(id).casts_shadow);
        let m = &w.materials[w.lighting.glow.unwrap().1.0];
        assert!(m.depth_test && !m.depth_write && m.blend == Blend::Additive);
        for height in [360, 1080] {
            let vp = w.camera.view_projection(1.);
            let mut stats = Stats {
                height,
                ..Default::default()
            };
            let (draws, shadow) = gpu::collect(&w, vp, Some(vp), &mut stats);
            assert_eq!(draws.len(), 2);
            assert!(shadow.is_empty());
            let mut seen = 0;
            gpu::batches(
                &w,
                &draws,
                vp,
                Mat4::IDENTITY,
                false,
                false,
                &mut stats,
                |batch, _| {
                    assert_eq!(batch.instances.len(), 2);
                    let mut total = 0.;
                    for i in batch.instances {
                        total += i[19];
                        let pixels = i[0] * vp.y_axis.y * height as f32 / 200.;
                        assert!((pixels - 18.).abs() < 0.001);
                    }
                    assert!((total - 1.).abs() < 0.001);
                    seen += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(seen, 1);
        }
        w.clear();
        assert!(w.lighting.glow.is_none());
    }
    #[test]
    fn kernels_are_valid_sksl() {
        let src = format!(
            "{}\nhalf4 main(float2 p) {{ return half4(worldPointTerm(float4(p,1.,1.),float3(1.),float3(0.),float3(0.,0.,1.),float3(0.,0.,1.),float3(1.),float3(.04),.25,.5,1.),worldGlow(p)); }}",
            include_str!("lights.sksl")
        );
        drawnui::skia::RuntimeEffect::make_for_shader(&src, None).unwrap();
    }
}
