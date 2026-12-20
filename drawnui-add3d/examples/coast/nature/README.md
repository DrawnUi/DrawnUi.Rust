# Coast woodland assets

All source assets use [Poly Haven CC0 license](https://polyhaven.com/license). JPEGs are original 1K diffuse and opacity maps. World3D combines separate masks with color on load. Shadow and color passes use matching alpha cutoff.

| Source | Creator | Use |
|---|---|---|
| [Rock Moss Set 01](https://polyhaven.com/a/rock_moss_set_01) | Kless Gyzen | Meshes 0, 2 and 3 with shared diffuse map |
| [Fern 02](https://polyhaven.com/a/fern_02) | Rob Tuytel, Rico Cilliers | Mesh 2 with diffuse and alpha maps |
| [Tree Small 02](https://polyhaven.com/a/tree_small_02) | Rico Cilliers | Leaf diffuse and alpha maps on procedural branches |

Mesh numbers refer to zero-based indices in 1K glTF files. Keep primitive 0 in local coordinates. Simplify its triangle indices with meshoptimizer 0.25.0 `simplifyWithAttributes` using positions, UV weights [0.2, 0.2], maximum relative error 0.1 and targets of 660 triangles per rock and 180 per fern. Compact surviving vertices in order of first index use. Store little-endian u16 vertex count followed by signed i16 position XYZ, normal XYZ and UV per vertex, each scaled by 16384 and rounded. Append u16 triangle indices to end of file. See `woodland.rs` for decoder and placement.
