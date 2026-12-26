use std::{env, fs, path::Path};

// Windows: the exe's icon (resource 1), shown by Explorer, the window and the taskbar.
// Desktop: the assets go next to the exe, where drawnui reads them first, so the app also runs
// when it is started from another folder. Linux reads the window icon from icon.ico next to the exe.
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=assets");
    // The build machine runs this script: look at the target, not at the host. The web build
    // takes its assets and favicon from web.ps1 / web.sh, Android from the APK.
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target == "emscripten" || target == "android" {
        return;
    }
    if target == "windows" {
        embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
    // OUT_DIR is target/<profile>/build/<package>-<hash>/out (newer cargo: .../build/<package>/<hash>/out); the exe
    // is in the folder that holds `build`.
    let out = env::var("OUT_DIR").unwrap();
    let exe_folder = Path::new(&out).ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(Path::parent).unwrap();
    copy_folder(Path::new("assets"), &exe_folder.join("assets"));
    if target == "linux" {
        fs::copy("icon.ico", exe_folder.join("icon.ico")).unwrap();
    }
    if target == "windows" && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        copy_vc_runtime(exe_folder);
    }
}

/// Skia is built against Microsoft's dynamic C++ runtime, so the exe needs msvcp140.dll,
/// vcruntime140.dll and vcruntime140_1.dll. PCs without the Visual C++ Redistributable lack them:
/// copied next to the exe from the build machine's Visual Studio, ship them with the app (Microsoft
/// allows this app-local copy). The rest of the C runtime (UCRT) is part of Windows 10 and 11.
fn copy_vc_runtime(exe_folder: &Path) {
    const DLLS: [&str; 3] = ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"];
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        _ => return,
    };
    // VCToolsRedistDir in a Developer prompt, else the newest Visual Studio found.
    let mut roots: Vec<std::path::PathBuf> = env::var_os("VCToolsRedistDir").map(Into::into).into_iter().collect();
    for base in ["C:/Program Files/Microsoft Visual Studio", "C:/Program Files (x86)/Microsoft Visual Studio"] {
        for version in fs::read_dir(base).into_iter().flatten().flatten() {
            for edition in fs::read_dir(version.path()).into_iter().flatten().flatten() {
                let msvc = edition.path().join("VC/Redist/MSVC");
                let mut found: Vec<_> = fs::read_dir(&msvc).into_iter().flatten().flatten().map(|e| e.path()).collect();
                found.sort();
                roots.extend(found.into_iter().rev());
            }
        }
    }
    for root in roots {
        let Some(crt) = fs::read_dir(root.join(arch)).into_iter().flatten().flatten().map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".CRT")))
        else { continue };
        if DLLS.iter().all(|d| crt.join(d).exists()) {
            for d in DLLS {
                fs::copy(crt.join(d), exe_folder.join(d)).unwrap();
            }
            return;
        }
    }
    println!("cargo:warning=Visual C++ runtime DLLs not found: ship msvcp140.dll, vcruntime140.dll and vcruntime140_1.dll with the app, or have users install the Visual C++ Redistributable");
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copy_folder(&source, &target);
        } else {
            fs::copy(&source, &target).unwrap();
        }
    }
}
