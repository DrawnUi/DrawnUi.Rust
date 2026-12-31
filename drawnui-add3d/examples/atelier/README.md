# Atelier 01

An interactive chronograph in a DrawnUI product page. Run from workspace root with `cargo run --release -p drawnui-add3d --example atelier`. Fetch studio panorama if unavailable locally (`dev/fetch-assets.ps1 -Example shaders3d` on Windows or `dev/fetch-assets.sh shaders3d`). This example uses Poly Haven CC0 studio panorama and Open Sans fonts from shaders3d.

## Learn from one working assembly

1. Open `watch.rs`. Case assembly, crown and lug hardware, convex crystal, metal bracelet and stitched leather band are independent procedural models. Dial print, markers and hands are real geometry. Dimensions use case radius as unit. Positive Z points out through dial.
2. Open `../atelier.rs`. Register models once on `SkiaScene3D`, mount, then add objects with `add_xyz`. Use `set_transform` for XYZ position, Euler degrees and scale. Local origin follows original mesh. This differs from `add`, which places feet on a 2D field.
3. Tap strap to switch bands. Both attach to named case node via `attach`. Lathe uses Y axis, so band transform cancels body's 90-degree turn. Explode moves body and bands together. Tap face to inspect in Macro mode. Hands use elapsed time starting at 10:10 for photography.
4. Switch Champagne to Steel. Trim and case change without reloading meshes. Brushed controls directional reflections, with rotation measured in radians. Lacquer adds scalar clear coat over existing surface finish. Neither option requires app shader code.
5. Inspect picking and visibility in `src/layer.rs`. Hit testing uses same perspective camera as drawing. Hiding parent hides attached children. Removing parent preserves each child's world transform.

6. Toggle Crystal. Mesh3D::lathe_smooth keeps reflections continuous across curved profile bands, while lathe preserves corners on bezel. Crystal now has 2 matching domes, 0.76 mm axial thickness and beveled sidewall with slightly cooler edge tint. Underside clears tallest seconds hub. Refraction still samples screen color and does not trace rays through multiple interfaces. Glass attaches to case origin, so Explode can lift it independently. Transmission tuple sets amount, index of refraction and optical thickness. Windows GL samples resolved scene behind glass. It cannot recover offscreen objects or simulate multiple glass layers.

## What makes it look like a photo

- **Light strips.** `EnvironmentImage::from_hdr_with_panels` paints long soft boxes into the studio panorama while it is read. Polished edges mirror them; they cost nothing while drawing.
- **One lamp.** With an environment and no lights, the environment alone lights the scene and nothing casts a shadow. A spot light whose cone just covers the case adds the shadows of hands and markers. A narrow cone spends the whole shadow map on the part that matters: a sun light covers the bracelet too, and thin hands get lost in it.
- **Two finishes side by side.** Brushed case, lugs and outer links next to a polished bezel and center links. On the links `brushed.sksl` adds fine scratches as a normal shader on top of anisotropy.
- **Sunburst dial.** The plate is a metal lathe disc with anisotropy turned 90 degrees, so its highlight runs from the center out and moves with the view. `sunburst.sksl` adds hair lines. Registers are cut with fine turned rings.
- **Raised print.** Text and scales are extruded paths a thousandth of a radius high: sharp at any zoom.
- **Facets.** Hands and markers are small meshes with sloped sides and one flat normal per face (`facet` in watch.rs), so each side catches the light at its own moment.
- **Contact shade and a touch of bloom** settle parts on each other and let only the brightest reflections glow.

## External glTF product parts

Leather combines procedural stitching and backing with 2 padded inserts from packed.gltf. Both inserts reference 1 mesh. GltfAsset3D::resolve maps literal packed.bin and leather.jpg URIs to bundled data. Original Brown Leather JPEG comes from Poly Haven (CC0, examples/gallery3d/assets). See https://polyhaven.com/a/brown_leather. No network request occurs at runtime. To use downloaded assets, fetch approved files first and supply their byte slices.

Run python strap.py to regenerate geometry, burnished edges and sparse animation data. COLOR_0 stores normalized RGBA bytes for gradual darkening toward edges. glTF multiplies them into linear albedo before lighting. Windows GL and browser use individual draws for colored surfaces. Fit uses 3 cubic keys and 4 stored vectors out of 9. Tangents not stored default to zero. Calling hold plays once when switching bands, with slight overshoot before padding settles. Attach grain to leather to inherit parent motion and visibility. Run cargo test --release -p drawnui-add3d --example atelier to verify motion by sampling attached probe at start, overshoot and end. Register same decoded handle via SkiaModel3D::from_asset for standalone viewer.

## Compressed geometry

From examples/atelier, run `python strap.py` then `cargo run --manifest-path packer/Cargo.toml -- .`. First command produces plain strap.gltf and strap.bin. Second command packs vertex attributes and triangle indices with EXT_meshopt_compression and verifies decoded data, including triangle orientation. Sparse animation remains uncompressed. Both commands are optional because generated files ship with example. Default release embeds packed.gltf and packed.bin. Mesh compression needs no extra application API. For background see [Khronos extension](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Vendor/EXT_meshopt_compression).

## Windows comparison

Set `ATELIER_CAPTURE` to an output JPEG path for fixed camera capture after 3 seconds. Flags are enabled by presence. Compare a plain run with runs using `ATELIER_MACRO`, `ATELIER_POLISHED` (brushing off), `ATELIER_LEATHER`, `ATELIER_EXPLODE` `ATELIER_COAT` or `ATELIER_BARE` (remove crystal). Use separate paths. Capture mode closes window after saving. Interactive use has no screenshot readback.

For timing, unset ATELIER_CAPTURE and set ATELIER_TIMING to output text path. Compare with and without ATELIER_BARE at same window size. Motion remains enabled. After 3 seconds of warmup, sample frame callbacks for 10 seconds and exit. These intervals include host scheduling and presentation limits. They do not isolate GPU cost.

## Browser

Build with repository Emscripten environment and `cargo build --release --target wasm32-unknown-emscripten -p drawnui-add3d --example atelier`. Serve generated atelier.js and atelier.wasm next to index.html and drawnui/web/drawnui_host.js. All sample assets are embedded.

## Inspect and explode

Use Explode to separate crystal, bezel, hands and dial from recessed case. Inspect cycles through bezel, dial, case, movement and crown, then clears selection. Tap visible parts directly to select. For fixed Windows captures set ATELIER_EXPLODE and give ATELIER_INSPECT one of bezel, dial, case, movement or crown.

Scene attachments keep movement and bracelet aligned with case. See movement.rs for cutout wheel meshes, opposite rotations scaled by tooth count, machined wells and contoured bridges. Movement is decorative. It omits escapement, winding and real chronograph train. Closing watch hides movement and skips its animation. Geometry remains resident.

Use set_selection_outline for individual opaque meshes. Read node_world_transform after animation to drive focus. DepthOfField currently works on GL and WebGL2 with half-resolution blur. Foreground edges may stay hard. Other backends remain sharp.
## Scan mode

Use Scan at top right to sweep between studio finish and technical drawing. Try Explode, then tap gear while scan runs. Watch geometry remains pickable because scan only changes final color. For fixed Windows proof set ATELIER_SCAN and ATELIER_CAPTURE. Combine with ATELIER_EXPLODE and ATELIER_INSPECT=movement.

Open scan.sksl. dui_depth rejects background before dui_world reconstructs surface position. Each scene unit equals 21 mm here. Grid repeats every 2 mm on XY plane. Neighbor depth differences highlight relief. This is visual inspection, not metrology. Opaque surfaces supply depth, so glass itself has no scan surface.

Use set_post_shader(Some(source)) once and update uSweep via set_shader_uniform. Pass None to turn off. Source compiles on first use and is cached per GL context. Keep source fixed to avoid compilation during animation. Scene shader runs in final pass after focus blur and before tone mapping. App receives premultiplied linear HDR, with UV origin at bottom left. dui_scene samples original scene texture. GL and WebGL2 only. No readback or raw framebuffer handles.
## Fixed details and draw count

Look for batch_static in atelier.rs. In exploded leather configuration, 72 dial indices and lume inserts share 3 surfaces, 64 stitches share 1, 30 flutes share 1 and 39 static movement details share 5. This turns 205 selected parts into 10 mesh groups before rendering. Actual GPU command count depends on visibility, passes and driver. Triangles stay unchanged.

Each group uses first name and pivot. Absorbed names cannot be picked or animated independently. flute0 controls all batched crown flutes. Keep wheels separate for animation, and keep hands, crystal and attachment points independent.

For Windows tests set ATELIER_UNBATCHED alongside ATELIER_CAPTURE or ATELIER_TIMING to disable grouping. Timing now honors ATELIER_EXPLODE, ATELIER_LEATHER, ATELIER_INSPECT and ATELIER_SCAN. Capture freezes pose and clock, timing leaves animation live.


## Studio lighting and leather

EnvironmentImage::from_hdr_with_panels adds softboxes in linear light before filtering studio HDR. Rotate environment during animation to sweep reflections across sapphire and moving parts without rebuilding textures. These are studio reflections. Adjacent parts do not reflect one another.

In movement.rs, lathe profiles for concentric grooves run from outside toward center. Reverse that order and backface culling exposes flat disks through spokes. Inspect 4 times from initial view for close-up.

leather.sksl perturbs normals along irregular creases in strap UV space. Existing leather grain and edge wear stay in base color.

Default build uses JPEG fallback. Run cargo run --release -p drawnui-add3d --example atelier --features ktx2 to load KHR_texture_basisu texture instead. Decoder expands mip 0 to RGBA8 on CPU. To reproduce leather.ktx2 from examples/gallery3d/assets/leather.jpg use basisu -ktx2 -q 128 -no_multithreading -file leather.jpg -output_file leather.ktx2. For test-uastc.ktx2 use -ktx2 -uastc -uastc_level 0 -resample 8 8 on same source.

## Inspecting strap

Choose Leather, then Explode and tap leather. Alternatively press Inspect 6 times from fresh leather view. Switching to bracelet exits leather inspection. Windows capture uses ATELIER_LEATHER=1, ATELIER_EXPLODE=1 and ATELIER_INSPECT=strap together with ATELIER_CAPTURE.

strap.py builds rolled edges as glTF POSITION and NORMAL morph deltas. Set mesh weights to [0] and repack to compare flat profile. Initial weights bake once before bounds and GPU upload. Equal weights on both halves share geometry. Fit animates both scale and morph weights. Leather creases come from surface normals in leather.sksl, while thread uses rounded geometry batched across stitches.

## Inspecting moving surfaces

Select Leather and Explode, then tap strap. Press samples compressed edge of Flex clip. Tap Press again to release. Atelier animates between times 0.42 and 0.96 seconds. Shape follows exported glTF cubic interpolation. To capture compressed state set ATELIER_PRESSED=1 with strap capture flags above.

    scene.hold("grain", "Flex");
    scene.pose_at("grain", "Flex", 0.96);

Use hold for playback or pose_at for interactive scrubbing. For standalone viewer use model.pose_at("Flex", seconds). Posing stops main playback and cross-fade. Existing layers remain applied. Missing names and nonfinite times return false.

GL and WebGL2 upload position, normal and tangent deltas once per model in floating-point textures. Per-object weights drive main vertex stage before skinning. CPU picking samples same motion. Animated nodes draw individually. Current limits include 8 animated targets per primitive, 2048 x 2048 texels per surface and 128 MiB delta budget per asset. Morph velocity is absent from motion blur. Vulkan and Metal lack GPU bindings for weight animation. Avoid animated weights there because CPU picks may disagree with resting geometry.

## Reproducing Windows pacing runs

After release build, run from workspace root

    pwsh -File drawnui-add3d/examples/atelier/benchmark.ps1

Script launches 3 pairs, with order reversed for middle pair. Each launch holds upper strap in view. Camera and light both move. Idle holds last Flex pose and Flex loops same clip. Output contains SHA-256 for executable, per-run summaries and frame interval CSV files.

For custom runs set ATELIER_TIMING to fresh report path, ATELIER_SECONDS to duration from 1 to 600 (default 10). Set ATELIER_EXPLODE=1, ATELIER_LEATHER=1, ATELIER_INSPECT=strap. Set ATELIER_FLEX_LOOP=1 to repeat Flex. Omit flag for settled comparison. Leave ATELIER_CAPTURE unset.

Measurement starts on first callback at or after 3 s. Crossing interval stays in warmup. CSV contains every interval, with separate warmup and measured phases. Callback timings include host overhead. over25 counts callbacks longer than 25 ms and missed60 estimates 60 Hz gaps by rounding each interval to nearest refresh count. Do not treat these as observed display presentations or GPU timestamps.

At authored rest, animation contributes no offsets. Renderer skips morph fetch and can batch otherwise eligible surfaces again. Active surfaces still render individually. Strap itself uses vertex colors so batching restrictions still apply.

## Independent KHR mesh compression check

Default release uses EXT. To embed KHR instead, set ATELIER_KHR_BUILD=1 when building with Cargo. Unset variable to restore EXT. Test build always loads khr.gltf and khr.bin through same resolver and runs same strap animation assertions. To regenerate, copy khr.mjs, packed.gltf, packed.bin and strap.bin together into scratch directory. Run `npm install --ignore-scripts meshoptimizer@1.3.0`, then `node khr.mjs`. Copy generated khr.gltf and khr.bin back here. Node is only needed for regeneration.

Encoder checks exact attribute bytes and triangle winding before writing files. KHR v1 buffer occupies 61,932 bytes versus 64,528 bytes for EXT v0. This comparison uses different encoders and excludes JSON and images. [KHR specification](https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Khronos/KHR_meshopt_compression/README.md).

### Windows pixel comparison

Build separate release executables with ATELIER_KHR_BUILD unset and set to 1. Run `pwsh -File compare-straps.ps1 -Ext path/to/ext.exe -Khr path/to/khr.exe`. Script captures fixed Windows frames in fresh directory and checks raw RGBA bytes for released and pressed positions. Keep same display and scaling across runs. ATELIER_CAPTURE uses raw RGBA8 only for .rgba file names and JPEG otherwise. Interactive rendering performs no readback.


## Gate 4 · Rust post-processing chains (local development)

GL/WebGL2 on SkiaModel3D and SkiaScene3D. Use shared SkSL. PostChain3D::new validates 1–16 ordered PostPass3D entries with unique nonempty names. Bind with .post_chain(chain) or set_post_chain(Some(chain)). Clear with set_post_chain(None). Single post_shader and post_chain replace each other. Construct once per configuration and animate uniforms instead of rebuilding shaders every frame.

- Each stage implements `half4 post(float2 uv, half4 color)`. Bottom-left UV, linear premultiplied RGBA. Intermediate color comes from previous stage (scene for first). Final color includes built-in effects such as depth of field, before bloom and tone mapping. Read previous output with dui_previous(uv), original scene with dui_scene(uv), and 1 earlier named output with .input("name") and dui_input(uv). Without named input dui_input samples original scene.
- Use dui_depth(uv) and dui_world(uv) for opaque geometry. Check background before reconstructing positions. Intermediate .divisor(2) or .divisor(4) reduces both dimensions. Final pass always runs at full resolution. iResolution follows current target.
- Renderer owns half-float GPU targets and reuses slots after last reader. target_count() reports intermediate slot count. No cross-frame history, external texture handles or general compute. Invalid routing returns Err. Shader compile failures log and skip custom chain. Vulkan, Metal and C# execution remain separate work.
- Atelier Scan uses edges.sksl, horizontal.sksl, vertical.sksl and scan.sksl. Keep full-resolution edge mask while spreading glow in 2 half-resolution passes. See inspection_passes() in examples/atelier.rs.

## glTF product finishes and independent UVs

Local Rust add3d-vulkan and C# add3d-daylight development, Windows GL and WebGL2. Resolve KHR_materials_variants by exact name before GPU upload. Use ordinary load for authored default. Unmapped primitives retain own material. Unknown names and conflicting assignments fail. Cache each selected asset outside render loop. Separate imports can duplicate geometry and textures.

```rust
let names = GltfAsset3D::variant_names(bytes)?;
let blue = GltfAsset3D::resolve_variant(bytes, "Cobalt", |_| None)?;
let viewer = SkiaModel3D::from_asset(&blue);
// For external buffers or images supply same allowlisted resolver as GltfAsset3D::resolve.
// On SkiaScene3D builder use .model_asset("blue", &blue).
```

```csharp
var names = SkiaModel3D.VariantNames(bytes);
var viewer = new SkiaModel3D(bytes, "Cobalt");
var scene = new SkiaScene3D().Model("blue", bytes, "Cobalt");
// After placing object named watch with material named dial
scene.SetMaterialClearcoat("watch", "dial", (1f, .12f));
scene.SetMaterialAnisotropy("watch", "dial", (.8f, 0f));
scene.SetMaterialTransmission("watch", "crystal", (1f, 1.77f, .036f));
```

C# uses embedded glTF or GLB. KHR_texture_transform applies scale, rotation in radians and offset, honoring texCoord override. Base color UVs also drive picking. Independent normal, metallic-roughness, emissive and occlusion UVs use 2 extra vec4 streams only where needed. Those surfaces draw individually on GL/WebGL2. Avoid explicit instance batches for mixed UVs. Vulkan and Metal lack separate streams.

C# finish overrides also work on SkiaModel3D without object argument. Null restores imported scalar values. Clear coat uses strength and roughness, anisotropy uses strength and rotation in radians, transmission uses amount, IOR and thickness in world units. GL and WebGL2 use shared Rust Lit surface shaders. Per-pixel extension maps are unsupported. Thin glass draws on OpenGL, WebGL2, Vulkan and Metal: it reads 1 resolved opaque color copy plus mip chain per active view and reserves 1 sampler. It cannot reveal off-screen geometry or refract other glass. Use Mesh3D.LatheSmooth for curved domes, Lathe for crisp bevels. See Atelier.
