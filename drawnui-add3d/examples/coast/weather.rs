use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Weather {
    #[default]
    Dry,
    Wet,
    Rain,
    Snow,
    Fog,
}

impl Weather {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Dry => Self::Wet,
            Self::Wet => Self::Rain,
            Self::Rain => Self::Snow,
            Self::Snow => Self::Fog,
            Self::Fog => Self::Dry,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Dry => "Dry",
            Self::Wet => "Wet",
            Self::Rain => "Rain",
            Self::Snow => "Snow",
            Self::Fog => "Fog",
        }
    }

    pub(super) fn storm(self) -> bool {
        matches!(self, Self::Rain | Self::Snow)
    }

    pub(super) fn overcast(self) -> bool {
        self.storm() || self == Self::Fog
    }

    pub(super) fn light(self, world: &mut World3D, air: u8, sky: [MaterialId; 2]) {
        self.lighting(world, air, sky, WeatherMix::new(self));
        circuit::environment(world, self, air);
    }

    pub(super) fn lighting(self, world: &mut World3D, air: u8, sky: [MaterialId; 2], mix: WeatherMix) {
        let cloud = mix.cloud();
        world.fog = None;
        morning::light(world, air);
        if air == 4 {
            // Low over sea on return leg, with cool sky fill on shaded panels.
            world.sun_direction = v(0.88, 0.118, 0.48).normalize();
            world.sun_color = v(1.64, 0.68, 0.31) * SUN_POWER;
            world.sky_light = v(0.34, 0.32, 0.48);
            world.ground_light = v(0.17, 0.10, 0.14);
        }
        if cloud > 0. {
            world.sun_color *= 1. - 0.85 * cloud + 0.09 * mix.weight(Self::Snow);
            world.sky_light = world.sky_light.lerp(v(0.57, 0.66, 0.78), 0.57 * cloud);
            world.ground_light = world.ground_light.lerp(v(0.13, 0.16, 0.21), 0.65 * cloud);
        }
        let night = air >= 5;
        if night {
            let level = if air == 6 { 0.38 } else { 1. };
            world.sun_direction = v(-0.32, 0.46, -0.81).normalize();
            world.sun_color = v(0.12, 0.17, 0.29) * level * (1. - 0.75 * cloud);
            world.sky_light = v(0.065, 0.105, 0.19) * level;
            world.ground_light = v(0.025, 0.035, 0.064) * level;
        }
        world.scene_uniforms.insert(
            "nightLevel".into(),
            Uniform::Float(if air == 6 {
                1.
            } else if night {
                0.68
            } else {
                0.
            }),
        );
        world.scene_uniforms.insert(
            "paintDark".into(),
            Uniform::Float(if night { 1. } else { 0. }),
        );
        for id in sky {
            let uniforms = &mut world.material_mut(id).uniforms;
            uniforms.insert(
                "warmSky".into(),
                Uniform::Float(if matches!(air, 1 | 2) { 1. } else { 0. }),
            );
            uniforms.insert("sunsetSky".into(), Uniform::Float(if air == 4 { 1. } else { 0. }));
            uniforms.insert("overcast".into(), Uniform::Float(cloud));
        }
    }

    pub(super) fn atmosphere(self, station: f32, shafts: bool, air: u8) -> Option<Atmosphere> {
        if air == 0 {
            return None;
        }
        let mut mist = morning::air(station, shafts && !self.overcast() && air < 5, air >= 3);
        if air == 4 {
            mist.density = 0.0022;
            mist.color = v(0.46, 0.21, 0.22);
            mist.sun_color = v(1.14, 0.43, 0.12);
            mist.sun_power = 9.;
        }
        if self.storm() {
            let snow = self == Self::Snow;
            mist.color = if snow {
                v(0.69, 0.77, 0.85)
            } else {
                v(0.29, 0.36, 0.46)
            };
            mist.density = if snow { 0.011 } else { 0.006 };
            mist.sun_color = Vec3::ZERO;
            mist.height_falloff = 0.004;
            mist.start = (mist.start - 19.).max(1.);
            if matches!(air, 1 | 2 | 4) {
                mist.color *= v(1.05, 0.77, 0.67);
                mist.sun_color = v(0.68, 0.26, 0.085);
            }
        }
        if air >= 5 {
            mist.color = v(0.028, 0.054, 0.12) * if air == 6 { 0.3 } else { 1. };
            mist.sun_color = v(0.045, 0.065, 0.115);
        }
        if self == Self::Fog {
            // Sea fog hugs pavement. Preserve camera-based tunnel fade and
            // move scattering start to just beyond exit when inside.
            mist.start = (mist.start - if air >= 3 { 20. } else { 5. }).max(4.);
            mist.density = 0.034;
            mist.height_falloff = 0.105;
            mist.sun_power = 4.;
            (mist.color, mist.sun_color) = match air {
                1 | 2 => (v(0.62, 0.54, 0.49), v(0.36, 0.19, 0.09)),
                4 => (v(0.48, 0.36, 0.36), v(0.38, 0.15, 0.06)),
                5 => (v(0.019, 0.034, 0.064), v(0.047, 0.065, 0.098)),
                6 => (v(0.008, 0.014, 0.027), v(0.015, 0.024, 0.046)),
                _ => (v(0.47, 0.54, 0.59), v(0.33, 0.30, 0.23)),
            };
        }
        // Keep distant traffic readable in clear weather, retaining portal offsets.
        if matches!(self, Self::Dry | Self::Wet) {
            mist.start += 28.;
            mist.density *= 0.8;
        }
        Some(mist)
    }
}

// Clip integration to open road. While approaching, even pixels deep in
// tunnel see fog only between eye and entrance. Start beyond far portal
// when looking out, so enclosed pavement stays clear.
pub(super) fn volume(station: f32, mist: Atmosphere, mobile: bool) -> VolumetricFog3D {
    let s = station.rem_euclid(LAP);
    let inside = (tunnel::ENTRY..tunnel::EXIT).contains(&s);
    let start = if inside {
        tunnel::EXIT - s + 4.
    } else {
        mist.start
    };
    let distance = if s < tunnel::ENTRY {
        (tunnel::ENTRY - s).min(140.)
    } else {
        start + 136.
    };
    VolumetricFog3D {
        density: 0.027,
        base_height: 0.,
        height_falloff: 0.24,
        start,
        strength: mist.strength,
        color: mist.color,
        sun_color: mist.sun_color,
        offset: Vec3::ZERO,
        wind: v(1.1, 0., 0.35),
        scale: 23.,
        variation: 0.84,
        distance,
        steps: if mobile { 8 } else { 12 },
        divisor: 2,
        light_scatter: 0.55,
    }
}

// Transparent overlays draw after atmospheric scattering. Follow the same
// height integral as worldAirDepth at each emitter, including portal clipping.
pub(super) fn transmission(air: Option<Atmosphere>, eye: Vec3, p: Vec3) -> f32 {
    let Some(m) = air else {
        return 1.;
    };
    let distance = eye.distance(p);
    if distance <= m.start || m.strength <= 0. {
        return 1.;
    }
    let y = eye.y + (p.y - eye.y) * (m.start / distance);
    let delta = (p.y - y).abs() * m.height_falloff;
    let average = if delta < 0.001 {
        1. - 0.5 * delta
    } else {
        -(-delta).exp_m1() / delta
    };
    let density = m.density * ((m.base_height - y.min(p.y)) * m.height_falloff).exp();
    let depth = density * (distance - m.start) * average;
    1. - m.strength * (1. - (-depth).exp())
}

// Rain3D wraps along world Z. Recycle lateral strips by world index so
// landing points never slide sideways with steering or camera movement.
const STRIPS: i32 = 5;
const SPACING: f32 = 8.;
const DEPTH: f32 = 19.;
// Streaks use Rain3D. Road shader bends wet normals on actual pavement
// rather than drawing impact quads on a horizontal plane.
pub(super) struct Rain([NodeId; STRIPS as usize]);

impl Rain {
    pub(super) fn new(w: &mut World3D, mobile: bool, count: u32) -> Self {
        let strips = std::array::from_fn(|i| {
            w.add_rain(
                Vec3::ZERO,
                Rain3D {
                    count,
                    seed: 37 + 71 * i as u32,
                    half_width: SPACING * 0.55,
                    half_depth: DEPTH,
                    height: 11.,
                    wind: [1.25, -0.45],
                    fall_speed: 13.,
                    shutter: 0.012,
                    width: if mobile { 0.021 } else { 0.015 },
                    ripple_radius: 0.,
                    ..Default::default()
                },
            )
            .unwrap()
        });
        let rain = Self(strips);
        rain.hide(w);
        rain
    }

    pub(super) fn hide(&self, w: &mut World3D) {
        for id in self.0 {
            w.node(id).visible = false;
        }
    }

    /// Every strip shown, wherever the camera is: a prepared state then lists the rain's programs
    /// even when the change is asked inside the tunnel or away from the strips.
    pub(super) fn show_all(&self, w: &mut World3D) {
        for id in self.0 {
            w.node(id).visible = true;
        }
    }

    pub(super) fn update(&self, w: &mut World3D, station: f32, time: f32, velocity: Vec3, air: u8, intensity: f32) {
        let eye = w.camera.eye;
        let station = station.rem_euclid(LAP);
        if (tunnel::ENTRY + 48. ..tunnel::EXIT - 48.).contains(&station) {
            self.hide(w);
            return;
        }
        let portal = if station < (tunnel::ENTRY + tunnel::EXIT) * 0.5 {
            tunnel::ENTRY
        } else {
            tunnel::EXIT
        };
        let mouth = point(portal, 0., 0.);
        let normal = Quat::from_rotation_y(heading(portal)) * Vec3::NEG_Z;
        let slope = grade(station);
        let middle = (eye.x / SPACING).round() as i32;
        for strip in middle - STRIPS / 2..=middle + STRIPS / 2 {
            let id = self.0[strip.rem_euclid(STRIPS) as usize];
            let x = strip as f32 * SPACING;
            let mut z = eye.z;
            // Approximate portal plane per strip. Both openings face -Z.
            // Hold field outside even when looking out from inside.
            if (station - portal).abs() < 48. {
                let edge = mouth.z - (x - mouth.x) * normal.x / normal.z;
                z = z.min(edge - DEPTH + 0.9);
            }
            let fade = ((2.5 * SPACING - (eye.x - x).abs()) / SPACING).clamp(0., 1.);
            // Negative center offset cancels +Z translation through every wrap.
            // Shutter currently supports longitudinal world motion only.
            let floor = if slope.abs() > 0.002 { altitude(station) - slope.abs() * 22. } else { altitude(station) };
            w.set_rain_state(id, v(x, floor + 0.012, z), time, fade * intensity, -z, -velocity.z);
            w.node(id).tint = if air >= 5 {
                Vec4::new(0.56, 0.67, 0.83, 0.54)
            } else {
                Vec4::new(0.83, 0.90, 0.98, 0.57)
            };
        }
    }
}

pub(super) fn finish(air: u8, focus: bool) -> PostProcessing3D {
    let night = air >= 5;
    PostProcessing3D {
        bloom: if night { 0.19 } else { 0.045 },
        threshold: if night { 0.79 } else { 0.93 },
        contrast: if night { 1.012 } else { 1.025 },
        saturation: 1.025,
        balance: if night { v(0.99, 1., 1.025) } else { Vec3::ONE },
        // Broad driving focus shared across cameras. Keep near car and
        // braking zone clear, with only subtle softening in far scenery.
        focus_distance: 56.,
        focus_range: 60.,
        blur_pixels: if focus { 0.75 } else { 0. },
        ..Default::default()
    }
}

// Distances in metres. Each repeating volume is anchored to world coordinates,
// never to camera yaw. Fade at its wrap boundary, not across the tunnel mouth.
const FLAKES: usize = 5400;
pub(super) struct Snow {
    mesh: MeshId,
    pub(super) node: NodeId,
    flakes: Vec<(Vec3, f32, f32)>,
}

fn portal_mask(station: f32) -> impl Fn(Vec3) -> f32 {
    let at_entry = station < (tunnel::ENTRY + tunnel::EXIT) * 0.5;
    let portal = if at_entry {
        tunnel::ENTRY
    } else {
        tunnel::EXIT
    };
    let forward = Quat::from_rotation_y(heading(portal)) * Vec3::NEG_Z;
    let origin = point(portal, 0., 0.);
    let sign = if at_entry { -1. } else { 1. };
    move |position| {
        if (station - portal).abs() > 60. {
            return if station > tunnel::ENTRY && station < tunnel::EXIT {
                0.
            } else {
                1.
            };
        }
        ((position - origin).dot(forward) * sign * 0.5 + 0.72).clamp(0., 1.)
    }
}

impl Snow {
    pub(super) fn new(w: &mut World3D) -> Self {
        let uv = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].repeat(FLAKES);
        let indices = (0..FLAKES as u32)
            .flat_map(|i| [0, 1, 2, 0, 2, 3].map(|j| i * 4 + j))
            .collect();
        let mesh = w.mesh(
            Mesh3D::from_indexed(
                vec![[0.; 3]; uv.len()],
                vec![[0., 1., 0.]; uv.len()],
                uv,
                indices,
            )
            .unwrap(),
        );
        let mask = w.texture(Texture::rgba(
            32,
            32,
            tex(32, |x, y| {
                let r2 = ((x as f32 - 15.5).powi(2) + (y as f32 - 15.5).powi(2)) / 240.;
                [
                    255,
                    255,
                    255,
                    (255. * ((1. - r2) * 1.6).clamp(0., 1.)) as u8,
                ]
            }),
            false,
        ));
        let mut m = Material3D {
            shading: Shading::Unlit,
            blend: Blend::Alpha,
            order: 2,
            receives_shadow: false,
            depth_write: false,
            double_sided: true,
            ..Default::default()
        };
        m.textures.insert("baseMap".into(), mask);
        let mat = w.material(m);
        let node = w.add(None, mesh, mat, Mat4::IDENTITY);
        w.node(node).casts_shadow = false;
        w.node(node).cull = false;
        Self {
            mesh,
            node,
            flakes: Vec::with_capacity(FLAKES / 3),
        }
    }

    pub(super) fn update(&mut self, w: &mut World3D, station: f32, time: f32, intensity: f32) {
        if (tunnel::ENTRY + 60. ..tunnel::EXIT - 60.).contains(&station) {
            w.node(self.node).visible = false;
            return;
        }
        let outside = portal_mask(station);
        let eye = w.camera.eye;
        let view = (w.camera.target - eye).normalize();
        let right = view.cross(w.camera.up).normalize();
        let up = right.cross(view);
        let geometry = w.geometry(self.mesh);
        let mut count = 0;
        // Compact visible quads into prefix to avoid streaming unused particles.
        let flakes = &mut self.flakes;
        flakes.clear();
        for i in 1..=FLAKES as i32 {
            let seed = i * 11;
            let radius = if i % 3 == 0 { 42. } else { 16. };
            let size = noise(seed);
            let fall = 0.84 + size * 1.32;
            let phase = time * 0.87 + i as f32;
            let x = noise(seed + 1) * radius * 2. + time * 0.61 + phase.sin() * 0.24;
            let z = noise(seed + 2) * radius * 2. + time * 0.33;
            let dx = (x - eye.x + radius).rem_euclid(2. * radius) - radius;
            let dz = (z - eye.z + radius).rem_euclid(2. * radius) - radius;
            let y = (noise(seed + 3) * 13. - time * fall).rem_euclid(13.);
            let delta = v(dx, y + altitude(station) - eye.y, dz);
            let depth = delta.dot(view);
            if depth < 0.45
                || depth > radius
                || delta.dot(right).abs() > depth * 1.9
                || delta.dot(up).abs() > depth * 0.81
            {
                continue;
            }
            let far =
                ((radius - dx.abs().max(dz.abs()).max(depth)) / (0.21 * radius)).clamp(0., 1.);
            let coverage = outside(eye + delta)
                * far
                * ((depth - 0.45) * 1.6).min(1.)
                * (y * 5.).min(1.)
                * (13. - y).min(1.);
            if coverage <= 0. {
                continue;
            }
            let r = (0.009 + size * size * 0.023)
                .max(depth * 0.0022)
                .min(depth * 0.008);
            let alpha = intensity * coverage * (0.53 + size * 0.45) * (1. - 0.45 * depth / radius);
            flakes.push((delta, r, alpha));
        }
        geometry.edit(0..flakes.len() * 4, |verts| {
            for ((center, r, alpha), quad) in flakes.iter().copied().zip(verts.chunks_exact_mut(4))
            {
                for (p, (x, y)) in quad
                    .iter_mut()
                    .zip([(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)])
                {
                    p.position = (center + right * (x * r) + up * (y * r * 1.15)).to_array();
                    p.color = [0.88, 0.94, 1., alpha];
                }
                count += 1;
            }
        });
        geometry.set_draw_range(0..count * 6);
        w.node(self.node).local = Mat4::from_translation(eye);
        w.node(self.node).visible = count > 0;
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Deposit {
    rain: f32,
    snow: f32,
}
impl Deposit {
    pub(super) fn step(&mut self, mode: Weather, station: f32, speed: f32, dt: f32) -> [f32; 2] {
        let exposure = 1. - tunnel::enclosure(station);
        let wash = (speed / 60.).clamp(0., 1.);
        let rain = if mode == Weather::Rain { exposure } else { 0. };
        let snow = if mode == Weather::Snow {
            exposure * (1. - 0.34 * wash)
        } else {
            0.
        };
        // Halving exponential decay rates doubles time to any given residue.
        // Snow catches quickly when parked. At 90 km/h and above, double
        // buildup time while retaining speed-dependent final coverage.
        let rain_rate = if rain > self.rain {
            2.4
        } else {
            (0.24 + wash * 0.27) * 0.5
        };
        let snow_rate = if snow > self.snow {
            0.92 / (1. + (speed / 25.).clamp(0., 1.))
        } else {
            (0.17 + wash * 0.19) * 0.5
        };
        self.rain += (rain - self.rain) * (1. - (-dt * rain_rate).exp());
        self.snow += (snow - self.snow) * (1. - (-dt * snow_rate).exp());
        [self.rain, self.snow]
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_stays_on_road_and_outside_tunnel() {
        let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
        let rain = Rain::new(&mut w, false, 1560);
        for portal in [tunnel::ENTRY, tunnel::EXIT] {
            let mouth = point(portal, 0., 0.);
            let id = rain.0[((mouth.x / SPACING).round() as i32).rem_euclid(STRIPS) as usize];
            for offset in [0., 1., -1.] {
                w.camera.eye = mouth + v(offset, 2., 4.);
                rain.update(&mut w, portal, 2., Vec3::Z * 40., 5, 1.);
                let n = w.node(id);
                assert!(n.visible);
                // Each strip intersects a different point on angled portal.
                let forward = Quat::from_rotation_y(heading(portal)) * Vec3::NEG_Z;
                let end = n.local.w_axis.truncate() + Vec3::Z * DEPTH;
                let inward = if portal == tunnel::ENTRY { forward } else { -forward };
                assert!((end - mouth).dot(inward) <= 0.91);
                assert_eq!(n.data.z + n.local.w_axis.z, 0.);
                assert_eq!(n.data.w, -40.);
            }
        }
        rain.update(&mut w, tunnel::ENTRY + 80., 3., Vec3::ZERO, 5, 1.);
        assert!(rain.0.iter().all(|&id| !w.node(id).visible));
    }

    #[test]
    fn clear_road_keeps_distant_traffic_visible() {
        for weather in [Weather::Dry, Weather::Wet] {
            for air in [2, 3, 4, 5, 6] {
                let haze = weather.atmosphere(100., true, air).unwrap();
                assert!(haze.start >= 37.);
                assert!(haze.density < 0.003);
            }
        }
        assert_eq!(Weather::Rain.atmosphere(100., true, 3).unwrap().start, 5.);
        assert_eq!(Weather::Snow.atmosphere(100., true, 3).unwrap().start, 5.);
    }

    #[test]
    fn driving_focus_preserves_near_and_middle_distance() {
        assert_eq!(finish(5, false).blur_pixels, 0.);
        let lens = finish(5, true);
        assert!(lens.focus_range >= lens.focus_distance);
        assert!(lens.focus_range + lens.focus_distance >= 115.);
        assert!(lens.blur_pixels > 0. && lens.blur_pixels <= 0.75);
        assert!(finish(5, false).bloom > finish(3, false).bloom);
    }

    #[test]
    fn volume_ends_at_entrance_and_begins_beyond_exit() {
        let fog = |s| volume(s, Weather::Fog.atmosphere(s, true, 4).unwrap(), false);
        assert_eq!(fog(tunnel::ENTRY - 75.).distance, 75.);
        assert_eq!(fog(tunnel::ENTRY - 8.).distance, 8.);
        assert_eq!(fog(tunnel::ENTRY + 90.).strength, 0.);
        assert_eq!(fog(tunnel::EXIT - 45.).start, 49.);
        assert_eq!(fog(tunnel::EXIT + 2.).start, 4.);
        assert_eq!(fog(12.).distance, fog(LAP + 12.).distance);
    }

    #[test]
    fn fog_dims_distant_contacts_without_darkening_portal() {
        let fog = |s| Weather::Fog.atmosphere(s, false, 3);
        let eye = v(0., 2., 0.);
        let contrast = |d| transmission(fog(0.), eye, v(0., 0., d)).powi(2);
        assert!(contrast(6.) > 0.8);
        assert!(contrast(50.) < 0.08);
        assert!(contrast(100.) < 0.005);
        assert_eq!(
            transmission(fog(tunnel::ENTRY + 100.), eye, v(0., 0., 80.)),
            1.
        );
        assert_eq!(
            transmission(fog(tunnel::EXIT - 20.), eye, v(0., 0., 19.)),
            1.
        );
        assert_eq!(transmission(None, eye, Vec3::ZERO), 1.);
    }

    #[test]
    fn fog_preserves_tunnel_visibility_and_time_of_day() {
        assert!(!Weather::Fog.storm());
        for air in 1..=6 {
            let fog = |station| Weather::Fog.atmosphere(station, true, air).unwrap();
            let outside = fog(100.);
            assert!(outside.density > Weather::Snow.atmosphere(100., true, air).unwrap().density);
            assert_eq!(outside.shaft_samples, 0);
            assert_eq!(fog(tunnel::ENTRY + 100.).strength, 0.);
            assert!((fog(tunnel::EXIT - 20.).start - 24.).abs() < 0.01);
            assert_eq!(outside.start, 4.);
            assert_eq!(outside.color.x < 0.1, air >= 5);
        }
    }

    #[test]
    fn portal_visibility_depends_on_flake_location() {
        for (portal, sign) in [(tunnel::ENTRY, -1.), (tunnel::EXIT, 1.)] {
            for eye in [portal - 14., portal, portal + 14.] {
                assert_eq!(portal_mask(eye)(point(portal + sign * 6., 0., 4.)), 1.);
                assert_eq!(portal_mask(eye)(point(portal - sign * 6., 0., 4.)), 0.);
            }
        }
    }

    #[test]
    fn deposit_half_lives_and_high_speed_buildup() {
        for speed in [0., 15., 25., 45., 60.] {
            let wash = speed / 60.;
            for (index, old_rate) in [(0, 0.24 + 0.27 * wash), (1, 0.17 + 0.19 * wash)] {
                let mut d = Deposit { rain: 1., snow: 1. };
                let half = d.step(
                    Weather::Dry,
                    0.,
                    speed,
                    2. * std::f32::consts::LN_2 / old_rate,
                )[index];
                assert!((half - 0.5).abs() < 0.00001);
            }
            if speed == 0. || speed >= 25. {
                let seconds = if speed == 0. { 1. } else { 2. };
                let amount = Deposit::default().step(Weather::Snow, 0., speed, seconds)[1];
                assert!((amount / (1. - 0.34 * wash) - (1. - (-0.92f32).exp())).abs() < 0.00001);
            }
        }
    }

    #[test]
    fn bodywork_keeps_deposits_under_cover_and_dries_over_time() {
        for (index, weather) in [Weather::Rain, Weather::Snow].into_iter().enumerate() {
            let mut deposit = Deposit::default();
            let fresh = deposit.step(weather, 500., 30., 3.)[index];
            let sheltered = deposit.step(weather, tunnel::ENTRY + 140., 30., 0.5)[index];
            assert!(fresh > 0.6 && sheltered < fresh && sheltered > fresh * 0.7);
            assert_eq!(deposit.step(weather, tunnel::ENTRY + 140., 30., 0.)[index], sheltered);
            assert!(deposit.step(Weather::Dry, 100., 30., 50.)[index] < 0.01);
        }
    }
}

// Snapshot current mix when retargeting, including rapid successive taps.
#[derive(Clone, Copy)]
pub(super) struct WeatherMix([f32; 5]);
impl WeatherMix {
    pub fn new(mode: Weather) -> Self {
        let mut weights = [0.; 5];
        weights[mode as usize] = 1.;
        Self(weights)
    }
    pub fn weight(self, mode: Weather) -> f32 { self.0[mode as usize] }
    pub fn cloud(self) -> f32 { (1. - self.0[0] - self.0[1]).clamp(0., 1.) }
    pub fn toward(self, mode: Weather, elapsed: f32) -> Self {
        let t = (elapsed / 4.).clamp(0., 1.);
        let k = t * t * (3. - 2. * t);
        let mut result = self.0.map(|w| w * (1. - k));
        result[mode as usize] += k;
        Self(result)
    }
    pub fn average(self, sample: impl Fn(Weather) -> f32) -> f32 {
        let mut value = 0.;
        for mode in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow, Weather::Fog] {
            let w = self.weight(mode);
            if w > 0. { value += w * (sample(mode) - 1.); }
        }
        1. + value
    }
    pub fn mist(self, station: f32, shafts: bool, air: u8, volume: bool) -> Option<Atmosphere> {
        let mut sum = 0.;
        let mut m = Weather::Dry.atmosphere(station, shafts, air)?;
        for mode in [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow, Weather::Fog] {
            let w = self.weight(mode);
            if w <= 0. || (volume && mode == Weather::Fog) { continue; }
            let n = mode.atmosphere(station, shafts, air)?;
            sum += w;
            let k = w / sum;
            m.color = m.color.lerp(n.color,k);
            m.sun_color = m.sun_color.lerp(n.sun_color,k);
            m.start += (n.start - m.start) * k;
            m.density += (n.density - m.density) * k;
            m.height_falloff += (n.height_falloff - m.height_falloff) * k;
            m.sun_power += (n.sun_power - m.sun_power) * k;
            m.shaft_strength += (n.shaft_strength - m.shaft_strength) * k;
            m.strength += (n.strength - m.strength) * k;
            if k == 1. { m = n; }
            m.shaft_samples = m.shaft_samples.max(n.shaft_samples);
        }
        m.strength *= sum;
        Some(m)
    }
}

#[test]
fn retargeting_preserves_weather_and_tunnel_grip() {
    let half = WeatherMix::new(Weather::Dry).toward(Weather::Rain, 2.);
    let interrupted = half.toward(Weather::Snow, 0.);
    assert_eq!(interrupted.weight(Weather::Rain), 0.5);
    assert_eq!(interrupted.toward(Weather::Snow, 4.).weight(Weather::Snow), 1.);
    assert_eq!(interrupted.average(|_| 1.), 1.);
}
