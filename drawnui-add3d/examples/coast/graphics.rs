use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Graphics {
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

/// Reach of the detailed spruces above Low; past it their two-card version shows.
const SPRUCE_NEAR: f32 = 120.;
/// Small trees, rocks, bushes and ferns end at this times Low's reach.
const SMALL_REACH: f32 = 1.;
/// Phones on Medium: past this the broadleaf trees show their far version, dissolving over the
/// same band as the spruces; posts, merged furniture and small round parts switch to theirs.
pub(super) const FAR: f32 = 150.;
/// Merged furniture switches by its stretch's middle: at this distance its nearest piece is
/// still about 80 m away, where the plain version (pipes as boxes, longer boards) looks the same.
const FURNITURE: f32 = 260.;

#[derive(Default)]
pub(super) struct Scenery {
    /// Collects the roadside furniture while the scene is built (`finish` merges it).
    pub merge: merge::Merge,
    merged: Vec<(NodeId, MeshId)>,
    /// Trees, rocks, bushes and ferns: instanced nodes, reach in node data w (`scenery.glsl`).
    plants: Vec<(NodeId, MaterialId, merge::Kind, f32)>,
    pub posts: Vec<NodeId>,
    /// Broadleaf trees and their far versions: (tree, far version, its mesh, the tree's own reach).
    twins: Vec<(NodeId, NodeId, MeshId, f32)>,
    /// Pieces with a plain far mesh on phones on Medium: (node, mesh, its material, switch distance).
    pub far: Vec<(NodeId, MeshId, MaterialId, f32)>,
    /// Steel of the posts, for their far version on Medium.
    pub post_steel: Option<MaterialId>,
    empty: Option<MeshId>,
    /// Merged furniture nodes and their plain far meshes.
    merged_far: Vec<(NodeId, MeshId, MaterialId)>,
    /// Plain far versions of the merged furniture, collected like `merge`.
    pub far_merge: merge::Merge,
    pub post_lod: Option<(MeshId, MaterialId)>,
}

impl Scenery {
    /// A plant placed like `colored`, its data's w replaced by its reach (negative: a far
    /// version that dissolves in where the near one ends).
    #[allow(clippy::too_many_arguments)]
    pub fn plant(&mut self, w: &mut World3D, mesh: MeshId, mat: MaterialId, model: Mat4, color: u32, data: Vec4, shadow: bool, kind: merge::Kind, reach: f32) -> NodeId {
        let id = super::colored(w, None, mesh, mat, model, color);
        let n = w.node(id);
        n.data = Vec4::new(data.x, data.y, data.z, reach);
        n.casts_shadow = shadow;
        self.plants.push((id, mat, kind, reach));
        id
    }

    /// The far version of a planted tree: same place, tint and data, drawn only past `FAR`.
    pub fn twin(&mut self, w: &mut World3D, tree: NodeId, far: MeshId, mat: MaterialId, reach: f32) {
        let n = w.node(tree);
        let (local, tint, data) = (n.local, n.tint, n.data);
        // Inside FAR it draws nothing: one shared empty mesh, its tree drawn instead.
        let empty = *self.empty.get_or_insert_with(|| w.mesh(Mesh3D::from_indexed(vec![[0.; 3]; 3], vec![[0., 1., 0.]; 3], vec![[0.; 2]; 3], vec![0, 1, 2]).unwrap()));
        let id = w.add(None, empty, mat, local);
        let t = w.node(id);
        // A little darker: the full crown's overlapping sprays shade each other.
        t.tint = Vec4::new(tint.x * 0.9, tint.y * 0.9, tint.z * 0.9, tint.w);
        t.data = data;
        t.casts_shadow = false;
        t.visible = false;
        self.twins.push((tree, id, far, reach));
    }

    pub fn finish(&mut self, w: &mut World3D) {
        let far = std::mem::take(&mut self.far_merge);
        (self.merged, self.merged_far) = std::mem::take(&mut self.merge).build_with_far(w, far);
        let (mut triangles, mut bytes) = (0, 0);
        for &(_, mesh) in &self.merged {
            let g = w.geometry(mesh);
            triangles += g.indices().len() / 3;
            bytes += std::mem::size_of_val(g.vertices()) + std::mem::size_of_val(g.indices());
        }
        eprintln!("Coast merged furniture: {} nodes, {triangles} triangles, {} KB", self.merged.len(), bytes / 1024);
    }

    /// Every level ends small scenery at its reach; above Low the spruces past `SPRUCE_NEAR`
    /// show as two cards (Low ends them at their reach).
    pub fn apply(&self, w: &mut World3D, preset: Graphics) {
        let low = preset == Graphics::Low;
        let spruce = if low { 1. } else { SPRUCE_NEAR / landscape::SPRUCE_REACH };
        let small = SMALL_REACH;
        for &(id, mat, kind, reach) in &self.plants {
            let factor = if reach.abs() == landscape::SPRUCE_REACH { spruce } else { small };
            if reach != 0. {
                w.material_mut(mat).uniforms.insert("sceneryReach".into(), Uniform::Float(factor));
            }
            let n = w.node(id);
            n.fade_start = f32::INFINITY;
            // Gone past its reach: the shader has dissolved it by then.
            n.max_distance = if reach > 0. && factor > 0. { reach * factor } else { f32::INFINITY };
            if kind == merge::Kind::Far {
                n.visible = !low;
            }
        }
        let far = far_versions(preset);
        for &(tree, twin, mesh, reach) in &self.twins {
            let (mat, n) = (self.plants.iter().find(|p| p.0 == tree).map(|p| p.1), w.node(tree));
            let Some(mat) = mat else { continue };
            if far {
                n.data.w = FAR;
                n.max_distance = FAR;
            } else {
                n.data.w = reach;
            }
            let t = w.node(twin);
            t.visible = far;
            // Dissolves in at FAR and, for a tree with a reach, out at that reach (scenery.glsl).
            t.data.w = -(FAR + 2048. * reach);
            t.max_distance = if reach > 0. { reach } else { f32::INFINITY };
            t.set_distant_lod(FAR * 0.92, FAR * 0.93, mesh, mat);
        }
        let plain = self.far.iter().copied().chain(self.merged_far.iter().map(|&(n, m, mat)| (n, m, mat, FURNITURE)));
        for (node, mesh, mat, at) in plain {
            let n = w.node(node);
            if far { n.set_distant_lod(at * 0.96, at, mesh, mat) } else { n.clear_distant_lod() }
        }
        if let Some((mesh, material)) = self.post_lod {
            for &id in &self.posts {
                let n = w.node(id);
                n.casts_shadow = !low;
                if far {
                    n.set_distant_lod(FAR - 5., FAR, mesh, self.post_steel.unwrap_or(material));
                    n.max_distance = f32::INFINITY;
                    n.fade_start = f32::INFINITY;
                } else if low {
                    // Preserve spacing and silhouette. Beyond 12 m the bevel is subpixel.
                    n.set_distant_lod(10., 12., mesh, material);
                    n.max_distance = 90.;
                    n.fade_start = 86.;
                } else {
                    n.clear_distant_lod();
                    n.max_distance = f32::INFINITY;
                    n.fade_start = f32::INFINITY;
                }
            }
        }
    }
}

/// Phones on Medium draw the far versions (`Scenery::apply`).
pub(super) fn far_versions(preset: Graphics) -> bool {
    preset == Graphics::Medium && (cfg!(target_os = "android") || super::mobile_profile()) && !super::probe_has("nofar")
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
        // Specialised shader programs (Vulkan), made during play; probe "nospec" leaves them off.
        w.specialized_shaders = !super::probe_has("nospec");
        // Edge smoothing. Low none; Medium and High SMAA (cheaper than MSAA, and it also smooths
        // edges that fog and the finish pass harden again); Ultra MSAA 4x and SMAA together on
        // computers, SMAA only on phones and tablets.
        let phone = quality == Quality3D::Mobile || super::mobile_profile() || cfg!(target_os = "ios");
        match (self, phone) {
            (Self::Medium | Self::High, _) => (w.msaa, w.smaa) = (false, true),
            (Self::Ultra, false) => (w.msaa, w.msaa_samples, w.smaa) = (true, 4, true),
            (Self::Ultra, true) => (w.msaa, w.smaa) = (false, true),
            // Leaving Ultra must not keep its SMAA.
            _ => w.smaa = false,
        }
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

    pub fn limit_downstep(self, w: &mut World3D, quality: Quality3D) {
        if quality == Quality3D::Mobile && matches!(self, Self::Low | Self::Medium) {
            // Allow one 5-point drop per slow window (World3D's adaptive timing), down to 50%.
            let r = &mut w.resolution;
            r.minimum = (r.scale - 0.05).max(0.50);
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
        // A level asked for comparisons with the antialiasing switch (`ultra,msaa4`).
        #[cfg(not(target_os = "emscripten"))]
        {
            let aa = super::aa_mode();
            ["low", "medium", "high", "ultra"]
                .iter()
                .position(|l| aa.split(',').any(|t| t.trim() == *l))
                .map_or_else(Self::default, Self::level)
        }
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
            assert_eq!(w.resolution.scale, start);
            // Slow frames shorter than one downshift window keep the preset scale; the window
            // that completes it steps down.
            let window = w.resolution.adaptive_timing().downshift_ms;
            let frames = (window / 75.).ceil() as usize;
            for _ in 0..frames - 1 { w.resolution.sample(75.); }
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
        let target = w.resolution.target_ms.unwrap();
        let timing = w.resolution.adaptive_timing();
        // Frames at `load` times the target for `ms` milliseconds.
        let mut run = |load: f32, ms: f32, expected: f32| {
            let frame = target * load;
            w.resolution.sample(0.); // each run starts a fresh timing window
            for _ in 0..(ms / frame).ceil() as usize {
                preset.limit_downstep(&mut w, Quality3D::Mobile);
                w.resolution.sample(frame);
            }
            assert!((w.resolution.scale - expected).abs() < 0.0001, "{load} {ms}: {}", w.resolution.scale);
        };
        run(1., 1000., 0.65); // on target: holds
        run(1.2, timing.downshift_ms, 0.60); // one slow window: one 5-point step
        run(1.2, timing.downshift_ms, 0.55);
        run(1.2, timing.downshift_ms, 0.50);
        run(1.5, 1000., 0.50); // floor
        run(0.67, timing.upshift_ms, 0.55); // fast long enough: one step back up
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
        assert!(!high_msaa && w.smaa);
        Graphics::Medium.configure(&mut w, platform);
        assert_eq!(w.msaa, high_msaa);
        assert!(w.smaa);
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

// Keep input, snapping and accessibility on SkiaSlider. Its thumb travel
// starts and ends half a slider height from each edge.
pub(super) const DIAL_HEIGHT: f32 = 32.;
pub(super) struct GraphicsDial(pub Rc<Cell<Graphics>>);

impl drawnui::Control for GraphicsDial {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        let level = self.0.get();
        paint_dial(cx, "Graphics", level.label(), level as usize);
    }
}

/// Soft shadow filter taps per pixel, the steps of the "Shadow softness" slider.
pub(super) const SHADOW_TAPS: [u8; 4] = [1, 4, 9, 16];
/// The slider's start: 4 taps.
const SHADOW_DEFAULT: usize = 1;

pub(super) struct ShadowDial(pub Rc<Cell<usize>>);

impl drawnui::Control for ShadowDial {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        let step = self.0.get();
        paint_dial(cx, "Shadow softness", &SHADOW_TAPS[step].to_string(), step);
    }
}

/// The saved shadow softness step (the web page keeps it as it keeps the graphics level).
pub(super) fn load_shadows() -> usize {
    #[cfg(target_os = "emscripten")]
    unsafe {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        let step = emscripten_run_script_int(c"globalThis.coastShadows ?? -1".as_ptr());
        if (0..4).contains(&step) {
            return step as usize;
        }
    }
    SHADOW_DEFAULT
}

/// One of four steps: a title on the left, the current value on the right, a track with four stops.
fn paint_dial(cx: &mut drawnui::PaintCx, title: &str, value: &str, level: usize) {
        use drawnui::skia::{Paint, PathBuilder, Rect};
        let c = cx.canvas;
        let s = cx.scale;
        let w = cx.rect.width() / s;
        let h = cx.rect.height() / s;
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
            let right = (w - 11.) * s - font.measure_str(value, None).0;
            c.draw_str(value, (right, 17. * s), &font, p.set_color(gold));
        }
        c.scale((s, s));
        let inset = DIAL_HEIGHT * 0.5;
        let y = h - inset;
        let step = (w - DIAL_HEIGHT) / 3.;
        let x = inset + level as f32 * step;
        let end = w - inset;
        p.set_stroke_width(3.);
        c.draw_line(
            (inset, y),
            (end, y),
            p.set_color(Color::from_rgb(96, 119, 141)),
        );
        c.draw_line((inset, y), (x, y), p.set_color(gold));
        for i in 0..4 {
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
