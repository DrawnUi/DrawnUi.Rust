// The page calls of the browser build, compiled into the emscripten glue (EM_JS): no eval, so
// the page runs under a Content Security Policy without 'unsafe-eval'. The plain C functions are
// what the Rust code calls.
#include <emscripten/em_js.h>

// The URL query parameter `key`, as UTF-8 into `buf` (NUL-terminated, cut at `cap`); its length.
EM_JS(int, dui_js_s3d_param, (const char* key, char* buf, int cap), {
  var v = new URLSearchParams(location.search).get(UTF8ToString(key)) || "";
  var bytes = new TextEncoder().encode(v), n = Math.min(bytes.length, cap - 1);
  HEAPU8.set(bytes.subarray(0, n), buf);
  HEAPU8[buf + n] = 0;
  return bytes.length;
});

// A bench line: to the console and the bench server; with S3D_EXIT the page closes after it.
EM_JS(void, dui_js_s3d_report, (const char* line), {
  var s = UTF8ToString(line);
  console.log(s);
  fetch('/rsbench?' + encodeURIComponent(s)).catch(() => {}).finally(() => {
    if (new URLSearchParams(location.search).get('S3D_EXIT')) location.replace('about:blank');
  });
});

int s3d_param(const char* key, char* buf, int cap) { return dui_js_s3d_param(key, buf, cap); }
void s3d_report(const char* line) { dui_js_s3d_report(line); }
