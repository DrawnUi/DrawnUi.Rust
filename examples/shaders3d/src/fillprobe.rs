//! Probe (branch add3d-fillprobe only, never merged): full-screen lit 2D layers, frame time per
//! light count, to logcat (tag fillprobe). Steps: 1 layer x 1/2/4/8 lights, then 4 layers x 1/2/4/8.
//! Each step holds 8 s; "hold" is logged at its start, the numbers at its end (first 2 s not counted).
//! Take a screenshot between a step's "hold" line and its result line.
use drawnui::prelude::*;

const BUMPS: &str = "
uniform float2 iResolution;
uniform float2 iOffset;
half4 main(float2 fragCoord) {
    float2 uv = (fragCoord - iOffset) / iResolution;
    float2 w = uv * 40.0;
    float3 n = normalize(float3(cos(w.x) * 0.4, sin(w.y) * 0.4, 1.0));
    float3 at = fieldFromScreen(fragCoord - iOffset, 0.0);
    float3 lit = lightSurface(at, n, fieldToEye(), toLinear(float3(0.6, 0.5, 0.4)), 0.5);
    return half4(half3(fromLinear(lit)), 1.0);
}";

const LAYERS: usize = 4;
const COUNTS: [usize; 4] = [1, 2, 4, 8];

fn log(text: &str) {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let text = std::ffi::CString::new(text).unwrap_or_default();
        unsafe { __android_log_write(4, c"fillprobe".as_ptr(), text.as_ptr()) };
    }
    #[cfg(not(target_os = "android"))]
    println!("fillprobe {text}");
}

fn lights(n: usize, t: f64) -> Vec<Light> {
    let mut v = vec![Light::Sky { top: Color::from_rgb(30, 34, 52), bottom: Color::from_rgb(10, 8, 14) }];
    for i in 0..n {
        let a = t / 1000.0 + i as f64;
        v.push(Light::Point { position: [500.0 + 400.0 * a.cos() as f32, 900.0 + 600.0 * a.sin() as f32, 120.0], color: Color::from_rgb(255, 210, 150), intensity: 1.5, range: 900.0 });
    }
    v
}

#[derive(Default)]
struct P {
    layers: Vec<Handle<SkiaLayout>>,
}

pub fn run() {
    drawnui::run_sized("fillprobe", 400.0, 800.0, || {
        let mut built = Vec::new();
        let mut ui = Ui::new(P::default(), |p: &mut P| {
            let layers: Vec<_> = (0..LAYERS)
                .map(|_| {
                    let mut h = Handle::default();
                    let mut e = SkiaShaderEffect::new().shader_code(format!("{LIGHTS_SKSL}{BUMPS}")).use_background(UseBackground::Never).auto_create_input_texture(false);
                    e.set_lights(&lights(1, 0.0), (0.0, 0.0), 1.0, 30.0);
                    let b = SkiaLayout::new().fill().visual_effect(e).assign(&mut h);
                    p.layers.push(h);
                    b
                })
                .collect();
            built = p.layers.clone();
            SkiaLayout::new().fill().children(layers)
        });
        let handles = built;
        let first = handles[0];
        // step = (visible layers 1 or LAYERS) x light count; 8 s each, first 2 s of a step not counted
        let mut step = 0usize;
        let mut step_start = -1.0f64;
        let mut last = 0.0f64;
        let mut times: Vec<f64> = Vec::new();
        let mut announced = usize::MAX;
        let _ = ui.tree.cx().action_on_tick(first, move |t, cx| {
            if step_start < 0.0 {
                step_start = t;
            }
            let steps = 2 * COUNTS.len();
            let (visible, n) = if step < steps { (if step < COUNTS.len() { 1 } else { LAYERS }, COUNTS[step % COUNTS.len()]) } else { (1, 1) };
            if step < steps && announced != step {
                announced = step;
                log(&format!("hold step={step} layers={visible} lights={n}"));
            }
            if t - step_start > 2000.0 && last > 0.0 {
                times.push(t - last);
            }
            last = t;
            if t - step_start > 8000.0 && step < steps {
                times.sort_by(|a, b| a.total_cmp(b));
                let med = times.get(times.len() / 2).copied().unwrap_or(0.0);
                let p90 = times.get(times.len() * 9 / 10).copied().unwrap_or(0.0);
                log(&format!("layers={visible} lights={n} frames={} median_ms={med:.2} p90_ms={p90:.2}", times.len()));
                times.clear();
                step += 1;
                step_start = t;
                if step == steps {
                    log("done");
                }
            }
            let ls = lights(n, t);
            for (i, &h) in handles.iter().enumerate() {
                if let Some(mut l) = cx.get_mut(h) {
                    l.set_is_visible(i < visible);
                    if let Some(e) = l.effect_mut::<SkiaShaderEffect>() {
                        e.set_lights(&ls, (0.0, 0.0), 1.0, 30.0);
                    }
                }
            }
        });
        Box::new(ui.show_fps(false))
    });
}
