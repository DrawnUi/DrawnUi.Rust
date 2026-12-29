//! Matches net.drawnui.worldsmoke --ez combined true on BV8800 at 3x.
#![cfg(target_os = "android")]
use drawnui::prelude::*;

#[path = "../../src/scenes.rs"]
mod scenes;

/// `adb shell setprop debug.drawnui.zone 0|1`: a still frame (the hand held at update 120), and
/// with 1 a local environment zone around the dial (green sky, red ground), for zone pictures.
fn zone_prop() -> Option<bool> {
    prop(c"debug.drawnui.zone").map(|v| v == 1)
}

/// The first digit of a system property, `None` when it is not set.
fn prop(name: &std::ffi::CStr) -> Option<u8> {
    unsafe extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }
    let mut v = [0 as std::ffi::c_char; 92];
    let n = unsafe { __system_property_get(name.as_ptr(), v.as_mut_ptr()) };
    (n > 0).then(|| (v[0] as u8).wrapping_sub(b'0'))
}

#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    drawnui::run_sized("WorldCheck", 360., 715., || {
        Box::new(Ui::new((), |_| {
            if let Some(n) = prop(c"debug.drawnui.post").filter(|n| (1..=6).contains(n)) {
                eprintln!("WorldCheck post {n}");
                return SkiaLayout::new().fill().background_color(drawnui::skia::Color::BLACK).children(scenes::post_picture::<()>(n, 512. / 3.));
            }
            let dial = scenes::world(zone_prop());
            SkiaLayout::new().fill().children(dial)
        }))
    });
}
