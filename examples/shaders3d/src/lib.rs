//! DrawnUI shaders on 3D: one SkSL text runs as a 2D effect and as a slot of a 3D surface (Slots),
//! one set of lights shades 3D models and 2D sprites alike (Lights), and a daylight city shows
//! shadows, tone mapping and haze on one glTF (City), and bloom on a night square (Glow). A header with the screens' tabs; hidden
//! screens ask for no frames.

use drawnui::prelude::*;

mod city;
mod crowd;
mod glow;
mod lights;
mod motion;
mod slots;
mod street;
mod studio;
mod sunset;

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
    city_loading: Handle<SkiaLabel>,
    /// The City's weather: 0 clear, 1 snow, 2 rain.
    city_weather: usize,
    // Sunset
    sunset: Handle<SkiaModel3D>,
    sunset_loading: Handle<SkiaLabel>,
    /// Light shafts on the Sunset screen.
    shafts: bool,
    // Glow
    glow_square: Handle<SkiaModel3D>,
    /// The Glow screen's bloom: 0 none, 1 tight, 2 wide.
    glow_bloom: usize,
    street: Handle<SkiaModel3D>,
    /// The street gets all its lights (else the first 8 only).
    street_all: bool,
    motion: Handle<SkiaModel3D>,
    /// Motion blur on the Motion screen.
    motion_blur: bool,
    studio_spheres: Handle<SkiaModel3D>,
    studio_vase: Handle<SkiaModel3D>,
    /// The Studio screen's panorama: 0 none, 1 studio, 2 sky.
    studio_env: usize,
    crowd: Handle<SkiaScene3D>,
    /// How many barrels the Crowd screen shows.
    crowd_count: std::rc::Rc<crowd::Crowd>,
    /// Large files not in git that are not fetched yet (`assets/<file>.fetch` without its file).
    missing: Vec<String>,
    /// Ambient occlusion on the City and the Crowd.
    ao: bool,
}

use drawnui_add3d::prelude::{LoadState3D, Model3DBuild, SkiaModel3D, SkiaScene3D};

/// The ambient occlusion switch under a screen: filled while it is on; `apply` gives the control its new setting.
pub(crate) fn ao_button(apply: fn(&App, &mut Cx)) -> Build<SkiaButton> {
    SkiaButton::new("Ambient occlusion")
        .accessibility_role(Aria::BUTTON)
        .observe(|me, app: &App| {
            me.set_background_color(if app.ao { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.ao));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.ao = !app.ao;
            apply(app, cx);
        })
}

/// A 3D view with `text` over its middle until its file is there; `label` holds the text.
pub(crate) fn loading(view: Build<SkiaModel3D>, text: &str, label: &mut Handle<SkiaLabel>) -> Build<SkiaLayout> {
    let message = SkiaLabel::new(text)
        .font_size(16)
        .text_color(Color::from_rgb(13, 16, 23))
        .horizontal_options(LayoutOptions::Center)
        .vertical_options(LayoutOptions::Center)
        .input_transparent(true)
        .assign(label);
    let label = *label;
    let view = view.on_load_state(move |_me, _app: &mut App, cx, state| {
        if let Some(mut me) = cx.get_mut(label) {
            me.set_is_visible(state != LoadState3D::Ready);
            if state == LoadState3D::Failed {
                me.set_text("This model did not load. Check the connection and open the page again.");
            }
        }
    });
    SkiaLayout::new().fill_x().children((view, message))
}

/// A caption under a demo item.
pub(crate) fn caption(text: &str) -> Build<SkiaLabel> {
    SkiaLabel::new(text).font_size(12).text_color(MUTED).horizontal_options(LayoutOptions::Center)
}

/// Below this canvas width (points) the tabs scroll sideways (a phone).
const NARROW: f32 = 1000.0;
/// Below this canvas width (points) the title gives the tabs its room.
const WIDE: f32 = 1220.0;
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

/// The screens' tabs, in the order they are shown.
fn tabs() -> (Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>, Build<SkiaButton>) {
    (tab("Slots", 0), tab("Lights", 1), tab("Studio", 6), tab("Street", 4), tab("City", 2), tab("Sunset", 8), tab("Glow", 3), tab("Motion", 5), tab("Crowd", 7))
}

/// A screen in its own vertical scroll, shown while its tab is on.
fn screen(content: Build<SkiaLayout>, index: usize) -> Build<SkiaScroll> {
    SkiaScroll::new().fill().content(content).is_visible(index == 0).observe(move |me, app: &App| me.set_is_visible(app.tab == index))
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::new().fill().background_color(PAGE).children((
        SkiaGrid::new().fill().row_spacing(0).row_definitions("Auto,*").children((
            SkiaLayout::new().fill_x().height_request(60).padding((24, 0)).background_color(HEADER).use_cache(CacheType::Image).row(0).children((
                SkiaLayout::column().spacing(0).vertical_options(LayoutOptions::Center).observe(|me, app: &App| me.set_is_visible(app.width <= 0.0 || app.width >= WIDE)).children((
                    SkiaLabel::new("DrawnUI 3D Shaders").font_size(17).font_family("Semibold").text_color(Color::WHITE).accessibility_role(Aria::HEADING),
                    SkiaLabel::new("SkSL slots and lights, 2D and 3D").font_size(12).text_color(MUTED),
                )),
                SkiaLayout::row()
                    .spacing(8)
                    .horizontal_options(LayoutOptions::End)
                    .vertical_options(LayoutOptions::Center)
                    .observe(|me, app: &App| me.set_is_visible(app.width <= 0.0 || app.width >= NARROW))
                    .accessibility_role(Aria::TAB_LIST)
                    .accessibility_label("Screens")
                    .children(tabs()),
                // A phone: the tabs scroll sideways.
                SkiaScroll::new()
                    .orientation(ScrollOrientation::Horizontal)
                    .fill_x()
                    .height_request(44)
                    .vertical_options(LayoutOptions::Center)
                    .is_visible(false)
                    .observe(|me, app: &App| me.set_is_visible(app.width > 0.0 && app.width < NARROW))
                    .content(SkiaLayout::row().spacing(8).vertical_options(LayoutOptions::Center).accessibility_role(Aria::TAB_LIST).accessibility_label("Screens").children(tabs())),
            )),
            SkiaLayout::new().fill().row(1).children((screen(slots::page(app), 0), screen(lights::page(app), 1), screen(street::page(app), 4), screen(city::page(app), 2), screen(sunset::page(app), 8), screen(glow::page(app), 3), screen(motion::page(app), 5), screen(studio::page(app), 6), screen(crowd::page(app), 7))),
        )),
        // Without its model a 3D view stays empty: the files to fetch, said where it shows.
        SkiaLabel::new(&missing_text(&app.missing))
            .is_visible(!app.missing.is_empty())
            .vertical_options(LayoutOptions::End)
            .horizontal_options(LayoutOptions::Center)
            .margin((0, 0, 0, 16))
            .padding((14, 8))
            .font_size(14)
            .text_color(Color::WHITE)
            .background_color(Color::from_rgb(0x8B, 0, 0))
            .accessibility_role(Aria::ALERT),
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
    /// (0 Slots, 1 Lights, 2 City, 3 Glow, 4 Street, 5 Motion, 6 Studio, 7 Crowd, 8 Sunset), S3D_WEATHER (0 clear, 1 snow, 2 rain), S3D_AO (1 = ambient occlusion on the City and the Crowd),
    /// S3D_BLOOM (0 none, 1 tight, 2 wide) and S3D_LIGHTS (8 = the street's first 8 lights only),
    /// S3D_BLUR (0 = motion blur off), S3D_SHAFTS (0 = the Sunset's light shafts off), S3D_ENV (the Studio's panorama: 0 none, 1 studio, 2 sky),
    /// S3D_COUNT (the Crowd's barrels, 2000 unset), S3D_RATIO (the Crowd's pixel ratio, unset = the density), S3D_BLOB (the Crowd's shadows: 1 = blob, 0 = maps, unset = the platform's default). On Android, where an app has no environment,
    /// the same from system properties: `adb shell setprop debug.s3d.tab 7` (`debug.s3d.count`...).
    /// Unset: the first screen, clear, a tight glow, as a hand starts the
    /// example; a test script sets them to reach a screen on a phone, where there is no way to tap.
    fn start_state() -> Self {
        let n = |key: &str, unset: usize| setting(key).and_then(|v| v.parse::<usize>().ok()).unwrap_or(unset);
        Self { tab: n("S3D_TAB", 0), city_weather: n("S3D_WEATHER", 0), glow_bloom: n("S3D_BLOOM", 1), street_all: n("S3D_LIGHTS", 24) != 8, motion_blur: n("S3D_BLUR", 1) != 0, shafts: n("S3D_SHAFTS", 1) != 0, ao: n("S3D_AO", 0) != 0, studio_env: n("S3D_ENV", 1), crowd_count: std::rc::Rc::new(crowd::Crowd { count: std::cell::Cell::new(n("S3D_COUNT", 2000)) }), missing: missing_assets(), ..Self::default() }
    }
}

/// The models and panoramas not in git that are not fetched yet: each `assets/<file>.fetch`
/// whose file is neither beside the program nor in the working folder (where the desktop host
/// reads app files). Desktop only: Android and the browser are built with them fetched.
fn missing_assets() -> Vec<String> {
    static MISSING: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    MISSING
        .get_or_init(|| {
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "emscripten")))]
            {
                let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("assets")));
                let folders: Vec<std::path::PathBuf> = beside.into_iter().chain([std::path::PathBuf::from("assets")]).collect();
                let mut missing: Vec<String> = folders
                    .iter()
                    .filter_map(|dir| std::fs::read_dir(dir).ok())
                    .flat_map(|dir| dir.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".fetch").map(str::to_owned)))
                    .filter(|name| !folders.iter().any(|dir| dir.join(name).is_file()))
                    .collect();
                missing.sort();
                missing.dedup();
                if !missing.is_empty() {
                    eprintln!("shaders3d: missing {}; fetch them with dev/fetch-assets.sh shaders3d (Windows: dev\\fetch-assets.ps1 -Example shaders3d)", missing.join(", "));
                }
                missing
            }
            #[cfg(any(target_os = "android", target_os = "ios", target_os = "emscripten"))]
            Vec::new()
        })
        .clone()
}

fn missing_text(missing: &[String]) -> String {
    format!("Not fetched yet: {}. Run dev/fetch-assets.sh shaders3d (Windows: dev\\fetch-assets.ps1 -Example shaders3d).", missing.join(", "))
}

/// A start setting: the environment variable, or on Android the system property
/// `debug.s3d.<name after S3D_, lower case>`.
pub(crate) fn setting(key: &str) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
        }
        let name = std::ffi::CString::new(format!("debug.s3d.{}", key.trim_start_matches("S3D_").to_lowercase())).ok()?;
        let mut value = [0u8; 92];
        // SAFETY: a NUL-terminated name and a buffer of PROP_VALUE_MAX (92) bytes.
        let n = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr().cast()) };
        return (n > 0).then(|| String::from_utf8_lossy(&value[..n as usize]).into_owned());
    }
    #[cfg(target_os = "emscripten")]
    {
        // src/web.c
        unsafe extern "C" { fn s3d_param(key: *const std::ffi::c_char, buf: *mut u8, cap: i32) -> i32; }
        let name = std::ffi::CString::new(key).ok()?;
        let mut buf = [0u8; 256];
        // SAFETY: a NUL-terminated key; the call writes at most `cap` bytes into the buffer.
        let n = unsafe { s3d_param(name.as_ptr(), buf.as_mut_ptr(), buf.len() as i32) }.clamp(0, buf.len() as i32 - 1) as usize;
        return (n > 0).then(|| String::from_utf8_lossy(&buf[..n]).into_owned());
    }
    #[allow(unreachable_code)]
    std::env::var(key).ok()
}

pub fn run() {
    drawnui::run_sized("DrawnUI 3D Shaders (Rust)", 1100.0, 860.0, || {
        let mut built = None;
        let mut ui = Ui::new(App::start_state(), |app| {
            let root = build(app);
            built = Some((app.effects.clone(), app.parts, app.slots_field, app.lights_proof, app.lights_field, app.lights_stones.clone(), app.lights_bulb, app.city, app.sunset, app.glow_square, app.street, app.motion, app.studio_spheres, app.studio_vase, app.crowd, app.crowd_count.clone()));
            root
        });
        let (effects, parts, slots_field, lights_proof, lights_field, lights_stones, lights_bulb, city, sunset, glow_square, street, motion, studio_spheres, studio_vase, crowd, crowd_count) = built.expect("built");
        let handles = App { effects, parts, slots_field, lights_proof, lights_field, lights_stones, lights_bulb, city, sunset, glow_square, street, motion, studio_spheres, studio_vase, crowd, ..App::start_state() };
        let cx = &mut ui.tree.cx();
        slots::start(cx, &handles);
        lights::start(cx, &handles);
        city::start(cx, &handles);
        sunset::start(cx, &handles);
        glow::start(cx, &handles);
        street::start(cx, &handles);
        motion::start(cx, &handles);
        studio::start(cx, &handles);
        crowd::apply_ao(&handles, cx);
        crowd::start(cx, crowd, crowd_count);
        // The bloom passes built after the first frames, before the Glow screen asks for them.
        drawnui_add3d::prepare_shaders(cx, &[drawnui_add3d::ShaderSet::new().bloom(true)]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use drawnui::testing::Headless;

    /// A model file not fetched yet is said on screen, so an empty 3D view is not mistaken for
    /// a broken renderer; with every file there nothing shows.
    #[test]
    fn missing_files_are_named_on_screen() {
        for missing in [vec!["barrel.glb".to_owned()], Vec::new()] {
            let shown = !missing.is_empty();
            let state = App { missing, ..App::default() };
            let mut host = Headless::new(Ui::new(state, build), 1100, 860, 1.0);
            host.ui.set_accessibility_enabled(true);
            for _ in 0..4 {
                host.frame_after(16.0);
            }
            if let Ok(path) = std::env::var("S3D_TEST_PNG").map(|p| format!("{p}-{shown}.png")) {
                host.save_png(&path);
            }
            let alert = host.ui.accessibility_nodes().into_iter().any(|n| n.label.contains("barrel.glb") && n.label.contains("fetch-assets.sh"));
            assert_eq!(alert, shown);
        }
    }

    /// On a phone the Studio tiles stand centered under each other, and a city screen says that its
    /// file is still loading.
    #[test]
    fn phone_layout_and_loading_text() {
        let show = |tab| {
            let state = App { tab, width: 420.0, ..App::default() };
            let mut host = Headless::new(Ui::new(state, build).default_accessibility_role::<SkiaLabel>(Aria::TEXT), 420, 900, 1.0);
            host.ui.set_accessibility_enabled(true);
            for _ in 0..4 {
                host.frame_after(16.0);
            }
            host.ui.accessibility_nodes().to_vec()
        };
        let nodes = show(6); eprintln!("{:?}", nodes.iter().map(|n| (n.label.clone(), n.rect)).collect::<Vec<_>>());
        for name in ["Two rows of spheres", "A brass vase"] {
            let tile = nodes.iter().find(|n| n.label.starts_with(name)).unwrap();
            assert!((tile.rect.center_x() - 210.0).abs() < 1.0, "{name}: {:?}", tile.rect);
        }
        // The city file may be missing in a checkout: the text then says that it did not load.
        for tab in [2, 8] {
            assert!(show(tab).iter().any(|n| n.label == "Loading the city…" || n.label.starts_with("This model did not load")));
        }
    }
}
