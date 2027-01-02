# Changelog

## Next

### What's New

- Worlds with many models in the distance draw up to a third more frames
- 3D worlds start with smooth edges on every device: SMAA is on by default instead of MSAA. For MSAA set `world.msaa = true`. For no smoothing set `world.smaa_auto = false` and leave `msaa` off: turning only MSAA off gives SMAA
- In HDR scenes lamps and neon keep their color in reflections
- Lit smoke and spray get darker in the shadow of the sun
- Heat haze bends the picture cleanly right up to the objects in front of it, and two places of hot air blend where they meet
- A new sky panorama replaces the old one in one step: the old one stays until the new one is read
- Calmer reflections on rough ground
- Pages in the browser stay smooth while 3D models load and their shaders are prepared
- In Safari a 3D world shows its loading screen sooner
- Text and pictures beside a 3D view show at once

## 1.1.1 alpha (2027-01-01)

Works with `drawnui` 1.8.18 and later 1.8.x versions. Projects set `drawnui-add3d = "1.1"`.

### What's New

- Materials of your own for World3D, written in SkSL (`MaterialShader3D`): one text for a surface's look, its light, its reflections and the movement of its points, on OpenGL, WebGL2, Vulkan and Metal. See [WORLD3D.md](WORLD3D.md#materials-in-sksl).
- Reflections, soft shade in corners, HDR light and sharp shadows near the camera draw on every graphics system, phones included
- An object on screen keeps its picture while its new look is prepared
- Faster first 3D picture on iPhone, iPad and Mac

## 1.1.0 alpha (crates.io, 2027-01-01)

Works with `drawnui` 1.8.18 and later 1.8.x versions. Projects set `drawnui-add3d = "1.1"`. Alpha: ready to build with today, names in the API can still change.

### What's New since 1.0.1

- Full 3D worlds with World3D: sun, shadows, fog, water, weather and reflections
- Animated models, thin glass, clear coat and compressed textures (feature `ktx2`)
- Snow, rain, fire, smoke and confetti
- Smooth soft shadows, with 1, 4, 9 or 16 samples of your choice
- SMAA edge smoothing
- Runs on websites with strict security rules
- Crisp spot light shadows on Android
- Pictures for models and worlds in PNG, JPEG and KTX2 (feature `ktx2`)
- Starts with the same settings as DrawnUI for .NET: 4 shadow samples on Android, iPhone, iPad and Mac (16 elsewhere), lens blur focus range 0.36, aperture 0.087, max blur 0.035

### Fixed

- Vulkan: spot light shadows start right at the feet of a model.
- Transparent PNG pictures keep the colors of the file up to their edges.
- Web: 3D runs on pages whose Content Security Policy allows no `eval`.
- Vulkan and Metal: shader text with a `//` comment after a declaration (`uniform vec4 drops; // how strong`) compiles as on OpenGL and WebGL.

## 1.1.0-preview.2 (crates.io, 2026-12-30)

Works with `drawnui` 1.8.17-preview.2 and later 1.8.x versions. Projects set `drawnui-add3d = "1.1.0-preview.2"`.

## 1.1.0-preview.1 (crates.io, 2026-12-30)

Needs `drawnui` 1.8.17-preview.1. Projects set `drawnui-add3d = "1.1.0-preview.1"`.

### Added

- World3D: full 3D worlds with sun, shadows, fog, water, weather and reflections
- Animated models, thin glass, clear coat and compressed textures (feature `ktx2`)
- Snow, rain, fire, smoke and confetti
- Shadow quality you choose: 1, 4, 9 or 16 samples, also while the app runs (`set_shadow_samples`)
- Smooth soft shadows on fabric and curved surfaces
- SMAA edge smoothing

## 1.0.1 (crates.io, 2026-11-16)

The first stable release, with `drawnui` 1.0.1: real 3D models in a DrawnUI screen on every platform, the same as
0.1.0-preview.2. Projects on a preview: set `drawnui-add3d = "1.0"` and `drawnui = "1.0"` in `Cargo.toml`.

## 0.1.0-preview.2 (crates.io, 2026-11-16)

### Changed

- Pictures on 3D models are drawn smooth on every GL and WebGL platform (Windows, Linux, Android on GL ES and the
  browser): edges, lines and text inside a model's texture stay clean at any size and angle, with the full mipmap
  and anisotropic filtering.

## 0.1.0-preview.1 (crates.io, 2026-11-16)

The first preview: real 3D models inside a DrawnUI for Rust screen, on Windows, macOS, Linux, iOS, Android and the
browser, next to the screen's buttons, text and lists. Needs `drawnui` 0.1.0-preview.38. Live demo:
[add3d.drawnui.net](https://add3d.drawnui.net).

### Added

- 3D controls render ahead of being seen: a `SkiaModel3D` or `SkiaScene3D` laid out but not drawn yet
  renders once off screen, after a frame, as soon as it comes within one screen height of the view, one control
  per frame. Its model, images and drawing target are on the GPU when it scrolls in.
- `set_look` / `set_outline` on `SkiaScene3D` and `SkiaModel3D`: change how a running scene is drawn in place (a
  "3D | Drawn" switch), objects, places and animations untouched.
- A model in a page never stops it scrolling: with `pinch_zoom`, only a wheel with Ctrl (Cmd) or a touchpad pinch
  zooms; a plain wheel goes to the scroll around it. A drag decides its direction on its first move: mostly up or
  down scrolls the page and leaves the model as it is, mostly sideways turns it (its vertical part tilting it unless
  `lock_pitch`), also on a model that leans toward the pointer. With no scroll around, every drag turns and tilts it.
- The 3D program compiles while the page loads: the first 3D control to get its properties hands it to the
  browser, which compiles it in the background; the first 3D frame only collects it.

- `SkiaModel3D`: a glTF / GLB scene drawn in 3D inside a DrawnUI screen (depth buffer, a light, base colors and
  color textures, skeleton animations). `play` loops, `play_once` plays once and blends back to the loop, `hold`
  stays on the last frame, `play_layer` runs another animation at the same time, moves cross-fade
  (`crossfade_ms`). Nodes by name (`set_node_visible` / `_translation` / `_rotation` / `_scale`, `reset_node`),
  materials by name (`set_material_color`, `set_material_visible`). `on_animation_ended`, `on_tapped_3d`. Drag to
  turn, `auto_rotate`, `zoom`, `set_view_angles`.
- `SkiaScene3D`: a 3D layer over a 2D game field. Many objects, each a model with its own place, size, facing and
  animations, drawn in one pass; placed in the layer's points like sprites (`add`, `set_position`, `set_facing`,
  `play` / `play_once` / `hold`, `set_material_color`), lower ones in front, `tilt`. `on_tapped_3d` tells which
  object was hit. A model is read and uploaded once, however many objects and controls show it.
- `Model3D` / `Mesh3D`: shapes made in code (`cylinder`, `sphere`, `torus`, `cuboid`, `lathe`, `extrude` of any
  2D path) put together as named, colored parts; `SkiaModel3D::from_model`, `SkiaScene3D::model_from`.
- `look(Look::Lit | Look::Toon | Look::Flat)` and `outline(width, color)`.
- `SkiaModel3D` for real screens: `from_url` / `set_source` load a model by url with `load_state` and
  `on_load_state` (Loading, Ready, Failed); `screen_position` tells where a point of the scene is on
  screen and whether the model covers it (anchored labels, pins hidden on the far side);
  `on_view_changed` runs once per frame in which the view moved; `pinch_zoom` (two fingers and the
  mouse wheel) within `min_zoom` / `max_zoom`; `reset_view` glides back to the view the app set,
  `reset_on_double_tap` does it on two taps; `lock_pitch` turns around the vertical axis only and
  leaves vertical drags to the scroll around it; `tilt_to_pointer` leans the model toward the mouse
  or finger and back home when it leaves. A model or layer with nothing on screen stands still and
  asks for no frames until it is scrolled back into view.
- The shaded look lights with a key light, a soft fill from the other side and the sky, and gives
  smooth materials a highlight by their glTF roughness; `set_material_roughness` changes it per
  material (leather shines, linen does not).
- Images on 3D surfaces use anisotropic filtering where the device has it, so text and fine lines stay
  sharp on a surface seen at an angle.
- `antialias(true)` / `set_antialias` on `SkiaModel3D` and `SkiaScene3D`: smooth edges with 4x multisampling (or
  the most the device offers). Off by default; on uses more GPU memory per pixel of the control, the same CPU time.
- Images on materials: `Texture3D` (from PNG / JPEG / WebP bytes, or any Skia image in memory), put on a material by
  name with `set_material_image` (`SkiaModel3D`, and per object on `SkiaScene3D`) or `material_image` when built;
  switched live, uploaded once however many materials show it. Shapes made in code carry texture coordinates (a
  box shows the image on each face, a sphere wraps it around, an extruded path shows it on its front), and spheres
  and rings are shaded round.
