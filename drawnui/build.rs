//! Windows (x64, ARM64, x86): puts ANGLE (libEGL.dll, libGLESv2.dll) next to the app's
//! executable, for `GpuBackend::Angle` (native OpenGL is the default and the fallback).
//! Direct3D's shader compiler (d3dcompiler_47.dll) comes with Windows. License:
//! angle/LICENSE.ANGLE.txt.
//!
//! The pair is downloaded once from a DrawnUi.Rust release made for the binaries, checked against
//! the SHA-256 below and kept in OUT_DIR. Offline or vendored builds: `DRAWNUI_ANGLE_DIR` names a
//! folder with the pair, nothing is downloaded. A failed download builds without ANGLE (a warning).

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

/// ANGLE 2.1.26626 (git a4490148bd3d), from the official Electron 40.8.0 Windows releases.
const ANGLE_VERSION: &str = "2.1.26626";
const ANGLE_URL: &str = "https://github.com/DrawnUi/DrawnUi.Rust/releases/download/angle-{version}/angle-{version}-win-{arch}.zip";
/// SHA-256 of each architecture's zip.
const ANGLE_SHA256: [(&str, &str); 3] = [
    ("x64", "0cae150903b9d19dc7407f2d4dbf11949831128f00aed7cefefffd00e383a64d"),
    ("arm64", "5b6eb978dc0983db9c9ae5bb405e8d93ddab957d78336a9617ba463188b47854"),
    ("x86", "563a3541394b2a4cb409fa8445a4534a52253b41c13e9877f88274b45d231a30"),
];
const ANGLE_FILES: [&str; 2] = ["libEGL.dll", "libGLESv2.dll"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DRAWNUI_ANGLE_DIR");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => return,
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let source = match std::env::var_os("DRAWNUI_ANGLE_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => match download(arch, &out) {
            Ok(dir) => dir,
            Err(e) => {
                println!("cargo:warning=ANGLE {ANGLE_VERSION} ({arch}) not downloaded: {e}. The app draws with native OpenGL; set DRAWNUI_ANGLE_DIR to a folder with libEGL.dll and libGLESv2.dll to use ANGLE.");
                return;
            }
        },
    };
    // OUT_DIR is <profile>/build/drawnui-<hash>/out, or <profile>/build/drawnui/<hash>/out in newer
    // cargo: the executables are in <profile>, examples in <profile>/examples, tests in <profile>/deps.
    let Some(profile) = out.ancestors().find(|d| d.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()) else { return };
    for dir in [profile.to_path_buf(), profile.join("examples"), profile.join("deps")] {
        // On a clean target these folders come later in the same build: made now.
        if std::fs::create_dir_all(&dir).is_err() {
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

/// The pair in `<OUT_DIR>/angle-<version>-<arch>`, downloaded and checked once.
fn download(arch: &str, out: &Path) -> Result<PathBuf, String> {
    let dir = out.join(format!("angle-{ANGLE_VERSION}-{arch}"));
    if ANGLE_FILES.iter().all(|f| dir.join(f).is_file()) {
        return Ok(dir);
    }
    let url = ANGLE_URL.replace("{version}", ANGLE_VERSION).replace("{arch}", arch);
    let zip = out.join(format!("angle-{ANGLE_VERSION}-win-{arch}.zip"));
    // curl comes with Windows 10 and later, and with every Linux / macOS cross-compiling host.
    let status = Command::new("curl").args(["-fsSL", "--retry", "3", "-o"]).arg(&zip).arg(&url).status().map_err(|e| format!("curl: {e}"))?;
    if !status.success() {
        return Err(format!("curl {url}: {status}"));
    }
    let bytes = std::fs::read(&zip).map_err(|e| e.to_string())?;
    let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    let expected = ANGLE_SHA256.iter().find(|(a, _)| *a == arch).map(|(_, h)| *h).unwrap_or_default();
    if hash != expected {
        let _ = std::fs::remove_file(&zip);
        return Err(format!("{url}: SHA-256 {hash}, expected {expected}"));
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // tar (bsdtar) reads zips on Windows 10 and later; unzip elsewhere.
    let unpacked = Command::new("tar").arg("-xf").arg(&zip).arg("-C").arg(&dir).status().is_ok_and(|s| s.success())
        || Command::new("unzip").arg("-oq").arg(&zip).arg("-d").arg(&dir).status().is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&zip);
    if !unpacked || !ANGLE_FILES.iter().all(|f| dir.join(f).is_file()) {
        return Err(format!("{} could not be unpacked", zip.display()));
    }
    Ok(dir)
}
