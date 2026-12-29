//! Headless host: renders a `Ui` into CPU memory, drives frames and pointer input, reads pixels.
//! No window, no GPU. The same role as DrawnUi.Net HeadlessCanvasHost + GestureRobot.
//! Frame time is a synthetic clock that only the test moves, so animations are deterministic.

use skia_safe::{Color, EncodedImageFormat, ImageInfo, Rect, Surface, surfaces};

use crate::gpu::Gpu;
use crate::tree::ControlId;
use crate::ui::Ui;
use crate::{
    App as _, ContextMenuSource, HistoryOp, ImageRequest, Images, KeyKind, Modifiers, TouchEffect, MouseButton, PointerKind,
    key_name,
};

pub struct Headless<S: 'static> {
    pub ui: Ui<S>,
    surface: Surface,
    gpu: Gpu,
    width: i32,
    height: i32,
    scale: f32,
    /// The frame time the next frame gets, milliseconds.
    time_ms: f64,
    /// ImageDoubleBuffered bitmaps wait for `deliver_bakes` instead of being made after each frame.
    hold_bakes: bool,
    /// The requests being made, kept with its capacity: a frame allocates nothing for them.
    baking: Vec<crate::BakeRequest>,
    /// The robot presses with a finger.
    touch: bool,
}

impl<S: 'static> Headless<S> {
    /// A canvas of `width` x `height` pixels at `scale` pixels per point.
    pub fn new(ui: Ui<S>, width: i32, height: i32, scale: f32) -> Self {
        let surface = surfaces::raster(&ImageInfo::new_n32_premul((width, height), None), None, None).expect("raster surface");
        let mut ui = ui;
        ui.tree.synthetic_clock = true;
        // Fonts registered by path load as on the desktop, read from the working folder (a test's:
        // its package folder); one that is not there waits for the test to hand it over.
        ui.load_font_files(|url| std::fs::read(url).ok());
        // ImageDoubleBuffered as on the desktop: bitmaps made apart from the frame.
        ui.tree.bakes.enabled = true;
        Self { ui, surface, gpu: Gpu::raster(), width, height, scale, time_ms: 0.0, hold_bakes: false, baking: Vec::new(), touch: false }
    }

    /// The canvas changes size, as a window does (a minimized desktop window is 1 x 1 pixels).
    pub fn resize(&mut self, width: i32, height: i32) {
        (self.width, self.height) = (width.max(1), height.max(1));
        let info = ImageInfo::new_n32_premul((self.width, self.height), None);
        self.surface = surfaces::raster(&info, None, None).expect("raster surface");
    }

    /// Renders one frame at the current clock time. The ImageDoubleBuffered bitmaps it sent to be
    /// made are made right after, as by a worker that is done before the next frame: they show in it.
    pub fn frame(&mut self) {
        let (width, height) = (self.width as f32, self.height as f32);
        self.ui.draw(self.surface.canvas(), &mut self.gpu, width, height, self.scale, self.time_ms);
        self.ui.deliver_screenshots(&mut self.surface);
        if !self.hold_bakes {
            self.deliver_bakes();
        }
    }

    /// Workers that take their time: ImageDoubleBuffered bitmaps are made only by `deliver_bakes`.
    pub fn hold_bakes(&mut self, hold: bool) {
        self.hold_bakes = hold;
    }

    /// Makes the ImageDoubleBuffered bitmaps sent so far and hands them back, as the desktop's
    /// workers do. Returns how many there were.
    pub fn deliver_bakes(&mut self) -> usize {
        std::mem::swap(&mut self.baking, &mut self.ui.tree.bakes.requests);
        let count = self.baking.len();
        for request in self.baking.drain(..) {
            self.ui.baked(request.id, request.bake());
        }
        count
    }

    /// The GPU context is made again, as a host does after a lost one: the next frame drops what
    /// lived on the old one.
    pub fn gpu_recreated(&mut self) {
        self.gpu = Gpu::raster_after(&self.gpu);
    }

    /// The ImageDoubleBuffered pictures sent so far, for a test's own workers; their bitmaps go
    /// back through `App::baked`.
    pub fn take_bakes(&mut self) -> Vec<crate::BakeRequest> {
        std::mem::take(&mut self.ui.tree.bakes.requests)
    }

    /// No bake workers, as the browser: ImageDoubleBuffered records in the frame, as Image.
    pub fn without_bake_workers(&mut self) {
        self.ui.tree.bakes.enabled = false;
    }

    /// The synthetic clock: the time the next frame gets, and the stamp for input sent by hand.
    pub fn time_ms(&self) -> f64 {
        self.time_ms
    }

    /// Moves the frame clock to `ms` (a clock that started long ago: device uptime, a page open for
    /// days). Frames go on from there.
    pub fn set_time_ms(&mut self, ms: f64) {
        self.time_ms = ms;
    }

    /// Moves the clock forward by `ms`, then lays out without drawing, as a host does while
    /// `Ui::layout_due`. True when the host would draw a frame now (`frame` takes this layout).
    pub fn layout_tick_after(&mut self, ms: f64) -> bool {
        self.time_ms += ms;
        let (width, height) = (self.width as f32, self.height as f32);
        self.ui.layout_tick(width, height, self.scale, self.time_ms)
    }

    /// Moves the clock forward by `ms`, then renders one frame.
    pub fn frame_after(&mut self, ms: f64) {
        self.time_ms += ms;
        self.frame();
    }

    /// Renders frames, 16 ms apart, until nothing is pending: running animations play to their
    /// end, and the clock jumps to every timer that waits (a `cx.after` of 3 s has run when it
    /// returns; to see the state before a timer, step with `frame_after`). A focused editor's
    /// blinking caret does not keep it waiting. Panics when the tree never settles (a
    /// repeat-forever animator, a timer that re-arms itself, an animation longer than 9.6 s).
    pub fn settle(&mut self) {
        self.frame();
        for _ in 0..600 {
            match (self.ui.needs_frame(), self.ui.busy_wake_at()) {
                (true, _) => self.frame_after(16.0),
                (false, _) if self.ui.layout_due() => {
                    if self.layout_tick_after(16.0) {
                        self.frame();
                    }
                }
                (false, Some(wake)) => self.frame_after(wake - self.time_ms),
                (false, None) => return,
            }
        }
        panic!("the tree did not settle in 600 frames: an animator repeats forever or a timer re-arms itself");
    }

    /// The bitmap of a control's Image, ImageDoubleBuffered or ImageComposite cache, as drawn now.
    pub fn cache_image(&self, id: impl Into<ControlId>) -> Option<skia_safe::Image> {
        let cache = self.ui.tree.render.get(id.into().index as usize)?.cache.as_ref()?;
        match (&cache.content, cache.pixels()) {
            (crate::paint::CachedContent::Image(image), None) => Some(image.clone()),
            (crate::paint::CachedContent::Image(image), Some(size)) => image.make_subset(None, skia_safe::IRect::from_size(size), Default::default()),
            _ => None,
        }
    }

    /// How many times the cache of a control was recorded.
    pub fn cache_records(&self, id: impl Into<ControlId>) -> u32 {
        self.ui.tree.render.get(id.into().index as usize).map_or(0, |slot| slot.records)
    }

    // The robot (DrawnUi.Net GestureRobot). Input is stamped with the synthetic clock, so
    // velocities, and with them flings, are the same on every run.

    /// The robot's presses are a finger (`Gesture::touch`) from now on, or a mouse again.
    pub fn use_touch(&mut self, touch: bool) {
        self.touch = touch;
    }

    fn press(&mut self, kind: PointerKind, x: f32, y: f32) {
        match self.touch {
            true => self.ui.pointer_touch(kind, x, y, self.time_ms),
            false => self.ui.pointer(kind, x, y, self.time_ms),
        }
    }

    /// The text the controls put on the clipboard since the last call (`Cx::set_clipboard`).
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.ui.tree.clipboard.take()
    }

    /// The fullscreen state the app asked for since the last call (`Cx::set_fullscreen`).
    pub fn take_fullscreen_request(&mut self) -> Option<bool> {
        self.ui.tree.fullscreen_request.take()
    }

    /// The host reports the app filling the screen or back in its window, as after a request or
    /// the user's F11 / Esc (`Ui::on_fullscreen_changed`).
    pub fn fullscreen(&mut self, on: bool) {
        crate::App::fullscreen(&mut self.ui, on);
    }

    /// The app ended itself since the last call (`Cx::close_app`): the desktop host would close its
    /// window now.
    pub fn take_close_app(&mut self) -> bool {
        std::mem::take(&mut self.ui.tree.close_app)
    }

    /// The user asks to close the app's window, as the desktop host does: true = it closes
    /// (`Ui::on_app_closing`).
    pub fn request_close(&mut self) -> bool {
        let close = crate::App::app_closing(&mut self.ui);
        self.frame_after(16.0);
        close
    }

    /// The system switched to a light or dark appearance (or the host reports it at start), as a
    /// host tells the app (`Ui::on_system_theme_changed`).
    pub fn system_theme(&mut self, theme: crate::SystemTheme) {
        crate::App::system_theme(&mut self.ui, theme);
    }

    /// Pointer down and up at a pixel position, one frame after each.
    pub fn tap(&mut self, x: f32, y: f32) {
        self.press(PointerKind::Down, x, y);
        self.frame();
        self.press(PointerKind::Up, x, y);
        self.settle();
    }

    /// Pointer down and up at a pixel position, one frame after each, then `pause_ms` more: taps in
    /// a quick series (a double tap), nothing settled in between.
    pub fn tap_quick(&mut self, x: f32, y: f32, pause_ms: f64) {
        self.press(PointerKind::Down, x, y);
        self.frame();
        self.press(PointerKind::Up, x, y);
        self.frame_after(pause_ms);
    }

    /// Pointer down, `steps` moves along the way over `duration_ms`, up one step later. A frame
    /// follows every event. Nothing is settled: a fling the release started is still running.
    pub fn pan(&mut self, from: (f32, f32), to: (f32, f32), duration_ms: f64, steps: u32) {
        let step_ms = duration_ms / steps as f64;
        self.press(PointerKind::Down, from.0, from.1);
        self.frame_after(step_ms);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.press(PointerKind::Move, x, y);
            self.frame_after(step_ms);
        }
        self.press(PointerKind::Up, to.0, to.1);
        self.frame_after(step_ms);
    }

    /// Two fingers on a horizontal line through `center`, `from` pixels apart, moving apart (or
    /// together) to `to` in `steps` moves over `duration_ms`, both lifted one step later. The
    /// first finger is the pointer, the second `Ui::pointer_finger`. A frame follows every step.
    pub fn pinch(&mut self, center: (f32, f32), from: f32, to: f32, duration_ms: f64, steps: u32) {
        let step_ms = duration_ms / steps as f64;
        let (x, y) = center;
        self.ui.pointer_touch(PointerKind::Down, x - from / 2.0, y, self.time_ms);
        self.ui.pointer_finger(1, PointerKind::Down, x + from / 2.0, y, self.time_ms);
        self.frame_after(step_ms);
        for i in 1..=steps {
            let spread = from + (to - from) * i as f32 / steps as f32;
            self.ui.pointer_touch(PointerKind::Move, x - spread / 2.0, y, self.time_ms);
            self.ui.pointer_finger(1, PointerKind::Move, x + spread / 2.0, y, self.time_ms);
            self.frame_after(step_ms);
        }
        self.ui.pointer_finger(1, PointerKind::Up, x + to / 2.0, y, self.time_ms);
        self.ui.pointer_touch(PointerKind::Up, x - to / 2.0, y, self.time_ms);
        self.frame_after(step_ms);
    }

    /// A pan, then frames until everything came to rest. A short `duration_ms` makes it a flick.
    pub fn fling(&mut self, from: (f32, f32), to: (f32, f32), duration_ms: f64, steps: u32) {
        self.pan(from, to, duration_ms, steps);
        self.settle();
    }

    /// One wheel event over a pixel position, `delta` in notches, then a frame 16 ms later.
    /// Returns whether a control used the wheel.
    pub fn wheel(&mut self, x: f32, y: f32, delta: f32) -> bool {
        let used = self.ui.wheel(x, y, delta, self.time_ms);
        self.frame_after(16.0);
        used
    }

    /// `wheel` for a horizontal event, `delta` positive = left.
    pub fn wheel_horizontal(&mut self, x: f32, y: f32, delta: f32) -> bool {
        let used = self.ui.wheel_horizontal(x, y, delta, self.time_ms);
        self.frame_after(16.0);
        used
    }

    /// A key goes down (`key` a DOM `code` name: "KeyA", "ArrowLeft", "Space") with `modifiers`
    /// held, then a frame. Returns whether something used it.
    pub fn key_down(&mut self, key: &str, modifiers: Modifiers) -> bool {
        let used = self.ui.key(KeyKind::Down, key_name(key), "", modifiers, false);
        self.frame_after(16.0);
        used
    }

    /// A key goes up, then a frame. Returns whether something used it.
    pub fn key_up(&mut self, key: &str, modifiers: Modifiers) -> bool {
        let used = self.ui.key(KeyKind::Up, key_name(key), "", modifiers, false);
        self.frame_after(16.0);
        used
    }

    /// A key down and up without modifiers. Returns whether something used the down.
    pub fn press_key(&mut self, key: &str) -> bool {
        let used = self.key_down(key, Modifiers::default());
        self.key_up(key, Modifiers::default());
        used
    }

    /// Typed text, one `KeyKind::Char` per character as a keyboard sends them, then a frame.
    pub fn type_text(&mut self, text: &str) {
        let mut buffer = [0u8; 4];
        for c in text.chars() {
            self.ui.key(KeyKind::Char, "", c.encode_utf8(&mut buffer), Modifiers::default(), false);
        }
        self.frame_after(16.0);
    }

    /// The mouse moves to a pixel with no button down, then a frame.
    pub fn hover(&mut self, x: f32, y: f32) {
        self.ui.pointer(PointerKind::Hover, x, y, self.time_ms);
        self.frame_after(16.0);
    }

    /// The mouse leaves the canvas, then a frame.
    pub fn leave(&mut self) {
        self.ui.pointer(PointerKind::Leave, 0.0, 0.0, self.time_ms);
        self.frame_after(16.0);
    }

    /// Pointer down, held still for the long press time (the LongPressing fires in the frame at that
    /// time), then up, then everything settles.
    pub fn long_press(&mut self, x: f32, y: f32) {
        self.press(PointerKind::Down, x, y);
        self.frame();
        self.frame_after(TouchEffect::long_press_time_ms_default());
        self.press(PointerKind::Up, x, y);
        self.settle();
    }

    /// A right click as a browser on Windows sends it: the right button down and up (a Tapped
    /// with `MouseButton::Right`), then the context menu request. Returns whether a control or
    /// the `Ui::on_context_menu` fallback took the menu.
    pub fn right_click(&mut self, x: f32, y: f32) -> bool {
        self.ui.pointer_button(PointerKind::Down, MouseButton::Right, x, y, self.time_ms);
        self.frame();
        self.ui.pointer_button(PointerKind::Up, MouseButton::Right, x, y, self.time_ms);
        let taken = self.ui.context_menu(x, y, ContextMenuSource::Mouse, self.time_ms);
        self.settle();
        taken
    }

    /// Plays the browser for a shell with history: the history changes the frames asked for, in
    /// order (answer a `Back` with `ui.location(hash, Some(depth))`). Turn the history on first
    /// with `ui.set_history_enabled(true)`.
    pub fn take_history(&mut self) -> Vec<HistoryOp> {
        std::mem::take(&mut self.ui.tree.history_ops)
    }

    /// Plays the browser's tab title for an app titled `app_title`: the title the web host sets
    /// when the screen changed since the last call (`true`: the home screen, which keeps the site's
    /// own title when the page opened on it).
    pub fn take_page_title(&mut self, app_title: &str) -> Option<(bool, String)> {
        self.ui.page_title_change(app_title)
    }

    /// Plays a desktop host that shows popup windows in windows of their own (`on`), or one that
    /// leaves them on the canvas (the default, as the browser).
    pub fn popup_windows(&mut self, on: bool) {
        self.ui.set_popup_windows(on);
    }

    /// The popup windows a desktop host would show after the last frame.
    /// Popup `id` as its window shows it (its box and the room around it), drawn now.
    pub fn popup_window_image(&mut self, id: u32) -> Option<skia_safe::Image> {
        self.ui.popup_image(id, &mut self.gpu)
    }

    pub fn popup_window_requests(&self) -> Vec<crate::PopupWindowRequest> {
        self.ui.popup_window_requests(self.scale).collect()
    }

    /// Plays the host making the window of popup `id`: its size in pixels, scale and corner
    /// relative to the canvas (canvas pixels), then everything settles.
    pub fn place_popup_window(&mut self, id: u32, width: f32, height: f32, scale: f32, offset: skia_safe::Point) {
        self.ui.popup_window_placed(id, width, height, scale, offset);
        self.settle();
    }

    /// The popup window `id` drawn into a surface of `width` x `height` pixels.
    pub fn draw_popup_window(&mut self, id: u32, width: i32, height: i32) -> Surface {
        let mut surface = surfaces::raster(&ImageInfo::new_n32_premul((width, height), None), None, None).expect("raster surface");
        self.ui.draw_popup(id, surface.canvas(), &mut self.gpu);
        surface
    }

    /// A tap in the popup window `id`, at its pixel position, as `tap`.
    pub fn popup_tap(&mut self, id: u32, x: f32, y: f32) {
        self.ui.popup_pointer(id, PointerKind::Down, MouseButton::Left, x, y, self.time_ms);
        self.frame();
        self.ui.popup_pointer(id, PointerKind::Up, MouseButton::Left, x, y, self.time_ms);
        self.settle();
    }

    /// The mouse moves over the popup window `id` (`Some` pixel), or leaves it, then a frame.
    pub fn popup_hover(&mut self, id: u32, at: Option<(f32, f32)>) {
        let (kind, (x, y)) = at.map_or((PointerKind::Leave, (0.0, 0.0)), |at| (PointerKind::Hover, at));
        self.ui.popup_pointer(id, kind, MouseButton::Left, x, y, self.time_ms);
        self.frame_after(16.0);
    }

    /// The drawing rect of a control, pixels.
    pub fn rect(&self, id: impl Into<ControlId>) -> Rect {
        self.ui.tree.base(id).map(|b| b.rect).unwrap_or_default()
    }

    /// Color of one pixel of the last frame.
    pub fn pixel(&mut self, x: i32, y: i32) -> Color {
        self.surface.peek_pixels().expect("raster pixels").get_color((x, y))
    }

    /// Plays the host for the asset channel (SVG files, Lottie JSON, shader sources): every
    /// request is answered through `App::asset` with `bytes_of(url)` (`None` = the load fails:
    /// empty bytes), until none is left. Returns the urls answered, in order.
    pub fn deliver_assets(&mut self, bytes_of: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<String> {
        let mut answered = Vec::new();
        loop {
            let requests = self.ui.tree.assets.take_requests();
            if requests.is_empty() {
                return answered;
            }
            for (id, url) in requests {
                self.ui.asset(id, bytes_of(&url).unwrap_or_default());
                answered.push(url);
            }
        }
    }

    /// Plays the host for images: every request the manager has is answered through
    /// `App::image` with the file bytes `bytes_of(source)` decoded at the size it asked for
    /// (`None` = the load fails), until it has none left: an answer frees a slot for a queued
    /// source, and a control that needs more than arrived asks again. Returns the requests
    /// answered, in order. What controls ask for in a later frame is for the next call.
    pub fn deliver_images(&mut self, bytes_of: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<ImageRequest> {
        let mut answered = Vec::new();
        loop {
            let requests = self.ui.tree.images.take_requests();
            if requests.is_empty() {
                return answered;
            }
            for request in &requests {
                let bytes = bytes_of(&request.source);
                let decoded = bytes.and_then(|b| match request.frames {
                    true => Images::decode_frames(&b),
                    false => Images::decode(&b, request.width, request.height),
                });
                self.ui.image(request.id, decoded);
            }
            answered.extend(requests);
        }
    }

    pub fn save_png(&mut self, path: &str) {
        let image = self.surface.image_snapshot();
        let data = image.encode(None, EncodedImageFormat::PNG, None).expect("png");
        std::fs::write(path, data.as_bytes()).expect("write png");
    }
}
