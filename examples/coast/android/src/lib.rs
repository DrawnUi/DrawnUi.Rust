#[cfg(target_os = "android")]
#[path = "../../../../drawnui-add3d/examples/coast/mod.rs"]
mod coast;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    coast::run();
}
