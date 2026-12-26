// A still SkiaModel3D gets a color shader 1.5 s after start, with no input. The model must come
// back by itself once the new program is built. Prints "ColorCheck model pixels N" from a picture
// taken at 4.5 s (0 = the model stayed away). In the browser: examples/ahead with `?CHECK=color`.
use drawnui::prelude::*;
use drawnui_add3d::prelude::*;

const CHECKER: &str = "
uniform float2 iResolution;
uniform float2 iOffset;
half4 main(float2 fragCoord) {
    float2 p = (fragCoord - iOffset) / iResolution;
    float c = mod(floor(p.x * 8.0) + floor(p.y * 4.0), 2.0);
    return half4(mix(half3(0.95, 0.72, 0.2), half3(0.18, 0.36, 0.9), c), 1.0);
}";

#[derive(Default)]
struct State {
    model: Handle<SkiaModel3D>,
}

pub fn main() {
    drawnui::run_sized("ColorCheck", 400., 400., || {
        let mut started = false;
        Box::new(
            Ui::new(State::default(), |s| {
                let cube = Model3D::new().part("box", Mesh3D::cuboid(1.0, 1.0, 1.0), Color::from_rgb(28, 26, 34));
                SkiaLayout::new().fill().background_color(Color::from_rgb(255, 255, 255)).children(
                    SkiaModel3D::from_model(&cube).view_angles(30.0, 20.0).fill().assign(&mut s.model),
                )
            })
            .on_canvas_resized(move |s: &mut State, _, cx| {
                if started {
                    return;
                }
                started = true;
                cx.after(s.model, 1500., |s: &mut State, cx| {
                    if let Some(mut m) = cx.get_mut(s.model) {
                        m.set_color_shader(Some(CHECKER));
                    }
                    eprintln!("ColorCheck shader set");
                });
                cx.after(s.model, 4500., |_: &mut State, cx| {
                    cx.take_screenshot(|_: &mut State, shot, _| {
                        // Pixels clearly off the white background: the cube's checker colors.
                        let n = shot.rgba.chunks(4).filter(|p| p[0] < 200 || p[2] < 200).count();
                        eprintln!("ColorCheck model pixels {n} of {}", shot.width * shot.height);
                    });
                });
            }),
        )
    });
}
