//! SkMesh draws on a CPU surface (the raster backend behind CPU bitmaps: ImageDoubleBuffered bakes,
//! the headless host, the browser's CPU mode), not only on the GPU.

use drawnui::skia::{
    Blender, Color, Data, Mesh, MeshSpecification, Paint, Rect, meshes, surfaces,
    mesh::{Attribute, Mode, Varying, attribute},
};

const VS: &str = "Varyings main(const Attributes a) { Varyings v; v.position = a.position; return v; }";
const FS: &str = "float2 main(const Varyings v, out half4 color) { color = half4(0.0, 1.0, 0.0, 1.0); return v.position; }";

#[test]
#[ignore = "needs drawnui-skia 0.153.8 (Skia drawnui-m153 caa0c216: SkMesh on raster surfaces); runs again with that Skia release"]
fn a_mesh_draws_on_a_cpu_surface() {
    let spec = MeshSpecification::make(&[Attribute::new(attribute::Type::Float2, 0, "position")], 8, &[] as &[Varying], VS, FS)
        .expect("mesh SkSL");
    // Two triangles covering the left half of a 100x100 surface.
    let quad: [f32; 12] = [0.0, 0.0, 50.0, 0.0, 0.0, 100.0, 50.0, 0.0, 50.0, 100.0, 0.0, 100.0];
    let bytes: Vec<u8> = quad.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let vertices = meshes::make_vertex_buffer(&bytes).expect("vertex buffer");
    let mesh = Mesh::make(spec, Mode::Triangles, vertices, 6, 0, Data::new_empty(), &[], Rect::from_wh(50.0, 100.0)).expect("mesh");
    let mut surface = surfaces::raster_n32_premul((100, 100)).expect("raster surface");
    surface.canvas().clear(Color::WHITE);
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    surface.canvas().draw_mesh(&mesh, None::<Blender>, &paint);
    let image = surface.image_snapshot();
    let pixmap = image.peek_pixels().expect("pixels");
    let (inside, outside) = (pixmap.get_color((25, 50)), pixmap.get_color((75, 50)));
    assert_eq!(inside, Color::GREEN, "the mesh paints");
    assert_eq!(outside, Color::WHITE, "outside the mesh stays clear");
}
