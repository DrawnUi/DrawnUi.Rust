//! The 3D add-on's GL ES 3.0 to Vulkan SPIR-V and Metal MSL translator (`drawnui-add3d`'s
//! `vk_glsl`, the same file) as a C library: DrawnUI for .NET draws its 3D programs on Android
//! Vulkan and on Apple Metal through it, so both engines translate the same text the same way.
//!
//! `dui_glsl_translate` takes the vertex and fragment texts and an optional cache folder, and
//! answers 0 with the program (SPIR-V of both stages, the uniform blocks' layout and the textures'
//! bindings, in `vk_glsl`'s cache format) or 1 with the compiler's message in UTF-8. The answer is
//! freed with `dui_glsl_free`. On Apple, `dui_glsl_translate_msl` answers the same for Metal.

#[path = "../../drawnui-add3d/src/render/vk_glsl.rs"]
#[allow(dead_code)]
mod vk_glsl;

#[path = "../../drawnui-add3d/src/render/glsl_c.rs"]
mod glsl_c;
