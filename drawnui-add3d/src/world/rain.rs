use super::*;
/// Repeating wind-driven rain above a horizontal plane. Origin Y is impact height.
/// Distances are world units, time in seconds, wet impacts are optional.
#[derive(Clone, Copy, Debug)]
pub struct Rain3D {
    pub count: u32,
    pub seed: u32,
    pub half_width: f32,
    pub half_depth: f32,
    pub height: f32,
    pub wind: [f32; 2],
    pub fall_speed: f32,
    pub shutter: f32,
    pub width: f32,
    pub ripple_radius: f32,
    pub color: Vec4,
}
impl Default for Rain3D {
    fn default() -> Self {
        Self {
            count: 5600,
            seed: 37,
            half_width: 18.,
            half_depth: 22.,
            height: 12.,
            wind: [1.6, 0.35],
            fall_speed: 12.,
            shutter: 0.016,
            width: 0.014,
            ripple_radius: 0.14,
            color: Vec4::new(0.78, 0.87, 1., 0.42),
        }
    }
}
impl World3D {
    /// One mesh for drops, splashes and expanding rings. Set state once per frame.
    pub fn add_rain(&mut self, center: Vec3, r: Rain3D) -> Result<NodeId, &'static str> {
        if ![
            r.half_width,
            r.half_depth,
            r.height,
            r.width,
            r.fall_speed,
            r.shutter,
        ]
        .iter()
        .all(|v| v.is_finite() && *v > 0.)
            || !r.wind.iter().all(|v| v.is_finite())
            || !r.ripple_radius.is_finite()
            || r.ripple_radius < 0.
        {
            return Err("Invalid rain dimensions");
        }
        let n = self.add_particles(
            None,
            center,
            ParticleSystem3D {
                count: r.count,
                seed: r.seed,
                extent: Vec3::ONE,
                velocity: Vec3::ZERO,
                spread: Vec3::ONE,
                color: r.color,
                ..Default::default()
            },
        )?;
        let mat = self.node(n).geometry.unwrap().1;
        self.node(n).effect = WorldFeatures3D::RAIN;
        let m = self.material_mut(mat);
        m.vertex = Some(include_str!("rain.vert"));
        m.fragment = Some(include_str!("rain.frag"));
        m.uniforms.clear();
        m.uniforms.insert(
            "boxSize".into(),
            Uniform::Vec3(Vec3::new(r.half_width, r.height, r.half_depth)),
        );
        m.uniforms.insert(
            "rainWind".into(),
            Uniform::Vec3(Vec3::new(r.wind[0], -r.fall_speed, r.wind[1])),
        );
        m.uniforms.insert(
            "rainLens".into(),
            Uniform::Vec3(Vec3::new(r.shutter, r.width, r.ripple_radius)),
        );
        self.set_rain_state(n, center, 0., 1., 0., 0.);
        Ok(n)
    }
    /// Scroll is integrated scene displacement toward +Z. Speed is its derivative.
    pub fn set_rain_state(
        &mut self,
        id: NodeId,
        center: Vec3,
        seconds: f32,
        intensity: f32,
        scroll: f32,
        speed: f32,
    ) {
        let n = self.node(id);
        n.visible = intensity > 0.
            && center.is_finite()
            && [seconds, intensity, scroll, speed]
                .iter()
                .all(|v| v.is_finite());
        if !n.visible {
            return;
        }
        n.local = Mat4::from_translation(center);
        n.data = Vec4::new(seconds, intensity.min(1.), scroll, speed);
    }
}
#[test]
fn rain_lifecycle() {
    let mut w = World3D::new(Camera3D::perspective(60., 0.1, 150.));
    let r = Rain3D {
        count: 12,
        ..Default::default()
    };
    assert!(w.add_rain(Vec3::ZERO, Rain3D { height: 0., ..r }).is_err());
    let id = w.add_rain(Vec3::ZERO, r).unwrap();
    w.set_rain_state(id, Vec3::ZERO, 1., 0., 1., 4.);
    assert!(!w.node(id).visible);
    w.set_rain_state(id, Vec3::Y, 2., 0.75, 3., 5.);
    assert!(w.node(id).visible);
    assert_eq!(w.node(id).data, Vec4::new(2., 0.75, 3., 5.));
}
#[test]
fn rain_shader_sksl() {
    let src = concat!(
        include_str!("rain.sksl"),
        "half4 main(float2 p){float3 q=rainPath(float3(p,1.),float3(1.),0.5,1.,2.);return half4(q,rainMask(p,0.1,0.5));}"
    );
    drawnui::skia::RuntimeEffect::make_for_shader(src, None).unwrap();
}
