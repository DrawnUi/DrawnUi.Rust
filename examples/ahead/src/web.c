// The page calls of the browser build, compiled into the emscripten glue (EM_JS): no eval, so
// the page runs under a Content Security Policy without 'unsafe-eval'. The plain C function is
// what the Rust code calls (here and in drawnui-add3d/examples/aheadcheck.rs, included by it).
#include <emscripten/em_js.h>

// The URL query parameter `key`, as UTF-8 into `buf` (NUL-terminated, cut at `cap`); its length.
EM_JS(int, dui_js_ahead_param, (const char* key, char* buf, int cap), {
  var v = new URLSearchParams(location.search).get(UTF8ToString(key)) || "";
  var bytes = new TextEncoder().encode(v), n = Math.min(bytes.length, cap - 1);
  HEAPU8.set(bytes.subarray(0, n), buf);
  HEAPU8[buf + n] = 0;
  return bytes.length;
});

int ahead_param(const char* key, char* buf, int cap) { return dui_js_ahead_param(key, buf, cap); }
