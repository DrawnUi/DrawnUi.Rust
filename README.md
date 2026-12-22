# DrawnUI for Rust

![DrawnUI for Rust: the Hello app on a desktop window, in a browser and on phones, and Dungeon Run](.github/images/banner.png)

**High-performance cross-platform GUI framework for Rust.**

Build desktop, mobile and web apps from one Rust codebase. DrawnUI uses GPU-accelerated Skia to draw
controls, animations and custom shaders on Windows, macOS, Linux, Android, iOS and WebAssembly.
Keyboard navigation and screen reader support are built in. MIT licensed.

Choose how each control paints. Draw directly every frame by default, replay recorded drawing commands
or reuse cached GPU textures. Mix all three on one screen.

[Try in browser](https://hellorust.drawnui.net) · [Get started](#getting-started) · [API reference](https://docs.rs/drawnui)

**Live demos**

<table>
<tr>
<td align="center"><a href="https://hellorust.drawnui.net"><img src=".github/images/try-hello.jpg" width="380" alt="DrawnUI Hello app in a browser"></a><br><a href="https://hellorust.drawnui.net"><b>Hello app</b></a><br><sub>One page per feature, same app on desktop and phones</sub></td>
<td align="center"><a href="https://run.drawnui.net"><img src=".github/images/try-dungeon.jpg" width="380" alt="Dungeon Run game"></a><br><a href="https://run.drawnui.net"><b>Dungeon Run</b></a><br><sub>3D runner drawn with SkMesh</sub></td>
</tr>
<tr>
<td align="center"><a href="https://cpc.drawnui.net"><img src=".github/images/try-cpc.jpg" width="380" alt="DrawnCPC emulator, Find Software screen"></a><br><a href="https://cpc.drawnui.net"><b>DrawnCPC</b></a><br><sub>Amstrad CPC 6128 emulator, 20,000+ games, demos and music, <a href="https://github.com/taublast/DrawnCPC">source</a></sub></td>
<td align="center"><a href="https://add3d.drawnui.net"><img src=".github/images/try-add3d.jpg" width="380" alt="3D gallery: globe with pins"></a><br><a href="https://add3d.drawnui.net"><b>3D gallery</b></a><br><sub>Real 3D models inside app screens</sub></td>
</tr>
</table>

## Built with DrawnUI for Rust

- [Net Connect (DrawnVpnClient)](https://github.com/taublast/DrawnVpnClient) shares one VPN interface across Android, iOS, macOS and Windows. DrawnUI draws the controls and Xray-core handles the tunnel.
- [DrawnCut](https://drawncut.com/) lets you trim video in your browser or record part of your screen on Mac and Windows.
- [DrawnUI Designer](https://github.com/DrawnUi/DrawnUi.Designer) uses DrawnUI for its own desktop interface. Pick a control in a running app and edit its properties live.

- **Build with AI:** ready AI skill teaches your coding agent DrawnUI for Rust, see [AI skills](#ai-skills)
- Crate: [`drawnui`](https://crates.io/crates/drawnui) · API docs: https://docs.rs/drawnui
- Release notes: [`CHANGELOG.md`](CHANGELOG.md) · Accessibility: [`ACCESSIBILITY.md`](ACCESSIBILITY.md)
  · What it shares with DrawnUI for .NET: [`PARITY.md`](PARITY.md)

```rust
use drawnui::prelude::*;

#[derive(Default)]
struct App { count: i32 }

fn build(_app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().spacing(16).padding(24).children((
        SkiaLabel::new("").font_size(24).text_color(Color::WHITE)
            .observe(|me, app: &App| me.set_text(format!("Count {}", app.count))),
        SkiaButton::new("Tap me").on_tapped(|_me, app: &mut App, _cx| app.count += 1),
    ))
}

fn main() {
    drawnui::run("Counter", || Box::new(Ui::new(App::default(), build).font("Default", "assets/OpenSans-Regular.ttf")));
}
```

## One family

DrawnUI for Rust is the same engine as [DrawnUI for .NET](https://github.com/DrawnUi/DrawnUi.Net) (MAUI, Blazor,
WPF, OpenTK, WebAssembly) and [DrawnUI for React](https://github.com/DrawnUi/DrawnUi.React): the same controls,
property names, layout and drawing rules. What you learn here works there, and screens move between them.

## MIT, everywhere

DrawnUI is MIT licensed in every language and on every platform: desktop, mobile, web and embedded devices. Ship it in commercial products with no attribution badge, no about screen and no per-device royalty.

## Why DrawnUI for Rust

- **Complete UI engine, ready to use.** Rendering, layouts, gestures, a full set of UI controls
  and the building blocks to make your own: everything you need to create pixel-perfect apps, out
  of the box.
- **Same pixels everywhere.** Every control is drawn by Skia, so your app looks the same on a
  phone, a desktop and a web page. No native widgets to fight.
- **Smooth by design.** No garbage collector, so there are no collection pauses in the middle of a
  scroll or an animation. Caches keep finished parts of the screen as pictures or GPU textures and
  draw them again instead of repainting them.
- **Fast on the web.** Your code and Skia live in one WebAssembly module and talk directly, with no
  JavaScript in between.
- **Fluent and familiar.** Builders in the style of DrawnUI's C# fluent API: compose, `observe` your
  state, handle a tap in one line.
- **Accessible.** Screen readers on every platform, keyboard navigation with a focus ring, values a
  screen reader reads and changes.
- **AI-ready.** Ready-made AI skill teaches Claude Code, Codex, Cursor and other coding agents to
  build DrawnUI apps the right way, from the first `cargo new` to the browser and Android builds.
- **Nothing to set up.** Add one dependency. Skia comes prebuilt for your platform.

## Platforms

| Platform | Graphics | Skia prebuilt for |
|---|---|---|
| Windows | OpenGL | x64, ARM64 |
| macOS | Metal, paced by the display | Apple silicon, Intel |
| Linux | OpenGL, X11 and Wayland | x64, ARM64 |
| iOS | Metal, 120 Hz on ProMotion screens | devices, simulator (Apple silicon and Intel) |
| Android | Vulkan, OpenGL ES as fallback | arm64, armv7, x86_64, x86 |
| Browser | WebGL2 (`wasm32-unknown-emscripten`) | all browsers with WebGL2 |

## What you get, all drawn on one canvas

- **Layouts:** absolute, column, row, wrap, masonry and grids; layers with any alignment, z-index, clipping.
- **Lists that stay smooth:** recycled and virtualized templated lists, items of different heights, load more.
- **Controls:** labels and rich text (right-to-left and complex scripts, emoji), buttons, editor with IME,
  toggles, switch, checkbox, radio buttons, slider, progress, scroll with pull to refresh.
- **Navigation:** shell with pages, tabs, popups, modals and toasts, carousels and drawer.
- **Animations:** value, range, spring, ping-pong and ripple animators, Lottie, GIF and sprites.
- **Transforms in 2D and 3D:** rotate, scale, skew, perspective and depth; taps still land on the right control.
- **Effects:** SkSL shaders on any control, shader transitions, backdrop blur, SkMesh with your own vertex and
  fragment programs.
- **Gestures:** tap, pan, fling, long press, hover, context menu, mouse wheel and touchpad.
- **Keyboard:** Tab, arrows, Enter and Escape move through every control, list, menu and dialog.
- **Talks to its page:** `Fiddle` reads the URL query, sends events to the embedding page, takes messages from it,
  loads JSON and opens links, the same API as DrawnUI for .NET and React.
- **Accessibility:** UI Automation on Windows, VoiceOver on macOS and iOS, TalkBack on Android, Orca on Linux,
  an ARIA layer in the browser.
- **Fast:** every DrawnUI cache type, images decoded off the frame thread and loaded again after a failure, bitmaps made on background threads, a
  lost GPU context that comes back on its own.
- **Tested:** about 900 headless tests, many of them ports of DrawnUI for .NET's tests with the same numbers.

Please star ⭐ if you like it!

## Crates

| Crate | What it is | Version |
|---|---|---|
| [`drawnui`](https://crates.io/crates/drawnui) | engine: controls, layouts, caches, gestures, animations, accessibility, desktop, mobile and browser hosts | 1.8.15 |
| [`drawnui-add3d`](https://crates.io/crates/drawnui-add3d) | 3D add-on: real 3D models in DrawnUI screens (glTF scenes with skeleton animations, many objects on one game field, shapes made in code); demo at [add3d.drawnui.net](https://add3d.drawnui.net) | 1.0.1 |
| [`drawnui-maps`](https://crates.io/crates/drawnui-maps) | maps add-on: OpenStreetMap maps with pins, routes and areas, pan, pinch, fling and fly-to, on desktop, phones and browser | 0.1.0 |
| [`drawnui-audio`](https://crates.io/crates/drawnui-audio) | sound add-on: channels that play samples in Impulse Tracker's model (volume, panning, loops, pitch), streams, generators and mixer, on desktop, phones and browser | 0.1.4 |
| [`drawnui-skia-safe`](https://crates.io/crates/drawnui-skia-safe) | Skia for Rust: rust-skia's skia-safe plus SkMesh; drawnui re-exports it as `drawnui::skia` | 0.153.7 |
| [`drawnui-skia-bindings`](https://crates.io/crates/drawnui-skia-bindings) | native Skia under drawnui-skia-safe, downloaded prebuilt from [DrawnUi/rust-skia](https://github.com/DrawnUi/rust-skia/releases) | 0.153.7 |

An app depends on `drawnui` only; the Skia crates come with it. Use Skia's API through
`drawnui::skia` (the same as `skia_safe`, SkMesh included) and do not add skia-safe or skia-bindings
to an app: a program links one Skia.

## Getting started

**Fastest way:** copy [`templates/app`](templates/app), rename `myapp`, build. It is an empty
app with an icon, assets, a web page and build scripts for the desktop, the browser and Android.

Or by hand, in a new project (`cargo new myapp`): `cargo add drawnui`, or in `Cargo.toml`:

```toml
[dependencies]
# The newest 1.x; `cargo update` moves a project to a newer one.
drawnui = "1.8"

[profile.release]
lto = "thin"
panic = "abort"
```

The first build downloads Skia for your platform (11 to 25 MB) from
[DrawnUi/rust-skia's releases](https://github.com/DrawnUi/rust-skia/releases). `SKIA_BINARIES_URL`
points the download at a mirror. Do not set `FORCE_SKIA_BINARIES_DOWNLOAD`: inside a crate it makes
skia-bindings compile Skia from source.

`.cargo/config.toml`, for the browser's link flags and Android's 16 KB pages:

```toml
[target.wasm32-unknown-emscripten]
linker = "em++"
rustflags = [
    "-C", "link-arg=-sMAX_WEBGL_VERSION=2",
    "-C", "link-arg=-sMODULARIZE=1",
    "-C", "link-arg=-sEXPORT_NAME=createDrawnUi",
    "-C", "link-arg=-sEXPORTED_RUNTIME_METHODS=GL,HEAPU8,UTF8ToString",
    "-C", "link-arg=-sALLOW_MEMORY_GROWTH=1",
    # A 1 MB stack with the overflow check: layout and paint walk the tree recursively.
    "-C", "link-arg=-sSTACK_SIZE=1048576",
    "-C", "link-arg=-sSTACK_OVERFLOW_CHECK=1",
    "-C", "link-arg=-sERROR_ON_UNDEFINED_SYMBOLS=0",
]

[target.'cfg(target_os = "android")']
rustflags = ["-C", "link-arg=-Wl,-z,max-page-size=16384"]
```

The web page loads your build and `drawnui_host.js` from the same drawnui version (the template's
`web.ps1` / `web.sh` copy it for you):

```html
<canvas id="canvas" style="width:100vw;height:100dvh;display:block;touch-action:none"></canvas>
<script src="myapp.js"></script>
<script src="drawnui_host.js"></script>
<script>DrawnUi.start({ canvas: document.getElementById("canvas"), create: createDrawnUi });</script>
```

Per platform:

- **Windows, Linux, macOS:** `cargo run --release`. Assets go next to the executable (the
  template's `build.rs`), `icon.ico` becomes the window and taskbar icon. Linux needs the X11 /
  Wayland and GL development packages.
- **Browser:** `rustup target add wasm32-unknown-emscripten`, emsdk 6 with its tools on PATH, then
  the template's `web.ps1` / `web.sh`; serve `dist/` over http.
- **Android:** cargo-ndk and NDK 26; `cargo ndk ... rustc --lib --release --crate-type cdylib` makes
  the activity's library (`android_main` in the template's `src/lib.rs`), packed by Gradle with a
  GameActivity ([`templates/fiddle`](templates/fiddle) has the Gradle project and build scripts).
  Add the winit and android-activity fixes to your `Cargo.toml`:

  ```toml
  [patch.crates-io]
  winit = { git = "https://github.com/DrawnUi/winit", rev = "9e6a4054669eda1b2e44fac6d98c968a1ed71ed7" }
  android-activity = { git = "https://github.com/DrawnUi/android-activity", rev = "d45520c015edc340c16770c2266d711327ce01f1" }
  ```
- **iOS:** [`dev/ios`](dev/ios) builds an `.app` bundle for the simulator, or a signed one for a
  device. Apps built with the iOS 27 SDK must adopt the scene lifecycle: the app's `Info.plist`
  names drawnui's scene delegate (the scripts write it):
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
- **Hot reload in the browser** (feature `hot-reload`): the app is built as an emscripten side module
  and swapped into the running engine with its state. Link that module with `-Bsymbolic`, so it runs
  its own code and not the previous module's; see [`hotreload.md`](hotreload.md).

## Talking to the page (Fiddle API)

The same `Fiddle` API as DrawnUI for .NET and React, so one embedding page works with every engine.

```rust
let q = Fiddle::query();                         // ?city=Paris&zoom=6
let zoom = q.double("zoom", 5.0);                // text, int, double, bool, csv, list, has, keys
Fiddle::emit("pin", drawnui::serde_json::json!({ "lat": 48.85 }))?;   // { fiddle: "pin", app, data } to the page
Fiddle::on_message(|app: &mut App, cx, name, data| { /* page: postMessage({ fiddle: name, data }) */ });
Fiddle::load("https://example.com/data.json", |app: &mut App, cx, json| {}, |app: &mut App, cx, error| {})?;
Fiddle::open("https://example.com/checkout")?;   // embedded: { fiddle: "open", url } to the page
Fiddle::hold_ready(); /* ... */ Fiddle::ready();  // "ready" waits for your first complete frame
```

In the browser the query is the page's, events and links go to the embedding page by `postMessage` and a
`fiddle` DOM event, and loads are fetched by the page. On desktop and phones the query comes from a launch
argument (`"?city=Paris"` or `--query=city=Paris`, else `DRAWNUI_QUERY`), events go to `Fiddle::on_emit`, links
open in the browser and loads are fetched directly (feature `http`). Limits: event and message data up to 4 KB,
names 1-64 characters, https loads up to 256 KB, 32 at a time.

## AI skills

### Quick start

1. You need an AI coding agent (Claude Code, Codex, Cursor) and Node.js.
2. Add the skills: `npx skills add DrawnUi/DrawnUi.Skills`
3. In an empty folder, ask your agent: "build me a habit tracker for desktop, phone and web"

It checks your machine, builds the app in Rust (or C# or React, if you ask for it) and runs it on desktop, in the browser and on your phone.

Building with an AI coding agent? Give it the DrawnUI for Rust skill and it writes DrawnUI code the
way the engine expects: adding drawnui, fluent builders, controls and layouts, caching, the browser
build with its link flags and web page, Android, icons, accessibility.

- **Skill file:** [`skills/drawnui-rust/SKILL.md`](skills/drawnui-rust/SKILL.md), also at
  https://hellorust.drawnui.net/skills/drawnui-rust/SKILL.md
- **Install for Claude Code:** save it as `~/.claude/skills/drawnui-rust/SKILL.md` (or in your
  agent's skill or rules folder).
- **Porting a DrawnUI .NET app or control to Rust:**
  [`skills/drawnui-port-net-to-rust/SKILL.md`](skills/drawnui-port-net-to-rust/SKILL.md), also at
  https://hellorust.drawnui.net/skills/drawnui-port-net-to-rust/SKILL.md: the workflow, the C# to
  Rust mapping (containers, properties, bindings, handlers, animations, lists, custom controls) and
  a worked example.
- **Coming from Slint:** [`skills/drawnui-from-slint/SKILL.md`](skills/drawnui-from-slint/SKILL.md),
  also at https://hellorust.drawnui.net/skills/drawnui-from-slint/SKILL.md: Slint concepts mapped to
  DrawnUI for Rust (properties, callbacks, layouts, models, animations, timers) and the rules that differ.
- **Languages and a live language switch:**
  [`skills/drawnui-localization-rust/SKILL.md`](skills/drawnui-localization-rust/SKILL.md), also at
  https://hellorust.drawnui.net/skills/drawnui-localization-rust/SKILL.md: translating an app, the
  Language menu, switching while it runs, texts outside the drawn UI, and tests that keep every
  language complete.
- **App menu bar and drawer:**
  [`skills/drawnui-rust-menu/SKILL.md`](skills/drawnui-rust-menu/SKILL.md), also at
  https://hellorust.drawnui.net/skills/drawnui-rust-menu/SKILL.md: menu bar when the window is wide,
  hamburger drawer when narrow, submenus, keyboard, screen readers, and tests to copy.
- **For any LLM:** https://hellorust.drawnui.net/llms.txt and
  https://hellorust.drawnui.net/llms-full.txt (every skill in one file).
- **DrawnUI framework skill** (controls, layouts, caching across all DrawnUI engines):
  https://drawnui.net/llms.txt

## Web build size

The web build links only the Skia code it uses:

| Build | raw | brotli |
|---|---|---|
| `gl` | 3.93 MB | 1.15 MB |
| `gl` + text layout (ICU, HarfBuzz) + SVG | 7.39 MB | 2.27 MB |
| CanvasKit 0.42 wasm, for scale | 7.32 MB | 2.28 MB |

## Android: Vulkan by default

A phone with a Mali-G57 MC2, 1080x2408, a 90 Hz panel, the same release build on each API. **On
heavy scenes Vulkan draws 21 to 35 % more frames; where both keep up with the panel, it needs 26 to
59 % less CPU per frame.**

| Scene | Vulkan | OpenGL ES | Vulkan better by |
|---|---|---|---|
| 20,000 draw calls | 40.2 FPS, 24.8 ms a frame | 33.3 FPS, 30.0 ms | +21 % FPS |
| 2,000 SkMesh waves | 57.2 FPS, 17.5 ms | 42.4 FPS, 23.6 ms | +35 % FPS |
| 2,000 animated shapes | 91.6 FPS, CPU 5.4 ms | 91.6 FPS, CPU 7.3 ms | -26 % CPU |
| HelloRust: Recycled cells, flings | 91.6 FPS, CPU 1.45 ms | 91.6 FPS, CPU 2.71 ms | -46 % CPU |
| HelloRust: Uneven cells, flings | 91.6 FPS, CPU 0.94 ms | 91.6 FPS, CPU 2.32 ms | -59 % CPU |
| HelloRust: Lottie & GIF | 91.6 FPS, CPU 1.94 ms | 91.6 FPS, CPU 3.67 ms | -47 % CPU |
| HelloRust: Shaders | 91.6 FPS, CPU 1.60 ms | 91.6 FPS, CPU 2.75 ms | -42 % CPU |

OpenGL ES stays available as the fallback and as an option (`Ui::gpu_backend`).

## Building this repository

```
cargo test -p drawnui -p hellorust                   # headless tests, no window
cargo run --release -p hellorust                     # the demo
cd examples/bench && cargo run --release -- 20000 g0  # 20,000 draw calls
cd examples/bench && cargo run --release -- 2000 mesh # 2,000 animated SkMesh waves
dev/build.ps1 -Example hellorust -WebOnly            # the browser build into target/web/hellorust
```

The workspace builds against three checkouts next to this repository:

- `../rust-skia`: [DrawnUi/rust-skia](https://github.com/DrawnUi/rust-skia), branch
  `drawnui-crates` (`git clone -b drawnui-crates https://github.com/DrawnUi/rust-skia.git`). Skia
  downloads prebuilt, as it does for apps: the workspace's `.cargo/config.toml` sets
  `FORCE_SKIA_BINARIES_DOWNLOAD`, which works only with this sibling checkout (the archive key is
  its commit). Apps never set it.
- `../winit` and `../android-activity`: upstream plus one fix each; the commands are in
  [`dev/winit-android`](dev/winit-android/README.md) and
  [`dev/android-activity-null-text`](dev/android-activity-null-text/README.md).

To work on Skia itself, `dev/skia-binaries.ps1` builds it from source once per target and exports
the archive every later build unpacks. Our notes on each platform, for anyone bringing a Rust + Skia
library to it: [`solved-win.md`](solved-win.md), [`solved-wasm.md`](solved-wasm.md),
[`solved-mac.md`](solved-mac.md), [`solved-ios.md`](solved-ios.md),
[`solved-android.md`](solved-android.md), [`solved-linux.md`](solved-linux.md).

## Repository layout

- `drawnui/`: engine crate; `drawnui/web/drawnui_host.js` is the browser host.
- `examples/hello/`: counter. `examples/hellorust/`: DrawnUI Hello app.
  `examples/bench/`: the benchmark scene. `examples/images/`: a photo feed. `examples/dungeon/`:
  Dungeon Run. `examples/popups/`: a right-click menu and a dropdown in popup windows.
- `templates/app/`: starter app.
- `dev/`: build, release and platform scripts.

## CC0 assets

All 7 recordings use [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

| Coast sound | Freesound recording | Creator |
| --- | --- | --- |
| Grandstands | [MLB Crowd Cheer - 09032022.wav](https://freesound.org/people/tylermyers1992/sounds/649156/) | tylermyers1992 |
| Gulls | [seagull.wav](https://freesound.org/people/speakingmusic/sounds/586831/) | speakingmusic |
| Exhaust | [Car Antilag (No cleanup, 32float)](https://freesound.org/people/modusmogulus/sounds/797835/) | modusmogulus |
| Body impact | [S37-14 Two cars crash foley; good metallic bump.wav](https://freesound.org/people/craigsmith/sounds/675466/) | craigsmith |
| Barrier impact | [metallic crash.wav](https://freesound.org/people/BehanSean/sounds/422438/) | BehanSean |
| Sliding contact | [Metal Scrape](https://freesound.org/people/dslrguide/sounds/321480/) | dslrguide |
| Tire squeal | [Chrysler LHS tire squeal 03 (04-25-2009).wav](https://freesound.org/people/audible-edge/sounds/71738/) | audible-edge |

See [Coast sound files and processing](drawnui-add3d/examples/coast/audio/README.md) for details.

- **Coast** uses [Aerial Grass Rock](https://polyhaven.com/a/aerial_grass_rock), [Cliff Side](https://polyhaven.com/a/cliff_side) and [Asphalt 05](https://polyhaven.com/a/asphalt_05) from [Poly Haven](https://polyhaven.com/license).
- **Gallery3D and Model3D** use Chest, Animated Platformer Character, Pink Slime and [Dragon Evolved](examples/model3d/assets/dragon.glb.LICENSE.txt) by Quaternius. Gallery3D also uses Sofa 01, Mid Century Lounge Chair, Arm Chair 01, Ottoman 01, Modern Coffee Table 01, Vintage Wooden Drawer 01, Brown Leather, Poly Wool Herringbone, Velour Velvet and Rough Linen from Poly Haven. See [model and texture credits](examples/gallery3d/assets/MODELS-LICENSE.txt) for individual sources.

## Spatial audio credits

Binaural positioning uses [KEMAR measurements](https://sound.media.mit.edu/resources/KEMAR.html) by Bill Gardner and Keith Martin, copyright 1994 MIT Media Laboratory. These measurements require separate credit for research or commercial use.

## License

MIT, see [`LICENSE`](LICENSE).
