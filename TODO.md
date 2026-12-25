# TODO

- Windows: honour the start show-state (shortcut set to Minimized, `start /min`, Start-Process -WindowStyle Minimized): the window opens normal today. Behaviour change, needs a go first (drawnui-smart, 2026-12-13).
- Web: chrono's Local is UTC on wasm (no tz database, no TZ). Possible fix: the host sets a POSIX TZ at startup from the page's offsets (January and July for the DST rule). Report to drawnui-smart before implementing (2026-12-13).
- Android / iOS: no local-notification hook, so apps cannot schedule a reminder. New feature, needs a go (2026-12-13).
- Add3D: set_color_shader on a still SkiaModel3D (WebGL2): the model stayed away until a drag, seen on add3d-alpha 0949f80. By the code b9c286f fixes it; not run yet. The model is still missing while the new program builds; better would be to keep the last picture until it is ready (drawnui-smart, 2026-12-25).
