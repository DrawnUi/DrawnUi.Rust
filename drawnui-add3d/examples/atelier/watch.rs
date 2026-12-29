//! All dimensions are relative to case radius. +Z points out through dial.
use super::*;
use drawnui::skia::{self, Data, Font, FontMgr, Paint};
use std::f32::consts::TAU;

pub fn dial() -> Texture3D {
    let mut surface = skia::surfaces::raster_n32_premul((1536, 1536)).unwrap();
    let c = surface.canvas();
    c.clear(INK);
    // Print over full circular face. Keep register positions in original design units.
    c.translate((768., 768.));
    let scale = 1536. * 1.18 / (1024. * 1.714);
    c.scale((scale, scale));
    c.translate((-512., -512.));
    let mut line = Paint::default();
    line.set_anti_alias(true);
    for i in 0..240 {
        let (x, y) = (i as f32 * TAU / 240.).sin_cos();
        let major = i % 4 == 0;
        line.set_color(if major { IVORY } else { SLATE })
            .set_stroke_width(if major { 2.6 } else { 1.5 });
        let r = if major { 713. } else { 722. };
        c.draw_line(
            (512. + x * r, 512. + y * r),
            (512. + x * 731., 512. + y * 731.),
            &line,
        );
    }
    let face = FontMgr::new()
        .new_from_data(Data::new_copy(BOLD), None)
        .unwrap();
    let text = |s: &str, x: f32, y: f32, size: f32, col: Color| {
        let font = Font::from_typeface(face.clone(), size);
        let w = font.measure_str(s, None).0;
        c.draw_str(
            s,
            (x - w / 2., y),
            &font,
            Paint::default().set_color(col).set_anti_alias(true),
        );
    };
    text("A T E L I E R", 512., 146., 51., IVORY);
    text("AUTOMATIC", 512., 196., 25., GOLD);
    for (x, y, n) in [(225., 510., 30), (799., 510., 12), (512., 792., 60)] {
        let mut p = Paint::default();
        p.set_anti_alias(true);
        for (r, color) in [(180., GOLD), (176., BLACK), (164., SLATE), (161., INK)] {
            c.draw_circle((x, y), r, p.set_color(color));
        }
        for j in 0..24 {
            p.set_style(skia::PaintStyle::Stroke)
                .set_color(Color::from_rgb(39, 59, 68))
                .set_stroke_width(1.6);
            c.draw_circle((x, y), 7. + j as f32 * 5., &p);
        }
        for i in 0..60 {
            let (sn, cs) = (i as f32 * TAU / 60.).sin_cos();
            let r = if i % 5 == 0 { 135. } else { 148. };
            c.draw_line(
                (x + sn * r, y + cs * r),
                (x + sn * 156., y + cs * 156.),
                p.set_stroke_width(if i % 5 == 0 { 4. } else { 2. })
                    .set_color(IVORY),
            );
        }
        for i in 1..=4 {
            let (sn, cs) = (i as f32 * TAU / 4.).sin_cos();
            text(
                &(i * n / 4).to_string(),
                x + sn * 99.,
                y - cs * 99. + 13.,
                34.,
                IVORY,
            );
        }
    }
    Texture3D::from_image(&surface.image_snapshot()).unwrap()
}

fn face_plate() -> Mesh3D {
    let mut path = skia::PathBuilder::new();
    for i in 0..160 {
        let (x, y) = (i as f32 * TAU / 160.).sin_cos();
        let pt = (x * 857., y * 857.);
        if i == 0 {
            path.move_to(pt);
        } else {
            path.line_to(pt);
        }
    }
    path.close();
    Mesh3D::extrude(&path.detach(), 5.)
}

pub fn model() -> Model3D {
    let mut m = Model3D::new()
        .part(
            "body",
            Mesh3D::lathe(
                &[
                    (0., -0.19),
                    (0.91, -0.19),
                    (0.98, -0.15),
                    (1., -0.11),
                    (1., 0.08),
                    (0.97, 0.11),
                    (0.875, 0.11),
                    (0.852, 0.084),
                    (0.852, -0.12),
                    (0., -0.12),
                ],
                128,
            ),
            GOLD,
        )
        .turned(90., 0., 0.)
        .surface(1., 0.26);
    // Keep attachment transforms in dial coordinates rather than lathe space.
    m = m
        .part(
            "rim",
            Mesh3D::lathe(
                &[
                    (0.86, 0.),
                    (0.97, 0.),
                    (0.99, 0.02),
                    (0.99, 0.07),
                    (0.95, 0.1),
                    (0.87, 0.1),
                    (0.85, 0.08),
                    (0.85, 0.),
                    (0.86, 0.),
                ],
                160,
            ),
            GOLD,
        )
        .surface(1., 0.18)
        .turned(90., 0., 0.)
        .at(0., 0., 0.11)
        .part("chapter", Mesh3D::cylinder(0.855, 0.035), INK)
        .turned(90., 0., 0.)
        .at(0., 0., 0.13)
        .surface(0., 0.52)
        .part("face", face_plate(), Color::WHITE)
        .scaled(0.001, 0.001, 0.001)
        .at(0., 0., 0.15)
        .surface(0., 0.52);
    for i in 0..60 {
        let major = i % 5 == 0;
        let (w, h, r) = if major {
            (0.041, 0.134, 0.747)
        } else {
            (0.009, 0.045, 0.795)
        };
        let a = i as f32 * 6.;
        let (sn, cs) = a.to_radians().sin_cos();
        m = m
            .part(
                format!("index{i}"),
                Mesh3D::cuboid(w, h, 0.018),
                if major { GOLD } else { IVORY },
            )
            .at(sn * r, cs * r, 0.157)
            .turned(0., 0., -a)
            .surface(if major { 0.87 } else { 0. }, 0.24);
        if major {
            m = m
                .part(
                    format!("lume{i}"),
                    Mesh3D::cuboid(0.023, 0.094, 0.004),
                    IVORY,
                )
                .at(sn * r, cs * r, 0.169)
                .turned(0., 0., -a)
                .emissive(IVORY, 0.23);
        }
    }
    for (i, (x, y, a)) in [(-0.331, 0., 36.), (0.331, 0., -65.), (0., -0.323, 160.)]
        .into_iter()
        .enumerate()
    {
        m = m
            .part(format!("sub{i}"), Mesh3D::cylinder(0.019, 0.012), GOLD)
            .turned(90., 0., 0.)
            .at(x, y, 0.163)
            .part(
                format!("pointer{i}"),
                Mesh3D::cuboid(0.011, 0.15, 0.009),
                ORANGE,
            )
            .at(0., 0.055, 0.)
            .inside(format!("pivot{i}"))
            .part(format!("pivot{i}"), Mesh3D::sphere(0.009), GOLD)
            .at(x, y, 0.171)
            .turned(0., 0., a);
    }
    for (name, len, w, z, a, col) in [
        ("hour", 0.44, 0.063, 0.18, 55., GOLD),
        ("minute", 0.645, 0.045, 0.198, -60., GOLD),
        ("second", 0.74, 0.012, 0.218, -155., ORANGE),
    ] {
        m = m
            .part(name, Mesh3D::sphere(0.032), col)
            .at(0., 0., z)
            .turned(0., 0., a)
            .part(
                format!("{name}-blade"),
                Mesh3D::cuboid(w, len + 0.13, 0.012),
                col,
            )
            .at(0., len / 2. - 0.065, 0.)
            .inside(name)
            .surface(0.6, 0.24);
        if name != "second" {
            m = m
                .part(
                    format!("{name}-inlay"),
                    Mesh3D::cuboid(w * 0.53, len - 0.13, 0.004),
                    IVORY,
                )
                .at(0., len / 2. + 0.035, 0.009)
                .inside(name)
                .emissive(IVORY, 0.28);
        }
    }
    m
}

pub fn hardware() -> Model3D {
    let mut m = Model3D::new();
    for side in [-1., 1.] {
        for x in [-0.535, 0.535] {
            m = m
                .part(
                    format!("lug{x}/{side}"),
                    Mesh3D::rounded_cuboid(0.155, 0.49, 0.22, 0.048, false),
                    GOLD,
                )
                .at(x, 0.913 * side, -0.054)
                .turned(-11. * side, 0., x * side * 8.)
                .surface(1., 0.27);
        }
    }
    for (i, y) in [-0.365, 0., 0.365].into_iter().enumerate() {
        let r = if i == 1 { 0.106 } else { 0.072 };
        m = m
            .part(
                format!("crown{i}"),
                Mesh3D::lathe(
                    &[
                        (0., -0.11),
                        (r * 0.72, -0.11),
                        (r * 0.72, -0.02),
                        (r, -0.01),
                        (r, 0.076),
                        (r * 0.85, 0.09),
                        (0., 0.09),
                    ],
                    48,
                ),
                GOLD,
            )
            .at(if i == 1 { 1.047 } else { 0.988 }, y, 0.)
            .turned(0., 0., -90.)
            .surface(1., 0.22);
        if i == 1 {
            for j in 0..30 {
                let (sn, cs) = (j as f32 * TAU / 30.).sin_cos();
                m = m
                    .part(format!("flute{j}"), Mesh3D::cuboid(0.078, 0.01, 0.01), GOLD)
                    .at(1.082, r * cs, r * sn)
                    .surface(1., 0.25);
            }
        }
    }
    m
}

/// Separate assemblies share case origin. Each plugs into the body node.
pub fn bracelet() -> Model3D {
    let mut m = Model3D::new();
    for side in [-1., 1.] {
        for i in 0..7 {
            let t = i as f32;
            let y = (1.045 + t * 0.215) * side;
            for k in -2..=2 {
                let x = k as f32;
                let edge = k == 2 || k == -2;
                let width = if edge {
                    0.224
                } else if k == 0 {
                    0.292
                } else {
                    0.058
                };
                m = m
                    .part(
                        format!("link{side}/{i}/{k}"),
                        Mesh3D::rounded_cuboid(width, 0.211, 0.145, 0.025, false),
                        if edge || k == 0 { SLATE } else { GOLD },
                    )
                    .at(
                        if edge { x * 0.174 } else { x * 0.18 },
                        y,
                        -0.077 - 0.012 * t * t + if k == 0 { 0.018 } else { 0. },
                    )
                    .turned(-side * t * 5.8, 0., 0.)
                    .surface(0.94, if edge { 0.38 } else { 0.21 });
            }
        }
    }
    m
}

pub fn leather() -> Model3D {
    let mut m = Model3D::new();
    for side in [-1., 1.] {
        let leather = Color::from_rgb(95, 48, 27);

        m = m
            .part(
                format!("hide{side}"),
                Mesh3D::rounded_cuboid(0.90, 1.73, 0.157, 0.068, false),
                leather,
            )
            .at(0., side * 1.81, -0.19)
            .turned(-side * 9., 0., 0.)
            .surface(0., 0.7);
        for edge in [-1., 1.] {
            for j in 0..16 {
                let y = 1.09 + j as f32 * 0.096;
                m = m
                    .part(
                        format!("seam{side}_{edge}_{j}"),
                        Mesh3D::lathe_smooth(
                            &[(0., -0.038), (0.005, -0.034), (0.006, -0.024),
                              (0.006, 0.024), (0.005, 0.034), (0., 0.038)], 8,
                        ),
                        Color::from_rgb(197, 146, 99),
                    )
                    .at(edge * 0.372, side * y, -0.111 - (y - 1.81) * 0.1584)
                    .turned(-side * 9., 0., edge * (8. + (j as f32 * 3.73).sin()))
                    .surface(0., 0.73);
            }
        }
    }
    m
}

/// At 21 mm per case radius this is 0.76 mm sapphire. Both domes clear
/// central seconds hub, with ground bevels standing proud of bezel.
pub const CRYSTAL_THICKNESS: f32 = 0.036;
pub fn crystal() -> Model3D {
    let dome = |top: bool| {
        let profile: Vec<_> = (0..=36)
            .map(|i| {
                let t = (if top { 36 - i } else { i }) as f32 / 36.;
                (
                    0.859 * t,
                    0.066 * (1. - t * t) + if top { CRYSTAL_THICKNESS } else { 0. },
                )
            })
            .collect();
        Mesh3D::lathe_smooth(&profile, 192)
    };
    // Outer section from bottom to top. Keep bevel normals crisp.
    let edge = Mesh3D::lathe(
        &[
            (0.859, 0.),
            (0.864, 0.002),
            (0.867, 0.006),
            (0.867, CRYSTAL_THICKNESS - 0.008),
            (0.865, CRYSTAL_THICKNESS - 0.003),
            (0.859, CRYSTAL_THICKNESS),
        ],
        192,
    );
    Model3D::new()
        .part("underside", dome(false), Color::WHITE)
        .surface(0., 0.025)
        .part("sapphire", dome(true), Color::WHITE)
        .surface(0., 0.025)
        .part("edge", edge, Color::from_rgb(224, 235, 240))
        .surface(0., 0.085)
}

/// Resolve exact glTF URIs from bundled files on every host.
pub fn inserts() -> GltfAsset3D {
    if option_env!("ATELIER_KHR_BUILD") == Some("1") {
        khr_inserts()
    } else {
        ext_inserts()
    }
}

pub fn ext_inserts() -> GltfAsset3D {
    resolve_insert(include_bytes!("packed.gltf"), "packed.bin", include_bytes!("packed.bin"))
}

pub fn khr_inserts() -> GltfAsset3D {
    resolve_insert(include_bytes!("khr.gltf"), "khr.bin", include_bytes!("khr.bin"))
}

fn resolve_insert(doc: &'static [u8], name: &str, bytes: &'static [u8]) -> GltfAsset3D {
    GltfAsset3D::resolve(doc, |uri| match uri {
        path if path == name => Some(bytes),
        #[cfg(feature = "ktx2")]
        "leather.ktx2" => Some(include_bytes!("leather.ktx2")),
        #[cfg(not(feature = "ktx2"))]
        "leather.jpg" => Some(include_bytes!(
            "../../../examples/gallery3d/assets/leather.jpg"
        )),
        _ => None,
    })
    .expect("Atelier strap resources")
}
