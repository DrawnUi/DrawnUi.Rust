use super::*;

const UASTC: &[u8] = include_bytes!("../../tests/assets/small_uastc.ktx2");
const ETC1S: &[u8] = include_bytes!("../../tests/assets/small_etc1s.ktx2");
const ETC1S_ALPHA: &[u8] = include_bytes!("../../tests/assets/small_etc1s_alpha.ktx2");
const TINY: &[u8] = include_bytes!("../../examples/atelier/test-uastc.ktx2");

#[test]
fn each_device_gets_blocks_it_reads_with_all_levels() {
    // Blocks of 64, 32, 16, 8, 4, 2 and 1 pixels.
    let blocks = 256 + 64 + 16 + 4 + 1 + 1 + 1;
    let pixels = 4 * (4096 + 1024 + 256 + 64 + 16 + 4 + 1);
    let cases = [
        (UASTC, ASTC | ETC2, Format::Astc, 16 * blocks),
        (UASTC, BC7 | S3TC, Format::Bc7, 16 * blocks),
        (UASTC, ETC2, Format::Etc2Rgba, 16 * blocks),
        (UASTC, S3TC, Format::Rgba, pixels),
        (UASTC, 0, Format::Rgba, pixels),
        (ETC1S, ASTC | ETC2, Format::Etc2Rgb, 8 * blocks),
        (ETC1S, BC7 | S3TC, Format::Bc7, 16 * blocks),
        (ETC1S, S3TC, Format::Bc1, 8 * blocks),
        (ETC1S_ALPHA, ETC2, Format::Etc2Rgba, 16 * blocks),
        (ETC1S_ALPHA, S3TC, Format::Bc3, 16 * blocks),
    ];
    for (file, device, format, size) in cases {
        let t = Texture::decode(file, true).unwrap();
        assert_eq!((t.w, t.h), (64, 64));
        // A second upload, after a lost context, makes the same again.
        for _ in 0..2 {
            let (got, levels, data) = t.blocks(device).unwrap();
            assert_eq!((got, levels, data.len()), (format, 7, size));
            assert_eq!(got.levels(64, 64, levels, &data).map(|l| l.1).collect::<Vec<_>>(), [64, 32, 16, 8, 4, 2, 1]);
            assert!(data.iter().any(|&b| b != data[0]));
        }
    }
}

#[test]
fn changes_and_cutouts_go_through_pixels() {
    let plain = crate::codecs::decode(UASTC).unwrap().0;
    let mut t = Texture::decode(UASTC, true).unwrap();
    t.update(0, 0, 1, 1, &[1, 2, 3, 4]);
    assert!(t.packed.is_none() && t.reformed.get());
    assert_eq!(t.rgba[..4], [1, 2, 3, 4]);
    assert_eq!(t.rgba[4..], plain[4..]);
    let cut = Texture::decode(UASTC, true).unwrap().with_alpha_coverage(0.5);
    assert_eq!(cut.rgba, plain);
    // Without levels in the file the GPU makes them, from pixels.
    let tiny = Texture::decode(TINY, false).unwrap();
    assert!(tiny.packed.is_none() && tiny.rgba.len() == 256);
}

#[test]
fn a_texture_is_read_on_any_thread_and_a_broken_one_refused() {
    let t = std::thread::spawn(|| Texture::decode(ETC1S, true)).join().unwrap().unwrap();
    assert!(t.packed.is_some());
    for end in (0..UASTC.len()).step_by(97) {
        assert!(Texture::decode(&UASTC[..end], true).is_none(), "{end}");
    }
}

#[test]
fn a_model_file_is_read_ahead_on_another_thread() {
    use crate::world::{Camera3D, GlbFile3D, World3D};
    let bytes = include_bytes!("../../tests/assets/snake100.glb").to_vec();
    let mut now = World3D::new(Camera3D::perspective(45., 0.1, 10.));
    let same = now.import_glb_copies(&bytes, 2).unwrap();
    let file = std::thread::spawn(move || GlbFile3D::read(bytes)).join().unwrap().unwrap();
    let mut later = World3D::new(Camera3D::perspective(45., 0.1, 10.));
    let got = later.import_file(file, 2).unwrap();
    assert_eq!(format!("{got:?}"), format!("{same:?}"));
    assert_eq!(later.textures.len(), now.textures.len());
    assert!(GlbFile3D::read(b"glTF".to_vec()).is_err());

    // The same a step at a time, one picture each.
    let bytes = include_bytes!("../../tests/assets/snake100.glb").to_vec();
    assert!(GlbFile3D::open(b"glTF".to_vec()).is_err());
    let mut reading = GlbFile3D::open(bytes).unwrap();
    let count = reading.progress().1;
    let mut steps = 0;
    let file = loop {
        steps += 1;
        if let Some(file) = reading.step(0.).unwrap() {
            break file;
        }
        assert_eq!(reading.progress(), (steps, count));
    };
    assert_eq!(steps, count + 1);
    assert!(reading.step(0.).unwrap().is_none(), "done once");
    let mut stepped = World3D::new(Camera3D::perspective(45., 0.1, 10.));
    assert_eq!(format!("{:?}", stepped.import_file(file, 2).unwrap()), format!("{same:?}"));
    assert_eq!(stepped.textures.len(), now.textures.len());
}
