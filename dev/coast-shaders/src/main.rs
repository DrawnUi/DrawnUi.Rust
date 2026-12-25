include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
use std::{env, fs, path::PathBuf};
fn main() {
    let dir = PathBuf::from(
        env::args()
            .nth(1)
            .expect("usage: coast-shaders <captured program directory>"),
    );
    let out = dir.join("translated");
    fs::create_dir_all(&out).unwrap();
    let mut sources = std::collections::BTreeSet::new();
    let mut pass = 0;
    let mut total = 0;
    let mut elapsed = std::time::Duration::ZERO;
    for f in fs::read_dir(&dir).unwrap().flatten() {
        let v = f.path();
        if v.extension().is_none_or(|s| s != "vert") {
            continue;
        }
        total += 1;
        let id = v.file_stem().unwrap().to_string_lossy();
        let vs = vk_glsl::invariant_position(&fs::read_to_string(&v).unwrap());
        let fs = fs::read_to_string(v.with_extension("frag")).unwrap();

        let now = std::time::Instant::now();
        let vk = match vk_glsl::translate(&vs, &fs) {
            Ok(x) => x,
            Err(e) => {
                println!("{id}: {e}");
                continue;
            }
        };
        let m = match vk_glsl::translate_msl(&vs, &fs) {
            Ok(x) => x,
            Err(e) => {
                println!("{id}: {e}");
                continue;
            }
        };
        elapsed += now.elapsed();
        let (vert, frag, _) = vk_glsl::vulkan_sources(&vs, &fs);
        sources.insert((0u8, vert.clone()));
        sources.insert((1u8, frag.clone()));
        fs::write(out.join(format!("{id}.vert")), vert).unwrap();
        fs::write(out.join(format!("{id}.frag")), frag).unwrap();
        // Store binding metadata alongside native stages in Add3D cache format.
        fs::write(out.join(format!("{id}.vkbin")), vk.encode()).unwrap();
        fs::write(out.join(format!("{id}.mslbin")), m.encode()).unwrap();
        for (stage, spv, msl) in [("vert", vk.vs, m.vs), ("frag", vk.fs, m.fs)] {
            fs::write(
                out.join(format!("{id}.{stage}.spv")),
                spv.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>(),
            )
            .unwrap();
            fs::write(out.join(format!("{id}.{stage}.metal")), msl).unwrap();
        }
        pass += 1;
    }
    println!("{pass}/{total} programs, total translation time {elapsed:?}");
    if total == 0 || pass != total {
        std::process::exit(1)
    }
    if let Some(dest) = env::args_os().nth(2) {
        let mut pack = b"DUI-SPV1".to_vec();
        for (i, (kind, source)) in sources.iter().enumerate() {
            let ext = if *kind == 0 { "vert" } else { "frag" };
            let input = out.join(format!("pack-{i}.{ext}"));
            let binary = out.join(format!("pack-{i}.spv"));
            fs::write(&input, source).unwrap();
            assert!(
                std::process::Command::new("glslc")
                    .args(["-O", "--target-env=vulkan1.0"])
                    .arg(&input)
                    .arg("-o")
                    .arg(&binary)
                    .status()
                    .expect("Add Android NDK shader-tools to PATH")
                    .success()
            );
            assert!(
                std::process::Command::new("spirv-val")
                    .args(["--target-env", "vulkan1.0"])
                    .arg(&binary)
                    .status()
                    .expect("spirv-val missing")
                    .success()
            );
            let bytes = fs::read(binary).unwrap();
            pack.push(*kind);
            for field in [source.as_bytes(), &bytes] {
                pack.extend_from_slice(&u32::try_from(field.len()).unwrap().to_le_bytes());
                pack.extend_from_slice(field);
            }
        }
        println!(
            "Validated {} unique stages, {} bytes",
            sources.len(),
            pack.len()
        );
        fs::write(dest, pack).unwrap();
    }
}

#[test]
fn instanced_cube_program() {
    let v = String::from(
        "layout(location=8) in mat4 model;\nout vec3 p,n;\nvoid main(){\np=model[0].xyz; n=model[1].xyz; gl_Position=model[3];\n}",
    );
    let f = String::from(
        "in vec3 p,n;\nuniform samplerCube sky;\nout vec4 color;\nvoid main(){\ncolor=textureLod(sky,p+n,0.);\n}",
    );
    let vk = vk_glsl::translate(&v, &f).unwrap();
    assert_eq!(vk.textures[0].name, "sky");
    assert!(!vk.textures[0].shadow);
    let m = vk_glsl::translate_msl(&v, &f).unwrap();
    assert!(m.fs.contains("texturecube"));
    assert!(m.vs.contains("attribute(11)"));
}
