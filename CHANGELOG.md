# Changelog

Versions follow semver from 1.0.1, tagged `v<version>`; before it they were `0.1.0-preview.N`, tagged
`v0.1.0-preview.N`. Each release lists what was added, what behaves differently, and what breaks code
written for the version before it. Commits in parentheses.

## Next

### What's New

- SkiaShell page events as in DrawnUI for .NET: `on_appearing`, `on_appeared`, `on_disappearing`, `on_disappeared` and `on_removed`, called in the same order, for pages, popups, modals and toasts.
- Shadows under gradient fills draw faster.
- Pull to refresh shows its indicator right under a sticky header.

## 1.8.19 (2027-01-01)

### What's New

- Submenus open beside the item that opened them (`PopupWindowOptions::beside`), in popup windows and on the canvas, on the side with room.
- `scroll_to_index` with Center or End places the row exactly in scrolls with a header: plain, sticky or drawn behind.
- Windows: emoji and every other character reach text fields whole when typed by text expanders and typing tools.
- Windows: accents typed with a dead key join the next letter from the first key press, in every keyboard layout.

## 1.8.18 (2027-01-01)

### What's New

- Labels that size to their own text keep it on one line and whole, at every font size and screen scale.

## 1.8.17 (crates.io, 2026-12-31)

Stable release of everything in 1.8.17-preview.1 to preview.3 below, plus the fixes here.

### What's New since 1.8.16

- Web: apps run on pages with a strict Content Security Policy (no `unsafe-eval`); pictures load there too.
- Web: on iPhone and iPad touch stays reliable after Safari's own page swipe: one finger pans, two fingers pinch.
- Web: local time follows the page's time zone, and every shell route can be pre-rendered for search engines with its own title, description and link preview.
- Double, triple and longer taps (`on_taps`), keyboard and screen readers included.
- Accessibility as in DrawnUI for .NET: reading order, named text fields, focus that returns to the control that opened a page, carousels and sliders read and driven from the keyboard.
- Scrolls and drawers cache their content while they rest or slide, scroll bars show while the mouse is over them, pull to refresh works in horizontal scrolls.
- Lists measure their rows ahead at rest without drawing frames, land on the row asked for after a change, and bounce back to the right edge when rows change size.
- SkiaRichLabel reads markdown by the CommonMark standard.
- Symbol and color emoji fonts on demand: `Ui::add_symbols` and `Ui::add_emojis`.
- Layout sizes match DrawnUI for .NET to the pixel.
- The soft keyboard keeps the focused field in view, iOS has its own landscape safe area, Android Vulkan draws landscape frames straight to the screen.
- Builds with stable Rust 1.94 and newer.

### Fixed

- A scroll bounce whose edge moved while the list was measured again returns to the new edge.
- SkiaImage loads a source that failed again when it is set again, also the same address: a Retry button just sets it once more.
- A touch released far from where it went down is no long press, also after a busy frame.
- Android: the system's Back closes an open context menu or dropdown first; the page goes back on the next Back.
- SkiaShaderCarousel shows a resting slide to its last row and column, also when a child's shadow grows the slide's cache and the carousel sits between pixels.
- A shader effect on a control without a cache that reads the canvas inside a parent's picture cache (also a SkiaScroll's AutoCache at rest) names the fix once in the log: `use_cache(CacheType::Image)` on the control makes `iImage1` its own content.
- Web: after Safari takes a finger for its page swipe without reporting it lifted, the next one-finger pan is a pan again, not a pinch, also when another finger stays down: touch input follows the touch events' list of fingers on the canvas. Apps ship the new `drawnui_host.js`.
- Web: apps run on pages whose Content Security Policy allows no `eval` (`script-src 'self' 'wasm-unsafe-eval'`): the engine's calls into the page are compiled into the emscripten glue. Pictures decode on the page when the policy refuses `blob:` workers.

## 1.8.17-preview.3 (crates.io, 2026-12-31)

### Added

- `Ui::add_symbols()` and `Ui::add_emojis()`: symbol and color emoji fonts (Noto subsets) for labels to fall back on, built into the app only when it calls them.

### Changed

- A MeasureVisible list at rest measures its rows off screen without drawing frames: the host lays out
  at its display ticks and draws only when something on screen changes (`Ui::layout_due`,
  `Ui::layout_tick`, `Headless::layout_tick_after`).
- Layout sizes match DrawnUI for .NET to the pixel: a label is as wide as its widest line rounded
  to a whole pixel, and an auto-sized stack whose children are all empty Fill controls takes its room.

## 1.8.17-preview.2 (crates.io, 2026-12-30)

### Added

- `on_taps(n, ...)` and `on_taps_within(n, max_gap_ms, ...)`: double, triple and longer tap
  series, keyboard and screen-reader activations included.
- `Cx::ensure_visible`: scrolls a control into view the way the keyboard focus does.
- `SkiaSlider::accessibility_value_text`: the text screen readers get for the value.
- SkiaCarousel with keyboard and screen readers: the current slide is read and has the Tab stops,
  the arrow keys and a reader's page gesture turn it.
- `SkiaScroll::auto_cache` and `SkiaDrawer::auto_cache`, on by default, as in DrawnUI for .NET: a
  resting scroll draws one picture of what shows in its viewport and its own `use_cache` while it
  scrolls; a drawer draws a picture while it slides. `auto_cache(false)` keeps the control on its
  `use_cache` at all times.
- Pull to refresh in horizontal scrolls, as in DrawnUI for .NET: pull to the right; the indicator
  lies along the left edge and moves along X.
- `SkiaScroll::show_scroll_bars_on_hover`, on by default, as in DrawnUI for .NET: scroll bars
  that hide by themselves stay visible while the mouse is over the scroll, and while the keyboard
  focus is on a control inside it.
- `is_parent_independent` on every control, as DrawnUI's IsParentIndependent: a size change of
  the control is laid out on its own, in the box it has, and the layout around it stays.
  SkiaLabelFps sets it.

### Changed

- SkiaRichLabel reads markdown by the CommonMark standard, as DrawnUI for .NET: paths and names keep their
  backslashes and underscores, numbered lists start at their own number and count up, reference links,
  autolinks, block quotes, indented code and entities work. HTML and image descriptions show as text.
  New dependency: pulldown-cmark.
- Accessibility as in DrawnUI for .NET: reading order (a container before what it holds, rows by
  their top or middle), text fields named by their label or placeholder with the typed text as
  value, Tab goes on from a control that disabled itself, a sheet is modal once it slides in.
- The keyboard focus comes back to the control that opened a shell page, as after a popup, and
  stays on a control that only scrolled off the screen.
- `SkiaImage` brightness, darken and lighten work in shares as in DrawnUI for .NET: brightness 1
  draws the picture as it is, darken and lighten 0.2 mean 20%.
- SkiaLabel keeps runs of spaces at a paragraph's start and end, and LRM, RLM and ALM at its start
  set its direction.
- A selectable label keeps its selection while a button takes the press.
- SkiaSlider range: thumbs on the same spot part both ways, the nearer thumb is dragged.
- SkiaSprite and SkiaGif show `default_frame` when a play ends by itself; a stop keeps the frame.
- `scroll_to_index` right after an items change lands on the row asked for.
- A list in a SkiaGrid keeps its row sizes when a row on screen changes.
- SkiaEditor shortcuts need Ctrl or Cmd without Alt, so AltGr letters type text.
- Web: the focused text field is named for screen readers.
- A recycled list inside a cached scroll builds views only for the rows on screen, also at the top
  of the scroll.
- A scroll over a recycled list reports the current item right after a jump (`scroll_to`,
  `scroll_to_index`), also when the list binds new rows for it.

## 1.8.17-preview.1 (crates.io, 2026-12-30)

The engine for drawnui-add3d 1.1.0-preview.1.

### Added

- `Cx::shader_time`: one time origin for every shader of the app (for add-ons; hidden from the docs in 1.8.17).
- `drawnui::lights`: the app's lights in one registry, `Control::on_lights_changed` for controls that follow them.
- `Cx::queue_gpu_task`: GPU work after a frame that belongs to no control.
- Web: a static pre-render of every shell route for search engines (`DRAWNUI_PRERENDER`), with per-page titles,
  descriptions and link previews (`SkiaShell::page_meta`).

### Changed

- Soft keyboard: the focused field stays in view under the keyboard, also when the phone turns.
- iOS: landscape gets its own safe area.
- Android Vulkan: landscape frames reach the screen without an extra copy.
- Web: local time follows the page's time zone.

## 1.8.16 (crates.io, 2026-12-27)

### Added

- `SkiaRadioButton::text_color`: the caption's color, in every look.

### Changed

- SkiaCarousel and SkiaShaderCarousel work as in DrawnUI for .NET: one slide per swipe, also
  when the swipe comes while a slide is still moving, looped carousels included.
- SkiaShaderCarousel: a swipe during a transition finishes it quickly, then plays the next one
  (`interrupted_transition_ms`, 50 by default).
- SkiaSlider range: the thumbs keep `range_min` between them at any step and width; a value the
  app set stays as set.
- Input-transparent and locked controls take taps, keys and screen-reader actions as in DrawnUI
  for .NET.
- A scroll bar with `auto_hide(false)` shows from the first frame.
- Recycled lists: the keyboard focus stays with its item, the arrow keys reach every row.
- Android: android-activity 0.6.2 from crates.io; only winit needs a patch line.
- Starter template: macOS links with the newest Xcode; Windows builds put the Visual C++ runtime
  next to the exe.
- Web: a long press on the canvas selects no text and opens no callout on phones.
- Web: a frame asked for from outside the engine (`Waker::invalidate`) is drawn, also after a hot
  swap.
- Web: a page that shrinks shows no scrollbars while the canvas follows its new size.
- iPhone in landscape gets its own safe area.
- Soft keyboard: the focused field stays above it after the phone turns.

## 1.8.15 (crates.io, 2026-12-21)

### Changed

- Taps react to the left mouse button, a finger and a pen. A right or middle click still sends
  Down and Up and opens the context menu, without pressing buttons (7cb7789).
- A right-to-left single-line label wider than its box starts at the right edge (7cb7789).

## 1.8.14 (crates.io, 2026-12-20)

### Added

- `SkiaLabel::auto_size(AutoSizeType::FitHorizontal)`: one-line text shrinks its font to fit the
  width, never above `font_size`, character spacing included, as in DrawnUI for .NET.

### Changed

- A one-line label whose text is wider than the label shows the beginning of the text, as in
  DrawnUI for .NET.
- An image waiting for its retry shows the picture as soon as another control loads the same
  source.

### Internal

- Failed images of removed controls are forgotten in the shared draw path; retry tests and the
  `retrybench` example (frame time of recycled image cells, Android).

## 1.8.13 (crates.io, 2026-12-20)

### Added

- `SkiaImage::retry_loading(n)`: tries again after a failed load, waiting 1 s, 4 s, 15 s, then
  15 s between tries. Default 1; 0 = no retry, -1 = until the source changes. Controls showing the
  same source share one timer, and a new source ends the retries of the old one at once.

### Fixed

- A long session with recycled images that fail to load keeps its memory use steady.

## 1.8.12 (crates.io, 2026-12-20)

### Changed

- Images whose load failed load again when the browser is back online (the `online` event), as in
  DrawnUI for .NET.

## 1.8.11 (crates.io, 2026-12-20)

### Added

- `Fiddle` API, the same as DrawnUI for .NET and React: `Fiddle::query()` with typed helpers (`text`, `int`,
  `double`, `bool`, `csv`, `list`), `emit` events to the embedding page, `on_message` for messages the page
  sends to the running app, `load` JSON from https, `open` links, `hold_ready` / `ready` for the first
  complete frame, `mode`. Desktop and phones read the query from launch arguments and fetch directly.
- Maps sample: the page URL picks the start city and zoom, an embedding page flies the map and hears
  the pins tapped.

## 1.8.10 (crates.io, 2026-12-19)

### Added

- New `drawnui-maps` add-on 0.1.0: OpenStreetMap maps in your app, on desktop, Android, iOS and web.
  Pan, pinch and wheel zoom, double tap, fling, smooth fly-to. Pins with labels, pictures or any
  control as their icon. Route lines and areas, also across the date line. Keyboard pan and zoom
  with screen reader support. Map tiles cached on disk and sharp on every screen density.
- `Images::set_user_agent_for` / `user_agent_for`: a User-Agent for downloads from one address
  prefix, the app's own kept for the rest.
- `Images::is_loading`, `Cx::invalidate_after`.
- The disk image cache keeps the server's Cache-Control max-age for addresses registered with
  `set_disk_cache_max_age_for`.

### Changed

- Web: long press on the canvas keeps the app's own gestures, in every gestures mode (0e47b09).

## 1.8.9 (crates.io, 2026-12-18)

### Changed

- Android: steady frame rate in landscape with Vulkan (f593b6e).

## 1.8.8 (crates.io, 2026-12-17)

### Added

- Static search-engine pages: each screen gets its own page with its own title, description and
  share picture; `PageMeta::export(false)` leaves a screen out, `PageMeta::image_alt` names the picture.
- Clean addresses for every screen with a page, like `/rust-pong-game/`, that reload and share with
  that screen's card; `#/route` links open them too.
- Sites in a folder (`example.org/app/`) work as well as sites at the root.
- The browser tab shows the title of the screen on display (`SkiaShell::page_title`).

### Changed

- The pre-render stops with an error that names the route, before writing anything, when a page
  cannot be written correctly (an address that is empty or taken, a template without head or body,
  a base that is not the site's folder, a route that does not open).

## 1.8.7 (crates.io, 2026-12-17)

### Changed

- Pre-render: the home page keeps the site's own title and link preview title unless the app sets
  one with `page_meta`, so apps without a `SkiaShell` keep their page's title.

## 1.8.6 (crates.io, 2026-12-17)

### Added

- Search engines can read web apps: run the desktop build once with `DRAWNUI_PRERENDER=<web output
  folder>` (and `DRAWNUI_SITE_URL`) and every `SkiaShell` screen gets its own HTML page with its text,
  title, description, links to the other screens, canonical link, `sitemap.xml` and a `robots.txt`
  that keeps crawlers on the text. Visitors from a search result land on that screen.
- `SkiaShell::page_meta` with `PageMeta`: page address, search title, description and link preview
  picture per screen, so a shared link shows that screen's own card.

## 1.8.5 (crates.io, 2026-12-15)

### Changed

- Smoother fling endings on standard-density screens: the last slow part of a fling eases onto a
  whole pixel in a quarter second, as DrawnUI for .NET does.

## 1.8.4 (crates.io, 2026-12-12)

### Changed

- More room for GPU caches: the automatic budget is 12 screens on desktop and mobile, the budget
  Android's own UI uses, so scenes with many cached controls draw without re-uploading them.

### Fixed

- Links that open a screen directly lead back step by step with Back, down to the first screen.

## 1.8.3 (crates.io, 2026-12-10)

### Changed

- Labels with a line limit now fill the last line up to the "…", so more of the text shows
  ("Studio Headp…").

## drawnui-audio 0.1.3 (crates.io, 2026-12-10)

- Sound comes back on iPhone and iPad after a screen lock or an app switch: one tap and it plays on.

## drawnui-audio 0.1.2 (crates.io, 2026-12-10)

- In the browser, sound comes back after switching apps or tabs on iPhone and iPad: it resumes
  when the page shows again, or at the next tap.

## 1.8.2 (crates.io, 2026-12-10)

### Changed

- A fling toward the end of a list asks for the next page as it starts, when it will stop within
  `load_more_offset` of the end: the page is on its way during the glide.
- A fling also counts the time a page takes: `load_more_latency_ms` (0 = measured from the
  scroll's own pages) asks for the next page while a fling as fast would still reach the end before
  it arrives, so fast flings over slow pages keep moving.

## 1.8.1 (crates.io, 2026-12-09)

### Added

- SkiaShell takes the app's own navigation: `nav_bar_template` builds the nav bar of every pushed
  page (`ShellNavBarInfo`: title, route, the shell for `go_back` / `pop_to_root`), `tab_bar_template`
  builds the tab bar (`ShellTabBarInfo`, `select_tab`) and `on_tab_selected` tells it the tab shown;
  `show_nav_bar(false)` and `show_tab_bar(false)` leave a bar out and pages keep the safe area.
  The built-in bars stay the default.
- Fullscreen from the app: `Cx::set_fullscreen(on)` fills the screen (desktop: borderless on the
  window's monitor, then back to the window's size; browser: the page goes fullscreen from a tap or
  a key), `Cx::is_fullscreen()` reads it and `Ui::on_fullscreen_changed` hears every change, also
  the user's own (the browser's Esc, the macOS green button).

### Changed

- SkiaShell's Back and Home buttons and its tab captions light up under the mouse on desktop and in
  the browser.

## 1.8.0 (crates.io, 2026-12-09)

### Added

- `drawnui::set_gpu_resource_cache_bytes(bytes)`: the GPU memory Skia keeps for pictures, caches
  and effects. By default 3 screens of pixels of the largest area the app can draw in (27 MB on a
  1080 x 2186 phone, 42 MB on a 2560 x 1440 monitor); in the browser and with 0, Skia's own default.
- `drawnui::set_image_upload_budget_ms(ms)`: pictures that arrive together are handed to their
  controls a few per frame, nearest to the screen first, so a scroll stays smooth while a page of
  photos comes in (default 2 ms per frame).
- `Gpu::gl_worker()`: a GL thread that shares the frame's GPU context, for GPU work that should not
  run in a frame (shader compiles, texture preparation). `Cx::queue_gpu_task` runs GPU work after
  frames for code that belongs to no control.
- Light library for lit 2D effects and 3D add-ons: `drawnui::lights` (`Light`, `light_uniforms`,
  the SkSL library with `lightSurface` and `lightToon`), the app's lights on `Cx::set_lights`, and
  `Control::on_lights_changed` for controls that take them. `lightSurface` takes an optional
  `metal` argument (0..1) that shades metal parts in their own color.

### Changed

- Recycled grids, wraps and split columns under a scroll prepare the rows a screen ahead in the
  direction of the scroll, so their pictures are ready when the rows come into view.
- Translucent text, shapes and cached rows draw without an extra layer: faster scrolling and fades
  (0b34795).
- A GIF asking for a picture that waits as a preload loads it next, before the other preloads, as
  images already do.
- Smoother scrolling of lists with rows of different heights in the browser: image caches of
  nearby sizes share GPU textures.
- Smoother first scroll: once the first screen is ready, the GPU programs a scroll needs are made
  ahead of time (3c1644a).
- A scroll's viewport and controls clipped to their bounds cut on whole pixels on a screen that
  moves or scales, which keeps the GPU work for content moving under them the same from the first
  frame; turned, skewed or in perspective they keep a smooth edge.
- A picture whose source is set from an image handler (a preload's `done`, an `on_success`) shows
  its new bitmap in that same frame, with no empty frame between the old picture and the new one.
- During a fast fling, pictures already on the device (app files, the disk cache) load at once;
  only web downloads wait until the fling slows.
- Less memory on phones: picture and GPU caches sized to the device (Android: decoded pictures in
  10 % of the app's memory class, 7.5 % on low-RAM devices; the GPU keeps 3 screens of pixels), a
  photo grid uses about a quarter less.
- A Fill child of a row or column takes what its siblings leave of the room, also when the row or
  column is sized to its content, as in DrawnUI for .NET; a Fill column in a row centers its
  children within its own width.
- The headless test host loads fonts registered by path (`Ui::font`) from the working folder, and
  `settle()` returns while an editor has the focus (timers that wait still run).
- The starter templates' `web.sh` copies `drawnui_host.js` from drawnui as it comes from crates.io.
- crates.io and the HelloRust page describe the crate for every platform it runs on.

## 1.7.1 (crates.io, 2026-12-04)

### Changed

- Browser: what a finger tap changes is on screen at once in Safari and every WebKit browser. Apps
  ship the new `drawnui_host.js` with their build. (f2e48d2)

## 1.7.0 (crates.io, 2026-12-04)

### Added

- Game loops can keep running while the app is hidden: `.allow_in_background(InBackground::Loop)` on a
  `DrawnGame` keeps an emulator or a game's music going while the window is minimized, at the
  display's rate with the real time between ticks. The first frame after the window shows again
  draws the current state. Default `InBackground::None`. (4a34d57)

### Changed

- A minimized window draws nothing on every desktop, so the CPU and GPU rest; timers still run at
  their time, and animations go on when the window shows again. (4a34d57)

## 1.6.3 (crates.io, 2026-12-04)

### Added

- `Ui::gpu_reorder(true)`: on desktop OpenGL, Skia may reorder the GPU work of a frame to draw it in
  fewer passes; frames that record many Image caches at once take about 1 ms less. Off by default.
  (42dc7cf)

## 1.6.2 (crates.io, 2026-12-04)

### Changed

- Desktop OpenGL (Windows, Linux): Skia runs the GPU work of a frame in the order it was drawn, as
  Chrome runs it. Image caches recorded again and again while their size changes draw exactly their
  new content. (173ccfa)

## 1.6.1 (crates.io, 2026-12-03)

### Changed

- In a recycled list or grid with MeasureFirst, a cell on screen is measured again when something
  inside it changes after the layout (a child shown or hidden, a text that grows): it shows the
  change at once. (5c4d457)

## 1.6.0 (crates.io, 2026-12-03)

### Added

- `SkiaScroll::visible_items()` and `.on_visible_items_changed(...)`: the first and last item of
  the list with a row in the viewport, reported from the first layout on. (e5924f6)
- The engine's own texts are settable for apps in other languages: `SkiaShell`'s
  `.back_text(...)` / `.home_text(...)` and `SkiaLabel::set_copy_button_text(...)`; English stays
  the default. (8109a73)
- Pictures downloaded from the web stay on disk between app starts (feature `http`, every platform
  with a file system): the original files by address, 250 MB, the least recently used deleted
  first. Settings: `Images::set_use_disk_cache`, `set_disk_cache_max_bytes`,
  `set_disk_cache_folder`, `clear_disk_cache`. (0cf1a89)

### Changed

- Flings travel like a native list: `friction_scrolled` 0.27 and `max_velocity` 8000 points per
  second by default (0.3 and 3000 before); set them on a scroll for the earlier feel.
  (9407823, 60ee39d, 2afae34)
- A fling into rows that a load-more adds goes on into them. (a2d06bf)
- Recycled stacks with MeasureFirst give every item the first item's size: items added below the
  screen cost nothing until they show. (325539d)
- A hidden, minimized or fully covered window, and an app in the background, uses no CPU between
  the app's timers, and the timers keep firing on time without drawing; a background browser tab
  keeps them too. (5936033, 635f362)
- A picture load that no control waits for anymore is dropped also while it loads: after a fast
  scroll, the pictures where it stops load first. A control asking again loads it again.
  (f011aad)
- While a scroll flings, or a wheel or touchpad moves it, faster than
  `velocity_image_loader_lock` (2500 points per second), new picture loads wait: the cells that
  fly by start no downloads, and the pictures where it slows or stops load then. Apps can hold
  loading themselves with `Images::set_loading_locked`. (5689cf0, 15d4e5e)
- A picture that fails to load is reported in the log only when the app has no `on_error` for it.
  (80bceab)
- Image caches larger than the GPU's largest texture are kept as bitmaps in memory. (ab8942b)

## 1.5.0 (crates.io, 2026-12-03)

### Added

- `Cx::scroll_by(scroll, dx, dy)` moves a scroll by a step from where it is, kept inside the
  content. Calls made frame after frame count as scrolling, as a fling does:
  `SkiaScroll::is_scrolling()` stays true and hover waits until a frame passes without a call.
  (f5d5ed8)

### Changed

- Shapes with a solid fill draw their shadows much faster, with the same look. (5952725)
- ImageComposite caches redraw into their kept surface without an extra copy of it: less memory,
  less copying. (a3523e9)

## 1.4.3 (crates.io, 2026-12-01)

### Changed

- Lists with rows of different heights scroll smoothly in the browser and on slow devices: rows
  are measured ahead only in each frame's spare time, the rows next to the screen first. Sizes of
  rows far from the screen, and the exact scroll length, settle when the list rests.
  (af9578e, 38aa624)

## 1.4.2 (crates.io, 2026-11-29)

### Fixed

- Popups that open from inside a menu window (submenus) open beside their line again on the
  desktop. (8deee0a)

## 1.4.1 (crates.io, 2026-11-29)

### Fixed

- macOS: a click stops a list that is still coasting after a trackpad swipe, as a touch on the
  trackpad does. (22fc78e)

## 1.4.0 (crates.io, 2026-11-29)

### Added

- `Cx::take_screenshot` hands the app the next drawn frame of its window (RGBA pixels);
  `Screenshot::encode_png` turns it into a PNG on a thread of the app's own. (889808d)
- A masonry with `split(0)` and `minimum_column_width(points)` fits as many columns of at least
  that width as the window allows and follows its width; without a minimum it keeps one column.
  (3f508d4, 731e65a)
- `Ui::on_accessibility_focus_changed` (DrawnUI `AccessibilityManager.FocusChanged`): the keyboard
  focus or a screen reader's cursor moved to another control; a menu bar can let go at once. (fdbc1b7)

### Changed

- A menu line that moves the keyboard to another control keeps it there when its menu closes; in
  the browser the next key goes to that control. (afd61eb, 19c3ffe)
- Layouts split into columns (a split Column, a split Wrap, a masonry) round the column width down
  to a whole pixel, so the last column ends inside the layout. (9d31d25)
- A press on a list that is still flinging no longer taps the row under it; the next press taps.
  (10496e5)
- A click or tap whose pointer moves a pixel or two stays a click: a drag starts once the pointer
  went 5 points from the press, and that first drag carries the whole move. (3bed61a)
- Menu lines show their lit look without a keyboard focus ring around them. (889808d)
- Windows: a press on the title bar or a window edge closes open popup windows, as native menus
  do. (889808d)
- macOS and Linux (X11): a press on the title bar closes open popup windows too. (eeb1a00, b5459de,
  bce7d4b)
- macOS: the mouse reaches the window under it, so menus in their own windows and the window
  behind them show hover while a menu is open. (95b3362)
- Popup windows keep room around their content for its shadow and edge, and that room lets the
  mouse through to the window below. (eeb1a00, 42035bd)
- Touchpads that report pixels (macOS, Wayland) scroll 1:1 with the fingers at one speed, with the
  system's own momentum; mouse wheels keep their eased step. (2ad107a)
- `set_max_fps` caps the frame rate on every platform: Windows, Linux, Android and the web as well
  as iOS and macOS. (86d0f35)
- Android draws with OpenGL ES on emulators and where the system UI draws with OpenGL; Vulkan stays
  the default on devices. (a4a125b)
- SkiaShell: a modal leaves the navigation stack as soon as it starts closing (Navigated Pop, the
  count drops), however it closes; its view goes when the slide ends. (54e06c4)
- Web: a screen reader's "show menu" opens the context menu of the control it is on. (d6ba2ce)

### Fixed

- Fixed a crash when a window was made taller or wider than the GPU can draw; it draws again at a
  size it can. (772c01b)

## 1.3.1 (crates.io, 2026-11-28)

### Changed

- macOS: an app run without a bundle shows its own icon (`icon.ico`, next to the exe or in the
  working folder) in the Dock and Cmd+Tab. (c5941c1, a6cd4c9)

## 1.3.0 (crates.io, 2026-11-27)

### Added

- `SkiaLabelFps::force_refresh` (`set_force_refresh` at run time) keeps the canvas drawing every
  frame, so the label measures the rate the screen can reach, as C# ForceRefresh. (d1fcbd2)

### Changed

- `SkiaLabelFps` shows `FPS 00.0` (C# format `00.0`) until anything drew a rate; on a still screen
  it keeps its last value, as C#. It asks for no frames of its own. (569df6c)

## 1.2.1 (crates.io, 2026-11-25)

### Changed

- In the browser, a menu or popup opened with the mouse or a finger no longer shows a keyboard
  focus outline on its first line; the outline appears once the keyboard is used. (2abea07)

## 1.2.0 (crates.io, 2026-11-24)

### Added

- iOS: the scene lifecycle (UIScene), which apps built with the iOS 27 SDK must adopt to start. An
  iOS app's Info.plist names drawnui's scene delegate in its `UIApplicationSceneManifest` (see the
  iOS section of the README); the iOS scripts write it. (e7ae9d2)
- `SkiaImageEffect::Recolor`: the picture's light and shade in the colors of `color_tint`,
  spread by `contrast`, as C# SkiaImageEffects.Recolor. (e199194)

### Changed

- `SkiaImageTiles` draws with the image's effects (color effect, blur), over the whole tiled
  picture at once. (e199194)
- `SkiaEditor`: text scrolled to the caret stays inside the padding; a line the scroll cuts is
  clipped at the padded box, not drawn over the padding and the border.
- `SkiaEditor`: a caret moved from code (`set_cursor_position`, `set_selection`, `select_all`)
  scrolls into view, as C# does.
- iOS: a scroll with `adapt_to_keyboard_auto` moves a field above the soft keyboard measured
  against the whole canvas; a closed keyboard covers nothing. (a019840)

## 1.1.1 (crates.io, 2026-11-22)

### Changed

- Desktop: a popup anchored to a control inside another popup window (a submenu beside its menu
  line) opens next to that control, wherever the first popup's window was placed. (f6c9bca)

## 1.1.0 (crates.io, 2026-11-21)

### Added

- `SkiaShell::set_defaults(ShellDefaults { .. })`: the app sets the looks every shell gives its
  toasts (background, text color, font, weight, size, margins), popups and modals (dim color,
  blur, open and close time) and tab bar, as C# `SkiaShell.ToastBackgroundColor` and the other
  static settings do. `SkiaShell::defaults()` reads them; the `SkiaShell` constants stay the
  built-in values. (f498d25)
- `drawnui-audio` 0.1.0, the sound add-on: channels that play samples in Impulse Tracker's
  model, streams, generators and a mixer, on desktop, phones and the browser (its own
  CHANGELOG).

### Changed

- Desktop: popup windows (menus, dropdowns, tooltips) show and close at once, as native menus do.
  (8c51c26)
- Desktop and phones: a `SkiaImage` with an `http(s)` source is downloaded and shown when the
  `http` feature is on (redirects followed), as assets are. (ad50f3e)

## 1.0.2 (crates.io, 2026-11-20)

### Changed

- Desktop: a menu or dropdown the app closes leaves the screen at once, so a dialog opened from a
  menu line (a file picker) shows with nothing over it. Close the popup, then open the dialog in the
  same handler.
- Windows: menus and dropdowns stay above their app window, while dialogs the app opens and other
  apps' windows come in front of them.

## 1.0.1 (crates.io, 2026-11-16)

The first stable release of DrawnUI for Rust, with the 3D add-on [`drawnui-add3d`](drawnui-add3d) 1.0.1.
It carries everything of 0.1.0-preview.39, unchanged: the drawn controls, layouts, caches, gestures, animations,
text, shaders, accessibility and the hosts for Windows, macOS, Linux, iOS, Android and the browser.

Projects on a `0.1.0-preview` version: set `drawnui = "1.0"` (and `drawnui-add3d = "1.0"`) in `Cargo.toml`;
`cargo update` does not move to a new major version by itself.

## 0.1.0-preview.39 (crates.io, 2026-11-16)

### Changed

- Web: pictures load in every browser, also those without `OffscreenCanvas` (Safari before 16.4),
  where the host reads their pixels through a page canvas.

## 0.1.0-preview.38 (crates.io, 2026-11-16)

Released with the first preview of [`drawnui-add3d`](drawnui-add3d) 0.1.0-preview.1: real 3D models in a
DrawnUI screen on every platform. See it running: [add3d.drawnui.net](https://add3d.drawnui.net).

### Changed

- Text selection works as on a web page, on every host: a mouse drag selects across several
  selectable labels in page order (first and last partly, those between fully), also when it starts
  beside the text; Ctrl/Cmd+C copies them joined by new lines; a click elsewhere clears the
  selection, Esc keeps it. Inside a scroll that holds selectable text a mouse drag selects and the
  scroll follows the pointer past its edge; the wheel, the bars and the keys still scroll it. Touch
  keeps its long press.
- Web: selectable text is selected by the engine, as on the desktop and in DrawnUI .NET on the web
  (the gold or app-colored selection, the app's own menu); the accessibility overlay serves screen
  readers and the keyboard.
- A long press takes 750 ms by default (was 1500), as in every DrawnUI engine; see
  `TouchEffect` below.
- A long press on touch raises the context menu once per press, after the LongPressing: over
  selected text the selection stays, on other selectable text the word is selected first. When the
  app shows its own menu the drawn Copy button stays away. The web host passes fingers and pens as
  touch.
- A right or middle press keeps the text selection of a label or an editor, for the context menu.
- The accessibility reading order and Tab follow scrolls: a scroll's items keep their place among
  what is around them at any scroll position, and Tab / Shift+Tab reach every item of a scroll,
  recycled ones not made yet included, each brought into view (Shift+Tab lands on a cell's last stop).
- Without a screen reader, the keyboard focus on a control that goes away (hidden, removed) moves on
  to the next Tab stop of the same page or popup; a whole screen replaced leaves the keys to the app.
- A recycled cell cached as ImageDoubleBuffered and bound to another item shows its placeholder
  until its own bitmap is made; `destroy_cache_on_context_change(false)` keeps the last pixels.
- One wheel spin stays on the control it started on (events less than 300 ms apart): a list scrolled
  to its end keeps the spin, the next spin moves the page.
- Grid: an Auto row grows to its wrapped text next to star rows.
- Android on Vulkan: the device and the Skia context stay for the next window of the process, so an
  activity made again in the same process starts right away.
- Accessibility: the keyboard goes into a dialog whose buttons show a moment after it, closing
  dialogs that handed over to each other returns the keyboard to the first opener, and a nameless
  modal around a named dialog reads as that one dialog.
- Web: a loading screen while the app downloads and starts, the canvas scale follows its exact
  device pixels, and a clean console at WebGL start.
- Web: the app keeps drawing after a failure in the page's own work around a frame (the failure
  is reported in the console).
- Web: a tap on a text field opens the soft keyboard on iOS and keeps it open, also for a tap
  held a moment; a touch elsewhere leaves a closed keyboard closed.
- Phones: a scroll can follow the soft keyboard (`SkiaScroll::adapt_to_keyboard_auto`, off by
  default, with `adapt_to_keyboard_gap`): the focused field rises above the keyboard, the last one
  too, and the page settles back when the keyboard closes. On the web, iOS and Android.
- Phones: a tap on the text field that has the focus shows its soft keyboard again, after Back
  closed it or the app was in the background.
- Android: a field tapped right after the return key ended editing opens the keyboard at once, and
  typing in a field that scrolls keeps its text.
- Phones: the soft keyboard's return key (done, go, search, send) in a single-line field submits
  and ends editing, closing the keyboard; a physical Enter keeps editing (`App::soft_return`). On
  the web the keyboard shows the field's return key label (`SkiaEditor::return_key_hint`).
- Web: an input method's candidate window opens next to the focused field also in a scrolled page,
  and on phones the page stays in place when a field low on the screen takes the keyboard.
- Android: the host's warnings (a failed download, an image that would not decode) are in logcat
  under the tag `drawnui`.
- Screen readers: items scrolled out of a list are hidden from TalkBack and VoiceOver instead of
  being found over the controls drawn where they would be.
- Screen readers: the texts inside a button, radio, switch or tab are read once, as the control's
  name; a password field is announced as a password input and never reads out its text.

- Images decode at full size; every image on the same source shares one copy, so a picture is
  sharp at every size it is shown at from its first frame (as DrawnUi.Net).
- A cached picture is served for 30 minutes (`cx.images().set_max_age`, DrawnUi.Net
  CacheLongevitySecs); after that the next control showing it loads it again, so a picture updated
  on its server shows.
- Shader `iTime` from `Cx::animate_shaders` counts seconds from the first shader frame of the app (one
  origin for all effects), so animated shaders stay smooth however long the device or page has been up.
- A drag that starts on a scroll inside another one (a list in a page) goes on to the outer scroll when the
  inner one is already at its end in that direction, as browsers chain scrolling; otherwise the inner one
  keeps the whole drag, never handing it over midway. Same axis only; pull to refresh and the edge bounce of
  a scroll with nothing around it stay.
- Web: the canvas takes the exact device pixels the browser reports for it (ResizeObserver
  device-pixel-content-box), so it maps 1:1 to the screen at every window size and display scale and
  text and lines stay sharp. Browsers without that box keep the rounded size.
- Text lines, the same in every DrawnUI engine: each line is as tall as its own spans and at least
  the label font's own line: the largest ascent plus the largest descent (times `line_height`)
  rounded to whole pixels; the baseline sits the line's descent above its bottom, and the room a
  `line_height` above 1 adds is split above and below the text; a font with a leading puts
  leading x `line_spacing` between lines. Labels, rich labels, editors and button captions follow
  it; text can move by a pixel and multi-line blocks can change height by a few pixels.
- Font sizes are whole pixels (font size x scale, rounded), and shaped text (right to left,
  emoji, complex scripts) sits on a whole pixel, as in every DrawnUI engine.
- Paragraphs: a quarter of the label font's line between paragraphs by default
  (`paragraph_spacing` 0.25, as in every DrawnUI engine), so text with `\n` grows a little taller;
  `paragraph_spacing(0)` keeps paragraphs tight. An auto-height editor counts the paragraph space
  and each line's own height.

### Added

- `Gesture::wheel_zoom`: the wheel asks to zoom (Ctrl or Cmd held, or a touchpad pinch, which browsers
  send as Ctrl + wheel); controls that zoom take only these and leave a plain wheel to the scroll.
  Hosts flag it with `App::wheel_zoom`.
- `GestureCx::scroll_around(vertical)`: whether a scroll around the control moves on that axis and would take a
  pan the control leaves (a model viewer keeps every drag when nothing could scroll).
- Idle GPU work for controls: `LayoutCx::request_idle_gpu` asks for one `Control::idle_gpu` call
  after a coming frame, with the GPU context and the control's place on the canvas; at most one
  control works after a frame (add-ons render ahead of being seen with it). Nothing runs while no
  control asks.
- `SkiaLabel::line_height_uniform`: every line as tall as the tallest one (off by default).
  `SkiaLabel::lines_height(n)`: the height n lines take, gaps included.

- `drawnui::display_refresh_rate()`: the display's rate in Hz from each host (the monitor, the
  Android vsync period, the Apple screen, measured frames on the web); 60 until known.
- `TouchEffect::long_press_time_ms_default` / `set_long_press_time_ms_default`: the long press time
  of the app (C# `TouchEffect.LongPressTimeMsDefault`), read when a press starts.
- `Cx::selected_text` and `Cx::clear_text_selection`: the page's selected text for an app's own Copy
  / Cancel menu; `SkiaLabel::set_selection_color` sets the selection color of every label.
- `Control::on_touch_context_menu`: the control that took a touch long press hears whether its
  context menu was taken.
- Feature `http`: desktop and phone hosts download `http://` and `https://` assets (a model, an SVG,
  a Lottie) on a thread of their own; apps without it build as before.
- GPU handles for add-ons: `Gpu::gl_proc_address`, `Gpu::metal_handles`, and Vulkan images Skia can
  borrow.
- An add-on API: controls made in other crates (add-ons such as `drawnui-add3d`) run their own frame
  loop (`Cx::start_frame_loop` with a `FrameFn` answering a `FrameTick`, `Cx::stop_frame_loop`) and
  call the handlers the app gave them with the app state (`Cx::with_control`, `downcast_state`),
  load bytes by url (`Cx::fetch_bytes`), reach a control by id (`Cx::find_mut`) and restart their
  loop from layout when scrolled back into view (`LayoutCx::cx`). Nothing changes for apps that do
  not use it.

## 0.1.0-preview.37 (crates.io, 2026-11-08)

### Added

- Designer actions: `Ui::designer_action("Levels/Level 3", |app, cx| ...)` declares a named state
  the DrawnUI Designer can jump the app to; it lists them under the app's screens, grouped by
  path, and runs one on a click. `Cx::add_designer_action` / `Cx::remove_designer_action` while the
  app runs; `Ui::designer_actions`, `Ui::run_designer_action` and `Ui::designer_actions_revision`
  for the designer's agent. Nothing runs unless a designer asks.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.36 (crates.io, 2026-11-07)

### Changed

- The Menu key, Shift+F10 and a screen reader's "show menu" count as handled only when a control's
  `on_context_menu` or the app's `Ui::on_context_menu` took the request.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.35 (crates.io, 2026-11-07)

### Added

- The Menu key and Shift+F10 open the context menu of the control in keyboard focus, at its center:
  the first control up from it with `on_context_menu`, else `Ui::on_context_menu`, with
  `ContextMenuSource::Keyboard`. A screen reader's "show menu" does the same on its node
  (`App::accessibility_context_menu`; `AccessibilityNode::has_context_menu`). The app's key
  handlers see the key as handled. With nothing in keyboard focus the menu opens where the
  pointer is. `Ui::keyboard_context_menu` asks for it from code.

### Changed

- A focused `SkiaEditor` hides its caret and stops blinking while another app has the keyboard
  (no frames meanwhile); it keeps its focus, and the caret shows again in the same field when the
  window gets the keyboard back. `Control::on_window_focus` tells the focused control.

### Breaks

- `AccessibilityNode` has a new field, `has_context_menu`: code that builds one lists it.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.34 (crates.io, 2026-11-07)

### Added

- `Ui::on_system_theme_changed(|app, theme, cx| ...)` and `Cx::system_theme()`: the system's light
  or dark appearance (`SystemTheme::Light` / `Dark`), once when the host learns it, then on every
  change. Windows, macOS and the browser (`prefers-color-scheme`); Linux where the desktop reports
  it. `App::system_theme` for hosts, `Headless::system_theme` for tests.
- Copy and paste on macOS and iOS: `Cx::set_clipboard`, `Cx::request_paste` and the editor's
  Cmd+C / Cmd+X / Cmd+V use the system pasteboard.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.33 (crates.io, 2026-11-06)

### Changed

- Tap and press animations (`animation_tapped` Ripple, the button's press ripple, a tappable span's
  ripple) play for a finger, a pen or the left mouse button only: a right click that opens a context
  menu shows none. Tapped events and the buttons that raise them stay as they are.
  `Gesture::is_primary()` tells such a press.
- SkiaDrawer: a touch that does not pan while the drawer moves to a snap (opened or closed in
  code, or after a swipe) lets it finish that move; a pan still takes the drawer from where it is.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.32 (crates.io, 2026-11-05)

### Added

- `Ui::on_app_closing(|app, cx| -> bool)`: the app's closing step on the desktop (the window's close
  button, Alt+F4, Cmd+Q); false keeps the window open, and `Cx::close_app()` ends the app later
  without asking again. Without a handler the window closes as before. `App::app_closing` for hosts;
  `Headless::request_close` and `take_close_app` for tests.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.31 (crates.io, 2026-11-05)

### Added

- `Host::on_frame_requested(f)`: a host that draws on demand hears when another thread changed
  something (`Waker::invalidate`), once until the next frame takes the changes, on the thread that
  made the change (DrawnUI .NET `DrawnView.FrameRequested`).
- `PopupId::get()`: a popup's number, the `id` its window request carries.
- `.accessibility_modal(true)` (aria-modal): while that control shows, screen readers and Tab keep to
  it and to the popup windows open; the keyboard moves into it and back when it goes; with several,
  the one on top. Its node is read as a modal dialog.
- For tools (DrawnUI Designer): `ControlId::to_bits` / `from_bits` (an id as one number; an id of a
  control that is gone finds nothing). With feature `designer`: `Tree::drawn_rect(id)`,
  `Ui::hit_test_visual(point)` (the control a person sees at a point, through layouts that draw
  nothing), `Ui::on_after_frame(|ui, frame|)` (draw over each frame, read it, apply edits on the UI
  thread), `Tree::is_internal(id)` (controls the engine makes for itself), `Tree::popup_roots()`,
  `Tree::popup_rect(id)`,
  `Ui::snapshot_popup(id, gpu)`, `Ui::render_offscreen(gpu, w, h, scale, time)`,
  `Waker::request_hidden_frame()` (a frame off screen while the window is minimized),
  `Host::request_window_focus()`, and the case names of a choice in `PropInfo::choices`. Also with
  `designer`: `designer::control_types()` and `designer::create(type_name)` (a control of that type
  with its constructor's defaults), `Cx::move_to(control, parent, index)` (a control with everything
  inside it into another parent, its id, handlers and state kept) and `Tree::is_templated(id)` (a
  layout that makes its children from items).
- `Ui::arrows_start_keyboard_navigation(true)`: while nothing has the keyboard, the first arrow key
  starts keyboard navigation (Down / Right as Tab, Up / Left as Shift+Tab); off by default.
  `Cx::set_arrows_start_keyboard_navigation(on)` changes it at run time: a game screen turns it off
  while it plays.
  `Ui::has_no_keyboard_focus()` tells whether nothing has the keyboard.
- `KeyEvent::handled`: the window-level key handlers learn whether the canvas's keyboard navigation
  used the key (DrawnUI `KeyboardManager.IsKeyHandled`); `Ui::mark_key_handled` (`App::mark_key_handled`)
  for a host that used a key itself; `Cx::keep_accessibility_focus()` keeps the focus where it is as a
  popup closes.
- `.keyboard_wrap(true)` on an arrow-key group (a menu, a list): the arrow keys go round, from the
  last item to the first and back.
- `accessibility_is_expanded` (`set_accessibility_is_expanded`): a control that opens a menu or a list
  reads expanded or collapsed to screen readers (aria-expanded; AccessKit expanded).
- `Cx::set_accessibility_focus(control)`: app code moves the keyboard and screen-reader focus to a
  control (a custom menu that moves its own highlight).
- `Ui::set_screen_reader_running` (and `App::screen_reader_running` for hosts): whether a screen
  reader reads the app; the desktop host follows AccessKit.

### Changed

- A draggable scroll bar takes presses only while it shows (or is kept visible): a click on the strip
  of a faded-out bar goes to the content.

- SkiaShell popups and modals are accessibility modals: while one is open, the page under it is not
  read and Tab stays in it.
- A live region (`accessibility_live`) is read by screen readers on the next frame after it changes.
- One key order on every host, as DrawnUI .NET: the focused control's own key handling, then the
  canvas's keyboard navigation (Tab, Enter / Space, group arrows, sliders, Escape closing the top
  popup), then the controls that listen to every key (`listen_keys`, `DrawnGame`) and the window-level
  handlers, all with `KeyEvent::handled`: a game skips the keys navigation used. In the browser, Enter or
  Space on an overlay element presses it first and reaches the app as handled.
- When a popup window closes, an app's `set_accessibility_focus` in that frame wins over the return of
  the keyboard to the popup's opener.
- Browser: menu items with a checkbox or radio role read checked or not checked.
- A menu or dropdown in a popup window of its own takes the keyboard on its checked (else first) item
  once its window shows, as on the canvas.
- A gradient's `light` above 1 multiplies each color's HSL lightness and keeps its hue and saturation,
  as .NET MAUI does: lighter colors stay vivid.
- A label's `fill_gradient` goes to one place: the background when the label has a background color
  with alpha above 0 (the glyphs keep `text_color`), else the glyphs.
- The arrow keys, Home, End, PageUp and PageDown in a recycled list or layout reach every item: the
  scroll brings an item that is not drawn yet into view, then it gets the keyboard.
- When the control the keyboard is on leaves the screen, the keyboard follows the screen reader if
  one runs, else it goes to nothing and the keys are the app's again.
- A control behind an open dialog that still holds the keyboard is no focus: Enter does not press it
  and the first arrow key starts inside the dialog.
- Browser: while a dialog is open, the accessibility overlay itself is the dialog around its controls.
- A looped carousel: a finger release moves one slide at most from the slide the gesture started on,
  also across the wrap.

### Breaks

- `AccessibilityNode` (custom hosts) has new fields, `modal` and `is_expanded`; `KeyEvent` has a new
  field, `handled`.
- A control that listens to every key (`listen_keys`, `DrawnGame`) hears a key after the canvas's
  keyboard navigation: a game skips the keys it used (`!event.handled`), or a focused button's Space
  reaches both.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.30 (crates.io, 2026-11-02)

### Added

- Tooltips: `.tooltip("Save")` on any control shows its text when the mouse rests on it (600 ms),
  centered above it (below it where there is no room above) and staying put while the mouse moves
  over it, at once when moving to the next control; it closes when the mouse
  leaves, on a press, the wheel or a key, and never shows for touch. `Ui::tooltip_style` sets the
  look and the delays (or builds custom content); `Ui::tooltips_from_accessibility(true)` shows a
  control's accessibility hint, or the label of an icon control, when it has no tooltip. On the
  desktop the tooltip is a window of its own, so it can reach past the app window's edge.
  `TooltipStyle::at_cursor` opens it at the mouse instead; `offset_x` / `offset_y` move it.
  `Cx::set_tooltip_style` and `Cx::set_tooltips_from_accessibility` change them at run time.
- `Ui::on_popup_window_closed`: runs for every popup window that closed, whatever closed it (a menu
  bar unselects its title). The wheel outside a popup window closes it and still scrolls.
  When a popup window closes, the keyboard goes back to the control that opened it (a menu bar's
  title, a dropdown's button), as native menus do.
- `PopupWindowOptions::passive`: a popup that only shows (no input, no accessibility node), as a
  tooltip; `PopupWindowOptions::tooltip` and `place_tooltip` place it.
- Popup windows close when the app's window loses the keyboard, on every host, and a closed popup
  leaves the accessibility tree in the next frame, so the keyboard and screen readers move on at
  once. On macOS a popup window shows only what it draws: round corners and its own shadow.

### Changed

- The default `SkiaSwitch` (no ControlStyle) is 46 x 22 points, a low track that fits a settings
  row; its thumb is 18 points. The other styles keep their sizes.
- The default look (no ControlStyle) uses the blue accent #3B82F6 on buttons, switches, checkboxes,
  radio buttons, sliders, progress bars and the editor caret.

### Breaks

- `PopupWindowOptions` has two new fields (`passive`, `tooltip`): write it with `..Default::default()`.
- `PopupWindowRequest` (custom hosts) has two new fields, `passive` and `tooltip`.

## 0.1.0-preview.29 (crates.io, 2026-11-01)

### Added

- `Cx::editor_cursor_at(editor, point)`: the caret index a tap at a point would place, for an app
  that focuses a field itself and puts the caret where the user tapped. (1140c8a)

### Changed

- A caret placed right after `set_text` (`set_cursor_position`, `select_all`...) lands in the new
  text: `set_cursor_position(usize::MAX)` puts it after the new text.
  (1140c8a)

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.28 (crates.io, 2026-10-31)

### Changed

- Faster layout of text: a label measures each word once and keeps it while its text and fonts stay
  the same, so a new layout (a resize, a parent that changed, a column fitting its content) only
  breaks the measured words into lines. A full layout of a page of cards takes about a third less
  time than in preview.26.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.27 (crates.io, 2026-10-31)

### Added

- Tools can read a running app: `Tree::type_name`, `Tree::screen_rect` (where a control shows,
  through scrolling and transforms) and `Ui::hit_test` (the control seen at a point). With the
  feature `designer`, `Tree::props` and `Tree::set_prop` read and write every property of a control
  by name, as text. (1f35892)
- `PopupWindowOptions::cpu`: a popup window drawn on the CPU with per-pixel alpha (Windows), so
  round corners and shadows show the desktop through them. `PopupWindowOptions::on_canvas`: a popup
  drawn on the app's canvas also on the desktop. (beb18ae)
- `Cursor::ResizeLeftRight` and `Cursor::ResizeUpDown`, for splitters (desktop and browser).
  (f1007c4)
- Feature `hot-reload` for the browser: an app built as a side module is swapped into the running
  page with `hotSwap` and keeps its state (`hot_reload!`). (b96284a)

### Changed

- A Column with no width set (a Row with no height set) that does not fill is as wide as its widest
  child; a child that fills it counts with its content size, up to the room there is, and is then
  stretched to the column's width. Give the column a width, or make it fill, when it should take
  all the room. (35c2508)
- Labels lay their text out less often when only the room around them changes. (aaf89be)
- Popup windows close when the app's window is moved, resized or minimized, as native menus do.
  (3531743, 301cee2)
- A popup with an arrow-key group in it (a menu, a dropdown list) takes the keyboard as it opens, on
  its current choice (a checked radio, option or tab item), else its first item. While a popup is
  open, Tab goes round its stops. (bc37c03, 44c29df)
- The arrows move between the items of a group whose role sits on a wrapper around their layout,
  and through a menu or list whose items sit in several columns, in reading order. (bc37c03, 44c29df)

### Breaks

- `PopupWindowOptions` has two new fields: write it with `..Default::default()`.
- `Cursor` has two new cases: a `match` over it needs them (or `_`).
- `PopupWindowRequest` (custom hosts) has a new field, `cpu`.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.26 (crates.io, 2026-10-31)

### Changed

- A cached label keeps the ink that reaches past its letters' boxes, such as the hook of "j" or an
  italic slant, so it looks the same with every cache type.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.25 (crates.io, 2026-10-31)

### Changed

- A single-line `SkiaEditor` puts Arabic or Hebrew text with Start alignment at the right edge of the
  field, as Start does in a label.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.24 (crates.io, 2026-10-31)

### Changed

- `HorizontalTextAlignment` Start and End follow each paragraph's direction: an Arabic or Hebrew
  paragraph starts at the right edge of a label or an editor (End puts it at the left). Center is
  unchanged, and left-to-right text works as before.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.23 (crates.io, 2026-10-30)

### Changed

- `SkiaEditor`: Left / Right at the visual end of a line with mixed directions stays there; it moves
  on only to the next or the previous line.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.22 (crates.io, 2026-10-30)

### Changed

- `SkiaEditor` in right-to-left and mixed text: the caret is drawn where its position is on screen,
  a tap puts it under the finger, Left and Right move it on screen, and a selection highlights the
  selected letters. Taps and arrows never stop inside an emoji sequence or between a letter and its
  marks. A label's own text selection follows the same rules.

### Added

- `TextLine`: `lefts`, `rtl`, `base_rtl`, `index_at_x()` and `boxes()` for editors built on a label.

### Toolchain

Skia crates unchanged (0.153.7). New dependency: `unicode-segmentation` 1.13.

## 0.1.0-preview.21 (crates.io, 2026-10-30)

### Changed

- A space between spans keeps the style of the span it was written in: a highlighted, underlined or
  colored span no longer takes the space before it, and its own spaces stay inside its background.
  Two spans that both have a space at their meeting point keep both spaces.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.20 (crates.io, 2026-10-30)

### Added

- Text shaping with HarfBuzz (`harfrust`) where the text needs it: Arabic and Hebrew letters join and
  run right to left, lines mixing right-to-left and left-to-right text follow the Unicode
  bidirectional order, Indic and South-East Asian scripts get their conjuncts and vowel signs, and
  emoji sequences (families, skin tones, flags, keycaps) draw as one emoji. Other text keeps the
  plain, faster path.
- `SkiaRichLabel`: `***bold italic***` and `___bold italic___`.

### Toolchain

Skia crates unchanged (0.153.7). New dependencies: `harfrust` 0.15, `unicode-bidi` 0.3.

## 0.1.0-preview.19 (crates.io, 2026-10-30)

### Changed

- A swipe on a carousel moves at most one slide, as phone paging does: from slide N a release lands on
  N-1, N or N+1, however far the finger dragged and however fast it flicked. `scroll_to` and
  `selected_index` still go anywhere.
- An editor focused from code shows its caret at once, at the end of its text, so typing appends. A
  caret position the app set before focusing is kept.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.18 (crates.io, 2026-10-27)

### Added

- `SkiaLayout::item_at(x, y)`: the item under a point in any templated layout, also where items sit
  side by side (Row, Wrap, Masonry, Grid, a split Column). For drag and drop over a grid of tiles.

### Changed

- Keyboard arrows in a masonry go to the tile on screen that way: Up / Down along the column,
  Left / Right to the nearest tile of the next column, PageUp / PageDown one screen along the column.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.17 (crates.io, 2026-10-27)

### Added

- Masonry layout: `SkiaMasonry` (`LayoutType::Masonry`). `split` columns of equal width, each item
  placed under the shortest column, so items of different heights leave no gaps. Works with children
  and with `items` (recycled views, taps, `scroll_to_index`, `on_load_more`); an append or a changed
  item measures only those items.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.16 (crates.io, 2026-10-25)

### Changed

- Frosted glass (SkiaBackdrop) follows every transform: inside a scaled, moved, rotated or 3D-turned
  parent it shows exactly what is behind it, with the same blur on screen.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.15 (crates.io, 2026-10-25)

### Changed

- A shader effect on a control with a picture cache (Operations, OperationsFull: the default of
  SkiaShape, SkiaLabel, SkiaSvg) now replaces the control and works on its content, as on an Image
  cache: its picture is drawn into an image once per cache, which is the effect's `iImage1`. Before, the
  picture was drawn and the effect over it, so a transparent result (a dissolve) left the content
  showing. Uncached controls are unchanged: they paint, then the effect draws over them.
- A SkiaBackdrop inside a picture cache (a parent's Operations / OperationsFull cache, or its own)
  keeps the copy of what is behind it that was made when the picture was recorded, as in DrawnUI for
  .NET: the library no longer records a parent's cache again because a backdrop is inside it. Give
  the parents of a backdrop `use_cache(CacheType::None)` (or an Image cache that holds what the glass
  should show). The backdrop logs this once.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.14 (crates.io, 2026-10-25)

### Fixed

- macOS: popup windows never came on screen (the window was made at the right place but stayed
  hidden). They now show at once, without taking the key window from the app; checked on a Mac in
  the example and in an app.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.13 (crates.io, 2026-10-25)

### Added

- `Ui::on_window_focus` and `Cx::window_focused`: the app's window got the keyboard or lost it to
  another app, once per change. On the desktop it comes right away from the window's focus events
  (a popup window of the app is not leaving it); when a click brings a background window forward,
  Windows and macOS report the focus before that click's Down reaches any control. The browser
  reports window focus and blur, phones the app being shown or hidden. Hosts: `App::window_focus`.

### Toolchain

Skia crates unchanged (0.153.7).

## 0.1.0-preview.12 (crates.io, 2026-10-25)

### Added

- Popup windows (`Cx::open_popup_window`, `PopupAnchor`, `PopupWindowOptions`, `PopupId`): any
  controls shown over everything from a point, a rect or a control, placed as native menus are
  (flipped where the screen ends). On Windows, macOS and Linux X11 each one is a window of its own that
  may extend past the app's window (frameless, on top, no taskbar entry; on Windows it never takes the
  activation); in the browser, on Android, iOS and Wayland it is drawn on the canvas. It closes on a
  press outside, Escape, the app losing the keyboard, or `close_on_pointer_leave`. Hosts:
  `Host::popup_windows`, `App::popup_frame` and the other `App::popup_*` methods. Example
  `examples/popups`.
- AI skill `skills/drawnui-port-net-to-rust`: porting DrawnUI .NET apps and controls to Rust
  (workflow, C# to Rust mapping, custom controls, a worked example).

### Toolchain

Skia crates unchanged (0.153.7). Popup windows are checked on Windows and on Linux X11; on macOS
they did not come on screen in this version (fixed in preview.14).

## 0.1.0-preview.11 (crates.io, 2026-10-21)

### Added

- Android on Vulkan: Skia is told the device features the device was made with (the sampler YCbCr
  conversion), so images with a YCbCr conversion (camera frames in the device's own format, imported
  with `import_vulkan_image`) can be drawn. `VulkanHandles::sampler_ycbcr_conversion` now means Skia
  knows it too.

### Changed

- App hidden / shown (`Ui::on_visibility_changed`, `Control::on_app_visibility`) follows DrawnUI C#'s
  moments: Android hidden at onPause and shown at onResume (before: hidden only when the window ended
  at onStop, so a system dialog or a split-screen switch counted as shown), iOS shown only when the app
  is active again (before: already when it came to the foreground); hidden on resigning active as
  before. Each change is reported once (Android and iOS sent several events for one change). Android
  apps need the DrawnUi/winit fork at rev fd36859 (README).

### Toolchain

The Skia crates move to 0.153.7 (drawnui-skia-safe `BackendContext::set_device_features2`); Skia
itself is the same as 0.153.6.

## 0.1.0-preview.10 (crates.io, 2026-10-19)

### Added

- 3D transforms (C# RotationX, RotationY, RotationZ, TranslationZ): `rotation_x` / `rotation_y` turn a
  control around its horizontal / vertical axis through the anchor, seen with perspective (a camera
  at 576 pixels, as DrawnUI); `rotation_z` turns it after them; `translation_z` is depth: positive
  comes toward the viewer and draws bigger, negative goes away and draws smaller, turned or flat
  (576 / (576 - z): -300 = 0.66x, +150 = 1.35x). A tap goes through the inverse matrix, so a turned
  control takes it where it is drawn.
- `Waker` (`Cx::waker`, `Ui::waker`): another thread marks a control dirty and wakes the frame loop,
  for data that arrives off the UI thread (camera frames, sensors). The marks are applied at the
  start of the next frame; a burst wakes the loop once; no frames while nothing comes. In the
  browser the page script calls `requestFrame` after it.
- `Control::on_app_visibility`: a control that listens (`Build::listen_app_visibility`,
  `Cx::listen_app_visibility`) hears the app hidden and shown, at the moments of
  `Ui::on_visibility_changed` (C# `Super.OnNativeAppPaused` / `OnNativeAppResumed`).
- Device rotation (C# `Super.DeviceRotationSnap`, `Super.OrientationChanged`): `Cx::device_rotation`
  is how the device is held, 0, 90, 180 or 270 degrees clockwise from its natural position
  (LandscapeRight 90, LandscapeLeft 270), snapped at 45 degrees; flat counts as 0, as in C#. A
  control that listens (`Build::listen_device_rotation`, `Cx::listen_device_rotation`) hears each
  new value (`Control::on_device_rotation`). Android reads the accelerometer every 200 ms (as C#'s
  OrientationEventListener), iOS reads it through CoreMotion by the same rule (C# reads UIDevice's
  orientation; here it stayed unknown on a phone held still from launch), both only while a control
  listens and the app is in front. 0 on the desktop and in the browser.
- `Cx::postpone_before_draw` (C# `PostponeExecutionBeforeDraw`): runs a closure with the app state
  at the start of the next frame, whatever is shown.
- `PaintCx::gpu`: the frame's GPU context for a control's paint (`None` on the CPU and in pictures
  for bake workers), to draw textures made outside Skia (a camera frame): `Gpu::backend`,
  `import_gl_texture` (2D or external OES), `import_metal_texture`, `import_vulkan_image`,
  `vulkan_handles`, `reset_gl_state`, and `frame_serial` / `completed_serial` to release a
  borrowed texture once the GPU finished the frame that drew it. drawnui now depends on
  drawnui-skia-bindings directly (the crate skia-safe already uses).
- Android on Vulkan: the device is made with what importing camera and video frames needs, where
  the device has it (VK_ANDROID_external_memory_android_hardware_buffer with
  VK_EXT_queue_family_foreign, sampler YCbCr conversion, external memory, dedicated allocation,
  external semaphores) and Skia is told the enabled extensions; `VulkanHandles::hardware_buffers` /
  `sampler_ycbcr_conversion` say what was enabled. Skia itself does not sample YCbCr images yet
  (the Skia crates do not pass device features to it).
- `props!` takes doc comments for the three items it makes (before each name) and passes a
  property's doc comments onto its setter too, so a crate that denies `missing_docs` can use it;
  the syntax without them is unchanged.
- `ImageProps::build_paint` is public: the paint SkiaImage draws with (effects, blur, the app's
  filters), for controls that draw their own pictures.
- Off-screen children: `LayoutCx::measure_child_scaled` / `arrange_child_scaled` lay a child out
  at a scale of its own (a video recording's overlay), `PaintCx::record_child` records it as a
  picture another thread can replay, `Base::content_epoch` says when it changed. Such a child is
  never painted on screen, takes no gestures and has no accessibility node.
  `PaintCx::child_count` / `child` / `child_base`.
- `DRAWNUI_NO_ACTIVATE=1` (desktop): the window opens without taking the foreground or flashing
  in the taskbar, for runs that scripts or test tools start while someone works at the machine.
- Pinch and turn (C# `Manipulation`): while two or more fingers are down, Panning carries
  `Gesture::manipulation` (`scale`, `rotation`, their totals, the center, `touches_count`);
  `Gesture::touches` counts the fingers; a second finger makes the press no tap. The hosts send the
  other fingers through `App::pointer_finger` (Android, iOS, the browser); `Headless::pinch`.

### Changed

- The FPS pill (`Ui::show_fps`) and SkiaLabelFps count every frame drawn in a row, also the frames
  input or the `Waker` asked for (a camera preview showed "FPS -"), as C# counts every canvas
  frame; after a pause of more than 100 ms the count starts again.

### Breaking

- `Gesture` has two more fields, `touches` and `manipulation`: code that builds a `Gesture` with a
  struct literal sets them (`0`, `None`).

### Fixed

- A cached bitmap (Image, ImageDoubleBuffered, ImageComposite) drawn scaled, turned or skewed showed
  stair steps on every edge: it was always blitted with nearest sampling and an aliased border. It now
  takes linear sampling with mipmaps whenever its own transform, an ancestor's or the picture it is
  recorded into distorts it (a cached child of a turned SkiaShape), with an antialiased border; a
  picture holding such bitmaps is recorded again when it starts or stops being distorted. Moved only,
  it stays nearest, pixel for pixel. A tilted cached card against the same card uncached: 252 pixels
  off by more than 48 before, 0 now.
- Windows: a minimized window was never reported hidden (`Ui::on_visibility_changed`,
  `Control::on_app_visibility`), because winit reports no occlusion there. Minimizing now counts as
  hidden and restoring as shown; a window covered by another one still counts as shown.

### Docs

- How a page script feeds the app in the browser (`DrawnUi.start` returns `module` and
  `requestFrame`; a WebGL texture registered in `module.GL.textures` for `import_gl_texture`), in
  `web/drawnui_host.js` and the public skill.
- Transforms, 2D and 3D, in the public skill: the pivot, rotation_x / rotation_y with measured
  sizes, a card's back side, translation_z as depth, smooth cached content, taps through 3D.

### Toolchain

The same as 0.1.0-preview.9: the Skia crates stay at 0.153.6.

## 0.1.0-preview.9 (crates.io, 2026-10-15)

### Changed

- `responds_to_gestures` is the one switch that turns a control's input off, and accessibility
  follows it (DrawnUI 6w, DrawnUi.Net 31e5e564). SkiaButton has it now; its `is_disabled` /
  `set_is_disabled` stay as deprecated aliases of the opposite.

### Breaking

- SkiaButton's `p.is_disabled` field is gone: read `p.responds_to_gestures` (the builder and setter
  keep working, deprecated).

### Docs

- The public skill (`skills/drawnui-rust`) covers switching input off and the iPhone's slow-drag stall
  (the system holds a touch's moves while it decides on a system swipe; not an engine bug).

### Fixed

- A tap on a switched-off button, switch, checkbox or radio fell through to the control under it. It
  now stops there and does nothing: the press, the tap, the long press and the context menu are taken;
  moves, the wheel and hover pass on. No pressed state, no tapped / `on_down` / `on_up` handler (the
  press handlers follow the control's "can interact" answer). A scroll, drawer or carousel that is off
  still lets its content take taps.

### Toolchain

The same as 0.1.0-preview.8: the Skia crates stay at 0.153.6.

## 0.1.0-preview.8 (crates.io, 2026-10-10)

### Fixed

- SkiaShell with the browser history: a hash typed into the address bar, or a plain `#/route` link,
  while a page was open went back to the root instead of opening that hash (the new browser entry
  has no depth of the shell's, read as 0 = a Back to the first entry). An entry is now taken as a
  Back only when its hash is the stack it was pushed with.

### Toolchain

The same as 0.1.0-preview.7: the Skia crates stay at 0.153.6.

## 0.1.0-preview.7 (crates.io, 2026-10-10)

### Changed

- `accessibility_role` and `accessibility_live` take any text, not only a constant: a role from
  data or a binding (`String`) works as an `Aria` constant does, which stays free
  (`Cow<'static, str>`, as DrawnUI's string AccessibilityRole).

### Added

- A scroll's content, header, footer and refresh indicator can be set or removed at run time:
  `Cx::set_scroll_content`, `set_scroll_header`, `set_scroll_footer`, `set_refresh_indicator`
  (DrawnUI's settable SkiaScroll.Content / Header / Footer / RefreshIndicator).
- `on_down` / `on_up` on every control (DrawnUI SkiaButton Down / Up): a press and its release, with
  the point in the control's points; the control gets them when it takes the press or no child under
  it does. A tap gives Down, Tapped, Up (the recognizer's order; C# raises Up before Tapped).
- SkiaSvg `on_success` / `on_error` (DrawnUI Success / Error): the picture of a source or markup is
  there, or could not be loaded or parsed; on the next frame, with the source.
- SkiaSprite `on_started` / `on_finished` (DrawnUI Started / Finished): playing starts; it ends
  after the last run, or when stopped or started again while it plays (Finished, then Started).
- `Mut::set_scale` and `ControlProps::scale()` (DrawnUI `Scale`: sets scale_x and scale_y together,
  reads the smaller), beside the builder's `scale`.
- SkiaCarousel `on_scrolled` / `on_stopped`; SkiaDrawer `on_scrolled` / `on_stopped` /
  `on_transition_changed` (DrawnUI SnappingLayout.Scrolled and TransitionChanged, Stopped): the
  position in points, once a frame while it moves; where it came to rest.
- SkiaScroll `max_velocity`, `max_bounce_velocity`, `rubber_effect`, `rubber_damping`,
  `change_distance_panned`, `scrolling_speed_ms`, `auto_scrolling_speed_ms` (DrawnUI properties of the
  same names and defaults; they were fixed values), and `Cx::set_viewport_offset_x` / `_y` (DrawnUI
  ViewportOffsetX / ViewportOffsetY set: a jump, kept inside the content).
- SkiaSwitch / SkiaCheckbox / SkiaRadioButton `default_value` (DrawnUI DefaultValue): a change sets
  `is_toggled` without running `on_toggled`.
- SkiaButton `lock_panning` (DrawnUI LockPanning): the button keeps the pans of its press, a scroll
  under it stays still.
- SkiaSprite `Mut::set_current_frame` (DrawnUI CurrentFrame set).
- SkiaEditor `is_focused(true)` on the builder (DrawnUI IsFocused): the editor takes the focus once
  mounted.
- SkiaShaderCarousel `on_from_to_changed` (DrawnUI FromToChanged): the transition is between other
  slides; read `transition_from_index` / `transition_to_index` in it.
- SkiaDecoratedGrid's line defaults are written with its public `horizontal_gradient()` /
  `vertical_gradient()`, so code that copies a default can reset to it.

### Breaking

- `AccessibilityNode::role` and `live` are `Cow<'static, str>`: compare `&*node.role`.

### Fixed

- The hand cursor showed over everything inside and beside an open SkiaShell popup (its background
  wrapper takes taps to close it) and over disabled buttons: the cursor now follows the control's own
  "can interact" answer, as the accessibility snapshot does.
- `Cx::open_url` did nothing on Android and iOS: Android starts an ACTION_VIEW intent, iOS calls
  UIApplication `openURL:options:completionHandler:` (type-checked; not run on a device yet).
- No per-frame checks while content moves or animates: the animators of hidden controls and the
  hover of hidden controls are looked at again only after a change that can show or hide a control
  (`is_visible` set, a mount, a list cell shown or released, a new animator), not every frame; a
  frame that something else asks for walks no ancestors for queued changes; SkiaShaderCarousel looks
  at its transition while moving only with an `on_from_to_changed` handler.
- A side or bottom drawer dragged and held still before the release closed (or opened): any speed
  toward the next snap point went there, also a resting fingertip's drift. Every snapping control
  now counts a release under 100 points per second as no speed, as the carousel already did
  (C# 662cb81b).
- A label wrapping in a star column of a Grid next to an Auto column was cut to one line with an
  ellipsis: its Auto row took the height of a first measure at the grid's whole width. A child on
  a single Auto row is offered the height the row can still grow to, and the row grows to it
  (C# 7cf1007c). A vertical Fill child on such a row is measured once more (unbounded, for the row).

### Toolchain

The same as 0.1.0-preview.6: the Skia crates stay at 0.153.6; built and tested with Rust 1.94.1.
The install examples (README, the skill, the templates) now name `drawnui = "0.1.0-preview"`, the
newest preview, instead of one version.

## 0.1.0-preview.6 (crates.io, 2026-10-08)

### Added

- Web host: `DrawnUi.start({ resolveAsset })`. The page decides where every file the engine loads
  comes from: images, GIFs and sprites (the decode worker too), fonts, SVG, Lottie and shaders. A
  string is used as is (a `blob:` url works); `undefined` loads the url as before.
- Web host: `DrawnUi.start({ fonts: [{ alias, url, weight }] })` registers fonts from the page before
  the first frame, as the app's `Ui::font`. A page font never becomes the default font: labels
  name it with `font_family`.

### Fixed

- macOS / iOS (Metal): the frame's input, animations and layout run before the next drawable is
  taken, so waiting for it no longer adds to the frame (`Ui::prepare`, `App::prepare`).
- A control that changes under a hidden screen (a live picture behind a pushed page) asked for a
  frame each time; it asks for none now and shows its latest state when the screen is shown again.
  Animations of hidden controls (the control or an ancestor) pause and go on from where they were
  when shown (C# 329f6c44).
- A recycled templated Grid with `invert` bound almost every item again when items were appended
  (141 binds for 12 new items at 170): every slot was measured again for its new row's height. A
  view that does not fill its height and fits keeps its size now (35).
- SkiaLottie applies layer masks (Skottie's geometric merge: add, subtract, intersect, lighten,
  darken, difference, inverted). A spinner made of masked solid layers drew as a filled square.

### Toolchain

The same as 0.1.0-preview.5: the Skia crates stay at 0.153.6.

## 0.1.0-preview.5 (crates.io, 2026-10-08)

### Added

- Hover for cards and lists (a3946c8): `receives_hover` (on by default for buttons, sliders, toggles, carousels
  and drawers), `is_hovered` on every control under the mouse that takes hover, `on_hovered`,
  `Ui::hovered`. While a scroll, carousel or drawer moves its content, hover waits and is checked
  once when it stops; leaving the canvas clears it at once; touch never hovers.

### Changed

- ImageComposite draws a change deeper than a child again by its area only (a card in a stack in the
  cached list), where it was and where it is, transforms included; past 16 areas or half the control
  it draws everything (a3946c8).

### Fixed

- A U+FE0F (after an emoji), a zero width joiner or a tag that no font of the label has drew a
  missing-glyph box; it draws nothing now (e8078b4).
- ImageComposite drew its content shifted when a child's effects margin moved to another side at
  the same total size (a glow); such a change draws everything again (e8078b4).

### Breaking

- `CompositeRecord` has the fields `areas` and `changed`, and is no longer `Eq`.

### Toolchain

The same as 0.1.0-preview.4: the Skia crates stay at 0.153.6.

## 0.1.0-preview.4 (crates.io, 2026-10-06)

### Added

- API docs on docs.rs for `drawnui` and the Skia crates (`drawnui-skia-bindings` /
  `drawnui-skia-safe` 0.153.6 ship the bindings docs.rs builds with, offline).

### Toolchain

The same as 0.1.0-preview.3, with the Skia crates at 0.153.6 (DrawnUi/rust-skia `drawnui-crates`,
3c86a74; Skia unchanged, archives at https://github.com/DrawnUi/rust-skia/releases/tag/0.153.6, key
prefix `3c86a74286ccd80ee10e`).

## 0.1.0-preview.3 (crates.io, 2026-10-06)

### Added

- Skia prebuilt for every platform: Windows x64 and ARM64, macOS on Apple silicon and Intel, Linux
  x64 and ARM64, iOS devices and the simulator on Apple silicon and Intel, Android arm64, armv7,
  x86_64 and x86, the browser. `drawnui-skia-bindings` / `drawnui-skia-safe` 0.153.5 download them
  from https://github.com/DrawnUi/rust-skia/releases/tag/0.153.5 (key prefix `ed7ffc41299b2c46319a`).
- 32-bit x86 Android (i686-linux-android) builds: the Skia bindings keep C++'s 8-byte alignment of
  opaque Skia storage there (DrawnUi/rust-skia ed7ffc4).

### Toolchain

The same as 0.1.0-preview.2, with the Skia crates at 0.153.5 (DrawnUi/rust-skia `drawnui-crates`,
ed7ffc4).

## 0.1.0-preview.2 (crates.io, 2026-10-06)

### Changed

- Skia needs no setup: `drawnui-skia-bindings` / `drawnui-skia-safe` 0.153.4 download it prebuilt
  from https://github.com/DrawnUi/rust-skia/releases (the release of the crate version, key prefix
  `0c5b9b74975c23470958`). An app drops `SKIA_BINARIES_URL` from its `.cargo/config.toml`; it still
  works to point at a mirror.

### Toolchain

The same as 0.1.0-preview.1, with the Skia crates at 0.153.4 (DrawnUi/rust-skia `drawnui-crates`,
0c5b9b7).

## 0.1.0-preview.1 (crates.io, 2026-10-06)

`drawnui` 0.1.0-preview.1, `drawnui-skia-safe` 0.153.3 and `drawnui-skia-bindings` 0.153.3 on
crates.io. An app depends on `drawnui` only.

The first release. "Since 22e3868" marks what is new against the commit DrawnUI Fiddle pinned
before releases existed (2026-10-02): code that uses it needs this release.

### Toolchain

| | |
|---|---|
| Rust | 1.94.1, edition 2024 |
| Skia crates | `drawnui-skia-safe` / `drawnui-skia-bindings` 0.153.3 on crates.io, published from DrawnUi/rust-skia (branch `drawnui-crates`, 3bf9e2f): rust-skia 0.153.3 plus SkMesh and Visual Studio 18 detection, under names of their own (the code says `skia_safe`, apps use `drawnui::skia`) |
| Skia binaries | release assets keyed by the commit the Skia crates were published from (key prefix `3bf9e2f2c49ef7d4b78b`), built once per target |
| Browser | emsdk 6.0.10, target `wasm32-unknown-emscripten` |
| Android | NDK 26, platform 26, 16 KB pages; winit 0.30.13 and android-activity 0.6.1 with the patches in `dev/winit-android`, `dev/android-activity-null-text` |
| Apple | Xcode; Metal |

Skia archives (the app sets `SKIA_BINARIES_URL` to the release's download folder +
`skia-binaries-{key}.tar.gz`, without `FORCE_SKIA_BINARIES_DOWNLOAD`; skia-bindings fills in the key):

| Target | Archive |
|---|---|
| Windows | `skia-binaries-3bf9e2f2c49ef7d4b78b-x86_64-pc-windows-msvc-ganesh-gl-jpegd-jpege-pdf-svg-textlayout.tar.gz` |
| Linux | `skia-binaries-3bf9e2f2c49ef7d4b78b-x86_64-unknown-linux-gnu-ganesh-gl-jpegd-jpege-pdf-svg-textlayout.tar.gz` |
| Browser | `skia-binaries-3bf9e2f2c49ef7d4b78b-wasm32-unknown-emscripten-ganesh-gl-jpegd-jpege-pdf-svg-textlayout.tar.gz` |
| Android arm64 | `skia-binaries-3bf9e2f2c49ef7d4b78b-aarch64-linux-android-ganesh-gl-jpegd-jpege-pdf-svg-textlayout-vulkan.tar.gz` |
| Android armv7 | `skia-binaries-3bf9e2f2c49ef7d4b78b-armv7-linux-androideabi-ganesh-gl-jpegd-jpege-pdf-svg-textlayout-vulkan.tar.gz` |
| Android x86_64 | `skia-binaries-3bf9e2f2c49ef7d4b78b-x86_64-linux-android-ganesh-gl-jpegd-jpege-pdf-svg-textlayout-vulkan.tar.gz` |
| macOS | `skia-binaries-3bf9e2f2c49ef7d4b78b-aarch64-apple-darwin-ganesh-gl-jpegd-jpege-metal-pdf-svg-textlayout.tar.gz` |
| iOS | `skia-binaries-3bf9e2f2c49ef7d4b78b-aarch64-apple-ios-ganesh-gl-jpegd-jpege-metal-pdf-svg-textlayout.tar.gz` |
| iOS simulator | `skia-binaries-3bf9e2f2c49ef7d4b78b-aarch64-apple-ios-sim-ganesh-gl-jpegd-jpege-metal-pdf-svg-textlayout.tar.gz` |

The Apple archives are built on a Mac (`dev/release-apple.sh`); 32-bit x86 Android has none (it does
not build).

The archives hold the default features (`svg`, which brings `textlayout`). An app that turns drawnui's
features off or on gets another key, finds no archive and compiles Skia from source (LLVM, Python,
Ninja; about 4-6 minutes once).

Browser link flags (`.cargo/config.toml` of the app; the template has them):
`-sMAX_WEBGL_VERSION=2 -sMODULARIZE=1 -sEXPORT_NAME=createDrawnUi
-sEXPORTED_RUNTIME_METHODS=GL,HEAPU8,UTF8ToString -sALLOW_MEMORY_GROWTH=1 -sSTACK_SIZE=1048576
-sSTACK_OVERFLOW_CHECK=1 -sERROR_ON_UNDEFINED_SYMBOLS=0`, linker `em++`.

### Added

- The engine: control tree with fluent builders, measure / arrange / paint, every DrawnUI cache type,
  layouts (Absolute, Column, Row, Wrap, Grid, templated lists with recycling), the controls of the
  DrawnUI Hello app (labels, rich text, editor, scroll, carousel, drawer, shell, toggles, slider,
  progress, backdrop, images, SVG, GIF, Lottie, sprites, shader effects), gestures, animators,
  keyboard and accessibility. Hosts: Windows, Linux, macOS, iOS, Android, the browser.
  `templates/app`: a starter app for every target.
- Since 22e3868:
  - Desktop screen readers through AccessKit: UI Automation, NSAccessibility, AT-SPI (e5c86f6);
    keyboard navigation (Tab, arrow-key groups, focus ring) on the desktop (1d8f67e, afef66f).
  - Selectable label text on the desktop and touch: `Gesture::touch` (d8d66f7).
  - Runtime children changes: `Cx::insert_child`, `replace_child`, `move_child`, `clear_children` (0761d48).
  - Android host: GameActivity, soft keyboard, TalkBack, Choreographer frames, Vulkan by default
    with OpenGL ES as fallback, `Ui::gpu_backend` (6f72225, 24bdae0, 6f1d2c1, 1d22342);
    `drawnui::set_android_app`, `drawnui::AndroidApp`.
  - Linux host (a1081b9); iOS (simulator and device) with 120 Hz from a display link, macOS display
    link, `drawnui::set_max_fps` / `max_fps` (0b68ce3, aaa3735).
  - Safe area as DrawnUI MobileIsFullscreen: `Ui::mobile_fullscreen`, `Ui::on_safe_insets_changed`,
    `Cx::safe_insets`, `Cx::content_insets` (a35ed91).
  - `Ui::rendering_mode(RenderingModeType)`: Accelerated (GPU, the default) or Default (CPU) (10f1e38).
  - `Ui::gestures(GesturesMode::Lock)`: the browser page never scrolls or selects on the canvas (aa1b1c3).
  - System font fallback: `SkiaLabel::system_font_fallback`, on in SkiaRichLabel and SkiaEditor
    (`use_unicode`), `Fonts::match_character` (aefa669).
  - Accessibility values: `AccessibilityValue`, `Control::accessibility_value`,
    `Control::accessibility_set_value`; Increment / Decrement / SetValue / ScrollIntoView from
    screen readers (ac49a93).
  - A SkiaScroll pages for screen readers on iOS and Android (VoiceOver's three-finger swipe,
    TalkBack's scroll forward / back): `Aria::SCROLL_VIEW`, `Ui::accessibility_scroll`.

### Changed

Since 22e3868:
- On phones (Android, iOS, a phone's browser) the root is laid out inside the safe area by default;
  `Ui::mobile_fullscreen(true)` draws under the system bars as before (a35ed91).
- A release after a long press sends no Tapped (4f0ac22).
- Key handlers only observe keys aimed at page elements outside the canvas, and keys of an input
  method that is composing go to it (ce7baf2).
- Text is measured with unhinted advances on every platform: a layout can move by a pixel (a1081b9).
- Wrap: children whose widths add up to exactly the line share it (6356a2d).
- Pan velocity is measured over 16 ms; moves that arrive in one burst count once (6d525f7).
- ImageDoubleBuffered shows its placeholder on every frame until the first bitmap (1b81dd8).
- A slider's or progress bar's value is no longer its accessibility label: the label is the app's,
  the value goes out as a value (ac49a93).

### Breaking

Since 22e3868:
- `Gesture` has a new public field `touch` (d8d66f7) and `AccessibilityNode` the fields `parent`,
  `group`, `value` and `scrolls` (1d8f67e, 66c4b5b, ac49a93): code that builds them with struct
  literals must set them. The accessibility snapshot has a node for every SkiaScroll, the parent
  of the nodes inside it.
- The browser page script `drawnui_host.js` and the wasm must come from the same version (the
  accessibility overlay's message gained fields). Copy the script from the drawnui you build with
  (the template's `web.ps1` / `web.sh` do).
- Skia comes with drawnui as `drawnui-skia-safe` (crates.io): an app drops its own skia-safe and
  any `[patch]` for `skia-safe` / `skia-bindings`, uses `drawnui::skia`, and sets only
  `SKIA_BINARIES_URL` (`FORCE_SKIA_BINARIES_DOWNLOAD` makes a crate compile Skia from source). SkMesh
  (`drawnui::skia::Mesh`, `Canvas::draw_mesh`) works in apps.
