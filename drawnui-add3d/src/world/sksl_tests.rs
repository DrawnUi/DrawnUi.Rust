use super::*;
use crate::world::{Blend, Camera3D, LocalEnvironment, TextureId, Vec3, World3D};

const SPARK: &str = "
    uniform float2 iUV;
    uniform float4 iData;
    half3 sparkColor(float2 uv, float age) {
        float2 p = uv * 2. - 1.;
        return half3(1., .5, .1) * exp(-6. * dot(p, p)) * (1. - age);
    }
    void surface(inout Surface3D s) {
        s.color = sparkColor(iUV, iData.x);
        s.alpha = 0.;
    }";

const CLOUD: &str = "
    uniform float2 iUV;
    uniform float3 iPosition, iViewDirection;
    uniform float iTime;
    uniform float cover;
    uniform shader baseMap;
    uniform shader noiseMap;
    void surface(inout Surface3D s) {
        float2 at = iUV + iTime * .01;
        float a = baseMap.eval(iUV).a * noiseMap.eval(atLevel(at, 2.)).r;
        a *= noiseMap.eval(withSteps(at * 2., changeX(iUV), changeY(iUV))).g;
        a += noiseMap.eval(moving(at, float2(.1, 0.))).b * pixelWidth(iPosition.x);
        if (a < cover) s.cut = true;
        s.color = haze(s.color * (.5 + .5 * iViewDirection.y)) * sunShadow(s.normal) + skyRadiance(s.normal, .5) * lightField(iPosition).a;
        s.alpha = saturate(a);
    }";

const LIT: &str = "
    uniform float3 iPosition, iNormal, iEye;
    uniform float4 iLightField, iAttribute0;
    uniform float iSide, iTime;
    uniform float4 detailParams;
    uniform float2 uvMotion;
    uniform float2 iUV;
    uniform shader detailMap;
    uniform float4 lamps[16];
    uniform float lampCount;
    const bool PAINT = false;
    void wetter(float much, inout float3 color, inout float3 n) {
        color *= 1. - much * .5;
        n = normalize(mix(n, float3(0., 1., 0.), much));
    }
    float visibility(float3 p) {
        float sum = 0.;
        for (int i = 0; i < 16; i++) {
            if (i >= int(lampCount)) break;
            sum += lamps[i].w / (1. + distance(p, lamps[i].xyz));
        }
        return sum;
    }
    void surface(inout Surface3D s) {
        float grain = detailMap.eval(moving(iUV * detailParams.xy, uvMotion)).g;
        wetter(grain * iAttribute0.x, s.color, s.normal);
        s.coat = iNormal * iSide;
        s.own.x = grain;
    }
    void light(inout Surface3D s, inout Light3D l) {
        l.fill *= 1. - s.own.x;
        l.extra = float3(.1) * sunShadowOnce(s.normal);
        l.place = float4(.5, .5, .5, 1.);
    }
    void mirror(inout Surface3D s, inout Light3D l, inout Mirror3D m) {
        m.color = mix(m.color, s.color, worldZoneWeight(m.ray.y, .2));
        if (!m.coat) m.added = m.fresnel * m.roughness;
    }
    void added(inout Surface3D s, inout Light3D l, inout float3 rgb) {
        float lamp = visibility(iPosition) * (1. - iLightField.w);
        if (PAINT) lamp *= (1. - s.metallic) * l.through;
        rgb += lamp * s.base;
    }
    void finish(inout Surface3D s, inout Light3D l, inout float3 rgb) {
        rgb += .01 * sin(iTime) * step(distance(iPosition, iEye), 1.);
    }";

const WAVING: &str = "
    uniform float iTime;
    uniform float4x4 iModel, iViewProjection;
    uniform float4 wind[2];
    void vertex(inout Vertex3D v) {
        v.position.y += sin(v.position.x + iTime) * wind[1].x * v.uv.x;
        v.normal = cross(float3(0., 0., 1.), float3(1., cos(v.position.x), 0.));
        v.custom.x = (iModel * float4(v.position, 1.)).y;
    }
    void place(float3 position, inout float4 clip) {
        clip.z = min(clip.z, (iViewProjection * float4(position, 1.)).w);
    }";

fn world() -> World3D {
    World3D::new(Camera3D::perspective(45., 0.1, 100.))
}

fn lit() -> Material3D {
    Material3D { shading: Shading::MetallicRoughness, ..Default::default() }
}

fn with(mut m: Material3D, shader: MaterialShader3D, pictures: &[&str]) -> Material3D {
    for (i, p) in pictures.iter().enumerate() {
        m.textures.insert(p.to_string(), TextureId(i));
    }
    m.shader = Some(shader);
    m
}

/// The stages of `m` as the renderers compile them, through the Vulkan and the Metal translator.
fn translates(w: &World3D, m: &Material3D) -> (String, String) {
    m.shader.as_ref().unwrap().check().unwrap();
    let key = gpu::material_key(w, m, false);
    for probe in [false, true] {
        let (vs, fs) = (gpu::world_fragment(key.0), gpu::fragment_variant(key.1, probe));
        crate::render::translates(&vs, &fs).unwrap_or_else(|e| panic!("{e}\n{vs}\n{fs}"));
    }
    if m.shader.as_ref().unwrap().moves() {
        let depth = gpu::material_key(w, m, true);
        crate::render::translates(&gpu::world_fragment(depth.0), depth.1).unwrap();
        for skinned in [gpu::skinned(key, true), gpu::skinned(depth, true)] {
            assert_ne!(skinned.0, key.0);
            crate::render::translates(&gpu::world_fragment(skinned.0), &gpu::world_fragment(skinned.1)).unwrap();
        }
    }
    (key.0.into(), key.1.into())
}

#[test]
fn a_material_without_hooks_keeps_the_library_stages() {
    let (w, m) = (world(), lit());
    let plain = gpu::material_key(&w, &m, false);
    let none = with(lit(), MaterialShader3D::new(["float unused(float x) { return x; }"]), &[]);
    assert_eq!(gpu::material_key(&w, &none, false), plain);
    assert_eq!(gpu::material_key(&w, &none, true), gpu::material_key(&w, &m, true));
}

#[test]
fn an_unlit_surface_has_only_the_inputs_it_reads() {
    let m = with(Material3D { shading: Shading::Unlit, blend: Blend::Additive, ..Default::default() }, MaterialShader3D::new([SPARK]).raw(), &[]);
    let (_, fs) = translates(&world(), &m);
    for absent in ["in vec3 P;", "in vec3 N;", "eye", "shadowMap", "airControl", "discard;\n    outputColor", "iTime"] {
        assert!(!fs.contains(absent), "{absent} in\n{fs}");
    }
}

#[test]
fn pictures_haze_shadow_and_sky_in_an_unlit_surface() {
    let base = Material3D { shading: Shading::Unlit, blend: Blend::Alpha, depth_fade: 1., ..Default::default() };
    let both = with(base.clone(), MaterialShader3D::new([CLOUD]), &["baseMap", "noiseMap"]);
    let (_, fs) = translates(&world(), &both);
    assert!(fs.contains("if(dui_s.cut)discard;"));
    // Taken off: another program without the picture and its reads.
    let one = with(base, MaterialShader3D::new([CLOUD]), &["baseMap"]);
    let (_, fs) = translates(&world(), &one);
    assert!(!fs.contains("sampler2D noiseMap") && !fs.contains("(noiseMap,"), "{fs}");
}

#[test]
fn every_hook_of_a_lit_surface_in_every_variant() {
    let mut w = world();
    let mut m = with(lit(), MaterialShader3D::new([LIT]), &["detailMap"]);
    let (_, fs) = translates(&w, &m);
    // The library's own uniforms are declared once, and the app's `visibility` steps aside.
    assert_eq!(fs.matches("uniform sampler2D detailMap").count(), 1);
    assert!(fs.contains("float app_visibility("));
    w.shadow_samples = Some(9);
    m.blend = Blend::Alpha;
    m.thin_glass = true;
    m.alpha_cutoff = 0.5;
    m.set_clearcoat(Some((1., 0.1)));
    w.set_color_look(Some(Default::default())).unwrap();
    translates(&w, &m);
    w.set_local_environment(Some(LocalEnvironment::new(Vec3::ZERO, Vec3::ONE, 0.5, Vec3::ZERO, Vec3::ONE).unwrap()));
    translates(&w, &m);
}

#[test]
fn points_move_for_the_picture_the_shadow_and_a_skinned_mesh() {
    let reads = "uniform float4 iCustom; void surface(inout Surface3D s) { s.color *= iCustom.x; }";
    let m = with(lit(), MaterialShader3D::new([WAVING, reads]), &[]);
    assert!(m.own_vertex());
    translates(&world(), &m);
    let unlit = with(Material3D { shading: Shading::Unlit, ..Default::default() }, MaterialShader3D::new([WAVING, reads]), &[]);
    translates(&world(), &unlit);
}

#[test]
fn texts_are_read_as_one_and_hooks_run_in_order() {
    let first = "uniform float strong; float half_of(float x) { return x * .5; } void surface(inout Surface3D s) { s.color.r = half_of(strong); }";
    let then = "uniform float strong; void surface(inout Surface3D s) { s.color.g = half_of(strong); }";
    let m = with(lit(), MaterialShader3D::new([first]).when("snowMap", "uniform shader snowMap; void surface(inout Surface3D s) { s.color = snowMap.eval(float2(0.)).rgb; }").with(then), &[]);
    let (_, fs) = translates(&world(), &m);
    assert!(fs.find("dui_surface_0(dui_s);").unwrap() < fs.find("dui_surface_2(dui_s);").unwrap());
    assert!(!fs.contains("snowMap"));
    let mut snow = m.clone();
    snow.textures.insert("snowMap".into(), TextureId(0));
    assert!(translates(&world(), &snow).1.contains("dui_surface_1(dui_s);"));
}

#[test]
fn a_fixed_value_replaces_the_constant() {
    let m = |on: bool| with(lit(), MaterialShader3D::new([LIT]).fixed("PAINT", on), &["detailMap"]);
    assert!(translates(&world(), &m(true)).1.contains("const bool PAINT = true;"));
    assert!(translates(&world(), &m(false)).1.contains("const bool PAINT = false;"));
    assert!(MaterialShader3D::new([LIT]).fixed("PAINTED", true).check().unwrap_err().contains("PAINTED"));
}

#[test]
fn an_error_names_the_text_and_its_line_and_leaves_the_plain_surface() {
    let bad = [
        ("uniform float2 p;\nvoid surface(inout Surface3D s) {\n s.color.r = atLevel(p, 0.).x; }", "text 2, line 3"),
        ("void surface(inout Surface3D s) {\n s.color = lost.eval(float2(0.)).rgb; }", "text 2, line 2"),
        ("uniform float2 iPosition; void surface(inout Surface3D s) { s.color.rg = iPosition; }", "iPosition is a float3"),
        ("uniform float4 sun; void surface(inout Surface3D s) { s.color = sun.rgb; }", "sun is the library's"),
        ("uniform float4 iCustom; void surface(inout Surface3D s) { s.color = iCustom.rgb; }", "iCustom"),
    ];
    // What Skia finds: the library built for .NET has none, the app checks there.
    let skia: &[(&str, &str)] = match cfg!(feature = "net-world") {
        true => &[],
        false => &[
            ("\n\nvoid surface(inout Surface3D s) { s.color = nothing; }", "text 2, line 3"),
            ("void surface(Surface3D s, float x) { }", "surface"),
        ],
    };
    let w = world();
    for &(text, says) in bad.iter().chain(skia) {
        let shader = MaterialShader3D::new(["float fine(float x) { return x; }", text]);
        let why = shader.check().unwrap_err();
        assert!(why.contains(says), "{why}");
        assert_eq!(gpu::material_key(&w, &with(lit(), shader, &[]), false), gpu::material_key(&w, &lit(), false));
    }
    let mut both = with(lit(), MaterialShader3D::new([LIT]), &[]);
    both.fragment = Some(gpu::standard());
    assert_eq!(gpu::material_key(&w, &both, false).1, gpu::variant(gpu::standard(), 2, 0));
}
