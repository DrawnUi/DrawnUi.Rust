//! KTX2 textures as the GPU reads them: ASTC, BC or ETC2 blocks with the file's own levels, 4 to 8
//! times smaller in memory than RGBA. The transcoder is the crate feature `ktx2`, or in a .NET app
//! the library of DrawnUi.Add3d.Ktx2.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::Texture;

/// Block kinds a device samples, as bits; `KNOWN` once a renderer has asked it.
pub(crate) const ASTC: u32 = 1;
pub(crate) const BC7: u32 = 2;
pub(crate) const ETC2: u32 = 4;
pub(crate) const S3TC: u32 = 8;
const KNOWN: u32 = 1 << 31;

/// What a level is stored as; the numbers go to `codecs::transcode`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum Format {
    Rgba = 0,
    Astc = 1,
    Bc7 = 2,
    Etc2Rgba = 3,
    Etc2Rgb = 4,
    Bc1 = 5,
    Bc3 = 6,
}

impl Format {
    /// Bytes of a row of `w` pixels (four rows of them for blocks), and how many such rows `h` makes.
    pub fn rows(self, w: u32, h: u32) -> (usize, usize) {
        let block = match self {
            Self::Rgba => return (w as usize * 4, h as usize),
            Self::Etc2Rgb | Self::Bc1 => 8,
            _ => 16,
        };
        (w.div_ceil(4) as usize * block, h.div_ceil(4) as usize)
    }

    /// Level, width, height and bytes of each of `count` levels lying one after another.
    pub fn levels(self, w: i32, h: i32, count: u32, data: &[u8]) -> impl Iterator<Item = (u32, u32, u32, &[u8])> {
        let mut rest = data;
        (0..count).map(move |level| {
            let (w, h) = ((w as u32 >> level).max(1), (h as u32 >> level).max(1));
            let (row, rows) = self.rows(w, h);
            let (now, next) = rest.split_at(row * rows);
            rest = next;
            (level, w, h, now)
        })
    }
}

/// A KTX2 file and, until it is uploaded, the blocks made from it.
pub(crate) struct Packed {
    file: Arc<[u8]>,
    pub w: u32,
    pub h: u32,
    pub levels: u32,
    etc1s: bool,
    alpha: bool,
    made: RefCell<Option<(Format, Vec<u8>)>>,
}

static DEVICE: AtomicU32 = AtomicU32::new(0);

/// A renderer tells what its device samples, for the files read from now on.
pub(crate) fn device_samples(formats: u32) {
    DEVICE.store(formats | KNOWN, Ordering::Relaxed);
}

/// What the last renderer told.
#[cfg(any(target_os = "android", world_metal))]
pub(crate) fn device() -> u32 {
    DEVICE.load(Ordering::Relaxed)
}

/// What the page's current WebGL context samples, switched on; 0 without one.
#[cfg(target_os = "emscripten")]
pub(crate) fn web_formats() -> u32 {
    unsafe extern "C" {
        fn emscripten_webgl_get_current_context() -> usize;
        fn emscripten_webgl_enable_extension(context: usize, name: *const std::ffi::c_char) -> i32;
    }
    // SAFETY: the page's own WebGL context, asked on its thread.
    unsafe {
        let gl = emscripten_webgl_get_current_context();
        let has = |name: &std::ffi::CStr| gl != 0 && emscripten_webgl_enable_extension(gl, name.as_ptr()) != 0;
        ASTC * has(c"WEBGL_compressed_texture_astc") as u32
            | BC7 * has(c"EXT_texture_compression_bptc") as u32
            | ETC2 * has(c"WEBGL_compressed_texture_etc") as u32
            | S3TC * has(c"WEBGL_compressed_texture_s3tc") as u32
    }
}

/// What the device samples; before the first renderer what its platform usually does, 0 = not known.
fn expected() -> u32 {
    let known = DEVICE.load(Ordering::Relaxed);
    if known != 0 {
        return known;
    }
    #[cfg(target_os = "emscripten")]
    return web_formats();
    #[cfg(not(target_os = "emscripten"))]
    if cfg!(target_os = "android") || cfg!(all(world_metal, target_arch = "aarch64")) {
        ASTC | ETC2
    } else if cfg!(all(target_vendor = "apple", not(world_metal))) {
        S3TC
    } else {
        BC7 | S3TC
    }
}

#[cfg(all(feature = "net-world", not(feature = "ktx2")))]
pub(crate) mod external {
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// dui_transcode_v1 of the KTX2 library.
    pub type Transcode = unsafe extern "C" fn(*const u8, u32, u32, *mut u8, u32) -> u32;
    static TRANSCODE: AtomicUsize = AtomicUsize::new(0);

    pub fn set(f: Transcode) {
        TRANSCODE.store(f as usize, Ordering::Release);
    }

    pub fn get() -> Option<Transcode> {
        let f = TRANSCODE.load(Ordering::Acquire);
        // SAFETY: only `set` writes it.
        (f != 0).then(|| unsafe { std::mem::transmute::<usize, Transcode>(f) })
    }

    pub fn call(file: &[u8], target: u32, out: &mut [u8]) -> Option<()> {
        let f = get()?;
        // SAFETY: both slices live through the call, their lengths go along.
        (unsafe { f(file.as_ptr(), u32::try_from(file.len()).ok()?, target, out.as_mut_ptr(), u32::try_from(out.len()).ok()?) } == 1).then_some(())
    }
}

/// This build can read KTX2.
pub(crate) fn available() -> bool {
    #[cfg(feature = "ktx2")]
    return true;
    #[cfg(all(feature = "net-world", not(feature = "ktx2")))]
    return external::get().is_some();
    #[cfg(not(any(feature = "net-world", feature = "ktx2")))]
    false
}

/// Width, height, levels, ETC1S, alpha.
pub(crate) fn describe(file: &[u8]) -> Option<[u32; 5]> {
    #[cfg(feature = "ktx2")]
    return crate::codecs::describe(file);
    #[cfg(all(feature = "net-world", not(feature = "ktx2")))]
    {
        let mut out = [0u8; 20];
        external::call(file, u32::MAX, &mut out)?;
        return Some(std::array::from_fn(|i| u32::from_le_bytes(out[i * 4..i * 4 + 4].try_into().unwrap())));
    }
    #[cfg(not(any(feature = "net-world", feature = "ktx2")))]
    {
        let _ = file;
        None
    }
}

fn transcode(file: &[u8], format: Format, out: &mut [u8]) -> Option<()> {
    #[cfg(feature = "ktx2")]
    return crate::codecs::transcode(file, format as u32, out);
    #[cfg(all(feature = "net-world", not(feature = "ktx2")))]
    return external::call(file, format as u32, out);
    #[cfg(not(any(feature = "net-world", feature = "ktx2")))]
    {
        let _ = (file, format, out);
        None
    }
}

impl Packed {
    /// Read a file: its blocks are made here, off the drawing thread when the caller is. `None` = not
    /// a KTX2 this build reads.
    pub fn read(file: &[u8]) -> Option<Self> {
        let [w, h, levels, etc1s, alpha] = describe(file)?;
        let packed = Self { file: file.into(), w, h, levels, etc1s: etc1s != 0, alpha: alpha != 0, made: RefCell::default() };
        let formats = expected();
        if formats != 0 {
            let made = packed.make(packed.pick(formats))?;
            *packed.made.borrow_mut() = Some(made);
        }
        Some(packed)
    }

    fn pick(&self, formats: u32) -> Format {
        let has = |f: u32| formats & f != 0;
        if self.etc1s {
            // ETC1S gains nothing from ASTC's better blocks, and costs half in ETC2.
            match self.alpha {
                _ if has(BC7) => Format::Bc7,
                true if has(ETC2) => Format::Etc2Rgba,
                false if has(ETC2) => Format::Etc2Rgb,
                true if has(S3TC) => Format::Bc3,
                false if has(S3TC) => Format::Bc1,
                _ if has(ASTC) => Format::Astc,
                _ => Format::Rgba,
            }
        } else if has(ASTC) {
            Format::Astc
        } else if has(BC7) {
            Format::Bc7
        } else if has(ETC2) {
            if self.alpha { Format::Etc2Rgba } else { Format::Etc2Rgb }
        } else {
            // BC1 and BC3 lose too much of UASTC's normals.
            Format::Rgba
        }
    }

    fn make(&self, format: Format) -> Option<(Format, Vec<u8>)> {
        let size = (0..self.levels).map(|l| {
            let (row, rows) = format.rows((self.w >> l).max(1), (self.h >> l).max(1));
            row * rows
        });
        let mut out = vec![0; size.sum()];
        transcode(&self.file, format, &mut out)?;
        Some((format, out))
    }
}

impl Texture {
    /// A map from an image file: PNG, JPEG, WebP, or KTX2 / Basis (feature `ktx2`), which stays
    /// compressed on the GPU with the levels it brings. Give KTX2 files their mipmaps: one without them
    /// is unpacked, and so is a cutout (`with_alpha_coverage`). A texture may be read on any
    /// thread and moved to the world's.
    pub fn decode(encoded: &[u8], repeat: bool) -> Option<Self> {
        if available() && encoded.starts_with(b"\xabKTX 20\xbb") {
            return Some(Self::packed(Packed::read(encoded)?, repeat));
        }
        let (rgba, w, h) = crate::scene::decode_image(encoded)?;
        Some(Self::rgba(w as i32, h as i32, rgba, repeat))
    }

    pub(crate) fn packed(packed: Packed, repeat: bool) -> Self {
        let whole = packed.levels > 1 || packed.w.max(packed.h) == 1;
        let mut t = Self {
            w: packed.w as i32,
            h: packed.h as i32,
            rgba: Vec::new(),
            dirty: Cell::new(None),
            repeat,
            coverage: None,
            packed: Some(packed),
            reformed: Cell::new(false),
        };
        if !whole {
            t.unpack();
        }
        t
    }

    /// To plain pixels, for changes a compressed texture cannot take. They match what the file holds.
    pub(crate) fn unpack(&mut self) {
        if let Some(packed) = self.packed.take() {
            let size = (packed.w * packed.h * 4) as usize;
            self.rgba = packed.make(Format::Rgba).map_or_else(|| vec![255; size], |(_, mut v)| {
                v.truncate(size);
                v
            });
            self.reformed.set(true);
            self.dirty.set(Some([0, 0, self.w, self.h]));
        }
    }

    /// The levels of a compressed texture for a device that samples `formats`, handed out for one
    /// upload. `None` for plain pixels.
    pub(crate) fn blocks(&self, formats: u32) -> Option<(Format, u32, Vec<u8>)> {
        let packed = self.packed.as_ref()?;
        let format = packed.pick(formats);
        let made = packed.made.take().filter(|m| m.0 == format).or_else(|| packed.make(format));
        // The file was read once: what fails now is memory. White, as a missing texture.
        let (_, data) = made.unwrap_or_else(|| (format, Vec::new()));
        if data.is_empty() {
            return Some((Format::Rgba, 1, vec![255; (packed.w * packed.h * 4) as usize]));
        }
        Some((format, packed.levels, data))
    }
}

#[cfg(all(test, feature = "ktx2"))]
#[path = "packed_tests.rs"]
mod tests;
