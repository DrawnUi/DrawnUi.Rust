//! Coast on the iPhone: `dev/ios/run-device.sh --release --example coast-ios`.
#[cfg(target_os = "ios")]
#[path = "../../../../drawnui-add3d/examples/coast/mod.rs"]
mod coast;

fn main() {
    #[cfg(target_os = "ios")]
    coast::run();
}
