use super::*;

fn world() -> World3D {
    let mut c = Camera3D::perspective(60., 0.1, 100.);
    c.eye = Vec3::Z * 5.;
    World3D::new(c)
}
fn triangle() -> Vec<u8> {
    fixture(|_| {})
}
fn fixture(change: impl FnOnce(&mut drawnui::serde_json::Value)) -> Vec<u8> {
    let mut v = drawnui::serde_json::json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[1]}],"nodes":[{"name":"Face","mesh":0},{"name":"Pivot","children":[0],"translation":[0,0,1]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],"materials":[{"name":"Sand"}],"buffers":[{"byteLength":60}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,-1,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}]});
    change(&mut v);
    let mut json = drawnui::serde_json::to_vec(&v).unwrap();
    while json.len() % 4 != 0 {
        json.push(b' ')
    }
    let mut data = b"glTF".to_vec();
    for x in [
        2,
        28 + json.len() as u32 + 60,
        json.len() as u32,
        0x4e4f534a,
    ] {
        data.extend(x.to_le_bytes())
    }
    data.extend(json);
    data.extend(60u32.to_le_bytes());
    data.extend(0x004e4942u32.to_le_bytes());
    for f in [
        -1f32, -1., 0., 1., -1., 0., 0., 1., 0., 0., 0., 1., 0., 0.5, 1.,
    ] {
        data.extend(f.to_le_bytes())
    }
    data
}
#[test]
fn glb_hierarchy_uv_and_selection() {
    let mut w = world();
    let model = w.import_glb(&triangle()).unwrap();
    assert_eq!(model.parts.len(), 3);
    assert_eq!(model.parts[2].material.as_deref(), Some("Sand"));
    assert_eq!(model.parts[2].name, "Face");
    let pick = |w: &World3D| w.pick(0.5, 0.5, 1.).unwrap();
    let hit = pick(&w);
    assert_eq!(hit.node, model.parts[2].node);
    assert!((hit.point.z - 1.).abs() < 0.0001);
    assert_eq!(hit.uv, [0.5, 0.5]);
    assert!(w.pick(0.63, 0.36, 1.).is_none());
    let closer = w.import_glb(&triangle()).unwrap();
    w.node(closer.root).local =
        Mat4::from_scale_rotation_translation(Vec3::new(2., 1., 0.5), Quat::IDENTITY, Vec3::Z * 2.);
    assert_eq!(pick(&w).node, closer.parts[2].node);
    w.node(closer.root).visible = false;
    assert_eq!(pick(&w).node, hit.node);
    w.camera.ortho_height = Some(4.);
    assert_eq!(pick(&w).node, hit.node);
    w.visibility_distance = Some(3.);
    assert!(w.pick(0.5, 0.5, 1.).is_none());
}
#[test]
fn rejected_import_does_not_add_nodes() {
    let mut w = world();
    assert!(w.import_glb(b"glTF").is_err());
    assert!(w.import_static(&triangle(), 1, 2).is_err());
    assert!(w.nodes.is_empty() && w.meshes.is_empty() && w.materials.is_empty());
}
#[test]
fn pick_honors_lod_and_degenerate_transforms() {
    let mut w = world();
    let m = w.material(Material3D::default());
    let a = w.mesh(Mesh3D::cuboid(2., 2., 1.));
    let b = w.mesh(Mesh3D::cuboid(0.1, 0.1, 1.));
    let n = w.add(None, a, m, Mat4::IDENTITY);
    assert_eq!(w.pick(0.6, 0.5, 1.).unwrap().node, n);
    w.node(n).set_distant_lod(2., 4., b, m);
    assert!(w.pick(0.6, 0.5, 1.).is_none());
    assert!(w.pick(f32::NAN, 0.5, 1.).is_none());
    w.node(n).local = Mat4::from_scale(Vec3::ZERO);
    assert!(w.pick(0.5, 0.5, 1.).is_none());
}
#[test]
fn import_reuses_mesh_and_texture_across_nodes() {
    let mut w = world();
    let bytes = fixture(|v| {
        use drawnui::serde_json::json;
        v["nodes"][1]["children"] = json!([0, 2]);
        v["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"Second","mesh":0,"translation":[2.,0.,0.]}));
        v["images"] = json!([{"uri":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}]);
        v["textures"] = json!([{"source":0}]);
        v["materials"][0]["pbrMetallicRoughness"] =
            json!({"baseColorTexture":{"index":0},"metallicRoughnessTexture":{"index":0}});
    });
    let copies = w.import_glb_copies(&bytes, 2).unwrap();
    let model = &copies[0];
    assert_ne!(model.root, copies[1].root);
    w.node(model.root).visible = false;
    let hit = w.pick(0.5, 0.5, 1.).unwrap();
    assert!(copies[1].parts.iter().any(|p| p.node == hit.node));
    assert_eq!(model.parts.len(), 5);
    assert_eq!(w.meshes.len(), 1);
    assert_eq!(w.materials.len(), 1);
    assert_eq!(w.textures.len(), 1);
    assert_eq!(w.textures[0].rgba.len(), 4);
    assert_eq!(
        w.materials[0].textures["baseMap"],
        w.materials[0].textures["metalRoughMap"]
    );
}
#[test]
fn reject_transparency_and_external_resource() {
    let mut w = world();
    let bytes = fixture(|v| v["materials"][0]["alphaMode"] = "BLEND".into());
    assert!(w.import_glb(&bytes).unwrap_err().contains("opaque"));
    let bytes = fixture(|v| v["images"] = drawnui::serde_json::json!([{"uri":"other.png"}]));
    assert!(w.import_glb(&bytes).unwrap_err().contains("Embed"));
    assert_eq!(w.node_total(), 0);
}

#[test]
fn missing_normals_follow_winding_and_keep_uvs() {
    let mut w = world();
    let m = w.import_glb(&triangle()).unwrap();
    assert!(m.warnings.iter().any(|s| s.contains("generated flat")));
    let g = &w.meshes[0];
    assert!(g.vertices.iter().all(|v| v.normal == [0., 0., 1.]));
    assert_eq!(g.vertices[2].uv, [0.5, 1.]);
}
