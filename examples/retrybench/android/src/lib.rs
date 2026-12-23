//! The retry bench as the native library of an Android activity (GameActivity).

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    retrybench::run();
}
