//! Disk cache of images downloaded from the web, kept between app starts (DrawnUI
//! `ImageDiskCache`): the original bytes of each picture are one file named by a hash of its
//! address, the least recently used files are deleted above `max_bytes`, nothing expires. A file
//! is kept only once its bytes decoded as a picture; a cached file that no longer decodes is
//! deleted. On by default on every platform with a file system (the browser keeps its own HTTP
//! cache); needs the `http` feature, which downloads the pictures.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

static ENABLED: AtomicBool = AtomicBool::new(true);
static MAX_BYTES: AtomicU64 = AtomicU64::new(250 << 20);
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Bytes in the folder as last counted plus what was added since; -1 before the first count.
static KNOWN_BYTES: AtomicI64 = AtomicI64::new(-1);
static TRIMMING: AtomicBool = AtomicBool::new(false);
/// Address prefixes whose files expire, with their age (`Images::set_disk_cache_max_age_for`).
static EXPIRING: Mutex<Vec<(String, Duration)>> = Mutex::new(Vec::new());

pub(crate) fn set_max_age_for(prefix: &str, age: Duration) {
    let mut list = EXPIRING.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(p, _)| p != prefix);
    list.push((prefix.to_owned(), age));
}

/// Server lifetimes (Cache-Control max-age) of expiring addresses just downloaded, for `store`.
static SERVER_AGES: Mutex<Vec<(String, Duration)>> = Mutex::new(Vec::new());

/// Whether files of this address expire (`set_max_age_for`).
pub(crate) fn expires(url: &str) -> bool {
    EXPIRING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(p, _)| url.starts_with(p.as_str()))
}

/// The server's lifetime of an expiring address (its Cache-Control max-age), used when it is stored.
pub(crate) fn note_server_age(url: &str, age: Duration) {
    let mut ages = SERVER_AGES.lock().unwrap_or_else(|e| e.into_inner());
    ages.retain(|(u, _)| u != url);
    ages.truncate(256);
    ages.push((url.to_owned(), age));
}

/// `path` + ".exp": the unix second the file expires, written when the server gave a lifetime.
fn expiry_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".exp");
    PathBuf::from(name)
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A file of an expiring address past its server lifetime, else older than its prefix's age (from
/// when it was written), is gone.
// ponytail: file creation time; where the file system has none, such files never expire.
fn expired(url: &str, path: &Path) -> bool {
    if let Some(at) = std::fs::read_to_string(expiry_path(path)).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
        return unix_now() >= at;
    }
    let list = EXPIRING.lock().unwrap_or_else(|e| e.into_inner());
    let Some((_, age)) = list.iter().find(|(p, _)| url.starts_with(p.as_str())) else { return false };
    let written = std::fs::metadata(path).and_then(|m| m.created());
    written.ok().and_then(|w| SystemTime::now().duration_since(w).ok()).is_some_and(|a| a > *age)
}

/// Whether downloaded pictures are saved on disk and loaded from there later, also after the app
/// restarts. Default true.
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Turns the disk cache on or off; files already saved stay until `clear`.
pub(crate) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed)
}

/// Size limit of the cache folder in bytes. Default 250 MB. Above it the least recently used files
/// are deleted in the background down to 90% of the limit.
pub(crate) fn max_bytes() -> u64 {
    MAX_BYTES.load(Ordering::Relaxed)
}

pub(crate) fn set_max_bytes(bytes: u64) {
    MAX_BYTES.store(bytes, Ordering::Relaxed)
}

/// The folder holding the cached files: by default a `drawnui-images` folder in the platform's
/// cache folder (the app's cache folder on Android, Library/Caches on Apple systems, the user's
/// local app data on Windows, `$XDG_CACHE_HOME` or ~/.cache on Linux).
pub(crate) fn folder() -> PathBuf {
    FOLDER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(default_folder).clone()
}

/// Puts the cache in another folder. Set it before the first picture loads.
pub(crate) fn set_folder(path: impl Into<PathBuf>) {
    *FOLDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.into());
    KNOWN_BYTES.store(-1, Ordering::Relaxed);
}

/// Deletes every cached file.
pub(crate) fn clear() {
    let _ = std::fs::remove_dir_all(folder());
    KNOWN_BYTES.store(0, Ordering::Relaxed);
}

fn default_folder() -> PathBuf {
    let app = || {
        std::env::current_exe().ok().and_then(|exe| Some(exe.file_stem()?.to_string_lossy().into_owned())).unwrap_or_else(|| "app".into())
    };
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    #[cfg(target_os = "android")]
    let base = crate::host_desktop::android_app()
        .and_then(|app| Some(app.internal_data_path()?.parent()?.join("cache")))
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "ios")]
    let base = home().join("Library").join("Caches");
    #[cfg(target_os = "macos")]
    let base = home().join("Library").join("Caches").join(app());
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(app());
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache")).join(app());
    let _ = (&app, &home);
    base.join("drawnui-images")
}

/// The cache file of an address (it may not exist): 128 bits of FNV-1a over the address, which
/// stays the same across builds and platforms.
pub(crate) fn path(url: &str) -> PathBuf {
    let fnv = |basis: u64| url.bytes().fold(basis, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    folder().join(format!("{:016x}{:016x}", fnv(0xcbf29ce484222325), fnv(0x84222325cbf29ce4)))
}

/// The cached bytes of an address, marked as used now (the order the trim deletes in).
pub(crate) fn load(url: &str) -> Option<Vec<u8>> {
    let path = path(url);
    if expired(url, &path) {
        forget(url);
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if let Ok(file) = std::fs::File::options().write(true).open(&path) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(bytes)
}

/// Saves the bytes of an address that decoded as a picture: written to a temporary file, then
/// moved in place, so a reader never sees half a file.
pub(crate) fn store(url: &str, bytes: &[u8]) {
    let path = path(url);
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let temp = path.with_extension(format!("{:?}-{nanos}.tmp", std::thread::current().id()).replace(['(', ')'], ""));
    let server_age = {
        let mut ages = SERVER_AGES.lock().unwrap_or_else(|e| e.into_inner());
        ages.iter().position(|(u, _)| u == url).map(|at| ages.swap_remove(at).1)
    };
    match server_age {
        Some(age) => {
            let _ = std::fs::write(expiry_path(&path), (unix_now() + age.as_secs()).to_string());
        }
        None => {
            let _ = std::fs::remove_file(expiry_path(&path));
        }
    }
    if std::fs::write(&temp, bytes).is_ok() && std::fs::rename(&temp, &path).is_ok() {
        added(bytes.len() as i64);
    } else {
        let _ = std::fs::remove_file(&temp);
    }
}

/// Deletes the cached file of an address (it no longer decodes).
pub(crate) fn forget(url: &str) {
    let _ = std::fs::remove_file(path(url));
    let _ = std::fs::remove_file(expiry_path(&path(url)));
}

fn added(bytes: i64) {
    let known = KNOWN_BYTES.load(Ordering::Relaxed);
    let total = if known < 0 { i64::MAX } else { KNOWN_BYTES.fetch_add(bytes, Ordering::Relaxed) + bytes };
    if total > max_bytes() as i64 && !TRIMMING.swap(true, Ordering::AcqRel) {
        std::thread::spawn(|| {
            trim(&folder());
            TRIMMING.store(false, Ordering::Release);
        });
    }
}

/// Counts the folder and deletes the least recently used files down to 90% of the limit; also
/// removes temporary files an interrupted download left behind more than an hour ago.
fn trim(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        KNOWN_BYTES.store(0, Ordering::Relaxed);
        return;
    };
    let stale = SystemTime::now() - Duration::from_secs(3600);
    let mut files = Vec::new();
    let mut total = 0i64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if entry.file_name().to_string_lossy().ends_with(".tmp") {
            if used < stale {
                let _ = std::fs::remove_file(entry.path());
            }
            continue;
        }
        total += meta.len() as i64;
        files.push((used, meta.len() as i64, entry.path()));
    }
    let max = max_bytes() as i64;
    if total > max {
        files.sort_unstable_by_key(|(used, ..)| *used);
        for (_, len, path) in files {
            if total <= max / 10 * 9 {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total -= len;
            }
        }
    }
    KNOWN_BYTES.store(total, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved bytes come back, the least recently used files go first above the limit, and `clear`
    /// empties the folder.
    #[test]
    fn saves_loads_and_trims_least_recently_used_first() {
        let dir = std::env::temp_dir().join(format!("drawnui-disk-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        set_folder(&dir);
        set_max_bytes(1000);
        store("https://a/1.jpg", &[1; 400]);
        store("https://a/2.jpg", &[2; 400]);
        assert_eq!(load("https://a/1.jpg").as_deref(), Some(&[1u8; 400][..]));
        // 1.jpg used after 2.jpg was written: 2.jpg is the least recently used.
        let old = SystemTime::now() - Duration::from_secs(60);
        std::fs::File::options().write(true).open(path("https://a/2.jpg")).unwrap().set_modified(old).unwrap();
        trim(&dir);
        store("https://a/3.jpg", &[3; 400]);
        // Over 1000: the trim thread runs; wait for it.
        for _ in 0..200 {
            if !TRIMMING.load(Ordering::Acquire) && !path("https://a/2.jpg").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!path("https://a/2.jpg").exists(), "least recently used goes");
        assert!(path("https://a/1.jpg").exists() && path("https://a/3.jpg").exists());
        forget("https://a/1.jpg");
        assert!(load("https://a/1.jpg").is_none());
        // Addresses with an age expire after it (map tiles); others never.
        set_max_age_for("https://tiles/", Duration::ZERO);
        store("https://tiles/1/0/0.png", &[4; 10]);
        std::thread::sleep(Duration::from_millis(20));
        assert!(load("https://tiles/1/0/0.png").is_none(), "expired tile is loaded again");
        assert!(!path("https://tiles/1/0/0.png").exists());
        assert!(load("https://a/3.jpg").is_some());
        set_max_age_for("https://tiles/", Duration::from_secs(3600));
        store("https://tiles/1/0/0.png", &[4; 10]);
        assert!(load("https://tiles/1/0/0.png").is_some(), "fresh tile comes from disk");
        // The server's lifetime wins over the prefix's age.
        note_server_age("https://tiles/2/0/0.png", Duration::ZERO);
        store("https://tiles/2/0/0.png", &[5; 10]);
        assert!(load("https://tiles/2/0/0.png").is_none(), "max-age 0: loaded again");
        note_server_age("https://tiles/2/0/0.png", Duration::from_secs(60));
        store("https://tiles/2/0/0.png", &[5; 10]);
        assert!(load("https://tiles/2/0/0.png").is_some());
        clear();
        assert!(!dir.exists());
        set_max_bytes(250 << 20);
    }
}
