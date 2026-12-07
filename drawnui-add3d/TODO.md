# drawnui-add3d TODO

## Mobile quality tier (drawnui-smart 2026-12-07; target Crowd 500 at 60 fps on BV8800, Mali-G57)

Steps, measured on the phone in order (`phone_lod.sh tier`), one switch per step:

1. Pixel ratio: `pixel_ratio(Option<f32>)`, done (7b6f631). Measure density / 2.0 / 1.5 / 1.0.
2. HDR target R11G11B10F: only scenes with bloom or motion blur use the half-float target; Crowd
   draws RGBA8 already. Vulkan `B10G11R11_UFLOAT_PACK32`, GL `R11F_G11F_B10F` (renderable with
   EXT_color_buffer_float). Build after the Crowd steps; measure on City with bloom.
3. MSAA: Vulkan resolves inside the pass already (transient multisampled images). GL blits from a
   renderbuffer (1.6 ms at 500); `noaa` changed nothing on GL. EXT_multisampled_render_to_texture
   only if GL stays a phone path.
4. Shadow taps: flag `taps4` (4 compared taps over the 16-tap footprint). Blob shadows for small
   casters: per-object option, after the numbers.
5. Precision: flag `mediump`: GL ES keeps the surfaces' mediump; Vulkan decorates the fragment
   values RelaxedPrecision (`vk_glsl::relax`, spirv-val clean on every surface variant). Light cap
   and a far-object cheap variant after the numbers.
6. Post off or cheap on the tier (bloom, motion blur).

Then: one `quality` switch with the steps that pay, default on phones only after Nick sees the
before/after captures. Names into drawnui-cross.

## Other

- Shadow map size follows the control's pixels (max side x 1.5, next power of two, 512 to 2048):
  the phone's Crowd view takes 2048. Arm advises 512 to 1024 on phones; pixel_ratio lowers it too.
- R11G11B10F has no alpha: the 3D frame is composited over the app's 2D background, so it fits
  only scenes that cover the whole frame (sky or environment behind). Not a general tier step.
