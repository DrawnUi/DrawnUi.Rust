//! One HDR sky picture for reflections and daylight fill (`World3D::set_sky`): a cube whose levels
//! are blurred as rough surfaces mirror them, and the fill as 9 harmonics. Made a slice per frame
//! after the picture is read; two skies blend while one fades into the other.

use std::sync::{Arc, OnceLock};

use super::{Mat4, Vec3, Vec4};
use crate::env::{EnvData, EnvironmentImage, ROUGH_64, ROUGH_BANDS, basis, f16, now_ms};

/// A sky for `World3D::set_sky`.
#[derive(Clone)]
pub struct Sky3D {
    /// The panorama (`EnvironmentImage::from_hdr`): keep it to show the same sky again without
    /// reading the file. Its width decides how sharp mirrors are: 1024 gives a cube of 256.
    pub image: EnvironmentImage,
    /// Strength of its light and reflections (1 = as the picture holds it).
    pub intensity: f32,
    /// The panorama turned around the up axis, degrees.
    pub rotation: f32,
}

impl Sky3D {
    /// `image` at intensity 1, not turned.
    pub fn new(image: EnvironmentImage) -> Self {
        Self { image, intensity: 1., rotation: 0. }
    }
}

/// A sky ready for the GPU.
pub(crate) struct SkyCube {
    pub id: u64,
    /// Half float RGBA, each level half the one before, its six faces (+X -X +Y -Y +Z -Z) in a row.
    pub levels: Vec<(u32, u32, Vec<u16>)>,
    intensity: f32,
    sh: [Vec3; 9],
}

#[derive(Clone)]
struct Fade {
    to: Option<Arc<SkyCube>>,
    seconds: f32,
    spent: f32,
}

impl Fade {
    /// How far it is, 0 to 1, slow at both ends.
    fn share(&self) -> f32 {
        let t = (self.spent / self.seconds).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
}

/// The light in the middle of a fade as one sky, so that another fade can start from it.
struct Mix {
    from: Arc<SkyCube>,
    to: Arc<SkyCube>,
    share: f32,
    levels: Vec<(u32, u32, Vec<u16>)>,
}

impl Mix {
    /// `None`: a side is the world without a sky, or the cubes differ in size.
    // ponytail: such a fade is waited for; resample the smaller cube when games mix picture sizes.
    fn new(from: &Option<Arc<SkyCube>>, fade: &Fade) -> Option<Self> {
        let (from, to) = (from.clone()?, fade.to.clone()?);
        (from.levels[0].0 == to.levels[0].0).then(|| Self { from, to, share: fade.share(), levels: Vec::new() })
    }

    /// Works for about `budget_ms`; true once every level is made.
    fn step(&mut self, budget_ms: f32) -> bool {
        const PART: usize = 8192;
        let started = now_ms();
        let values = half_values();
        let (a, b) = (self.from.intensity * (1. - self.share), self.to.intensity * self.share);
        loop {
            if self.levels.last().is_none_or(|l| l.2.len() == self.from.levels[self.levels.len() - 1].2.len()) {
                let Some((w, h, px)) = self.from.levels.get(self.levels.len()) else { return true };
                self.levels.push((*w, *h, Vec::with_capacity(px.len())));
            }
            let level = self.levels.len() - 1;
            let out = &mut self.levels[level].2;
            let range = out.len()..(out.len() + PART).min(self.from.levels[level].2.len());
            let pairs = self.from.levels[level].2[range.clone()].iter().zip(&self.to.levels[level].2[range]);
            out.extend(pairs.map(|(x, y)| f16(values[*x as usize] * a + values[*y as usize] * b)));
            if (now_ms() - started) as f32 > budget_ms {
                return false;
            }
        }
    }

    fn finish(self) -> SkyCube {
        let sh = |s: &SkyCube, i: usize| s.sh[i] * s.intensity;
        SkyCube {
            id: next_id(),
            sh: std::array::from_fn(|i| sh(&self.from, i).lerp(sh(&self.to, i), self.share)),
            levels: self.levels,
            intensity: 1.,
        }
    }
}

struct Queued {
    sky: Option<Sky3D>,
    seconds: f32,
    job: Option<Job>,
    cube: Option<Arc<SkyCube>>,
}

/// What a world shows of its skies. `None` for a sky stands for the world without one: `sky_light`,
/// `ground_light` and the cube of `environment_hdr`.
#[derive(Default)]
pub(crate) struct Skies {
    shown: Option<Arc<SkyCube>>,
    fade: Option<Fade>,
    /// The fade stands still while its light is made into one sky.
    mix: Option<Mix>,
    queued: Option<Queued>,
    last: Option<f64>,
}

/// Work per frame while a sky is made, in milliseconds.
const SLICE_MS: f32 = 2.;

impl Skies {
    pub fn set(&mut self, sky: Option<Sky3D>, seconds: f32) {
        let seconds = if seconds.is_finite() { seconds.max(0.) } else { 0. };
        self.queued = Some(Queued { sky, seconds, job: None, cube: None });
    }

    /// Something is still to read, make or fade.
    pub fn busy(&self) -> bool {
        self.fade.is_some() || self.queued.is_some()
    }

    /// One frame at the clock `now` (ms).
    pub fn advance(&mut self, now: f64) {
        // A long frame does not jump the fade.
        let dt = self.last.replace(now).map_or(0., |t| (now - t).clamp(0., 50.) as f32 / 1000.);
        if let Some(m) = &mut self.mix {
            if m.step(SLICE_MS) {
                self.shown = self.mix.take().map(|m| Arc::new(m.finish()));
                self.fade = None;
            }
        } else if let Some(f) = &mut self.fade {
            f.spent += dt;
            if f.spent >= f.seconds {
                self.shown = self.fade.take().unwrap().to;
            }
        }
        let Some(q) = &mut self.queued else { return };
        if let (Some(sky), None) = (&q.sky, &q.cube) {
            if let Some(job) = &mut q.job {
                if job.step(SLICE_MS) {
                    q.cube = q.job.take().map(|j| Arc::new(j.finish()));
                }
            } else if let Some(data) = sky.image.peek() {
                q.job = Some(Job::new(data, sky));
            } else if sky.image.failed() {
                // The reader told why; the sky before it stays.
                self.queued = None;
                return;
            } else {
                sky.image.step(SLICE_MS);
            }
        }
        let ready = q.sky.is_none() || q.cube.is_some();
        if ready && self.mix.is_none() && let Some(f) = &self.fade {
            // Ready in the middle of a fade: go on from the light of this moment.
            if q.seconds > 0. {
                self.mix = Mix::new(&self.shown, f);
            } else {
                self.fade = None;
            }
        }
        if ready && self.fade.is_none() {
            let q = self.queued.take().unwrap();
            if q.seconds > 0. {
                self.fade = Some(Fade { to: q.cube, seconds: q.seconds, spent: 0. });
            } else {
                self.shown = q.cube;
            }
        }
    }

    /// What it draws now, without the work in progress.
    pub fn look(&self) -> Self {
        Self { shown: self.shown.clone(), fade: self.fade.clone(), ..Default::default() }
    }

    /// The skies of `environmentMap` and `environmentNext`.
    pub fn slots(&self) -> [Option<&SkyCube>; 2] {
        [self.shown.as_deref(), self.fade.as_ref().and_then(|f| f.to.as_deref())]
    }

    /// `skyFillA` and `skyFillB` of standard.frag: the blended fill per channel, how far the fade
    /// is, and strength and last level of both cubes. `base` is the strength of the cube of
    /// `environment_hdr`, `gain` multiplies reflections only.
    pub fn uniforms(&self, sky_light: Vec3, ground_light: Vec3, base: f32, gain: f32) -> [Mat4; 2] {
        let hemisphere = || {
            let mut sh = [Vec3::ZERO; 9];
            sh[0] = (sky_light + ground_light) * (0.5 / 0.282095);
            sh[1] = (sky_light - ground_light) * (0.5 / 0.488603);
            sh
        };
        let sh = |s: Option<&SkyCube>| s.map_or_else(hemisphere, |s| s.sh.map(|c| c * s.intensity));
        let mirror = |s: Option<&SkyCube>| s.map_or((base * gain, -1.), |s| (s.intensity * gain, s.levels.len() as f32 - 1.));
        let [a, b] = self.slots();
        let t = self.fade.as_ref().map_or(0., Fade::share);
        let mut s = sh(a);
        if t > 0. {
            for (s, n) in s.iter_mut().zip(sh(b)) {
                *s = s.lerp(n, t);
            }
        }
        let ((gain_a, last_a), (gain_b, last_b)) = (mirror(a), mirror(b));
        let linear = |c: usize| Vec4::new(0.488603 * s[3][c], 0.488603 * s[1][c], 0.488603 * s[2][c], 0.282095 * s[0][c] - 0.315392 * s[6][c]);
        let square = |c: usize| Vec4::new(1.092548 * s[4][c], 1.092548 * s[5][c], 0.946176 * s[6][c], 1.092548 * s[7][c]);
        [
            Mat4::from_cols(linear(0), linear(1), linear(2), (s[8] * 0.546274).extend(last_b)),
            Mat4::from_cols(square(0), square(1), square(2), Vec4::new(t, gain_a, gain_b, last_a)),
        ]
    }
}

/// Making a cube from a panorama, a row at a time.
struct Job {
    data: Arc<EnvData>,
    intensity: f32,
    turn: (f32, f32),
    side: usize,
    count: usize,
    levels: Vec<(u32, u32, Vec<u16>)>,
    face: usize,
    row: usize,
}

impl Job {
    fn new(data: Arc<EnvData>, sky: &Sky3D) -> Self {
        // One pixel of the panorama per pixel of a face; the last level is 4 wide.
        let side = 1usize << (data.levels[0].0 / 4).clamp(16, 512).ilog2();
        let rotation = if sky.rotation.is_finite() { sky.rotation } else { 0. };
        let intensity = if sky.intensity.is_finite() { sky.intensity.max(0.) } else { 0. };
        Self {
            data,
            intensity,
            turn: (-rotation.to_radians()).sin_cos(),
            side,
            count: side.ilog2() as usize - 1,
            levels: Vec::new(),
            face: 0,
            row: 0,
        }
    }

    /// Works for about `budget_ms`; true once every level is made.
    fn step(&mut self, budget_ms: f32) -> bool {
        let started = now_ms();
        loop {
            let level = if self.face == 0 && self.row == 0 { self.levels.len() } else { self.levels.len() - 1 };
            if level == self.count {
                return true;
            }
            let side = self.side >> level;
            if level == self.levels.len() {
                self.levels.push((side as u32, side as u32, Vec::with_capacity(side * side * 24)));
            }
            let rough = level as f32 / (self.count - 1) as f32;
            for x in 0..side {
                let at = |i: usize| (i as f32 + 0.5) * 2. / side as f32 - 1.;
                let d = self.turned(face_direction(self.face, at(x), at(self.row)));
                let c = radiance(&self.data, d, rough);
                self.levels[level].2.extend([f16(c.x), f16(c.y), f16(c.z), f16(1.)]);
            }
            self.row += 1;
            if self.row == side {
                self.row = 0;
                self.face = (self.face + 1) % 6;
            }
            if (now_ms() - started) as f32 > budget_ms {
                return false;
            }
        }
    }

    fn turned(&self, d: Vec3) -> Vec3 {
        let (s, c) = self.turn;
        Vec3::new(c * d.x - s * d.z, d.y, s * d.x + c * d.z)
    }

    fn finish(self) -> SkyCube {
        let mut sh = self.data.sh.map(|c| Vec3::new(c[0], c[1], c[2]));
        if self.turn.0 != 0. {
            sh = project(|d| light(&sh, self.turned(d)));
        }
        SkyCube {
            id: next_id(),
            sh: without_ringing(sh),
            levels: self.levels,
            intensity: self.intensity,
        }
    }
}

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Every half float's value, by its bits.
fn half_values() -> &'static [f32] {
    static VALUES: OnceLock<Vec<f32>> = OnceLock::new();
    VALUES.get_or_init(|| (0..=u16::MAX).map(from_half).collect())
}

/// The direction of a point (-1..1, rows down) of a cube face, +X -X +Y -Y +Z -Z.
fn face_direction(face: usize, s: f32, t: f32) -> Vec3 {
    match face {
        0 => Vec3::new(1., -t, -s),
        1 => Vec3::new(-1., -t, s),
        2 => Vec3::new(s, 1., t),
        3 => Vec3::new(s, -1., -t),
        4 => Vec3::new(s, -t, 1.),
        _ => Vec3::new(-s, -t, -1.),
    }
    .normalize()
}

/// What a mirror of this roughness shows of the panorama toward `d`: between the levels and
/// bands `EnvData` holds.
fn radiance(data: &EnvData, d: Vec3, rough: f32) -> Vec3 {
    let u = d.z.atan2(d.x) / std::f32::consts::TAU + 0.5;
    let v = d.y.clamp(-1., 1.).acos() / std::f32::consts::PI;
    let level = |k: usize| {
        let (w, h, px) = &data.levels[k];
        read(px, *w as usize, 0, *h as usize, u, v)
    };
    if rough <= ROUGH_64 {
        // Level `w` wide holds roughness sqrt(4 / w) / 1.16 (env.rs).
        let lod = (data.levels[0].0 as f32 * (1.16 * rough).powi(2) / 4.).max(1.).log2().min(data.rough_mip as f32);
        let k = lod as usize;
        return if lod > k as f32 { level(k).lerp(level(k + 1), lod.fract()) } else { level(k) };
    }
    let (w, h, px) = &data.rough;
    let rows = *h as usize / ROUGH_BANDS;
    let at = (rough.min(1.) - ROUGH_64) / (1. - ROUGH_64) * (ROUGH_BANDS - 1) as f32;
    let k = (at as usize).min(ROUGH_BANDS - 2);
    let band = |k: usize| read(px, *w as usize, k * rows, rows, u, v);
    band(k).lerp(band(k + 1), at - k as f32)
}

/// `h` rows from `top` of half floats read between pixels: around in x, clamped at the poles.
fn read(px: &[u16], w: usize, top: usize, h: usize, u: f32, v: f32) -> Vec3 {
    let values = half_values();
    let (x, y) = (u * w as f32 - 0.5, (v * h as f32 - 0.5).clamp(0., (h - 1) as f32));
    let (fx, fy) = (x - x.floor(), y.fract());
    let x0 = (x.floor() as i32).rem_euclid(w as i32) as usize;
    let x1 = (x0 + 1) % w;
    let y0 = y as usize;
    let y1 = (y0 + 1).min(h - 1);
    let at = |x: usize, y: usize| {
        let i = ((top + y) * w + x) * 4;
        Vec3::new(values[px[i] as usize], values[px[i + 1] as usize], values[px[i + 2] as usize])
    };
    at(x0, y0).lerp(at(x1, y0), fx).lerp(at(x0, y1).lerp(at(x1, y1), fx), fy)
}

fn from_half(h: u16) -> f32 {
    let (exp, mant) = ((h >> 10) & 31, (h & 0x3ff) as f32);
    let v = if exp == 0 { mant * 2f32.powi(-24) } else { (1. + mant / 1024.) * 2f32.powi(exp as i32 - 15) };
    if h & 0x8000 != 0 { -v } else { v }
}

/// The light a white surface facing `n` shows.
fn light(sh: &[Vec3; 9], n: Vec3) -> Vec3 {
    sh.iter().zip(basis(n.to_array())).map(|(c, b)| *c * b).sum()
}

/// The harmonics of a function they can hold.
fn project(f: impl Fn(Vec3) -> Vec3) -> [Vec3; 9] {
    let (w, h) = (64, 32);
    let mut sh = [Vec3::ZERO; 9];
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let solid = std::f32::consts::TAU / w as f32 * std::f32::consts::PI / h as f32 * (v * std::f32::consts::PI).sin();
        for x in 0..w {
            let d = crate::env::direction((x as f32 + 0.5) / w as f32, v);
            let value = f(Vec3::from(d)) * solid;
            for (s, b) in sh.iter_mut().zip(basis(d)) {
                *s += value * b;
            }
        }
    }
    sh
}

/// 9 harmonics of a sky with a bright sun dip below zero on the far side, which would show as an
/// edge: smoothed just enough to stay above (Sloan 2008, windowing).
fn without_ringing(sh: [Vec3; 9]) -> [Vec3; 9] {
    let mut out = sh;
    for step in 0..32 {
        let k = step as f32 * 0.01;
        let (one, two) = (1. / (1. + 4. * k), 1. / (1. + 36. * k));
        out = std::array::from_fn(|i| sh[i] * if i == 0 { 1. } else if i < 4 { one } else { two });
        let dark = (0..512).any(|i| {
            // Even directions around the ball.
            let y = 1. - (i as f32 + 0.5) / 256.;
            let (s, c) = (i as f32 * 2.399_963).sin_cos();
            let r = (1. - y * y).sqrt();
            light(&out, Vec3::new(r * c, y, r * s)).min_element() < 0.
        });
        if !dark {
            break;
        }
    }
    out
}

#[cfg(test)]
#[path = "sky_tests.rs"]
mod tests;
