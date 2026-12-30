---
name: drawnui-rust
description: Building apps with DrawnUI for Rust (the `drawnui` crate, Skia via skia-safe) for Windows, macOS, Linux, iOS, Android and the browser (wasm) - adding drawnui to a project (crates.io, prebuilt Skia, the starter template), the browser build setup every app copies into its .cargo/config.toml (the 1 MB wasm stack and its overflow check, proving a wasm stack overflow, the web host page), the Linux build (clang 16+, X11 / Wayland), the Android app (GameActivity, Gradle, 16 KB pages, soft keyboard, TalkBack), iOS on Metal, transforms in 2D and 3D (rotation with perspective, depth, a card's back side, taps under 3D), popup windows (context menus and dropdowns past the window's edge), masonry feeds (SkiaMasonry, LoadMore), and sound with the drawnui-audio add-on (streams, mixer, browser autoplay). Load before building or debugging any Rust app that uses drawnui, especially its web or Android build, before transforming controls, and before opening menus or popups.
---
<!-- Copy of skills/drawnui-rust in https://github.com/DrawnUi/DrawnUi.Skills: edit it there, this file is overwritten. -->


# DrawnUI for Rust: building an app

Works with: DrawnUI for Rust 1.8.8 (crate `drawnui`).

Load `drawnui` too for engine semantics (layouts, caching, gestures): the Rust engine keeps the
same public contract as DrawnUI for .NET and React. Porting an existing DrawnUI .NET app or control
(C# or XAML) to Rust: load `drawnui-port-net-to-rust` as well, for the workflow and the C# to Rust
mapping.

A full app to read for patterns: [DrawnCPC](https://github.com/taublast/DrawnCPC) (live at
https://cpc.drawnui.net), an Amstrad CPC emulator. It shows a desktop menu bar with keyboard
navigation, popup windows, settings that persist on desktop and web, tool screens (debugger, hex
editor, selectable text), an on-screen keyboard with a phone layout, sound through drawnui-audio, a
web build with stamped file addresses and a CORS helper, and accessibility throughout.

**Sound: always drawnui-audio.** Any sound an app plays (effects, voices, music, sound made in
code) goes through the `drawnui-audio` crate, one code path on Windows, macOS, Linux, iOS, Android
and the browser. Never write per-platform players (PlaySound, Android AAudio, Web Audio by hand, AVFoundation):
one crate gives sound on every platform. Sound made in code:
`Sample::from_frames(frames, Layout::Mono, rate)` and `audio.play(&sample, Note::default())`.
Open `Audio` once at app start, before the first tap (never lazily on the first sound): browsers,
iOS Safari above all, unlock sound on a tap only for an output that already exists.
Details: "Sound (the drawnui-audio add-on)" below.

## Add drawnui to a project

The repository's `templates/app` is a complete starter (every file below, an icon, a web build
script): copy it and rename `myapp`. By hand:

`Cargo.toml`: drawnui from crates.io. It brings Skia as `drawnui-skia-safe` (rust-skia's skia-safe
0.153 plus SkMesh) and `drawnui-skia-bindings`; the app uses it as `drawnui::skia`. Never add
skia-safe or skia-bindings to the app: a program can link one Skia only. The desktop and the
browser need no `[patch]`.

`cargo add drawnui` takes the newest version; by hand:

```toml
[dependencies]
# The newest 1.x; `cargo update` moves a project to a newer one.
drawnui = "1.8"

[profile.release]
lto = "thin"
panic = "abort"
```

**Skia needs no setup.** drawnui-skia-bindings downloads it prebuilt for the target from
https://github.com/DrawnUi/rust-skia/releases: Windows x64 and ARM64, macOS (Apple silicon, Intel),
Linux x64 and ARM64, iOS (devices, simulator on Apple silicon and Intel), Android arm64 / armv7 /
x86_64 / x86, the browser. `SKIA_BINARIES_URL` only
points the download at a mirror (`file://` works, absolute paths only).

- **Never set `FORCE_SKIA_BINARIES_DOWNLOAD`.** Inside a crate it makes skia-bindings key the
  download by a local git hash it does not have; it then compiles Skia from source instead.
- The archives hold drawnui's default features (`svg`, with `textlayout`). Other features give
  another key: no archive, Skia is compiled from source (see "Skia from source" below).
- A `file://` URL works too (an offline mirror of the release assets; absolute paths only).
- `[patch]` sections only act in the top-level project: a dependency's patches never reach yours.
  Android needs a patched winit until its fix is upstream (see the Android section).
- SkMesh (`drawnui::skia::Mesh`, `MeshSpecification`, `Canvas::draw_mesh`): custom vertex /
  fragment SkSL drawn as triangles, in every app through drawnui-skia-safe.
- On Linux, rustc 1.94.1 can crash while printing the warnings of some dependencies (a compiler
  bug); `RUSTFLAGS=-Awarnings` avoids it.

## Browser build (wasm32-unknown-emscripten)

skia-safe links only for `wasm32-unknown-emscripten` (not `wasm32-unknown-unknown`, so no
wasm-bindgen / web-sys / winit on the web). Needs `rustup target add wasm32-unknown-emscripten`
and emsdk 6 with its tools on PATH in the build shell (`emsdk_env`); Skia comes from the release.

**Link flags live in YOUR app's `.cargo/config.toml`.** Cargo reads config from the folder you build
in and its parents, never from dependencies: the flags the drawnui repo uses for its own examples
do not reach your app. Copy them:

```toml
[target.wasm32-unknown-emscripten]
linker = "em++"
rustflags = [
    "-C", "link-arg=-sMAX_WEBGL_VERSION=2",
    "-C", "link-arg=-sMODULARIZE=1",
    "-C", "link-arg=-sEXPORT_NAME=createDrawnUi",
    "-C", "link-arg=-sEXPORTED_RUNTIME_METHODS=GL,HEAPU8,UTF8ToString",
    "-C", "link-arg=-sALLOW_MEMORY_GROWTH=1",
    # 1 MB main-thread stack (emscripten's default is 64 KB) + the stack cookie check.
    "-C", "link-arg=-sSTACK_SIZE=1048576",
    "-C", "link-arg=-sSTACK_OVERFLOW_CHECK=1",
    "-C", "link-arg=-sERROR_ON_UNDEFINED_SYMBOLS=0",
]
```

**Never list the engine's exports by hand.** No `-sEXPORTED_FUNCTIONS` with `_dui_*` names: rustc
already exports every `#[no_mangle]` function of drawnui, and `drawnui_host.js` calls them. A fixed
list misses every entry point a newer drawnui adds, and the page then fails with
`module._dui_... is not a function`. A build that must name its exports (a hot-reload main module, a
custom shell) generates the list from the drawnui version it builds, every `dui_*` of the crate
(`grep -ho 'fn dui_[a-z0-9_]*' <drawnui>/src/*.rs | sed 's/^fn /_/'`), at each build.

**App in a folder with direct links** (`/app/trips/5`): the page's script, wasm and asset addresses are
relative, so put `<base href="/app/">` (the real path, slash at the end) first in the head of
`web/index.html`. The server answers page routes with `index.html` and missing files with 404.

### The wasm stack: never drop these two flags

- Emscripten's default stack is **64 KB** and an overflow is **not checked** by default: the stack
  silently overwrites the memory below it. DrawnUI's layout and paint recurse down the control
  tree, so a deep page overflows 64 KB (about 90 KB measured on a demo page).
- Symptoms in the browser console, with the desktop build of the same app fine:
  `memory allocation of N bytes failed`, `memory access out of bounds`, `Aborted()`,
  `RuntimeError: unreachable`, often inside a font or image delivery; errors that move, a page
  that works alone fails after another page was opened (the memory is already damaged).
- Prove it before any other theory: link once with `-sSTACK_OVERFLOW_CHECK=2` (checks every stack
  pointer move; slow, diagnosis only). An overflow then aborts at once with
  `stack overflow (Attempt to set SP to ..., with stack limits [...])`.
- Fix: `-sSTACK_SIZE=1048576` (1 MB, the Windows main thread) and keep `-sSTACK_OVERFLOW_CHECK=1`
  (cheap cookie check: a future overflow aborts loudly instead of corrupting memory). If a page
  ever needs more, raise `STACK_SIZE` or make the deep walk iterative; never remove the check.

### Skia from source (features without a release archive)

Only when no release archive matches (other features, another target). rust-skia's own prebuilt wasm
Skia uses the old exception ABI and does not link with Rust 1.93 or newer (rust-skia issue 1287), so
the browser build needs its Skia compiled with wasm exceptions:

- `FORCE_SKIA_BUILD=1`; Skia and C/C++ code compiled with `-fwasm-exceptions`
  (`SKIA_GN_ARGS` `extra_cflags_c` / `extra_cflags_cc`, `CFLAGS_/CXXFLAGS_wasm32_unknown_emscripten`).
- emsdk 6 on Windows ships `emcc.exe` / `em++.exe` / `emar.exe`, no `.bat` files: name the `.exe`
  tools in `SKIA_GN_ARGS` (`cc`, `cxx`, `ar`, plus `skia_emsdk_dir=""`) and in
  `CC_/CXX_/AR_wasm32_unknown_emscripten`.
- Needs LLVM, Python and Ninja; Skia's build calls `python3` (where that is only the Microsoft Store
  stub, put a `python3.bat` with `@python %*` first on PATH). Keep the target dir on a short path
  on Windows: Skia's ninja build fails on long ones.
- First build about 6 minutes. Any change of rustflags / link args compiles Skia again.
- Set these variables for that build only and remove them after (`FORCE_SKIA_BUILD` is checked for
  existence: an empty value still forces a source build).
- rust-skia passes cargo's `OPT_LEVEL` to clang on non-Windows targets: build with `--release`, or
  put `[profile.dev.package.skia-bindings] opt-level = 3` in the workspace `Cargo.toml`, or Skia is
  compiled at -O0.

### Web page

Serve the built `<app>.js` + `<app>.wasm`, the crate's `web/drawnui_host.js` (from the drawnui
version you build with: the page script and the wasm speak one protocol; `cargo metadata` gives the
crate's folder) and your assets over http (fonts and images are fetched as bytes; there are no system fonts on the web):

```html
<canvas id="canvas"></canvas>
<script src="myapp.js"></script>
<script src="drawnui_host.js"></script>
<script>
  DrawnUi.start({ canvas: document.getElementById("canvas"), create: createDrawnUi });
</script>
```

**Resize flicker.** Test shrinking both axes with desktop scrollbars enabled. If scrollbars
flash or ResizeObserver reports a loop, check whether `.drawnui-a11y-overlay` still spans
the previous canvas size before the next resize callback. Check which host script shipped
with the page. For older hosts, `overflow: clip` on a dedicated, non-scrolling canvas
wrapper can prevent feedback. Keep document scrolling and accessibility nodes intact.

**Version stamps on publish.** Browsers may keep `.js` files cached for hours while the page and
the wasm are fetched fresh: new wasm with old glue / host JavaScript breaks. Give each code file an
address that changes with its content: in the emscripten glue replace `"<app>.wasm"` (its one
`locateFile("<app>.wasm")`) with `"<app>.wasm?v=<hash of the wasm>"`, then in the page
`src="<app>.js?v=<hash of the edited glue>"` and `src="drawnui_host.js?v=<hash>"`. Assets: write
`<script>window.duiAssetVersions = {"assets/images/a.jpg": "<hash>", ...};</script>` into the page
before the host script; the host asks for each asset in the map as `assets/...?v=<hash>` (an
existing query gets `&v=`, a `#fragment` stays last). Unchanged files keep their address and stay
cached.

`create` is the `EXPORT_NAME` from the link flags. `DrawnUi.start` resolves to `{ module, app,
requestFrame, snapshot }`: `snapshot(type = "image/png", quality)` gives a Promise<Blob> of the
canvas (a frame drawn and read in the same task: no `preserveDrawingBuffer`). Pass
`history: false` to keep the app out of the browser's history and URL hash (a page in an iframe).
Pass `resolveAsset: (url) => string | undefined` to serve the app's files from the page. It is asked
for every file the engine loads (images, GIFs, sprites, fonts, SVG, Lottie, shaders) with the url the
app gave, such as `assets/logo.png`. Return a string to load from there; a `blob:` url made with
`URL.createObjectURL` works, the image worker included. Return `undefined` to load the url as usual.
Pass `fonts: [{ alias, url, weight }]` to add fonts from the page. Each is registered as if the app
had called `Ui::font`, and the first frame waits for it. A page font never becomes the default font:
only labels that name it with `.font_family("alias")` use it. Its url goes through `resolveAsset`.
Call `DrawnUi.start` once per page: the app lives as long as the page. To run an app again from a
fresh start (an editor's Run button, a page that swaps apps), give it its own iframe and replace the
frame; the old app, its wasm memory and its listeners go with the old frame.
`create` can wrap the module options: `create: () => createDrawnUi({ onAbort, print, printErr })`
to show panics and engine warnings. Canvas CSS: `width: 100vw; height: 100vh; height: 100dvh`
(dvh: the height Safari's toolbars leave free; with 100vh alone the bottom of the canvas sits under
them on an iPhone), `display: block`,
`touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none;
-webkit-tap-highlight-color: transparent` (without the last four a long press in iPhone Safari selects the canvas). Load large fallback fonts (emoji) through the font fallback so they never
delay the first frame (see Emoji and symbols).

**Saving a file the app made (export) on the web.** Desktop and Android browsers download a
`blob:` link with a `download` name (`a.click()`), with their own download notice. iPhone and iPad
Safari do not: an image blob opens in a tab, and an `application/octet-stream` blob is dropped with
no download and no message, even inside the tap. There, hand the file to the share sheet,
`navigator.share({ files: [new File([bytes], name, { type })] })` when `navigator.canShare({ files })`:
the visitor picks Save to Files or Save Image. A tap on a drawn button runs the app's handler inside
the browser's `touchend`, so the share call counts as started by the tap. Show no "downloaded"
toast of your own after the share sheet: the sheet is the acknowledgement.

## Search engines: a page per screen (SEO Pre-render)

A drawn app's text lives in the canvas, so crawlers see an empty page. SEO Pre-render writes each
screen's text as plain HTML that the browser shows behind the canvas until the app is up. DrawnUI
for .NET (Blazor, pure WebAssembly) has the same feature with the same output and rules
(`PageMeta`, `ShellPrerender`). Use drawnui 1.8.8 or newer.

- The app needs browser history on (the default; `history: false` pages get no clean addresses).
- Run the app's DESKTOP build once after the web build, from the app's folder (assets load from
  there), with `DRAWNUI_PRERENDER=<web output folder>` and optionally
  `DRAWNUI_SITE_URL=https://your.site/app/`. Instead of opening a window it draws the app headless at
  its `run_sized` size, once per route of its first `SkiaShell`, and exits. Each route is drawn once
  the shell shows it, then 60 more frames.
- Windows: a DrawnUI desktop app is a GUI program, so PowerShell's `& app.exe` returns at once while
  it still writes the pages. In a build script wait for it: `Start-Process app.exe -Wait -NoNewWindow`,
  and check its exit code: a page it cannot write correctly stops the run with exit code 1 and a
  message naming the route.
- Output: `index.html` and `<address>/index.html` per route with the screen's whole text (headings,
  paragraphs, buttons; also parts below the fold), its own `<title>`, description and links to every
  page; with a site URL also canonical links and a sitemap. One line per page is printed (route,
  address, URL, text size, warnings such as "no heading" or "same text as home").
- Address, title, description and link preview picture per screen:

  ```rust
  SkiaShell::new(/* ... */).page_meta([
      ("", PageMeta::default().title("Cross-platform Rust GUI demo")),
      ("pong", PageMeta::new("rust-pong-game")
          .title("Pong game in Rust GUI")
          .description("Pong written in Rust with DrawnUI, plays on desktop, phone and in the browser")
          .image("assets/og/pong.jpg")
          .image_alt("Pong game on a phone")),
      ("details", PageMeta::default().export(false)),
  ])
  ```

  Route `""` is the home page. Each part is optional: the address defaults to one made from the nav
  bar title ("Tooltips & Menus": `tooltips-menus/`), the title to the nav bar title (both followed by
  the app's title), the description to the screen's first text over 40 characters (the home page
  keeps the site's own), the picture to the page's own `og:image`, its alt text (`image_alt`) to the title.
  Addresses use a-z and 0-9 only: a title such as "東京" gives none, so set an ASCII address. Two
  routes with the same address, or an address whose folder already holds a page of the site's own,
  stop the run. `.export(false)` leaves a route out (routes that need an argument, private screens).
  A route given meta twice uses the last one.
- Each page gets `og:title`, `og:description`, `og:url`, `og:image`, `og:image:alt` and the
  `twitter:` ones, replacing the site's copies, so a shared link to a screen shows that screen's card.
- A visitor from a search result lands on that screen at its clean address (`/app/rust-pong-game/`):
  the page loads the same wasm, the app starts on its route and the static copy is removed at the
  first live accessibility snapshot. Moving between screens keeps clean addresses for screens with a
  page; old `#/route` links still open.
- **Crawlers must skip the wasm.** Rendering megabytes of wasm can make Google's renderer give up.
  When the folder has no `robots.txt` of the site's own, the pre-render writes one with
  `Disallow: /*.wasm` (the site's path when it lives under one) and its sitemap lines. A site's own
  `robots.txt` and `sitemap.xml` are never replaced: the run prints the lines to add, and the pages'
  list goes to `sitemap-pages.xml`. Crawlers read `robots.txt` only at the origin's root: a site under
  a path puts those lines there.
- Run it on every publish (the web build overwrites `index.html`); a second run gives the same pages
  and removes pages of routes that no longer exist. Precompressed `.br` / `.gz` copies of rewritten
  files are deleted.
- Limits: recycled lists hold only the rows on screen; a screen that loads its content later has only
  what it shows after its first frames; huge catalogs get every page linked from every page; an app
  whose web UI differs from its desktop UI gets the desktop's text.
- Check after publishing: SiteCheck (https://sitecheck.drawnui.net) for the pages, links and tags;
  Search Console URL Inspection, "Test live URL"; Google's Rich Results Test ("View tested page"
  shows the HTML Google got); a share preview checker such as opengraph.xyz for each screen's card.

## Hot reload in the browser (feature `hot-reload`)

The app is built as an emscripten side module and swapped into the running engine (`dui_hot_swap`);
`hot_reload!` carries the state across as JSON (`#[serde(default)]` on the state struct).

- **Link the side module with `-Bsymbolic`** (a wasm-ld argument of the side-module link). The
  engine keeps the previous module loaded and emscripten's loader keeps the first definition of each
  symbol. Every build of the same crate gives its generic code (`Ui<App>`, `drop` of `App`, `build`)
  the same symbol names, so without the flag the new module runs the previous module's code. It shows
  only when `App` changes shape: old code reads the new state at old offsets, and the app fails
  ("RefCell already borrowed", "memory access out of bounds", wrong values).
- Check a linked module: none of its `GOT.func` / `GOT.mem` imports may also be one of its exports.
- Same result another way: a unique `-C metadata=<build id>` per build.

## Windows build

`cargo run --release` from the app folder. Skia comes from the release archive. A source build
(other features) on Visual Studio 18 (2026) needs a rust-skia with VS 18 detection; without it
bindgen fails with `'cassert' file not found`.

**Shipping the exe:** Skia is built against Microsoft's dynamic C++ runtime, so the app needs
`msvcp140.dll`, `vcruntime140.dll` and `vcruntime140_1.dll`. A PC without the Visual C++
Redistributable cannot start it ("VCRUNTIME140.dll was not found"). Ship the three files next to
the exe (Microsoft allows this app-local copy; take them from Visual Studio's
`VC\Redist\MSVC\<version>\x64` or `arm64\Microsoft.VC*.CRT`), or have the installer add the
Redistributable. Copy them in your `build.rs` next to the exe (drawnui 1.8.15's starter template copies only the assets and the icon). A static runtime
(`+crt-static`) does not link with the prebuilt Skia. The rest of the C runtime (UCRT) is part of
Windows 10 and 11.

Runs started by scripts or test tools while someone works at the machine: set
`DRAWNUI_NO_ACTIVATE=1` in the app's environment. The window then opens behind the one in use,
without taking the keyboard or flashing in the taskbar, and draws as usual. Without it an app
takes the foreground when it opens, as any app does.

Desktop OpenGL (Windows, Linux) runs the GPU work of a frame in the order it was drawn, as Chrome
runs Skia: some GL drivers leave stale pixels in Image caches recorded again while their size
changes when Skia reorders it. `Ui::gpu_reorder(true)` turns Skia's reordering back on: frames that
record many Image caches at once take about 1 ms less; check your caches on the GPUs you target.

## macOS build

`cargo run --release` from the app folder, Skia from the release archive (Apple silicon and Intel).
Add chained fixups to your app's `.cargo/config.toml`, also in a copy of the starter template:

```toml
[target.aarch64-apple-darwin]
rustflags = ["-C", "link-arg=-Wl,-fixup_chains"]

[target.x86_64-apple-darwin]
rustflags = ["-C", "link-arg=-Wl,-fixup_chains"]
```

macOS 27 loads Rust binaries and dylibs linked this way; with Rust's default deployment target
Apple's linker writes the older lazy-binding layout, which macOS 27 refuses at load ("mis-aligned
LINKEDIT string pool"). The flag acts on final links only. Keep `MACOSX_DEPLOYMENT_TARGET` unset
for this: it also reaches build scripts and proc-macros.

## Linux build

The desktop host of Windows: winit (X11 and Wayland) + glutin, OpenGL. Packages (Ubuntu names):
`build-essential pkg-config ninja-build python3 libfontconfig1-dev libfreetype6-dev libx11-dev
libxcursor-dev libxrandr-dev libxi-dev libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev
libgl1-mesa-dev libegl1-mesa-dev`.

- **Skia from source needs clang 16 or newer** (C++20 parenthesized aggregate init in
  `SkPDFTag.cpp`; clang 14 / 15 fail with "no matching member function for call to 'emplace'").
  Ubuntu 22.04 ships up to 15: take clang from apt.llvm.org and point `LIBCLANG_PATH` at its lib
  folder for bindgen. With plain skia-safe Skia comes prebuilt.
- **Window icon:** Linux executables carry no icon resource. The host reads `icon.ico` next to the
  exe (or in the working folder) and sets it on the window (X11). Copy it there in `build.rs` when
  `CARGO_CFG_TARGET_OS` is `linux`. Wayland desktops show the icon of the app's `.desktop` entry.
- **Clipboard:** X11 selections; on Wayland desktops XWayland keeps them in step.
- **Screen readers:** the same accessibility snapshot over AT-SPI (Orca), through AccessKit.
- **WSL 2:** build in the Linux filesystem, not on `/mnt/c` (slow, and WSL's clock can run ahead of
  Windows' so cargo misses fresh edits; build from a copy synced by content). In WSLg run the app on
  X11 (`WAYLAND_DISPLAY=` unset): WSLg's own Wayland compositor (Weston 9, RDP) has crashed on a
  winit window with client-side decorations. GL in WSLg may be software (llvmpipe).

## Android build (GameActivity)

The app is a `cdylib` whose entry hands the activity to drawnui, then runs the same app code as the
desktop:

```rust
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: drawnui::AndroidApp) {
    drawnui::set_android_app(app);
    my_app::run();
}
```

- **GameActivity, built with Gradle.** drawnui uses winit's GameActivity backend: it gives the soft
  keyboard a real text field (GameTextInput: composition, every script) and TalkBack a view to read
  (AccessKit). NativeActivity has neither. GameActivity is an AppCompatActivity, so the APK is a
  Gradle app:

  ```gradle
  dependencies {
      implementation 'androidx.games:games-activity:4.4.0'
      implementation 'androidx.appcompat:appcompat:1.7.0'
      implementation 'androidx.core:core:1.13.0'
      // AppCompat's Kotlin parts, else "Duplicate class kotlin..." at checkDuplicateClasses.
      implementation platform('org.jetbrains.kotlin:kotlin-bom:1.8.22')
  }
  ```

  Manifest: the activity `com.google.androidgamesdk.GameActivity` with
  `<meta-data android:name="android.app.lib_name" android:value="<your lib, no lib prefix>" />`,
  theme `@style/Theme.AppCompat.NoActionBar`, a `configChanges` list (orientation, screenSize,
  keyboard, density, uiMode...) so a rotation does not recreate it, and
  `android:enableOnBackInvokedCallback="false"` on the application: Back then reaches the app as a
  key (the shell goes back; at the root the app goes to the background), where predictive back
  would close it. Do not enable GameActivity's prefab / C++ glue: android-activity has its own.
  An app that loads anything from the web (feature `http`: a model or an image from a URL) also
  needs `<uses-permission android:name="android.permission.INTERNET" />` in the manifest; the host's
  warnings, such as a failed download, are in logcat under the tag `drawnui`.
- **Native libraries and assets.** Build with cargo-ndk into the Gradle `jniLibs` (one folder per
  ABI); the app's files go into the APK as `assets/assets/...` (the host reads `assets/...` through
  the AssetManager). Clear the libraries folder before a build: a library left from another ABI
  build ships old code.
- **16 KB pages.** Android 15+ devices and the newer emulator images refuse libraries aligned for
  4 KB pages. In your `.cargo/config.toml`:
  `[target.'cfg(target_os = "android")'] rustflags = ["-C", "link-arg=-Wl,-z,max-page-size=16384"]`.
  Gradle (AGP 8.5.1 or newer) aligns the uncompressed libraries in the APK; check with
  `zipalign -c -P 16 -v 4 app.apk`.
- **ABIs:** arm64-v8a, armeabi-v7a, x86_64 and x86, all with prebuilt Skia (`vulkan`). Link the
  app with NDK 26 (Skia's libc++ comes from it; NDK 29 does not compile Skia's ICU).
- **One crate for desktop and Android:** keep the app a library with `run()` plus `android_main`
  and a thin `main.rs`; `cargo ndk -t arm64-v8a -t x86_64 --platform 26 -o <jniLibs> rustc --lib
  --release --crate-type cdylib` builds the activity's library without a `cdylib` crate type in
  `Cargo.toml` (which would collide with the browser build's output names).
- **android-activity 0.6.2 or newer.** 0.6.1 aborts on the first editor focus in builds with
  debug assertions ("unsafe precondition(s) violated: slice::from_raw_parts requires the pointer
  to be aligned and non-null"); 0.6.2 fixes it and adds `AndroidApp::window_insets`. `cargo
  update -p android-activity` takes it; no patch needed.
- **winit 0.30 on Android does not survive a relaunched activity.** Android destroys the activity
  and starts a new one in the same process for changes `configChanges` cannot take (navigation
  mode, wallpaper colors) and for those it leaves out. winit ignores `Destroy`, so
  `android_main` never returns, GameActivity's `onDestroy` waits for it on the Java main thread,
  and the app stays black; winit also refuses a second event loop in one process, and it drops
  insets changes. Until winit handles them, use a patched winit (`[patch.crates-io]`) that exits
  the loop on `Destroy`, allows a new loop once the old one is dropped and reports insets
  changes as a same-size `Resized` (the drawnui repository has it in `dev/winit-android`); call
  `drawnui::set_android_app` in every `android_main`.
- **GPU API.** Android draws with Vulkan by default (drawnui turns on skia-safe's `vulkan`
  feature there: a Skia built from source for Android needs it too), OpenGL ES where Vulkan cannot
  be made. `Ui::gpu_backend(GpuBackend::OpenGl)` asks for OpenGL ES; on a device `adb shell
  setprop debug.drawnui.gpu gl` (or `vulkan`) overrides it at the next start, for comparisons.
  Measured on a Mali-G57 phone: both hold 90 Hz on ordinary screens, Vulkan with about half the
  CPU per frame and 25 to 35 % more frames on heavy scenes (20,000 draw calls, 2,000 meshes).
- **Safe area (every platform with one):** `Ui::mobile_fullscreen(bool)`, DrawnUI's
  `MobileIsFullscreen`. Off (default): the root is laid out inside the safe area and the strips
  under the system bars show the canvas background. On: the root covers the bars; `SkiaShell` keeps
  its bars, pages and overlays out of them, your own content uses `Cx::content_insets()`.
  `Cx::safe_insets()` is the platform's safe area in both modes, `Ui::on_safe_insets_changed` fires
  when it changes. Do not add the insets yourself when not fullscreen (the root is already inside).
- **What the host does for you:** frames from Choreographer, animations stepped with the vsync time
  the frame shows; edge-to-edge insets reported (see Safe area); Back; the soft keyboard for a focused
  editor (typed text, Backspace, Enter; a composition arrives when committed); TalkBack (explore by
  touch, swipes, double tap) from the same accessibility snapshot as the desktop screen readers.
- **Testing on an emulator:** `adb shell input` events are injected past TalkBack (a tap clicks
  straight through); to drive TalkBack send touches through the emulator console
  (`adb emu event send EV_ABS:ABS_MT_TRACKING_ID:<new id> EV_ABS:ABS_MT_POSITION_X:<0..32767> ...
  EV_KEY:BTN_TOUCH:1 EV_SYN:0:0`). `adb shell uiautomator dump` lists the tree TalkBack reads.
  Judge frame pacing in the device (logcat, SurfaceFlinger), not by eye on the emulator window:
  the host monitor's refresh rate beats against the emulator's 60 Hz.

### Java of your own (services, system dialogs, clipboard)

For what only Java reaches (a `VpnService`, `startActivityForResult` dialogs, the clipboard, links
opened with the app), subclass GameActivity and name it in the manifest instead of
`com.google.androidgamesdk.GameActivity` (keep the `android.app.lib_name` meta-data):
- Gradle: `java.srcDirs = ['java']`, an AAR with `implementation files('libs/x.aar')`.
- Rust to Java: the `jni` crate on `AndroidApp::vm_as_ptr()` / `activity_as_ptr()`
  (`JavaVM::from_raw`, `attach_current_thread_permanently`, `env.call_method(activity, ...)`).
  Calling the activity's own methods needs no `FindClass`, so the thread's class loader does not matter.
- Java to Rust: a `static native` method on the activity, exported as
  `#[unsafe(no_mangle)] extern "system" fn Java_<package>_<Class>_<method>`; it runs on Java's thread,
  so queue the event and wake a mailbox control (`Waker::invalidate(id, Dirty::APPLY)`); its
  `on_props_changed` hands each event to the app state with `cx.postpone_before_draw::<App>(...)`.
  Events from before the app was built: queue them and wake once the waker exists. Wrap the Java
  call in `try { } catch (UnsatisfiedLinkError)`: a service can run in a process without the library.
- R8 (`minifyEnabled true`): keep every method Rust calls by name, `native` methods,
  `com.google.androidgamesdk.**`, and the AAR's JNI classes (gomobile: `go.**` plus its package).
- `strip = true` in `[profile.release]` keeps the exported JNI entry points.

### SkiaShell in a localized app

The shell's own nav bar shows the route's title as built and two buttons whose captions the app
sets: `.back_text("‹  Retour")` and `.home_text("Accueil")` (English "‹  Back" and "Home" by
default; a screen reader gets the Back caption without its arrow). They are read when a page is
built, so set them for the language the app is built in. The Copy button of a touch selection is one
caption for every label: `SkiaLabel::set_copy_button_text("Copier")` ("Copy" by default), drawn from
the next paint. For a header of your own instead, hide the bar with `.nav_bar_height(0.0)` and give
each page a back icon calling `cx.go_back(shell, true)` and a title label that observes the
language. Android's Back key still pops the shell. Layout builders (`SkiaStack::new()`, `SkiaRow::new()`,
`SkiaGrid::new()`, `SkiaLayer::new()`) return `Build<SkiaLayout>`: write that as the return type.

## App icon (every app ships one)

Desktop: embed `icon.ico` (multi-size, 16 to 256 px) as icon resource 1; the drawnui desktop host
puts the exe's icon resource 1 on the title bar and the taskbar by itself, sized for the window's
scale. Next to `Cargo.toml`: `app.rc` with `1 ICON "icon.ico"`, `[build-dependencies]
embed-resource = "3"`, and `build.rs`:

```rust
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=icon.ico");
    // A build script runs on the build machine: embed-resource looks at that one, not at the
    // target. Without this check the wasm build links a Windows .lib and fails
    // ("wasm-ld: error: unknown file type: ...app.lib").
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
```
 Web: a `favicon.ico` next to `index.html` and
`<link rel="icon" href="favicon.ico" />`.

Linux and macOS read `icon.ico` itself at run time, next to the exe first, then in the working
folder: copy it next to the exe in `build.rs` for those targets
(`if target == "linux" || target == "macos" { fs::copy("icon.ico", exe_folder.join("icon.ico")) }`,
`exe_folder` as in "Assets next to the exe"). Linux (X11) shows it on the window. macOS shows it
in the Dock and Cmd+Tab for an app run without a bundle (`cargo run`, a bare executable); an app
bundle keeps the icon its `Info.plist` names. Without a bundle the Dock shows the executable's
file name: name the binary as the app (`[[bin]] name = "MyApp"`) or ship a `.app` bundle.

## Assets next to the exe

The desktop host reads a relative path (`assets/...`) next to the exe first, then from the
working folder. Started from Explorer or a shortcut, the working folder is not the app's folder:
copy the app's `assets` next to the exe in `build.rs`. OUT_DIR is
`target/<profile>/build/<package>-<hash>/out`, or `.../build/<package>/<hash>/out` with newer
cargo, so the exe's folder is the one holding `build`:
`Path::new(&out_dir).ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(Path::parent)`
(never a fixed `.nth(3)`); skip it when `CARGO_CFG_TARGET_OS` is `emscripten`, and emit
`cargo:rerun-if-changed=assets`). A shipped app carries the same folder beside its exe.

## SVG radial gradients on ellipses

Skia's SVG module gives an `<ellipse>` an empty bounding box, so a radial gradient in the default
`objectBoundingBox` units draws it black. Two ways that render right:

- The browser look, where the gradient stretches with the shape: a `<circle>` flattened around
  its center with the default gradient.
- A round gradient is fine: keep the `<ellipse>` and put the gradient in user units.

```xml
<radialGradient id="glow"><stop offset="0" stop-color="#FF9A3C"/><stop offset="1" stop-color="#FF9A3C" stop-opacity="0"/></radialGradient>
<circle cx="200" cy="180" r="120" fill="url(#glow)" transform="translate(0 180) scale(1 0.3) translate(0 -180)"/>

<radialGradient id="round" gradientUnits="userSpaceOnUse" cx="200" cy="180" r="120"><stop offset="0" stop-color="#FF9A3C"/><stop offset="1" stop-color="#FF9A3C" stop-opacity="0"/></radialGradient>
<ellipse cx="200" cy="180" rx="120" ry="36" fill="url(#round)"/>
```

## Emoji and symbols

A label draws a character only from its own fonts. A plain `SkiaLabel` with just the font
registered by `Ui::font` draws a missing-glyph box (tofu) for every emoji, on every platform.
There are two sources of glyphs, and they can be used together.

**The system emoji font** (desktop and mobile; there are no system fonts on the web):

```rust
SkiaLabel::new("💤 ✋ 🔊").system_font_fallback(true)
```

A character that none of the label's fonts has is drawn with a system font that has it.
`SkiaRichLabel` and `SkiaEditor` (`use_unicode`) turn this on by themselves.
- Windows: Segoe UI Emoji, in color, for characters that look like emoji by default (💤 ✋ 🔊 🔔 💬 😀).
  Symbols that look like text by default (⚙ ❤ ☀) come out in one color, even when followed by U+FE0F.
  Their color version needs the U+FE0F sequence and a font that has it.
- Linux (fontconfig), macOS, iOS and Android: the platform's emoji font through Skia's font
  manager. Not measured yet.

**A font you ship** (every platform, and the only way on the web):

```rust
Ui::new(state, build)
    .font("Default", "assets/OpenSans-Regular.ttf")
    .font_fallback("FontEmoji", "assets/emoji.ttf") // loaded after the first frame
// on the label:
SkiaLabel::new("⚙ 4m").font_family_fallback("FontEmoji")
```

- `font_family_fallback` is a comma-separated list of aliases, tried in order after the label's own
  font. `SkiaButton` has it too, but has no system fallback.
- Register large fonts with `Ui::font_fallback`: the first frame does not wait for them, and the
  texts are measured again when they arrive.
- The Noto Color Emoji COLRv1 build draws in color on Windows (measured).
- Ship a subset with only the characters the app shows. The full emoji font is several MB.
  Make the subset with fontTools:
  `pyftsubset Noto-COLRv1.ttf --unicodes=U+2699,U+1F4A4,... --output-file=emoji.ttf`
- List every character you need. A character missing from the subset is a box again, unless the
  system fallback is also on.

**Both together:**

```rust
.font_family_fallback("FontEmoji").system_font_fallback(true)
```

Your font comes first, the system font fills the rest. This is the way to get a colored ⚙ on
Windows: your font has the color gear, and Segoe UI Emoji has only the plain one.

**Key names and shortcuts (← → ↑ ↓) in an app that also runs in the browser.** Open Sans and most
text fonts have no arrows, and `system_font_fallback` finds nothing on the web: the arrows draw as
boxes there while the desktop looks right. Ship a small subset with the symbols you show
(`pyftsubset NotoSansMath-Regular.ttf --unicodes=U+2190-2193 --output-file=Arrows.ttf`), register it
with `Ui::font_fallback("Arrows", ...)`, and give every label that can show a key name
`.font_family_fallback("Arrows")`: menu shortcut columns, key-binding settings, keyboard hint lines.
Keep `.system_font_fallback(true)` beside it for symbols only the desktop shows (⌘ ⌥ ⇧ on macOS).

**Text shaping.** Text that needs it is shaped with HarfBuzz (the `harfrust` crate):
- Arabic, Hebrew and the other right-to-left scripts: letters join, words run right to left, and a
  line mixing right-to-left and left-to-right text is ordered by the Unicode bidirectional rules.
  A paragraph is right to left when its first letter is.
- Indic and South-East Asian scripts (Devanagari, Bengali, Tamil, Thai...): conjuncts and vowel signs.
- Emoji sequences: a ZWJ family (👨‍👩‍👧), a skin tone (👍🏽), a flag or a keycap is one emoji when
  the emoji font has that sequence (Windows' Segoe UI Emoji has no flags: a flag stays two letters there).
Other text keeps the plain path, one glyph per character, with no shaping cost. A script still needs
a font that has it: ship one (the web has no system fonts) or turn on `system_font_fallback`.
`horizontal_text_alignment` Start and End follow each paragraph's direction: a right-to-left paragraph
starts at the right (End puts it at the left); Center is the same in both. In `SkiaEditor`, the caret, taps, Left / Right and the selection follow the screen in
right-to-left and mixed lines, and never stop inside an emoji sequence or between a letter and its marks.

Invisible code points (U+FE0F, the zero width joiner, tags) that no font of the label has draw
nothing and take no room. They never draw a box, and `fallback_character` leaves them alone.

## Stacks sized by their content

A Column with no width set that does not fill (a Row with no height set, likewise) is as wide as
its widest child. A child that fills that side counts with its content size, up to the room there
is, and is then stretched to the column's width. So a centered column with a `maximum_width_request`
holding cards that fill it is as wide as its widest text needs, up to that maximum, and a short
title with a `fill_x()` divider under it is as wide as the title. A child that fills but has no
content of its own (a divider) only adds its own size requests. Give the column a width, or make
it fill, when it should take all the room.

## Markdown text (SkiaRichLabel)

For any text written in markdown (an AI answer, a chat message, a README, release notes) use
`SkiaRichLabel::new(text)`, not a `SkiaLabel`: markdown is on by default (`markdown_enabled(false)`
shows the text as it is). It draws headings, bold, italic, strikethrough, inline and fenced code,
bullet and numbered lists and links, and takes every `SkiaLabel` property (`max_lines`,
`paragraph_spacing`, `accessibility_text_selectable`...).

```rust
SkiaRichLabel::new(answer)
    .font_size(14)
    .text_color(theme.text)
    .paragraph_spacing(0.45) // blocks follow each other with one line break
    // The defaults suit a dark page: set them from the theme.
    .heading_text_color(theme.text)
    .code_text_color(theme.text)
    .code_background_color(theme.code)
    .code_block_background_color(theme.code)
    .link_color(theme.accent)
    .on_link_tapped(|_me, _app: &mut App, _cx, url| {
        // Text from outside: open web addresses only.
        if url.starts_with("https://") || url.starts_with("http://") {
            open_url(url); // your app's own function
        }
    })
```

Prepare text your app did not write, outside code spans and fences:
- A backslash hides itself before any character: double it in Windows paths (`C:\\Users`).
- `_` marks italics inside words too: write `my\_file\_name`.
- Every numbered list counts from 1, and a blank line starts a new list: `2\. Second` keeps the number.

Long text goes in a `SkiaScroll` with a `maximum_height_request`. For a short preview, take the first
words without the marks and show them in a plain `SkiaLabel` with `max_lines(2)`.

## A label beside a button in a row

In a `SkiaRow`, a label with no `fill_x()` is as wide as its text: a long one runs past the row's
end and is cut there, it never wraps. Give the label `fill_x()`: it then takes what the row has
left after the button and wraps in it (measured: a 95-character label after a 120 pt button in a
420 pt column ends at 685 pt plain, wraps in two lines inside 420 with `fill_x()`). Lists of
"button + its name" lines need it on every name.

A row aligns its children to the top by default (`LayoutOptions::Start`). A row that mixes font
sizes, or an icon with text, needs `vertical_options(LayoutOptions::Center)` on each child, or the
smaller one sits high (measured: a 20 pt icon beside a 16 pt name, 3.17 pt off; under 1 px with
Center). Not `.center()`: it centers on both axes and undoes `fill_x()`.

```rust
SkiaRow::new().spacing(12).children((
    SkiaLabel::new("○")
        .font_size(20)
        .font_family_fallback("FontSymbols,FontSymbols2")
        .vertical_options(LayoutOptions::Center),
    SkiaLabel::new("Read 10 pages, then note one thing worth keeping")
        .font_size(16)
        .fill_x()
        .vertical_options(LayoutOptions::Center),
    SkiaButton::new("Done").vertical_options(LayoutOptions::Center),
))
```

## A child wider than its parent

A child gets at most the room its parent gives it: a `width_request` larger than that room is
arranged at the room's width, and its cache records only that much. To have a 2000 pt strip inside a
1000 pt clipped field (a parallax layer that slides by up to 1000 pt), give it the room with a
negative margin on the far side: `.width_request(2000).margin((0.0, 0.0, -1000.0, 0.0))`. One
continuous strip that slides and starts over is seamless; two copies side by side meet in a visible
line wherever their edges overlap.

## One-line titles in a fixed width

`SkiaLabel::auto_size(AutoSizeType::FitHorizontal)` with `max_lines(1)` and
`line_break_mode(LineBreakMode::NoWrap)`: the font shrinks until the text fits the label's width,
never above `font_size`, character spacing included; a shorter text gets the full size back. Use it
for tile and button titles. Without it, a line wider than the label shows its beginning and is cut
on the right, whatever the text alignment.

## Masonry (Pinterest-style columns)

`SkiaMasonry::new()` (a `SkiaLayout` with `LayoutType::Masonry`, `split(2)`, filling the width):
`split` equal columns, every item goes under the column that ends highest (the first of equal
ones), `spacing` between columns and between items. A `SkiaWrap` with the same `split` places items
in rows instead, each row as tall as its tallest item. Items are measured at the column width with
no height limit: give the masonry a width, and put long feeds in a vertical `SkiaScroll`.

`split(0)` with `minimum_column_width(points)` fits as many columns of at least that width as the
window allows, floor((width + spacing) / (minimum + spacing)), at least one, and follows the window;
the cells fill their column (no minimum on them: a cell's own minimum would make it wider than a
narrow window). Without `minimum_column_width` it is one column. 312 pt with 16 pt spacing: two
columns from 640 pt.

Works with children and with `items(count, template, bind)`: recycled views (only the items that
can be seen have one), taps, `scroll_to_index`, `on_load_more`. Every item is laid out, so the first
layout costs time in proportion to the number of items. After that only what changed is measured:

```rust
SkiaScroll::new().fill().load_more_offset(300)
    .on_load_more(|_me, app: &mut App, cx| {
        let at = app.photos.len();
        app.photos.extend(next_page());
        cx.items_inserted(app.feed, at, app.photos.len() - at); // only the new items are measured
    })
    .content(
        SkiaMasonry::new().split(3).spacing(8).assign(&mut app.feed)
            .items(|app: &App| app.photos.len(), photo_card, bind_photo),
    )
```

An item whose size changes (its image arrived, its text grew) is measured alone, and every item is
placed again from the sizes already known: report a data change with `cx.items_changed(feed, index)`;
a view that changes its own size needs nothing.

Keyboard (a masonry with `accessibility_role(Aria::GRID)` is one Tab stop): Up / Down go along the
column, Left / Right to the nearest tile of the next column, PageUp / PageDown one screen along the
column. The item under a point (drag and drop): `layout.item_at(x, y)`, pixels from the layout's
top left corner; it works for every templated layout with items side by side.

## Loading the next page of a list

Start the next page from `on_load_more` on the scroll, or from `visible_items()` on the list (the
first and last item on screen). Never from the cell's `bind`: a MeasureVisible list binds rows
ahead of the screen to measure them, so a check in `bind` fires a page too early.

Rows of different heights (MeasureVisible) are measured ahead of the screen in each frame's spare
time, the rows next to the screen first, so a fast scroll finds them ready; far rows get their
sizes when the list rests. `measure_budget` caps that work per frame (4 ms by default);
`MeasureBudget::Items(0)` measures only what comes on screen.

## Templated lists (ItemsSource and ItemTemplate)

A list shows the app's own data: `.items(count, template, bind)` on a layout (DrawnUI
`ItemsSource` + `ItemTemplate`). `count` reads how many items the app has, `template` builds one
row and returns it with the handles of what changes in it, and `bind` shows item `index` in a row.
With `RecyclingTemplate::Enabled` only the rows on screen (and a few ahead) exist; scrolled-off
rows are bound to new items. The data stays in the app state; the list only reads it.

```rust
#[derive(Default)]
struct App {
    names: Vec<String>,
    shown: Vec<usize>,
    query: String,
    list: Handle<SkiaLayout>,
    search: Handle<SkiaEditor>,
    submitted: Option<String>,
    opened: Option<String>,
}

fn next_page(from: usize) -> Vec<String> {
    (from..from + 30).map(|i| format!("Contact {i}")).collect()
}

/// What one row is made of: built once per view, reused for every item it shows.
struct Row {
    title: Handle<SkiaLabel>,
    subtitle: Handle<SkiaLabel>,
    /// The item this view shows now: set in `bind`, read when the row is tapped.
    index: Rc<Cell<usize>>,
}

fn row() -> (Build<SkiaLayout>, Row) {
    let (mut title, mut subtitle) = (Handle::default(), Handle::default());
    let index = Rc::new(Cell::new(0));
    let tapped = index.clone();
    let view = SkiaLayout::column().fill_x().padding((16, 10)).spacing(2).background_color(Color::from_rgb(30, 32, 40))
        .on_tapped(move |_me, app: &mut App, _cx| app.opened = Some(app.names[app.shown[tapped.get()]].clone()))
        .children((
        SkiaLabel::new("").font_size(16).text_color(Color::WHITE).assign(&mut title),
        SkiaLabel::new("").font_size(13).text_color(Color::from_rgb(150, 156, 170)).assign(&mut subtitle),
    ));
    (view, Row { title, subtitle, index })
}

/// Shows item `index` in a view the list hands over (a new one or a recycled one).
fn bind_row(row: &Row, app: &App, index: usize, cx: &mut Cx) {
    row.index.set(index);
    let name = &app.names[app.shown[index]];
    if let Some(mut l) = cx.get_mut(row.title) {
        l.set_text(name.clone());
    }
    if let Some(mut l) = cx.get_mut(row.subtitle) {
        l.set_text(format!("Item {}", app.shown[index] + 1));
    }
}

/// The list: a scroll that asks for the next page near its end, around a recycled column.
fn list_for(app: &mut App) -> Build<SkiaScroll> {
    SkiaScroll::new()
        .fill()
        .load_more_offset(600)
        .on_load_more(|_me, app: &mut App, cx| {
            let at = app.names.len();
            app.names.extend(next_page(at));
            refilter(app, cx);
        })
        .content(
            SkiaLayout::column()
                .spacing(1)
                .recycling_template(RecyclingTemplate::Enabled)
                .assign(&mut app.list)
                .items(|app: &App| app.shown.len(), row, bind_row),
        )
}
```

A row's view shows different items as it is recycled, so a tap (or a button inside the row) reads
the item from the row itself: keep the index in the row's handles (`index: Rc<Cell<usize>>`, with
`use std::{cell::Cell, rc::Rc}`), set it in `bind`, and read it in the handler, as `row()` above
does.

When the data changes, tell the list what changed (DrawnUI `ObservableCollection` events), and
it binds and measures only that: `cx.items_inserted(list, index, count)` (a page appended),
`cx.items_removed(list, index, count)`, `cx.items_changed(list, index)` (one item's data),
`cx.items_moved(list, from, to)`, and `cx.items_reset(list)` when everything changed (a new
filter or sort). Rows of one height: `.measure_items_strategy(MeasuringStrategy::MeasureFirst)`
measures the first and uses its height for all; rows of different heights in a long list set
`MeasureVisible` (the default, `MeasureAll`, measures every row before the list shows). `split(n)` on a column lays the items out in `n` columns. For the next page,
`on_load_more` on the scroll fires `load_more_offset` points from the end (see "Loading the next
page of a list"). This example runs as `drawnui/tests/skill_list_and_editor.rs` in the repository.

## Text fields (SkiaEditor)

`SkiaEditor::new()` is a single-line field that fills the width, with 12 x 8 points of padding
inside. It is styled by its own properties, so it fits a dark design:

```rust
fn search_field() -> Build<SkiaEditor> {
    SkiaEditor::new()
        .placeholder_text("Search contacts")
        .placeholder_color(Color::from_rgb(120, 126, 140))
        .text_color(Color::WHITE)
        .font_size(16)
        .background_color(Color::from_rgb(40, 43, 54))
        .corner_radius(10)
        .stroke_color(Color::from_rgb(70, 74, 90))
        .stroke_width(1)
        .cursor_color(Color::from_rgb(110, 160, 255))
        .accessibility_label("Search contacts")
        .on_text_changed(|_me, app: &mut App, cx, text| {
            app.query = text.to_lowercase();
            refilter(app, cx);
        })
        .on_text_submitted(|_me, app: &mut App, _cx, text| app.submitted = Some(text.to_owned()))
}

/// The rows to show changed as a whole (a new filter): the list starts over from the new count.
fn refilter(app: &mut App, cx: &mut Cx) {
    app.shown = (0..app.names.len()).filter(|&i| app.names[i].to_lowercase().contains(&app.query)).collect();
    cx.items_reset(app.list);
}
```

- Text: `.text(..)` sets it, `me.set_text(..)` changes it later; `on_text_changed` gets every edit,
  `on_text_submitted` gets Enter (single line) or the keyboard's Send.
- Focus: `.is_focused(true)` focuses the field once it shows; at run time `cx.focus(Some(id))`
  and `editor.is_focused()`.
- Multiline: `.max_lines(5)` is five lines high, `.max_lines(-1).auto_height(true)` grows with
  its lines; `.return_type(ReturnType::Send)` makes Enter submit a multiline field.
- Passwords: `.is_password(true)` shows bullets; `.max_length(n)` caps the characters.
- Soft keyboards: `.keyboard_type(KeyboardType::Numeric)` (also Decimal, Phone, Email).
- Inside a styled shape of your own (a search bar with an icon), give the editor `.padding(0)`
  and let the shape pad it, and size it by its line rather than a fixed height.

## Scrolling from code

`cx.scroll_to(scroll, x, y, ms)` goes to a viewport offset (animated when `ms` > 0);
`cx.set_viewport_offset_y(scroll, y)` jumps there. To move by a step every frame (an auto-scroll,
a ticker, an animation of the app), call `cx.scroll_by(scroll, dx, dy)`: points from where the
content is, positive toward the end (down, right), kept inside the content. Calls frame after frame
count as scrolling, as a fling does: `SkiaScroll::is_scrolling()` stays true and hover waits until a
frame passes without a call.

## Images that fail to load

- `SkiaImage::retry_loading(n)` (default 1): after a failed load the image tries again, waiting 1 s, 4 s,
  15 s, then 15 s between tries. 0 = no retry, -1 = until the source changes. Every control showing the
  same source shares one timer and one request. A new source (a recycled cell) ends the old one's
  retries at once, so a late picture never lands on new data. A control waiting for its retry shows the picture as soon
  as another control loads the same source.
- In the browser, failed images also load again when the page is back online (the `online` event),
  whatever `retry_loading` says.
- `has_error()` is true while the image shows nothing because of a failure; `on_error` runs once per
  failed load.

## Images: one full copy per source

A `SkiaImage` decodes the whole file, and every control showing the same source shares that one
copy, as in DrawnUi.Net: a picture shown as a thumbnail and then full width is sharp at once, with
no second load. Decoded pictures stay in a cache sized to the device on Android (10 % of the app's
`memoryClass`, 7.5 % on a low-RAM device; logged at start) and of 128 MB elsewhere
(`cx.images().set_budget(bytes)` pins one, `Images::default_budget()` gives the automatic one;
over it, the pictures no control shows go, shown longest ago first) and are served for 30 minutes
(`cx.images().set_max_age(Duration)`): after that the next control showing one loads it again, so a
picture updated on its server shows. `cx.images().clear_source(url)` drops one at once.

At most 5 pictures load at once (`Images::MAX_IN_FLIGHT`); the rest wait in line, the ones a
control shows first, preloads last. A load nobody waits for anymore (a recycled cell moved on to
another item while its picture loaded) is dropped: taken out of the line, or, if it is already
loading, stopped, its slot going at once to the next picture; the picture loads again if a control
asks for it later. Preloads are kept. While a scroll flings faster than its
`velocity_image_loader_lock` (2500 points a second), downloads from the web wait; pictures already
on the device (the disk cache, local files) load at once, as at rest.

With the `http` feature, pictures downloaded from the web are also kept on disk between app starts
and loaded from there, on every platform except the browser (which has its own HTTP cache): the
original files in a `drawnui-images` folder of the platform's cache folder, 250 MB, the least
recently used deleted first, nothing expires. Settings: `Images::set_use_disk_cache(false)` turns it
off, `Images::set_disk_cache_max_bytes`, `Images::set_disk_cache_folder` (before the first picture
loads), `Images::clear_disk_cache()` (all on `drawnui::Images`).

Pictures that arrive together (a list slowing down after a fling) are handed to their controls over
the next frames, nearest to the screen first, at least one a frame, while their decoded bytes fit the
frame's GPU upload budget: their first draw copies them to the GPU, and a burst of them in one frame
would make it late. A picture already loaded shows at once. `drawnui::set_image_upload_budget_ms(ms)`
sets the budget (default 2 ms; 0: every picture at once).

GPU memory: Skia keeps uploaded pictures, cache surfaces and other GPU resources up to a budget of
12 screens of 4-byte pixels (the budget Android's own UI renderer uses), the screen being the
largest area the app can draw in (the monitor its window is on, a phone's screen without its
system bars): 108 MB on a 1080 x 2186 phone area, 169 MB on a 2560 x 1440 monitor (drawnui 1.8.4+;
3 screens before). A scene whose caches go past the budget makes Skia upload every Image cache
again each frame (2.5 ms per frame measured on a Mali phone at 3 screens), so the budget is set
for speed. In the browser the automatic budget leaves Skia's own default (256 MB). What lies past
the budget that nothing uses is freed. `drawnui::set_gpu_resource_cache_bytes(bytes)` sets another budget (0:
Skia's own 256 MB; -1: the default); every GPU platform applies it at its next frame.

## Cache plan: before any screen, panel or overlay

Decide for every subtree whether it is cached, and why, before writing it. Layouts, `SkiaButton` and
`SkiaImage` have no cache of their own. `SkiaScroll` and `SkiaDrawer` manage theirs with `auto_cache`
(on by default, from the next drawnui release): a resting scroll draws with `Operations`, a picture of
what shows in its viewport, and with its own `use_cache` while it scrolls; a drawer draws with
`Operations` while it slides and with its `use_cache` at rest. `auto_cache(false)` gives the control
its `use_cache` at all times.

| What it is | Cache |
|---|---|
| Panel, toolbar, button row or icon over a live surface (3D, camera, video, game) | `Image` on it |
| Rows of a scrolled settings list | `Image` on each row, `ImageComposite` on a group of rows that change one at a time |
| The scroll | `auto_cache` on (the default): a picture at rest, its `use_cache` (`None`) while it scrolls, with `Image` rows |
| The panel shape around a scroll | `CacheType::None` (a `SkiaShape` starts with `Operations`, made again on every scroll) |
| A scroll that code moves every frame through its offset | `auto_cache(false)`, or move it with `Cx::scroll_by`, which counts as scrolling |
| A scroll whose content holds a `SkiaBackdrop` (glass) outside an `Image`-cached parent | `auto_cache(false)`: recorded into the scroll's picture, the glass freezes |
| An invisible control under your own drawing (a transparent `SkiaSlider`) | `CacheType::None` (a slider starts with a double-buffered bitmap) |
| What changes every frame (speed, needle, FPS) | no cache, kept outside cached parents |

- Over a surface that repaints every frame the whole UI is drawn every frame, so a panel without
  caches costs its full price each time even while nothing in it changes.
- One picture per section, not one for a long list: Chrome on many phones allows textures of 4096 px a side.
- A control of your own that reads shared cells in `paint` marks itself (`me.mark(Dirty::DRAW)`)
  when they change, or its cached parent keeps the old look.
- Prove it with a headless test: open the panel, scroll down and up, note `h.cache_records(id)` of
  each cached section, scroll again and assert that no count moved.

**Group before you cache.** Caching is decided per subtree, not per control. Scattered siblings
over a live surface are walked and drawn one by one every frame, even when each one has its own
cache. Put them in one container (`SkiaLayout` for overlays, a stack or row where the arrangement
needs it) and cache that container: the live surface then pays one blit per frame. Under a cached
container the children usually need no cache of their own.

**Pick the type by the group's size and how often it changes:**
- small or medium group that changes on state changes: `Image` (on the GPU in Rust);
- large or near full-screen group: `Operations` (draw commands, no big texture);
- group whose children change independently of each other (a HUD with separate readouts, a long
  hand-built list where one card changes on hover or selection): `ImageComposite`, which records
  only the changed child again;
- a child that repaints every frame does not belong in the group: make it a sibling with no cache,
  so it never makes the whole group record again.

**Move or fade the cached control itself, not a child.** Rotation, scale, translation and opacity
on a cached control are applied when its cache is drawn: nothing is recorded again. The same
change on a child records the cached parent again every frame it animates. Measured headless
(Operations, Image and ImageComposite alike): a rotating child recorded its parent 9 times in 10
frames, the parent's own rotation and opacity 0 times.

**Every-frame redraws come from two places; only one is fixed by a cache.** When the parent surface
repaints every frame (3D, camera, video, a game) and the subtree is stable, a cache saves the whole
subtree each frame, even for a small overlay. When the subtree's own look changes every frame, a
cache is recorded again every frame and only adds work: leave it uncached.

**Default cache of each control** (what you get without `use_cache`):

| Default | Controls |
|---|---|
| `Operations` | `SkiaLabel`, `SkiaRichLabel`, `SkiaShape`, `SkiaSvg`, `SkiaEditor`, `SkiaScrollBar`, `SkiaSpriteSet` |
| `ImageDoubleBuffered` | `SkiaSlider`, `SkiaProgress` (its built-in look); `SkiaLottie` and `SkiaGif` on the desktop and phones |
| `Image` | `SkiaRadioButton` (its built-in look), `SkiaShaderCarousel` |
| `GPU` | the sprites a `SkiaSpriteSet` makes with `define` |
| `None` | layouts, `SkiaButton`, `SkiaImage`, `SkiaCarousel`, `SkiaBackdrop`; in the browser `SkiaGif` (and `SkiaLottie` is `Operations` there) |
| managed by `auto_cache` | `SkiaScroll`, `SkiaDrawer` (see above) |

A `SkiaShape` used as a panel or card around other controls records all of them in its picture:
leave it so when the panel is stable, set `CacheType::None` when what is inside it changes often
(a scroll, a live readout).

## Cache types

`use_cache`: `Operations`, `OperationsFull` (records the canvas clip, for a control that paints
outside its rect), `Image` (an offscreen surface on the GPU; `GPU` is the same), `ImageComposite`
(`ImageCompositeGPU` the same), `ImageDoubleBuffered`. On the desktop ImageDoubleBuffered bitmaps
are made by worker threads in CPU memory: the last bitmap shows while the next one is made, the very
first frame shows a placeholder (the background color or a faint gray); caches on the GPU inside it
are painted live into its bitmap, post-render effects and backdrops are left out. In the browser it
is made in the frame, as Image. A lost GPU / WebGL context is handled by the engine and its hosts:
caches are made again, nothing to do in the app.

Scroll content taller (or wider) than 8192 px caches as `Operations`, never as an image: many
phones' GPUs take textures up to 8192 px a side, and a larger image cache can cost a whole frame to
draw. Give the layouts inside it no image cache of their own either; the content's recording holds
them. On a GPU canvas the engine logs one `[Cache] ... past the 8192 px GPU texture limit` line per
control that does it.

## Transforms, 2D and 3D

Applied at render around the arranged box: layout never changes, and the control's own cache stays
valid while it moves or turns (it is not recorded again). The names are DrawnUI's in snake case.

2D:
- `translation_x` / `translation_y` (points), `rotation` (degrees, clockwise), `scale_x` /
  `scale_y` (`scale` sets both; `scale_x(-1)` mirrors), `skew_x` / `skew_y` (degrees), `opacity`.
- `anchor_x` / `anchor_y` set the pivot as a fraction of the box (0.5, 0.5 = center; 0, 0 = top left).
- Taps land on the drawn control, not on its layout box (the inverse of its render matrix).
- One-shot animations: `cx.translate_to`, `cx.rotate_to`, `cx.scale_to`, `cx.fade_to`; each stops its
  own previous run; chain with `cx.on_finished`. Any other value:
  `cx.start_animator(id, ValueAnimator::new(from, to, ms, easing), |v, cx| ...)`, or
  `cx.animate(id, ms, easing, |t, cx| ...)` for a 0..1 progress.

3D (perspective built in, no shader or matrix of your own; measured headless at scale 1):
- `rotation_y` turns around the vertical axis (a card flip, a door). A 200 x 200 square at 50 draws
  131 wide, the near edge taller than the far one (230 vs 177 px). Positive brings the left edge
  toward the viewer.
- `rotation_x` turns around the horizontal axis: at 40 the square draws 155 tall, the bottom edge
  nearer (225 wide vs 180 at the top). `rotation` stays the flat turn; `rotation_z` turns flat the
  same way, after the 3D turns. They combine: `rotation_x(16).rotation_y(20).rotation(-6)` is a card
  lying on a table.
- `anchor_x` / `anchor_y` are the hinge: with `anchor_x(0)` a `rotation_y` turn keeps the left edge
  in place (a door).
- Past 90 a control shows its content mirrored, as its back: at `rotation_y(180)` a bar drawn at the
  left shows at the right. For a real back side, show a second face while
  `cos(rotation_x) * cos(rotation_y) < 0` and mirror it (`scale_x(-1)` for a Y turn, `scale_y(-1)`
  for an X turn) so it reads right.
- `translation_z` is depth: positive moves the control toward the viewer and draws it bigger,
  negative farther and smaller, turned or flat. Scale = 576 / (576 - z) (576 px = the camera
  distance): -300 = 0.66x, +150 = 1.35x, +300 = 2.09x.
- Cached content under a turn, a scale or a skew is drawn smooth: a cache bitmap is blitted with
  linear sampling and mipmaps once anything distorts it (its own transform, an ancestor's, or the
  picture it is recorded into), with an antialiased border; only moved, it is copied pixel for pixel.
  A picture cache (`Operations`, the default of SkiaShape and SkiaLabel) holding cache bitmaps is
  recorded again once when it starts or stops being distorted, not on every frame. A cached bitmap
  drawn bigger (`translation_z` toward the viewer, a scale up) looks soft: it holds the pixels of its
  flat size.
- Gestures go through the 3D matrix: a horizontal `SkiaScroll` inside a tilted card scrolls with a
  sideways swipe, and a tap picks the item under the finger.
- `Perspective1` / `Perspective2` of DrawnUI are not there.

## Data from other threads (Waker)

The tree lives on the UI thread; never touch it from another thread. A thread that produces data
for a control (camera frames, a sensor, a download) keeps the data in its own shared slot (a
`Mutex` or an atomic) and calls `waker.invalidate(id, Dirty::DRAW)`; the control takes the data
in `paint` (or in `on_props_changed` for `Dirty::APPLY`). Get the `Waker` from `Cx::waker()` or
`Ui::waker()`; it is `Send + Sync + Clone`. The marks are applied at the start of the next frame,
a removed control is skipped, and a burst of calls before that frame wakes the loop once. Call it
once per new piece of data: every call is a frame, and nothing is drawn while no data comes.
In the browser `invalidate` works from the app's own timer or callback and from an exported function
a page script calls. In versions after 1.8.15 it asks for the frame by itself; with 1.8.15 and earlier
call the `requestFrame` that `DrawnUi.start` returns right after it.

Keep the UI thread free to answer the system. A worker that shares a lock with the UI thread
holds it only to copy data, never across a system call: calls on the app's window from another
thread (`ShowWindow`, `FlashWindowEx`, `SetForegroundWindow`, `SetWindowPos` on Windows) send a
message the UI thread must answer, and UI Automation calls can wait on other windows. Ask the
UI thread for window changes instead (a flag in the shared slot plus `waker.invalidate`, then act
in the next frame), or use the asynchronous form (`ShowWindowAsync`). Code on the UI thread (a
`cx.after` tick, an observer) takes only locks no worker keeps across such calls; with that, a
hidden, minimized or covered window keeps answering.

## Textures from outside Skia (camera, video)

A control draws a texture made elsewhere through `PaintCx::gpu()`, in its `paint`. It answers
`None` on the CPU and while the control is recorded for a worker thread (inside an
ImageDoubleBuffered cache: no GPU texture may go there), so keep such a control out of cached
parents and give it no cache. `Gpu::backend()` says which import applies: `import_gl_texture`
(OpenGL, OpenGL ES, WebGL2; `GlTarget::ExternalOes` for Android camera frames),
`import_metal_texture` (macOS, iOS), `import_vulkan_image` with `vulkan_handles()` (Android). The
imports are `unsafe`: the image borrows the texture, so keep the texture alive and unchanged until
`completed_serial()` reaches the `frame_serial()` of the frame that drew it (asking for the serial
is what makes that frame report; frames finish in order). After own GL calls while painting, call
`reset_gl_state()`. A new GPU context (`epoch()` changed) means importing again. On Android with
Vulkan, `vulkan_handles().hardware_buffers` says whether AHardwareBuffers can be imported; Skia
does not sample YCbCr images yet, so a camera frame in the device's own YUV format goes through
OpenGL ES (`GlTarget::ExternalOes`, `Ui::gpu_backend(GpuBackend::OpenGl)`) or an RGB buffer.

In the browser a page script makes the texture (a camera's `<video>` uploaded with `texImage2D`):
`DrawnUi.start(...)` returns `{ module, requestFrame }`; `module.GL.currentContext.GLctx` is the
WebGL2 context, `const id = module.GL.getNewId(module.GL.textures); module.GL.textures[id] = tex;`
gives the id `import_gl_texture` takes, and the app's own `#[unsafe(no_mangle)] pub extern "C" fn`
functions are `module._name`. The script calls one of them with the id (or "a new frame is
there"), then `requestFrame()`. In `paint`, call `reset_gl_state()` before drawing it: the script
changed GL state behind Skia. After a lost WebGL context (`epoch()` changed) make the texture again.

The script puts back exactly the GL state it changed (read it with `getParameter` first):
emscripten keeps its own copy of some of it, the PIXEL_UNPACK_BUFFER binding and the unpack
alignment, and Skia's later uploads go through emscripten, so a binding left behind makes them read
from the wrong buffer. `reset_gl_state()` resets only Skia's own cache.

A second WebGL context (a recorder at another size) works in the same module:
`const h = module.GL.registerContext(gl2, { majorVersion: 2 })`, then `module.GL.makeContextCurrent(h)`
around the calls into it; Skia's `gpu::gl::Interface::new_native()` and `gpu::direct_contexts::make_gl`
use whichever context is current. Save `module.GL.currentContext.handle` first and make it current
again before returning; drop that context's Skia objects while it is current. To encode its frames
with WebCodecs, make the frame from the canvas itself (`new VideoFrame(offscreenCanvas, { timestamp })`):
Chrome refuses one made from `transferToImageBitmap()` when the WebGL context has `alpha: false`.

## GL work off the UI thread (shader programs)

Compiling and linking a GL shader program can hold a frame for 70 to 300 ms. `Gpu::gl_worker()` (from
`PaintCx::gpu()`) gives a thread with its own GL context in the share group of the frame's context,
on Windows and Linux OpenGL and Android GL; `None` elsewhere (Metal, Vulkan, the CPU, the web: there
use `KHR_parallel_shader_compile`). `worker.submit(|load| ...)` runs the job there, `load(name)`
giving its GL functions; the returned `GlTicket` turns `is_done()` once the GPU finished it, and the
program, buffer or texture it made is then used on the frame's context. Poll the ticket after frames
and draw the object once it is ready. `is_lost()`: the job never ran (the driver refused the
worker's context), do the work in the frame instead; `ticket.epoch() != gpu.epoch()`: the objects
died with a lost context, make them again. The first `gl_worker()` call makes the context (about
15 ms, once): ask for it while the app loads. Jobs run one at a time, in order, and never use Skia.

Work after frames that belongs to no control (a loading screen compiling the shaders of models
that do not exist yet): `cx.queue_gpu_task(|g| ...)` is called after frames with the GPU context
(`g.gpu`, its `gl_worker()` included), the same budget as `Control::idle_gpu`, and answers the
same (`Wait` / `Later` again after the next frame, `Worked`, `Done` removed). Frames are asked for
only while tasks wait; without a GPU context tasks are never called.

## A subtree at its own scale (recording overlays)

A control can lay one child out at another size and scale than the screen's, e.g. an overlay
burned into recorded video: `cx.measure_child_scaled(child, w, h, scale)` in `measure` and
`cx.arrange_child_scaled(child, rect, scale)` in `arrange`, the same way every time (a control
has one layout). In `paint`, `cx.record_child(child, bounds)` gives a `Picture` of it (no GPU
textures inside, safe to replay on another thread or GPU context); record it again only when
`cx.child_base(child).content_epoch()` moved. To preview it, draw that picture scaled into the
control's rect. Such a child is off screen: it is never painted on the screen, takes no gestures
and is left out of accessibility.

## Device rotation (camera stills, recording)

How the device is held, whatever the screen shows (an app locked to portrait still knows):
`cx.device_rotation()` is 0, 90, 180 or 270 degrees clockwise from the device's natural position
(90 = left side up, DrawnUI's LandscapeRight; 270 = LandscapeLeft), snapped at 45 degrees; a device
lying flat counts as 0. Mobile hosts read the motion sensor only while a mounted control listens:
`Build::listen_device_rotation()` (or `Cx::listen_device_rotation(id, on)`), and that control's
`Control::on_device_rotation(cx, degrees)` runs once per new value. Turn a photo by the value read
when it was taken; read it when a recording starts and keep it. The desktop and the browser always
answer 0.

## Gestures in the browser

`Ui::gestures(GesturesMode::Lock)` (DrawnUI `Canvas.Gestures`) makes the canvas own every touch:
no page scroll, rubber band, iPhone Safari pull-down or text selection starts on it, while taps
still reach the soft keyboard and the accessibility overlay. Use it for full-screen apps and games.
`Enabled` (the default) leaves the page what the app does not use (the wheel) and the page's CSS
decides touch panning. Native hosts ignore it.

## Talking to the page and the outside (Fiddle API)

`drawnui::Fiddle` (in the prelude) is the same API as DrawnUI for .NET `Fiddle` and DrawnUi.React, with the
same names and the same messages, so one embedding page serves every engine.

- **Query:** `Fiddle::query()` gives a `FiddleQuery`: `get`, `has`, `keys`, `count`, `text(key, fallback)`,
  `int`, `double`, `bool` (`1`, `true`, `yes`, `on`), `csv` (numbers, bad items skipped), `list`. Keys match
  in any case, `+` is a space, `%XX` decoded, keys 1-64 and values up to 2048 characters kept.
  Browser: the page's `location.search` (or `window.fiddleSearch`). Desktop and phones: a launch argument
  `"?a=1&b=2"` or `--query=a=1&b=2`, else the `DRAWNUI_QUERY` variable. Read it while building the tree.
- **Events out:** `Fiddle::emit(name, data)` (`data`: anything that becomes a `serde_json::Value`, at most
  4 KB as JSON; name 1-64 characters, else `Err`). Browser: `{ fiddle: name, app, data }` by `postMessage`
  to the embedding page, and a `fiddle` event on the page itself. Desktop and phones: the handler set with
  `Fiddle::on_emit(|name, json| ...)`.
- **Messages in:** `Fiddle::on_message(|app: &mut App, cx, name, data| ...)` runs on the UI thread with the
  app's state at the next frame; change controls through `cx` as in any handler. The embedding page sends
  `iframe.contentWindow.postMessage({ fiddle: name, data }, '*')`; `ready` and `open` are the host's own
  names and never arrive. From Rust (a desktop host, a socket thread, a test): `Fiddle::post_message`.
  Keep the iframe in view while it takes messages: WebKit runs an off-screen iframe at about 1 frame a
  second, so a change sent from a control below it draws late. After each `postMessage`, scroll the
  iframe back into view when it is not fully visible (drawnui-web-tweaks, section 3).
- **JSON in:** `Fiddle::load(url, on_json, on_error)`: https only, URL up to 2048 characters, 32 loads at a
  time, answers up to 256 KB, both callbacks with the app's state. Browser: the page fetches it, so the
  server must allow the page's origin (CORS). Desktop and phones: fetched directly, feature `http`, 5 s.
  Errors read `HTTP 404`, `bad JSON: ...`, `response too large (> 256 KB)`.
- **Links:** `Fiddle::open(url)` (http and https). Embedded: `{ fiddle: 'open', url }` to the page, which
  decides; a page of its own goes there; desktop and phones open the browser.
- **Ready:** the page announces "ready" after the first frame. `Fiddle::hold_ready()` while building
  holds it (a picture still downloading), `Fiddle::ready()` releases it after the next frame. Pages ask
  `isHoldingReady()` from the object `DrawnUi.start` resolves to and wait for the
  `drawnui-ready-released` window event.
- `Fiddle::mode()`: `"wasm"` in the browser (or the page's `DrawnUi.start({ fiddleMode })`), `"native"`
  elsewhere.

## Pinch and turn (two fingers)

The first finger drives the pointer as always. While a second one is down, every Panning carries
`gesture.manipulation` (DrawnUI's `Manipulation`): `scale` is the fingers' spread now over the
previous move minus 1 (zoom by multiplying `1.0 + scale`), `rotation` the degrees turned since the
previous move, `scale_total` / `rotation_total` their sums since the finger count changed,
`center` the middle of the fingers in canvas pixels, `touches_count`. `gesture.touches` counts the
fingers on every press gesture. A second finger makes the press no tap and no long press. Take the
Down (`Handled::Yes`) to own the press, then read `manipulation` on its Panning. Android, iOS and
the browser send the other fingers; in the browser use `GesturesMode::Lock` so the page does not
zoom instead. Tests: `Headless::pinch(center, from, to, duration_ms, steps)`.

## App menu: bar when wide, hamburger drawer when narrow

The rules are engine-wide (drawnui skill, "An app menu"). In Rust: the drawer is `SkiaDrawer::new().direction(DrawerDirection::FromLeft).header_size(0.0)` with a width of min(320, 85% of the window) and `vertical_options(LayoutOptions::Fill)`, inside an overlay layer above the page that also holds the dim layer; open and close with `is_open` (`set_is_open` / `open()` / `close()` on its `Mut`), follow a finger closing it with `on_is_open_changed`, and hide the layer in `on_state_transition_complete(false)`. When something inside the drawer closes it (a "Show trips" button), keep the open flag in the app state: `.observe(|me, app: &App| me.set_is_open(app.open))` on the drawer, `on_is_open_changed` writes a swipe back to `app.open`. (why: "A control's own handler" below). Its content is a header plus a vertical `SkiaScroll` with every menu under its name. Never open the narrow menu as one `open_popup_window` dropdown: it runs off a short window. Keep `open_popup_window` for the wide bar's dropdowns.
An empty submenu keeps its line's look and its "›", and opening it does nothing (check its lines before opening a level); only the drawer shows a dimmed placeholder line under its caption.

## Popup windows (context menus, dropdowns)

`cx.open_popup_window(content, anchor, options)` shows any controls over everything and returns a
`PopupId`. On the desktop (Windows, macOS, Linux on X11) the popup is a window of its own, so it can
open past the edges of a small app window, the way native menus do: frameless, always on top, no
taskbar or Dock entry, on the monitor where it opens, at that monitor's scale. On Windows it never
takes the activation, so the app keeps the keyboard. In the browser, on Android and iOS, and on
Wayland it is drawn on the canvas and kept inside it. The code is the same everywhere.

```rust
// A right-click menu where the click was.
ui.on_context_menu(|app: &mut App, menu, cx| {
    app.popup = Some(cx.open_popup_window(my_menu(), menu.location, PopupWindowOptions::default()));
    true
})
// A dropdown below its button: anchor it to the control.
SkiaButton::new("Fruit").assign(&mut app.fruit).on_tapped(|_me, app: &mut App, cx| {
    app.popup = Some(cx.open_popup_window(fruit_list(), app.fruit, PopupWindowOptions::default()));
})
// An item picks and closes.
.on_tapped(|_me, app: &mut App, cx| {
    if let Some(popup) = app.popup.take() {
        cx.close_popup_window(popup);
    }
})
```

- The anchor is a point (canvas points, e.g. `menu.location`), a `Rect`, or a control (a handle or a
  `ControlId`). A point opens the popup with its top-left corner there. A rect or a control opens it
  below, left edges together. Where the screen ends, it opens on the other side.
- Size: what the content measures to, or `options.size` in points. A popup taller than the screen is
  cut to the screen, and its content is measured again inside it, so a scroll in it scrolls.
- Round corners and shadows: a popup window drawn on the GPU (the default) is opaque on Windows with
  some GPUs and on Linux X11, so the corners outside a round panel show dark. On Windows set
  `PopupWindowOptions { cpu: true, .. }`: the popup is drawn on the CPU into a window with per-pixel
  alpha, and the desktop shows through where nothing is drawn. It suits menus and dropdowns; a large
  popup that animates costs a CPU upload per frame. On macOS the window is transparent either way
  (`cpu` changes nothing there); on X11 it stays opaque.
- `PopupWindowOptions { on_canvas: true, .. }` draws it on the app's canvas, inside the window, also
  on the desktop. The browser, phones and Wayland always draw popups on the canvas.
- It closes on a press outside it (that press reaches nothing, as with a native menu; a right click
  outside still asks for a context menu, so the next menu opens there), on the wheel outside it (which
  still scrolls what is under the mouse), on Escape, when the app loses the keyboard to another app,
  when the app's window is moved, resized or minimized, and on `cx.close_popup_window(id)` / `cx.close_popup_windows()`.
  `Ui::on_popup_window_closed(|app, id, cx| ..)` runs for every popup that closed, whatever closed it:
  a menu bar unselects its title there.
  When it closes, the keyboard goes back to the control that opened it (the control it is anchored
  to, else where the keyboard was as it opened), unless the keyboard went elsewhere meanwhile.
- Menus and dropdowns with round corners: `PopupWindowOptions { cpu: true, .. }`, so on Windows the
  corners show what is behind them.
  With `PopupWindowOptions { close_on_pointer_leave: true, .. }` it also closes once the mouse has been
  outside both the popup and the app's window for 300 ms. `cx.is_popup_window_open(id)` says if it is
  still open.
- Its content is part of the app's tree: the same state, fonts and handlers. Taps, hover, the wheel and
  screen readers work as in the window, and Tab stays inside the top popup. Give menu items
  `accessibility_role(Aria::MENU_ITEM)`.
- An open popup that does not change costs no frame time: it is drawn again only when its content
  changes.
- `SkiaShell`'s `open_popup` is a different thing: content centered over a dimmed page, inside the app.
- Tests: `Headless::popup_windows(true)` plays a desktop host. Then `popup_window_requests()`,
  `place_popup_window(id, width, height, scale, offset)`, `draw_popup_window(id, w, h)`,
  `popup_tap(id, x, y)` and `popup_hover(id, at)` drive the popup's window. Without that call, popups
  are on the canvas, as in the browser.
- A menu line that opens a system dialog (a file picker): close the menu with
  `cx.close_popup_window(menu)`, then open the dialog in the same handler (`rfd::FileDialog::new().pick_file()`).
  The closed popup's window leaves the screen at once, so the dialog shows with nothing over it.
- On Windows a popup window is owned by the app's window: it stays above that window, and dialogs and
  other apps' windows come in front of it.

### Desktop menu bar

A row of titles with `Aria::MENU_BAR`, each title an `Aria::MENU_ITEM` that opens its menu below it
with `cx.open_popup_window(menu, title, options)`; the menu has `Aria::MENU` and its lines
`Aria::MENU_ITEM` (`MENU_ITEM_CHECKBOX` / `MENU_ITEM_RADIO` with `accessibility_is_pressed` for
toggles). Desktop users expect this, from the mouse and from the keyboard alone:

- **Mouse:** a click opens a menu; while one is open, the mouse over another title opens that one.
- **Alt alone** puts the keyboard on the bar: the first title lit, no menu open; a text field that had
  the keyboard gives it up (remember `cx.focused()`, give it back with `cx.focus(...)` on leaving). Alt
  with the underlined letter opens that menu.
- **On the bar:** Left and Right go round all titles; Down, Enter or Space open the lit title's menu on
  its first usable line.
- **In a menu:** Up, Down, Home and End move through the usable lines only (dimmed lines and separators
  skipped) and go round at the ends. Right opens a submenu, or the next menu; Left closes the submenu,
  or opens the previous menu. Enter or Space run the line. Escape closes one level (submenu, menu, then
  the bar); Alt also leaves. Leaving gives the keyboard back to where it was.
- **Look:** the keyboard's place (a title, the open menu's title, the lit line) uses the menus'
  selected look in the accent color, clearly visible; the mouse hover keeps its lighter look. A resting
  mouse never takes the highlight back while the keyboard drives (a menu opening under it is no move:
  count real `GestureKind::Pointer` moves with `consume_gestures`), a real move does.
- **Shortcuts** at the right of each line, working with the menus closed too.
- **Screen readers:** `set_accessibility_is_expanded(Some(open))` on each title, and the reader follows
  the lit line: `cx.set_accessibility_focus(line)` whenever the keys move it.

Handle the bar's keys in the app's key handler (`Ui::on_key_down` / `on_key_up`, Alt alone on the key
up). The canvas's keyboard navigation runs first: when it already pressed the control the keyboard is
on, the handler sees `event.handled` and skips that Enter or Space. For a plain menu or list that the
engine walks itself, `.keyboard_wrap(true)` on the group makes the arrows go round. Test the menu keys with popup windows on (`Headless::popup_windows(true)` and the host's
`place_popup_window`), not only with menus on the canvas.

## Editor caret from code

`set_text`, then `set_cursor_position(usize::MAX)` (after the text) and `cx.focus(Some(editor))`,
all in one handler, opens a field with the caret after its new text; a field focused from code with
no caret set gets it at the end too. To put the caret where the user tapped, ask
`cx.editor_cursor_at(editor, point)` (canvas points, as a gesture's location) and pass the result to
`set_cursor_position`.

## Tooltips

`.tooltip("Save")` on any control: its text shows in a small bubble when the mouse rests on the
control for 600 ms, centered 6 points above the control (6 points below it where there is no room
above), and it stays put while the mouse moves over that control; moving to the next control with a tooltip shows that one at once. The innermost control with a
tooltip wins. It closes when the mouse leaves, on a press (and stays closed over that control), the
wheel, a key, or when the content moves under the mouse; a finger never shows one. It takes no
clicks and is not read by screen readers. On the desktop it is a window of its own, so it can reach
past the app window. `Ui::tooltip_style(TooltipStyle { .. })` sets colors, font, corner radius,
padding, max width, the show delay and the follow window, or `content` to build your own.
`Ui::tooltips_from_accessibility(true)` gives controls without a tooltip their accessibility hint, or
the accessibility label of a control that shows no text (an icon button). `TooltipStyle { at_cursor:
true, .. }` opens it at the mouse instead, below and to the right of where it rested (above it where
there is no room), as the Windows and macOS tooltips do; `offset_x` / `offset_y` move it from where it
would go. `cx.set_tooltip_style(style)` and `cx.set_tooltips_from_accessibility(on)` change them at
run time (a theme switch), from the next tooltip shown.

## Points in a control of your own

`GestureCx::point` (in `on_gesture`) and the `local` point of `Control::cursor` are in the same
space as `PaintCx::rect`: pixels, untransformed, but NOT measured from the control's left / top.
`rect.left` is usually not 0 (padding, siblings), so hit tests against positions computed from 0
land off by that much. Keep `rect.left` / `rect.top` from `paint` (a `Cell`) and subtract them, or
compare with positions in `rect` space.

## Blurred paths that change (glow, soft shadow in your own drawing)

Skia keeps the blurred picture of every path drawn with a blur mask filter on the GPU, ready to be
drawn again. For a path built anew on each change (a glowing digit, a live gauge, a waveform) mark it
as volatile, and memory stays level:

```rust
let mut path = builder.detach();
path.set_is_volatile(true);
```

Measured on a seven-segment display with a glow, changing all the time (Windows, OpenGL): 97 MB for the
whole app, level; without the mark it climbs to about 580 MB. Leave a path that
stays the same unmarked: its kept picture makes it faster.

## Mouse cursor

The engine shows the hand over anything with a tapped handler or `accessibility_can_interact`, and
the I-beam over editable or selectable text. A control of your own picks its cursor by implementing
`Control::cursor(local)` (`local`: the point in its own space, pixels): `Some(Cursor::Pointer)`,
`Text`, `ResizeLeftRight` (a splitter between columns), `ResizeUpDown` (between rows) or `Default`;
`None` leaves it to the engine. A control that is only dragged (a splitter grip) gets no hand from
the engine: return its resize cursor from `cursor`.

## Key order

Every host hands a key to the focused control first (its own key handling; returning true claims the
key), then to the canvas's keyboard navigation (Tab stops, Enter / Space on the control the keyboard
is on, the arrows in a group, slider steps, Escape closing a popup), then to the controls that listen
to every key (`.listen_keys()`, a `DrawnGame`) and the window-level handlers (`Ui::on_key_down` /
`on_key_up` / `on_key_char`). Those learn whether navigation used the key: `event.handled` (in the
browser Tab is the page's, so it covers Enter, Space and the arrows). A game skips handled keys:
`.on_key_down(|_me, app, cx, e| !e.handled && my_key(app, cx, e))`. On a game screen, turn
`cx.set_arrows_start_keyboard_navigation(false)` while it plays (back on for menu screens), so its
first arrow is the game's. When a
popup window closes with the keyboard in it, the keyboard goes back to its opener, unless the app put it
somewhere in that frame (`cx.set_accessibility_focus(control)`) or kept it (`cx.keep_accessibility_focus()`).

**A custom control that takes the keyboard on a click** (an emulator screen, a canvas, a game
field): the canvas gives the focus on the completed tap to the control that took the tap, if it can
be focused, and clears it for a tap that nothing took. So build it with `.can_be_focused(true)` and
answer `Handled::Yes` for both `GestureKind::Down` (call `cx.focus()` there) and
`GestureKind::Tapped`. Taking only the Down gives the focus and loses it again on the same click.
`cx.focus(Some(id))` from a game loop at start works too. A focused control whose `on_key` returns
true keeps Tab, Escape and Enter away from the canvas's navigation; leave the function keys to the
app (return false) so it keeps a way out to its toolbar.

Headless tests of an app with a running game loop: `settle()` and `tap()` panic (the tree never
settles); step with `frame_after(ms)` and send `ui.pointer(Down / Up)` yourself, Down and Up with
no frame between for a tap. `settle()` moves the clock to every timer that waits, so a `cx.after`
has run when it returns (step with `frame_after` to see the state before it); a focused editor's
blinking caret does not keep it waiting. A font registered with `Ui::font` loads from the working
folder (a test's: its package folder); one whose file is not there arrives with
`ui.asset(index, bytes)` (index in registration order), and until then nothing is laid out.

The Menu key and Shift+F10 (macOS: Shift+F10) open the context menu of the control the keyboard is on,
as a right click at its center would: the first control up from it with `.on_context_menu(...)`, else
`Ui::on_context_menu`; `menu.source` is `ContextMenuSource::Keyboard`. A screen reader's "show menu"
(VoiceOver VO+Shift+M, Narrator / NVDA's context menu command) does the same on its node. This runs in
the canvas step, so the app's own key handlers see `event.handled`: never open a second menu for the
Menu key yourself. With no control in keyboard focus the menu opens where the pointer is.

## Closing the app (desktop)

`Ui::on_app_closing(|app, cx| -> bool)` is the app's closing step on Windows, macOS and Linux: it runs
when the user clicks the window's close button, presses Alt+F4 or Cmd+Q. Return true to let the window
close, false to keep it open, for example to ask "save first?" in the app's own dialog, and end the app
later with `cx.close_app()` (it closes without asking again). Without a handler the window closes at
once. Phones and the browser have no closing step: the system pauses or ends those apps, and
`close_app` does nothing there. Tests: `Headless::request_close()` plays the close button,
`take_close_app()` tells whether the app ended itself.

## A picture of the window (Save screenshot)

`cx.take_screenshot(|app: &mut App, shot, cx| ..)` hands the app the next drawn frame of its window:
`shot.width`, `shot.height` in pixels, `shot.rgba` (8 bits per channel, not premultiplied).
`shot.encode_png()` gives the PNG file's bytes; it takes a while for a big window, so encode and
write on a thread of your own, and show the result (a toast) back on the UI thread (see "Data from
other threads"). Close the menu that
asked for it first (a ~300 ms animation, then the call), so the picture shows the screen alone.
Popup windows of their own are not in it.

## Window focus (the app in front or not)

`Ui::on_window_focus(|app: &mut App, focused, cx| ...)` runs when the app's window gets the keyboard
(`true`) or loses it to another app (`false`), once per change. `cx.window_focused()` reads the last
value; it is `true` until the host has reported one.
- Desktop: it follows the window's own focus events, right away. Opening or clicking a popup window
  of the app is not leaving it.
- When a click on a window in the background brings it to the front, Windows and macOS give the
  focus first: this callback runs before that click's Down reaches any control. An app that should
  only come forward on such a click, and act on the next one, notes the time here and treats a
  press that comes a few milliseconds later as the activating click. An X11 window manager may give
  the focus after the click.
- Browser: window focus and blur. Phones: `true` while the app is shown, `false` while hidden.

## Light or dark system appearance

`Ui::on_system_theme_changed(|app: &mut App, theme, cx| ...)` gets `SystemTheme::Light` or
`SystemTheme::Dark`: once when the host learns it (at start, before the first frame), then once per
change (the user switches it in the system settings, or the system follows the time of day).
`cx.system_theme()` reads the last value, `None` before a host reported one or where the host
cannot tell. Restyle the app in the handler (its colors, a theme flag in the state); without a
handler nothing runs and nothing is redrawn.
One card or a small screen: `.observe(...)` on its colors and texts, it runs after every state change.
A whole app: rebuild the content under the same root. A recycled list: `cx.items_reset(list)` after
the switch binds every row again and keeps the scroll offset.
- Windows and macOS: from the window. Linux: where the desktop reports it (Wayland), not on X11.
- Browser: `prefers-color-scheme`.
- iOS and Android: not reported yet (`None`).

## Designer actions

Declare the states the DrawnUI Designer (and agents through its MCP) can jump the app to, so a
level, a game state or a dialog is one click away instead of played to:

```rust
let mut ui = Ui::new(Game::default(), build);
for level in 1..=20 {
    ui = ui.designer_action(format!("Levels/Level {level}"), move |game: &mut Game, cx| game.start_level(level, cx));
}
let ui = ui.designer_action("Dialogs/Options", |game: &mut Game, cx| game.show_options(cx));
```

The path's groups come before the name, slash-separated. The same path replaces an action in its
place; the designer lists them in declaration order. A screen offers its own while shown with
`cx.add_designer_action(path, |game: &mut Game, cx| ...)` and takes them back with
`cx.remove_designer_action(path)`. Actions run on the UI thread with the app state; only names and
closures are kept, nothing runs unless a designer asks.

## 3D models (the drawnui-add3d add-on)

3D lives in its own crate next to drawnui: `drawnui-add3d = "1.0"` in `[dependencies]` and
`use drawnui_add3d::prelude::*;` (its controls, their `...Build` / `...Set` traits, shapes and looks). A
glTF 2.0 binary (`.glb`) drawn in 3D inside any layout, from its bytes:
`SkiaModel3D::new(include_bytes!("assets/boss.glb"))`. It draws through the
GPU context the UI uses (WebGL2 in the browser; other platforms draw nothing yet), so give it no cache
and keep it out of cached parents.

```rust
SkiaModel3D::new(BOSS)
    .animation("Idle")               // looped from the start (else the file's first)
    .crossfade_ms(250.0)
    .view_angles(30.0, 8.0).zoom(0.8)  // camera fits the scene; drag turns it (.orbit(false) off)
    .assign(&mut app.boss)
    .on_tapped_3d(|me, app: &mut App, _cx, hit| { me.play_once("Hit"); app.last = hit.material.clone(); })
    .on_animation_ended(|_me, app: &mut App, _cx, name| app.log.push(name.to_owned()))
```

From handlers with `cx.get_mut(app.boss)`: `play(name)` loops, `play_once(name)` plays once then blends
back to the loop that played before, `hold(name)` stays on the last frame, `play_layer` / `stop_layer`
run another object's animation at the same time, `set_playing`, `set_speed`, `set_auto_rotate`. Parts by
name: `set_node_visible` / `set_node_translation` / `set_node_rotation` (degrees) / `set_node_scale` /
`reset_node`, `set_material_color(name, Some(color))` (a configurator's color swatch; `None` = the file's)
and `set_material_visible`. Names come from the file: `animations()`, `node_names()`, `material_names()`.
A tap reports the nearest surface under the finger (`ModelHit { node, material, point }`); taps on empty
space fall through to what is behind. Read: base color and one color texture, one light; no normal or
metallic maps, no compressed (Draco, meshopt, KTX2) files, no morph targets, 64 bones per skin.

Many objects on one 2D game field: one `SkiaScene3D` layer, not one control per monster. It draws
every object in one pass and reads each model once:

```rust
SkiaScene3D::new().model("slime", SLIME).model("coin", COIN).tilt(30.0).fill().assign(&mut app.field)
    .on_tapped_3d(|me, _app: &mut App, _cx, hit| { me.play_once(&hit.object, "Hit"); })
// in the game loop, through cx.get_mut(app.field):
field.add("m7", "slime", x, y, 46.0);          // stands at (x, y) of the layer in points, 46 tall
field.play("m7", "Walk"); field.set_facing("m7", 90.0); field.set_speed("m7", 1.2);
field.set_position("m7", x, y);                 // every frame, like a sprite's left / top
```

Lower objects (bigger y) are drawn in front; the whole layer is one depth among the 2D layers (a
sprite cannot sit between two of its objects). A still layer asks for no frames.

Made in code, drawn like an illustration (loaders, badges, rewards, likes, confetti): parts from
`Mesh3D` shapes, flat colors, an outline. Smooth at any size, no model file:

```rust
let medal = Model3D::new()
    .part("disc", Mesh3D::cylinder(1.0, 0.22), gold).turned(90.0, 0.0, 0.0)
    .part("star", Mesh3D::extrude(&star_path, 0.08), Color::WHITE).at(0.0, 0.0, 0.16);
SkiaModel3D::from_model(&medal).look(Look::Flat).outline(2.5, ink).orbit(false).view_angles(0.0, 0.0)
// animate from the app: set_view_angles (spin), set_node_translation / _rotation / _scale per part,
// set_material_color per part, and the control's own scale_to / rotate_to / fade_to.
```

`Mesh3D::extrude` takes any Skia path (y down), centered, and fills it the way Skia fills the path
(nonzero or even-odd): text, logos and rings keep their holes, each with its own inner walls. `lathe(&[(radius, height)], segments)` turns a side profile.

## Sound (the drawnui-audio add-on)

Sound lives in its own crate next to drawnui, `drawnui-audio`, on Windows, macOS, Linux, iOS,
Android and the browser, in Impulse Tracker's model: numbered channels play samples as notes. It
needs nothing from the engine: any app adds it.

```toml
drawnui-audio = "0.1"
```

```rust
use drawnui_audio::{Audio, Layout, Loop, Note, Sample};

let audio = Audio::open()?;                    // the default output device
let brick = Sample::decode(&bytes)?;           // WAV, MP3, OGG Vorbis, FLAC, decoded once
let music = Sample::streamed(music_bytes)?;    // decoded while it plays
audio.channel(0).set_reserved(true);           // the music's own channel
audio.channel(0).play(&music, Note { looped: true, ..Note::default() });
audio.play(&brick, Note { pan: Some(-0.5), volume: 0.8, ..Note::default() });   // next free channel
let ch = audio.channel(2);
ch.set_volume(0.7); ch.set_pan(0.3); ch.set_muted(false); ch.set_solo(false);
ch.play(&brick, Note { speed: 1.5, ..Note::default() });   // a fifth up
ch.set_speed(1.2); ch.set_note_volume(0.5); ch.stop();      // slides, fades, note cut
```

- Channels: `audio.set_channels(n)` (1 to 1024, 16 at first; idle channels cost nothing); each plays one note, a new note cuts
  it, `Note::keep_previous` lets it ring on in the background (IT's "continue"). `audio.play` takes
  the first free channel that is not reserved, else the one whose note started first.
- Samples play at their own pitch on any output (any file rate, cubic interpolation); loops with
  `sample.with_loop(Loop::Forward { start, end })` or `Loop::PingPong`; `Note::start` is the sample
  offset; `Sample::from_frames(frames, Layout::Mono, rate)` for sound made in code.
- Panning: -1 left, 1 right; a mono sample has equal power (full in both at the center), a stereo
  one is balanced.
- Streams the app pushes (an emulator's sound chip): `audio.stream(Layout::Mono, 100)`, then
  `push(sample)` per sample (no allocation, no lock) or `push_slice`; it plays silence when dry and
  drops beyond its room. Keep `queued_ms()` at 50 to 80 ms by making one step more or less, and slow
  down only while the output is pulling (the queue dropped since the last frame): a paused, stalled
  or null output (`Audio::null` with no `render`) keeps the queue full, and a loop that holds back
  whenever it is high stops for good.
- Generators: `audio.generator(Layout::Mono, |buffer| ...)` fills each buffer on the audio thread
  (the page's thread in the browser): short, no locks, no allocation. Drop the handle to remove it.
- Streams and generators run at `audio.sample_rate()`; `audio.speakers()` is the output's channel
  count. `audio.set_volume` is the master volume.
- Sound plays on its own thread and needs no frames: it keeps playing while the window is minimized,
  covered or in a hidden tab, where DrawnUI draws no frames and the CPU rests. Work that must go on
  then (a player moving to the next track, an emulator making its sound) runs off the frame loop, on a
  thread or inside a generator; frame loops and game loops stop with the frames.
- A game that must keep going while hidden (an emulator feeding its sound chip, game time):
  `DrawnGame::new().allow_in_background(InBackground::Loop)`. Its loop keeps running at the
  display's rate with the real time between ticks; nothing is laid out or drawn, every other loop
  and animation sleeps, and the first frame after the window shows again draws the current state.
  Default `InBackground::None`: the loop sleeps with the rest. Browser: Chrome runs it at full rate
  in a hidden tab while the page plays sound (measured 59 ticks a second); a silent hidden tab gets
  one tick a second. Phones keep an app running in the background only with a background mode the
  app declares itself (iOS audio background mode, an Android foreground service).
- Visibility reports a minimized desktop window too, so pausing there silences a music player.
  Pause where the platform expects it (phones), e.g.
  `.on_visibility_changed(|app: &mut App, visible, _cx| if cfg!(any(target_os = "android", target_os = "ios")) { app.audio.set_paused(!visible) })`.
  When the playing device goes away (headphones unplugged), the output opens the default device again.
- Browser: sound may start only after the user's first click, tap or key on the page. The output
  opens its audio inside that gesture, at 48000 Hz stereo, with a clean console; until then
  `is_running()` reads false. The add-on links emscripten's OpenAL (Web Audio) by itself: no flag in
  `.cargo/config.toml`. Music: prefer `Sample::streamed` (decoding happens on the page's thread).
  iPhone and iPad Safari stop a page's audio on an app or tab switch: the output resumes it when the
  page shows again or at the next tap (drawnui-audio 0.1.3+); the app needs no code for it.
- Feature `files` (on by default) brings the decoders (about 650 KB in a browser build); an app that
  only pushes streams sets `default-features = false`.
- Linux builds need the ALSA headers (`libasound2-dev` on Debian and Ubuntu).
- Tests: `Audio::null(rate, speakers)` has no device; `render(frames)` mixes everything on the spot
  and returns the samples, `recorded()` all of them.

### Spatial audio for Rust games (unreleased)

Check that selected `drawnui-audio` source declares feature `spatial` before enabling it.
For moving mono sounds use `audio.spatial_generator([right, up, forward], reference_distance, fill)`.
Fill mono samples at `audio.sample_rate()` without locking or allocating. Keep returned
`SpatialGenerator` alive and update `set_position([x, y, z])` and `set_volume(gain)` from game loop.
Project source minus listener onto listener's unit right, up and forward vectors. Use consistent
units. Gain halves for each distance doubling beyond reference distance. Direction changes
crossfade over 10 ms. Use headphones to judge elevation. For custom mixers allocate 1
`Spatializer::new(rate, reference_distance)` per source before callback, set position per
block and call `process(mono)` for each frame. Keep Doppler and occlusion in game logic.
Credit Bill Gardner and Keith Martin, MIT Media Laboratory, 1994, for
[KEMAR responses](https://sound.media.mit.edu/resources/KEMAR.html). See `drawnui-audio/README.md`
and Coast gulls in `drawnui-add3d/examples/coast/traffic_sound.rs`.

## Rust native libraries inside other apps (.NET, C, C++)

A crate built as a `staticlib` for another app (a .NET package, a C++ host) carries its own copy of Rust's std. Two
such libraries in one binary collide: `duplicate symbol: rust_eh_personality` and the allocator shims, as Rust's own
reference warns ("multiple Rust staticlib files are likely to conflict"). It hits every platform where the app links
static libraries into one file: the browser (emscripten, wasm-ld) and iOS / Mac Catalyst (force-loaded
xcframeworks). Android `.so`, Windows `.dll`, Linux `.so` and macOS `.dylib` are separate files, each with its own
std, and coexist.

- One Rust static library per app, built from a crate that depends on every Rust part the app needs (Mozilla calls
  this the "megazord"). Packages that ship static libraries agree on which one carries the shared C API; the others
  leave their own out when it is linked (a shared build property that the linking package sets at evaluation,
  checked in each package's link condition).
- Keep that C API small and stable (`#[no_mangle] extern "C"`), so either library can serve it.
- Never ship `--allow-multiple-definition` (wasm-ld) in a package: the first copy of each symbol wins, so code
  built with one toolchain or panic setting runs against another's std, and the crashes come at run time. Apple's
  linker has no working equivalent for force-loaded libraries.
- Hiding internal symbols (nightly `-Zstaticlib-hide-internal-symbols`, symbol-patching tools) lets separate libraries
  coexist on ELF and Apple only; it does nothing for wasm, so the combined library is still needed for the browser.
- .NET browser builds: the emscripten of .NET 11 links with the new wasm exception handling. Rust's prebuilt
  emscripten std carries the legacy one, and the browser then refuses the module ("mix of legacy and new exception
  handling instructions"). Build std yourself: nightly `-Zbuild-std=std,panic_abort` with `-C panic=abort -C
  target-feature=-exception-handling`; the archive then holds no exception-handling instructions at all. .NET 10's
  emscripten accepts the prebuilt std: stable Rust with `-C panic=abort` is enough there. .NET 10's last wasm-opt pass also needs `--enable-nontrapping-float-to-int`
  (Rust's saturating float casts), added to `WasmOptConfigurationFlags` inside a target, not at evaluation.

## Add-on controls (controls in another crate)

A control made in another crate implements `Control` and gives its builder and handler methods as
traits (`trait MyBuild for Build<MyControl>`, `trait MySet for Mut<'_, MyControl>`), as drawnui's own
`...Build` / `...Set` traits do: Rust lets no crate add inherent methods to drawnui's types. What
drawnui offers it:
- A frame loop of its own while it moves: `cx.start_frame_loop(id, tick)` where
  `fn tick(id, time_ms, state: &mut dyn Any, cx) -> FrameTick { keep, state_touched }`;
  `cx.stop_frame_loop(id)`. No frames are asked for while none runs. From `on_props_changed(cx)`, or
  from a gesture through `gesture_cx.cx()`.
- The app's handlers with the app state: store them as `Box<dyn FnMut(&mut Mut<'_, MyControl>, &mut dyn
  Any, &mut Cx, ...)>`, wrap the app's typed closure with `downcast_state::<S>(state)`, and call them
  inside `cx.with_control::<MyControl, _>(id, state, |me, state, cx| ...)` (the control is out of the
  tree meanwhile, as for any handler); answer `state_touched: true` when one ran.
- The GPU while painting: `PaintCx::gpu()` (import textures made outside Skia; `reset_gl_state` after
  own GL calls). `drawnui-add3d` is the worked example.

## Clipboard

`cx.set_clipboard(text)` copies plain text, `cx.request_paste()` asks for the clipboard's text,
which comes to the focused control as typed text; `SkiaEditor` uses both for Ctrl / Cmd + C, X and
V. Windows, macOS, Linux (X11 selections, also on Wayland desktops), iOS and the browser. Android:
not yet.

## Switching input off

`responds_to_gestures(false)` is the one switch that turns a control off for the user: a button,
switch, checkbox, radio, slider, scroll, drawer or carousel. A tap on a switched-off button, toggle or
radio stops there and does nothing (no pressed look, no `on_tapped`, `on_down` or `on_up`); moves, the
wheel and hover pass on, so a scroll under it still scrolls. Keyboard and screen readers see it
disabled (no Tab stop, reported unavailable), and a change at run time reaches them. A scroll, drawer
or carousel that is off only stops moving itself: its content still takes taps. SkiaButton's old
`is_disabled(true)` / `set_is_disabled(true)` still work but are deprecated; code that read the
button's `p.is_disabled` field reads `p.responds_to_gestures` (its opposite) since 0.1.0-preview.9.

## Touch on iPhone: a slow drag may stall, then jump

On iOS a slow drag can stop for a few seconds and then jump to where the finger is: the system holds
the touch's moves while it decides whether it is a system swipe (home, Control Center, back). Native
apps see the same; it is not an engine bug. Do not smooth or drop the first move that arrives after
the stall: it is where the finger really is.

## Label gradients

A SkiaLabel's `fill_gradient` goes to one place. With a background (`background_color` with alpha
above 0) it fills the background and the glyphs keep `text_color`; without one it colors the glyphs
(`gradient_by_lines` spans each line or the whole text box). For gradient glyphs on a colored card,
put the color on the card, not on the label.

A gradient's `light`: below 1 multiplies every channel (darker); above 1 multiplies each color's
HSL lightness, up to full lightness, with hue and saturation kept, so `light = 1.4` gives a brighter
color of the same tone.

## Screen readers: name every control

Screen readers (Narrator, VoiceOver, TalkBack, Orca, browsers) read the controls' roles, names and
values. A switch, checkbox, slider or progress bar has no text of its own: give each one an
`.accessibility_label("Wi-Fi")` that says what it controls, never its role ("Switch" is read twice).
A slider's or progress bar's value goes out as a value (number, range, step) and VoiceOver / TalkBack
adjust a slider by its step. A custom range control implements `Control::accessibility_value` (and
`accessibility_set_value` when it can be set). Every SkiaScroll pages for VoiceOver's three-finger
swipe (iOS) and TalkBack's scroll actions; a screen reader moving onto a node off screen scrolls it
into view. Give a container a role (`Aria::LIST`, `Aria::TOOLBAR`...) when its items form a group:
arrow keys then move inside it and it is one Tab stop. The role can sit on a wrapper around the
layout that holds the items (a menu panel shape around a column); a menu or list whose items sit in
several columns, after a title, moves through them in reading order. A popup with a group in it (a
menu, a dropdown list) takes the keyboard as it opens, on its current choice (a radio, option or tab
item with `accessibility_is_pressed(Some(true))`; a checkbox item that is on does not count), else
its first item (in a window of its own: once its window shows); while it is open, Tab goes round it.
`.keyboard_wrap(true)` on the group (the menu) makes the arrow keys go round, last item to first and
back. `cx.set_accessibility_focus(control)` moves the keyboard and screen-reader focus to a control
from app code, for a custom menu that moves its own highlight; a control not drawn yet gets it once
it is.

Remove a row and undo it: in the handler that removes the row, send the focus to Undo with
`cx.set_accessibility_focus(undo)`; otherwise it lands on the next row's button and a second Enter
removes that row too. On undo, bring the restored row into view first, then focus it: after
`cx.items_inserted(list, i, 1)` and `cx.items_reset(list)` call
`cx.scroll_to_index(scroll, i, RelativePositionType::Center, 0.)`, keep the row's ID in the state, let
`bind` call `cx.set_accessibility_focus(button)` for that ID, and clear the ID in
`cx.postpone_before_draw(..)`. Find rows by ID, never by the index a button was created with.

Dialogs: `.accessibility_modal(true)` on the control that is a dialog (the shell's popups and modals
have it already). While it is drawn on top, screen readers get only the dialog (role dialog unless
you set one, named by its `accessibility_label`), Tab goes round inside it, the keyboard goes to its
first item when it opens (if the keyboard was in use) and back to where it was when it closes. A
control behind it that still holds the keyboard counts as no focus: Enter does not press it.

`Ui::arrows_start_keyboard_navigation(true)` (off by default): while nothing has the keyboard, the
first arrow key starts navigation, Down / Right as Tab, Up / Left as Shift+Tab; a control that
handles the arrows itself (a game) keeps them. When the control the keyboard is on leaves the
screen, the keyboard follows the screen reader if one runs, else it goes to nothing and the keys are
the app's again. `Ui::has_no_keyboard_focus()` tells whether nothing has the keyboard.

## Rendering mode (GPU or CPU)

`Ui::rendering_mode(RenderingModeType)`, DrawnUI's `Canvas.RenderingMode`, read once before the
first frame. `Accelerated` (the default) draws on the GPU: WebGL2, OpenGL or Metal. `Default` draws
every frame on the CPU, caches are CPU bitmaps; the desktop and mobile hosts then put the frame on
the window, the browser through a 2D canvas context. A browser that refuses WebGL2 draws on the CPU
whatever is set (a console warning says so). CPU frames cost much more at large sizes (in the
browser about 50 ms for a 1968 x 1174 frame while scrolling): keep Accelerated unless the GPU is the
problem.

## No console window in release

A Rust exe is a console program by default: started outside a terminal, Windows opens a console
window next to the app. The library cannot change that; the app's `main.rs` can:

```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```

Release builds are then a plain Windows app; debug builds keep the console for logs and panic
messages. A release build no longer shows anything printed (frame-timing lines, warnings, panic
text): keep the console in tools that report through it (benchmarks).

## Text columns in a label (hex dumps, tables in a mono font)

A `SkiaLabel` folds a run of spaces into one, so columns built with spaces lose their alignment
(a hex dump's double gap, a disassembly's indent). Put no-break spaces (`'\u{A0}'`) where the
spacing must hold; with a monospaced font registered by `Ui::font` the columns then line up exactly.

## When frames are drawn

A frame is drawn only when something asks for one: a control marked dirty, an input event, a
running animator or `cx.action_on_tick` loop, `Waker::invalidate` from another thread. A still
screen asks for no frames, and neither does a phone app in the background (on Android no vsync
callback is requested). DrawnUI for .NET also has `Super.OnFrame`, a tick every refresh while the
app shows; there is no such global tick here. Work that must run every frame is an
`action_on_tick` loop, a timer is `cx.after`, and app-wide pause / resume is
`Ui::on_visibility_changed`.

A timer belongs to the control passed to `cx.after(owner, ms, ..)`. While that control is hidden the
timer waits, and it goes on when the control shows again; removing the control drops it. Give it to a
control that stays visible, for example the scroll or the page, not to a "Try again" button that
hides itself while it loads.

## A loop that must run under SkiaShell pages (emulators, simulations, audio)

The frame loop of a hidden control pauses (`DrawnGame`, animators: C# `IsHiddenInViewTree`), and
`SkiaShell` hides its root once a page has slid over it. A `DrawnGame` inside the shell's root
therefore stops while a page shows. When the work must go on (an emulator a debugger page looks
at), put the `DrawnGame` around the shell (and the app's bar) instead; it draws nothing itself, so
the pages cost no extra drawing, and the root's own controls repaint only when they mark themselves.

## A control's own handler: change it through `me`

While a handler of a control runs (`on_tapped`, `on_hovered`, `on_key_down` ...), that control is
out of the tree: `cx.get_mut(its handle)` returns `None` for it. A shared "restyle every button"
function called from the tapped button's handler therefore restyles all the others and silently
skips the tapped one. Set the tapped control's own look through `me` in its handler (or let a frame
tick restyle from state afterwards). When the change comes from a function that other paths call
too (a Send button and Enter in its field both "send"), make the change in
`cx.postpone_before_draw(move |_app, cx| ...)`: it runs after the handler, with the control back.

`SkiaScroll`, `SkiaCarousel` and `SkiaDrawer` pass gestures to their children themselves, so they are
out of the tree too while a tapped control inside them runs its handler: a "Show trips" button gets
`None` for the drawer it stands in. `SkiaLayer`, `SkiaStack` and the other plain layouts stay in reach.
Keep the drawer's open flag in the app state (`observe`), or change it in `postpone_before_draw`.

## Toast, popup and tab bar looks for the whole app

`SkiaShell` reads its looks from app-wide defaults each time it shows something, as C#'s static
`SkiaShell.ToastBackgroundColor` and friends. Set them once at startup, before the first toast:

```rust
SkiaShell::set_defaults(ShellDefaults {
    toast_background_color: Color::from_rgb(0x2B, 0x30, 0x35), // a surface that shows on a dark page
    toast_text_font: "FontText".into(),
    popups_animation_speed: 200.0,
    ..SkiaShell::defaults()
});
```

Fields: toast background, text color, font, weight, size and margins; the dim color, blur and
open / close time of popups and modals; the tab bar's selected and other captions. The default
toast is `#CC000000`: on a near-black page its slide up is hard to see, so a dark theme gives
toasts a lighter surface here. `PopupOptions::background_color` still overrides the dim for one popup.

## Fullscreen (drawnui 1.8.1+)

`cx.set_fullscreen(true / false)` from a tap or key handler; `cx.is_fullscreen()` reads it;
`Ui::on_fullscreen_changed(|app, on, cx| ...)` hears every change, the user's own included.

- Desktop: borderless over the window's monitor, then back to the window's size and place. Esc stays
  a normal key: give the app its own way out (Esc, F11, a button).
- Browser: the page goes fullscreen. Browsers allow it only right after the user's input, so ask
  from a tap or key handler, never from a timer or at start. The user leaves with Esc; the app hears
  it through `on_fullscreen_changed`. A refused request (an iPhone, no input before it) also reports
  the state the page kept.
- Phones: nothing happens; use `Ui::mobile_fullscreen` for the system bars.

## Your own nav bar and tab bar (drawnui 1.8.1+)

The built-in bars are defaults, not a lock. Give `SkiaShell` your own bars with your fonts, colors,
hover and layout:

```rust
SkiaShell::new()
    .nav_bar_template(|app: &mut App, info: &ShellNavBarInfo| {
        let shell = info.shell; // the shell, for the buttons
        SkiaLayer::new().fill().children((
            my_button("Back").on_tapped(move |_me, _: &mut App, cx| cx.go_back(shell, true)),
            SkiaLabel::new(&info.title).center(),
        ))
    })
    .tab_bar_template(|app: &mut App, info: &ShellTabBarInfo| my_tabs(info.shell, &info.tabs, info.selected_tab))
    .on_tab_selected(|_me, app: &mut App, _cx, index| app.tab = index) // mark it in your bar
```

- The nav bar template runs for every pushed page (`info`: route, title, `can_go_back`, `is_root`).
  The tab bar template runs once, on the shell's first frame; switch tabs with
  `cx.select_tab(info.shell, i)` and follow `on_tab_selected`.
- Your bar fills the `nav_bar_height` / `tab_bar_height` strip; the safe-area strip around it keeps
  `nav_bar_color` / `tab_bar_color`, so set those to your bar's background.
- `show_nav_bar(false)` / `show_tab_bar(false)`: no bar at all, pages keep the safe area; draw a
  header inside the page instead.
- Same names in DrawnUI for .NET (`NavBarTemplate`, `TabBarTemplate`, `TabSelected`, `ShowNavBar`,
  `ShowTabBar`).

## Image effects: one color effect per picture, Recolor for themed art

`SkiaImage` (and `SkiaImageTiles`) take one color effect, `add_effect(SkiaImageEffect::...)`,
whose amount is the property of the same name: `Tint` (`color_tint` + `effect_blend_mode`),
`Darken` / `Lighten`, `Grayscale`, `Sepia`, `InvertColors`, `Contrast`, `Saturation`,
`Brightness`, `Gamma`, `TSL`, `HSL`, `Custom` (`paint_color_filter`), `Recolor`; `blur` comes on top.

`Recolor` repaints a picture in one color while keeping its light and shade: each pixel becomes
`color_tint x ((luma - 0.5) x contrast + 0.5)` (luma = 0.30 R + 0.57 G + 0.13 B, alpha kept). Use it
to theme gray or single-color art (bricks, icons, tiles) from one asset: one picture, any palette.
`contrast` (default 1) spreads dark and light apart; a transparent tint shows the picture as it is.

```rust
SkiaImage::new("brick.png")
    .add_effect(SkiaImageEffect::Recolor)
    .color_tint(Color::from_rgb(190, 140, 45))
    .contrast(1.6)
```

On `SkiaImageTiles` the effect covers the whole tiled picture at once (one layer), so every tile
matches.

## Several DrawnUI previews on one web page

`DrawnUi.start` runs once per page, so a page with several live previews (cards in a grid, each
its own effect) gives each one an iframe of a small host page that picks its view from the hash
(`fx.html#halo`). Download and compile the wasm once in the parent page and hand the compiled
module to every frame through emscripten's `instantiateWasm`:

```js
// parent page
window.appWasm = fetch('app.wasm?v=<hash>').then(r => r.arrayBuffer())
  .then(async bytes => ({ bytes, module: await WebAssembly.compile(bytes) }));
// each frame
const shared = parent !== window && parent.appWasm;
const options = shared ? { instantiateWasm(imports, done) {
  shared.then(async ({ module, bytes }) => {
    try { done(await WebAssembly.instantiate(module, imports), module); }
    catch (e) { const r = await WebAssembly.instantiate(bytes, imports); done(r.instance, r.module); }
  });
  return {};
} } : {};
DrawnUi.start({ canvas, create: () => createApp(options), history: false });
```

Measured with four previews (a 5.6 MB wasm, 2.2 MB compressed): Chromium reuses its HTTP cache
across the frames, WebKit downloaded the wasm once per frame (11 MB) and drew its first frames
after 6 to 8 s; with the shared module both engines download it once and every preview draws in
under 1.2 s from page start. Browsers run no frames in an iframe that is off screen: a preview
below the fold draws its first frame when it scrolls in, so measure first frames without scrolling.
Stop the app's frame loop while its frame is off screen (an IntersectionObserver in the frame
calling an exported function) so hidden previews cost nothing.

A control of your own is a keyboard stop in the browser only when it says it can be used:
implement `Control::accessibility_can_interact` (return `Some(true)`) next to its role and label.
The page's overlay then gives it a Tab stop, and Enter or a screen reader's activation reaches it
as a `Tapped` gesture with no `Down` before it.

## iOS app: the scene lifecycle (iOS 27 SDK)

An iOS app linked with the iOS 27 SDK (Xcode 27) stops at launch (SIGTRAP in
`_UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption`) unless it adopts the scene
lifecycle, whatever iOS version the device runs: the SDK it is built with decides. drawnui 1.2 and
newer has the scene delegate; the app's `Info.plist` names it:

```xml
<key>UIApplicationSceneManifest</key>
<dict>
    <key>UIApplicationSupportsMultipleScenes</key><false/>
    <key>UISceneConfigurations</key>
    <dict>
        <key>UIWindowSceneSessionRoleApplication</key>
        <array>
            <dict>
                <key>UISceneConfigurationName</key><string>Default Configuration</string>
                <key>UISceneDelegateClassName</key><string>DrawnUiSceneDelegate</string>
            </dict>
        </array>
    </dict>
</dict>
```

The repository's iOS scripts (`dev/ios`, `templates/fiddle/ios`) write it. Never name the delegate
with an older drawnui: the class is missing and the window never reaches a scene (a black screen).
Everything else stays as it was: safe area, keyboard, rotation, background and foreground events,
VoiceOver.

A field the soft keyboard would cover moves above it only inside a scroll that asks for it:
`SkiaScroll::new().adapt_to_keyboard_auto(true).adapt_to_keyboard_gap(16)` (off by default, as C#
`AdaptToKeyboardAuto`). Give it to the page scroll of every screen with text fields.

## Maps (drawnui-maps add-on)

`SkiaMap` draws OpenStreetMap (or any slippy-map) tiles on the canvas: drag pans, pinch, wheel and
double tap zoom, pins with labels and taps.

```rust
use drawnui_maps::prelude::*;

SkiaMap::new(TileSource::open_street_map("MyApp/1.2 (+https://myapp.com)"))
    .map_center(44.8125, 20.4612)        // latitude, longitude
    .map_zoom(12.0)                      // 0 = whole world, each level doubles
    .pins(vec![MapPin::new(44.8125, 20.4612).label("Belgrade")])
    .on_moved(|_me, app: &mut App, _cx, lat, lon, zoom| { /* center + zoom changed */ })
    .layers(vec![MapLayer::polyline(vec![(44.81, 20.46), (48.86, 2.35)], Color::BLUE, 4.0)])
    .on_pin_tapped(|me, _app: &mut App, _cx, index| me.fly_to(44.8125, 20.4612, 14.0))
    .accessibility_can_interact(true)    // Tab reaches it: arrows pan, + / - zoom
    .fill()
```

- Pins: `MapPin::new(lat, lon).label(..).icon(PinIcon::new("assets/pin.png", 32.0, 40.0))` with
  `z_index`, `visible`; the icon's anchor defaults to its bottom middle. Any control as a pin: make
  it a child of the map (`.children(..)`) and give the pin `.view(handle)`; it follows the map by
  translation, without new layouts.
- Lines and areas take the short way across the date line.
- Layers: `MapLayer::polyline(points, color, width)`, `MapLayer::polygon(points, fill, stroke, width)`.
- A drag let go flings (`.fling(false)` turns it off); `fly_to` glides 700 ms, `set_center` /
  `set_zoom` jump.
- Dense screens load the tile level matching their pixels (sharp at 3x).

- **User-Agent is required** for OpenStreetMap: name your app and a contact URL. Without it OSM
  answers "Access blocked" tiles. `SkiaMap::new` sends it with downloads from the tile server only
  (`Images::set_user_agent_for`); the browser always sends its own.
- Tiles come from the single host `tile.openstreetmap.org`, levels 0 to 19 (the view zooms 2 levels
  further by enlarging level 19). Never use the old a/b/c subdomains.
- Tiles load through the engine's image pipeline: worker threads, never the UI thread; the disk
  cache keeps them for the server's Cache-Control max-age, a week without one (desktop, phones), the
  browser's HTTP cache on the web. A failed tile is asked for again after 1, 2, 4... seconds, up to
  a minute; a loaded parent tile stands in meanwhile.
- "© OpenStreetMap contributors" is drawn in the bottom-right corner; keep it visible.
- Other servers: `TileSource::custom("https://host/{z}/{x}/{y}.png", user_agent, attribution)`.
- Tinted or filtered tiles: `.render_tile(|canvas, image, rect| ...)` on the source draws each tile
  your way.
- From a handler: `cx.get_mut(map)` then `fly_to`, `set_center`, `set_zoom`, `set_pins`, `set_layers` (`MapSet`, in the prelude).
- Builder names are `map_center` / `map_zoom`: `center()` is the layout alignment every control has.
- Heavy use (many users, offline packs, bulk download) needs your own tile server or a paid provider:
  OSM's servers are for light interactive use.
