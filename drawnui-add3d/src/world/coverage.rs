//! Straight RGBA cutout mipmaps. Only allocated while uploading a texture.
use super::Texture;

impl Texture {
    /// Decode two same-size images and replace alpha with mask red, retaining straight RGB.
    pub fn decode_with_alpha(color: &[u8], mask: &[u8], repeat: bool) -> Option<Self> {
        let (mut rgba, w, h) = crate::scene::decode_image(color)?;
        let (alpha, mw, mh) = crate::scene::decode_image(mask)?;
        if (w, h) != (mw, mh) {
            return None;
        }
        for (a, m) in rgba[3..].iter_mut().step_by(4).zip(alpha.iter().step_by(4)) {
            *a = *m;
        }
        Some(Self::rgba(w as i32, h as i32, rgba, repeat))
    }

    /// Preserve fraction of pixels passing alpha >= cutoff at each mip level.
    /// Match material discard threshold. For straight-alpha cutouts, not blended surfaces.
    pub fn with_alpha_coverage(mut self, cutoff: f32) -> Self {
        assert!(cutoff > 0. && cutoff <= 1., "alpha cutoff must be in (0,1]");
        self.unpack();
        self.coverage = Some((cutoff * 255.).ceil() as u8);
        self
    }

    /// Emit each lower level once. Keep uncorrected averages for filtering next level.
    pub(crate) fn coverage_levels(&self, mut upload: impl FnMut(i32, i32, i32, &[u8])) {
        let Some(limit) = self.coverage else { return };
        let mut w = self.w as usize;
        let mut h = self.h as usize;
        let total = w * h;
        let passed = self
            .rgba
            .iter()
            .skip(3)
            .step_by(4)
            .filter(|&&v| v >= limit)
            .count();
        let mut previous = Vec::new();
        let mut level = 1;
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let pixels = if level == 1 { &self.rgba } else { &previous };
            let raw = reduce(pixels, w, h, nw, nh);
            let mut corrected = raw.clone();
            let target =
                ((passed as u64 * (nw * nh) as u64 + total as u64 / 2) / total as u64) as usize;
            preserve(&mut corrected, limit, target);
            upload(level, nw as i32, nh as i32, &corrected);
            previous = raw;
            level += 1;
            w = nw;
            h = nh;
        }
    }
}

// Integer area weights cover odd final rows and columns. RGB uses alpha weights
// so transparent background colors do not leak into surviving leaves.
fn reduce(src: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    if w == 2 * nw && h == 2 * nh {
        // Exact 2x2 footprint. Avoid coordinate division and 64-bit weights on
        // common power-of-two assets, especially on WebAssembly.
        let mut out = vec![0; nw * nh * 4];
        for (rows, dst) in src.chunks_exact(w * 8).zip(out.chunks_exact_mut(nw * 4)) {
            let (top, bottom) = rows.split_at(w * 4);
            for ((a, b), pixel) in top
                .chunks_exact(8)
                .zip(bottom.chunks_exact(8))
                .zip(dst.chunks_exact_mut(4))
            {
                let weights = [a[3] as u32, a[7] as u32, b[3] as u32, b[7] as u32];
                let sum = weights.iter().sum::<u32>();
                if sum == 0 {
                    continue;
                }
                for k in 0..3 {
                    let color = a[k] as u32 * weights[0]
                        + a[k + 4] as u32 * weights[1]
                        + b[k] as u32 * weights[2]
                        + b[k + 4] as u32 * weights[3];
                    pixel[k] = ((color + sum / 2) / sum) as u8;
                }
                pixel[3] = ((sum + 2) / 4) as u8;
            }
        }
        return out;
    }
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let mut rgb = [0u64; 3];
            let mut alpha = 0u64;
            for sy in y * h / nh..((y + 1) * h).div_ceil(nh) {
                let wy = ((sy + 1) * nh).min((y + 1) * h) - (sy * nh).max(y * h);
                for sx in x * w / nw..((x + 1) * w).div_ceil(nw) {
                    let wx = ((sx + 1) * nw).min((x + 1) * w) - (sx * nw).max(x * w);
                    let pos = (sy * w + sx) * 4;
                    let a = src[pos + 3] as u64 * wx as u64 * wy as u64;
                    alpha += a;
                    for k in 0..3 {
                        rgb[k] += src[pos + k] as u64 * a;
                    }
                }
            }
            for c in rgb {
                out.push(((c + alpha / 2) / alpha.max(1)) as u8);
            }
            let area = (w * h) as u64;
            out.push(((alpha + area / 2) / area) as u8);
        }
    }
    out
}

// Select threshold by histogram instead of sorting all pixels. Spread ties evenly
// across the level. Never manufacture coverage where all source texels were empty.
fn preserve(pixels: &mut [u8], limit: u8, target: usize) {
    let mut hist = [0usize; 256];
    for &a in pixels.iter().skip(3).step_by(4) {
        hist[a as usize] += 1;
    }
    if hist[limit as usize..].iter().sum::<usize>() == target {
        for a in pixels.iter_mut().skip(3).step_by(4).filter(|a| **a >= limit) {
            *a = 255;
        }
        return;
    }
    let mut above = 0;
    let mut pivot = 1usize;
    for a in (1..=255).rev() {
        if above + hist[a] >= target && hist[a] > 0 {
            pivot = a;
            break;
        }
        above += hist[a];
    }
    let tied = hist[pivot];
    let mut error = tied / 2;
    let take = target.saturating_sub(above).min(tied);
    for a in pixels.iter_mut().skip(3).step_by(4) {
        let value = *a as usize;
        if value == 0 {
            continue;
        }
        let pass = if value == pivot {
            error += take;
            if error >= tied {
                error -= tied;
                true
            } else {
                false
            }
        } else {
            value > pivot
        };
        // Passing texels become opaque: a value just at the limit would fall under it
        // once bilinear and trilinear filtering blend it with its transparent neighbours.
        if pass {
            *a = 255;
        }
        if !pass && *a >= limit {
            *a = limit - 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_coverage_tracks_base_without_color_bleed() {
        let mut texture = Texture::rgba(
            16,
            16,
            (0..256)
                .flat_map(|i| {
                    if i % 4 == 0 {
                        [25, 190, 37, 255]
                    } else {
                        [255, 0, 0, 0]
                    }
                })
                .collect(),
            false,
        )
        .with_alpha_coverage(0.45);
        let mut counts = vec![];
        texture.coverage_levels(|_, w, h, bytes| {
            let live = bytes.chunks_exact(4).filter(|p| p[3] >= 115).count();
            counts.push((w, h, live));
            for p in bytes.chunks_exact(4).filter(|p| p[3] > 0) {
                assert_eq!(&p[..3], &[25, 190, 37]);
            }
        });
        assert_eq!(counts, [(8, 8, 16), (4, 4, 4), (2, 2, 1), (1, 1, 0)]);
        texture.update(0, 0, 16, 16, &[255; 16 * 16 * 4]);
        texture.coverage_levels(|_, _, _, bytes| assert!(bytes.iter().all(|&c| c == 255)));
    }

    #[test]
    fn odd_and_thin_mips_include_terminal_texels() {
        let mut data = vec![0; 7 * 4];
        data[24..].copy_from_slice(&[255, 100, 1, 255]);
        for (w, h) in [(7, 1), (1, 7)] {
            let t = Texture::rgba(w, h, data.clone(), false);
            t.coverage_levels(|_, _, _, _| panic!("ordinary textures keep hardware mipmaps"));
            let mut levels = vec![];
            t.with_alpha_coverage(0.5).coverage_levels(|l, w, h, rgba| {
                assert_eq!(rgba.len(), (w * h * 4) as usize);
                assert_eq!(&rgba[rgba.len() - 4..rgba.len() - 1], &[255, 100, 1]);
                levels.push((l, w * h));
            });
            assert_eq!(levels, [(1, 3), (2, 1)]);
        }
    }

    #[test]
    fn decode_uses_red_as_alpha_and_preserves_straight_rgb() {
        use drawnui::skia::{self, Color};
        fn jpeg(size: i32, color: Color) -> skia::Data {
            let mut surface = skia::surfaces::raster_n32_premul((size, size)).unwrap();
            surface.canvas().clear(color);
            surface
                .image_snapshot()
                .encode(None, skia::EncodedImageFormat::JPEG, 97)
                .unwrap()
        }
        let rgb = jpeg(4, Color::from_rgb(33, 200, 40));
        let mask = jpeg(4, Color::from_rgb(76, 140, 15));
        let t = Texture::decode_with_alpha(rgb.as_bytes(), mask.as_bytes(), true).unwrap();
        let a = Texture::decode(mask.as_bytes(), false).unwrap();
        let b = Texture::decode(rgb.as_bytes(), false).unwrap();
        assert!(t.repeat);
        assert_eq!(t.rgba[3], a.rgba[0]);
        assert_eq!(&t.rgba[..3], &b.rgba[..3]);
        assert!(
            Texture::decode_with_alpha(rgb.as_bytes(), jpeg(2, Color::WHITE).as_bytes(), false)
                .is_none()
        );
        assert!(Texture::decode_with_alpha(&[], mask.as_bytes(), false).is_none());
    }
}
