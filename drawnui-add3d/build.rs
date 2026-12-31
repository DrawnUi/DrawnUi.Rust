//! The post passes' GLSL lives in `shaders/` as one text for every backend. This composes each
//! program (resolving `//!include`) into OUT_DIR, and on Apple targets translates it to MSL with
//! naga while the crate builds: the Metal path then embeds ready MSL, so the app carries no
//! translator and pays nothing at start-up, as a game prepares its shaders before it runs.
use std::path::{Path, PathBuf};

/// The same translator the Vulkan path uses, included rather than copied: one implementation of
/// the GL preprocessing, the binding map and the uniform block layout, for both.
// The build script needs only the MSL half of it; the SPIR-V half and the layout reader are for
// the Vulkan path, so they are dead code here and would print a warning each.
#[allow(dead_code)]
#[path = "src/render/vk_glsl.rs"]
mod vk_glsl;

/// Every post program: its file, and the entry points the Metal path asks for.
const PROGRAMS: &[(&str, &str)] = &[
    ("post_vs", "post_down_fs"),
    ("post_vs", "post_up_fs"),
    ("post_vs", "post_last_fs"),
    ("post_vs", "post_tiles_fs"),
    ("post_vs", "post_near_fs"),
    ("post_vs", "post_blur_fs"),
    ("post_vs", "post_ao_fs"),
    ("post_vs", "post_ao_blur_fs"),
    ("post_vs", "post_shafts_fs"),
    ("post_vs", "post_dof_fs"),
    ("env_background_vs", "env_background_fs"),
    ("main_vs", "main_fs"),
];

/// A shader's text with every `//!include <file>` line replaced by that file, exactly, with LF
/// line ends whatever the checkout has (render.rs finds markers such as `//DUI_SLOTS` with their
/// line end in it).
fn compose(dir: &Path, name: &str) -> String {
    let text = std::fs::read_to_string(dir.join(format!("{name}.glsl"))).unwrap_or_else(|e| panic!("shaders/{name}.glsl: {e}"));
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        match line.strip_prefix("//!include ") {
            Some(rest) => out.push_str(&std::fs::read_to_string(dir.join(rest.trim())).unwrap_or_else(|e| panic!("shaders/{}: {e}", rest.trim()))),
            None => out.push_str(line),
        }
    }
    out.replace("\r\n", "\n")
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("emscripten") {
        compile_web("drawnui_add3d_web");
    }
    println!("cargo:rustc-check-cfg=cfg(drawnui_maui_bridge)");
    // World3D GPU backend. Apple targets draw with Metal, except the macOS library built for the
    // .NET OpenTK head (feature net-world-gl), which draws on that window's OpenGL context.
    println!("cargo:rustc-check-cfg=cfg(world_metal)");
    println!("cargo:rustc-check-cfg=cfg(mac_gl)");
    let apple = std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("apple");
    let mac_gl = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") && std::env::var_os("CARGO_FEATURE_NET_WORLD_GL").is_some();
    if mac_gl {
        println!("cargo:rustc-cfg=mac_gl");
    } else if apple {
        println!("cargo:rustc-cfg=world_metal");
    }
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir")).join("shaders");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    // Naming any path turns off cargo's default "rerun when a source changes", so the script's
    // own inputs have to be named as well: the shaders, this file, and the included translator.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/render/vk_glsl.rs");
    // Naming the folder would watch only the folder entry, not the files in it: cargo would miss
    // every edit to a shader. Each file is named instead.
    for entry in std::fs::read_dir(&dir).expect("shaders folder").flatten() {
        println!("cargo:rerun-if-changed={}", entry.path().display());
    }
    let mut names: Vec<&str> = PROGRAMS.iter().flat_map(|(vs, fs)| [*vs, *fs]).collect();
    names.sort_unstable();
    names.dedup();
    for name in &names {
        std::fs::write(out.join(format!("{name}.glsl")), compose(&dir, name)).expect("write glsl");
    }
    // Only Apple needs MSL, and only Apple pays for making it.
    if !matches!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos") | Ok("ios")) {
        return;
    }
    for (vs, fs) in PROGRAMS {
        let (vs_text, fs_text) = (compose(&dir, vs), compose(&dir, fs));
        match vk_glsl::translate_msl(&vs_text, &fs_text) {
            // One file per stage: naga calls both entry points "main" and gives each its own
            // `main_Input` struct, so the two texts cannot share one Metal library.
            Ok(t) => {
                std::fs::write(out.join(format!("{fs}.vs.metal")), &t.vs).expect("write vs msl");
                std::fs::write(out.join(format!("{fs}.fs.metal")), &t.fs).expect("write fs msl");
                std::fs::write(out.join(format!("{fs}.entries")), format!("{}\n{}\n", t.vs_entry, t.fs_entry)).expect("write entries");
                std::fs::write(out.join(format!("{fs}.layout.rs")), layout(&t)).expect("write layout");
                std::fs::write(out.join(format!("{fs}.textures.rs")), textures(&t)).expect("write textures");
            }
            Err(e) => panic!("{vs} + {fs} will not translate to MSL: {e}"),
        }
    }
}

/// The program's uniform block and textures as Rust the Metal path includes: one entry per uniform
/// the shader kept, so writing a value by name needs no lookup table written by hand.
///
/// Every post uniform is a scalar, a vec2 or a vec4; none is a vec3 and none is an array, so
/// naga's declared offsets are also the offsets its Metal backend writes. A vec3 or an array here
/// would need the layout simulating instead, because the backend pads to the declared offset but
/// counts those two differently from what it writes.
fn layout(t: &vk_glsl::TranslatedMsl) -> String {
    let mut out = String::from("&[");
    for (i, block) in t.blocks.iter().enumerate() {
        let mut members: Vec<(&String, &vk_glsl::Member)> = block.members.iter().collect();
        members.sort_by_key(|(_, m)| m.offset);
        out.push_str(&format!("\n    // block {i}, {} bytes\n", block.size));
        for (name, m) in members {
            out.push_str(&format!(
                "    PostUniform {{ name: std::borrow::Cow::Borrowed({name:?}), block: {i}, offset: {}, int: {}, rows: {}, columns: {}, count: {}, stride: {} }},\n",
                m.offset, m.int, m.rows, m.columns, m.count, m.stride
            ));
        }
    }
    out.push_str("]\n");
    out
}

/// The program's textures in the order the Metal path binds them: the slot is the GL sampler's
/// place, so a name is enough to set the right texture and sampler.
fn textures(t: &vk_glsl::TranslatedMsl) -> String {
    let mut out = String::from("&[");
    for tex in &t.textures {
        out.push_str(&format!("\n    PostTexture {{ name: std::borrow::Cow::Borrowed({:?}), slot: {} }},", tex.name, tex.binding / 2));
    }
    out.push_str("\n]\n");
    out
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
