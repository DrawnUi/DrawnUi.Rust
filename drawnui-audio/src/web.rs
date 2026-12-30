//! The browser: Web Audio through emscripten's OpenAL. The page's own thread mixes on a 10 ms
//! timer and queues 10 ms buffers about 85 ms ahead; with `web-long-buffer`, 43 ms buffers (few
//! large buffers: each queued buffer costs the page thread a Web Audio source node). The audio context is made inside the user's
//! first click, tap or key on the page (the autoplay rule), so it starts running at once and the
//! console stays clean; until then the output is silent and the streams keep their samples.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::mixer::Mixer;
use crate::{AudioError, Output};

const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
// 8 x 512 frames (about 85 ms in 10.7 ms steps) by default. Heavy scenes opt into 4 x 2048
// (171 ms of queued audio) to survive occasional stalls on the page thread.
const FRAMES: usize = if cfg!(feature = "web-long-buffer") { 2048 } else { 512 };
const BUFFERS: usize = if cfg!(feature = "web-long-buffer") { 4 } else { 8 };

// Reserve extra ids, not extra playback latency, for exceptional frames.
const CAPACITY: usize = if cfg!(feature = "web-long-buffer") { 10 } else { BUFFERS };

const ALC_FREQUENCY: i32 = 0x1007;
const AL_SOURCE_STATE: i32 = 0x1010;
const AL_PLAYING: i32 = 0x1012;
const AL_BUFFERS_PROCESSED: i32 = 0x1016;
const AL_FORMAT_STEREO_FLOAT32: i32 = 0x10011;
const EVENT_TARGET_DOCUMENT: *const i8 = 1 as *const i8;
const CALLING_THREAD: usize = 2;

type KeyOrMouse = extern "C" fn(i32, *const c_void, *mut c_void) -> bool;

/// The page's AudioContext under emscripten's OpenAL, read in its module scope.
const CONTEXT_RUNNING: &std::ffi::CStr = c"(()=>{var c=AL.currentCtx&&AL.currentCtx.audioCtx;return c&&c.state==='running'?1:0})()";
/// Its context resumed without a gesture: Safari allows it once an interruption ended.
const CONTEXT_RESUME: &std::ffi::CStr = c"(()=>{var c=AL.currentCtx&&AL.currentCtx.audioCtx;if(c&&c.state!=='running'&&c.state!=='closed')c.resume().catch(()=>{})})()";
/// Inside a user gesture: its context resumed and a one-sample silent buffer started on it. iOS
/// Safari keeps a context's output muted, even while it reports "running", until a sound is
/// started inside a gesture; the output's own buffers start later, on the pump's timer.
const CONTEXT_UNLOCK: &std::ffi::CStr = c"(()=>{var c=AL.currentCtx&&AL.currentCtx.audioCtx;if(!c||c.state==='closed')return;if(c.state!=='running')c.resume().catch(()=>{});var s=c.createBufferSource();s.buffer=c.createBuffer(1,1,c.sampleRate);s.connect(c.destination);s.start(0)})()";
/// Its context closed: emscripten's alcDestroyContext leaves it open, and iOS allows a page only
/// a few.
const CONTEXT_CLOSE: &std::ffi::CStr = c"(()=>{var c=AL.currentCtx&&AL.currentCtx.audioCtx;if(c&&c.state!=='closed')c.close().catch(()=>{})})()";

unsafe extern "C" {
    fn alcOpenDevice(name: *const i8) -> *mut c_void;
    fn alcCreateContext(device: *mut c_void, attributes: *const i32) -> *mut c_void;
    fn alcMakeContextCurrent(context: *mut c_void) -> u8;
    fn alcDestroyContext(context: *mut c_void);
    fn alcCloseDevice(device: *mut c_void) -> u8;
    fn alGenSources(n: i32, out: *mut u32);
    fn alGenBuffers(n: i32, out: *mut u32);
    fn alDeleteSources(n: i32, sources: *const u32);
    fn alDeleteBuffers(n: i32, buffers: *const u32);
    fn alBufferData(buffer: u32, format: i32, data: *const c_void, size: i32, freq: i32);
    fn alSourceQueueBuffers(source: u32, n: i32, buffers: *const u32);
    fn alSourceUnqueueBuffers(source: u32, n: i32, buffers: *mut u32);
    fn alSourceStop(source: u32);
    fn alGetSourcei(source: u32, param: i32, out: *mut i32);
    fn alSourcePlay(source: u32);
    fn emscripten_alcDevicePauseSOFT(device: *mut c_void);
    fn emscripten_alcDeviceResumeSOFT(device: *mut c_void);
    fn emscripten_set_interval(cb: extern "C" fn(*mut c_void), ms: f64, user: *mut c_void) -> i32;
    fn emscripten_get_now() -> f64;
    fn emscripten_clear_interval(id: i32);
    fn emscripten_set_keydown_callback_on_thread(target: *const i8, user: *mut c_void, capture: bool, cb: Option<KeyOrMouse>, thread: usize) -> i32;
    fn emscripten_set_mousedown_callback_on_thread(target: *const i8, user: *mut c_void, capture: bool, cb: Option<KeyOrMouse>, thread: usize) -> i32;
    fn emscripten_set_touchend_callback_on_thread(target: *const i8, user: *mut c_void, capture: bool, cb: Option<KeyOrMouse>, thread: usize) -> i32;
    fn emscripten_set_visibilitychange_callback_on_thread(user: *mut c_void, capture: bool, cb: Option<KeyOrMouse>, thread: usize) -> i32;
    fn emscripten_run_script(script: *const i8);
    fn emscripten_run_script_int(script: *const i8) -> i32;
}

struct Web {
    output: Arc<Output>,
    mixer: Mixer,
    timer: i32,
    device: *mut c_void,
    context: *mut c_void,
    source: u32,
    free: Vec<u32>,
    all: Vec<u32>,
    chunk: Vec<f32>,
    /// When the browser last finished playing a buffer (ms): a clock that stopped moving while
    /// the output is not paused means the browser suspended the audio.
    played_at: f64,
    /// The context was resumed outside a gesture (the page shown again, the output unpaused):
    /// iOS may keep it muted while it runs, so the next gesture starts a sound on it.
    unlock_next: bool,
}

/// How long the audio clock may stand still before a tap restarts it: well over a buffer.
const STALLED_MS: f64 = 300.0;

thread_local! {
    /// One output per page: everything runs on the page's thread.
    static WEB: RefCell<Option<Web>> = const { RefCell::new(None) };
}

pub(crate) fn open(output: Arc<Output>, mixer: Mixer) -> Result<(), AudioError> {
    if WEB.with_borrow(|w| w.is_some()) {
        return Err(AudioError("one audio output per page".into()));
    }
    output.sample_rate.store(RATE, Ordering::Release);
    output.speakers.store(CHANNELS as u32, Ordering::Release);
    // SAFETY: emscripten's timer and html5 event registrations with plain function pointers.
    let timer = unsafe {
        emscripten_set_keydown_callback_on_thread(EVENT_TARGET_DOCUMENT, std::ptr::null_mut(), true, Some(gesture), CALLING_THREAD);
        emscripten_set_mousedown_callback_on_thread(EVENT_TARGET_DOCUMENT, std::ptr::null_mut(), true, Some(gesture), CALLING_THREAD);
        emscripten_set_touchend_callback_on_thread(EVENT_TARGET_DOCUMENT, std::ptr::null_mut(), true, Some(gesture), CALLING_THREAD);
        emscripten_set_visibilitychange_callback_on_thread(std::ptr::null_mut(), true, Some(visible), CALLING_THREAD);
        emscripten_set_interval(pump, 10.0, std::ptr::null_mut())
    };
    let web = Web { output, mixer, timer, device: std::ptr::null_mut(), context: std::ptr::null_mut(), source: 0, free: Vec::new(), all: Vec::new(), chunk: vec![0.0; FRAMES * CHANNELS], played_at: 0.0, unlock_next: false };
    WEB.set(Some(web));
    Ok(())
}

/// A click, tap or key on the page: the first one makes the audio context (allowed to play now);
/// later ones bring the sound back when the browser stopped it. iOS Safari interrupts the context
/// on an app or tab switch and may never let it run again, whatever resume() is asked inside a
/// gesture: so a tap while the audio clock stands still and the context is not running closes it
/// and makes a new one, which starts running inside the gesture. The mixer and its streams stay;
/// only the 80 ms queued in the old context are gone. A context that plays is left alone.
extern "C" fn gesture(_kind: i32, _event: *const c_void, _user: *mut c_void) -> bool {
    WEB.with_borrow_mut(|w| {
        let Some(w) = w else { return };
        // SAFETY: OpenAL calls and scripts on the page's thread with the ids it handed out.
        unsafe {
            if !w.device.is_null() {
                if w.output.paused.load(Ordering::Acquire) {
                    return;
                }
                if std::mem::take(&mut w.unlock_next) {
                    emscripten_run_script(CONTEXT_UNLOCK.as_ptr());
                }
                if emscripten_get_now() - w.played_at <= STALLED_MS {
                    return;
                }
                if emscripten_run_script_int(CONTEXT_RUNNING.as_ptr()) == 1 {
                    // Running, only behind (a throttled timer): its clock moves on by itself.
                    emscripten_run_script(CONTEXT_UNLOCK.as_ptr());
                    w.played_at = emscripten_get_now();
                    return;
                }
                w.release();
            }
            w.start();
            if !w.device.is_null() {
                // A sound and the output's first buffers start inside this gesture.
                emscripten_run_script(CONTEXT_UNLOCK.as_ptr());
                w.queue(0);
            }
        }
    });
    // The page and the app get the event as usual.
    false
}

/// The page is shown again: Safari may let a context whose interruption ended run without a
/// gesture. If it does not, the next tap makes a new one.
extern "C" fn visible(_kind: i32, event: *const c_void, _user: *mut c_void) -> bool {
    // SAFETY: emscripten's EmscriptenVisibilityChangeEvent starts with `bool hidden` (one byte).
    let hidden = unsafe { *(event as *const u8) } != 0;
    WEB.with_borrow_mut(|w| {
        let Some(w) = w else { return };
        if !hidden && !w.device.is_null() && !w.output.paused.load(Ordering::Acquire) {
            // SAFETY: a script and the clock on the page's thread.
            unsafe {
                emscripten_run_script(CONTEXT_RESUME.as_ptr());
                w.played_at = emscripten_get_now();
                w.unlock_next = true;
            }
        }
    });
    false
}

impl Web {
    /// The buffers that played are mixed again and queued; the source plays.
    fn queue(&mut self, reserve_ms: u32) {
        self.output.feed();
        // SAFETY: OpenAL calls on the page's thread with the ids `start` made; the chunk outlives
        // the alBufferData call, which copies it.
        unsafe {
            let mut processed = 0;
            alGetSourcei(self.source, AL_BUFFERS_PROCESSED, &mut processed);
            if processed > 0 {
                self.played_at = emscripten_get_now();
            }
            for _ in 0..processed.max(0) {
                let mut buffer = 0;
                alSourceUnqueueBuffers(self.source, 1, &mut buffer);
                self.free.push(buffer);
            }
            let requested = (reserve_ms.min(400) as usize * 48).div_ceil(FRAMES);
            let keep_free = CAPACITY - requested.clamp(BUFFERS, CAPACITY);
            while self.free.len() > keep_free {
                let buffer = self.free.pop().unwrap();
                self.mixer.render(&mut self.chunk, CHANNELS, RATE);
                alBufferData(buffer, AL_FORMAT_STEREO_FLOAT32, self.chunk.as_ptr().cast(), (self.chunk.len() * 4) as i32, RATE as i32);
                alSourceQueueBuffers(self.source, 1, &buffer);
            }
            let mut state = 0;
            alGetSourcei(self.source, AL_SOURCE_STATE, &mut state);
            if state != AL_PLAYING {
                alSourcePlay(self.source);
            }
        }
    }

    /// Opens the device and its context with one source and its buffers; the output runs.
    unsafe fn start(&mut self) {
        // SAFETY: OpenAL calls on the page's thread.
        unsafe {
            // Set scheduling horizon to capacity. Only explicitly queued samples play.
            #[cfg(feature = "web-long-buffer")]
            emscripten_run_script(c"AL.QUEUE_LOOKAHEAD=0.41".as_ptr());
            let device = alcOpenDevice(std::ptr::null());
            if device.is_null() {
                return;
            }
            let attributes = [ALC_FREQUENCY, RATE as i32, 0];
            let context = alcCreateContext(device, attributes.as_ptr());
            if context.is_null() {
                alcCloseDevice(device);
                return;
            }
            alcMakeContextCurrent(context);
            let mut source = 0;
            alGenSources(1, &mut source);
            let mut buffers = [0u32; CAPACITY];
            alGenBuffers(CAPACITY as i32, buffers.as_mut_ptr());
            (self.device, self.context, self.source) = (device, context, source);
            self.free = buffers.to_vec();
            self.all = buffers.to_vec();
            self.output.running.store(true, Ordering::Release);
            self.played_at = emscripten_get_now();
        }
    }

    /// Stops and frees what `start` made, the page's AudioContext closed with it.
    unsafe fn release(&mut self) {
        // SAFETY: the ids `start` made, on the page's thread.
        unsafe {
            alSourceStop(self.source);
            alDeleteSources(1, &self.source);
            alDeleteBuffers(self.all.len() as i32, self.all.as_ptr());
            emscripten_run_script(CONTEXT_CLOSE.as_ptr());
            alcMakeContextCurrent(std::ptr::null_mut());
            alcDestroyContext(self.context);
            alcCloseDevice(self.device);
        }
        (self.device, self.context, self.source) = (std::ptr::null_mut(), std::ptr::null_mut(), 0);
        self.free.clear();
        self.all.clear();
    }
}

/// Every 10 ms: the buffers that played are mixed again and queued.
extern "C" fn pump(_user: *mut c_void) {
    refill(0);
}

pub(crate) fn refill(reserve_ms: u32) {
    WEB.with(|slot| {
        // A generator may already be running inside this same mixer.
        let Ok(mut output) = slot.try_borrow_mut() else { return };
        let w = output.as_mut();
        let Some(w) = w else { return };
        if w.device.is_null() || w.output.paused.load(Ordering::Acquire) {
            return;
        }
        w.queue(reserve_ms);
    });
}

pub(crate) fn set_paused(paused: bool) {
    WEB.with_borrow_mut(|w| {
        let Some(w) = w else { return };
        if w.device.is_null() {
            return;
        }
        // SAFETY: the device this output opened.
        unsafe {
            if paused {
                emscripten_alcDevicePauseSOFT(w.device);
            } else {
                emscripten_alcDeviceResumeSOFT(w.device);
                // The clock starts again from here: a tap soon after restarts a resume the browser
                // refused outside a gesture.
                w.played_at = emscripten_get_now();
                w.unlock_next = true;
            }
        }
    });
}

pub(crate) fn close() {
    let Some(mut w) = WEB.take() else { return };
    // SAFETY: the ids this output made; the callbacks are unregistered before the state goes.
    unsafe {
        emscripten_clear_interval(w.timer);
        emscripten_set_keydown_callback_on_thread(EVENT_TARGET_DOCUMENT, std::ptr::null_mut(), true, None, CALLING_THREAD);
        emscripten_set_mousedown_callback_on_thread(EVENT_TARGET_DOCUMENT, std::ptr::null_mut(), true, None, CALLING_THREAD);
        emscripten_set_touchend_callback_on_thread(EVENT_TARGET_DOCUMENT, std::ptr::null_mut(), true, None, CALLING_THREAD);
        emscripten_set_visibilitychange_callback_on_thread(std::ptr::null_mut(), true, None, CALLING_THREAD);
        if !w.device.is_null() {
            w.release();
        }
    }
}
