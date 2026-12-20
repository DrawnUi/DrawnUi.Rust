//! The SkSL shaders and lights demo of the 3D add-on, on the desktop and in the browser.

// Release builds are a plain Windows app with no console window; debug builds keep the console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    shaders3d::run();
}
