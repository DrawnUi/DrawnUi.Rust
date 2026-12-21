//! Procedural fastback. Shared curved surfaces, indexed once per material.
use super::*;
use std::f32::consts::{PI, TAU};

#[derive(Default)]
struct Surface {
    compact: bool,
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
            if self.compact {
                match n {
                    1..=3 => 1,
                    4..=10 => 2,
                    112 => 16, // sill, arch, floor and deck share these samples
                    _ => (n / 6).clamp(4, 8),
                }
            } else if self.distant {
                match n {
                    1..=3 => 1,
                    4..=10 => 3,
                    _ => (n / 4).max(6),
                }
            } else {
                n
            }
        };
        if nx == 112 || ny == 112 {
            let stations = arch_stations(reduce(112));
            self.sample_grid(reduce(nx), reduce(ny), flip, c, f, &stations, nx == 112);
        } else {
            self.grid(reduce(nx), reduce(ny), flip, c, f);
        }
    }

    // Reduced traffic can fill chase camera. Share deck edge samples with
    // fascias and side panels, including 28 longitudinal steps on traffic.
    fn hull(&mut self, rows: u32, traffic_rows: u32, flip: bool, c: u32, f: impl Fn(f32, f32) -> Vec3) {
        let (nx, ny) = if self.compact {
            (14, if rows == 48 { 16 } else { (traffic_rows / 2).max(1) })
        } else if self.distant { (24, traffic_rows) } else { (36, rows) };
        self.grid(nx, ny, flip, c, f);
    }

    fn grid(&mut self, nx: u32, ny: u32, flip: bool, c: u32, f: impl Fn(f32, f32) -> Vec3) {
        self.sample_grid(nx, ny, flip, c, f, &[], false);
    }

    fn sample_grid(&mut self, mut nx: u32, mut ny: u32, flip: bool, c: u32,
                   f: impl Fn(f32, f32) -> Vec3, stations: &[f32], along_u: bool) {
        if !stations.is_empty() {
            let count = stations.len() as u32 - 1;
            if along_u { nx = count; } else { ny = count; }
        }
        let start = self.points.len() as u32;
        let color = tint(c).to_array();
        for j in 0..=ny {
            for i in 0..=nx {
                let mut u = i as f32 / nx as f32;
                let mut t = j as f32 / ny as f32;
                if !stations.is_empty() {
                    if along_u { u = stations[i as usize]; } else { t = stations[j as usize]; }
                }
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
        // Wheel shader retains spoke detail on distant wheels.
        if self.compact {
            profile = [0,1,3,4,7,10,16].map(|i| profile[i]).to_vec();
        }
        let base = self.points.len() as u32;
        for (row, &(x, r, angle)) in profile.iter().enumerate() {
            let (radial, axial) = angle.to_radians().sin_cos();
            for i in 0..segments {
                let (sn, cs) = (TAU * i as f32 / segments as f32).sin_cos();
                self.points.push((center + v(side * x, r * cs, r * sn)).to_array());
                self.normals.push([side * axial, radial * cs, radial * sn]);
                // Inboard face stays dark. Only outboard face carries spokes.
                self.uv.push([if row == 0 { 0.317 } else { r }, 0.]);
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
    if trim.compact {
        trim.oval(center, v(rx, ry, depth), 0x727478);
        return;
    }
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
        // Clear front tire at shoulder even where hood falls toward bumper.
        + 0.127 * bell((z + 1.36) / 0.52) * a.powi(5)
        - 0.115 * a.powi(16);
    v(
        x * width(z),
        y,
        z - z.signum() * (z / 2.2).powi(5).abs() * (0.095 * x * x + 0.235 * x.powi(8)),
    )
}
// Sample by wheel angle through each cutout. Invert deck taper so skirt,
// lining and tray meet exactly while decals retain longitudinal UVs.
fn arch_stations(steps: u32) -> Vec<f32> {
    let arc = match steps { 112 => 48, 28 => 12, _ => 6 };
    let mut samples: Vec<_> = (0..=steps)
        .map(|i| i as f32 / steps as f32)
        .filter(|&u| (deck(1., 4.4 * u - 2.2).z.abs() - 1.32).abs() > 0.415)
        .collect();
    for i in 0..=arc + 2 {
        let x = if i == 0 {
            -0.412
        } else if i == arc + 2 {
            0.412
        } else {
            -0.405999 * (PI * (i - 1) as f32 / arc as f32).cos()
        };
        let (mut lo, mut hi) = (0., 2.2);
        for _ in 0..24 {
            let mid = (lo + hi) * 0.5;
            if deck(1., mid).z < 1.32 + x { lo = mid; } else { hi = mid; }
        }
        samples.extend([0.5 - lo / 4.4, 0.5 + lo / 4.4]);
    }
    samples.sort_unstable_by(f32::total_cmp);
    samples
}

#[test]
fn arch_lips_are_round_and_join_both_sills() {
    for steps in [112, 28, 16] {
        let samples = arch_stations(steps);
        assert!(samples.windows(2).all(|w| w[0] < w[1]));
        for hub in [-1.32, 1.32] {
            let rim: Vec<_> = samples.iter().map(|u| side(1., 4.4 * u - 2.2, 1.))
                .filter(|p| (p.z - hub).abs() < 0.407 && p.y > 0.35).collect();
            assert_eq!(rim.len(), match steps { 112 => 49, 28 => 13, _ => 7 });
            assert!(rim.first().unwrap().y < 0.356 && rim.last().unwrap().y < 0.356);
            if steps == 112 {
                assert!(rim.windows(2).all(|p| p[0].distance(p[1]) < 0.029));
            }
        }
    }
}

fn side(k: f32, z: f32, t: f32) -> Vec3 {
    let p = deck(k, z);
    let d = (p.z.abs() - 1.32).abs();
    let bottom = if d < 0.406 {
        0.354 + (0.406f32.powi(2) - d * d).sqrt()
    } else {
        0.149
    };
    let crease = 0.016 * bell((t-0.16)/0.105) - 0.018 * bell((t-0.51)/0.25);
    let door = (1.-(z/0.96).powi(6)).max(0.);
    v(
        p.x - k * (0.052 * t * t + (0.031 * bell(z / 0.9) - crease*door) * (PI*t).sin()),
        p.y + (bottom - p.y) * t,
        p.z,
    )
}
fn end(k: f32, x: f32, t: f32) -> Vec3 {
    let p = deck(x, 2.2 * k);
    if k < 0. {
        // Round leading edge into bumper, tuck lower valance behind lip.
        let shoulder = 1. - x.powi(8);
        let roll = 1. - (-14. * t).exp();
        return v(p.x - 0.052*x*t*t,
            p.y + (0.149-p.y) * (t - 0.043 * shoulder * roll * (1.-t)),
            p.z - shoulder * (0.073*roll - 0.068*t*t + 0.017*(PI*t*2.).sin()));
    }
    v(
        p.x - 0.052 * x * t * t,
        p.y * (1. - t) + 0.149 * t,
        p.z + k * (1. - x.powi(8)) * (0.032 * (PI * t).sin() - 0.099 * t.powi(5)),
    )
}
// Fascia coordinates run from hood edge to splitter. Keep all trim on
// same curved surface as bumper, including lower-detail traffic meshes.
fn nose(x: f32, t: f32, depth: f32) -> Vec3 {
    let p = end(-1., x, t);
    let tangent = end(-1., x + 0.001, t) - end(-1., x - 0.001, t);
    p + v(tangent.z, 0., -tangent.x).normalize() * depth
}

// Lamp coordinates run outboard from grille and down from brow.
fn lamp_span(u: f32) -> f32 {
    1. - 0.67 * u.powi(5) - 0.36 * (1. - u).powi(7)
}

fn lamp_face(k: f32, u: f32, t: f32, depth: f32) -> Vec3 {
    nose(k * (0.528 + 0.427*u + 0.021*t*(1.-u)),
         0.198 - 0.086*u + (t-0.5)*0.264*lamp_span(u), depth)
}

// Press painted panel behind reflector bowls. Keep original seams at hood and sides.
fn recessed_front(x: f32, t: f32) -> Vec3 {
    let mut u = (x.abs() - 0.538) / 0.417;
    if !(-0.04..1.04).contains(&u) { return end(-1., x, t); }
    // Invert swept fascia coordinates before rounding recess at both tips.
    let mut y = 0.5;
    for _ in 0..3 {
        y = 0.5 + (t - 0.198 + 0.086*u) / (0.264 * lamp_span(u.clamp(0.,1.)));
        u = (x.abs() - 0.528 - 0.021*y.clamp(0.,1.)) / (0.427 - 0.021*y.clamp(0.,1.));
    }
    let r = ((u - 0.455) / 0.486).powi(2) + ((y - 0.49) / 0.491).powi(2);
    let inset = ((0.96 - r) * 2.6).clamp(0., 1.);
    nose(x, t, -0.049 * inset)
}

// Blender master and exporter live beside mesh. Each material section has
// batch + RGB, two u16 counts, packed positions/normals and triangle indices.
// Mirror right-hand assembly here so both lamps share one authored asset.
fn projector_lamps(k: f32, trim: &mut Surface, metal: &mut Surface,
                   emit: &mut Surface, cover: &mut Surface) {
    imported_parts(include_bytes!("art/shaka/lamp.mesh"), v(k * 0.66, 0.53, -2.18),
        100000., k, &mut [trim, metal, emit, cover], |tag| {
            // Negative U distinguishes geometry from filtered traffic atlas.
            ((tag & 127) as usize, [-1., (tag >> 7) as f32])
        });
}

fn imported_parts(mut bytes: &[u8], origin: Vec3, scale: f32, k: f32,
                  batches: &mut [&mut Surface], section: impl Fn(u8) -> (usize, [f32; 2])) {
    let mirror = v(k, 1., 1.);
    while !bytes.is_empty() {
        let (batch, uv) = section(bytes[0]);
        let s = &mut batches[batch];
        let color = tint(u32::from_be_bytes([0, bytes[1], bytes[2], bytes[3]])).to_array();
        let vertices = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let indices = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let base = s.points.len() as u32;
        let (points, rest) = bytes[8..].split_at(vertices * 12);
        for p in points.chunks_exact(12) {
            let value = |i: usize| i16::from_le_bytes([p[i], p[i+1]]) as f32;
            let pos = v(value(0), value(2), value(4)) / scale;
            let normal = v(value(6), value(8), value(10)) / 32767.;
            s.points.push((origin + mirror * pos).to_array());
            s.normals.push((mirror * normal).to_array());
            s.uv.push(uv);
            s.colors.push(color);
        }
        let (triangles, tail) = rest.split_at(indices * 2);
        for tri in triangles.chunks_exact(6) {
            let id = |i: usize| base + u16::from_le_bytes([tri[i], tri[i+1]]) as u32;
            let (a,b,c) = (id(0),id(2),id(4));
            s.indices.extend(if k > 0. { [a,b,c] } else { [a,c,b] });
        }
        bytes = tail;
    }
}

fn wheel_parts() -> [Surface; 2] {
    let [mut rim, mut brake] = [Surface::default(), Surface::default()];
    imported_parts(include_bytes!("art/shaka/wheel.mesh"), Vec3::ZERO, 50000., 1.,
        &mut [&mut rim, &mut brake], |tag| {
            ((tag >> 7) as usize, [((tag & 127) as f32 + 0.5) * 0.25, 0.5])
        });
    [rim, brake]
}

pub(super) fn fit_wheels(w: &mut World3D, car: &mut Car, mirror: MaterialId) -> [(NodeId, Mat4); 4] {
    let [wheel, brake] = wheel_parts().map(|part| part.upload(w));
    // Share tunnel lighting. Constant UV per section selects roughness and
    // metallic channels for rubber, alloy, steel and caliper enamel.
    let mut m = w.material_mut(mirror).clone();
    m.metallic = 1.;
    m.roughness = 1.;
    m.reflectivity = 0.8;
    m.exposure = 0.95;
    // Suppress painted sky/grass bounce on rubber while preserving PBR
    // highlights and reflected tunnel strips on exposed metal.
    m.uniforms.insert("paintDark".into(), Uniform::Float(1.));
    let finishes = Texture::rgba(4, 1, vec![
        0,199,0,255, 0,59,224,255, 0,110,173,255, 0,82,46,255,
    ], false);
    m.textures.insert("metalRoughMap".into(), w.texture(finishes));
    let mat = w.material(m);
    let [left, rear] = car.axles;
    let offset = width(1.32) - 0.132;
    [(left, true, 0.), (car.front_right.unwrap(), false, 0.),
     (rear, true, -offset), (rear, false, offset)].map(|(hub, left, x)| {
        let mount = Mat4::from_translation(Vec3::X * x);
        let angle = if left { PI } else { 0. };
        let rim = w.add(Some(hub), wheel, mat, mount * Mat4::from_rotation_y(angle));
        car.secondary_casters.push(rim);
        // Keep calipers on trailing side of both wheels.
        let fixed = mount * Mat4::from_rotation_z(angle);
        let id = w.add(Some(hub), brake, mat, fixed);
        w.node(id).casts_shadow = false;
        (id, fixed)
    })
}

#[test]
fn shaka_wheel_fits_hub() {
    for part in wheel_parts() {
        assert!(!part.indices.is_empty());
        assert!(part.indices.iter().all(|&i| (i as usize) < part.points.len()));
        assert!(part.points.iter().all(|&[x,y,z]| x.abs() < 0.16 && y.hypot(z) < 0.369));
        assert!(part.uv.iter().all(|&[u,_]| (0.0..1.0).contains(&u)));
        assert!(part.normals.iter().all(|&n| (Vec3::from(n).length() - 1.).abs() < 0.001));
    }
}

#[test]
fn shaka_optics_are_mirrored_and_indexed() {
    let [mut trim, mut metal, mut light, mut glass] = std::array::from_fn(|_| Surface::default());
    for k in [1., -1.] {
        projector_lamps(k, &mut trim, &mut metal, &mut light, &mut glass);
    }
    assert!(light.uv.contains(&[-1., 0.]) && light.uv.contains(&[-1., 1.]));
    for part in [trim, metal, light, glass] {
        let count = part.points.len() / 2;
        assert!(count > 0);
        assert!(part.indices.iter().all(|&i| (i as usize) < count * 2));
        for i in 0..count {
            let [x,y,z] = part.points[i];
            assert_eq!(part.points[i+count], [-x,y,z]);
            assert!((0.4..0.94).contains(&x) && (0.35..0.7).contains(&y) && (-2.4..-1.82).contains(&z));
            assert!((Vec3::from(part.normals[i]).length() - 1.).abs() < 0.001);
        }
    }
}

fn fascia(trim: &mut Surface, lights: &mut Surface, metal: &mut Surface, cover: &mut Surface) {
    let (n, rows) = if trim.compact { (10, 2) } else if trim.distant { (16, 4) } else { (36, 8) };
    // Radiator throat, rolled surround and horizontal vanes.
    let mouth = |u: f32, t: f32, depth| {
        let x = 2. * u - 1.;
        nose(x * (0.56 - 0.07 * t), 0.39 + 0.045 * x * x + t * (0.47 - 0.08 * x.powi(6)), depth)
    };
    trim.grid(n, rows, false, 0x0a0e14, |u,t| mouth(u,t,0.014));
    for edge in [0., 1.] {
        trim.grid(n, 2, false, 0x353d44, |u,t| mouth(u,edge+0.075*(t-0.5),0.017+0.009*(PI*t).sin()));
    }
    if !trim.compact {
        for row in 1..=5 {
            trim.grid(n, 1, false, 0x37414a, |u,t| mouth(u,(row as f32 + 0.2*t)/6.2,0.023-0.004*t));
        }
    }
    // Low carbon splitter with exposed upper return.
    trim.grid(n, 2, false, 0x171a21, |u,t| nose(1.94*u-0.97,0.91+t*0.11,0.068));
    trim.grid(n, 1, false, 0x343b40, |u,t| nose(1.94*u-0.97,0.91,0.068*t));
    for k in [-1., 1.] {
        let duct = |u: f32, t: f32, depth| {
            let x = 0.61 + 0.297 * u - 0.055 * t * (1.-u);
            nose(k*x, 0.42 + 0.065*u + (0.42-0.1*u)*t, depth)
        };
        trim.grid(n/2,rows,k<0.,0x0b1016,|u,t| duct(u,t,0.019));
        if !trim.compact {
            for j in 0..3 {
                trim.grid(n/2,1,k<0.,0x424b52,|u,t| duct(u,0.17+j as f32*0.26+0.062*t,0.027-0.005*t));
            }
        }
        if trim.distant {
            // Retain filtered optics for traffic, including far mesh swaps.
            let start = lights.uv.len();
            lights.grid(n, rows, k<0., WHITE, |u,t| lamp_face(k,1.06*u-0.03,1.24*t-0.12,0.017));
            for uv in &mut lights.uv[start..] {
                *uv = [1.06*(uv[0]-0.003)/0.994-0.03, 1.24*(4.*uv[1]-0.012)/0.976-0.12];
            }
        } else {
            projector_lamps(k, trim, metal, lights, cover);
        }
        if !trim.compact {
            // Hood shut line follows raised fender.
            trim.grid(n,1,k>0.,0x221f23,|u,t| {
                deck(k*(0.495+0.094*u+0.008*t), -2.2+1.13*u) + Vec3::Y*0.004
            });
        }
    }
}

// Match emitter to curved LED core, including its setback at outer edges.
fn led(side: f32, u: f32, height: f32) -> Vec3 {
    end(1., side * (0.042 + 0.932 * u), 0.276 - 0.081 * u * u + height)
}

pub(super) fn rear_emitter(side: f32) -> Vec3 {
    led(side, 0.625, 0.) + Vec3::Z * 0.027
}

// Join existing 29 cm sill returns and both curved bumper lips. X cross Z
// points down: keep lower faces visible from below with back-face culling.
fn underbody(trim: &mut Surface) {
    const PAN: u32 = 0x252932;
    const EDGE: u32 = 0x363d46;
    let inner = |u: f32| side(1., 4.4 * u - 2.2, 1.) - Vec3::X * 0.29;
    // Use same longitudinal tessellation as side skirts, including traffic LOD.
    trim.patch(2, 112, false, PAN, |u, t| {
        let rim = inner(t);
        v((2. * u - 1.) * rim.x, 0.149, rim.z)
    });
    for k in [-1., 1.] {
        // Inner wheel wells close arch cutouts without spanning tire contact patches.
        trim.patch(112, 1, k > 0., BLACK, |u, t| {
            let rim = inner(u);
            v(k * rim.x, 0.149 + t * (rim.y - 0.149), rim.z)
        });
        trim.hull(1, 1, k < 0., PAN, |u, t| {
            let lip = end(k, 2. * u - 1., 1.) + Vec3::Z * (k * 0.012);
            v(lip.x, lip.y, k * inner(1.).z * (1. - t) + lip.z * t)
        });
    }
    // Axle housings end inside tire backs. Keep lower arc below tray.
    for z in [-1.32, 1.32] {
        trim.patch(2, 12, true, EDGE, |u, t| {
            let (sn, cs) = (t * TAU).sin_cos();
            v((2. * u - 1.) * 0.82, 0.213 + 0.088 * cs, z + 0.088 * sn)
        });
    }
    // Raised centre of diffuser ramp meets rear valance. Tapered vanes
    // continue existing black fins underneath without reaching road.
    trim.patch(8, 5, false, BLACK, |u, t| {
        v(
            (u - 0.5) * (0.87 + 0.18 * t),
            0.112 + 0.036 * t * t,
            1.41 + 0.69 * t,
        )
    });
    for i in -3..=3 {
        // Three faces across each channel, open side embedded in tray.
        trim.patch(3, 2, false, EDGE, |u, t| {
            let x = i as f32 * (0.121 + t * 0.024);
            v(
                x + (u - 0.5) * 0.022,
                0.152 - (0.06 - t * t * 0.019) * (3. * u.min(1. - u)).min(1.),
                1.41 + t * 0.73,
            )
        });
    }
    if trim.distant {
        return;
    }
    // Pressed channels along both sides of a recessed heat shield.
    for k in [-1., 1.] {
        for x in [0.24, 0.49] {
            trim.patch(3, 3, false, EDGE, |u, t| {
                let depth = 0.032 * (3. * u.min(1. - u)).min(1.) * (3. * t.min(1. - t)).min(1.);
                v(k * x + (u - 0.5) * 0.072, 0.151 - depth, 3.3 * t - 1.85)
            });
        }
        // Exhaust feeds curve outwards to back boxes. Top of each pipe
        // disappears into floor so no open tube ends show through reflection.
        trim.patch(10, 12, false, 0x635d56, |u, t| {
            let (sn, cs) = (u * TAU).sin_cos();
            let flare = ((t - 0.64) / 0.36).clamp(0., 1.);
            v(
                k * (0.096 + 0.48 * flare * flare) + 0.035 * cs,
                0.145 + 0.035 * sn + 0.065 * (2. * t - 1.).powi(8),
                3.46 * t - 1.62,
            )
        });
    }
}
#[test]
fn tray_faces_road_and_clears_asphalt() {
    for distant in [false, true] {
        let mut tray = Surface {
            distant,
            ..Default::default()
        };
        underbody(&mut tray);
        assert!(tray.points.iter().all(|p| p[1] - RIDE_DROP > 0.075));
        // Probe downward-facing triangles at several points on centreline.
        for z in [-2.02, -1.32, 0., 1.32, 2.02] {
            assert!(tray.indices.chunks_exact(3).any(|tri| {
                let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(tray.points[tri[i] as usize]));
                let n = (b - a).cross(c - a);
                let p = v(0., 0., z);
                n.y < -1e-7
                    && [(a, b), (b, c), (c, a)]
                        .iter()
                        .all(|&(l, r)| (r - l).cross(p - l).y <= 1e-6)
            }));
        }
    }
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
    glass: MaterialId,
    headlamp: MaterialId,
    parts: Vec<(MeshId, MaterialId, bool)>,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Detail { Player, Traffic, Far }

impl Coupe {
    pub(super) fn new(
        w: &mut World3D,
        paint: MaterialId,
        glass: MaterialId,
        mat: MaterialId,
        lamp: MaterialId,
        sponsor: MaterialId,
        mirror: MaterialId,
        detail: Detail,
    ) -> Self {
        let distant = detail != Detail::Player;
        let compact = detail == Detail::Far;
        let headlamp = w.material(Material3D {
            blend: Blend::Alpha,
            depth_write: false,
            fragment: Some(concat!(
                "#version 330 core\n",
                include_str!("shared/types.glsl"),
                include_str!("shared/headlamp.sksl"),
                include_str!("headlamp.frag")
            )),
            ..Default::default()
        });
        let mut rear = Surface {
            distant,
            compact,
            ..Default::default()
        };
        let mut lenses = Surface { compact, ..Default::default() };
        let (mut shell, mut windows, mut trim, mut lights) = (
            Surface {
                distant,
                compact,
                ..Default::default()
            },
            Surface {
                distant,
                compact,
                ..Default::default()
            },
            Surface {
                distant,
                compact,
                ..Default::default()
            },
            Surface {
                distant,
                compact,
                ..Default::default()
            },
        );
        let mut front_right = (!distant).then(Surface::default);
        // Wheel silhouettes stay visible on nearby traffic. Don't apply the
        // body LOD divisor to these segment counts a second time.
        let segments = if compact { 16 } else if distant { 40 } else { 96 };
        let mut axles = std::array::from_fn(|_| Surface { compact, ..Default::default() });
        shell.hull(48, 28, true, WHITE, |u, t| deck(2. * u - 1., 4.4 * t - 2.2));
        let mut roof = Surface {
            distant,
            compact,
            ..Default::default()
        };
        roof.patch(32, 42, true, WHITE, |u, t| {
            canopy(2. * u - 1., 2.94 * t - 1.35)
        });
        let mut cover = Surface::default();
        fascia(&mut trim, &mut lights, &mut lenses, &mut cover);
        for k in [-1., 1.] {
            shell.panel = 1;
            if k < 0. {
                let start = shell.uv.len();
                let (nx,ny) = if compact { (14,5) } else if distant { (24,9) } else { (36,18) };
                if distant {
                    shell.grid(nx,ny,false,WHITE,|u,t| end(-1.,2.*u-1.,t));
                } else {
                    // The stamped return lies inside black seal. Keep continuous
                    // panel normals right up to it, even on triangles straddling lip.
                    shell.grid(72,32,false,WHITE,|u,t| end(-1.,2.*u-1.,t));
                    for (i, p) in shell.points[start..].iter_mut().enumerate() {
                        let x = (i % 73) as f32 / 36. - 1.;
                        *p = recessed_front(x, (i / 73) as f32 / 32.).to_array();
                    }
                }
                // Continue hood stripes to grille without duplicating rear livery.
                for uv in &mut shell.uv[start..] {
                    let t = (uv[1]*4.-1.).max(0.);
                    uv[0] = 0.5 + (uv[0]-0.5)*0.941;
                    uv[1] = (1.012+0.43*t)*0.25;
                }
            } else {
                shell.hull(10,6,true,WHITE,|u,t| end(k,2.*u-1.,t));
            }
            shell.flip_uv = k > 0.;
            shell.panel = 2;
            shell.patch(112, 7, k < 0., WHITE, |u, t| side(k, 4.4 * u - 2.2, t));
            shell.flip_uv = false;
            trim.patch(112, 2, k < 0., BLACK, |u, t| {
                side(k, 4.4 * u - 2.2, 1.) - v(k * 0.29 * t, 0., 0.)
            });
            if !compact {
                // Fine door shut lines, kept clear of wheel openings and branding.
                for sign in [-1., 1.] {
                    trim.grid(1, 12, k < 0., 0x281e22, |u,t| {
                        let z = sign * (0.797 - 0.086*t - 0.076*t.powi(9)) + 0.007*u;
                        side(k, z, t) + Vec3::X * k * 0.005
                    });
                }
            }
            // Reserve first atlas row for rear heater and ceramic perimeter.
            windows.panel = if k > 0. { 0 } else { 1 };
            windows.patch(32, 20, k > 0., 0x0c1418, |u, t| {
                let x = 2. * u - 1.;
                let z = 0.12
                    + k * (0.367 + 0.86 * t - 0.085 * x * x + 0.034 * x.powi(8) * (1. - 2. * t));
                canopy(x * (0.632 + 0.125 * t), z) + v(0., 0.009, 0.)
            });
            windows.panel = 2;
            windows.patch(24, 8, k < 0., 0x0c1418, |u, t| {
                let z = 0.11 + (2. * u - 1.) * (0.48 + 0.454 * t);
                canopy(k * (0.697 + 0.225 * t + 0.046 * (2. * u - 1.).powi(4)), z)
                    + v(k * 0.009, 0.005, 0.)
            });
            trim.oval(v(k * 0.921, 0.952, -0.645), v(0.15, 0.029, 0.045), BLACK);
            shell.panel = 3;
            let mirror_start = shell.uv.len();
            shell.oval(v(k * 1.039, 0.995, -0.642), v(0.137, 0.072, 0.106), WHITE);
            shell.uv[mirror_start..].fill([0.02, 0.02]);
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
            // Curved smoked housing, narrow polished return and convex
            // light guide. Interpolate linear radiance across optical profile
            // instead of stacking flat red and white ribbons on paint.
            let steps = if compact { 10 } else if distant { 20 } else { 48 };
            trim.grid(steps, 2, k > 0., 0x13090e, |u, t| {
                led(k,u,0.143*(t-0.5)*(1.-0.83*u.powi(9)))+Vec3::Z*0.008
            });
            if !compact {
                for edge in [-1.,1.] {
                    lenses.grid(steps,2,k>0.,0x663638,|u,t| {
                        let h = (0.054*edge+0.009*(t-0.5))*(1.-0.83*u.powi(9));
                        led(k,u,h)+Vec3::Z*(0.012+0.003*(PI*t).sin())
                    });
                }
            }
            let start=rear.colors.len();
            let rows=if compact { 4 } else { 12 };
            rear.grid(steps,rows,k>0.,WHITE,|u,t| {
                let h=2.*t-1.;
                led(k,u,0.051*h*(1.-0.83*u.powi(9)))+Vec3::Z*(0.014+0.014*(1.-h*h))
            });
            for (j,row) in rear.colors[start..].chunks_mut(steps as usize+1).enumerate() {
                let h = (2.*j as f32/rows as f32-1.).abs();
                let guide = (-6.2*h*h).exp();
                let core = (-53.*h*h).exp();
                for (i, color) in row.iter_mut().enumerate() {
                    let u=i as f32/steps as f32;
                    let power=(0.86+0.14*(PI*u).sin())*(1.-0.65*u.powi(18));
                    *color = [0.036+power*(1.17*guide+0.38*core),
                        power*(0.016*guide+0.49*core),power*(0.007*guide+0.27*core),1.];
                }
            }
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
            compact,
            ..Default::default()
        };
        let mut exhaust = Surface {
            distant,
            compact,
            reflection_occlusion: 1.,
            ..Default::default()
        };
        // Full-width diffuser, raised deck lip and twin polished exhaust outlets.
        {
            let k = 1.;
            trim.hull(6, 3, k < 0., BLACK, |u, t| {
                let x = 2. * u - 1.;
                end(k, x, 1. - t * (0.286 + 0.198 * x * x) * (1. - x.powi(12)))
                    + v(0., 0., k * 0.012)
            });
            // Thin intake sits only 8 mm above paint. Coarse chords cut
            // through curved bumper and leave isolated flecks at corners.
            trim.grid(if compact { 16 } else { 32 }, if compact { 1 } else { 3 }, k > 0., BLACK, |u, t| {
                let x = (2. * u - 1.) * 0.91;
                end(k, x, 0.296 + 0.125 * t * (1. - x.powi(4))) + v(0., 0., k * 0.008)
            });
        }
        for k in [-1., 1.] {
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
            compact,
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
        underbody(&mut trim);
        let mut blade = Surface {
            distant,
            compact,
            ..Default::default()
        };
        let mut plates = Surface {
            distant,
            compact,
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
            glass,
            headlamp,
            parts: {
                let mut parts = vec![
                (shell.upload(w), paint, true),
                (logos.upload(w), sponsor, false),
                (windows.upload(w), glass, false),
                (lenses.upload(w), mirror, false),
                (trim.upload(w), mat, false),
                (lights.upload(w), headlamp, false),
                ];
                if !distant {
                    let crystal = w.material(Material3D {
                        shading: Shading::MetallicRoughness,
                        metallic: 0.78,
                        roughness: 0.09,
                        reflectivity: 1.,
                        color: Vec4::new(0.71, 0.85, 1., 0.19),
                        blend: Blend::Alpha,
                        depth_write: false,
                        ..Default::default()
                    });
                    parts.push((cover.upload(w), crystal, false));
                }
                parts
            },
        }
    }
    pub(super) fn spawn(
        &self,
        w: &mut World3D,
        color: u32,
        variant: usize,
        wing_materials: [MaterialId; 2],
        body: Option<MaterialId>,
        far: Option<&Coupe>,
    ) -> Car {
        let id = w.group(None, Mat4::IDENTITY);
        let mut panels = Vec::new();
        let mut headlights = None;
        // LOD hysteresis keeps the whole body stable around the switch.
        // Leave material, instance data and transforms unchanged in all passes.
        // Wheels and recessed trim mostly fall inside body shadow. Keep full
        // visible meshes and tire contact patches even with fewer casters.
        let mut secondary_casters = Vec::new();
        let mut levels = Vec::new();
        let mut lod = |node, mesh, material| levels.push((node,mesh,material));
        for (index, &(mesh, m, paint)) in self.parts.iter().enumerate() {
            // Clear cover is player-only. Near rivals retain solid projector
            // geometry and swap to filtered lamp material at distance.
            if far.is_some_and(|f| index >= f.parts.len()) { continue; }
            let part = colored(
                w,
                Some(id),
                mesh,
                if paint { body.unwrap_or(m) } else { m },
                Mat4::IDENTITY,
                if paint { color } else { WHITE },
            );
            if let Some(far) = far {
                lod(part, far.parts[index].0, far.parts[index].1);
            }
            if m == self.headlamp { headlights = Some(part); }
            if paint || m == self.glass {
                panels.push(part);
            } else {
                secondary_casters.push(part);
            }
            if paint {
                w.node(part).data = Vec4::new(
                    (variant % 2) as f32 * 0.5,
                    (variant / 2) as f32 * 0.5,
                    0.,
                    0.,
                );
            }
        }
        let roof = colored(w, Some(id), self.roof.0, body.unwrap_or(self.roof.1), Mat4::IDENTITY, color);
        w.node(roof).data = Vec4::new(
            (variant % 2) as f32 * 0.5,
            (variant / 2) as f32 * 0.5,
            0.,
            0.,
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
        let bore = w.add(Some(exhaust), self.bore.0, self.bore.1, Mat4::IDENTITY);
        let rear = w.add(Some(id), self.rear.0, self.rear.1, Mat4::IDENTITY);
        let mut axle = |mesh| if far.is_none() {
            w.group(Some(id), Mat4::IDENTITY)
        } else {
            w.add(Some(id), mesh, self.tire, Mat4::IDENTITY)
        };
        let axles = self.axles.map(&mut axle);
        if let Some(far) = far {
            lod(roof, far.roof.0, self.roof.1);
            lod(blade, far.wing[0], wing_materials[0]);
            lod(plates, far.wing[1], wing_materials[1]);
            lod(exhaust, far.exhaust.0, self.exhaust.1);
            lod(bore, far.bore.0, self.bore.1);
            lod(rear, far.rear.0, self.rear.1);
            // Split steering wheels cannot use a combined front axle mesh.
            for (node, mesh) in axles.into_iter().zip(far.axles).skip(usize::from(self.front_right.is_some())) {
                lod(node, mesh, self.tire);
            }
        }
        let front_right = self.front_right.map(axle);
        secondary_casters.extend([exhaust, bore, rear, plates]);
        secondary_casters.extend(axles);
        secondary_casters.extend(front_right);
        Car {
            secondary_casters,
            headlights: headlights.expect("headlamp assembly"),
            levels,
            id,
            roof,
            rear,
            wing: [blade, plates],
            exposed: [panels[0], panels[1], roof, blade],
            front_right,
            axles,
            exhaust,
        }
    }
}

impl Car {
    pub fn set_detail(&self, w: &mut World3D, graphics: Graphics, scale: f32) {
        for &id in &self.secondary_casters {
            w.node(id).casts_shadow = graphics != Graphics::Low;
        }
        for &(id,mesh,mat) in &self.levels {
            let node = w.node(id);
            if let Some((near,far)) = graphics.traffic() {
                node.set_distant_lod(near * scale, far * scale, mesh, mat);
            } else {
                node.clear_distant_lod();
            }
        }
    }
}

pub(super) struct Car {
    secondary_casters: Vec<NodeId>,
    levels: Vec<(NodeId, MeshId, MaterialId)>,
    pub id: NodeId,
    pub axles: [NodeId; 2],
    pub front_right: Option<NodeId>,
    pub wing: [NodeId; 2],
    pub roof: NodeId,
    pub exposed: [NodeId; 4],
    pub rear: NodeId,
    pub headlights: NodeId,
    pub exhaust: NodeId,
}
