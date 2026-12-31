use std::{env, fs, path::Path};

// The exe's icon (resource 1): Explorer shows it, and drawnui shows it on the window and the taskbar.
// The assets go next to the exe: drawnui reads them from there first, so the app also runs when it
// is started from Explorer or a shortcut (another working folder).
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=assets");
    // A build script runs on the build machine: embed-resource looks at that one, not at the
    // target, and would link a Windows resource into the wasm build. The web build has a favicon
    // and copies its assets into its own output folder.
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target == "emscripten" {
        compile_web();
        return;
    }
    if target == "windows" {
        embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
    // OUT_DIR is target/<profile>/build/<package>-<hash>/out (newer cargo: .../build/<package>/<hash>/out); the exe
    // is in the folder that holds `build`.
    // ponytail: the workspace's exes share target/<profile>/assets, so a file two apps both have
    // must be the same file; give each app its own folder if that ever stops holding.
    let out = env::var("OUT_DIR").unwrap();
    let exe_folder = Path::new(&out).ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(Path::parent).unwrap();
    copy_folder(Path::new("assets"), &exe_folder.join("assets"));
    // Linux has no exe resources: drawnui reads the window icon from icon.ico next to the exe.
    if target == "linux" {
        fs::copy("icon.ico", exe_folder.join("icon.ico")).unwrap();
    }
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

/// Compiles `src/web.c` (EM_JS functions in the emscripten glue: no eval at run time) with emcc.
/// emsdk 6 on Windows ships emcc.exe / emar.exe only, older ones .bat files (cc-rs asks for the
/// .bat): the tool found on PATH, unless the build names its own.
fn compile_web() {
    println!("cargo:rerun-if-changed=src/web.c");
    let mut build = cc::Build::new();
    let tool = |name: &str| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).find_map(|dir| ["exe", "bat", ""].iter().map(|e| dir.join(name).with_extension(e)).find(|p| p.is_file()))
    };
    if std::env::var_os("CC_wasm32_unknown_emscripten").is_none()
        && std::env::var_os("CC").is_none()
        && let Some(emcc) = tool("emcc")
    {
        build.compiler(emcc);
    }
    if std::env::var_os("AR_wasm32_unknown_emscripten").is_none()
        && std::env::var_os("AR").is_none()
        && let Some(emar) = tool("emar")
    {
        build.archiver(emar);
    }
    build.file("src/web.c").compile("shaders3d_web");
}
