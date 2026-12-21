use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Graphics {
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

#[derive(Default)]
pub(super) struct Scenery {
    pub small: Vec<(NodeId, f32)>,
    pub posts: Vec<NodeId>,
    pub post_lod: Option<(MeshId, MaterialId, MaterialId)>,
    pub stays: Vec<(NodeId, MeshId, MaterialId)>,
    pub crowns: Vec<(NodeId, MeshId, MaterialId)>,
}

impl Scenery {
    pub fn apply(&self, w: &mut World3D, preset: Graphics, scale: f32) {
        for &(id, mesh, material) in &self.stays {
            w.node(id).set_distant_lod(150. * scale, 180. * scale, mesh, material);
        }
        for &(id, mesh, material) in &self.crowns {
            if preset == Graphics::Ultra {
                w.node(id).clear_distant_lod();
            } else {
                w.node(id).set_distant_lod(145. * scale, 175. * scale, mesh, material);
            }
        }
        if let Some((mesh, material, steel)) = self.post_lod {
            for &id in &self.posts {
                let n = w.node(id);
                n.casts_shadow = preset != Graphics::Low;
                if preset == Graphics::Low {
                    // Preserve spacing and silhouette. Beyond 12 m the bevel is subpixel.
                    n.set_distant_lod(10. * scale, 12. * scale, mesh, material);
                    n.max_distance = 90.;
                    n.fade_start = 86.;
                } else {
                    if preset == Graphics::Ultra {
                        n.clear_distant_lod();
                    } else {
                        // Keep metallic response and silhouette. Only bevels are subpixel.
                        n.set_distant_lod(90. * scale, 115. * scale, mesh, steel);
                    }
                    n.max_distance = if preset == Graphics::High { 165. } else { f32::INFINITY };
                    n.fade_start = n.max_distance * 0.88;
                }
            }
        }
        for &(id, range) in &self.small {
            let n = w.node(id);
            if preset == Graphics::Low {
                n.max_distance = range;
                n.fade_start = n.max_distance * 0.94;
            } else if preset == Graphics::High {
                n.max_distance = (range * 1.25).min(296.);
                n.fade_start = n.max_distance * 0.88;
            } else {
                n.max_distance = f32::INFINITY;
                n.fade_start = f32::INFINITY;
            }
        }
    }
}

impl Graphics {
    pub fn level(index: usize) -> Self {
        [Self::Low, Self::Medium, Self::High, Self::Ultra]
            .get(index)
            .copied()
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    pub fn traffic(self) -> Option<(f32, f32)> {
        match self {
            Self::Low => Some((14., 18.)),
            Self::Medium | Self::High => Some((17., 21.)),
            Self::Ultra => None,
        }
    }

    pub fn quality(self, adaptive: Quality3D, enabled: bool) -> Quality3D {
        if self == Self::Ultra || !enabled {
            Quality3D::Full
        } else {
            adaptive
        }
    }

    pub fn configure(self, w: &mut World3D, quality: Quality3D) {
        w.set_quality(quality);
        if quality == Quality3D::Full { return; }

        // Medium retains High car detail and platform antialiasing.
        let r = &mut w.resolution;
        if self == Self::Medium && quality == Quality3D::Desktop {
            r.maximum = 0.92;
            r.scale = r.maximum;
        } else if matches!(self, Self::Low | Self::Medium) {
            if self == Self::Low {
                w.msaa = false;
            }
            // The 50% floor must refer to native width, not a smaller reference canvas.
            r.reference_pixels = if quality == Quality3D::Mobile { 0 } else { 900_000 };
            r.minimum_pixels = 225_000;
            r.minimum = 0.50;
            r.maximum = if quality == Quality3D::Mobile { 0.80 } else { 0.88 };
            r.scale = 0.65;
        }
    }

    pub fn limit_downstep(self, w: &mut World3D, quality: Quality3D, floor: f32) {
        w.resolution.minimum = floor;
        if quality == Quality3D::Mobile && matches!(self, Self::Low | Self::Medium) {
            // Allow one 5-point drop per 16-frame window, down to selected floor.
            let r = &mut w.resolution;
            r.minimum = (r.scale - 0.05).max(floor);
        }
    }

    pub fn load() -> Self {
        #[cfg(target_os = "emscripten")]
        unsafe {
            unsafe extern "C" {
                fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
            }
            return Self::level(
                emscripten_run_script_int(c"globalThis.coastGraphics ?? 1".as_ptr()) as usize,
            );
        }
        #[cfg(not(target_os = "emscripten"))]
        Self::default()
    }

    pub fn save(self) {
        #[cfg(target_os = "emscripten")]
        unsafe {
            unsafe extern "C" {
                fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
            }
            let command = [
                c"globalThis.saveCoastGraphics?.(0);0",
                c"globalThis.saveCoastGraphics?.(1);0",
                c"globalThis.saveCoastGraphics?.(2);0",
                c"globalThis.saveCoastGraphics?.(3);0",
            ];
            emscripten_run_script_int(command[self as usize].as_ptr());
        }
    }
}

#[test]
fn ultra_keeps_native_pixels() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    for platform in [Quality3D::Desktop, Quality3D::Mobile] {
        let quality = Graphics::Ultra.quality(platform, true);
        w.set_quality(quality);
        for _ in 0..100 {
            w.resolution.sample(60.);
        }
        assert!(w.msaa);
        assert_eq!(w.resolution.scale, 1.);
        assert_eq!(w.resolution.target_ms, None);
        assert_eq!(w.resolution.reference_pixels, 0);
        assert_eq!(Graphics::Medium.quality(platform, true), platform);
        assert_eq!(Graphics::Medium.quality(platform, false), Quality3D::Full);
    }
    assert_eq!(Graphics::Ultra.traffic(), None);
}

#[test]
fn leaving_ultra_restarts_adaptation_from_preset_scale() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    for platform in [Quality3D::Desktop, Quality3D::Mobile] {
        for preset in [Graphics::Low, Graphics::Medium, Graphics::High] {
            preset.configure(&mut w, platform);
            let start = w.resolution.scale;
            for _ in 0..31 { w.resolution.sample(75.); }
            assert!(w.resolution.scale < start);
            Graphics::Ultra.configure(&mut w, Graphics::Ultra.quality(platform, true));
            assert_eq!(w.resolution.target_ms, None);
            assert_eq!(w.resolution.scale, 1.);
            preset.configure(&mut w, preset.quality(platform, true));
            assert!(w.resolution.target_ms.is_some());
            for _ in 0..15 { w.resolution.sample(75.); }
            assert_eq!(w.resolution.scale, start);
            w.resolution.sample(75.);
            assert!(w.resolution.scale < start);
        }
    }
}

#[test]
fn mobile_adaptation_steps_down_holds_and_recovers() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    for preset in [Graphics::Low, Graphics::Medium] {
        preset.configure(&mut w, Quality3D::Mobile);
        let mut run = |fps: f32, frames: usize, expected: f32| {
            for _ in 0..frames {
                preset.limit_downstep(&mut w, Quality3D::Mobile, 0.50);
                w.resolution.sample(1000. / fps);
            }
            assert!((w.resolution.scale - expected).abs() < 0.0001);
        };
        run(30., 32, 0.65);
        run(25., 16, 0.60);
        run(25., 16, 0.55);
        run(25., 16, 0.50);
        run(20., 32, 0.50);
        run(45., 96, 0.55);
    }
}

#[test]
fn mobile_presets_restore_rendering_and_detail() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    for (i, preset) in [Graphics::Low, Graphics::Medium, Graphics::High, Graphics::Ultra].into_iter().enumerate() {
        assert_eq!(Graphics::level(i), preset);
        preset.configure(&mut w, preset.quality(Quality3D::Mobile, true));
        if i < 2 {
            assert_eq!(w.resolution.target_ms, Some(2000. / drawnui::display_refresh_rate()));
            assert_eq!(w.resolution.reference_pixels, 0);
            assert_eq!(w.resolution.minimum_pixels, 225_000);
            assert_eq!(w.resolution.maximum, 0.80);
            if preset == Graphics::Low {
                assert_eq!(preset.traffic(), Some((14., 18.)));
            }
        } else if preset == Graphics::High {
            assert_eq!(w.resolution.reference_pixels, 1_800_000);
            assert_eq!(preset.traffic(), Some((17., 21.)));
        } else {
            assert_eq!(w.resolution.target_ms, None);
            assert!(w.msaa);
        }
    }
}

#[test]
fn medium_matches_high_detail_on_both_platforms() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    for platform in [Quality3D::Desktop, Quality3D::Mobile] {
        Graphics::High.configure(&mut w, platform);
        let high_msaa = w.msaa;
        let high_scale = w.resolution.scale;
        let high_budget = w.resolution.reference_pixels;
        Graphics::Medium.configure(&mut w, platform);
        assert_eq!(w.msaa, high_msaa);
        if platform == Quality3D::Desktop {
            assert_eq!(w.resolution.maximum, 0.92);
            assert_eq!(w.resolution.scale, 0.92);
        }
        assert_eq!(Graphics::Medium.traffic(), Graphics::High.traffic());
        assert!(w.resolution.scale <= high_scale);
        Graphics::High.configure(&mut w, platform);
        assert_eq!(w.resolution.scale, high_scale);
        assert_eq!(w.resolution.reference_pixels, high_budget);
    }
}

#[test]
fn car_detail_preserves_platform_quality() {
    for level in [Graphics::Low, Graphics::Medium, Graphics::High] {
        for platform in [Quality3D::Desktop, Quality3D::Mobile] {
            assert_eq!(level.quality(platform, true), platform);
            assert_eq!(level.quality(platform, false), Quality3D::Full);
        }
        assert!(level.traffic().is_some());
    }
}

// Let World3D downshift immediately. After a drop, avoid chasing 60 Hz
// vsync up through several costly framebuffer reallocations on every straight.
#[derive(Default)]
pub(super) struct DesktopRecovery {
    last: Option<f32>,
    hold: f32,
}

impl DesktopRecovery {
    pub fn update(&mut self, resolution: &mut Resolution, dt: f32) {
        self.hold = (self.hold - dt).max(0.);
        if let Some(last) = self.last {
            if resolution.scale < last {
                self.hold = 6.;
            } else if resolution.scale > last && self.hold > 0. {
                resolution.scale = last;
            }
        }
        self.last = Some(resolution.scale);
    }
}

#[test]
fn desktop_can_downshift_during_hold_and_recover_afterwards() {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    Graphics::High.configure(&mut w, Quality3D::Desktop);
    let mut recovery = DesktopRecovery::default();
    let mut run = |fps: f32, count: usize| {
        for _ in 0..count {
            w.resolution.sample(1000. / fps);
            recovery.update(&mut w.resolution, 1. / fps);
        }
        w.resolution.scale
    };
    let dropped = run(35., 16);
    assert!(dropped < 1.);
    assert_eq!(run(60., 96), dropped);
    let lower = run(35., 16);
    assert!(lower < dropped);
    assert!(run(60., 384) > lower);
}

// Keep input, snapping and accessibility on SkiaSlider. Its thumb travel
// starts and ends half a slider height from each edge.
pub(super) const DIAL_HEIGHT: f32 = 32.;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Endpoint { Min, Max }

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Limits {
    pub min: f32,
    pub max: f32,
}

impl Limits {
    pub fn value(self, endpoint: Endpoint) -> f32 {
        match endpoint { Endpoint::Min => self.min, Endpoint::Max => self.max }
    }

    pub fn update(all: &Cell<[Self; 4]>, preset: Graphics, endpoint: Endpoint, percent: f32) {
        if !percent.is_finite() { return; }
        let value = (percent.clamp(25., 100.) / 5.).round() * 5.;
        let mut ranges = all.get();
        let r = &mut ranges[preset as usize];
        match endpoint {
            Endpoint::Min => { r.min = value; r.max = r.max.max(value); }
            Endpoint::Max => { r.max = value; r.min = r.min.min(value); }
        }
        all.set(ranges);
    }

    pub fn apply(self, r: &mut Resolution) {
        r.reference_pixels = 0;
        r.minimum_pixels = 0;
        r.minimum = self.min / 100.;
        r.maximum = self.max / 100.;
        r.scale = r.scale.clamp(r.minimum, r.maximum);
        if self.min == self.max { r.target_ms = None; }
        r.sample(0.);
    }
}

pub(super) enum Dial {
    Quality,
    Resolution(Rc<Cell<[Limits; 4]>>, Endpoint),
    Visibility(Rc<Cell<[f32; 4]>>),
    Motion(Rc<Cell<[f32; 4]>>),
    Dof(Rc<Cell<[f32; 4]>>),
    Reflections(Rc<Cell<[f32; 4]>>),
    Lod(Rc<Cell<[f32; 4]>>),
    Samples(Rc<Cell<[f32; 4]>>, Rc<Vec<i32>>),
    Sea(Rc<Cell<[f32; 4]>>),
    Shadows(Rc<Cell<[f32; 4]>>),
    Planar(Rc<Cell<[f32; 4]>>),
}
pub(super) struct GraphicsDial(pub Rc<Cell<Graphics>>, pub Dial);

impl drawnui::Control for GraphicsDial {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        use drawnui::skia::{Paint, PathBuilder, Rect};
        let c = cx.canvas;
        let s = cx.scale;
        let w = cx.rect.width() / s;
        let h = cx.rect.height() / s;
        let level = self.0.get();
        let index = level as usize;
        let (title, label, stops, position) = match &self.1 {
            Dial::Quality => ("Graphics", None, 3, index as f32 / 3.),
            Dial::Resolution(values, endpoint) => {
                let percent = values.get()[index].value(*endpoint);
                let title = match endpoint { Endpoint::Min => "Min resolution", Endpoint::Max => "Max resolution" };
                (title, Some(format!("{percent:.0}%")), 5, (percent - 25.) / 75.)
            }
            Dial::Visibility(values) => {
                let d = values.get()[index];
                ("Visibility", Some(format!("{d:.0} m")), 8, (d - 50.) / 800.)
            }
            Dial::Samples(values, levels) => {
                let i = values.get()[index] as usize;
                let last = (levels.len()-1).max(1);
                let text = if i == 0 { "Off".to_string() } else { format!("{}x",levels[i]) };
                ("MSAA samples", Some(text), last, i as f32 / last as f32)
            }
            Dial::Sea(values) => {
                let i = values.get()[index] as usize;
                ("Sea reflection", Some(["Off","25%","33%","50%","100%"][i].to_owned()), 4, i as f32/4.)
            }
            Dial::Planar(values) => {
                let i = values.get()[index] as usize;
                ("Planar cars", Some(["Off","25%","33%","50%","100%"][i].to_owned()), 4, i as f32/4.)
            }
            Dial::Shadows(values) => {
                let i = values.get()[index] as usize;
                ("Shadows", Some(["Off","512","1024","2048"][i].to_owned()), 3, i as f32/3.)
            }
            Dial::Lod(values) => {
                let n = values.get()[index];
                ("LOD distance", Some(format!("{n:.0}%")), 9, (n - 50.) / 450.)
            }
            Dial::Reflections(values) => {
                let n = values.get()[index];
                ("Reflection steps", Some(format!("{n:.0}")), 6, (n - 4.) / 60.)
            }
            Dial::Motion(values) => {
                let n = values.get()[index];
                ("Motion blur", Some(if n == 0. { "Off".into() } else { format!("{n:.0}%") }), 4, n / 100.)
            }
            Dial::Dof(values) => {
                let d = values.get()[index];
                let text = if d == 0. { "Off".to_string() } else { format!("{d:.2} pt") };
                ("DOF", Some(text), 6, d / 6.)
            }
        };
        let gold = Color::from_rgb(255, 204, 66);
        let navy = Color::from_rgb(13, 26, 40);
        let mut p = Paint::default();
        p.set_anti_alias(true);
        c.save();
        c.translate((cx.rect.left, cx.rect.top));
        c.draw_round_rect(
            Rect::from_xywh(0., 0., w * s, h * s),
            9. * s,
            9. * s,
            p.set_color(Color::from_rgb(31, 48, 65)),
        );
        if let Some(mut font) = cx.fonts.font("", 13. * s) {
            c.draw_str(
                title,
                (11. * s, 17. * s),
                &font,
                p.set_color(Color::from_rgb(230, 238, 247)),
            );
            font.set_skew_x(-0.16).set_embolden(true);
            let value = label.as_deref().unwrap_or_else(|| level.label());
            let right = (w - 11.) * s - font.measure_str(value, None).0;
            c.draw_str(value, (right, 17. * s), &font, p.set_color(gold));
        }
        c.scale((s, s));
        let inset = DIAL_HEIGHT * 0.5;
        let y = h - inset;
        let step = (w - DIAL_HEIGHT) / stops as f32;
        let x = inset + position.clamp(0., 1.) * (w - DIAL_HEIGHT);
        let end = w - inset;
        p.set_stroke_width(3.);
        c.draw_line(
            (inset, y),
            (end, y),
            p.set_color(Color::from_rgb(96, 119, 141)),
        );
        c.draw_line((inset, y), (x, y), p.set_color(gold));
        for i in 0..=stops {
            let stop = inset + i as f32 * step;
            let color = if stop <= x {
                gold
            } else {
                Color::from_rgb(163, 184, 202)
            };
            c.draw_circle((stop, y), 4., p.set_color(navy));
            c.draw_circle((stop, y), 2.6, p.set_color(color));
        }
        let mut grip = PathBuilder::new();
        grip.move_to((x - 8., y - 8.))
            .line_to((x + 12., y - 8.))
            .line_to((x + 8., y + 8.))
            .line_to((x - 12., y + 8.))
            .close();
        c.draw_path(&grip.detach(), p.set_color(gold));
        p.set_color(navy).set_stroke_width(2.);
        for dx in [-2., 2.] {
            c.draw_line((x + dx + 1., y - 4.), (x + dx - 1., y + 4.), &p);
        }
        c.restore();
    }
}


// Touch can start anywhere on a row. Wait for direction before changing its value.
// Mouse, keyboard and accessibility still go through SkiaSlider.
impl GraphicsDial {
    pub(super) fn touch_value(&self, fraction: f32) {
        let t = fraction.clamp(0.,1.);
        let (values, min, max, step) = match &self.1 {
            Dial::Quality => {
                let preset = Graphics::level((t*3.).round() as usize);
                if self.0.replace(preset) != preset { preset.save(); }
                return;
            }
            Dial::Resolution(values, endpoint) => {
                Limits::update(values, self.0.get(), *endpoint, 25. + t * 75.);
                return;
            }
            Dial::Visibility(v) => (v,50.,850.,10.),
            Dial::Motion(v) => (v,0.,100.,5.),
            Dial::Dof(v) => (v,0.,6.,0.05),
            Dial::Reflections(v) => (v,4.,64.,1.),
            Dial::Lod(v) => (v,50.,500.,5.),
            Dial::Samples(v,levels) => (v,0.,levels.len().saturating_sub(1) as f32,1.),
            Dial::Sea(v) | Dial::Planar(v) => (v,0.,4.,1.),
            Dial::Shadows(v) => (v,0.,3.,1.),
        };
        let mut levels = values.get();
        levels[self.0.get() as usize] = (min + (t*(max-min)/step).round()*step).min(max);
        values.set(levels);
    }
}
