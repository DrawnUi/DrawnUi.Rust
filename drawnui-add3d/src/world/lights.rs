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

/// Cone light with finite range. Shares the 12 local-light slots with point lights;
/// spots take theirs first. Angles are half-angles in degrees, measured from `direction`;
/// light fades from full at `inner_angle` to none at `outer_angle`. Spot lights cast no shadows
/// (only the sun does). Shaders get spot code only while a world has a spot: without one,
/// worlds draw exactly as before, at the same speed.
#[derive(Clone, Copy, Debug)]
pub struct SpotLight3D {
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub range: f32,
    pub inner_angle: f32,
    pub outer_angle: f32,
    /// How strongly volumetric fog shows the cone: 1 = physical, higher makes only the
    /// shaft in the air brighter (surfaces unchanged), 0 = no shaft. The shaft scales with the
    /// fog's density, and near 1 it is barely visible in thin fog: 16 gives a clear shaft in
    /// moderate fog, a light street mist needs 64 to 128. No upper limit.
    pub fog_scatter: f32,
}
impl Default for SpotLight3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            direction: -Vec3::Y,
            color: Vec3::ONE,
            intensity: 1.,
            range: 10.,
            inner_angle: 20.,
            outer_angle: 30.,
            fog_scatter: 1.,
        }
    }
}

/// One packed slot: position + 1/r², color + cone scale (0 = point), axis + cos outer.
type Slot = [Vec4; 3];

#[derive(Clone, Default)]
pub(super) struct Lighting {
    pub glow: Option<(MeshId, MaterialId)>,
    pub count: usize,
    pub positions: [[Vec4; 4]; 3],
    pub colors: [[Vec4; 4]; 3],
    pub axes: [[Vec4; 4]; 3],
    /// Spots among the drawn slots (they come first).
    spot_count: usize,
    points: ([Slot; 12], usize, usize),
    spots: ([Slot; 12], usize, usize),
    warned: bool,
}

impl World3D {
    /// Replace list, without allocation. Pass [] to turn off. Caller selects priority.
    pub fn set_point_lights(&mut self, lights: &[PointLight3D]) {
        self.replace_points(lights.iter().copied());
    }

    pub(super) fn replace_points(&mut self, lights: impl Iterator<Item = PointLight3D>) {
        let (slots, n, asked) = &mut self.lighting.points;
        (*n, *asked) = (0, 0);
        for light in lights {
            let Some(slot) = slot(light.position, light.color * light.intensity, light.intensity, light.radius)
            else {
                continue;
            };
            *asked += 1;
            if *n < 12 {
                slots[*n] = slot;
                *n += 1;
            }
        }
        self.lighting.pack();
    }

    /// Replace spot list, without allocation. Pass [] to turn off. Caller selects priority.
    /// Set spots before the scene's warm-up: the first spot in a world switches its shaders to
    /// the spot variants, which a running scene would build on the frame it appears.
    pub fn set_spot_lights(&mut self, lights: &[SpotLight3D]) {
        let (slots, n, asked) = &mut self.lighting.spots;
        (*n, *asked) = (0, 0);
        for light in lights {
            let axis = light.direction.normalize_or_zero();
            let outer = light.outer_angle.clamp(0.1, 89.9).to_radians().cos();
            let inner = light.inner_angle.clamp(0., light.outer_angle.clamp(0.1, 89.9)).to_radians().cos();
            let Some(mut slot) = slot(light.position, light.color * light.intensity, light.intensity, light.range)
            else {
                continue;
            };
            if axis == Vec3::ZERO || !outer.is_finite() || !inner.is_finite() {
                continue;
            }
            slot[1].w = 1. / (inner - outer).max(1e-4);
            // The axis length carries the fog gain (the shaders normalize it for the cone).
            slot[2] = (axis * light.fog_scatter.max(0.).max(1e-6)).extend(outer);
            *asked += 1;
            if *n < 12 {
                slots[*n] = slot;
                *n += 1;
            }
        }
        self.lighting.pack();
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

/// Whether a stage reads the point lights only through `standard.frag`'s own loop, which adds
/// nothing past a light's radius. Code of its own may use them otherwise: it keeps the whole list.
fn standard_lights(fs: &'static str) -> bool {
    thread_local! { static SEEN: std::cell::RefCell<std::collections::HashMap<(usize, usize), bool>> = Default::default(); }
    SEEN.with_borrow_mut(|seen| {
        *seen.entry((fs.as_ptr() as usize, fs.len())).or_insert_with(|| {
            let uses = |text: &str| ["worldLightCount", "worldPos", "worldRgb", "worldAxis"].map(|n| text.matches(n).count());
            let found = uses(fs);
            found == [0; 4] || found == uses(include_str!("standard.frag"))
        })
    })
}

fn slot(position: Vec3, color: Vec3, intensity: f32, radius: f32) -> Option<Slot> {
    let radius2 = radius * radius;
    if !position.is_finite()
        || !color.is_finite()
        || color.min_element() < 0.
        || color.max_element() <= 0.
        || intensity <= 0.
        || radius <= 0.
        || !radius2.is_normal()
    {
        return None;
    }
    Some([position.extend(1. / radius2), color.extend(0.), Vec4::ZERO])
}

impl Lighting {
    fn pack(&mut self) {
        let (points, np, asked_points) = &self.points;
        let (spots, ns, asked_spots) = &self.spots;
        self.count = 0;
        self.spot_count = (*ns).min(12);
        let asked = asked_points + asked_spots;
        if asked > 12 && !self.warned {
            self.warned = true;
            crate::log_line(&format!(
                "World3D: {asked_spots} spot + {asked_points} point lights asked, 12 drawn (spots first); the rest are left out"
            ));
        }
        for s in spots[..*ns].iter().chain(&points[..*np]).take(12) {
            let (i, j) = (self.count / 4, self.count % 4);
            self.positions[i][j] = s[0];
            self.colors[i][j] = s[1];
            self.axes[i][j] = s[2];
            self.count += 1;
        }
    }
    /// Any spot drawn: shaders are built with spot code only then (gpu::world_options).
    pub fn has_spots(&self) -> bool {
        self.spot_count > 0
    }

    /// All lights, a bit each.
    pub fn all(&self) -> u16 {
        (1 << self.count) - 1
    }

    /// The lights whose radius reaches a mesh, a bit each: its sphere, then its box where the axes
    /// stand square. Left out: only what the shader's own radius test drops at every pixel. All of
    /// them where the bounds do not hold (`cull` off, a custom vertex stage, a billboard).
    pub fn reaching(&self, n: &Node, m: &Material3D, matrix: Mat4, center: Vec3, radius: f32, half: Vec3) -> u16 {
        let all = self.all();
        if all == 0 || !n.cull || m.vertex.is_some() || m.billboard || crate::render::debug_flag("nolightlist")
            || !m.fragment.is_none_or(standard_lights)
        {
            return all;
        }
        let axes = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|a| a.truncate());
        let len2 = axes.map(|a| a.length_squared());
        let square = len2.iter().all(|l| l.is_normal())
            && [(0, 1), (1, 2), (2, 0)].iter().all(|&(a, b)| {
                axes[a].dot(axes[b]).abs() <= 1e-4 * (len2[a] * len2[b]).sqrt()
            });
        let mut mask = 0;
        for i in 0..self.count {
            let light = self.positions[i / 4][i % 4];
            let to = light.truncate() - center;
            // Room for rounding here and in the interpolated position of a pixel.
            let reach = light.w.sqrt().recip() * 1.001 + 0.001 + 1e-5 * center.abs().max_element();
            let sphere = reach + radius;
            // Written so that a NaN keeps the light.
            if to.length_squared() > sphere * sphere {
                continue;
            }
            if square {
                let mut gap2 = 0.;
                for k in 0..3 {
                    let past = (to.dot(axes[k]).abs() / len2[k] - half[k]).max(0.);
                    gap2 += past * past * len2[k];
                }
                if gap2 > reach * reach {
                    continue;
                }
            }
            mask |= 1 << i;
        }
        mask
    }

    /// The lights of `mask` alone, in their order.
    pub fn only(&self, mask: u16) -> Self {
        // Spot code reads the axes of whatever is in the list.
        let mut list = Self { spot_count: self.spot_count, ..Self::default() };
        for i in (0..self.count).filter(|i| mask >> i & 1 == 1) {
            let (a, b) = (list.count / 4, list.count % 4);
            list.positions[a][b] = self.positions[i / 4][i % 4];
            list.colors[a][b] = self.colors[i / 4][i % 4];
            list.axes[a][b] = self.axes[i / 4][i % 4];
            list.count += 1;
        }
        list
    }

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
            if self.has_spots() {
                set(["worldAxis0", "worldAxis1", "worldAxis2"][i], matrix(self.axes[i]));
            }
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
    fn a_draw_keeps_every_light_that_touches_its_box() {
        // Sampled points of random boxes: whatever light reaches one of them stays in the list.
        let mut seed = 7u32;
        let mut r = move |a: f32, b: f32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            a + (b - a) * (seed >> 8) as f32 / (1 << 24) as f32
        };
        let (mut kept, mut dropped) = (0, 0);
        for round in 0..400 {
            let mut w = world();
            let list: Vec<_> = (0..12).map(|_| PointLight3D {
                position: Vec3::new(r(-20., 20.), r(-5., 5.), r(-20., 20.)),
                color: Vec3::ONE, intensity: 1., radius: r(0.5, 8.),
            }).collect();
            w.set_point_lights(&list);
            let size = Vec3::new(r(0.1, 30.), r(0.1, 3.), r(0.1, 6.));
            let mesh = w.mesh(Mesh3D::cuboid(size.x, size.y, size.z));
            let mat = w.material(Material3D::default());
            let mut matrix = Mat4::from_scale_rotation_translation(
                Vec3::new(r(0.2, 2.), r(0.2, 2.), r(0.2, 2.)),
                Quat::from_euler(glam::EulerRot::XYZ, r(-3., 3.), r(-3., 3.), r(-3., 3.)),
                Vec3::new(r(-15., 15.), 0., r(-15., 15.)),
            );
            if round % 4 == 0 {
                matrix *= Mat4::from_cols(Vec4::X, Vec4::new(r(-1., 1.), 1., 0., 0.), Vec4::Z, Vec4::W); // sheared
            }
            let node = w.add(None, mesh, mat, matrix);
            w.node(node).cull = true;
            let g = &w.meshes[mesh.0];
            let radius = g.radius * (matrix.x_axis.length_squared() + matrix.y_axis.length_squared() + matrix.z_axis.length_squared()).sqrt();
            let mask = w.lighting.reaching(&w.nodes[node.0], &w.materials[mat.0], matrix, matrix.transform_point3(g.center), radius, g.half_extents);
            for (i, l) in list.iter().enumerate() {
                let touches = (0..11 * 11 * 11).any(|k| {
                    let q = Vec3::new((k % 11) as f32, (k / 11 % 11) as f32, (k / 121) as f32) / 10. - 0.5;
                    matrix.transform_point3(g.center + 2. * q * g.half_extents).distance(l.position) < l.radius
                });
                assert!(!touches || mask >> i & 1 == 1, "round {round} light {i}");
                if mask >> i & 1 == 1 { kept += 1 } else { dropped += 1 }
            }
        }
        assert!(kept > 100 && dropped > 2000, "{kept} {dropped}");
    }
    #[test]
    fn draws_of_one_material_carry_their_own_lights() {
        let mut w = world();
        let light = |x: f32| PointLight3D { position: Vec3::new(x, 0., -20.), color: Vec3::ONE, intensity: 1., radius: 3. };
        w.set_point_lights(&[light(-10.), light(0.), light(10.)]);
        let mat = w.material(Material3D { shading: Shading::MetallicRoughness, ..Default::default() });
        let own = w.material(Material3D { shading: Shading::MetallicRoughness, vertex: Some("custom"), ..Default::default() });
        // A mesh each, so each is a draw of its own; the last material may move its vertices.
        for (x, m) in [(-10., mat), (5., mat), (10., mat), (5., own)] {
            let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
            w.add(None, mesh, m, Mat4::from_translation(Vec3::new(x, 0., -20.)));
        }
        // Copies drawn in one call share the lights of all of them.
        let mesh = w.mesh(Mesh3D::cuboid(1., 1., 1.));
        for x in [-10., 10.] {
            w.add(None, mesh, mat, Mat4::from_translation(Vec3::new(x, 0., -20.)));
        }
        let vp = w.camera.view_projection(1.);
        let mut stats = Stats::default();
        let (draws, _) = gpu::collect(&w, vp, None, &mut stats);
        let mut seen = vec![];
        gpu::batches(&w, &draws, vp, Mat4::IDENTITY, false, false, &mut stats, |b, _| {
            let int = |name| b.values.iter().rev().find_map(|(n, v)| match v { Uniform::Int(i) if *n == name => Some(*i), _ => None });
            let first = b.values.iter().find_map(|(n, v)| match v { Uniform::Matrix(m) if *n == "worldPos0" => Some(m.x_axis.x), _ => None });
            assert_eq!(int("worldHasLights"), Some(1));
            seen.push((b.lights, int("worldLightCount").unwrap(), first));
            Ok(())
        }).unwrap();
        seen.sort_by_key(|s| (s.0, s.1));
        assert_eq!(seen, [(0, 0, None), (0b001, 1, Some(-10.)), (0b100, 1, Some(10.)), (0b101, 2, Some(-10.)), (0b111, 3, Some(-10.))]);
    }
    #[test]
    fn stages_with_light_code_of_their_own_keep_all_lights() {
        assert!(standard_lights(include_str!("standard.frag")));
        assert!(standard_lights("void main(){}"));
        assert!(standard_lights(concat!("#define MATERIAL_SURFACE\n", include_str!("standard.frag"))));
        assert!(!standard_lights(concat!("vec4 halo(){return worldPos0[0];}\n", include_str!("standard.frag"))));
    }
    #[test]
    fn spots_follow_points_share_twelve_slots_and_carry_cones() {
        let mut w = world();
        let point = PointLight3D { position: Vec3::Y, color: Vec3::ONE, intensity: 1., radius: 2. };
        let spot = SpotLight3D { direction: Vec3::new(0., -2., 0.), inner_angle: 10., outer_angle: 20., ..Default::default() };
        w.set_spot_lights(&[spot, SpotLight3D { direction: Vec3::ZERO, ..spot }]);
        assert_eq!(w.lighting.count, 1);
        let cone = w.lighting.colors[0][0].w;
        let expect = 1. / (10f32.to_radians().cos() - 20f32.to_radians().cos());
        assert!((cone - expect).abs() < 1e-3 * expect);
        assert_eq!(w.lighting.axes[0][0], (-Vec3::Y).extend(20f32.to_radians().cos()));
        w.set_spot_lights(&[SpotLight3D { fog_scatter: 4., ..spot }]);
        assert_eq!(w.lighting.axes[0][0].truncate(), -Vec3::Y * 4.);
        w.set_spot_lights(&[spot]);
        w.set_point_lights(&[point; 12]);
        assert_eq!(w.lighting.count, 12);
        assert_eq!(w.lighting.colors[0][0].w, cone);
        assert!(w.lighting.colors.iter().flatten().skip(1).all(|c| c.w == 0.));
        assert!(w.lighting.warned);
        w.set_point_lights(&[]);
        assert_eq!(w.lighting.count, 1);
        w.set_spot_lights(&[]);
        assert_eq!(w.lighting.count, 0);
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
