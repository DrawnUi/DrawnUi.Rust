# World3D for Windows and web

Use `SkiaWorld3D` for perspective scenes on Windows OpenGL 3.3 and WebGL2 via Emscripten. Existing `SkiaScene3D` still places animated models in 2D layout coordinates. Existing `SkiaModel3D` handles standalone glTF models. World3D consumes procedural or indexed meshes directly. It does not import glTF hierarchies or skeletal poses.

From DrawnUi.Rust repository root, run `cargo run --release -p drawnui-add3d --example coast`. Coast embeds fonts and shaders. Start in autopilot for visual review, with 15 opponents and one player car on closed 1,536 metre circuit. Terrain, railings and start stripe follow same centerline. Sky and lake share radiance function. Lake reflects sky, clouds and sunlight using animated surface normals. One mirrored pass at one third width and height captures selected scenery above lake plane. Traffic is excluded. Four ripple samples at different angles and scales follow varying currents in world space. Distant detail fades to limit shimmer.

## Terrain and trees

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

Minimap follows circuit centerline. Red dot tracks player progress. Gold segment marks 480 m mountain tunnel from 960 to 1,440 m. Gauge displays measured driving speed and estimates automatic gear and revs from speed bands. No drivetrain simulation.

Map strokes and timing panel backgrounds use reduced opacity. Gauge group is composited at 80% opacity. Circular speedometer uses custom vector numerals and simulated glass highlights based on track heading and tunnel lights. Top-center timing strip shows lap, position and current lap time. Tachometer needle tracks player engine tremor separately from displayed speed. Chassis follows engine phase with up to 2.65 mm vertical tremor. Exhaust tips and wing add independent motion. Inverse body transform keeps wheel hubs fixed relative to road. Rear wing vertex shader flexes blade and end plates around fixed supports at x = +/-0.61 m. Airflow contribution scales with speed squared. Vibration phase follows estimated revs and stays continuous during gear changes.

Tunnel lighting uses emissive strips, analytic falloff on lining and baked RGB light field for standard materials. Bind lightField and lightBounds (minimum X, minimum Z, inverse width, inverse depth). RGB 0.5 gives neutral lighting. Alpha controls daylight transmission for standard materials. Use 255 outdoors and 0 inside. Coast attenuates daylight over 12 m near portals. Between 1.8 and 5 m from each overhead fixture, indirect fill falls smoothly to 40% in linear floor lighting and 66% on display-space lining. Emissive strips retain full output. Outside field bounds texture clamps to neutral border. This modulates brightness separately from specular reflection. Paint, glass and painted wing use roadAmbient to attenuate sun under tunnel roof and approximate directional sky, grass, coast, amber stripe and overhead light bounce. This lookup uses track position, bank exposure and surface orientation, without dynamic global illumination. These surfaces also use track coordinates baked into second texture to trace view-dependent reflections against nearby overhead strips and amber wall bands. This local approximation follows road tangent, omits occlusion by traffic and fades to outdoor probe at both portals. Barrier posts use shared rounded steel geometry aligned to track heading, with local light probes and shadow attenuation. Raised side channels follow vault curvature with beveled housings, segmented inset diffusers and colored spill. Bright orange safety channels use short-range wall spill and reduced bounce on cars and barriers. Channels break around emergency stations. Two emergency stations sit 120 m and 360 m inside tunnel on opposite walls. Doors and phones are scenery only.

Terrain, tree silhouettes, stands and traffic use frustum visibility without blanket 265 m cutoff. Node.fade_start opts meshes into smooth distance fading. Rear lamp glows attenuate from 75 to 135 m through instance tint alpha. Flags and poles fade between 112 and 240 m, station fixtures between 85 and 205 m. Intermediate opacity uses back-to-front constant-alpha blending with depth testing, preserving destination motion depth. Extra batches only occur during transitions. Fade uses mesh center distance. Leave shadow range inside fade_start and avoid overlapping translucent geometry where possible.

Coast includes two anchored motor yachts with lofted decks and curved panoramic glazing, reflected hulls, white flags with one horizontal red stripe and white mast lights, plus two flocks of articulated gulls. Look right near start and approaching second grandstand. Road wear varies along entire lap with darkened edges and scattered repairs in wearMap. All 16 cars sample same patch coordinates at four tire positions. Repair input is scaled to 88% of patch height. Damped springs drive chassis height, pitch and roll with substeps of at most 1/240 s. Wheel hubs stay on flat road mesh. Set wearRepeat to scale UV and supply neutral RGB 128 for unworn areas.

Driving keys select rear camera unless Driver is active. Driver hides intersecting exterior canopy. All car paint and painted wings use reduced, less saturated sky and scenery reflections while retaining direct sun, HDR highlights and reflected tunnel lamps. Glass, mirrors, steel posts and chrome use separate response. Driver shows road over hood from 1.23 m eye height, follows vehicle heading and uses 66° vertical field of view. Rear and offset cameras ease toward steering direction by up to 54 cm, with aim moving 25% farther. Wide view stays fixed. Steering integrates yaw in world space. Road projection only tracks progress and lateral distance. Keyboard steering rises smoothly to 50% at 100 ms and 100% at 200 ms, then eases to 78% at 550 ms and holds steady. At 140 km/h peak yaw rate is about 45 degrees per second. Releasing returns steering to neutral within 100 ms. Reversing direction crosses neutral within 60 ms. Side scrapes reduce yaw gradually while preserving forward travel. Contacts use simulation steps no longer than 1/120 second. Arcade handling includes rail limits and simple car contact. Rivals and autopilot look ahead for slower vehicles and reserve passing space across three lanes. Two additional paths near edges allow passing stopped traffic between lanes. Lateral velocity depends on forward speed. Rivals vary cruise speed and brake for turns. Pseudorandom seeds stay fixed for repeatable comparisons. Control speed and line for overtakes. Autopilot starts at 39 m/s, previews curvature in two 30 m intervals and smoothly varies throttle. Traffic avoidance can override cruise. Press R for 119.83 m rolling approach. Timing begins at first crossing under DRAWNUI ADD3D bridge at 101.83 m, three metres beyond front grid box. Grid and map marker share this reference. Doors carry supplied purple DrawnUI wordmark. Checkered start bridge and rear bumpers carry red ADD and yellow 3D. Both car designs share one texture atlas. Slim red tachometer needle uses parallel edges, angle-dependent highlights and contact shade. Gear display uses muted teal LCD with original charcoal lettering. Best time counts complete manual laps only and lasts for current session. Mid-lap takeover starts best-time eligibility at next crossing. Lap clock tracks simulation time. Exponential filtering smooths frame intervals with 50 ms cap, so sustained stalls slow simulation. No physics engine, damage or race end.

## Road surface

Coast uses [Asphalt 05](https://polyhaven.com/a/asphalt_05) from Poly Haven under [CC0](https://polyhaven.com/license). Aggregate detail and matched normals repeat every four metres, independent of markings. Standard material samples green channel of detailMap as scalar detail. Set detailParams to UV repeat X and Y, gain and bias. With detailMap enabled, normalMap follows detail UV and motion. Base paint continues to use unscaled UV. White lines and staggered grid boxes use separate geometry. Five paired tire marks follow individual braking lines around bends.

## Motion and shadows

Material3D.uv_motion sets texture travel during exposure in UV units. Built-in shader uses seven weighted samples on base and normal maps, fading between 6 and 28 world units from camera. Zero disables effect. Coast uses 1/150 second exposure on asphalt.

World3D.heat_haze accepts two optional world-space HeatHaze segments. Screen-space refraction shares existing perspective motion pass, including when shutter is zero. This requires opaque scene output. Directional blur integrates seven refracted samples along projected flow, capped at 16 pixels. Coast sets flow_speed to 56% of car speed. Zero shutter or speed keeps heat shimmer sharp. Distortion follows projected segments without depth testing or volumetric simulation. Coast attaches both to player exhaust outlets, including mount vibration. Rolled metal rims use same environment and tunnel reflection probes as mirrors with neutral chrome vertex colors. Recesses use dark material. Exhaust meshes set attribute0.z to 1 for local reflection occlusion. Shadow visibility controls outdoor chrome fill. Tunnel light field controls indoor fill, while direct reflections from nearby lamps and amber rails stay visible. This approximates indirect occlusion without another camera or ray tracing.

Rear LED strips use independent tint and halo intensity per car. Normal running uses bright red and 66% halo. Brake input restores full LED color and halo immediately, including at rest. Autopilot and rivals use deceleration above 2.4 m/s² with 140 ms hold to avoid flicker. Headlights are independent.

Manual bumper contacts exchange longitudinal speed between player and rival with equal masses and 0.16 restitution. Correction applies to remaining part of simulation step. Closing speeds over 2 m/s trigger separate front or rear bursts of sparks and smoke. AI still brakes and seeks passing space.

Side contact against barriers and rivals triggers sparks from player contact solver. Short-lived additive quads use relative velocity for streak direction, gravity and road bounce. Pool holds up to 80 sparks. Emission depends on sliding and closing speed, with independent cooldown per side. Up to 36 smoke billboards trail contact. New puffs start pale, then darken over 0.75 s of continuous scraping. Gaps over 120 ms reset smoke color on that side.

World3D.shutter enables camera reprojection for opaque perspective scenes. Tag static materials with Material3D.scenery. Tagged surfaces encode clamped reciprocal eye depth in spare alpha. Custom shaders must implement same encoding as flag.frag. Final full-screen pass restores opaque output. Use only with fully opaque backgrounds. Coast uses 1/165 second shutter for flags, railings, foliage and stands. This approximates camera movement only. Fabric deforms separately. No per-object velocity pass for cloth or traffic. Wheels use measured travel and 0.367 m radius for rotation. Wheel shader integrates spoke appearance separately over shutter interval. Pause or Blur off disables blur. Outdoor directional shadows give way to soft instanced contact shadows under tunnel lights over 12 m at each portal. Contact footprints track wheel positions independently of chassis motion. Shadows off disables both. Changing shadow_ambient adjusts retained indirect illumination inside shadow.

## Web preview

With repository web prerequisites installed, run these commands from repository root.

```powershell
./drawnui-add3d/examples/coast/web.ps1 -Emsdk C:/Dev/Tools/emsdk
python -m http.server 47835 --bind 127.0.0.1 --directory target/coast-web
```

Open http://127.0.0.1:47835/ and refresh after rebuilding. Set SKIA_BINARIES_URL for local WebAssembly Skia archive if required. Custom shaders must use GLSL ES 3.00 compatible features. Renderer replaces initial #version 330 core directive and supplies precision declarations for web. Use GPU-enabled WebGL2. Native JPEG capture requires filesystem access.

## Current coverage

Coast demonstrates perspective camera and culling, hierarchical transforms, custom vertex and fragment stages, instance attributes, directional and hemisphere lighting, cubemap reflection, fog, billboards, instancing, partial buffer updates, MSAA, adjustable resolution and directional PCF shadows on both backends. One DrawnUI canvas hosts controls and 3D scene. Camera and lighting use shared Rust code.

### Adaptive resolution

New worlds default to `Quality3D::Desktop` on Windows and desktop browsers, or `Quality3D::Mobile` on Android and mobile browsers. Frame timing drives 3D resolution. DrawnUI controls keep host resolution.

| Profile | Target | Linear scale | MSAA | Shadow size |
| --- | --- | --- | --- | --- |
| Desktop | 60 FPS | 60–100% | On | 2048 |
| Mobile | 30 FPS | 55–80% | Off | 1024 |
| Full | Fixed | 100% | On | 2048 |

Mobile starts at 65% of a viewport capped at 1.8 million pixels. Its 520,000-pixel floor never exceeds viewport size. Targets guide scaling and do not cap FPS.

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
- Bounding spheres support frustum and optional distance culling. Set `node.cull = false` for unbounded vertex shader displacement. Shadow pass culls independently. Set `node.casts_shadow` and `material.receives_shadow` separately.
- `Mesh3D::from_indexed` takes positions, normals, UVs and triangle indices. Use `geometry(id).edit(range, ...)` for vertex updates and `set_draw_range` for index ranges. Edits grow bounds conservatively. Call `rebound()` to tighten after deformation.
- `Texture::rgba` takes tightly packed RGBA8. `texture_mut(id).update` uploads changed rectangle and regenerates mipmaps. Cubemap face order is +X, -X, +Y, -Y, +Z, -Z.
- IDs belong to one world. Reuse hidden objects for pools. Call `clear()` to release all scene resources and discard IDs. GPU caches are retained per world until clear, drop or context replacement. No individual asset eviction.

## Metallic and rough materials

Select `Shading::MetallicRoughness` for GGX highlights, Schlick Fresnel and hemisphere fill. Set `metallic` and `roughness` from 0 to 1. Optional `metalRoughMap` multiplies metallic by blue and roughness by green. `normalMap` uses tangent-space RGB with tangent frame derived from screen-space derivatives. Use nondegenerate UVs. `decalMap` blends straight-alpha ink over tinted paint without changing mesh opacity. To share texture atlases between instances, set `instance_uv` and assign node data as (offset U, offset V, scale U, scale V). Coast uses four numbered variants in one atlas.

Positive `exposure` applies ACES filmic approximation per material before fog. Zero leaves legacy output unchanged. Set `reflectivity` above zero and call `environment_hdr` with six faces of linear floating-point RGB. Upload uses scaled 8-bit channels and one peak multiplier, so large peaks reduce precision in shadows. Rough surfaces sample ordinary cubemap mip levels. Coast generates directional sky, sun and horizon radiance once. This provides view-dependent highlights without rendering scene into probe. No live reflection of nearby vehicles, GGX-prefiltered PMREM, HDR framebuffer or bloom.

## Shader contract

`World3D.scene_uniforms` supplies shared values to color passes. Material uniforms override shared values with matching names. Coast packs up to 16 nearby car poses and beam ranges into five matrices. Paired headlights follow steering and fade at tunnel portals. They illuminate road, lower walls and vehicles up to 31 m ahead. First car near beam center shortens both beams. For nearby headlights, shaft shader integrates scattered light across ten samples inside depth-tested bounds up to 11 m long. Both cones share one box per vehicle. Entry depth and nearest car determine visibility approximately. No per-light shadow maps or scene-wide fog pass.

GLSL 330 core supports either stage override on Material3D. See src/world/standard.vert and standard.frag. Renderer prefixes default fragment body with version directive. Coast prepends paint functions to this body for custom environment shading. Shared shader functions live in `examples/coast/shared/` with overrides in `shared/tuned/`. Original comparison shaders live in `examples/coast/bak/` and compile when `coast-sksl` is disabled. Web builds use `coast-tuned` unless invoked with `-LegacyShaders`. Built-in colors use linear values and output display RGB premultiplied by alpha. Texture uploads use RGBA8. Supply linear color data or decode in custom shaders. Use premultiplied output with Alpha and Additive modes.

| Locations | Input |
|---|---|
| 0, 1, 2, 3 | Position vec3, normal vec3, UV vec2, color vec4 |
| 4-7 | Four user vec4 attributes |
| 8-11 | Per-instance model matrix |
| 12, 13 | Per-instance tint and data vec4 |

Standard uniforms include vp, eye, time, cameraRight, cameraUp, lightVP and sun. Custom uniforms support float, vec2, vec3, vec4 and mat4. Bind up to six named 2D textures. Built-in names are baseMap, aoMap, emissiveMap, normalMap, metalRoughMap and decalMap. Units 6 and 7 serve environment and shadow maps. Unit 8 serves planarMap when hasPlanar is true. Custom vertex stages that cast shadows must output UV and C matching shadow.frag and use vp for projected positions. Custom fragment stages implement their own fog, lighting and shadow sampling.

Directional shadows use texel-snapped orthographic projection, depth bias, normal offset and 3 x 3 PCF. Set center and span to cover relevant receivers and casters. Hemisphere illumination uses sky_light and ground_light. Fog blends over specified distance range.

## Diagnostics

Set `COAST_TEST=1` to exercise full, reduced and restored targets, print frame statistics and exit after 252 updates. Set `WORLD_GL_CHECK=1` for GL error checks. Optional `COAST_CAPTURE` takes JPEG file path. Capture adds separate coast-ui.jpg and, during automated run, coast-wide.jpg. Use writable output directory. Timing excludes diagnostic captures. Stats report CPU submission time, visible and culled meshes, draws, main triangles and dynamic upload bytes. GPU execution time is not measured.

Run `cargo test --release -p drawnui-add3d` for unit and integration tests. Native example requires workspace sample font. Windows backend uses glow with DrawnUI's GL function loader. WebGL2 uses Emscripten GL entry points with same texture handoff. Vulkan and Metal world backends remain unimplemented.



## Sun and mirrors

Terrain and foliage haze rises from 0% at 75 m to 39% at 515 m. Solar intensity is set to 85%. Sky disc, daylight halo, direct light, shadow camera, reflected water glints and HDR environment highlight share one sun direction. Environment map is baked during scene creation. Spruce tips sample filtered sky reflections and direct highlights. Distant tree cards approximate crown sheen. Dark green-tinted convex side mirrors sample environment and local tunnel lighting. They do not render another camera or show live traffic.
