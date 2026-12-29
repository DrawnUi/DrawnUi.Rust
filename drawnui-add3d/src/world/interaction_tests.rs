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
    assert!(w.import_static(&triangle(), None, 1, 2).is_err());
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
fn reject_external_resource() {
    let mut w = world();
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

#[test]
fn see_through_cutout_and_second_uv_set() {
    use drawnui::serde_json::json;
    let mut w = world();
    let bytes = fixture(|v| {
        v["images"] = json!([{"uri":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}]);
        v["textures"] = json!([{"source":0}]);
        v["materials"] = json!([
            {"name":"Glass","alphaMode":"BLEND","pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.25]}},
            {"name":"Fence","alphaMode":"MASK","alphaCutoff":0.4,"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}},
            {"name":"Rear","extensions":{"KHR_materials_transmission":{"transmissionFactor":1}}},
            {"name":"Ground","occlusionTexture":{"index":0,"texCoord":1}}]);
        v["extensionsUsed"] = json!(["KHR_materials_transmission"]);
        v["extensionsRequired"] = json!(["KHR_materials_transmission"]);
        // The second set is the first one moved by 8 bytes: other values than the first.
        v["bufferViews"].as_array_mut().unwrap().push(json!({"buffer":0,"byteOffset":32,"byteLength":24}));
        v["accessors"].as_array_mut().unwrap().push(json!({"bufferView":2,"componentType":5126,"count":3,"type":"VEC2"}));
        let prim = |m: u32| json!({"attributes":{"POSITION":0,"TEXCOORD_0":1,"TEXCOORD_1":2},"material":m});
        v["meshes"] = json!([{"primitives":[prim(0), prim(1), prim(2), prim(3), prim(0)]}]);
    });
    let copies = w.import_glb_copies(&bytes, 2).unwrap();
    let parts = &copies[0].parts[2..];
    assert_eq!(parts.len(), 5);
    let look = |i: usize| w.materials[parts[i].material_id.unwrap().0].clone();
    assert!(look(0).blend == Blend::Alpha && look(0).color.w == 0.25 && !look(0).depth_write);
    assert!(look(1).alpha_cutoff == 0.4 && look(1).blend == Blend::Opaque && look(1).depth_write);
    assert!(look(2).blend == Blend::Alpha && look(2).color.w < 0.5);
    assert!(look(2).thin_glass && look(2).reflectivity == 1. && !look(0).thin_glass);
    assert!(look(3).occlusion_uv2 && look(3).blend == Blend::Opaque);
    assert!((0..4).all(|i| look(i).srgb_maps));
    let ground = w.meshes[3].vertices[1];
    assert_eq!((ground.uv, ground.attributes[0][..2].to_vec()), ([1., 0.], vec![0., 1.]));
    let casts: Vec<bool> = parts.iter().map(|p| w.nodes[p.node.0].casts_shadow).collect();
    assert_eq!(casts, [false, true, false, true, false]);
    // One id per file material, in every part and copy.
    assert_eq!(parts[0].material_id, parts[4].material_id);
    assert_eq!(parts[0].material_id, copies[1].parts[2].material_id);
    assert_eq!(w.materials.len(), 4);
    assert_eq!(copies[0].bounds, (Vec3::new(-1., -1., 1.), Vec3::new(1., 1., 1.)));
    let face = parts[0].node;
    w.node(copies[0].root).local = Mat4::from_translation(Vec3::X);
    let at = w.world_transform(face);
    w.detach(face);
    assert_eq!((w.world_transform(face), w.nodes[face.0].parent), (at, None));
}
