//! The image manager (DrawnUI SkiaImageManager): one load per source however many controls show
//! it, a few loads with the host at a time, decoded bitmaps kept by source inside a byte budget.
//! The host decodes off the frame thread: `Host::fetch_image` out, `App::image` back, so nothing
//! here or in a paint ever decodes. Controls ask for the whole file (DrawnUi.Net): one copy per
//! source, shared by every control showing it.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use skia_safe::{
    AlphaType, Codec, ColorType, ConditionallySend, Data, FilterMode, ISize, Image, ImageInfo, MipmapMode, Paint,
    SamplingOptions, codec, codec::Options, images, surfaces,
};

use crate::controls::gif::SkiaGif;
use crate::controls::image::{Loaded as Handler, SkiaImage, auto_sized};
use crate::Decoded;
use crate::tree::{ControlId, Cx, Tree, wrong_state};
use crate::types::Dirty;

/// The box a bitmap must cover without being enlarged, pixels. A 0 side does not count; (0, 0)
/// is the full size of the file.
pub(crate) type Want = (u32, u32);

pub(crate) const FULL: Want = (0, 0);

static USER_AGENT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static USER_AGENTS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// A bitmap decoded for `have` is good for `want`.
pub(crate) fn within(want: Want, have: Want) -> bool {
    have == FULL || (want != FULL && want.0 <= have.0 && want.1 <= have.1)
}

/// The smallest box good for both.
pub(crate) fn grow(a: Want, b: Want) -> Want {
    if a == FULL || b == FULL { FULL } else { (a.0.max(b.0), a.1.max(b.1)) }
}

/// What the manager asks a host for: the picture of `source`, decoded, no larger than it takes
/// to cover `width` x `height` pixels with its aspect kept (a 0 side does not count, both 0 =
/// the full size), never enlarged. With `frames`, every frame of an animated file at full size.
/// The answer is `App::image(id, ..)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageRequest {
    pub id: u32,
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub frames: bool,
}

/// The frames of an animated picture (a GIF), decoded once and shared by the controls that play it.
pub struct Frames {
    pub images: Vec<Image>,
    /// Milliseconds each frame shows.
    pub durations: Vec<u32>,
    pub size: ISize,
}

impl Frames {
    /// Sum of the durations.
    pub fn duration_ms(&self) -> u32 {
        self.durations.iter().sum()
    }

    fn bytes(&self) -> usize {
        self.images.iter().map(|image| image.image_info().compute_min_byte_size()).sum()
    }
}

struct Bitmap {
    image: Image,
    /// Pixel size of the file.
    source_size: ISize,
    /// What it was decoded for; `FULL` when it has every pixel of the file.
    good_for: Want,
    bytes: usize,
    /// `Images::tick` when a control last got it.
    shown: u64,
    /// The frame clock when it arrived: past `Images::max_age` it is loaded again.
    loaded_ms: f64,
}

struct Loading {
    /// The controls waiting, each with the box it shows the picture in.
    waiting: Vec<(ControlId, Want)>,
    /// What the host is asked for.
    want: Want,
    /// Every frame is asked for: a control plays the file.
    frames: bool,
    /// Kept even when no control waits for it.
    preload: bool,
    /// The host has it; until then it waits in the queue.
    flying: bool,
}

#[derive(Default)]
struct Entry {
    bitmap: Option<Bitmap>,
    /// The frames of an animated file, once a control asked for them.
    frames: Option<Arc<Frames>>,
    loading: Option<Loading>,
}

/// A picture decoded for a control that waited for it, handed to the control at a coming frame
/// under the upload budget (`crate::image_upload_budget_ms`).
struct Handover {
    control: ControlId,
    source: String,
    image: Image,
    source_size: ISize,
}

/// Decoded bytes a frame copies to the GPU per millisecond of its upload budget: measured on a
/// Mali-G57 phone (BV8800), where five 400 x 400 photos (3.2 MB) arriving in one frame took about
/// 9.5 ms of GPU and 2.7 ms of CPU more than a frame without them. Faster GPUs are well inside it.
const UPLOAD_BYTES_PER_MS: f32 = 400.0 * 1024.0;

/// `handler(app state, cx)` of a preload that is over.
type Done = Box<dyn FnOnce(&mut dyn Any, &mut Cx<'_>)>;

/// A source's retry timer after a failed load, shared by every control waiting for it.
#[derive(Default)]
struct Retry {
    /// Tries made so far.
    done: u32,
    /// When the next try starts; `None` while it is out.
    due_ms: Option<f64>,
    controls: Vec<ControlId>,
}

/// The wait before try `done + 1`: 1 s, 4 s, 15 s, then 15 s.
fn retry_delay_ms(done: u32) -> f64 {
    [1000.0, 4000.0][..].get(done as usize).copied().unwrap_or(15000.0)
}

/// The image manager of a tree: `Tree::images`.
pub struct Images {
    entries: HashMap<String, Entry>,
    /// Controls whose load failed: loaded again when the network is back (`reload_failed`).
    failed: Vec<ControlId>,
    /// One timer per source whose load failed (`SkiaImage::retry_loading`), shared by its controls.
    retries: HashMap<String, Retry>,
    /// Sources waiting for a free slot. The first `normal` ones are wanted by controls, in the
    /// order they asked; preloads follow (DrawnUI for .NET LoadPriority Normal and Low).
    queue: VecDeque<String>,
    normal: usize,
    /// Request id to source, for the loads the host has.
    flying: HashMap<u32, String>,
    /// Requests the host has that no control waits for anymore: it drops them (`take_cancels`).
    cancels: Vec<u32>,
    /// Loading held back by the app (`set_loading_locked`).
    locked: bool,
    /// Scrolls flinging faster than their `velocity_image_loader_lock`: no load starts meanwhile.
    holds: Vec<crate::tree::ControlId>,
    next_id: u32,
    /// Requests the host did not get yet.
    outbox: Vec<ImageRequest>,
    /// (control, source, loaded) whose handler is due.
    pub(crate) events: Vec<(ControlId, String, bool)>,
    /// Preloads with a handler: the sources still loading, and the handler.
    preloads: Vec<(Vec<String>, Done)>,
    /// Handlers of preloads that are over, due in the next frame.
    done: Vec<Done>,
    budget: usize,
    used: usize,
    tick: u64,
    max_age: Duration,
    /// The frame clock of the frame being drawn, milliseconds.
    pub(crate) now_ms: f64,
    /// Pictures waiting to be handed to their controls (`hand_over`).
    handover: Vec<Handover>,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            failed: Vec::new(),
            retries: HashMap::new(),
            queue: VecDeque::new(),
            normal: 0,
            flying: HashMap::new(),
            cancels: Vec::new(),
            locked: false,
            holds: Vec::new(),
            next_id: 0,
            outbox: Vec::new(),
            events: Vec::new(),
            preloads: Vec::new(),
            done: Vec::new(),
            budget: Self::default_budget(),
            used: 0,
            tick: 0,
            max_age: Self::DEFAULT_MAX_AGE,
            now_ms: 0.0,
            handover: Vec::new(),
        }
    }
}

impl Images {
    /// Loads with the host at once (DrawnUI for .NET loads 5 at once on Android, DrawnUI for React 5 everywhere).
    pub const MAX_IN_FLIGHT: usize = 5;

    /// 128 MB of decoded pixels. A feed of 100 photos in 400 x 500 pixel cells is 80 MB, so it
    /// scrolls back without a reload; 22 photos of 1080 x 1350 (a phone's full width, about ten
    /// screens) fit too. With the same bytes again as textures it stays within a mobile browser tab.
    pub const DEFAULT_BUDGET: usize = 128 << 20;

    /// The budget a new image manager starts with: sized to the device on Android (10 % of the
    /// app's `memoryClass`, 7.5 % on a low-RAM device: about 25 MB on a phone with a 256 MB class),
    /// `DEFAULT_BUDGET` elsewhere. `set_budget` pins another.
    pub fn default_budget() -> usize {
        #[cfg(target_os = "android")]
        if let Some(bytes) = crate::host_desktop::android_image_budget() {
            return bytes;
        }
        Self::DEFAULT_BUDGET
    }

    /// How long a decoded picture is served from the cache: 30 min (DrawnUi.Net
    /// CacheLongevitySecs), so a file changed on its server shows after that at the latest.
    pub const DEFAULT_MAX_AGE: Duration = Duration::from_secs(30 * 60);

    pub fn max_age(&self) -> Duration {
        self.max_age
    }

    /// How long a decoded picture is served from the cache; the next control asking for an older
    /// one loads the source again (DrawnUi.Net CacheLongevitySecs). Controls showing it keep it.
    pub fn set_max_age(&mut self, age: Duration) {
        self.max_age = age;
    }

    /// Whether pictures downloaded from the web are kept on disk between app starts and loaded
    /// from there (DrawnUi.Net SkiaImageManager.UseDiskCache): the original files by address, the
    /// least recently used deleted above `disk_cache_max_bytes`, nothing expires. Default true
    /// with the `http` feature; false in the browser, which keeps its own HTTP cache.
    pub fn use_disk_cache() -> bool {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        return crate::image_disk_cache::enabled();
        #[cfg(not(all(feature = "http", not(target_os = "emscripten"))))]
        false
    }

    /// Downloaded files whose address starts with `prefix` are loaded again once older than `age`
    /// (map tiles: a week). Other addresses never expire.
    pub fn set_disk_cache_max_age_for(prefix: &str, age: Duration) {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        crate::image_disk_cache::set_max_age_for(prefix, age);
        let _ = (prefix, age);
    }

    /// The User-Agent sent with every download on the desktop and phones (feature `http`), such as
    /// "MyApp/1.2 (+https://myapp.com)"; tile servers ask apps to name themselves. Unset: the HTTP
    /// client's own. The browser always sends its own.
    pub fn set_user_agent(agent: &str) {
        *USER_AGENT.lock().unwrap_or_else(|e| e.into_inner()) = (!agent.is_empty()).then(|| agent.to_owned());
    }

    pub fn user_agent() -> Option<String> {
        USER_AGENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The User-Agent for downloads whose address starts with `prefix` (a tile server), over the
    /// app's own (`set_user_agent`) for those only. An empty agent removes the prefix.
    pub fn set_user_agent_for(prefix: &str, agent: &str) {
        let mut list = USER_AGENTS.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|(p, _)| p != prefix);
        if !agent.is_empty() {
            list.push((prefix.to_owned(), agent.to_owned()));
        }
    }

    /// The User-Agent a download of `url` sends: the longest matching prefix's, else the app's.
    pub fn user_agent_for(url: &str) -> Option<String> {
        let list = USER_AGENTS.lock().unwrap_or_else(|e| e.into_inner());
        let best = list.iter().filter(|(p, _)| url.starts_with(p.as_str())).max_by_key(|(p, _)| p.len());
        best.map(|(_, a)| a.clone()).or_else(Self::user_agent)
    }

    /// A control of an add-on wants a source whole: the bitmap when one is loaded; else the load
    /// is queued and the control gets `on_props_changed` (Dirty::DRAW_APPLY) when it arrives,
    /// where `get` returns it. Pair with `unwant` when the control shows it no longer.
    pub fn want(&mut self, source: &str, control: ControlId) -> Option<Image> {
        self.request(source, control, FULL).map(|(image, _)| image)
    }

    /// A load of `source` is queued or out with the host.
    pub fn is_loading(&self, source: &str) -> bool {
        self.entries.get(source).is_some_and(|entry| entry.loading.is_some())
    }

    /// The control no longer waits for `source`: its load is dropped if nobody else waits.
    pub fn unwant(&mut self, source: &str, control: ControlId) {
        self.release(source, control);
    }

    pub fn set_use_disk_cache(on: bool) {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        crate::image_disk_cache::set_enabled(on);
        let _ = on;
    }

    /// Size limit of the disk cache in bytes: 250 MB. Above it the least recently used files are
    /// deleted in the background down to 90% of it.
    pub fn disk_cache_max_bytes() -> u64 {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        return crate::image_disk_cache::max_bytes();
        #[cfg(not(all(feature = "http", not(target_os = "emscripten"))))]
        0
    }

    pub fn set_disk_cache_max_bytes(bytes: u64) {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        crate::image_disk_cache::set_max_bytes(bytes);
        let _ = bytes;
    }

    /// The disk cache folder: `drawnui-images` in the platform's cache folder (the app's cache
    /// folder on Android, Library/Caches on Apple systems, the local app data on Windows,
    /// `$XDG_CACHE_HOME` or ~/.cache on Linux). `None` where there is no disk cache.
    pub fn disk_cache_folder() -> Option<std::path::PathBuf> {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        return Some(crate::image_disk_cache::folder());
        #[cfg(not(all(feature = "http", not(target_os = "emscripten"))))]
        None
    }

    /// Puts the disk cache in another folder; set it before the first picture loads.
    pub fn set_disk_cache_folder(path: impl Into<std::path::PathBuf>) {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        crate::image_disk_cache::set_folder(path);
        #[cfg(not(all(feature = "http", not(target_os = "emscripten"))))]
        let _ = path.into();
    }

    /// Deletes every file of the disk cache.
    pub fn clear_disk_cache() {
        #[cfg(all(feature = "http", not(target_os = "emscripten")))]
        crate::image_disk_cache::clear();
    }

    /// Forgets the bitmap and frames of `source` when they are older than `max_age`.
    fn expire(&mut self, source: &str) {
        let Some(entry) = self.entries.get_mut(source) else { return };
        let age = self.max_age.as_secs_f64() * 1000.0;
        if entry.bitmap.as_ref().is_some_and(|bitmap| self.now_ms - bitmap.loaded_ms > age) {
            self.used -= entry.bitmap.take().map_or(0, |bitmap| bitmap.bytes);
            self.used -= entry.frames.take().map_or(0, |frames| frames.bytes());
        }
    }

    /// Loads sources ahead of the controls that will show them, at full size (DrawnUI
    /// PreloadImages). They go to the host after everything a control is waiting for.
    pub fn preload<S: AsRef<str>>(&mut self, sources: impl IntoIterator<Item = S>) {
        for source in sources {
            let source = source.as_ref();
            if source.is_empty() {
                continue;
            }
            self.expire(source);
            let entry = self.entries.entry(source.to_owned()).or_default();
            match &mut entry.loading {
                Some(loading) => loading.preload = true,
                None if entry.bitmap.as_ref().is_some_and(|b| b.good_for == FULL) => {}
                None => {
                    let loading = Loading { waiting: Vec::new(), want: FULL, frames: false, preload: true, flying: false };
                    entry.loading = Some(loading);
                    self.queue.push_back(source.to_owned());
                }
            }
        }
    }

    /// The requests for the host. `Ui` sends them after each frame; a test takes them and answers
    /// with `App::image`. A source leaves the queue only here, so every control that asked for it
    /// during the frame is in its one request: the box is the largest any of them needs.
    pub fn take_requests(&mut self) -> Vec<ImageRequest> {
        // The app's own lock holds every load.
        if self.locked {
            return std::mem::take(&mut self.outbox);
        }
        // A fast fling: downloads from the web wait (the cells flying by start none; the ones where
        // it slows or stops load then). What is on the device (the disk cache, local files) loads
        // as it would at rest: a few milliseconds, off the frame thread, as Coil and Glide do.
        let flinging = !self.holds.is_empty();
        let mut at = 0;
        while self.flying.len() < Self::MAX_IN_FLIGHT && at < self.queue.len() {
            if flinging && !on_device(&self.queue[at]) {
                at += 1;
                continue;
            }
            let Some(source) = self.queue.remove(at) else { break };
            self.normal -= (at < self.normal) as usize;
            let loading = self.entries.get_mut(&source).and_then(|entry| entry.loading.as_mut());
            let Some(loading) = loading else { continue };
            loading.flying = true;
            let (id, (width, height), frames) = (self.next_id, loading.want, loading.frames);
            self.next_id = self.next_id.wrapping_add(1);
            self.outbox.push(ImageRequest { id, source: source.clone(), width, height, frames });
            self.flying.insert(id, source);
        }
        std::mem::take(&mut self.outbox)
    }

    /// Whether new loads wait (DrawnUI SkiaImageManager.IsLoadingLocked): the app locked loading, or
    /// a scroll flings faster than its `velocity_image_loader_lock`. Loads already out go on.
    pub fn is_loading_locked(&self) -> bool {
        self.locked || !self.holds.is_empty()
    }

    /// Holds new loads back until set false again; a scroll's own hold during a fast fling is
    /// separate, and neither releases the other.
    pub fn set_loading_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    /// A scroll takes or releases its hold on loading (a fast fling).
    pub(crate) fn hold_for(&mut self, scroll: crate::tree::ControlId, on: bool) {
        match (on, self.holds.iter().position(|s| *s == scroll)) {
            (true, None) => self.holds.push(scroll),
            (false, Some(at)) => {
                self.holds.swap_remove(at);
            }
            _ => {}
        }
    }

    /// The holds of scrolls that are gone (removed mid-fling) are released.
    pub(crate) fn release_gone(&mut self, alive: impl Fn(crate::tree::ControlId) -> bool) {
        self.holds.retain(|s| alive(*s));
    }

    /// Failed and retrying images that are gone are forgotten.
    fn forget_gone(&mut self, alive: impl Fn(crate::tree::ControlId) -> bool) {
        self.failed.retain(|c| alive(*c));
        self.retries.retain(|_, r| {
            r.controls.retain(|c| alive(*c));
            // A retry whose request is out keeps its count until the answer.
            !r.controls.is_empty() || r.due_ms.is_none()
        });
    }

    /// Requests the host should drop: no control waits for them anymore. `Ui` sends them with the
    /// requests after each frame; an answer to one of them is ignored.
    pub fn take_cancels(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.cancels)
    }

    /// The decoded bitmap of a source, if it is loaded and younger than `max_age` (DrawnUI
    /// GetFromCache).
    pub fn get(&self, source: &str) -> Option<&Image> {
        let bitmap = self.entries.get(source)?.bitmap.as_ref()?;
        (self.now_ms - bitmap.loaded_ms <= self.max_age.as_secs_f64() * 1000.0).then_some(&bitmap.image)
    }

    /// Bytes of decoded pixels the cache holds.
    pub fn memory_bytes(&self) -> usize {
        self.used
    }

    pub fn budget(&self) -> usize {
        self.budget
    }

    /// The most bytes of decoded pixels to keep. Bitmaps on screen are never dropped for it.
    pub fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
        self.trim();
    }

    /// Forgets every loaded bitmap. Controls showing one keep it; the next control asking loads again.
    pub fn clear(&mut self) {
        self.entries.retain(|_, entry| {
            (entry.bitmap, entry.frames) = (None, None);
            entry.loading.is_some()
        });
        self.used = 0;
    }

    /// Forgets the bitmap of one source.
    pub fn clear_source(&mut self, source: &str) {
        let Some(entry) = self.entries.get_mut(source) else { return };
        self.used -= entry.bitmap.take().map_or(0, |bitmap| bitmap.bytes);
        self.used -= entry.frames.take().map_or(0, |frames| frames.bytes());
        if entry.loading.is_none() {
            self.entries.remove(source);
        }
    }

    /// Loads with the host right now.
    // Port: React `RunningCount`
    pub fn in_flight(&self) -> usize {
        self.flying.len()
    }

    /// Sources waiting for a free slot.
    // Port: React `QueuedCount`
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// A control plays a source: its frames when they are loaded, else the control waits for them.
    pub(crate) fn request_frames(&mut self, source: &str, control: ControlId) -> Option<Arc<Frames>> {
        self.tick += 1;
        self.expire(source);
        let entry = self.entries.entry(source.to_owned()).or_default();
        if let Some(frames) = &entry.frames {
            if let Some(bitmap) = &mut entry.bitmap {
                bitmap.shown = self.tick;
            }
            return Some(frames.clone());
        }
        match &mut entry.loading {
            Some(loading) => {
                loading.waiting.retain(|waiting| waiting.0 != control);
                loading.waiting.push((control, FULL));
                if !loading.flying {
                    (loading.want, loading.frames) = (FULL, true);
                    // A preload somebody waits for goes before the other preloads.
                    if let Some(at) = self.queue.iter().skip(self.normal).position(|queued| queued == source) {
                        let source = self.queue.remove(self.normal + at).expect("just found");
                        self.queue.insert(self.normal, source);
                        self.normal += 1;
                    }
                }
            }
            None => {
                let loading = Loading { waiting: vec![(control, FULL)], want: FULL, frames: true, preload: false, flying: false };
                entry.loading = Some(loading);
                self.queue.insert(self.normal, source.to_owned());
                self.normal += 1;
            }
        }
        None
    }

    /// A control wants a source in a box: the bitmap when one is loaded, with the pixel size of
    /// its file. When none is loaded, or only one too small for the box, the control waits for
    /// the load (showing the small one meanwhile).
    pub(crate) fn request(&mut self, source: &str, control: ControlId, want: Want) -> Option<(Image, ISize)> {
        self.tick += 1;
        self.expire(source);
        let entry = self.entries.entry(source.to_owned()).or_default();
        let bitmap = entry.bitmap.as_mut();
        let enough = bitmap.as_ref().is_some_and(|bitmap| within(want, bitmap.good_for));
        let hit = bitmap.map(|bitmap| {
            bitmap.shown = self.tick;
            (bitmap.image.clone(), bitmap.source_size)
        });
        if enough {
            return hit;
        }
        match &mut entry.loading {
            Some(loading) => {
                // Its box grew while it waited: only the last one counts.
                loading.waiting.retain(|waiting| waiting.0 != control);
                loading.waiting.push((control, want));
                if !loading.flying {
                    loading.want = grow(loading.want, want);
                    // A file another control plays is loaded whole anyway.
                    if loading.frames {
                        loading.want = FULL;
                    }
                    // A preload somebody waits for goes before the other preloads.
                    if let Some(at) = self.queue.iter().skip(self.normal).position(|queued| queued == source) {
                        let source = self.queue.remove(self.normal + at).expect("just found");
                        self.queue.insert(self.normal, source);
                        self.normal += 1;
                    }
                }
            }
            None => {
                let loading = Loading { waiting: vec![(control, want)], want, frames: false, preload: false, flying: false };
                entry.loading = Some(loading);
                self.queue.insert(self.normal, source.to_owned());
                self.normal += 1;
            }
        }
        hit
    }

    /// The control shows something else now (DrawnUI CancelLoading): a load nobody waits for
    /// leaves the queue, unless it is a preload. One the host has already is dropped there
    /// (`take_cancels`): its slot is free at once for the next source, and a late answer is ignored.
    /// The control moved on from `source` (or went): its share of the source's retry ends; the
    /// timer goes with its last control.
    pub(crate) fn cancel_retry(&mut self, source: &str, control: ControlId) {
        self.failed.retain(|c| *c != control);
        let Some(r) = self.retries.get_mut(source) else { return };
        r.controls.retain(|c| *c != control);
        if r.controls.is_empty() {
            self.retries.remove(source);
        }
    }

    /// Failed images remembered for the network-back reload, and controls waiting in retry timers
    /// (tests: neither grows past the controls that exist).
    #[doc(hidden)]
    pub fn failed_and_retrying(&self) -> (usize, usize) {
        (self.failed.len(), self.retries.values().map(|r| r.controls.len()).sum())
    }

    /// When the next retry timer is due.
    pub(crate) fn next_retry(&self) -> Option<f64> {
        self.retries.values().filter_map(|r| r.due_ms).min_by(f64::total_cmp)
    }

    pub(crate) fn release(&mut self, source: &str, control: ControlId) {
        let Some(entry) = self.entries.get_mut(source) else { return };
        let Some(loading) = &mut entry.loading else { return };
        loading.waiting.retain(|waiting| waiting.0 != control);
        if loading.waiting.is_empty() && !loading.preload {
            if loading.flying
                && let Some(id) = self.flying.iter().find(|(_, s)| s.as_str() == source).map(|(id, _)| *id)
            {
                self.flying.remove(&id);
                self.cancels.push(id);
            }
            entry.loading = None;
            if entry.bitmap.is_none() {
                self.entries.remove(source);
            }
            if let Some(at) = self.queue.iter().position(|queued| queued == source) {
                self.queue.remove(at);
                self.normal -= (at < self.normal) as usize;
            }
        }
    }

    /// Over the budget: the bitmaps no control shows go, the one shown longest ago first.
    // ponytail: collects and sorts the idle bitmaps on every arrival over the budget (some 200
    // tiles at the default). A list in shown order when a cache holds thousands.
    fn trim(&mut self) {
        if self.used <= self.budget {
            return;
        }
        // Only the cache holds it (a reference count of one): no control shows it, and no
        // recorded cache of a control drew it.
        let idle = |entry: &Entry| {
            let frames_idle = entry.frames.as_ref().is_none_or(|frames| Arc::strong_count(frames) == 1);
            entry.bitmap.as_ref().filter(|b| b.image.can_send() && frames_idle).map(|b| b.shown)
        };
        let mut idle: Vec<(u64, String)> =
            self.entries.iter().filter_map(|(source, entry)| Some((idle(entry)?, source.clone()))).collect();
        idle.sort_unstable();
        for (_, source) in idle {
            if self.used <= self.budget {
                break;
            }
            let Some(entry) = self.entries.get_mut(&source) else { continue };
            self.used -= entry.bitmap.take().map_or(0, |bitmap| bitmap.bytes);
            self.used -= entry.frames.take().map_or(0, |frames| frames.bytes());
            if entry.loading.is_none() {
                self.entries.remove(&source);
            }
        }
    }

    /// What a host does with a request, as one call: decodes the bytes of an image file to a
    /// bitmap no larger than it takes to cover `width` x `height` pixels (a 0 side does not
    /// count, both 0 = full size), turned as its EXIF orientation says. It is slow (about 10 ms
    /// per megapixel of JPEG): hosts call it on a worker thread, never on the frame thread.
    pub fn decode(bytes: &[u8], width: u32, height: u32) -> Option<Decoded> {
        let mut codec = Codec::from_data(Data::new_copy(bytes))?;
        let swaps = codec.origin().swaps_width_height();
        let turned = |size: ISize| if swaps { ISize::new(size.height, size.width) } else { size };
        let source_size = turned(codec.dimensions());
        if source_size.is_empty() {
            return None;
        }
        let (cover_x, cover_y) = (width as f64 / source_size.width as f64, height as f64 / source_size.height as f64);
        let scale = if (width, height) == FULL { 1.0 } else { cover_x.max(cover_y).min(1.0) };
        let side = |pixels: i32| ((pixels as f64 * scale - 1e-6).ceil() as i32).max(1);
        let target = ISize::new(side(source_size.width), side(source_size.height));

        // A JPEG decodes at eighths of its size for a fraction of the work; other formats come
        // whole. `get_image` turns the pixels upright.
        let decoded = turned(codec.get_scaled_dimensions(((scale * 8.0).ceil() / 8.0) as f32));
        let alpha = if codec.info().is_opaque() { AlphaType::Opaque } else { AlphaType::Premul };
        let info = ImageInfo::new(decoded, ColorType::RGBA8888, alpha, codec.info().color_space());
        let image = codec.get_image(info.clone(), None).ok()?;
        if decoded.width <= target.width + 1 {
            return Some(Decoded { image, source_size, frames: None });
        }
        // Larger than asked for (between two eighths, or a format that cannot decode smaller):
        // drawn once into a bitmap of the wanted size, so the cache holds no more than that.
        let mut surface = surfaces::raster(&info.with_dimensions(target), None, None)?;
        let canvas = surface.canvas();
        canvas.scale((target.width as f32 / decoded.width as f32, target.height as f32 / decoded.height as f32));
        // Mip levels only where a plain linear filter would skip pixels.
        let mips = if decoded.width >= 2 * target.width { MipmapMode::Linear } else { MipmapMode::None };
        let sampling = SamplingOptions::new(FilterMode::Linear, mips);
        canvas.draw_image_with_sampling_options(&image, (0, 0), sampling, Some(&Paint::default()));
        Some(Decoded { image: surface.image_snapshot(), source_size, frames: None })
    }

    /// What a host does with a request for frames: decodes every frame of an animated file at
    /// full size (a still file gives one frame). Slow, like `decode`: for a worker thread.
    pub fn decode_frames(bytes: &[u8]) -> Option<Decoded> {
        let mut codec = Codec::from_data(Data::new_copy(bytes))?;
        let count = codec.get_frame_count().max(1);
        let info = ImageInfo::new(codec.dimensions(), ColorType::RGBA8888, AlphaType::Premul, None);
        let row_bytes = info.min_row_bytes();
        // A frame may be painted over the one it says it needs: those pixels are kept.
        let mut pixels: Vec<Vec<u8>> = Vec::with_capacity(count);
        let (mut images, mut durations) = (Vec::with_capacity(count), Vec::with_capacity(count));
        for index in 0..count {
            let frame = codec.get_frame_info(index);
            let required = frame.as_ref().map(|f| f.required_frame).filter(|r| *r >= 0).map(|r| r as usize);
            let mut buffer = match required {
                Some(prior) => pixels[prior].clone(),
                None => vec![0u8; info.compute_byte_size(row_bytes)],
            };
            let options = Options { frame_index: index, prior_frame: required, ..Options::default() };
            match codec.get_pixels_with_options(&info, &mut buffer, row_bytes, Some(&options)) {
                codec::Result::Success | codec::Result::IncompleteInput => {}
                _ => break,
            }
            images.push(images::raster_from_data(&info, Data::new_copy(&buffer), row_bytes)?);
            // At least 1 ms, as React's GifAnimation (upstream takes 0 as it is; browsers show 100).
            durations.push(frame.map_or(1, |f| f.duration.max(1) as u32));
            pixels.push(buffer);
        }
        let image = images.first()?.clone();
        let source_size = codec.dimensions();
        let frames = (images.len() > 1).then(|| Arc::new(Frames { images, durations, size: source_size }));
        Some(Decoded { image, source_size, frames })
    }
}

/// The host answered a request (`None` = failed). Every control waiting for the bitmap gets it
/// and is invalidated: measured again when it takes its size from the bitmap, else only drawn
/// again. A control that asked for more than the host was asked for shows this one and waits for
/// a bigger one. A failure is not remembered: the waiting controls keep `has_error`, the next
/// control asking starts a new load (as DrawnUI for .NET).
pub(crate) fn deliver(tree: &mut Tree, id: u32, decoded: Option<Decoded>) {
    let images = &mut tree.images;
    let Some(source) = images.flying.remove(&id) else { return };
    let Some(entry) = images.entries.get_mut(&source) else { return };
    let Some(loading) = entry.loading.take() else { return };
    images.tick += 1;
    match &decoded {
        Some(Decoded { image, source_size, frames }) => {
            let full = image.width() >= source_size.width && image.height() >= source_size.height;
            let bytes = image.image_info().compute_min_byte_size();
            let good_for = if full { FULL } else { loading.want };
            let (image, source_size, shown, loaded_ms) = (image.clone(), *source_size, images.tick, images.now_ms);
            let old = entry.bitmap.replace(Bitmap { image, source_size, good_for, bytes, shown, loaded_ms });
            images.used = images.used + bytes - old.map_or(0, |old| old.bytes);
            if let Some(frames) = frames {
                let old = entry.frames.replace(frames.clone());
                images.used = images.used + frames.bytes() - old.map_or(0, |old| old.bytes());
            }
        }
        None => {
            if entry.bitmap.is_none() {
                images.entries.remove(&source);
            }
        }
    }
    // A control that plays the file gets every frame; a still file plays as its one frame.
    let played = decoded.as_ref().map(|d| {
        d.frames.clone().unwrap_or_else(|| {
            Arc::new(Frames { images: vec![d.image.clone()], durations: vec![0], size: d.source_size })
        })
    });
    let mut again: Vec<(ControlId, Want)> = Vec::new();
    let mut events = Vec::new();
    let mut failed: Vec<ControlId> = Vec::new();
    let mut retry: Vec<(ControlId, i32)> = Vec::new();
    for (control, want) in loading.waiting {
        if tree.find::<SkiaGif>(control).is_some_and(|gif| gif.resolved == source) {
            events.extend(SkiaGif::arrived(tree, control, &source, played.clone()));
            continue;
        }
        // An add-on's control (`Images::want`): it picks the bitmap up in `on_props_changed`.
        if tree.find::<SkiaImage>(control).is_none() {
            if tree.node(control).is_some() {
                tree.invalidate(control, Dirty::DRAW_APPLY);
            }
            continue;
        }
        // A control removed meanwhile left a stale id behind.
        let waiting = tree.find_mut::<SkiaImage>(control).filter(|me| me.resolved == source);
        let Some(mut me) = waiting else { continue };
        let it = me.control_mut();
        let first = it.image.is_none();
        match &decoded {
            Some(Decoded { image, source_size, .. }) => {
                if !within(want, loading.want) {
                    again.push((control, want));
                }
                // Handed over at the next frames, under the upload budget (`hand_over`).
                let images = &mut tree.images;
                images.handover.retain(|h| h.control != control);
                images.handover.push(Handover { control, source: source.clone(), image: image.clone(), source_size: *source_size });
            }
            None if first => {
                (it.loading, it.error) = (false, true);
                failed.push(control);
                retry.push((control, it.p.retry_loading));
                if it.on_error.is_some() {
                    events.push((control, source.clone(), false));
                }
            }
            None => {}
        }
    }
    // A failure the app handles (`on_error`) is the app's: only an unhandled one is reported.
    if decoded.is_none() && !events.iter().any(|(_, _, ok)| !ok) {
        eprintln!("drawnui: image {source} did not load");
    }
    let mut take_now = None;
    let images = &mut tree.images;
    images.events.append(&mut events);
    for control in failed {
        if !images.failed.contains(&control) {
            images.failed.push(control);
        }
    }
    match &decoded {
        Some(_) => {
            // Controls waiting for their retry take the picture now (C# 77e09f4ea).
            if let Some(r) = images.retries.remove(&source) {
                take_now = Some((r.controls, source.clone()));
            }
        }
        None => {
            let now = images.now_ms;
            let r = images.retries.entry(source.clone()).or_default();
            let done = r.done;
            for (control, n) in retry {
                if (n < 0 || done < n as u32) && !r.controls.contains(&control) {
                    r.controls.push(control);
                }
            }
            if r.controls.is_empty() {
                images.retries.remove(&source);
            } else if r.due_ms.is_none() {
                r.due_ms = Some(now + retry_delay_ms(done));
            }
        }
    }

    // Preloads waiting for this source: over when nothing else of theirs loads (a failure too,
    // as React's PreloadImages ignores failures).
    for (sources, _) in &mut images.preloads {
        sources.retain(|waiting| *waiting != source);
    }
    while let Some(at) = images.preloads.iter().position(|(sources, _)| sources.is_empty()) {
        let (_, handler) = images.preloads.swap_remove(at);
        images.done.push(handler);
    }
    if !again.is_empty() {
        let want = again.iter().fold(again[0].1, |want, waiting| grow(want, waiting.1));
        let entry = images.entries.entry(source.clone()).or_default();
        entry.loading = Some(Loading { waiting: again, want, frames: false, preload: false, flying: false });
        images.queue.insert(images.normal, source);
        images.normal += 1;
    }
    images.trim();
    // A frame hands the next requests to the host and the pictures to their controls, and runs
    // the handlers.
    if !images.queue.is_empty() || !images.events.is_empty() || !images.done.is_empty() || !images.handover.is_empty() {
        tree.needs_frame = true;
    }
    if let Some((controls, loaded)) = take_now {
        for control in controls {
            ask_again(tree, control, &loaded);
        }
    }
}

/// At the start of a frame, before its layout: hands pictures that arrived to the controls waiting
/// for them, nearest to the screen first, while their decoded bytes fit the frame's upload budget
/// (`crate::image_upload_budget_ms`), at least one per frame; the rest wait for the next frames.
/// Their first draw copies them to the GPU, so a frame takes on only what fits. Budget 0: all now.
pub(crate) fn hand_over(tree: &mut Tree, scale: f32) {
    if tree.images.handover.is_empty() {
        return;
    }
    let mut waiting = std::mem::take(&mut tree.images.handover);
    // The control showed another source meanwhile, or is gone: nothing to hand over.
    waiting.retain(|h| tree.find::<SkiaImage>(h.control).is_some_and(|me| me.resolved == h.source));
    let budget_ms = crate::image_upload_budget_ms();
    if budget_ms > 0.0 && waiting.len() > 1 {
        let screen = skia_safe::Rect::from_wh(tree.canvas_size.width * scale, tree.canvas_size.height * scale);
        let distance = |id: ControlId| {
            if tree.hidden(id) {
                return f32::INFINITY;
            }
            let r = tree.screen_rect(id);
            (screen.top - r.bottom).max(r.top - screen.bottom).max(screen.left - r.right).max(r.left - screen.right).max(0.0)
        };
        let mut keyed: Vec<(f32, Handover)> = waiting.into_iter().map(|h| (distance(h.control), h)).collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
        waiting = keyed.into_iter().map(|(_, h)| h).collect();
    }
    let budget = budget_ms * UPLOAD_BYTES_PER_MS;
    let (mut spent, mut given) = (0.0, 0);
    let mut rest = Vec::new();
    for h in waiting {
        let bytes = h.image.width() as f32 * h.image.height() as f32 * 4.0;
        if budget_ms > 0.0 && given > 0 && spent + bytes > budget {
            rest.push(h);
            continue;
        }
        spent += bytes;
        given += 1;
        give(tree, h);
    }
    tree.images.handover = rest;
    if !tree.images.handover.is_empty() {
        tree.needs_frame = true;
    }
}

/// A picture to the control that waited for it: shown from this frame on, its success handler due.
fn give(tree: &mut Tree, h: Handover) {
    let Some(mut me) = tree.find_mut::<SkiaImage>(h.control).filter(|me| me.resolved == h.source) else { return };
    let auto = auto_sized(&me.base().p);
    let it = me.control_mut();
    let first = it.image.is_none();
    (it.image, it.source_size, it.loading, it.error) = (Some(h.image), h.source_size, false, false);
    let handled = first && it.on_success.is_some();
    // A bigger bitmap of the same picture changes no size.
    let measure = first && (auto || it.remeasure_on_arrival);
    me.mark(if measure { Dirty::MEASURE } else { Dirty::DRAW });
    if handled {
        tree.images.events.push((h.control, h.source, true));
    }
}

/// The picture loads without the network: a local file or app asset, or a web address already in
/// the disk cache. In the browser everything goes through the network (its own HTTP cache).
fn on_device(source: &str) -> bool {
    let web = source.starts_with("http://") || source.starts_with("https://");
    if !web {
        return !cfg!(target_os = "emscripten");
    }
    #[cfg(all(feature = "http", not(target_os = "emscripten")))]
    {
        crate::image_disk_cache::enabled() && crate::image_disk_cache::path(source).exists()
    }
    #[cfg(not(all(feature = "http", not(target_os = "emscripten"))))]
    {
        false
    }
}

/// Takes the success or error handler of an image or a gif out, or puts one back.
fn swap_handler(tree: &mut Tree, id: ControlId, loaded: bool, handler: Option<Handler>) -> Option<Handler> {
    if let Some(mut gif) = tree.find_mut::<SkiaGif>(id) {
        let gif = gif.control_mut();
        let slot = if loaded { &mut gif.on_success } else { &mut gif.on_error };
        return std::mem::replace(slot, handler);
    }
    if let Some(mut lottie) = tree.find_mut::<crate::controls::lottie::SkiaLottie>(id) {
        return lottie.control_mut().swap_loaded(loaded, handler);
    }
    let mut image = tree.find_mut::<SkiaImage>(id)?;
    let image = image.control_mut();
    let slot = if loaded { &mut image.on_success } else { &mut image.on_error };
    std::mem::replace(slot, handler)
}

/// Runs the success and error handlers that are due, then those of preloads that are over.
/// True when one ran (it may have changed the app state).
pub(crate) fn dispatch(tree: &mut Tree, state: &mut dyn Any) -> bool {
    let mut ran = false;
    for (id, source, loaded) in std::mem::take(&mut tree.images.events) {
        // The handler leaves the control while it runs: it reaches the control through the tree.
        let Some(mut handler) = swap_handler(tree, id, loaded, None) else { continue };
        handler(state, &mut Cx { tree }, &source);
        swap_handler(tree, id, loaded, Some(handler));
        ran = true;
    }
    for handler in std::mem::take(&mut tree.images.done) {
        handler(state, &mut Cx { tree });
        ran = true;
    }
    ran
}

impl Cx<'_> {
    /// Loads image sources ahead of the controls that will show them (DrawnUI PreloadImages).
    pub fn preload_images<S: AsRef<str>>(&mut self, sources: impl IntoIterator<Item = S>) {
        self.tree.images.preload(sources);
        self.tree.needs_frame = true;
    }

    /// Loads image sources ahead, as `preload_images`, and runs `done` once every one of them
    /// arrived or failed: in the next frame, sources already loaded
    /// count as arrived.
    // Port: React `await PreloadImages`
    pub fn preload_images_then<S: Any, I: AsRef<str>>(
        &mut self,
        sources: impl IntoIterator<Item = I>,
        done: impl FnOnce(&mut S, &mut Cx<'_>) + 'static,
    ) {
        let sources: Vec<String> = sources.into_iter().map(|s| s.as_ref().to_owned()).collect();
        let images = &mut self.tree.images;
        images.preload(&sources);
        let mut loading: Vec<String> =
            sources.into_iter().filter(|s| images.entries.get(s).is_some_and(|entry| entry.loading.is_some())).collect();
        loading.sort_unstable();
        loading.dedup();
        let done: Done = Box::new(move |state, cx| done(state.downcast_mut::<S>().unwrap_or_else(|| wrong_state::<S>()), cx));
        match loading.is_empty() {
            true => images.done.push(done),
            false => images.preloads.push((loading, done)),
        }
        self.tree.needs_frame = true;
    }

    /// The image manager: `in_flight`, `queued`,
    /// `clear_source`, `memory_bytes`, `get`. To preload, use `preload_images`: it also asks for
    /// the frame that hands the loads to the host.
    // Port: React `SkiaImageManager.Instance`
    pub fn images(&mut self) -> &mut Images {
        &mut self.tree.images
    }
}

/// The network is back (DrawnUi.Net `SkiaImageManager.CanReload`, the browser's `online` event):
/// every image whose load failed asks for its source again.
pub(crate) fn reload_failed(tree: &mut Tree) {
    for control in std::mem::take(&mut tree.images.failed) {
        let Some(mut me) = tree.find_mut::<SkiaImage>(control) else { continue };
        let it = me.control_mut();
        if it.error && it.resolved == it.p.source {
            // `resolve` asks again for a source it has not resolved yet.
            it.resolved.clear();
            drop(me);
            tree.invalidate(control, Dirty::MEASURE);
        }
    }
}

/// At the start of a frame: retry timers that are due ask for their source again, once for all the
/// controls still showing it with an error. Controls that went or moved on are left out.
/// A control still showing a failed `source` resolves it again (`resolve` asks again for a source
/// it has not resolved yet). Whether it did.
fn ask_again(tree: &mut Tree, control: ControlId, source: &str) -> bool {
    let Some(mut me) = tree.find_mut::<SkiaImage>(control) else { return false };
    let it = me.control_mut();
    if !(it.error && it.resolved == source && it.p.source == source) {
        return false;
    }
    it.resolved.clear();
    drop(me);
    tree.invalidate(control, Dirty::MEASURE);
    true
}

pub(crate) fn run_retries(tree: &mut Tree) {
    if !tree.images.failed.is_empty() || !tree.images.retries.is_empty() {
        let (images, nodes) = (&mut tree.images, &tree.nodes);
        images.forget_gone(|id| nodes.get(id.index as usize).and_then(|n| n.as_ref()).is_some_and(|n| n.id == id));
    }
    let now = tree.images.now_ms;
    let due: Vec<String> = tree.images.retries.iter().filter(|(_, r)| r.due_ms.is_some_and(|t| t <= now)).map(|(s, _)| s.clone()).collect();
    for source in due {
        let Some(r) = tree.images.retries.get_mut(&source) else { continue };
        r.due_ms = None;
        r.done += 1;
        let mut asked = false;
        for control in std::mem::take(&mut r.controls) {
            asked |= ask_again(tree, control, &source);
        }
        if !asked {
            tree.images.retries.remove(&source);
        }
    }
}
