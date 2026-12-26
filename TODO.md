# TODO

- Windows: honour the start show-state (shortcut set to Minimized, `start /min`, Start-Process -WindowStyle Minimized): the window opens normal today. Behaviour change, needs a go first (drawnui-smart, 2026-12-13).
- Web: chrono's Local is UTC on wasm (no tz database, no TZ). Possible fix: the host sets a POSIX TZ at startup from the page's offsets (January and July for the DST rule). Report to drawnui-smart before implementing (2026-12-13).
- Android / iOS: no local-notification hook, so apps cannot schedule a reminder. New feature, needs a go (2026-12-13).
- Add3D: set_color_shader on a still SkiaModel3D (WebGL2): the model stayed away until a drag, seen on add3d-alpha 0949f80. By the code b9c286f fixes it; not run yet. The model is still missing while the new program builds; better would be to keep the last picture until it is ready (drawnui-smart, 2026-12-25).
- Add3D prepare_state: distant LODs are listed for the main pass only; their shadow and mirror passes are still built in play the first time (drawnui-smart, 2026-12-25).
- Add3D prepare_state: desktop GL prepares (parallel compile, else one program per frame); WebGL2 runs the same code, to check in browsers (KHR_parallel_shader_compile) before a browser version of 3D Cars changes its weather (2026-12-26).
- 3D Cars: coast.vkpack is older than the shaders here; make it again when the add3d-fps commits come over, then Cars builds from this branch (drawnui-smart, 2026-12-25).
