# drawnui-add3d TODO

## Alpha: model post passes on the phone, edges 1.5% off .NET (drawnui-3d 2026-12-26)

BV8800, WorldCheck PostScene 3-6 (passes): Rust Vulkan and GL ES agree (0.00%) but differ from
.NET's Windows references by up to 1.5% of pixels, only on edges and outlines; .NET on the same
phone is within 0.14% (C:\t\post\bv8800-net\vulkan, gl; Rust: C:\t\post\bv8800). A quarter or
half pixel shift of the .NET picture does not explain it. At the alpha: save the control's own
pixels on the phone (not a screenshot crop), compare again, and check whether edge smoothing
(MSAA / the edge pass's pixel taps) is the same in both engines.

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
   and a far-object cheap variant: not built. Crowd sets no lights (the default light only) and
   its barrels sit at one distance from the camera, so neither changes Crowd's frame; build them
   when a scene with many lights or a deep view (City) is the target.
6. Post off or cheap on the tier (bloom, motion blur): Crowd has no post; same as above, for City.
7. Blob shadows (47b055d, abe403a, Metal ac0bcaf): `blob_shadows` / `set_blob_shadow`; measured
   with flags `blob13` (1.3x discs) against 1.6x in `phone_lod.sh tier`.

Done 2026-12-10 (Nick's pick): `ShadowQuality3D { Off, Blob, Maps }`, `set_shadow_quality` /
`shadow_quality`, per layer `.shadow_quality(level)`; Blob on Android/iOS, Maps elsewhere.
Measured cool, Crowd 500: maps 24.7, blob 59.5, blob + pixel ratio 0.48 89.6 fps. Pixel ratio left
to apps (Crowd already draws only the 960x498 px it covers). .NET port next.

## Other

- shaders3d Crowd button row ~0.5 ms/frame under live 3D (BV8800); try one cache over the whole bar. Engine checked
  by drawnui-rust: observers run per frame while an animator ticks (by design), equal values do not invalidate.
- Ambient occlusion: blended surfaces (fire, smoke) over a shaded area are darkened too (whole-image multiply, as
  three.js); a bilateral upsample would sharpen the half-size edges.

- Shadow map size follows the control's pixels (max side x 1.5, next power of two, 512 to 2048):
  the phone's Crowd view takes 2048. Arm advises 512 to 1024 on phones; pixel_ratio lowers it too.
- R11G11B10F has no alpha: the 3D frame is composited over the app's 2D background, so it fits
  only scenes that cover the whole frame (sky or environment behind). Not a general tier step.

## After the preview

- Traced reflections: an environment colour (sky / environment map) where the ray misses, instead of a hole. Expected GPU cost: about none, one extra read only on pixels that miss today (estimate from the shader, not measured).
- Traced reflections: trace step length set in screen pixels instead of a fixed step count, so thin poles and wires stop reflecting in stair steps. Expected GPU cost: not estimated yet; long rays take more steps, short rays fewer, so it has to be measured on the BV8800 and the iPhone 16 Pro.
- Brushed metal (KHR_materials_anisotropy): read the direction texture `anisotropyTexture` (rg = direction, b = strength, as three.js) and the bitangent sign for mirrored textures, on GL, Vulkan and Metal, with .NET in the same step. Today strength and rotation only: Khronos AnisotropyRotationTest "Tangents + Texture" shows diagonal streaks. Until then the docs say: strength and rotation, direction texture later.
- Mirror floor on Android OpenGL ES: the gallery sofa with Mirror floor on shows no reflection on the BV8800 with `debug.drawnui.gpu gl` (Vulkan draws it). Seen 2026-12-24 on glass-vk-metal; not yet checked whether alpha-base already had it.
- Vertex colors (COLOR_0) and maps with their own UV set (DUI_MAP_UV) on Vulkan and Metal: GL only today. Same locations as GL and DrawnUi.Net (a_color 7 non-instanced, a_uv_nm 8, a_uv_ea 9).
- Next native set: add a Windows x64 build of the shader translator (drawnui-add3d-glsl) for drawnui-smart's .NET shader tests.
