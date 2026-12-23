# TODO

- After the World3D alpha: adapt DrawnUi/rust-skia's QA workflows (branch drawnui-crates) to the drawnui- package names. Every scheduled run at 97a0e46 (0.153.8) fails before compiling: "cannot specify features for packages outside of workspace" (windows, wasm, windows-arm, linux) and "no matching package named `skia-safe`" (supplemental); the macOS job's failed log has no error line, check it too (2026-12-23).
- Windows: honour the start show-state (shortcut set to Minimized, `start /min`, Start-Process -WindowStyle Minimized): the window opens normal today. Behaviour change, needs a go first (drawnui-smart, 2026-12-13).
- Web: chrono's Local is UTC on wasm (no tz database, no TZ). Possible fix: the host sets a POSIX TZ at startup from the page's offsets (January and July for the DST rule). Report to drawnui-smart before implementing (2026-12-13).
- Android / iOS: no local-notification hook, so apps cannot schedule a reminder. New feature, needs a go (2026-12-13).
