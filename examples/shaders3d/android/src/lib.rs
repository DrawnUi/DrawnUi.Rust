//! The 3D shaders demo on Android: the activity starts the app here.

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    shaders3d::run();
}
