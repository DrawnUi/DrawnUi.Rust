//! DrawnUI shaders on 3D: one SkSL text runs as a 2D effect and as a slot of a 3D surface (Slots),
//! one set of lights shades 3D models and 2D sprites alike (Lights), and a daylight city shows
//! shadows, tone mapping and haze on one glTF (City). A header with the screens' tabs; hidden
//! screens ask for no frames.

use drawnui::prelude::*;

mod city;
mod fillprobe;
mod lights;
mod slots;

const PAGE: Color = Color::from_rgb(18, 14, 22);
const HEADER: Color = Color::from_rgb(26, 22, 34);
const ACCENT: Color = Color::from_rgb(124, 108, 242);
const QUIET: Color = Color::from_rgb(48, 44, 62);
pub(crate) const MUTED: Color = Color::from_rgb(190, 180, 200);

#[derive(Default)]
pub(crate) struct App {
    tab: usize,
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
}

use drawnui_add3d::prelude::{SkiaModel3D, SkiaScene3D};

/// A caption under a demo item.
pub(crate) fn caption(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(12).text_color(MUTED).horizontal_options(LayoutOptions::Center)
}

/// A header tab: filled when its screen shows.
fn tab(caption: &str, index: usize) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .width_request(110)
        .accessibility_role(Aria::TAB)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.tab == index { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.tab == index));
        })
        .on_tapped(move |_me, app: &mut App, _cx| app.tab = index)
}

/// A screen in its own vertical scroll, shown while its tab is on.
fn screen(content: Build<SkiaLayout>, index: usize) -> Build<SkiaScroll> {
    SkiaScroll::new().fill().content(content).is_visible(index == 0).observe(move |me, app: &App| me.set_is_visible(app.tab == index))
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::new().fill().background_color(PAGE).children((
        SkiaGrid::new().fill().row_spacing(0).row_definitions("Auto,*").children((
            SkiaLayout::new().fill_x().height_request(60).padding((24, 0)).background_color(HEADER).use_cache(CacheType::Image).row(0).children((
                SkiaLayout::column().spacing(0).vertical_options(LayoutOptions::Center).children((
                    SkiaLabel::new("DrawnUI 3D Shaders").font_size(17).font_family("Semibold").text_color(Color::WHITE).accessibility_role(Aria::HEADING),
                    SkiaLabel::new("SkSL slots and lights, 2D and 3D").font_size(12).text_color(MUTED),
                )),
                SkiaLayout::row()
                    .spacing(8)
                    .horizontal_options(LayoutOptions::End)
                    .vertical_options(LayoutOptions::Center)
                    .accessibility_role(Aria::TAB_LIST)
                    .accessibility_label("Screens")
                    .children((tab("Slots", 0), tab("Lights", 1), tab("City", 2))),
            )),
            SkiaLayout::new().fill().row(1).children((screen(slots::page(app), 0), screen(lights::page(app), 1), screen(city::page(app), 2))),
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

pub fn run() {
    // Probe branch: the app starts the fill-rate probe instead of the sample.
    if true {
        return fillprobe::run();
    }
    drawnui::run_sized("DrawnUI 3D Shaders", 1100.0, 860.0, || {
        let mut built = None;
        let mut ui = Ui::new(App::default(), |app| {
            let root = build(app);
            built = Some((app.effects.clone(), app.parts, app.slots_field, app.lights_proof, app.lights_field, app.lights_stones.clone(), app.lights_bulb, app.city));
            root
        });
        let (effects, parts, slots_field, lights_proof, lights_field, lights_stones, lights_bulb, city) = built.expect("built");
        let handles = App { effects, parts, slots_field, lights_proof, lights_field, lights_stones, lights_bulb, city, ..App::default() };
        let cx = &mut ui.tree.cx();
        slots::start(cx, &handles);
        lights::start(cx, &handles);
        city::start(cx, &handles);
        Box::new(
            ui.font("Default", "assets/OpenSans-Regular.ttf")
                .font("Semibold", "assets/OpenSans-Semibold.ttf")
                .default_accessibility_role::<SkiaLabel>(Aria::TEXT)
                .default_accessibility_role::<SkiaButton>(Aria::BUTTON)
                .background(PAGE),
        )
    });
}
