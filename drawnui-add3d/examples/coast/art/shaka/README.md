# Shaka headlight

Open `Shaka.blend` in Blender 4.5 LTS. Collections separate bumper reference, seal and housing, LED guide, main and auxiliary projectors, and clear cover. Cover opens in wireframe to expose internals. Bumper is for fit checks only. Scene units are metres displayed as millimetres. Keep lamp origin fixed.

From this folder, export after saving edits.

```sh
blender --background Shaka.blend --python-exit-code 1 --python export.py
```

Exporter evaluates modifiers and simplifies only runtime geometry. Material custom property `batch` selects graphite (0), reflective metal (1), emitter (2), clear cover (3) or excluded reference (4). For emitters, enable object custom property `low_beam` for night and tunnel projection. Other emitters stay on in daylight. Diffuse viewport colour supplies vertex tint. Use existing materials when adding parts. Object names determine deterministic section order. Rebuild Coast after generating `lamp.mesh`.

Coast mirrors assembly at load time. Inspect `?paintTest=61` for main close-up, 62 from grille, 63 from fender, 35 and 36 for normal viewing distance. Check `?paintTest=59` in motion. Traffic at distance retains filtered shader representation.

## Shaka wheel

Open `Wheel.blend` in Blender 4.5 LTS. Keep axle on X through origin, positive X outward. Edit 1 right wheel. Coast reuses geometry for all 4 corners on player car.

```sh
blender --background Wheel.blend --python-exit-code 1 --python export.py
```

Material property `batch` selects rubber (0), alloy (1), steel (2) or enamel (3). Collection prefix `05 |` keeps caliper and piston caps fixed during wheel rotation. Rotor belongs with rotating parts. Keep section UVs constant when changing finish lookup in `coupe.rs`. Rebuild Coast with generated `wheel.mesh`. Inspect `?paintTest=67` for clearance and spoke depth, 68 for side profile, 59 and 60 for moving finish shots.
