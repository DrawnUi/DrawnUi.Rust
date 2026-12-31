// JavaScript the browser build calls, compiled into the emscripten glue (EM_JS) instead of being
// evaluated from strings at run time: pages whose Content Security Policy forbids eval run the
// app as well. Each EM_JS function is reached through a plain C function the Rust code calls, so
// the object is linked from a static archive too (Rust apps, .NET web apps).
#include <emscripten/em_js.h>

EM_JS(void, dui_js_request_frame, (void), {
  Module.duiRequestFrame?.();
});

// This year's UTC offsets and switches of the page's time zone (see web_tz.rs), as UTF-8 into
// `buf` (NUL-terminated, cut at `cap`). Returns the length of the whole answer.
EM_JS(int, dui_js_tz_probe, (char* buf, int cap), {
  var y = new Date().getFullYear(), o = t => -new Date(t).getTimezoneOffset(), a = Date.UTC(y, 0, 1), b = Date.UTC(y + 1, 0, 1), D = 864e5;
  var r = [o(Date.UTC(y, 0, 1)) + ' ' + o(Date.UTC(y, 6, 1))];
  for (var t = a; t < b; t += D) {
    if (o(t) == o(t + D)) continue;
    var l = t, h = t + D;
    while (h - l > 6e4) { var m = Math.floor((l + h) / 2); if (o(m) == o(t)) l = m; else h = m; }
    var p = o(l), w = new Date(h + p * 6e4), dim = new Date(Date.UTC(w.getUTCFullYear(), w.getUTCMonth() + 1, 0)).getUTCDate();
    r.push([w.getUTCMonth() + 1, w.getUTCDate(), w.getUTCDay(), dim, w.getUTCHours() * 60 + w.getUTCMinutes(), p, o(h)].join(' '));
  }
  var bytes = new TextEncoder().encode(r.join(';')), n = Math.min(bytes.length, cap - 1);
  HEAPU8.set(bytes.subarray(0, n), buf);
  HEAPU8[buf + n] = 0;
  return bytes.length;
});

void dui_web_request_frame(void) { dui_js_request_frame(); }
int dui_web_tz_probe(char* buf, int cap) { return dui_js_tz_probe(buf, cap); }
