---
name: drawnui-localization-rust
description: Translating a DrawnUI for Rust (`drawnui` crate) desktop app into several languages and switching the language while it runs - the i18n module (two patterns, English-text keys + JSON or Fluent .ftl ids), the language list and its order, the Language menu with System first, the switch (save, rebuild the window under the same root, keep the open screen), texts outside the DrawnUI tree (tray menu, tooltip, window title, OS dialogs, toasts), threads, and the tests that keep every language complete. Load before adding languages or a language switch to a Rust DrawnUI app.
---
<!-- Copy of skills/drawnui-localization-rust in https://github.com/DrawnUi/DrawnUi.Skills: edit it there, this file is overwritten. -->


# Localization in DrawnUI for Rust apps

Works with: DrawnUI for Rust 1.8.8 (crate `drawnui`).

Two patterns work well. Pick one per app and keep it.

| | A: English text as key | B: Fluent ids |
|---|---|---|
| Key | the English text itself: `tr("Copy name")` | an id: `tr("panel-layers")`, English in `en.ftl` |
| Files | one JSON per language, English text -> translation; no `en.json` | one Fluent `.ftl` per language, `en.ftl` is the source |
| Values | `trf("Answers of {name}", &[("name", n)])` | `tr_args("app-run", &[("name", n.into())])` |
| Plurals | none: counts worded so one form fits ("Waiting: 3") | real ones (`[one]` / `*[other]`, few / many for Slavic languages) |
| Returns | `&'static str` (`trf` -> `String`) | `String` |
| Crates | `serde_json`, `sys-locale` | `fluent-bundle`, `fluent-syntax`, `sys-locale` (not on emscripten) |
| Extra | - | `english(id, args)`: the English text whatever the language (for logs, AI agents, a server) |

**Which one:** a small app with a few dozen texts and no counts inside sentences -> A (the code stays
readable English, nothing to look up). Plurals in running text, many texts, texts shared with a server
or read in English by agents -> B.

## The module (both patterns share this shape)

- `LANGUAGES: [(&str, &str); N]` = (code, the language's own name). Order: English first (the source),
  then by their own names, Latin script before Cyrillic. Every file is embedded with `include_str!`,
  so desktop and web read the same.
- `CURRENT` is a `thread_local!` (`Cell<&'static str>`), default "en". `set(lang)`: an unknown code
  means English; an empty code (or `None`) means the system's language.
- `system()` = `sys_locale::get_locale()`, cut at `-` / `_`, a known code or English.
- `native_name(code)` for the menu.
- Lookup falls back to English, then to the key / English text itself: a missing translation never
  shows an empty label.
- Fluent: `bundle.set_use_isolating(false)`, or the Unicode isolation marks around `{ $values }` draw
  as boxes in Skia fonts. Build each language's bundle once and cache it.
- Pattern A can leak each loaded table once (`Box::leak`) so `tr` hands out `&'static str`: a handful
  of small tables for the app's life.

## Startup

Read the saved language from the app's settings and call `i18n::set(...)` BEFORE the first build of the
UI. Save the user's choice as the code, or empty / `None` for "System", never the resolved system code:
the app must follow the OS when the user kept System.

## The Language menu (Settings)

- A dropdown button showing the current choice (its own name) and a chevron; the list opens in a popup
  window under it (`cx.open_popup_window(...)`).
- Items: "System (Deutsch)" first (`tr` of "System" + the system language's own name), then every
  language by its OWN name, untranslated, so anyone finds theirs whatever the app shows now.
- Each item: `Aria::MENU_ITEM_RADIO`, label = the name, `set_accessibility_is_pressed(Some(current))`,
  a check-mark slot that keeps its width when empty so the names line up, hover like every menu item.
- The button's screen-reader label: "Language: Deutsch".
- Keyboard: the open menu focuses the checked item, arrows move, Enter picks.
- Escape with the menu open closes the menu first, and the window's `Ui::on_key_down` still receives that key with `KeyEvent::handled == true`. A handler that closes a panel on Escape returns early when `e.handled`, or one Escape closes both the menu and the panel.

## The switch

On a pick that differs from the current one:
1. close the popup;
2. store the choice in settings and save them;
3. `i18n::set(code)`;
4. rebuild the window's content under the same root and keep the screen that was open.

Rebuild = `cx.clear_children(root)`, build the content again, `cx.add_child(root, content)`: the same
function a theme change uses. Close popups, keep the state that must survive, reset list caches so rows
are made again, and push the open route again once the new shell has its first layout
(`cx.after(root, 1.0, ...)`: a route pushed earlier is dropped). For a smooth change, keep the old
window on top as a picture and reveal the new one under it (a wipe), with a setting to switch the
animation off (apply, save, rebuild before the next draw).

Everything built with `tr` in a builder is fixed at build time; that is why the window is rebuilt.
Texts set in `observe` closures that call `tr` would follow without a rebuild, but don't rely on it.

A rebuild in the same process is an in-process UI restart: check that the old tree leaves nothing
behind (subscriptions, timers, `after` callbacks aimed at removed controls), or user actions run twice.

## Texts outside the DrawnUI tree

A rebuild doesn't reach them; update each one in the switch, and build them with `tr` at startup:
- tray menu items and the tray tooltip (`tray-icon`: `MenuItem::set_text`, `TrayIcon::set_tooltip`);
- the native window title and panel titles (`SetWindowTextW` or the platform call);
- OS dialogs the app opens (a folder picker title), toasts and notifications, spoken text.

## Threads

`CURRENT` is per thread: a worker thread calling `tr` gets English. Make UI texts on the UI thread, or
send the worker the language code with its job, or move `CURRENT` to a global (`AtomicPtr` / `RwLock`)
if workers must produce user-facing text themselves.

## What is never translated

Product and app names, keys and shortcuts shown as keys (Alt+4), file paths, property and type names,
technical values (16:9, 60 fps). Language names in the menu stay in their own language. Menu access
letters (Alt + letter) must be distinct per menu in every language.

## Tests (keep all of them)

- Completeness. Pattern A: scan the source files for `tr("` / `trf("` literals and assert every language
  has each one with the same `{values}`, and that no language keeps texts the code no longer uses (add
  every file that calls `tr` to the scanned list). Pattern B: parse every `.ftl` and compare the message
  ids with `en.ftl`.
- Values and plurals: fill a text in several languages and check the output.
- The switch, headless: open Settings, open the Language menu, activate "Deutsch" through the
  accessibility tree (`accessibility_nodes()` + `accessibility_activate`), then assert the setting, the
  current language, that the same screen is still open, and that the window now shows German.
- Menu access letters: one letter per menu item, in every language.
- Tests that switch the language set it back to "en" at the end: it is thread-local state.

## Traps found in practice

- **Never slice a translated text by bytes.** `&text[..1]` (an underlined access letter) panics on
  "Órdenes" or "Éditeur". Work with `char_indices()`, and underline the letter the access key really
  uses, not always the first one.
- **Access letters per language:** take the first ASCII letter of each title that no earlier title took
  (accented letters have no key code); keep a test that every language gives each title its own letter.
- **Fixed-width menus and buttons cut other languages.** French and Portuguese lines run 30-60 % longer:
  size a menu panel from its longest line (a parent with `fill_x` lines takes its maximum width, so set
  the width yourself; without a font in `Cx`, estimate about 7.6 pt per character at 14 pt and clamp).
- **Check the font has every character the translations use.** A subset font may lack U+00A0: French
  non-breaking spaces before `:` `;` `?` `!` then draw as boxes. Plain spaces are the safe default.
- **Engine texts:** set them with the rest of the language. `SkiaShell`'s pushed-page bar:
  `.back_text(tr("‹  Back"))` and `.home_text(tr("Home"))` on the shell (read when a page is built, so
  the rebuild on a language switch picks them up); a touch selection's Copy button:
  `SkiaLabel::set_copy_button_text(tr("Copy"))` (one caption for every label, drawn from the next paint).
- **Headless tests:** the app's constructor sets the saved language (System = English in tests), so set a
  language after the host is built through the app's own switch, not with `i18n::set` before it. The
  accessibility snapshot is built only when enabled: `h.ui.set_accessibility_enabled(true)` and run about
  a second of frames before reading `accessibility_nodes()`.
- **Keys in settings files stay English** (`Screenshot=F12`); translate only what is shown.

## Writing the translations

- English is the source: write it in plain words a person would say. Titles and short labels without
  articles.
- Every language gets every text in the same change; never ship an English hole in one language.
- Keep each translation about as long as the English, or check the layout in that language: German and
  Russian run 30-40% longer. Render each language headless and look at the pictures before calling it
  done.
- A window or bar of fixed width (a toolbar window sized before it shows) takes its width from the
  current language's texts, measured, never from a constant fitted to English; English is the minimum.
- A comment at the top of each `.ftl` names its source (`# Source: en.ftl, same keys`).
