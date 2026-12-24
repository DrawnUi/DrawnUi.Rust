//! drawnui_codecs: the .NET asset decoders on their own (meshopt buffers and KTX2), for heads
//! that load libraries. The same dui_decode_v1 as the Add3D native library; no UI, graphics or Skia.
#[path = "../../drawnui-add3d/src/codecs.rs"]
mod codecs;
#[path = "../../drawnui-add3d/src/net_codecs.rs"]
mod net_codecs;
