//! All dimensions are relative to case radius. +Z points out through dial.
use super::*;
use drawnui::skia::{Data, Font, FontMgr, PathBuilder, utils::text_utils::get_path};
use std::f32::consts::{PI, TAU};

/// Dial artwork is drawn in design units: 1024 across, center 512, y down. Paths hold thousandths
/// of a case radius.
const UNIT: f32 = 1.18 / 1.024;
/// Name, center in design units, full turn, resting angle of the pointer.
pub const REGISTERS: [(&str, f32, f32, i32, f32); 3] = [
    ("left", 225., 512., 30, 36.),
    ("right", 799., 512., 12, -65.),
    ("low", 512., 792.4, 60, 160.),
];
const DIAL: Color = Color::from_rgb(22, 50, 74);
const REGISTER: Color = Color::from_rgb(18, 40, 58);

/// A bar cut from solid metal: straight walls, then a facet all around, then a flat top. The
/// outline is convex and counter-clockwise; every face keeps its own flat normal, so each catches
/// the light at its own moment.
fn facet(walls: f32, rise: f32, inset: f32, outline: &[[f32; 2]]) -> Mesh3D {
    let n = outline.len();
    let normal = |a: [f32; 2], b: [f32; 2]| {
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        let l = x.hypot(y);
        [-y / l, x / l]
    };
    let top: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            let a = normal(outline[(i + n - 1) % n], outline[i]);
            let b = normal(outline[i], outline[(i + 1) % n]);
            let k = inset / (1. + a[0] * b[0] + a[1] * b[1]);
            [outline[i][0] + (a[0] + b[0]) * k, outline[i][1] + (a[1] + b[1]) * k]
        })
        .collect();
    let (mut points, mut normals, mut indices) = (vec![], vec![], vec![]);
    let mut face = |p: &[[f32; 3]]| {
        let d = |k: usize| [p[k][0] - p[0][0], p[k][1] - p[0][1], p[k][2] - p[0][2]];
        let (a, b) = (d(1), d(2));
        let c = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let at = points.len() as u32;
        points.extend_from_slice(p);
        normals.extend(p.iter().map(|_| [c[0] / l, c[1] / l, c[2] / l]));
        for i in 2..p.len() as u32 {
            indices.extend([at, at + i - 1, at + i]);
        }
    };
    let at = |p: [f32; 2], z: f32| [p[0], p[1], z];
    for i in 0..n {
        let k = (i + 1) % n;
        let (a, b) = (outline[i], outline[k]);
        face(&[at(a, 0.), at(b, 0.), at(b, walls), at(a, walls)]);
        face(&[at(a, walls), at(b, walls), at(top[k], walls + rise), at(top[i], walls + rise)]);
    }
    face(&top.iter().map(|&p| at(p, walls + rise)).collect::<Vec<_>>());
    let uvs = vec![[0.; 2]; points.len()];
    Mesh3D::from_indexed(points, normals, uvs, indices).expect("facet mesh")
}

fn square(w: f32, h: f32) -> [[f32; 2]; 4] {
    let (w, h) = (w / 2., h / 2.);
    [[-w, -h], [w, -h], [w, h], [-w, h]]
}

fn cap(r: f32, h: f32) -> Mesh3D {
    Mesh3D::lathe_smooth(
        &[
            (r, 0.),
            (r, h * 0.55),
            (r * 0.94, h * 0.8),
            (r * 0.78, h * 0.95),
            (r * 0.5, h),
            (0., h),
        ],
        48,
    )
}

/// The print stands on the dial as pad-printed ink does: real relief, sharp at any distance.
fn print(mut m: Model3D) -> Model3D {
    let face = FontMgr::new().new_from_data(Data::new_copy(BOLD), None).unwrap();
    let text = |to: &mut PathBuilder, s: &str, x: f32, y: f32, size: f32| {
        let font = Font::from_typeface(face.clone(), size * UNIT);
        let left = (x - 512.) * UNIT - font.measure_str(s, None).0 / 2.;
        to.add_path(&get_path(s, (left, (y - 512.) * UNIT), &font), None);
    };
    let marks = |to: &mut PathBuilder, x: f32, y: f32, count: i32, skip: i32, inner: f32, outer: f32, width: f32| {
        for i in (0..count).filter(|i| skip == 0 || i % skip != 0) {
            let (sn, cs) = (i as f32 * TAU / count as f32).sin_cos();
            let p = |r: f32, side: f32| {
                ((x - 512. + sn * r + cs * side) * UNIT, (y - 512. - cs * r + sn * side) * UNIT)
            };
            to.move_to(p(inner, -width / 2.))
                .line_to(p(outer, -width / 2.))
                .line_to(p(outer, width / 2.))
                .line_to(p(inner, width / 2.))
                .close();
        }
    };
    let (mut white, mut gold) = (PathBuilder::new(), PathBuilder::new());
    let (mut fine, mut small) = (PathBuilder::new(), PathBuilder::new());
    text(&mut white, "A T E L I E R", 512., 184., 51.);
    text(&mut gold, "AUTOMATIC", 512., 234., 25.);
    marks(&mut fine, 512., 512., 240, 4, 712., 730., 2.2);
    for (_, x, y, n, _) in REGISTERS {
        marks(&mut small, x, y, 12, 0, 136., 155., 4.2);
        marks(&mut small, x, y, 60, 5, 146., 155., 2.);
        for i in 1..=4 {
            let (sn, cs) = (i as f32 * TAU / 4.).sin_cos();
            text(&mut small, &(i * n / 4).to_string(), x + sn * 103., y - cs * 103. + 12., 33.);
        }
    }
    for (name, mut path, z, height, color, metal, rough) in [
        ("print", white, 0.1534, 1.6, IVORY, 0., 0.55),
        ("print-gold", gold, 0.1534, 1.6, GOLD, 0., 0.5),
        ("print-fine", fine, 0.1532, 1.2, SLATE, 0., 0.6),
        ("print-small", small, 0.1562, 1.2, IVORY, 0., 0.55),
    ] {
        let path = path.detach();
        let b = *path.bounds();
        m = m
            .part(name, Mesh3D::extrude(&path, height), color)
            .scaled(0.001, 0.001, 0.001)
            .at(b.center_x() * 0.001, -b.center_y() * 0.001, z)
            .surface(metal, rough);
    }
    m
}

pub fn model() -> Model3D {
    // A polished dome that rolls light over its whole width, and a crisp inner chamfer down to the crystal.
    // Skirt and chamfer run on a little under the dome: no light shows through the seams.
    let dome: Vec<_> = (0..19)
        .map(|i| {
            let (sn, cs) = (i as f32 / 18. * PI / 2.).sin_cos();
            (0.886 + 0.106 * cs, 0.034 + 0.07 * sn)
        })
        .collect();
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
        .surface(1., 0.26)
        .part("rim", Mesh3D::lathe_smooth(&dome, 192), GOLD)
        .turned(90., 0., 0.)
        .at(0., 0., 0.11)
        .surface(1., 0.09)
        .part(
            "skirt",
            Mesh3D::lathe(&[(0.86, 0.), (0.978, 0.), (0.992, 0.012), (0.992, 0.034), (0.985, 0.045)], 192),
            GOLD,
        )
        .inside("rim")
        .surface(1., 0.24)
        .part(
            "chamfer",
            Mesh3D::lathe(&[(0.9, 0.1025), (0.886, 0.104), (0.868, 0.092), (0.868, 0.)], 192),
            GOLD,
        )
        .inside("rim")
        .surface(1., 0.12)
        .part(
            "chapter",
            Mesh3D::lathe(&[(0.857, 0.024), (0.857, 0.05), (0.838, 0.026), (0.838, 0.02)], 192),
            INK,
        )
        .turned(90., 0., 0.)
        .at(0., 0., 0.13)
        .surface(0.4, 0.36)
        // The plate is turned metal under clear lacquer: brushed from the center out it shows a sunburst.
        .part(
            "face",
            Mesh3D::lathe(&[(0.857, 0.02), (0.3, 0.0225), (0., 0.0226)], 192),
            DIAL,
        )
        .turned(90., 0., 0.)
        .at(0., 0., 0.13)
        .surface(0.62, 0.34);
    for (i, (name, x, y, _, angle)) in REGISTERS.into_iter().enumerate() {
        let (x, y) = ((x - 512.) * UNIT * 0.001, (512. - y) * UNIT * 0.001);
        // Fine turned rings, as a register is cut on a lathe.
        let mut rings = vec![(0.186, 0.), (0.186, 0.0024)];
        for j in 0..9 {
            let r = 0.118 * (1. - j as f32 / 9.);
            rings.extend([(r, 0.0024), (r - 0.0012, 0.0018), (r - 0.0024, 0.0024)]);
        }
        rings.push((0., 0.0024));
        let ring: Vec<_> = (0..9)
            .map(|j| {
                let (sn, cs) = (j as f32 / 8. * PI).sin_cos();
                (0.194 + 0.0085 * cs, 0.0062 * sn)
            })
            .collect();
        m = m
            .part(format!("register-{name}"), Mesh3D::lathe(&rings, 96), REGISTER)
            .turned(90., 0., 0.)
            .at(x, y, 0.1524)
            .surface(0.66, 0.36)
            .part(format!("ring-{name}"), Mesh3D::lathe_smooth(&ring, 128), GOLD)
            .turned(90., 0., 0.)
            .at(x, y, 0.152)
            .surface(1., 0.12)
            .part(
                format!("pivot{i}"),
                facet(
                    0.002,
                    0.003,
                    0.0022,
                    &[[-0.0045, -0.034], [0.0045, -0.034], [0.0062, 0.03], [0., 0.137], [-0.0062, 0.03]],
                ),
                ORANGE,
            )
            .at(x, y, 0.158)
            .turned(0., 0., angle)
            .surface(0., 0.3)
            .part(format!("hub{i}"), cap(0.0165, 0.0085), GOLD)
            .turned(90., 0., 0.)
            .inside(format!("pivot{i}"))
            .surface(1., 0.12);
    }
    m = print(m);
    for i in 0..60 {
        let major = i % 5 == 0;
        let a = i as f32 * 6.;
        let (sn, cs) = a.to_radians().sin_cos();
        if !major {
            m = m
                .part(format!("index{i}"), facet(0.004, 0.004, 0.002, &square(0.0085, 0.042)), IVORY)
                .at(sn * 0.795, cs * 0.795, 0.152)
                .turned(0., 0., -a)
                .surface(0., 0.4);
            continue;
        }
        let w = if i == 0 { 0.074 } else { 0.047 };
        m = m
            .part(format!("index{i}"), facet(0.014, 0.011, 0.0095, &square(w, 0.142)), GOLD)
            .at(sn * 0.742, cs * 0.742, 0.152)
            .turned(0., 0., -a)
            .surface(1., 0.11)
            .part(format!("lume{i}"), facet(0.0012, 0.0016, 0.0015, &square(w - 0.0205, 0.121)), IVORY)
            .at(sn * 0.742, cs * 0.742, 0.1768)
            .turned(0., 0., -a)
            .surface(0., 0.62)
            .emissive(IVORY, 0.1);
    }
    for (name, len, w, z, a) in [("hour", 0.44, 0.063, 0.18, 55.), ("minute", 0.645, 0.045, 0.198, -60.)] {
        // Sword shape: slim at the hub, widest near the end, polished facets on both sides of the lume.
        let sword = |cut: f32, tail: f32, tip: f32| {
            [
                [-w * 0.33 + cut, -tail],
                [w * 0.33 - cut, -tail],
                [w * 0.52 - cut, len * 0.8],
                [0., len - tip],
                [-w * 0.52 + cut, len * 0.8],
            ]
        };
        m = m
            .part(name, facet(0.0015, 0.0012, 0.0012, &sword(w * 0.17, -0.12, 0.05)), IVORY)
            .at(0., 0., z)
            .turned(0., 0., a)
            .surface(0., 0.62)
            .emissive(IVORY, 0.1)
            .part(format!("{name}-blade"), facet(0.005, 0.0085, w * 0.16, &sword(0., 0.13, 0.)), GOLD)
            .at(0., 0., -0.0132)
            .inside(name)
            .surface(1., 0.1)
            .part(format!("{name}-hub"), cap(0.046, 0.013), GOLD)
            .turned(90., 0., 0.)
            .at(0., 0., -0.0102)
            .inside(name)
            .surface(1., 0.1);
    }
    // Seconds: a needle with a counterweight, lacquered.
    m.part(
        "second",
        facet(0.0035, 0.0045, 0.0042, &[[-0.0062, -0.2], [0.0062, -0.2], [0.0024, 0.74], [-0.0024, 0.74]]),
        ORANGE,
    )
    .at(0., 0., 0.218)
    .turned(0., 0., -155.)
    .surface(0., 0.25)
        .part("second-hub", cap(0.034, 0.017), GOLD)
        .turned(90., 0., 0.)
        .at(0., 0., -0.004)
        .inside("second")
        .surface(1., 0.1)
        .part(
            "second-weight",
            Mesh3D::lathe_smooth(
                &[
                    (0.017, 0.),
                    (0.029, 0.),
                    (0.0305, 0.004),
                    (0.029, 0.008),
                    (0.0245, 0.0095),
                    (0.018, 0.008),
                    (0.017, 0.004),
                    (0.017, 0.),
                ],
                64,
            ),
            ORANGE,
        )
        .turned(90., 0., 0.)
        .at(0., -0.226, 0.)
        .inside("second")
        .surface(0., 0.25)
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
                        (r, 0.07),
                        (r * 0.965, 0.082),
                        (r * 0.85, 0.09),
                        (0., 0.092),
                    ],
                    64,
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
        .part("underside", dome(false), Color::from_argb(7, 255, 255, 255))
        .surface(0., 0.025)
        .part("sapphire", dome(true), Color::from_argb(22, 255, 255, 255))
        .surface(0., 0.025)
        .part("edge", edge, Color::from_argb(115, 224, 235, 240))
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
