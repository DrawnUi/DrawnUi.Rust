use super::{GRID, drive};
use glam::Vec3;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

// Stable car indices preserve phase when 2 rivals swap distance ranks.
const NEAREST: usize = 5;
const RANGE: f32 = 105.;
type Targets = [AtomicU32; GRID];

#[derive(Default)]
pub(super) struct Traffic(Arc<Targets>);

impl Traffic {
    pub fn mixer(&self, rate: u32) -> impl FnMut(&mut [f32]) + Send + 'static {
        let targets = self.0.clone();
        let dt = 1. / rate as f32;
        let mut voices = std::array::from_fn::<_, GRID, _>(Engine::new);
        let mut scenery = Scenery::new(rate);
        move |out| {
            for (voice, target) in voices.iter_mut().zip(targets.iter()).skip(1) {
                voice.mix(target.load(Relaxed), dt, out);
            }
            // Round off peaks from several close passes without reducing distant cars.
            for x in out.iter_mut() {
                if x.abs() > 0.40 {
                    let excess = x.abs() - 0.40;
                    *x = x.signum() * (0.40 + excess / (1. + 5. * excess));
                }
                // Raise passing engines by 3 dB after pack compression. Final
                // stereo limiter still covers player, impacts and crowd.
                *x *= std::f32::consts::SQRT_2;
            }
            // Keep crowd outside engine compression so louder packs don't suppress cheers.
            scenery.mix(targets[0].load(Relaxed), dt, out);
        }
    }

    pub fn update(&self, drive: &drive::Drive, poses: &[(Vec3, Vec3); GRID], silent: bool) {
        // Slot 0 is free because player engine has its own generator.
        let (ear, forward) = poses[0];
        let right = forward.cross(Vec3::Y);
        let ambience = if silent {
            0
        } else {
            stand_target(drive, ear, forward)
        };
        self.0[0].store(ambience, Relaxed);
        let mut cars: [_; GRID] = std::array::from_fn(|i| (i, poses[i].0.distance_squared(ear)));
        cars[1..].sort_unstable_by(|a, b| a.1.total_cmp(&b.1));

        let mut levels = [0.; GRID];
        let mut total = 0.;
        for &(i, squared) in &cars[1..=NEAREST] {
            if silent || squared >= RANGE * RANGE {
                break;
            }
            // Fade out before culling. Limit summed level in tightly packed traffic.
            let level = (1. - squared / (RANGE * RANGE)) / (1. + squared / 196.).sqrt();
            levels[i] = level;
            total += level;
        }
        let scale = 1. / total.max(1.7) * 1.7;
        for i in 1..GRID {
            let word = if levels[i] > 0. {
                let delta = poses[i].0 - ear;
                let car = drive.traffic[i];
                let ray = delta.normalize_or_zero();
                // Positive radial listener speed approaches source. Positive source speed recedes.
                let doppler = (343. + drive.speed * forward.dot(ray))
                    / (343. + car.speed * poses[i].1.dot(ray));
                let pan = delta.dot(right) / (delta.length_squared() + 4.).sqrt();
                // Keep previous distant level, bringing up close passes inside 30 m.
                let proximity = (1. - delta.length_squared() / 900.).max(0.);
                let gain = (0.51 + 0.12 * proximity) / 0.63;
                encode(car.speed, levels[i] * scale * gain, pan, doppler)
            } else {
                0
            };
            self.0[i].store(word, Relaxed);
        }
    }
}

// One atomic message per car. No locks or allocation on audio thread.
fn encode(speed: f32, level: f32, pan: f32, doppler: f32) -> u32 {
    (speed * 14.4).round().clamp(0., 1023.) as u32
        | ((level * 127.).round() as u32) << 10
        | (((pan + 1.) * 63.).round() as u32) << 17
        | (((doppler - 1.) * 400. + 128.).round().clamp(0., 255.) as u32) << 24
}

struct Engine {
    phase: f32,
    pitch: f32,
    gear: usize,
    cut: f32,
    tone: f32,
    cylinders: f32,
    left: f32,
    right: f32,
}

impl Engine {
    fn new(id: usize) -> Self {
        Self {
            phase: (id as f32 * 0.618).fract(),
            pitch: 0.,
            gear: 0,
            cut: 0.,
            tone: ((id * 7) % 13) as f32 / 12.,
            cylinders: if id % 3 == 0 { 8. } else { 6. },
            left: 0.,
            right: 0.,
        }
    }

    fn mix(&mut self, word: u32, dt: f32, out: &mut [f32]) {
        let level = ((word >> 10) & 127) as f32 / 127.;
        if level == 0. && self.left + self.right < 0.00001 {
            self.pitch = 0.;
            return;
        }
        let pan = ((word >> 17) & 127) as f32 / 63. - 1.;
        let left = 0.63 * level * (1. - 0.85 * pan).sqrt();
        let right = 0.63 * level * (1. + 0.85 * pan).sqrt();
        let (gear, rev) = super::sound::engine_revs((word & 1023) as f32 * 0.25);
        let doppler = ((word >> 24) as f32 - 128.) / 400. + 1.;
        let pitch = rev * (59. + 8. * self.tone) * doppler;
        if self.pitch == 0. {
            self.pitch = pitch;
            self.cut = 0.;
        } else if level > 0. && gear != self.gear {
            self.cut = if gear > self.gear { 0.105 } else { 0.055 };
        }
        self.gear = gear;
        for frame in out.chunks_exact_mut(2) {
            if level == 0. && self.left + self.right < 0.00001 {
                self.pitch = 0.;
                break;
            }
            if level > 0. {
                self.pitch += (pitch - self.pitch) * (32. * dt);
            }
            let power = if self.cut > 0. { 0.32 } else { 1. };
            self.cut = (self.cut - dt).max(0.);
            self.left += (power * left - self.left) * (75. * dt);
            self.right += (power * right - self.right) * (75. * dt);

            // Phase spans 2 crank revolutions. Uneven cylinder strengths modulate
            // firing harmonics and add a lower exhaust note to each engine.
            self.phase = (self.phase + dt * self.pitch).fract();
            let fire = self.phase * self.cylinders;
            let bank = wave(fire * 0.5);
            let pulse = wave(fire) * (0.68 + 0.19 * wave(self.phase))
                + (0.13 + self.tone * 0.18) * wave(fire * 2. + 0.1)
                + 0.33 * bank
                + 0.16 * wave(self.phase * 2.);
            frame[0] += pulse * self.left;
            frame[1] += pulse * self.right;
        }
    }
}

// Parabolic sine approximation, periodic in turns.
fn wave(phase: f32) -> f32 {
    let x = phase.fract() * 2. - 1.;
    -4. * x * (1. - x.abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use drawnui_audio::Audio;

    fn scene() -> [(Vec3, Vec3); GRID] {
        let mut poses = [(Vec3::Z * 150., Vec3::NEG_Z); GRID];
        poses[0].0 = Vec3::ZERO;
        poses
    }

    #[test]
    fn parked_cheers_continue_without_motion() {
        let mut drive = drive::Drive::default();
        drive.speed = 0.;
        drive.progress = 25.;
        let traffic = Traffic::default();
        let mut mix = traffic.mixer(48000);
        let mut block = vec![0.; 96000];
        let mut poses = scene();
        poses[0] = (
            drive::point(25., 0., 0.),
            glam::Quat::from_rotation_y(drive::heading(25.)) * Vec3::NEG_Z,
        );
        traffic.update(&drive, &poses, false);
        for _ in 0..10 {
            block.fill(0.);
            mix(&mut block);
            let rms = (block.iter().map(|v| v * v).sum::<f32>() / block.len() as f32).sqrt();
            assert!(rms > 0.085 && rms < 0.18, "parked crowd RMS {rms}");
        }
    }

    #[test]
    fn passing_car_pans_fades_and_changes_pitch() {
        let mut drive = drive::Drive::default();
        drive.progress = super::super::tunnel::ENTRY as f64 + 140.;
        drive.speed = 20.;
        drive.traffic[1].speed = 45.;
        let traffic = Traffic::default();
        let audio = Audio::null(48000, 2);
        let _voice = audio.generator(
            drawnui_audio::Layout::Stereo,
            traffic.mixer(audio.sample_rate()),
        );
        let mut poses = scene();
        let mut sample = |x, z, silent| {
            poses[1].0 = Vec3::new(x, 0., z);
            traffic.update(&drive, &poses, silent);
            let data = audio.render(12000);
            let mut power = [0.; 2];
            for (i, s) in data[16000..].iter().enumerate() {
                power[i % 2] += s * s;
            }
            (power, traffic.0[1].load(Relaxed) >> 24)
        };
        let (far, approach) = sample(-3., 35., false);
        let (left, _) = sample(-3., 0., false);
        let (right, _) = sample(3., 0., false);
        let (_, recede) = sample(3., -35., false);
        assert!(approach > 128 && recede < 128);
        assert!(left[0] > left[1] * 3. && right[1] > right[0] * 3.);
        assert!(left[0] > far[0] * 10. && far[0] > 0.);
        assert_eq!(sample(3., 0., true).0, [0.; 2]);
        assert_eq!(sample(3., 110., false).0, [0.; 2]);
    }

    #[test]
    fn nearest_voices_keep_car_identity_and_shift_independently() {
        let mut drive = drive::Drive::default();
        drive.progress = super::super::tunnel::ENTRY as f64 + 140.;
        let mut poses = scene();
        for i in 1..GRID {
            poses[i].0.z = (GRID - i) as f32 * 3.;
            drive.traffic[i].speed = 12.;
        }
        let traffic = Traffic::default();
        traffic.update(&drive, &poses, false);
        for i in 0..GRID {
            assert_eq!(traffic.0[i].load(Relaxed) != 0, i >= GRID - NEAREST);
        }
        let mut a = Engine::new(GRID - 2);
        let mut b = Engine::new(GRID - 1);
        let mut out = [0.; 2048];
        for speed in [12., 14.] {
            drive.traffic[GRID - 2].speed = speed;
            traffic.update(&drive, &poses, false);
            a.mix(traffic.0[GRID - 2].load(Relaxed), 1. / 48000., &mut out);
            b.mix(traffic.0[GRID - 1].load(Relaxed), 1. / 48000., &mut out);
        }
        assert_eq!((a.gear, b.gear), (1, 0));
        assert!(a.cut > 0. && b.cut == 0.);
    }
}

// Grandstands are on driver's left. Use actual mesh spans, including wrap
// before start line, so cheering never follows repeating scenery into tunnel.
fn seating(progress: f64) -> (usize, f32) {
    let s = progress.rem_euclid(super::LAP as f64) as f32;
    let mut distance = 46.;
    let mut nearest = 0;
    for (id, (start, end)) in super::circuit::GRANDSTANDS.into_iter().enumerate() {
        let center = (start + end) as f32 * 0.5;
        let delta = (s - center).abs();
        let gap = delta.min(super::LAP - delta) - (end - start) as f32 * 0.5;
        if gap < distance {
            nearest = id;
            distance = gap.max(0.);
        }
    }
    let proximity = 1. - distance / 46.;
    (nearest, proximity * proximity * (3. - 2. * proximity))
}

// Upper seating reaches (-18, 6.7). Follow nearest occupied stretch, clamping
// to ends so voices approach and recede in listener space through bends.
fn stand_target(d: &drive::Drive, ear: Vec3, forward: Vec3) -> u32 {
    let (id, level) = seating(d.progress);
    if level == 0. {
        return 0;
    }
    let (start, end) = super::circuit::GRANDSTANDS[id];
    let center = (start + end) as f32 * 0.5;
    let offset = ((d.progress - center as f64 + super::LAP as f64 * 0.5)
        .rem_euclid(super::LAP as f64)
        - super::LAP as f64 * 0.5) as f32;
    let s = (center + offset).clamp(start as f32 + 3., end as f32 - 3.);
    let delta = drive::point(s, -17., 6.7) - ear;
    let level = level * (1. + 0.42 * (1. - d.speed / 18.).clamp(0., 1.));
    crowd_word(
        level,
        delta.dot(forward.cross(Vec3::Y)),
        delta.dot(forward),
    )
}

// Coherent snapshot: gain, right and forward in eighths of a metre.
fn crowd_word(level: f32, x: f32, z: f32) -> u32 {
    let coordinate = |v: f32| (v * 8. + 512.).round().clamp(0., 1023.) as u32;
    (level * 128.).round() as u32 | coordinate(x) << 11 | coordinate(z) << 21
}

// Continuous stadium recording in planar stereo at 16000 Hz.
const STANDS: &[u8] = include_bytes!("audio/stands.pcm");

struct Scenery {
    upper: drawnui_audio::Spatializer,
    stands: f32,
    seats: f64,
}

pub(super) fn recorded(data: &[u8], cursor: f64) -> f32 {
    let i = cursor as usize;
    let pcm =
        |index: usize| i16::from_le_bytes([data[index * 2], data[index * 2 + 1]]) as f32 / 32768.;
    let v = pcm(i);
    v + cursor.fract() as f32 * (pcm((i + 1) % (data.len() / 2)) - v)
}

pub(super) fn gulls(audio: &drawnui_audio::Audio) -> drawnui_audio::SpatialGenerator {
    let calls = include_bytes!("audio/gulls.pcm");
    let mut cursor = 0.;
    let step = 22050. / audio.sample_rate() as f64;
    let source = audio.spatial_generator([0., 10., 150.], 34., move |out| {
        for sample in out {
            *sample = recorded(calls, cursor);
            cursor = (cursor + step) % (calls.len() / 2) as f64;
        }
    });
    source.set_volume(0.);
    source
}

impl Scenery {
    fn new(rate: u32) -> Self {
        Self {
            upper: drawnui_audio::Spatializer::new(rate, 15.),
            stands: 0.,
            seats: 0.,
        }
    }

    fn mix(&mut self, target: u32, dt: f32, out: &mut [f32]) {
        let stands = 1.15 * (target & 255) as f32 / 128.;
        if stands > 0. {
            let coord = |v: u32| ((v & 1023) as f32 - 512.) / 8.;
            // Listener sits 1.2 m above road.
            self.upper
                .set_position([coord(target >> 11), 5.5, coord(target >> 21)]);
        }
        let step = 16000. * f64::from(dt);
        let (left, right) = STANDS.split_at(STANDS.len() / 2);
        let seats = (left.len() / 2) as f64;
        let frames = out.len() / 2;
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            if stands == 0. && self.stands < 0.0001 {
                self.seats = (self.seats + step * (frames - i) as f64) % seats;
                break;
            }
            self.stands += (stands - self.stands) * (65. * dt);
            let l = recorded(left, self.seats);
            let r = recorded(right, self.seats);
            let direct = self.upper.process(0.60 * (l + r));
            // Preserve some stereo applause around projected voices.
            frame[0] += self.stands * (0.78 * direct[0] + 0.23 * l);
            frame[1] += self.stands * (0.78 * direct[1] + 0.23 * r);
            self.seats = (self.seats + step) % seats;
        }
    }
}

#[test]
fn cheers_follow_seating_and_fade_at_lap_boundary() {
    let crowd_level = |s| seating(s).1;
    for (i, (start, end)) in super::circuit::GRANDSTANDS.into_iter().enumerate() {
        assert_eq!(seating((start + end) as f64 * 0.5), (i, 1.));
    }
    assert_eq!(crowd_level(40.), 1.);
    assert!(crowd_level(-12.) > 0.5);
    assert_eq!(crowd_level(-12.), crowd_level(super::LAP as f64 - 12.));
    assert_eq!(crowd_level(1152.), 0.);
    assert_eq!(crowd_level(820.), 1.);
    assert_eq!(crowd_level(2056.), 0.);
    assert_eq!(crowd_level(185.), 0.);
}

#[cfg(test)]
#[test]
fn stand_direction_and_distance_follow_listener() {
    let power = |x: f32, facing: f32| {
        let mut block = vec![0.; 48000];
        Scenery::new(48000).mix(crowd_word(1., x * facing, 0.), 1. / 48000., &mut block);
        let mut energy = [0.; 2];
        for (i, v) in block.iter().enumerate() {
            energy[i % 2] += v * v;
        }
        energy
    };
    let near = power(-13., 1.);
    let far = power(-21., 1.);
    let reversed = power(-13., -1.);
    assert!(near[0] > near[1] && reversed[1] > reversed[0]);
    assert!(near.iter().sum::<f32>() > far.iter().sum::<f32>());
}

#[cfg(test)]
#[test]
fn ambience_keeps_quiet_sections_audible_and_leaves_headroom() {
    fn level(samples: &[f32]) -> f32 {
        assert!(samples.iter().all(|s| s.abs() < 0.5));
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    let mut block = vec![0.; 2 * 48000 * 5];
    let mut crowd = Scenery::new(48000);
    for _ in 0..5 {
        block.fill(0.);
        crowd.mix(crowd_word(1., -17., 0.), 1. / 48000., &mut block);
        let rms = level(&block);
        assert!((0.045..0.11).contains(&rms), "crowd RMS {rms}");
    }

    let audio = drawnui_audio::Audio::null(48000, 2);
    let calls = gulls(&audio);
    calls.set_volume(1.);
    calls.set_position([23., 10., 0.]);
    let near = level(&audio.render(20 * 48000));
    calls.set_position([23., 10., 70.]);
    let far = level(&audio.render(20 * 48000));
    assert!((0.020..0.035).contains(&near));
    assert!(far > 0.009 && far < near);
}
