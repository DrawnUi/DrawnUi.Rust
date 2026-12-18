# Coast shader comparison

Tool uses Add3D translator from drawnui-add3d/src/render/vk_glsl.rs in this checkout. Set ADD3D_TRANSLATOR to compare another version. Naga 27.0.3 translates programs offline here and at pipeline creation on Android.

For Android benchmarking, build Coast with COAST_BENCH=1 in build environment. Capture CoastSample and CoastBench records from logcat. Simulation advances 1/30 s per step. Frames 1–210 and 301 onward use 60% linear resolution, 1024 shadow maps and no MSAA. Frames 211–300 use full resolution, 2048 shadow maps and MSAA. Discard warmup and transition frames. Unset COAST_BENCH before packaging interactive builds.

From Rust root build three variants with same compiler, release profile and host. Append --target wasm32-unknown-emscripten for web after normal Emscripten setup. Save each release output separately before building next variant.

    cargo build --release -p drawnui-add3d --example coast
    cargo build --release -p drawnui-add3d --example coast --features coast-sksl
    cargo build --release -p drawnui-add3d --example coast --features coast-tuned

Default retains original shaders. Shared variant uses six SkSL libraries inside GLSL stages. Skia RuntimeEffect compilation is covered by cargo test --release -p drawnui-add3d --example coast --features coast-sksl and same test with coast-tuned. Texture sampling, shader interfaces, vertex stages and remaining passes stay GLSL. Tuned variant adds tighter contact occlusion, less scattering, softer light falloff and automatic mobile settings. Query parameter quality=mobile forces mobile preset, quality=full disables preset, profile=1 shows idle browser refresh, delivered FPS and frame-call duration. Compare phone in landscape with same browser and power state. Idle refresh uses median of 31 animation intervals.

## Android Vulkan shader pack

For tuned Android builds, World3D loads optimized SPIR-V from shared/coast.vkpack. Regenerate from trusted tuned captures after editing shaders. Add Android NDK shader-tools directory to PATH for glslc and spirv-val. From repository root run

    cargo run --release --manifest-path dev/coast-shaders/Cargo.toml -- captures/tuned drawnui-add3d/examples/coast/shared/coast.vkpack

Each record pairs stage kind and exact generated Vulkan GLSL bytes with validated glslc -O output. Keep pack alongside app assets. Android still uses Naga for material layout and compiles missing or changed stages on demand. Check logcat for "Add3D Vulkan shader pack miss". Compare against Naga by omitting pack registration while keeping coast-tuned enabled. Never supply external packs from untrusted input.

## Reproduce

Use installed Chrome and playwright-core accessible to bench.mjs. Each web build folder contains index.html, coast.wasm, coast.js and drawnui_host.js. Use fresh capture directories to avoid stale programs. No network server needed.

    node dev/coast-shaders/bench.mjs dist/shared captures/shared full 2532 1170
    node dev/coast-shaders/bench.mjs dist/tuned captures/tuned mobile 2532 1170
    cargo test --manifest-path dev/coast-shaders/Cargo.toml
    cargo run --manifest-path dev/coast-shaders/Cargo.toml -- captures/shared

Repeat for each variant. Run spirv-val --target-env vulkan1.0 on each translated/*.spv. Files with extensions vkbin and mslbin contain native binding metadata with code in Add3D cache format. Keep generated stages and test captures outside source control.

Benchmark uses browser animation callbacks, fixed 60 Hz simulation and real elapsed time for FPS. Ignore simulated HUD rate. Samples cover frames 61 to 180 outdoors and 396 to 525 in tunnel. GPU times use disjoint timer queries when available. Desktop GPU at phone resolution cannot identify actual iPhone bottleneck. Android World3D uses host Vulkan context by default when available. Metal support here covers shader translation only. Generating MSL does not compile it on Apple hardware. Export covers linked programs exercised by recorded drive.

## Scope

Input adapter handles World3D instance matrices, normal cofactors and filtered material sampling. Native vertex layout must bind four model columns at locations 8 through 11. Texture names, types and locations must match receiver materials. Android and offline tool share translator source. Web builds do not link Naga.
