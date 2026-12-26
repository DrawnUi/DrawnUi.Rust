# TODO

- Windows: honour the start show-state (shortcut set to Minimized, `start /min`, Start-Process -WindowStyle Minimized): the window opens normal today. Behaviour change, needs a go first (drawnui-smart, 2026-12-13).
- Web: chrono's Local is UTC on wasm (no tz database, no TZ). Possible fix: the host sets a POSIX TZ at startup from the page's offsets (January and July for the DST rule). Report to drawnui-smart before implementing (2026-12-13).
- Android / iOS: no local-notification hook, so apps cannot schedule a reminder. New feature, needs a go (2026-12-13).
- Add3D: set_color_shader on a still SkiaModel3D (WebGL2): the model stayed away until a drag, seen on add3d-alpha 0949f80. b9c286f fixes it: checked in Chrome 2026-12-26 (colorcheck, `examples/ahead?CHECK=color`): frames run on by themselves until the program is built, then the model shows. The model is still missing while the new program builds; better would be to keep the last picture until it is ready (drawnui-smart, 2026-12-25).
- Add3D prepare_state: distant LODs are listed for the main pass only; their shadow and mirror passes are still built in play the first time (drawnui-smart, 2026-12-25).
- 3D Cars: coast.vkpack is older than the shaders here; make it again when the add3d-fps commits come over, then Cars builds from this branch (drawnui-smart, 2026-12-25).
