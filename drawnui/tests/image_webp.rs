//! WebP pictures on the desktop and phones: the host decodes them with Skia (`Images::decode`), a
//! still one with its transparency, an animated one frame by frame (SkiaGif), a broken file fails
//! as other formats do. The browser decodes pictures on the page.
#![cfg(not(target_os = "emscripten"))]

use drawnui::Images;
use drawnui::skia::Image;

// 64 x 32, lossless: the left half opaque red (220, 30, 30), the right half blue (30, 30, 220) at alpha 128.
const STILL: &[u8] = &[
    82, 73, 70, 70, 42, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 30, 0, 0, 0, 47, 63, 192, 7,
    16, 15, 48, 30, 23, 226, 190, 135, 239, 3, 255, 99, 9, 98, 193, 100, 254, 210, 33, 244, 70, 244, 63, 160,
    234, 27,
];
// 16 x 16, two frames: red for 100 ms, then blue for 200 ms.
const ANIMATED: &[u8] = &[
    82, 73, 70, 70, 136, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 88, 10, 0, 0, 0, 2, 0, 0, 0,
    15, 0, 0, 15, 0, 0, 65, 78, 73, 77, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 65, 78, 77, 70,
    42, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 15, 0, 0, 100, 0, 0, 2, 86, 80, 56, 76,
    17, 0, 0, 0, 47, 15, 192, 3, 0, 7, 80, 143, 114, 215, 163, 255, 129, 136, 232, 127, 0, 0, 65, 78,
    77, 70, 42, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 15, 0, 0, 200, 0, 0, 0, 86, 80,
    56, 76, 17, 0, 0, 0, 47, 15, 192, 3, 0, 7, 80, 143, 122, 148, 187, 255, 129, 136, 232, 127, 0, 0,
];

fn pixel(image: &Image, x: i32, y: i32) -> [u8; 4] {
    let info = image.image_info().with_dimensions((1, 1));
    let mut out = [0u8; 4];
    assert!(image.read_pixels(&info, &mut out, 4, (x, y), drawnui::skia::image::CachingHint::Disallow));
    out
}

#[test]
fn a_still_webp_decodes_with_its_transparency() {
    let decoded = Images::decode(STILL, 0, 0).expect("WebP decodes");
    assert_eq!((decoded.source_size.width, decoded.source_size.height), (64, 32));
    assert_eq!(pixel(&decoded.image, 5, 5), [220, 30, 30, 255]);
    // Premultiplied, as every picture the engine draws.
    assert_eq!(pixel(&decoded.image, 50, 5), [15, 15, 110, 128]);
}

#[test]
fn an_animated_webp_gives_every_frame_and_a_still_request_its_first() {
    let played = Images::decode_frames(ANIMATED).expect("WebP decodes");
    let frames = played.frames.expect("two frames");
    assert_eq!(frames.durations, [100, 200]);
    assert_eq!(pixel(&frames.images[0], 8, 8), [220, 30, 30, 255]);
    assert_eq!(pixel(&frames.images[1], 8, 8), [30, 30, 220, 255]);
    let first = Images::decode(ANIMATED, 0, 0).expect("WebP decodes");
    assert_eq!(pixel(&first.image, 8, 8), [220, 30, 30, 255]);
}

#[test]
fn a_broken_webp_fails_as_other_formats_do() {
    let broken = b"RIFF\x20\x00\x00\x00WEBPVP8 \x14\x00\x00\x00not a picture at all";
    assert!(Images::decode(broken, 0, 0).is_none());
    assert!(Images::decode(b"not a png either", 0, 0).is_none());
}
