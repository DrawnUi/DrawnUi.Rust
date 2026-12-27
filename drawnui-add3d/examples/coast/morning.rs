//! Coast lighting preset. World3D supplies fog integration and shaft sampling.
use super::*;

pub(super) fn light(w: &mut World3D, preset: u8) {
    if preset == 3 {
        w.sun_direction = v(-0.38, 0.61, -0.89).normalize();
        w.sun_color = v(1.47, 1.40, 1.24) * SUN_POWER;
        w.sky_light = v(0.56, 0.68, 0.85);
        w.ground_light = v(0.19, 0.17, 0.19);
    } else if preset != 0 {
        // Low sun just inland of starting straight. Bake car environment
        // from this same direction before creating any reflective materials.
        w.sun_direction = v(-0.095, 0.205, -1.).normalize();
        w.sun_color = v(1.78, 1.32, 0.86) * SUN_POWER;
        w.sky_light = v(0.45, 0.54, 0.65);
        w.ground_light = v(0.16, 0.14, 0.15);
    } else {
        w.sun_direction = v(0.45, 0.287, -0.89).normalize();
        w.sun_color = v(1.43, 1.405, 1.36) * SUN_POWER;
        w.sky_light = v(0.69, 0.81, 0.96);
        w.ground_light = v(0.22, 0.19, 0.24);
        w.fog = Some((v(0.34, 0.46, 0.62), 44., 450.));
    }
}

// Camera trails car, so evaluate enclosure at eye, including through lap wrap.
fn daylight(station: f32) -> f32 {
    let t = tunnel::enclosure(station.rem_euclid(LAP));
    1. - t * t * (3. - 2. * t)
}

pub(super) fn air(station: f32, shafts: bool, sunny: bool) -> Atmosphere {
    // While exiting, skip enclosed part of each sight line. Fading whole
    // frame would remove haze from distant hills seen through portal.
    let remaining = tunnel::EXIT - station.rem_euclid(LAP);
    let outside = daylight(station);
    let through_exit = ((140. - remaining) / 50.).clamp(0., 1.);
    let through_exit = through_exit * through_exit * (3. - 2. * through_exit);
    Atmosphere {
        density: if sunny { 0.00082 } else { 0.0036 },
        base_height: 0.,
        height_falloff: 0.019,
        start: (if sunny { 24. } else { 9. }) + remaining.max(0.) * through_exit,
        color: if sunny {
            v(0.36, 0.54, 0.76)
        } else {
            v(0.42, 0.49, 0.56)
        },
        sun_color: if sunny {
            v(0.58, 0.51, 0.35)
        } else {
            v(0.92, 0.60, 0.28)
        },
        sun_power: if sunny { 28. } else { 13. },
        strength: outside.max(through_exit),
        shaft_strength: if shafts { 0.70 } else { 0. },
        shaft_samples: if shafts { 6 } else { 0 },
        shaft_distance: 64.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portal_fades_follow_camera_and_wrap() {
        for (s, inward) in [(tunnel::ENTRY, 1.), (tunnel::EXIT, -1.)] {
            assert_eq!(daylight(s - inward), 1.);
            assert_eq!(daylight(s + 6. * inward), 0.5);
            assert_eq!(daylight(s + 12. * inward), 0.);
            assert_eq!(daylight(s + 6. * inward - LAP), 0.5);
        }
        assert_eq!(air(180., false, false).shaft_strength, 0.);
        assert_eq!(air(tunnel::ENTRY + 140., true, false).strength, 0.);
        let portal = air(tunnel::EXIT - 24., true, false);
        assert_eq!(portal.strength, 1.);
        assert_eq!(portal.start, 33.);
        assert_eq!(
            air(tunnel::EXIT, true, false).start,
            air(0., true, false).start
        );
    }
}
