// JavaScript the browser build asks about the device, compiled into the emscripten glue (EM_JS)
// instead of being evaluated from strings: pages whose Content Security Policy forbids eval run
// it as well. Each EM_JS function is reached through a plain C function the Rust code calls, so
// the object is linked from a static archive too (Rust apps, .NET web apps).
#include <emscripten/em_js.h>

// A phone or tablet: Android, or a coarse pointer on a dense screen.
EM_JS(int, dui_js_add3d_mobile, (void), {
  return /Android/i.test(navigator.userAgent) || (matchMedia('(pointer: coarse)').matches && devicePixelRatio >= 2) ? 1 : 0;
});

// An iPhone or iPad (an iPad asking for desktop sites says MacIntel with touch points).
EM_JS(int, dui_js_add3d_ios, (void), {
  return /iPhone|iPad/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1) ? 1 : 0;
});

// WebGL masks GL_RENDERER: the browser's unmasked renderer says Direct3D for ANGLE on Direct3D,
// asked from a context of its own.
EM_JS(int, dui_js_add3d_angle_d3d, (void), {
  try {
    var g = document.createElement('canvas').getContext('webgl2'), e = g && g.getExtension('WEBGL_debug_renderer_info');
    var r = e ? g.getParameter(e.UNMASKED_RENDERER_WEBGL) : "";
    if (g) { var l = g.getExtension('WEBGL_lose_context'); if (l) l.loseContext(); }
    return String(r || "").indexOf('Direct3D') >= 0 ? 1 : 0;
  } catch (_) { return 0; }
});

int dui_add3d_mobile(void) { return dui_js_add3d_mobile(); }
int dui_add3d_ios(void) { return dui_js_add3d_ios(); }
int dui_add3d_angle_d3d(void) { return dui_js_add3d_angle_d3d(); }
