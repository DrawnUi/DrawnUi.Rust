//! Shared Coast sound. Only driving targets cross into drawnui-audio's callback.
use super::{drive, traffic_sound::recorded, tunnel};

const BODY: &[u8] = include_bytes!("audio/body.pcm");
const BARRIER: &[u8] = include_bytes!("audio/barrier.pcm");
const SCRAPE: &[u8] = include_bytes!("audio/scrape.pcm");
const TIRES: &[u8] = include_bytes!("audio/tires.pcm");
const BACKFIRES: [&[u8]; 3] = [
    include_bytes!("audio/afterfire0.pcm"),
    include_bytes!("audio/afterfire1.pcm"),
    include_bytes!("audio/afterfire2.pcm"),
];
use drawnui_audio::{Audio, AudioGenerator, Layout};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
};

pub(super) struct Sound {
    pub audio: Audio,
    pub gulls: drawnui_audio::SpatialGenerator,
    _voice: AudioGenerator,
    pub traffic: super::traffic_sound::Traffic,
    target: Arc<AtomicU32>,
    ignition: Arc<AtomicBool>,
    impact: Arc<AtomicU32>,
    friction: Arc<AtomicU32>,
    valve: Arc<AtomicU32>,
}

impl Sound {
    pub fn open() -> Option<Self> {
        match Audio::open() {
            Ok(audio) => Some(Self::new(audio)),
            Err(e) => {
                eprintln!("Coast audio unavailable: {e}");
                None
            }
        }
    }

    fn new(audio: Audio) -> Self {
        let target = Arc::new(AtomicU32::new(0));
        let input = target.clone();
        let ignition = Arc::new(AtomicBool::new(false));
        let trigger = ignition.clone();
        let impact = Arc::new(AtomicU32::new(0));
        let friction = Arc::new(AtomicU32::new(0));
        let valve = Arc::new(AtomicU32::new(0));
        let release = valve.clone();
        let hit = impact.clone();
        let sliding = friction.clone();
        let mut motor = Motor::new(audio.sample_rate());
        let traffic = super::traffic_sound::Traffic::default();
        let mut rivals = traffic.mixer(audio.sample_rate());
        let mut mono = [0.; 512];
        let voice = audio.generator(Layout::Stereo, move |out| {
            if trigger.swap(false, Relaxed) {
                motor.pop_age = 0.;
                motor.burst = (motor.burst + 1) % BACKFIRES.len();
            }
            let event = hit.swap(0, Relaxed);
            if event != 0 {
                motor.hit_age = 0.;
                motor.wall = event & 1 != 0;
                motor.force = ((event >> 1) as f32 / 1800.).min(1.).sqrt();
            }
            let strength = release.swap(0, Relaxed);
            if strength > 0 {
                motor.valve_gain = strength as f32 / 65535.;
                motor.valve_burst = (motor.valve_burst + 1) % BACKFIRES.len();
                motor.valve_age = 0.;
            }
            let friction = sliding.load(Relaxed);
            motor.slip = (friction & 4095) as f32 / 4095.;
            motor.skid = ((friction >> 12) & 4095) as f32 / 4095.;
            motor.surface_target = (friction >> 24) as i8 as f32 / 127.;
            rivals(out);
            let word = input.load(Relaxed);
            for block in out.chunks_mut(2 * mono.len()) {
                let start = motor.squeal;
                motor.fill(word, &mut mono[..block.len() / 2]);
                // Make room for tire transients without stepping gain at buffer edges.
                let increment = (motor.squeal - start) / (block.len() / 2) as f32;
                let mut envelope = start;
                for (frame, driver) in block.chunks_exact_mut(2).zip(mono.iter()) {
                    envelope += increment;
                    let traffic_gain = 1. - 0.25 * envelope;
                    // Linked stereo knee keeps pass direction intact during impacts.
                    let l = frame[0] * traffic_gain + driver;
                    let r = frame[1] * traffic_gain + driver;
                    let peak = l.abs().max(r.abs());
                    let gain = if peak > 0.70 {
                        let over = peak - 0.70;
                        (0.70 + over / (1. + 5. * over)) / peak
                    } else {
                        1.
                    };
                    frame[0] = l * gain;
                    frame[1] = r * gain;
                }
            }
        });
        Self {
            gulls: super::traffic_sound::gulls(&audio),
            traffic,
            audio,
            _voice: voice,
            target,
            ignition,
            impact,
            friction,
            valve,
        }
    }

    pub fn contact(&self, contacts: &drive::Contacts, silent: bool) {
        if silent {
            self.valve.store(0, Relaxed);
            self.impact.store(0, Relaxed);
            self.friction.store(0, Relaxed);
        } else {
            if contacts.hit > 0. {
                let event = ((contacts.hit * 100.) as u32) << 1 | u32::from(contacts.wall);
                self.impact.fetch_max(event, Relaxed);
            }
            let level = |x: f32| (x.clamp(0., 1.) * 65535.).round() as u32;
            // Latch pressure-release edges across video frames until mixer consumes them.
            if contacts.abs_pulse > 0. {
                self.valve.fetch_max(level(contacts.abs_pulse), Relaxed);
            }
            // Keep surface and slip coherent in one 32-bit callback snapshot.
            let surface = (contacts.tire_surface * 127.).round() as i8 as u32;
            self.friction.store(
                (level(contacts.scrape) >> 4) | ((level(contacts.skid) >> 4) << 12) | (surface << 24),
                Relaxed,
            );
        }
    }

    pub fn update(&self, speed: f32, load: f32, distance: f32, silent: bool, ignite: bool) {
        // One coherent snapshot: cm/s, pedal position, tunnel depth and output state.
        let word = (speed * 100.).round() as u32
            | ((load * 255.) as u32) << 13
            | ((tunnel::enclosure(distance) * 31.) as u32) << 21
            | (u32::from(!silent) << 31);
        self.target.store(word, Relaxed);
        // Keep short presses until consumed, even if several video frames pass.
        if silent || ignite {
            self.ignition.store(!silent, Relaxed);
        }
    }
}

// Audio ratios only. Preserve idle, HUD shift points and gears 4–6.
pub(super) fn engine_revs(kmh: f32) -> (usize, f32) {
    let (gear, rev) = drive::continuous_revs(kmh);
    let pitch = match gear {
        0 => 0.11 + (rev - 0.11) * 0.68,
        1 => rev * 0.79,
        2 => rev * 0.89,
        _ => rev,
    };
    (gear, pitch)
}

struct Motor {
    dt: f32,
    cycle: f32,
    pop_age: f64,
    burst: usize,
    grinding: f64,
    hit_age: f64,
    wall: bool,
    force: f32,
    slip: f32,
    scrape: f32,
    skid: f32,
    squeal: f32,
    tire_cursor: f64,
    surface_target: f32,
    surface: f32,
    tread: f32,
    valve_age: f32,
    valve_gain: f32,
    valve_burst: usize,
    rev: f32,
    gear: usize,
    cut: f32,
    downshift: bool,
    engagement: f32,
    load: f32,
    gain: f32,
    seed: u32,
    rumble: f32,
    hiss: f32,
    exhaust: f32,
    dc: f32,
    echo: Vec<f32>,
    cursor: usize,
}

impl Motor {
    fn new(rate: u32) -> Self {
        Self {
            dt: 1. / rate as f32,
            cycle: 0.,
            pop_age: f64::INFINITY,
            burst: BACKFIRES.len() - 1,
            grinding: 0.,
            hit_age: f64::INFINITY,
            wall: false,
            force: 0.,
            slip: 0.,
            scrape: 0.,
            skid: 0.,
            squeal: 0.,
            tire_cursor: 0.,
            surface_target: 0.,
            surface: 0.,
            tread: 0.,
            valve_age: f32::INFINITY,
            valve_gain: 0.,
            valve_burst: BACKFIRES.len() - 1,
            rev: 0.,
            gear: 0,
            cut: 0.,
            downshift: false,
            engagement: 0.,
            load: 0.,
            gain: 0.,
            seed: 4567,
            rumble: 0.,
            hiss: 0.,
            exhaust: 0.,
            dc: 0.,
            echo: vec![0.; (rate as usize * 73 / 1000).max(1)],
            cursor: 0,
        }
    }

    fn fill(&mut self, word: u32, out: &mut [f32]) {
        let speed = (word & 8191) as f32 / 100.;
        let pedal = ((word >> 13) & 255) as f32 / 255.;
        let tunnel = ((word >> 21) & 31) as f32 / 31.;
        let gain = (word >> 31) as f32;
        if gain == 0. {
            self.pop_age = f64::INFINITY;
            self.hit_age = f64::INFINITY;
            self.valve_age = f32::INFINITY;
            self.scrape = 0.;
            self.squeal = 0.;
            self.skid = 0.;
        }
        if gain == 0. && self.gain < 0.0001 {
            out.fill(0.);
            return;
        }
        let (gear, rev) = engine_revs(speed * 3.6);
        if self.rev == 0. || self.gain == 0. {
            self.rev = rev;
            self.surface = self.surface_target;
            self.cut = 0.;
            self.engagement = 0.;
        } else if gear != self.gear {
            self.downshift = gear < self.gear;
            self.cut = if self.downshift {
                0.105
            } else {
                [0., 0.155, 0.14, 0.125, 0.115, 0.115][gear]
            };
        }
        self.gear = gear;
        let dt = self.dt;
        for sample in out {
            if gain == 0. && self.gain < 0.0001 {
                self.gain = 0.;
                *sample = 0.;
                continue;
            }
            self.gain += (gain - self.gain) * (120. * dt);
            // Rev match on downshifts. Let unloaded revs dip slightly before
            // clutch catches on upshifts. Keep cylinder phase continuous.
            let mut demand = pedal;
            let mut target = rev;
            if self.cut > 0. {
                if self.downshift {
                    let u = self.cut / 0.105;
                    let blip = 4. * u * (1. - u);
                    demand = 0.86 * blip;
                    target = (rev + 0.085 * blip).min(1.);
                } else {
                    demand = 0.;
                    target -= 0.045;
                }
                self.cut = (self.cut - dt).max(0.);
                if self.cut == 0. {
                    self.engagement = if self.downshift { 0.32 } else { pedal };
                }
            }
            self.engagement *= 1. - 13. * dt;
            self.load += (demand - self.load) * (65. * dt);
            self.rev += (target - self.rev) * (32. * dt);

            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            let noise = self.seed as i32 as f32 / i32::MAX as f32;
            self.rumble += (noise - self.rumble) * (950. * dt);
            self.hiss += (noise - self.hiss) * (7000. * dt);

            // Cross-plane V8: 8 firings per 2 crank turns at 825 to 7500 rpm.
            // Unequal bank lengths stagger exhaust arrivals. Narrower pressure
            // pulses under load bring out upper harmonics without resetting phase.
            self.cycle += dt * self.rev * 500. * (1. + 0.055 * self.rumble);
            if self.cycle >= 8. {
                self.cycle -= 8.;
            }
            let bank = self.cycle as usize;
            let delay = [0.22, 0.48, 0.46, 0.24, 0.47, 0.25, 0.20, 0.48][bank];
            let weight = [1., 0.64, 0.77, 0.92, 0.68, 0.96, 0.84, 0.71][bank];
            // Taper both ends so bank changes have continuous value and slope.
            let phase = self.cycle.fract();
            let edge = (phase.min(1. - phase) * 8.).min(1.);
            let window = edge * edge * (3. - 2. * edge);
            let x = (phase - delay) * (6. + 5. * self.load);
            let pulse = window * weight * (1. - x * x) / (1. + x * x).powi(2);
            // Short lower bank accent as torque returns through drivetrain.
            let catch = if self.engagement > 0.001 {
                self.engagement * (self.cycle * std::f32::consts::FRAC_PI_2).sin() * 0.38
            } else {
                0.
            };
            let drive = catch
                + pulse * (0.52 + self.load * 1.35 + self.rev * 0.26) * (1. + self.rumble * 0.9);
            self.exhaust += (drive - self.exhaust) * ((3500. + 7800. * self.load) * dt).min(1.);
            self.dc += (self.exhaust - self.dc) * (140. * dt);
            // Leave room for passing cars without attenuating impacts and afterfire.
            let mut dry = 0.44 * (self.exhaust - self.dc + self.rumble * (0.16 + self.load * 0.42));
            self.scrape += (self.slip - self.scrape) * (55. * dt);
            // Keep friction continuous across physics steps. Contact speed changes
            // abrasion rate. Only ignition and collision edges restart one-shots.
            let step = 22050. * f64::from(dt);
            self.surface += (self.surface_target - self.surface) * (45. * dt);
            let response = if self.skid > self.squeal { 74. } else { 8. };
            self.squeal += (self.skid - self.squeal) * (response * dt);
            if self.squeal > 0.0001 {
                // Leave room for pump chatter while brake pressure cycles.
                let valve = (1. - self.valve_age * 7.).max(0.);
                // Water displaces rubber squeal with a broad swish. Packed
                // snow has slower grainy friction, with no dry tire recording.
                let water = self.surface.max(0.);
                let snow = (-self.surface).max(0.);
                let rubber = recorded(TIRES, self.tire_cursor) * (1. - self.surface.abs());
                self.tread += (noise - self.tread) * ((95. + 3. * speed) * dt);
                let wash = (self.hiss - self.rumble) * (0.56 + 0.005 * speed);
                let grains = (self.rumble - self.tread + 0.10 * self.hiss)
                    * (0.62 + 12. * self.tread.abs()).min(2.3);
                let contact = rubber + water * wash + snow * grains;
                dry += (0.86 - 0.48 * valve) * self.squeal * contact;
                let pitch = 0.78 + 0.0035 * speed + 0.09 * self.squeal;
                self.tire_cursor =
                    (self.tire_cursor + step * f64::from(pitch)) % (TIRES.len() / 2) as f64;
            }
            if self.valve_age < 0.078 {
                // Short, muffled pressure burst. Stretch only the initial transient
                // of each recording, without the exhaust tail or ignition trigger.
                let t = self.valve_age;
                let clip = BACKFIRES[self.valve_burst];
                let rate = [0.52, 0.48, 0.55][self.valve_burst];
                let cursor = 22050. * (0.004 + f64::from(t) * rate);
                let attack = (t * 350.).min(1.);
                let decay = ((0.078 - t) * 26.).min(1.);
                let pressure = recorded(clip, cursor);
                let body = 0.72 * pressure + 0.28 * recorded(clip, cursor + 5.);
                dry += self.valve_gain * attack * decay * (1.35 * body + 0.22 * self.rumble);
                self.valve_age += dt;
            }
            if self.scrape > 0.0001 {
                dry += self.scrape * recorded(SCRAPE, self.grinding);
                self.grinding = (self.grinding + step * (0.72 + 0.35 * f64::from(self.scrape)))
                    % (SCRAPE.len() / 2) as f64;
            }
            let contact = if self.wall { BARRIER } else { BODY };
            if self.hit_age < (contact.len() / 2) as f64 {
                // +6 dB before saturation for body and barrier hits only.
                dry += 2. * self.force * recorded(contact, self.hit_age);
                self.hit_age += step * (1.06 - 0.14 * f64::from(self.force));
            }
            let backfire = BACKFIRES[self.burst];
            if self.pop_age < (backfire.len() / 2) as f64 {
                dry += 1.45 * recorded(backfire, self.pop_age);
                self.pop_age += step;
            }
            let reflected = self.echo[self.cursor];
            self.echo[self.cursor] = dry + reflected * 0.46 * tunnel;
            self.cursor = (self.cursor + 1) % self.echo.len();
            let road = (0.38 * self.rumble + 0.12 * self.hiss) * (speed / 69.).powi(2);
            let mix = dry + reflected * tunnel * 0.52 + road;
            *sample = self.gain * mix / (1. + mix.abs());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        assert!(samples.iter().all(|x| x.abs() < 1.));
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn abs_release_is_latched_once_and_cleared_by_mute() {
        let mut d = drive::Drive::default();
        let pump = Sound::new(Audio::null(48000, 2));
        let control = Sound::new(Audio::null(48000, 2));
        for sound in [&pump, &control] {
            sound.update(38., 0., 800., false, false);
            sound.audio.render(4800);
        }
        d.contacts.abs_pulse = 0.9;
        pump.contact(&d.contacts, false);
        d.contacts.abs_pulse = 0.;
        pump.contact(&d.contacts, false);
        let delta = |frames| {
            let mut mixed = pump.audio.render(frames);
            for (sample, base) in mixed.iter_mut().zip(control.audio.render(frames)) {
                *sample -= base;
            }
            rms(&mixed)
        };
        assert!(delta(4800) > 0.01);
        assert_eq!(delta(4800), 0.);
        d.contacts.abs_pulse = 1.;
        pump.contact(&d.contacts, false);
        pump.contact(&d.contacts, true);
        assert_eq!(delta(4800), 0.);
    }

    #[test]
    fn abs_pulse_cuts_through_hard_braking() {
        let mut contacts = drive::Contacts::default();
        contacts.skid = 0.84;
        let pump = Sound::new(Audio::null(48000, 2));
        let control = Sound::new(Audio::null(48000, 2));
        for sound in [&pump, &control] {
            sound.update(38., 0., 800., false, false);
            sound.contact(&contacts, false);
            sound.audio.render(12000);
        }
        contacts.abs_pulse = 0.75;
        pump.contact(&contacts, false);
        let mixed = pump.audio.render(1440);
        let base = control.audio.render(1440);
        let delta: Vec<_> = mixed.iter().zip(&base).map(|(a, b)| a - b).collect();
        assert!(rms(&mixed) > 0.);
        assert!(rms(&delta) > 0.04);
    }

    #[test]
    fn impacts_with_traffic_keep_stereo_headroom() {
        use glam::Vec3;
        let sound = Sound::new(Audio::null(48000, 2));
        let mut drive = drive::Drive::default();
        let mut poses = [(Vec3::ZERO, Vec3::NEG_Z); super::super::GRID];
        for (i, pose) in poses.iter_mut().enumerate().skip(1) {
            pose.0 = Vec3::new(2.5, 0., i as f32 * 2.);
        }
        drive.contacts.hit = 24.;
        sound.traffic.update(&drive, &poses, false);
        sound.contact(&drive.contacts, false);
        sound.update(40., 1., 40., false, true);
        let peak = sound
            .audio
            .render(12000)
            .iter()
            .fold(0_f32, |p, x| p.max(x.abs()));
        assert!(peak > 0.7 && peak < 0.90, "{peak}");
    }

    #[test]
    fn steady_motor_is_independent_of_buffer_size() {
        let sound = Sound::new(Audio::null(48000, 2));
        sound.update(39., 0.4, 800., false, false);
        let word = sound.target.load(Relaxed);
        let mut full = vec![0.; 48000];
        Motor::new(48000).fill(word, &mut full);
        let mut split = vec![0.; full.len()];
        let mut motor = Motor::new(48000);
        for block in split.chunks_mut(512) {
            motor.fill(word, block);
        }
        assert_eq!(full, split);
    }

    #[test]
    fn skid_mix_changes_with_surface() {
        let render = |surface, skid| {
            let sound = Sound::new(Audio::null(48000, 2));
            let mut contact = drive::Contacts::default();
            contact.skid = skid;
            contact.tire_surface = surface;
            sound.contact(&contact, false);
            sound.update(38., 0., 800., false, false);
            sound.audio.render(12000)
        };
        let base = render(0., 0.);
        assert_eq!(base, render(-1., 0.));
        let dry = render(0., 1.);
        let wet = render(0.6, 1.);
        let rain = render(1., 1.);
        let snow = render(-1., 1.);
        for (a, b) in [(&dry, &wet), (&wet, &rain), (&rain, &snow), (&snow, &base)] {
            let diff: Vec<_> = a.iter().zip(b).map(|(x, y)| x - y).collect();
            assert!(rms(&diff) > 0.025);
        }
    }

    #[test]
    fn abs_bursts_rotate_and_decay_at_device_rates() {
        for rate in [22050, 44100, 48000] {
            let sound = Sound::new(Audio::null(rate, 2));
            let control = Sound::new(Audio::null(rate, 2));
            let mut contacts = drive::Contacts::default();
            contacts.abs_pulse = 1.;
            for s in [&sound, &control] {
                s.update(38., 0., 800., false, false);
                s.audio.render(4096);
            }
            for _ in 0..3 {
                sound.contact(&contacts, false);
                let frames = rate as usize / 10;
                let pump = sound.audio.render(frames);
                let base = control.audio.render(frames);
                let diff: Vec<_> = pump.iter().zip(base).map(|(a, b)| a - b).collect();
                assert!(rms(&diff) > 0.04);
                assert_eq!(rms(&diff[frames * 17 / 10..]), 0.);
            }
        }
    }

    #[test]
    fn squeal_sustains_then_releases() {
        let sound = Sound::new(Audio::null(48000, 2));
        sound.update(38., 0., 800., false, false);
        let baseline = rms(&sound.audio.render(24000));
        let mut contact = drive::Contacts::default();
        contact.skid = 1.;
        sound.contact(&contact, false);
        for _ in 0..4 {
            assert!(rms(&sound.audio.render(24000)) > 1.6 * baseline);
        }
        contact.skid = 0.;
        sound.contact(&contact, false);
        sound.audio.render(24000);
        assert!(rms(&sound.audio.render(24000)) < 1.2 * baseline);
    }

    #[test]
    fn crashes_decay_and_scrapes_follow_contact() {
        let audio = Sound::new(Audio::null(48000, 2));
        audio.update(30., 0., 800., false, false);
        let mut contact = drive::Contacts::default();
        let baseline = rms(&audio.audio.render(24000));
        contact.hit = 18.;
        audio.contact(&contact, false);
        assert!(rms(&audio.audio.render(3000)) > 2. * baseline);
        audio.audio.render(32000);
        assert!(rms(&audio.audio.render(4800)) < 1.2 * baseline);
        contact.hit = 0.;
        contact.scrape = 1.;
        audio.contact(&contact, false);
        assert!(rms(&audio.audio.render(12000)) > 1.4 * baseline);
        audio.contact(&contact, true);
        audio.update(30., 0., 800., true, false);
        audio.audio.render(9600);
        assert_eq!(rms(&audio.audio.render(4800)), 0.);
    }

    #[test]
    fn ignition_survives_frame_updates_and_fires_once() {
        let control = Sound::new(Audio::null(48000, 2));
        let pipes = Sound::new(Audio::null(48000, 2));
        for sound in [&control, &pipes] {
            sound.update(30., 0., 800., false, false);
            sound.audio.render(4800);
        }
        pipes.update(30., 1., 800., false, true);
        for sound in [&control, &pipes] {
            sound.update(30., 1., 800., false, false);
        }
        let normal = control.audio.render(12000);
        let burst = pipes.audio.render(12000);
        assert!(rms(&burst[..1800]) > rms(&normal[..1800]) * 1.3);
        assert_eq!(normal[18000..], burst[18000..]);
        pipes.update(30., 1., 800., true, true);
        assert!(!pipes.ignition.load(Relaxed));
    }

    #[test]
    fn pedal_coast_pause_and_resume() {
        for rate in [44100, 48000] {
            let sound = Sound::new(Audio::null(rate, 2));
            let measure = |load, muted| {
                sound.update(35., load, 800., muted, false);
                let block = sound.audio.render(rate as usize / 2);
                rms(&block[block.len() / 2..])
            };
            let coast = measure(0., false);
            let gas = measure(1., false);
            assert!(coast > 0.02 && gas > coast * 1.5, "{coast} {gas}");
            assert_eq!(measure(1., true), 0.);
            assert!((measure(1., false) - gas).abs() < 0.01);
        }
    }

    #[test]
    fn upshift_cuts_load_and_drops_pitch() {
        let mut motor = Motor::new(48000);
        let sound = Sound::new(Audio::null(48000, 2));
        let mut out = [0.; 4800];
        for speed in [46., 47.] {
            sound.update(speed / 3.6, 1., 0., false, false);
            motor.fill(sound.target.load(Relaxed), &mut out);
            if speed == 46. {
                assert!((0.65..0.70).contains(&motor.rev) && motor.load > 0.95);
            } else {
                assert!(motor.rev < 0.6 && motor.load < 0.05);
            }
        }
        motor.fill(sound.target.load(Relaxed), &mut out);
        // 155 ms cut plus 55 ms of clutch engagement.
        motor.fill(sound.target.load(Relaxed), &mut out[..480]);
        assert!(motor.load > 0.95);
        assert!(motor.engagement > 0.4);
        sound.update(46. / 3.6, 0., 0., false, false);
        motor.fill(sound.target.load(Relaxed), &mut out[..3000]);
        assert!(motor.rev > 0.65 && motor.load > 0.6);
    }

    #[test]
    fn lower_gears_drop_in_pitch_with_each_shift() {
        assert_eq!(engine_revs(0.), drive::continuous_revs(0.));
        for limit in [46., 85., 126., 167., 211.] {
            let (gear, before) = engine_revs(limit);
            let (next, after) = engine_revs(limit + 1.);
            assert_eq!(next, gear + 1);
            assert!(after < before - 0.06);
            if gear < 3 {
                assert!(before < drive::continuous_revs(limit).1);
            } else {
                assert_eq!(before, drive::continuous_revs(limit).1);
            }
        }
        assert_eq!(engine_revs(240.), drive::continuous_revs(240.));
    }
}
