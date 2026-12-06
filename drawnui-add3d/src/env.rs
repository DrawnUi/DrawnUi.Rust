//! Environment lighting (three.js `scene.environment` / `scene.background`): an HDR picture of the
//! surroundings (a Radiance `.hdr` panorama, as Poly Haven publishes them) lights the surfaces from
//! every side and shows in what they mirror, sharp on polished parts, blurred on rough ones.
//!
//! The picture is read off the frame: on its own thread where the platform has threads, in small
//! steps between frames in the browser. Until it is ready the controls draw with their sky as before.

use std::sync::{Arc, Mutex};

use drawnui::{ControlId, Dirty, Waker};

/// What lights a 3D control from all around, and what its polished parts mirror (`environment`).
#[derive(Clone)]
pub struct Environment {
    /// The panorama (`EnvironmentImage::from_hdr`).
    pub image: EnvironmentImage,
    /// How strong its light is (1 = as the picture holds it).
    pub intensity: f32,
    /// The panorama turned around the up axis, degrees.
    pub rotation: f32,
    /// The panorama drawn behind the scene, in place of the control's own background.
    pub background: bool,
}

impl Environment {
    /// `image` at intensity 1, not turned, not drawn behind the scene.
    pub fn new(image: EnvironmentImage) -> Self {
        Self { image, intensity: 1.0, rotation: 0.0, background: false }
    }
}

/// An equirectangular HDR panorama, read once and shared by every control that shows it.
#[derive(Clone)]
pub struct EnvironmentImage(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
}

enum State {
    /// To read in steps between frames (no threads here).
    Steps(Box<Reader>, Vec<(ControlId, Waker)>),
    /// Being read on its own thread; the controls to redraw when it is done.
    Thread(Vec<(ControlId, Waker)>),
    Ready(Arc<EnvData>),
    Failed,
}

/// The panorama ready for the GPU: its levels, each half the one before, in half floats (RGBA), and
/// the light it sends to a surface facing each way (9 spherical harmonics, already the diffuse
/// light: a white surface facing `n` shows sum(sh[k] * Y_k(n))).
pub(crate) struct EnvData {
    pub(crate) id: u64,
    pub(crate) levels: Vec<(u32, u32, Vec<u16>)>,
    pub(crate) sh: [[f32; 4]; 9],
}

impl EnvironmentImage {
    /// A Radiance `.hdr` panorama (2:1), shrunk to at most `max_width` pixels wide (1024 is plenty
    /// on a phone, 2048 on a desktop). Reading starts at once, off the frame.
    pub fn from_hdr(bytes: Vec<u8>, max_width: u32) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let reader = Box::new(Reader::new(bytes, max_width.max(16), id));
        #[cfg(not(target_os = "emscripten"))]
        {
            let shared = Arc::new(Shared { state: Mutex::new(State::Thread(Vec::new())) });
            let image = EnvironmentImage(shared.clone());
            // The reader goes to the thread; a copy stays for steps if no thread can start.
            let fallback = Reader::new(reader.bytes.clone(), reader.max_width, id);
            let mut reader = reader;
            let spawned = std::thread::Builder::new().name("add3d environment".into()).spawn(move || {
                let started = std::time::Instant::now();
                let done = loop {
                    if let Some(done) = reader.step(f32::INFINITY) {
                        break done;
                    }
                };
                if let Ok(data) = &done {
                    log_ready(data, started.elapsed().as_secs_f32() * 1000.0);
                }
                finish(&shared, done);
            });
            if spawned.is_err() {
                *image.0.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Steps(Box::new(fallback), Vec::new());
            }
            image
        }
        #[cfg(target_os = "emscripten")]
        EnvironmentImage(Arc::new(Shared { state: Mutex::new(State::Steps(reader, Vec::new())) }))
    }

    /// The panorama ready for the GPU, `None` while it is being read or when it could not be;
    /// `control` is redrawn once it is ready.
    pub(crate) fn data(&self, control: ControlId, waker: Option<&Waker>) -> Option<Arc<EnvData>> {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        match &mut *state {
            State::Ready(data) => Some(data.clone()),
            State::Failed => None,
            State::Steps(_, watchers) | State::Thread(watchers) => {
                if let Some(waker) = waker.filter(|_| !watchers.iter().any(|w| w.0 == control)) {
                    watchers.push((control, waker.clone()));
                }
                None
            }
        }
    }

    /// Reads a step of the panorama within `budget_ms` where it is read between frames; true while
    /// more is left.
    pub(crate) fn step(&self, budget_ms: f32) -> bool {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        let State::Steps(reader, _) = &mut *state else { return false };
        let Some(done) = reader.step(budget_ms) else { return true };
        if let Ok(data) = &done {
            log_ready(data, reader.spent_ms);
        }
        drop(state);
        finish(&self.0, done);
        false
    }

    /// Read and ready to draw with.
    pub(crate) fn ready(&self) -> bool {
        matches!(*self.0.state.lock().unwrap_or_else(|e| e.into_inner()), State::Ready(_))
    }

    /// Read between frames (the browser) and not done yet.
    pub(crate) fn stepping(&self) -> bool {
        matches!(*self.0.state.lock().unwrap_or_else(|e| e.into_inner()), State::Steps(..))
    }
}

fn log_ready(data: &EnvData, ms: f32) {
    let (w, h, _) = &data.levels[0];
    eprintln!("SkiaModel3D: environment {w}x{h} ready in {ms:.0} ms");
}

fn finish(shared: &Shared, done: Result<EnvData, String>) {
    let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    let watchers = match std::mem::replace(&mut *state, State::Failed) {
        State::Steps(_, w) | State::Thread(w) => w,
        _ => Vec::new(),
    };
    match done {
        Ok(data) => *state = State::Ready(Arc::new(data)),
        Err(why) => eprintln!("SkiaModel3D: the environment could not be read: {why}"),
    }
    drop(state);
    for (id, waker) in watchers {
        waker.invalidate(id, Dirty::DRAW);
    }
}

/// Reading a panorama in steps: the pixels a band of rows at a time, then its size, its levels and
/// its light.
struct Reader {
    id: u64,
    bytes: Vec<u8>,
    max_width: u32,
    /// Where the pixels start, and the size the header gives.
    at: usize,
    size: Option<(usize, usize)>,
    /// Linear RGB of the rows read so far.
    rgb: Vec<f32>,
    row: usize,
    spent_ms: f32,
}

impl Reader {
    fn new(bytes: Vec<u8>, max_width: u32, id: u64) -> Self {
        Self { id, bytes, max_width, at: 0, size: None, rgb: Vec::new(), row: 0, spent_ms: 0.0 }
    }

    /// Reads on for about `budget_ms`; the panorama once all of it is done.
    fn step(&mut self, budget_ms: f32) -> Option<Result<EnvData, String>> {
        let started = now_ms();
        let out = self.step_inner(started, budget_ms);
        self.spent_ms += (now_ms() - started) as f32;
        out
    }

    fn step_inner(&mut self, started: f64, budget_ms: f32) -> Option<Result<EnvData, String>> {
        let (w, h) = match self.size {
            Some(s) => s,
            None => match header(&self.bytes) {
                Ok((at, w, h)) => {
                    (self.at, self.size) = (at, Some((w, h)));
                    self.rgb = Vec::with_capacity(w * h * 3);
                    (w, h)
                }
                Err(why) => return Some(Err(why)),
            },
        };
        while self.row < h {
            match scanline(&self.bytes, self.at, w, &mut self.rgb) {
                Ok(next) => self.at = next,
                Err(why) => return Some(Err(why)),
            }
            self.row += 1;
            if self.row % 16 == 0 && (now_ms() - started) as f32 > budget_ms {
                return None;
            }
        }
        // ponytail: levels and light in one step (a few ms for 1k); split if a browser shows a hitch.
        Some(Ok(levels_and_light(std::mem::take(&mut self.rgb), w, h, self.max_width as usize, self.id)))
    }
}

fn now_ms() -> f64 {
    #[cfg(target_os = "emscripten")]
    {
        unsafe extern "C" {
            fn emscripten_get_now() -> f64;
        }
        // SAFETY: a plain clock read.
        unsafe { emscripten_get_now() }
    }
    #[cfg(not(target_os = "emscripten"))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

/// The header of a Radiance file: where its pixels start, its width and height (rows top down).
fn header(bytes: &[u8]) -> Result<(usize, usize, usize), String> {
    if !bytes.starts_with(b"#?") {
        return Err("not a Radiance .hdr file".into());
    }
    let mut at = 0;
    loop {
        let end = bytes[at..].iter().position(|&b| b == b'\n').ok_or("the header has no end")? + at;
        let line = std::str::from_utf8(&bytes[at..end]).unwrap_or("").trim();
        at = end + 1;
        if line.starts_with("FORMAT=") && line != "FORMAT=32-bit_rle_rgbe" {
            return Err(format!("unsupported {line}"));
        }
        if let Some(rest) = line.strip_prefix("-Y ") {
            let mut parts = rest.split_whitespace();
            let h: usize = parts.next().and_then(|v| v.parse().ok()).ok_or("bad size")?;
            let w: usize = (parts.next() == Some("+X")).then(|| parts.next().and_then(|v| v.parse().ok())).flatten().ok_or("only -Y h +X w panoramas")?;
            return Ok((at, w, h));
        }
        if line.starts_with('+') || line.starts_with("-X") {
            return Err("only -Y h +X w panoramas".into());
        }
    }
}

/// One row of RGBE pixels from `at` (run-length coded or flat), appended to `rgb` as linear RGB;
/// where the next row starts.
fn scanline(bytes: &[u8], mut at: usize, w: usize, rgb: &mut Vec<f32>) -> Result<usize, String> {
    let short = || "the pixels end early".to_string();
    let mut rgbe = vec![0u8; w * 4];
    let head = bytes.get(at..at + 4).ok_or_else(short)?;
    if (8..0x8000).contains(&w) && head[0] == 2 && head[1] == 2 && head[2] & 0x80 == 0 {
        // New run-length coding: each of the 4 bytes of the row on its own.
        at += 4;
        for c in 0..4 {
            let mut x = 0;
            while x < w {
                let count = *bytes.get(at).ok_or_else(short)? as usize;
                at += 1;
                if count > 128 {
                    let n = count - 128;
                    let v = *bytes.get(at).ok_or_else(short)?;
                    at += 1;
                    for _ in 0..n.min(w - x) {
                        rgbe[x * 4 + c] = v;
                        x += 1;
                    }
                } else {
                    let n = count.min(w - x);
                    let run = bytes.get(at..at + n).ok_or_else(short)?;
                    for &v in run {
                        rgbe[x * 4 + c] = v;
                        x += 1;
                    }
                    at += count;
                    if count == 0 {
                        return Err("bad run".into());
                    }
                }
            }
        }
    } else {
        let flat = bytes.get(at..at + w * 4).ok_or_else(short)?;
        rgbe.copy_from_slice(flat);
        at += w * 4;
    }
    for p in rgbe.chunks_exact(4) {
        let f = if p[3] == 0 { 0.0 } else { f32::powi(2.0, p[3] as i32 - 136) };
        rgb.extend([p[0] as f32 * f, p[1] as f32 * f, p[2] as f32 * f]);
    }
    Ok(at)
}

/// Half of a level: 2 x 2 pixels into one (wrapping around in x, the panorama's seam).
fn halve(rgb: &[f32], w: usize, h: usize) -> (Vec<f32>, usize, usize) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 3);
    for y in 0..nh {
        let (y0, y1) = ((y * 2).min(h - 1), (y * 2 + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = ((x * 2) % w, (x * 2 + 1) % w);
            for c in 0..3 {
                let s = rgb[(y0 * w + x0) * 3 + c] + rgb[(y0 * w + x1) * 3 + c] + rgb[(y1 * w + x0) * 3 + c] + rgb[(y1 * w + x1) * 3 + c];
                out.push(s * 0.25);
            }
        }
    }
    (out, nw, nh)
}

/// The levels in half floats and the diffuse light (9 spherical harmonics) of a panorama.
fn levels_and_light(mut rgb: Vec<f32>, mut w: usize, mut h: usize, max_width: usize, id: u64) -> EnvData {
    while w > max_width {
        (rgb, w, h) = halve(&rgb, w, h);
    }
    let mut levels = Vec::new();
    let mut sh_source = None;
    loop {
        let mut half = Vec::with_capacity(w * h * 4);
        for p in rgb.chunks_exact(3) {
            half.extend([f16(p[0]), f16(p[1]), f16(p[2]), f16(1.0)]);
        }
        levels.push((w as u32, h as u32, half));
        if sh_source.is_none() && w <= 64 {
            sh_source = Some((rgb.clone(), w, h));
        }
        if w == 1 && h == 1 {
            break;
        }
        (rgb, w, h) = halve(&rgb, w, h);
    }
    let (rgb, w, h) = sh_source.expect("a level of 64 or less");
    EnvData { id, levels, sh: diffuse_sh(&rgb, w, h) }
}

/// The direction of a panorama point (u, v in 0..1, v = 0 up): y up, u = 0.5 toward +x, as
/// three.js maps one. The shaders' `dui_env_uv` is its inverse.
pub(crate) fn direction(u: f32, v: f32) -> [f32; 3] {
    let phi = (u - 0.5) * std::f32::consts::TAU;
    let theta = v * std::f32::consts::PI;
    [theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin()]
}

/// The 9 real spherical harmonics at `d` (the shaders' `dui_env_diffuse` order).
fn basis(d: [f32; 3]) -> [f32; 9] {
    let [x, y, z] = d;
    [0.282095, 0.488603 * y, 0.488603 * z, 0.488603 * x, 1.092548 * x * y, 1.092548 * y * z, 0.315392 * (3.0 * z * z - 1.0), 1.092548 * x * z, 0.546274 * (x * x - y * y)]
}

/// The light a white surface facing each way shows, as 9 harmonics (Ramamoorthi and Hanrahan
/// 2001: the panorama's harmonics times the cosine lobe's, over pi).
fn diffuse_sh(rgb: &[f32], w: usize, h: usize) -> [[f32; 4]; 9] {
    let mut sh = [[0.0f32; 4]; 9];
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let solid = (std::f32::consts::TAU / w as f32) * (std::f32::consts::PI / h as f32) * (v * std::f32::consts::PI).sin();
        for x in 0..w {
            let b = basis(direction((x as f32 + 0.5) / w as f32, v));
            for (k, s) in sh.iter_mut().enumerate() {
                for c in 0..3 {
                    s[c] += rgb[(y * w + x) * 3 + c] * b[k] * solid;
                }
            }
        }
    }
    // The cosine lobe per band (pi, 2pi/3, pi/4), over pi.
    let lobe = [1.0, 2.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0, 0.25, 0.25, 0.25, 0.25, 0.25];
    for (s, l) in sh.iter_mut().zip(lobe) {
        for c in s.iter_mut().take(3) {
            *c *= l;
        }
    }
    sh
}

/// A float as a half float's bits (rounded to nearest, at most 65504, tiny values to 0).
pub(crate) fn f16(v: f32) -> u16 {
    let v = v.clamp(-65504.0, 65504.0);
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return sign;
    }
    let mant = bits & 0x7f_ffff;
    let rounded = (exp as u32) << 10 | (mant >> 13);
    let rounded = rounded + ((mant >> 12) & 1);
    sign | rounded.min(0x7bff) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat-coded panorama of `w` x `h` all one RGBE pixel.
    fn flat(w: usize, h: usize, rgbe: [u8; 4]) -> Vec<u8> {
        let mut b = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
        for _ in 0..w * h {
            b.extend(rgbe);
        }
        b
    }

    #[test]
    fn an_even_light_all_around_lights_every_side_alike() {
        // 128 x 64, every pixel (128,128,128) e 129 = 0.5 * 2^1 / ... = 128 * 2^-7 = 1.0.
        let mut r = Reader::new(flat(128, 64, [128, 128, 128, 129]), 1024, 1);
        let data = r.step(f32::INFINITY).expect("done").expect("read");
        assert_eq!((data.levels[0].0, data.levels[0].1), (128, 64));
        assert_eq!(data.levels.last().map(|l| (l.0, l.1)), Some((1, 1)));
        for d in [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]] {
            let b = basis(d);
            let e: f32 = data.sh.iter().zip(b).map(|(s, b)| s[0] * b).sum();
            assert!((e - 1.0).abs() < 0.02, "{d:?} {e}");
        }
        assert_eq!(f16(1.0), 0x3c00);
        assert_eq!(f16(0.5), 0x3800);
    }

    #[test]
    fn run_length_rows_read_as_flat_ones() {
        // One row of 8, coded: per channel a run of 8 equal bytes.
        let mut b = b"#?RADIANCE\n\n-Y 1 +X 8\n".to_vec();
        b.extend([2, 2, 0, 8]);
        for v in [64u8, 128, 32, 129] {
            b.extend([128 + 8, v]);
        }
        let (at, w, h) = header(&b).expect("header");
        let mut rgb = Vec::new();
        scanline(&b, at, w, &mut rgb).expect("row");
        assert_eq!((w, h, rgb.len()), (8, 1, 24));
        assert_eq!(&rgb[..3], &[0.5, 1.0, 0.25]);
    }
}
