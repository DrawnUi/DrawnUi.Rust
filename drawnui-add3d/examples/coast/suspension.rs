use super::*;

// Front left/right, rear left/right. Leave hubs on flat rendered road.
#[derive(Clone, Copy, Default)]
pub(super) struct Ride {
    last: Option<(f32, f32)>,
    lift: Vec4,
    velocity: Vec4,
}
impl Ride {
    pub(super) fn step(&mut self, s: f32, x: f32, angle: f32, dt: f32) -> Mat4 {
        let (prev, lane) = self.last.replace((s, x)).unwrap_or((s, x));
        let ds = (s - prev + LAP * 0.5).rem_euclid(LAP) - LAP * 0.5;
        let dx = x - lane;
        if ds.abs() > 8. || dx.abs() > 3. {
            self.lift = Vec4::ZERO;
            self.velocity = Vec4::ZERO;
        } else if dt > 0. {
            let (sn, cs) = angle.sin_cos();
            let steps = (dt * 240.).ceil() as usize;
            let h = dt / steps as f32;
            for i in 0..steps {
                let t = (i as f32 + 0.5) / steps as f32;
                let wheel = |side: f32, front: f32| {
                    landscape::repair_height(
                        prev + ds * t + cs * front + sn * side,
                        lane + dx * t + cs * side - sn * front,
                    )
                };
                let road = Vec4::new(
                    wheel(-0.93, 1.32),
                    wheel(0.93, 1.32),
                    wheel(-0.93, -1.32),
                    wheel(0.93, -1.32),
                );
                // Damped response at ~4 Hz, independent of render cadence.
                self.velocity += ((road * 0.88 - self.lift) * 625. - self.velocity * 21.) * h;
                self.lift += self.velocity * h;
            }
        }
        let [fl, fr, rl, rr] = self.lift.to_array();
        let pitch = (fl + fr - rl - rr) / 5.28;
        let roll = (fr + rr - fl - rl) / 3.72;
        Mat4::from_rotation_translation(
            Quat::from_rotation_x(pitch) * Quat::from_rotation_z(roll),
            Vec3::Y * ((fl + fr + rl + rr) * 0.25),
        )
    }
}
#[test]
fn crossing_repair_and_missing_it() {
    let (s, x) = (0..super::LAP as i32)
        .find_map(|s| {
            (-40..41).find_map(|i| {
                let x = i as f32 * 0.1;
                (landscape::repair_height(s as f32, x) > 0.02).then_some((s as f32, x))
            })
        })
        .unwrap();
    for fps in [30, 60, 120] {
        let mut hit = Ride::default();
        let mut miss = Ride::default();
        let mut peak = 0f32;
        let mut pitch = (0f32, 0f32);
        let mut pose = Mat4::IDENTITY;
        for i in 0..fps * 2 {
            let d = s - 5. + i as f32 * 39. / fps as f32;
            pose = hit.step(d, x + 0.93, 0., 1. / fps as f32);
            assert_eq!(
                miss.step(d, if x > 0. { -4.8 } else { 4.8 }, 0., 1. / fps as f32),
                Mat4::IDENTITY
            );
            peak = peak.max(pose.w_axis.y);
            pitch = (pitch.0.min(pose.z_axis.y), pitch.1.max(pose.z_axis.y));
            if d > s + 28. {
                break;
            }
        }
        assert!(peak > 0.006 && peak < 0.05 && pitch.0 < 0. && pitch.1 > 0.);
        assert!(pose.w_axis.y.abs() < 0.0001);
    }
}
