//! Linked programs kept on disk on Windows: ANGLE builds every program again at each start (about
//! to 0.5 s each), and takes a finished one back in about a millisecond. Desktop OpenGL drivers keep
//! their own.
//! One file per program in the user's local app data, named after the driver and the final shader
//! texts: another driver or a changed shader never finds an old file. A file the driver refuses or
//! that is damaged is dropped and the program is built as without it.
use super::*;
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};

/// More than this in the folder: it is emptied. ponytail: no last-used order, a full app is about 2 MB.
const LIMIT: u64 = 64 << 20;

fn hash(parts: &[&[u8]]) -> u64 {
    let mut h = DefaultHasher::new();
    for p in parts {
        h.write_usize(p.len());
        h.write(p);
    }
    h.finish()
}

/// Where the program of `sources` is kept; `None` where the driver keeps programs itself.
pub(super) unsafe fn file(g: &Context, sources: &[(u32, String); 2]) -> Option<PathBuf> {
    let v = g.version();
    // SAFETY: the context is current, and has the call and the enum from OpenGL ES 3.0 on.
    if !v.is_embedded || v.major < 3 || unsafe { g.get_parameter_i32(gl::NUM_PROGRAM_BINARY_FORMATS) } < 1 {
        return None;
    }
    let dir = if cfg!(test) { std::env::temp_dir().join("drawnui-add3d-test") } else { PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("DrawnUI").join("Add3D") };
    let driver = unsafe { [g.get_parameter_string(gl::RENDERER), g.get_parameter_string(gl::VERSION)] };
    let name = hash(&[driver[0].as_bytes(), driver[1].as_bytes(), sources[0].1.as_bytes(), sources[1].1.as_bytes()]);
    Some(dir.join(format!("{name:016x}.program")))
}

fn read(file: &Path) -> Option<gl::ProgramBinary> {
    let all = std::fs::read(file).ok()?;
    let (sum, rest) = all.split_first_chunk::<8>()?;
    let (format, buffer) = rest.split_first_chunk::<4>()?;
    (hash(&[rest]) == u64::from_le_bytes(*sum)).then(|| gl::ProgramBinary { buffer: buffer.to_vec(), format: u32::from_le_bytes(*format) })
}

/// The linked program of an earlier start.
pub(super) unsafe fn load(g: &Context, file: &Path) -> Option<gl::Program> {
    if !file.exists() {
        return None;
    }
    unsafe {
        if let Some(binary) = read(file) {
            let p = g.create_program().ok()?;
            g.program_binary(p, &binary);
            if g.get_program_link_status(p) {
                return Some(p);
            }
            g.delete_program(p);
            g.get_error(); // a format the driver no longer takes
        }
    }
    let _ = std::fs::remove_file(file);
    None
}

/// Keeps the linked program `p`; the file is written off the render thread.
pub(super) unsafe fn save(g: &Context, file: PathBuf, p: gl::Program) {
    if file.exists() {
        return;
    }
    let Some(binary) = (unsafe { g.get_program_binary(p) }).filter(|b| !b.buffer.is_empty()) else { return };
    std::thread::spawn(move || {
        static EMPTY: std::sync::Once = std::sync::Once::new();
        let Some(dir) = file.parent() else { return };
        EMPTY.call_once(|| empty(dir, LIMIT));
        write(&file, binary.format, &binary.buffer);
    });
}

/// Whole or not at all; a file that cannot be written only costs the build next time.
pub(super) fn write(file: &Path, format: u32, buffer: &[u8]) {
    let Some(dir) = file.parent() else { return };
    let rest = [&format.to_le_bytes()[..], buffer].concat();
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    let all = [&hash(&[&rest]).to_le_bytes()[..], &rest].concat();
    if std::fs::create_dir_all(dir).is_ok() && (std::fs::write(&temp, all).is_err() || std::fs::rename(&temp, file).is_err()) {
        let _ = std::fs::remove_file(&temp);
    }
}

fn empty(dir: &Path, limit: u64) {
    let files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|f| matches!(f.path().extension().and_then(|e| e.to_str()), Some("program" | "tmp")))
        .filter_map(|f| Some((f.path(), f.metadata().ok()?.len())))
        .collect();
    if files.iter().map(|f| f.1).sum::<u64>() > limit {
        for (path, _) in files {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[test]
fn a_damaged_file_is_not_used_and_a_full_folder_is_emptied() {
    let dir = std::env::temp_dir().join(format!("drawnui-add3d-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.program");
    let rest = [1, 0, 0, 0, 7, 8, 9];
    let mut all = [&hash(&[&rest]).to_le_bytes()[..], &rest].concat();
    std::fs::write(&file, &all).unwrap();
    let b = read(&file).unwrap();
    assert_eq!((b.format, b.buffer), (1, vec![7, 8, 9]));
    *all.last_mut().unwrap() = 0;
    std::fs::write(&file, &all).unwrap();
    assert!(read(&file).is_none());
    std::fs::write(&file, &all[..5]).unwrap();
    assert!(read(&file).is_none());
    // No folder can be made where a file has its name.
    write(&file.join("b.program"), 1, &[7, 8, 9]);
    assert!(!file.join("b.program").exists());
    std::fs::write(dir.join("other.txt"), [0; 100]).unwrap();
    empty(&dir, 50);
    assert!(file.exists());
    empty(&dir, 4);
    assert!(!file.exists() && dir.join("other.txt").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
