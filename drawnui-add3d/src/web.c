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

// Safari's engine: Safari, and every browser on an iPhone or iPad.
EM_JS(int, dui_js_add3d_webkit, (void), { return String(navigator.vendor).indexOf('Apple') === 0 ? 1 : 0; });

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

// Decodes a model's picture in a web worker and answers later with its RGBA (scene.rs, `page`). No
// pixels in the answer = the engine decodes it: a format the browser does not know, a page that allows
// no worker, and a picture with transparency (a 2D canvas loses the colors under transparent pixels).
EM_JS(int, dui_js_add3d_decode, (int job, int image, const unsigned char* file, int length), {
  if (!Module._dui_add3d_picture || !Module._dui_add3d_picture_done) return 0;
  var answer = function (picture) {
    if (picture) {
      var at = Module._dui_add3d_picture(job, image, picture.width, picture.height);
      if (at) HEAPU8.set(picture.pixels, at);
    }
    Module._dui_add3d_picture_done(job, image);
  };
  var here = Module.dui3dPictures || (Module.dui3dPictures = { worker: null, waiting: new Map(), last: 0 });
  var close = function () { if (here.worker) here.worker.terminate(); here.worker = null; };
  if (!here.worker && !here.refused) {
    var work = function () {
      onmessage = async function (e) {
        var key = e.data[0], picture = null;
        try {
          var bitmap = await createImageBitmap(new Blob([e.data[1]]), { premultiplyAlpha: 'none', colorSpaceConversion: 'none' });
          var width = bitmap.width, height = bitmap.height;
          var context = new OffscreenCanvas(width, height).getContext('2d', { willReadFrequently: true });
          context.drawImage(bitmap, 0, 0);
          bitmap.close();
          var pixels = context.getImageData(0, 0, width, height).data, i = 3;
          while (i < pixels.length && pixels[i] === 255) i += 4;
          if (i >= pixels.length) picture = { width: width, height: height, pixels: pixels };
        } catch (_) { }
        postMessage([key, picture], picture ? [picture.pixels.buffer] : []);
      };
    };
    try {
      var url = URL.createObjectURL(new Blob(['(' + work + ')()'], { type: 'text/javascript' }));
      here.worker = new Worker(url);
      here.worker.onmessage = function (e) {
        var done = here.waiting.get(e.data[0]);
        here.waiting.delete(e.data[0]);
        if (!here.waiting.size) close();
        done(e.data[1]);
      };
      here.worker.onerror = function () {
        here.refused = true;
        close();
        here.waiting.forEach(function (done) { setTimeout(done); });
        here.waiting.clear();
      };
    } catch (_) { here.refused = true; }
  }
  if (!here.worker) { setTimeout(answer); return 1; }
  here.waiting.set(++here.last, answer);
  var bytes = HEAPU8.slice(file, file + length);
  here.worker.postMessage([here.last, bytes], [bytes.buffer]);
  return 1;
});

int dui_add3d_mobile(void) { return dui_js_add3d_mobile(); }
int dui_add3d_ios(void) { return dui_js_add3d_ios(); }
int dui_add3d_webkit(void) { return dui_js_add3d_webkit(); }
int dui_add3d_angle_d3d(void) { return dui_js_add3d_angle_d3d(); }
int dui_add3d_decode(int job, int image, const unsigned char* file, int length) { return dui_js_add3d_decode(job, image, file, length); }
