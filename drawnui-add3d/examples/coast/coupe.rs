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
    // Shared rings keep the tire, bead and rim watertight. Each profile
    // point is (axial position, radius, normal angle from outward axle).
    fn wheel(&mut self, center: Vec3, side: f32, segments: u32, distant: bool) {
        let mut profile: Vec<(f32, f32, f32)> = vec![
            (-0.15, 0.01, 180.), (-0.15, 0.317, 180.),
            (-0.133, 0.352, 132.), (-0.093, 0.367, 90.),
        ];
        let steps = if distant { 3 } else { 7 };
        for j in 0..=steps {
            let a = 90. * (1. - j as f32 / steps as f32);
            let (sn, cs) = a.to_radians().sin_cos();
            profile.push((0.086 + 0.048 * cs, 0.319 + 0.048 * sn, a));
        }
        profile.extend([
            (0.134, 0.294, -3.), (0.131, 0.275, -10.),
            (0.135, 0.272, 55.), (0.138, 0.266, 0.),
            (0.135, 0.258, -32.), (0.128, 0.251, -22.),
            (0.134, 0.167, 10.), (0.125, 0.057, -10.), (0.122, 0.01, 0.),
        ]);
        let base = self.points.len() as u32;
        for (row, &(x, r, angle)) in profile.iter().enumerate() {
            let (radial, axial) = angle.to_radians().sin_cos();
            for i in 0..segments {
                let (sn, cs) = (TAU * i as f32 / segments as f32).sin_cos();
                self.points.push((center + v(side * x, r * cs, r * sn)).to_array());
                self.normals.push([side * axial, radial * cs, radial * sn]);
                // Interpolate true radial distance, independent of polygon chord.
                self.uv.push([r, 0.]);
                self.colors.push(tint(if !cfg!(feature = "coast-sksl") && r < 0.275 {
                    SILVER
                } else { BLACK }).to_array());
                if row == 0 { continue; }
                let start = base + (row as u32 - 1) * segments;
                let a = start + i;
                let b = start + (i + 1) % segments;
                let (c, d) = (a + segments, b + segments);
                if side < 0. {
                    self.indices.extend([a, c, b, b, c, d]);
                } else {
                    self.indices.extend([a, b, c, b, d, c]);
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
#[path = "badge.rs"]
mod badge;

// Press the symbol into a domed steel oval. The polished raised face and
// rounded surround share the mirror batch, with no texture or extra draw.
fn rear_badge(trim: &mut Surface, metal: &mut Surface) {
    use badge::{ENDS, FACE, POINTS};
    let center = v(0., 0.688, 2.245);
    let (rx, ry, depth) = (0.065, 0.048, 0.016);
    // Keep the small backing round even on traffic meshes.
    let lod = trim.distant;
    trim.distant = false;
    trim.oval(center, v(rx, ry, depth), 0x494949);
    trim.distant = lod;
    metal.patch(32, 5, false, 0xcdcdcd, |u, t| {
        let (sn, cs) = (TAU * u).sin_cos();
        let (h, r) = (PI * t).sin_cos();
        center
            + v(
                (rx - 0.003 + 0.003 * r) * cs,
                (ry - 0.003 + 0.003 * r) * sn,
                0.006 + h * 0.003,
            )
    });

    let xy = |i: usize| v(POINTS[i][0] as f32, POINTS[i][1] as f32, 0.) * 0.00019;
    let base = metal.points.len() as u32;
    let mut start = 0;
    for &end in ENDS {
        for i in start..end {
            let p = xy(i);
            let prev = xy(if i == start { end - 1 } else { i - 1 });
            let next = xy(if i + 1 == end { start } else { i + 1 });
            let tangent = (p - prev).normalize() + (next - p).normalize();
            let out = tangent.cross(Vec3::Z).normalize_or_zero();
            let z = (1. - (p.x / rx).powi(2) - (p.y / ry).powi(2)).sqrt();
            let top = center + p + Vec3::Z * (depth * z + 0.0024);
            let n = v(depth * p.x / (rx * rx), depth * p.y / (ry * ry), z).normalize();
            // Duplicate face edge to preserve a crisp crease at bevel.
            for (pos, normal) in [
                (top, n),
                (top, out + n * 0.45),
                (top + out * 0.00048 - Vec3::Z * 0.0032, out),
            ] {
                metal.points.push(pos.to_array());
                metal.normals.push(normal.normalize_or_zero().to_array());
                metal.colors.push(tint(0xededed).to_array());
                metal.uv.push([0., 0.]);
            }
            let a = base + 3 * i as u32 + 1;
            let b = base + 3 * (if i + 1 == end { start } else { i + 1 }) as u32 + 1;
            metal.indices.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
        start = end;
    }
    metal
        .indices
        .extend(FACE.iter().map(|&i| base + 3 * u32::from(i)));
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
        let (mut shell, mut windows, mut trim, mut lights) = (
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
        // Wheel silhouettes stay visible on nearby traffic. Don't apply the
        // body LOD divisor to these segment counts a second time.
        let segments = if distant { 40 } else { 96 };
        let mut axles = [Surface::default(), Surface::default()];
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
                let center = if split {
                    Vec3::ZERO
                } else {
                    v(k * (width(z) - 0.132), 0., 0.)
                };
                wheels.wheel(center, k, segments, distant);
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
        rear_badge(&mut trim, &mut lenses);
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
            front_right: self
                .front_right
                .map(|mesh| w.add(Some(id), mesh, self.tire, Mat4::IDENTITY)),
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
