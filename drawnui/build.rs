//! Windows (x64, ARM64, x86): puts ANGLE (libEGL.dll, libGLESv2.dll) next to the app's
//! executable; the host draws through it by default. Direct3D's shader compiler
//! (d3dcompiler_47.dll) comes with Windows. License: angle/LICENSE.ANGLE.txt.

use std::path::PathBuf;

/// The ANGLE build shipped with the crate, one folder per architecture: 2.1.26626 (git
/// a4490148bd3d), from the official Electron 40.8.0 Windows releases. Swap the files to change it.
const ANGLE_DIR: &str = "angle";
const ANGLE_FILES: [&str; 2] = ["libEGL.dll", "libGLESv2.dll"];

fn main() {
    println!("cargo:rerun-if-changed={ANGLE_DIR}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => return,
    };
    let source = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join(ANGLE_DIR).join(arch);
    // OUT_DIR is <profile>/build/drawnui-<hash>/out, or <profile>/build/drawnui/<hash>/out in newer
    // cargo: the executables are in <profile>, examples in <profile>/examples, tests in <profile>/deps.
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let Some(profile) = out.ancestors().find(|d| d.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()) else { return };
    for dir in [profile.to_path_buf(), profile.join("examples"), profile.join("deps")] {
        if !dir.is_dir() {
            continue;
        }
        for file in ANGLE_FILES {
            let (from, to) = (source.join(file), dir.join(file));
            let stale = std::fs::metadata(&to).and_then(|t| Ok((t.len(), std::fs::metadata(&from)?.len()))).map_or(true, |(a, b)| a != b);
            // A running app holds its copy: keep it, the next build copies again.
            if stale && let Err(e) = std::fs::copy(&from, &to) {
                println!("cargo:warning=ANGLE: {file} not copied to {} ({e})", dir.display());
            }
        }
    }
}
