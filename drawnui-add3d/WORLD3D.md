# World3D

Use `SkiaWorld3D` for perspective scenes on Apple Metal, Windows OpenGL 3.3, Android Vulkan or GLES, and WebGL2 via Emscripten. Existing `SkiaScene3D` still places animated models in 2D layout coordinates. Existing `SkiaModel3D` handles standalone glTF models. World3D consumes procedural or indexed meshes directly. It does not import glTF hierarchies or skeletal poses.

Coast, named as an example in these notes, is a car game built with World3D. It lives outside this repository.

## Terrain and trees

Conifers dominate Coast, with occasional shorter broadleaf trees, scanned boulders, shrubs and ferns. Seeded `Scatter2D` uses track offset and lap station. Rejection keeps vegetation clear of stands and tunnel portals. `Texture::decode_with_alpha` combines leaf and fern color with separate masks. `with_alpha_coverage` preserves cutout coverage at distance. Woodland and pines use fixed geometry and frustum culling. No camera-distance fades or tree swaps. Pine boughs and distant silhouettes also preserve alpha coverage. See [source and processing notes](examples/coast/nature/README.md).

Coast embeds 768 px JPEG diffuse and OpenGL normal maps adapted from Poly Haven [Aerial Grass Rock](https://polyhaven.com/a/aerial_grass_rock) and [Cliff Side](https://polyhaven.com/a/cliff_side) under [CC0](https://polyhaven.com/license). Texture::decode loads them through Skia. Cliff faces use triplanar projection. Terrain blends grass, rock and snow according to slope, elevation and surface detail. Trees within 32 metres of track centerline use instanced trunks and textured branch pairs. More distant hillside trees use crossed cards. This placement rule does not change detail according to camera distance.

## Driving

| Input | Action |
|---|---|
| W / Up | Hold throttle |
| S / Down | Brake |
| A / D or Left / Right | Steer across track |
| R | Restart manual run at start stripe |
| M | Switch between manual control and autopilot |
| P | Pause or resume |
| C | Cycle offset, wide, rear and driver cameras |
| T | Skip to tunnel approach at 888 m and invalidate current lap |
| F | Toggle fullscreen through DrawnUI host |
| H | Hide or restore entire HUD |

After tunnel exit, road climbs 24 m toward cable-stayed bridge at 1,848 m and descends to waterfront. Steel arch trusses cross both tower openings. Channel connects harbor to sea with 1 yacht cruising through and 2 moored near grandstands. Sea remains at Y = −4.5 m. Road pitch drives chase camera, car pose and tire tracks. SSR follows slopes. Horizontal planar car capture stays at waterfront and rain rings are suppressed on grades. For web inspection use `?paintTest=26` for approach, 27 for deck, 28 for descent, 29 for climb, 30 for channel overview, 31 for grid and 32 for curb seam.

Minimap follows circuit centerline. Red dot tracks player progress. Gold segment marks 480 m mountain tunnel from 960 to 1,440 m. Gauge displays measured driving speed and estimates automatic gear and revs from speed bands. No drivetrain simulation.

Map strokes and timing panel backgrounds use reduced opacity. Gauge group is composited at 80% opacity. Circular speedometer uses custom vector numerals and simulated glass highlights based on track heading and tunnel lights. Top-center timing strip shows lap, position and current lap time. Tachometer needle tracks player engine tremor separately from displayed speed. Chassis follows engine phase with up to 2.65 mm vertical tremor. Exhaust tips and wing add independent motion. Inverse body transform keeps wheel hubs fixed relative to road. Rear wing vertex shader flexes blade and end plates around fixed supports at x = +/-0.61 m. Airflow contribution scales with speed squared. Vibration phase follows estimated revs and stays continuous during gear changes.

Tunnel lighting uses emissive strips, analytic falloff on lining and baked RGB light field for standard materials. Bind lightField and lightBounds (minimum X, minimum Z, inverse width, inverse depth). RGB 0.5 gives neutral lighting. Alpha controls daylight transmission for standard materials. Use 255 outdoors and 0 inside. Coast attenuates daylight over 12 m near portals. Between 1.8 and 5 m from each overhead fixture, indirect fill falls smoothly to 40% in linear floor lighting and 66% on display-space lining. Emissive strips retain full output. Outside field bounds texture clamps to neutral border. This modulates brightness separately from specular reflection. Paint, glass and painted wing use roadAmbient to attenuate sun under tunnel roof and approximate directional sky, grass, coast, amber stripe and overhead light bounce. This lookup uses track position, bank exposure and surface orientation, without dynamic global illumination. These surfaces also use track coordinates baked into second texture to trace view-dependent reflections against nearby overhead strips and amber wall bands. This local approximation follows road tangent, omits occlusion by traffic and fades to outdoor probe at both portals. Barrier posts use shared rounded steel geometry aligned to track heading, with local light probes and shadow attenuation. Raised side channels follow vault curvature with beveled housings, segmented inset diffusers and colored spill. Bright orange safety channels use short-range wall spill and reduced bounce on cars and barriers. Channels break around emergency stations. Two emergency stations sit 120 m and 360 m inside tunnel on opposite walls. Doors and phones are scenery only.

Terrain, tree silhouettes, stands and traffic use frustum visibility without blanket 265 m cutoff. Node.fade_start opts meshes into smooth distance fading. Rear lamp glows attenuate from 75 to 135 m through instance tint alpha. Flags and poles fade between 112 and 240 m, station fixtures between 85 and 205 m. Intermediate opacity uses back-to-front constant-alpha blending with depth testing, preserving destination motion depth. Extra batches only occur during transitions. Fade uses mesh center distance. Leave shadow range inside fade_start and avoid overlapping translucent geometry where possible.

Coast includes 2 anchored motor yachts and 1 moving yacht under bridge with lofted decks and curved panoramic glazing, reflected hulls, white flags with one horizontal red stripe and white mast lights, plus 3 flocks of articulated gulls. Look right near start and approaching second grandstand. Road wear varies along entire lap with darkened edges and scattered repairs in wearMap. All 20 cars sample same patch coordinates at four tire positions. Repair input is scaled to 88% of patch height. Damped springs drive chassis height, pitch and roll with substeps of at most 1/240 s. Wheel hubs follow road grade. Set wearRepeat to scale UV and supply neutral RGB 128 for unworn areas.

Driving keys select rear camera unless Driver is active. Driver hides intersecting exterior canopy. All car paint and painted wings use reduced, less saturated sky and scenery reflections while retaining direct sun, HDR highlights and reflected tunnel lamps. Glass, mirrors, steel posts and chrome use separate response. Driver shows road over hood from 1.23 m eye height, follows vehicle heading and uses 66° vertical field of view. Rear and offset cameras ease toward steering direction by up to 54 cm, with aim moving 25% farther. Wide view stays fixed. Steering integrates yaw in world space. Road projection only tracks progress and lateral distance. Keyboard steering rises smoothly to 50% at 100 ms and 100% at 200 ms, then eases to 78% at 550 ms and holds steady. At 140 km/h peak yaw rate is about 45 degrees per second. Releasing returns steering to neutral within 100 ms. Reversing direction crosses neutral within 60 ms. Side scrapes reduce yaw gradually while preserving forward travel. Contacts use simulation steps no longer than 1/120 second. Arcade handling includes rail limits and simple car contact. Rivals and autopilot look ahead for slower vehicles and reserve passing space across three lanes. Two additional paths near edges allow passing stopped traffic between lanes. Lateral velocity depends on forward speed. Rivals vary cruise speed and brake for turns. Pseudorandom seeds stay fixed for repeatable comparisons. Control speed and line for overtakes. Autopilot and rivals preview 150 m ahead. Less confident drivers lift earlier at high speed, brake sooner and leave more grip in reserve through bends. Traffic avoidance can override target pace. Press R for standing start 148.63 m before stripe. Lap timing begins at first crossing under DRAWNUI ADD3D gantry at 130.63 m, 3 m beyond front grid box. Grid and map marker share this reference. Doors carry supplied purple DrawnUI wordmark. Checkered start bridge and rear bumpers carry red ADD and yellow 3D. Both car designs share one texture atlas. Slim red tachometer needle uses parallel edges, angle-dependent highlights and contact shade. Gear display uses muted teal LCD with original charcoal lettering. Best time counts complete manual laps only and lasts for current session. Mid-lap takeover starts best-time eligibility at next crossing. Lap clock tracks simulation time. Exponential filtering smooths frame intervals with 50 ms cap, so sustained stalls slow simulation. No physics engine, damage or race end.

## Road surface

Coast uses [Asphalt 05](https://polyhaven.com/a/asphalt_05) from Poly Haven under [CC0](https://polyhaven.com/license). Aggregate detail and matched normals repeat every four metres, independent of markings. Standard material samples green channel of detailMap as scalar detail. Set detailParams to UV repeat X and Y, gain and bias. With detailMap enabled, normalMap follows detail UV and motion. Base paint continues to use unscaled UV. White lines and staggered grid boxes use separate geometry. Five paired tire marks follow individual braking lines around bends.

## Motion and shadows

Material3D.uv_motion sets texture travel during exposure in UV units. Built-in shader uses seven weighted samples on base and normal maps, fading between 6 and 28 world units from camera. Zero disables effect. Coast uses 1/150 second exposure on asphalt.

World3D.heat_haze accepts two optional world-space HeatHaze segments. Screen-space refraction shares existing perspective motion pass, including when shutter is zero. This requires opaque scene output. Directional blur integrates seven refracted samples along projected flow, capped at 16 pixels. Coast sets flow_speed to 56% of car speed. Zero shutter or speed keeps heat shimmer sharp. Only what is behind the air bends: the scene depth is compared with the segment, and an object in front of it stays as it is. There is no volumetric simulation. In .NET: `World3DGl.SetHeatHaze(index, new HeatHaze3D(...))`. Coast attaches both to player exhaust outlets, including mount vibration. Rolled metal rims use same environment and tunnel reflection probes as mirrors with neutral chrome vertex colors. Recesses use dark material. Exhaust meshes set attribute0.z to 1 for local reflection occlusion. Shadow visibility controls outdoor chrome fill. Tunnel light field controls indoor fill, while direct reflections from nearby lamps and amber rails stay visible. This approximates indirect occlusion without another camera or ray tracing.

Rear LED strips use independent tint and halo intensity per car. Normal running uses bright red and 66% halo. Brake input restores full LED color and halo immediately, including at rest. Autopilot and rivals use deceleration above 2.4 m/s² with 140 ms hold to avoid flicker. Headlights are independent.

Manual bumper contacts exchange longitudinal speed between player and rival with equal masses and 0.16 restitution. Correction applies to remaining part of simulation step. Closing speeds over 2 m/s trigger separate front or rear bursts of sparks and smoke. AI still brakes and seeks passing space.

Side contact against barriers and rivals triggers sparks from player contact solver. Short-lived additive quads use relative velocity for streak direction, gravity and road bounce. Pool holds up to 80 sparks. Emission depends on sliding and closing speed, with independent cooldown per side. Up to 36 smoke billboards trail contact. New puffs start pale, then darken over 0.75 s of continuous scraping. Gaps over 120 ms reset smoke color on that side.

World3D.shutter enables camera reprojection for opaque perspective scenes. Tag static materials with Material3D.scenery. Tagged surfaces encode clamped reciprocal eye depth in spare alpha. Custom shaders must implement same encoding as flag.frag. Final full-screen pass restores opaque output. Use only with fully opaque backgrounds. Coast uses 1/165 second shutter for flags, railings, foliage and stands. This approximates camera movement only. Fabric deforms separately. No per-object velocity pass for cloth or traffic. Wheels use measured travel and 0.367 m radius for rotation. Wheel shader integrates spoke appearance separately over shutter interval. Pause or Blur off disables blur. Outdoor directional shadows give way to soft instanced contact shadows under tunnel lights over 12 m at each portal. Contact footprints track wheel positions independently of chassis motion. Shadows off disables both. Changing shadow_ambient adjusts retained indirect illumination inside shadow.

## Web preview

Custom shaders must use GLSL ES 3.00 compatible features. Renderer replaces initial #version 330 core directive and supplies precision declarations for web. Use GPU-enabled WebGL2. Native JPEG capture requires filesystem access.

## Current coverage

Coast demonstrates perspective camera and culling, hierarchical transforms, custom vertex and fragment stages, instance attributes, directional and hemisphere lighting, cubemap reflection, fog, billboards, instancing, partial buffer updates, MSAA, adjustable resolution and directional PCF shadows on both backends. One DrawnUI canvas hosts controls and 3D scene. Camera and lighting use shared Rust code.

### Adaptive resolution

New worlds default to `Quality3D::Desktop` on Windows and desktop browsers, or `Quality3D::Mobile` on Android and mobile browsers. Frame timing drives 3D resolution. DrawnUI controls keep host resolution.

| Profile | Target | Linear scale | MSAA | Shadow size |
| --- | --- | --- | --- | --- |
| Desktop | ½ refresh | 60–100% | On | 2048 |
| Mobile | ½ refresh | 55–80% | Off | 1024 |
| Full | Fixed | 100% | On | 2048 |

Mobile starts at 65% of a viewport capped at 1.8 million pixels. Its 520,000-pixel floor never exceeds viewport size. Targets guide scaling and do not cap FPS.

Animated Rust `SkiaWorld3D` carries recent pixel budget across viewport changes when ratio of larger to smaller reference area reaches 1.25. Scale rounds up to next 5% step within configured limits before target allocation. Normal timing feedback resumes after resize. Fixed resolution stays unchanged.

World3D adaptive resolution (add3d-alpha, matching bridge export `dui_world_adaptive_v1`). Auto targets 0.5 × host refresh across adaptive presets. 60/90/120 Hz give 30/45/60 FPS. Target guides internal 3D scaling without capping presentation. Keep app scale limits and fixed modes separate. Browser uses measured animation callbacks, so reported rate may differ from panel maximum. Unknown refresh defaults to 60 Hz. Rust `Resolution::auto_target_fps(hz)` gives target. Use `world.set_quality(Quality3D::default())` once for automatic quality, `Quality3D::Full` for fixed. Native iOS including iPad defaults to mobile, Mac Catalyst to desktop. C# hosted controls opt in with `view.AdaptiveResolution = true`, optional `view.DisplayRefreshHz` override (null restores host detection, WPF reads primary display at startup), `MinimumScale` / `MaximumScale` default 0.55 / 1. Read `CurrentScale` for diagnostics. Direct C# rendering calls `world.SampleResolution(refreshHz, frameMilliseconds, minimum, maximum)` once per rendered frame and multiplies both render dimensions by returned scale once. Pass 0 ms to reset to maximum. Bounds satisfy 0.25 ≤ minimum ≤ maximum ≤ 1. Avoid double scaling or sampling during shader preparation.

### World3D sample count

Local Alpha source after pre3. Use matching native bridge. Earlier bridges treat 2 as legacy on and may allocate 4×. Keep resolution controls independent.

```csharp
scene.Msaa = true;
scene.MsaaSamples = 2; // SkiaWorld3D, set before warm-up
// Direct rendering instead of hosted control
world.MsaaSamples = 2; // World3DGl, render thread, pass msaa: true
```

```rust
world.msaa = true;
world.msaa_samples = 2;
```

Default ceiling is 4. C# accepts 2 or 4. Turning MSAA off forces single sampling and preserves configured ceiling. If exact 2× is unavailable, use 1×. Never round 2× up to 4×. Requested count does not report actual hardware sample count. Applies only to main pass. BV8800 Vulkan reports color and depth mask 13 (1×, 4×, 8×), so 2× falls back to 1×.

### World3D SMAA

SMAA smooths edges on the finished image, after post-processing. Use it instead of MSAA, one kind of edge smoothing at a time: SMAA over an MSAA picture makes it softer and costs one more full-screen pass. SMAA is off by default and MSAA is on in `SkiaWorld3D`, so choosing SMAA means setting both. Runs on OpenGL, WebGL2, Vulkan and Metal.

```csharp
scene.Msaa = false; scene.Smaa = true; // SkiaWorld3D
```

```rust
world.msaa = false;
world.smaa = true;
```

In Rust, `world.smaa_auto = true` chooses by itself: MSAA where the device draws it, SMAA where the main pass has one sample.

`DisabledFeatures = WorldFeatures3D.Smaa` turns it off as the other features do. Uses the SMAA reference shaders (MIT, `src/world/smaa/LICENSE.txt`).

### World3D sharpening

A world drawn below the screen's resolution (a phone at a third or half of its pixels) looks soft once it is scaled up. `sharpen` makes it crisper.

```rust
world.sharpen = 0.5;
```

- 0 is off (default): the same pixels and the same passes as without it. 1 is the most. Values that are not a number, infinite or negative count as 0.
- Contrast adaptive: soft detail gains most, an edge that is strong already gains little. Each pixel stays between its neighbours' values, so there are no halos.
- One full-screen pass, the last one: scene, post-processing, SMAA, sharpening. So the steps SMAA smoothed stay smooth. What depth of field blurs stays blurred.
- Works with and without HDR and a color look, on OpenGL, WebGL2, Vulkan and Metal.
- Set it before the shaders warm up. Changing the amount later costs nothing; the first change from 0 makes one small shader.

### World3D material emission

**Local test packages 1.11.0.10-pre3.msaa.2** bundle both MSAA and emission bridges for Windows x64/ARM64, Android ARM64, iOS device and simulator ARM64, Mac Catalyst ARM64, and .NET 10/11 browser targets. Use matching Add3d package on every head. Keep base packages at pre3. No manual native copy. WPF x64 and Blazor .NET 10 passed runtime checks. Other targets verified at package level only.

**Local NuGet 1.11.0.10-pre3** exposes this method wherever `World3DGl` exists. Only Android ARM64 and Windows x64 include matching native symbol `dui_world_emissive_v1`. Skip setter on Windows ARM64, iOS, Mac Catalyst, Blazor and Web until matching bridges ship. Guard calls at compile time for older packages. An emissive map alone leaves default emission at zero.

Use linear RGB and nonnegative strength. Standard shader adds RGB × strength × emissive texture RGB before exposure and tone mapping. Without texture, full surface emits. Strength above 1 is valid. Zero turns emission off without removing texture. Values replace previous emission. All copies sharing material change together. Use separate materials for independently controlled lights. Emission alone does not create bloom or light nearby objects.

```csharp
// World3DGl on render thread, including SkiaWorld3D.Build callback.
// Optional texture, with white multiplier for original colors
world.SetMap(index, World3DGl.Map.Emissive, texture, repeat: false);
world.SetEmissive(index, Vector3.One, strength: 1.5f);
// Replace multiplier with warm tint
world.SetEmissive(index, new Vector3(1f, .6f, .2f), strength: 5f);
world.SetEmissive(index, Vector3.One, strength: 0f); // off
```

```rust
world.material_mut(material_id).set_emissive(Vec3::new(1., 0.6, 0.2), 5.)?;
```

C# strength defaults to 1. For textured emission, bind `World3DGl.Map.Emissive` with `SetMap` and use `Vector3.One` for untinted texture. Default emission is zero. Negative or nonfinite inputs and overflowing products are rejected without changing material.

### Phone settings of a World3D scene

A starting point for mid-range phones, C# `SkiaWorld3D` (Rust names in brackets). Tune per scene and measure on the phone.

```csharp
Add3dSettings.RenderScale = 1;                              // Android default .8 multiplies the scale below
view.MinimumScale = .5f;                                    // lowest sharpness you accept
view.MaximumScale = .8f;
view.TargetFps = 38;                                        // resolution.auto_target_fps; null = half the display's refresh rate
view.AdaptiveTiming = new AdaptiveTiming3D(250, 2500);      // resolution.set_adaptive_timing
view.Msaa = false;
view.Smaa = true;
view.ScreenReflectionSettings = new ScreenReflections3D(Steps: 8, Distance: 12);   // world.screen_reflections
view.SpecializedShaders = true;                             // world.specialized_shaders
```

- `ScreenReflections3D(Steps = 24, Distance = 25, Thickness = .35)`: 4 to 64 steps. Fewer steps and a shorter distance cost less.
- Leave bloom, volumetric fog and the finishing pass off, and raise the lighting fog density for foggy weather instead.
- Keep small plants out of `SetPlane`: a planar mirror draws every listed mesh a second time.

### Adaptive timing

Local Alpha requires matching bridge with `dui_world_adaptive_timing_v1`. Downshift after 250 ms of sustained overload. Increase by 5 percentage points after 6,000 ms of consecutive recovery windows. Each increase starts fresh. No frame-count thresholds or separate retry timer. Slow, neutral or interrupted timing breaks recovery. Ignore pauses over 250 ms and reset accumulated timing. Auto FPS target and scale limits are unchanged.

```csharp
// Hosted SkiaWorld3D. Use same property on direct World3DGl on render thread.
view.AdaptiveTiming = new AdaptiveTiming3D(DownshiftMs: 250f, UpshiftMs: 6000f);
view.AdaptiveTiming = new AdaptiveTiming3D(); // restore defaults
```

```rust
use drawnui_add3d::world::AdaptiveTiming3D;
world.resolution.set_adaptive_timing(AdaptiveTiming3D {
    downshift_ms: 250., upshift_ms: 6000.,
})?;
```

Both values must be finite positive milliseconds. Changing delays clears timing history and preserves current scale. Same delays apply with density-aware sizing. Keep feeding actual elapsed intervals to controller. Fixed rendering skips adaptation.

### Density-aware resolution (Add3D Alpha)

Opt in per adaptive preset. Example values below illustrate policy and do not set universal quality defaults.

```rust
use drawnui_add3d::world::Density3D;
let r = &mut world.resolution;
r.minimum = 0.25;
r.maximum = 1.0;
r.density = Some(Density3D { pixels_per_point: 1.65, pixel_budget: 1_300_000 });
```

```csharp
view.AdaptiveResolution = true;
view.MinimumScale = .25f;
view.MaximumScale = 1f;
view.Density = new Density3D(1.65f, 1_300_000);
```

Use physical 3D viewport dimensions before adaptation. Initial scale is min(1, target pixels per point / rendering scale, sqrt(pixel budget / viewport area)), within manual limits. Auto can recover above starting density up to pixel budget and Max. Min wins if it exceeds budget. Equal bounds pin scale. Changes in area, density or limits reseed sizing. No HUD scaling. Rust density replaces legacy reference and minimum pixel settings while active. Set after set_quality. Fixed modes ignore policy. Clear with None or null.

Hosted controls read rendering scale. Direct Rust callers use r.update_viewport(width, height, rendering_scale) before r.sample(ms). Direct C# uses world.SampleDensityResolution(hz, ms, width, height, renderingScale, policy, minimum, maximum) with matching dui_world_density_v1 bridge. Use 0 ms to restart and multiply dimensions by returned scale once. With global RenderScale below 1, pass already scaled dimensions and matching pixels per point. Automatic GPU budget calibration remains separate.

### Min and Max resolution sliders

Use these rules in app settings. Apps synchronize sliders and any Adaptive toggle. Keep one range and last non-pinned range per preset. Percentages refer to linear scene dimensions. HUD keeps native resolution.

| Input | Result |
| --- | --- |
| Min reaches 100% or user switches Adaptive Off | Save previous adaptive range. Set Min and Max to 100% and render at native size. |
| Lower Min from 100% | Keep Max at 100% and resume adaptation. |
| Switch Adaptive On | Restore previous non-pinned range or configured adaptive defaults. Ultra starts at 100/100 and can unlock by lowering Min. |
| Move either slider past its partner | Last edit wins. Move other bound to match and clamp current scale immediately. |
| Equal bounds below 100%, e.g. 70/70 | Show **Fixed 70%**. Reopen range to resume previous Auto or manual FPS target. |

For native Off in Rust, set both `target_ms = None` and `scale = 1.0`. Clearing target alone freezes current scale. Keep preset effects intact. In hosted C#, `AdaptiveResolution = false` bypasses slider bounds. Native output also requires global `Add3dSettings.RenderScale` at 1. For fixed percentages below 100%, keep controller enabled with equal bounds. Density and pixel budget guide open ranges. Explicit limits take priority. Verify both drag directions, touch scrolling, preset switching, toggle round trips and actual texture dimensions.

### Visibility distance (Add3D Alpha, development only)

Use `world.visibility_distance = Some(300.0)` in Rust or `view.VisibilityDistance = 300f` on C# `SkiaWorld3D` (direct renderer `World3DGl.VisibilityDistance`). Restore with `None` or `null`. Match .NET and native or WASM bridge versions (`dui_world_visibility_v1`). Control overrides direct renderer while set. Unchanged visibility adds no interop. Apps choose distances per mode and device. Example values are not library defaults.

Units measure camera depth along view direction. Use finite positive values above near. Effective far is smaller of cap and camera far. Rust `world.render_camera()` exposes projection settings without mutating configured camera. Main projection, depth reconstruction and sea mirror culling follow this limit. Oblique mirror rejects cullable objects wholly beyond range, so crossing meshes and uncullable backdrops may still draw. Shadows and local probes retain independent ranges. Tune distant fades and sky in app. Check both main and reflected scenery on camera cuts.

Call `world.set_quality(Quality3D::Full)` for fixed full resolution or `world.set_quality(Quality3D::default())` to restore adaptive defaults. Switch only when settings change. Each call resets timing, scale bounds, MSAA and existing shadow map size. Use `quality.shadow_size()` when creating optional shadows later. Apply custom overrides after switching.

Curved coupe surfaces, wheel profiles and distance bands belong to example. Player and first three opponents use detailed geometry, remaining traffic uses simplified geometry. Wheel pairs rotate around local X by distance traveled divided by tire radius, excluding loop teleport. No automatic LOD selection or physical car simulation.

## Minimal scene

```rust
use drawnui::{Build, prelude::*};
use drawnui_add3d::{Mesh3D, world::*};

fn viewport() -> Build<SkiaWorld3D> {
    let mut camera = Camera3D::perspective(55., 0.1, 200.);
    camera.eye = Vec3::new(4., 2., 6.);
    let mut world = World3D::new(camera);
    let mesh = world.mesh(Mesh3D::cuboid(2., 1., 1.));
    let finish = world.material(Material3D {
        shading: Shading::Phong,
        color: Vec4::new(0.04, 0.6, 0.7, 1.),
        ..Default::default()
    });
    let object = world.add(None, mesh, finish, Mat4::IDENTITY);
    SkiaWorld3D::animated(world, move |w, _dt| {
        let rotation = Mat4::from_rotation_y(w.time);
        w.node(object).local = rotation;
    }).fill()
}
```

Use `SkiaWorld3D::fixed` for static scenes. Embed either control in normal DrawnUI layout. Rendering uses host GL context, offscreen color and depth attachments, optional MSAA resolve and GPU texture import. Normal presentation does not read pixels back. Diagnostic JPEG capture explicitly reads pixels.

## Camera, objects and updates

- Right-handed units, Y up. Camera eye, target and up determine view. Set vertical FOV in degrees or set `ortho_height` in world units. Choose positive near plane, farther far plane and non-collinear up direction.
- Create parents with `group` before children. Node matrices are local to parent. Visibility inherits through hierarchy. `tint` multiplies material color. `data` supplies custom per-instance values.
- Share mesh and material IDs for automatic instancing. Draw order groups opaque objects by order, material and mesh. Transparent objects sort by order and descending center distance. Adjacent compatible instances share draws. Translucent intersecting objects can still need explicit ordering.
- Bounding spheres support frustum and optional distance culling. Set `node.cull = false` for unbounded vertex shader displacement. Shadow pass tests its own light frustum. Both camera and shadow passes refine sphere tests with transformed bounds for standard meshes. Billboards and custom vertex shaders retain sphere tests. Set `node.casts_shadow` and `material.receives_shadow` separately.
- `Mesh3D::from_indexed` takes positions, normals, UVs and triangle indices. Use `geometry(id).edit(range, ...)` for vertex updates and `set_draw_range` for index ranges. Edits grow bounds conservatively. Call `rebound()` to tighten after deformation.
- `Texture::rgba` takes tightly packed RGBA8. `texture_mut(id).update` uploads changed rectangle and regenerates mipmaps. Cubemap face order is +X, -X, +Y, -Y, +Z, -Z.
- IDs belong to one world. Reuse hidden objects for pools. Call `clear()` to release all scene resources and discard IDs. GPU caches are retained per world until clear, drop or context replacement. No individual asset eviction.

## Thin glass

`Material3D { shading: MetallicRoughness, blend: Blend::Alpha, depth_write: false, thin_glass: true, reflectivity: 1., color: tint with alpha 0.15, .. }` for car windows, lamp covers and shop windows. Alpha dims only the tint and what is seen through. Sun and lamp highlights, sky reflection and clear coat keep full strength, stronger at grazing angles. The sky reflection needs an environment (`environment_hdr` or `set_local_environment`). A node's tint alpha fades the whole pane. One blended draw, no refraction and no blur of the scene behind. Give each pane its own mesh so front and rear sort by distance.

## Daylight from a sky picture

One Radiance .hdr panorama lights the world: reflections blurred by roughness, and directional fill in place of `sky_light` and `ground_light` (a white ball under a sunset is warm on the sun side, cool on the other).

```rust
let noon = EnvironmentImage::from_hdr(include_bytes!("noon.hdr").to_vec(), 1024);
let dusk = EnvironmentImage::from_hdr(include_bytes!("dusk.hdr").to_vec(), 1024);
world.set_sky(Some(Sky3D::new(noon)), 0.);                       // before warm_up_shaders
// Later, over eight seconds:
world.set_sky(Some(Sky3D { image: dusk, intensity: 0.8, rotation: 40. }), 8.);
```

- The file is read off the frame, then its cube is made in slices of about 2 ms a frame; the change starts when it is ready. The world draws on meanwhile. `sky_busy()` tells whether a sky is still being read, made or faded in. A sky set during a fade goes on from the light of that moment, once it is ready (panoramas of one size; with another size, or to and from no sky, it waits for the end of the fade). Of several set, the last one counts.
- Width of the panorama decides how sharp mirrors are: 1024 gives a cube of 256. Keep `EnvironmentImage` to show a sky again without reading its file.
- `environment_intensity` multiplies reflections only, `Sky3D::intensity` both. `sun_direction` and `sun_radiance` stay as set: choose a sun that fits the picture, and fade it along.
- The picture is not drawn as a background.
- `None` goes back to `sky_light`, `ground_light` and `environment_hdr`. A world that never had a sky builds the same shaders as before.
- Baked shadows: put a map in `aoMap` with `occlusion_uv2: true` and its coordinates in `Vertex::attributes[0]` (GLB files bring both). It dims fill light only, never the sun, so a car stands on its ground with live shadows off.

## Models from files

`world.import_glb(&bytes)` adds a GLB; `import_glb_copies(&bytes, 12)` adds twelve that share geometry, textures and materials, each with its own nodes, pose and clip time. A file that cannot be used returns an error and leaves the world as it was.

- `ImportedModel3D`: `root`, `parts` (`node`, `name`, `material`, `material_id`, `local`), `bounds`, `warnings`, `clips`, `animator`. Turn a wheel, hide a bumper or change paint through the part's node and `material_id`; `world.detach(node)` leaves a part where it is and frees it from its parent.
- Materials: alpha blend, alpha mask, `KHR_materials_transmission` as thin glass (`thin_glass`, `reflectivity` 1), a second UV set for occlusion. Base color and emissive textures are read as sRGB, as glTF says.
- Skins of up to 341 joints. Skinned parts cast shadows, take part in culling, distant levels, reflections, picking and object motion blur. Copies draw together: one draw call per part for as many copies as fit 1,024 rows of joints (3 rows a joint, 11 copies of 30 joints), then the next one.

```rust
let model = world.import_glb(&bytes)?;
let id = model.animator.expect("the file has clips");
let player = world.animator(id);
let (walk, run) = (player.clip("walk").unwrap(), player.clip("run").unwrap());
player.play(walk);
player.blend(run, 0.4);     // 0 = walk only, 1 = run only
player.set_speed(1.2);
// Once per frame:
world.advance_animations(delta_seconds);
```

Also `play_once`, `hold`, `stop`, `set_time`, `set_playing`, `set_crossfade` (0.25 s at first), `playing()` and `take_ended()`. A playing clip writes the nodes it moves; every other node stays with the app. Shaders of skinned parts are made by `warm_up_shaders` with the rest. Morph targets are not imported here: use `SkiaModel3D`.

### Reading ahead, on another thread

`GlbFile3D::read(bytes)` does the slow part of an import on any thread: meshes, pictures, clips. The world draws on meanwhile; `import_file` then adds the result on its thread.

```rust
let reading = std::thread::spawn(move || GlbFile3D::read(bytes));
// Later, on the world's thread:
let cars = world.import_file(reading.join().unwrap()?, 12)?;
```

A browser build has no threads. There, open the file and read it a step per frame, so a loading screen goes on moving:

```rust
let mut reading = GlbFile3D::open(bytes)?;
// Every frame:
if let Some(file) = reading.step(4.)? {
    let cars = world.import_file(file, 12)?;
}
```

A step works for about the milliseconds given, and always finishes the picture it started: about 10 to 25 ms for a 1K JPEG, 20 to 70 ms for a 1K KTX2 picture on a desktop. `progress()` gives the pictures read and their count. Load during a loading screen, not while the player drives.

### KTX2 pictures, compressed on the GPU

With the crate feature `ktx2`, every map can be a KTX2 / Basis file: inside a GLB (`KHR_texture_basisu`) or through `Texture::decode(&file, repeat)`, normal maps included. It stays compressed in the format the device reads, with the mipmaps of the file.

- Memory: a 1024 x 1024 map with mipmaps takes 1.3 MB, or 0.7 MB for ETC1S color without alpha where the device has ETC2, in place of 5.3 MB.
- Make the files with all their mipmaps and with sides that are multiples of 4. UASTC for normal maps and anything seen close; ETC1S for color, a smaller download with a little less detail. With Khronos `toktx`:

```
toktx --t2 --encode uastc --uastc_quality 2 --uastc_rdo_l 1 --zcmp 18 --genmipmap --assign_oetf linear road_normal.ktx2 road_normal.png
toktx --t2 --encode etc1s --clevel 4 --qlevel 192 --genmipmap --assign_oetf srgb road_color.ktx2 road_color.png
```

- UASTC goes to ASTC, BC7 or ETC2, ETC1S to BC7, ETC2, BC1 / BC3 or ASTC, the first the device has. A device with none of them gets RGBA.
- A file without mipmaps, a cutout (`with_alpha_coverage`, alpha mask) and a texture changed with `update` are unpacked to RGBA.
- `Texture::decode` works on any thread; move the texture to the world's.

## Metallic and rough materials

Select `Shading::MetallicRoughness` for GGX highlights, Schlick Fresnel and hemisphere fill. Set `metallic` and `roughness` from 0 to 1. Optional `metalRoughMap` multiplies metallic by blue and roughness by green. `normalMap` uses tangent-space RGB with tangent frame derived from screen-space derivatives. Use nondegenerate UVs. `decalMap` blends straight-alpha ink over tinted paint without changing mesh opacity. To share texture atlases between instances, set `instance_uv` and assign node data as (offset U, offset V, scale U, scale V). Coast uses four numbered variants in one atlas.

Positive `exposure` applies ACES filmic approximation per material before fog. Zero leaves legacy output unchanged. Set `reflectivity` above zero and call `environment_hdr` with six faces of linear floating-point RGB. Upload uses scaled 8-bit channels and one peak multiplier, so large peaks reduce precision in shadows. Rough surfaces sample ordinary cubemap mip levels. Coast generates directional sky, sun and horizon radiance once. This provides view-dependent highlights without rendering scene into probe. No GGX-prefiltered PMREM, HDR framebuffer or bloom.

## Rain and drying asphalt

Coast stores water depth as normalized coverage in alpha of existing 256 × 4096 wear texture. Noise uses lap coordinates, so puddles follow bends and meet at finish line. Broad hollows and broken edges collect water, tire channels dry faster and tunnel reduces wetness over 42 m. RGB retains surface wear. Material roughness, normal intensity, diffuse color and reflection strength follow same mask. Screen-space hits reflect visible traffic and scenery. Baked environment supplies fallback outside screen.

## Optional real-time reflections

```rust
world.screen_reflections = Some(ScreenReflections::default());
world.material_mut(road).screen_reflection = 0.72;
```

The opaque color and depth are resolved before transparency. Perspective cameras can trace visible geometry on selected surfaces using mesh normals. Use standard vertex stage, opaque depth testing and writing, no cutouts, billboards or polygon offset. Offscreen objects, occluded surfaces and transparent layers are absent. Misses keep original shading. Steps default to 24, distance to 25 world units and thickness to 0.35. Reduce steps to trade hit accuracy for speed. Check `Stats::ssr_batches` for extra draws. Setting `world.screen_reflections = None` releases scene copy on next draw. Android Vulkan uses replayed D16 depth. See platform notes below.

## Procedural decals

For crisp markings at close range, bind `decalMap` on `Material3D`. Compose custom fragment shader by placing `#define MATERIAL_DECAL` and `vec4 materialDecal(vec2 uv, vec4 filtered)` before `standard.frag`. Return straight linear RGB and coverage in alpha. Standard lighting mixes ink into diffuse color before shading. Without bound decal map, hook never runs. Omitting define keeps ordinary texture sampling.

Coast uses one SkSL text for edge coverage and a few lines of GLSL for fragment derivatives. Measure `fwidth` before folding UVs, fade to filtered mipmaps when markings shrink, and return `filtered` unchanged for other materials sharing program. Check Coast with `?paintTest=8` for door detail and `?paintTest=5` for chase view. Verified on WebGL2. Rebuild offline shader packs after changing shader source.

## Materials in SkSL

Give a material a look of its own with one SkSL text. Same text draws on OpenGL, WebGL2, Vulkan and Metal. Light, shadows, fog, reflections, depth and the app's other settings stay the library's work: your text holds only what is different.

```rust
use drawnui_add3d::world::{Material3D, MaterialShader3D, Shading, Uniform};

// Snow settles on whatever faces up.
const SNOW: &str = "
uniform float cover;
void surface(inout Surface3D s) {
    float settled = smoothstep(.55, .8, s.normal.y) * cover;
    s.color = mix(s.color, float3(.85, .9, 1.), settled);
    s.roughness = mix(s.roughness, .7, settled);
}";
let roof = Material3D {
    shading: Shading::MetallicRoughness,
    uniforms: [("cover".to_string(), Uniform::Float(0.8))].into(),
    shader: Some(MaterialShader3D::new([SNOW])),
    ..Default::default()
};
```

Write any of these functions. What you leave out costs nothing.

| Function | Runs |
|---|---|
| `void surface(inout Surface3D s)` | after maps and decal, before light. On an `Unlit` material it is whole effect |
| `void light(inout Surface3D s, inout Light3D l)` | sun and fill are known, not used yet |
| `void mirror(inout Surface3D s, inout Light3D l, inout Mirror3D m)` | each look into surroundings: base, then clear coat (`m.coat`) |
| `void added(inout Surface3D s, inout Light3D l, inout float3 rgb)` | all light is in, before exposure |
| `void finish(inout Surface3D s, inout Light3D l, inout float3 rgb)` | after haze, before display encoding |
| `void vertex(inout Vertex3D v)` | moves points of mesh in its own space; shadow moves with them |
| `void place(float3 position, inout float4 clip)` | changes where a point lands on screen |

What each struct holds stands in `src/world/material.sksl`. `own` hands values from function to function, `v.custom` hands them from `vertex` to surface (`iCustom`).

Declare what you read as uniforms:

- Point: `float3 iPosition`, `float3 iNormal` (faces viewer, without normal map), `float iSide` (1 front, -1 back), `float3 iViewDirection`, `float2 iUV`, `float4 iColor`, `float4 iData`, `float4 iAttribute0`, `float4 iCustom`, `float4 iLightField`, `float4 iFragCoord`.
- Scene: `float3 iEye`, `float3 iSun`, `float3 iSunColor`, `float3 iSkyLight`, `float iTime`, `float4x4 iViewProjection`, and `float4x4 iModel` in `vertex`.
- Your own values: `Material3D::uniforms` and `World3D::scene_uniforms`, by name. `Uniform::Vectors` fills an array: `uniform float4 lamps[16];`.
- Pictures: `uniform shader moss;` reads `Material3D::textures["moss"]`. Coordinates go from 0 to 1, not in pixels as in a 2D effect: `moss.eval(uv)`, `moss.eval(atLevel(uv, 3.))`, `moss.eval(withSteps(uv, dx, dy))`, `moss.eval(moving(uv, flow))`. A picture material has not set reads as 0 and its reads are left out of program. Built-in pictures count among six per material.

Helpers: `changeX`, `changeY` and `pixelWidth` (per pixel, `float` to `float4`), `sunShadow(normal)`, `sunShadowOnce(normal)` with one read, `lightField(position)`, `skyRadiance(ray, level)`, `haze(rgb)`, `hazeTo(rgb, position)`, and shared functions of `reflection.sksl`, `wetness.sksl` and `clearcoat.sksl`.

Several texts make one material: `MaterialShader3D::new([HELPERS, SNOW, RAIN])`. They share functions and uniforms, and repeated hooks run in that order. `.when("moss", MOSS)` adds a text only while that picture is set. `.fixed("FAR", true)` changes `const bool FAR = false;` in text, so one text serves near and far material and what it turns off is not in program. `.raw()` on an `Unlit` material writes color and alpha as they are, without haze, encoding and multiplying by alpha.

`check()` compiles texts and names text and line of a mistake. A world draws library's plain surface for a text that does not compile, and logs reason once.

Write numbers with a decimal point where a float is meant (`x * 2.`), index arrays by a loop counter with a constant end, and set `s.cut = true` only where pixels are really dropped: a discard slows phones down.

## Shader contract

`World3D.scene_uniforms` supplies shared values to color passes. Material uniforms override shared values with matching names. Coast packs up to 16 nearby car poses and beam ranges into five matrices. Paired headlights follow steering and fade at tunnel portals. They illuminate road, lower walls and vehicles up to 31 m ahead. First car near beam center shortens both beams. For nearby headlights, shaft shader integrates scattered light across ten samples inside depth-tested bounds up to 11 m long. Both cones share one box per vehicle. Entry depth and nearest car determine visibility approximately. No per-light shadow maps or scene-wide fog pass.

`Material3D::vertex` and `fragment` take whole stages in GLSL 330 core; new looks are better written in SkSL, above. See src/world/standard.vert and standard.frag. Renderer prefixes default fragment body with version directive. Coast prepends paint functions to this body for custom environment shading. Shared shader functions live in `examples/coast/shared/` with overrides in `shared/tuned/`. Original comparison shaders live in `examples/coast/bak/` and compile when `coast-sksl` is disabled. Web builds use `coast-tuned` unless invoked with `-LegacyShaders`. Built-in colors use linear values and output display RGB premultiplied by alpha. Texture uploads use RGBA8. Supply linear color data or decode in custom shaders. Use premultiplied output with Alpha and Additive modes.

| Locations | Input |
|---|---|
| 0, 1, 2, 3 | Position vec3, normal vec3, UV vec2, color vec4 |
| 4-7 | Four user vec4 attributes |
| 8-11 | Per-instance model matrix |
| 12, 13 | Per-instance tint and data vec4 |

Standard uniforms include vp, eye, time, cameraRight, cameraUp, lightVP and sun. Custom uniforms support float, vec2, vec3, vec4 and mat4. Bind up to six named 2D textures. Built-in names are baseMap, aoMap, emissiveMap, normalMap, metalRoughMap and decalMap. Units 6 and 7 serve environment and shadow maps. Unit 8 serves planarMap when hasPlanar is true. Custom vertex stages that cast shadows must output UV and C matching shadow.frag and use vp for projected positions. Custom fragment stages implement their own fog, lighting and shadow sampling.

Directional shadows use texel-snapped orthographic projection, depth bias, normal offset and 3 x 3 PCF. Set center and span to cover relevant receivers and casters. `normal_bias` is in world units: where walls take the sun at a flat angle, start with about 3 texels of the map (`3. * span / resolution`, 0.3 for a span of 105 at 1024) for clean walls. Hemisphere illumination uses sky_light and ground_light. Fog blends over specified distance range.

## Diagnostics

Set `WORLD_GL_CHECK=1` for GL error checks. Stats report CPU submission time, visible and culled meshes, draws, main triangles and dynamic upload bytes. GPU execution time is not measured.

Run `cargo test --release -p drawnui-add3d` for unit and integration tests. Native example requires workspace sample font. Windows backend uses glow with DrawnUI's GL function loader. WebGL2 uses Emscripten GL entry points with same texture handoff. Android Vulkan is available on add3d-alpha. Metal integration is separate.

## Sun and mirrors

Coast defaults to clear sun. Haze starts 24 m from camera with density 0.00082 at sea level. Optional morning preset lowers sun and adds warm haze starting at 9 m with density 0.0036. Both presets share sun direction with baked car environment. Desktop uses up to 6 shadow comparisons per eligible fragment within 64 m. Mobile preset keeps analytic fog and skips shaft sampling. Fog fades inside tunnel. Near exit, fog start advances to portal so outdoor scenery stays hazy through opening.

Under original noon lighting, terrain and foliage haze rises from 0% at 75 m to 39% at 515 m. Solar intensity is set to 85%. Sky disc, daylight halo, direct light, shadow camera, reflected water glints and HDR environment highlight share one sun direction. Environment map is baked during scene creation. Spruce tips sample filtered sky reflections and direct highlights. Distant tree cards approximate crown sheen. Dark green-tinted convex side mirrors sample environment and local tunnel lighting. They do not render another camera or show live traffic.

## Dynamic reflection probes

Use one local cubemap to reflect moving opaque objects, including objects outside main camera view. Available on World3D GL, WebGL2 and Android Vulkan. No CPU readback. In Coast use B to toggle probes and J to toggle screen reflections independently.

```rust
use drawnui_add3d::world::{MaterialId, NodeId, ReflectionProbe, Vec3, World3D};

fn enable(world: &mut World3D, center: Vec3, paint: MaterialId,
          receiver: NodeId, subjects: &[NodeId]) -> Result<(), &'static str> {
    let mut probe = ReflectionProbe::new(center, 12.0, 64, 2)?;
    for &root in subjects {
        probe.include(root);
    }
    probe.exclude(receiver);
    world.material_mut(paint).set_probe_strength(0.85);
    world.set_reflection_probe(Some(probe));
    Ok(())
}
```

Give receiver its own metallic-roughness material with positive reflectivity. Included subtrees supply depth-tested opaque geometry. Exclusions override included ancestors. Include occluders explicitly. Uncovered rays keep existing environment lighting. Standard fragment shader handles both paint and clear coat. GL texture unit 9 is reserved for dynamic cube during receiver pass.

Move capture with `world.reflection_probe_mut().unwrap().center = center;` while enabled. Replacing probe invalidates all faces. Use `probe.invalidate()` after discontinuous scene changes and `world.set_reflection_probe(None)` to release capture resources on next render.

Choose power-of-2 face size from 16 through 512 pixels and budget of 1–6 faces per frame. At 2 faces/frame, full refresh takes 3 frames. Lower budgets can show outdated reflections during fast movement. Empty selections skip GPU capture. Inspect `Stats::probe_faces` and `Stats::probe_batches` alongside frame time at fixed resolution.

One shared viewpoint uses approximate spherical parallax correction. This cannot provide exact reflections for multiple receivers or mirror-accurate glass. Transparent geometry is omitted.

## Height fog and sun shafts

`World3D::atmosphere` defaults to `None`, preserving existing `fog`. Enable height-dependent aerial perspective in linear RGB with no additional render pass.

```rust
use drawnui_add3d::world::{Atmosphere, Vec3};
world.atmosphere = Some(Atmosphere {
    density: 0.002,
    base_height: 0.0,
    height_falloff: 0.018,
    start: 8.0,
    color: Vec3::new(0.34, 0.46, 0.62),
    sun_color: Vec3::new(0.6, 0.4, 0.22),
    sun_power: 12.0,
    shaft_strength: 0.4,
    shaft_samples: 4,
    shaft_distance: 60.0,
    ..Default::default()
});
```

Density is extinction per world unit at base height. Falloff controls how fast density drops with elevation. Zero falloff gives homogeneous air. Start skips near geometry. Higher sun power narrows directional haze. Fade `strength` from 1 to 0 for interiors. At 0, air clears and legacy fog stays suppressed. Set `world.atmosphere = None` to restore previous fog.

Shafts approximate single scattering along view rays, using existing directional shadow map. Budget is 0–12 comparisons per eligible fragment up to shaft distance from eye. Shafts skip when strength, shaft strength or sample count is zero, shadow map is absent, or during dynamic cubemap capture. Haze still works without shadows. Surfaces can opt out of receiving shadows and still show illuminated air. Check shadow coverage, frame times and resolution on target devices before raising budget.

Custom fragment stages can place `//!include world/atmosphere.glsl` on its own line before main. If stage already declares shadowMap, shadowSettings and lightVP, define `WORLD_AIR_SHADOW_INPUTS` before marker. Apply once in linear RGB before output encoding. Use normalized sun direction toward light and finite world position, including for sky.

```glsl
if (airControl.x > 0.0) rgb = worldAtmosphere(rgb, eye, P, sun);
// Otherwise retain existing custom fog here.
```

Built-in standard.frag already applies helper. Keep atmospheric calculations in world/atmosphere.sksl. WebGL2 tested. Offline shader translation alone does not establish device support.

## Far view: big surfaces in stretches (also C# `AddStretches`)

Terrain, a road or long walls in one mesh are drawn whole even when a corner of them is in view, with every triangle however far away. `add_stretches` cuts such a surface into stretches of ground. Stretches out of sight are skipped, and the far ones show a simple version that keeps the outline. Points two stretches share stay in place, so a simple stretch meets a full one without a gap.

```rust
let hills = world.add_stretches(None, terrain_mesh, grass, Mat4::IDENTITY, Stretches3D {
    size: 128.,                     // side of one stretch on the ground
    far: 180.,                      // from the camera to its nearest point
    error: 1.1,                     // how far the simple one may leave the true surface
    far_material: Some(far_grass),  // optional: one that reads fewer pictures
});

// A quality setting moves the distance later. Infinity keeps every stretch full.
for &id in &hills {
    world.node(id).set_distant_range(far * 0.95, far);
}
```

Call it while loading: the simple versions are made in the call. The surface must not bend later (no skeleton, no changes to its mesh), its nodes can move. Choose `error` so that it stays near one pixel at `far`: about `far * 2 * tan(field_of_view / 2) / picture_height`. More is fine for rough rock, less for straight edges next to the road. `size: f32::INFINITY` keeps a small thing, an island or a stand, in one stretch. For brightness or color per vertex pass a `Geometry` made with `Geometry::from(mesh)` and `edit`.

For a single object with a far version of your own, use `Node::set_distant_lod`.

## Seeded scatter and cutout mipmaps

Place scenery once during scene setup. Coordinates and spacing use world units on XZ plane. Example excludes central road strip.

```rust
let field = Scatter2D::new(42, [-100., -50.], [100., 50.], 2.5)?;
let points = field.generate(2000, |p| p.x.abs() > 6.);
for p in points {
    let yaw = p.random(0) * std::f32::consts::TAU;
    let scale = 0.85 + 0.3 * p.random(1);
    // Apply yaw and scale to instance at (p.x, terrain_height, p.z).
}
```

Attempt count bounds work. Accepted count depends on spacing and terrain filter. Zero spacing disables separation. Candidate index and random channels stay deterministic for fixed seed. Transform channels return values in [0, 1). Each generate call checks spacing within its own batch.

```rust
let leaves = Texture::decode_with_alpha(color_jpg, mask_jpg, false)
    .ok_or("Invalid images or mismatched dimensions")?
    .with_alpha_coverage(0.39);
```

Mask red channel supplies straight alpha. Match coverage cutoff to shader discard threshold (greater than 0 and at most 1). Use only for alpha-tested surfaces. For existing RGBA textures call with_alpha_coverage directly. GL/WebGL2 and Android Vulkan build lower levels on CPU during upload and regeneration, weighting RGB by alpha and targeting base coverage rounded to whole texels. Smallest levels can lose sparse detail. Prefer static textures. Default textures retain normal mip generation.

## Masked wet surfaces

Rust World3D development. Use MetallicRoughness, bind wearMap with existing RGB wear and straight alpha (0 dry, 1 wet). Set wearRepeat via Uniform::Vec2. Supply raw RGBA or Texture::decode_with_alpha. Keep dry RGB intact even at alpha zero. No extra map in main pass.

```rust
road.set_wetness(Some((1.0, 0.12, 0.32, 0.85)));
road.screen_reflection = 0.72;
```

Values control strength, wet roughness, fractional darkening and detail normal flattening. Each clamps to 0..1. Wet areas reflect configured environment with stronger Fresnel response. Optional ScreenReflections on GL/WebGL2 uses same mask to scale hit strength and blur, skipping rays on dry texels. Receiver redraw samples wearMap on unit 2. None, nonfinite input or zero strength restores legacy shading and unmasked SSR. Set screen_reflection to zero to turn off SSR too. No gameplay or weather simulation included.

### Normal-driven SSR and soft shadow boundaries

Rust World3D development, GL/WebGL2 reflections. Use screen_normal_strength (default 1, clamped to 2, zero disables normal distortion) on opaque receiver with normalMap. SSR reuses detailParams.xy tiling when detailMap is present. Wet mask and flattening reduce distortion in pools. Unit 3 in receiver redraw samples normals. Dry masked pixels skip tracing. Depth hits near silhouettes fade when residual exceeds refined ray interval. Hidden geometry cannot be recovered from screen color.

Standard materials and volumetric shafts use world/shadow_edge.sksl across outer 8% of each shadow volume axis. No extra PCF taps or shadow cascades. Fade restores unshadowed direct light or analytic haze at boundaries. Use baked shade for permanent cover.

### Surface material hook

Rust World3D development. Define `MATERIAL_SURFACE` and supply this adapter before `standard.frag`. Keep reusable shading math in shared SkSL.

```glsl
void materialSurface(vec3 pos, vec2 uv, vec4 attrib, vec4 instance,
                     inout vec3 albedo, inout vec3 normal, inout vec3 coat);
```

Runs after decals, alpha test and normal mapping, before lighting. Inputs are world position, surface UV, vertex attribute A and instance data D. Modify linear RGB and return normalized world-space base and clear-coat normals. Preserve coat when only underlying surface changes. Alpha, depth, shadow-only and SSR receiver passes are unchanged. Omitting define removes call at compile time.

### Selective planar reflections (Rust World3D, web-seo development)

GL/WebGL2 only. Enable perspective SSR, set receiver material screen_reflection above 0 and planar_receiver = true. Create PlanarReflection::new(world_y, divisor) with finite height and divisor 1..=4, call include(root) for each opaque subtree and world.set_planar_reflection(Some(plane)). Change selection via world.planar_reflection_mut(), clear() and include(). Disable with None. Independent of mirror_y and material.reflected. Keep camera above horizontal plane.

GL and WebGL2 retain 1 planar color/depth target while both SSR and planar reflection remain configured, even when no receiver is visible. Capture clears it before reuse and replaces it if dimensions change. Disable either feature to release it on next render. At 1536 x 864 with divisor 2, RGBA8 and 24-bit depth stored in 32 bits use about 2.53 MiB together.

Give a detailed node a lighter version for this capture with `world.node(id).set_planar_mesh(Some((mesh, material)))`. Its picture there is small and blurred by roughness, so fewer triangles look the same, and main view keeps full mesh. Both meshes share one local origin. `None` restores mesh camera sees. Skinned nodes ignore it.

Divisor 2 uses quarter pixel count for capture. Stats.planar_batches includes mirrored geometry and depth-tested exclusion redraw into copied alpha. Selected opaque meshes need depth writes and tests, no billboards, no receiver feedback. Exclusion uses standard vertex positions, so custom deformation and cutouts may leave edge errors. Unselected objects do not occlude capture. Unit 4 in SSR pass supplies mirror. Wetness, Fresnel, normal distortion and roughness affect composition. Screen rays skip mirror hits, reject selected silhouettes elsewhere and retain original shading on misses. Android Vulkan uses separate capture and exclusion targets.

## Local lighting and visible glow (Rust World3D, web-seo development)

Point lighting and visible lamp halos have independent budgets. Example uses world units, linear RGB, and Y up. Run once to create glow node, then update moving lights or tint as needed.

```rust
use drawnui_add3d::world::{Glow3D, NodeId, PointLight3D, Vec3, World3D};

fn install_lamp(world: &mut World3D) -> NodeId {
    let position = Vec3::new(0., 4., -6.);
    let color = Vec3::new(1., 0.74, 0.38);
    world.set_point_lights(&[PointLight3D {
        position, color, intensity: 1.4, radius: 12.,
    }]);
    world.add_glow(None, position, Glow3D {
        color, intensity: 0.7, size: 2., min_pixels: 16.,
        fade_start: 100., max_distance: 160.,
        direction: Vec3::ZERO, power: 1.,
    })
}
```

- `set_point_lights` replaces entire list. First 12 valid positive lights in caller order contribute to metallic-roughness shading, including custom compositions of `standard.frag`. Pass `&[]` to clear. Select and fade relevant sources in app. Transform parent-local sources to world space before submitting. Custom shaders that bypass standard lighting need their own integration.
- Weight is `intensity * max(0, 1 - distance² / radius²)²` times linear light color and direct diffuse/metallic GGX response. No point shadow map, inverse-square photometry, indirect bounce or spot cone. Work grows with active count and shaded fragments. Range rejection skips BRDF outside each sphere. Empty list skips all light loops.
- Each draw carries only the lights whose radius reaches its bounds, so scenes with many lamps shade mostly unlit draws without the light loop. Copies drawn in one call share the lights of all of them: give lamps along a road separate nodes per stretch rather than one long mesh. Nodes with `cull` off, custom vertex stages, billboards and fragments that read the light list themselves always get the whole list.
- `add_glow(Some(parent), local_position, style)` follows parent. Set `world.node(id).tint = color.extend(intensity)` or change `visible`. Keep node data reserved for directional response and pixel floor. Glow uses shared instanced additive quad with depth test, no depth write or shadow casting. No fullscreen bloom pass. Place center just outside opaque emitter.
- `size` sets full quad width before parent scale. `min_pixels` sets minimum full diameter in internal render pixels, before adaptive upscaling. Optional parent-local outward direction multiplies intensity by positive view cosine raised to `power`. Zero direction or zero power disables angular falloff. Independent smooth range fade starts at `fade_start` and ends at `max_distance`.
- Shared kernel in `src/world/lights.sksl`. Changing standard shader source requires regenerating offline packs. Model/Scene field-space lights use different axes and color conventions. C# World3DGl (Blazor WebGL2 verified locally) requires matching net-world build. SetPointLights(ReadOnlySpan<PointLight3D>) replaces up to 12 valid world-space lights in priority order. Use PointLight3D(position, linearRgb, intensity, radius) and SetPointLights([]) to clear. Point shading applies only to standard MetallicRoughness, including custom compositions. AddGlow(localPosition, new Glow3D(color), parent) returns independent glow handle. Omit parent for world space. SetGlowTints(first, tints) updates contiguous handles with Vector4(linearRgb, intensity). Zero intensity hides glow. Reuse arrays. See src/Shared/Samples/Isles/NavigationLights.cs. Rebuild bridge before use. Native OpenTK lighting runtime unverified.

## World3D post-processing and particles

Local GL / WebGL2 and Android Vulkan implementation. Rebuild matching net-world archive with BuildWorld.ps1 before publishing Blazor. Separate from SkiaModel3D / SkiaScene3D PostChain3D and Particles3D. Metal post-processing unverified here.

- Rust World3D.post_processing = Some(PostProcessing3D { bloom: 0.23, saturation: 1.1, ..Default::default() }). C# World3DGl.SetPostProcessing(new PostProcessing3D(Bloom: .23f, Saturation: 1.1f)). None / null or neutral values bypass processing. Threshold uses peak display channel in 0..1. Quarter-width and quarter-height bright pass, full-size composite after motion and before HUD. Display-referred RGBA8, no recovery of clipped HDR highlights. Exposure in stops, contrast and saturation neutral at 1, RGB balance neutral at white.
- BlurPixels (Rust blur_pixels) enables depth of field up to 16 render pixels. FocusDistance and FocusRange are eye-space world units. Depth comes from opaque geometry, reused from SSR when enabled. Translucent layers do not supply separate depth. 12-tap depth-aware gather is approximate. Avoid enabling by default on constrained GPUs. No CPU frame readback.
- Rust World3D.add_particles(parent, origin, ParticleSystem3D { ..Default::default() }) returns Result<NodeId, _>. C# World3DGl.AddParticles(origin, settings, parent) returns separate emitter index, outside Transforms. Supply 1..16384 particles, deterministic seed, spawn half-extent, velocity and random half-spread, acceleration, lifetime in seconds, start/end diameter in world units, aspect (height/width), display RGBA and optional additive blending. Local-space GPU trajectories repeat. Each visible emitter uses 1 indexed draw. Depth tested, no depth writes, particle sorting, collision or history. Moving parent moves existing particles too.
- Use set_particle_state / SetParticleState(handle, position, seconds, opacity) with simulation time. Negative time follows world clock. Zero opacity hides emitter. Create once in Build. SetTint(index, rgba) updates linear instance tint (Rust node.tint). SetEnvironmentLight(intensity, haze, sunHaze) after SetLighting scales reflections and colors active atmosphere (Rust environment_intensity, atmosphere.color and sun_color).
- See C# src/Shared/Samples/Isles/Conditions.cs for weather, time, bow spray and rain. Exercise paused toggles, portrait resize, MSAA and SSR off/on. Test GPU cost at fixed resolution. No publication or native device validation implied.

### Color look without a pass of its own

`World3D::set_color_look` grades colors while materials draw: exposure, contrast, saturation, white balance and an optional color table. For phones and any world with `post_processing` off.

```rust
world.set_color_look(Some(ColorLook3D {
    exposure: 0.35,
    contrast: 1.15,
    saturation: 1.2,
    balance: Vec3::new(1.06, 1., 0.92),
    ..Default::default()
}))?;
```

- The numbers mean the same as in `PostProcessing3D` and look the same.
- Colors are graded once. With a look set, its numbers take the place of the grading in `post_processing`; while a finishing pass runs (bloom, lens blur, volumetric fog) that pass applies them.
- It covers every material, app shaders with their own `out vec4` and `main` included, particles, reflections and `clear`.
- `table`: a texture with a strip of N tiles, N x N pixels each, red across a tile, green down, blue from tile to tile, applied last. 256 x 16 is quick to read and enough for most looks. PNG or raw RGBA.
- Shaders are built for a look. When it comes later in the game, set `ColorLook3D::default()` before warm-up; numbers then change freely, every frame if you like. The same goes for a table: start with one.
- `WorldFeatures3D::GRADING` switches it off without building anything.

### Picture particles: smoke, flames, dust

`ParticleSystem3D::sheet` draws pictures in place of soft round dots: one picture, or the frames of an animation on a sheet, first frame top left, row by row. Frames blend into each other over the life of a particle.

```rust
let image = world.texture(Texture::decode(&smoke_png, false).unwrap());
let smoke = world.add_particles(None, wheel, ParticleSystem3D {
    count: 100,
    velocity: Vec3::new(0., 0.45, 0.5),
    spread: Vec3::new(0.25, 0.2, 0.4),
    lifetime: 1.2,
    size: [0.3, 1.2],
    color: Vec4::new(0.86, 0.86, 0.9, 0.3),
    sheet: Some(ParticleSheet3D { rotation: PI, spin: 0.7, fade: [0.05, 0.6], ..ParticleSheet3D::new(image, 4, 4) }),
    ..Default::default()
})?;
```

- `color` multiplies the picture: a white or gray sheet with alpha becomes smoke, dust or, with `additive`, fire. Emitters can share one image.
- `frames` (0 = every cell), `loops` (times through the frames in one life), `random_start` (each particle begins at its own frame), `rotation` and `spin` (random, either way, radians), `fade` (shares of the life for fading in and out).
- Images with straight alpha: PNG or KTX2. Leave a few empty pixels around each frame.
- Cost follows the pixels covered, not the count: keep particles small near the camera.
- `depth_fade` softens the line where a picture meets the ground. It reads a copy of the depth, which screen reflections and object blur make anyway; without them the copy is an extra step for the whole picture. Leave it at 0 on phones.

#### Particles that stay behind, and light on them

```rust
let smoke = world.add_particles(Some(car), wheel, ParticleSystem3D {
    // ... as above
    world_space: true,
    lit: 1.,
    exposure: 1.,
    ..Default::default()
})?;
// Every frame: place, clock, how strong the smoke of this moment is.
world.set_particle_state(smoke, wheel, seconds, slip);
```

- `world_space`: particles stay where they were born while the emitter drives on. Births are spread evenly along the way between two frames, also at high speed. Position, rotation and the parents' transforms count at birth; `acceleration` runs along the world's axes.
- The opacity of `set_particle_state` is the strength of what is born now. At 0 the emitter stops, what is in the air lives on, and an emitter with nothing in the air costs no draw.
- Keep calling `set_particle_state` while the emitter is off: the emitter then knows its speed and tells a respawn from fast driving. A respawn leaves no line of smoke. A clock set back empties the air.
- `lit`: 0 to 1, how much of the scene's light the particles take, as soft balls: the sky (`set_sky`, or its two colors), the sun, brighter on its side, and the point and spot lights in reach. Worked out at the corners of each particle. Flames and sparks stay at 0.
- `exposure`: the same as `Material3D::exposure` of the ground, so smoke and road are toned alike.
- In the shadow of the sun (`World3D::shadow`) lit particles get darker: the shadow map is read at the corners of each particle. `receives_shadow = false` on the material of the emitter leaves them in the sun.

### Projected marks: dirt, cracks, paint, grime

A mark is a picture thrown like a slide onto surfaces that are already there. It follows curved ground exactly and lies only on the nodes you name: a mark on the road leaves the cars on it clean.

```rust
// With the scene: room for the marks of one material, 4000 triangles in all, one draw.
let mut material = Material3D { shading: Shading::MetallicRoughness, roughness: 0.8, exposure: 1., ..Default::default() };
material.textures.insert("baseMap".into(), picture);
let mut marks = world.marks(None, material, 4000);

// Any time later:
let crack = marks.place(&mut world, &Mark3D {
    position: point,           // middle of the box, on the surface
    direction: Vec3::NEG_Y,    // into the surface
    up: Vec3::NEG_Z,           // where the top of the picture points
    size: [2., 2.],
    depth: 1.,                 // reach along `direction`
    cell: [0.5, 0., 0.5, 0.5], // a part of the picture: many kinds of marks on one
    ..Default::default()
}, &[road])?;
marks.set_opacity(&mut world, crack, 0.5);
marks.remove(&mut world, crack);
```

- Straight alpha, with a transparent edge around each picture or cell. `color` multiplies it; its alpha is the strength of the mark. A normalMap on the material works too.
- Dirt on a car: `world.marks(Some(body), ..)` and `place(.., &[body])`. The marks then travel with it.
- `place` cuts the triangles of the named nodes, and of everything under them, where they stand at that moment. Receivers are opaque meshes without a skeleton or a vertex shader of their own. Steep sides fade out from 60 to 80 degrees, so nothing is smeared down a wall.
- Newer marks lie on top. When the room is used up the oldest go, an eighth of the room at a time. A mark takes about as many triangles as the surface has under it, plus those cut at its edges: finer ground needs more room.
- No depth is read and no pass is added; one group is one draw. Marks take light, shadow and fog like any surface, and cast none.
- On a wet road, give the marks the `roughness`, `reflectivity` and `screen_reflection` of the road. Screen reflections then lie over paint and asphalt alike, and dirt on a car shows in its mirror image too.

### Ambient occlusion: soft shade in corners and under objects

```rust
world.ambient_occlusion = Some(AmbientOcclusion3D {
    radius: 0.6,    // how far a surface shades the ones around it, world units
    intensity: 1.,  // how dark, up to about 3
});
```

- It dims the light from all around only: the sky and ground colors, or the picture of `set_sky`. Sun, lamps, glow and reflections keep their full strength, so sunny ground stays as bright as it was.
- The opaque scene is drawn once more at half size, depth only, before the frame; three small passes work out and smooth the shade, and each material reads it while it draws. Glass, particles and marks give no shade.
- It sees what the camera sees: a wall hidden behind an edge gives none.
- It fades out where the radius is only a few pixels on screen, so open ground stays clean to the horizon.
- Measured in Full HD on an Intel Arc in a small street scene: about 0.65 ms without MSAA, about 1.6 ms with MSAA 4x. Meant for High and Ultra on desktop.
- Off, no shader and no pass is made for it, and the picture is the same to the pixel. Set it before the shaders warm up; `WorldFeatures3D` switches it at run time.
- OpenGL, WebGL2, Vulkan and Metal draw it, the same picture.

### HDR frame: lamps that shine, walls that stay white

```rust
world.hdr = true;
world.post_processing = Some(PostProcessing3D { bloom: 0.35, ..Default::default() });
```

- Light above white is kept, up to about nine times white, until the end of the frame. Bloom then comes from what is truly bright, in its own color, as a round glow; lens blur keeps a bright lamp bright; screen reflections, the planar mirror and the reflection cube (`ReflectionProbe`) show a lamp in its color; for water of your own see [Hide horizontal mirror during occlusion](#hide-horizontal-mirror-during-occlusion). The planar mirror and the cube keep light up to about seven times white, so a lamp far above that looks a little paler in them.
- Exposure works on light: two stops darker turns a white wall gray and leaves the lamp shining. The curve to screen colors runs once, at the end; contrast, saturation and the color table come after it.
- With no effect on, the picture is the one without HDR, to one step in 255 (with MSAA, edges between bright and dark differ a little).
- Exposure and balance other than their defaults give another picture than without HDR, because they now work on light. Tune them with HDR on.
- How bright a lamp is comes from its `emissive` color: values above 1 glow, 10 to 30 for lamps and headlights.
- A shader of your own keeps drawing as before: what it writes up to 1 stays as it is.
- Cost in Full HD on an Intel Arc with bloom on: about 0.2 to 0.3 ms without MSAA, 1.1 to 1.5 ms with MSAA 4x. It takes twice the memory for the frame. Meant for High and Ultra on desktop.
- Set it before the shaders warm up; `WorldFeatures3D` switches it at run time. OpenGL, WebGL2, Vulkan and Metal draw it. A graphics chip without float targets draws the scene without it.

### Near shadows: sharp by the car, still there far away

One shadow map over 200 m has texels of 10 cm. Two small ones in front of the camera make them a few millimeters.

```rust
world.shadow = Some(ShadowMap3D { resolution: 2048, span: 200., center, bias: 0.0004, normal_bias: 0.15 });
world.near_shadows = [13., 50.];
```

- The numbers are widths in world units, 0 = no map. Give the nearest one what stands right in front of the camera, a car or a person (10 to 15), and each next one about four times as much. A width that is not smaller than the sun's own map is left out.
- The near maps follow the camera by themselves and move by whole texels, so edges stay still while you drive. `shadow` stays the far map, placed by the app; keep the camera inside it.
- Each map fades into the next over its outer fifth, so there is no line where they meet. Shadows also start closer to what casts them, as the bias shrinks with the texels.
- Tall things far up toward the sun keep their shadow in every map.
- All maps have the resolution and the filter of the far one. A map whose casters, sun and place did not change is kept; while the camera moves the near ones are drawn every frame, with only the objects they reach.
- Cost in Full HD with MSAA 4x and maps of 2048 on an Intel Arc: about 1 to 1.5 ms with a still camera, 2.1 to 2.8 ms while it moves (105 shadow draws more). Meant for High and Ultra on desktop.
- Fog, light shafts and shaders of your own read the far map, as before. Set the widths before the shaders warm up; `WorldFeatures3D` switches them at run time. OpenGL, WebGL2, Vulkan and Metal draw them.

## Camera-relative object motion blur

World3D GL / WebGL2. Rust set_object_motion(root, true) selects opaque rigid subtree. Nearest marked ancestor supplies motion, so animated wheel rotation stays in existing material. C# World3DGl.SetObjectMotion(index, true) selects mesh instance by transform index. Rust shutter and C# SetShutter(seconds) set exposure, capped at elapsed frame duration. Zero disables blur. Call reset_motion_history() / ResetMotionHistory() on camera cuts, scene swaps and teleports. Set SkiaWorld3D.SimulationTime for paused or fixed-step scenes. Keep steady motion across frames. Invalid dt (<= 0.1 ms or >= 100 ms), large jumps, new roots and target resize suppress history.

Previous view-projection times previous root times inverse current root reprojects visible points. Depth-equal redraw on selected standard-vertex surfaces uses bounded 7 taps with depth rejection, before transparent overlays. No extra blur on custom vertices, transparent, offset or billboard materials. Uses SSR source where present, otherwise resolves opaque color and depth when needed. Does not extend silhouettes beyond current coverage. Unmarked scenery and heat haze retain existing motion pass. Mark moving objects separately from scenery. Inspect draw cost on target hardware. Regenerate offline shader packs for changed standard shaders. Android Vulkan compares against replayed depth. Metal object blur unverified here.

## Volumetric fog in World3D

GL/WebGL2, perspective camera. Rebuild matching net-world bridge. Defaults off. Rust example

```rust
world.volumetric_fog = Some(VolumetricFog3D {
    density: 0.036, base_height: 0.42, height_falloff: 0.39,
    start: 6., distance: 135., steps: 16, divisor: 2,
    offset: Vec3::new(0., 0., -distance_travelled),
    ..Default::default()
});
```

C# example

```csharp
world.SetVolumetricFog(new VolumetricFog3D(
    Density: .036f, BaseHeight: .42f, HeightFalloff: .39f,
    Start: 6, Distance: 135, Steps: 16, Divisor: 2,
    Offset: new Vector3(0, 0, -distanceTravelled)));
```

- Set None / null to disable. Independent of Atmosphere / SetLighting analytical haze. Reduce baseline density to avoid double extinction. No automatic fade for interiors. Animate strength from 1 to 0 or clip start and distance. Distance is absolute cap from eye. No tail beyond cap. Steps clamp to 4–32. Divisor 2 halves each dimension. Larger divisors cost less detail.
- Density falls exponentially above base height. Moving 3D noise samples world position + offset − wind × world time. Scale is cell size in world units. Variation 0 gives uniform horizontal density. Supply offset only for floating origins or scrolling scenery. Bind simulation time (C# SkiaWorld3D.SimulationTime) so pause stops drift.
- Color and SunColor use linear RGB. Set LightScatter to 0 to skip local lights. Up to 12 registered World3D points contribute approximate in-scattering over visible ray chords. Glow sprites alone do not illuminate air. No volumetric shadow map or multiple scattering.
- Reduced RGBA8 volume integrates to nearest opaque depth using SSR depth if available. Composite with depth-aware upsampling after motion and before final grade. Applies to custom materials and translucent layers using underlying opaque depth, leaves HUD untouched. Thin edges can lose detail. Disable for orthographic cameras. Android Vulkan uses shared volume shaders. Keep analytical fallback on unverified hosts.

## World3D rain

Rust World3D.add_rain(center, Rain3D::default()) returns Result<NodeId, _>. C# World3DGl.AddRain(center, new Rain3D()) returns a rain handle independent of Transforms. Update with set_rain_state / SetRainState(handle, center, seconds, intensity, scroll, speed). Create once. Intensity zero hides emitter. Use simulation time, accumulated scene displacement toward +Z and corresponding speed. Stationary scenes use zeros for scroll and speed.

1 indexed draw per visible field. Wind uses XZ world units/second. Shutter controls streak duration in seconds. HalfWidth and HalfDepth bound footprint. Count includes descending and landing phases, 1–16384. Set RippleRadius to 0 to disable splashes and rings. Shader uses horizontal impact plane at center.Y and ordinary depth testing, without collision detection on arbitrary surfaces. Scope verified in Blazor WebGL2 only. See Isles/Conditions.cs. Rebuild matching net-world archive before testing.

## Preparing World3D shaders behind a splash screen

Use on GL/WebGL2 or Android Vulkan. Configure nodes, custom materials, LODs, lights, shadows, probes and optional effects before requesting preparation. Keep scene mounted, sized and drawing underneath splash. For Rust, call `world.warm_up_shaders()` before mounting SkiaWorld3D. During preparation, animation receives zero delta. Read `world.shader_warmup()` for `Option<Result<ShaderWarmup, String>>` with ready, total, complete and parallel flags. Handle failures explicitly. `cancel_shader_warmup()` abandons remaining work on next paint. Manual requests on already mounted fixed scenes require scheduling redraws.

In C#, request `Task<WorldShaderWarmup> task = view.WarmUpAsync(progress, token);` on UI thread before first paint. Keep UI thread free while awaiting it. Concurrent callers share first request. Read Ready, Total, Parallel and Complete. For custom GL hosts call World3DGl.PollShaderWarmup(screenReflections) once per paint until Complete, then Render. CancelShaderWarmup releases pending links on owning context. Rebuild matching native or Wasm archive for new ABI. Existing model and scene PrepareShaders API has separate caches.

Check first actual composed frame before dismissing splash. Shader progress covers World3D programs only. Textures, buffers, driver work on first draw, Skia compositing and later material or effect changes can still cost time. Parallel extension permits deferred status checks, with up to 4 successful finalizations per paint. Without it each paint can block on 1 link. Keep completed programs in same renderer and context. For Vulkan see Android section below. See ChristmasBlazor for C# integration.

## World3D Windows host coverage (development, 2026-12-20)

Use SkiaWorld3D in an accelerated canvas. Set HorizontalOptions and VerticalOptions to LayoutOptions.Fill or give explicit dimensions. Assign Build, Frame and Camera. Call WarmUpAsync while mounted and painting. WPF and MAUI Windows use host ANGLE ES 3 via dui_world_create_angle_v1. OpenTK Windows uses desktop WGL via dui_world_create_v1. Never create another GL context. Both require matching net-world bridge. Pack with -p:Add3DWorldWinX64=<absolute path to drawnui_add3d.dll> for Windows x64. Ordinary builds do not bundle it automatically. Blazor and standalone Wasm need matching Emscripten archive linked in app. Android MAUI Vulkan requires separate arm64 bridge below. Apple hosts are being integrated separately. Existing model and scene controls have separate backend support.

WPF .NET 10 accelerated control passed frame, warm-up, resize and GPU readback smoke on Windows x64. MAUI Windows compiled only. On MAUI Windows, Frame is World3D callback and hides VisualElement.Frame. Confirm native runtime loading before claiming package support.

## Apple Metal

World3D uses the Model/Scene Metal context on the Skia device and command queue. Each world owns its mesh buffers, material textures, shader programs, pipelines, and render targets. A GPU epoch change invalidates the world cache. Command buffers retain submitted resources, and the context keeps resolved images alive through Skia frame completion. Only diagnostic JPEG capture waits for GPU readback.

Both native Rust and the .NET bridge expand the shared World3D shader sources before translation through Naga. Metal schedules shadow maps, global and selective mirrors, local cubemap probes, MSAA, screen-space reflections, object and camera motion blur, heat haze, volumetric fog, bloom, focus blur and color grading. Camera-depth replay uses an R32Float color attachment with a separate depth buffer. It preserves standard alpha cutouts. Custom fragment discard can differ from the main pass.

Configure materials, LOD templates and effects before calling `warm_up_shaders()` or `PollShaderWarmup`. Metal builds the scene's pipeline variants synchronously, including distant geometry and the requested sample count. Progress counts distinct shader programs. Changing effects or sample count can require new pipelines. The Metal regression `combined_effects_use_warmed_pipelines` checks three frames against the pipeline count after warmup.

With the `net-world` feature, create a host on the render thread with `dui_world_create_metal_v1`. Pass the device and queue that back the canvas. The host retains both. The pointer returned by `dui_world_frame_metal_v1` is a borrowed RGBA8 Metal texture with bottom-left origin. Submit Skia work before rendering again or disposing the host. The scene mutation, statistics, and disposal functions are shared with the GL bridge.

### Android Vulkan distance fades · local add3d-alpha

World3D prepares constant-alpha pipelines for opaque nodes with finite distance fades, including distant LOD materials, during first main pass. Set fade ranges and register LOD geometry before first draw. Transparent and additive materials use tint alpha instead. First submission saves Vulkan pipeline cache for later launches when app cache is writable. Startup can take longer. Changes to materials, samples or render passes can still compile during motion. Without explicit warm-up, creation remains synchronous.

### Android Vulkan warm-up and MAUI · local add3d-alpha

Use same Rust warm_up_shaders() or C# WarmUpAsync() before first draw. Vulkan walks current visible batches and selected passes, deduplicates pipeline states and creates them on 1 worker. Parallel means concurrent with render thread. It does not mean parallel Vulkan pipeline creation across multiple workers. Initial device setup, resource uploads and pass enumeration run on render thread. Keep drawing under splash and keep camera and effects stable. Cancellation and disposal can wait for current pipeline call. Future state, MSAA, LOD or pass changes may require additional work.

Build from Rust root with Android NDK, cargo-ndk, aarch64-linux-android and matching Skia archive. Run ./dev/net-world-android.ps1 and pass printed -p:Add3DWorldAndroidArm64=... to dotnet build of MAUI app. Script supplies standalone entry stub needed by android-activity. Never set drawnui_maui_bridge for Rust apps. This is arm64 only and requires Android API 26+. No bundled binary.

Enable UseVulkan and accelerated Canvas. SkiaWorld3D borrows device, queue and family from SkiaVulkanTextureView. World3DGl wraps resolved RGBA8 directly as SKImage. Raw hosts should poll PollShaderWarmup(width,height,camera,transforms,seconds,msaa,screenReflections) with actual frame parameters on owning thread. Dispose before owner teardown. Resize can wait for queue idle. Existing GL and Vulkan effects coverage differs. SetLighting now scales depth and normal bias with shadow texel size in net-world bridge. Keep span tight around receivers to limit edge displacement.

**Vulkan capability limits on add3d-alpha.** A compiled World3DGl method does not guarantee Vulkan pass execution. Android now schedules shadow, mirror, main, camera motion, heat haze, object blur, dynamic probes, SSR and selective planar passes. GL and WebGL2 use separate pass scheduling. Verify each effect with fixed camera and output comparisons.

Android Vulkan development update. World3D.post_processing and volumetric_fog use same finish and volume shader sources and uniforms as GL. C# World3DGl.SetPostProcessing and SetVolumetricFog use existing bindings. Verified grading, bloom, focus blur, fog, combination with MSAA on/off and reset in MAUI .NET 10 on BV8800. Bloom uses quarter-size target. Fog and focus blur replay visible depth writers into single-sampled D16. Replay covers standard alpha cutoff but custom fragment discard and polygon offsets can differ. Avoid enabling extra passes without measuring frame time.

On Android Vulkan development builds set ScreenReflections on SkiaWorld3D and reflection on World3DGl.Add. Use SetReceiver(index,true) plus SetPlane for selective planar reflections. For local cubemap call SetSurface(index,reflection:1), SetReceiver(index,false,probe:1), and SetProbe with explicit subject indices. Use SetObjectMotion and SetShutter for opaque standard-vertex objects. ResetMotionHistory on cuts. Camera-depth replay and scratch targets cost bandwidth. D16 precision and custom fragment discard can differ from GL. Probe copies and mipmaps only scheduled faces. Replacing or moving probe abruptly invalidates others. Verified BV8800 MAUI .NET 10, development bridge only.

World3DGl.SetDistantLod(index, template, near, far) exposes Rust Node::set_distant_lod on add3d-alpha. Register both with Add, hide dedicated template using SetVisible(template,false) and keep its transform slot. Supply same local origin. Target uses template base mesh and material at camera distance >= far, keeps that choice until distance < near, and keeps its own transform. ClearDistantLod(index) restores base geometry. Use matching net-world bridge with dui_world_lod_v1 and dui_world_visible_v1. Rebuild native or Wasm bridge before calling. Metal uses the same LOD and visibility exports.

World3D Wasm package opt-in on add3d-alpha. Build matching Rust bridge with IslesBlazor/BuildWorld.ps1. Pack DrawnUi.Blazor.Add3d or DrawnUi.Web.Add3d with -p:Add3DWorldWasm=<absolute path to prepared drawnui_add3d.a>. In net10.0 browser executable referencing that package, set `<Add3DEnableWorld>true</Add3DEnableWorld>` and install wasm-tools. Package imports native archive and WebGL2 flags through buildTransitive. Do not also supply NativeFileReference for same archive. Model/Scene users do not need to opt in. Source projects and packages built without archive still require manual linking. Local Alpha only.

Windows packaging on add3d-alpha. Supply -p:Add3DWorldWinX64 and -p:Add3DWorldWinArm64 with absolute paths to matching net-world DLLs for corresponding NuGet runtime folders. ARM64 cross-build and 30 World3D exports verified. WPF and OpenTK package contents checked for both architectures. Runtime verified on Windows x64 only. Blazor and standalone Wasm package-only Isles ran in Chrome with Add3DEnableWorld. Standalone game host should call StartLoop after first draw.

Add3D Alpha branch only. C# World3DGl.PollShaderWarmup(width, height, camera, transforms, seconds, msaa, screenReflections) works on Apple Metal, Android Vulkan, Windows GL and browser WebGL2. Supply 1 matrix per copy. Vulkan uses frame visibility. GL prepares scene programs without filtering by camera, pose or MSAA. Prefer SkiaWorld3D.WarmUpAsync before first paint. Metal prepares scene variants synchronously, using the requested MSAA setting and including distant geometry.

### Horizontal mirror traversal

Set `World3D::mirror_y` below camera to enable horizontal reflection. Main view, shadow casters and reflected view share node traversal, world transforms and camera LOD. Mirror tests its own frustum and sorts only reflected opaque materials. An object outside main view can still appear in mirror. Separate selective planar reflection for SSR retains its own subtree selection. Reducing traversal cost does not reduce reflected draw calls.

GL and WebGL2 prepare frame-sized resources before shadow and scene draws. This keeps framebuffer validation from draining earlier passes in same frame during adaptive resize. Single-sample framebuffers are checked after depth attachment. MSAA still checks both resolve and multisample framebuffers. Profile resize callbacks separately from steady-state GPU time. No change to render scale, shader taps, sample count or effect quality.

## World3D mesh hierarchy (Alpha)

Register parent first. In Rust use `world.set_parent(child, Some(root))` or pass parent to `add`. Detach with `world.set_parent(child, None)`. Invalid edges return false. In C# call `world.SetParent(child, root)` during Build or on render thread and `world.SetParent(child, null)` to detach. Invalid indices, self-parenting and later parents throw ArgumentOutOfRangeException. Supply one transform per copy. Child retains its local matrix on attachment and detachment, so world pose may change. Parent visibility propagates to descendants. Hierarchy changes reset object motion history. Isles uses first hull panel as parent. Empty groups remain Rust-only. Rebuild matching bridge with `dui_world_parent_v1`.

## World3D effect switches

Local Alpha. Set exclusions before shader warm-up or between frames. Default `None` leaves every configured effect alone. Assigning new mask replaces previous exclusions. Reset restores authored settings without rebuilding scene. Use matching bridge exporting `dui_world_disabled_features_v1`.

```csharp
// Hosted SkiaWorld3D. For direct World3DGl use same property on render thread.
view.DisabledFeatures = WorldFeatures3D.Probes | WorldFeatures3D.Bloom;
view.DisabledFeatures = WorldFeatures3D.All;  // includes horizontal mirror
view.DisabledFeatures = WorldFeatures3D.None;
```

```rust
use drawnui_add3d::world::WorldFeatures3D as F;
world.set_disabled_features(F::PROBES | F::BLOOM);
world.set_disabled_features(F::ALL);
world.set_disabled_features(F::NONE);
```

| Rust | C# | Scope |
|---|---|---|
| `ATMOSPHERE` | `Atmosphere` | Analytical air including shafts. Configured legacy fog remains available. |
| `SHAFTS` | `Shafts` | Analytical shadow taps only. Keeps height haze. |
| `VOLUMETRIC_FOG` | `VolumetricFog` | Camera volume pass independent of analytical air. |
| `CLEARCOAT` | `Clearcoat` | Physical top layer on standard materials. |
| `SSR` | `Ssr` | Screen reflections including dependent planar layer. |
| `PLANAR` | `Planar` | Selective planar capture only. Sea mirror remains available. |
| `PROBES` | `Probes` | Dynamic probe capture and sampling. Baked environment remains available. |
| `OBJECT_MOTION` | `ObjectMotion` | Moving object blur. Camera blur and heat haze remain available. |
| `POST_PROCESSING` | `PostProcessing` | Bloom, depth of field and grading together. Independent volumetric composite can still run. |
| `BLOOM` | `Bloom` | Bloom only. |
| `DEPTH_OF_FIELD` | `DepthOfField` | Lens focus blur only. |
| `GRADING` | `Grading` | Balance, exposure, contrast and saturation. |
| `POINT_LIGHTS` | `PointLights` | World point lights including volume scattering. |
| `GLOW` | `Glow` | Built-in glow billboards. |
| `PARTICLES` | `Particles` | Built-in particle emitters, excluding Rain3D. |
| `RAIN` | `Rain` | Rain3D drops and impacts. |
| `WETNESS` | `Wetness` | Built-in wear alpha response in standard and reflection passes. Does not remove surface textures. |
| `SMAA` | `Smaa` | SMAA edge antialiasing pass (when `world.smaa` / `Smaa` is on). MSAA unchanged. |
| `SEA_MIRROR` | `SeaMirror` | Horizontal mirror only. Selective planar, probes and screen reflections remain independent. |
| `AMBIENT_OCCLUSION` | `AmbientOcclusion` | Shade in corners and under objects. |
| `HDR` | `Hdr` | Light above white kept for bloom, lens blur and exposure. |
| `NEAR_SHADOWS` | `NearShadows` | Sharper shadow maps near the camera. The far map stays. |

Mask filters renderer work. App simulation, custom shader logic, handmade precipitation, LOD, visibility, shadows, camera settings and resolution remain app-controlled. Turning off wetness alone can still leave reflective receivers. For comparable measurements lock camera, traffic, time, internal dimensions and AA. Record frame times and pass counts. Enabling previously excluded effects may require shader compilation on first use.

### Hide horizontal mirror during occlusion

Apps decide when water is hidden. Configure height with Rust `world.mirror_y = Some(-4.5)` or C# `view.MirrorY = -4.5f`. Size of capture is picture size divided by Rust `world.mirror_divisor` or C# `view.MirrorDivisor`: 3 by default, 1 is sharpest, 10 gives soft blur for choppy water and costs less. Mark opaque materials using Rust `material.reflected = true` or C# `world.SetReflected(index)` during build. Instances sharing material share this choice. Capture supplies `planarMap` to custom water shaders. Standard materials do not automatically become water.

In an HDR frame `planarMap` holds colors after the tone curve, where a strong lamp is nearly white. `reflectedOver` mixes them over your water as light, so a neon sign keeps its color:

```glsl
#ifdef WORLD_HDR
//!include world/range.sksl
//!include world/reflected_light.sksl
#endif
// in main: `mirrored` from planarMap, `water` your color as shown on screen, `share` how much is mirrored
#ifdef WORLD_HDR
    if(share>0.)mirrored.rgb=reflectedOver(mirrored.rgb,water,share);
#endif
    outputColor=vec4(mix(water,mirrored.rgb,share),1.);
```

```csharp
// Keep other exclusions intact. Use SkiaWorld3D or direct World3DGl on render thread.
view.DisabledFeatures = hidden
    ? view.DisabledFeatures | WorldFeatures3D.SeaMirror
    : view.DisabledFeatures & ~WorldFeatures3D.SeaMirror;
```

```rust
// baseline excludes any other effects selected by app.
world.set_disabled_features(if hidden { baseline | F::SEA_MIRROR } else { baseline });
```

While excluded, renderer skips reflected collection and capture, sets `hasPlanar=0` and retains existing target while configured. Restoring at same size reuses storage. Resize or context loss can require allocation. Clear height with `None` or `null` to release on subsequent render. Check Rust `world.stats.get().reflection_batches` or C# `world.MirrorBatches` on render thread. Bit 18 is 262144. Historical mask 262143 leaves mirror enabled. Mask 524287 leaves ambient occlusion enabled. Mask 1048575 leaves the HDR frame enabled. Mask 2097151 leaves near shadow maps enabled. All 22 bits total 4194303. Requires matching bridge including `dui_world_mirror_v1`, `dui_world_reflected_v1` and `dui_world_mirror_batches_v1`.
