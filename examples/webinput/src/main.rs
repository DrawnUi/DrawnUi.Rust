//! Text input in the browser, checked by `dev/web-input.mjs`: a text field between two buttons, and
//! a label that shows what the field holds. Keyboard (Tab, Enter) and mouse reach the field.

use drawnui::prelude::*;

#[derive(Default)]
struct App {
    text: String,
    editor: Handle<SkiaEditor>,
    panel: bool,
    hidden: Handle<SkiaEditor>,
}

fn build(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().spacing(16).padding(24).children((
        SkiaButton::new("Before"),
        // Focuses the field from code, as a "Rename" button does.
        SkiaButton::new("Edit").on_tapped(|_me, app: &mut App, cx| cx.focus(Some(app.editor))),
        SkiaEditor::new()
            .placeholder_text("Name")
            .width_request(240)
            .accessibility_label("Name")
            .on_text_changed(|_me, app: &mut App, _cx, text| app.text = text.to_string())
            .assign(&mut app.editor),
        SkiaButton::new("After"),
        // A field that shows only after a key press, focused in the same key event (a menu row
        // opening a name panel).
        SkiaButton::new("Open panel").on_tapped(|_me, app: &mut App, cx| {
            app.panel = true;
            cx.focus(Some(app.hidden));
        }),
        SkiaEditor::new()
            .placeholder_text("Panel name")
            .width_request(240)
            .accessibility_label("Panel name")
            .is_visible(false)
            .observe(|me, app: &App| me.set_is_visible(app.panel))
            .on_text_changed(|_me, app: &mut App, _cx, text| app.text = text.to_string())
            .assign(&mut app.hidden),
        SkiaLabel::new("").font_size(18).text_color(Color::WHITE).accessibility_role(Aria::TEXT).observe(|me, app: &App| me.set_text(format!("typed:{}", app.text))),
    ))
}

fn main() {
    drawnui::run("Web input", || {
        Box::new(
            Ui::new(App::default(), build)
                .font("Default", "assets/OpenSans-Regular.ttf")
                .default_accessibility_role::<SkiaButton>(Aria::BUTTON)
                .background(Color::from_rgb(18, 18, 24)),
        )
    });
}
