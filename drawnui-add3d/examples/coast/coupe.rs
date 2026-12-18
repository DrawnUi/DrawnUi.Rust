//! Procedural fastback. Shared curved surfaces, indexed once per material.
use super::*;
use std::f32::consts::{PI, TAU};

#[derive(Default)]
struct Surface {
    distant: bool,
    flip_uv: bool,
    reflection_occlusion: f32,
    panel: u32,
    uv: Vec<[f32; 2]>,
    points: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}
impl Surface {
    // Differentiate continuous surface for smooth normals, including along patch boundaries.
    fn patch(&mut self, nx: u32, ny: u32, flip: bool, c: u32, f: impl Fn(f32, f32) -> Vec3) {
        let reduce = |n: u32| {
            if self.distant {
                match n {
                    1..=3 => 1,
                    4..=10 => 3,
                    _ => (n / 4).max(6),
                }
            } else {
                n
            }
        };
        let (nx, ny) = (reduce(nx), reduce(ny));
        let start = self.points.len() as u32;
        let color = tint(c).to_array();
        for j in 0..=ny {
            for i in 0..=nx {
                let (u, t) = (i as f32 / nx as f32, j as f32 / ny as f32);
                let e = 0.0005;
                let dx = f((u + e).min(1.), t) - f((u - e).max(0.), t);
                let dy = f(u, (t + e).min(1.)) - f(u, (t - e).max(0.));
                let n = dx.cross(dy).normalize_or_zero();
                self.uv.push([
                    0.003 + 0.994 * if self.flip_uv { 1. - u } else { u },
                    (self.panel as f32 + 0.012 + 0.976 * t) / 4.,
                ]);
                self.points.push(f(u, t).to_array());
                self.normals.push((if flip { -n } else { n }).to_array());
                self.colors.push(color);
                if i < nx && j < ny {
                    let a = start + j * (nx + 1) + i;
                    let b = a + nx + 1;
                    if flip {
                        self.indices.extend([a, b, a + 1, a + 1, b, b + 1])
                    } else {
                        self.indices.extend([a, a + 1, b, a + 1, b + 1, b])
                    }
                }
            }
        }
    }
    fn oval(&mut self, p: Vec3, r: Vec3, c: u32) {
        self.patch(16, 8, false, c, |u, t| {
            let a = TAU * u;
            let h = (t - 0.5) * PI;
            p + r * v(h.cos() * a.cos(), h.sin(), -h.cos() * a.sin())
        })
    }
    fn upload(self, w: &mut World3D) -> MeshId {
        let len = self.points.len();
        let id =
            w.mesh(Mesh3D::from_indexed(self.points, self.normals, self.uv, self.indices).unwrap());
        w.geometry(id).edit(0..len, |vs| {
            for (p, c) in vs.iter_mut().zip(self.colors) {
                p.color = c;
                p.attributes[0] = [p.position[1], p.position[2], self.reflection_occlusion, 0.]
            }
        });
        id
    }
}
const WHITE: u32 = 0xffffff;
const BLACK: u32 = 0x11141c;
const SILVER: u32 = 0xbcc4cf;
fn bell(x: f32) -> f32 {
    (-x * x).exp()
}
pub(super) fn front_hub_x() -> f32 {
    width(-1.32) - 0.132
}
fn width(z: f32) -> f32 {
    0.959 + 0.101 * bell((z - 1.32) / 0.71) + 0.054 * bell((z + 1.35) / 0.61)
        - 0.068 * (z / 2.2).powi(8)
}
// Sculpted shoulders above both axles, with rolled outer edge and rising rear deck.
fn deck(x: f32, z: f32) -> Vec3 {
    let a = x.abs();
    let arch = bell((z.abs() - 1.32) / 0.61);
    let y = 0.816 + 0.045 * z - 0.125 * (z / 2.2).powi(6)
        + 0.098 * bell((z - 2.18) / 0.18)
        + (0.05 + 0.115 * arch) * bell((a - 0.795) / 0.193)
        - 0.115 * a.powi(16);
    v(
        x * width(z),
        y,
        z - z.signum() * (z / 2.2).powi(5).abs() * (0.095 * x * x + 0.235 * x.powi(8)),
    )
}
fn side(k: f32, z: f32, t: f32) -> Vec3 {
    let p = deck(k, z);
    let d = (p.z.abs() - 1.32).abs();
    let bottom = if d < 0.406 {
        0.354 + (0.406f32.powi(2) - d * d).sqrt()
    } else {
        0.149
    };
    v(
        p.x - k * (0.052 * t * t + 0.031 * (PI * t).sin() * bell(z / 0.9)),
        p.y + (bottom - p.y) * t,
        p.z,
    )
}
fn end(k: f32, x: f32, t: f32) -> Vec3 {
    let p = deck(x, 2.2 * k);
    v(
        p.x - 0.052 * x * t * t,
        p.y * (1. - t) + 0.149 * t,
        p.z + k * (1. - x.powi(8)) * (0.032 * (PI * t).sin() - 0.099 * t.powi(5)),
    )
}
// Long glasshouse with continuous roof and tapered quarter windows.
fn canopy(x: f32, z: f32) -> Vec3 {
    let h = (1. - ((z - 0.12) / 1.47).powi(2)).max(0.);
    let a = x.abs();
    let crown = 0.61 * h.powf(1.65) * (1. - 0.14 * x * x - 0.86 * a.powi(7));
    v(x * (0.73 + 0.122 * h), 0.737 + 0.031 * z + crown, z)
}
pub(super) struct Coupe {
    wing: [MeshId; 2],
    axles: [MeshId; 2],
    front_right: Option<MeshId>,
    pub(super) tire: MaterialId,
    roof: (MeshId, MaterialId),
    rear: (MeshId, MaterialId),
    exhaust: (MeshId, MaterialId),
    bore: (MeshId, MaterialId),
    parts: Vec<(MeshId, MaterialId, bool)>,
}
impl Coupe {
    pub(super) fn new(
        w: &mut World3D,
        paint: MaterialId,
        glass: MaterialId,
        mat: MaterialId,
        lamp: MaterialId,
        sponsor: MaterialId,
        mirror: MaterialId,
        distant: bool,
    ) -> Self {
        let mut rear = Surface {
            distant,
            ..Default::default()
        };
        let mut lenses = Surface::default();
        let (mut shell, mut windows, mut trim, mut lights, wheels) = (
            Surface {
                distant,
                ..Default::default()
            },
            Surface {
                distant,
                ..Default::default()
            },
            Surface {
                distant,
                ..Default::default()
            },
            Surface {
                distant,
                ..Default::default()
            },
            Surface {
                distant,
                ..Default::default()
            },
        );
        let mut front_right = (!distant).then(Surface::default);
        let mut axles = [
            wheels,
            Surface {
                distant,
                ..Default::default()
            },
        ];
        shell.patch(36, 48, true, WHITE, |u, t| deck(2. * u - 1., 4.4 * t - 2.2));
        let mut roof = Surface {
            distant,
            ..Default::default()
        };
        roof.patch(32, 42, true, WHITE, |u, t| {
            canopy(2. * u - 1., 2.94 * t - 1.35)
        });
        for k in [-1., 1.] {
            shell.panel = 1;
            shell.patch(36, 10, k > 0., WHITE, |u, t| end(k, 2. * u - 1., t));
            shell.flip_uv = k > 0.;
            shell.panel = 2;
            shell.patch(112, 7, k < 0., WHITE, |u, t| side(k, 4.4 * u - 2.2, t));
            shell.flip_uv = false;
            trim.patch(112, 2, k < 0., BLACK, |u, t| {
                side(k, 4.4 * u - 2.2, 1.) - v(k * 0.29 * t, 0., 0.)
            });
            windows.patch(24, 15, k > 0., 0x162534, |u, t| {
                let x = 2. * u - 1.;
                let z = 0.12
                    + k * (0.367 + 0.86 * t - 0.085 * x * x + 0.034 * x.powi(8) * (1. - 2. * t));
                canopy(x * (0.632 + 0.125 * t), z) + v(0., 0.009, 0.)
            });
            windows.patch(24, 8, k < 0., 0x162534, |u, t| {
                let z = 0.11 + (2. * u - 1.) * (0.48 + 0.454 * t);
                canopy(k * (0.697 + 0.225 * t + 0.046 * (2. * u - 1.).powi(4)), z)
                    + v(k * 0.009, 0.005, 0.)
            });
            trim.oval(v(k * 0.921, 0.952, -0.645), v(0.15, 0.029, 0.045), BLACK);
            shell.panel = 3;
            shell.oval(v(k * 1.039, 0.995, -0.642), v(0.137, 0.072, 0.106), WHITE);
            // Convex green-tinted lens recessed into narrow rubber surround.
            let center = v(k * 1.044, 0.994, -0.531);
            trim.oval(center, v(0.118, 0.059, 0.015), BLACK);
            lenses.patch(12, 8, false, 0x80b995, |u, t| {
                let a = 2. * u - 1.;
                let b = 2. * t - 1.;
                let x = a * (1. - 0.5 * b * b).sqrt();
                let y = b * (1. - 0.5 * a * a).sqrt();
                center
                    + v(
                        0.104 * x,
                        0.048 * y,
                        0.022 - 0.012 * x * x - 0.009 * y * y - 0.005 * y,
                    )
            });
            // Curved LED signatures, dark lens surrounds and recessed lower intakes.
            for (offset, thick, c) in [
                (0., 0.15, 0x240e1b),
                (0.008, 0.071, 0xff101e),
                (0.012, 0.023, 0xffb398),
            ] {
                let strip = if offset == 0. { &mut trim } else { &mut rear };
                strip.patch(32, 3, k > 0., c, |u, t| {
                    let x = k * (0.042 + 0.932 * u);
                    end(
                        1.,
                        x,
                        0.276 - 0.081 * u * u + thick * (t - 0.5) * (1. - 0.91 * u.powi(9)),
                    ) + v(0., 0., 0.006 + offset)
                });
            }
            lights.patch(14, 2, k < 0., 0xd9faff, |u, t| {
                deck(k * (0.38 + 0.51 * u), -2.112 + 0.23 * u * u + 0.055 * t) + v(0., 0.012, 0.)
            });
            for (wheels, z) in axles.iter_mut().zip([-1.32, 1.32]) {
                // Near front wheels pivot at their hubs. Distant cars keep paired meshes.
                let split = z < 0. && !distant;
                let wheels = if split && k > 0. {
                    front_right.as_mut().unwrap()
                } else {
                    wheels
                };
                let center = if split { Vec3::ZERO } else { v(k * (width(z) - 0.132), 0., 0.) };
                let profile = [
                    (-0.15, 0.01),
                    (-0.15, 0.317),
                    (-0.125, 0.352),
                    (-0.093, 0.367),
                    (0.086, 0.367),
                    (0.119, 0.349),
                    (0.134, 0.318),
                    (0.134, 0.275),
                    (0.132, 0.263),
                    (0.111, 0.252),
                    (0.09, 0.01),
                ];
                for (i, p) in profile.windows(2).enumerate() {
                    wheels.patch(
                        32,
                        1,
                        k < 0.,
                        match i {
                            7 | 8 => SILVER,
                            9 => 0x343941,
                            _ => BLACK,
                        },
                        |u, t| {
                            let r = p[0].1 * (1. - t) + p[1].1 * t;
                            center
                                + v(
                                    k * (p[0].0 * (1. - t) + p[1].0 * t),
                                    r * (u * TAU).cos(),
                                    r * (u * TAU).sin(),
                                )
                        },
                    );
                }
            }
        }

        let mut bore = Surface {
            distant,
            ..Default::default()
        };
        let mut exhaust = Surface {
            distant,
            reflection_occlusion: 1.,
            ..Default::default()
        };
        // Full-width diffuser, raised deck lip and twin polished exhaust outlets.
        for k in [-1., 1.] {
            trim.patch(36, 6, k < 0., BLACK, |u, t| {
                let x = 2. * u - 1.;
                end(k, x, 1. - t * (0.286 + 0.198 * x * x) * (1. - x.powi(12)))
                    + v(0., 0., k * 0.012)
            });
            trim.patch(32, 3, k > 0., BLACK, |u, t| {
                let x = (2. * u - 1.) * 0.91;
                end(k, x, 0.296 + 0.125 * t * (1. - x.powi(4))) + v(0., 0., k * 0.008)
            });
            // Rolled chrome lip sweeps normals from barrel to recessed bore.
            let ring = |u: f32, r: f32, z: f32| {
                let (sn, cs) = (TAU * u).sin_cos();
                v(k * 0.69 + r * cs, 0.281 + 0.80 * r * sn, z)
            };
            let chrome = 0xe4e7eb;
            exhaust.patch(48, 1, false, chrome, |u, t| {
                ring(u, 0.098, 2.11 + 0.136 * t)
            });
            exhaust.patch(48, 12, false, chrome, |u, t| {
                let (sn, cs) = (PI * t).sin_cos();
                ring(u, 0.088 + 0.010 * cs, 2.246 + 0.010 * sn)
            });
            bore.patch(48, 1, false, 0x242329, |u, t| {
                ring(u, 0.078, 2.246 - 0.052 * t)
            });
            bore.patch(48, 1, false, 0x030406, |u, t| {
                ring(u, 0.078 * (1. - t), 2.194)
            });
        }
        trim.patch(36, 6, true, BLACK, |u, t| {
            let x = (2. * u - 1.) * 0.935;
            deck(x, 2.09 + 0.11 * t) + v(0., 0.006 + 0.031 * t, 0.04 * t)
        });
        if !distant {
            for i in -3..=3 {
                trim.oval(
                    v(i as f32 * 0.145, 0.205, 2.159),
                    v(0.009, 0.074, 0.078),
                    0x242933,
                );
            }
        }
        // Wrap sponsor panels around bumper and lower doors.
        // Sponsor atlas has DrawnUI above ADD3D. Keep both in one draw.
        let mut logos = Surface {
            panel: 1,
            ..Default::default()
        };
        const REAR_SCALE: f32 = 0.83;
        logos.patch(16, 4, true, WHITE, |u, t| {
            end(
                1.,
                (u - 0.5) * 0.76 * REAR_SCALE,
                0.569 + (t - 0.5) * 0.2272 * REAR_SCALE,
            ) + v(0., 0., 0.009)
        });
        logos.panel = 0;
        for k in [-1., 1.] {
            logos.patch(16, 4, true, WHITE, |u, t| {
                side(k, 0.04 - k * (u - 0.5) * 0.81, 0.665 + t * 0.31) + v(k * 0.01, 0., 0.)
            });
        }
        for uv in &mut logos.uv {
            // Surface::patch assumes four panels. This atlas has two.
            uv[1] *= 2.;
        }
        trim.oval(v(0., 0.688, 2.238), v(0.055, 0.034, 0.015), SILVER);
        trim.patch(1, 1, true, BLACK, |u, t| {
            v(1.74 * u - 0.87, 0.156, 4.1 * t - 2.05)
        });
        let mut blade = Surface {
            distant,
            ..Default::default()
        };
        let mut plates = Surface {
            distant,
            ..Default::default()
        };
        // Cambered wing with two uprights and contrasting end plates.
        for k in [-1., 1.] {
            trim.oval(v(k * 0.61, 1.012, 1.91), v(0.032, 0.16, 0.083), BLACK);
            plates.oval(v(k * 1.02, 1.125, 1.907), v(0.016, 0.069, 0.17), BLACK);
        }
        blade.panel = 3;
        blade.patch(32, 12, false, WHITE, |u, t| {
            let x = 2. * u - 1.;
            let a = TAU * t;
            v(
                1.024 * x,
                1.112 + 0.034 * x * x + 0.034 * a.sin() + 0.025 * a.cos(),
                1.91 + 0.145 * a.cos(),
            )
        });
        Self {
            wing: [blade.upload(w), plates.upload(w)],
            roof: (roof.upload(w), paint),
            rear: (rear.upload(w), lamp),
            exhaust: (exhaust.upload(w), mirror),
            bore: (bore.upload(w), mat),
            front_right: front_right.map(|wheel| wheel.upload(w)),
            axles: axles.map(|wheel| wheel.upload(w)),
            tire: w.material(Material3D {
                fragment: Some(coast_stage!("wheel.frag", "wheel")),
                ..Default::default()
            }),
            parts: vec![
                (shell.upload(w), paint, true),
                (logos.upload(w), sponsor, false),
                (windows.upload(w), glass, false),
                (lenses.upload(w), mirror, false),
                (trim.upload(w), mat, false),
                (lights.upload(w), lamp, false),
            ],
        }
    }
    pub(super) fn spawn(
        &self,
        w: &mut World3D,
        color: u32,
        variant: usize,
        wing_materials: [MaterialId; 2],
    ) -> Car {
        let id = w.group(None, Mat4::IDENTITY);
        for &(mesh, m, paint) in &self.parts {
            let part = colored(
                w,
                Some(id),
                mesh,
                m,
                Mat4::IDENTITY,
                if paint { color } else { WHITE },
            );
            if paint {
                w.node(part).data = Vec4::new(
                    (variant % 2) as f32 * 0.5,
                    (variant / 2) as f32 * 0.5,
                    0.5,
                    0.5,
                );
            }
        }
        let roof = colored(w, Some(id), self.roof.0, self.roof.1, Mat4::IDENTITY, color);
        w.node(roof).data = Vec4::new(
            (variant % 2) as f32 * 0.5,
            (variant / 2) as f32 * 0.5,
            0.5,
            0.5,
        );
        let blade = colored(
            w,
            Some(id),
            self.wing[0],
            wing_materials[0],
            Mat4::IDENTITY,
            color,
        );
        let plates = colored(
            w,
            Some(id),
            self.wing[1],
            wing_materials[1],
            Mat4::IDENTITY,
            WHITE,
        );
        w.node(blade).data = Vec4::new(
            (variant % 2) as f32 * 0.5,
            (variant / 2) as f32 * 0.5,
            0.,
            0.,
        );
        let exhaust = w.add(Some(id), self.exhaust.0, self.exhaust.1, Mat4::IDENTITY);
        w.add(Some(exhaust), self.bore.0, self.bore.1, Mat4::IDENTITY);
        Car {
            id,
            roof,
            rear: w.add(Some(id), self.rear.0, self.rear.1, Mat4::IDENTITY),
            wing: [blade, plates],
            front_right: self.front_right.map(|mesh| w.add(Some(id), mesh, self.tire, Mat4::IDENTITY)),
            axles: self
                .axles
                .map(|mesh| w.add(Some(id), mesh, self.tire, Mat4::IDENTITY)),
            exhaust,
        }
    }
}

pub(super) struct Car {
    pub id: NodeId,
    pub axles: [NodeId; 2],
    pub front_right: Option<NodeId>,
    pub wing: [NodeId; 2],
    pub roof: NodeId,
    pub rear: NodeId,
    pub exhaust: NodeId,
}
