//! Links the C APIs of its dependencies into one static library. The functions themselves live in
//! drawnui-add3d (dui_world_*), drawnui-add3d-glsl (dui_glsl_*) and drawnui-audio-decode (dui_decoder_*).
#[cfg(target_vendor = "apple")]
pub use drawnui_add3d_glsl as _glsl;
pub use drawnui_audio_decode as _audio;
pub use drawnui_add3d as _world;
