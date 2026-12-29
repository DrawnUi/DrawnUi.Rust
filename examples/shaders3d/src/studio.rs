//! Environment lighting: an HDR panorama lights the models from every side and shows in what they
//! mirror. A row of spheres goes from polished to matte, paint above and gold below; a brass vase
//! turns beside them. Two panoramas (a photo studio, an open sky) or none, the lights' sky then.

use std::cell::RefCell;

use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

use crate::{ACCENT, App, QUIET, caption, tiles};

/// The panoramas: the buttons' captions and their files (Poly Haven, CC0).
const PANORAMAS: [(&str, &str); 2] = [("Studio", "assets/studio.hdr"), ("Sky", "assets/outdoor.hdr")];
/// Spheres per row; their roughness goes 0 to 1 across.
const ACROSS: usize = 5;

thread_local! {
    /// The panoramas once their files arrived, and the choice (0 none, 1.. a panorama).
    static ENVS: RefCell<(Vec<Option<EnvironmentImage>>, usize)> = RefCell::new((vec![None; PANORAMAS.len()], 1));
}

fn spheres() -> Model3D {
    let mut m = Model3D::new();
    for i in 0..ACROSS {
        let rough = i as f32 / (ACROSS - 1) as f32;
        let x = (i as f32 - (ACROSS - 1) as f32 * 0.5) * 1.2;
        m = m.part(format!("paint{i}"), Mesh3D::sphere(0.5), Color::from_rgb(200, 40, 40)).surface(0.0, rough).at(x, 0.6, 0.0);
        m = m.part(format!("gold{i}"), Mesh3D::sphere(0.5), Color::from_rgb(255, 196, 86)).surface(1.0, rough).at(x, -0.6, 0.0);
    }
    m
}

pub(crate) fn page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill_x().spacing(14).padding(20).children((
        SkiaLabel::new("Environment").font_size(20).text_color(Color::WHITE).horizontal_options(LayoutOptions::Center),
        tiles(780.0).children((
            SkiaLayout::column().width_request(460).horizontal_options(LayoutOptions::Center).spacing(6).children((
                SkiaModel3D::from_model(&spheres())
                    .camera(Camera3D::new([0.0, 0.0, 7.4], [0.0, 0.0, 0.0], 40.0, 0.1, 100.0))
                    .tone_mapping(ToneMapping::AcesFilmic)
                    .width_request(460)
                    .height_request(280)
                    .fill_gradient(SkiaGradient::new(GradientType::Linear, [Color::from_rgb(30, 34, 52), Color::from_rgb(64, 70, 96)]).angle(0.0))
                    .accessibility_role(Aria::IMG)
                    .accessibility_label("Two rows of spheres, red paint above and gold below, from polished on the left to matte on the right")
                    .assign(&mut app.studio_spheres),
                caption("Polished to matte, left to right: red paint above, gold below."),
            )),
            SkiaLayout::column().width_request(300).horizontal_options(LayoutOptions::Center).spacing(6).children((
                SkiaModel3D::from_url("assets/brass_vase.glb")
                    .tone_mapping(ToneMapping::AcesFilmic)
                    .auto_rotate(20.0)
                    .width_request(300)
                    .height_request(280)
                    .fill_gradient(SkiaGradient::new(GradientType::Linear, [Color::from_rgb(30, 34, 52), Color::from_rgb(64, 70, 96)]).angle(0.0))
                    .accessibility_role(Aria::IMG)
                    .accessibility_label("A brass vase turning slowly")
                    .assign(&mut app.studio_vase),
                caption("Brass vase, Poly Haven (CC0)."),
            )),
        )),
        SkiaLayout::row()
            .spacing(8)
            .horizontal_options(LayoutOptions::Center)
            .children((env_button("Lights only", 0), env_button(PANORAMAS[0].0, 1), env_button(PANORAMAS[1].0, 2))),
        caption("The panorama lights the models from all around; polished parts mirror it."),
    ))
}

/// One choice of panorama: filled while it is on.
fn env_button(caption: &str, choice: usize) -> Build<SkiaButton> {
    SkiaButton::new(caption)
        .accessibility_role(Aria::BUTTON)
        .observe(move |me, app: &App| {
            me.set_background_color(if app.studio_env == choice { ACCENT } else { QUIET });
            me.set_accessibility_is_pressed(Some(app.studio_env == choice));
        })
        .on_tapped(move |_me, app: &mut App, cx| {
            app.studio_env = choice;
            ENVS.with(|e| e.borrow_mut().1 = choice);
            apply(cx, [app.studio_spheres.into(), app.studio_vase.into()]);
        })
}

/// The chosen panorama on both models (none while its file is on its way).
fn apply(cx: &mut Cx, models: [ControlId; 2]) {
    let env = ENVS.with(|e| {
        let e = e.borrow();
        e.1.checked_sub(1).and_then(|k| e.0[k].clone())
    });
    for id in models {
        if let Some(mut m) = cx.find_mut::<SkiaModel3D>(id) {
            m.set_environment(env.clone().map(|image| Environment { background: true, ..Environment::new(image) }));
        }
    }
}

/// The panorama the example opened with (S3D_ENV 0 = none) and the panoramas' files.
pub(crate) fn start(cx: &mut Cx, app: &App) {
    let models = [app.studio_spheres.into(), app.studio_vase.into()];
    ENVS.with(|e| e.borrow_mut().1 = app.studio_env);
    for (k, (_, file)) in PANORAMAS.iter().enumerate() {
        cx.fetch_bytes(file, move |cx, bytes| {
            if bytes.is_empty() {
                return;
            }
            // 1k wide: plenty for reflections on a phone, read off the frame.
            ENVS.with(|e| e.borrow_mut().0[k] = Some(EnvironmentImage::from_hdr(bytes, 1024)));
            apply(cx, models);
        });
    }
}
