// Cable-stayed crossing above navigable cut. Road height and shoreline are
// independent of water level. Tower footings sit outside shipping lane.
use super::*;

pub(super) const MID: f32 = 1152.;
pub(super) fn span(s: f32) -> bool {
    (s - MID).abs() <= 174.
}

pub(super) fn build(w: &mut World3D, cube: MeshId, steel: MaterialId, detail: &mut graphics::Scenery) {
    let concrete = w.material(Material3D {
        roughness: 0.86,
        reflected: true,
        scenery: true,
        ..Default::default()
    });
    let mut structural = w.material_mut(steel).clone();
    structural.roughness = 0.37;
    structural.metallic = 0.74;
    let structural = w.material(structural);
    let cable = w.material(Material3D {
        shading: Shading::MetallicRoughness,
        metallic: 0.80,
        reflectivity: 0.94,
        roughness: 0.245,
        scenery: true,
        reflected: true,
        ..Default::default()
    });
    // Ends of stays bury into sockets and towers. Spend triangles on
    // machined shoulders and recessed throats visible from road level.
    let stay = w.mesh(Mesh3D::lathe(&[(0.5,-0.5),(0.5,0.5)], 24));
    let far_stay = w.mesh(Mesh3D::lathe(&[(0.5,-0.5),(0.5,0.5)], 8));
    let sleeve = w.mesh(Mesh3D::lathe(&[(0.5,-0.5),(0.5,0.5)], 32));
    let collar = w.mesh(Mesh3D::lathe(&[
        (0.44,-0.5), (0.5,-0.43), (0.5,0.34), (0.47,0.43),
        (0.40,0.5), (0.32,0.5), (0.265,0.42), (0.245,0.24),
    ], 40));
    let mut member = |a: Vec3, b: Vec3, width, depth, mat, color| {
        let axis = b - a;
        let rot = Quat::from_rotation_arc(Vec3::Y, axis.normalize());
        let id = colored(
            w,
            None,
            if mat == cable {
                stay
            } else if mat == steel {
                collar
            } else if width == 0.39 {
                sleeve
            } else {
                cube
            },
            mat,
            Mat4::from_scale_rotation_translation(
                v(width, axis.length() + 0.04, depth),
                rot,
                (a + b) * 0.5,
            ),
            color,
        );
        // Keep repeated spans opaque. Per-member alpha fade sorts each
        // rail by depth and breaks instancing in both camera and sea mirror.
        // Preserve full cable length and diameter even across the bay.
        if mat == cable {
            detail.stays.push((id, far_stay, cable));
        }
    };
    for side in [-1., 1.] {
        let edge = |s, y| point(s, side * 7.28, y);
        for i in -29..29 {
            let s = MID + i as f32 * 6.;
            member(
                edge(s, -0.74),
                edge(s + 6., -0.74),
                1.12,
                1.12,
                concrete,
                0x788897,
            );
        }
        // Maintenance handrail beyond cable anchors and traffic barrier.
        for i in -58..58 {
            let s = MID + 3. * i as f32;
            let p = |s, y| point(s, side * 7.78, y);
            member(p(s, -0.25), p(s, 1.23), 0.078, 0.078, structural, 0x9a9c98);
            for y in [0.72, 1.2] {
                member(p(s, y), p(s + 3., y), 0.065, 0.065, structural, 0xb3b9b8);
            }
        }
        for dir in [-1., 1.] {
            let s = MID + dir * 60.;
            let leg = |height| point(s, side * (8.85 - height * 0.154), height);
            member(edge(s, -34.), edge(s, -1.), 5.4, 6.4, concrete, 0x85909b);
            // Paired box chords leave daylight through each laced tower.
            let z_axis = Quat::from_rotation_y(heading(s)) * Vec3::Z;
            let chord = |y, face: f32| leg(y) + z_axis * face * 1.14;
            for face in [-1., 1.] {
                member(
                    chord(-1., face),
                    chord(37., face),
                    1.34,
                    0.72,
                    structural,
                    0xc0b8aa,
                );
                member(
                    chord(-1., face) + Quat::from_rotation_y(heading(s)) * Vec3::X * 0.48 * side,
                    chord(37., face) + Quat::from_rotation_y(heading(s)) * Vec3::X * 0.48 * side,
                    0.24,
                    0.91,
                    structural,
                    0xf4ecd5,
                );
            }
            for i in 0..12 {
                let y = -1. + i as f32 * 3.15;
                member(
                    chord(y, -1.),
                    chord(y + 3.15, 1.),
                    0.24,
                    0.24,
                    structural,
                    0x666b70,
                );
                member(
                    chord(y, 1.),
                    chord(y + 3.15, -1.),
                    0.24,
                    0.24,
                    structural,
                    0x666b70,
                );
            }
            member(leg(37.), leg(38.), 2.2, 2.5, concrete, 0xffe7ca);
            for sign in [-1., 1.] {
                for j in 0..9 {
                    let i = j as f32;
                    let foot = edge(s + sign * (12. + 5.4 * i), 0.08);
                    let top = chord(17. + 2.25 * i, sign);
                    let axis = (top - foot).normalize();
                    member(
                        foot - Vec3::Y * 0.58,
                        foot + Vec3::Y * 0.32,
                        0.69,
                        0.94,
                        concrete,
                        0x787c81,
                    );
                    member(foot, foot + axis * 1.82, 0.39, 0.39, structural, 0x4a505a);
                    member(
                        foot + axis * 1.82,
                        foot + axis * 2.16,
                        0.43,
                        0.43,
                        steel,
                        0xe1dfda,
                    );
                    member(top, foot, 0.22, 0.22, cable, 0xbbbfc1);
                }
            }
            let pier = MID + dir * 132.;
            member(
                edge(pier, -34.),
                edge(pier, -1.),
                2.6,
                4.2,
                concrete,
                0x798793,
            );
        }
    }
    for s in [MID - 60., MID + 60.] {
        let frame = Quat::from_rotation_y(heading(s));
        // Parabolic portals with twin flanges, Warren webs and lateral ties.
        for (y, rise, bays) in [(9., 4.5, 14), (32., 1.7, 10)] {
            let half = 8.85 - y * 0.154;
            let rib = |i: i32, upper: bool, face: f32| {
                let u = 2. * i as f32 / bays as f32 - 1.;
                point(s, 0., 0.)
                    + frame
                        * v(
                            half * u,
                            y + rise * (1. - u * u) + if upper { 1.32 } else { 0. },
                            face * 1.14,
                        )
            };
            for i in 0..bays {
                for face in [-1., 1.] {
                    for upper in [false, true] {
                        member(
                            rib(i, upper, face),
                            rib(i + 1, upper, face),
                            0.38,
                            0.38,
                            structural,
                            0xc5bdae,
                        );
                    }
                    member(
                        rib(i, i % 2 == 0, face),
                        rib(i + 1, i % 2 != 0, face),
                        0.18,
                        0.18,
                        structural,
                        0xacc3cb,
                    );
                }
                member(
                    rib(i, false, -1.),
                    rib(i, false, 1.),
                    0.16,
                    0.16,
                    structural,
                    0x656971,
                );
                member(
                    rib(i, false, -1.),
                    rib(i + 1, false, 1.),
                    0.12,
                    0.12,
                    structural,
                    0x8b9ba1,
                );
            }
        }
    }
}

#[test]
fn route_and_channel_clearance() {
    for i in 0..LAP as usize {
        let s = i as f32;
        let p = point(s, 0., 0.);
        assert!((p.distance(point(s + 1., 0., 0.)) - 1.).abs() < 0.008);
        assert!(grade(s).abs() < 0.112);
        let offset = (p - point(LAP * 0.5, 0., 0.) * 0.5).abs();
        assert!(offset.x < 499. && offset.z < 499.);
    }
    assert!(altitude(MID) + 4.5 - 1.3 > 8. * 1.78);
    assert_eq!(altitude(tunnel::EXIT), 0.);
}
