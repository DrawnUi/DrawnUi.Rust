//! Native host: a winit window. Windows, Linux and Android draw with OpenGL (glutin, Skia on the
//! default framebuffer; OpenGL ES on Android), macOS and iOS with Metal (a CAMetalLayer on the
//! window's view, Skia on each drawable). iOS and Android add touch input, the safe area and the
//! app lifecycle (the window comes with the first `resumed`; Android loses its surface while in
//! the background).

use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
    time::{Duration, Instant},
};

#[cfg(target_os = "android")]
use android_gpu::Presenter;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
use gl::{PopupTarget, Presenter};
#[cfg(target_os = "macos")]
use metal::PopupTarget;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use metal::Presenter;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, MouseButton as WinitButton, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    window::{CursorIcon, Window, WindowAttributes, WindowId},
};

use crate::host_access;
use crate::keyboard::with_key_codes;
use crate::ui::AccessibilityNode;
use crate::{
    App, BakeRequest, ContextMenuSource, Cursor, Decoded, Frame, Gpu, Host, ImageRequest, Images, InputKey, KeyKind, Modifiers, MouseButton,
    PointerKind, RenderingModeType, skia,
};

/// Android: the activity, set by the app's `android_main` (`crate::set_android_app`). Replaced
/// when Android relaunches the activity in the same process (a configuration change the manifest
/// does not take): every activity gets its own `android_main`, event loop and window.
#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::Mutex<Option<crate::AndroidApp>> = std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
pub(crate) fn set_android_app(app: crate::AndroidApp) {
    *ANDROID_APP.lock().unwrap() = Some(app);
    android::forget_field();
}

/// Android: the current activity (image workers read assets through it too).
#[cfg(target_os = "android")]
pub(crate) fn android_app() -> Option<crate::AndroidApp> {
    ANDROID_APP.lock().unwrap().clone()
}

/// Android: the decoded-picture cache sized to the device (`Images::default_budget`): 10 % of the
/// app's `memoryClass` (7.5 % on a low-RAM device). Measured on a phone with a photo grid: with the
/// list preloader 10 % shows no placeholders, as 20 % did, with half the memory. Logged once. `None` when the
/// activity or the call is not there.
#[cfg(target_os = "android")]
pub(crate) fn android_image_budget() -> Option<usize> {
    static BUDGET: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| {
        let (class_mb, low_ram) = android::memory_class()?;
        // Tenths of a percent: 7.5 % on a low-RAM device.
        let permille = if low_ram { 75 } else { 100 };
        let bytes = (class_mb.max(0) as usize) * 1024 * 1024 / 1000 * permille;
        android::log(&format!("drawnui: picture cache {} MB ({} % of memoryClass {class_mb} MB{})", bytes >> 20, permille as f32 / 10.0, if low_ram { ", low RAM" } else { "" }));
        Some(bytes)
    })
}

/// How long after a size change frames wait for the GPU before they are presented.
const RESIZE_SYNC: Duration = Duration::from_millis(500);

/// What a worker sends to the event loop: a request id and its answer.
enum Arrived {
    /// A decoded picture (image workers).
    Image(u32, Option<Decoded>),
    /// The bitmap of an ImageDoubleBuffered cache (bake workers).
    Baked(u32, Option<skia::Image>),
    /// The bytes of an asset downloaded from the web (`http` feature); empty = it failed.
    #[cfg(feature = "http")]
    Asset(u32, Vec<u8>),
    /// A screen reader connected, asked for an action, or left (AccessKit).
    Access(accesskit_winit::Event),
    /// Another thread marked controls through the app's `Waker`.
    Wake,
    /// Android: Choreographer's frame callback came, with its vsync time (CLOCK_MONOTONIC ns).
    #[cfg(target_os = "android")]
    Vsync(i64),
    /// macOS 14+, iOS: the display link ticked (a vsync).
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    Tick,
    /// Android, iOS: the device turned to another quarter (`rotation::Sensor`).
    #[cfg(any(target_os = "ios", target_os = "android"))]
    Rotation(i32),
    /// Windows: the light / dark app mode, read when the system announced a color change.
    #[cfg(windows)]
    Theme(crate::SystemTheme),
    /// Windows, macOS: the title bar or a window edge was pressed (a move or resize may follow, or
    /// nothing): popup windows close, as native menus do.
    #[cfg(any(windows, target_os = "macos"))]
    FramePressed,
    /// macOS: the mouse moved; the number of the window under it (`mac_watch_mouse`).
    #[cfg(target_os = "macos")]
    MouseMoved(isize),
    /// iOS: the soft keyboard's top edge on the screen, points (`f64::INFINITY`: closed).
    #[cfg(target_os = "ios")]
    Keyboard(f64),
}

impl From<accesskit_winit::Event> for Arrived {
    fn from(event: accesskit_winit::Event) -> Self {
        Arrived::Access(event)
    }
}

// Field order is drop order: everything that may hold GPU objects goes before the GPU context,
// the context before what it draws with (GL context, Metal device and layer), the window last.
struct Desktop {
    app: Box<dyn App>,
    host: Host,
    /// Image requests go to the workers through it.
    images: Sender<ImageRequest>,
    /// The image requests the workers have, each with whether it was dropped (no control waits).
    image_loads: ImageLoads,
    /// ImageDoubleBuffered pictures go to the bake workers through it.
    bakes: Sender<BakeRequest>,
    /// The popup windows open (`Cx::open_popup_window`), drawn in the frames of the app's window.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    popups: Vec<PopupWindow>,
    /// The popup windows by id, for the app to hide one at once when it closes it
    /// (`App::popup_window_hider`); destroyed with `popups`.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    popup_handles: PopupHandles,
    /// Draws the popup windows that asked for the CPU (`PopupWindowOptions::cpu`, Windows).
    #[cfg(windows)]
    popup_raster: Option<Gpu>,
    /// The window of ours that has the keyboard (`None`: another app's), and whether it went to
    /// another app since the last events: the popup windows close then.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    focus: Option<WindowId>,
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    focus_lost: bool,
    /// The window's Skia surface. GL keeps one until the size changes (`None` = make it at the
    /// next frame); Metal wraps each frame's drawable and drops it once presented.
    surface: Option<skia::Surface>,
    gpu: Gpu,
    /// `RenderingModeType::Default`: the app draws on the CPU, the frame is shown through the
    /// window's surface.
    cpu: Option<CpuFrames>,
    presenter: Presenter,
    /// Screen readers (UI Automation, NSAccessibility, AT-SPI): made with the first `resumed`,
    /// before the window is shown; dropped before the window.
    access: Option<accesskit_winit::Adapter>,
    /// The accessibility snapshot last sent to it, and the node its focus is on.
    access_nodes: Vec<AccessibilityNode>,
    access_focus: accesskit::NodeId,
    /// For the screen-reader adapter (not made on Android yet).
    #[cfg_attr(target_os = "android", allow(dead_code))]
    proxy: EventLoopProxy<Arrived>,
    window: Window,
    /// Minimized or covered: no frames (Metal's `nextDrawable` would block up to a second).
    occluded: bool,
    /// The window's size when it last showed, pixels: a hidden frame is drawn at it.
    #[cfg(feature = "designer")]
    shown_size: winit::dpi::PhysicalSize<u32>,
    /// In the background (iOS): no GPU work at all, the system kills an app that submits any.
    suspended: bool,
    /// What the app was last told (`App::visibility`): several platform events mean the same
    /// change (Android onPause then the window's end, iOS resigning then the background), it hears
    /// it once.
    shown: bool,
    /// The finger that drives the pointer (iOS, Android); other fingers are ignored.
    #[cfg(any(target_os = "ios", target_os = "android"))]
    touch: Option<u64>,
    /// The safe area last reported to the app, points (iOS, Android).
    #[cfg(any(target_os = "ios", target_os = "android"))]
    safe_area: crate::Thickness,
    /// Android: the insets were read since the last resize (they come through JNI, not per frame).
    #[cfg(target_os = "android")]
    insets_read: bool,
    /// Android: frames come from Choreographer (C# Super.Android): a frame callback is asked for,
    /// and a frame is wanted at the next one.
    #[cfg(target_os = "android")]
    frame_posted: bool,
    #[cfg(target_os = "android")]
    frame_wanted: bool,
    /// Android: an editor has the soft keyboard; its text field is read after every event.
    #[cfg(target_os = "android")]
    ime_open: bool,
    /// The field the IME is open for (its snapshot node), `None`: closed.
    ime_field: Option<Option<u32>>,
    /// Android: the vsync time of the frame to draw, CLOCK_MONOTONIC nanoseconds.
    #[cfg(target_os = "android")]
    vsync_ns: Option<i64>,
    /// Android: the vsync period, the shortest of the last callback intervals, and those times.
    #[cfg(target_os = "android")]
    vsync: android::VsyncClock,
    /// Android: the vsync the last frame was drawn for (`set_max_fps` skips the ones between).
    #[cfg(target_os = "android")]
    vsync_drawn: i64,
    /// macOS 14+ and iOS: frames come from a display link (C# Super.iOS / Super.Mac), running
    /// while a frame is wanted, at the display's rate (120 Hz on ProMotion) or `crate::max_fps`.
    /// (On iOS winit's `request_redraw` is UIKit's `drawRect`: 60 Hz at most, and a request made
    /// inside a frame is dropped.) `None` below macOS 14: winit's redraws, as before.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    ticker: Option<ticker::Ticker>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    frame_wanted: bool,
    /// Android, iOS: the motion sensor, running while a control listens and the app is in front.
    #[cfg(any(target_os = "ios", target_os = "android"))]
    rotation: Option<rotation::Sensor>,
    /// iOS: the soft keyboard's notifications, for the app's whole life.
    #[cfg(target_os = "ios")]
    _keyboard: Option<keyboard::Observer>,
    /// Android, iOS: the soft keyboard's top edge on the screen as last told to the app, pixels
    /// (`f32::INFINITY`: closed); Android: when the IME inset was last read.
    #[cfg(any(target_os = "ios", target_os = "android"))]
    keyboard_top: f32,
    /// iOS: the keyboard's top edge as UIKit told it, read again when the canvas changes size.
    #[cfg(target_os = "ios")]
    keyboard_edge: f64,
    #[cfg(target_os = "android")]
    ime_read: Option<Instant>,
    #[cfg(target_os = "android")]
    ime_next: Option<Instant>,
    start: Instant,
    /// When the app wants a frame although it asked for none (a timer).
    wake: Option<Instant>,
    /// When the window last changed size.
    resized_at: Option<Instant>,
    cursor: (f32, f32),
    /// Linux (X11): when a window of ours last got a press, and when a press that reached none of
    /// them (the window manager's title bar or frame) closes the popup windows (`device_event`).
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    window_pressed_at: Option<Instant>,
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    frame_press_due: Option<Instant>,
    /// macOS: the window of ours the mouse is over (`mac_mouse_moved`).
    #[cfg(target_os = "macos")]
    mac_over: Option<WindowId>,
    /// macOS: a press came during a swipe's momentum; its momentum events move nothing more
    /// until the fingers scroll again (a click stops a coasting list, as a touch does).
    #[cfg(target_os = "macos")]
    momentum_cut: bool,
    /// The button of the press: one the window may still lose. Other buttons wait for it.
    pressed: Option<MouseButton>,
    modifiers: Modifiers,
    /// An input method is composing (Chinese, Japanese): its keys are its own.
    ime_composing: bool,
    stats: Stats,
    /// Windows, Linux (OpenGL): frames spaced by the host where the driver ignores vsync.
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
    pacing: Pacing,
    /// Android: the window's last size; a resize of the same size is a change of the insets
    /// (the surface is not waited for).
    #[cfg(target_os = "android")]
    size: winit::dpi::PhysicalSize<u32>,
}

/// `RenderingModeType::Default` (DrawnUI's software canvas): the engine draws on the CPU, its
/// caches are CPU bitmaps; each frame is then drawn onto the window's GPU surface.
struct CpuFrames {
    gpu: Gpu,
    surface: Option<skia::Surface>,
}

impl CpuFrames {
    /// The frame's pixels (made again when the window's size changed) and the CPU engine.
    fn frame(&mut self, width: i32, height: i32) -> Option<(&mut skia::Surface, &mut Gpu)> {
        if self.surface.as_ref().is_none_or(|s| s.width() != width || s.height() != height) {
            self.surface = skia::surfaces::raster_n32_premul((width, height));
        }
        Some((self.surface.as_mut()?, &mut self.gpu))
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // Vulkan: what Skia frees may still be in use on the GPU. The context stays with its
        // device for the next window (`vulkan::Presenter`); the app's GPU objects, dropped after
        // this, are freed through it as usual.
        #[cfg(target_os = "android")]
        {
            self.presenter.wait_idle();
            self.presenter.keep_gpu(&mut self.gpu);
        }
        // Avoids a crash on exit with some AMD drivers (rust-skia #1235).
        self.gpu.abandon();
    }
}

pub fn run(title: &str, size: (f64, f64), make: fn() -> Box<dyn App>) {
    let mut builder = EventLoop::<Arrived>::with_user_event();
    #[cfg(windows)]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_msg_hook(surrogates::hook);
    }
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        android::log_panics();
        builder.with_android_app(android_app().expect("drawnui::set_android_app before run"));
    }
    let event_loop = builder.build().expect("no event loop");
    // Hidden until the screen-reader adapter is made (it must come before the window shows).
    let attributes = WindowAttributes::default().with_title(title).with_visible(false);
    // DRAWNUI_NO_ACTIVATE=1: the window opens behind the one in use, without taking the keyboard
    // (Windows: shown with SW_SHOWNOACTIVATE, no taskbar flash). For runs started by tools while
    // someone works on the machine; apps activate as usual.
    let attributes = attributes.with_active(std::env::var_os("DRAWNUI_NO_ACTIVATE").is_none_or(|v| v != "1"));
    // iOS, Android: the window is the screen (winit would make a UIWindow of the size asked for).
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let attributes = attributes.with_inner_size(LogicalSize::new(size.0, size.1));
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let _ = size;
    event_loop.set_control_flow(ControlFlow::Wait);
    // iOS and Android make windows only once the app runs: the window comes with the first `resumed`.
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        // iOS: the scene delegate the app's Info.plist names, known before UIKit looks for it.
        #[cfg(target_os = "ios")]
        crate::ios_scene::register();
        let mut launch = ios::Launch { attributes: Some(attributes), make, proxy: event_loop.create_proxy(), desktop: None };
        event_loop.run_app(&mut launch).expect("event loop failed");
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        #[cfg(not(target_os = "macos"))]
        let (window, presenter) = Presenter::new(&event_loop, attributes);
        #[cfg(target_os = "macos")]
        #[allow(deprecated)]
        let (window, presenter) = Presenter::new(event_loop.create_window(attributes).expect("no window"), skia::Color::TRANSPARENT);
        let mut desktop = Desktop::new(window, presenter, make(), event_loop.create_proxy());
        event_loop.run_app(&mut desktop).expect("event loop failed");
    }
}

#[cfg(not(windows))]
fn system_theme(theme: winit::window::Theme) -> crate::SystemTheme {
    match theme {
        winit::window::Theme::Light => crate::SystemTheme::Light,
        winit::window::Theme::Dark => crate::SystemTheme::Dark,
    }
}

/// The largest area the app can draw in, pixels, for the GPU resource cache budget
/// (`set_gpu_resource_cache_bytes`); it stays the same while the window is resized. Desktop: the
/// monitor the window is on (the window when the system names none). iOS: the window's safe area,
/// the screen's. Android: the window, until `report_safe_area` takes the system bars off.
fn report_screen(window: &Window) {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let size = window.current_monitor().map(|monitor| monitor.size()).filter(|s| s.width > 0 && s.height > 0).unwrap_or_else(|| window.inner_size());
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let size = window.inner_size();
    crate::set_screen_pixels(size.width, size.height);
}

impl Desktop {
    /// Closes the popup windows (desktop), when there are any. Their windows go at once: a
    /// title-bar drag on Windows runs a modal move loop that never reaches `about_to_wait`, where
    /// `sync_popups` would drop them.
    fn close_popups(&mut self) {
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        if !self.popups.is_empty() {
            self.app.close_popup_windows();
            self.popups.clear();
            self.redraw();
        }
    }

    fn new(window: Window, presenter: Presenter, mut app: Box<dyn App>, proxy: EventLoopProxy<Arrived>) -> Self {
        #[cfg(feature = "designer")]
        let shown_size = window.inner_size();
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let ticker = ticker::Ticker::new(proxy.clone(), &window);
        // macOS before 14 has no display link for the window: the monitor's rate, from winit.
        #[cfg(target_os = "macos")]
        if ticker.is_none()
            && let Some(mhz) = window.current_monitor().and_then(|monitor| monitor.refresh_rate_millihertz()).filter(|&mhz| mhz >= 20_000)
        {
            crate::set_display_refresh_rate(mhz as f64 / 1000.0);
        }
        #[cfg(windows)]
        exe_icon(&window);
        #[cfg(target_os = "linux")]
        file_icon(&window);
        crate::gpu::set_gl_reorder(app.gpu_reorder());
        report_screen(&window);
        #[cfg(not(target_os = "android"))]
        eprintln!("drawnui: GPU resource cache budget {} MB", crate::resolve_gpu_resource_cache_bytes(crate::screen_pixels()) >> 20);
        let gpu = presenter.gpu();
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
        let pacing = Pacing::new(&window);

        // The desktop has no keyboard navigation but ours: Tab, arrows in groups, Enter / Space,
        // Escape, the focus ring; it needs the accessibility snapshot, also for screen readers.
        let mut host = Host { bake_workers: true, keyboard_navigation: true, accessibility_on: true, ..Host::default() };
        // Popup windows in windows of their own, except on Wayland (a window cannot place itself
        // there; they stay on the canvas) and on phones.
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            host.popup_windows_on = !matches!(window.window_handle().map(|h| h.as_raw()), Ok(RawWindowHandle::Wayland(_)));
        }
        let waking = std::sync::Mutex::new(proxy.clone());
        // A frame asked for from another thread comes to the event loop as an event.
        host.on_frame_requested(move || {
            let _ = waking.lock().map(|proxy| proxy.send_event(Arrived::Wake));
        });
        app.init(&mut host);
        // A popup the app closes leaves the screen at once, also when the code that closed it then
        // blocks (a file dialog opened from a menu line).
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let popup_handles = {
            let handles = PopupHandles::default();
            let windows = handles.clone();
            app.popup_window_hider(Box::new(move |id| {
                if let Some(window) = windows.borrow().iter().find(|(i, _)| *i == id).and_then(|(_, w)| w.upgrade()) {
                    window.set_visible(false);
                }
            }));
            handles
        };
        // The system's light / dark appearance as it is now (`Ui::on_system_theme_changed`).
        // Windows: read from the setting itself, and again on every change the system announces
        // (winit's own value keeps the first change only: uxtheme hands it a cached answer).
        #[cfg(windows)]
        {
            app.system_theme(win::apps_theme());
            win::watch_theme(&window, proxy.clone());
        }
        #[cfg(not(windows))]
        if let Some(theme) = window.theme() {
            app.system_theme(system_theme(theme));
        }
        // A press on the title bar closes popup windows, also without a move (Windows hears it in
        // the window subclass above).
        #[cfg(target_os = "macos")]
        mac_watch_mouse(&window, proxy.clone());
        // No screen reader until AccessKit hears a client (`access_event`).
        #[cfg(not(target_os = "emscripten"))]
        app.screen_reader_running(false);
        #[cfg(target_os = "android")]
        let size = window.inner_size();
        let cpu = (app.rendering_mode() == RenderingModeType::Default).then(|| CpuFrames { gpu: Gpu::raster(), surface: None });

        let image_loads = ImageLoads::default();
        let mut desktop = Desktop {
            app,
            host,
            #[cfg(target_os = "ios")]
            _keyboard: keyboard::Observer::start(&proxy),
            #[cfg(any(target_os = "ios", target_os = "android"))]
            keyboard_top: f32::INFINITY,
            #[cfg(target_os = "ios")]
            keyboard_edge: f64::INFINITY,
            #[cfg(target_os = "android")]
            ime_read: None,
            #[cfg(target_os = "android")]
            ime_next: None,
            images: image_workers(proxy.clone(), image_loads.clone()),
            image_loads,
            bakes: bake_workers(proxy.clone()),
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            popups: Vec::new(),
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            popup_handles,
            #[cfg(windows)]
            popup_raster: None,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            focus: None,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            focus_lost: false,
            surface: None,
            gpu,
            cpu,
            presenter,
            access: None,
            access_nodes: Vec::new(),
            access_focus: host_access::ROOT,
            proxy,
            window,
            occluded: false,
            #[cfg(feature = "designer")]
            shown_size,
            suspended: false,
            shown: true,
            #[cfg(any(target_os = "ios", target_os = "android"))]
            touch: None,
            #[cfg(any(target_os = "ios", target_os = "android"))]
            safe_area: crate::Thickness::default(),
            #[cfg(target_os = "android")]
            insets_read: false,
            #[cfg(target_os = "android")]
            frame_posted: false,
            #[cfg(target_os = "android")]
            frame_wanted: false,
            #[cfg(target_os = "android")]
            ime_open: false,
            ime_field: None,
            #[cfg(target_os = "android")]
            vsync_ns: None,
            #[cfg(target_os = "android")]
            vsync: android::VsyncClock::new(),
            #[cfg(target_os = "android")]
            vsync_drawn: 0,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            ticker,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            frame_wanted: false,
            #[cfg(any(target_os = "ios", target_os = "android"))]
            rotation: None,
            start: Instant::now(),
            wake: None,
            resized_at: None,
            cursor: (0.0, 0.0),
            #[cfg(target_os = "macos")]
            mac_over: None,
            #[cfg(target_os = "macos")]
            momentum_cut: false,
            #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
            window_pressed_at: None,
            #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
            frame_press_due: None,
            pressed: None,
            modifiers: Modifiers::default(),
            ime_composing: false,
            stats: Stats::default(),
            #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
            pacing,
            #[cfg(target_os = "android")]
            size,
        };
        #[cfg(any(target_os = "ios", target_os = "android"))]
        desktop.report_safe_area();
        desktop.deliver_assets();
        desktop.redraw();
        desktop
    }

    /// What a screen reader asked for (AccessKit). Connecting turns the snapshot on (the app builds
    /// it only while someone reads it); Click is the overlay's activation, a tap at the node's
    /// center (UI Automation Invoke, VoiceOver press).
    fn access_event(&mut self, event: accesskit_winit::WindowEvent) {
        use accesskit_winit::WindowEvent as Access;
        match event {
            Access::InitialTreeRequested => {
                self.app.screen_reader_running(true);
                self.send_access_tree();
            }
            Access::ActionRequested(request) => {
                let id = host_access::snapshot_id(request.target_node);
                match (request.action, id) {
                    (accesskit::Action::Click, Some(id)) => self.app.accessibility_activate(id),
                    (accesskit::Action::ShowContextMenu, Some(id)) => {
                        self.app.accessibility_context_menu(id);
                    }
                    (accesskit::Action::Focus, Some(id)) => {
                        if let Some(previous) = host_access::snapshot_id(self.access_focus) {
                            self.app.accessibility_focus(previous, false);
                        }
                        self.access_focus = request.target_node;
                        self.app.accessibility_focus(id, true);
                        self.send_access_tree();
                    }
                    (accesskit::Action::Increment, Some(id)) => self.app.accessibility_adjust(id, true),
                    (accesskit::Action::Decrement, Some(id)) => self.app.accessibility_adjust(id, false),
                    (accesskit::Action::ScrollIntoView, Some(id)) => self.app.accessibility_scroll_into_view(id),
                    // AccessKit names the way the view moves: ScrollDown shows what is below.
                    (accesskit::Action::ScrollDown, Some(id)) => self.app.accessibility_scroll(id, 0.0, 1.0),
                    (accesskit::Action::ScrollUp, Some(id)) => self.app.accessibility_scroll(id, 0.0, -1.0),
                    (accesskit::Action::ScrollRight, Some(id)) => self.app.accessibility_scroll(id, 1.0, 0.0),
                    (accesskit::Action::ScrollLeft, Some(id)) => self.app.accessibility_scroll(id, -1.0, 0.0),
                    (accesskit::Action::SetValue, Some(id)) => {
                        if let Some(accesskit::ActionData::NumericValue(value)) = request.data {
                            self.app.accessibility_set_value(id, value);
                        }
                    }
                    _ => {}
                }
            }
            // The snapshot stays on: the keyboard navigation reads it too.
            Access::AccessibilityDeactivated => self.app.screen_reader_running(false),
        }
    }

    /// The whole tree to the adapter, when a screen reader is connected.
    fn send_access_tree(&mut self) {
        let (title, scale, focus, nodes) = (self.window.title(), self.window.scale_factor(), self.access_focus, &self.access_nodes);
        if let Some(access) = &mut self.access {
            access.update_if_active(|| host_access::tree(&title, nodes, scale, focus));
        }
    }

    /// Asks for a frame.
    fn redraw(&mut self) {
        // macOS 14+, iOS: the frame is drawn at the display link's next tick.
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(ticker) = &self.ticker {
            self.frame_wanted = true;
            ticker.run(!self.suspended);
            return;
        }
        // Android: the frame waits for the next vsync (Choreographer), as C# Super.Android does.
        #[cfg(target_os = "android")]
        {
            self.frame_wanted = true;
            if !self.frame_posted && !self.suspended {
                self.frame_posted = android::post_frame(&self.proxy);
                if !self.frame_posted {
                    self.frame_wanted = false;
                    self.window.request_redraw();
                }
            }
            return;
        }
        // A driver that ignores vsync: the frame waits for one refresh after the last one.
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
        if let Some(at) = self.pacing.hold(Instant::now()) {
            self.pacing.due = Some(at);
            return;
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.window.request_redraw();
    }

    /// The size of what is drawn, pixels: the whole window. On iOS winit's `inner_size` is the
    /// safe area; the app draws under the status bar and the home indicator, and is told the
    /// safe area (`App::safe_insets`) to keep its content out of them.
    fn surface_size(&self) -> winit::dpi::PhysicalSize<u32> {
        #[cfg(target_os = "ios")]
        return self.window.outer_size();
        #[cfg(not(target_os = "ios"))]
        self.window.inner_size()
    }

    /// Android: the safe area, the system bars and the display cutout as insets in points (the
    /// window is edge to edge), given to the app when it changes. Read once after each resize or
    /// resume; until the decor view has its insets, at every frame.
    /// The soft keyboard's top edge on the screen moved (`f64::INFINITY`: closed), points on iOS:
    /// the app hears what part of the canvas stays visible.
    #[cfg(target_os = "ios")]
    fn keyboard_top(&mut self, top: f64) {
        self.keyboard_edge = top;
        let scale = self.window.scale_factor();
        // The canvas starts at the window's top (edge to edge), not at the safe area's, which
        // is what `inner_position` reports on iOS (62 points lower on an iPhone 16 Pro).
        let origin = self.window.outer_position().map_or(0.0, |p| p.y as f64);
        // The canvas's height, the whole window (`inner_size` is the safe area's: a closed keyboard
        // would cover the canvas below it).
        let height = self.surface_size().height as f32;
        let bottom = if top.is_finite() { (top * scale - origin) as f32 } else { f32::INFINITY };
        self.report_keyboard(bottom.min(height), height);
    }

    /// The canvas is visible down to `bottom` pixels (its height when no keyboard covers it).
    #[cfg(any(target_os = "ios", target_os = "android"))]
    fn report_keyboard(&mut self, bottom: f32, height: f32) {
        let bottom = bottom.clamp(0.0, height);
        if (bottom - self.keyboard_top).abs() < 1.0 {
            return;
        }
        self.keyboard_top = bottom;
        // Closed is told as infinite: the app may still be laid out for the size before a turn.
        self.app.keyboard_cover(0.0, if bottom >= height { f32::INFINITY } else { bottom });
        self.redraw();
    }

    /// Android: the soft keyboard's inset, read while a text field has the keyboard and a little
    /// after: every 120 ms at most, the loop woken for it without drawing a frame.
    ///
    /// A poll, not an event, because there is no event to take: GameActivity does report inset
    /// changes (android-activity `MainEvent::InsetsChanged`), but winit 0.30 consumes that event
    /// and drops it ("TODO: handle Android InsetsChanged notification"), and android-activity
    /// 0.6.1 has no public insets API or listener of its own. A listener in a patched
    /// android-activity works (tried on the BV8800) but would not exist for crates.io users of
    /// drawnui. Upgrade path: once winit forwards InsetsChanged (or android-activity exposes a
    /// listener), read `ime_inset()` on that event and remove this poll.
    #[cfg(target_os = "android")]
    fn poll_ime_inset(&mut self) {
        let height = self.window.inner_size().height as f32;
        // A text field has the keyboard, or the keyboard is still over the canvas (closing).
        if !self.ime_open && self.keyboard_top >= height {
            self.ime_read = None;
            return;
        }
        // Read again while it may still move: the loop wakes for it without drawing a frame.
        let now = Instant::now();
        self.ime_next = Some(now + Duration::from_millis(120));
        if self.ime_read.is_some_and(|at| now.duration_since(at) < Duration::from_millis(120)) {
            return;
        }
        self.ime_read = Some(now);
        if let Some(inset) = android::ime_inset() {
            self.report_keyboard(height - inset.max(0) as f32, height);
        }
    }

    #[cfg(target_os = "android")]
    fn report_safe_area(&mut self) {
        if self.insets_read {
            return;
        }
        // The display's rate from the system, read with the insets (start, resize, resume): known
        // before the first frame. Changes while the app runs come from Choreographer (API 30+).
        if let Some(hz) = android::display_refresh_rate() {
            crate::set_display_refresh_rate(hz);
        }
        let Some([left, top, right, bottom]) = android::system_insets() else { return };
        self.insets_read = true;
        // The GPU budget counts the area the app draws in, without the system bars.
        let size = self.window.inner_size();
        let width = (size.width as i32 - left.max(0) - right.max(0)).max(0) as u32;
        let height = (size.height as i32 - top.max(0) - bottom.max(0)).max(0) as u32;
        crate::set_screen_pixels(width, height);
        // Logged when it changes (the insets are read again after every resize and resume).
        static LOGGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let budget = crate::resolve_gpu_resource_cache_bytes(crate::screen_pixels());
        if LOGGED.swap(budget, std::sync::atomic::Ordering::Relaxed) != budget {
            android::log(&format!("drawnui: GPU resource cache budget {} MB ({width} x {height} pixels)", budget >> 20));
        }
        let scale = self.window.scale_factor();
        let points = |px: i32| (px.max(0) as f64 / scale) as f32;
        let insets = crate::Thickness { left: points(left), top: points(top), right: points(right), bottom: points(bottom) };
        if insets != self.safe_area {
            android::log(&format!("drawnui: safe area {insets:?} points (scale {scale})"));
            self.safe_area = insets;
            self.app.safe_insets(insets);
            self.redraw();
        }
    }

    /// iOS: the safe area as insets in points, given to the app when it changes (start, rotation).
    #[cfg(target_os = "ios")]
    fn report_safe_area(&mut self) {
        let scale = self.window.scale_factor();
        let (Ok(safe), Ok(full)) = (self.window.inner_position(), self.window.outer_position()) else { return };
        let (safe_size, full_size) = (self.window.inner_size(), self.window.outer_size());
        let left = (safe.x - full.x).max(0) as f64;
        let top = (safe.y - full.y).max(0) as f64;
        let right = (full_size.width as f64 - safe_size.width as f64 - left).max(0.0);
        let bottom = (full_size.height as f64 - safe_size.height as f64 - top).max(0.0);
        let insets = crate::Thickness {
            left: (left / scale) as f32,
            top: (top / scale) as f32,
            right: (right / scale) as f32,
            bottom: (bottom / scale) as f32,
        };
        if insets != self.safe_area {
            self.safe_area = insets;
            self.app.safe_insets(insets);
            self.redraw();
        }
    }
}

/// A host warning: stderr on the desktop, logcat (tag `drawnui`) on Android, where stderr goes
/// nowhere.
macro_rules! warn {
    ($($arg:tt)*) => {{
        let line = format!($($arg)*);
        #[cfg(target_os = "android")]
        crate::host_desktop::android::log(&line);
        #[cfg(not(target_os = "android"))]
        eprintln!("drawnui: {line}");
    }};
}

/// Downloads an asset from the web on a thread of its own; the bytes come back as an event (empty
/// when it failed), which wakes the event loop.
#[cfg(feature = "http")]
fn download(id: u32, url: String, proxy: EventLoopProxy<Arrived>) {
    std::thread::spawn(move || {
        let bytes = fetch(&url, &|| false).unwrap_or_else(|e| {
            warn!("asset {url}: {e}");
            Vec::new()
        });
        let _ = proxy.send_event(Arrived::Asset(id, bytes));
    });
}

/// What a dropped load reports instead of its bytes.
const DROPPED: &str = "dropped: no control waits for it";

/// The bytes at a web address (redirects followed, 256 MB at most), on the calling thread. A
/// download that is `dropped` meanwhile stops between two chunks.
#[cfg(feature = "http")]
fn fetch(url: &str, dropped: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut request = ureq::get(url);
    if let Some(agent) = crate::Images::user_agent_for(url) {
        request = request.header("User-Agent", agent);
    }
    let mut response = request.call().map_err(|e| e.to_string())?;
    // Files that expire keep the server's lifetime (Cache-Control max-age) on disk.
    if crate::image_disk_cache::expires(url)
        && let Some(age) = response.headers().get("cache-control").and_then(|v| v.to_str().ok()).and_then(max_age)
    {
        crate::image_disk_cache::note_server_age(url, std::time::Duration::from_secs(age));
    }
    let mut reader = response.body_mut().with_config().limit(256 << 20).reader();
    let (mut bytes, mut chunk) = (Vec::new(), vec![0u8; 64 << 10]);
    loop {
        if dropped() {
            return Err(DROPPED.into());
        }
        match reader.read(&mut chunk).map_err(|e| e.to_string())? {
            0 => return Ok(bytes),
            n => bytes.extend_from_slice(&chunk[..n]),
        }
    }
}

/// The `max-age` seconds of a Cache-Control value (`no-store` / `no-cache` give 0).
#[cfg(feature = "http")]
fn max_age(value: &str) -> Option<u64> {
    let parts = value.split(',').map(str::trim);
    let mut age = None;
    for part in parts {
        if part.eq_ignore_ascii_case("no-store") || part.eq_ignore_ascii_case("no-cache") {
            return Some(0);
        }
        if let Some(v) = part.strip_prefix("max-age=") {
            age = v.trim_matches('"').parse().ok();
        }
    }
    age
}

/// An image source's bytes: a web address is downloaded (feature `http`), anything else is a file
/// of the app.
fn read_image_source(path: &str, dropped: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    let web = path.starts_with("http://") || path.starts_with("https://");
    #[cfg(feature = "http")]
    if web {
        return fetch(path, dropped);
    }
    let _ = dropped;
    #[cfg(not(feature = "http"))]
    if web {
        return Err("a web address needs drawnui's \"http\" feature".into());
    }
    read_app_file(path).map_err(|e| e.to_string())
}

/// A picture decoded, and the downloaded bytes the disk cache should keep. A picture from the web
/// comes from the disk cache when it holds it (a cached file that no longer decodes is deleted
/// and downloaded again); a download that decodes is returned for saving (feature `http`).
pub(crate) fn load_image(path: &str, dropped: &dyn Fn() -> bool, decode: impl Fn(&[u8]) -> Option<Decoded>) -> (Option<Decoded>, Option<Vec<u8>>) {
    #[cfg(feature = "http")]
    let web = crate::image_disk_cache::enabled() && (path.starts_with("http://") || path.starts_with("https://"));
    #[cfg(not(feature = "http"))]
    let web = false;
    #[cfg(feature = "http")]
    if web && let Some(bytes) = crate::image_disk_cache::load(path) {
        match decode(&bytes) {
            Some(decoded) => return (Some(decoded), None),
            None => crate::image_disk_cache::forget(path),
        }
    }
    match read_image_source(path, dropped) {
        // Dropped while it downloaded: not decoded either.
        Ok(_) if dropped() => (None, None),
        Ok(bytes) => {
            let decoded = decode(&bytes);
            let save = (web && decoded.is_some()).then_some(bytes);
            (decoded, save)
        }
        Err(e) => {
            if e != DROPPED {
                warn!("image {path}: {e}");
            }
            (None, None)
        }
    }
}

/// The image requests the workers have, each with whether it was dropped (`Host::cancel_image`):
/// a dropped one still waiting is skipped, one downloading stops, and none is answered.
type ImageLoads = Arc<Mutex<std::collections::HashMap<u32, bool>>>;

/// The threads that read and decode image files, so the frame thread never does: one per spare
/// core, at most as many as the manager has requests out (`Images::MAX_IN_FLIGHT`), which also
/// keeps the queue that short. Every answer wakes the event loop: an idle app gets the frame
/// that shows the picture.
fn image_workers(proxy: EventLoopProxy<Arrived>, loads: ImageLoads) -> Sender<ImageRequest> {
    let (requests, queue) = mpsc::channel::<ImageRequest>();
    let queue = Arc::new(Mutex::new(queue));
    let spare = std::thread::available_parallelism().map_or(1, |cores| cores.get() - 1);
    for _ in 0..spare.clamp(1, Images::MAX_IN_FLIGHT) {
        let (queue, proxy, loads) = (queue.clone(), proxy.clone(), loads.clone());
        std::thread::spawn(move || {
            loop {
                // The sender is gone with the window.
                let Ok(request) = queue.lock().expect("an image worker panicked").recv() else { break };
                let id = request.id;
                let dropped = || loads.lock().map(|l| l.get(&id).copied().unwrap_or(false)).unwrap_or(false);
                if dropped() {
                    loads.lock().map(|mut l| l.remove(&id)).ok();
                    continue;
                }
                // A source is a URL: what follows `#` is not part of the file name.
                let path = request.source.split('#').next().unwrap_or_default();
                let (decoded, save) = load_image(path, &dropped, |bytes| match request.frames {
                    true => Images::decode_frames(bytes),
                    false => Images::decode(bytes, request.width, request.height),
                });
                let was_dropped = loads.lock().map(|mut l| l.remove(&id)).ok().flatten().unwrap_or(false);
                if !was_dropped && proxy.send_event(Arrived::Image(id, decoded)).is_err() {
                    break;
                }
                // Saved after the picture went to the frame: the write never delays it.
                #[cfg(feature = "http")]
                if let Some(bytes) = save {
                    crate::image_disk_cache::store(path, &bytes);
                }
                let _ = save;
            }
        });
    }
    requests
}

/// The threads that draw ImageDoubleBuffered pictures into bitmaps, so the frame thread does not
/// (DrawnUI OffscreenBake workers: half the cores, 2 to 4). Every answer wakes the event loop.
fn bake_workers(proxy: EventLoopProxy<Arrived>) -> Sender<BakeRequest> {
    let (requests, queue) = mpsc::channel::<BakeRequest>();
    let queue = Arc::new(Mutex::new(queue));
    let cores = std::thread::available_parallelism().map_or(2, |cores| cores.get());
    for _ in 0..(cores / 2).clamp(2, 4) {
        let (queue, proxy) = (queue.clone(), proxy.clone());
        std::thread::spawn(move || {
            loop {
                // The sender is gone with the window.
                let Ok(request) = queue.lock().expect("a bake worker panicked").recv() else { break };
                if proxy.send_event(Arrived::Baked(request.id, request.bake())).is_err() {
                    break;
                }
            }
        });
    }
    requests
}

impl Desktop {
    /// The clock of frames and input events alike.
    fn now_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    fn deliver_assets(&mut self) {
        for (id, url) in std::mem::take(&mut self.host.requests) {
            #[cfg(feature = "http")]
            if url.starts_with("http://") || url.starts_with("https://") {
                download(id, url, self.proxy.clone());
                continue;
            }
            match read_app_file(&url) {
                Ok(bytes) => self.app.asset(id, bytes),
                Err(e) => {
                    warn!("asset {url}: {e}");
                    self.app.asset(id, Vec::new());
                }
            }
            self.redraw();
        }
        if let Ok(mut loads) = self.image_loads.lock() {
            for id in self.host.image_cancels.drain(..) {
                if let Some(dropped) = loads.get_mut(&id) {
                    *dropped = true;
                }
            }
            for request in &self.host.images {
                loads.insert(request.id, false);
            }
        }
        for request in std::mem::take(&mut self.host.images) {
            // The workers end only with the window.
            let _ = self.images.send(request);
        }
        for request in self.host.bakes.drain(..) {
            let _ = self.bakes.send(request);
        }
    }

    /// Tells the app it is shown or hidden, once per change. A phone's app has the keyboard
    /// exactly while it is shown (`App::window_focus`).
    fn report_visible(&mut self, visible: bool) {
        if visible != self.shown {
            self.shown = visible;
            self.app.visibility(visible);
            // Hidden: no frame comes, so the timer loop takes over at once (`run_due` in
            // `new_events`): due timers and a background game loop run, the rest sleeps.
            if !visible {
                self.wake = Some(Instant::now());
            }
            #[cfg(any(target_os = "ios", target_os = "android"))]
            self.app.window_focus(visible);
        }
    }

    fn draw(&mut self) {
        // A tool asked for a frame while the window shows none: drawn off screen, not shown.
        #[cfg(feature = "designer")]
        if self.occluded && self.app.take_hidden_frame_request() {
            self.hidden_frame();
            return;
        }
        // Hidden (minimized, fully covered): no frame; the timer loop runs what is due
        // (`report_visible`). Windows still delivers paints to a minimized window.
        if self.occluded || self.suspended {
            return;
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        self.report_safe_area();
        let (size, clock) = (self.surface_size(), self.start);
        // Only layout waits (a list measuring rows ahead at rest): laid out at this tick, nothing
        // drawn or presented, unless what it changed shows.
        if self.app.layout_due() {
            let time_ms = clock.elapsed().as_secs_f64() * 1000.0;
            let scale = self.window.scale_factor() as f32;
            if !self.app.layout_tick(size.width as f32, size.height as f32, scale, time_ms) {
                // macOS, iOS and Android ask for the next tick from the display (display link,
                // Choreographer). Elsewhere a redraw that presents nothing comes back at once: the
                // next tick waits one display refresh.
                #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
                self.redraw();
                #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
                {
                    let period = Duration::from_secs_f64(1.0 / crate::display_refresh_rate().max(1.0) as f64);
                    self.wake = Some(Instant::now() + period);
                }
                return;
            }
        }
        // Metal: taking the next drawable waits for the compositor (about a vsync when frames run
        // back to back), so what needs no drawable runs first, or the wait adds to the frame and
        // it is shown a vsync late (drawnui-cross 6k, C# 416af16e). The wait is not frame work.
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let (prepared_at, prepared_ms) = {
            let at = Instant::now();
            let time_ms = (at - clock).as_secs_f64() * 1000.0;
            let scale = self.window.scale_factor() as f32;
            self.app.prepare(size.width as f32, size.height as f32, scale, time_ms);
            (at, time_ms)
        };
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let waiting = Instant::now();
        let Some(surface) = self.presenter.begin(&mut self.gpu, &mut self.surface, size.width.max(1), size.height.max(1)) else {
            // No drawable (the window is hidden): the next event that wants a frame asks again.
            return;
        };
        let frame_start = Instant::now();
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let time_ms = (frame_start - clock).as_secs_f64() * 1000.0;
        // The frame runs at the time it was prepared at; its work is counted without the wait.
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let (frame_start, time_ms) = (prepared_at + (frame_start - waiting), prepared_ms);
        // Paced frames: animations step with the frame's slot on the refresh grid, not with the
        // moment the wake-up came (a timer is late by up to a millisecond).
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
        let time_ms = self.pacing.frame(frame_start).map_or(time_ms, |slot| (slot - clock).as_secs_f64() * 1000.0);
        // Android: animations step with the vsync the frame is shown on (the callback's vsync plus
        // one period), not with the time this frame happens to start: scheduling noise would be
        // movement jitter (C# Super.Android VsyncFrameTimeNanos).
        #[cfg(target_os = "android")]
        let time_ms = self.vsync_ns.take().map_or(time_ms, |ns| self.vsync.frame_ms(ns, time_ms));
        let (width, height, scale) = (size.width as f32, size.height as f32, self.window.scale_factor() as f32);
        let more = match &mut self.cpu {
            None => self.app.frame(&mut Frame { surface, gpu: &mut self.gpu, width, height, scale, time_ms, host: &mut self.host }),
            Some(cpu) => {
                let Some((pixels, gpu)) = cpu.frame(size.width.max(1) as i32, size.height.max(1) as i32) else { return };
                let more = self.app.frame(&mut Frame { surface: pixels, gpu, width, height, scale, time_ms, host: &mut self.host });
                let mut paint = skia::Paint::default();
                paint.set_blend_mode(skia::BlendMode::Src);
                pixels.draw(surface.canvas(), (0, 0), skia::SamplingOptions::default(), Some(&paint));
                more
            }
        };
        self.presenter.end_frame(&mut self.gpu, &mut self.surface);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        self.draw_popups(time_ms);
        // A new accessibility snapshot (built only while a screen reader is connected).
        if let Some(nodes) = self.host.accessibility.take() {
            self.access_focus = host_access::refocus(&nodes, self.access_focus, height / scale.max(0.1));
            self.access_nodes = nodes;
            self.send_access_tree();
        }
        // While the window is resized, a frame is presented only once the GPU ran it: presented
        // with work still on the GPU, it made the next resize wait 0.8 to 2.6 s on Windows (DWM;
        // Intel Arc), the window lagged behind the mouse. Other frames keep the GPU running behind.
        if self.resized_at.is_some_and(|at| at.elapsed() < RESIZE_SYNC) {
            self.gpu.finish();
        }
        self.stats.frame(frame_start, time_ms);
        // A GPU reset lost the context: a new one, and the next frame draws everything again
        // (`Ui` drops what lived on the old one, DrawnUI GraphicContextMismatch).
        if self.gpu.lost() {
            self.recreate_gpu();
            self.redraw();
            return;
        }
        self.presenter.present(&mut self.surface);
        self.deliver_assets();
        self.apply_input_requests();
        #[cfg(feature = "designer")]
        self.focus_window_if_asked();
        let wake = self.host.wake_ms.take().filter(|_| !more);
        self.wake = wake.map(|ms| self.start + Duration::from_secs_f64(ms / 1000.0));
        if more {
            self.redraw();
        }
    }
}

impl Desktop {
    /// Feature `designer`: a frame of the app drawn off screen at the window's last shown size
    /// while the window is minimized or covered (`Waker::request_hidden_frame`); nothing is shown.
    #[cfg(feature = "designer")]
    fn hidden_frame(&mut self) {
        let size = self.shown_size;
        let Some(mut surface) = self.gpu.offscreen(size.width.max(1) as i32, size.height.max(1) as i32) else { return };
        let time_ms = self.start.elapsed().as_secs_f64() * 1000.0;
        let (width, height, scale) = (size.width.max(1) as f32, size.height.max(1) as f32, self.window.scale_factor() as f32);
        self.app.frame(&mut Frame { surface: &mut surface, gpu: &mut self.gpu, width, height, scale, time_ms, host: &mut self.host });
        self.deliver_assets();
        self.apply_input_requests();
        self.focus_window_if_asked();
    }

    /// Feature `designer`: `Host::request_window_focus` after a frame: back from the taskbar, in
    /// front.
    #[cfg(feature = "designer")]
    fn focus_window_if_asked(&mut self) {
        if std::mem::take(&mut self.host.window_focus_requested) {
            // winit's own restore did not bring a minimized window back on Windows.
            #[cfg(windows)]
            win::restore_to_front(&self.window);
            #[cfg(not(any(windows, target_os = "ios", target_os = "android")))]
            {
                self.window.set_minimized(false);
                self.window.focus_window();
            }
        }
    }

    /// A new GPU context on the same window after the GPU lost the old one; the window surface
    /// is made again at the next frame.
    fn recreate_gpu(&mut self) {
        warn!("the GPU context was lost, making a new one");
        self.surface = None;
        let gpu = self.presenter.gpu_after(&self.window, &mut self.gpu);
        self.gpu = gpu;
    }

    /// The cursor and the IME follow what the app asked for during the frame.
    fn apply_input_requests(&mut self) {
        for url in self.host.urls.drain(..) {
            open_url(&url);
        }
        if let Some(text) = self.host.clipboard.take() {
            clipboard::set(&text);
        }
        if std::mem::take(&mut self.host.paste)
            && let Some(text) = clipboard::get()
        {
            self.key(KeyKind::Char, "", &text, false);
        }
        if let Some(cursor) = self.host.cursor.take() {
            let icon = match cursor {
                Cursor::Default => CursorIcon::Default,
                Cursor::Pointer => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::ResizeLeftRight => CursorIcon::ColResize,
                Cursor::ResizeUpDown => CursorIcon::RowResize,
            };
            self.window.set_cursor(icon);
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            for popup in &self.popups {
                popup.window.set_cursor(icon);
            }
        }
        if let Some(area) = self.host.text_input.take() {
            // The IME composes over the focused editor; games and plain controls get raw keys. It
            // opens again only for another field: a field that moved (a scroll) only moves its
            // area, else the keyboard's text would be reset while typing.
            let field = area.map(|_| self.host.text_input_node);
            let reopened = field != self.ime_field;
            self.ime_field = field;
            // Android: the keyboard's text field is set up for the new field before the keyboard
            // shows, and emptied when it closes, so no text of one field reaches the next.
            #[cfg(target_os = "android")]
            if reopened {
                self.ime_open = area.is_some();
                if self.ime_open {
                    android::open_text_input();
                } else {
                    android::close_text_input();
                }
            }
            if reopened {
                self.window.set_ime_allowed(area.is_some());
            }
            if let Some(r) = area {
                self.window.set_ime_cursor_area(LogicalPosition::new(r.left, r.top), LogicalSize::new(r.width(), r.height()));
            }
        }
        // A tap on the focused field: its keyboard shows again (Android: Back closed it, or the
        // app was in the background; the field kept the focus, so nothing else reopens it).
        if std::mem::take(&mut self.host.text_input_reshow) && self.ime_field.is_some_and(|f| f.is_some()) {
            self.window.set_ime_allowed(true);
        }
    }

    /// Android: what the soft keyboard did to its text field (GameTextInput, which winit does not
    /// read) reaches the editor as the web host's hidden textarea sends it: deleted characters as
    /// Backspace, typed text as `KeyKind::Char`, a line break as Enter. A composition (Chinese,
    /// Japanese) comes when it is committed.
    #[cfg(target_os = "android")]
    fn take_soft_keyboard_text(&mut self) {
        let Some((deleted, typed)) = android::take_text_input() else { return };
        for _ in 0..deleted {
            self.key(KeyKind::Down, "Backspace", "", false);
            self.key(KeyKind::Up, "Backspace", "", false);
        }
        for (i, line) in typed.split('\n').enumerate() {
            // The soft keyboard's return key (a single-line editor submits and ends editing).
            if i > 0 {
                self.app.soft_return();
                self.sync_access_focus();
            }
            if !line.is_empty() {
                self.key(KeyKind::Char, "", line, false);
            }
        }
    }

    fn key(&mut self, kind: KeyKind, key: InputKey, text: &str, repeat: bool) -> bool {
        let used = self.app.key(kind, key, text, self.modifiers, repeat);
        self.sync_access_focus();
        self.redraw();
        used
    }

    /// A screen reader follows the keyboard: its focus is the node the keyboard is on.
    fn sync_access_focus(&mut self) {
        let focus = self.app.accessibility_focused_id().map_or(host_access::ROOT, host_access::node_id);
        if focus != self.access_focus {
            self.access_focus = focus;
            self.send_access_tree();
        }
    }
}

/// The exe's own icon (icon resource 1, which an app's build script embeds) on the title bar and
/// the taskbar, at the sizes the window's scale wants, as .NET does with `ApplicationIcon`. An exe
/// without one keeps the system default.
// ponytail: loaded once at the start scale; reload on ScaleFactorChanged if a move between
// monitors of different scale ever shows a blurry icon.
#[cfg(windows)]
fn exe_icon(window: &Window) {
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    let icon = |points: f64| {
        let px = (points * window.scale_factor()).round() as u32;
        winit::window::Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(px, px))).ok()
    };
    window.set_window_icon(icon(16.0));
    window.set_taskbar_icon(icon(32.0));
}

/// Linux: the window icon from the app's `icon.ico` (the file Windows embeds as the exe's icon),
/// next to the exe or in the working folder; Skia decodes its largest picture. X11 shows it on the
/// window and the task list; Wayland has no window icons (the desktop takes the icon of the app's
/// .desktop entry).
#[cfg(target_os = "linux")]
fn file_icon(window: &Window) {
    let Ok(bytes) = read_app_file("icon.ico") else { return };
    let Some(image) = skia::Image::from_encoded(skia::Data::new_copy(&bytes)) else { return };
    let (width, height) = (image.width(), image.height());
    let info = skia::ImageInfo::new((width, height), skia::ColorType::RGBA8888, skia::AlphaType::Unpremul, None);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    if image.read_pixels(&info, &mut rgba, width as usize * 4, (0, 0), skia::image::CachingHint::Disallow) {
        window.set_window_icon(winit::window::Icon::from_rgba(rgba, width as u32, height as u32).ok());
    }
}

/// macOS: the Dock and Cmd+Tab icon from the app's `icon.ico`, next to the exe or in the working
/// folder, as on Linux, for an app run as a bare executable (`cargo run`). An app bundle keeps the
/// icon its Info.plist names. Set at the first `resumed`: the Dock makes the app's tile when the
/// app becomes a regular app at launch and ignores an icon set before that.
#[cfg(target_os = "macos")]
fn dock_icon() {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{MainThreadMarker, NSBundle, NSData};
    if NSBundle::mainBundle().bundleIdentifier().is_some() {
        return;
    }
    let (Ok(bytes), Some(mtm)) = (read_app_file("icon.ico"), MainThreadMarker::new()) else { return };
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&bytes)) else { return };
    // SAFETY: an image the app owns, set on the main thread.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
}

/// Reads a file of the app. A relative path is the app's: next to the exe first, as .NET reads
/// from the app's base folder (an app started from Explorer or a shortcut has another working
/// folder), then the working folder (`cargo run` from the app's folder).
#[cfg(not(target_os = "android"))]
pub(crate) fn read_app_file(path: &str) -> std::io::Result<Vec<u8>> {
    let beside_exe = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(path)));
    match beside_exe {
        Some(file) if file.is_file() => std::fs::read(file),
        _ => std::fs::read(path),
    }
}

/// Android: a file of the app is an asset of the APK (`assets/<path>`).
#[cfg(target_os = "android")]
fn read_app_file(path: &str) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    let app = android_app().ok_or_else(|| Error::new(ErrorKind::NotFound, "no activity"))?;
    let name = std::ffi::CString::new(path).map_err(|e| Error::new(ErrorKind::InvalidInput, e))?;
    let mut asset = app.asset_manager().open(&name).ok_or_else(|| Error::new(ErrorKind::NotFound, path.to_owned()))?;
    let mut bytes = Vec::new();
    asset.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Android: the accelerometer's reading (x, y, z, m/s²) as the device's quarter turn. AOSP
/// OrientationEventListener's degrees (clockwise from the natural position; none while the device
/// lies nearly flat), then C# Super.Android's quarter `((degrees + 45) / 90) % 4`, where flat
/// (-1) counts as 0.
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
fn rotation_from_gravity(x: f32, y: f32, z: f32) -> i32 {
    let degrees = if (x * x + y * y) * 4.0 >= z * z { (90 - y.atan2(-x).to_degrees().round() as i32).rem_euclid(360) } else { -1 };
    (degrees + 45) / 90 % 4 * 90
}

/// iOS: CoreMotion's reading (x, y, z in g: gravity itself, where Android reads the force against
/// it) by the Android rule.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn rotation_from_core_motion(x: f64, y: f64, z: f64) -> i32 {
    rotation_from_gravity(-x as f32, -y as f32, -z as f32)
}

#[cfg(test)]
mod rotation_tests {
    use super::{rotation_from_core_motion, rotation_from_gravity};

    /// The reading of a device turned `degrees` clockwise from portrait and tilted back `back`.
    fn turned(degrees: f32, back: f32) -> i32 {
        let (a, b) = (degrees.to_radians(), back.to_radians());
        let g = 9.81 * b.cos();
        rotation_from_gravity(-g * a.sin(), g * a.cos(), 9.81 * b.sin())
    }

    #[test]
    fn gravity_snaps_to_quarters_at_45_degrees_as_drawnui_android() {
        for (degrees, quarter) in [(0.0, 0), (44.0, 0), (46.0, 90), (90.0, 90), (134.0, 90), (136.0, 180), (224.0, 180), (226.0, 270), (314.0, 270), (316.0, 0)] {
            assert_eq!(turned(degrees, 0.0), quarter, "{degrees}");
            assert_eq!(turned(degrees, 50.0), quarter, "{degrees}, tilted back");
        }
        // Nearly flat: no angle, which C# counts as portrait.
        assert_eq!(turned(90.0, 70.0), 0);
        assert_eq!(rotation_from_gravity(0.0, 0.0, 9.81), 0);
    }

    /// UIDevice's quarters, as C# maps them: LandscapeRight (front camera on the right) 90,
    /// LandscapeLeft 270, face up 0.
    #[test]
    fn core_motion_gives_the_quarters_of_drawnui_ios() {
        // Gravity in g: portrait, LandscapeRight, upside down, LandscapeLeft, face up.
        let readings = [(0.0, -1.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (-1.0, 0.0, 0.0), (0.0, 0.0, -1.0)];
        let map: Vec<i32> = readings.iter().map(|&(x, y, z)| rotation_from_core_motion(x, y, z)).collect();
        assert_eq!(map, [0, 90, 180, 270, 0]);
    }
}

/// Android: the accelerometer, read as C# Super.Android's OrientationEventListener reads it
/// (SensorDelay.Normal: every 200 ms), on `android_main`'s looper; a new quarter goes to the
/// event loop. On only while a control listens and the app is in front.
#[cfg(target_os = "android")]
mod rotation {
    use std::{
        cell::Cell,
        ffi::{c_int, c_void},
    };

    use ndk_sys as sys;
    use winit::event_loop::EventLoopProxy;

    use super::Arrived;

    struct State {
        proxy: EventLoopProxy<Arrived>,
        queue: Cell<*mut sys::ASensorEventQueue>,
        last: Cell<i32>,
    }

    pub(super) struct Sensor {
        sensor: *const sys::ASensor,
        state: Box<State>,
    }

    impl Sensor {
        pub fn start(proxy: &EventLoopProxy<Arrived>) -> Option<Self> {
            let state = Box::new(State { proxy: proxy.clone(), queue: Cell::new(std::ptr::null_mut()), last: Cell::new(-1) });
            // SAFETY: NDK sensor calls on android_main's thread, which has a looper; the queue
            // calls back with `state`, which lives until the queue is destroyed in Drop.
            unsafe {
                let manager = sys::ASensorManager_getInstance();
                let looper = sys::ALooper_forThread();
                if manager.is_null() || looper.is_null() {
                    return None;
                }
                let sensor = sys::ASensorManager_getDefaultSensor(manager, sys::ASENSOR_TYPE_ACCELEROMETER as c_int);
                if sensor.is_null() {
                    return None;
                }
                let queue = sys::ASensorManager_createEventQueue(manager, looper, 0, Some(on_events), &*state as *const State as *mut c_void);
                if queue.is_null() {
                    return None;
                }
                state.queue.set(queue);
                sys::ASensorEventQueue_enableSensor(queue, sensor);
                sys::ASensorEventQueue_setEventRate(queue, sensor, 200_000);
                Some(Self { sensor, state })
            }
        }
    }

    impl Drop for Sensor {
        fn drop(&mut self) {
            // SAFETY: the queue and sensor made in `start`; no callback comes after this.
            unsafe {
                let queue = self.state.queue.get();
                sys::ASensorEventQueue_disableSensor(queue, self.sensor);
                sys::ASensorManager_destroyEventQueue(sys::ASensorManager_getInstance(), queue);
            }
        }
    }

    unsafe extern "C" fn on_events(_fd: c_int, _events: c_int, data: *mut c_void) -> c_int {
        // SAFETY: `data` is the sensor's State, alive while its queue is (see `start`); the
        // events are plain C data, accelerometer ones with their vector in `data`.
        unsafe {
            let state = &*(data as *const State);
            let mut events: [sys::ASensorEvent; 8] = std::mem::zeroed();
            loop {
                let count = sys::ASensorEventQueue_getEvents(state.queue.get(), events.as_mut_ptr(), events.len());
                if count <= 0 {
                    break;
                }
                for event in &events[..count as usize] {
                    let v = event.__bindgen_anon_1.__bindgen_anon_1.data;
                    let degrees = super::rotation_from_gravity(v[0], v[1], v[2]);
                    if state.last.replace(degrees) != degrees {
                        let _ = state.proxy.send_event(Arrived::Rotation(degrees));
                    }
                }
            }
        }
        1
    }
}

/// iOS: the accelerometer through CoreMotion, read every 200 ms and turned into a quarter as on
/// Android. C# reads UIDevice's orientation (DrawnExtensions); read here, it stayed unknown on a
/// phone held still from launch, so one already in landscape was never seen. On only while a
/// control listens and the app is in front.
#[cfg(target_os = "ios")]
mod rotation {
    use std::cell::Cell;

    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
    use objc2_core_motion::CMMotionManager;
    use objc2_foundation::{NSObject, NSTimer};
    use winit::event_loop::EventLoopProxy;

    use super::Arrived;

    pub(crate) struct Target {
        proxy: EventLoopProxy<Arrived>,
        motion: Retained<CMMotionManager>,
        last: Cell<i32>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "DrawnUiRotation"]
        #[ivars = Target]
        pub(crate) struct Reader;

        impl Reader {
            #[unsafe(method(read:))]
            fn read(&self, _timer: &NSTimer) {
                let target = self.ivars();
                // SAFETY: the manager lives as long as the reader; None until its first reading.
                let Some(data) = (unsafe { target.motion.accelerometerData() }) else { return };
                let a = unsafe { data.acceleration() };
                let degrees = super::rotation_from_core_motion(a.x, a.y, a.z);
                if target.last.replace(degrees) != degrees {
                    let _ = target.proxy.send_event(Arrived::Rotation(degrees));
                }
            }
        }
    );

    pub(super) struct Sensor {
        motion: Retained<CMMotionManager>,
        /// None without an accelerometer (the simulator): the rotation stays 0.
        timer: Option<Retained<NSTimer>>,
    }

    impl Sensor {
        pub fn start(proxy: &EventLoopProxy<Arrived>) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            // SAFETY: plain CoreMotion calls on the main thread.
            let motion = unsafe { CMMotionManager::new() };
            if !unsafe { motion.isAccelerometerAvailable() } {
                return Some(Self { motion, timer: None });
            }
            unsafe {
                motion.setAccelerometerUpdateInterval(0.2);
                motion.startAccelerometerUpdates();
            }
            let reader = mtm.alloc::<Reader>().set_ivars(Target { proxy: proxy.clone(), motion: motion.clone(), last: Cell::new(-1) });
            let reader: Retained<Reader> = unsafe { msg_send![super(reader), init] };
            // SAFETY: the reader answers `read:`; the timer keeps it until Drop invalidates it.
            let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(0.2, &reader, sel!(read:), None, true) };
            Some(Self { motion, timer: Some(timer) })
        }
    }

    impl Drop for Sensor {
        fn drop(&mut self) {
            if let Some(timer) = &self.timer {
                timer.invalidate();
                // SAFETY: started in `start`.
                unsafe { self.motion.stopAccelerometerUpdates() };
            }
        }
    }
}

/// iOS: the soft keyboard's frame, from UIKit's keyboard notifications (will change frame, will
/// hide), for scrolls that follow it.
#[cfg(target_os = "ios")]
mod keyboard {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
    use objc2_core_foundation::CGRect;
    use objc2_foundation::{NSObject, NSString};
    use winit::event_loop::EventLoopProxy;

    use super::Arrived;

    pub(crate) struct Target {
        proxy: EventLoopProxy<Arrived>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "DrawnUiKeyboard"]
        #[ivars = Target]
        pub(crate) struct Listener;

        impl Listener {
            #[unsafe(method(changed:))]
            fn changed(&self, note: &AnyObject) {
                // SAFETY: an NSNotification of the keyboard; its user info holds the end frame as
                // an NSValue of a CGRect, in screen points.
                let top = unsafe {
                    let name: Retained<NSString> = msg_send![note, name];
                    let info: Option<Retained<AnyObject>> = msg_send![note, userInfo];
                    let key = NSString::from_str("UIKeyboardFrameEndUserInfoKey");
                    let frame: Option<Retained<AnyObject>> = info.and_then(|info| msg_send![&*info, objectForKey: &*key]);
                    match frame {
                        Some(value) if name.to_string() != "UIKeyboardWillHideNotification" => {
                            let rect: CGRect = msg_send![&*value, CGRectValue];
                            if rect.size.height > 0.0 { rect.origin.y } else { f64::INFINITY }
                        }
                        _ => f64::INFINITY,
                    }
                };
                let _ = self.ivars().proxy.send_event(Arrived::Keyboard(top));
            }
        }
    );

    /// Listens while it lives.
    pub(super) struct Observer(Retained<Listener>);

    impl Observer {
        pub fn start(proxy: &EventLoopProxy<Arrived>) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let listener = mtm.alloc::<Listener>().set_ivars(Target { proxy: proxy.clone() });
            let listener: Retained<Listener> = unsafe { msg_send![super(listener), init] };
            // SAFETY: the default center keeps an unretained observer; Drop removes it first.
            unsafe {
                let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
                for name in ["UIKeyboardWillChangeFrameNotification", "UIKeyboardWillHideNotification"] {
                    let name = NSString::from_str(name);
                    let none: Option<&AnyObject> = None;
                    let _: () = msg_send![&*center, addObserver: &*listener, selector: sel!(changed:), name: &*name, object: none];
                }
            }
            Some(Self(listener))
        }
    }

    impl Drop for Observer {
        fn drop(&mut self) {
            // SAFETY: removes this observer from every name it was added for.
            unsafe {
                let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
                let _: () = msg_send![&*center, removeObserver: &*self.0];
            }
        }
    }
}

/// Android: what the app prints goes nowhere; panics and the host's lines go to logcat.
/// Frames come from Choreographer.
#[cfg(target_os = "android")]
mod android {
    use std::ffi::{CString, c_char, c_int, c_long, c_void};
    use std::sync::OnceLock;

    use winit::event_loop::EventLoopProxy;
    use winit::platform::android::activity::input::{ImeOptions, InputType, TextInputAction, TextInputState, TextSpan};

    #[repr(C)]
    struct AChoreographer {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct Timespec {
        seconds: c_long,
        nanoseconds: c_long,
    }

    type Post64 = unsafe extern "C" fn(*mut AChoreographer, unsafe extern "C" fn(i64, *mut c_void), *mut c_void);
    type RegisterRefreshRate = unsafe extern "C" fn(*mut AChoreographer, unsafe extern "C" fn(i64, *mut c_void), *mut c_void);

    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
        fn AChoreographer_getInstance() -> *mut AChoreographer;
        /// API 24; its time is a `long` (32 bits on armv7): only before API 29.
        fn AChoreographer_postFrameCallback(choreographer: *mut AChoreographer, callback: unsafe extern "C" fn(c_long, *mut c_void), data: *mut c_void);
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int;
        fn clock_gettime(clock: c_int, time: *mut Timespec) -> c_int;
    }

    #[repr(C)]
    struct DlInfo {
        file: *const c_char,
        base: *mut c_void,
        symbol: *const c_char,
        address: *mut c_void,
    }

    /// When the touch being handled happened (`crate::gestures::event_time_ms`), from the motion
    /// event's time the DrawnUI winit fork exports (`winit_android_motion_event_time_ns`, the
    /// `System.nanoTime()` base). Other winit builds have no such symbol: `handled_ms` then.
    pub(super) fn touch_time_ms(handled_ms: f64) -> f64 {
        type EventTime = extern "C" fn() -> i64;
        static EVENT_TIME: OnceLock<Option<EventTime>> = OnceLock::new();
        // SAFETY: this library's own file, opened again only to look a symbol up in it (no load);
        // the symbol, when there, is the fork's `extern "C" fn() -> i64`.
        let event_time = *EVENT_TIME.get_or_init(|| unsafe {
            let mut info = DlInfo { file: std::ptr::null(), base: std::ptr::null_mut(), symbol: std::ptr::null(), address: std::ptr::null_mut() };
            if dladdr(touch_time_ms as *const c_void, &mut info) == 0 || info.file.is_null() {
                return None;
            }
            // RTLD_NOW | RTLD_NOLOAD: the library is loaded already.
            let library = dlopen(info.file, 2 | 4);
            let symbol = if library.is_null() { std::ptr::null_mut() } else { dlsym(library, c"winit_android_motion_event_time_ns".as_ptr()) };
            (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, EventTime>(symbol))
        });
        let Some(event_time) = event_time else { return handled_ms };
        let mut now = Timespec { seconds: 0, nanoseconds: 0 };
        // SAFETY: CLOCK_MONOTONIC (1), System.nanoTime()'s clock, into a local.
        unsafe { clock_gettime(1, &mut now) };
        crate::gestures::event_time_ms(handled_ms, now.seconds as i64 * 1_000_000_000 + now.nanoseconds as i64, event_time())
    }

    thread_local! {
        /// Where frame callbacks go. A user event: winit's Android loop ignores a bare looper
        /// wake that brings no redraw or user event. Callbacks run on the thread that posted them,
        /// `android_main`'s: one per activity, each with its own event loop.
        static PROXY: std::cell::OnceCell<EventLoopProxy<super::Arrived>> = const { std::cell::OnceCell::new() };
    }

    fn on_vsync(nanos: i64) {
        PROXY.with(|proxy| {
            if let Some(proxy) = proxy.get() {
                let _ = proxy.send_event(super::Arrived::Vsync(nanos));
            }
        });
    }

    unsafe extern "C" fn on_frame64(nanos: i64, _data: *mut c_void) {
        on_vsync(nanos);
    }

    unsafe extern "C" fn on_frame(nanos: c_long, _data: *mut c_void) {
        on_vsync(nanos as i64);
    }

    /// The display's refresh rate changed (battery saver, the system's own rate choice).
    unsafe extern "C" fn on_refresh_rate(vsync_period_ns: i64, _data: *mut c_void) {
        if vsync_period_ns > 0 {
            crate::set_display_refresh_rate(crate::snap_refresh_rate(1e9 / vsync_period_ns as f64));
        }
    }

    /// `AChoreographer_registerRefreshRateCallback` (API 30+): the rate's changes while the app
    /// runs, as the system sends them. Before API 30 the rate is the one read at start or resume.
    fn watch_refresh_rate(choreographer: *mut AChoreographer) {
        // SAFETY: dlsym of a libandroid function of this signature (API 30+); absent before. The
        // callback runs on this thread's looper and stays valid for the process (a plain fn).
        unsafe {
            let library = dlopen(c"libandroid.so".as_ptr(), 2);
            let symbol = if library.is_null() { std::ptr::null_mut() } else { dlsym(library, c"AChoreographer_registerRefreshRateCallback".as_ptr()) };
            if !symbol.is_null() {
                std::mem::transmute::<*mut c_void, RegisterRefreshRate>(symbol)(choreographer, on_refresh_rate, std::ptr::null_mut());
            }
        }
    }

    /// Asks Choreographer for a callback at the next vsync; false when there is no Choreographer.
    pub(super) fn post_frame(proxy: &EventLoopProxy<super::Arrived>) -> bool {
        static POST64: OnceLock<Option<Post64>> = OnceLock::new();
        // SAFETY: dlsym of a libandroid function of this signature (API 29+); absent before.
        let post64 = *POST64.get_or_init(|| unsafe {
            let library = dlopen(c"libandroid.so".as_ptr(), 2);
            let symbol = if library.is_null() { std::ptr::null_mut() } else { dlsym(library, c"AChoreographer_postFrameCallback64".as_ptr()) };
            (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, Post64>(symbol))
        });
        // SAFETY: called on android_main's thread, which has the looper Choreographer needs.
        unsafe {
            let choreographer = AChoreographer_getInstance();
            if choreographer.is_null() {
                return false;
            }
            // Once per thread (one per activity), with its first frame.
            PROXY.with(|cell| {
                if cell.get().is_none() {
                    let _ = cell.set(proxy.clone());
                    watch_refresh_rate(choreographer);
                }
            });
            match post64 {
                Some(post) => post(choreographer, on_frame64, std::ptr::null_mut()),
                None => AChoreographer_postFrameCallback(choreographer, on_frame, std::ptr::null_mut()),
            }
        }
        true
    }

    /// What the soft keyboard's text field starts with: zero-width spaces, the caret after them.
    /// Typing appends to them and Backspace deletes them, so every edit is seen as a change; they
    /// are no spaces, so the keyboard's own rules (two spaces make ". ") never act on them. The
    /// field is not reset after every edit: GameTextInput restarts the input method on each
    /// state it is given (one restart per key when the field was reset after each).
    const PLACEHOLDER: &str = "\u{200B}\u{200B}\u{200B}\u{200B}\u{200B}\u{200B}\u{200B}\u{200B}";
    /// The field goes back to the placeholder when fewer of it are left, or when it holds this much.
    const PLACEHOLDER_LOW: usize = 2;
    const FIELD_MAX: usize = 200;

    /// The field's text after the last edit taken (empty: not set yet).
    static FIELD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

    /// A new activity: its text field is not set yet.
    pub(super) fn forget_field() {
        FIELD.lock().unwrap().clear();
    }

    fn reset_field(app: &crate::AndroidApp) {
        let caret = PLACEHOLDER.chars().count();
        app.set_text_input_state(TextInputState {
            text: PLACEHOLDER.into(),
            selection: TextSpan { start: caret, end: caret },
            compose_region: None,
        });
        *FIELD.lock().unwrap() = PLACEHOLDER.into();
    }

    /// An editor took the keyboard: a plain text field without suggestions (the web textarea's
    /// autocorrect off), multi-line so that Enter comes as a line break.
    pub(super) fn open_text_input() {
        let Some(app) = super::android_app() else { return };
        let kind = InputType::TYPE_CLASS_TEXT | InputType::TYPE_TEXT_FLAG_MULTI_LINE | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        // `IMG_`: android-activity's spelling of IME_FLAG_NO_EXTRACT_UI.
        app.set_ime_editor_info(kind, TextInputAction::None, ImeOptions::IME_FLAG_NO_FULLSCREEN | ImeOptions::IMG_FLAG_NO_EXTRACT_UI);
        reset_field(&app);
    }

    /// The editor gave up the keyboard: its text field goes back to the placeholder, so the input
    /// method does not keep the old field's text for the next one.
    pub(super) fn close_text_input() {
        let Some(app) = super::android_app() else { return };
        reset_field(&app);
    }

    /// What the keyboard did since the last call, as characters deleted before the caret, then
    /// text typed; nothing while the field is unchanged or an input method composes.
    pub(super) fn take_text_input() -> Option<(usize, String)> {
        let app = super::android_app()?;
        let state = app.text_input_state();
        let mut field = FIELD.lock().unwrap();
        if state.compose_region.is_some() || field.is_empty() || state.text == *field {
            return None;
        }
        // The common start, then what of the old text is gone and what is new.
        let common = field.chars().zip(state.text.chars()).take_while(|(a, b)| a == b).count();
        let deleted = field.chars().count() - common;
        let typed: String = state.text.chars().skip(common).collect();
        *field = state.text.clone();
        let left = field.chars().take_while(|&c| c == '\u{200B}').count();
        // The caret away from the end (the keyboard moved it): the next edit would not be at the
        // editor's caret, so the field starts over.
        let caret_at_end = state.selection.start == state.selection.end && state.selection.end == field.encode_utf16().count();
        drop(field);
        if left < PLACEHOLDER_LOW || state.text.chars().count() > FIELD_MAX || !caret_at_end {
            reset_field(&app);
        }
        Some((deleted, typed))
    }

    /// CLOCK_MONOTONIC (System.nanoTime, Choreographer's clock), nanoseconds.
    fn monotonic_ns() -> i64 {
        let mut time = Timespec { seconds: 0, nanoseconds: 0 };
        // SAFETY: a valid timespec; 1 = CLOCK_MONOTONIC.
        unsafe { clock_gettime(1, &mut time) };
        time.seconds as i64 * 1_000_000_000 + time.nanoseconds as i64
    }

    /// Frame times from vsyncs, on the host's clock (milliseconds since it started).
    pub(super) struct VsyncClock {
        /// CLOCK_MONOTONIC when the host's clock read 0 (taken with it).
        origin_ns: i64,
        /// The last callback intervals: the shortest is the period (skipped vsyncs are longer).
        intervals: [i64; 16],
        next: usize,
        last_vsync: i64,
        last_ms: f64,
    }

    impl VsyncClock {
        /// Made when the host's clock starts (`Desktop::start`), so the two share their zero.
        pub(super) fn new() -> Self {
            Self { origin_ns: monotonic_ns(), intervals: [16_666_667; 16], next: 0, last_vsync: 0, last_ms: 0.0 }
        }

        /// The time of a frame drawn for the vsync at `vsync_ns`: the next vsync, when it shows.
        /// Never before the frame before, nor far from the CPU's `now_ms`.
        pub(super) fn frame_ms(&mut self, vsync_ns: i64, now_ms: f64) -> f64 {
            let interval = vsync_ns - self.last_vsync;
            if self.last_vsync > 0 && (2_000_000..100_000_000).contains(&interval) {
                self.intervals[self.next] = interval;
                self.next = (self.next + 1) % self.intervals.len();
            }
            self.last_vsync = vsync_ns;
            let period = *self.intervals.iter().min().unwrap_or(&16_666_667);
            let ms = (vsync_ns + period - self.origin_ns) as f64 / 1_000_000.0;
            let ms = if (ms - now_ms).abs() > 250.0 { now_ms } else { ms };
            self.last_ms = ms.max(self.last_ms);
            self.last_ms
        }
    }

    /// A line in logcat, tag `drawnui`.
    pub(super) fn log(text: &str) {
        let (tag, text) = (c"drawnui", CString::new(text.replace('\0', " ")).unwrap_or_default());
        // SAFETY: two NUL-terminated strings that live through the call; 4 = ANDROID_LOG_INFO.
        unsafe { __android_log_write(4, tag.as_ptr(), text.as_ptr()) };
    }

    /// An Android system property (`adb shell setprop <name> <value>`); `None` when unset.
    pub(super) fn system_property(name: &str) -> Option<String> {
        unsafe extern "C" {
            fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
        }
        let name = CString::new(name).ok()?;
        let mut value = [0 as c_char; 92]; // PROP_VALUE_MAX
        // SAFETY: a NUL-terminated name and a buffer of PROP_VALUE_MAX bytes.
        let len = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr()) };
        (len > 0).then(|| unsafe { std::ffi::CStr::from_ptr(value.as_ptr()) }.to_string_lossy().into_owned())
    }

    /// A panic message goes to logcat before the process ends.
    pub(super) fn log_panics() {
        std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));
    }

    /// `activity.moveTaskToBack(true)`: the app goes to the background, as Back does at an app's
    /// root since Android 12.
    pub(super) fn move_task_to_back() {
        use jni_sys::{JNIEnv, JavaVM, jobject, jvalue};
        use std::ptr::null_mut;
        let Some(app) = super::android_app() else { return };
        let (vm, activity) = (app.vm_as_ptr() as *mut JavaVM, app.activity_as_ptr() as jobject);
        // SAFETY: as `system_insets`: the activity's own method, from a thread attached to its VM.
        unsafe {
            let mut env: *mut JNIEnv = null_mut();
            let Some(attach) = (**vm).AttachCurrentThread else { return };
            attach(vm, &mut env as *mut *mut JNIEnv as *mut *mut std::ffi::c_void, null_mut());
            let e = &**env;
            let (Some(get_class), Some(get_method), Some(call), Some(delete)) = (e.GetObjectClass, e.GetMethodID, e.CallBooleanMethodA, e.DeleteLocalRef) else { return };
            let class = get_class(env, activity);
            let method = get_method(env, class, c"moveTaskToBack".as_ptr(), c"(Z)Z".as_ptr());
            delete(env, class);
            if !method.is_null() {
                call(env, activity, method, [jvalue { z: 1 }].as_ptr());
            }
            if let (Some(check), Some(clear)) = (e.ExceptionCheck, e.ExceptionClear)
                && check(env) != 0
            {
                clear(env);
            }
        }
    }

    /// `activity.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)))`: the browser, or
    /// the app that takes the link, opens it. Nothing happens when no app takes it.
    pub(super) fn open_url(url: &str) {
        use jni_sys::{JNIEnv, JavaVM, jobject, jvalue};
        use std::ptr::null_mut;
        let Some(app) = super::android_app() else { return };
        let Ok(url) = std::ffi::CString::new(url) else { return };
        let (vm, activity) = (app.vm_as_ptr() as *mut JavaVM, app.activity_as_ptr() as jobject);
        // SAFETY: as `system_insets`: framework classes and methods present at every API level,
        // from a thread attached to the activity's VM; every call is checked for a thrown
        // exception before the next one, and the local references are deleted.
        unsafe {
            let mut env: *mut JNIEnv = null_mut();
            let Some(attach) = (**vm).AttachCurrentThread else { return };
            attach(vm, &mut env as *mut *mut JNIEnv as *mut *mut std::ffi::c_void, null_mut());
            let e = &**env;
            let mut locals: Vec<jobject> = Vec::with_capacity(8);
            let ok = |env: *mut JNIEnv, value: jobject| -> Option<jobject> {
                if (e.ExceptionCheck?)(env) != 0 {
                    (e.ExceptionClear?)(env);
                    return None;
                }
                (!value.is_null()).then_some(value)
            };
            let mut open = || -> Option<()> {
                let uri_class = ok(env, (e.FindClass?)(env, c"android/net/Uri".as_ptr()))?;
                locals.push(uri_class);
                let parse = (e.GetStaticMethodID?)(env, uri_class, c"parse".as_ptr(), c"(Ljava/lang/String;)Landroid/net/Uri;".as_ptr());
                ok(env, parse as jobject)?;
                let text = ok(env, (e.NewStringUTF?)(env, url.as_ptr()))?;
                locals.push(text);
                let uri = ok(env, (e.CallStaticObjectMethodA?)(env, uri_class, parse, [jvalue { l: text }].as_ptr()))?;
                locals.push(uri);
                let intent_class = ok(env, (e.FindClass?)(env, c"android/content/Intent".as_ptr()))?;
                locals.push(intent_class);
                let init = (e.GetMethodID?)(env, intent_class, c"<init>".as_ptr(), c"(Ljava/lang/String;Landroid/net/Uri;)V".as_ptr());
                ok(env, init as jobject)?;
                let action = ok(env, (e.NewStringUTF?)(env, c"android.intent.action.VIEW".as_ptr()))?;
                locals.push(action);
                let intent = ok(env, (e.NewObjectA?)(env, intent_class, init, [jvalue { l: action }, jvalue { l: uri }].as_ptr()))?;
                locals.push(intent);
                let activity_class = ok(env, (e.GetObjectClass?)(env, activity))?;
                locals.push(activity_class);
                let start = (e.GetMethodID?)(env, activity_class, c"startActivity".as_ptr(), c"(Landroid/content/Intent;)V".as_ptr());
                ok(env, start as jobject)?;
                (e.CallVoidMethodA?)(env, activity, start, [jvalue { l: intent }].as_ptr());
                // No app takes the link: ActivityNotFoundException, cleared here.
                ok(env, activity).map(|_| ())
            };
            if open().is_none() {
                log("could not open a link");
            }
            if let Some(delete) = e.DeleteLocalRef {
                for local in locals {
                    delete(env, local);
                }
            }
        }
    }

    /// `ActivityManager.getMemoryClass()` (MB) and `isLowRamDevice()` of the activity's process.
    /// `None` when a call throws.
    pub(super) fn memory_class() -> Option<(i32, bool)> {
        use jni_sys::{JNIEnv, JavaVM, jobject, jvalue};
        use std::ptr::{null, null_mut};
        let app = super::android_app()?;
        let (vm, activity) = (app.vm_as_ptr() as *mut JavaVM, app.activity_as_ptr() as jobject);
        // SAFETY: as `display_refresh_rate`: framework methods present at every API level, on the
        // activity, from a thread attached to its VM; each call checked for a thrown exception,
        // local references deleted.
        unsafe {
            let mut env: *mut JNIEnv = null_mut();
            ((**vm).AttachCurrentThread?)(vm, &mut env as *mut *mut JNIEnv as *mut *mut std::ffi::c_void, null_mut());
            let e = &**env;
            let failed = |env: *mut JNIEnv| {
                let thrown = (e.ExceptionCheck.unwrap())(env) != 0;
                if thrown {
                    (e.ExceptionClear.unwrap())(env);
                }
                thrown
            };
            let method = |obj: jobject, name: &std::ffi::CStr, signature: &std::ffi::CStr| {
                let class = (e.GetObjectClass?)(env, obj);
                let method = (e.GetMethodID?)(env, class, name.as_ptr(), signature.as_ptr());
                (e.DeleteLocalRef?)(env, class);
                if method.is_null() || failed(env) { None } else { Some(method) }
            };
            let service = (e.NewStringUTF?)(env, c"activity".as_ptr());
            let get = method(activity, c"getSystemService", c"(Ljava/lang/String;)Ljava/lang/Object;");
            let manager = get.and_then(|id| {
                let args = [jvalue { l: service }];
                let result = (e.CallObjectMethodA?)(env, activity, id, args.as_ptr());
                if failed(env) || result.is_null() { None } else { Some(result) }
            });
            (e.DeleteLocalRef?)(env, service);
            let manager = manager?;
            let class_mb = method(manager, c"getMemoryClass", c"()I").and_then(|id| {
                let v = (e.CallIntMethodA?)(env, manager, id, null());
                (!failed(env)).then_some(v)
            });
            let low_ram = method(manager, c"isLowRamDevice", c"()Z").and_then(|id| {
                let v = (e.CallBooleanMethodA?)(env, manager, id, null());
                (!failed(env)).then_some(v != 0)
            });
            (e.DeleteLocalRef?)(env, manager);
            Some((class_mb?, low_ram.unwrap_or(false)))
        }
    }

    /// The display's refresh rate, Hz: `getWindowManager().getDefaultDisplay().getRefreshRate()`
    /// (the active mode's rate, every API level). `None` when a call throws.
    pub(super) fn display_refresh_rate() -> Option<f64> {
        use jni_sys::{JNIEnv, JavaVM, jobject};
        use std::ptr::{null, null_mut};
        let app = super::android_app()?;
        let (vm, activity) = (app.vm_as_ptr() as *mut JavaVM, app.activity_as_ptr() as jobject);
        // SAFETY: as `system_insets`: framework methods present at every API level, on the
        // activity, from a thread attached to its VM; each call checked for a thrown exception,
        // local references deleted.
        unsafe {
            let mut env: *mut JNIEnv = null_mut();
            ((**vm).AttachCurrentThread?)(vm, &mut env as *mut *mut JNIEnv as *mut *mut std::ffi::c_void, null_mut());
            let e = &**env;
            let failed = |env: *mut JNIEnv| {
                let thrown = (e.ExceptionCheck.unwrap())(env) != 0;
                if thrown {
                    (e.ExceptionClear.unwrap())(env);
                }
                thrown
            };
            let method = |obj: jobject, name: &std::ffi::CStr, signature: &std::ffi::CStr| {
                let class = (e.GetObjectClass?)(env, obj);
                let method = (e.GetMethodID?)(env, class, name.as_ptr(), signature.as_ptr());
                (e.DeleteLocalRef?)(env, class);
                if method.is_null() || failed(env) { None } else { Some(method) }
            };
            let call_object = |obj: jobject, name: &std::ffi::CStr, signature: &std::ffi::CStr| -> Option<jobject> {
                let id = method(obj, name, signature)?;
                let result = (e.CallObjectMethodA?)(env, obj, id, null());
                if failed(env) || result.is_null() { None } else { Some(result) }
            };
            let manager = call_object(activity, c"getWindowManager", c"()Landroid/view/WindowManager;")?;
            let display = call_object(manager, c"getDefaultDisplay", c"()Landroid/view/Display;");
            (e.DeleteLocalRef?)(env, manager);
            let display = display?;
            let hz = method(display, c"getRefreshRate", c"()F").and_then(|id| {
                let hz = (e.CallFloatMethodA?)(env, display, id, null());
                (!failed(env)).then_some(hz as f64)
            });
            (e.DeleteLocalRef?)(env, display);
            hz
        }
    }

    /// The system bars and the display cutout over the window, pixels (left, top, right, bottom):
    /// `getWindow().getDecorView().getRootWindowInsets()`, its `getInsets(systemBars() |
    /// displayCutout())` from API 30, its system window insets before. `None` until the view has
    /// insets (not attached yet) or when a call throws.
    pub(super) fn system_insets() -> Option<[i32; 4]> {
        root_insets(&[c"systemBars", c"displayCutout"], true)
    }

    /// The soft keyboard's inset at the bottom of the window, pixels (0: closed):
    /// `getInsets(ime())`, API 30+.
    pub(super) fn ime_inset() -> Option<i32> {
        root_insets(&[c"ime"], false).map(|[_, _, _, bottom]| bottom)
    }

    /// `getRootWindowInsets().getInsets(<types or-ed>)` from API 30; before it the system window
    /// insets when `legacy`, else `None`.
    fn root_insets(kinds: &[&std::ffi::CStr], legacy: bool) -> Option<[i32; 4]> {
        use jni_sys::{JNIEnv, JavaVM, jobject, jvalue};
        use std::ptr::{null, null_mut};
        let app = super::android_app()?;
        let (vm, activity) = (app.vm_as_ptr() as *mut JavaVM, app.activity_as_ptr() as jobject);
        // SAFETY: JNI calls on the activity the process runs, from a thread attached to its VM;
        // every class and method looked up exists at the API levels guarded below; local
        // references are freed by the VM when the thread returns to it (this one never does, so
        // they are deleted here).
        unsafe {
            let mut env: *mut JNIEnv = null_mut();
            ((**vm).AttachCurrentThread?)(vm, &mut env as *mut *mut JNIEnv as *mut *mut std::ffi::c_void, null_mut());
            let e = &**env;
            let failed = |env: *mut JNIEnv| {
                let thrown = (e.ExceptionCheck.unwrap())(env) != 0;
                if thrown {
                    (e.ExceptionClear.unwrap())(env);
                }
                thrown
            };
            let call_object = |obj: jobject, name: &std::ffi::CStr, signature: &std::ffi::CStr| -> Option<jobject> {
                let class = (e.GetObjectClass?)(env, obj);
                let method = (e.GetMethodID?)(env, class, name.as_ptr(), signature.as_ptr());
                (e.DeleteLocalRef?)(env, class);
                if method.is_null() || failed(env) {
                    return None;
                }
                let result = (e.CallObjectMethodA?)(env, obj, method, null());
                if failed(env) || result.is_null() { None } else { Some(result) }
            };
            let call_int = |obj: jobject, name: &std::ffi::CStr, signature: &std::ffi::CStr, args: &[jvalue]| -> Option<i32> {
                let class = (e.GetObjectClass?)(env, obj);
                let method = (e.GetMethodID?)(env, class, name.as_ptr(), signature.as_ptr());
                (e.DeleteLocalRef?)(env, class);
                if method.is_null() || failed(env) {
                    return None;
                }
                let value = (e.CallIntMethodA?)(env, obj, method, args.as_ptr());
                if failed(env) { None } else { Some(value) }
            };
            let window = call_object(activity, c"getWindow", c"()Landroid/view/Window;")?;
            let decor = call_object(window, c"getDecorView", c"()Landroid/view/View;");
            (e.DeleteLocalRef?)(env, window);
            let decor = decor?;
            let insets = call_object(decor, c"getRootWindowInsets", c"()Landroid/view/WindowInsets;");
            (e.DeleteLocalRef?)(env, decor);
            let insets = insets?;
            let result = if app.config().sdk_version() >= 30 {
                let types = (e.FindClass?)(env, c"android/view/WindowInsets$Type".as_ptr());
                let static_int = |name: &std::ffi::CStr| -> Option<i32> {
                    let method = (e.GetStaticMethodID?)(env, types, name.as_ptr(), c"()I".as_ptr());
                    if method.is_null() || failed(env) {
                        return None;
                    }
                    let value = (e.CallStaticIntMethodA?)(env, types, method, null());
                    if failed(env) { None } else { Some(value) }
                };
                let mask = kinds.iter().try_fold(0, |mask, name| static_int(name).map(|t| mask | t));
                (e.DeleteLocalRef?)(env, types);
                let rect = mask.and_then(|mask| {
                    let class = (e.GetObjectClass?)(env, insets);
                    let method = (e.GetMethodID?)(env, class, c"getInsets".as_ptr(), c"(I)Landroid/graphics/Insets;".as_ptr());
                    (e.DeleteLocalRef?)(env, class);
                    if method.is_null() || failed(env) {
                        return None;
                    }
                    let rect = (e.CallObjectMethodA?)(env, insets, method, [jvalue { i: mask }].as_ptr());
                    if failed(env) || rect.is_null() { None } else { Some(rect) }
                });
                rect.and_then(|rect| {
                    let class = (e.GetObjectClass?)(env, rect);
                    let field = |name: &std::ffi::CStr| -> Option<i32> {
                        let id = (e.GetFieldID?)(env, class, name.as_ptr(), c"I".as_ptr());
                        if id.is_null() || failed(env) {
                            return None;
                        }
                        Some((e.GetIntField?)(env, rect, id))
                    };
                    let sides = [field(c"left"), field(c"top"), field(c"right"), field(c"bottom")];
                    (e.DeleteLocalRef?)(env, class);
                    (e.DeleteLocalRef?)(env, rect);
                    Some([sides[0]?, sides[1]?, sides[2]?, sides[3]?])
                })
            } else if !legacy {
                None
            } else {
                let side = |name: &std::ffi::CStr| call_int(insets, name, c"()I", &[]);
                Some([
                    side(c"getSystemWindowInsetLeft")?,
                    side(c"getSystemWindowInsetTop")?,
                    side(c"getSystemWindowInsetRight")?,
                    side(c"getSystemWindowInsetBottom")?,
                ])
            };
            (e.DeleteLocalRef?)(env, insets);
            result
        }
    }
}

/// Opens a link in the system browser, without a shell in between (a `&` in the link stays in it).
/// Android: an ACTION_VIEW intent; iOS: UIApplication openURL.
#[cfg(target_os = "android")]
fn open_url(url: &str) {
    android::open_url(url);
}

/// Opens a link in the system browser (UIApplication `openURL:options:completionHandler:`, the
/// only form iOS 18 still honors).
#[cfg(target_os = "ios")]
fn open_url(url: &str) {
    use objc2::encode::{Encode, Encoding};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    /// No completion handler: a null block.
    #[repr(transparent)]
    struct NoBlock(*const std::ffi::c_void);
    // SAFETY: a pointer to a block, null here, which the method accepts.
    unsafe impl Encode for NoBlock {
        const ENCODING: Encoding = Encoding::Block;
    }
    let text = NSString::from_str(url);
    // SAFETY: Foundation and UIKit class methods with the argument types they declare, on the main
    // thread (frames end there).
    unsafe {
        let link: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLWithString: &*text];
        let Some(link) = link else {
            warn!("could not open {url}: not a URL");
            return;
        };
        let app: Option<Retained<AnyObject>> = msg_send![class!(UIApplication), sharedApplication];
        let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
        if let Some(app) = app {
            let _: () = msg_send![&*app, openURL: &*link, options: &*options, completionHandler: NoBlock(std::ptr::null())];
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn open_url(url: &str) {
    #[cfg(windows)]
    let mut command = std::process::Command::new("rundll32.exe");
    #[cfg(windows)]
    command.args(["url.dll,FileProtocolHandler", url]);
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "macos")]
    command.arg(url);
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(not(any(windows, target_os = "macos")))]
    command.arg(url);
    if let Err(e) = command.spawn() {
        warn!("could not open {url}: {e}");
    }
}

/// The system clipboard's text: Windows (Win32), Linux (X11 selections), macOS (NSPasteboard), iOS
/// (UIPasteboard); on Android nothing is copied yet and a paste brings nothing.
mod clipboard {
    /// Linux: one clipboard for the app's life. An X11 selection is handed out by the app that
    /// copied it, so the clipboard stays open after a copy.
    #[cfg(target_os = "linux")]
    fn with<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Option<T>) -> Option<T> {
        static CLIPBOARD: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let mut clipboard = CLIPBOARD.lock().ok()?;
        if clipboard.is_none() {
            *clipboard = arboard::Clipboard::new().ok();
        }
        f(clipboard.as_mut()?)
    }

    #[cfg(target_os = "linux")]
    pub fn set(text: &str) -> bool {
        with(|clipboard| clipboard.set_text(text).ok()).is_some()
    }

    #[cfg(target_os = "linux")]
    pub fn get() -> Option<String> {
        with(|clipboard| clipboard.get_text().ok())
    }

    #[cfg(windows)]
    pub fn set(text: &str) -> bool {
        const GMEM_MOVEABLE: u32 = 2;
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: the Win32 clipboard protocol: open, empty, hand over a moveable global block
        // (the system owns it once SetClipboardData succeeds), close.
        unsafe {
            if win::OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            win::EmptyClipboard();
            let memory = win::GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            let mut done = false;
            if !memory.is_null() {
                let to = win::GlobalLock(memory) as *mut u16;
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), to, wide.len());
                    win::GlobalUnlock(memory);
                    done = !win::SetClipboardData(win::CF_UNICODETEXT, memory).is_null();
                }
                if !done {
                    win::GlobalFree(memory);
                }
            }
            win::CloseClipboard();
            done
        }
    }

    #[cfg(windows)]
    pub fn get() -> Option<String> {
        // SAFETY: the block belongs to the clipboard; it is read between lock and unlock, and
        // the clipboard stays open meanwhile.
        unsafe {
            if win::OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let memory = win::GetClipboardData(win::CF_UNICODETEXT);
            let from = if memory.is_null() { std::ptr::null() } else { win::GlobalLock(memory) as *const u16 };
            let text = (!from.is_null()).then(|| {
                let len = (0..).take_while(|i| *from.add(*i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(from, len))
            });
            if !from.is_null() {
                win::GlobalUnlock(memory);
            }
            win::CloseClipboard();
            text
        }
    }

    #[cfg(windows)]
    #[allow(non_snake_case)]
    mod win {
        use std::ffi::c_void;
        pub const CF_UNICODETEXT: u32 = 13;
        #[link(name = "user32")]
        unsafe extern "system" {
            pub fn OpenClipboard(owner: *mut c_void) -> i32;
            pub fn CloseClipboard() -> i32;
            pub fn EmptyClipboard() -> i32;
            pub fn GetClipboardData(format: u32) -> *mut c_void;
            pub fn SetClipboardData(format: u32, memory: *mut c_void) -> *mut c_void;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            pub fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
            pub fn GlobalLock(memory: *mut c_void) -> *mut c_void;
            pub fn GlobalUnlock(memory: *mut c_void) -> i32;
            pub fn GlobalFree(memory: *mut c_void) -> *mut c_void;
        }
    }

    /// macOS: the general pasteboard (NSPasteboard), plain text.
    #[cfg(target_os = "macos")]
    #[allow(unused_unsafe)]
    pub fn set(text: &str) -> bool {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        // SAFETY: AppKit calls on the main thread (the event loop), with a valid string.
        unsafe {
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            board.setString_forType(&objc2_foundation::NSString::from_str(text), NSPasteboardTypeString)
        }
    }

    #[cfg(target_os = "macos")]
    #[allow(unused_unsafe)]
    pub fn get() -> Option<String> {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        // SAFETY: as `set`.
        unsafe { NSPasteboard::generalPasteboard().stringForType(NSPasteboardTypeString).map(|text| text.to_string()) }
    }

    /// iOS: the general pasteboard (UIPasteboard), plain text.
    #[cfg(target_os = "ios")]
    #[allow(unused_unsafe)]
    pub fn set(text: &str) -> bool {
        // SAFETY: UIKit calls on the main thread (the event loop), with a valid string.
        unsafe { objc2_ui_kit::UIPasteboard::generalPasteboard().setString(Some(&objc2_foundation::NSString::from_str(text))) };
        true
    }

    #[cfg(target_os = "ios")]
    #[allow(unused_unsafe)]
    pub fn get() -> Option<String> {
        // SAFETY: as `set`.
        unsafe { objc2_ui_kit::UIPasteboard::generalPasteboard().string().map(|text| text.to_string()) }
    }

    /// Android: not wired yet (the activity's ClipboardManager through JNI).
    #[cfg(target_os = "android")]
    pub fn set(_text: &str) -> bool {
        false
    }

    #[cfg(target_os = "android")]
    pub fn get() -> Option<String> {
        None
    }
}

/// A key by its DOM `code` name: winit's `KeyCode` variants carry the same names, except the
/// Windows / Command keys (winit Super, DOM Meta).
macro_rules! desktop_key_name {
    ($($code:ident),*) => {
        fn key_name(code: KeyCode) -> InputKey {
            match code {
                $(KeyCode::$code => stringify!($code),)*
                KeyCode::SuperLeft => "MetaLeft",
                KeyCode::SuperRight => "MetaRight",
                _ => "Unknown",
            }
        }
    };
}
with_key_codes!(desktop_key_name);

fn mouse_button(button: WinitButton) -> Option<MouseButton> {
    match button {
        WinitButton::Left => Some(MouseButton::Left),
        WinitButton::Right => Some(MouseButton::Right),
        WinitButton::Middle => Some(MouseButton::Middle),
        WinitButton::Back => Some(MouseButton::Back),
        WinitButton::Forward => Some(MouseButton::Forward),
        WinitButton::Other(_) => None,
    }
}

impl ApplicationHandler<Arrived> for Desktop {
    /// The first one makes the screen-reader adapter and shows the window; later ones bring the
    /// app back to the foreground (iOS): frames again.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // macOS: the Dock icon once the app is a regular app (winit makes it one at launch, after
        // the window was made); an icon set before that the Dock throws away.
        #[cfg(target_os = "macos")]
        if !self.suspended {
            dock_icon();
        }
        // Android: AccessKit injects into GameActivity's surface view (TalkBack).
        if self.access.is_none() && self.window.is_visible() != Some(true) {
            self.access = Some(accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &self.window, self.proxy.clone()));
        }
        self.window.set_visible(true);
        if self.suspended {
            // Android: a new native window came with the activity; its GL surface is made again.
            #[cfg(target_os = "android")]
            {
                self.presenter.resume(&self.window);
                self.surface = None;
                self.insets_read = false;
            }
            self.suspended = false;
            self.report_visible(true);
            self.redraw();
        }
    }

    /// The app went to the background (iOS): no frame is submitted until `resumed`.
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.suspended = true;
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(ticker) = &self.ticker {
            ticker.run(false);
        }
        self.report_visible(false);
        // Android: the native window goes away with the activity's surface.
        #[cfg(target_os = "android")]
        {
            self.surface = None;
            self.presenter.suspend();
        }
    }

    /// The time a timer asked for came.
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            // A paced frame that came due is drawn now, not held again.
            #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
            if self.pacing.due.is_some_and(|at| at <= Instant::now()) {
                self.pacing.due = None;
                self.window.request_redraw();
                return;
            }
            // The app's deadline is spent: the frame it brings sets the next one. Kept until then, a
            // deadline in the past made the loop wake again at once, over and over, while no frame
            // came (a hidden or covered window gets no display-link ticks on macOS and iOS).
            let due = self.wake.is_some_and(|at| at <= Instant::now());
            if due {
                self.wake = None;
                // No frame can come (hidden, minimized, fully covered, in the background): the
                // app's timers run all the same, without drawing.
                if self.occluded || self.suspended {
                    let next = self.app.run_due(self.now_ms());
                    self.wake = next.map(|ms| self.start + Duration::from_secs_f64(ms / 1000.0));
                    return;
                }
            }
            // Android: only the soft keyboard's inset was due (read in `about_to_wait`): no frame.
            #[cfg(target_os = "android")]
            if !due {
                return;
            }
            self.redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // `Cx::close_app`: the app ends itself.
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        if std::mem::take(&mut self.host.close_app) {
            event_loop.exit();
            return;
        }
        // `Cx::set_fullscreen`: borderless over the window's monitor; winit gives the window its
        // size and place back when it leaves. Phones have nothing to do.
        if let Some(on) = self.host.fullscreen.take() {
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            {
                let monitor = self.window.current_monitor();
                self.window.set_fullscreen(on.then_some(winit::window::Fullscreen::Borderless(monitor)));
                self.app.fullscreen(self.window.fullscreen().is_some());
            }
            #[cfg(any(target_os = "ios", target_os = "android"))]
            let _ = on;
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            // The keyboard went to another app (not from one of our windows to another): popup
            // windows close, as native menus do.
            // Lost to another app, not to a popup of ours (macOS gives a clicked popup the keyboard
            // in the same events).
            if std::mem::take(&mut self.focus_lost) && self.focus.is_none() {
                self.app.window_focus(false);
                if !self.popups.is_empty() {
                    self.app.close_popup_windows();
                }
                self.redraw();
            }
            self.sync_popups(event_loop);
        }
        #[cfg(target_os = "android")]
        if self.ime_open {
            self.take_soft_keyboard_text();
        }
        #[cfg(target_os = "android")]
        self.poll_ime_inset();
        #[cfg(any(target_os = "ios", target_os = "android"))]
        if self.rotation.is_some() != (!self.suspended && self.app.wants_device_rotation()) {
            self.rotation = if self.rotation.is_some() { None } else { rotation::Sensor::start(&self.proxy) };
        }
        let wake = self.wake;
        #[cfg(target_os = "android")]
        let wake = match (wake, self.ime_next.take()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
        let wake = match (wake, self.pacing.due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        let wake = {
            if self.frame_press_due.is_some_and(|due| due <= Instant::now()) {
                self.frame_press_due = None;
                self.close_popups();
            }
            match (wake, self.frame_press_due) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        };
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    /// Linux (X11): a press on the title bar or frame goes to the window manager, the app sees only
    /// XInput2's raw press. One that no window of ours got within a moment closes the popup windows,
    /// as Windows (WM_NCLBUTTONDOWN) and macOS do; a move of the window closes them anyway.
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: winit::event::DeviceId, event: winit::event::DeviceEvent) {
        use winit::event::DeviceEvent;
        const MOMENT: Duration = Duration::from_millis(80);
        // Buttons 1 to 3 (left, middle, right); 4 to 7 are the wheel.
        let DeviceEvent::Button { button: 1..=3, state: ElementState::Pressed } = event else { return };
        let now = Instant::now();
        if self.popups.is_empty() || self.window_pressed_at.is_some_and(|at| now - at < MOMENT) {
            return;
        }
        self.frame_press_due = Some(now + MOMENT);
    }

    /// A picture or a cache bitmap arrived from a worker.
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, arrived: Arrived) {
        match arrived {
            Arrived::Image(id, decoded) => {
                let started = Instant::now();
                self.app.image(id, decoded);
                self.stats.image_ms.push(started.elapsed().as_secs_f32() * 1000.0);
            }
            Arrived::Baked(id, image) => self.app.baked(id, image),
            #[cfg(feature = "http")]
            Arrived::Asset(id, bytes) => {
                self.app.asset(id, bytes);
                self.redraw();
            }
            #[cfg(windows)]
            Arrived::Theme(theme) => self.app.system_theme(theme),
            #[cfg(any(windows, target_os = "macos"))]
            Arrived::FramePressed => self.close_popups(),
            #[cfg(target_os = "macos")]
            Arrived::MouseMoved(number) => self.mac_mouse_moved(number),
            Arrived::Access(event) => self.access_event(event.window_event),
            // The frame applies the marks.
            Arrived::Wake => {}
            #[cfg(any(target_os = "ios", target_os = "android"))]
            Arrived::Rotation(degrees) => self.app.device_rotation(degrees),
            #[cfg(target_os = "ios")]
            Arrived::Keyboard(top) => self.keyboard_top(top),
            // The display link ticked: the frame wanted is drawn; with none wanted it stops.
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            Arrived::Tick => {
                if !self.suspended && std::mem::take(&mut self.frame_wanted) {
                    self.draw();
                }
                if !self.frame_wanted
                    && let Some(ticker) = &self.ticker
                {
                    ticker.run(false);
                }
                return;
            }
            #[cfg(target_os = "android")]
            // Draws the frame wanted, and asks for the next callback before drawing, as C# keeps
            // its callback chain: a frame that ends after the next vsync still draws at the one
            // after it. With no frame wanted the chain stops; this event never asks for one.
            Arrived::Vsync(ns) => {
                self.frame_posted = false;
                if !self.suspended && self.frame_wanted {
                    // Under `set_max_fps`: the vsyncs between two frames pass (a whole number of
                    // refreshes per frame, as C# skips Choreographer callbacks).
                    let period_ns = 1e9 / crate::display_refresh_rate().max(1.0) as f64;
                    let per = crate::refreshes_per_frame() as f64;
                    let since = (ns - self.vsync_drawn) as f64;
                    self.frame_posted = android::post_frame(&self.proxy);
                    if per > 1.0 && self.vsync_drawn > 0 && since < (per - 0.5) * period_ns {
                        return;
                    }
                    self.frame_wanted = false;
                    self.vsync_drawn = ns;
                    self.vsync_ns = Some(ns);
                    self.window.request_redraw();
                }
                return;
            }
        }
        self.redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(target_os = "macos")]
        match event {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => self.momentum_cut = true,
            WindowEvent::MouseWheel { .. } => {
                // `mac_watch_mouse` marked the event: the fingers (or a wheel) end the cut,
                // momentum after a press is dropped.
                if !MAC_MOMENTUM.get() {
                    self.momentum_cut = false;
                } else if self.momentum_cut {
                    return;
                }
            }
            _ => {}
        }
        // A press one of our windows got (X11: not a press on the title bar, `device_event`).
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        if let WindowEvent::MouseInput { state: ElementState::Pressed, .. } = event {
            (self.window_pressed_at, self.frame_press_due) = (Some(Instant::now()), None);
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            if let WindowEvent::Focused(focused) = event {
                if focused {
                    // From another app (not from a popup of ours): the app hears it now, before
                    // the click that may have activated the window reaches it.
                    if self.focus.is_none() && !std::mem::take(&mut self.focus_lost) {
                        self.app.window_focus(true);
                    }
                    self.focus = Some(id);
                } else if self.focus == Some(id) {
                    (self.focus, self.focus_lost) = (None, true);
                }
            }
            if id != self.window.id() {
                // Keys typed while a popup window has the keyboard (macOS) are the app's, as in
                // its window; everything else is the popup's own.
                if !matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::ModifiersChanged(_) | WindowEvent::Ime(_)) {
                    self.popup_event(id, event);
                    return;
                }
            }
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let _ = id;
        if let Some(access) = &mut self.access {
            access.process_event(&self.window, &event);
        }
        match event {
            // The app's closing step (`Ui::on_app_closing`): it may keep its window open, then end
            // itself (`Cx::close_app`).
            WindowEvent::CloseRequested => {
                if self.app.app_closing() {
                    event_loop.exit();
                } else {
                    self.window.request_redraw();
                }
            }
            // The app window moved: popup windows close, as native menus do (they would stay where
            // they were).
            WindowEvent::Moved(_) => {
                self.close_popups();
                // Moved to another monitor: the GPU budget follows its screen.
                report_screen(&self.window);
            }
            #[cfg(not(windows))]
            WindowEvent::ThemeChanged(theme) => {
                self.app.system_theme(system_theme(theme));
                self.redraw();
            }
            WindowEvent::Resized(size) => {
                // The window may be on another monitor now (or the phone turned): the GPU budget's area.
                report_screen(&self.window);
                // Fullscreen changed by the user or the system (macOS' green button) comes as a resize.
                #[cfg(not(any(target_os = "ios", target_os = "android")))]
                self.app.fullscreen(self.window.fullscreen().is_some());
                // The same size: only the safe area changed (Android hears insets as a resize),
                // the surface stays.
                #[cfg(target_os = "android")]
                let kept = std::mem::replace(&mut self.size, size) == size;
                #[cfg(not(target_os = "android"))]
                let kept = self.surface.as_ref().is_some_and(|s| (s.width() as u32, s.height() as u32) == (size.width, size.height));
                if !kept {
                    // A real size change (minimizing included): popup windows close, as native menus do.
                    self.close_popups();
                    self.resized_at = Some(Instant::now());
                    self.surface = None;
                    self.presenter.resize(&self.window, size.width.max(1), size.height.max(1));
                }
                #[cfg(target_os = "android")]
                {
                    self.insets_read = false;
                }
                // The phone turned: UIKit may have told the keyboard's edge while the window still
                // had its old height, which cut it.
                #[cfg(target_os = "ios")]
                self.keyboard_top(self.keyboard_edge);
                #[cfg(any(target_os = "ios", target_os = "android"))]
                self.report_safe_area();
                // Windows reports no Occluded: minimizing comes as a resize to 0 x 0, restoring as
                // the size again.
                #[cfg(target_os = "windows")]
                if let Some(minimized) = self.window.is_minimized().filter(|&m| m != self.occluded) {
                    self.occluded = minimized;
                    self.report_visible(!minimized);
                }
                #[cfg(feature = "designer")]
                if size.width > 0 && size.height > 0 && !self.window.is_minimized().unwrap_or(false) {
                    self.shown_size = size;
                }
                self.redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                // No button down: a hover, which the app coalesces to one per frame.
                let (kind, button) = self.pressed.map_or((PointerKind::Hover, MouseButton::Left), |b| (PointerKind::Move, b));
                self.app.pointer_button(kind, button, self.cursor.0, self.cursor.1, self.now_ms());
                self.redraw();
            }
            WindowEvent::CursorLeft { .. } if self.pressed.is_none() => {
                self.app.pointer_button(PointerKind::Leave, MouseButton::Left, self.cursor.0, self.cursor.1, self.now_ms());
                self.redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = mouse_button(button) else { return };
                let (x, y, now) = (self.cursor.0, self.cursor.1, self.now_ms());
                if state == ElementState::Pressed {
                    self.pressed.get_or_insert(button);
                    self.app.pointer_button(PointerKind::Down, button, x, y, now);
                } else {
                    if self.pressed == Some(button) {
                        self.pressed = None;
                    }
                    self.app.pointer_button(PointerKind::Up, button, x, y, now);
                    // Windows opens a context menu when the right button is released (the
                    // browsers' `contextmenu` event).
                    if button == MouseButton::Right {
                        self.app.context_menu(x, y, ContextMenuSource::Mouse, now);
                    }
                }
                self.redraw();
            }
            WindowEvent::Focused(false) => {
                // The window went to the background with a button down: its release will not arrive.
                if let Some(button) = self.pressed.take() {
                    self.app.pointer_button(PointerKind::Cancel, button, self.cursor.0, self.cursor.1, self.now_ms());
                }
                // Keys released elsewhere do not come back (React clears on `blur`).
                self.app.blur();
                self.redraw();
            }
            // Minimized or covered (desktop), paused (Android onPause / onResume, our winit): an app
            // pauses what it animates (a game). iOS reports its background here as well, but the
            // app is told as C# does it: hidden on resigning active (`suspended`), shown only once
            // active again (`resumed`), not already when it comes to the foreground.
            WindowEvent::Occluded(occluded) => {
                if occluded {
                    self.close_popups();
                }
                self.occluded = occluded;
                #[cfg(not(target_os = "ios"))]
                self.report_visible(!occluded);
                self.redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let m = modifiers.state();
                self.modifiers = Modifiers { shift: m.shift_key(), ctrl: m.control_key(), alt: m.alt_key(), meta: m.super_key() };
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // While an input method composes, Backspace, the arrows and Enter edit or pick its
                // text (Windows reports them as VK_PROCESSKEY, winit as `Process` with the physical
                // key): they never reach the app, or an editor would delete committed text.
                if self.ime_composing || event.logical_key == Key::Named(NamedKey::Process) {
                    return;
                }
                // Android's Back (button or gesture): the app's keys first, then the shell goes
                // back; with nothing to go back to, the app goes to the background as Android
                // apps do (winit reports every key handled, so the system would not).
                #[cfg(target_os = "android")]
                if event.logical_key == Key::Named(NamedKey::BrowserBack) {
                    let down = event.state == ElementState::Pressed;
                    let used = self.key(if down { KeyKind::Down } else { KeyKind::Up }, "BrowserBack", "", event.repeat);
                    if down && !event.repeat && !used && !self.app.back() {
                        android::move_task_to_back();
                    }
                    self.redraw();
                    return;
                }
                // iOS's soft keyboard types Return as the text "\n" with no physical key: the soft
                // return (a single-line editor submits and ends editing, drawnui-cross 6ci).
                #[cfg(target_os = "ios")]
                if matches!(event.physical_key, PhysicalKey::Unidentified(_)) && matches!(&event.logical_key, Key::Character(c) if c == "\n" || c == "\r") {
                    if event.state == ElementState::Pressed {
                        self.app.soft_return();
                        self.sync_access_focus();
                    }
                    self.redraw();
                    return;
                }
                let key = match event.physical_key {
                    PhysicalKey::Code(code) => key_name(code),
                    PhysicalKey::Unidentified(_) => "Unknown",
                };
                let down = event.state == ElementState::Pressed;
                let used = self.key(if down { KeyKind::Down } else { KeyKind::Up }, key, "", event.repeat);
                // Typed text: printable, no Ctrl / Alt / Meta (React KeyChar); AltGr (Ctrl + Alt
                // on Windows) types characters too.
                let m = self.modifiers;
                let plain = !(m.ctrl || m.alt || m.meta) || (m.ctrl && m.alt && !m.meta);
                if let Some(text) = event.text.as_deref().filter(|t| down && plain && !t.chars().any(char::is_control)) {
                    self.key(KeyKind::Char, "", text, event.repeat);
                }
                // A character outside the BMP sent as Unicode key input (text expanders, scripted
                // typing) comes as two key presses, one UTF-16 half each, and winit drops both
                // halves: the message hook joined them.
                #[cfg(windows)]
                if event.text.is_none() && down && plain {
                    if let Some(joined) = surrogates::take() {
                        self.key(KeyKind::Char, "", joined.encode_utf8(&mut [0; 4]), false);
                    }
                }
                // The Menu key or Shift+F10 with no control in keyboard focus: a context menu where
                // the mouse is.
                let shift_f10 = key == "F10" && m.shift && !(m.ctrl || m.alt || m.meta);
                if down && !used && (key == "ContextMenu" || shift_f10) {
                    let now = self.now_ms();
                    self.app.context_menu(self.cursor.0, self.cursor.1, ContextMenuSource::Keyboard, now);
                }
            }
            // Text an IME composed (Chinese, Japanese, the emoji panel).
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.ime_composing = false;
                self.key(KeyKind::Char, "", &text, false);
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => self.ime_composing = !text.is_empty(),
            WindowEvent::Ime(Ime::Disabled) => self.ime_composing = false,
            WindowEvent::MouseWheel { delta, .. } => {
                // Notches: a line is one; pixels (touchpads) count 100 points to a notch, as browsers do,
                // and a scroll moves by them 1:1 (`Gesture::wheel_pixels`).
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x, y),
                    MouseScrollDelta::PixelDelta(p) => {
                        self.app.wheel_pixels();
                        let notch = 100.0 * self.window.scale_factor();
                        ((p.x / notch) as f32, (p.y / notch) as f32)
                    }
                };
                // The dominant axis, and which one it is: winit counts toward the start (up, left)
                // as positive on both.
                let (dominant, horizontal) = if y.abs() >= x.abs() { (y, false) } else { (x, true) };
                // Ctrl or Cmd with the wheel: it asks to zoom (Gesture::wheel_zoom).
                if self.modifiers.ctrl || self.modifiers.meta {
                    self.app.wheel_zoom();
                }
                if self.app.wheel(self.cursor.0, self.cursor.1, dominant, horizontal, self.now_ms()) {
                    self.redraw();
                }
            }
            // The first finger is the pointer, as the left button: no hover (DrawnUI's touch heads); a
            // long press is the engine's LongPressing. The other fingers pinch and turn
            // (`App::pointer_finger`).
            #[cfg(any(target_os = "ios", target_os = "android"))]
            WindowEvent::Touch(touch) => {
                use winit::event::TouchPhase;
                // On Android the time the touch happened, not when the loop got to it (fling velocity).
                #[cfg(target_os = "android")]
                let (x, y, now) = (touch.location.x as f32, touch.location.y as f32, android::touch_time_ms(self.now_ms()));
                #[cfg(not(target_os = "android"))]
                let (x, y, now) = (touch.location.x as f32, touch.location.y as f32, self.now_ms());
                let kind = match touch.phase {
                    TouchPhase::Started if self.touch.is_none() => {
                        self.touch = Some(touch.id);
                        self.pressed = Some(MouseButton::Left);
                        PointerKind::Down
                    }
                    _ if self.touch != Some(touch.id) => {
                        let kind = match touch.phase {
                            TouchPhase::Started => PointerKind::Down,
                            TouchPhase::Moved => PointerKind::Move,
                            TouchPhase::Ended => PointerKind::Up,
                            TouchPhase::Cancelled => PointerKind::Cancel,
                        };
                        self.app.pointer_finger(touch.id, kind, x, y, now);
                        self.redraw();
                        return;
                    }
                    TouchPhase::Started | TouchPhase::Moved => PointerKind::Move,
                    TouchPhase::Ended => PointerKind::Up,
                    TouchPhase::Cancelled => PointerKind::Cancel,
                };
                if matches!(kind, PointerKind::Up | PointerKind::Cancel) {
                    (self.touch, self.pressed) = (None, None);
                }
                self.cursor = (x, y);
                self.app.pointer_touch(kind, x, y, now);
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }
}

/// The popup windows by id, shared with the app's hider; a closed one's window is gone with it.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
type PopupHandles = std::rc::Rc<std::cell::RefCell<Vec<(u32, std::rc::Weak<Window>)>>>;

/// A popup window (`Cx::open_popup_window`): frameless, on top of the app's window (macOS, X11:
/// of every window; Windows: owned, not topmost), no taskbar or Dock
/// entry; on Windows it never takes the activation (WS_EX_NOACTIVATE), on X11 the window manager
/// leaves it alone (override-redirect). Field order is drop order: the surface before what it
/// draws on, the window last.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
struct PopupWindow {
    id: u32,
    surface: Option<skia::Surface>,
    /// `None`: drawn on the CPU into a layered window (`PopupWindowOptions::cpu`, Windows).
    target: Option<PopupTarget>,
    window: std::rc::Rc<Window>,
    /// What the app asked for when it was placed: another size places it again.
    request: crate::PopupWindowRequest,
    /// Shown once its first frame is drawn (no flash of an empty window).
    shown: bool,
    /// Its surface is new (made, resized): the next frame draws it whatever changed.
    stale: bool,
    cursor: (f32, f32),
    /// The mouse is over the room the window keeps around the popup for its shadow, or a press
    /// started there: that room is no part of the popup, its input goes to the app's window.
    through: bool,
    through_press: bool,
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
impl Desktop {

    /// The popup windows follow what the app asked for in its last frame: new ones are made
    /// (hidden until drawn), the ones it closed go, one whose size changed is placed again.
    fn sync_popups(&mut self, event_loop: &ActiveEventLoop) {
        if !self.host.popup_windows_on {
            return;
        }
        let before = self.popups.len();
        let requests = &self.host.popup_windows;
        self.popups.retain(|p| requests.iter().any(|r| r.id == p.id));
        self.popup_handles.borrow_mut().retain(|(_, w)| w.strong_count() > 0);
        let mut changed = before != self.popups.len();
        for i in 0..self.host.popup_windows.len() {
            let request = self.host.popup_windows[i];
            match self.popups.iter().position(|p| p.id == request.id) {
                Some(index) if self.popups[index].request == request => {}
                Some(index) => {
                    let (position, size, _) = self.place_popup(event_loop, &request);
                    let popup = &mut self.popups[index];
                    popup.request = request;
                    popup.window.set_outer_position(position);
                    let _ = popup.window.request_inner_size(size);
                    changed = true;
                }
                None => {
                    let (position, size, _) = self.place_popup(event_loop, &request);
                    let attributes = popup_attributes(&self.window).with_position(position).with_inner_size(size);
                    // Windows: a popup drawn on the CPU is a plain window made layered, for per-pixel alpha.
                    let made = match cfg!(windows) && request.cpu {
                        true => event_loop.create_window(attributes).ok().map(|window| (window, None)),
                        false => self.presenter.popup_window(event_loop, attributes).map(|(window, target)| (window, Some(target))),
                    };
                    let Some((window, target)) = made else {
                        warn!("no popup window could be made");
                        continue;
                    };
                    // Shown and closed at once, as native menus are: no DWM fade or zoom (Windows).
                    #[cfg(windows)]
                    win::no_transitions(&window);
                    #[cfg(target_os = "macos")]
                    mac_no_animation(&window);
                    // A tooltip: the mouse goes through it to the app's window.
                    if request.passive {
                        let _ = window.set_cursor_hittest(false);
                    }
                    // macOS: made on screen already (see `popup_attributes`).
                    let shown = cfg!(target_os = "macos");
                    let window = std::rc::Rc::new(window);
                    self.popup_handles.borrow_mut().push((request.id, std::rc::Rc::downgrade(&window)));
                    self.popups.push(PopupWindow { id: request.id, surface: None, target, window, request, shown, stale: true, cursor: (0.0, 0.0), through: false, through_press: false });
                    self.popup_placed(self.popups.len() - 1);
                    changed = true;
                }
            }
        }
        if changed {
            self.redraw();
        }
    }

    /// Where the popup goes on the screen: at its anchor on the monitor the anchor is on, inside
    /// that monitor's work area, flipped like a native menu where it does not fit. Windows and X11
    /// place windows in physical pixels of one desktop; macOS in points.
    fn place_popup(
        &self,
        event_loop: &ActiveEventLoop,
        request: &crate::PopupWindowRequest,
    ) -> (winit::dpi::Position, winit::dpi::Size, f64) {
        let main_scale = self.window.scale_factor();
        let origin = self.window.inner_position().unwrap_or_default();
        let global = |x: f64, y: f64, scale: f64| if cfg!(target_os = "macos") { (x / scale, y / scale) } else { (x, y) };
        let (ox, oy) = global(origin.x as f64, origin.y as f64, main_scale);
        // The anchor from the canvas's pixels to the screen.
        let (ax, ay) = global(request.anchor.left as f64, request.anchor.top as f64, main_scale);
        let (aw, ah) = global(request.anchor.width() as f64, request.anchor.height() as f64, main_scale);
        let anchor = skia::Rect::from_xywh((ox + ax) as f32, (oy + ay) as f32, aw as f32, ah as f32);
        let bounds_of = |m: &winit::monitor::MonitorHandle| {
            let (scale, position, size) = (m.scale_factor(), m.position(), m.size());
            let (x, y) = global(position.x as f64, position.y as f64, scale);
            let (w, h) = global(size.width as f64, size.height as f64, scale);
            skia::Rect::from_xywh(x as f32, y as f32, w as f32, h as f32)
        };
        let on = |m: &winit::monitor::MonitorHandle| skia::Contains::contains(&bounds_of(m), skia::Point::new(anchor.left, anchor.top));
        let monitor = event_loop.available_monitors().find(on).or_else(|| self.window.current_monitor());
        let (scale, bounds) = match &monitor {
            Some(m) => (m.scale_factor(), work_area(m).unwrap_or_else(|| bounds_of(m))),
            None => (main_scale, skia::Rect::from_xywh(anchor.left, anchor.top, 1e6, 1e6)),
        };
        let to_screen = if cfg!(target_os = "macos") { 1.0 } else { scale as f32 };
        let size = skia::Size::new(request.size.width * to_screen, request.size.height * to_screen);
        let size = skia::Size::new(size.width.ceil().max(1.0), size.height.ceil().max(1.0));
        let m = request.margin;
        let rect = match request.passive {
            // A tooltip at its control or the pointer (`place_tooltip`), in the monitor's pixels.
            true => crate::place_tooltip(anchor, request.tooltip, to_screen, size, bounds),
            // The visible box goes at the anchor, inside the work area; the window that much further
            // out on every side for the room around it (a shadow).
            false => {
                let inner = skia::Size::new(size.width - m.horizontal() * to_screen, size.height - m.vertical() * to_screen);
                let r = match request.beside {
                    true => crate::place_popup_beside(anchor, inner, bounds),
                    false => crate::place_popup(anchor, request.point, inner, bounds),
                };
                skia::Rect::new(r.left - m.left * to_screen, r.top - m.top * to_screen, r.right + m.right * to_screen, r.bottom + m.bottom * to_screen)
            }
        };
        if cfg!(target_os = "macos") {
            let position = winit::dpi::LogicalPosition::new(rect.left as f64, rect.top as f64);
            (position.into(), winit::dpi::LogicalSize::new(rect.width() as f64, rect.height() as f64).into(), scale)
        } else {
            let position = winit::dpi::PhysicalPosition::new(rect.left as i32, rect.top as i32);
            (position.into(), winit::dpi::PhysicalSize::new(rect.width() as u32, rect.height() as u32).into(), scale)
        }
    }

    /// Tells the app where the popup window is: its size in pixels, its scale, its corner from
    /// the canvas's corner in the canvas's pixels.
    fn popup_placed(&mut self, index: usize) {
        let popup = &self.popups[index];
        let (size, scale) = (popup.window.inner_size(), popup.window.scale_factor());
        let (Ok(at), Ok(origin)) = (popup.window.inner_position(), self.window.inner_position()) else { return };
        let offset = if cfg!(target_os = "macos") {
            let main_scale = self.window.scale_factor();
            let (x, y) = (at.x as f64 / scale - origin.x as f64 / main_scale, at.y as f64 / scale - origin.y as f64 / main_scale);
            skia::Point::new((x * main_scale) as f32, (y * main_scale) as f32)
        } else {
            skia::Point::new((at.x - origin.x) as f32, (at.y - origin.y) as f32)
        };
        let id = popup.id;
        self.app.popup_window_placed(id, size.width as f32, size.height as f32, scale as f32, offset);
    }

    /// Draws every popup window after the app's window's frame laid them out; each is shown with
    /// its first frame.
    fn draw_popups(&mut self, time_ms: f64) {
        let mut retry = false;
        for popup in self.popups.iter_mut() {
            // Unchanged: its window keeps showing the last frame.
            if !popup.stale && !self.app.popup_needs_frame(popup.id) {
                continue;
            }
            let size = popup.window.inner_size();
            let (width, height) = (size.width.max(1), size.height.max(1));
            let Some(target) = popup.target.as_mut() else {
                // Drawn on the CPU, then handed to Windows as the layered window's pixels.
                #[cfg(windows)]
                {
                    if popup.surface.as_ref().is_none_or(|s| (s.width() as u32, s.height() as u32) != (width, height)) {
                        popup.surface = skia::surfaces::raster_n32_premul((width as i32, height as i32));
                    }
                    let Some(surface) = popup.surface.as_mut() else { continue };
                    surface.canvas().clear(skia::Color::TRANSPARENT);
                    popup.stale = false;
                    let gpu = self.popup_raster.get_or_insert_with(Gpu::raster);
                    let scale = popup.window.scale_factor() as f32;
                    let mut frame = Frame { surface, gpu, width: width as f32, height: height as f32, scale, time_ms, host: &mut self.host };
                    self.app.popup_frame(popup.id, &mut frame);
                    if !popup.shown {
                        popup.shown = true;
                        popup.window.set_visible(true);
                        win::no_activate(&popup.window);
                    }
                    // After showing too: winit writes the extended style again when it shows the window.
                    win::show_layered(&popup.window, surface);
                }
                continue;
            };
            // No drawable yet (macOS gives none to a window before it is on screen): drawn again
            // at the next frame, not dropped.
            let Some(surface) = self.presenter.begin_popup(target, &mut self.gpu, &mut popup.surface, width, height) else {
                (popup.stale, retry) = (true, true);
                continue;
            };
            popup.stale = false;
            let scale = popup.window.scale_factor() as f32;
            let gpu = match &mut self.cpu {
                Some(cpu) => &mut cpu.gpu,
                None => &mut self.gpu,
            };
            let mut frame = Frame { surface, gpu, width: width as f32, height: height as f32, scale, time_ms, host: &mut self.host };
            self.app.popup_frame(popup.id, &mut frame);
            self.presenter.end_frame(&mut self.gpu, &mut popup.surface);
            self.presenter.present_popup(target, &mut popup.surface);
            if !popup.shown {
                popup.shown = true;
                popup.window.set_visible(true);
                // After showing: winit writes the extended style again when it shows the window.
                #[cfg(windows)]
                win::no_activate(&popup.window);
            }
        }
        if retry {
            self.redraw();
        }
    }

    /// A point of a popup window (its pixels) in the app's window pixels.
    fn popup_to_main(&self, index: usize, x: f32, y: f32) -> Option<(f32, f32)> {
        let popup = &self.popups[index];
        let (at, origin) = (popup.window.inner_position().ok()?, self.window.inner_position().ok()?);
        let (scale, main_scale) = (popup.window.scale_factor(), self.window.scale_factor());
        Some(if cfg!(target_os = "macos") {
            // macOS positions are in points times each window's own scale.
            let (ox, oy) = (at.x as f64 / scale - origin.x as f64 / main_scale, at.y as f64 / scale - origin.y as f64 / main_scale);
            (((ox + x as f64 / scale) * main_scale) as f32, ((oy + y as f64 / scale) * main_scale) as f32)
        } else {
            ((at.x - origin.x) as f32 + x, (at.y - origin.y) as f32 + y)
        })
    }

    /// The point lies in the room around the popup's box (the margin it keeps for its shadow).
    fn in_popup_room(&self, index: usize, x: f32, y: f32) -> bool {
        let popup = &self.popups[index];
        let (m, scale, size) = (popup.request.margin, popup.window.scale_factor() as f32, popup.window.inner_size());
        x < m.left * scale || y < m.top * scale || x >= size.width as f32 - m.right * scale || y >= size.height as f32 - m.bottom * scale
    }

    /// Input over a popup window's shadow room goes to the app's window at the same screen point,
    /// as if the room were not there (a menu bar title under it stays hoverable and clickable).
    fn room_pointer(&mut self, index: usize, kind: PointerKind, button: MouseButton, x: f32, y: f32, now: f64) {
        let Some((mx, my)) = self.popup_to_main(index, x, y) else { return };
        self.cursor = (mx, my);
        self.app.pointer_button(kind, button, mx, my, now);
        if kind == PointerKind::Up && button == MouseButton::Right {
            self.app.context_menu(mx, my, ContextMenuSource::Mouse, now);
        }
        self.redraw();
    }

    /// macOS sends mouse moves to the window with the keyboard only, so a popup window (or the app's
    /// window behind one that has the keyboard) would see no hover. Every move comes here instead
    /// (`mac_watch_mouse`) and goes to the window of ours under the mouse, as on Windows; the one it
    /// left gets a Leave.
    #[cfg(target_os = "macos")]
    fn mac_mouse_moved(&mut self, number: isize) {
        let now = self.now_ms();
        let mut target = mac_cursor_in(&self.window).filter(|t| t.0 == number).map(|(_, x, y)| (None, x, y));
        if target.is_none() {
            target = self.popups.iter().enumerate().find_map(|(i, p)| mac_cursor_in(&p.window).filter(|t| t.0 == number).map(|(_, x, y)| (Some(i), x, y)));
        }
        let over = target.map(|(i, ..)| i.map_or(self.window.id(), |i| self.popups[i].window.id()));
        if self.mac_over != over {
            match self.mac_over {
                Some(id) if id == self.window.id() => {
                    if self.pressed.is_none() {
                        self.app.pointer_button(PointerKind::Leave, MouseButton::Left, self.cursor.0, self.cursor.1, now);
                    }
                }
                Some(id) => self.popup_event(id, WindowEvent::CursorLeft { device_id: winit::event::DeviceId::dummy() }),
                None => {}
            }
            self.mac_over = over;
        }
        match target {
            Some((None, x, y)) => {
                self.cursor = (x, y);
                let (kind, button) = self.pressed.map_or((PointerKind::Hover, MouseButton::Left), |b| (PointerKind::Move, b));
                self.app.pointer_button(kind, button, x, y, now);
                self.redraw();
            }
            Some((Some(i), x, y)) => {
                let id = self.popups[i].window.id();
                let position = winit::dpi::PhysicalPosition::new(x as f64, y as f64);
                self.popup_event(id, WindowEvent::CursorMoved { device_id: winit::event::DeviceId::dummy(), position });
            }
            None => {}
        }
    }

    /// An event of a popup window: the mouse over it, its size, its scale.
    fn popup_event(&mut self, id: WindowId, event: WindowEvent) {
        let Some(index) = self.popups.iter().position(|p| p.window.id() == id) else { return };
        let (popup_id, now) = (self.popups[index].id, self.now_ms());
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = (position.x as f32, position.y as f32);
                self.popups[index].cursor = (x, y);
                let (kind, button) = self.pressed.map_or((PointerKind::Hover, MouseButton::Left), |b| (PointerKind::Move, b));
                // A press keeps its window; without one the mouse goes where it is.
                let room = if self.pressed.is_some() { self.popups[index].through_press } else { self.in_popup_room(index, x, y) };
                let was = std::mem::replace(&mut self.popups[index].through, room);
                if room {
                    if !was {
                        self.app.popup_pointer(popup_id, PointerKind::Leave, MouseButton::Left, x, y, now);
                    }
                    self.room_pointer(index, kind, button, x, y, now);
                    return;
                }
                if was && self.pressed.is_none() {
                    self.app.pointer_button(PointerKind::Leave, MouseButton::Left, self.cursor.0, self.cursor.1, now);
                }
                self.app.popup_pointer(popup_id, kind, button, x, y, now);
                self.redraw();
            }
            WindowEvent::CursorLeft { .. } if self.pressed.is_none() => {
                let (x, y) = self.popups[index].cursor;
                if std::mem::take(&mut self.popups[index].through) {
                    self.app.pointer_button(PointerKind::Leave, MouseButton::Left, self.cursor.0, self.cursor.1, now);
                } else {
                    self.app.popup_pointer(popup_id, PointerKind::Leave, MouseButton::Left, x, y, now);
                }
                self.redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = mouse_button(button) else { return };
                let (x, y) = self.popups[index].cursor;
                let pressed = state == ElementState::Pressed;
                if pressed && self.pressed.is_none() {
                    self.popups[index].through_press = self.popups[index].through;
                }
                if self.popups[index].through_press {
                    if pressed {
                        self.pressed.get_or_insert(button);
                    } else if self.pressed == Some(button) {
                        self.pressed = None;
                        self.popups[index].through_press = false;
                    }
                    let kind = if pressed { PointerKind::Down } else { PointerKind::Up };
                    // The press may close this popup: its window goes, nothing of it is used after.
                    self.room_pointer(index, kind, button, x, y, now);
                    return;
                }
                if state == ElementState::Pressed {
                    self.pressed.get_or_insert(button);
                    self.app.popup_pointer(popup_id, PointerKind::Down, button, x, y, now);
                } else {
                    if self.pressed == Some(button) {
                        self.pressed = None;
                    }
                    self.app.popup_pointer(popup_id, PointerKind::Up, button, x, y, now);
                }
                self.redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x, y),
                    MouseScrollDelta::PixelDelta(p) => {
                        let notch = 100.0 * self.popups[index].window.scale_factor();
                        ((p.x / notch) as f32, (p.y / notch) as f32)
                    }
                };
                let (dominant, horizontal) = if y.abs() >= x.abs() { (y, false) } else { (x, true) };
                let (cx, cy) = self.popups[index].cursor;
                if self.app.popup_wheel(popup_id, cx, cy, dominant, horizontal, now) {
                    self.redraw();
                }
            }
            WindowEvent::Resized(size) => {
                let popup = &mut self.popups[index];
                (popup.surface, popup.stale) = (None, true);
                if let Some(target) = &popup.target {
                    self.presenter.resize_popup(target, &popup.window, size.width, size.height);
                }
                self.popup_placed(index);
                self.redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Moved(_) => {
                self.popup_placed(index);
                self.redraw();
            }
            // Shown or uncovered: X11 keeps nothing of a window that was not on screen (what the
            // first frame drew before it was mapped is gone), it is drawn again.
            WindowEvent::RedrawRequested => {
                self.popups[index].stale = true;
                self.redraw();
            }
            _ => {}
        }
    }
}

/// A popup window: frameless, on top, no taskbar entry, not resizable, transparent where nothing
/// is drawn (round corners), hidden until its first frame (macOS: on screen at once, empty), not
/// activated when shown. Windows: owned by the app's window, which keeps it above that window and
/// moves it with it, and not topmost, so a dialog the app opens (a file picker) and other apps'
/// windows come above it. X11: override-redirect (the window manager does not decorate, move or
/// focus it).
#[cfg(not(any(target_os = "ios", target_os = "android")))]
/// macOS: a popup window comes and goes at once, as native menus do (no AppKit window animation).
/// macOS: a press on the app window's title bar (outside its content area) closes popup windows,
/// as native menus do; AppKit gives the app no event for it, so an app-wide event monitor sees the
/// press before the window handles it (and passes it on unchanged).
#[cfg(target_os = "macos")]
fn mac_watch_mouse(window: &Window, proxy: EventLoopProxy<Arrived>) {
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventPhase, NSEventType, NSView, NSWindow};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: winit's view lives as long as the window; called on the main thread (the event loop).
    let view = unsafe { &*(handle.ns_view.as_ptr() as *const NSView) };
    let Some(main) = view.window() else { return };
    let main = objc2::rc::Retained::as_ptr(&main) as usize;
    let block = block2::RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a live event for the length of the call.
        let e = unsafe { event.as_ref() };
        // Local monitors run on the main thread.
        let Some(mtm) = objc2::MainThreadMarker::new() else { return event.as_ptr() };
        // A move goes to the window under the mouse (`Desktop::mac_mouse_moved`), not to AppKit's
        // pick (the window with the keyboard).
        if e.r#type() == NSEventType::MouseMoved {
            let number = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(NSEvent::mouseLocation(), 0, mtm);
            let _ = proxy.send_event(Arrived::MouseMoved(number));
            return std::ptr::null_mut();
        }
        // winit reports momentum with the same phases as the fingers: the host reads it here.
        if e.r#type() == NSEventType::ScrollWheel {
            MAC_MOMENTUM.set(e.momentumPhase() != NSEventPhase::None);
            return event.as_ptr();
        }
        if let Some(window) = e.window(mtm)
            && objc2::rc::Retained::as_ptr(&window) as usize == main
        {
            let (p, content) = (e.locationInWindow(), window.contentLayoutRect());
            let inside = p.x >= content.origin.x && p.x <= content.origin.x + content.size.width && p.y >= content.origin.y && p.y <= content.origin.y + content.size.height;
            if !inside {
                let _ = proxy.send_event(Arrived::FramePressed);
            }
        }
        event.as_ptr()
    });
    let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown | NSEventMask::MouseMoved | NSEventMask::ScrollWheel;
    // SAFETY: on the main thread; the monitor stays for the app's life.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    std::mem::forget(monitor);
}

#[cfg(target_os = "macos")]
thread_local! {
    /// The scroll event AppKit is about to hand winit is part of a swipe's momentum.
    static MAC_MOMENTUM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The window's number and the mouse in its view's pixels (top-left origin, as winit reports).
#[cfg(target_os = "macos")]
fn mac_cursor_in(window: &Window) -> Option<(isize, f32, f32)> {
    use objc2_app_kit::{NSEvent, NSView};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else { return None };
    // SAFETY: winit's view lives as long as the window; called on the main thread (the event loop).
    let view = unsafe { &*(handle.ns_view.as_ptr() as *const NSView) };
    let w = view.window()?;
    let p = view.convertPoint_fromView(w.convertPointFromScreen(NSEvent::mouseLocation()), None);
    let y = if view.isFlipped() { p.y } else { view.bounds().size.height - p.y };
    let scale = window.scale_factor();
    Some((w.windowNumber(), (p.x * scale) as f32, (y * scale) as f32))
}

#[cfg(target_os = "macos")]
fn mac_no_animation(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowAnimationBehavior};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: winit's view lives as long as the window; called on the main thread (the event loop).
    let view = unsafe { &*(handle.ns_view.as_ptr() as *const NSView) };
    if let Some(window) = view.window() {
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    }
}

#[cfg(not(target_os = "ios"))]
fn popup_attributes(main: &Window) -> WindowAttributes {
    let attributes = WindowAttributes::default()
        .with_title("")
        .with_decorations(false)
        .with_resizable(false)
        .with_transparent(true)
        .with_visible(false)
        .with_active(false);
    #[cfg(not(windows))]
    let attributes = attributes.with_window_level(winit::window::WindowLevel::AlwaysOnTop);
    #[cfg(windows)]
    let attributes = {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use winit::platform::windows::WindowAttributesExtWindows;
        let attributes = attributes.with_skip_taskbar(true);
        match main.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => attributes.with_owner_window(handle.hwnd.get()),
            // No owner to keep it above the app's window: topmost instead.
            _ => attributes.with_window_level(winit::window::WindowLevel::AlwaysOnTop),
        }
    };
    #[cfg(target_os = "linux")]
    let attributes = {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        let _ = main;
        attributes.with_override_redirect(true).with_x11_window_type(vec![WindowType::PopupMenu])
    };
    // macOS: on screen from the start. Its layer gives no drawable to a window that is not, so it
    // could never draw the first frame it waits for; the layer is transparent until then. Made
    // visible but not active, winit orders it front without taking the key window (showing it
    // later with `set_visible` would make it key).
    // No system shadow: macOS draws it, with its edge line, around the whole window, the room
    // around the content included; a popup draws its own.
    #[cfg(target_os = "macos")]
    let attributes = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        let _ = main;
        attributes.with_visible(true).with_has_shadow(false)
    };
    attributes
}

/// The part of the monitor windows may cover (Windows: without the taskbar). `None`: the whole
/// monitor (other systems give no work area through winit).
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn work_area(monitor: &winit::monitor::MonitorHandle) -> Option<skia::Rect> {
    #[cfg(windows)]
    {
        use winit::platform::windows::MonitorHandleExtWindows;
        let mut info = win::MonitorInfo { size: std::mem::size_of::<win::MonitorInfo>() as u32, ..Default::default() };
        // SAFETY: `info` is a MONITORINFO with its size set; the handle is winit's live monitor.
        if unsafe { win::GetMonitorInfoW(monitor.hmonitor(), &mut info) } != 0 {
            let [l, t, r, b] = info.work;
            return Some(skia::Rect::new(l as f32, t as f32, r as f32, b as f32));
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = monitor;
        None
    }
}

/// Windows API the popup windows need beyond winit.
#[cfg(windows)]
mod win {
    /// "Choose your mode" for apps (Settings > Personalization > Colors): `AppsUseLightTheme`, 0 =
    /// dark. Light when the value is missing (the Windows default).
    pub(super) fn apps_theme() -> crate::SystemTheme {
        const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
        const RRF_RT_REG_DWORD: u32 = 0x10;
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
        let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let (mut value, mut size) = (1u32, 4u32);
        // SAFETY: zero-terminated names, a 4-byte buffer for a REG_DWORD.
        let found = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut value as *mut u32).cast(), &mut size)
        } == 0;
        if found && value == 0 { crate::SystemTheme::Dark } else { crate::SystemTheme::Light }
    }

    /// Hears the system's "ImmersiveColorSet" setting change on the app's window (what Settings
    /// sends when the mode changes) and hands the mode read then to the event loop.
    pub(super) fn watch_theme(window: &winit::window::Window, proxy: winit::event_loop::EventLoopProxy<super::Arrived>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
        // ponytail: one proxy kept for the app's life (one window, one subclass); never freed.
        let data = Box::into_raw(Box::new(proxy)) as usize;
        // SAFETY: a live window of this thread; the subclass stays for its life.
        unsafe { SetWindowSubclass(handle.hwnd.get(), Some(theme_proc), 1, data) };
    }

    unsafe extern "system" fn theme_proc(window: isize, msg: u32, wparam: usize, lparam: isize, _id: usize, data: usize) -> isize {
        const WM_SETTINGCHANGE: u32 = 0x1A;
        const WM_NCLBUTTONDOWN: u32 = 0xA1;
        const WM_NCRBUTTONDOWN: u32 = 0xA4;
        // A press on the title bar or an edge: the move / size loop that may follow runs inside the
        // default procedure, so the event goes out first (a press without a move closes popups too).
        if msg == WM_NCLBUTTONDOWN || msg == WM_NCRBUTTONDOWN {
            // SAFETY: `data` is the proxy `watch_theme` leaked for this window.
            let proxy = unsafe { &*(data as *const winit::event_loop::EventLoopProxy<super::Arrived>) };
            let _ = proxy.send_event(super::Arrived::FramePressed);
        }
        if msg == WM_SETTINGCHANGE && lparam != 0 {
            const AREA: &str = "ImmersiveColorSet";
            let name = lparam as *const u16;
            // SAFETY: WM_SETTINGCHANGE's lParam, when set, is a zero-terminated UTF-16 area name;
            // the comparison stops at the first difference, so it never reads past that zero.
            if AREA.encode_utf16().chain([0]).enumerate().all(|(i, c)| unsafe { *name.add(i) } == c) {
                // SAFETY: `data` is the proxy `watch_theme` leaked for this window.
                let proxy = unsafe { &*(data as *const winit::event_loop::EventLoopProxy<super::Arrived>) };
                let _ = proxy.send_event(super::Arrived::Theme(apps_theme()));
            }
        }
        // SAFETY: the message as it came, to the next procedure in the chain.
        unsafe { DefSubclassProc(window, msg, wparam, lparam) }
    }

    type SubclassProc = unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize;
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(window: isize, proc_: Option<SubclassProc>, id: usize, data: usize) -> i32;
        fn DefSubclassProc(window: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(window: isize, attribute: u32, value: *const std::ffi::c_void, size: u32) -> i32;
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(key: isize, sub_key: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut std::ffi::c_void, size: *mut u32) -> i32;
    }

    #[derive(Default)]
    #[repr(C)]
    pub(super) struct MonitorInfo {
        pub size: u32,
        pub monitor: [i32; 4],
        pub work: [i32; 4],
        pub flags: u32,
    }

    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;

    #[link(name = "user32")]
    unsafe extern "system" {
        pub(super) fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
        fn GetWindowLongPtrW(window: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(window: isize, index: i32, value: isize) -> isize;
        #[cfg(feature = "designer")]
        fn IsIconic(window: isize) -> i32;
        #[cfg(feature = "designer")]
        fn ShowWindow(window: isize, command: i32) -> i32;
        #[cfg(feature = "designer")]
        fn SetForegroundWindow(window: isize) -> i32;
    }

    /// Back from the taskbar and in front (`Host::request_window_focus`). Windows may refuse the
    /// foreground to an app that is not active; the taskbar button flashes then.
    #[cfg(feature = "designer")]
    pub(super) fn restore_to_front(window: &winit::window::Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
        let hwnd = handle.hwnd.get();
        const SW_RESTORE: i32 = 9;
        // SAFETY: a live window of this thread.
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_per_meter: i32,
        y_per_meter: i32,
        colors_used: u32,
        colors_important: u32,
    }
    #[repr(C)]
    struct Blend {
        op: u8,
        flags: u8,
        alpha: u8,
        format: u8,
    }
    const WS_EX_LAYERED: isize = 0x0008_0000;
    const AC_SRC_ALPHA: u8 = 1;
    const ULW_ALPHA: u32 = 2;

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(dc: isize) -> isize;
        fn CreateDIBSection(dc: isize, info: *const BitmapInfoHeader, usage: u32, bits: *mut *mut u8, section: isize, offset: u32) -> isize;
        fn SelectObject(dc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn DeleteDC(dc: isize) -> i32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn UpdateLayeredWindow(window: isize, dst: isize, at: *const [i32; 2], size: *const [i32; 2], src: isize, from: *const [i32; 2], key: u32, blend: *const Blend, flags: u32) -> i32;
    }

    /// Makes the window layered and shows `surface` in it with per-pixel alpha (premultiplied
    /// BGRA, top-down): where it is transparent the desktop shows through.
    // ponytail: a bitmap per frame; keep one per window if big popups redraw every frame.
    pub(super) fn show_layered(window: &winit::window::Window, surface: &mut crate::skia::Surface) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
        let hwnd = handle.hwnd.get();
        let (w, h) = (surface.width(), surface.height());
        let header = BitmapInfoHeader {
            size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            width: w,
            height: -h,
            planes: 1,
            bit_count: 32,
            compression: 0,
            size_image: 0,
            x_per_meter: 0,
            y_per_meter: 0,
            colors_used: 0,
            colors_important: 0,
        };
        // SAFETY: a live window of this thread; the DC and the bitmap are freed before returning,
        // and the pixels are written inside the bitmap's w x h x 4 bytes.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if style & WS_EX_LAYERED == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED);
            }
            let dc = CreateCompatibleDC(0);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &header, 0, &mut bits, 0, 0);
            if bitmap != 0 && !bits.is_null() {
                let old = SelectObject(dc, bitmap);
                let pixels = std::slice::from_raw_parts_mut(bits, (w * h * 4) as usize);
                let info = crate::skia::ImageInfo::new((w, h), crate::skia::ColorType::BGRA8888, crate::skia::AlphaType::Premul, None);
                if surface.read_pixels(&info, pixels, (w * 4) as usize, (0, 0)) {
                    let blend = Blend { op: 0, flags: 0, alpha: 255, format: AC_SRC_ALPHA };
                    UpdateLayeredWindow(hwnd, 0, std::ptr::null(), &[w, h], dc, &[0, 0], 0, &blend, ULW_ALPHA);
                }
                SelectObject(dc, old);
                DeleteObject(bitmap);
            }
            DeleteDC(dc);
        }
    }

    /// A click on the window never activates it (native menus): the app's window keeps the
    /// keyboard and its title bar stays active.
    /// No DWM transition when the window is shown or hidden (the fade of a popup window).
    pub(super) fn no_transitions(window: &winit::window::Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
        let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
        let disabled: i32 = 1;
        // SAFETY: a live window of this thread; a 4-byte BOOL.
        unsafe { DwmSetWindowAttribute(handle.hwnd.get(), DWMWA_TRANSITIONS_FORCEDISABLED, (&disabled as *const i32).cast(), 4) };
    }

    pub(super) fn no_activate(window: &winit::window::Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
        let hwnd = handle.hwnd.get();
        // SAFETY: a live window of this thread.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE);
        }
    }
}

/// Android: Vulkan (the default) or OpenGL ES, chosen when the window is made: the app's
/// `gpu_backend`, overridden by the system property `debug.drawnui.gpu` (`gl` / `vulkan`); OpenGL
/// ES on emulators and where the system UI draws with OpenGL, and where Vulkan cannot be made on the
/// window.
#[cfg(target_os = "android")]
mod android_gpu {
    use winit::event_loop::ActiveEventLoop;
    use winit::window::{Window, WindowAttributes};

    use super::{android, gl, vulkan};
    use crate::GpuBackend;
    use crate::{Gpu, skia};

    pub(super) enum Presenter {
        Gl(gl::Presenter),
        Vulkan(vulkan::Presenter),
    }

    impl Presenter {
        pub(super) fn new_active(event_loop: &ActiveEventLoop, attributes: WindowAttributes, backend: GpuBackend) -> (Window, Self) {
            // No Vulkan where the system draws its own UI with OpenGL or on an emulator (drawnui-cross
            // 6j): the emulator's Vulkan passes every call and then writes past its mapped memory
            // on the first image upload, which no fallback can catch.
            let property = |name: &str| android::system_property(name);
            let emulator = ["ro.kernel.qemu", "ro.boot.qemu"].iter().any(|p| property(p).as_deref() == Some("1"));
            let system_gl = matches!(property("debug.hwui.renderer").as_deref(), Some("skiagl" | "opengl"));
            let backend = match property("debug.drawnui.gpu").as_deref() {
                Some("gl" | "opengl") => GpuBackend::OpenGl,
                Some("vulkan" | "vk") => GpuBackend::Vulkan,
                _ if emulator || system_gl => GpuBackend::OpenGl,
                _ => backend,
            };
            if backend == GpuBackend::OpenGl {
                android::log("drawnui: OpenGL ES");
                let (window, presenter) = gl::Presenter::new_active(event_loop, attributes);
                return (window, Self::Gl(presenter));
            }
            let window = event_loop.create_window(attributes).expect("no window");
            match vulkan::Presenter::new(&window) {
                Ok(presenter) => {
                    android::log(&format!("drawnui: Vulkan {}", presenter.describe()));
                    (window, Self::Vulkan(presenter))
                }
                Err(e) => {
                    android::log(&format!("drawnui: no Vulkan ({e}), OpenGL ES"));
                    let (window, presenter) = gl::Presenter::for_window(event_loop, window);
                    (window, Self::Gl(presenter))
                }
            }
        }

        pub(super) fn suspend(&mut self) {
            match self {
                Self::Gl(p) => p.suspend(),
                Self::Vulkan(p) => p.suspend(),
            }
        }

        pub(super) fn resume(&mut self, window: &Window) {
            match self {
                Self::Gl(p) => p.resume(window),
                Self::Vulkan(p) => p.resume(window),
            }
        }

        pub(super) fn gpu(&self) -> Gpu {
            match self {
                Self::Gl(p) => p.gpu(),
                Self::Vulkan(p) => p.gpu(None),
            }
        }

        pub(super) fn gpu_after(&mut self, window: &Window, lost: &mut Gpu) -> Gpu {
            match self {
                Self::Gl(p) => p.gpu_after(window, lost),
                Self::Vulkan(p) => p.gpu(Some(lost)),
            }
        }

        pub(super) fn begin<'a>(
            &mut self,
            gpu: &mut Gpu,
            surface: &'a mut Option<skia::Surface>,
            width: u32,
            height: u32,
        ) -> Option<&'a mut skia::Surface> {
            match self {
                Self::Gl(p) => p.begin(gpu, surface, width, height),
                Self::Vulkan(p) => p.begin(gpu, surface, width, height),
            }
        }

        pub(super) fn end_frame(&mut self, gpu: &mut Gpu, surface: &mut Option<skia::Surface>) {
            match self {
                Self::Gl(p) => p.end_frame(gpu, surface),
                Self::Vulkan(p) => p.end_frame(gpu, surface),
            }
        }

        pub(super) fn present(&mut self, surface: &mut Option<skia::Surface>) {
            match self {
                Self::Gl(p) => p.present(surface),
                Self::Vulkan(p) => p.present(surface),
            }
        }

        pub(super) fn resize(&mut self, window: &Window, width: u32, height: u32) {
            match self {
                Self::Gl(p) => p.resize(window, width, height),
                Self::Vulkan(p) => p.resize(width, height),
            }
        }

        /// The GPU ran everything submitted (before Skia frees what it used).
        pub(super) fn wait_idle(&mut self) {
            if let Self::Vulkan(p) = self {
                p.wait_idle();
            }
        }

        /// The window closes: Vulkan keeps `gpu`'s context for the next window (it leaves a CPU
        /// one in its place); GL lets the host abandon it.
        pub(super) fn keep_gpu(&mut self, gpu: &mut Gpu) {
            if let Self::Vulkan(p) = self {
                p.keep_gpu(std::mem::replace(gpu, Gpu::raster()));
            }
        }
    }
}

/// Android: Skia on Vulkan through ash. One instance and device for the activity; a swapchain on
/// its window (FIFO: presented at vsync, frames still asked for by Choreographer), made again when
/// the size changes or the window comes back. Frames are not waited for on the CPU: the GPU waits
/// for the image to be free (acquire semaphore) and presenting waits for the drawing (render
/// semaphore).
#[cfg(target_os = "android")]
mod vulkan {
    use std::ffi::{c_char, c_void};

    use ash::khr;
    use ash::vk::{self, Handle};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    use crate::{Gpu, skia};

    /// The instance extensions the presenter enables.
    const INSTANCE_EXTENSIONS: [&str; 2] = ["VK_KHR_surface", "VK_KHR_android_surface"];

    /// The device of a closed window and Skia's context on it, for the next window of the process
    /// (as DrawnUi.Net): never destroyed while the process lives. Objects made on the device can
    /// outlive their window: what an add-on keeps per thread (the 3D add-on's pipelines and
    /// images, dropped when `android_main`'s thread ends), images another library imported, Skia
    /// objects freed late. Freed through a destroyed device, they crashed the Mali driver
    /// (an activity made again, the process kept).
    struct Parked {
        entry: ash::Entry,
        instance: ash::Instance,
        version: u32,
        physical: vk::PhysicalDevice,
        device: ash::Device,
        family: u32,
        queue: vk::Queue,
        surface_fn: khr::surface::Instance,
        android_fn: khr::android_surface::Instance,
        swapchain_fn: khr::swapchain::Device,
        device_extensions: Vec<String>,
        ycbcr: bool,
        anisotropy: bool,
        gpu: Option<Gpu>,
    }

    // SAFETY: activities run one after another, each on its own `android_main` thread; the parked
    // device and context are used by one thread at a time (the next window takes them).
    unsafe impl Send for Parked {}

    static PARKED: std::sync::Mutex<Option<Parked>> = std::sync::Mutex::new(None);
    const HARDWARE_BUFFER: &str = "VK_ANDROID_external_memory_android_hardware_buffer";
    const QUEUE_FAMILY_FOREIGN: &str = "VK_EXT_queue_family_foreign";
    /// Device extensions enabled where the device has them (the swapchain always). The ones after
    /// it are what importing camera and video frames needs; in Vulkan 1.1 (Skia's minimum) the
    /// KHR ones are core, listed for drivers that still want them named.
    const DEVICE_EXTENSIONS: [&str; 8] = [
        "VK_KHR_swapchain",
        HARDWARE_BUFFER,
        QUEUE_FAMILY_FOREIGN,
        "VK_KHR_sampler_ycbcr_conversion",
        "VK_KHR_external_memory",
        "VK_KHR_dedicated_allocation",
        "VK_KHR_external_semaphore",
        "VK_KHR_external_semaphore_fd",
    ];

    pub(super) struct Presenter {
        entry: ash::Entry,
        instance: ash::Instance,
        /// The API version the device is used at.
        version: u32,
        physical: vk::PhysicalDevice,
        device: ash::Device,
        family: u32,
        queue: vk::Queue,
        surface_fn: khr::surface::Instance,
        android_fn: khr::android_surface::Instance,
        swapchain_fn: khr::swapchain::Device,
        /// The device extensions enabled (Skia is told them), and the sampler YCbCr conversion
        /// feature: what an app needs to draw camera frames (AHardwareBuffer imports).
        device_extensions: Vec<String>,
        ycbcr: bool,
        /// The samplerAnisotropy feature is on.
        anisotropy: bool,
        /// Null while the app is in the background (the native window is gone).
        surface: vk::SurfaceKHR,
        swapchain: vk::SwapchainKHR,
        rgba: bool,
        usage: vk::ImageUsageFlags,
        extent: vk::Extent2D,
        /// How the window lies on the panel (`current_transform`), quarter turns only: frames are
        /// drawn turned this way, so a panel that cannot turn a layer shows them without the
        /// compositor copying every frame with the GPU.
        turn: vk::SurfaceTransformFlagsKHR,
        images: Vec<vk::Image>,
        /// Skia's surfaces on the swapchain images, made on first use; Skia follows their layout.
        surfaces: Vec<Option<skia::Surface>>,
        /// One more than the images: the GPU may still wait on the one before.
        acquire: Vec<vk::Semaphore>,
        /// One per image, signaled when its drawing ran.
        rendered: Vec<vk::Semaphore>,
        next: usize,
        /// The image of the frame being drawn, and whether its render semaphore will be signaled.
        frame: Option<(u32, bool)>,
        /// The swapchain must be made again (new size, a new window, out of date).
        stale: bool,
        /// Skia's context of a closed window on this device, until `gpu` hands it on; then the
        /// one the host gives back when this window closes (`keep_gpu`).
        kept: std::cell::Cell<Option<Gpu>>,
    }

    impl Presenter {
        pub(super) fn new(window: &Window) -> Result<Self, String> {
            let parked = PARKED.lock().ok().and_then(|mut slot| slot.take());
            if let Some(parked) = parked {
                return Self::reuse(parked, window);
            }
            // SAFETY: plain Vulkan setup; every object made here is destroyed on failure.
            unsafe {
                let entry = ash::Entry::load().map_err(|e| format!("no libvulkan: {e}"))?;
                let loader = entry.try_enumerate_instance_version().ok().flatten().unwrap_or(vk::API_VERSION_1_0);
                let app = vk::ApplicationInfo::default().api_version(loader.min(vk::API_VERSION_1_3));
                let extensions = [khr::surface::NAME.as_ptr(), khr::android_surface::NAME.as_ptr()];
                let info = vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&extensions);
                let instance = entry.create_instance(&info, None).map_err(|e| format!("instance: {e}"))?;
                let surface_fn = khr::surface::Instance::new(&entry, &instance);
                let android_fn = khr::android_surface::Instance::new(&entry, &instance);
                let surface = match window_surface(&android_fn, window) {
                    Ok(surface) => surface,
                    Err(e) => {
                        instance.destroy_instance(None);
                        return Err(e);
                    }
                };
                // A device with a queue that draws and presents to the window.
                let found = instance.enumerate_physical_devices().unwrap_or_default().into_iter().find_map(|p| {
                    let families = instance.get_physical_device_queue_family_properties(p);
                    families.iter().enumerate().find_map(|(i, f)| {
                        let present = surface_fn.get_physical_device_surface_support(p, i as u32, surface).unwrap_or(false);
                        (f.queue_flags.contains(vk::QueueFlags::GRAPHICS) && present).then_some((p, i as u32))
                    })
                });
                let Some((physical, family)) = found else {
                    surface_fn.destroy_surface(surface, None);
                    instance.destroy_instance(None);
                    return Err("no device draws to the window".into());
                };
                let version = instance.get_physical_device_properties(physical).api_version.min(app.api_version);
                let priorities = [1.0];
                let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
                // The swapchain, plus what importing camera and video frames (AHardwareBuffer) needs
                // where the device has it; the hardware buffer one only with its queue-family one.
                let available: Vec<String> = instance
                    .enumerate_device_extension_properties(physical)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|e| e.extension_name_as_c_str().ok().map(|n| n.to_string_lossy().into_owned()))
                    .collect();
                let has = |name: &str| available.iter().any(|a| a == name);
                let hardware_buffers = has(HARDWARE_BUFFER) && has(QUEUE_FAMILY_FOREIGN);
                let device_extensions: Vec<String> = DEVICE_EXTENSIONS
                    .iter()
                    .filter(|name| **name == "VK_KHR_swapchain" || (has(name) && (hardware_buffers || ![HARDWARE_BUFFER, QUEUE_FAMILY_FOREIGN].contains(*name))))
                    .map(|name| (*name).to_owned())
                    .collect();
                let names: Vec<std::ffi::CString> = device_extensions.iter().map(|n| std::ffi::CString::new(n.as_str()).expect("no nul")).collect();
                let extensions: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
                // Sampling YCbCr images (camera frames in the device's own format).
                let mut supported = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
                if version >= vk::API_VERSION_1_1 {
                    let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut supported);
                    instance.get_physical_device_features2(physical, &mut features);
                }
                let ycbcr = supported.sampler_ycbcr_conversion == vk::TRUE;
                let mut enable = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default().sampler_ycbcr_conversion(ycbcr);
                // Anisotropic filtering where the device has it: textures seen at a slant stay sharp
                // (add-ons that sample their own images, such as the 3D add-on).
                let anisotropy = instance.get_physical_device_features(physical).sampler_anisotropy == vk::TRUE;
                let core = vk::PhysicalDeviceFeatures::default().sampler_anisotropy(anisotropy);
                let info = vk::DeviceCreateInfo::default()
                    .queue_create_infos(&queues)
                    .enabled_extension_names(&extensions)
                    .enabled_features(&core)
                    .push_next(&mut enable);
                let device = match instance.create_device(physical, &info, None) {
                    Ok(device) => device,
                    Err(e) => {
                        surface_fn.destroy_surface(surface, None);
                        instance.destroy_instance(None);
                        return Err(format!("device: {e}"));
                    }
                };
                let queue = device.get_device_queue(family, 0);
                let swapchain_fn = khr::swapchain::Device::new(&instance, &device);
                Ok(Self {
                    entry,
                    instance,
                    version,
                    physical,
                    device,
                    family,
                    queue,
                    surface_fn,
                    android_fn,
                    swapchain_fn,
                    device_extensions,
                    ycbcr,
                    anisotropy,
                    surface,
                    swapchain: vk::SwapchainKHR::null(),
                    rgba: true,
                    usage: vk::ImageUsageFlags::COLOR_ATTACHMENT,
                    extent: vk::Extent2D::default(),
                turn: vk::SurfaceTransformFlagsKHR::IDENTITY,
                    images: Vec::new(),
                    surfaces: Vec::new(),
                    acquire: Vec::new(),
                    rendered: Vec::new(),
                    next: 0,
                    frame: None,
                    stale: true,
                    kept: std::cell::Cell::new(None),
                })
            }
        }

        /// The device of a closed window, on the new window.
        fn reuse(parked: Parked, window: &Window) -> Result<Self, String> {
            let surface = window_surface(&parked.android_fn, window)?;
            Ok(Self {
                entry: parked.entry,
                instance: parked.instance,
                version: parked.version,
                physical: parked.physical,
                device: parked.device,
                family: parked.family,
                queue: parked.queue,
                surface_fn: parked.surface_fn,
                android_fn: parked.android_fn,
                swapchain_fn: parked.swapchain_fn,
                device_extensions: parked.device_extensions,
                ycbcr: parked.ycbcr,
                anisotropy: parked.anisotropy,
                surface,
                swapchain: vk::SwapchainKHR::null(),
                rgba: true,
                usage: vk::ImageUsageFlags::COLOR_ATTACHMENT,
                extent: vk::Extent2D::default(),
                turn: vk::SurfaceTransformFlagsKHR::IDENTITY,
                images: Vec::new(),
                surfaces: Vec::new(),
                acquire: Vec::new(),
                rendered: Vec::new(),
                next: 0,
                frame: None,
                stale: true,
                kept: std::cell::Cell::new(parked.gpu),
            })
        }

        /// The window closes: its Skia context stays with the device (`Parked`).
        pub(super) fn keep_gpu(&mut self, gpu: Gpu) {
            self.kept.set(Some(gpu));
        }

        /// The device's name and API version, for the log.
        pub(super) fn describe(&self) -> String {
            // SAFETY: a physical device of the instance.
            let properties = unsafe { self.instance.get_physical_device_properties(self.physical) };
            let name = properties.device_name_as_c_str().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let v = self.version;
            let buffers = self.device_extensions.iter().any(|e| e == HARDWARE_BUFFER);
            format!("{}.{} on {name}, hardware buffers {buffers}, YCbCr {}", vk::api_version_major(v), vk::api_version_minor(v), self.ycbcr)
        }

        /// A Skia context on the device; after `lost`'s, the next epoch. The first one of a window
        /// on a parked device is the context of the window before.
        pub(super) fn gpu(&self, lost: Option<&mut Gpu>) -> Gpu {
            if lost.is_none()
                && let Some(kept) = self.kept.take()
            {
                return kept.reused();
            }
            let entry = self.entry.clone();
            let device_proc_addr = self.instance.fp_v1_0().get_device_proc_addr;
            let instance_proc = move |instance: u64, name: *const c_char| -> *const c_void {
                // SAFETY: a name Skia asks for, on the instance it was given.
                unsafe { entry.get_instance_proc_addr(vk::Instance::from_raw(instance), name) }.map_or(std::ptr::null(), |f| f as *const c_void)
            };
            let device_proc = move |device: u64, name: *const c_char| -> *const c_void {
                // SAFETY: as above, on the device.
                unsafe { device_proc_addr(vk::Device::from_raw(device), name) }.map_or(std::ptr::null(), |f| f as *const c_void)
            };
            // What the device was made with, for Skia: anisotropic filtering and the YCbCr sampler
            // where on.
            let mut ycbcr = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default().sampler_ycbcr_conversion(self.ycbcr);
            let core = vk::PhysicalDeviceFeatures::default().sampler_anisotropy(self.anisotropy);
            let features = vk::PhysicalDeviceFeatures2::default().features(core).push_next(&mut ycbcr);
            // SAFETY: the handles live as long as this presenter, which the host drops after the context.
            // ponytail: a lost device is not made again; a new context on it fails (the host panics).
            unsafe {
                Gpu::new_vulkan(
                    self.instance.handle().as_raw(),
                    self.physical.as_raw(),
                    self.device.handle().as_raw(),
                    self.queue.as_raw(),
                    self.family,
                    self.version,
                    &instance_proc,
                    &device_proc,
                    &INSTANCE_EXTENSIONS,
                    &self.device_extensions.iter().map(String::as_str).collect::<Vec<_>>(),
                    self.ycbcr,
                    self.anisotropy,
                    &features as *const vk::PhysicalDeviceFeatures2 as *const c_void,
                    lost,
                )
            }
            .expect("no Vulkan GPU context")
        }

        pub(super) fn suspend(&mut self) {
            self.wait_idle();
            self.destroy_swapchain();
            // SAFETY: nothing uses the surface any more.
            unsafe { self.surface_fn.destroy_surface(self.surface, None) };
            self.surface = vk::SurfaceKHR::null();
        }

        pub(super) fn resume(&mut self, window: &Window) {
            match window_surface(&self.android_fn, window) {
                Ok(surface) => self.surface = surface,
                Err(e) => super::android::log(&format!("drawnui: Vulkan: {e}")),
            }
            self.stale = true;
        }

        pub(super) fn resize(&mut self, width: u32, height: u32) {
            if (width, height) != (self.extent.width, self.extent.height) {
                self.stale = true;
            }
        }

        pub(super) fn wait_idle(&mut self) {
            // SAFETY: the device is alive.
            let _ = unsafe { self.device.device_wait_idle() };
        }

        /// The next swapchain image as the frame's surface; the GPU waits for it to be free.
        pub(super) fn begin<'a>(
            &mut self,
            gpu: &mut Gpu,
            surface: &'a mut Option<skia::Surface>,
            width: u32,
            height: u32,
        ) -> Option<&'a mut skia::Surface> {
            if self.surface.is_null() {
                return None;
            }
            if self.stale || (width, height) != (self.extent.width, self.extent.height) {
                self.make_swapchain(width, height)?;
            }
            let index = match self.acquire_image() {
                Some(index) => index,
                None => {
                    self.make_swapchain(width, height)?;
                    self.acquire_image()?
                }
            };
            let (w, h) = (self.extent.width as i32, self.extent.height as i32);
            let turned = self.turn != vk::SurfaceTransformFlagsKHR::IDENTITY;
            let (w, h) = if turned { (h, w) } else { (w, h) };
            let (raw, rgba, usage) = (self.images[index as usize].as_raw(), self.rgba, self.usage.as_raw());
            let slot = &mut self.surfaces[index as usize];
            if slot.is_none() {
                // SAFETY: an image of this swapchain, of `usage`; its surface goes before the swapchain.
                *slot = unsafe { gpu.vulkan_surface(raw, rgba, usage, w, h) };
            }
            let mut image = slot.clone()?;
            if turned {
                let m = crate::paint::quarter_turn(self.turn == vk::SurfaceTransformFlagsKHR::ROTATE_90, w as f32, h as f32);
                image.canvas().restore_to_count(1).reset_matrix().concat(&m);
            }
            // SAFETY: the semaphore the acquire signals; unused again before this frame is presented.
            unsafe { gpu.vulkan_wait(&mut image, self.acquire[self.next].as_raw()) };
            self.frame = Some((index, false));
            *surface = Some(image);
            surface.as_mut()
        }

        /// The drawing submitted; it signals the image's render semaphore.
        pub(super) fn end_frame(&mut self, gpu: &mut Gpu, surface: &mut Option<skia::Surface>) {
            if let (Some(image), Some((index, _))) = (surface.as_mut(), self.frame) {
                // SAFETY: the image's render semaphore, waited on by its last present already.
                let signaled = unsafe { gpu.vulkan_flush(image, self.rendered[index as usize].as_raw()) };
                self.frame = Some((index, signaled));
            }
        }

        /// Presents the image once its drawing ran (FIFO: at a vsync).
        pub(super) fn present(&mut self, surface: &mut Option<skia::Surface>) {
            *surface = None;
            let Some((index, signaled)) = self.frame.take() else { return };
            let waits = [self.rendered[index as usize]];
            let (swapchains, indices) = ([self.swapchain], [index]);
            let mut info = vk::PresentInfoKHR::default().swapchains(&swapchains).image_indices(&indices);
            if signaled {
                info = info.wait_semaphores(&waits);
            }
            // SAFETY: an image acquired for this frame, its drawing submitted.
            match unsafe { self.swapchain_fn.queue_present(self.queue, &info) } {
                // Android can report SUBOPTIMAL on every landscape frame when compositor
                // rotation handles an IDENTITY swapchain. Images remain usable. Rebuilding
                // with identical parameters would idle the device every frame. Resize,
                // surface replacement and OUT_OF_DATE still invalidate the swapchain.
                Ok(false) => {}
                // The window lies another way on the panel now (landscape to the other landscape
                // keeps its size).
                Ok(true) => self.stale |= self.window_turn() != self.turn,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.stale = true,
                Err(e) => super::android::log(&format!("drawnui: Vulkan present: {e}")),
            }
            self.next = (self.next + 1) % self.acquire.len().max(1);
        }

        /// `current_transform` when it is a quarter turn, else none.
        fn window_turn(&self) -> vk::SurfaceTransformFlagsKHR {
            use vk::SurfaceTransformFlagsKHR as T;
            // SAFETY: the window's live surface.
            let caps = unsafe { self.surface_fn.get_physical_device_surface_capabilities(self.physical, self.surface) };
            match caps {
                Ok(c) if [T::ROTATE_90, T::ROTATE_270].contains(&c.current_transform) => c.current_transform,
                _ => T::IDENTITY,
            }
        }

        fn acquire_image(&mut self) -> Option<u32> {
            // SAFETY: the swapchain is alive; the semaphore is not waited on by a pending frame.
            match unsafe { self.swapchain_fn.acquire_next_image(self.swapchain, u64::MAX, self.acquire[self.next], vk::Fence::null()) } {
                Ok((index, _)) => Some(index),
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => None,
                Err(e) => {
                    super::android::log(&format!("drawnui: Vulkan acquire: {e}"));
                    None
                }
            }
        }

        /// A swapchain for the window's size: RGBA8 (else BGRA8), FIFO, three images where
        /// allowed, usable as Skia's render target and copy source (SkiaBackdrop).
        fn make_swapchain(&mut self, width: u32, height: u32) -> Option<()> {
            self.wait_idle();
            self.surfaces.clear();
            // SAFETY: the device is idle; the old swapchain goes after the new one is made from it.
            unsafe {
                let caps = self.surface_fn.get_physical_device_surface_capabilities(self.physical, self.surface).ok()?;
                let formats = self.surface_fn.get_physical_device_surface_formats(self.physical, self.surface).ok()?;
                let format = [vk::Format::R8G8B8A8_UNORM, vk::Format::B8G8R8A8_UNORM]
                    .into_iter()
                    .find_map(|wanted| formats.iter().find(|f| f.format == wanted))
                    .copied()?;
                let extent = if caps.current_extent.width != u32::MAX {
                    caps.current_extent
                } else {
                    vk::Extent2D {
                        width: width.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                        height: height.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
                    }
                };
                let mut count = caps.min_image_count.max(3);
                if caps.max_image_count > 0 {
                    count = count.min(caps.max_image_count);
                }
                let optional = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED;
                let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | (caps.supported_usage_flags & optional);
                let turn = self.window_turn();
                let turned = turn != vk::SurfaceTransformFlagsKHR::IDENTITY;
                let drawn = if turned { vk::Extent2D { width: extent.height, height: extent.width } } else { extent };
                let transform = if turned {
                    turn
                } else if caps.supported_transforms.contains(vk::SurfaceTransformFlagsKHR::IDENTITY) {
                    vk::SurfaceTransformFlagsKHR::IDENTITY
                } else {
                    caps.current_transform
                };
                let alpha = [
                    vk::CompositeAlphaFlagsKHR::OPAQUE,
                    vk::CompositeAlphaFlagsKHR::INHERIT,
                    vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
                    vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
                ]
                .into_iter()
                .find(|a| caps.supported_composite_alpha.contains(*a))
                .unwrap_or(vk::CompositeAlphaFlagsKHR::OPAQUE);
                let old = self.swapchain;
                let info = vk::SwapchainCreateInfoKHR::default()
                    .surface(self.surface)
                    .min_image_count(count)
                    .image_format(format.format)
                    .image_color_space(format.color_space)
                    .image_extent(drawn)
                    .image_array_layers(1)
                    .image_usage(usage)
                    .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                    .pre_transform(transform)
                    .composite_alpha(alpha)
                    .present_mode(vk::PresentModeKHR::FIFO)
                    .clipped(true)
                    .old_swapchain(old);
                let made = self.swapchain_fn.create_swapchain(&info, None);
                self.destroy_swapchain();
                let swapchain = match made {
                    Ok(swapchain) => swapchain,
                    Err(e) => {
                        super::android::log(&format!("drawnui: Vulkan swapchain: {e}"));
                        return None;
                    }
                };
                self.swapchain = swapchain;
                self.images = self.swapchain_fn.get_swapchain_images(swapchain).ok()?;
                self.surfaces = self.images.iter().map(|_| None).collect();
                let device = &self.device;
                let semaphore = || device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).ok();
                self.acquire = (0..=self.images.len()).filter_map(|_| semaphore()).collect();
                self.rendered = (0..self.images.len()).filter_map(|_| semaphore()).collect();
                self.rgba = format.format == vk::Format::R8G8B8A8_UNORM;
                (self.usage, self.extent, self.turn, self.next, self.stale) = (usage, extent, turn, 0, false);
            }
            Some(())
        }

        /// The swapchain, its surfaces and semaphores go (the device is idle).
        fn destroy_swapchain(&mut self) {
            self.surfaces.clear();
            self.images.clear();
            // SAFETY: nothing on the GPU uses them any more.
            unsafe {
                for semaphore in self.acquire.drain(..).chain(self.rendered.drain(..)) {
                    self.device.destroy_semaphore(semaphore, None);
                }
                if !self.swapchain.is_null() {
                    self.swapchain_fn.destroy_swapchain(self.swapchain, None);
                }
            }
            self.swapchain = vk::SwapchainKHR::null();
        }
    }

    impl Drop for Presenter {
        fn drop(&mut self) {
            self.wait_idle();
            self.destroy_swapchain();
            // SAFETY: the device is idle; the surface belonged to this window.
            unsafe {
                if !self.surface.is_null() {
                    self.surface_fn.destroy_surface(self.surface, None);
                }
            }
            // The device and Skia's context stay for the next window (`Parked`).
            let mut gpu = self.kept.take();
            if let Some(ctx) = gpu.as_mut() {
                ctx.free_unused();
            }
            let parked = Parked {
                entry: self.entry.clone(),
                instance: self.instance.clone(),
                version: self.version,
                physical: self.physical,
                device: self.device.clone(),
                family: self.family,
                queue: self.queue,
                surface_fn: self.surface_fn.clone(),
                android_fn: self.android_fn.clone(),
                swapchain_fn: self.swapchain_fn.clone(),
                device_extensions: std::mem::take(&mut self.device_extensions),
                ycbcr: self.ycbcr,
                anisotropy: self.anisotropy,
                gpu,
            };
            if let Ok(mut slot) = PARKED.lock() {
                *slot = Some(parked);
            }
        }
    }

    /// A Vulkan surface on the activity's native window.
    fn window_surface(android_fn: &khr::android_surface::Instance, window: &Window) -> Result<vk::SurfaceKHR, String> {
        let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let RawWindowHandle::AndroidNdk(handle) = handle else { return Err("not an Android window".into()) };
        let info = vk::AndroidSurfaceCreateInfoKHR::default().window(handle.a_native_window.as_ptr().cast());
        // SAFETY: the activity's live native window.
        unsafe { android_fn.create_android_surface(&info, None) }.map_err(|e| format!("surface: {e}"))
    }
}

/// Windows and Linux: an OpenGL context through glutin, Skia on its default framebuffer.
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod gl {
    use std::{ffi::CString, num::NonZeroU32};

    use glutin::{
        config::{Config as GlConfigHandle, ConfigTemplateBuilder, GlConfig},
        context::{ContextApi, ContextAttributesBuilder, NotCurrentContext, PossiblyCurrentContext, Robustness},
        display::{GetGlDisplay, GlDisplay},
        prelude::{GlSurface, NotCurrentGlContext},
        surface::{Surface as GlSurfaceHandle, SurfaceAttributesBuilder, SwapInterval, WindowSurface},
    };
    use glutin_winit::DisplayBuilder;
    use raw_window_handle::HasWindowHandle;
    #[cfg(not(target_os = "android"))]
    use winit::event_loop::EventLoop;
    use winit::window::{Window, WindowAttributes};

    #[cfg(not(target_os = "android"))]
    use super::Arrived;
    use crate::{Gpu, skia};

    /// The window and the GL config with the fewest samples (Skia does its own anti-aliasing), from
    /// either of winit's event loops: glutin-winit's trait for them is private.
    macro_rules! display {
        ($event_loop:expr, $attributes:expr) => {
            DisplayBuilder::new()
                .with_preference(if std::env::var_os("DRAWNUI_ANGLE").is_some() { glutin_winit::ApiPreference::PreferEgl } else { glutin_winit::ApiPreference::FallbackEgl })
                .with_window_attributes($attributes.into())
                .build($event_loop, ConfigTemplateBuilder::new().with_alpha_size(8).with_stencil_size(8), |configs| {
                    configs.reduce(|best, c| if c.num_samples() < best.num_samples() { c } else { best }).unwrap()
                })
                .expect("no GL config")
        };
    }

    pub(super) struct Presenter {
        /// `None` while the app is in the background (Android): the native window is gone.
        gl_surface: Option<GlSurfaceHandle<WindowSurface>>,
        gl_context: PossiblyCurrentContext,
        /// Makes a new context when the GPU lost the old one.
        gl_config: GlConfigHandle,
        samples: usize,
        stencil: usize,
    }

    impl Presenter {
        #[cfg(not(target_os = "android"))]
        pub(super) fn new(event_loop: &EventLoop<Arrived>, attributes: WindowAttributes) -> (Window, Self) {
            let (window, gl_config) = display!(event_loop, attributes);
            Self::with(window, gl_config)
        }

        /// `new` from a running event loop (Android makes its window on the first `resumed`).
        #[cfg(target_os = "android")]
        pub(super) fn new_active(event_loop: &winit::event_loop::ActiveEventLoop, attributes: WindowAttributes) -> (Window, Self) {
            let (window, gl_config) = display!(event_loop, attributes);
            Self::with(window, gl_config)
        }

        /// `new_active` on a window made already (Android, after Vulkan could not be made on it).
        #[cfg(target_os = "android")]
        pub(super) fn for_window(event_loop: &winit::event_loop::ActiveEventLoop, window: Window) -> (Window, Self) {
            let (_, gl_config) = DisplayBuilder::new()
                .build(event_loop, ConfigTemplateBuilder::new().with_alpha_size(8).with_stencil_size(8), |configs| {
                    configs.reduce(|best, c| if c.num_samples() < best.num_samples() { c } else { best }).unwrap()
                })
                .expect("no GL config");
            Self::with(Some(window), gl_config)
        }

        fn with(window: Option<Window>, gl_config: GlConfigHandle) -> (Window, Self) {
            let window = window.expect("no window");
            let raw_handle = window.window_handle().expect("no window handle").as_raw();
            let context = gl_context_for(&gl_config, raw_handle);

            let gl_surface = window_surface(&gl_config, &window);
            let gl_context = context.make_current(&gl_surface).expect("GL context not current");
            if let Err(e) = gl_surface.set_swap_interval(&gl_context, SwapInterval::Wait(NonZeroU32::new(1).unwrap())) {
                warn!("vsync not set: {e}");
            }
            let samples = gl_config.num_samples() as usize;
            let stencil = gl_config.stencil_size() as usize;
            (window, Self { gl_surface: Some(gl_surface), gl_context, gl_config, samples, stencil })
        }

        /// The native window went away (Android, the app in the background): its surface goes.
        #[cfg(target_os = "android")]
        pub(super) fn suspend(&mut self) {
            self.gl_surface = None;
        }

        /// A new native window (Android, back in the foreground): a surface on it, current.
        #[cfg(target_os = "android")]
        pub(super) fn resume(&mut self, window: &Window) {
            use glutin::prelude::PossiblyCurrentGlContext;
            let gl_surface = window_surface(&self.gl_config, window);
            self.gl_context.make_current(&gl_surface).expect("GL context not current");
            self.gl_surface = Some(gl_surface);
        }

        pub(super) fn gpu(&self) -> Gpu {
            Gpu::new_gl(gl_interface(&self.gl_config))
                .expect("no GPU context")
                .with_gl_loader(gl_loader(&self.gl_config))
                .with_gl_worker_maker(worker_maker(&self.gl_config, &self.gl_context))
        }

        /// A new GL context and Skia context on the same window after the GPU lost the old ones.
        pub(super) fn gpu_after(&mut self, window: &Window, lost: &mut Gpu) -> Gpu {
            let raw_handle = window.window_handle().expect("no window handle").as_raw();
            let surface = self.gl_surface.as_ref().expect("a window surface");
            self.gl_context = gl_context_for(&self.gl_config, raw_handle).make_current(surface).expect("GL context not current");
            Gpu::new_gl_after(gl_interface(&self.gl_config), lost)
                .expect("no GPU context")
                .with_gl_loader(gl_loader(&self.gl_config))
                .with_gl_worker_maker(worker_maker(&self.gl_config, &self.gl_context))
        }

        /// The window's surface: the default framebuffer, wrapped once per size.
        pub(super) fn begin<'a>(
            &mut self,
            gpu: &mut Gpu,
            surface: &'a mut Option<skia::Surface>,
            width: u32,
            height: u32,
        ) -> Option<&'a mut skia::Surface> {
            // Skia makes none for a window larger than the GPU can render to (a window dragged past
            // the screen many times over): no frame until it is smaller again, never a crash.
            if surface.is_none() {
                *surface = gpu.window_surface(width as i32, height as i32, self.samples, self.stencil);
            }
            surface.as_mut()
        }

        /// The frame's GPU work submitted.
        pub(super) fn end_frame(&mut self, gpu: &mut Gpu, surface: &mut Option<skia::Surface>) {
            if let Some(surface) = surface {
                gpu.end_frame(surface);
            }
        }

        pub(super) fn present(&mut self, _surface: &mut Option<skia::Surface>) {
            if let Some(gl_surface) = &self.gl_surface {
                gl_surface.swap_buffers(&self.gl_context).expect("swap failed");
            }
        }

        pub(super) fn resize(&mut self, _window: &Window, width: u32, height: u32) {
            if let Some(gl_surface) = &self.gl_surface {
                gl_surface.resize(&self.gl_context, NonZeroU32::new(width).unwrap(), NonZeroU32::new(height).unwrap());
            }
        }

        /// A popup window (`Cx::open_popup_window`) with the app window's GL config, and its own
        /// GL surface for the same context: one Skia context draws every window. Its swaps do not
        /// wait for vsync (the app's window paces the frames, both are drawn in one frame).
        #[cfg(not(target_os = "android"))]
        pub(super) fn popup_window(
            &mut self,
            event_loop: &winit::event_loop::ActiveEventLoop,
            attributes: WindowAttributes,
        ) -> Option<(Window, PopupTarget)> {
            use glutin::prelude::PossiblyCurrentGlContext;
            let window = glutin_winit::finalize_window(event_loop, attributes, &self.gl_config).ok()?;
            let gl_surface = window_surface(&self.gl_config, &window);
            if self.gl_context.make_current(&gl_surface).is_ok() {
                let _ = gl_surface.set_swap_interval(&self.gl_context, SwapInterval::DontWait);
            }
            self.make_main_current();
            Some((window, PopupTarget { gl_surface }))
        }

        /// The popup's surface, current: the default framebuffer of its window, wrapped once per size.
        pub(super) fn begin_popup<'a>(
            &mut self,
            target: &mut PopupTarget,
            gpu: &mut Gpu,
            surface: &'a mut Option<skia::Surface>,
            width: u32,
            height: u32,
        ) -> Option<&'a mut skia::Surface> {
            use glutin::prelude::PossiblyCurrentGlContext;
            self.gl_context.make_current(&target.gl_surface).ok()?;
            if surface.is_none() {
                *surface = gpu.window_surface(width as i32, height as i32, self.samples, self.stencil);
            }
            surface.as_mut()
        }

        /// Shows the popup's frame; the app's window is current again.
        pub(super) fn present_popup(&mut self, target: &mut PopupTarget, _surface: &mut Option<skia::Surface>) {
            let _ = target.gl_surface.swap_buffers(&self.gl_context);
            self.make_main_current();
        }

        pub(super) fn resize_popup(&mut self, target: &PopupTarget, _window: &Window, width: u32, height: u32) {
            target.gl_surface.resize(&self.gl_context, NonZeroU32::new(width.max(1)).unwrap(), NonZeroU32::new(height.max(1)).unwrap());
        }

        fn make_main_current(&self) {
            use glutin::prelude::PossiblyCurrentGlContext;
            if let Some(main) = &self.gl_surface {
                let _ = self.gl_context.make_current(main);
            }
        }
    }

    /// A popup window's GL surface (`Presenter::popup_window`).
    pub(super) struct PopupTarget {
        gl_surface: GlSurfaceHandle<WindowSurface>,
    }

    /// A GL surface on the window, its size.
    fn window_surface(gl_config: &GlConfigHandle, window: &Window) -> GlSurfaceHandle<WindowSurface> {
        let raw_handle = window.window_handle().expect("no window handle").as_raw();
        let (width, height): (u32, u32) = window.inner_size().into();
        let surface_attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            raw_handle,
            NonZeroU32::new(width.max(1)).unwrap(),
            NonZeroU32::new(height.max(1)).unwrap(),
        );
        // SAFETY: the window outlives the surface (field order of `Desktop`; Android drops it on suspend).
        unsafe { gl_config.display().create_window_surface(gl_config, &surface_attributes).expect("no GL surface") }
    }

    /// A GL context for the window. It asks to be told of a GPU reset (the context is then lost and
    /// made again, see `Desktop::recreate_gpu`); a driver without that gives a plain one, then GLES.
    fn gl_context_for(gl_config: &GlConfigHandle, raw_handle: raw_window_handle::RawWindowHandle) -> NotCurrentContext {
        let display = gl_config.display();
        let robust = ContextAttributesBuilder::new().with_robustness(Robustness::RobustLoseContextOnReset).build(Some(raw_handle));
        let plain = ContextAttributesBuilder::new().build(Some(raw_handle));
        let gles = ContextAttributesBuilder::new().with_context_api(ContextApi::Gles(None)).build(Some(raw_handle));
        // SAFETY: the window behind `raw_handle` outlives the context (field order of `Desktop`).
        unsafe {
            if std::env::var_os("DRAWNUI_ANGLE").is_some() {
                if let Ok(c) = display.create_context(gl_config, &ContextAttributesBuilder::new().with_context_api(ContextApi::Gles(Some(glutin::context::Version::new(3, 0)))).build(Some(raw_handle))) {
                    return c;
                }
            }
            display
                .create_context(gl_config, &robust)
                .or_else(|_| display.create_context(gl_config, &plain))
                .or_else(|_| display.create_context(gl_config, &gles))
                .expect("no GL context")
        }
    }

    /// The raw handle of the frame's context, to share objects with (`with_sharing`).
    struct Shared(glutin::context::RawContext);

    impl glutin::context::AsRawContext for Shared {
        fn raw_context(&self) -> glutin::context::RawContext {
            self.0
        }
    }

    /// The worker's context (never current yet) and pbuffer, moved to its thread, the only one
    /// using them from then on.
    struct SendWorker(NotCurrentContext, Option<GlSurfaceHandle<glutin::surface::PbufferSurface>>);
    // SAFETY: made on the UI thread but never made current there; the worker alone uses them.
    unsafe impl Send for SendWorker {}

    /// The display, moved to the worker for `get_proc_address`, which EGL, WGL and GLX answer
    /// from any thread.
    struct SendDisplay(glutin::display::Display);
    // SAFETY: only `get_proc_address` is called on it from the worker.
    unsafe impl Send for SendDisplay {}

    /// Makes the GL worker of a context (`Gpu::gl_worker`) when it is first asked for: a context in
    /// its share group (with the same API and robustness, tried in the same order) made current
    /// on a thread of its own (`worker_context`). `None` when the driver refuses a shared context;
    /// when the worker cannot make it current, its jobs report lost.
    fn worker_maker(gl_config: &GlConfigHandle, main: &PossiblyCurrentContext) -> Box<dyn Fn(u32) -> Option<crate::gpu::GlWorker>> {
        use glutin::context::AsRawContext;
        let (gl_config, shared) = (gl_config.clone(), main.raw_context());
        Box::new(move |epoch| {
            // Made here, on the UI thread (about 15 ms, once): WGL refuses to share with a context
            // current on another thread (ERROR_BUSY).
            let (context, pbuffer) = match worker_context(&gl_config, &Shared(shared)) {
                Ok(made) => made,
                Err(e) => {
                    warn!("no GL worker: {e}");
                    return None;
                }
            };
            let (jobs, queue) = std::sync::mpsc::channel();
            let (moved, display) = (SendWorker(context, pbuffer), SendDisplay(gl_config.display()));
            // The worker makes its context current on its own thread; the UI thread does not wait.
            let spawned = std::thread::Builder::new().name("drawnui-gl-worker".into()).spawn(move || {
                let (SendWorker(context, pbuffer), display) = (moved, display);
                let current = match pbuffer {
                    Some(surface) => context.make_current(&surface).map(|c| Box::new((c, surface)) as Box<dyn std::any::Any>).map_err(|e| e.to_string()),
                    None => surfaceless(context),
                };
                match current {
                    Ok(current) => {
                        let load = |name: &str| CString::new(name).map_or(std::ptr::null(), |name| display.0.get_proc_address(name.as_c_str()));
                        crate::gpu::run_gl_jobs(queue, &load);
                        drop(current);
                    }
                    // Never started: every job submitted reports lost.
                    Err(e) => {
                        warn!("no GL worker: its context cannot be made current ({e})");
                        crate::gpu::lose_gl_jobs(queue);
                    }
                }
            });
            if let Err(e) = spawned {
                warn!("no GL worker: {e}");
                return None;
            }
            Some(crate::gpu::GlWorker::new(jobs, epoch))
        })
    }

    /// A context in the share group of the frame's context, with the same API and robustness (tried
    /// in the same order), and a 1 x 1 pbuffer to make it current on where the driver refuses a
    /// context without a surface (WGL on many drivers); `None`: try without one.
    fn worker_context(
        gl_config: &GlConfigHandle,
        share: &Shared,
    ) -> Result<(NotCurrentContext, Option<GlSurfaceHandle<glutin::surface::PbufferSurface>>), String> {
        let display = gl_config.display();
        let robust = ContextAttributesBuilder::new().with_sharing(share).with_robustness(Robustness::RobustLoseContextOnReset).build(None);
        let plain = ContextAttributesBuilder::new().with_sharing(share).build(None);
        let gles = ContextAttributesBuilder::new().with_sharing(share).with_context_api(ContextApi::Gles(None)).build(None);
        // SAFETY: no window behind the context; it lives on the worker's thread.
        let context = unsafe {
            if std::env::var_os("DRAWNUI_ANGLE").is_some() {
                display.create_context(gl_config, &ContextAttributesBuilder::new().with_sharing(share).with_context_api(ContextApi::Gles(Some(glutin::context::Version::new(3, 0)))).build(None))
            } else {
            display
                .create_context(gl_config, &robust)
                .or_else(|_| display.create_context(gl_config, &plain))
                .or_else(|_| display.create_context(gl_config, &gles))
            }
        }
        .map_err(|e| format!("no shared context ({e})"))?;
        let attributes = SurfaceAttributesBuilder::<glutin::surface::PbufferSurface>::new().build(NonZeroU32::MIN, NonZeroU32::MIN);
        // SAFETY: a pbuffer owns its drawable.
        let pbuffer = unsafe { display.create_pbuffer_surface(gl_config, &attributes) }.ok();
        Ok((context, pbuffer))
    }

    /// A context current on this thread without a surface, kept alive by the box.
    fn surfaceless(context: NotCurrentContext) -> Result<Box<dyn std::any::Any>, String> {
        #[allow(unreachable_patterns)]
        match context {
            NotCurrentContext::Egl(c) => c.make_current_surfaceless().map(|c| Box::new(c) as Box<dyn std::any::Any>).map_err(|e| e.to_string()),
            #[cfg(windows)]
            NotCurrentContext::Wgl(c) => c.make_current_surfaceless().map(|c| Box::new(c) as Box<dyn std::any::Any>).map_err(|e| e.to_string()),
            #[cfg(all(unix, not(target_os = "android")))]
            NotCurrentContext::Glx(c) => c.make_current_surfaceless().map(|c| Box::new(c) as Box<dyn std::any::Any>).map_err(|e| e.to_string()),
            _ => Err("no surfaceless context on this platform".into()),
        }
    }

    /// Where the context's GL functions are, for add-ons that draw with GL (`Gpu::gl_proc_address`).
    fn gl_loader(gl_config: &GlConfigHandle) -> std::rc::Rc<dyn Fn(&str) -> *const std::ffi::c_void> {
        let display = gl_config.display();
        std::rc::Rc::new(move |name: &str| CString::new(name).map_or(std::ptr::null(), |name| display.get_proc_address(name.as_c_str())))
    }

    /// Skia's GL functions, from the current context.
    fn gl_interface(gl_config: &GlConfigHandle) -> skia::gpu::gl::Interface {
        let display = gl_config.display();
        skia::gpu::gl::Interface::new_load_with(|name| {
            if name == "eglGetCurrentDisplay" {
                return std::ptr::null();
            }
            display.get_proc_address(CString::new(name).unwrap().as_c_str())
        })
        .expect("no GL interface")
    }
}

/// macOS and iOS: Metal. A CAMetalLayer on the window's view (macOS: the view's layer; iOS: a
/// sublayer the size of the view); every frame draws into the layer's next drawable, and the layer
/// paces the frames to the display. Layer, drawable and touch share one scale: winit's, which is
/// `UIScreen.scale` on iOS (DrawnUI uses it, not `nativeScale`, which Display Zoom changes).
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod metal {
    use objc2::{
        rc::{Retained, autoreleasepool},
        runtime::ProtocolObject,
    };
    #[cfg(target_os = "macos")]
    use objc2_app_kit::NSView;
    use objc2_core_foundation::CGSize;
    #[cfg(target_os = "ios")]
    use objc2_ui_kit::UIView;
    use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable, MTLPixelFormat};
    use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    use crate::{Gpu, skia, skia::gpu::mtl};

    // Field order is drop order: the frame's drawable, then the layer, the queue, the device.
    pub(super) struct Presenter {
        /// The drawable of the frame being drawn, between `begin` and `present`.
        drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
        layer: Retained<CAMetalLayer>,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        /// The view the layer sits in: its bounds give the layer's frame (iOS).
        #[cfg(target_os = "ios")]
        view: Retained<UIView>,
    }

    impl Presenter {
        /// `background`: the app's canvas background (`App::background`); iOS paints the view and
        /// the window behind the canvas with it.
        pub(super) fn new(window: Window, background: skia::Color) -> (Window, Self) {
            #[cfg(not(target_os = "ios"))]
            let _ = background;
            let device = MTLCreateSystemDefaultDevice().expect("no Metal device");
            let queue = device.newCommandQueue().expect("no Metal command queue");
            let layer = CAMetalLayer::new();
            layer.setDevice(Some(&device));
            layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
            // `Gpu::snapshot_canvas` reads the window surface (backdrop and blur effects).
            layer.setFramebufferOnly(false);
            layer.setPresentsWithTransaction(false);
            #[cfg(target_os = "macos")]
            let presenter = {
                let RawWindowHandle::AppKit(handle) = window.window_handle().expect("no window handle").as_raw() else {
                    panic!("not an AppKit window");
                };
                // SAFETY: winit's view lives as long as the window, which outlives the presenter.
                let view = unsafe { &*(handle.ns_view.as_ptr() as *const NSView) };
                view.setWantsLayer(true);
                view.setLayer(Some(&layer.clone().into_super()));
                Self { drawable: None, layer, queue, device }
            };
            #[cfg(target_os = "ios")]
            let presenter = {
                let RawWindowHandle::UiKit(handle) = window.window_handle().expect("no window handle").as_raw() else {
                    panic!("not a UIKit window");
                };
                // SAFETY: winit's view is a live UIView; retained here, it outlives the layer.
                let view = unsafe { Retained::retain(handle.ui_view.as_ptr() as *mut UIView) }.expect("no view");
                view.layer().addSublayer(&layer);
                // The canvas background under the first frame, as the launch screen: no flash of
                // another color at start (a transparent canvas keeps UIKit's own).
                if background.a() > 0 {
                    let f = |c: u8| c as f64 / 255.0;
                    let color = objc2_ui_kit::UIColor::colorWithRed_green_blue_alpha(
                        f(background.r()),
                        f(background.g()),
                        f(background.b()),
                        f(background.a()),
                    );
                    view.setBackgroundColor(Some(&color));
                    if let Some(window) = view.window() {
                        window.setBackgroundColor(Some(&color));
                    }
                }
                Self { drawable: None, layer, queue, device, view }
            };
            #[cfg(target_os = "ios")]
            let size = window.outer_size();
            #[cfg(not(target_os = "ios"))]
            let size = window.inner_size();
            presenter.resize(&window, size.width.max(1), size.height.max(1));
            (window, presenter)
        }

        fn handles(&self) -> (mtl::Handle, mtl::Handle) {
            (Retained::as_ptr(&self.device) as mtl::Handle, Retained::as_ptr(&self.queue) as mtl::Handle)
        }

        pub(super) fn gpu(&self) -> Gpu {
            let (device, queue) = self.handles();
            // SAFETY: the device and the queue live in the presenter, which outlives the context.
            unsafe { Gpu::new_metal(device, queue) }.expect("no GPU context")
        }

        pub(super) fn gpu_after(&mut self, _window: &Window, lost: &mut Gpu) -> Gpu {
            let (device, queue) = self.handles();
            // SAFETY: as in `gpu`.
            unsafe { Gpu::new_metal_after(device, queue, lost) }.expect("no GPU context")
        }

        /// The frame's surface on the layer's next drawable. `None` when the layer gives none.
        pub(super) fn begin<'a>(
            &mut self,
            gpu: &mut Gpu,
            surface: &'a mut Option<skia::Surface>,
            _width: u32,
            _height: u32,
        ) -> Option<&'a mut skia::Surface> {
            let drawable = self.layer.nextDrawable()?;
            let size = self.layer.drawableSize();
            let texture = drawable.texture();
            // SAFETY: the texture belongs to the drawable, kept until `present` drops the surface.
            *surface = unsafe { gpu.drawable_surface(Retained::as_ptr(&texture) as mtl::Handle, size.width as i32, size.height as i32) };
            self.drawable = Some(drawable);
            surface.as_mut()
        }

        /// The frame's GPU work submitted.
        pub(super) fn end_frame(&mut self, gpu: &mut Gpu, surface: &mut Option<skia::Surface>) {
            if let Some(surface) = surface {
                gpu.end_frame(surface);
            }
        }

        /// Presents the drawable after the frame's GPU work (`Gpu::end_frame` submitted it).
        pub(super) fn present(&mut self, surface: &mut Option<skia::Surface>) {
            *surface = None;
            let Some(drawable) = self.drawable.take() else { return };
            autoreleasepool(|_| {
                let Some(commands) = self.queue.commandBuffer() else { return };
                let drawable: Retained<ProtocolObject<dyn MTLDrawable>> = (&drawable).into();
                commands.presentDrawable(&drawable);
                commands.commit();
            });
        }

        /// The layer follows the window: its size in pixels and its scale (Retina).
        pub(super) fn resize(&self, window: &Window, width: u32, height: u32) {
            #[cfg(target_os = "ios")]
            self.layer.setFrame(self.view.bounds());
            self.layer.setContentsScale(window.scale_factor());
            self.layer.setDrawableSize(CGSize::new(width as f64, height as f64));
        }

        /// A popup window (`Cx::open_popup_window`) with a layer of its own on the same device and
        /// queue: one Skia context draws every window. The layer is not opaque (a popup with round
        /// corners), and it does not wait for the display (the app's window paces the frames).
        #[cfg(target_os = "macos")]
        pub(super) fn popup_window(
            &mut self,
            event_loop: &winit::event_loop::ActiveEventLoop,
            attributes: winit::window::WindowAttributes,
        ) -> Option<(Window, PopupTarget)> {
            let window = event_loop.create_window(attributes).ok()?;
            let layer = CAMetalLayer::new();
            layer.setDevice(Some(&self.device));
            layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
            layer.setFramebufferOnly(false);
            layer.setPresentsWithTransaction(false);
            layer.setOpaque(false);
            layer.setDisplaySyncEnabled(false);
            let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else { return None };
            // SAFETY: winit's view lives as long as the window, which outlives the layer's use.
            let view = unsafe { &*(handle.ns_view.as_ptr() as *const NSView) };
            // A layer-hosting view: the layer first, then wantsLayer (Apple's order). The other way
            // round the view is layer-backed, and AppKit paints over the layer, see-through parts
            // included.
            view.setLayer(Some(&layer.clone().into_super()));
            view.setWantsLayer(true);
            let target = PopupTarget { drawable: None, layer };
            let size = window.inner_size();
            self.resize_popup(&target, &window, size.width.max(1), size.height.max(1));
            Some((window, target))
        }

        /// The popup's frame surface on its layer's next drawable.
        #[cfg(target_os = "macos")]
        pub(super) fn begin_popup<'a>(
            &mut self,
            target: &mut PopupTarget,
            gpu: &mut Gpu,
            surface: &'a mut Option<skia::Surface>,
            _width: u32,
            _height: u32,
        ) -> Option<&'a mut skia::Surface> {
            let drawable = target.layer.nextDrawable()?;
            let size = target.layer.drawableSize();
            let texture = drawable.texture();
            // SAFETY: the texture belongs to the drawable, kept until `present_popup` drops the surface.
            *surface = unsafe { gpu.drawable_surface(Retained::as_ptr(&texture) as mtl::Handle, size.width as i32, size.height as i32) };
            target.drawable = Some(drawable);
            surface.as_mut()
        }

        #[cfg(target_os = "macos")]
        pub(super) fn present_popup(&mut self, target: &mut PopupTarget, surface: &mut Option<skia::Surface>) {
            *surface = None;
            let Some(drawable) = target.drawable.take() else { return };
            autoreleasepool(|_| {
                let Some(commands) = self.queue.commandBuffer() else { return };
                let drawable: Retained<ProtocolObject<dyn MTLDrawable>> = (&drawable).into();
                commands.presentDrawable(&drawable);
                commands.commit();
            });
        }

        #[cfg(target_os = "macos")]
        pub(super) fn resize_popup(&self, target: &PopupTarget, window: &Window, width: u32, height: u32) {
            target.layer.setContentsScale(window.scale_factor());
            target.layer.setDrawableSize(CGSize::new(width as f64, height as f64));
        }
    }

    /// A popup window's layer and the drawable of its frame (`Presenter::popup_window`).
    #[cfg(target_os = "macos")]
    pub(super) struct PopupTarget {
        drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
        layer: Retained<CAMetalLayer>,
    }
}

/// iOS: the window and everything drawn with it come with the first `resumed` (UIKit makes
/// windows only once the app has launched); events go to the `Desktop` from then on.
#[cfg(any(target_os = "ios", target_os = "android"))]
mod ios {
    use winit::{
        application::ApplicationHandler,
        event::{StartCause, WindowEvent},
        event_loop::{ActiveEventLoop, EventLoopProxy},
        window::{WindowAttributes, WindowId},
    };

    use super::{Arrived, Desktop, Presenter};

    use crate::App;

    pub(super) struct Launch {
        pub attributes: Option<WindowAttributes>,
        pub make: fn() -> Box<dyn App>,
        pub proxy: EventLoopProxy<Arrived>,
        pub desktop: Option<Desktop>,
    }

    impl ApplicationHandler<Arrived> for Launch {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            match (&mut self.desktop, self.attributes.take()) {
                (Some(desktop), _) => desktop.resumed(event_loop),
                (None, Some(attributes)) => {
                    let app = (self.make)();
                    // iOS: the window goes into the app's scene (the scene lifecycle, ios_scene).
                    #[cfg(target_os = "ios")]
                    let (window, presenter) = {
                        let window = event_loop.create_window(attributes).expect("no window");
                        crate::ios_scene::adopt(&window);
                        Presenter::new(window, app.background())
                    };
                    #[cfg(target_os = "android")]
                    let (window, presenter) = Presenter::new_active(event_loop, attributes, app.gpu_backend());
                    self.desktop = Some(Desktop::new(window, presenter, app, self.proxy.clone()));
                    // The first resume reaches the host too: it makes the screen-reader adapter
                    // (TalkBack; VoiceOver through accesskit_ios, which subclasses winit's view).
                    if let Some(desktop) = &mut self.desktop {
                        desktop.resumed(event_loop);
                    }
                }
                (None, None) => {}
            }
        }

        fn suspended(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(desktop) = &mut self.desktop {
                desktop.suspended(event_loop);
            }
        }

        fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
            if let Some(desktop) = &mut self.desktop {
                desktop.new_events(event_loop, cause);
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(desktop) = &mut self.desktop {
                desktop.about_to_wait(event_loop);
            }
        }

        fn user_event(&mut self, event_loop: &ActiveEventLoop, arrived: Arrived) {
            if let Some(desktop) = &mut self.desktop {
                desktop.user_event(event_loop, arrived);
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
            if let Some(desktop) = &mut self.desktop {
                desktop.window_event(event_loop, id, event);
            }
        }
    }
}

/// Windows, Linux (OpenGL): the host asks the driver to wait for vsync at every swap, but a driver
/// may ignore it (WSLg's software OpenGL returned from every swap at once: 600 frames a second,
/// shown at WSLg's own moments, a ball that stutters). The intervals of the first 60 frames drawn
/// in a row show it; then frames are spaced one refresh apart by the host, as DrawnUI's OpenTK
/// host does with vsync off (`Super.MaxFps` = the monitor's refresh). Where vsync holds nothing
/// changes.
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
struct Pacing {
    /// The monitor's refresh period.
    period: Duration,
    /// Off until the driver is seen ignoring vsync; `None` while that is not known yet.
    on: Option<bool>,
    intervals: Vec<f32>,
    last_start: Option<Instant>,
    /// When pacing: the last frame's slot on the refresh grid. The next slot is one period later,
    /// whenever the wake-up came, so late wake-ups do not add up (16.89 ms instead of 16.67).
    slot: Option<Instant>,
    /// The time the held frame may be drawn.
    due: Option<Instant>,
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
impl Pacing {
    fn new(window: &Window) -> Self {
        let millihertz = window.current_monitor().and_then(|monitor| monitor.refresh_rate_millihertz()).filter(|&mhz| mhz >= 20_000);
        if let Some(mhz) = millihertz {
            crate::set_display_refresh_rate(mhz as f64 / 1000.0);
        }
        let period = Duration::from_secs_f64(1000.0 / millihertz.unwrap_or(60_000) as f64);
        Self { period, on: None, intervals: Vec::with_capacity(60), last_start: None, slot: None, due: None }
    }

    /// The time between two frames: one refresh, or a whole number of them under `set_max_fps`.
    fn step(&self) -> Duration {
        self.period * crate::refreshes_per_frame()
    }

    /// Frames are held on the grid: the driver ignores vsync, or a frame-rate cap is in force.
    fn pacing(&self) -> bool {
        self.on == Some(true) || crate::refreshes_per_frame() > 1
    }

    /// A frame starts: while vsync is not judged yet, its interval counts (frames in a row only).
    /// When pacing, the frame's slot: the one it was held for, else (after a pause, or far behind)
    /// its start.
    fn frame(&mut self, start: Instant) -> Option<Instant> {
        let previous = self.last_start.replace(start);
        if self.pacing() {
            let step = self.step();
            let next = self.slot.map(|slot| slot + step);
            let slot = match next {
                Some(next) if start >= next && start - next < step => next,
                _ => start,
            };
            self.slot = Some(slot);
            return Some(slot);
        }
        if self.on.is_some() {
            return None;
        }
        let interval = (start - previous?).as_secs_f32() * 1000.0;
        if interval > 100.0 {
            self.intervals.clear();
            return None;
        }
        self.intervals.push(interval);
        if self.intervals.len() == 60 {
            self.intervals.sort_by(f32::total_cmp);
            let (median, period_ms) = (self.intervals[30], self.period.as_secs_f32() * 1000.0);
            let ignored = median < period_ms / 2.0;
            if ignored {
                warn!("the driver does not wait for vsync (frames {median:.1} ms apart): frames paced at {:.0} Hz", 1000.0 / period_ms);
            }
            self.on = Some(ignored);
        }
        None
    }

    /// When pacing: the time a frame asked for now may start, if that is later than now.
    fn hold(&self, now: Instant) -> Option<Instant> {
        if !self.pacing() {
            return None;
        }
        let at = self.slot.or(self.last_start)? + self.step();
        (at > now).then_some(at)
    }
}

/// The display link that paces frames on Apple platforms (C# Super.iOS / Super.Mac
/// `CADisplayLink`): paused while no frame is wanted, its rate the display's (120 Hz on ProMotion;
/// on iOS with `CADisableMinimumFrameDurationOnPhone` in Info.plist) or `crate::max_fps` snapped
/// to a divisor of it, as `Super.MaxFps`. iOS: `CADisplayLink`. macOS 14+: the window view's
/// `displayLink`, which follows the view to whatever screen it is on; below 14 there is none
/// (`new` gives `None`) and frames stay winit's redraws.
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod ticker {
    use std::cell::Cell;

    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
    #[cfg(target_os = "macos")]
    use objc2_app_kit::NSView;
    #[cfg(target_os = "macos")]
    use objc2_foundation::NSObjectProtocol;
    use objc2_foundation::{NSObject, NSRunLoop, NSRunLoopCommonModes};
    use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
    #[cfg(target_os = "ios")]
    use objc2_ui_kit::UIScreen;
    use winit::{event_loop::EventLoopProxy, window::Window};

    use super::Arrived;

    pub(crate) struct Target {
        proxy: EventLoopProxy<Arrived>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "DrawnUiTicker"]
        #[ivars = Target]
        pub(crate) struct TickTarget;

        impl TickTarget {
            #[unsafe(method(tick:))]
            fn tick(&self, _link: &CADisplayLink) {
                let _ = self.ivars().proxy.send_event(Arrived::Tick);
            }
        }
    );

    pub(crate) struct Ticker {
        link: Retained<CADisplayLink>,
        _target: Retained<TickTarget>,
        /// The view whose screen gives the display's rate (macOS: it changes with the screen).
        #[cfg(target_os = "macos")]
        view: Retained<NSView>,
        /// The display's highest rate (iOS: one screen).
        #[cfg(target_os = "ios")]
        display_fps: u32,
        /// The rate the link was last given.
        applied: Cell<u32>,
    }

    impl Ticker {
        pub fn new(proxy: EventLoopProxy<Arrived>, window: &Window) -> Option<Self> {
            let mtm = MainThreadMarker::new().expect("not on the main thread");
            let target = mtm.alloc::<TickTarget>().set_ivars(Target { proxy });
            let target: Retained<TickTarget> = unsafe { msg_send![super(target), init] };
            #[cfg(target_os = "ios")]
            let _ = window;
            // SAFETY: the target answers `tick:` with the link as its argument.
            #[cfg(target_os = "ios")]
            let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(&target, sel!(tick:)) };
            #[cfg(target_os = "macos")]
            let (link, view) = {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else { return None };
                // SAFETY: winit's view is a live NSView; retained here, it outlives the link.
                let view = unsafe { Retained::retain(handle.ns_view.as_ptr() as *mut NSView) }?;
                // NSView.displayLink is macOS 14+.
                if !view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
                    return None;
                }
                // SAFETY: as above.
                (unsafe { view.displayLinkWithTarget_selector(&target, sel!(tick:)) }, view)
            };
            link.setPaused(true);
            // SAFETY: the main run loop, on the main thread; common modes keep it ticking while a
            // touch is tracked (iOS) or the window is resized (macOS).
            unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
            Some(Self {
                link,
                _target: target,
                #[cfg(target_os = "macos")]
                view,
                #[cfg(target_os = "ios")]
                display_fps: {
                    #[allow(deprecated)]
                    let fps = UIScreen::mainScreen(mtm).maximumFramesPerSecond();
                    fps.max(30) as u32
                },
                applied: Cell::new(0),
            })
        }

        /// The highest rate of the display the window is on (also `display_refresh_rate`).
        fn display_fps(&self) -> u32 {
            #[cfg(target_os = "ios")]
            let fps = self.display_fps;
            #[cfg(target_os = "macos")]
            let fps = self.view.window().and_then(|w| w.screen()).map_or(60, |s| s.maximumFramesPerSecond().max(30) as u32);
            crate::set_display_refresh_rate(fps as f64);
            fps
        }

        /// Runs (at the cap in force) or pauses the link.
        pub fn run(&self, on: bool) {
            if on {
                let display = self.display_fps();
                let fps = match crate::max_fps() {
                    0 => display,
                    cap if cap >= display => display,
                    // A whole divisor of the display's rate (C# SnapMaxFpsToDisplay).
                    cap => display / display.div_ceil(cap),
                };
                if fps != self.applied.get() {
                    self.applied.set(fps);
                    let fps = fps as f32;
                    self.link.setPreferredFrameRateRange(CAFrameRateRange { minimum: fps, maximum: fps, preferred: fps });
                }
            }
            if self.link.isPaused() == on {
                self.link.setPaused(!on);
            }
        }
    }

    impl Drop for Ticker {
        fn drop(&mut self) {
            // The run loop keeps the link, the link its target.
            self.link.invalidate();
        }
    }
}

/// Frame timing, printed every 300 frames (logcat on Android): CPU time of our frame work, the
/// frame-to-frame interval, the animation step (how far the frame clock moved since the frame
/// before: what animations see; its spread is movement jitter), and what taking the pictures that
/// arrived cost the frame thread.
#[derive(Default)]
struct Stats {
    cpu_ms: Vec<f32>,
    interval_ms: Vec<f32>,
    step_ms: Vec<f32>,
    image_ms: Vec<f32>,
    last_start: Option<Instant>,
    last_time_ms: f64,
}

impl Stats {
    fn frame(&mut self, start: Instant, time_ms: f64) {
        self.cpu_ms.push(start.elapsed().as_secs_f32() * 1000.0);
        if let Some(last) = self.last_start.replace(start) {
            let interval = (start - last).as_secs_f32() * 1000.0;
            self.interval_ms.push(interval);
            // Steps of an animation, not the first frame after a pause.
            if interval < 100.0 {
                self.step_ms.push((time_ms - self.last_time_ms) as f32);
            }
        }
        self.last_time_ms = time_ms;
        if self.cpu_ms.len() == 300 {
            let (cpu, interval) = (summary(&mut self.cpu_ms), summary(&mut self.interval_ms));
            let mut line = format!("frames 300 | cpu ms {cpu} | interval ms {interval}");
            if self.step_ms.len() > 10 {
                let steps = &mut self.step_ms;
                steps.sort_by(f32::total_cmp);
                let at = |p: f32| steps[((steps.len() - 1) as f32 * p) as usize];
                line += &format!(" | step ms p5 {:.2} p50 {:.2} p95 {:.2} (spread {:.2})", at(0.05), at(0.5), at(0.95), at(0.95) - at(0.05));
            }
            if !self.image_ms.is_empty() {
                line += &format!(" | {} images, ms each {}", self.image_ms.len(), summary(&mut self.image_ms));
            }
            #[cfg(target_os = "android")]
            crate::host_desktop::android::log(&line);
            #[cfg(not(target_os = "android"))]
            println!("{line}");
            self.cpu_ms.clear();
            self.interval_ms.clear();
            self.step_ms.clear();
            self.image_ms.clear();
        }
    }
}

fn summary(values: &mut [f32]) -> String {
    values.sort_by(f32::total_cmp);
    let at = |p: f32| values[((values.len() - 1) as f32 * p) as usize];
    format!("p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}", at(0.5), at(0.95), at(0.99), at(1.0))
}

#[cfg(all(test, not(any(target_os = "ios", target_os = "android"))))]
mod image_source_tests {
    use super::read_image_source;

    /// An image at a web address is downloaded with the "http" feature and reported clearly
    /// without it; any other source is an app file.
    #[test]
    fn an_image_source_is_a_web_address_or_an_app_file() {
        let web = read_image_source("https://example.invalid/a.png", &|| false);
        #[cfg(not(feature = "http"))]
        assert_eq!(web, Err("a web address needs drawnui's \"http\" feature".to_string()));
        #[cfg(feature = "http")]
        assert!(web.is_err(), "no such host");
        assert!(read_image_source("no-such-file.png", &|| false).is_err());
    }
}

/// Joins the two UTF-16 halves of a character that arrive as separate WM_CHAR messages (one
/// VK_PACKET key press each): winit turns each half into a key press without text.
#[cfg(windows)]
mod surrogates {
    use std::cell::Cell;

    const WM_CHAR: u32 = 0x0102;

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
    }

    #[derive(Default)]
    pub(super) struct Joiner {
        high: Option<u16>,
    }

    impl Joiner {
        /// Takes one UTF-16 unit of a WM_CHAR: the whole character once its low half follows its
        /// high half; a lone half gives nothing.
        pub(super) fn push(&mut self, unit: u16) -> Option<char> {
            let high = self.high.take();
            match unit {
                0xD800..=0xDBFF => {
                    self.high = Some(unit);
                    None
                }
                0xDC00..=0xDFFF => char::decode_utf16([high?, unit]).next()?.ok(),
                _ => None,
            }
        }
    }

    thread_local! {
        static JOINER: Cell<Joiner> = Cell::new(Joiner::default());
        static JOINED: Cell<Option<char>> = const { Cell::new(None) };
    }

    /// winit's message hook: looks at each WM_CHAR and key press, never takes one (winit still
    /// handles it).
    pub(super) fn hook(msg: *const std::ffi::c_void) -> bool {
        let msg = unsafe { &*(msg as *const Msg) };
        dead_key::watch(msg.message, msg.wparam, msg.lparam);
        if msg.message == WM_CHAR {
            let mut joiner = JOINER.take();
            let joined = joiner.push(msg.wparam as u16);
            JOINER.set(joiner);
            JOINED.set(joined);
        }
        false
    }

    /// The first key press under a keyboard layout makes winit read the whole layout with
    /// `ToUnicodeEx`, which clears the dead key Windows has just stored for that press: the accent
    /// of the first dead key after a start or a layout switch never joins the next letter. At the
    /// message after a dead key's press the hook asks Windows whether the dead key is still
    /// stored, and stores it again only when it is gone.
    pub(super) mod dead_key {
        use std::cell::Cell;

        const WM_KEYDOWN: u32 = 0x0100;
        const WM_SYSKEYDOWN: u32 = 0x0104;
        const VK_SPACE: u32 = 0x20;
        /// ToUnicodeEx: leave the keyboard state as it is (Windows 10 1607).
        const NO_STATE_CHANGE: u32 = 4;

        unsafe extern "system" {
            fn GetKeyboardLayout(thread: u32) -> isize;
            fn GetKeyboardState(state: *mut u8) -> i32;
            fn ToUnicodeEx(key: u32, scan: u32, state: *const u8, out: *mut u16, len: i32, flags: u32, layout: isize) -> i32;
        }

        struct Pending {
            key: u32,
            scan: u32,
            state: [u8; 256],
            layout: isize,
        }

        thread_local! {
            static PENDING: Cell<Option<Box<Pending>>> = const { Cell::new(None) };
        }

        /// What Space would type now, without changing anything: the accent alone while a dead
        /// key is stored, a plain space when none is.
        fn stored(layout: isize) -> bool {
            let (state, mut out) = ([0u8; 256], [0u16; 8]);
            let n = unsafe { ToUnicodeEx(VK_SPACE, 0x39, state.as_ptr(), out.as_mut_ptr(), 8, NO_STATE_CHANGE, layout) };
            !(n == 1 && out[0] == b' ' as u16)
        }

        pub(in super::super) fn watch(message: u32, wparam: usize, lparam: isize) {
            let mut out = [0u16; 8];
            // The message after a dead key's press: winit is done with it.
            if let Some(p) = PENDING.take() {
                if !stored(p.layout) {
                    unsafe { ToUnicodeEx(p.key, p.scan, p.state.as_ptr(), out.as_mut_ptr(), 8, 0, p.layout) };
                }
            }
            if message != WM_KEYDOWN && message != WM_SYSKEYDOWN {
                return;
            }
            let mut state = [0u8; 256];
            if unsafe { GetKeyboardState(state.as_mut_ptr()) } == 0 {
                return;
            }
            let layout = unsafe { GetKeyboardLayout(0) };
            let (key, scan) = (wparam as u32, ((lparam >> 16) & 0xff) as u32);
            // A press that leaves a dead key stored (asked without storing it).
            if unsafe { ToUnicodeEx(key, scan, state.as_ptr(), out.as_mut_ptr(), 8, NO_STATE_CHANGE, layout) } < 0 {
                PENDING.set(Some(Box::new(Pending { key, scan, state, layout })));
            }
        }

        #[cfg(test)]
        mod tests {
            use super::*;

            unsafe extern "system" {
                fn LoadKeyboardLayoutW(id: *const u16, flags: u32) -> isize;
                fn ActivateKeyboardLayout(layout: isize, flags: u32) -> isize;
                fn UnloadKeyboardLayout(layout: isize) -> i32;
            }

            const VK_OEM_7: usize = 0xDE;

            fn type_key(key: u32, scan: u32, layout: isize) -> String {
                let (state, mut out) = ([0u8; 256], [0u16; 8]);
                let n = unsafe { ToUnicodeEx(key, scan, state.as_ptr(), out.as_mut_ptr(), 8, 0, layout) };
                String::from_utf16_lossy(&out[..n.max(0) as usize])
            }

            /// The dead key ' then e under US-International, with winit clearing the stored dead key
            /// between the press and the next message (it reads a new layout) and without (the
            /// layout was read before): both give "é".
            #[test]
            fn a_dead_key_joins_the_next_letter_whether_winit_cleared_it_or_not() {
                std::thread::spawn(|| {
                    let id: Vec<u16> = "00020409\0".encode_utf16().collect();
                    let layout = unsafe { LoadKeyboardLayoutW(id.as_ptr(), 0) };
                    assert_ne!(layout, 0);
                    let before = unsafe { ActivateKeyboardLayout(layout, 0) };
                    let mut results = Vec::new();
                    for cleared in [true, false] {
                        // The press, seen by the hook before TranslateMessage.
                        watch(WM_KEYDOWN, VK_OEM_7, 0x0028_0001);
                        // TranslateMessage stores the dead key.
                        assert_eq!(type_key(VK_OEM_7 as u32, 0x28, layout), "");
                        if cleared {
                            // winit reads the layout: ToUnicodeEx over keys clears the dead key.
                            type_key(0x41, 0x1E, layout);
                            assert!(!stored(layout));
                        }
                        // The next message (the key's release).
                        watch(0x0101, VK_OEM_7, 0xC028_0001);
                        results.push(type_key(0x45, 0x12, layout));
                    }
                    unsafe {
                        ActivateKeyboardLayout(before, 0);
                        UnloadKeyboardLayout(layout);
                    }
                    assert_eq!(results, ["é", "é"]);
                })
                .join()
                .unwrap();
            }

            unsafe extern "system" {
                fn MapVirtualKeyExW(code: u32, map: u32, layout: isize) -> u32;
                fn SetKeyboardState(state: *const u8) -> i32;
            }

            /// Keys winit reads with `ToUnicodeEx` in `prepare_layout`: the ones that can give text.
            fn text_keys() -> Vec<u32> {
                let mut keys = vec![0x20];
                keys.extend(0x30..=0x39);
                keys.extend(0x41..=0x5A);
                keys.extend(0x60..=0x6F);
                keys.extend(0xBA..=0xC0);
                keys.extend(0xDB..=0xDF);
                keys.push(0xE2);
                keys
            }

            fn scan(key: u32, layout: isize) -> u32 {
                unsafe { MapVirtualKeyExW(key, 4, layout) }
            }

            fn chars(key: u32, state: &[u8; 256], flags: u32, layout: isize) -> (i32, String) {
                let mut out = [0u16; 8];
                let n = unsafe { ToUnicodeEx(key, scan(key, layout), state.as_ptr(), out.as_mut_ptr(), 8, flags, layout) };
                (n, String::from_utf16_lossy(&out[..n.max(0) as usize]))
            }

            fn with_mods(shift: bool, altgr: bool, caps: bool) -> [u8; 256] {
                let mut state = [0u8; 256];
                if shift {
                    state[0x10] = 0x80;
                    state[0xA0] = 0x80;
                }
                if altgr {
                    state[0x11] = 0x80;
                    state[0xA2] = 0x80;
                    state[0x12] = 0x80;
                    state[0xA5] = 0x80;
                }
                if caps {
                    state[0x14] = 0x01;
                }
                state
            }

            /// No dead key stored afterwards.
            fn flush(layout: isize) {
                let zero = [0u8; 256];
                while stored(layout) {
                    chars(0x20, &zero, 0, layout);
                }
            }

            /// winit 0.30.13 `prepare_layout`: the numpad keys, then every key under the 16
            /// modifier states in its order, each with ToUnicodeEx flags 0 and a second call
            /// after a dead key.
            fn winit_reads_layout(layout: isize) {
                let mut state = [0u8; 256];
                for key in 0x60..=0x6F {
                    if chars(key, &state, 0, layout).0 < 0 {
                        chars(key, &state, 0, layout);
                    }
                }
                for mods in 0u8..16 {
                    state = with_mods(mods & 1 != 0, false, mods & 8 != 0);
                    if mods & 2 != 0 {
                        state[0x11] = 0x80;
                    }
                    if mods & 4 != 0 {
                        state[0x12] = 0x80;
                    }
                    for key in text_keys() {
                        if scan(key, layout) == 0 {
                            continue;
                        }
                        if chars(key, &state, 0, layout).0 < 0 {
                            chars(key, &state, 0, layout);
                        }
                    }
                }
            }

            /// Every dead key of several layouts, plain, with Shift, AltGr and both, followed by a
            /// letter it joins: the same text as the two presses alone, with winit reading the
            /// layout between the dead key's press and the next message, and with the layout
            /// already read.
            #[test]
            fn every_dead_key_of_common_layouts_joins_its_letter() {
                std::thread::spawn(|| {
                    let layouts = [
                        "00000407", "0000040C", "0000040A", "0000080A", "00000416", "00000405",
                        "00010415", "00000408", "00020409",
                    ];
                    let mut failures = Vec::new();
                    let mut checked = 0;
                    for name in layouts {
                        let id: Vec<u16> = format!("{name}\0").encode_utf16().collect();
                        let layout = unsafe { LoadKeyboardLayoutW(id.as_ptr(), 0) };
                        assert_ne!(layout, 0, "{name}");
                        let before = unsafe { ActivateKeyboardLayout(layout, 0) };
                        let zero = [0u8; 256];
                        for (shift, altgr) in [(false, false), (true, false), (false, true), (true, true)] {
                            let mods = with_mods(shift, altgr, false);
                            for key in text_keys() {
                                if scan(key, layout) == 0 {
                                    continue;
                                }
                                flush(layout);
                                if chars(key, &mods, 0, layout).0 >= 0 {
                                    continue;
                                }
                                // A letter this dead key joins, and the text the two give alone.
                                let mut pair = None;
                                for letter in 0x41..=0x5A {
                                    flush(layout);
                                    chars(key, &mods, 0, layout);
                                    let joined = chars(letter, &zero, 0, layout).1;
                                    flush(layout);
                                    let plain = chars(letter, &zero, 0, layout).1;
                                    if joined.chars().count() == 1 && joined != plain {
                                        pair = Some((letter, joined));
                                        break;
                                    }
                                }
                                let Some((letter, expected)) = pair else { continue };
                                for cleared in [true, false] {
                                    flush(layout);
                                    checked += 1;
                                    unsafe { SetKeyboardState(mods.as_ptr()) };
                                    let lparam = ((scan(key, layout) as isize) << 16) | 1;
                                    watch(WM_KEYDOWN, key as usize, lparam);
                                    // TranslateMessage stores the dead key.
                                    chars(key, &mods, 0, layout);
                                    if cleared {
                                        winit_reads_layout(layout);
                                    }
                                    unsafe { SetKeyboardState(zero.as_ptr()) };
                                    watch(0x0101, key as usize, lparam | 0xC000_0000u32 as isize);
                                    let got = chars(letter, &zero, 0, layout).1;
                                    if got != expected {
                                        failures.push(format!(
                                            "{name} key {key:#x} shift {shift} altgr {altgr} letter {letter:#x} cleared {cleared}: {got:?}, expected {expected:?}"
                                        ));
                                    }
                                }
                            }
                        }
                        flush(layout);
                        unsafe {
                            SetKeyboardState(zero.as_ptr());
                            ActivateKeyboardLayout(before, 0);
                            UnloadKeyboardLayout(layout);
                        }
                    }
                    println!("checked {checked}");
                    assert!(checked > 100, "only {checked} cases");
                    assert!(failures.is_empty(), "{} of {checked} failed:\n{}", failures.len(), failures.join("\n"));
                })
                .join()
                .unwrap();
            }
        }
    }

    /// The character the last WM_CHAR completed, once.
    pub(super) fn take() -> Option<char> {
        JOINED.take()
    }

    #[cfg(test)]
    mod tests {
        use super::Joiner;

        fn units(text: &str) -> Vec<u16> {
            text.encode_utf16().collect()
        }

        #[test]
        fn the_two_halves_make_one_character_and_a_lone_half_nothing() {
            let mut joiner = Joiner::default();
            let [high, low] = units("\u{1F642}")[..] else { panic!() };
            assert_eq!(joiner.push(high), None);
            assert_eq!(joiner.push(low), Some('\u{1F642}'));
            // A low half with no high half before it, a high half followed by a plain unit.
            assert_eq!(joiner.push(low), None);
            assert_eq!(joiner.push(high), None);
            assert_eq!(joiner.push(u16::from(b'a')), None);
            assert_eq!(joiner.push(low), None);
            // Plain characters are winit's: nothing here.
            assert_eq!(units("п").into_iter().map(|u| joiner.push(u)).collect::<Vec<_>>(), [None]);
        }
    }
}
