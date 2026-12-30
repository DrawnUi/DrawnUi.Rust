use super::Vec3;
/// Camera-volume fog for World3D GL/WebGL2 and Android Vulkan. Independent of analytical Atmosphere.
/// All distances in world units, colors in linear RGB. Wind moves through scene per second.
#[derive(Clone, Copy, Debug)]
pub struct VolumetricFog3D {
    pub density: f32,
    pub base_height: f32,
    pub height_falloff: f32,
    pub start: f32,
    pub strength: f32,
    pub color: Vec3,
    pub sun_color: Vec3,
    /// Add to sample coordinates to compensate for floating origins.
    pub offset: Vec3,
    pub wind: Vec3,
    pub scale: f32,
    pub variation: f32,
    pub distance: f32,
    pub steps: u8,
    pub divisor: u8,
    pub light_scatter: f32,
}
impl Default for VolumetricFog3D {
    fn default() -> Self {
        Self {
            density: 0.028,
            base_height: 0.,
            height_falloff: 0.24,
            start: 4.,
            strength: 1.,
            color: Vec3::new(0.4, 0.5, 0.59),
            sun_color: Vec3::new(0.32, 0.26, 0.17),
            offset: Vec3::ZERO,
            wind: Vec3::new(1., 0., 0.3),
            scale: 22.,
            variation: 0.86,
            distance: 140.,
            steps: 12,
            divisor: 2,
            light_scatter: 0.55,
        }
    }
}
impl VolumetricFog3D {
    pub(super) fn active(mut self) -> Option<Self> {
        if ![
            self.density,
            self.base_height,
            self.height_falloff,
            self.start,
            self.strength,
            self.scale,
            self.variation,
            self.distance,
            self.light_scatter,
        ]
        .iter()
        .all(|v| v.is_finite())
            || ![self.color, self.sun_color, self.offset, self.wind]
                .iter()
                .all(|v| v.is_finite())
            || self.density <= 0.
            || self.strength <= 0.
            || self.distance <= self.start.max(0.)
            || self.scale <= 0.
        {
            return None;
        }
        self.start = self.start.max(0.);
        self.height_falloff = self.height_falloff.max(0.);
        self.steps = self.steps.clamp(4, 32);
        self.divisor = self.divisor.clamp(1, 4);
        self.variation = self.variation.clamp(0., 1.);
        self.strength = self.strength.min(1.);
        self.light_scatter = self.light_scatter.clamp(0., 4.);
        self.color = self.color.max(Vec3::ZERO);
        self.sun_color = self.sun_color.max(Vec3::ZERO);
        Some(self)
    }
}
#[test]
fn volume_bounds() {
    let mut f = VolumetricFog3D {
        steps: 255,
        divisor: 0,
        ..Default::default()
    };
    let a = f.active().unwrap();
    assert_eq!((a.steps, a.divisor), (32, 1));
    f.strength = 0.;
    assert!(f.active().is_none());
    f.strength = 1.;
    f.start = f.distance;
    assert!(f.active().is_none());
    f.start = 0.;
    f.wind.x = f32::NAN;
    assert!(f.active().is_none());
}

impl super::World3D {
    pub(crate) fn volume_settings(&self) -> Option<VolumetricFog3D> {
        if self.camera.ortho_height.is_some() {
            return None;
        }
        self.volumetric_fog.filter(|_|self.feature_enabled(super::WorldFeatures3D::VOLUMETRIC_FOG)).and_then(VolumetricFog3D::active)
    }
}
#[test]
fn volume_is_sksl() {
    let src = concat!(
        "uniform float4 medium,flow,rayLimits; uniform float3 mistColor,sunTint,lightDir; uniform float scatterGain; uniform int lightCount; uniform float2 volumeSize;",
        "float2 fogLookup(float2 q){return q;} float4 lampPosition(int i){return float4(1.);} float3 lampColor(int i){return float3(1.);}",
        "float sourceDepth(float2 p){return p.x;} float4 readVolume(float2 p){return float4(p,0.,1.);}",
        include_str!("volume.sksl"),
        include_str!("volume_composite.sksl"),
        "half4 main(float2 p){return half4(fogComposite(p,fogIntegral(float3(0.),float3(p,1.)).rgb),1.);}"
    );
    drawnui::skia::RuntimeEffect::make_for_shader(src, None).unwrap();
}

#[test]
fn composite_is_sksl(){
    let program=concat!(
      "uniform int stage;uniform float3 grade,lens,balance,clip; uniform float2 pixel,focus,volumeSize;",
      "float3 sourceColor(float2 q){return float3(q,1.);}float3 bloomColor(float2 q){return float3(q,0.);}",
      "float sourceDepth(float2 p){return p.x;} float4 readVolume(float2 p){return float4(p,0.,1.);}",
      include_str!("range.sksl"),
      "float3 finishReal(float3 c){return worldReal(c);}float3 finishShow(float3 c){return worldWide(c);}float3 finishGain(float3 c,float3 g){return c*g;}float3 finishGlow(float3 c){return c;}float finishWeight(float3 c){return 1.;}float finishInside(float2 q,float d,float3 s,float3 c){return 1.;}",
      include_str!("volume_composite.sksl"),include_str!("eye_distance.sksl"),include_str!("finish.sksl"),include_str!("sharpen.sksl"),
      "half4 main(float2 p){return half4(finishWorld(p)+sharpenWorld(p,1.),1.);}");
    drawnui::skia::RuntimeEffect::make_for_shader(program,None).unwrap();
}
