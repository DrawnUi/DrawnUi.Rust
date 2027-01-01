// drawnui-add3d's aheadcheck (default), colorcheck (`?CHECK=color`) and skslcheck
// (`?CHECK=sksl`) for the browser.
mod ahead {
    include!("../../../drawnui-add3d/examples/aheadcheck.rs");
    pub fn run() { main() }
}
mod color {
    include!("../../../drawnui-add3d/examples/colorcheck.rs");
}
mod sksl {
    include!("../../../drawnui-add3d/examples/skslcheck.rs");
}

fn main() {
    #[cfg(target_os = "emscripten")]
    let check = {
        // examples/ahead/src/web.c
        unsafe extern "C" {
            fn ahead_param(key: *const std::ffi::c_char, buf: *mut u8, cap: i32) -> i32;
        }
        let name = std::ffi::CString::new("CHECK").ok().unwrap();
        let mut buf = [0u8; 256];
        // SAFETY: a NUL-terminated key; the call writes at most `cap` bytes into the buffer.
        let n = unsafe { ahead_param(name.as_ptr(), buf.as_mut_ptr(), buf.len() as i32) }.clamp(0, buf.len() as i32 - 1) as usize;
        String::from_utf8_lossy(&buf[..n]).into_owned()
    };
    #[cfg(not(target_os = "emscripten"))]
    let check = std::env::var("CHECK").unwrap_or_default();
    match &check[..] {
        "color" => color::main(),
        "sksl" => sksl::main(),
        _ => ahead::run(),
    }
}
