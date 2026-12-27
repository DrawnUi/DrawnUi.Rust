//! Keyboard and screen readers use the pointer's input eligibility (.NET KeyboardInputEligibilityTests):
//! a control no tap reaches (input transparent itself or an ancestor, children locked by an
//! ancestor) is no Tab stop, is not activated and takes no keys; it still reports its state.

use drawnui::prelude::*;
use drawnui::testing::Headless;
use drawnui::{AccessibilityNode, ControlId};

const FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/bench/assets/OpenSans-Regular.ttf"));
const INTERVAL: f64 = drawnui::ACCESSIBILITY_INTERVAL_MS;

#[derive(Default)]
struct App {
    remove: Handle<SkiaSwitch>,
    group: Handle<SkiaLayout>,
    slider: Handle<SkiaSlider>,
}

fn host(build: impl FnOnce(&mut App) -> Build<SkiaLayout>) -> Headless<App> {
    let ui = Ui::new(App::default(), build).font_bytes("Default", FONT);
    let mut host = Headless::new(ui, 400, 300, 1.0);
    host.ui.set_accessibility_enabled(true);
    host.ui.set_keyboard_navigation(true);
    host.settle();
    host.frame_after(INTERVAL);
    host
}

fn node(host: &Headless<App>, id: impl Into<ControlId>) -> AccessibilityNode {
    let id = id.into();
    host.ui.accessibility_nodes().iter().find(|n| n.control == id).cloned().unwrap_or_else(|| panic!("no node {id:?}"))
}

fn toggled(host: &Headless<App>, id: impl Into<ControlId>) -> bool {
    host.ui.tree.find::<SkiaToggle>(id.into()).unwrap().p.is_toggled
}

fn end(host: &Headless<App>) -> f32 {
    host.ui.tree.find::<SkiaSlider>(ControlId::from(host.ui.state.slider)).unwrap().p.end
}

fn premium_page(app: &mut App) -> Build<SkiaLayout> {
    SkiaLayout::column().fill().children((
        // A card's remove switch that is shown but not hit-testable.
        SkiaSwitch::new().width_request(60).height_request(30).input_transparent(true).assign(&mut app.remove),
        // A premium-locked group: dimmed and not hit-testable; the slider inside is a node.
        SkiaLayout::column().fill_x().opacity(0.35).input_transparent(true).assign(&mut app.group).children(
            SkiaSlider::new().width_request(300).height_request(40).min(0).max(10).step(1).end(5).assign(&mut app.slider),
        ),
    ))
}

#[test]
fn input_transparent_on_the_control_or_an_ancestor_blocks_tab_activation_and_keys_and_flips_back() {
    let mut host = host(premium_page);
    let (remove, slider, group) = (host.ui.state.remove, host.ui.state.slider, host.ui.state.group);
    assert!(!node(&host, remove).can_interact);
    host.ui.accessibility_activate(node(&host, remove).id);
    host.settle();
    assert!(!toggled(&host, remove), "not activated");
    assert!(!node(&host, slider).can_interact);
    host.ui.accessibility_adjust(node(&host, slider).id, true);
    assert_eq!(end(&host), 5.0, "no keys");
    host.press_key("Tab");
    assert_eq!(host.ui.accessibility_focused(), None, "no Tab stop");

    // Premium starts: the group takes input again, and the snapshot follows.
    host.ui.tree.cx().get_mut(group).unwrap().set_input_transparent(false);
    host.frame_after(INTERVAL);
    assert!(node(&host, slider).can_interact);
    host.ui.accessibility_adjust(node(&host, slider).id, true);
    assert_eq!(end(&host), 6.0);
    host.press_key("Tab");
    assert_eq!(host.ui.accessibility_focused(), Some(slider.into()));
}

#[test]
fn children_locked_by_enabled_or_pass_none_are_not_usable_pass_tap_still_is() {
    for (lock, usable) in [(LockTouch::Enabled, false), (LockTouch::PassNone, false), (LockTouch::PassTap, true), (LockTouch::Disabled, true)] {
        let mut host = host(|app| {
            SkiaLayout::column().fill().assign(&mut app.group).lock_children_gestures(lock).children(
                SkiaSwitch::new().width_request(60).height_request(30).assign(&mut app.remove),
            )
        });
        let remove = host.ui.state.remove;
        assert_eq!(node(&host, remove).can_interact, usable, "{lock:?}");
        host.ui.accessibility_activate(node(&host, remove).id);
        host.settle();
        assert_eq!(toggled(&host, remove), usable, "{lock:?} activation");
        if !usable {
            // Unlocked at run time: usable again.
            let group = host.ui.state.group;
            host.ui.tree.cx().get_mut(group).unwrap().set_lock_children_gestures(LockTouch::Disabled);
            host.frame_after(INTERVAL);
            assert!(node(&host, remove).can_interact, "{lock:?} unlocked");
        }
    }
}

#[test]
fn a_control_that_takes_no_input_still_reports_its_state() {
    let host = host(|app| {
        SkiaLayout::column().fill().children(
            SkiaSwitch::new().width_request(60).height_request(30).is_toggled(true).input_transparent(true).assign(&mut app.remove),
        )
    });
    let n = node(&host, host.ui.state.remove);
    assert_eq!((n.can_interact, n.is_pressed), (false, Some(true)));
}

#[test]
fn a_slider_no_drag_reaches_takes_no_arrow_keys_but_still_a_tab_stop() {
    // .NET CanAdjust / Key: CanReceiveGesture(Panning). PassTap lets taps through, not drags.
    for (lock, moves) in [(LockTouch::PassTap, false), (LockTouch::PassTapAndLongPress, false), (LockTouch::Disabled, true)] {
        let mut host = host(|app| {
            SkiaLayout::column().fill().assign(&mut app.group).lock_children_gestures(lock).children(
                SkiaSlider::new().width_request(300).height_request(40).min(0).max(10).step(1).end(5).assign(&mut app.slider),
            )
        });
        let slider = host.ui.state.slider;
        host.press_key("Tab");
        assert_eq!(host.ui.accessibility_focused(), Some(slider.into()), "{lock:?} Tab stop");
        host.press_key("ArrowRight");
        host.ui.accessibility_adjust(node(&host, slider).id, true);
        assert_eq!(end(&host), if moves { 7.0 } else { 5.0 }, "{lock:?}");
    }
}
