// Left: library materials. Right: the same objects with their look in SkSL (`MaterialShader3D`),
// every hook used once. Both halves must be the same picture: prints "SkslCheck differ N of M"
// from a picture taken once nothing compiles any more (0 = the same). In the browser: examples/ahead with `?CHECK=sksl`.
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use glam::{Mat4, Quat, Vec3, Vec4};

fn lit(v: f32) -> Material3D {
    Material3D { shading: Shading::MetallicRoughness, color: Vec4::new(v, v, v, 1.), roughness: 0.8, exposure: 1., ..Default::default() }
}

fn unlit(r: f32, g: f32, b: f32) -> Material3D {
    Material3D { shading: Shading::Unlit, color: Vec4::new(r, g, b, 1.), ..Default::default() }
}

fn scene(sksl: bool) -> World3D {
    let mut world = World3D::new(Camera3D::perspective(50., 0.1, 400.));
    world.camera.eye = Vec3::new(0.3, 2.2, 7.);
    world.camera.target = Vec3::new(0., 0.8, 0.);
    world.sun_direction = Vec3::new(0.5, 0.8, 0.35).normalize();
    world.sun_color = Vec3::splat(1.2);
    world.sky_light = Vec3::splat(0.5);
    world.ground_light = Vec3::splat(0.4);
    world.clear = Vec3::new(0.1, 0.2, 0.4);
    world.resolution.target_ms = None;
    world.resolution.scale = 1.;
    world.msaa = false;
    world.smaa_auto = false;
    world.shadow = Some(ShadowMap3D { resolution: 1024, span: 24., center: Vec3::ZERO, bias: 0.0006, normal_bias: 0.05 });
    world.set_local_environment(Some(LocalEnvironment::new(Vec3::ZERO, Vec3::splat(30.), 1., Vec3::new(0.1, 0.05, 0.), Vec3::new(0.3, 0.6, 1.)).unwrap()));
    let pixels = (0..64 * 64).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, if (i / 8 + i / 512) % 2 == 0 { 220 } else { 30 }, 255]).collect();
    let art = world.texture(Texture::rgba(64, 64, pixels, true));
    let mesh = world.mesh(Mesh3D::cuboid(1., 1., 1.));
    // The library's material raised by `rise`, or `own` with the text.
    let mut put = |plain: Material3D, own: Material3D, text: &'static str, raw: bool, rise: f32, size: [f32; 3], at: [f32; 3]| {
        let mut at = Vec3::from(at);
        let material = if sksl {
            let shader = MaterialShader3D::new([text]);
            if let Err(why) = shader.check() {
                eprintln!("SkslCheck text refused: {why}");
            }
            Material3D { shader: Some(if raw { shader.raw() } else { shader }), ..own }
        } else {
            at.y += rise;
            plain
        };
        let material = world.material(material);
        world.add(None, mesh, material, Mat4::from_scale_rotation_translation(size.into(), Quat::IDENTITY, at));
    };
    let glow = Vec3::new(0.3, 0.1, 0.02);
    let glows = || [("glows".to_string(), Uniform::Vectors(vec![Vec4::ZERO, glow.extend(0.), glow.extend(0.) * 0.5]))].into();
    let pictured = |name: &str| Material3D { textures: [(name.to_string(), art)].into(), ..unlit(1., 1., 1.) };
    let shiny = |reflectivity| Material3D { metallic: 0.5, roughness: 0.3, reflectivity, ..lit(0.5) };
    let spark = |r, g, b| Material3D { blend: Blend::Additive, ..unlit(r, g, b) };
    put(lit(0.35), lit(0.7), "void surface(inout Surface3D s) { s.color *= .5; }", false, 0., [40., 0.2, 40.], [0., -0.1, 0.]);
    put(
        Material3D { emissive: glow, ..lit(0.5) },
        Material3D { uniforms: glows(), ..lit(0.5) },
        "uniform float4 glows[3]; void added(inout Surface3D s, inout Light3D l, inout float3 rgb) { for (int i = 1; i < 2; i++) rgb += glows[i].rgb; }",
        false, 0., [0.9, 0.9, 0.9], [-2., 0.45, 0.],
    );
    put(
        Material3D { emissive: glow, ..shiny(0.4) },
        Material3D { uniforms: glows(), ..shiny(0.8) },
        "uniform float4 glows[3]; void light(inout Surface3D s, inout Light3D l) { l.extra = glows[2].rgb * 2.; } void mirror(inout Surface3D s, inout Light3D l, inout Mirror3D m) { m.color *= .5; }",
        false, 0., [0.9, 0.9, 0.9], [-0.8, 0.45, 0.],
    );
    put(
        lit(0.6), lit(1.),
        "uniform float4 iCustom; void vertex(inout Vertex3D v) { v.position.y += .8; v.custom.x = .6; } void surface(inout Surface3D s) { s.color *= iCustom.x; }",
        false, 0.72, [0.9, 0.9, 0.9], [0.5, 0.45, 0.],
    );
    put(pictured("baseMap"), pictured("art"), "uniform shader art; uniform float2 iUV; void surface(inout Surface3D s) { s.color = art.eval(iUV).rgb; }", false, 0., [2., 2., 0.2], [-1.3, 1.6, -2.]);
    put(unlit(0.1, 0.3, 0.2), unlit(0.2, 0.6, 0.4), "void finish(inout Surface3D s, inout Light3D l, inout float3 rgb) { rgb *= .5; }", false, 0., [1.2, 2., 0.2], [0.8, 1.6, -2.]);
    put(spark(0.2, 0.1, 0.05), spark(1., 1., 1.), "void surface(inout Surface3D s) { s.color = pow(float3(.2, .1, .05), float3(1. / 2.2)); s.alpha = 1.; }", true, 0., [0.8, 0.8, 0.8], [1.8, 1.2, 0.5]);
    world.warm_up_shaders();
    world
}

/// Compares the halves of a picture every 2 s until they are the same (programs may still be
/// compiling), 15 times at most.
fn compare(layer: Handle<SkiaLayout>, tries: u32, cx: &mut Cx) {
    cx.after(layer, 2000., move |_: &mut Handle<SkiaLayout>, cx| {
        cx.take_screenshot(move |_: &mut Handle<SkiaLayout>, shot, cx| {
            // The two views; the browser's canvas is larger than both.
            let scale = shot.width as f32 / cx.canvas_size().width;
            let (width, half, height) = (shot.width as usize, (480. * scale) as usize, (360. * scale) as usize);
            let (mut differ, mut drawn) = (0, 0);
            for y in 0..height.min(shot.height as usize) {
                for x in 0..half {
                    let at = |x: usize| &shot.rgba[(y * width + x) * 4..][..3];
                    differ += at(x).iter().zip(at(x + half)).any(|(a, b)| a.abs_diff(*b) > 3) as usize;
                    drawn += (at(x) != at(0)) as usize;
                }
            }
            if (differ > 0 || drawn == 0) && tries < 15 {
                return compare(layer, tries + 1, cx);
            }
            eprintln!("SkslCheck differ {differ} of {} ({drawn} drawn)", half * height);
        });
    });
}

pub fn main() {
    drawnui_add3d::set_log_enabled(true);
    drawnui::run_sized("SkslCheck", 960., 360., || {
        let mut started = false;
        Box::new(
            Ui::new(Handle::default(), |layer: &mut Handle<SkiaLayout>| {
                let view = |sksl| SkiaWorld3D::animated(scene(sksl), |_, _| ()).width_request(480.).height_request(360.);
                SkiaLayout::new().fill().background_color(Color::from_rgb(0, 0, 0)).assign(layer).children((view(false), view(true).margin((480., 0., 0., 0.))))
            })
            .on_canvas_resized(move |layer: &mut Handle<SkiaLayout>, _, cx| {
                if !std::mem::replace(&mut started, true) {
                    compare(*layer, 1, cx);
                }
            }),
        )
    });
}
