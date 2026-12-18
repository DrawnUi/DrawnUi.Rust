use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-env-changed=ADD3D_TRANSLATOR");
    let source = env::var_os("ADD3D_TRANSLATOR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../../drawnui-add3d/src/render/vk_glsl.rs"));
    println!("cargo:rerun-if-changed={}", source.display());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let code =
        fs::read_to_string(source).expect("Set ADD3D_TRANSLATOR to Add3D src/render/vk_glsl.rs");
    fs::write(out.join("vk_glsl.rs"), code).unwrap();
    fs::write(out.join("bridge.rs"), "#[allow(dead_code)] mod vk_glsl;").unwrap();
}
