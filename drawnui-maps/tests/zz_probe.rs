use drawnui::prelude::*;
use drawnui::testing::Headless;
#[derive(Default)] struct App { s: Handle<SkiaShape>, r: Handle<SkiaLayout> }
#[test] fn probe() {
    let ui = Ui::new(App::default(), |a: &mut App| SkiaLayout::new().fill().children((
        SkiaShape::new().margin(12.0).padding(12.0).horizontal_options(LayoutOptions::Start).vertical_options(LayoutOptions::Start).assign(&mut a.s)
            .children((SkiaLayout::column().spacing(10.0).horizontal_options(LayoutOptions::Start).children((
                SkiaLabel::new("Maps").font_size(20.0),
                SkiaLayout::wrap().spacing(8.0).assign(&mut a.r).children((0..5).map(|i| SkiaButton::new(["Belgrade","Paris","London","New York","Tokyo"][i])).collect::<Vec<_>>()),
            )),)),)));
    let mut h = Headless::new(ui, 1080, 2000, 3.0); h.settle();
    let st = &h.ui.state; let (s,r)=(st.s,st.r); let mut cx = h.ui.tree.cx();
    println!("shape {:?}", cx.any_mut(ControlId::from(s)).unwrap().base().rect);
    println!("wrap {:?}", cx.any_mut(ControlId::from(r)).unwrap().base().rect);
}
