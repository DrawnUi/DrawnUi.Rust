//! DrawnUI shaders on 3D: one SkSL text runs as a 2D effect and as a slot of a 3D surface (Slots),
//! one set of lights shades 3D models and 2D sprites alike (Lights), and a daylight city shows
//! shadows, tone mapping and haze on one glTF (City). A header with the screens' tabs; hidden
//! screens ask for no frames.

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

mod city;
mod lights;
mod slots;

const PAGE: Color = Color::from_rgb(18, 14, 22);
const HEADER: Color = Color::from_rgb(26, 22, 34);
pub(crate) const ACCENT: Color = Color::from_rgb(124, 108, 242);
pub(crate) const QUIET: Color = Color::from_rgb(48, 44, 62);
pub(crate) const MUTED: Color = Color::from_rgb(190, 180, 200);

#[derive(Default)]
pub(crate) struct App {
    tab: usize,
    /// The canvas' width in points (0 until the first size): narrow screens stack the tiles.
    width: f32,
    // Slots
    effects: Vec<Handle<SkiaLayout>>,
    glow_cube: Handle<SkiaModel3D>,
    level_2d: Handle<SkiaLayout>,
    level_3d: Handle<SkiaModel3D>,
    parts: Handle<SkiaModel3D>,
    slots_field: Handle<SkiaScene3D>,
    glow: bool,
    level: usize,
    // Lights
    lights_proof: Handle<SkiaScene3D>,
    lights_field: Handle<SkiaScene3D>,
    lights_stones: Vec<Handle<SkiaLayout>>,
    lights_bulb: Handle<SkiaLayout>,
    lights_toon: bool,
    // City
    city: Handle<SkiaModel3D>,
    /// The City's weather: 0 clear, 1 snow, 2 rain.
    city_weather: usize,
    // The loading screen: the three screens wait behind it while their programs are built.
    loading: Handle<SkiaLayout>,
    loading_line: Handle<SkiaLabel>,
    screens: Handle<SkiaLayout>,
}

use drawnui_add3d::prelude::{SkiaModel3D, SkiaScene3D};

/// A caption under a demo item.
pub(crate) fn caption(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(12).text_color(MUTED).horizontal_options(LayoutOptions::Center)
}

/// Below this canvas width (points) the header shows only the tabs.
const NARROW: f32 = 560.0;
/// The screens' side padding, both sides together.
const PADDING: f32 = 40.0;

/// How much a block `width` points wide is scaled down to fit the screen (1 = as designed).
pub(crate) fn fit(app: &App, width: f32) -> f32 {
    if app.width <= 0.0 { 1.0 } else { ((app.width - PADDING) / width).min(1.0) }
}

/// A centered row of demo tiles `width` points wide in all; a centered column when the screen is
/// narrower than that.
pub(crate) fn tiles(width: f32) -> Build<SkiaLayout> {
    SkiaLayout::row().spacing(18).horizontal_options(LayoutOptions::Center).observe(move |me, app: &App| {
        me.set_layout_type(if fit(app, width) < 1.0 { LayoutType::Column } else { LayoutType::Row });
    })
}

/// A demo field drawn at `width` x `height` points, scaled down as a whole on a narrower screen.
pub(crate) fn fitted(width: f32, height: f32, content: impl IntoChildren) -> Build<SkiaLayout> {
    SkiaLayout::new()
        .width_request(width)
        .height_request(height)
        .horizontal_options(LayoutOptions::Center)
        .observe(move |me, app: &App| {
            let k = fit(app, width);
            me.set_width_request((width * k).round());
            me.set_height_request((height * k).round());
        })
        .children((RescalingLayout::new(width, height).children(content),))
}

/// A header tab: filled when its screen shows.
fn tab(caption: &str, index: usize) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .width_request(110)
        .accessibility_role(Aria::TAB)
        .observe(move |me, app: &App| {
            me.set_width_request(if app.width > 0.0 && app.width < NARROW { 96.0 } else { 110.0 });
            me.set_background_color(if app.tab == index { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.tab == index));
        })
        .on_tapped(move |_me, app: &mut App, _cx| app.tab = index)
}

/// A screen in its own vertical scroll, shown while its tab is on.
fn screen(content: Build<SkiaLayout>, index: usize) -> Build<SkiaScroll> {
    SkiaScroll::new().fill().content(content).is_visible(index == 0).observe(move |me, app: &App| me.set_is_visible(app.tab == index))
}

/// What shows while the screens' programs are built: the example's name and how far it has got.
/// A game compiles its shaders on its loading screen; this is the same thing, in one panel.
///
/// It does not make the first launch faster, and it is not meant to. Measured on an iPhone after a
/// fresh install, the worst frame of the first three hundred is about 750 ms with this screen and
/// about the same without it: compiling the first shaders stalls the frame loop whoever asks for
/// them and on whichever thread, because that cost is Apple's first compile and not the add-on's.
/// What this buys is that the stall happens behind a screen that says what is going on, instead of
/// on an empty 3D page. Every launch after the first reads the pipelines from the archive on disk
/// and the worst frame is around 50 ms, so there is nothing here to chase.
fn loading(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column()
        .fill()
        .spacing(14)
        .horizontal_options(LayoutOptions::Center)
        .vertical_options(LayoutOptions::Center)
        .assign(&mut app.loading)
        .children((
            SkiaLabel::new("DrawnUI 3D Shaders")
                .font_size(24)
                .font_family("Semibold")
                .text_color(Color::WHITE)
                .horizontal_options(LayoutOptions::Center)
                .accessibility_role(Aria::HEADING),
            SkiaLabel::new("Building the shaders\u{2026}")
                .font_size(14)
                .text_color(MUTED)
                .horizontal_options(LayoutOptions::Center)
                .assign(&mut app.loading_line),
        ))
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::new().fill().background_color(PAGE).children((
        SkiaGrid::new().fill().row_spacing(0).row_definitions("Auto,*").children((
            SkiaLayout::new().fill_x().height_request(60).padding((24, 0)).background_color(HEADER).use_cache(CacheType::Image).row(0).children((
                SkiaLayout::column().spacing(0).vertical_options(LayoutOptions::Center).observe(|me, app: &App| me.set_is_visible(app.width <= 0.0 || app.width >= NARROW)).children((
                    SkiaLabel::new("DrawnUI 3D Shaders").font_size(17).font_family("Semibold").text_color(Color::WHITE).accessibility_role(Aria::HEADING),
                    SkiaLabel::new("SkSL slots and lights, 2D and 3D").font_size(12).text_color(MUTED),
                )),
                SkiaLayout::row()
                    .spacing(8)
                    .horizontal_options(LayoutOptions::End)
                    .observe(|me, app: &App| me.set_horizontal_options(if app.width > 0.0 && app.width < NARROW { LayoutOptions::Center } else { LayoutOptions::End }))
                    .vertical_options(LayoutOptions::Center)
                    .accessibility_role(Aria::TAB_LIST)
                    .accessibility_label("Screens")
                    .children((tab("Slots", 0), tab("Lights", 1), tab("City", 2))),
            )),
            SkiaLayout::new()
                .fill()
                .row(1)
                // Hidden until the programs are built: a screen that is not drawn asks for none of
                // them, so the compile happens behind the loading screen instead of in the first
                // frames of the first one.
                .is_visible(false)
                .assign(&mut app.screens)
                .children((screen(slots::page(app), 0), screen(lights::page(app), 1), screen(city::page(app), 2))),
            loading(app).row(1),
        )),
        SkiaLabelFps::new()
            .vertical_options(LayoutOptions::End)
            .horizontal_options(LayoutOptions::End)
            .margin((0, 0, 8, 8))
            .font_size(12)
            .text_color(Color::WHITE)
            .background_color(Color::from_rgb(0x8B, 0, 0)),
    ))
}

impl App {
    /// The screen the example opens on, and the City's weather, from the environment: S3D_TAB
    /// (0 Slots, 1 Lights, 2 City) and S3D_WEATHER (0 clear, 1 snow, 2 rain). Unset, both are 0,
    /// which is what a hand starts the example with; a test script sets them to reach a screen
    /// on a phone, where there is no way to tap.
    fn start_state() -> Self {
        let n = |key: &str| std::env::var(key).ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        Self { tab: n("S3D_TAB"), city_weather: n("S3D_WEATHER"), ..Self::default() }
    }
}

pub fn run() {
    drawnui::run_sized("DrawnUI 3D Shaders", 1100.0, 860.0, || {
        let mut built = None;
        let mut ui = Ui::new(App::start_state(), |app| {
            let root = build(app);
            built = Some((app.effects.clone(), app.parts, app.slots_field, app.lights_proof, app.lights_field, app.lights_stones.clone(), app.lights_bulb, app.city, app.loading, app.loading_line, app.screens));
            root
        });
        let (effects, parts, slots_field, lights_proof, lights_field, lights_stones, lights_bulb, city, loading, loading_line, screens) = built.expect("built");
        let handles = App { effects, parts, slots_field, lights_proof, lights_field, lights_stones, lights_bulb, city, loading, loading_line, screens, ..App::start_state() };
        let cx = &mut ui.tree.cx();
        slots::start(cx, &handles);
        lights::start(cx, &handles);
        city::start(cx, &handles);
        // Every program the screens draw with, built on the worker while the loading screen shows,
        // as a game compiles its shaders on its own: the screens come up once they are ready, and
        // the first frames of the first one carry no compile.
        let warmup = prepare_shaders(cx, &[slots::warmup_sets(), lights::warmup_sets()].concat());
        let aiming = std::rc::Rc::new(std::cell::Cell::new(None));
        let (mine, mut shown) = (aiming.clone(), usize::MAX);
        let watch = cx.action_on_tick(loading, move |_, cx| {
            let built = warmup.built();
            if warmup.is_done() {
                for e in warmup.errors() {
                    eprintln!("SkiaModel3D warmup: {e}");
                }
                if let Some(mut panel) = cx.get_mut(loading) {
                    panel.set_is_visible(false);
                }
                if let Some(mut panel) = cx.get_mut(screens) {
                    panel.set_is_visible(true);
                }
                if let Some(a) = mine.get() {
                    cx.stop_animation(a);
                }
            } else if built != shown {
                shown = built;
                if let Some(mut line) = cx.get_mut(loading_line) {
                    line.set_text(format!("Building the shaders\u{2026} {built} of {}", warmup.total()));
                }
            }
        });
        aiming.set(Some(watch));
        Box::new(
            ui.font("Default", "assets/OpenSans-Regular.ttf")
                .font("Semibold", "assets/OpenSans-Semibold.ttf")
                .default_accessibility_role::<SkiaLabel>(Aria::TEXT)
                .default_accessibility_role::<SkiaButton>(Aria::BUTTON)
                .background(PAGE)
                .on_canvas_resized(|app: &mut App, size, _cx| app.width = size.width),
        )
    });
}
