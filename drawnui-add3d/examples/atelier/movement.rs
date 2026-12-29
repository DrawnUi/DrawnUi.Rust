//! Dial-side cutaway. Decorative mechanism with matched wheel pitch and angular ratios.
use super::*;
use drawnui::skia::{PathBuilder, PathFillType};
use std::f32::consts::TAU;

const BORE: f32 = 0.792;
const GRAPHITE: Color = Color::from_rgb(55, 67, 78);
const STEEL: Color = Color::from_rgb(164, 176, 186);
const BRASS: Color = Color::from_rgb(225, 166, 74);
const RUBY: Color = Color::from_rgb(155, 14, 46);
// label, center, tooth count, starting angle, direction
const TRAIN: [(&str, f32, f32, usize, f32, f32); 5] = [
    ("center", 0., 0., 32, 0., 1.),
    ("idler", 0.338, 0., 20, 9., -1.),
    ("barrel", 0.338, 0.390, 40, 0., 1.),
    ("drive", 0.338, -0.351, 34, 180. / 34., 1.),
    ("pinion", -0.429, 0., 34, 180. / 34., -1.),
];

fn wheel(teeth: usize) -> Mesh3D {
    let radius = 6.5 * teeth as f32;
    let mut path = PathBuilder::new();
    // Polygonal tooth flanks, generated in milliscale for path tessellation.
    for i in 0..teeth {
        for (j, (shift, delta)) in [(-0.33, -11.), (-0.15, 10.), (0.15, 10.), (0.33, -11.)]
            .into_iter()
            .enumerate()
        {
            let a = (i as f32 + shift) * TAU / teeth as f32;
            let p = ((radius + delta) * a.cos(), (radius + delta) * a.sin());
            if i == 0 && j == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
    }
    path.close();
    // Windows between spokes have real internal walls.
    for i in 0..6 {
        for j in 0..=25 {
            let outside = j <= 12;
            let t = if outside { j } else { 25 - j };
            let r = if outside { radius - 33. } else { radius * 0.32 };
            let margin = if outside { 0.07 } else { 0.17 };
            let a = (i as f32 + margin + (1. - 2. * margin) * t as f32 / 12.) * TAU / 6.;
            let p = (r * a.cos(), r * a.sin());
            if j == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
        path.close();
    }
    Mesh3D::extrude(&path.detach().with_fill_type(PathFillType::EvenOdd), 22.)
}

fn disk(m: Model3D, name: String, x: f32, y: f32, z: f32, r: f32, h: f32, color: Color) -> Model3D {
    m.part(
        name,
        Mesh3D::lathe(
            &[(0., -h), (r, -h), (r, -0.004), (r - 0.004, 0.), (0., 0.)],
            48,
        ),
        color,
    )
    .turned(90., 0., 0.)
    .at(x, y, z)
    .surface(0.92, 0.19)
}

pub fn model() -> Model3D {
    let mut m = disk(
        Model3D::new(),
        "plate".into(),
        0.,
        0.,
        -0.077,
        0.844,
        0.042,
        GRAPHITE,
    );
    m = m
        .part(
            "retainer",
            Mesh3D::lathe(
                &[
                    (BORE, -0.082),
                    (0.842, -0.082),
                    (0.842, 0.048),
                    (0.824, 0.059),
                    (0.802, 0.059),
                    (BORE, 0.039),
                    (BORE, -0.082),
                ],
                128,
            ),
            STEEL,
        )
        .turned(90., 0., 0.)
        .surface(0.96, 0.16);
    for (name, x, y, teeth, _, _) in TRAIN {
        let r = teeth as f32 * 0.0065;
        m = disk(
            m,
            format!("well-{name}"),
            x,
            y,
            -0.069,
            r - 0.008,
            0.008,
            STEEL,
        );
        let mut tracks = vec![(0., -0.005)];
        for j in 1..=12 {
            let edge = r * j as f32 / 12.;
            tracks.extend([(edge - 0.004, 0.), (edge, -0.003)]);
        }
        // Traverse from rim to axis so lathe normals face dial (+Z after rotation).
        tracks.reverse();
        m = m
            .part(
                format!("turning-{name}"),
                Mesh3D::lathe(&tracks, 72),
                Color::from_rgb(122, 133, 144),
            )
            .at(x, y, -0.062)
            .turned(90., 0., 0.)
            .surface(0.88, 0.34);
        m = m
            .part(
                name,
                wheel(teeth),
                if name == "idler" { STEEL } else { BRASS },
            )
            .scaled(0.001, 0.001, 0.001)
            .at(x, y, -0.026)
            .surface(0.96, 0.105);
        m = disk(m, format!("axle-{name}"), x, y, 0.025, 0.041, 0.101, STEEL);
    }
    // Contoured bridges follow jewel seats and terminate at screwed bosses.
    for (i, (start, arcs)) in [
        (
            (-500., 0.),
            &[
                ((-505., 350.), (-280., 622.)),
                ((-100., 742.), (164., 660.)),
                ((280., 600.), (393., 435.)),
                ((425., 298.), (281., 347.)),
                ((-100., 527.), (-252., 215.)),
                ((-309., 118.), (-355., -15.)),
                ((-438., -123.), (-500., 0.)),
            ][..],
        ),
        (
            (-318., -591.),
            &[
                ((-383., -367.), (-160., -57.)),
                ((-28., 125.), (62., 46.)),
                ((112., -34.), (-40., -113.)),
                ((-217., -310.), (-119., -593.)),
                ((-188., -737.), (-318., -591.)),
            ][..],
        ),
        (
            (306., -286.),
            &[
                ((487., -235.), (609., -229.)),
                ((732., -243.), (623., -399.)),
                ((531., -549.), (463., -475.)),
                ((419., -387.), (326., -417.)),
                ((227., -372.), (306., -286.)),
            ][..],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut path = PathBuilder::new();
        path.move_to((start.0, -start.1));
        for &((cx, cy), (x, y)) in arcs {
            path.quad_to((cx, -cy), (x, -y));
        }
        path.close();
        let path = path.detach();
        let b = path.bounds();
        for (suffix, scale, z, h, color) in [
            ("rim", 0.001, 0.015, 46., STEEL),
            ("cap", 0.000966, 0.04, 5., Color::from_rgb(108, 123, 135)),
        ] {
            m = m
                .part(
                    format!("bridge{i}-{suffix}"),
                    Mesh3D::extrude(&path, h),
                    color,
                )
                .scaled(scale, scale, 0.001)
                .at(b.center_x() * 0.001, -b.center_y() * 0.001, z)
                .surface(0.93, if suffix == "rim" { 0.085 } else { 0.137 });
        }
    }
    for (i, (x, y)) in [
        (-0.21, 0.557),
        (-0.211, -0.56),
        (0.566, -0.341),
        (0.07, 0.568),
    ]
    .into_iter()
    .enumerate()
    {
        m = disk(m, format!("anchor{i}"), x, y, 0.047, 0.048, 0.12, GRAPHITE);
        m = disk(m, format!("screw{i}"), x, y, 0.052, 0.037, 0.009, STEEL);
        m = m
            .part(
                format!("groove{i}"),
                Mesh3D::cuboid(0.058, 0.009, 0.002),
                BLACK,
            )
            .at(x, y, 0.052)
            .turned(0., 0., 28. + i as f32 * 61.);
    }
    for (i, (x, y)) in [
        (0., 0.),
        (0.338, 0.39),
        (0.338, -0.351),
        (-0.429, 0.),
        (0.338, 0.),
    ]
    .into_iter()
    .enumerate()
    {
        m = disk(m, format!("bearing{i}"), x, y, 0.053, 0.049, 0.055, BRASS);
        m = disk(m, format!("jewel{i}"), x, y, 0.058, 0.027, 0.009, RUBY);
        m = disk(m, format!("pin{i}"), x, y, 0.063, 0.013, 0.007, STEEL);
    }
    for i in 0..8 {
        let a = (i as f32 + 0.5) * TAU / 8.;
        let (x, y) = (0.814 * a.cos(), 0.814 * a.sin());
        m = disk(m, format!("seat{i}"), x, y, 0.060, 0.022, 0.008, BLACK);
        m = disk(m, format!("bolt{i}"), x, y, 0.064, 0.018, 0.007, STEEL);
        m = m
            .part(
                format!("slot{i}"),
                Mesh3D::cuboid(0.028, 0.005, 0.002),
                BLACK,
            )
            .at(x, y, 0.064)
            .turned(0., 0., a.to_degrees() + i as f32 * 47.);
    }
    m
}
pub fn tick(scene: &mut impl Scene3DSet, t: f32) {
    for (name, _, _, teeth, phase, direction) in TRAIN {
        scene.set_node_pose(
            "movement",
            name,
            None,
            Some([0., 0., phase - direction * t * 6. * 32. / teeth as f32]),
        );
    }
}

#[test]
fn train_has_matching_pitch_and_opposite_rotation() {
    for (a, b) in [(0, 1), (1, 2), (1, 3), (0, 4)] {
        let (_, x, y, n, _, sign) = TRAIN[a];
        let (_, u, v, k, _, other) = TRAIN[b];
        assert!(((x - u).hypot(y - v) - (n + k) as f32 * 0.0065).abs() < 1e-5);
        assert_eq!(sign, -other);
    }
    for (_, x, y, n, _, _) in TRAIN {
        assert!(x.hypot(y) + n as f32 * 0.0065 + 0.010 < BORE);
    }
}
