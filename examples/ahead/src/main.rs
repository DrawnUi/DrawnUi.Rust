// drawnui-add3d's aheadcheck (default) and colorcheck (`?CHECK=color`) for the browser.
mod ahead {
    include!("../../../drawnui-add3d/examples/aheadcheck.rs");
    pub fn run() { main() }
}
mod color {
    include!("../../../drawnui-add3d/examples/colorcheck.rs");
}

fn main() {
    #[cfg(target_os = "emscripten")]
    let check = {
        unsafe extern "C" {
            fn emscripten_run_script_string(script: *const std::ffi::c_char) -> *const std::ffi::c_char;
        }
        let js = c"new URLSearchParams(location.search).get('CHECK')||''";
        unsafe { std::ffi::CStr::from_ptr(emscripten_run_script_string(js.as_ptr())) }.to_string_lossy().into_owned()
    };
    #[cfg(not(target_os = "emscripten"))]
    let check = std::env::var("CHECK").unwrap_or_default();
    if check == "color" { color::main() } else { ahead::run() }
}
