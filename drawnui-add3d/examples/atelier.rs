//! Atelier 01. Run with cargo run --release -p drawnui-add3d --example atelier
use drawnui::{FrameTick, downcast_state, prelude::*};
use drawnui_add3d::prelude::*;
use std::{any::Any, f32::consts::FRAC_PI_2};
#[path = "atelier/movement.rs"]
mod movement;
#[cfg(any(windows, test))]
#[path = "atelier/timing.rs"]
mod timing;
#[path = "atelier/watch.rs"]
mod watch;
const GOLD: Color = Color::from_rgb(232, 180, 122);
const STEEL: Color = Color::from_rgb(179, 194, 209);
const INK: Color = Color::from_rgb(19, 39, 49);
const SLATE: Color = Color::from_rgb(93, 106, 114);
const BLACK: Color = Color::from_rgb(9, 15, 21);
const IVORY: Color = Color::from_rgb(246, 240, 221);
const ORANGE: Color = Color::from_rgb(255, 82, 24);
const BOLD: &[u8] = include_bytes!("../../examples/shaders3d/assets/OpenSans-Semibold.ttf");
// Pickable inspection stops. Labels and product knowledge belong here, outside renderer.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Bezel,
    Dial,
    Case,
    Movement,
    Crown,
    Hand,
    Hour,
    Seconds,
    Upper,
    Lower,
    Crystal,
    Strap,
}
impl Part {
    fn target(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Bezel => ("case", "rim", "Bezel", "Polished dome"),
            Self::Dial => ("case", "face", "Dial", "Sunburst, raised print"),
            Self::Case => ("case", "body", "Case", "42 mm"),
            Self::Movement => ("movement", "barrel", "Movement", "5 wheels"),
            Self::Crown => ("hardware", "crown1", "Crown", "30 flutes"),
            Self::Hour => ("case", "hour-blade", "Hour hand", "Inlaid lume"),
            Self::Seconds => ("case", "second", "Seconds", "60 s per turn"),
            Self::Upper => ("hardware", "crown2", "Upper pusher", "Polished cap"),
            Self::Lower => ("hardware", "crown0", "Lower pusher", "Polished cap"),
            Self::Hand => ("case", "minute-blade", "Minute hand", "Inlaid lume"),
            Self::Strap => ("grain", "upper", "Leather", "Rolled edges"),
            Self::Crystal => ("glass", "sapphire", "Crystal", "0.76 mm sapphire"),
        }
    }
    fn picked(hit: &SceneHit) -> Self {
        match (hit.object.as_str(), hit.node.as_str()) {
            ("glass", _) => Self::Crystal,
            ("movement", _) => Self::Movement,
            ("hardware", "crown0") => Self::Lower,
            ("hardware", "crown2") => Self::Upper,
            (_, n) if n.starts_with("hour") => Self::Hour,
            (_, n) if n.starts_with("second") => Self::Seconds,
            ("hardware", name) if !name.starts_with("lug") => Self::Crown,
            ("hardware", _) | (_, "body") => Self::Case,
            (_, "rim") => Self::Bezel,
            (_, n) if n.starts_with("minute") => Self::Hand,
            _ => Self::Dial,
        }
    }
}
#[derive(Default)]
struct App {
    #[cfg(windows)]
    proof: Option<std::path::PathBuf>,
    #[cfg(windows)]
    timing: Option<timing::Timing>,
    #[cfg(windows)]
    flex_loop: bool,
    page: Handle<SkiaLayout>,
    watch: Handle<SkiaScene3D>,
    glass: bool,
    leather: bool,
    brushed: bool,
    scan: bool,
    scan_active: bool,
    scan_start: f32,
    wide: bool,
    compact: bool,
    steel: bool,
    coat: bool,
    detail: bool,
    exploded: bool,
    inspect: Option<Part>,
    drawn_part: Option<Part>,
    focus: Option<f32>,
    strap_view: f32,
    pressed: bool,
    pressure: f32,
    manual_flex: bool,
    env: Option<Environment>,
    start: Option<f64>,
    prev: f64,
    zoom: f32,
    mechanism_visible: bool,
    reveal: f32,
    separation: f32,
}
fn frame(id: ControlId, ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let app = downcast_state::<App>(state);
    let t = ((ms - *app.start.get_or_insert(ms)) * 0.001) as f32;
    // Wall-clock frame callback intervals, including hosting overhead. No GPU timer.
    #[cfg(windows)]
    if let Some(run) = &mut app.timing {
        if run.tick(ms) {
            let size = cx
                .base(id)
                .map(|b| (b.rect.width(), b.rect.height()))
                .unwrap_or_default();
            run.save(size, app.flex_loop).expect("write timing");
            cx.close_app();
        }
    }
    // Optional repeatable Windows proof. No readback during interactive use.
    #[cfg(windows)]
    let fixed = app.proof.is_some();
    #[cfg(windows)]
    let t = if fixed {
        if t >= 3. {
            let path = app.proof.take().unwrap();
            cx.take_screenshot(move |_: &mut App, shot, cx| {
                use drawnui::skia::{
                    AlphaType, ColorType, Data, EncodedImageFormat, ImageInfo, images,
                };
                if path.extension().and_then(|x| x.to_str()) == Some("rgba") {
                    std::fs::write(path, &shot.rgba).expect("write raw proof");
                    cx.close_app();
                    return;
                }
                let info = ImageInfo::new(
                    (shot.width as i32, shot.height as i32),
                    ColorType::RGBA8888,
                    AlphaType::Unpremul,
                    None,
                );
                let image = images::raster_from_data(
                    &info,
                    Data::new_copy(&shot.rgba),
                    shot.width as usize * 4,
                )
                .unwrap();
                let jpeg = image
                    .encode(None, EncodedImageFormat::JPEG, Some(96))
                    .unwrap();
                std::fs::write(path, jpeg.as_bytes()).expect("write proof");
                cx.close_app();
            });
        }
        4.
    } else {
        t
    };
    let dt = ((ms - app.prev) as f32 * 0.001).clamp(0., 0.06);
    app.prev = ms;
    let follow = 1. - (-dt * 8.).exp();
    #[cfg(windows)]
    let follow = if fixed { 1. } else { follow };
    app.zoom += ((app.detail as u8 as f32) - app.zoom) * follow;
    app.separation += ((app.exploded as u8 as f32) - app.separation) * follow;
    let (aspect, diagonal) = cx.base(id).map_or((1., 1000.), |b| {
        (b.rect.width() / b.rect.height().max(1.), b.rect.width().hypot(b.rect.height()).max(1.))
    });
    let Some(mut m) = cx.get_mut(app.watch) else {
        return FrameTick::default();
    };
    if app.scan_active != app.scan {
        m.set_post_chain(app.scan.then(inspection_passes));
        app.scan_active = app.scan;
        app.scan_start = t;
    }
    if app.scan {
        let sweep = 1.36 * ((t - app.scan_start) * 0.83).sin();
        m.set_shader_uniform("uSweep", &[sweep]);
    }
    let e = app.separation;
    // Slide dial stack clear before moving in for an unobstructed view.
    let inspecting = app.inspect == Some(Part::Movement);
    app.reveal += (inspecting as u8 as f32 - app.reveal) * follow;
    let slide = app.reveal * (3.15 + (aspect - 1.35).max(0.) * 1.45);
    let close = app.reveal * app.reveal;
    let show = e > 0.002;
    if show != app.mechanism_visible {
        m.set_visible("movement", show);
        app.mechanism_visible = show;
    }
    if show {
        movement::tick(&mut m, t);
    }
    m.set_transform(
        "case",
        [(if app.wide { 0.4 } else { 0. }) - slide, 0., 0.],
        [0., 0., -7.],
        [1.; 3],
    );
    let yaw = 0.29 + 0.17 * (t * 0.48).sin() + 0.62 * e;
    let yaw = yaw + (0.32 + 0.09 * (t * 0.48).sin() - yaw) * close;
    let pitch = 0.25 + 0.17 * e - 0.23 * close;
    let d = ((if app.wide { 5.05 } else { 5.55 }) - 1.8 * app.zoom + 0.7 * e
        - (2.48 - 0.86 * ((1.15 - aspect) / 0.43).clamp(0., 1.)) * close)
        * (0.72 / aspect.max(0.12)).max(1.);
    m.set_node_pose("case", "pivot2", None, Some([0., 0., 160. - 6. * t]));
    m.set_transform("glass", [0., 0., 0.21 + e * 1.26], [90., 0., 0.], [1.; 3]);
    m.set_node_pose("case", "rim", Some([0., 0., 0.11 + e * 0.88]), None);
    // Counter case rotation so attached hardware, strap and train stay in place.
    let (sn, cs) = 7_f32.to_radians().sin_cos();
    m.set_node_pose(
        "case",
        "body",
        Some([cs * slide, sn * slide, -e * 0.72]),
        None,
    );
    for (name, z, angle) in [
        ("hour", 0.18, 55. - t / 120.),
        ("minute", 0.198, -60. - 0.1 * t),
        ("second", 0.218, -156. - 6. * t),
    ] {
        m.set_node_pose(
            "case",
            name,
            Some([0., 0., z + e * (0.3 + (z - 0.18) * 7.)]),
            Some([0., 0., angle]),
        );
    }
    let mut eye = [yaw.sin() * d, pitch * d, yaw.cos() * d];
    let mut aim = [0., 0., 0.1 + 0.24 * e - 1.06 * close];
    app.strap_view += ((app.inspect == Some(Part::Strap)) as u8 as f32 - app.strap_view) * follow;
    if app.strap_view > 0.001 {
        // Anchor to upper insert after parent and exploded offsets are applied.
        let at = m.control_mut().node_world_transform("grain", "upper");
        if let Some(at) = at {
            let dist = 2.55 * (0.78 / aspect.max(0.12)).max(1.);
            let angle = 0.32 + 0.18 * (t * 0.64).sin();
            let offset = [angle.sin() * dist, -0.12 * dist, angle.cos() * dist];
            let center = [
                at[12] - if app.wide { 0.21 } else { 0. },
                at[13] - 0.18,
                at[14],
            ];
            for i in 0..3 {
                aim[i] += (center[i] - aim[i]) * app.strap_view;
                eye[i] += (center[i] + offset[i] - eye[i]) * app.strap_view;
            }
        }
    }
    m.set_camera(Some(Camera3D::new(eye, aim, 36., 0.05, 60.)));
    // A lamp from the upper left, its cone kept on the case: hands and markers throw fine shadows on
    // the dial. Lights count x right, y toward the viewer, z up.
    let lamp = [-2.3, 3.2, 2.6];
    m.set_lights(&[Light::Spot {
        position: [lamp[0] + if app.wide { 0.4 } else { 0. } - slide, lamp[1], lamp[2]],
        direction: lamp.map(|v| -v),
        color: Color::from_rgb(255, 247, 234),
        intensity: 1.7,
        range: 0.,
        inner: 8.,
        outer: 17.,
    }]);
    // Contact shade reaches 0.09 of a case radius; the setting counts in parts of the control's diagonal.
    m.set_ambient_occlusion(Some(AmbientOcclusion { radius: 0.09 / diagonal, intensity: 1.3 }));
    if app.inspect != app.drawn_part {
        if app.inspect == Some(Part::Strap) {
            app.manual_flex = false;
            app.pressed = false;
            app.pressure = 0.;
            #[cfg(windows)]
            let repeat = app.flex_loop;
            #[cfg(not(windows))]
            let repeat = false;
            if repeat {
                assert!(m.play("grain", "Flex"));
            } else {
                m.hold("grain", "Flex");
            }
            #[cfg(windows)]
            if fixed {
                app.pressed = std::env::var_os("ATELIER_PRESSED").is_some();
                app.manual_flex = true;
            }
        } else if app.drawn_part == Some(Part::Strap) {
            m.pose_at("grain", "Flex", 1.6);
        }
        // Thin transparent surfaces aren't suited to backface outlines.
        let target = app
            .inspect
            .filter(|p| !matches!(p, Part::Crystal | Part::Strap))
            .map(|p| {
                let (object, node, _, _) = p.target();
                (object, Some(node))
            });
        m.set_selection_outline(target, 1.6, Color::from_rgb(255, 182, 89));
        app.drawn_part = app.inspect;
    }
    if app.inspect == Some(Part::Strap) && app.manual_flex {
        let target = app.pressed as u8 as f32;
        app.pressure += (target - app.pressure) * follow;
        if (target - app.pressure).abs() < 0.001 {
            app.pressure = target;
            app.manual_flex = false;
        }
        m.pose_at("grain", "Flex", 0.42 + 0.54 * app.pressure);
    }
    if let Some(part) = app.inspect {
        let (object, node, _, _) = part.target();
        if let Some(at) = m.control_mut().node_world_transform(object, node) {
            let distance = (0..3)
                .map(|i| (eye[i] - at[12 + i]).powi(2))
                .sum::<f32>()
                .sqrt()
                - 0.05;
            let focus = app.focus.get_or_insert(distance);
            *focus += (distance - *focus) * follow;
            m.set_depth_of_field(Some(drawnui_add3d::DepthOfField {
                focus_distance: *focus,
                focus_range: 0.36,
                aperture: 0.087,
                max_blur: 0.016,
            }));
        }
    } else if app.focus.take().is_some() {
        m.set_depth_of_field(None);
    }
    if let Some(env) = &mut app.env {
        let base = 25. + (t * 0.38).sin() * 32.;
        let studio = (yaw.sin() * d - if app.wide { 0.4 } else { 0. })
            .atan2(yaw.cos() * d + 0.72)
            .to_degrees()
            - 49.
            + 5.6 * (t * 0.71).sin();
        env.rotation = base + e * (studio - base);
        m.set_environment(Some(env.clone()));
    }
    FrameTick {
        keep: true,
        state_touched: false,
    }
}

/// Brushed case, lugs and outer links; polished bezel and center links: the contrast real watches live from.
fn brushed(m: &mut impl Scene3DSet, on: bool) {
    let around = on.then_some((0.8, 0.));
    m.set_material_anisotropy("case", "body", around);
    m.set_material_anisotropy("case", "skirt", around);
    let scratches = on.then_some(include_str!("atelier/brushed.sksl"));
    let along = on.then_some((0.7, FRAC_PI_2));
    for side in [-1., 1.] {
        for x in [-0.535, 0.535] {
            m.set_material_anisotropy("hardware", &format!("lug{x}/{side}"), along);
        }
        for j in 0..7 {
            for k in [-2, 2] {
                let link = format!("link{side}/{j}/{k}");
                m.set_material_anisotropy("bracelet", &link, along);
                m.set_material_normal_shader("bracelet", &link, scratches);
            }
        }
    }
}

fn option(title: &'static str, i: u8) -> Build<SkiaButton> {
    SkiaButton::new(title)
        .font_size(13)
        .font_family("Bold")
        .height_request(40)
        .corner_radius(20)
        .padding((13, 0))
        .accessibility_role(Aria::BUTTON)
        .observe(move |me, app: &App| {
            if i == 2 || i == 10 {
                me.set_is_visible((i == 10) == (app.inspect == Some(Part::Strap)));
            }
            let active = match i {
                10 => app.pressed,
                0 => !app.steel,
                1 => app.steel,
                2 => app.detail,
                3 => app.exploded,
                4 => app.coat,
                5 => app.brushed,
                6 => app.leather,
                7 => app.glass,
                9 => app.scan,
                _ => app.inspect.is_some(),
            };
            me.set_background_color(if active {
                IVORY
            } else {
                Color::from_argb(230, 34, 43, 51)
            });
            me.set_text_color(if active { BLACK } else { IVORY });
            me.set_accessibility_is_pressed(Some(active));
        })
        .on_tapped(move |_, app: &mut App, cx| match i {
            10 => {
                app.pressed = !app.pressed;
                app.manual_flex = true;
            }
            9 => app.scan = !app.scan,
            0 | 1 => {
                app.steel = i == 1;
                if let Some(mut m) = cx.get_mut(app.watch) {
                    let color = if app.steel { STEEL } else { GOLD };
                    for s in ["crown0", "crown1", "crown2"] {
                        m.set_material_color("hardware", s, Some(color));
                    }
                    // The markers are one group named after its first, "index0".
                    for s in [
                        "body", "rim", "skirt", "chamfer", "index0", "ring-left", "ring-right", "ring-low", "hub0",
                        "hub1", "hub2", "hour-blade", "hour-hub", "minute-blade", "minute-hub", "second-hub",
                    ] {
                        m.set_material_color("case", s, Some(color));
                    }
                    for side in [-1., 1.] {
                        for x in [-0.535, 0.535] {
                            m.set_material_color(
                                "hardware",
                                &format!("lug{x}/{side}"),
                                Some(color),
                            );
                        }
                        for j in 0..7 {
                            for k in [-1, 1] {
                                m.set_material_color(
                                    "bracelet",
                                    &format!("link{side}/{j}/{k}"),
                                    Some(color),
                                );
                            }
                        }
                    }
                    m.set_material_color("hardware", "flute0", Some(color));
                }
            }
            2 => {
                app.inspect = None;
                app.detail = !app.detail;
                app.exploded = false;
            }
            8 => {
                app.inspect = match app.inspect {
                    None => Some(Part::Bezel),
                    Some(Part::Bezel) => Some(Part::Dial),
                    Some(Part::Dial) => Some(Part::Case),
                    Some(Part::Case) => Some(Part::Movement),
                    Some(Part::Movement) => Some(Part::Crown),
                    Some(Part::Crown) if app.leather => Some(Part::Strap),
                    _ => None,
                };
                app.exploded = true;
                app.detail = false;
            }
            3 => {
                app.inspect = None;
                app.exploded = !app.exploded;
                app.detail = false;
            }
            5 => {
                app.brushed = !app.brushed;
                if let Some(mut m) = cx.get_mut(app.watch) {
                    brushed(&mut m, app.brushed);
                }
            }
            7 => {
                app.glass = !app.glass;
                if app.inspect == Some(Part::Crystal) {
                    app.inspect = None;
                }
                if let Some(mut m) = cx.get_mut(app.watch) {
                    m.set_visible("glass", app.glass);
                }
            }
            6 => {
                if app.inspect == Some(Part::Strap) {
                    app.inspect = None;
                }
                app.leather = !app.leather;
                if let Some(mut m) = cx.get_mut(app.watch) {
                    m.set_visible("bracelet", !app.leather);
                    m.set_visible("leather", app.leather);
                    if app.leather {
                        m.hold("grain", "Fit");
                    }
                }
            }
            _ => {
                app.coat = !app.coat;
                if let Some(mut m) = cx.get_mut(app.watch) {
                    let coat = app.coat.then_some((1., 0.12));
                    for name in ["face", "chapter", "body", "rim"] {
                        m.set_material_clearcoat("case", name, coat);
                    }
                }
            }
        })
}
fn build(app: &mut App) -> Build<SkiaLayout> {
    app.brushed = true;
    #[cfg(windows)]
    {
        app.proof = std::env::var_os("ATELIER_CAPTURE").map(std::path::PathBuf::from);
        if app.proof.is_none() {
            app.timing = std::env::var_os("ATELIER_TIMING").map(|path| {
                let seconds = std::env::var("ATELIER_SECONDS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(10.);
                timing::Timing::new(path.into(), seconds)
            });
        }
        app.flex_loop = app.timing.is_some() && std::env::var_os("ATELIER_FLEX_LOOP").is_some();
        let scripted = app.proof.is_some() || app.timing.is_some();
        app.scan = scripted && std::env::var_os("ATELIER_SCAN").is_some();
        app.brushed = !scripted || std::env::var_os("ATELIER_POLISHED").is_none();
        app.detail = scripted && std::env::var_os("ATELIER_MACRO").is_some();
        app.leather = scripted && std::env::var_os("ATELIER_LEATHER").is_some();
        app.exploded = scripted && std::env::var_os("ATELIER_EXPLODE").is_some();
        if app.exploded {
            app.inspect = match std::env::var("ATELIER_INSPECT").as_deref() {
                Ok("bezel") => Some(Part::Bezel),
                Ok("dial") => Some(Part::Dial),
                Ok("movement") => Some(Part::Movement),
                Ok("case") => Some(Part::Case),
                Ok("strap") if app.leather => Some(Part::Strap),
                Ok("crown") => Some(Part::Crown),
                _ => None,
            };
        }
        app.coat = scripted && std::env::var_os("ATELIER_COAT").is_some();
    }
    app.glass = true;
    #[cfg(windows)]
    if app.proof.is_some() || app.timing.is_some() {
        app.glass = std::env::var_os("ATELIER_BARE").is_none();
    }
    let env = Environment {
        image: EnvironmentImage::from_hdr_with_panels(
            // Fetched on demand (not in git), so read at run time: a fresh clone still builds.
            std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/shaders3d/assets/studio.hdr")).unwrap_or_else(|_| {
                eprintln!("atelier: missing studio.hdr; fetch it with dev/fetch-assets.sh shaders3d (Windows: dev\\fetch-assets.ps1 -Example shaders3d)");
                std::process::exit(1)
            }),
            1024,
            &[
                StudioPanel {
                    center: [139., -17.],
                    size: [3.5, 43.],
                    roll: 24.,
                    feather: 1.7,
                    radiance: [2.4, 2.7, 3.1],
                },
                StudioPanel {
                    center: [145., -17.],
                    size: [1.7, 49.],
                    roll: 24.,
                    feather: 0.65,
                    radiance: [1.2, 1.5, 1.9],
                },
                StudioPanel {
                    center: [158., -23.],
                    size: [4.6, 46.],
                    roll: 34.,
                    feather: 2.2,
                    radiance: [2.1, 2.0, 1.8],
                },
            ],
        ),
        rotation: 25.,
        intensity: 0.85,
        background: false,
    };
    app.env = Some(env.clone());
    #[cfg(windows)]
    let batch = !(app.proof.is_some() || app.timing.is_some())
        || std::env::var_os("ATELIER_UNBATCHED").is_none();
    #[cfg(not(windows))]
    let batch = true;
    SkiaLayout::new().fill().assign(&mut app.page).children((
        SkiaScene3D::new()
            .model_from(
                "hardware",
                &watch::hardware().batch_static(|n| batch && n.starts_with("flute")),
            )
            .model_from(
                "movement",
                &movement::model().batch_static(|n| {
                    batch
                        && (n.starts_with("bolt")
                            || n.starts_with("slot")
                            || n.starts_with("seat")
                            || n.starts_with("bearing")
                            || n.starts_with("jewel")
                            || n.starts_with("pin") && n != "pinion")
                }),
            )
            .model_from("lens", &watch::crystal())
            .model_from(
                "watch",
                &watch::model()
                    .batch_static(|n| batch && (n.starts_with("index") || n.starts_with("lume"))),
            )
            .model_from("links", &watch::bracelet())
            .model_from(
                "hide",
                &watch::leather().batch_static(|n| batch && n.starts_with("seam")),
            )
            .model_asset("inserts", &watch::inserts())
            .camera(Camera3D::new([1.5, 1., 5.], [0., 0., 0.], 36., 0.05, 60.))
            .shadows(true)
            .shadow_quality(ShadowQuality3D::Maps)
            .shadow_softness(0.45)
            .ground_shadow(0.)
            .bloom(Bloom { strength: 0.07, radius: 0.3, threshold: 2.2 })
            .on_tapped_3d(|m, app: &mut App, _, hit| {
                if app.exploded && app.leather && matches!(hit.object.as_str(), "grain" | "leather")
                {
                    app.inspect = (app.inspect != Some(Part::Strap)).then_some(Part::Strap);
                } else if !matches!(hit.object.as_str(), "leather" | "bracelet" | "grain") {
                    if app.exploded {
                        let part = Part::picked(&hit);
                        app.inspect = if app.inspect == Some(part) {
                            None
                        } else {
                            Some(part)
                        };
                    } else {
                        app.detail = !app.detail;
                    }
                } else {
                    app.leather = !app.leather;
                    m.set_visible("bracelet", !app.leather);
                    m.set_visible("leather", app.leather);
                    if app.leather {
                        m.hold("grain", "Fit");
                    }
                }
            })
            .environment(env)
            .tone_mapping(ToneMapping::AcesFilmic)
            .fill_gradient(
                SkiaGradient::new(GradientType::Linear, [Color::from_rgb(50, 66, 76), BLACK])
                    .angle(62.),
            )
            .accessibility_label("Atelier chronograph with sweeping seconds hand")
            .fill()
            .assign(&mut app.watch),
        SkiaLayout::row()
            .horizontal_options(LayoutOptions::End)
            .vertical_options(LayoutOptions::Start)
            .padding((17, 22))
            .children((option("Scan", 9),)),
        SkiaLayout::column().padding((26, 23)).spacing(5).children((
            SkiaLabel::new("A T E L I E R    /    0 1")
                .font_family("Bold")
                .font_size(13)
                .text_color(GOLD),
            SkiaLabel::new("Chronograph")
                .font_size(31)
                .observe(|me, app: &App| {
                    me.set_text(app.inspect.map_or("Chronograph", |p| p.target().2));
                    me.set_font_size(if app.compact { 18. } else { 31. });
                })
                .text_color(IVORY)
                .accessibility_role(Aria::HEADING),
            SkiaLabel::new("42 mm    /    Automatic")
                .observe(|me, app: &App| {
                    me.set_text(
                        app.inspect
                            .map_or("42 mm    /    Automatic", |p| p.target().3),
                    )
                })
                .font_size(13)
                .text_color(IVORY),
        )),
        SkiaLayout::column()
            .spacing(10)
            .padding((17, 22))
            .observe(|me, app: &App| {
                me.set_horizontal_options(if app.wide {
                    LayoutOptions::Start
                } else {
                    LayoutOptions::Center
                })
            })
            .vertical_options(LayoutOptions::End)
            .horizontal_options(LayoutOptions::Center)
            .children((
                SkiaLayout::row()
                    .spacing(7)
                    .horizontal_options(LayoutOptions::Center)
                    .children((
                        option("Champagne", 0),
                        option("Steel", 1),
                        option("Lacquer", 4),
                    )),
                SkiaLayout::row()
                    .spacing(7)
                    .horizontal_options(LayoutOptions::Center)
                    .children((
                        option("Brushed", 5),
                        option("Leather", 6),
                        option("Crystal", 7),
                    )),
                SkiaLayout::row()
                    .spacing(7)
                    .horizontal_options(LayoutOptions::Center)
                    .children((
                        option("Macro", 2),
                        option("Press", 10),
                        option("Explode", 3),
                        option("Inspect", 8),
                    )),
            )),
    ))
}
fn main() {
    drawnui::run_sized("Atelier 01  /  DrawnUI", 1100., 820., || {
        let mut handle = None;
        let mut ui = Ui::new(App::default(), |app| {
            let root = build(app);
            handle = Some(app.watch);
            root
        });
        let handle = handle.unwrap();
        {
            let glass = ui.state.glass;
            let (band, finish, lacquer) = (ui.state.leather, ui.state.brushed, ui.state.coat);
            let mut cx = ui.tree.cx();
            let mut scene = cx.get_mut(handle).expect("mounted scene");
            assert!(scene.add_xyz("case", "watch", [0.; 3]));
            // Brushed from the center out, the dial shows a sunburst; its registers are turned in rings.
            assert!(scene.set_material_anisotropy("case", "face", Some((0.86, FRAC_PI_2))));
            assert!(scene.set_material_normal_shader("case", "face", Some(include_str!("atelier/sunburst.sksl"))));
            for (name, ..) in watch::REGISTERS {
                assert!(scene.set_material_anisotropy("case", &format!("register-{name}"), Some((0.7, 0.))));
            }
            for (name, model) in [
                ("hardware", "hardware"),
                ("movement", "movement"),
                ("leather", "hide"),
                ("bracelet", "links"),
            ] {
                assert!(scene.add_xyz(name, model, [0.; 3]));
                // Undo local lathe axis. Attachments inherit body translation in exploded view.
                assert!(scene.set_transform(name, [0.; 3], [-90., 0., 0.], [1.; 3]));
                assert!(scene.attach(name, "case", Some("body")));
            }
            assert!(scene.add_xyz("glass", "lens", [0.; 3]));
            assert!(scene.attach("glass", "case", None));
            for (part, amount, path) in [
                ("sapphire", 1., watch::CRYSTAL_THICKNESS),
                ("underside", 1., watch::CRYSTAL_THICKNESS),
                ("edge", 0.98, watch::CRYSTAL_THICKNESS * 1.15),
            ] {
                assert!(scene.set_material_transmission("glass", part, Some((amount, 1.77, path))));
            }
            scene.set_visible("movement", false);
            scene.set_visible("glass", glass);
            assert!(scene.add_xyz("grain", "inserts", [0.; 3]));
            assert!(scene.attach("grain", "leather", None));
            assert!(scene.set_material_normal_shader(
                "grain",
                "leather",
                Some(include_str!("atelier/leather.sksl"))
            ));
            assert!(scene.hold("grain", "Fit"));
            scene.set_visible("leather", band);
            scene.set_visible("bracelet", !band);
            if finish {
                brushed(&mut scene, true);
            }
            if lacquer {
                for name in ["face", "chapter", "body", "rim"] {
                    scene.set_material_clearcoat("case", name, Some((1., 0.12)));
                }
            }
        }
        // Clip playback can stop scene-owned loops. Keep product clock on page.
        ui.tree.cx().start_frame_loop(ui.state.page, frame);
        Box::new(
            ui.font_bytes(
                "Default",
                include_bytes!("../../examples/shaders3d/assets/OpenSans-Regular.ttf"),
            )
            .font_bytes("Bold", BOLD)
            .background(BLACK)
            .on_canvas_resized(|app: &mut App, size, _| {
                app.compact = size.width < 520.;
                app.wide = size.width > 900. && size.width > 1.24 * size.height
            }),
        )
    });
}

// Keep sharp edges alive while 2 cheaper passes gather light around them.
fn inspection_passes() -> PostChain3D {
    PostChain3D::new([
        PostPass3D::new("edges", include_str!("atelier/edges.sksl")),
        PostPass3D::new("horizontal", include_str!("atelier/horizontal.sksl")).divisor(2),
        PostPass3D::new("vertical", include_str!("atelier/vertical.sksl")).divisor(2),
        PostPass3D::new("finish", include_str!("atelier/scan.sksl")).input("edges"),
    ]).expect("valid inspection pass routing")
}

#[test]
fn strap_sparse_clip_reaches_overshoot_and_holds() {
    check_strap(watch::ext_inserts);
}

#[test]
fn khr_v1_strap_animation() {
    check_strap(watch::khr_inserts);
}

#[cfg(test)]
fn check_strap(load: fn() -> GltfAsset3D) {
    use drawnui::testing::Headless;
    let ui = Ui::new(App::default(), move |app| {
        SkiaScene3D::new()
            .model_asset("insert", &load())
            .camera(Camera3D::new([0., 0., 5.], [0.; 3], 45., 0.1, 30.))
            .width_request(100)
            .height_request(100)
            .assign(&mut app.watch)
    });
    let mut host = Headless::new(ui, 100, 100, 1.);
    let handle = host.ui.state.watch;
    {
        let mut cx = host.ui.tree.cx();
        let mut scene = cx.get_mut(handle).unwrap();
        assert!(scene.add_xyz("band", "insert", [0.; 3]));
        assert!(scene.add_xyz("probe", "insert", [0.; 3]));
        assert!(scene.attach("probe", "band", Some("upper")));
        assert!(scene.hold("band", "Fit"));
    }
    for ms in [0., 10., 20.] {
        host.set_time_ms(ms);
        host.frame();
    }
    let depth = |host: &mut Headless<App>| {
        let mut cx = host.ui.tree.cx();
        let mut scene = cx.get_mut(handle).unwrap();
        let m = scene.control_mut().world_transform("probe").unwrap();
        (m[8] * m[8] + m[9] * m[9] + m[10] * m[10]).sqrt()
    };
    assert!(depth(&mut host) < 0.35);
    for i in 3..=35 {
        host.set_time_ms(i as f64 * 10.);
        host.frame();
    }
    assert!(depth(&mut host) > 1.10);
    for i in 36..=80 {
        host.set_time_ms(i as f64 * 10.);
        host.frame();
    }
    assert!((depth(&mut host) - 1.).abs() < 0.001);

    // Scrub, reject invalid input and resume looped playback.
    {
        let mut cx = host.ui.tree.cx();
        let mut scene = cx.get_mut(handle).unwrap();
        assert!(scene.pose_at("band", "Fit", 0.34));
        assert!(!scene.pose_at("band", "missing", 0.));
        assert!(!scene.pose_at("band", "Fit", f32::NAN));
    }
    host.set_time_ms(1300.);
    host.frame();
    assert!((depth(&mut host) - 1.12).abs() < 0.001);
    {
        let mut cx = host.ui.tree.cx();
        let mut scene = cx.get_mut(handle).unwrap();
        assert!(scene.play("band", "Fit"));
    }
    let mut minimum = f32::INFINITY;
    for i in 131..=230 {
        host.set_time_ms(i as f64 * 10.);
        host.frame();
        minimum = minimum.min(depth(&mut host));
    }
    assert!(minimum < 0.4);
}
