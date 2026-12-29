---
name: drawnui-rust-menu
description: Adding a desktop-grade app menu to any DrawnUI for Rust (`drawnui` crate) app - a menu bar with dropdowns in popup windows when the window is wide, a hamburger drawer holding every menu when narrow, submenus, checked switches, dimmed lines, mouse hover, the keyboard (Alt alone or F10 onto the bar, Alt + letter, arrows, Enter, Escape one level), screen readers, translated titles with one access letter each, the web build, headless tests, and the traps found building it. Copy source - DrawnCPC `drawncpc/src/menu.rs` (one self-contained file). Load before adding or changing an app menu in any Rust DrawnUI app.
---
<!-- Copy of skills/drawnui-rust-menu in https://github.com/DrawnUi/DrawnUi.Skills: edit it there, this file is overwritten. -->


# App menu for DrawnUI for Rust apps

Load `drawnui-rust` (popup windows, "Desktop menu bar", "App menu: bar when wide, hamburger drawer
when narrow") and `desktop-app-ux` (menu-bar norm for desktop apps) with this one. This skill is the recipe:
which file to copy, how to wire it, what to change, and the traps.

## Two working implementations

| | DrawnCPC | HelloRust |
|---|---|---|
| File | [`drawncpc/src/menu.rs`](https://github.com/taublast/DrawnCPC/blob/main/drawncpc/src/menu.rs) (1218 lines) | [`examples/hellorust/src/app_menu.rs`](https://github.com/DrawnUi/DrawnUi.Rust/blob/main/examples/hellorust/src/app_menu.rs) (1342 lines) |
| Narrow | drawer: every menu under its name, submenus as indented captions | drawer, same idea |
| Submenu | its own popup window beside its line ("Recent ›") | lines replace the dropdown in place, "‹" line goes back |
| Bar key | F10 (Alt belongs to the emulated machine: CPC COPY) | **Alt alone** (key up with nothing else pressed) |
| Titles | translated (`tr`), access letter picked per language | fixed English, `accelerator` per menu |
| Switch width | `NARROW = 640.0` points | `NARROW = 500.0` points |

**For a normal desktop app: copy DrawnCPC `menu.rs`** (richer: real submenu popups,
switches, dimmed lines, translated letters, drawer sections) and take **Alt alone** from HelloRust
`app_menu::key` (see Keys). F10 stays as a second way onto the bar, as on Windows.

## Copying menu.rs: what is app-specific

The file is self-contained; it touches the app only through these, rename or replace each:

1. `use crate::i18n::{n_, tr}`: translation (see `drawnui-localization-rust`). No i18n yet: `fn tr(s: &str) -> &str { s }`, `const fn n_(s: &str) -> &str { s }`.
2. `use crate::App` and `app.menu: MenuState` (a field on the app state, `Default`).
3. `pub enum Action`: the app's commands. Replace the variants; keep `#[derive(Clone)]`.
4. `const TITLES` + `FILE_MENU..HELP_MENU` + `fn entries(app, index)`: the menus and their lines,
   built from app state each time a menu opens (dimmed = `action: None`; switch = `checked: Some(on)`;
   submenu = `Entry::Sub`). `titles: [Handle<SkiaShape>; 4]` and `sections: [usize; TITLES.len()]`
   follow the title count.
5. `crate::run_action(app, cx, action)`: called from `run_line` / `run_sub_line` AFTER `leave_bar`
   (the menu is gone before a file dialog opens).
6. `app.screen`: the control the keyboard goes back to on leaving the bar (DrawnCPC: the CPC
   screen). In a normal app: remember `cx.focused()` on entering (`bar_return`) and give THAT back in
   `leave_bar` instead of `cx.focus(Some(app.screen))`.
7. `app.root`: target of `cx.after(...)` in `close_when_left`; any control that lives as long as the app.
8. `app.keymap.menu`: the bar key (F10). A plain `const MENU_KEY: &str = "F10"` works.
9. Drawer header text `"DrawnCPC"` in `drawer_layer`: the app's name.
10. Colors at the top (`BUTTON_HOVER`, `TEXT`, `MUTED`, `ACCENT`, `PANEL`, `EDGE`, `HIGHLIGHT`,
    `SELECTED`): take the app's palette.
11. `open_copy_menu` / `text_popup` / `text_copy`: DrawnCPC's right-click Copy menu for page text.
    Drop them unless the app wants it.
12. `#[cfg(not(target_os = "emscripten"))] Exit`: no Exit line in the browser. Keep that pattern.

## Wiring (DrawnCPC `lib.rs`)

```rust
// Top bar: hamburger + titles at the left (one set shows, by width).
SkiaRow::new().spacing(10).vertical_options(LayoutOptions::Center)
    .children((menu::hamburger(app), menu::titles(app)))

// Root: page, bar, and the drawer layer LAST (above everything, z_index 100).
.children((shell.root(page), toolbar(app), menu::drawer_layer(app)))
// Real mouse moves and presses, before anything else sees them.
.consume_gestures(|_me, app: &mut App, cx, g| menu::note_pointer(app, g) || menu::note_press(app, cx, g))

// Ui:
Ui::new(App::new(..), build)
    .on_key_down(|app: &mut App, event, cx| menu::key(app, event, cx) || other_keys(app, event, cx))
    .on_key_up(|app: &mut App, event, cx| menu::key(app, event, cx))   // only with Alt alone
    .on_popup_window_closed(|app: &mut App, id, cx| menu::popup_closed(app, id, cx))
    .on_window_focus(|app: &mut App, focused, cx| if !focused { menu::window_unfocused(app, cx) })

// Every frame (or on resize): the switch width.
let narrow = cx.canvas_size().width < menu::NARROW;
menu::set_narrow(app, cx, narrow);
```

DrawnCPC calls `set_narrow` from its game-loop tick; an app without a loop calls it from
`Ui::on_resized` (HelloRust `app_menu::resized`). `set_narrow` is cheap: it returns at once when
nothing changed. Crossing the width closes an open menu.

## How it works

- **Data model:** `Entry::{Line { text, shortcut, action, checked }, Separator, Header, Caption, Sub
  { text, entries, empty }}`. `MenuState::usable_in(entries)` lists the lines that act (lines with an
  action, and `Sub`): keyboard steps, `items`, `highlighted` and screen-reader focus all count in
  usable lines only, so separators and dimmed lines are skipped by construction.
- **Wide bar:** each title is a `SkiaShape` (`Aria::MENU_ITEM`, expanded state) in a `SkiaRow`
  (`Aria::MENU_BAR`). `open_menu` builds the panel from `entries()` and opens it with
  `cx.open_popup_window(panel, title_handle, PopupWindowOptions { cpu: true, .. })`: below the
  title, past the window's edge on the desktop, on the canvas in the browser.
- **Panel:** `SkiaShape` (`Aria::MENU`, `keyboard_wrap(true)`) holding a `SkiaScroll` of a `SkiaStack`:
  a menu taller than the window scrolls. Width from the longest line's character count
  (`panel_width`, 260 to 480 points): Cx has no font to measure with.
- **Lines:** `menu_line` = text left, at the right the shortcut, "On"/"Off" for switches
- **Shortcut column on the web:** the shortcut label takes `.font_family_fallback("Arrows")` (a shipped arrows subset) as well as `.system_font_fallback(true)`: the browser has no system fonts, so ← → shortcuts draw as boxes without it (drawnui-rust skill, Emoji and symbols).
  (`MENU_ITEM_CHECKBOX` + `accessibility_is_pressed`) or "›" for submenus. Look in `observe`: keyboard
  place = `SELECTED` fill + `ACCENT` stroke; mouse = `HIGHLIGHT`.
- **Submenu:** opens in its own popup window anchored to a 1 pt transparent mark at the line's top
  right (`menu_line`'s `mark`), so it sits beside its line wherever the menu ended up (moved up when
  taller than the screen). An empty submenu keeps its "›" and opens nothing.
- **Narrow drawer:** `drawer_layer` = `SkiaLayer` (hidden while closed) holding a dim `SkiaShape`
  (fades 200 ms, tap closes) and a `SkiaDrawer::new().direction(DrawerDirection::FromLeft)` of width
  min(320, 85 % of the window), header with the app name, then a `SkiaScroll` of every menu
  (`drawer_entries`: Header per menu, Caption + indented lines per submenu, a dimmed "no items" line
  for an empty one). Rebuilt on every open from current state. A finger can push it closed
  (`on_is_open_changed`). Never put the narrow menu in one popup dropdown: it runs off a short window.
- **Mouse-opened menus close** once the mouse has left the title, the menu and its submenu for
  400 ms (`close_when_left`); menus the keyboard drives stay.

## Keys

- **Onto the bar:** Alt alone (normal apps) and F10. Light the first title, no menu open; remember
  where the keyboard was. Alt alone = HelloRust `app_menu::key`: on Alt down set
  `alt_alone = !ctrl && !shift && !meta`; any other key down clears it; on Alt UP with `alt_alone`
  still true, enter the bar (or leave it if already on it). Wire `on_key_up` for that.
- **Alt + letter** opens that title's menu with its first line lit (narrow: the drawer, lit at that
  menu's section via `sections`). DrawnCPC accepts the bare letter once the keyboard is on the bar
  (`title_key`); a normal app also accepts Alt + letter from anywhere (HelloRust).
- **Access letters per language:** `title_letter(index)` picks the first ASCII letter of the
  translated title that no earlier title took, and underlines it (`TextSpan::underline`). Test:
  every language gets one distinct letter per title (DrawnCPC `each_language_has_one_letter_per_menu`).
- **On the bar:** Left/Right go round the titles; Down, Enter, Space open; Escape leaves.
- **In a menu:** Up/Down/Home/End round the usable lines (`step`); Right opens a submenu or the next
  menu, Left closes the submenu or opens the previous menu; Enter/Space run; Escape one level.
- **Shortcuts** shown at the right must also work with the menus closed: handle them in the app's
  key handler, not only in the menu.
- **Tab off the bar** lets it go and leaves the keyboard where Tab put it (no hand-back).
- With no menu open and the keyboard not on the bar, `menu::key` returns false for every key: the
  app gets them all.

## Accessibility and hover

Roles: bar `MENU_BAR`, titles and lines `MENU_ITEM` (`MENU_ITEM_CHECKBOX` for switches, pressed =
on), panel and drawer `MENU`, drawer headers/captions `HEADING`, separators and decorative labels
`PRESENTATION`, dimmed lines `accessibility_can_interact(Some(false))`. Titles and submenu lines
report `set_accessibility_is_expanded`. Every keyboard move calls `cx.set_accessibility_focus(line)`
so the reader follows the lit line. Hover: titles and hamburger get `BUTTON_HOVER`, lines
`HIGHLIGHT`, all in `observe` from state (`hovered`, `keys`) so state and hover never wipe each other.
Every other clickable control in the bar gets the same `BUTTON_HOVER` `on_hovered` (DrawnCPC
`lib.rs` toolbar buttons).

## Web build

Same code. In the browser popup windows draw on the canvas (kept inside it), `cpu: true` changes
nothing there. Leave out lines that make no sense in a page (`Exit`) with
`#[cfg(not(target_os = "emscripten"))]`. A browser eats some keys before the page sees them (F10 is
fine in Chrome; Alt alone can move focus to the browser's own menu on some browsers: keep F10 and
Alt + letter as well). Test the narrow drawer at phone width in the browser.

## Traps hit (all fixed in menu.rs; keep the fixes when copying)

1. **Resting mouse steals the keyboard highlight.** A menu opening under a still mouse fires hover.
   Count real `GestureKind::Pointer` moves (`note_pointer`) and let hover take over only after a real
   move (`mouse_takes_over`).
2. **Every mouse button taps** in DrawnUI: menus act on the primary only (`primary(cx)`); keyboard
   and touch count as primary.
3. **Enter/Space on a title** comes as a tap with no gesture: record `keyboard_open` in the title's
   `on_key_down`, open with the first line lit. Skip Enter/Space in `menu::key` when
   `event.handled` (the canvas already pressed the focused control).
4. **Escape closing the submenu also closed the menu:** the canvas closes the top popup on Escape,
   then the app handler sees it too. `popup_closed` sets `sub_escaped` and `key` swallows that one
   Escape.
5. **Focus in a fresh popup window** before it has a layout is lost: focus from
   `cx.postpone_before_draw` (see `open_copy_menu`). Test with `Headless::popup_windows(true)`, not
   only canvas popups.
6. **Square dark corners** on Windows popup windows: `PopupWindowOptions { cpu: true, .. }`
   (`menu_window()`).
7. **A press elsewhere** while the keyboard is on the bar must let the bar go and pass the press on
   (`note_press`); so must the app window losing focus (`window_unfocused`).
8. **The keys reached the app's main control while a menu was open** (Escape went to the CPC):
   `open_menu` takes the focus off it; `leave_bar` gives it back.
8b. **Space reopened a menu after a line picked with the mouse.** When a popup closes, the library
   gives the keyboard back to the control that opened it (right for a dropdown button, wrong for a
   menu bar title: desktop menu bars never keep the focus). With keyboard navigation on (every
   desktop host), the title then holds it and Space or Enter opens its menu instead of reaching the
   app. `leave_bar` ends with `cx.keep_accessibility_focus()`. Test: pick a line with the mouse,
   close what it opened, press Space, assert no menu is open.
9. **A dialog opened from a line** showed under the menu: close the menu (`leave_bar`) BEFORE
   running the action.
10. **Menus taller than the window** were cut: `SkiaScroll` inside the panel; the popup is cut to the
    screen and its content measured again inside it.
11. **Panel width:** text wider than estimated gets cut; widen `AVERAGE_CHAR` (7.6) for long languages.
12. **Width switch with a menu open** left a stale popup: `set_narrow` calls `leave_bar` on a change.
13. **Title with no ASCII letter** (Russian "Файл") panicked in `title()`: `title_letter` returns
    `(0, '?')` and the old cut `at + letter.len_utf8().min(..)` landed inside a Cyrillic char ("not a
    char boundary"). Fixed: `let end = if letter == '?' { at } else { at + letter.len_utf8() };`
    (nothing underlined). For Cyrillic titles, map letters to their key instead (next trap).
14. **Russian titles need access letters on their keys.** Event keys are physical codes (`KeyA`), so
    Alt + Ф must open Файл as on Windows: write
    `letter_key(c)`, mapping ASCII letters to themselves and Russian ones by the ЙЦУКЕН layout
    (`"ЙQЦWУEКRЕTНYГUШIЩOЗPФAЫSВDАFПGРHОJЛKДLЯZЧXСCМVИBТNЬM"` read in pairs, Ф=A); `title_letter`
    takes the first char whose key no earlier title took, and `title_key` = `Key{letter_key(..)}`.
    Add those three functions when the app has Russian (DrawnCPC has no Cyrillic language, so it
    keeps the ASCII-only version). Other scripts (Serbian Cyrillic, Greek) need their own layout row.

## Tests to copy (DrawnCPC `drawncpc/src/tests.rs`)

Helpers `menu_line(h, title, text)` (opens a menu with the mouse, clicks a line, works narrow too)
and `key(h, code)`. Tests: `a_menu_opened_with_the_mouse_closes_when_the_mouse_leaves_it`,
`escape_leaves_the_menus_and_the_cpc_gets_its_keys_again`, `a_narrow_window_shows_the_hamburger_with_every_menu`,
`a_narrow_window_opens_a_drawer_holding_every_menu`, `escape_closes_a_menu_opened_with_the_mouse`,
`f10_takes_the_keyboard_to_the_menus_and_copy_sits_on_alt`, `file_recent_is_a_submenu_by_mouse_and_by_keyboard`,
`a_submenu_follows_its_line_in_menus_drawn_in_windows_of_their_own`,
`a_menu_opened_with_the_mouse_shows_no_keyboard_look_and_arrows_close_a_hovered_submenu`,
`the_bar_lets_go_of_the_keyboard_on_a_press_elsewhere_or_when_the_window_loses_it`,
`tab_off_the_bar_lets_it_go_and_the_focus_stays_where_it_went`, `each_language_has_one_letter_per_menu`.
Rename for the app's menus; keep one per trap above.

## Menu order

Order is a design decision: File first, Help last; inside a menu the workflow order
(open, save, recent, settings, exit last), switches together, rare/advanced items last. Say the
reason for any non-obvious order in the report.
