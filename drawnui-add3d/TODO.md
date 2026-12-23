# drawnui-add3d TODO

> **Before releasing anything from world-spot-lights:** its `src/world/ssr.frag` is the slow
> research shader (march behind objects, depth-step fix, measuring switches: about +1.7 ms GPU in
> agent-mac's Metal stress scene). Replace it with the release shader from ssr-edges (B, d5bee2a,
> or A if accepted) and drop the switch uniforms (`behindSteps`, `selectedSteps`, `debugShow`) first.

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

## World3D spot lights / depth fade follow-ups (drawnui-3d 2026-12-23, BV8800 Vulkan, b2a7ce7)

1. First-frame hitch ~1 s with an option on (1021 / 1093 ms in the first two starts, then max 16-43 ms):
   list the pipelines compiled after the first frame when spots / depth fade are on, add them to the warm-up.
2. Stepped edges with a dark outline on SSR-reflected signs (wet street, on and off alike): march steps plus hits
   just off the edge picking up background. Check at 6981e9a first.
3. Spot cost (44 -> 37 FPS on BV8800, single runs): skip spots outside the frustum before packing slots.
4. Depth fade without MSAA: draw the fade's depth from MAIN's own depth instead of an extra CAMERA_DEPTH pass
   (needs a split of MAIN; fade cost was inside the noise on the phone, so measure first).
5. GL probe receivers bind the probe cube on unit 9 themselves (46cce0c, release dbc12e3): written from reading
   (upload() binds a changed environment cube on the active unit, which can still be 9), not reproduced at run time.
   Reproduce on a GL head: probe faces done, environment cube changed in a later frame, read a receiver pixel.
6. Reflected depth steps (BV8800 wet street, kerb): after cf7d0aa about half of the dark dots along the
   reflected wall-pavement line are gone; four or five faint ones and a small block at its left end remain
   (C:\t\wetstreet-apk\kerb-fix.png, ssrshow shows the block as misses). Next idea: search the step's far
   surface over more than one texel, or refine with the depth slope.
7. Dark hole in the wet floor above a planar-mirrored sign (6981e9a behaviour, shipped in the alpha): rays
   stop at the selected object instead of finding what lies behind it. The research shader on this branch
   fills it (march behind objects, edge blend, depth-step fix) at +1.7 ms GPU on Metal (4.45 vs 6.15 ms,
   agent-mac's stress scene). Needs a version level with 6981e9a, e.g. a second, short loop only for
   rays that hit a selected object, with larger steps and no colour read per step.
8. Dark line where a planar-mirrored sign meets the wall's reflection (6981e9a and the shipped shader B):
   partly covered mirror pixels show only the sign, not what lies behind it. Tracing those pixels and
   blending the layer over the result removes it, but cost +0.25 ms GPU in agent-mac's Metal stress scene
   (B 4.41, A 4.69, A1-A3 4.68-4.69). Shorter edge rays and no blur taps did not move it, so the cost is
   likely the larger shader (registers), not the edge rays' work. Untried: trace only below half cover.
   Pictures and edit scripts for A to A3: C:\t\ab-mac\ab.zip (sha256 7477f81a...babd).
9. Merging world-spot-lights into a release branch (spots + depth fade, next alpha). Trap: git merges
   `src/world/ssr.frag` WITHOUT a conflict and takes this branch's research shader, because the release
   shader (ssr-edges d5bee2a, B) equals the merge base 6981e9a. In the merge commit:
   `git checkout d5bee2a -- drawnui-add3d/src/world/ssr.frag drawnui-add3d/src/world/ssr.rs`; resolve the
   metal/world.rs and vulkan/world.rs sides that set behindSteps / selectedSteps / debugShow and the
   mirror_samples calls to d5bee2a's lines; render.rs debug-flag doc back to d5bee2a's.
   Gate before committing: `git diff d5bee2a -- drawnui-add3d/src/world/ssr.frag` is empty, and
   `git grep -nE "behindSteps|selectedSteps|debugShow|ssrshow|ssrsel|ssrstop" -- drawnui-add3d` finds nothing.
   Other conflicts are cherry-pick twins (metal/world.rs 3, vulkan/world.rs 1, gpu.rs 1, ssr.rs 1).
10. World3D start that never shows the scene (1 of ~160 BV8800 starts of the .NET Wet street gallery,
   2026-12-23, not reproduced in 174 more). The warm-up stall below cannot be it: the gallery never calls
   WarmUpAsync, its frames pass prepare=0, which cancels the warm-up first, so "world-vk" never starts and
   pipelines are built on the render thread inside the frame call (drawnui-smart, read in code). Cases left:
   (1) work blocking the render thread: Prepared::new when the world is created (.NET never starts the
   early device thread, so prepared() does not join one there) or a pipeline build inside a frame call;
   logcat now tells them apart: "Add3D Vulkan device prepared in N ms", then the first-submit line;
   (2) the frame returned 0 and .NET threw "Vulkan frame failed.": its reason was printed with eprintln!,
   lost on Android; routed to logcat on world-spot-lights (2026-12-23);
   (3) .NET found no platform view and skipped the draw silently (.NET side, drawnui-smart adds a log).
   drawnui-3d's script now saves screenshot, logcat, thread stacks and a bugreport on a hang.
   Warm-up stall plan, accepted for after the alpha (for apps that do use the warm-up):
   - Stall detection, not slowness: report() (render thread, every frame while "world-vk" warms up) keeps
     the time of the last ready-count change; no new pipeline for 10 s = one log line "World3D warm-up
     stalled: ready/total, program key being built, seconds" (logcat tag drawnui). No thread, no timer.
   - After a stall: set the cancel flag, detach the JoinHandle (never join a call stuck in the driver),
     the render thread compiles missing pipelines on first use with its own pipeline cache (the shared
     cache is a suspect); a late worker's pipelines are dropped.
   - render/vulkan.rs:707 upload fence: 5 s timeout instead of u64::MAX, log + device-lost path.
   - render/vulkan.rs:1866 early device thread: is_finished() poll with a 5 s deadline instead of join(),
     then log + Prepared::new on the render thread.
   - One start-timing log line per World3D start: device prepare, warm-up, first frame (ms).
   - The Android .so does not export dui_world_warmup_v1 (same in 6981e9a): asked drawnui-smart whether
     .NET skips it there on purpose. Answer (drawnui-smart, read in code, 2026-12-23): on purpose; on
     Android .NET polls dui_world_frame_vulkan_v1 with prepare=1 (ready, total, parallel, state 1 pending /
     2 ready / 0 failed) and cancels with dui_world_cancel_vulkan_v1. With WarmUpAsync a pending state draws
     nothing and asks for another frame, with no time limit and no log; without it, prepare=0 cancels and
     anything but 2 throws "Vulkan frame failed.".
   - Both engines log the same line: "World3D warm-up stalled: {ready}/{total} pipelines, {seconds} s
     without progress, {polls} polls" (Rust adds the program key). N = 10 s. The poll count tells
     "polled but pending" from "no longer polled" (a Rust-only check inside the poll cannot see frames stop).
   - .NET also: SkiaWorld3D returns without drawing, logging or asking for a frame when the canvas has no
     platform view yet. The empty start was the .NET Wet street gallery, so that path is not ruled out.
   - On the next hang, before killing: `adb shell kill -3 <pid>`, then `adb bugreport` (native stacks).
