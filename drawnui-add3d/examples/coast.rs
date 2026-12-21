//! cargo run --release -p drawnui-add3d --example coast
#[cfg(any(windows, target_os = "ios", target_os = "macos", target_os = "emscripten"))]
#[path = "coast/mod.rs"]
mod coast;
#[cfg(any(windows, target_os = "ios", target_os = "macos", target_os = "emscripten"))]
fn main() {
    coast::run()
}
#[cfg(not(any(windows, target_os = "ios", target_os = "macos", target_os = "emscripten")))]
fn main() {
    eprintln!("Coast currently requires macOS Metal, Windows OpenGL 3.3 or Emscripten WebGL2");
}
