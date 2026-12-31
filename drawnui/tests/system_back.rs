//! The system's Back (Android): an open popup window (context menu, dropdown) closes first, then
//! the shell goes back.

use drawnui::prelude::*;
use drawnui::testing::Headless;

#[derive(Default)]
struct App {
    shell: Handle<SkiaShell>,
}

#[test]
fn back_closes_an_open_popup_window_before_the_shell_goes_back() {
    let ui = Ui::new(App::default(), |app: &mut App| SkiaShell::new().assign(&mut app.shell).root(SkiaLayout::column().fill()));
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.settle();
    let shell = host.ui.state.shell;
    host.ui.tree.cx().open_popup(shell, SkiaLayout::new().width_request(100).height_request(50), PopupOptions { animated: false, ..Default::default() });
    host.settle();
    let menu = host.ui.tree.cx().open_popup_window(SkiaLayout::new().width_request(80).height_request(40), shell, PopupWindowOptions::default());
    host.settle();

    assert!(host.ui.system_back());
    host.settle();
    assert!(!host.ui.tree.cx().is_popup_window_open(menu));
    assert_eq!(host.ui.tree.get_mut(shell).unwrap().popups_count(), 1, "the shell's popup stays");

    assert!(host.ui.system_back());
    host.settle();
    assert_eq!(host.ui.tree.get_mut(shell).unwrap().popups_count(), 0);
    assert!(!host.ui.system_back(), "nothing left: the system has Back");
}
