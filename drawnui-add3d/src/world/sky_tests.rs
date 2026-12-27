use super::*;
use crate::world::{Camera3D, World3D};

/// A panorama with a dim blue sky and a warm sun at +X, 30 degrees up.
fn sunset() -> EnvironmentImage {
    let (w, h) = (256, 128);
    let mut b = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
    let sun = Vec3::new(0.866, 0.5, 0.);
    for y in 0..h {
        for x in 0..w {
            let d = Vec3::from(crate::env::direction((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32));
            // 2^(e - 136) per unit: 129 = 1/128, 134 = 1/4.
            b.extend(if d.dot(sun) > 0.98 { [240u8, 120, 40, 134] } else { [13, 20, 40, 129] });
        }
    }
    EnvironmentImage::from_hdr(b, 1024)
}

fn ready(skies: &mut Skies, clock: &mut f64) {
    for _ in 0..5000 {
        *clock += 16.;
        skies.advance(*clock);
        if skies.queued.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the sky was not made");
}

/// worldSkyFill of sky.sksl.
fn fill([a, b]: [Mat4; 2], n: Vec3) -> Vec3 {
    let (m, q) = (n.extend(1.), Vec4::new(n.x * n.y, n.y * n.z, n.z * n.z, n.z * n.x));
    let c = |k: usize| a.col(k).dot(m) + b.col(k).dot(q);
    Vec3::new(c(0), c(1), c(2)) + a.col(3).truncate() * (n.x * n.x - n.y * n.y)
}

#[test]
fn a_sunset_warms_one_side_and_blurs_with_roughness() {
    let (mut s, mut clock) = (Skies::default(), 0.);
    let image = sunset();
    s.set(Some(Sky3D::new(image.clone())), 0.);
    ready(&mut s, &mut clock);
    let u = s.uniforms(Vec3::ZERO, Vec3::ZERO, 0., 1.);
    let (sun, far) = (fill(u, Vec3::X), fill(u, Vec3::NEG_X));
    assert!(sun.x > sun.z * 1.5 && far.z > far.x, "{sun} {far}");
    let cube = s.shown.clone().unwrap();
    assert_eq!(cube.levels.iter().map(|l| l.0).collect::<Vec<_>>(), [64, 32, 16, 8, 4]);
    assert!(cube.levels.iter().all(|(w, h, px)| px.len() == (w * h * 24) as usize));
    // No side of the ball is black, and neighbours are close: no visible step.
    let mut before = None;
    for i in 0..360 {
        let (sn, cs) = (i as f32).to_radians().sin_cos();
        let c = fill(u, Vec3::new(cs, sn, 0.));
        assert!(c.min_element() >= 0., "{i} {c}");
        assert!(before.is_none_or(|b: Vec3| (b - c).abs().max_element() < 0.05 * sun.x), "{i}");
        before = Some(c);
    }
    // The sun in the +X face (its row for 30 degrees up): sharp at level 0, spread at the last.
    let at = |level: usize, up: f32| {
        let (w, _, px) = &cube.levels[level];
        let row = ((1. - up) * 0.5 * *w as f32) as usize;
        from_half(px[(row * *w as usize + *w as usize / 2) * 4])
    };
    assert!(at(0, 0.577) > 50. && at(0, -0.5) < 0.2);
    assert!(at(4, 0.577) < 20. && at(4, -0.5) > at(0, -0.5));

    // Turned by 90 degrees the light comes from another side, as strong.
    s.set(Some(Sky3D { rotation: 90., ..Sky3D::new(image) }), 0.);
    ready(&mut s, &mut clock);
    let turned = s.uniforms(Vec3::ZERO, Vec3::ZERO, 0., 1.);
    let best = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z].map(|n| fill(turned, n).x);
    let max = best.iter().copied().fold(0., f32::max);
    assert!((max / sun.x - 1.).abs() < 0.02 && best[2].max(best[3]) == max, "{best:?} {sun}");
}

#[test]
fn a_fade_starts_and_ends_exactly_and_never_jumps() {
    let (mut s, mut clock) = (Skies::default(), 0.);
    let (up, down) = (Vec3::new(0.5, 0.6, 0.7), Vec3::splat(0.1));
    let of = |s: &Skies, n| fill(s.uniforms(up, down, 2., 1.), n);
    // Without a sky the fill is the world's two colors, as before.
    assert!((of(&s, Vec3::Y) - up).length() < 1e-5 && (of(&s, Vec3::NEG_Y) - down).length() < 1e-5);
    assert!((of(&s, Vec3::X) - (up + down) * 0.5).length() < 1e-5);
    assert_eq!(s.uniforms(up, down, 2., 1.)[1].col(3), Vec4::new(0., 2., 2., -1.));
    s.set(Some(Sky3D::new(sunset())), 2.);
    ready(&mut s, &mut clock);
    let mut last = of(&s, Vec3::X);
    let mut frames = 0;
    while s.busy() {
        // A stall in the middle does not jump either.
        clock += if frames == 30 { 900. } else { 16. };
        s.advance(clock);
        let c = of(&s, Vec3::X);
        assert!((c - last).abs().max_element() < 0.4, "{frames} {last} {c}");
        last = c;
        frames += 1;
    }
    assert!((110..130).contains(&frames), "{frames}");
    // And back to no sky.
    s.set(None, 0.);
    s.advance(clock);
    assert!(!s.busy() && (of(&s, Vec3::Y) - up).length() < 1e-5);
}

#[test]
fn a_new_sky_in_the_middle_of_a_fade_starts_from_the_light_of_that_moment() {
    let (mut s, mut clock) = (Skies::default(), 0.);
    let sky = |rotation: f32, intensity: f32| Some(Sky3D { rotation, intensity, ..Sky3D::new(sunset()) });
    let of = |s: &Skies| fill(s.uniforms(Vec3::ZERO, Vec3::ZERO, 0., 1.), Vec3::X);
    s.set(sky(0., 1.), 0.);
    ready(&mut s, &mut clock);
    s.set(sky(180., 1.), 40.);
    ready(&mut s, &mut clock);
    let first = s.fade.as_ref().unwrap().to.as_ref().unwrap().id;
    // Twenty seconds in, half way, a third one is asked for.
    let mut last = of(&s);
    for _ in 0..400 {
        clock += 50.;
        s.advance(clock);
        last = of(&s);
    }
    let level = |s: &Skies, i: usize| {
        let [a, b] = s.slots().map(|c| c.map_or(0., |c| from_half(c.levels[1].2[i]) * c.intensity));
        let t = s.fade.as_ref().map_or(0., Fade::share);
        a + (b - a) * t
    };
    s.set(sky(90., 0.5), 1.);
    let (mut frames, mut started) = (0, None);
    while s.busy() {
        clock += 16.;
        let before: Vec<f32> = (0..40).map(|i| level(&s, i * 97)).collect();
        s.advance(clock);
        std::thread::sleep(std::time::Duration::from_millis(1));
        let c = of(&s);
        assert!((c - last).abs().max_element() < 0.15, "{frames} {last} {c}");
        // What mirrors show does not jump either.
        let jump = (0..40).map(|i| (level(&s, i * 97) - before[i]).abs() / before[i].max(0.1)).fold(0., f32::max);
        assert!(jump < 0.15, "{frames} {jump}");
        last = c;
        frames += 1;
        if started.is_none() && s.queued.is_none() {
            started = Some(s.slots()[0].unwrap().id);
        }
    }
    assert!(started.is_some_and(|id| id != first), "from a sky of its own, not from the end of the first fade");
    let mut own = Skies::default();
    own.set(sky(90., 0.5), 0.);
    ready(&mut own, &mut clock);
    assert!((of(&own) - last).length() < 1e-4);

    // Without a duration it is there as soon as it is ready.
    s.set(sky(0., 1.), 9.);
    ready(&mut s, &mut clock);
    s.set(None, 0.);
    s.advance(clock + 16.);
    assert!(!s.busy() && s.slots()[0].is_none());
}

#[test]
fn a_broken_picture_keeps_the_world_as_it_is() {
    let mut w = World3D::new(Camera3D::perspective(45., 0.1, 10.));
    assert!(w.sky_uniforms().is_none());
    w.set_sky(Some(Sky3D::new(EnvironmentImage::from_hdr(b"not a sky".to_vec(), 64))), 1.);
    for _ in 0..2000 {
        w.advance_sky();
        if !w.sky_busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!w.sky_busy());
    assert!(w.sky_slots().unwrap().iter().all(Option::is_none));
}
