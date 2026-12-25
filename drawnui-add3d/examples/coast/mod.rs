#[cfg(all(feature = "coast-sksl", not(feature = "coast-tuned")))]
macro_rules! coast_types {
    () => {
        include_str!("shared/types.glsl")
    };
}
#[cfg(feature = "coast-tuned")]
macro_rules! coast_types {
    () => {
        concat!("#define COAST_TUNED\n", include_str!("shared/types.glsl"))
    };
}
// Keep original shader path available for controlled comparisons.
#[cfg(not(feature = "coast-sksl"))]
macro_rules! coast_stage {
    ($legacy:literal, $kernel:tt) => {
        include_str!(concat!("bak/", $legacy))
    };
}
#[cfg(feature = "coast-sksl")]
macro_rules! coast_stage {
    ("reflections.glsl", "paint") => {
        concat!(
            "#version 330 core\n",
            coast_types!(),
            "#define COAST_GLAZING\n",
            coast_kernel!("paint"),
            include_str!("shared/probe.glsl"),
            include_str!("shared/paint.glsl")
        )
    };
    ("wheel.frag", "wheel") => {
        concat!(
            "#version 330 core\n",
            coast_types!(),
            coast_kernel!("paint"),
            include_str!("shared/probe.glsl"),
            coast_kernel!("wheel"),
            include_str!("shared/wheel.glsl")
        )
    };
    ("headlights.glsl", $kernel:tt) => {
        concat!(
            coast_types!(),
            coast_kernel!($kernel),
            include_str!("shared/beam.glsl")
        )
    };
    ($legacy:literal, $kernel:tt) => {
        concat!(
            "#version 330 core\n",
            coast_types!(),
            coast_kernel!($kernel),
            include_str!(concat!("shared/", $kernel, ".glsl"))
        )
    };
}
#[cfg(all(feature = "coast-sksl", not(feature = "coast-tuned")))]
macro_rules! coast_kernel {
    ($kernel:tt) => {
        include_str!(concat!("shared/", $kernel, ".sksl"))
    };
}
#[cfg(feature = "coast-tuned")]
macro_rules! coast_kernel {
    ("sky") => {
        include_str!("shared/sky.sksl")
    };
    ("paint") => {
        include_str!("shared/paint.sksl")
    };
    ($kernel:tt) => {
        include_str!(concat!("shared/tuned/", $kernel, ".sksl"))
    };
}
use drawnui::prelude::*;
use drawnui_add3d::{Mesh3D, world::*};
use std::{cell::Cell, f32::consts::FRAC_PI_2, rc::Rc};
fn rgb(c: u32) -> Vec3 {
    Vec3::new((c >> 16) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32) / 255.
}
fn tint(c: u32) -> Vec4 {
    rgb(c).powf(2.2).extend(1.)
}
fn tr(p: Vec3, s: Vec3) -> Mat4 {
    Mat4::from_scale_rotation_translation(s, Quat::IDENTITY, p)
}
fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}
const GRID: usize = 12;
const LAP: f32 = 2304.;
const STAND_END: i32 = 108;
const GRID_FRONT: f32 = 2.83;
const STRIPE_OFFSET: f32 = 0.63;
// Leave three metres between pole position marking and timing line.
const START_LINE: f32 = drive::GRID_ORIGIN + drive::grid_slot(GRID - 1).0 + GRID_FRONT + 3.;
const SPEED: f32 = 39.;
const SUN_POWER: f32 = 0.85;
macro_rules! lit_stage {
    () => {
        concat!("\n#define main coastBase\n",include_str!("../../src/world/standard.frag"),
                "\n",include_str!("shared/night.glsl"))
    };
}
mod lamps;
mod brakes;
mod drive;
mod morning;
mod daylight;
use daylight::TimeOfDay;
mod weather;
use weather::Weather;
mod woodland;
mod merge;
mod sparks;
mod spray;
mod suspension;
use drive::{altitude, grade, heading, point, road_rotation};
mod crossing;
fn noise(i: i32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9e3779b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85ebca6b);
    (x ^ (x >> 13)) as f32 / u32::MAX as f32
}
fn quad() -> Mesh3D {
    Mesh3D::from_indexed(
        vec![
            [-0.5, -0.5, 0.],
            [0.5, -0.5, 0.],
            [0.5, 0.5, 0.],
            [-0.5, 0.5, 0.],
        ],
        vec![[0., 0., 1.]; 4],
        vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        vec![0, 1, 2, 0, 2, 3],
    )
    .unwrap()
}
// 522 equal dash intervals around the lap, 3 per asphalt tile.
const ROAD_TILE: f32 = LAP / 174.;
fn ribbon(x: f32, width: f32, y: f32) -> Mesh3D {
    let (mut p, mut uv, mut idx) = (vec![], vec![], vec![]);
    for i in 0..=LAP as u32 {
        let d = i as f32;
        for u in [0., 1.] {
            p.push(point(d, x + width * (u - 0.5), y).to_array());
            uv.push([u, d / ROAD_TILE]);
        }
        let a = i * 2;
        if i != LAP as u32 {
            idx.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }
    let normals = (0..=LAP as u32).flat_map(|i| {
        let s = i as f32;
        [(road_rotation(s, heading(s)) * Vec3::Y).to_array(); 2]
    }).collect();
    Mesh3D::from_indexed(p, normals, uv, idx).unwrap()
}
mod circuit;
mod gantry;
mod graphics;
use graphics::Graphics;
mod coupe;
// Flag mesh runs along local +X. Wind is fixed in world space.
fn wind_rotation() -> Quat {
    Quat::from_rotation_y(0.54)
}

fn wind_phase(p: Vec3) -> f32 {
    let wind = wind_rotation() * Vec3::X;
    p.dot(wind) * 0.43 + p.dot(wind.cross(Vec3::Y)) * 0.07
}

mod sound;
mod traffic_sound;
mod harbor;
mod hud;
mod landscape;
mod tunnel;
fn tex(side: i32, f: impl Fn(i32, i32) -> [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for y in 0..side {
        for x in 0..side {
            bytes.extend(f(x, y));
        }
    }
    bytes
}
const PAINTS: [(&str, u32); 6] = [
    ("Corsa red", 0xd3120f), ("Pearl white", 0xe6e8e9), ("Sun yellow", 0xffbf12),
    ("Racing blue", 0x1155ca), ("British green", 0x05604e), ("Graphite", 0x343a44),
];

#[derive(Default, Clone)]
struct App {
    #[cfg(any(target_os="android",target_os="ios"))]
    loading: Rc<Cell<Option<(usize, usize)>>>,
    garage: Rc<Cell<bool>>,
    azimuth: Rc<Cell<f32>>,
    color: Rc<Cell<usize>>,
    race_mark: Rc<Cell<usize>>, // 0 is blank, 1..=100 encode 00..99
    controls: drive::Controls,
    zoom: Rc<Cell<f32>>,
    pause: Rc<Cell<bool>>,
    muted: Rc<Cell<bool>>,
    sound: Option<Rc<sound::Sound>>,
    fullscreen: bool,
    hidden: bool,
    settings: bool,
    canvas_width: f32,
    canvas_height: f32,
    shadow_off: Rc<Cell<bool>>,
    adaptive: Rc<Cell<bool>>,
    scene_size: Rc<Cell<(i32, i32)>>,
    /// Test builds' measurement panel (hud::Panel): its lines and the 3D size they describe.
    panel: Rc<std::cell::RefCell<(Vec<String>, (i32, i32))>>,
    sharp: Rc<Cell<bool>>,
    skip_object_motion: bool,
    analytic_fog: bool,
    reflections: Rc<Cell<u8>>,
    planar_divisor: u32,
    hold_grid: bool,
    planar_rivals: Option<usize>,
    graphics: Rc<Cell<Graphics>>,
    /// Step of the "Shadow softness" slider (graphics::SHADOW_TAPS).
    shadows: Rc<Cell<usize>>,
    air: u8,
    weather: Rc<Cell<Weather>>,
    time_of_day: Rc<Cell<TimeOfDay>>,
    skip_finish: bool,
    depth_focus: bool,
    woodland: bool,
    shafts: Rc<Cell<bool>>,
    legacy_paint: Rc<Cell<bool>>,
    paint_view: Rc<Cell<u8>>,
}
impl App {
    fn toggle_garage(&mut self) {
        self.controls.clear();
        self.settings = false;
        self.azimuth.set(0.73);
        self.garage.set(!self.garage.get());
    }

    fn edit_digit(&self, digit: usize) {
        let old = self.race_mark.get();
        let n = old.saturating_sub(1);
        let mark = match digit {
            10 => 1 + (n + 10) % 100,
            1 => 1 + n / 10 * 10 + (n + 1) % 10,
            _ => 0,
        };
        self.race_mark.set(mark);
        #[cfg(target_os = "emscripten")]
        Self::save_choice("saveCoastMark", mark);
    }

    fn choose_color(&self, index: usize) {
        self.color.set(index);
    }

    fn select_weather(&mut self, mode: Weather) {
        self.apply_weather(mode);
        #[cfg(target_os = "emscripten")]
        Self::save_choice("saveCoastWeather", mode as usize);
    }

    fn cycle_time(&self) {
        let time = self.time_of_day.get().next();
        self.time_of_day.set(time);
        #[cfg(target_os = "emscripten")]
        Self::save_choice("saveCoastTime", time as usize);
    }

    #[cfg(target_os = "emscripten")]
    fn save_choice(callback: &str, index: usize) {
        unsafe extern "C" {
            fn emscripten_run_script(code: *const std::ffi::c_char);
        }
        let js = std::ffi::CString::new(format!("globalThis.{callback}?.({index})")).unwrap();
        unsafe { emscripten_run_script(js.as_ptr()) }
    }

    fn apply_weather(&mut self, mode: Weather) {
        self.weather.set(mode);
        let wet = matches!(mode, Weather::Wet | Weather::Rain);
        self.reflections.set((self.reflections.get() & !2) | ((wet as u8) << 1));
    }
}

fn colored(
    w: &mut World3D,
    parent: Option<NodeId>,
    mesh: MeshId,
    mat: MaterialId,
    m: Mat4,
    color: u32,
) -> NodeId {
    let id = w.add(parent, mesh, mat, m);
    w.node(id).tint = tint(color);
    // Keep terrain chunks and silhouettes in view through the whole circuit.
    // Only opt into a finite distance together with a gradual fade.
    id
}
/// Road reflections for the reflection switches `next` (2: wet road, 4: cars mirrored in it).
fn wet_reflections(w: &mut World3D, next: u8, reduced_fx: bool, lightweight: bool, divisor: u32, asphalt: MaterialId) {
    let wet = next & 2 != 0;
    let planar = wet && !reduced_fx && next & 4 != 0;
    w.screen_reflections = (wet && !lightweight).then(|| {
        if reduced_fx {
            ScreenReflections { steps: 12, distance: 12., ..Default::default() }
        } else {
            ScreenReflections::default()
        }
    });
    // Reflect selected cars at road level without moving sea mirror.
    w.set_planar_reflection(planar.then(|| PlanarReflection::new(0., divisor).unwrap()));
    w.material_mut(asphalt).planar_receiver = planar;
}

/// Mist and volumetric fog for a weather mix at `station`.
fn air_effects(w: &mut World3D, mix: weather::WeatherMix, station: f32, shafts: bool, air: u8, volume: bool, mobile_quality: bool) {
    let fog = mix.weight(Weather::Fog);
    w.atmosphere = mix.mist(station, shafts, air, volume);
    w.volumetric_fog = if volume {
        Weather::Fog.atmosphere(station, false, air).map(|m| {
            let mut v = weather::volume(station, m, mobile_quality);
            v.strength *= fog;
            v
        })
    } else { None };
}

/// Seconds a new time of day takes to fade in.
const DAY_FADE: f32 = 8.;

// Lower sprung body and hubs together for a wider tire contact patch.
const RIDE_DROP: f32 = 0.010;

fn scene(app: App) -> Build<SkiaWorld3D> {
    let mut w = World3D::new(Camera3D::perspective(57., 0.15, 850.));
    #[cfg(all(target_os = "android", feature = "coast-tuned"))]
    // SAFETY: dev/coast-shaders compiled these exact Vulkan sources with NDK
    // glslc and validated each module with spirv-val before packaging.
    unsafe {
        w.set_vulkan_shader_pack(include_bytes!("shared/coast.vkpack"));
    }
    let cube = w.mesh(Mesh3D::cuboid(1., 1., 1.));
    let billboard = w.mesh(quad());
    let mat = w.material(Material3D::default());
    let roadside = w.material(Material3D {
        scenery: true,
        reflected: true,
        ..Default::default()
    });
    let (paint, glass) = circuit::finish(&mut w);
    let lamp = w.material(Material3D {
        shading: Shading::Unlit,
        ..Default::default()
    });
    let mut sponsor = Material3D {
        fragment: Some(circuit::BRAND),
        color: Vec4::new(1.74, 1.74, 1.74, 1.),
        ..Default::default()
    };
    sponsor.textures.insert(
        "baseMap".into(),
        w.texture(Texture::decode(include_bytes!("sponsor.jpg"), false).unwrap()),
    );
    let sponsor = w.material(sponsor);
    let mirror = w.material(Material3D {
        shading: Shading::MetallicRoughness,
        metallic: 0.97,
        roughness: 0.115,
        reflectivity: 1.0,
        exposure: 0.76,
        ..Default::default()
    });
    let coupe = coupe::Coupe::new(&mut w, paint, glass, mat, lamp, sponsor, mirror, coupe::Detail::Player);

    let traffic = coupe::Coupe::new(&mut w, paint, glass, mat, lamp, sponsor, mirror, coupe::Detail::Traffic);
    let far = coupe::Coupe::new(&mut w, paint, glass, mat, lamp, sponsor, mirror, coupe::Detail::Far);
    let curb = circuit::grandstand(&mut w, cube, roadside);
    let sky = w.material(Material3D {
        fragment: Some(concat!(
            coast_stage!("atmosphere.glsl", "sky"),
            "\n",
            include_str!("shared/types.glsl"),
            "\n",
            include_str!("shared/morning.sksl"),
            "\n//!include world/atmosphere.glsl\n",
            include_str!("sky.frag")
        )),
        order: 90,
        double_sided: true,
        depth_write: false,
        ..Default::default()
    });
    let sky_id = w.add(None, cube, sky, Mat4::IDENTITY);
    w.node(sky_id).casts_shadow = false;
    w.mirror_y = Some(-4.5);
    let ripples = w.texture(Texture::rgba(256, 256, landscape::water_normals(), true));
    let mut sea = Material3D {
        order: 80,
        fragment: Some(concat!(
            coast_stage!("atmosphere.glsl", "sky"),
            "\n",
            include_str!("shared/types.glsl"),
            "\n",
            include_str!("shared/morning.sksl"),
            "\n//!include world/atmosphere.glsl\n",
            include_str!("sea.frag")
        )),
        ..Default::default()
    };
    sea.textures.insert("waveMap".into(), ripples);
    let sea = w.material(sea);
    app.weather.get().light(&mut w, app.time_of_day.get().light(app.air), [sky, sea]);
    for id in [sky, sea, coupe.tire, traffic.tire] {
        w.material_mut(id)
            .uniforms
            .insert("sunPower".into(), Uniform::Float(SUN_POWER));
    }
    let ocean = w.add(None, cube, sea, tr(v(-45., -5., 350.), v(2600., 1., 2600.)));
    w.node(ocean).casts_shadow = false;
    let asphalt = w.texture(Texture::rgba(512, 512, tex(512, landscape::asphalt), true));
    let ao = w.texture(Texture::rgba(
        64,
        64,
        tex(64, |x, _| {
            let b = if !(4..=59).contains(&x) { 130 } else { 245 };
            [b, b, b, 255]
        }),
        true,
    ));
    let mut m = Material3D::default();
    m.shading = Shading::MetallicRoughness;
    // Vulkan splits sampler bindings after declarations and requires callees
    // before callers. Compose once and retain stable program source.
    static ROAD_SHADER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    m.fragment = Some(ROAD_SHADER.get_or_init(|| concat!(
        "#version 330 core\n",
        coast_stage!("headlights.glsl", "beam"),
        "\n", include_str!("shared/types.glsl"),
        include_str!("shared/ripple.sksl"),
        include_str!("shared/ripple.glsl"),
        lit_stage!()
    ).replacen("void main(){", concat!(include_str!("shared/snow_decal.glsl"), "\nvoid main(){"), 1)));
    m.roughness = 0.84;
    m.shadow_ambient = 0.48;
    m.reflectivity = 0.18;
    for (name, bytes) in [
        (
            "detailMap",
            include_bytes!("asphalt_05_diff.jpg").as_slice(),
        ),
        (
            "normalMap",
            include_bytes!("asphalt_05_nor_gl.jpg").as_slice(),
        ),
    ] {
        m.textures.insert(
            name.into(),
            w.texture(Texture::decode(bytes, true).expect("Asphalt JPEG")),
        );
    }
    // Three repeats across 12 m. Detail gain and bias normalize scanned aggregate.
    m.uniforms.insert(
        "detailParams".into(),
        Uniform::Vec4(Vec4::new(3., ROAD_TILE / 4., 5.1, -0.45)),
    );
    m.textures
        .insert("wearMap".into(), w.texture(landscape::wear()));
    m.uniforms
        .insert("wearRepeat".into(), Uniform::Vec2([1., ROAD_TILE / LAP]));
    m.textures.insert("baseMap".into(), asphalt);
    m.textures.insert("aoMap".into(), ao);
    let asphalt_mat = w.material(m);
    if option_env!("COAST_BENCH") == Some("1") {
        eprintln!("CoastMats road {asphalt_mat:?} roadside {roadside:?} mat {mat:?} sky {sky:?} sea {sea:?} paint {paint:?} glass {glass:?} lamp {lamp:?} sponsor {sponsor:?} mirror {mirror:?}");
    }
    // Bench probes: one group drawn with the flat surface shader.
    for (group, ids) in [("flatroad", vec![asphalt_mat]), ("flatsky", vec![sky, sea]), ("flatcars", vec![paint, glass, lamp, sponsor, mirror])] {
        if probe_has(group) {
            for id in ids { w.material_mut(id).flat = true; }
        }
    }
    for (x, width, y, color, material) in [
        (0., 12., 0., 0xffffff, asphalt_mat),
        (0., 15., -0.08, 0xc8ae8a, mat),
        (0., 16., -0.19, 0x49575d, mat),
    ] {
        let strip = w.mesh(ribbon(x, width, y));
        let id = colored(&mut w, None, strip, material, Mat4::IDENTITY, color);
        w.node(id).casts_shadow = false;
    }
    circuit::braking_zones(&mut w);
    let mut detail = graphics::Scenery::default();
    let grove = landscape::build(&mut w, &mut detail);
    if app.woodland { woodland::build(&mut w, &mut detail, &grove); }
    let interior = tunnel::build(
        &mut w,
        &[
            asphalt_mat,
            curb,
            paint,
            glass,
            mat,
            roadside,
            sponsor,
            mirror,
            coupe.tire,
            traffic.tire,
        ],
        [paint, glass, mirror],
        [coupe.tire, traffic.tire],
    );
    // Isotropic texels on asphalt. A square texture compressed to 32 by
    // 2 checks made mip selection blur transverse edges at grazing angles.
    let mut finish = Material3D::default();
    let checks = (0..512 * 32).flat_map(|i| {
        let c = if (i % 512 / 16 + i / (512 * 16)) % 2 == 0 { 231 } else { 6 };
        [c,c,c,255]
    }).collect();
    finish.textures.insert("baseMap".into(), w.texture(Texture::rgba(512,32,checks,false)));
    let finish = w.material(finish);
    let line = w.add(
        None,
        billboard,
        finish,
        Mat4::from_scale_rotation_translation(
            v(11.8, 0.74, 1.),
            Quat::from_rotation_y(heading(START_LINE)) * Quat::from_rotation_x(-FRAC_PI_2),
            point(START_LINE, 0., 0.004),
        ),
    );
    w.node(line).casts_shadow = false;
    // Separate paint geometry leaves aggregate density and road UVs unchanged.
    let mut stripe = |s: f32, x: f32, width: f32, length: f32| {
        let id = colored(
            &mut w,
            None,
            billboard,
            mat,
            Mat4::from_scale_rotation_translation(
                v(width, length, 1.),
                Quat::from_rotation_y(heading(s)) * Quat::from_rotation_x(-FRAC_PI_2),
                point(s, x, 0.008),
            ),
            0xe8e9e0,
        );
        w.node(id).casts_shadow = false;
    };
    for s in [-STRIPE_OFFSET, STRIPE_OFFSET] {
        stripe(START_LINE + s, 0., 11.85, 0.16);
    }
    for i in 0..GRID {
        let (s, x) = drive::grid_slot(i);
        let s = s + drive::GRID_ORIGIN;
        let front = s + GRID_FRONT;
        stripe(front, x, 2.83, 0.16);
        for k in [-1., 1.] {
            stripe(front - 0.76, x + k * 1.34, 0.15, 1.56);
            stripe(s - 2.38, x + k * 1.34, 0.15, 0.84);
        }
    }
    let flag_mat = Material3D {
        scenery: true,
        reflected: true,
        vertex: Some(include_str!("flag.vert")),
        fragment: Some(concat!(
            "#version 330 core\n",
            include_str!("shared/types.glsl"),
            include_str!("shared/cloth.sksl"),
            include_str!("flag.frag"),
        )),
        double_sided: true,
        ..Default::default()
    };
    let flag_mat = w.material(flag_mat);
    w.material_mut(flag_mat)
        .uniforms
        .insert("sunPower".into(), Uniform::Float(SUN_POWER));
    let flag = w.mesh(landscape::fabric());
    let (post, steel) = circuit::rail_post(&mut w, mirror);
    let guard_pipe = w.mesh(circuit::guard_pipe());
    let plain_post = w.mesh(Mesh3D::cuboid(0.21, 1.12, 0.18));
    detail.post_lod = Some((plain_post, roadside));
    detail.post_steel = Some(steel);
    let mesh = w.geometry(plain_post);
    mesh.edit(0..mesh.vertices().len(), |vertices| {
        for v in vertices { v.position[1] += 0.43; }
    });

    gantry::build(&mut w, steel);
    crossing::build(&mut w, cube, steel);
    for i in 0..(LAP as usize / 2) {
        let d = i as f32 * 2.;

        for k in [-1., 1.] {
            let bridge = crossing::span(d);
            let p = point(d, k * 6.65, 0.);
            let delta = point(d + 2., k * 6.65, 0.) - p;
            let beam = |y: f32, x: f32, h: f32| {
                Mat4::from_scale_rotation_translation(
                    v(x, h, delta.length() + 0.035),
                    Quat::from_rotation_y((-delta.x).atan2(-delta.z)) * Quat::from_rotation_x((delta.y / delta.length()).asin()),
                    p + delta * 0.5 + Vec3::Y * y,
                )
            };
            // Static: merged per stretch (merge.rs), like every node of this loop but the flags.
            let mut fixed = |mesh, mat, model, color| detail.merge.add(mesh, mat, model, color, true);
            fixed(
                cube,
                if bridge { steel } else { roadside },
                beam(0.52, 0.18, if bridge { 0.17 } else { 0.48 }),
                if bridge { 0x48515b } else if i % 4 < 2 { 0xf05536 } else { 0xfff4cd },
            );
            fixed(
                guard_pipe,
                steel,
                beam(if bridge { 0.39 } else { 0.93 }, 0.105, 0.105),
                if bridge { 0x687587 } else { 0xd3e1de },
            );
            // Continuous toe below panels. Overlap coping and subdeck on
            // both grades. Align to same chord as rail above each segment.
            fixed(cube, roadside, beam(0.11, 0.22, 0.44), 0x716f69);
            if bridge {
                fixed(cube,steel,beam(0.61,0.19,0.035),0x9d9d98);
            }
            if bridge && i % 4 == 0 {
                fixed(cube,lamp,tr(p + Vec3::Y * 0.78, v(0.08,0.09,0.075)),if k>0. {0xff3720} else {0xffdfab});
            }
            // Far version of the same stretch (graphics::FURNITURE): each colour run of boards
            // and rail in one piece, the pipe as a box, the toe over four segments.
            let long = |n: f32, y: f32, x: f32, h: f32| {
                let delta = point(d + 2. * n, k * 6.65, 0.) - p;
                Mat4::from_scale_rotation_translation(
                    v(x, h, delta.length() + 0.035),
                    Quat::from_rotation_y((-delta.x).atan2(-delta.z)) * Quat::from_rotation_x((delta.y / delta.length()).asin()),
                    p + delta * 0.5 + Vec3::Y * y,
                )
            };
            let far = &mut detail.far_merge;
            if i % 2 == 0 {
                far.add(cube, if bridge { steel } else { roadside }, long(2., 0.52, 0.18, if bridge { 0.17 } else { 0.48 }),
                    if bridge { 0x48515b } else if i % 4 < 2 { 0xf05536 } else { 0xfff4cd }, true);
                far.add(cube, steel, long(2., if bridge { 0.39 } else { 0.93 }, 0.105, 0.105),
                    if bridge { 0x687587 } else { 0xd3e1de }, true);
                if bridge {
                    far.add(cube, steel, long(2., 0.61, 0.19, 0.035), 0x9d9d98, true);
                }
            }
            if i % 4 == 0 {
                far.add(cube, roadside, long(4., 0.11, 0.22, 0.44), 0x716f69, true);
            }
            if bridge && i % 4 == 0 {
                far.add(cube, lamp, tr(p + Vec3::Y * 0.78, v(0.08, 0.09, 0.075)), if k > 0. { 0xff3720 } else { 0xffdfab }, true);
            }
            // Posts stay instanced nodes: one draw, and Low's plain far version per post.
            let support = colored(&mut w, None, post, steel,
                Mat4::from_rotation_translation(Quat::from_rotation_y(heading(d)), p), 0x667481);
            detail.posts.push(support);
            if i % 3 == 0 && !crossing::span(d) && !(tunnel::ENTRY..tunnel::EXIT).contains(&d) {
                let depth = p.y + 8.;
                detail.merge.add(cube, roadside, tr(p - Vec3::Y * (0.5 * depth), v(0.6, depth, 0.66)), 0x566176, true);
                detail.far_merge.add(cube, roadside, tr(p - Vec3::Y * (0.5 * depth), v(0.6, depth, 0.66)), 0x566176, true);
            }
            if i % 24 == 0 && (!bridge || (d - crossing::MID).abs() > 124.)
                && !(tunnel::ENTRY - 12.0..tunnel::EXIT + 12.).contains(&d)
                && (i / 24) % 2 == (k > 0.) as usize
            {
                let pole = colored(
                    &mut w,
                    None,
                    cube,
                    roadside,
                    tr(p + Vec3::Y * 2.45, v(0.078, 4.95, 0.078)),
                    0xd1e3ed,
                );
                let id = colored(
                    &mut w,
                    None,
                    flag,
                    flag_mat,
                    Mat4::from_scale_rotation_translation(
                        v(2.24, 1.29, 1.),
                        wind_rotation(),
                        p + v(0., 4.17, 0.),
                    ),
                    [0xf02229, 0x0b4baa, 0xffb405, 0x008d87][(i / 24) % 4],
                );
                w.node(id).data = Vec4::new(wind_phase(p), 0.89, 0.87, 0.78);
                for part in [pole, id] {
                    w.node(part).fade_start = 112.;
                    w.node(part).max_distance = 240.;
                }
            }
        }
    }
    let wing_materials = [paint, mat].map(|id| {
        let mut m = w.material_mut(id).clone();
        m.vertex = Some(include_str!("wing.vert"));
        w.material(m)
    });
    // Capture belongs to player. Rivals retain original environment.
    let player_body = w.material_mut(paint).clone();
    let player_paint = w.material(player_body);
    // Preserve original near models for every preset. Only distant rival meshes vary.
    let cars: Vec<_> = (0..GRID).map(|i| {
        let color = PAINTS[i % PAINTS.len()].1;
        let model = if i < 4 { &coupe } else { &traffic };
        model.spawn(&mut w,color,i % 4,wing_materials,
            (i == 0).then_some(player_paint), (i != 0).then_some(&far))
    }).collect();
    let halos = cars.iter().map(|car| lamps::rear(&mut w, car.id)).collect();
    let harbor = harbor::Harbor::new(&mut w, flag, flag_mat);
    detail.far.extend(harbor.far.iter().copied());
    detail.finish(&mut w);
    animate(w, app, cars, sky_id, [sky, sea], asphalt_mat, [paint, player_paint], halos, harbor, detail, interior)
}

// Both shader paths use lacquer to adjust road lighting and broad reflections.
// Keep tunnel emitters active but never stack old tint over physical coat.
fn paint_finish(material: &mut Material3D, legacy: bool) {
    material.set_clearcoat((!legacy).then_some((0.85, 0.12)));
    // Clear coat adds its own environment lobe. Retain red under bright sky.
    material.reflectivity = if legacy { 0.82 } else { 0.42 };
    material.uniforms.insert("lacquer".into(), Uniform::Float(if legacy { 1. } else { 0. }));
}

fn animate(
    mut w: World3D,
    app: App,
    cars: Vec<coupe::Car>,
    sky: NodeId,
    skies: [MaterialId; 2],
    asphalt: MaterialId,
    paints: [MaterialId; 2],
    halos: Vec<[NodeId; 2]>,
    harbor: harbor::Harbor,
    detail: graphics::Scenery,
    interior: [NodeId; 2],
) -> Build<SkiaWorld3D> {
    if !app.skip_object_motion {
        for rival in cars.iter().skip(1) {
            w.set_object_motion(rival.id, true);
        }
    }
    let mut last_view = None;
    let mut lamps = lamps::Lamps::new(&mut w, harbor.roots());
    let mobile = mobile_profile();
    let adaptive = if mobile { Quality3D::Mobile } else { Quality3D::Desktop };
    // Keep fixed-resolution capture runs comparable across builds.
    app.adaptive.set(app.paint_view.get() == 0 && (mobile || std::env::var_os("COAST_TEST").is_none()));
    let mut legacy = app.legacy_paint.get();
    for paint in paints { paint_finish(w.material_mut(paint), legacy); }
    let mut weather = app.weather.get();
    let mut blend = weather::WeatherMix::new(weather);
    let mut source = blend;
    let mut transition = 4f32;
    let mut abs_tail = 0f32;
    let mut audio_queue = 0f32;
    let mut clock = app.time_of_day.get();
    let mut air = clock.light(app.air);
    let mut sky_job: Option<std::sync::mpsc::Receiver<[Vec<[f32; 3]>; 6]>> = None;
    // The weather and time on screen. A new choice shows once its state is prepared
    // (World3D::prepare_state); the old one stays meanwhile.
    let mut shown = (weather, clock);
    // Shadow taps shown, the step being prepared, the step the slider is on, frames it rested there.
    let first_taps = graphics::SHADOW_TAPS[app.shadows.get()];
    let mut taps: (u8, Option<(u8, PreparedState)>, u8, u32) = (first_taps, None, first_taps, 0);
    let mut day_fade: Option<(daylight::DayLight, f32)> = None;
    let mut pending: Option<((Weather, TimeOfDay), Vec<PreparedState>, std::time::Instant)> = None;
    let mut reflections = 0;
    let road = w.material_mut(asphalt);
    let shoulder = road.textures["aoMap"];
    let original = (road.textures["baseMap"], road.textures["wearMap"], road.uniforms["detailParams"].clone());
    let mut winter_maps = None;
    let mut snow_road = false;
    let mut graphics = None;
    let mut settling_frames = 0u8;
    let mut previous_scale = None;
    #[cfg(target_os = "emscripten")]
    let mut reported_size = {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        (unsafe { emscripten_run_script_int(c"typeof globalThis.coastSceneSize === 'function' ? 1 : 0".as_ptr()) } != 0)
            .then_some((0, 0))
    };
    let mut quality = app.graphics.get().quality(adaptive, app.adaptive.get());
    app.graphics.get().configure(&mut w, quality);
    let aa = aa_mode();
    apply_aa(&mut w, &aa);
    eprintln!("Coast antialiasing {aa:?}: msaa {} ({}), smaa {}", w.msaa, w.msaa_samples, w.smaa);
    let embers = sparks::Sparks::nodes(&mut w);
    let mut afterfire = sparks::Afterfire::default();
    let contacts = tunnel::contact_shadows(&mut w);
    let shafts = tunnel::shafts(&mut w);
    let beams = shafts;
    let mut snow = None;
    // Rain (every density) and spray are made while loading, hidden: making them at the first
    // wet or rainy frame cost that frame up to 50 ms on the phone.
    let mut rain: [Option<weather::Rain>; 3] = std::array::from_fn(|i| {
        let layer = weather::Rain::new(&mut w, mobile, [320, 500, if mobile { 800 } else { 1560 }][i]);
        layer.hide(&mut w);
        Some(layer)
    });
    let mut spray = spray::Spray::default();
    spray.prepare(&mut w);
    let mut deposits = [weather::Deposit::default(); GRID];
    let mut last_speed = [None::<f32>; GRID];
    let mut braking_time = [0f32; GRID];
    let mut was_manual = false;
    let mut suspension = [suspension::Ride::default(); GRID];
    let mut motors: Vec<f32> = (0..GRID).map(|i| i as f32 * 2.41).collect();
    let mut travel = vec![(None::<Vec3>, 0f32); GRID];
    let mut t = 0f32;
    let mut race = drive::Drive::standing_start(&app.controls);
    // Finish fixture uses real crossing, result timer and subsequent redraw.
    if let view @ 58..=60 = app.paint_view.get() {
        app.paint_view.set(0);
        let place = match view { 59 => 1, 60 => GRID, _ => 3 };
        race.prepare_finish(&app.controls, place);
    }
    // Use separate pose on bridge so orbit never intersects barriers or traffic.
    let mut display = drive::Drive::default();
    display.progress = (crossing::MID - 20.) as f64;
    display.yaw = heading(crossing::MID - 20.);
    display.speed = 0.;
    display.load = 0.;
    for (i, rival) in display.traffic.iter_mut().enumerate() {
        rival.s = 300. + 12. * i as f64;
        rival.speed = 0.;
    }
    let mut last_color = None;
    let mut last_draw = None;
    let mut last_mark = None;
    let mut grid_visible = !cfg!(target_os = "emscripten");
    let mut pass_frame = 0;
    let mut pace = 0f32;
    let mut motor_gain = 1f32;
    let mut zoom = 1f32;

    let mut frame = 0;
    let mut intervals = vec![];
    let mut costs = vec![];
    // Optional fixed route for like-for-like backend measurements on Android.
    // On a computer only with `COAST_PC_BENCH` too (pictures at fixed places).
    let bench = option_env!("COAST_BENCH") == Some("1")
        && (cfg!(target_os = "android") || std::env::var_os("COAST_PC_BENCH").is_some());
    if bench {
        drawnui_add3d::set_log_enabled(true);
    }
    let mut frame_mark = std::time::Instant::now();
    #[cfg(target_os = "ios")]
    let mut live = (0u32, 0f32, 0f32, std::time::Instant::now());
    let mut shot_hold = 0u32;
    let mut shot_name = 0u32;
    // Probe "occl" (computer, COAST_CAPTURE): at fixed route moments, which drawn nodes change
    // the picture. Each 16 m cluster of one material hidden for one frame and pictured.
    let mut occl_held = 0u32;
    let mut hide_lists: Option<Vec<(u32, Vec<NodeId>)>> = None;
    let mut hide_now: Option<usize> = None;
    let mut occl: Option<(u32, usize, Vec<Vec<NodeId>>)> = None;
    // Test builds: frame times of the last 10 s for the panel, its text made once a second.
    let mut panel_times = std::collections::VecDeque::<(std::time::Instant, f32)>::new();
    let mut panel_mark = std::time::Instant::now();
    let mut panel_preset = None;
    let mut panel_sizes: Vec<(i32, i32)> = Vec::new();
    let test = std::env::var_os("COAST_TEST").is_some();
    let path = std::env::var_os("COAST_CAPTURE").map(std::path::PathBuf::from);
    #[cfg(any(target_os="android",target_os="ios"))]
    let loading = app.loading.clone();
    let step = move |w: &mut World3D, dt: f32| {
        frame += 1;
        let preset = app.graphics.get();
        // Independent of the graphics level: its changes keep the chosen softness. A new step is
        // prepared once the slider rests on it (8 frames); the shown one draws until it is ready.
        let picked = graphics::SHADOW_TAPS[app.shadows.get()];
        if picked != taps.0 {
            match &taps.1 {
                Some((step, _)) if *step == picked => {}
                _ if taps.2 != picked => taps = (taps.0, None, picked, 0),
                _ => {
                    taps.3 += 1;
                    if taps.3 >= 8 {
                        eprintln!("CoastTaps frame {frame} {picked} asked");
                        taps.1 = Some((picked, w.prepare_state(|c| c.shadow_samples = Some(picked))));
                    }
                }
            }
            if let Some((step, state)) = &taps.1 {
                if w.is_state_ready(state) {
                    eprintln!("CoastTaps frame {frame} {step} shown");
                    taps = (*step, None, *step, 0);
                }
            }
        } else if taps.1.is_some() {
            taps = (taps.0, None, picked, 0);
        }
        w.shadow_samples = Some(taps.0);
        let first_frame = graphics.is_none();
        let changed = graphics != Some(preset);
        let lightweight = preset == Graphics::Low;
        let reduced_fx = lightweight || (mobile && preset == Graphics::Medium);
        if changed {
            detail.apply(w, preset);
            w.mirror_y = (!reduced_fx).then_some(-4.5);
            for car in &cars { car.set_detail(w, preset); }
            graphics = Some(preset);
            w.reset_motion_history();
        }
        if legacy != app.legacy_paint.get() {
            legacy = app.legacy_paint.get();
            for paint in paints { paint_finish(w.material_mut(paint), legacy); }
        }
        if weather != shown.0 {
            source = blend;
            transition = 0.;
            weather = shown.0;
        }
        let fading = transition < 4.;
        if fading {
            transition = (transition + dt.clamp(0., 0.1)).min(4.);
            blend = source.toward(weather, transition);
        }
        let snow_amount = blend.weight(Weather::Snow);
        let rainfall = blend.weight(Weather::Rain);
        let fog = blend.weight(Weather::Fog);
        let water = (blend.weight(Weather::Wet) + rainfall).min(1.);
        if fading || day_fade.is_some() || clock != shown.1 || (clock == TimeOfDay::Local && frame % 60 == 0) {
            if clock != shown.1 {
                // A new time fades in over DAY_FADE seconds from what is on screen now.
                day_fade = Some((daylight::DayLight::read(w, skies), 0.));
            }
            clock = shown.1;
            let next = clock.light(app.air);
            weather.lighting(w, next, skies, blend);
            if let Some((from, progress)) = &mut day_fade {
                *progress = (*progress + dt.clamp(0., 0.1) / DAY_FADE).min(1.);
                from.mix_into(w, skies, *progress);
                if *progress >= 1. {
                    day_fade = None;
                }
            }
            // Rebuild expensive environment only once per completed transition: during a weather
            // fade the time's cube waits for the fade's end (one swap, the newest state).
            if (air != next && !fading) || (fading && transition >= 4.) {
                // Made on a worker; the old cube stays until the new one is complete. A newer
                // request replaces an older one still running (its result is dropped).
                let (tx, rx) = std::sync::mpsc::channel();
                let (sun, mode) = (w.sun_direction, weather);
                std::thread::Builder::new()
                    .name("coast-sky".into())
                    .spawn(move || { let _ = tx.send(circuit::environment_faces(sun, mode, next)); })
                    .ok();
                sky_job = Some(rx);
            }
            air = next;
        }
        // During a time fade the new sky swaps in halfway.
        let swap = day_fade.as_ref().is_none_or(|(_, progress)| *progress >= 0.5);
        if let Some(faces) = sky_job.as_ref().filter(|_| swap).and_then(|rx| rx.try_recv().ok()) {
            sky_job = None;
            let t = std::time::Instant::now();
            w.environment_hdr(256, faces);
            eprintln!("CoastSwitch frame {frame} sky cube handed over in {:.1} ms", t.elapsed().as_secs_f32() * 1000.);
        }
        if snow_amount > 0. && winter_maps.is_none() {
            winter_maps = Some((w.texture(Texture::rgba(256, 256, tex(256, landscape::packed_snow), true)),
                                w.texture(landscape::snow_cover())));
        }
        if snow_road != (snow_amount >= 1.) {
            snow_road = snow_amount >= 1.;
            let (base, wear, detail) = if snow_road {
                let (base, wear) = winter_maps.unwrap();
                (base, wear, Uniform::Vec4(Vec4::new(3., ROAD_TILE / 4., 1.55, 0.57)))
            } else {
                original.clone()
            };
            let road = w.material_mut(asphalt);
            road.textures.insert("baseMap".into(), base);
            road.textures.insert("wearMap".into(), wear);
            road.uniforms.insert("detailParams".into(), detail);
        }
        let road = w.material_mut(asphalt);
        if snow_amount > 0. && !snow_road {
            // Tunnel lightField occupies slot 6. Approximate shoulder shade
            // analytically while using AO slot for snow coverage.
            road.textures.remove("aoMap");
            road.textures.insert("decalMap".into(), winter_maps.unwrap().1);
        } else {
            road.textures.remove("decalMap");
            road.textures.insert("aoMap".into(), shoulder);
        }
        road.reflectivity = 0.18 * (1. - snow_amount);
        road.roughness = 0.84 + 0.14 * snow_amount;
        road.uniforms.insert("snowBlend".into(), Uniform::Float(snow_amount));
        road.uniforms.insert("rainFilm".into(), Uniform::Float(rainfall));
        let next = (app.reflections.get() & !2) | if water > 0. { 2 } else { 0 };
        if changed || reflections != next {
            if first_frame || (next ^ reflections) & 1 != 0 {
                let enabled = next & 1 != 0;
                w.material_mut(paints[1]).set_probe_strength(if enabled { 0.85 } else { 0. });
                w.set_reflection_probe(enabled.then(|| {
                    let mut probe = ReflectionProbe::new(Vec3::ZERO, 12., 64, 2).unwrap();
                    for car in cars.iter().skip(1) { probe.include(car.id); }
                    probe
                }));
            }
            if changed || (next ^ reflections) & 6 != 0 {
                wet_reflections(w, next, reduced_fx, lightweight, app.planar_divisor, asphalt);
            }
            reflections = next;
        }
        if changed || fading || first_frame {
            w.material_mut(asphalt).set_wetness((water > 0.).then_some((0.93 * water, 0.16, 0.50, 0.93)));
        }
        {
            let stats = w.stats.get();
            let size = (stats.width, stats.height);
            app.scene_size.set(size);
            if hud::PANEL {
                let now = std::time::Instant::now();
                // A new preset starts the 10 s window again and shows at once.
                if panel_preset.replace(preset) != Some(preset) {
                    panel_times.clear();
                    panel_mark = now - std::time::Duration::from_secs(1);
                }
                if size.0 > 0 && panel_sizes.last() != Some(&size) {
                    panel_sizes.push(size);
                    if panel_sizes.len() > 4 { panel_sizes.remove(0); }
                }
                let last = panel_times.back().map_or(now, |t| t.0);
                panel_times.push_back((now, now.duration_since(last).as_secs_f32() * 1000.));
                while panel_times.front().is_some_and(|t| now.duration_since(t.0).as_secs_f32() > 10.) {
                    panel_times.pop_front();
                }
                if now.duration_since(panel_mark).as_secs_f32() >= 1. {
                    panel_mark = now;
                    let span = now.duration_since(panel_times[0].0).as_secs_f32().max(0.001);
                    let second = panel_times.iter().filter(|t| now.duration_since(t.0).as_secs_f32() <= 1.).count();
                    let longest = panel_times.iter().skip(1).map(|t| t.1).fold(0., f32::max);
                    let smoothing = if w.smaa { "SMAA".to_string() } else if w.msaa { format!("MSAA {}x", w.msaa_samples) } else { "no AA".to_string() };
                    let mode = if w.resolution.target_ms.is_some() { "auto" } else { "fixed" };
                    let history = panel_sizes.iter().map(|s| format!("{}x{}", s.0, s.1)).collect::<Vec<_>>().join(" > ");
                    *app.panel.borrow_mut() = (vec![
                        format!("{}  {smoothing}  {mode} {:.0} %", preset.label().to_uppercase(), w.resolution.scale * 100.),
                        format!("{}, {}", app.weather.get().label(), app.time_of_day.get().label()),
                        format!("FPS {second}  10 s {:.1}", (panel_times.len() - 1) as f32 / span),
                        format!("Longest {longest:.0} ms"),
                        String::new(),
                        format!("Triangles {}k  objects {}", stats.triangles / 1000, stats.visible),
                        format!("Draws {}  shadow {}", stats.batches, stats.shadow_batches),
                        format!("CPU {:.1} ms", stats.cpu_ms),
                        format!("Far versions {}  small shaders {}", if graphics::far_versions(preset) { "on" } else { "off" },
                            if w.specialized_shaders && cfg!(target_os = "android") { "on" } else { "off" }),
                        format!("Last 3D sizes {history}"),
                    ], size);
                }
            }
            // Stats describe the last completed frame, not the incoming preset.
            #[cfg(target_os = "emscripten")]
            if let Some(last) = &mut reported_size {
                if changed {
                    *last = (0, 0);
                } else if size != *last && size.0 > 0 && size.1 > 0 {
                    unsafe extern "C" {
                        fn emscripten_run_script(code: *const std::ffi::c_char);
                    }
                    let js = std::ffi::CString::new(format!(
                        "globalThis.coastSceneSize({},{},{})", preset as usize, size.0, size.1
                    )).unwrap();
                    unsafe { emscripten_run_script(js.as_ptr()); }
                    *last = size;
                }
            }
        }
        let dt = if bench {
            let s = w.stats.get();
            let now = std::time::Instant::now();
            let elapsed = now.duration_since(frame_mark).as_secs_f32() * 1000.;
            frame_mark = now;
            if frame % 30 == 1 {
                eprintln!("CoastBench {} {s:?}", frame);
            }
            if frame > 1 {
                eprintln!("CoastSample {} {:.3} {:.3}", frame, elapsed, s.cpu_ms);
            }
            app.adaptive.set(frame <= 210 || frame > 300);
            // Probe "drive": the weather and the time change on the way (dry midday, rain at 250,
            // night at 500, dry at 750; the tunnel follows near 1016).
            // Probes "rain" / "night": that weather or time held for the whole run (from frame 2).
            if frame == 2 && probe_has("rain") {
                app.weather.set(Weather::Rain);
                app.reflections.set(app.reflections.get() | 2);
            }
            if frame == 2 && probe_has("night") {
                app.time_of_day.set(TimeOfDay::Night);
            }
            if probe_has("drive") {
                let set_weather = |mode: Weather| {
                    app.weather.set(mode);
                    let wet = matches!(mode, Weather::Wet | Weather::Rain);
                    app.reflections.set((app.reflections.get() & !2) | ((wet as u8) << 1));
                };
                match frame {
                    250 => set_weather(Weather::Rain),
                    500 => app.time_of_day.set(TimeOfDay::Night),
                    750 => set_weather(Weather::Dry),
                    _ => {}
                }
            }
            // Probe "dusk": midday to sundown, then night (the sky's blend, for a clip).
            if probe_has("dusk") {
                match frame {
                    250 => app.time_of_day.set(TimeOfDay::Sundown),
                    700 => app.time_of_day.set(TimeOfDay::Night),
                    _ => {}
                }
            }
            // Probe "switch": day to wet, then to night; back to dry day; then rain, night, dry
            // (prepare_state proof; the first change is the app's first Dry to Wet).
            if probe_has("switch") {
                let set_weather = |mode: Weather| {
                    app.weather.set(mode);
                    let wet = matches!(mode, Weather::Wet | Weather::Rain);
                    app.reflections.set((app.reflections.get() & !2) | ((wet as u8) << 1));
                };
                match frame {
                    250 => set_weather(Weather::Wet),
                    850 => set_weather(Weather::Rain),
                    // The Shadow softness slider dragged across steps, resting on 16 taps.
                    1290 => app.shadows.set(0),
                    1292 => app.shadows.set(1),
                    1294 => app.shadows.set(3),
                    450 | 1050 => app.time_of_day.set(TimeOfDay::Night),
                    650 | 1250 => {
                        set_weather(Weather::Dry);
                        app.time_of_day.set(TimeOfDay::Midday);
                    }
                    _ => {}
                }
            }
            // The same moment of the route in every run, held for pictures.
            if frame == if probe_has("switch") { 1450 } else { 1300 } && cfg!(target_os = "android") && !probe_has("shots") {
                app.pause.set(true);
                eprintln!("CoastBench paused at frame {frame}");
            }
            // A bench run ends by itself 10 s after its pause (no phone left running hot on a lost cable).
            if bench && cfg!(target_os = "android") && !probe_has("shots")
                && frame == if probe_has("switch") { 1450 } else { 1300 } + 300 {
                eprintln!("CoastBench closed at frame {frame}");
                std::process::exit(0);
            }
            if frame == 275 || frame == 850 {
                w.dump_draws.set(true);
                eprintln!("CoastDump frame {frame} {s:?}");
            }
            // Probe "hide": frames 800-950 with the nodes the occlusion count found adding no pixel
            // hidden, from /sdcard/Android/data/<app>/files/hide.txt (lines "<moment> id,id,..."),
            // each moment's list from halfway to the previous moment to halfway to the next.
            if probe_has("hide") && (800..=951).contains(&frame) {
                let lists = hide_lists.get_or_insert_with(|| {
                    let text = std::fs::read_to_string("/sdcard/Android/data/net.drawnui.coast/files/hide.txt")
                        .or_else(|_| std::fs::read_to_string("C:/t/alpha1b-checks/try4/hide.txt")).unwrap_or_default();
                    let lists: Vec<(u32, Vec<NodeId>)> = text.lines().filter_map(|l| {
                        let (t, ids) = l.split_once(' ')?;
                        Some((t.parse().ok()?, ids.split(',').filter_map(|i| w.measurement_node(i.parse().ok()?)).collect()))
                    }).collect();
                    eprintln!("CoastHide lists {:?}", lists.iter().map(|(t, l)| (*t, l.len())).collect::<Vec<_>>());
                    lists
                });
                let want = if frame > 950 { None } else {
                    lists.iter().enumerate().min_by_key(|(_, (t, _))| t.abs_diff(frame)).map(|(i, _)| i)
                };
                if want != hide_now {
                    if let Some(i) = hide_now { for &n in &lists[i].1 { w.node(n).visible = true; } }
                    if let Some(i) = want { for &n in &lists[i].1 { w.node(n).visible = false; } }
                    hide_now = want;
                }
                if [811, 850, 871, 900].contains(&frame) {
                    w.dump_draws.set(true);
                }
            }
            if probe_has("occl") && let Some(p) = path.as_ref() {
                const MOMENTS: [u32; 4] = [811, 850, 871, 900];
                let name = |t: u32, what: &str| p.with_file_name(format!("occl-{t}-{what}.jpg"));
                match &mut occl {
                    None => if MOMENTS.contains(&(frame - occl_held)) {
                        app.pause.set(true);
                        w.dump_draws.set(true);
                        occl = Some((frame - occl_held, 0, Vec::new()));
                    },
                    Some((t, step, clusters)) => {
                        let t = *t;
                        *step += 1;
                        occl_held += 1;
                        if *step == 1 {
                            let drawn = w.drawn_nodes.borrow().clone();
                            let mut groups: std::collections::BTreeMap<(MaterialId, i32, i32), Vec<NodeId>> = Default::default();
                            let mut list = String::new();
                            for (i, &(node, mesh, mat, tris, dist, at)) in drawn.iter().enumerate() {
                                let key = (mat, (at.x / 16.).floor() as i32, (at.z / 16.).floor() as i32);
                                let g = groups.entry(key).or_default();
                                if !g.contains(&node) { g.push(node); }
                                list += &format!("{i} {:?} {:?} {:?} {tris} {dist:.0} {:.0} {:.0} {:.0} {:?} {:?}\n", node, mesh, mat, at.x, at.y, at.z, key.1, key.2);
                            }
                            *clusters = groups.into_values().collect();
                            let mut index = String::new();
                            for (c, nodes) in clusters.iter().enumerate() {
                                index += &format!("{c} {}\n", nodes.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(","));
                            }
                            std::fs::write(p.with_file_name(format!("occl-{t}-nodes.txt")), list).ok();
                            std::fs::write(p.with_file_name(format!("occl-{t}-clusters.txt")), index).ok();
                            w.capture_jpeg(name(t, "base0"));
                        } else if *step == 2 {
                            w.capture_jpeg(name(t, "base1"));
                        } else {
                            let c = *step - 3;
                            if c > 0 { for &n in &clusters[c - 1] { w.node(n).visible = true; } }
                            if c < clusters.len() {
                                for &n in &clusters[c] { w.node(n).visible = false; }
                                w.capture_jpeg(name(t, &format!("c{c}")));
                            } else {
                                eprintln!("CoastOccl {t} clusters {}", clusters.len());
                                app.pause.set(false);
                                occl = None;
                            }
                        }
                    }
                }
            }
            // Probe "shots": the route held 180 frames at fixed moments of the route (bench
            // frames, the last one in the tunnel), for pictures.
            if probe_has("shots") {
                const SHOTS: [u32; 6] = [120, 250, 500, 800, 850, 1100];
                const HOLD: u32 = 180;
                if let Some(k) = (0..SHOTS.len()).find(|&k| SHOTS[k] + HOLD * k as u32 == frame) {
                    app.pause.set(true);
                    shot_hold = HOLD;
                    shot_name = SHOTS[k];
                    eprintln!("CoastShot {}", SHOTS[k]);
                } else if shot_hold > 0 {
                    shot_hold -= 1;
                    // On a computer the scene itself, with COAST_CAPTURE (its folder).
                    if shot_hold == HOLD - 20
                        && let Some(p) = path.as_ref()
                    {
                        w.capture_jpeg(p.with_file_name(format!("shot-{shot_name}.jpg")));
                    }
                    if shot_hold == 0 { app.pause.set(false); }
                }
            }
            1. / 30.
        } else {
            dt
        };
        let garage = app.garage.get();
        let drive = if garage { &mut display } else { &mut race };
        let paused = garage || app.pause.get();
        let mark = app.race_mark.get();
        if last_mark.replace(mark) != Some(mark) {
            w.material_mut(paints[1]).uniforms.insert("raceMark".into(), Uniform::Float(mark as f32));
        }
        let view = app.paint_view.get();
        if view != 0 {
            // Identical poses on both sides of a material switch. Views 4–6
            // sample a pass at fixed offsets, independent of render cadence.
            let s = match view {
                2 => tunnel::ENTRY + 120.,
                3 => tunnel::ENTRY + 126.,
                9 => 32.,
                10 => 435.,
                11 => tunnel::ENTRY - 30.,
                12 => tunnel::ENTRY + 12.,
                13 => tunnel::EXIT - 18.,
                14 => tunnel::EXIT + 14.,
                15 => 155.,
                16 => 547.,
                17 => tunnel::ENTRY - 59.,
                // Broad pools naturally present under chase camera.
                20 => tunnel::ENTRY - 23.5,
                21 => 348.5,
                22 => tunnel::EXIT + 13.,
                26 => crossing::MID - 168.,
                27 => crossing::MID - 20.,
                28 => crossing::MID + 162.,
                29 => crossing::MID - 278.,
                30 => crossing::MID,
                31 => 24.,
                32 => crossing::MID - 208.,
                33 => crossing::MID - 63.,
                34 => 74.,
                35..=38 => crossing::MID - 20.,
                39 => crossing::MID + 264.,
                40 => 308.,
                41 => START_LINE - 3.,
                42 => 350.,
                43 => 385.,
                44 => 410.,
                45 => 61.,
                46 => crossing::MID - 38.,
                47 => crossing::MID + 120.,
                48 => crossing::MID - 248.,
                49 => 812.,
                50 => crossing::MID + 160.,
                51 => 877.,
                52 => 190.,
                53 => 238.,
                54 => 316.,
                55 => tunnel::EXIT + 52.,
                56 => 1530.,
                57 => 665.,
                _ => 180.,
            };
            drive.x = 0.;
            drive.progress = s as f64;
            drive.yaw = heading(s);
            drive.speed = 0.;
            for (i, car) in drive.traffic.iter_mut().enumerate().skip(1) {
                car.s = drive.progress + 260. + 12. * i as f64;
                car.speed = 0.;
                car.vx = 0.;
            }
            if view == 25 {
                // Repeating impact to inspect shared sparks and smoke, including decay.
                t += 1. / 60.;
                drive.sparks.step(1. / 60.);
                if pass_frame == 0 {
                    drive.sparks.impact(s - 2.4, 0., 1., 0., 18., 1.);
                }
                pass_frame = (pass_frame + 1) % 60;
            }
            if view == 24 {
                // Repeating 48 m/s pass. Advance renderer clock even though
                // simulation is frozen so previous-frame exposure is valid.
                if pass_frame == 0 { w.reset_motion_history(); }
                t += 1. / 60.;
                drive.traffic[1].s = drive.progress - 24. + pass_frame as f64 * 0.8;
                drive.traffic[1].speed = 48.;
                drive.traffic[1].x = 3.2;
                pass_frame = (pass_frame + 1) % 120;
            }
            if view == 23 {
                // Close inspection of reduced traffic mesh from above front quarter.
                drive.traffic[4].s = drive.progress;
                drive.traffic[4].x = 3.2;
            }
            if view == 22 {
                // Straight after tunnel. Isolate one pair beyond legacy 135 m cutoff.
                drive.traffic[1].s = drive.progress + 170.;
                drive.traffic[1].x = 2.8;
            }
            if view == 19 {
                // Same dense grid for repeatable reflection cost measurements.
                for (i, car) in drive.traffic.iter_mut().enumerate().skip(1) {
                    car.s = drive.progress + (i / 2) as f64 * 6.2;
                    car.x = if i % 2 == 0 { 0. } else { 3.2 };
                }
            }
            if (4..=8).contains(&view) {
                let offset = if view == 7 {
                    // Repeat identical 120-frame passes for both paint modes.
                    let offset = pass_frame as f64 * 0.2 - 12.;
                    pass_frame = (pass_frame + 1) % 120;
                    drive.traffic[1].speed = 12.;
                    offset
                } else {
                    if view == 8 { 2.8 } else { (view as f64 - 5.) * 4. }
                };
                drive.traffic[1].s = drive.progress + offset;
                drive.traffic[1].x = 3.2;
            }
        } else if !paused {
            // Filter isolated scheduling jitter and cap catch-up after a suspended frame.
            let interval = dt.min(0.05);
            pace = if pace == 0. {
                interval
            } else {
                pace + (interval - pace) * 0.12
            };
            t += pace;
            if !app.controls.manual.get() {
                app.controls.clear();
            }
            if app.controls.discontinuity() { w.reset_motion_history(); }
            // Leave animation, weather and adaptive frame pacing active during grid profiling.
            if !grid_visible {
                // Shader compilation and splash fade must not consume starting time.
                #[cfg(target_os = "emscripten")]
                unsafe {
                    unsafe extern "C" {
                        fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
                    }
                    grid_visible = emscripten_run_script_int(
                        c"document.getElementById('loader') ? 0 : 1".as_ptr()
                    ) != 0;
                }
                #[cfg(not(target_os = "emscripten"))]
                { grid_visible = true; }
            } else if !app.hold_grid {
                drive.drive_mixed(&app.controls, pace, weather, blend);
            }
            motor_gain = 1. - ((pace - 0.019) * 67.).clamp(0., 0.88);
        } else {
            pace = 0.;
        }
        if view == 0 && !garage && last_draw.replace(drive.draw) != Some(drive.draw) {
            w.reset_motion_history();
            travel.fill((None,0.));
            suspension.fill(suspension::Ride::default());
            last_speed.fill(None);
            braking_time.fill(0.);
            app.color.set(drive.teams[0]);
            last_color = None;
            for (i,car) in cars.iter().enumerate().skip(1) {
                let [shell,_,roof,blade] = car.exposed;
                for part in [shell,roof,blade] {
                    w.node(part).tint = tint(PAINTS[drive.teams[i]].1);
                }
            }
        }
        let color = app.color.get();
        if last_color.replace(color) != Some(color) {
            let [shell, _, roof, blade] = cars[0].exposed;
            for part in [shell, roof, blade] {
                w.node(part).tint = tint(PAINTS[color].1);
            }
        }
        let ignite = afterfire.step(
            if paused { 0. } else { dt.min(0.1) },
            app.controls.gas_press.replace(false),
            app.controls.gas_held(),
        );
        // Photo finish is presentation only. Keep clocks and official standings frozen.
        let finished = app.controls.finish_ms.get() != 0;
        let elapsed = if finished { app.controls.result_age.get() } else { 0. };
        let result = elapsed >= drive::FINISH_HOLD;
        let age = (elapsed - drive::FINISH_HOLD).max(0.);
        let coast = drive::finish_travel(elapsed, drive.speed);
        let d = (drive.progress + coast as f64).rem_euclid(LAP as f64) as f32;
        if bench && frame % 30 == 0 {
            eprintln!("CoastPlace {frame} {d:.0}");
        }
        let yaw = if finished {
            let line = drive.progress.rem_euclid(LAP as f64) as f32;
            let delta = drive.yaw - heading(line);
            heading(d) + delta.sin().atan2(delta.cos()) * (1. - elapsed / drive::FINISH_HOLD).max(0.)
        } else { drive.yaw };
        // Interior is occluded by solid rock around the opposite half of lap.
        let outside = (tunnel::ENTRY - d).rem_euclid(LAP).min((d - tunnel::EXIT).rem_euclid(LAP));
        let visible = !lightweight || (tunnel::ENTRY..=tunnel::EXIT).contains(&d) || outside < 285.;
        for id in interior { w.node(id).visible = visible; }
        // Unlock on first gesture, but keep startup stalls silent behind splash.
        let silent = !grid_visible || paused || app.muted.get() || result;
        if let Some(sound) = &app.sound {
            sound.contact(&drive.contacts, silent || finished);
            sound.update(drive.speed, drive.load, d, silent, ignite);
        }
        #[cfg(target_os = "android")]
        if option_env!("COAST_TRACE") == Some("1") && frame > 1 && frame < 2400 && !bench {
            let now = std::time::Instant::now();
            let ms = now.duration_since(frame_mark).as_secs_f32() * 1000.;
            frame_mark = now;
            let stats = w.stats.get();
            let inside = (tunnel::ENTRY..tunnel::EXIT).contains(&d);
            eprintln!("CoastLive {} {:.3} {} {} {} {} {:.1}", frame, ms, stats.width, stats.height, inside, app.adaptive.get(), d);
        }
        // Test builds with the panel: one line a second, and every frame over 30 ms.
        #[cfg(target_os = "ios")]
        if hud::PANEL {
            let now = std::time::Instant::now();
            let ms = now.duration_since(frame_mark).as_secs_f32() * 1000.;
            frame_mark = now;
            let s = w.stats.get();
            if frame > 1 && ms > 30. {
                eprintln!("CoastSlow {frame} {ms:.1} ms, cpu {:.1}, at {d:.0}", s.cpu_ms);
            }
            live.0 += 1;
            live.1 = live.1.max(ms);
            live.2 += s.cpu_ms;
            let span = now.duration_since(live.3).as_secs_f32();
            if span >= 1. {
                eprintln!("CoastLive {frame} fps {:.1} longest {:.1} cpu {:.1} size {}x{} scale {:.2} at {d:.0} tunnel {} {} {}",
                    live.0 as f32 / span, live.1, live.2 / live.0 as f32, s.width, s.height, w.resolution.scale,
                    (tunnel::ENTRY..tunnel::EXIT).contains(&d), app.weather.get().label(), app.time_of_day.get().label());
                live = (0, 0., 0., now);
            }
        }
        w.time = t;
        let gulls = harbor.update(w, t, air);
        let blur = !result && !reduced_fx && !paused && !app.sharp.get();
        w.shutter = if blur { 1. / 165. } else { 0. };
        let road_motion = if blur { drive.speed / (150. * ROAD_TILE) } else { 0. };
        w.material_mut(asphalt).uv_motion = [0., road_motion];
        let x = drive.x;
        let manual = app.controls.manual.get();
        if manual && !was_manual && app.controls.camera.get() != 3 {
            app.controls.camera.set(2);
        }
        was_manual = manual;
        let center = point(d, x, 0.);
        let mode = if garage || result { 2 } else { app.controls.camera.get() };
        let current_view = (mode, view, garage, result, w.shutter > 0.);
        if last_view.replace(current_view) != Some(current_view) {
            w.reset_motion_history();
        }
        // Keep wide view fixed. Shift both eye and aim into turns in chase views.
        let shift = if mode == 1 { 0. } else { drive.camera_shift };
        // Smooth optical zoom even while paused. Keep HUD and camera clearance fixed.
        let target = app.zoom.get().exp();
        zoom += (target - zoom) * (1. - (-15. * dt.min(0.1)).exp());
        let base_fov: f32 = if mode == 3 { 66. } else { 57. };
        w.camera.fov_y_degrees = 2. * ((base_fov.to_radians() * 0.5).tan() / zoom).atan().to_degrees();
        if result {
            let (width, height) = app.scene_size.get();
            let aspect = width.max(1) as f32 / height.max(1) as f32;
            let wide = aspect >= 1.2;
            let u = age / drive::RESULT_SECONDS;
            let angle = 0.34 + 0.84 * u * (1.6 - 0.6 * u);
            // Orbit on infield side of car to stay clear of barriers.
            let side = if x > 0. { -1. } else { 1. };
            let rot = road_rotation(d, yaw);
            let eye = center + rot * v(side * angle.sin() * 6.4, 0.78 + u * 0.66, -angle.cos() * 6.4);
            let aim = center + rot * v(0., 0.72, -0.28);
            let right = (aim - eye).cross(Vec3::Y).normalize();
            let span = if wide { (0.79 / aspect).max(0.29) } else { (0.54 / aspect).max(0.55) };
            w.camera.fov_y_degrees = 2. * span.atan().to_degrees();
            w.camera.eye = eye;
            w.camera.target = if wide { aim - right * if side > 0. { 1.62 } else { 1.92 } } else { aim + Vec3::Y * (1.7 * span) };
        } else if garage {
            let (sin, cos) = app.azimuth.get().sin_cos();
            let (width, height) = app.scene_size.get();
            let aspect = width.max(1) as f32 / height.max(1) as f32;
            let short = aspect > 1.87 || height < 470;
            let span = (0.49 / aspect.max(0.25)).max(if short { 0.32 } else { 0.282 });
            w.camera.fov_y_degrees = 2. * span.atan().to_degrees();
            w.camera.eye = center + road_rotation(d, yaw) * v(6.*sin, 1.52, -6.*cos);
            w.camera.target = center + Vec3::Y * if short { 0.17 } else { 0.39 };
        } else if (35..=37).contains(&view) {
            let rot = road_rotation(d, yaw);
            let offset = match view {
                35 => v(3.8,1.56,-5.45),
                36 => v(0.,0.88,-5.3),
                _ => v(-4.8,1.12,-3.8),
            };
            w.camera.fov_y_degrees = 30.;
            w.camera.eye = center + rot * offset;
            w.camera.target = center + rot * v(0.,0.62,-0.20);
        } else if view == 46 {
            w.camera.eye = point(d, -4.5, 2.1);
            w.camera.target = point(d + 6., -7.28, 1.75);
        } else if view == 34 {
            let (station, offset, yaw) = harbor::START_YACHT;
            let bow = point(station, offset, -4.5);
            let frame = Quat::from_rotation_y(heading(station) + yaw);
            w.camera.eye = bow + frame * v(-32., 7., -19.);
            w.camera.target = bow + Vec3::Y * 3.;
        } else if (38..=40).contains(&view) {
            let side = if view==39 { 1. } else { -1. };
            w.camera.eye = point(d, side*4.85, 1.23);
            w.camera.target = point(d+2.7, side*6.45, 0.47);
        } else if view == 32 {
            w.camera.eye = point(d, -4.8, 0.31);
            w.camera.target = point(d + 3.8, -6., 0.07);
        } else if view == 30 {
            let rot = Quat::from_rotation_y(heading(d));
            w.camera.eye = center + rot * v(124., 38., 130.);
            w.camera.target = center - Vec3::Y * 4.;
        } else if view == 23 {
            let rot = road_rotation(d, yaw);
            let rival = point(d, 3.2, 0.);
            w.camera.eye = rival + rot * v(-1.45, 1.65, -3.4);
            w.camera.target = rival + rot * v(-0.2, 0.48, -1.65);
        } else if view == 18 {
            // Raised inspection fixture for checking underside winding and seams.
            let rot = road_rotation(d, yaw);
            w.camera.eye = center + rot * v(0.75, 0.25, 3.95);
            w.camera.target = center + rot * v(0., 2.84, 0.53);
        } else if view == 8 {
            let rot = road_rotation(d, yaw);
            w.camera.eye = center + rot * v(2.05, 0.78, 1.65);
            w.camera.target = center + rot * v(0.95, 0.67, 0.35);
        } else if mode == 3 {
            // Windshield view follows driver heading, not track tangent.
            // Keep the horizon stable while suspension moves the hood.
            let rot = road_rotation(d, yaw);
            w.camera.eye = center + rot * v(shift * 0.075, 1.23 - RIDE_DROP, -0.34);
            w.camera.target = w.camera.eye + rot * v(shift * 0.46, -0.84, -12.);
        } else {
            let (dist, height, side) = match mode {
                1 => (14., 7., 0.),
                2 => (6.6, 2.48, 0.),
                _ => (5.85, 1.94, 1.44 * (1. - (x / 5.2).powi(2))),
            };
            let rot = road_rotation(d, if mode == 2 { yaw } else { heading(d) });
            let back = rot * v(side + shift, height, dist);
            // Pull camera inward near walls while keeping sight line behind player.
            let cross = Quat::from_rotation_y(heading(d)) * Vec3::X;
            let off = x + back.dot(cross);
            w.camera.eye = center + back + cross * (off.clamp(-6.25, 6.25) - off);
            w.camera.target = center + rot * v(shift * 1.25, 0.86, -3.1);
        }
        drive.sparks.draw(w, &embers);
        w.node(sky).local = tr(w.camera.eye, Vec3::splat(820.));
        let requested = preset.quality(adaptive, app.adaptive.get() && !garage);
        if changed || quality != requested {
            quality = requested;
            preset.configure(w, quality);
            apply_aa(w, &aa);
            // Discard transition costs from resizing render targets and
            // activating passes before sampling steady frame intervals.
            settling_frames = if first_frame { 0 } else { 2 };
        } else if settling_frames > 0 {
            w.resolution.sample(0.); // discard timing history, keep preset scale
            settling_frames -= 1;
        }
        preset.limit_downstep(w, quality);
        // Past both portal sight lines, tunnel lighting comes from baked
        // lamps. Keep tire contacts, but skip outdoor sun casters with reduced effects.
        let deep_inside = (tunnel::ENTRY + 105. ..tunnel::EXIT - 105.).contains(&d);
        let sheltered = reduced_fx && deep_inside;
        // Wear alpha is zero here. Skip both road SSR and planar car capture
        // while neither portal can be seen. Keep weather and paint unchanged.
        w.material_mut(asphalt).screen_reflection =
            if reflections & 2 != 0 && !deep_inside { 0.90 * water } else { 0. };
        // Preserve long shadows and full approach distance across presets.
        w.shadow = (!app.shadow_off.get() && !sheltered).then_some(ShadowMap3D {
            resolution: if reduced_fx { 512 } else { quality.shadow_size() },
            span: 105.,
            center: point(d + 26., 0., 0.),
            bias: 0.00015,
            normal_bias: 0.033,
        });
        {
            let forward = Quat::from_rotation_y(heading(d)) * Vec3::NEG_Z;
            let eye_station = d + (w.camera.eye - center).dot(forward);
            let shafts = app.shafts.get() && quality != Quality3D::Mobile && w.shadow.is_some();
            let volume = fog > 0. && !reduced_fx && !app.analytic_fog
                && cfg!(any(target_os = "emscripten", target_os = "windows"));
            air_effects(w, blend, eye_station, shafts, air, volume, quality == Quality3D::Mobile);
            if snow_amount > 0. {
                snow.get_or_insert_with(|| weather::Snow::new(w)).update(w, eye_station, t, snow_amount);
            } else if let Some(layer) = &snow {
                w.node(layer.node).visible = false;
            }
            // Keep one lazy rain mesh set per density so slider changes reuse GPU resources.
            let density = if !mobile || !reduced_fx { 2 } else if lightweight { 0 } else { 1 };
            for (i, layer) in rain.iter_mut().enumerate() {
                if rainfall > 0. && i == density {
                    let drops = [320, 500, if mobile { 800 } else { 1560 }][i];
                    let layer = layer.get_or_insert_with(|| weather::Rain::new(w, mobile, drops));
                    let velocity = Quat::from_rotation_y(yaw) * Vec3::NEG_Z * drive.speed;
                    layer.update(w, eye_station, t, velocity, air, rainfall);
                } else if let Some(layer) = layer {
                    layer.hide(w);
                }
            }
            w.post_processing = if app.skip_finish || reduced_fx {
                None
            } else {
                Some(weather::finish(air, app.depth_focus))
            };
            let asked = (app.weather.get(), app.time_of_day.get());
            if asked == shown {
                pending = None;
            } else if pending.as_ref().is_none_or(|p| p.0 != asked) {
                let started = std::time::Instant::now();
                let target = weather::WeatherMix::new(asked.0);
                // Rain layers are made on the live world first; a copy only shows or hides them.
                if target.weight(Weather::Rain) > 0. {
                    let drops = [320, 500, if mobile { 800 } else { 1560 }][density];
                    rain[density].get_or_insert_with(|| {
                        let layer = weather::Rain::new(w, mobile, drops);
                        layer.hide(w);
                        layer
                    });
                }
                // Spray too: made at the first wet frame otherwise.
                let made = std::time::Instant::now();
                if [Weather::Wet, Weather::Rain, Weather::Snow].iter().any(|&m| target.weight(m) > 0.) {
                    spray.prepare(w);
                }
                eprintln!("CoastSwitch frame {frame} {asked:?} asked, layers made in {:.1} ms", made.elapsed().as_secs_f32() * 1000.);
                pending = Some((asked, Vec::new(), started));
            }
            if let Some((asked, states, _)) = pending.as_mut().filter(|p| p.1.len() < 4) {
                let copied = std::time::Instant::now();
                let asked = *asked;
                let target = weather::WeatherMix::new(asked.0);
                let next_air = asked.1.light(app.air);
                let velocity = Quat::from_rotation_y(yaw) * Vec3::NEG_Z * drive.speed;
                let mobile_quality = quality == Quality3D::Mobile;
                let reflect_bits = app.reflections.get();
                let (rain, lamps, spray) = (&rain, &lamps, &spray);
                // The fade's middle (both weathers at once) and its end, on the road and in the tunnel:
                // one copy per frame.
                let n = states.len();
                let (mix, inside) = (if n < 2 { blend.toward(asked.0, 2.) } else { target }, n % 2 == 1);
                {
                    {
                        states.push(w.prepare_state(|c| {
                            asked.0.lighting(c, next_air, skies, mix);
                            let rainfall = mix.weight(Weather::Rain);
                            let water = (mix.weight(Weather::Wet) + rainfall).min(1.);
                            let next = (reflect_bits & !2) | if water > 0. { 2 } else { 0 };
                            wet_reflections(c, next, reduced_fx, lightweight, app.planar_divisor, asphalt);
                            let road = c.material_mut(asphalt);
                            road.set_wetness((water > 0.).then_some((0.93 * water, 0.16, 0.50, 0.93)));
                            road.screen_reflection = if next & 2 != 0 && !inside { 0.90 * water } else { 0. };
                            if inside && reduced_fx {
                                c.shadow = None;
                            }
                            let volume = mix.weight(Weather::Fog) > 0. && !reduced_fx && !app.analytic_fog
                                && cfg!(any(target_os = "emscripten", target_os = "windows"));
                            air_effects(c, mix, eye_station, shafts, next_air, volume, mobile_quality);
                            for (i, layer) in rain.iter().enumerate() {
                                if let Some(layer) = layer {
                                    if rainfall > 0. && i == density {
                                        layer.update(c, eye_station, t, velocity, next_air, rainfall);
                                        layer.show_all(c);
                                    } else {
                                        layer.hide(c);
                                    }
                                }
                            }
                            c.post_processing = if app.skip_finish || reduced_fx {
                                None
                            } else {
                                Some(weather::finish(next_air, app.depth_focus))
                            };
                            lamps.show(c, next_air >= 5);
                            if [Weather::Wet, Weather::Rain, Weather::Snow].iter().any(|&m| mix.weight(m) > 0.) {
                                spray.show_kinds(c);
                            }
                            // Headlight shafts: on at night and in the tunnel.
                            if next_air >= 5 || inside {
                                for &id in beams.iter() {
                                    let n = c.node(id);
                                    n.visible = true;
                                    n.tint.w = 1.;
                                }
                            }
                        }));
                    }
                }
                if states.len() == 4 {
                    eprintln!("CoastSwitch frame {frame} {asked:?} 4 states copied, the last in {:.1} ms",
                        copied.elapsed().as_secs_f32() * 1000.);
                }
            }
            if let Some((target, states, started)) = &pending {
                if states.len() == 4 && states.iter().all(|s| w.is_state_ready(s)) {
                    eprintln!("CoastSwitch frame {frame} {target:?} prepared in {:.0} ms", started.elapsed().as_secs_f32() * 1000.);
                    shown = *target;
                    pending = None;
                }
            }
        }
        if bench {
            w.resolution.target_ms = None;
            w.resolution.scale = if quality == Quality3D::Mobile { 0.6 } else { 1. };
        }
        let mut roads = [(0., 0., 0.); GRID];
        let mut poses = [(Vec3::ZERO, Vec3::ZERO); GRID];
        for (
            i,
            coupe::Car {
                id,
                axles,
                front_right,
                roof,
                rear,
                exhaust,
                exposed,
                wing,
                ..
            },
        ) in cars.iter().enumerate()
        {
            // Exterior canopy intersects deck at windshield base.
            w.node(*roof).visible = i != 0 || mode != 3;
            let (z, lane, yaw, speed) = if i == 0 {
                (d, x, yaw, drive.speed)
            } else {
                let r = drive.traffic[i];
                let z = (r.s + drive::finish_travel(elapsed, r.speed) as f64).rem_euclid(LAP as f64) as f32;
                (z, r.x, heading(z) - r.vx.atan2(r.speed.max(5.)), r.speed)
            };
            let [rain, frost] = deposits[i].step(weather, z, speed, if view == 0 { pace } else { 30. });
            for part in exposed {
                let data = &mut w.node(*part).data;
                data.x = (data.x * 2.).floor() * 0.5 + 0.25 * rain;
                data.y = (data.y * 2.).floor() * 0.5 + 0.25 * frost;
            }
            // Brake pedal drives player LEDs immediately. For AI, ignore small
            // cruise variations and bridge brief gaps in deceleration.
            let previous = last_speed[i].replace(speed).unwrap_or(speed);
            if i == 0 && manual {
                braking_time[i] = if app.controls.braking() { 0.14 } else { 0. };
            } else if pace > 0. {
                braking_time[i] = if previous - speed > pace * 2.4 {
                    0.14
                } else {
                    (braking_time[i] - pace).max(0.)
                };
            }
            let braking = braking_time[i] > 0.;
            // Running strip already saturates red. Lift warm core and glow under braking.
            w.node(*rear).tint = if braking {
                Vec4::new(2.05, 1.10, 0.78, 1.)
            } else {
                Vec4::new(1., 0.56, 0.45, 1.)
            };
            let here = point(z, lane, 0.);
            let distance = here.distance(w.camera.eye);
            let visibility = weather::transmission(w.atmosphere, w.camera.eye, here);
            let mut glow = lamps::rear_tint(distance, braking, air >= 5, matches!(weather, Weather::Rain | Weather::Fog));
            if weather == Weather::Fog && w.volumetric_fog.is_none() {
                // Luminous cores outlast the body, but disappear into dense fog.
                glow.w *= (1. + 1.9 * (1. - visibility)) * visibility.sqrt();
            }
            for halo in halos[i] { w.node(halo).tint = glow; }
            // Integrate firing vibration continuously across shifts, independent of road position.
            let (_, revs) = drive::rev_band((speed * 3.6).round() as u32);
            let hz = 11. + revs * 11. + noise(i as i32 + 52) * 1.7;
            let motor = &mut motors[i];
            *motor = (*motor + pace * std::f32::consts::TAU * hz) % std::f32::consts::TAU;
            let vibration = (0.41 + 0.59 * revs) * motor_gain;
            if i == 0 {
                app.controls.needle.set(0.0034 * vibration * motor.sin());
            }
            // Rubber mounts isolate exhaust from chassis and wheel hubs.
            w.node(*exhaust).local =
                Mat4::from_translation(v(0.003 * motor.cos(), 0.009 * motor.sin(), 0.) * vibration);
            // Air load increases with speed squared. Per-car phase prevents lockstep flutter.
            let load = (speed / 60.).powi(2).min(1.25);
            let gust = t * (82. + noise(i as i32 + 18) * 17.) + i as f32 * 4.71;
            let flex = 0.0058 * vibration * motor.sin()
                + load * (0.0085 * gust.sin() * motor_gain - 0.003);
            let twist = 0.004 * load * (gust * 1.21 + 0.82).cos() * motor_gain;
            for part in wing {
                let data = &mut w.node(*part).data;
                data.z = flex;
                data.w = twist;
            }
            let rotation = road_rotation(z, yaw);
            poses[i] = (here, rotation * Vec3::NEG_Z);
            roads[i] = (z, lane, speed);
            // Use road pose before suspension and engine motion.
            let opacity = tunnel::enclosure(z);
            let beam = if air >= 5 { 1. } else { opacity };
            w.node(shafts[i]).tint.w = if fog > 0. {
                let mist = w.volumetric_fog.map(|f| f.strength).or_else(|| w.atmosphere.map(|m| m.strength * fog)).unwrap_or(0.);
                (beam + mist * if air >= 5 { 0.95 } else { 0.55 }) * visibility
            } else { beam };
            let shadows = sheltered || w.shadow.is_some();
            let contact = w.node(contacts[i]);
            // Contact darkens only transmitted pavement light. Attenuate
            // more in display space to leave scattered skylight untouched.
            let contrast = visibility * visibility;
            contact.visible = shadows && contrast > 0.003;
            if contact.visible {
                // Chassis blocks skylight even on matte roads and snow.
                // Keep this independent of screen reflections and sun direction.
                let outdoor = 0.48 - 0.02 * water + 0.24 * snow_amount;
                let body = outdoor + (1. - outdoor) * opacity;
                contact.tint = if cfg!(feature = "coast-tuned") {
                    Vec4::new(body, 1., 1., (0.86 + 0.14 * opacity) * contrast)
                } else {
                    Vec4::new(1., 1., 1., body * contrast)
                };
                contact.local = Mat4::from_scale_rotation_translation(
                    v(3.2, 6.6, 1.),
                    rotation * Quat::from_rotation_x(-FRAC_PI_2),
                    here + Vec3::Y * 0.012,
                );
            }
            let rolling = if i == 0 && !finished { drive.brakes.rolling() } else { 1. };
            let (previous, phase) = &mut travel[i];
            if let Some(last) = previous.replace(here) {
                let delta = here - last;
                let ds = delta.length();
                if ds < 10. {
                    *phase = (*phase - ds * rolling / 0.367) % std::f32::consts::TAU;
                }
            }
            // Isolate hubs from engine tremor as well as suspension travel.
            let tremor = Mat4::from_rotation_translation(
                Quat::from_rotation_z(0.00092 * vibration * motor.cos()),
                v(0.00085 * motor.cos(), 0.00265 * motor.sin(), 0.) * vibration,
            );
            let body = suspension[i].step(z, lane, yaw - heading(z), pace) * tremor;
            let mounts = body.inverse();
            let spin = Quat::from_rotation_x(*phase);
            let mut wheel = |axis, x, z, rotation| {
                w.node(axis).data.x = speed * rolling / 0.367 * w.shutter;
                w.node(axis).local = mounts
                    * Mat4::from_rotation_translation(rotation, v(x, 0.359, z));
            };
            wheel(axles[1], 0., 1.32, spin);
            if let Some(right) = *front_right {
                let x = coupe::front_hub_x();
                let angle = if i == 0 { drive.front_angle() } else { 0. };
                let rotation = Quat::from_rotation_y(angle) * spin;
                wheel(axles[0], -x, -1.32, rotation);
                wheel(right, x, -1.32, rotation);
            } else {
                wheel(axles[0], 0., -1.32, spin);
            }
            w.node(*id).local = Mat4::from_rotation_translation(
                rotation,
                here + Vec3::Y * if view == 18 && i == 0 { 2.4 } else { -RIDE_DROP },
            ) * body;
            if i == 0 {
                let pipes = w.node(*id).local * w.node(*exhaust).local;
                afterfire.draw(w, &embers, pipes, speed, mode == 3);
                if reduced_fx || mode == 3 {
                    w.heat_haze = [None; 2];
                    continue;
                }
                w.heat_haze = [-0.69, 0.69].map(|x| {
                    let start = pipes.transform_point3(v(x, 0.281, 2.245));
                    let length = 0.88 + 0.68 * revs;
                    Some(HeatHaze {
                        start,
                        end: start + pipes.transform_vector3(v(0., 0.12, length)),
                        radius: 0.106,
                        strength: 0.64 + 0.65 * revs,
                        flow_speed: 0.56 * speed,
                    })
                });
            }
        }
        spray.update(w, weather, t, &poses, &roads, quality == Quality3D::Mobile);
        if let Some(sound) = &app.sound {
            sound.traffic.update(drive, &poses, silent);
            let (ear, forward) = poses[0];
            let mut delta = gulls[0] - ear;
            for caller in &gulls[1..] {
                if caller.distance_squared(ear) < delta.length_squared() { delta = *caller - ear; }
            }
            sound.gulls.set_position([delta.dot(forward.cross(Vec3::Y)), delta.y - 1.2, delta.dot(forward)]);
            // Spatializer handles normal distance falloff. Fade only at outer edge.
            let proximity = ((155. - delta.length()) / 40.).clamp(0., 1.);
            sound.gulls.set_volume(if silent { 0. } else { proximity * harbor::gull_gain(air, weather) });
            // WebGL target allocation can delay the browser's regular audio timer.
            let resizing = previous_scale.replace(w.resolution.scale) != Some(w.resolution.scale);
            let reserve = mobile && (resizing || changed);
            sound.audio.prepare_frame(if reserve { 400 } else { 0 });
            // Match DrawnUI web-long-buffer queue plus final 78 ms valve sample.
            audio_queue = if cfg!(target_os = "emscripten") {
                if reserve { 0.406 } else { (audio_queue - dt).max(0.150) }
            } else { 0. };
            abs_tail = if silent || drive.grip >= 1. || drive.speed < 3.5 || app.controls.abs_off.get() {
                0.
            } else if drive.contacts.abs_pulse > 0. {
                audio_queue + 0.078
            } else { (abs_tail - dt).max(0.) };
            app.controls.abs_tail.set(abs_tail > 0.);
        }
        // Only waterfront sector shares Y=0. SSR follows actual depth on grades.
        if let Some(plane) = w.planar_reflection_mut() {
            plane.clear();
            if altitude(d) == 0. {
                plane.include(cars[0].id);
                let mut nearby = [(0f32, 0usize); GRID - 1];
                let mut count = 0;
                for i in 1..GRID {
                    let distance = poses[i].0.distance_squared(poses[0].0);
                    if distance <= 36. * 36. && poses[i].0.y == 0. {
                        nearby[count] = (distance, i);
                        count += 1;
                    }
                }
                let limit = app.planar_rivals.unwrap_or(GRID - 1);
                if count > limit {
                    nearby[..count].sort_unstable_by(|a,b| a.0.total_cmp(&b.0));
                }
                for &(_, i) in &nearby[..count.min(limit)] {
                    plane.include(cars[i].id);
                }
            }
        }
        if let Some(probe) = w.reflection_probe_mut() {
            probe.center = poses[0].0 + Vec3::Y * 0.85;
        }
        lamps.update(w, air >= 5, reduced_fx, weather == Weather::Fog && w.volumetric_fog.is_none(), &poses, &braking_time);
        // Probe: night without the stand and boat point lights (their glows stay), to weigh them.
        if probe_has("nolamps") {
            w.set_point_lights(&[]);
        }
        if bench && frame % 25 == 0 {
            eprintln!("CoastLights {frame} {}", if probe_has("nolamps") { 0 } else { lamps.count() });
        }
        let beam_budget = match (mobile, preset) {
            (true, Graphics::Low) => 2,
            (true, Graphics::Medium) => 4,
            _ => GRID,
        };
        tunnel::headlights(w, &poses, &shafts, beam_budget);
        if frame == 35
            && let Some(p) = path.as_ref()
        {
            w.capture_jpeg(p);
        }
        if test {
            let s = w.stats.get();
            if frame == 40 {
                eprintln!("warm {s:?}");
                assert!(s.batches > 0 && s.shadow_batches > 0 && s.visible > 40 && s.culled > 0);
            }
            if frame > 45 && frame <= 225 {
                intervals.push(dt * 1000.);
                costs.push(s.cpu_ms);
            }
            if frame == 226 {
                intervals.sort_by(f32::total_cmp);
                costs.sort_by(f32::total_cmp);
                eprintln!(
                    "180 intervals median {:.3} ms p95 {:.3} ms, submission median {:.3} ms p95 {:.3} ms; {s:?}",
                    intervals[89], intervals[170], costs[89], costs[170]
                );
                app.controls.camera.set(1);
                app.shadow_off.set(true);
                app.adaptive.set(true);
                w.resolution.scale = 0.7;
                w.msaa = false;
            }
            if frame == 232
                && let Some(p) = path.as_ref()
            {
                w.capture_jpeg(p.with_file_name("coast-wide.jpg"));
            }
            if frame == 237 {
                eprintln!("scaled {s:?}");
                assert_eq!(s.shadow_batches, 0);
                app.controls.camera.set(0);
                app.shadow_off.set(false);
                app.adaptive.set(false);
                w.msaa = true;
            }
            if frame == 252 {
                assert!(s.shadow_batches > 0);
                eprintln!("restored {s:?}");
                std::process::exit(0);
            }
        }
        frame % 3 == 0
    };
    #[cfg(target_os = "emscripten")]
    {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        let enabled = unsafe {
            emscripten_run_script_int(c"globalThis.coastWarmup ? (globalThis.coastWarmup(0,0,false,false),1) : 0".as_ptr()) != 0
        };
        if enabled {
            // Configure weather, shadow, reflection and finish passes before enumeration.
            let mut step = step;
            step(&mut w, 0.);
            w.warm_up_shaders();
            let mut last = None;
            let mut done = false;
            return SkiaWorld3D::animated_observed(w, move |w, dt| {
                if !done {
                    match w.shader_warmup() {
                        Some(Ok(status)) => {
                            if last != Some(status) {
                                let js = std::ffi::CString::new(format!(
                                    "globalThis.coastWarmup({},{},{},{});0",
                                    status.ready, status.total, status.parallel, status.complete
                                )).unwrap();
                                unsafe { emscripten_run_script_int(js.as_ptr()); }
                                last = Some(status);
                            }
                            if !status.complete { return false; }
                        }
                        other => {
                            eprintln!("Coast shader warm-up stopped: {other:?}");
                            w.cancel_shader_warmup();
                            unsafe { emscripten_run_script_int(c"globalThis.coastWarmup(0,0,false,true);0".as_ptr()); }
                        }
                    }
                    done = true;
                }
                step(w, dt)
            });
        }
    }
    #[cfg(any(target_os="android",target_os="ios"))]
    {
        let mut step = step;
        step(&mut w, 0.);
        w.warm_up_shaders();
        let clock = std::time::Instant::now();
        let mut ticks = 0;
        let mut last = clock;
        let mut worst = 0;
        return SkiaWorld3D::animated_observed(w, move |w, dt| {
            if loading.get().is_some() {
                ticks += 1;
                if ticks > 2 { worst = worst.max(last.elapsed().as_millis()); }
                last = std::time::Instant::now();
                if let Some(Ok(status)) = w.shader_warmup() {
                    if !status.complete {
                        let pair = Some((status.ready, status.total));
                        if loading.replace(pair) != pair {
                            if option_env!("COAST_TRACE") == Some("1") {
                                eprintln!("CoastWarm {} {} {} {}",clock.elapsed().as_millis(),ticks,status.ready,status.total);
                            }
                            return true;
                        }
                        return false;
                    }
                }
                if option_env!("COAST_TRACE") == Some("1") {
                    eprintln!("CoastReady {:?} ms={} ticks={ticks} max={worst}",w.shader_warmup(), clock.elapsed().as_millis());
                }
                loading.set(None);
                step(w, 0.);
                return true;
            }
            let redraw = step(w, dt);
            // Bench probes (`coast_probe`): fixed 3D scale, 30 % for "scale30"; "sky" culls
            // every node past 0.2 m (the frame's fixed cost).
            if probe_has("fixed") || probe_has("scale30") {
                w.resolution.target_ms = None;
                w.resolution.scale = if probe_has("scale30") { 0.3 } else { 0.6 };
            }
            {
                if probe_has("sky") { w.visibility_distance = Some(0.2); }
                if probe_has("noshadow") { w.shadow = None; }
                if probe_has("taps1") { w.shadow_samples = Some(1); }
            }
            redraw
        });
    }
    #[cfg(not(any(target_os="android",target_os="ios")))]
    SkiaWorld3D::animated_observed(w, step)
}
// One finger holds steering until lift or a deliberate reversal. Track
// displacement from the latest extreme, not from the initial press.
struct RoadInput {
    garage: Rc<Cell<bool>>,
    azimuth: Rc<Cell<f32>>,
    zoom: Rc<Cell<f32>>,
    controls: drive::Controls,
    anchor: f32,
    pinch: bool,
}
impl RoadInput {
    fn pan(&mut self, x: f32) {
        let direction = self.controls.pan.get();
        let distance = x - self.anchor;
        if direction == 0 {
            if distance.abs() >= 8. {
                self.controls.manual.set(true);
                self.controls.pan.set(if distance < 0. { 1 } else { 2 });
                self.anchor = x;
            }
        } else {
            let forward = if direction == 1 { -distance } else { distance };
            if forward > 0. {
                self.anchor = x;
            } else if forward <= -4. {
                self.controls.pan.set(if direction == 1 { 2 } else { 1 });
                self.anchor = x;
            }
        }
    }
}
impl drawnui::Control for RoadInput {
    fn on_gesture(&mut self, cx: &mut drawnui::GestureCx, g: &drawnui::Gesture) -> drawnui::Handled {
        use drawnui::{GestureKind, Handled};
        if self.garage.get() {
            match g.kind {
                GestureKind::Down => self.anchor = self.azimuth.get(),
                GestureKind::Panning => self.azimuth.set(self.anchor + g.total.x * 0.011 / cx.base().scale.max(0.1)),
                _ => {}
            }
            return Handled::Yes;
        }
        let step = match g.kind {
            GestureKind::Wheel if !g.wheel_horizontal => g.wheel * 0.095,
            GestureKind::Down if g.is_primary() => {
                self.pinch = g.touches > 1;
                self.anchor = 0.;
                self.controls.pan.set(0);
                return Handled::Yes;
            }
            GestureKind::Up => {
                self.controls.pan.set(0);
                return Handled::Yes;
            }
            GestureKind::Panning if g.is_primary() => {
                if let Some(m) = &g.manipulation {
                    self.pinch = true;
                    self.controls.pan.set(0);
                    (1. + m.scale).max(0.1).ln()
                } else {
                    if !self.pinch && g.touches <= 1 {
                        self.pan(g.total.x / cx.base().scale.max(0.1));
                    }
                    return Handled::Yes;
                }
            }
            _ => return Handled::No,
        };
        if step.is_finite() {
            self.zoom.set((self.zoom.get() + step).clamp(0.75f32.ln(), 1.6f32.ln()));
        }
        Handled::Yes
    }
}

// Optional diagnostic capture of final Skia composition, including overlay controls.
struct Capture(Cell<u32>, std::path::PathBuf);
impl drawnui::Control for Capture {
    fn paint(&self, cx: &mut drawnui::PaintCx) {
        use drawnui::skia::{AlphaType, ColorType, Data, EncodedImageFormat, ImageInfo, images};
        self.0.set(self.0.get().saturating_add(1));
        // `COAST_SHOTS=300,900` saves coast-ui-300.jpg, coast-ui-900.jpg; else frame 245.
        let shots = std::env::var("COAST_SHOTS").ok();
        let frame = self.0.get();
        let name = match &shots {
            Some(list) if list.split(',').any(|f| f.trim().parse() == Ok(frame)) => format!("coast-ui-{frame}.jpg"),
            None if frame == 245 => "coast-ui.jpg".into(),
            _ => return,
        };
        let size = (
            cx.rect.width().round() as i32,
            cx.rect.height().round() as i32,
        );
        let info = ImageInfo::new(size, ColorType::RGBA8888, AlphaType::Opaque, None);
        let stride = size.0 as usize * 4;
        let mut data = vec![0; stride * size.1 as usize];
        if cx.canvas.read_pixels(&info, &mut data, stride, (0, 0)) {
            let im = images::raster_from_data(&info, Data::new_copy(&data), stride).unwrap();
            let jpg = im.encode(None, EncodedImageFormat::JPEG, 94).unwrap();
            std::fs::write(self.1.with_file_name(name), jpg.as_bytes()).unwrap();
        }
    }
}
fn mobile_profile() -> bool {
    #[cfg(all(feature = "coast-tuned", target_os = "emscripten"))]
    let mobile = {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        // Read once at startup. HUD remains at native resolution.
        unsafe { emscripten_run_script_int(c"globalThis.coastMobile ? 1 : 0".as_ptr()) != 0 }
    };
    #[cfg(not(all(feature = "coast-tuned", target_os = "emscripten")))]
    // `COAST_MOBILE` runs the phone profile on a computer, for comparisons.
    let mobile = cfg!(all(feature = "coast-tuned", any(target_os = "android", target_os = "ios")))
        || std::env::var_os("COAST_MOBILE").is_some();
    mobile
}

#[derive(Clone, Copy, PartialEq)]
enum ScreenMode {
    Toggle,
    #[cfg(target_os = "emscripten")]
    SafariHelp,
    #[cfg(target_os = "emscripten")]
    Unavailable,
    Standalone,
}

impl ScreenMode {
    fn help(self) -> Option<&'static str> {
        match self {
            #[cfg(target_os = "emscripten")]
            Self::SafariHelp => Some("Safari Page Menu > Hide Toolbar\nOr Share > Add to Home Screen\nOpen as Web App, then launch it."),
            #[cfg(target_os = "emscripten")]
            Self::Unavailable => Some("Fullscreen unavailable here"),
            _ => None,
        }
    }
}

fn screen_mode() -> ScreenMode {
    #[cfg(target_os = "emscripten")]
    {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        // Check element support, not video fullscreen or rendering quality.
        let probe = c"(() => {
            const d = document, el = d.documentElement;
            if (navigator.standalone || matchMedia('(display-mode: standalone)').matches) return 3;
            if ((d.fullscreenEnabled && el.requestFullscreen) ||
                (d.webkitFullscreenEnabled && el.webkitRequestFullscreen)) return 0;
            return /iPhone|iPod|iPad/.test(navigator.userAgent) ||
                (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1) ? 1 : 2;
        })()";
        return match unsafe { emscripten_run_script_int(probe.as_ptr()) } {
            0 => ScreenMode::Toggle,
            1 => ScreenMode::SafariHelp,
            3 => ScreenMode::Standalone,
            _ => ScreenMode::Unavailable,
        };
    }
    #[cfg(not(target_os = "emscripten"))]
    if cfg!(any(target_os = "android", target_os = "ios")) { ScreenMode::Standalone } else { ScreenMode::Toggle }
}

fn build(a: &mut App) -> Build<SkiaLayout> {
    let screen = screen_mode();
    let compact = mobile_profile() || cfg!(target_os = "android");
    let mut last_size = (0, 0);
    // Match dial backplate after its 80% opacity layer.
    let dial = Color::from_argb(141, 7, 14, 23);
    let hud_text = Color::from_argb(216, 219, 232, 247);
    let ink = Color::from_rgb(230, 238, 247);
    let row = Color::from_argb(245, 31, 48, 65);
    let toggle = |state: Rc<Cell<bool>>, off: &'static str, on: &'static str| {
        let watch = state.clone();
        SkiaButton::new(off)
            .corner_radius(9).font_size(13).height_request(36).width_request(198)
            .background_color(row).text_color(ink)
            .observe(move |me, _: &App| me.set_text(if watch.get() { on } else { off }))
            .on_tapped(move |_, _: &mut App, _| state.set(!state.get()))
    };
    let digit = |place: usize| {
        SkiaButton::new("-").width_request(38).height_request(40).corner_radius(11)
            .accessibility_label(if place == 10 { "Tens" } else { "Ones" })
            .text_color(ink).background_color(row).font_size(19).padding(0)
            .observe(move |me, a: &App| {
                let mark = a.race_mark.get();
                me.set_text(if mark == 0 { "-".to_string() } else { ((mark-1)/place%10).to_string() });
            })
            .on_tapped(move |_, a: &mut App, _| a.edit_digit(place))
    };
    let swatch = |i: usize| {
        let (name, rgb) = PAINTS[i];
        SkiaButton::new("").width_request(38).height_request(38).padding(0).corner_radius(19)
            .accessibility_label(name).font_size(19)
            .background_color(Color::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
            .text_color(if i == 1 || i == 2 { Color::BLACK } else { Color::WHITE })
            .observe(move |me, a: &App| me.set_text(if a.color.get() == i { "•" } else { "" }))
            .on_tapped(move |_, a: &mut App, _| a.choose_color(i))
    };
    let button_width = if compact { 86 } else { 116 };
    let gear = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#dbe8f7" stroke-opacity="0.847" stroke-width="1.8" stroke-linejoin="round">
        <path d="M10 2h4l.6 2.5 2 .9 2.2-1.3 2.7 3-1.4 2.2.7 2 2.2.6-.4 4-2.5.3-1.1 1.7.8 2.2-3.4 2-1.7-1.9-2 .2-1.1 2.1-3.8-1 .1-2.5-1.6-1.3-2.4.5-1.7-3.6 2.1-1.4v-2.1L2 9.5l1.8-3.6 2.4.6 1.7-1.3z"/>
        <circle cx="12" cy="12" r="3.4"/></svg>"##;
    SkiaLayout::new().fill().children((
        scene(a.clone()).fill(),
        Build::new(RoadInput {
            garage: a.garage.clone(), azimuth: a.azimuth.clone(),
            zoom: a.zoom.clone(), controls: a.controls.clone(), anchor: 0., pinch: false,
        }).fill(),
        Build::new(hud::Instruments(a.controls.clone())).fill().input_transparent(true)
            .observe(|me, a: &App| me.set_is_visible(!a.hidden && !a.garage.get())),
        Build::new(hud::Panel(a.panel.clone(), a.controls.insets.clone())).fill().input_transparent(true)
            .observe(|me, a: &App| me.set_is_visible(hud::PANEL && !probe_has("nopanel") && !probe_has("nohud") && !a.hidden && !a.garage.get())),
        SkiaLayout::new()
            .fill()
            .observe(|me, a: &App| {
                me.set_is_visible(!a.hidden && !a.garage.get() && a.controls.finish_ms.get() == 0);
                me.set_padding(a.controls.insets.get());
            })
            .children((
                SkiaLabelFps::new()
                    .horizontal_options(LayoutOptions::End).vertical_options(LayoutOptions::End)
                    .margin((0., 0., 16., 14.)).padding((8, 4, 8, 4)).font_size(12)
                    .observe(move |me, a: &App| {
                        let narrow = a.canvas_width < 490.;
                        me.set_is_visible(!a.settings || (a.canvas_height >= 470. && !narrow));
                        me.set_vertical_options(if narrow { LayoutOptions::Start } else { LayoutOptions::End });
                        me.set_margin((0., if narrow { 62. } else { 0. }, 16., 14.));
                    })
                    .text_color(hud_text)
                    .background_color(Color::from_argb(125, 9, 22, 36)).input_transparent(true),
                SkiaLayout::row()
                    .horizontal_options(LayoutOptions::Center).vertical_options(LayoutOptions::End)
                    .margin((0., 0., 0., 16.)).spacing(6)
                    .observe(move |me, a: &App| {
                        // Shift buttons clear of fixed pedals and FPS on narrow phones.
                        let narrow = a.canvas_width < 490.;
                        me.set_horizontal_options(if narrow && compact { LayoutOptions::Start } else { LayoutOptions::Center });
                        me.set_spacing(if compact && a.canvas_width < 374. { 3. } else { 6. });
                        me.set_margin((if narrow && compact { 84. } else { 0. }, 0., 0., 16.));
                    })
                    .children((
                        SkiaButton::new("Autopilot on")
                            .width_request(button_width).height_request(38).padding((2, 4))
                            .corner_radius(19).font_size(if compact { 12 } else { 13 }).text_color(hud_text).background_color(dial)
                            .observe(move |me, a: &App| {
                                let short = compact && a.canvas_width < 374.;
                                me.set_width_request(if short { 57. } else { button_width as f32 });
                                let labels = if short { ["Auto on", "Auto off"] } else { ["Autopilot on", "Autopilot off"] };
                                me.set_text(labels[a.controls.manual.get() as usize])
                            })
                            .on_tapped(|_, a: &mut App, _| {
                                a.controls.clear();
                                a.controls.manual.set(!a.controls.manual.get());
                            }),
                        SkiaButton::new("Camera")
                            .width_request(if compact { 68 } else { 100 }).height_request(38).padding((2, 4))
                            .corner_radius(19).font_size(if compact { 12 } else { 13 }).text_color(hud_text).background_color(dial)
                            .observe(move |me, a: &App| {
                                let short = compact && a.canvas_width < 374.;
                                me.set_width_request(if short { 48. } else if compact { 68. } else { 100. });
                                let labels = if short { ["Cam A", "Cam B", "Cam C", "Cam D"] }
                                    else { ["Camera A", "Camera B", "Camera C", "Camera D"] };
                                me.set_text(labels[a.controls.camera.get() as usize])
                            })
                            .on_tapped(|_, a: &mut App, _| a.controls.cycle_view()),
                        SkiaButton::new("Weather")
                            .width_request(if compact { 48 } else { 86 }).height_request(38).padding((2, 4))
                            .corner_radius(19).font_size(if compact { 12 } else { 13 })
                            .text_color(hud_text).background_color(dial)
                            .observe(|me, a: &App| me.set_text(a.weather.get().label()))
                            .on_tapped(|_, a: &mut App, _| a.select_weather(a.weather.get().next())),
                        SkiaButton::new("Time")
                            .width_request(if compact { 68 } else { 94 }).height_request(38).padding((2, 4))
                            .corner_radius(19).font_size(if compact { 12 } else { 13 })
                            .text_color(hud_text).background_color(dial)
                            .observe(|me, a: &App| me.set_text(a.time_of_day.get().label()))
                            .on_tapped(|_, a: &mut App, _| a.cycle_time()),
                    )),
                SkiaShape::new().fill().background_color(Color::from_argb(48, 3, 9, 16))
                    .observe(|me, a: &App| {
                        me.set_is_visible(a.settings);
                        // Dims the whole screen, the strips outside the padding too.
                        let i = a.controls.insets.get();
                        me.set_margin((-i.left, -i.top, -i.right, -i.bottom));
                    })
                    .on_tapped(|_, a: &mut App, _| a.settings = false),
                SkiaShape::new().horizontal_options(LayoutOptions::End)
                    .vertical_options(LayoutOptions::Start)
                    .width_request(226).margin((0., 62., 16., 0.)).padding(14)
                    .corner_radius(17).stroke_width(1.).stroke_color(Color::from_argb(76, 179, 208, 234))
                    .background_color(Color::from_argb(246, 12, 25, 40))
                    .observe(|me, a: &App| {
                        me.set_is_visible(a.settings);
                        me.set_margin(if a.canvas_height < 299. { (0., 6., 66., 0.) }
                                      else { (0., 62., 16., 0.) });
                    })
                    .children(SkiaLayout::column().spacing(6)
                        .observe(|me, a: &App| me.set_spacing(if a.canvas_height < 239. { 3. } else { 6. }))
                        .children((
                        SkiaButton::new("Fullscreen")
                            .corner_radius(9).font_size(13).height_request(36).width_request(198)
                            .background_color(row).text_color(ink)
                            .observe(move |me, a: &App| {
                                me.set_is_visible(screen == ScreenMode::Toggle);
                                me.set_text(if a.fullscreen { "Windowed" } else { "Fullscreen" })
                            })
                            .on_tapped(|_, _: &mut App, cx| cx.set_fullscreen(!cx.is_fullscreen())),
                        SkiaLabel::new(screen.help().unwrap_or_default())
                            .width_request(198).font_size(11).text_color(ink)
                            .observe(move |me, _: &App| me.set_is_visible(screen.help().is_some())),
                        SkiaLayout::row().spacing(6).children((
                            toggle(a.pause.clone(), "Pause", "Resume").width_request(96),
                            toggle(a.controls.abs_off.clone(), "ABS on", "ABS off").width_request(96),
                        )),
                        SkiaLayout::row().spacing(6).children((
                            toggle(a.muted.clone(), "Audio on", "Audio off").width_request(96),
                            SkiaButton::new("Race 3 laps").width_request(96).height_request(36)
                                .padding((2,4)).corner_radius(9).font_size(13)
                                .background_color(Color::from_rgb(255,204,66)).text_color(row)
                                .on_tapped(|_,a: &mut App,_| {
                                    a.settings = false;
                                    a.controls.race(&a.pause);
                                }),
                        )),
                        SkiaLayout::new().width_request(198).height_request(50).children((
                            SkiaSlider::new().fill_x().height_request(32).vertical_options(LayoutOptions::End)
                                .slider_height(graphics::DIAL_HEIGHT)
                                .thumb_color(Some(Color::TRANSPARENT))
                                .track_color(Some(Color::TRANSPARENT))
                                .track_selected_color(Some(Color::TRANSPARENT))
                                .min(0).max(3).step(1).end(a.graphics.get() as usize as f32)
                                .accessibility_label("Graphics quality")
                                .on_end_changed(|_, a: &mut App, _, value| {
                                    let level = Graphics::level(value.round() as usize);
                                    if a.graphics.replace(level) != level { level.save(); }
                                }),
                            Build::new(graphics::GraphicsDial(a.graphics.clone())).fill().input_transparent(true),
                        )),
                        SkiaLayout::new().width_request(198).height_request(50)
                            .observe(|me, a: &App| me.set_height_request(if a.canvas_height < 299. { 44. } else { 50. }))
                            .children((
                            SkiaSlider::new().fill_x().height_request(32).vertical_options(LayoutOptions::End)
                                .slider_height(graphics::DIAL_HEIGHT)
                                .thumb_color(Some(Color::TRANSPARENT))
                                .track_color(Some(Color::TRANSPARENT))
                                .track_selected_color(Some(Color::TRANSPARENT))
                                .min(0).max(3).step(1).end(a.shadows.get() as f32)
                                .observe(|me, a: &App| me.set_accessibility_label(format!(
                                    "Shadow softness, {} samples", graphics::SHADOW_TAPS[a.shadows.get()])))
                                .on_end_changed(|_, a: &mut App, _, value| {
                                    let step = (value.round() as usize).min(3);
                                    if a.shadows.replace(step) != step {
                                        #[cfg(target_os = "emscripten")]
                                        App::save_choice("saveCoastShadows", step);
                                    }
                                }),
                            Build::new(graphics::ShadowDial(a.shadows.clone())).fill().input_transparent(true),
                        )),
                        SkiaLabel::new("Build 4")
                            .observe(move |me, a: &App| {
                                me.set_is_visible(a.canvas_height >= 239.);
                                let size = a.scene_size.get();
                                if size != last_size && size.0 > 0 {
                                    last_size = size;
                                    me.set_text(format!("Build 4  \u{b7}  3D {} \u{d7} {}", size.0, size.1));
                                }
                            })
                            .horizontal_options(LayoutOptions::Center).font_size(11)
                            .text_color(Color::from_rgb(156, 178, 199)).input_transparent(true),
                    ))),
                SkiaShape::new().horizontal_options(LayoutOptions::End)
                    .vertical_options(LayoutOptions::Start)
                    .width_request(42).height_request(42).corner_radius(21)
                    .margin((0., 12., 16., 0.)).background_color(dial)
                    .accessibility_label("Settings")
                    .on_tapped(|_, a: &mut App, _| {
                        a.settings = !a.settings;
                        a.controls.clear();
                    })
                    .children(SkiaSvg::from_string(gear).width_request(23).height_request(23)
                        .center().input_transparent(true)),
            )),
        SkiaLayout::new().fill()
            .observe(|me, a: &App| me.set_padding(a.controls.insets.get()))
            .children((
            SkiaLayout::row().horizontal_options(LayoutOptions::Start).vertical_options(LayoutOptions::Start)
                .margin((12.,13.,0.,0.)).spacing(4)
                .observe(|me,a: &App| me.set_is_visible(a.garage.get()))
                .children((
                    digit(10), digit(1),
                    SkiaButton::new("Clear").width_request(65).height_request(40).corner_radius(11)
                        .padding(0).text_color(ink).background_color(dial).font_size(13)
                        .on_tapped(|_,a: &mut App,_| a.edit_digit(0)),
                )),
            SkiaButton::new("Garage")
                .horizontal_options(LayoutOptions::End).vertical_options(LayoutOptions::Start)
                .width_request(84).height_request(40).margin((0.,13.,66.,0.)).corner_radius(20)
                .background_color(dial).text_color(ink).font_size(14)
                .observe(|me, a: &App| {
                    me.set_is_visible(!a.hidden && !a.settings && a.controls.finish_ms.get() == 0);
                    me.set_text(if a.garage.get() { "Back" } else { "Garage" });
                })
                .on_tapped(|_, a: &mut App, _| a.toggle_garage()),
            SkiaShape::new().horizontal_options(LayoutOptions::Center).vertical_options(LayoutOptions::End)
                .width_request(288).margin((0.,0.,0.,12.)).padding(10).corner_radius(23).background_color(row)
                .observe(|me, a: &App| me.set_is_visible(a.garage.get()))
                .children(SkiaLayout::column().spacing(7).children((
                    SkiaLabel::new("Paint").font_size(13).text_color(ink)
                        .horizontal_options(LayoutOptions::Center)
                        .observe(|me,a: &App| me.set_text(format!("Shaka  ·  {}  ·  Drag to rotate", PAINTS[a.color.get()].0))),
                    SkiaLayout::row().spacing(8).children((
                        swatch(0), swatch(1), swatch(2), swatch(3), swatch(4), swatch(5),
                    )),
                ))),
            )),
        #[cfg(any(target_os="android",target_os="ios"))]
        SkiaLayout::new().fill().z_index(20).background_color(Color::from_rgb(8,17,30))
            .observe(|me,a: &App| me.set_is_visible(a.loading.get().is_some()))
            .children(SkiaLayout::column().spacing(12).center().children((
                SkiaLabel::new("C O A S T").font_size(36).text_color(Color::WHITE).center(),
                SkiaLabel::new("Preparing track").font_size(15).text_color(ink).center()
                    .observe(|me,a: &App| {
                        if let Some((ready,total)) = a.loading.get() {
                            if total > 0 { me.set_text(format!("Preparing shaders   {ready} / {total}")); }
                        }
                    }),
            ))),
        std::env::var_os("COAST_CAPTURE")
            .map(|p| {
                Build::new(Capture(Cell::new(0), p.into()))
                    .fill()
                    .input_transparent(true)
                    .z_index(10)
            })
            .into_iter()
            .collect::<Vec<_>>(),
    ))
}
fn ui() -> Ui<App> {
    #[cfg(target_os = "emscripten")]
    let (legacy, view, reflections, air, woodland) = {
        unsafe extern "C" {
            fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32;
        }
        unsafe {
            (emscripten_run_script_int(c"new URLSearchParams(location.search).get('paint')==='legacy'?1:0".as_ptr()) != 0,
             emscripten_run_script_int(c"Number(new URLSearchParams(location.search).get('paintTest'))".as_ptr()).clamp(0, 60) as u8,
             emscripten_run_script_int(c"((p)=>(p.get('probe')==='1'?1:0)+(p.get('ssr')==='1'?2:0)+(p.get('planar')==='0'?0:4))(new URLSearchParams(location.search))".as_ptr()) as u8,
             emscripten_run_script_int(c"Number(new URLSearchParams(location.search).get('atmosphere')??3)".as_ptr()).clamp(0, 3) as u8,
             emscripten_run_script_int(c"new URLSearchParams(location.search).get('forest')==='0'?0:1".as_ptr()) != 0)
        }
    };
    #[cfg(not(target_os = "emscripten"))]
    let (legacy, view, reflections, air, woodland) = (std::env::var_os("COAST_LEGACY_PAINT").is_some(),
        std::env::var("COAST_PAINT_TEST").ok().and_then(|s| s.parse::<u8>().ok()).unwrap_or(0).min(25),
        std::env::var_os("COAST_PROBE").is_some() as u8 | (((std::env::var("COAST_SSR").as_deref() == Ok("1")) as u8) << 1)
            | (((std::env::var("COAST_PLANAR").as_deref() != Ok("0")) as u8) << 2),
        std::env::var("COAST_ATMOSPHERE").ok().and_then(|s| s.parse::<u8>().ok()).unwrap_or(3).min(3),
        std::env::var("COAST_FOREST").as_deref() != Ok("0"));
    let app = App {
        #[cfg(any(target_os="android",target_os="ios"))]
        loading: Rc::new(Cell::new(Some((0,0)))) ,
        air: if matches!(air, 1 | 2) { 3 } else { air },
        time_of_day: Rc::new(Cell::new(if matches!(air, 1 | 2) { TimeOfDay::Sunrise } else { TimeOfDay::Midday })),
        weather: Rc::new(Cell::new(if reflections & 2 != 0 { Weather::Wet } else { Weather::Dry })),
        woodland,
        shafts: Rc::new(Cell::new(air >= 2)),
        reflections: Rc::new(Cell::new(reflections)),
        planar_divisor: 2,
        planar_rivals: None,
        depth_focus: true,
        graphics: Rc::new(Cell::new(Graphics::load())),
        shadows: Rc::new(Cell::new(graphics::load_shadows())),
        legacy_paint: Rc::new(Cell::new(legacy)),
        paint_view: Rc::new(Cell::new(view)),
        hidden: (view != 0 && view < 58) || probe_has("nohud"),
        // Captures of the open panel (`COAST_SETTINGS`).
        settings: std::env::var_os("COAST_SETTINGS").is_some(),
        sharp: Rc::new(Cell::new(view != 0 && view != 24)),
        sound: if cfg!(test) || view != 0 { None } else { sound::Sound::open().map(Rc::new) },
        ..App::default()
    };
    // `COAST_WEATHER=2` starts in rain (dry, wet, rain, snow, fog), for captures.
    #[cfg(not(target_os = "emscripten"))]
    let app = {
        let mut app = app;
        let index = std::env::var("COAST_WEATHER").ok().and_then(|s| s.parse::<usize>().ok());
        if let Some(&mode) = index.and_then(|i| [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow, Weather::Fog].get(i)) {
            app.apply_weather(mode);
        }
        // `COAST_TIME=2` starts at night (TimeOfDay::ALL).
        let time = std::env::var("COAST_TIME").ok().and_then(|s| s.parse::<usize>().ok());
        if let Some(&time) = time.and_then(|i| TimeOfDay::ALL.get(i)) {
            app.time_of_day.set(time);
        }
        app
    };
    #[cfg(target_os = "emscripten")]
    let app = {
        let mut app = app;
        unsafe {
            unsafe extern "C" { fn emscripten_run_script_int(code: *const std::ffi::c_char) -> i32; }
            app.hold_grid = view == 0 && emscripten_run_script_int(
                c"new URLSearchParams(location.search).get('grid')==='1'?1:0".as_ptr()
            ) != 0;
            app.skip_finish = emscripten_run_script_int(
                c"new URLSearchParams(location.search).get('post')==='0'?1:0".as_ptr()
            ) != 0;
            app.depth_focus = emscripten_run_script_int(
                c"new URLSearchParams(location.search).get('dof')==='0'?0:1".as_ptr()
            ) != 0;
            app.analytic_fog = emscripten_run_script_int(
                c"new URLSearchParams(location.search).get('volume')==='0'?1:0".as_ptr()
            ) != 0;
            app.skip_object_motion = emscripten_run_script_int(
                c"new URLSearchParams(location.search).get('motion')==='0'?1:0".as_ptr()
            ) != 0;
            app.planar_divisor = emscripten_run_script_int(
                c"Number(new URLSearchParams(location.search).get('planarDivisor')??(globalThis.coastMobile?3:2))".as_ptr()
            ).clamp(1,4) as u32;
            if view != 0 {
                app.controls.camera.set(emscripten_run_script_int(
                    c"Number(new URLSearchParams(location.search).get('camera')??0)".as_ptr()
                ).clamp(0, 3) as u8);
                let limit = emscripten_run_script_int(
                    c"Number(new URLSearchParams(location.search).get('planarRivals')??-1)".as_ptr()
                );
                app.planar_rivals = usize::try_from(limit).ok();
            }
            let index = emscripten_run_script_int(
                c"globalThis.coastWeather ?? -1".as_ptr());
            if let Some(&preset) = [Weather::Dry, Weather::Wet, Weather::Rain, Weather::Snow, Weather::Fog].get(index as usize) {
                app.apply_weather(preset);
            } else if matches!(index, 5 | 6) {
                app.apply_weather(Weather::Dry);
                app.time_of_day.set(if index == 5 { TimeOfDay::Sunrise } else { TimeOfDay::Sundown });
            }
            if view == 0 {
                let mark = emscripten_run_script_int(c"globalThis.coastMark ?? 0".as_ptr());
                if (0..=100).contains(&mark) { app.race_mark.set(mark as usize); }
            }
            let index = emscripten_run_script_int(
                c"globalThis.coastTime ?? -1".as_ptr());
            if let Some(&time) = TimeOfDay::ALL.get(index as usize) {
                app.time_of_day.set(time);
            }
        }
        app
    };
    // iPhone: the picture runs under the island and the home bar, the HUD stays out of them.
    with_pedals(Ui::new(app, build).mobile_fullscreen(cfg!(target_os = "ios")), mobile_profile() || cfg!(target_os = "android"))
}

fn with_pedals(ui: Ui<App>, mobile: bool) -> Ui<App> {
    let mut owners = [None; 2];
    let ui = if mobile {
        ui.state.controls.pedal_bounds.set(Some([0.; 4]));
        ui.filter_touches(move |a, finger, kind, x, y| {
            use drawnui::PointerKind::*;
            let c = &a.controls;
            let id = Some(finger);
            if kind == Down {
                for (i, owner) in owners.iter_mut().enumerate() {
                    if *owner == id || c.pedals.get() & (4 << i) == 0 {
                        *owner = None;
                        c.pedals.set(c.pedals.get() & !(4 << i));
                    }
                }
                if a.garage.get() || a.settings || a.hidden || c.finish_ms.get() != 0 { return false; }
                let [left, top, width, height] = c.pedal_bounds.get().unwrap();
                if x < left || x >= left + width { return false; }
                for (i, owner) in owners.iter_mut().enumerate() {
                    let dy = y - top - i as f32 * height * (hud::PEDAL_STEP / hud::PEDAL_HEIGHT);
                    if dy >= 0. && dy < height && owner.is_none() {
                        *owner = id;
                        if i == 0 && !a.pause.get() && !c.gas_held() { c.gas_press.set(true); }
                        c.manual.set(true);
                        c.pedals.set(c.pedals.get() | (4 << i));
                        return true;
                    }
                }
            }
            if let Some(i) = owners.iter().position(|&owner| owner == id) {
                if matches!(kind, Up | Cancel) {
                    owners[i] = None;
                    c.pedals.set(c.pedals.get() & !(4 << i));
                }
                return true;
            }
            false
        })
    } else { ui };
    ui.on_canvas_resized(|a, size, cx| {
        // The size the HUD has; full screen on the iPhone the canvas also covers the safe area's strips.
        let i = cx.content_insets();
        a.controls.insets.set(i);
        a.canvas_width = size.width - i.left - i.right;
        a.canvas_height = size.height - i.top - i.bottom;
        // `COAST_FULLSCREEN` starts fullscreen, for frame-rate checks on a computer.
        static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if std::env::var_os("COAST_FULLSCREEN").is_some() && !ASKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            cx.set_fullscreen(true);
        }
    })
        .on_fullscreen_changed(|a, on, _| a.fullscreen = on)
        .on_visibility_changed(|a, visible, _| {
            if let Some(sound) = &a.sound {
                sound.audio.set_paused(!visible);
            }
        })
        .on_window_focus(|a, focus, _| {
            if !focus {
                a.controls.clear();
            }
        })
        .on_key_down(|a, e, cx| {
            if a.controls.finish_ms.get() != 0 && e.key != "KeyR" { return false; }
            if !a.hidden && !e.modifiers().ctrl && !e.modifiers().meta && !e.repeat
                && (e.key == "KeyG" || (a.garage.get() && e.key == "Escape")) {
                a.toggle_garage();
                return true;
            }
            if a.garage.get() {
                match e.key {
                    "ArrowLeft" => a.azimuth.set(a.azimuth.get() - 0.12),
                    "ArrowRight" => a.azimuth.set(a.azimuth.get() + 0.12),
                    _ => return false,
                }
                return true;
            }
            if !e.modifiers().ctrl && !e.modifiers().meta && !e.repeat {
                if e.key == "KeyN" {
                    a.reflections.set(a.reflections.get() ^ 4);
                    return true;
                }
                if e.key == "KeyB" || e.key == "KeyJ" {
                    if e.key == "KeyB" {
                        a.reflections.set(a.reflections.get() ^ 1);
                    } else {
                        a.select_weather(if a.reflections.get() & 2 == 0 { Weather::Wet } else { Weather::Dry });
                    }
                    return true;
                }
                if e.key == "KeyH" && a.air != 0 {
                    a.shafts.set(!a.shafts.get());
                    return true;
                }
                if e.key == "KeyL" {
                    a.legacy_paint.set(!a.legacy_paint.get());
                    return true;
                }
                if a.paint_view.get() != 0 {
                    if let Some(n) = e.key.strip_prefix("Digit").and_then(|s| s.parse::<u8>().ok())
                        && (1..=9).contains(&n)
                    {
                        a.paint_view.set(n);
                    } else if e.key == "BracketRight" {
                        a.paint_view.set(a.paint_view.get() % 17 + 1);
                    } else if e.key == "BracketLeft" {
                        a.paint_view.set((a.paint_view.get() + 15) % 17 + 1);
                    }
                    return true;
                }
            }
            if e.key == "Escape" && a.settings {
                a.settings = false;
                return true;
            }
            if e.key == "KeyH" && !e.repeat && !e.modifiers().ctrl && !e.modifiers().meta {
                a.settings = false;
                a.hidden = !a.hidden;
                return true;
            }
            if e.key == "KeyF" && !e.repeat && !e.modifiers().ctrl && !e.modifiers().meta {
                if screen_mode() == ScreenMode::Toggle {
                    cx.set_fullscreen(!cx.is_fullscreen());
                } else {
                    a.hidden = false;
                    a.settings = true;
                    a.controls.clear();
                }
                return true;
            }
            !e.modifiers().ctrl
                && !e.modifiers().meta
                && a.controls.key(e.key, true, &a.pause, e.repeat)
        })
        .on_key_up(|a, e, _| a.controls.key(e.key, false, &a.pause, false))
        .font_bytes(
            "Default",
            include_bytes!("../../../examples/model3d/assets/OpenSans-Regular.ttf"),
        )
}
pub fn run() {
    // `COAST_WINDOW=915x412` opens the window at a phone's size, for captures.
    let size = std::env::var("COAST_WINDOW").ok()
        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
        .unwrap_or((1152., 648.));
    drawnui::run_sized("Coast / DrawnUI World3D", size.0, size.1, || Box::new(ui()));
}

#[cfg(test)]
#[test]
fn paint_switch_keeps_only_one_coat() {
    let mut m = Material3D { shading: Shading::MetallicRoughness, ..Default::default() };
    for legacy in [false, true, false] {
        paint_finish(&mut m, legacy);
        assert_eq!(m.clearcoat, if legacy { [0., 0.] } else { [0.85, 0.12] });
        assert_eq!(m.reflectivity, if legacy { 0.82 } else { 0.42 });
        assert!(matches!(m.uniforms["lacquer"], Uniform::Float(x) if x == if legacy { 1. } else { 0. }));
    }
}

#[cfg(test)]
#[test]
fn steering_drag_release_pinch_and_keyboard() {
    use drawnui::PointerKind::{Down, Move, Up};
    let mut host = drawnui::testing::Headless::new(ui(), 1152, 648, 1.);
    host.frame();
    let c = host.ui.state.controls.clone();
    let mut touch = |kind, x, t| {
        host.ui.pointer_touch(kind, x, 300., t);
        host.frame_after(16.);
    };
    touch(Down, 400., 10.);
    touch(Move, 367., 30.);
    touch(Move, 350., 40.);
    assert_eq!(c.pan.get(), 1);
    touch(Move, 352., 55.);
    assert_eq!(c.pan.get(), 1);
    touch(Move, 354., 65.);
    assert_eq!(c.pan.get(), 2);
    touch(Move, 350., 75.);
    assert_eq!(c.pan.get(), 1);
    touch(Up, 350., 80.);
    assert_eq!(c.pan.get(), 0);
    c.manual.set(false);
    host.pinch((500., 300.), 80., 160., 200., 12);
    assert!(host.ui.state.zoom.get() > 0.);
    assert!(!c.manual.get());
    assert_eq!(c.pan.get(), 0);
    for key in ["KeyW", "ArrowUp"] {
        c.manual.set(false);
        host.press_key(key);
        assert!(c.manual.get());
    }
}

#[cfg(test)]
#[test]
fn garage_orbits_without_steering_and_keeps_paint() {
    let mut host = drawnui::testing::Headless::new(ui(), 1152, 648, 1.);
    host.frame();
    host.ui.state.pause.set(true);
    host.pan((1044.,33.),(1044.,33.),16.,1);
    assert!(host.ui.state.garage.get());
    let angle = host.ui.state.azimuth.get();
    host.pan((400.,300.),(630.,300.),200.,10);
    assert!((host.ui.state.azimuth.get()-angle).abs()>1.);
    assert_eq!(host.ui.state.controls.pan.get(), 0);
    for (x, expected) in [(31.,11), (73.,12), (128.,0)] {
        host.pan((x,33.),(x,33.),16.,1);
        assert_eq!(host.ui.state.race_mark.get(), expected);
    }
    for i in 0..PAINTS.len() {
        let pos = (461.+46.*i as f32,607.);
        host.pan(pos,pos,16.,1);
        assert_eq!(host.ui.state.color.get(),i);
    }
    host.pan((1044.,33.),(1044.,33.),16.,1);
    assert!(!host.ui.state.garage.get());
    assert!(host.ui.state.pause.get());
    assert_eq!(host.ui.state.color.get(),5);
}

#[test]
fn settings_and_camera_buttons() {
    let mut host = drawnui::testing::Headless::new(ui(), 1152, 648, 1.);
    host.frame();
    // Race never settles, so advance frames explicitly between events.
    fn tap(host: &mut drawnui::testing::Headless<App>, x: f32, y: f32) {
        host.pan((x, y), (x, y), 16., 1);
    }
    tap(&mut host, 1115., 33.);
    assert!(host.ui.state.settings);
    assert!(host.ui.state.depth_focus);
    assert_eq!(host.ui.state.graphics.get(), Graphics::Medium);
    let saved = host.ui.state.adaptive.get();
    for (x, expected) in [(1106., Graphics::Ultra), (941., Graphics::Low), (1051., Graphics::High), (996., Graphics::Medium)] {
        tap(&mut host, x, 237.);
        assert_eq!(host.ui.state.graphics.get(), expected);
        assert_eq!(host.ui.state.adaptive.get(), saved);
        assert!(!host.ui.state.shadow_off.get());
        assert!(!host.ui.state.sharp.get());
    }
    tap(&mut host, 1023., 94.);
    assert_eq!(host.take_fullscreen_request(), Some(true));
    assert!(!host.ui.state.controls.abs_off.get());
    tap(&mut host, 1074., 136.);
    assert!(host.ui.state.controls.abs_off.get());
    assert!(!host.ui.state.pause.get());
    tap(&mut host, 1074., 136.);
    assert!(!host.ui.state.controls.abs_off.get());
    tap(&mut host, 972., 178.);
    assert!(host.ui.state.muted.get());
    tap(&mut host, 972., 178.);
    assert!(!host.ui.state.muted.get());
    tap(&mut host, 300., 200.);
    assert!(!host.ui.state.settings);
    assert_eq!(host.ui.state.time_of_day.get(), TimeOfDay::Midday);
    assert_eq!(host.ui.state.weather.get(), Weather::Dry);
    for mode in [Weather::Wet, Weather::Rain, Weather::Snow, Weather::Fog, Weather::Dry] {
        tap(&mut host, 636., 613.);
        for expected in TimeOfDay::ALL.into_iter().cycle().skip(TimeOfDay::Midday as usize + 1).take(6) {
            tap(&mut host, 734., 613.);
            assert_eq!(host.ui.state.time_of_day.get(), expected);
            assert_eq!(host.ui.state.weather.get(), mode);
        }
        assert_eq!(host.ui.state.weather.get(), mode);
        assert_eq!(host.ui.state.reflections.get() & 2 != 0, matches!(mode, Weather::Wet | Weather::Rain));
    }
    tap(&mut host, 534., 613.);
    assert_eq!(host.ui.state.controls.camera.get(), 1);
    tap(&mut host, 424., 613.);
    assert!(host.ui.state.controls.manual.get());
    tap(&mut host, 1115., 33.);
    tap(&mut host, 1074., 178.);
    assert!(host.ui.state.controls.racing.get());
    assert!(!host.ui.state.settings && !host.ui.state.muted.get());
}

#[cfg(test)]
#[test]
fn reflection_switches_are_independent() {
    let mut host = drawnui::testing::Headless::new(ui(), 1152, 648, 1.);
    let start = host.ui.state.reflections.get();
    for (key, mask) in [("KeyB", 1), ("KeyN", 5), ("KeyJ", 7), ("KeyB", 6), ("KeyJ", 4), ("KeyN", 0)] {
        assert!(host.key_down(key, Default::default()));
        host.key_up(key, Default::default());
        assert_eq!(host.ui.state.reflections.get(), start ^ mask);
    }
}

#[cfg(test)]
#[test]
fn fullscreen_round_trip() {
    let mut host = drawnui::testing::Headless::new(ui(), 1152, 648, 1.);
    for state in [true, false] {
        assert!(host.key_down("KeyF", Default::default()));
        assert_eq!(host.take_fullscreen_request(), Some(state));
        host.fullscreen(state);
        host.key_up("KeyF", Default::default());
    }
}

#[cfg(all(test, feature = "coast-sksl"))]
#[test]
fn shared_kernels_compile_as_sksl() {
    for source in [
        coast_kernel!("beam"),
        coast_kernel!("shaft"),
        coast_kernel!("contact"),
        coast_kernel!("paint"),
        include_str!("shared/ripple.sksl"),
        include_str!("shared/headlamp.sksl"),
        include_str!("shared/vinyl.sksl"),
        include_str!("shared/surface.sksl"),
        coast_kernel!("sky"),
        include_str!("shared/morning.sksl"),
        include_str!("shared/woodland.sksl"),
        coast_kernel!("wheel"),
    ] {
        let code = format!("{source}\nhalf4 main(float2 p) {{ return half4(1); }}");
        drawnui::skia::RuntimeEffect::make_for_shader(&code, None).unwrap();
    }
}


#[cfg(test)]
#[test]
fn pedals_and_steering_work_in_either_order() {
    use drawnui::PointerKind::*;
    let mut h = drawnui::testing::Headless::new(with_pedals(ui(), true), 844, 390, 1.);
    h.frame();
    let c = h.ui.state.controls.clone();
    let [x, y, w, hgt] = c.pedal_bounds.get().unwrap();
    let x = x + w * 0.5;
    let y = y + hgt * 0.5;
    h.ui.pointer_touch(Down, x, y, 10.);
    h.ui.pointer_finger(2, Down, 500., 180., 20.);
    h.ui.pointer_finger(2, Move, 450., 180., 30.);
    h.ui.pointer_finger(2, Move, 430., 180., 40.);
    h.frame_after(50.);
    assert!(c.gas_held() && c.manual.get());
    assert_eq!(c.pan.get(), 1);
    h.ui.pointer_finger(2, Move, 434., 180., 55.);
    h.frame_after(10.);
    assert!(c.gas_held());
    assert_eq!(c.pan.get(), 2);
    h.ui.pointer_touch(Up, x, y, 60.);
    h.ui.pointer_finger(2, Move, 505., 180., 70.);
    h.frame_after(30.);
    assert!(!c.gas_held());
    assert_eq!(c.pan.get(), 2);
    h.ui.pointer_finger(2, Up, 505., 180., 90.);
    h.ui.pointer_touch(Down, 500., 180., 100.);
    h.ui.pointer_finger(3, Down, x, y + hud::PEDAL_STEP, 110.);
    h.ui.pointer_touch(Move, 450., 180., 120.);
    h.ui.pointer_touch(Move, 430., 180., 130.);
    h.frame_after(60.);
    assert!(c.braking());
    assert_eq!(c.pan.get(), 1);
    h.ui.pointer_finger(3, Cancel, x, y, 140.);
    h.ui.pointer_touch(Up, 430., 180., 150.);
    h.frame_after(30.);
    assert!(!c.braking());
    assert_eq!(c.pan.get(), 0);
}

/// iPhone: the canvas covers the island and the home bar, the HUD sits where it sits in a window
/// of the safe area's size.
#[cfg(test)]
#[test]
fn full_screen_keeps_the_hud_in_the_safe_area() {
    use drawnui::{App as _, PointerKind::{Down, Up}};
    let mut host = drawnui::testing::Headless::new(with_pedals(ui(), true).mobile_fullscreen(true), 874, 402, 1.);
    host.ui.safe_insets(drawnui::Thickness::new(62., 0., 62., 20.));
    host.frame();
    let [left, top, ..] = host.ui.state.controls.pedal_bounds.get().unwrap();
    assert_eq!([left, top], [62. + 8., 382. - 182.]);
    assert_eq!([host.ui.state.canvas_width, host.ui.state.canvas_height], [750., 382.]);
    let mut tap = |x: f32, y: f32| {
        host.ui.pointer(Down, x, y, 10.);
        host.ui.pointer(Up, x, y, 30.);
        host.frame_after(50.);
        host.ui.state.settings
    };
    // The settings button, then the dimmed picture beside the panel.
    assert!(tap(874. - 62. - 16. - 21., 12. + 21.));
    assert!(!tap(300., 150.));
}

#[cfg(test)]
#[test]
fn pedal_targets_keep_point_size() {
    for (w, h, scale) in [(320, 640, 1.), (844, 390, 2.), (390, 844, 3.), (1024, 768, 1.)] {
        let mut host = drawnui::testing::Headless::new(
            with_pedals(ui(), true), w * scale as i32, h * scale as i32, scale,
        );
        host.frame();
        let [left, top, width, height] = host.ui.state.controls.pedal_bounds.get().unwrap();
        assert_eq!([left / scale, top / scale, width / scale, height / scale],
                   [8., h as f32 - 182., 72., 84.]);
    }
}

/// The antialiasing asked for comparisons: `msaa4`, `msaa2`, `smaa`, `msaa4+smaa` or `none`, and
/// optionally a graphics level, comma separated (`ultra,msaa4+smaa`) (Android
/// `adb shell setprop debug.drawnui.aa ...`, elsewhere `DRAWNUI_AA`); empty = the preset's own.
fn aa_mode() -> String {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
        }
        let mut value = [0u8; 92];
        // SAFETY: the value buffer is PROP_VALUE_MAX (92) bytes.
        let n = unsafe { __system_property_get(c"debug.drawnui.aa".as_ptr(), value.as_mut_ptr().cast()) };
        String::from_utf8_lossy(&value[..n.max(0) as usize]).trim().to_string()
    }
    #[cfg(not(target_os = "android"))]
    std::env::var("DRAWNUI_AA").unwrap_or_default()
}

/// Puts the asked antialiasing over the preset's; nothing when none was asked.
fn apply_aa(w: &mut World3D, aa: &str) {
    for t in aa.split(',') { match t.trim() {
        "msaa4" => (w.msaa, w.msaa_samples, w.smaa) = (true, 4, false),
        "msaa2" => (w.msaa, w.msaa_samples, w.smaa) = (true, 2, false),
        "smaa" => (w.msaa, w.smaa) = (false, true),
        "msaa4+smaa" => (w.msaa, w.msaa_samples, w.smaa) = (true, 4, true),
        "none" => (w.msaa, w.smaa) = (false, false),
        _ => {}
    } }
}

/// Fingerprint of every GLSL file the Vulkan shader pack is built from (the add-on's and the
/// app's), FNV-1a over path and bytes in path order, line ends normalized.
#[cfg(test)]
fn shader_sources_hash() -> u64 {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "glsl" || x == "vert" || x == "frag") {
                out.push(p);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&root.join("src"), &mut files);
    walk(&root.join("examples/coast"), &mut files);
    let mut names: Vec<_> = files.iter().map(|p| (p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), p)).collect();
    names.sort();
    let mut h = 0xcbf29ce484222325u64;
    for (name, p) in names {
        let text = std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
        for b in name.bytes().chain([0]).chain(text.bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Fails when a shader source changed after `shared/coast.vkpack` was made: regenerate the pack
/// (dev/coast-shaders/README.md), then write the hash this test prints into
/// `shared/coast.vkpack.sources`.
#[cfg(test)]
#[test]
fn vulkan_shader_pack_is_current() {
    let stamp = include_str!("shared/coast.vkpack.sources").trim();
    let now = format!("{:016x}", shader_sources_hash());
    assert_eq!(stamp, now, "coast.vkpack is older than its shader sources: regenerate it, then put {now} in shared/coast.vkpack.sources");
}

/// Whether the comma-separated bench probe list names `token`.
fn probe_has(token: &str) -> bool {
    coast_probe().split(',').any(|t| t.trim() == token)
}

/// Bench-only probe switch (COAST_BENCH builds, Android `adb shell setprop debug.coast.probe
/// <name>`): "fixed" (3D scale held at 60 %), "scale30", "nohud", "sky". Empty in other builds.
fn coast_probe() -> &'static str {
    static PROBE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PROBE.get_or_init(|| {
        if option_env!("COAST_BENCH") != Some("1") && !hud::PANEL {
            return String::new();
        }
        #[cfg(target_os = "android")]
        {
            unsafe extern "C" {
                fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
            }
            let mut value = [0u8; 92];
            // SAFETY: the value buffer is PROP_VALUE_MAX (92) bytes.
            let n = unsafe { __system_property_get(c"debug.coast.probe".as_ptr(), value.as_mut_ptr().cast()) };
            String::from_utf8_lossy(&value[..n.max(0) as usize]).trim().to_string()
        }
        #[cfg(not(target_os = "android"))]
        std::env::var("COAST_PROBE").unwrap_or_default()
    })
}
