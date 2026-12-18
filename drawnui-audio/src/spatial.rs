//! Listener-relative binaural rendering. Diffuse-field KEMAR measurements by
//! Bill Gardner and Keith Martin, copyright 1994 MIT Media Laboratory.
//! https://sound.media.mit.edu/resources/KEMAR.html

use super::{Audio, AudioGenerator, F32, Layout};
use std::sync::Arc;

// Each entry contains a right/up/forward unit vector (3 little-endian f32s)
// then 128 stereo i16 impulse frames at 44100 Hz. Mirror for left hemisphere.
const DATA: &[u8] = include_bytes!("kemar.bin");
const STRIDE: usize = 12 + 128 * 4;

struct Source {
    position: [F32; 3],
    volume: F32,
}

/// Moving mono source. Keep handle alive while playing. Dropping it stops playback.
pub struct SpatialGenerator {
    state: Arc<Source>,
    _voice: AudioGenerator,
}

impl SpatialGenerator {
    /// Listener-relative [right, up, forward], in same units as reference distance.
    pub fn set_position(&self, position: [f32; 3]) {
        if position.iter().all(|v| v.is_finite()) {
            for (axis, value) in self.state.position.iter().zip(position) {
                axis.set(value);
            }
        }
    }

    /// Linear gain before distance attenuation. Changes fade over 10 ms.
    pub fn set_volume(&self, volume: f32) {
        if volume.is_finite() {
            self.state.volume.set(volume.max(0.));
        }
    }
}

impl Audio {
    /// Generate mono at output rate and position in stereo using measured ear responses.
    /// Coordinates are listener-relative [right, up, forward]. Beyond reference distance,
    /// doubling distance halves amplitude. Headphones provide clearest elevation cues.
    /// Same callback restrictions as [Audio::generator] apply.
    pub fn spatial_generator(
        &self,
        position: [f32; 3],
        reference_distance: f32,
        mut fill: impl FnMut(&mut [f32]) + Send + 'static,
    ) -> SpatialGenerator {
        let state = Arc::new(Source {
            position: position.map(F32::new),
            volume: F32::new(1.),
        });
        let input = state.clone();
        let mut filter = Spatializer::new(self.sample_rate(), reference_distance);
        let voice = self.generator(Layout::Stereo, move |out| {
            filter.set_position(std::array::from_fn(|i| input.position[i].get()));
            filter.set_volume(input.volume.get());
            let n = out.len() / 2;
            // Mono occupies upper half, so stereo writes never overwrite unread input.
            fill(&mut out[n..]);
            for i in 0..n {
                let stereo = filter.process(out[n + i]);
                out[2 * i..2 * i + 2].copy_from_slice(&stereo);
            }
        });
        SpatialGenerator {
            state,
            _voice: voice,
        }
    }
}

/// Stateful mono to stereo filter for use inside custom mixers. Use 1 per emitter.
/// Construction allocates history and filter storage. Updates and processing do not allocate.
pub struct Spatializer {
    rate: f32,
    reference: f32,
    history: Vec<f32>,
    cursor: usize,
    taps: Vec<[f32; 2]>,
    target: Vec<[f32; 2]>,
    prior: Option<(usize, bool)>,
    fade: usize,
    distance_gain: f32,
    volume: f32,
    gain: f32,
    gain_steps: usize,
}

impl Spatializer {
    /// Construct outside callback. Initial direction is straight ahead at full gain.
    pub fn new(sample_rate: u32, reference_distance: f32) -> Self {
        let rate = sample_rate.clamp(8000, 384000) as f32;
        let n = (128. * rate / 44100.).ceil() as usize;
        let mut s = Self {
            rate,
            reference: if reference_distance.is_finite() && reference_distance > 0. {
                reference_distance
            } else {
                1.
            },
            history: vec![0.; 2 * n],
            cursor: 0,
            taps: vec![[0.; 2]; n],
            target: vec![[0.; 2]; n],
            prior: None,
            fade: 0,
            distance_gain: 1.,
            volume: 1.,
            gain: 0.,
            gain_steps: 0,
        };
        s.set_position([0.; 3]);
        s
    }

    /// Set [right, up, forward] once per audio block. Translate and rotate world
    /// coordinates into listener space before calling. At origin, use front response.
    pub fn set_position(&mut self, [x, y, z]: [f32; 3]) {
        let distance = (x * x + y * y + z * z).sqrt();
        if !distance.is_finite() {
            return;
        }
        let gain = self.reference / distance.max(self.reference);
        if gain != self.distance_gain {
            self.distance_gain = gain;
            self.gain_steps = self.ramp();
        }
        let dir = if distance > 0. {
            [x.abs() / distance, y / distance, z / distance]
        } else {
            [0., 0., 1.]
        };
        let mut best = (0, -2.);
        for (i, entry) in DATA.chunks_exact(STRIDE).enumerate() {
            let axis = |k: usize| f32::from_le_bytes(entry[k..k + 4].try_into().unwrap());
            let dot = axis(0) * dir[0] + axis(4) * dir[1] + axis(8) * dir[2];
            if dot > best.1 {
                best = (i, dot);
            }
        }
        let key = (best.0, x < 0.);
        if self.prior == Some(key) {
            return;
        }
        let data = &DATA[key.0 * STRIDE + 12..][..512];
        let step = 44100. / self.rate;
        for (i, tap) in self.target.iter_mut().enumerate() {
            let t = i as f32 * step;
            for (ear, v) in tap.iter_mut().enumerate() {
                let read = |frame: usize| {
                    if frame >= 128 {
                        return 0.;
                    }
                    let j = 4 * frame + 2 * (ear ^ usize::from(key.1));
                    i16::from_le_bytes([data[j], data[j + 1]]) as f32 / 32768.
                };
                let a = read(t as usize);
                *v = step * (a + (read(t as usize + 1) - a) * t.fract());
            }
        }
        if self.gain == 0. || self.prior.is_none() {
            self.taps.copy_from_slice(&self.target);
            self.fade = 0;
        } else {
            self.fade = self.ramp();
        }
        self.prior = Some(key);
    }

    fn ramp(&self) -> usize {
        (self.rate * 0.010) as usize
    }

    /// Set linear source gain, independent of distance.
    pub fn set_volume(&mut self, volume: f32) {
        if volume.is_finite() && volume.max(0.) != self.volume {
            self.volume = volume.max(0.);
            self.gain_steps = self.ramp();
        }
    }

    /// Render 1 mono input sample into [left, right].
    pub fn process(&mut self, mono: f32) -> [f32; 2] {
        let n = self.taps.len();
        self.cursor = if self.cursor == 0 {
            n - 1
        } else {
            self.cursor - 1
        };
        self.history[self.cursor] = mono;
        self.history[self.cursor + n] = mono;
        let goal = self.volume * self.distance_gain;
        if self.gain_steps > 0 {
            self.gain += (goal - self.gain) / self.gain_steps as f32;
            self.gain_steps -= 1;
        } else {
            self.gain = goal;
        }
        if self.fade != 0 {
            let amount = 1. / self.fade as f32;
            for (pair, next) in self.taps.iter_mut().zip(&self.target) {
                pair[0] += (next[0] - pair[0]) * amount;
                pair[1] += (next[1] - pair[1]) * amount;
            }
            self.fade -= 1;
        }
        if self.gain == 0. {
            return [0.; 2];
        }
        let mut sum = [0.; 2];
        for (&s, h) in self.history[self.cursor..self.cursor + n]
            .iter()
            .zip(&self.taps)
        {
            sum[0] += s * h[0];
            sum[1] += s * h[1];
        }
        [sum[0] * self.gain, sum[1] * self.gain]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse(position: [f32; 3], rate: u32) -> Vec<[f32; 2]> {
        let mut filter = Spatializer::new(rate, 1.);
        filter.set_position(position);
        for _ in 0..rate / 50 {
            filter.process(0.);
        }
        (0..rate / 100)
            .map(|i| filter.process(if i == 0 { 1. } else { 0. }))
            .collect()
    }

    #[test]
    fn mirrors_ears_and_preserves_elevation_and_front_back_cues() {
        for rate in [44100, 48000, 96000] {
            let right = impulse([1., 0., 0.], rate);
            let left = impulse([-1., 0., 0.], rate);
            assert!(
                left.iter()
                    .zip(&right)
                    .all(|(l, r)| l[0] == r[1] && l[1] == r[0])
            );
            let peak = |ear: usize| {
                right
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a[ear].abs().total_cmp(&b[ear].abs()))
                    .unwrap()
                    .0
            };
            assert!(peak(1) < peak(0));
            let front = impulse([0., 0., 1.], rate);
            assert_ne!(front, impulse([0., 1., 0.], rate));
            assert_ne!(front, impulse([0., 0., -1.], rate));
            assert_eq!(front, impulse([0.; 3], rate));
        }
    }

    #[test]
    fn distance_falls_off_and_volume_ramps_to_silence() {
        let near = impulse([0., 0., 1.], 48000);
        let far = impulse([0., 0., 2.], 48000);
        assert!(near.iter().zip(&far).all(|(a, b)| a[0] == 2. * b[0]));
        let output = Audio::null(48000, 2);
        let mut i = 0;
        let source = output.spatial_generator([1., 0., 0.], 1., move |out| {
            for x in out {
                *x = if i % 96 == 0 { 0.4 } else { 0. };
                i += 1;
            }
        });
        let power = |data: Vec<f32>| {
            let mut sum = [0.; 2];
            for (i, x) in data.into_iter().enumerate() {
                sum[i % 2] += x * x;
            }
            sum
        };
        let a = power(output.render(2048));
        assert!(a[1] > a[0]);
        source.set_position([-1., 0., 0.]);
        output.render(512);
        let b = power(output.render(2048));
        assert!(b[0] > b[1]);
        source.set_volume(0.);
        assert!(output.render(512).iter().any(|&x| x != 0.));
        assert_eq!(power(output.render(512)), [0.; 2]);
    }

    #[test]
    fn moving_source_matches_custom_filter_across_odd_blocks() {
        let audio = Audio::null(44100, 2);
        let mut index = 0;
        let mut filter = Spatializer::new(44100, 1.);
        let tone = |i: usize| (i as f32 * 0.17).sin() * 0.05;
        let source = audio.spatial_generator([0., 0., 1.], 1., move |out| {
            for x in out {
                *x = tone(index);
                index += 1;
            }
        });
        let mut i = 0;
        for n in [1, 7, 19, 127, 513, 1024] {
            let pos = [n as f32 / 512. - 1., 0.5, 0.25];
            filter.set_position(pos);
            source.set_position(pos);
            for frame in audio.render(n).chunks_exact(2) {
                assert_eq!(frame, filter.process(tone(i)));
                i += 1;
            }
        }
    }
}
