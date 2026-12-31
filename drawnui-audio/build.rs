// The browser build plays through emscripten's OpenAL (Web Audio underneath): link it.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("emscripten") {
        println!("cargo:rustc-link-lib=openal");
        compile_web("drawnui_audio_web");
    }
}

/// Compiles `src/web.c` (EM_JS functions in the emscripten glue: no eval at run time) with emcc.
/// emsdk 6 on Windows ships emcc.exe / emar.exe only, older ones .bat files (cc-rs asks for the
/// .bat): the tool found on PATH, unless the build names its own.
fn compile_web(lib: &str) {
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
    build.file("src/web.c").compile(lib);
}
