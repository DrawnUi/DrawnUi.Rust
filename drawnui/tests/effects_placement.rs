//! Shader effects on a control placed inside a larger slot, and a two-texture effect over frames
//! (DrawnUi.Net ShaderEffectClippedDestinationTests, d3003020d).

use drawnui::prelude::*;
use drawnui::skia::{EncodedImageFormat, surfaces};
use drawnui::testing::Headless;

const GREEN: &str = "uniform shader iImage1; half4 main(float2 p) { return half4(0, 1, 0, 1); }";

fn host<T: Control>(content: Build<T>) -> Headless<()> {
    let ui = Ui::new((), |_| SkiaLayout::new().fill().children(content)).background(Color::BLACK);
    let mut host = Headless::new(ui, 200, 100, 1.0);
    host.settle();
    host
}

fn png(color: Color) -> Vec<u8> {
    let mut surface = surfaces::raster_n32_premul((8, 8)).expect("surface");
    surface.canvas().clear(color);
    surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None).expect("png").as_bytes().to_vec()
}

/// The effect covers the control's own rect, not the slot its parent gives it: a 100 x 60 block
/// with a margin, and one centered in the full width, with every cache.
#[test]
fn an_effect_on_a_placed_child_covers_the_child_only() {
    for cache in [CacheType::None, CacheType::Operations, CacheType::Image] {
        let margin = SkiaLayout::new().width_request(100).height_request(60).margin(Thickness::new(40.0, 20.0, 0.0, 0.0)).background_color(Color::RED);
        let mut host1 = host(margin.use_cache(cache).visual_effect(SkiaShaderEffect::new().shader_code(GREEN)));
        assert_eq!(host1.pixel(60, 50), Color::GREEN, "{cache:?} margin: inside");
        for (x, y) in [(10, 10), (39, 50), (60, 19), (141, 50), (60, 81)] {
            assert_eq!(host1.pixel(x, y), Color::BLACK, "{cache:?} margin: ({x}, {y}) outside the child");
        }
        let centered = SkiaLayout::new().width_request(100).height_request(60).horizontal_options(LayoutOptions::Center).background_color(Color::RED);
        let mut host2 = host(centered.use_cache(cache).visual_effect(SkiaShaderEffect::new().shader_code(GREEN)));
        assert_eq!(host2.pixel(100, 30), Color::GREEN, "{cache:?} centered: inside");
        for (x, y) in [(10, 30), (49, 30), (151, 30), (190, 30)] {
            assert_eq!(host2.pixel(x, y), Color::BLACK, "{cache:?} centered: ({x}, {y}) outside the child");
        }
    }
}

/// A two-texture effect keeps reading its primary source on every frame, not only the first.
#[test]
fn a_two_texture_effect_reads_its_primary_source_on_every_frame() {
    let code = "
uniform shader iImage1;
uniform shader iImage2;
uniform float2 iOffset;
uniform float iTime;
half4 main(float2 p) { half4 a = iImage1.eval(p - iOffset); half4 b = iImage2.eval(p - iOffset); return half4(a.r, b.g, 0, 1); }";
    for cache in [CacheType::None, CacheType::Image] {
        let effect = SkiaShaderEffect::animated().shader_code(code).primary_source("red.png").secondary_source("green.png");
        let block = SkiaLayout::new().width_request(100).height_request(60).margin(Thickness::new(40.0, 20.0, 0.0, 0.0));
        let mut host = host(block.use_cache(cache).visual_effect(effect));
        host.deliver_images(|source| match source {
            "red.png" => Some(png(Color::RED)),
            "green.png" => Some(png(Color::GREEN)),
            _ => None,
        });
        host.settle();
        for frame in 0..5 {
            host.frame_after(16.0);
            assert_eq!(host.pixel(60, 50), Color::YELLOW, "{cache:?} frame {frame}");
        }
    }
}
