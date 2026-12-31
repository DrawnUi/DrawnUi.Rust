// Browser host for drawnui. Owns the canvas, its WebGL2 context (or a 2D one when the app draws on the
// CPU), requestAnimationFrame and DOM events, and calls the exports of host_web.rs.
//
//   const { snapshot } = await DrawnUi.start({ canvas, create: createDrawnUi, configure: (module) => {},
//     imageWorker: true, history: true, resolveAsset: (url) => undefined });
//   snapshot("image/png") -> Promise<Blob>: a picture of the canvas (thumbnails).
//   history: false keeps the app out of the browser's history and URL hash (a page in an iframe).
//   fonts: [{ alias, url, weight = 400 }]: fonts the page adds, as the app's Ui::font (the first
//     frame waits for them), but never the default font: labels that name the alias use it. The
//     url goes through resolveAsset like any file.
//   resolveAsset(url) -> string | undefined: the address to load an app file from, asked for every
//     file the engine loads (images, GIFs and sprites, fonts, SVG, Lottie, shaders) with the url the
//     app gave ("assets/x.png"). A string is used as is (a blob: url made by the page works for the
//     image worker too); undefined loads the url as usual.
//
//   The result also carries `module` (the Emscripten module: the app's exported functions as
//     module._name, module.HEAPU8, module.GL) and `requestFrame()`. A page script that feeds the app
//     (a camera's video frames) calls an exported function of the app, then requestFrame(). A WebGL
//     texture for Gpu::import_gl_texture: module.GL.currentContext.GLctx is the context; register the
//     texture with `const id = module.GL.getNewId(module.GL.textures); module.GL.textures[id] = tex;`
//     and hand `id` to the app. The app calls Gpu::reset_gl_state before drawing it (the script
//     changed GL state behind Skia) and makes it again after a lost context (Gpu::epoch).
//
// Frame timing is collected in window.duiStats.

// Loads and decodes one picture for the engine: premultiplied RGBA pixels no larger than it takes
// to cover width x height (a 0 side does not count, both 0 = full size), never enlarged. With
// `frames`, every frame of an animated file (ImageDecoder; without it, the first frame only) as one
// buffer of frames plus their durations in ms. The browser decodes and resizes off the thread that
// calls this (createImageBitmap); what runs on it is the copy out of the bitmap. It runs in a
// worker, so it must not use anything outside itself.
async function drawnUiDecodeImage(url, width, height, frames, signal) {
  // A canvas to read pixels from: an OffscreenCanvas (also in a worker), else a page canvas
  // (browsers without OffscreenCanvas, such as Safari before 16.4, decode on the page).
  const canvas2d = (w, h) =>
    (typeof OffscreenCanvas !== "undefined" ? new OffscreenCanvas(w, h) : Object.assign(document.createElement("canvas"), { width: w, height: h })).getContext("2d", { willReadFrequently: true });
  // A worker made from a blob sends no Referer; tile servers (OpenStreetMap) refuse such requests.
  const referrer = typeof drawnUiReferrer === "string" ? drawnUiReferrer : undefined;
  const response = await fetch(url, referrer ? { signal, referrer } : { signal });
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  const blob = await response.blob();
  if (signal?.aborted) throw new DOMException("dropped", "AbortError");
  const started = performance.now();
  if (frames && typeof ImageDecoder === "function") {
    // A server that names no type most likely sent a GIF: this is a request to play frames.
    const decoder = new ImageDecoder({ data: await blob.arrayBuffer(), type: blob.type || "image/gif" });
    await decoder.tracks.ready;
    const count = decoder.tracks.selectedTrack.frameCount;
    const durations = new Uint32Array(count);
    let all = null;
    let context = null;
    let size = 0;
    for (let i = 0; i < count; i++) {
      const { image: frame } = await decoder.decode({ frameIndex: i });
      if (!all) {
        size = frame.displayWidth * frame.displayHeight * 4;
        all = new Uint8ClampedArray(size * count);
        context = canvas2d(frame.displayWidth, frame.displayHeight);
      }
      // Each decoded frame is whole (the decoder composites it): nothing of the last one may stay.
      context.clearRect(0, 0, frame.displayWidth, frame.displayHeight);
      context.drawImage(frame, 0, 0);
      all.set(context.getImageData(0, 0, frame.displayWidth, frame.displayHeight).data, i * size);
      // Microseconds; at least 1 ms, as React's GifAnimation.
      durations[i] = Math.max(1, Math.round((frame.duration || 0) / 1000));
      frame.close();
    }
    const width = context.canvas.width;
    const height = context.canvas.height;
    decoder.close();
    premultiply(all);
    return { pixels: all, width, height, sourceWidth: width, sourceHeight: height, count, durations, copyMs: performance.now() - started };
  }
  let bitmap = await createImageBitmap(blob);
  const sourceWidth = bitmap.width;
  const sourceHeight = bitmap.height;
  const scale = width || height ? Math.min(1, Math.max(width / sourceWidth, height / sourceHeight)) : 1;
  const side = (pixels) => Math.max(1, Math.ceil(pixels * scale - 1e-6));
  if (scale < 1) {
    const full = bitmap;
    const resize = { resizeWidth: side(sourceWidth), resizeHeight: side(sourceHeight), resizeQuality: "high" };
    bitmap = await createImageBitmap(full, resize);
    full.close();
  }
  const context = canvas2d(bitmap.width, bitmap.height);
  context.drawImage(bitmap, 0, 0);
  const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height).data;
  const result = { pixels, width: bitmap.width, height: bitmap.height, sourceWidth, sourceHeight };
  bitmap.close();
  // A JPEG has no alpha. Everything else is premultiplied here: a canvas hands out plain alpha,
  // the engine draws premultiplied pixels.
  const opaque = blob.type === "image/jpeg";
  if (!opaque) premultiply(pixels);
  return { ...result, opaque, copyMs: performance.now() - started };

  function premultiply(rgba) {
    // The clamped array rounds.
    for (let i = 0; i < rgba.length; i += 4) {
      const alpha = rgba[i + 3];
      if (alpha < 255) {
        rgba[i] = (rgba[i] * alpha) / 255;
        rgba[i + 1] = (rgba[i + 1] * alpha) / 255;
        rgba[i + 2] = (rgba[i + 2] * alpha) / 255;
      }
    }
  }
}

// While the app's wasm downloads, its bytes count into the loader's progress (a percentage of the size
// the build wrote into data-wasm-bytes). The response is passed on as a stream, so the browser still
// compiles the wasm while it arrives. Returns the undo.
function trackDownload(loader) {
  const total = Number(loader.dataset.wasmBytes) || 0;
  const show = (percent) => {
    loader.style.setProperty("--drawnui-load-percentage", `${percent}%`);
    loader.style.setProperty("--drawnui-load-percentage-text", `"${Math.round(percent)}%"`);
    loader.setAttribute("aria-valuenow", String(Math.round(percent)));
  };
  const fetchBefore = window.fetch;
  window.fetch = async (input, init) => {
    const response = await fetchBefore(input, init);
    const url = typeof input === "string" ? input : input.url;
    if (!total || !response.ok || !response.body || !/\.wasm(\?|$)/.test(url)) return response;
    const reader = response.body.getReader();
    let received = 0;
    const body = new ReadableStream({
      async pull(controller) {
        const { done, value } = await reader.read();
        if (done) {
          show(100);
          controller.close();
          return;
        }
        received += value.length;
        show(Math.min(99, (received / total) * 100));
        controller.enqueue(value);
      },
    });
    return new Response(body, { status: response.status, statusText: response.statusText, headers: { "Content-Type": "application/wasm" } });
  };
  show(0);
  return () => {
    window.fetch = fetchBefore;
  };
}

// Registers the page's WebGL2 context with Emscripten and makes it current (at start and after a
// lost context came back, which forgets its extensions). Skia reads the GPU name (UNMASKED_RENDERER)
// when the browser lists WEBGL_debug_renderer_info, so that one is enabled first: the browser logs
// no invalid enum. Emscripten enables WEBGL_polygon_mode, which nothing here uses and WebKit warns
// about ("non-portable extension"): it is held back while the context is registered.
function registerWebGl(module, gl) {
  gl.getExtension("WEBGL_debug_renderer_info");
  const own = gl.getExtension;
  gl.getExtension = (name) => (name === "WEBGL_polygon_mode" ? null : own.call(gl, name));
  try {
    module.GL.makeContextCurrent(module.GL.registerContext(gl, { majorVersion: 2 }));
  } finally {
    delete gl.getExtension;
  }
}

// The address of an app file: with the content stamp the build wrote into the page
// (`duiAssetVersions`, dev/build.ps1), so a changed file is never served from an old cache.
function drawnUiVersioned(url) {
  const version = window.duiAssetVersions?.[url.split(/[?#]/)[0].replace(/^\.\//, "")];
  if (!version) return url;
  const at = url.indexOf("#");
  const [base, fragment] = at < 0 ? [url, ""] : [url.slice(0, at), url.slice(at)];
  return `${base}${base.includes("?") ? "&" : "?"}v=${version}${fragment}`;
}

window.DrawnUi = {
  async start({ canvas, create, configure, imageWorker = true, history: useHistory = true, resolveAsset, fonts = [], fiddleMode, maxCanvasPixels = 0 }) {
    // The page's loading screen (dev/build.ps1 puts one in every page): it shows how much of the
    // app's wasm arrived, and goes with the app's first drawn frame.
    let loader = document.querySelector(".drawnui-loader");
    const untrack = loader ? trackDownload(loader) : null;
    const module = await create();
    if (untrack) untrack();
    if (configure) configure(module);
    // Fiddle API (drawnui::Fiddle): the page's mode and query reach the app before it is made,
    // as the .NET player gives them.
    const fiddleApp = (() => {
      const m = location.pathname.match(/\/(?:a|p)\/([^/]+)/) || location.hash.match(/[#&]play=([^&]+)/);
      return m ? decodeURIComponent(m[1]) : null;
    })();
    const embedded = window.parent !== window;
    const fiddleSend = (msg) => {
      if (embedded) window.parent.postMessage(msg, "*");
      window.dispatchEvent(new CustomEvent("fiddle", { detail: msg }));
    };
    if (module._dui_fiddle_start) {
      const enc = new TextEncoder();
      const mode = enc.encode(fiddleMode || "");
      const search = enc.encode(window.fiddleSearch ?? location.search);
      const ptr = module._dui_alloc(mode.length + search.length + 1);
      module.HEAPU8.set(mode, ptr);
      module.HEAPU8.set(search, ptr + mode.length);
      module._dui_fiddle_start(ptr, mode.length, ptr + mode.length, search.length);
      module._dui_free(ptr, mode.length + search.length + 1);
    }
    const app = module._dui_create();
    // Fonts of the page: registered before anything is laid out (an engine without it skips them).
    const utf8 = new TextEncoder();
    const sendFonts = () => {
      for (const { alias, url, weight = 400 } of module._dui_font ? fonts : []) {
        const [a, u] = [utf8.encode(alias), utf8.encode(url)];
        const ptr = module._dui_alloc(a.length + u.length);
        module.HEAPU8.set(a, ptr);
        module.HEAPU8.set(u, ptr + a.length);
        module._dui_font(app, ptr, a.length, ptr + a.length, u.length, weight);
        module._dui_free(ptr, a.length + u.length);
      }
    };
    sendFonts();
    // The app's RenderingMode: Accelerated draws with WebGL2; Default, or a browser that refuses
    // WebGL2, draws on the CPU and hands each frame to a 2D context.
    const accelerated = module._dui_accelerated(app);
    const gl = accelerated ? canvas.getContext("webgl2", { antialias: false, depth: false, stencil: true, alpha: true }) : null;
    if (gl) registerWebGl(module, gl);
    else if (accelerated) console.warn("drawnui: WebGL2 is not available, drawing on the CPU");
    const ctx2d = gl ? null : canvas.getContext("2d");
    // GesturesMode Lock (DrawnUi.Web applyGestureStyle): the canvas owns every touch. touch-action
    // alone leaves the page's own gestures (Safari's rubber band and its pull-down) free to start on
    // it; a touchmove that is not passive and cancelled stops them. Taps stay untouched: they focus
    // the hidden textarea (soft keyboard) and the accessibility overlay.
    // Every mode: a long press never selects the canvas or opens the system callout.
    Object.assign(canvas.style, { userSelect: "none", webkitUserSelect: "none", webkitTouchCallout: "none" });
    if (module._dui_gestures_lock?.(app)) {
      canvas.style.touchAction = "none";
      document.documentElement.style.overscrollBehavior = "none";
      document.body.style.overscrollBehavior = "none";
      canvas.addEventListener("touchmove", (e) => e.preventDefault(), { passive: false });
    }

    // The device pixels the canvas covers, as the browser reports them (ResizeObserver
    // device-pixel-content-box). A fractional scale times the rounded CSS size can be a pixel off
    // (701.3 x 333.3 CSS px at 1.25 cover 877 x 417 device px, the rounded size gave 878 x 418), and
    // the browser would then resample the whole canvas, softening every glyph.
    let devicePixels = null;
    const size = () => {
      // The scale is the device pixels per CSS pixel: devicePixelRatio, unless the device box says
      // otherwise (an emulated ratio over a scaled display), then the box, so the canvas is laid
      // out in the points the page shows.
      const ratio = window.devicePixelRatio || 1;
      const boxed = devicePixels && canvas.clientWidth > 0 ? devicePixels[0] / canvas.clientWidth : ratio;
      const scale = Math.abs(boxed - ratio) > 0.02 * ratio ? boxed : ratio;
      const width = Math.max(1, devicePixels ? devicePixels[0] : Math.round(canvas.clientWidth * scale));
      const height = Math.max(1, devicePixels ? devicePixels[1] : Math.round(canvas.clientHeight * scale));
      // Optional backing-store budget. CSS dimensions and logical layout stay unchanged.
      const factor = maxCanvasPixels > 0 ? Math.min(1, Math.sqrt(maxCanvasPixels / (width * height))) : 1;
      canvas.width = Math.max(1, Math.round(width * factor));
      canvas.height = Math.max(1, Math.round(height * factor));
      return scale * factor;
    };
    const scale = size();
    if (!module._dui_attach(app, canvas.width, canvas.height, scale, gl ? 1 : 0) && gl) throw new Error("drawnui: no GPU context on WebGL2");
    if (!useHistory) module._dui_history(app, 0);

    // imageMs: main-thread milliseconds each arriving picture cost, outside the frames.
    const stats = (window.duiStats = { cpuMs: [], intervalMs: [], imageMs: [], frames: 0, firstFrameMs: 0 });
    let pending = 0;
    let last = 0;
    let wakeTimer = 0;

    // Pictures are decoded and read back in a worker; the main thread only copies the pixels
    // into the engine's memory. Without workers the read back runs here too.
    let decodeImage = drawnUiDecodeImage;
    // The way to stop each image load in flight, by request id (`dui_poll_image_cancel`).
    const dropLoad = new Map();
    const decodeHere = (url, width, height, frames, id) => {
      const abort = new AbortController();
      dropLoad.set(id, () => abort.abort());
      return drawnUiDecodeImage(url, width, height, frames, abort.signal);
    };
    if (imageWorker && window.Worker && window.OffscreenCanvas) {
      // A load no control waits for anymore is aborted ([key] alone): its download stops.
      const source = `const drawnUiReferrer = ${JSON.stringify(location.href)};
${drawnUiDecodeImage}
        const loads = new Map();
        onmessage = ({ data: [key, url, width, height, frames] }) => {
          if (url === undefined) return loads.get(key)?.abort();
          const abort = new AbortController();
          loads.set(key, abort);
          drawnUiDecodeImage(url, width, height, frames, abort.signal).then(
            (image) => postMessage([key, image], [image.pixels.buffer]),
            (error) => postMessage([key, null, String(error)]),
          ).finally(() => loads.delete(key));
        };`;
      const worker = new Worker(URL.createObjectURL(new Blob([source], { type: "text/javascript" })));
      const waiting = new Map();
      let keys = 0;
      // A page whose Content Security Policy refuses blob: workers: the worker never starts, and
      // every load (those waiting too) is decoded here instead.
      worker.onerror = () => {
        decodeImage = decodeHere;
        for (const [, [resolve, reject, request]] of waiting) decodeHere(...request).then(resolve, reject);
        waiting.clear();
      };
      worker.onmessage = ({ data: [key, image, error] }) => {
        const [resolve, reject] = waiting.get(key);
        waiting.delete(key);
        if (image) resolve({ ...image, copyMs: 0 });
        else reject(new Error(error));
      };
      decodeImage = (url, width, height, frames, id) =>
        new Promise((resolve, reject) => {
          const key = ++keys;
          waiting.set(key, [resolve, reject, [url, width, height, frames, id]]);
          dropLoad.set(id, () => worker.postMessage([key]));
          worker.postMessage([key, url, width, height, frames]);
        });
    } else {
      decodeImage = decodeHere;
    }

    // Where a file the app named is loaded from: the page's own answer, else the url with its stamp.
    const address = (url) => resolveAsset?.(url) ?? drawnUiVersioned(url);
    const pumpAssets = () => {
      // Loads no control waits for anymore stop first; their answers are ignored by the engine.
      for (let id; module._dui_poll_image_cancel && (id = module._dui_poll_image_cancel(app)) >= 0; ) {
        dropLoad.get(String(id))?.();
        dropLoad.delete(String(id));
      }
      for (let p; (p = module._dui_poll_image(app)); ) {
        const [id, width, height, frames, ...url] = module.UTF8ToString(p).split(" ");
        // The worker has no page to resolve a relative url against.
        decodeImage(new URL(address(url.join(" ")), document.baseURI).href, Number(width), Number(height), frames === "1", id)
          .finally(() => dropLoad.delete(id))
          .then((image) => {
            const started = performance.now();
            const ptr = module._dui_alloc_pixels(app, image.pixels.length);
            module.HEAPU8.set(image.pixels, ptr);
            if (image.count) {
              const durations = module._dui_alloc(image.count * 4);
              module.HEAPU8.set(new Uint8Array(image.durations.buffer), durations);
              module._dui_image_frames(app, Number(id), ptr, image.width, image.height, image.count, durations);
            } else {
              const { sourceWidth, sourceHeight, opaque } = image;
              module._dui_image(app, Number(id), ptr, image.width, image.height, sourceWidth, sourceHeight, opaque);
            }
            stats.imageMs.push(performance.now() - started + image.copyMs);
            requestFrame();
          })
          .catch((e) => {
            // A dropped load: the engine forgot it already.
            if (String(e).includes("AbortError") || String(e).includes("dropped")) return;
            // The engine reports a failure the app does not handle (on_error); the reason stays
            // in the console's verbose level.
            console.debug("drawnui image", e);
            module._dui_image(app, Number(id), 0, 0, 0, 0, 0, 0); // no pixels = failed
            requestFrame();
          });
      }
      for (let p; (p = module._dui_poll_request(app)); ) {
        const [id, ...rest] = module.UTF8ToString(p).split(" ");
        const url = rest.join(" ");
        fetch(address(url))
          .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`${url}: ${r.status}`))))
          .then((buffer) => {
            const bytes = new Uint8Array(buffer);
            const ptr = module._dui_alloc(bytes.length);
            module.HEAPU8.set(bytes, ptr);
            module._dui_asset(app, Number(id), ptr, bytes.length);
            requestFrame();
          })
          .catch((e) => {
            console.error("drawnui asset", e);
            module._dui_asset(app, Number(id), 0, 0); // empty = failed; the app goes on without it
            requestFrame();
          });
      }
    };

    // Drawn on the CPU: the frame's pixels (RGBA, unpremultiplied) into the 2D context.
    const present2d = () => {
      const [w, h] = [canvas.width, canvas.height];
      const pixels = new Uint8ClampedArray(module.HEAPU8.buffer, module._dui_pixels(app), w * h * 4);
      ctx2d.putImageData(new ImageData(pixels, w, h), 0, 0);
    };

    // A lost WebGL context (a GPU reset, a mobile tab in the background): no frames until the
    // browser gives it back.
    let lost = false;
    let rateSent = false;
    const draw = (time) => {
      if (lost) return;
      // The next frame (or the app's timer) is asked for whatever the page's own work around the
      // frame does: one failure there is reported and never ends the frame loop (drawnui-cross
      // 6ch). A failed frame of the app itself (a panic) ends it: the app is gone.
      let more = true;
      let crashed = false;
      try {
        const start = performance.now();
        try {
          more = module._dui_frame(app, time);
        } catch (e) {
          crashed = true;
          throw e;
        }
        afterFrame(time, start);
      } finally {
        if (!crashed) schedule(more);
      }
    };
    // The next frame, or the app's timer when it wants none now.
    const schedule = (more) => {
      clearTimeout(wakeTimer);
      // A frame drawn as the tab hides: the timer loop goes on, animation frames come back with it.
      if (more && document.hidden) return wakeAt(performance.now());
      if (more) return requestFrame();
      last = 0;
      lastTick = 0;
      // A timer in the app: no frames until its time comes.
      wakeAt(module._dui_wake(app));
    };
    // A background tab gets no animation frames: the app's timers still run at their time,
    // without drawing, and the frame comes when the tab shows again.
    const wakeAt = (wake) => {
      clearTimeout(wakeTimer);
      if (wake < 0) return;
      wakeTimer = setTimeout(() => {
        if (document.hidden && module._dui_run_due) wakeAt(module._dui_run_due(app, performance.now()));
        else requestFrame();
      }, Math.max(0, wake - performance.now()));
    };
    // What a frame hands the page: the CPU pixels, the loader, stats, assets, the app's output.
    const afterFrame = (time, start) => {
      if (ctx2d) present2d();
      if (loader && module._dui_drawn && module._dui_drawn(app)) {
        const done = loader;
        loader = null;
        done.classList.add("done");
        setTimeout(() => done.remove(), 400);
      }
      const end = performance.now();
      if (stats.frames++ === 0) stats.firstFrameMs = end;
      stats.cpuMs.push(end - start);
      if (last) stats.intervalMs.push(time - last);
      last = time;
      pumpAssets();
      applyOutput();
    };
    // Animation frames passed since the last one drawn, and the last one's time.
    let ticks = 0;
    let lastTick = 0;
    const tickMs = [];
    const requestFrame = () => {
      if (!pending && !lost)
        pending = requestAnimationFrame((time) => {
          pending = 0;
          // The display's rate for the app (display_refresh_rate): the median of the first
          // animation frames back to back, drawn or not.
          if (lastTick && !rateSent && module._dui_refresh_rate) {
            tickMs.push(time - lastTick);
            if (tickMs.length >= 30) {
              rateSent = true;
              module._dui_refresh_rate(1000 / tickMs.sort((x, y) => x - y)[15]);
            }
          }
          lastTick = time;
          // Under set_max_fps: a whole number of animation frames per drawn frame; after a pause
          // the first one draws at once.
          const per = module._dui_refreshes_per_frame ? module._dui_refreshes_per_frame(app) : 1;
          if (per > 1 && last && ++ticks < per) return requestFrame();
          ticks = 0;
          draw(time);
        });
    };
    // Waker::invalidate in the app (its own timer or callback) asks for a frame through this.
    module.duiRequestFrame = requestFrame;

    // Resize draws at once, so the canvas never shows a blank frame.
    const resizeCanvas = () => {
      if (lost) return; // the size is taken when the context is back
      const scale = size();
      module._dui_resize(app, canvas.width, canvas.height, scale);
      placeOverlay();
      if (pending) cancelAnimationFrame(pending);
      pending = 0;
      draw(performance.now());
      // A keyboard that resized the page (Android) leaves less room for the focused field.
      aboveKeyboard();
    };
    const setMaxCanvasPixels = (value) => {
      if (value === maxCanvasPixels) return;
      maxCanvasPixels = value;
      resizeCanvas();
    };
    const resizes = new ResizeObserver((entries) => {
      const box = entries[0]?.devicePixelContentBoxSize?.[0];
      if (box) devicePixels = [box.inlineSize, box.blockSize];
      resizeCanvas();
    });
    // Browsers without the device-pixel box (Safari) take the rounded size.
    try {
      resizes.observe(canvas, { box: "device-pixel-content-box" });
    } catch {
      resizes.observe(canvas);
    }

    const toCanvas = (e) => {
      const rect = canvas.getBoundingClientRect();
      const scale = canvas.width / rect.width;
      return [(e.clientX - rect.left) * scale, (e.clientY - rect.top) * scale];
    };

    // The engine recognizes one press: its pointer and button. While a touch press lasts, other
    // fingers go to dui_pointer_finger (pinch and turn); a mouse with no button down hovers, a
    // touch never does.
    let press = null;
    // Touch fingers other than the press, with their last place (to cancel them there).
    const fingers = new Map();
    // Safari can keep a touch for its page swipe and never report it lifted. The browser's own
    // count of fingers decides who is down: whoever it no longer counts is cancelled (no tap).
    const drop = (keep, timeStamp = performance.now()) => {
      let changed = false;
      if (press?.touch && press.id !== keep) {
        const [x, y] = toCanvas(press.at);
        module._dui_pointer(app, 3, press.button | 16, x, y, timeStamp);
        press = null;
        changed = true;
      }
      for (const [id, at] of [...fingers]) {
        if (id === keep) continue;
        fingers.delete(id);
        const [x, y] = toCanvas(at);
        module._dui_pointer_finger(app, id, 3, x, y, timeStamp);
        changed = true;
      }
      if (changed) requestFrame();
    };
    // Touch comes from the touch events' lists where the browser has them (below).
    const touchLists = "ontouchstart" in window;
    const pointer = (kind) => (e) => {
      if (touchLists && e.pointerType === "touch" && e.isTrusted) return;
      // First finger on the glass: whoever is still counted is long gone.
      if (kind === 0 && e.pointerType === "touch" && e.isPrimary) drop(e.pointerId, e.timeStamp);
      const [x, y] = toCanvas(e);
      const at = { clientX: e.clientX, clientY: e.clientY };
      let button = Math.max(0, e.button);
      const finger = e.pointerType === "touch" && e.pointerId !== press?.id && (kind === 0 ? press?.touch : fingers.has(e.pointerId));
      if (finger) {
        if (kind === 0) {
          fingers.set(e.pointerId, at);
          if (e.isTrusted) canvas.setPointerCapture(e.pointerId);
        } else if (kind >= 2) {
          fingers.delete(e.pointerId);
        } else {
          fingers.set(e.pointerId, at);
        }
        module._dui_pointer_finger(app, e.pointerId, kind, x, y, e.timeStamp);
        requestFrame();
        return;
      }
      if (kind === 0) {
        if (press) return;
        press = { id: e.pointerId, button, touch: e.pointerType === "touch", at };
        if (e.isTrusted) canvas.setPointerCapture(e.pointerId);
      } else if (!press || press.id !== e.pointerId) {
        if (kind === 1 && !press && e.pointerType === "mouse") {
          module._dui_pointer(app, 4, 0, x, y, e.timeStamp);
          requestFrame();
        }
        return;
      } else if (kind === 1) {
        button = press.button;
        press.at = at;
      } else if (kind === 3 || button === press.button) {
        press = null;
      }
      // Bit 4: a finger or a pen (Gesture::touch): touch text selection, the long press menu.
      const touch = e.pointerType === "touch" || e.pointerType === "pen" ? 16 : 0;
      module._dui_pointer(app, kind, button | touch, x, y, e.timeStamp);
      requestFrame();
    };
    canvas.addEventListener("pointerdown", pointer(0));
    canvas.addEventListener("pointermove", pointer(1));
    canvas.addEventListener("pointerup", pointer(2));
    // The browser took the touch (to scroll the page, for a system gesture): not a release.
    canvas.addEventListener("pointercancel", pointer(3));
    // Safari may never report a touch pointer lifted, or cancel one, for a gesture of its own, also
    // while another finger stays down; that finger then counts for good. Touch events carry the
    // whole list of fingers on the canvas every time: touch input follows that list. Safari numbers
    // touches with any 32 bits, so each finger gets a small id of our own.
    if (touchLists) {
      const touches = new Map();
      let nextTouch = 100000;
      const send = (kind, t, id, timeStamp) =>
        pointer(kind)({ pointerId: id, pointerType: "touch", button: 0, isPrimary: touches.size === 1 && kind === 0, clientX: t.clientX, clientY: t.clientY, timeStamp });
      const hear = (e) => {
        const lifted = new Set([...e.changedTouches].map((t) => t.identifier));
        const on = new Map([...e.touches].filter((t) => t.target === canvas).map((t) => [t.identifier, t]));
        for (const [identifier, was] of [...touches]) {
          if (on.has(identifier)) continue;
          touches.delete(identifier);
          const last = [...e.changedTouches].find((t) => t.identifier === identifier) ?? was.at;
          send(e.type === "touchend" && lifted.has(identifier) ? 2 : 3, last, was.id, e.timeStamp);
        }
        for (const [identifier, t] of on) {
          const was = touches.get(identifier);
          if (was && was.at.clientX === t.clientX && was.at.clientY === t.clientY) continue;
          const at = { clientX: t.clientX, clientY: t.clientY };
          if (was) {
            was.at = at;
            send(1, at, was.id, e.timeStamp);
          } else {
            touches.set(identifier, { id: nextTouch++, at });
            send(0, at, touches.get(identifier).id, e.timeStamp);
          }
        }
      };
      for (const name of ["touchstart", "touchmove", "touchend", "touchcancel"]) {
        canvas.addEventListener(name, hear, { capture: true, passive: true });
      }
    }
    window.addEventListener("pagehide", () => drop());
    canvas.addEventListener("pointerleave", (e) => {
      if (press || e.pointerType !== "mouse") return;
      const [x, y] = toCanvas(e);
      module._dui_pointer(app, 5, 0, x, y, e.timeStamp);
      requestFrame();
    });

    let menuKeyUsed = false;
    window.addEventListener(
      "contextmenu",
      (e) => {
        if (!menuKeyUsed || e.pointerType === "mouse" || e.pointerType === "touch" || e.pointerType === "pen") return;
        menuKeyUsed = false;
        e.preventDefault();
        e.stopPropagation();
      },
      true,
    );
    // A right click, a long press on touch, the Menu key: routed like a tap in the engine; the
    // browser's own menu stays away when a control or the app took it (React Canvas.ContextMenu).
    canvas.addEventListener("contextmenu", (e) => {
      const [x, y] = toCanvas(e);
      const type = e.pointerType;
      const source = type === "touch" || type === "pen" ? 1 : type === "mouse" || e.button === 2 ? 0 : 2;
      if (module._dui_context_menu(app, x, y, source, e.timeStamp)) e.preventDefault();
      requestFrame();
    });

    // Keys: window-level listeners, as React's KeyboardManager and DrawnUi.Blazor. The key name
    // is the DOM `code`; text comes as its own event (a printable key without Ctrl / Alt / Meta,
    // AltGr included). The engine answers whether it used the key: then its default action is
    // prevented (Space does not scroll the page under a game).
    const encoder = new TextEncoder();
    let scratch = 0;
    let scratchSize = 0;
    const sendKey = (kind, code, text, e) => {
      const codeBytes = encoder.encode(code);
      const textBytes = encoder.encode(text);
      const need = codeBytes.length + textBytes.length;
      if (need > scratchSize) {
        if (scratch) module._dui_free(scratch, scratchSize);
        scratchSize = Math.max(256, need * 2);
        scratch = module._dui_alloc(scratchSize);
      }
      module.HEAPU8.set(codeBytes, scratch);
      module.HEAPU8.set(textBytes, scratch + codeBytes.length);
      const modifiers = (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0) | (e.drawnuiHandled ? 16 : 0);
      const used = module._dui_key(app, kind, scratch, codeBytes.length, scratch + codeBytes.length, textBytes.length, modifiers, e.repeat ? 1 : 0);
      requestFrame();
      return used !== 0;
    };
    // With the text input focused, these keys arrive as its input events instead (below).
    const viaTextInput = (e) =>
      e.target === textInput &&
      (e.code === "Backspace" || e.code === "Delete" || e.code === "Enter" || e.code === "NumpadEnter" || ((e.ctrlKey || e.metaKey) && e.code === "KeyV"));
    const caretKeys = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"]);
    // The engine's elements: the canvas, its overlay, its text input, or the page with nothing
    // focused. A key aimed at anything else (an input of the page) belongs to it: the engine only
    // hears it, never takes it, and gets no typed text from it.
    const ours = (t) => !t || t === canvas || t === textInput || t === document.body || t === document.documentElement || overlay.contains(t);
    // An input method is composing: Backspace and the arrows edit its text, the text arrives
    // through the text input's composition (soft keyboards send key 229 / "Unidentified" and
    // delete through beforeinput).
    const composing = (e) => e.isComposing || e.keyCode === 229 || e.key === "Process";
    window.addEventListener(
      "keydown",
      (e) => {
        if (composing(e)) return;
        if (!ours(e.target)) {
          sendKey(0, e.code || "", "", e);
          return;
        }
        // Tab / Shift+Tab in a text field leave it for the next node, also after a click into it
        // (React TextInputProxy): the page focus goes to the field's node without giving the caret
        // back, and the browser's Tab goes on from there.
        if (e.key === "Tab" && textOpen && e.target === textInput && a11yNodes.has(String(textNode))) {
          tabbingOut = String(textNode);
          a11yNodes.get(tabbingOut).focus({ preventScroll: true });
        }
        // Enter or Space on an overlay element activates it first; the app's key handlers then
        // hear the key as handled (KeyEvent::handled), as after the engine's own navigation.
        const node = overlay.contains(e.target) && e.target.dataset && e.target.dataset.kind === "i" ? e.target : null;
        if (node && (e.key === "Enter" || e.key === " ") && !e.repeat) {
          e.preventDefault();
          e.drawnuiHandled = true;
          activate(node.dataset.id);
        }
        let used = false;
        if (!viaTextInput(e)) used = sendKey(0, e.code || "", "", e);
        const printable = e.key && [...e.key].length === 1;
        const plain = (!e.ctrlKey && !e.altKey && !e.metaKey) || (e.getModifierState && e.getModifierState("AltGraph"));
        if (e.target !== textInput && printable && plain) used = sendKey(2, "", e.key, e) || used;
        // The text input keeps its caret behind its one character, so that Backspace always has
        // something to delete (Android keyboards send nothing on an empty field).
        if (e.target === textInput && caretKeys.has(e.code)) e.preventDefault();
        if (used) e.preventDefault();
        // The Menu key / Shift+F10 opened the focused control's menu: the browser's own
        // keyboard contextmenu that follows is dropped (no second menu).
        if (e.code === "ContextMenu" || (e.key === "F10" && e.shiftKey)) menuKeyUsed = used;
      },
      true,
    );
    window.addEventListener(
      "keyup",
      (e) => {
        if (composing(e)) return;
        if (!viaTextInput(e) && sendKey(1, e.code || "", "", e) && ours(e.target)) e.preventDefault();
      },
      true,
    );
    // The page focus went to a field outside the canvas: no drawn control keeps the keyboard.
    document.addEventListener(
      "focusin",
      (e) => {
        if (ours(e.target)) return;
        module._dui_focus_out(app);
        requestFrame();
      },
      true,
    );
    // Keys released while the page had no focus never come: nothing counts as held. The app hears
    // its window losing and getting the keyboard (Ui::on_window_focus), first as it is now.
    window.addEventListener("blur", () => {
      module._dui_blur(app);
      module._dui_window_focus(app, 0);
      requestFrame();
    });
    window.addEventListener("focus", () => {
      module._dui_window_focus(app, 1);
      requestFrame();
    });
    module._dui_window_focus(app, document.hasFocus() ? 1 : 0);
    // The system's light / dark appearance (Ui::on_system_theme_changed), first as it is now.
    const scheme = window.matchMedia("(prefers-color-scheme: dark)");
    scheme.addEventListener("change", (e) => {
      module._dui_system_theme(app, e.matches ? 1 : 0);
      requestFrame();
    });
    module._dui_system_theme(app, scheme.matches ? 1 : 0);
    // Fullscreen, asked by the app or left with Esc: the app hears every change.
    const sendFullscreen = () => {
      module._dui_fullscreen(app, document.fullscreenElement || document.webkitFullscreenElement ? 1 : 0);
      requestFrame();
    };
    document.addEventListener("fullscreenchange", sendFullscreen);
    document.addEventListener("webkitfullscreenchange", sendFullscreen);
    sendFullscreen();
    canvas.addEventListener("webglcontextlost", (e) => {
      e.preventDefault(); // without it the browser never gives the context back
      lost = true;
      if (pending) cancelAnimationFrame(pending);
      pending = 0;
      clearTimeout(wakeTimer);
    });
    // Back: made current again, a new engine context and surface; caches are made again.
    canvas.addEventListener("webglcontextrestored", () => {
      registerWebGl(module, gl);
      module._dui_gpu_restored(app);
      lost = false;
      const scale = size();
      module._dui_resize(app, canvas.width, canvas.height, scale);
      placeOverlay();
      requestFrame();
    });
    // A background tab (React Pong pauses on it).
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) drop();
      module._dui_visibility(app, document.hidden ? 0 : 1);
      requestFrame();
      // Hidden: no animation frames come, so the timer loop takes over at once (due timers and a
      // background game loop run, the rest sleeps).
      if (document.hidden) wakeAt(performance.now());
    });
    // Inside a cross-origin frame the embedding page keeps the focus: a press takes it.
    window.addEventListener("pointerdown", () => window.focus(), true);

    // The text input (React TextInputProxy): a hidden textarea over the focused editor, so that
    // soft keyboards, IMEs, paste and dictation reach it. It holds one character; what is typed
    // is sent as text, Backspace / Delete / Enter as keys, and the character stays.
    let textInput = null;
    let textOpen = false;
    // The accessibility node of the text field, and the node the keyboard is leaving it through.
    let textNode = null;
    // The soft keyboard's return key label of the focused field (enterkeyhint).
    let textHint = "";
    // The focused field got the input's focus from a touch tap (the touchend): its line breaks
    // come from the soft keyboard's return key. A mouse click or the keyboard: a physical Enter.
    let tapFocused = false;
    let tabbingOut = null;
    const resetTextInput = () => {
      textInput.value = " ";
      textInput.setSelectionRange(1, 1);
    };
    // The focused field's name and state go on the input that has the page focus, so a screen
    // reader names the field it types into; closed, the input is hidden from readers again.
    const nameTextInput = () => {
      if (!textInput) return;
      const owner = textOpen && textNode != null ? a11yNodes.get(String(textNode)) : null;
      if (!owner) {
        textInput.setAttribute("aria-hidden", "true");
        for (const name of ["aria-label", "aria-description", "aria-disabled", "aria-readonly", "aria-required", "aria-invalid"]) textInput.removeAttribute(name);
        return;
      }
      textInput.removeAttribute("aria-hidden");
      setAttribute(textInput, "aria-label", owner.getAttribute("aria-label"));
      setAttribute(textInput, "aria-description", owner.getAttribute("title"));
      for (const name of ["aria-disabled", "aria-readonly", "aria-required", "aria-invalid"]) setAttribute(textInput, name, owner.getAttribute(name));
    };
    const tapKey = (code, e) => {
      sendKey(0, code, "", e);
      sendKey(1, code, "", e);
    };
    const makeTextInput = () => {
      const el = document.createElement("textarea");
      el.dataset.drawnuiTextInput = "1";
      el.setAttribute("aria-hidden", "true");
      el.tabIndex = -1;
      el.autocomplete = "off";
      el.setAttribute("autocorrect", "off");
      el.setAttribute("autocapitalize", "off");
      el.spellcheck = false;
      el.rows = 1;
      // 1 x 1 over the editor: invisible, still focusable; 16px keeps iOS from zooming the page.
      el.style.cssText =
        "position:fixed;left:0;top:0;width:1px;height:1px;padding:0;border:0;margin:0;opacity:0.01;font-size:16px;line-height:1;resize:none;overflow:hidden;outline:none;background:transparent;color:transparent;caret-color:transparent;pointer-events:none;z-index:-1;";
      el.addEventListener("beforeinput", (e) => {
        // An IME composes in the field; the text comes at compositionend.
        if (e.isComposing || e.inputType === "insertCompositionText") return;
        if (e.inputType === "insertText" || e.inputType === "insertReplacementText") {
          if (e.data) sendKey(2, "", e.data, e);
        } else if (e.inputType === "insertLineBreak" || e.inputType === "insertParagraph") {
          // A soft keyboard's return key ends editing in a single-line field; a physical
          // keyboard's Enter stays Enter (drawnui-cross 6ci). Told apart by how the field was
          // focused, as DrawnUi.React: a touch tap means the soft keyboard.
          if (tapFocused) module._dui_soft_return(app);
          else tapKey("Enter", e);
          requestFrame();
        }
        else if (e.inputType.startsWith("deleteContentBackward") || e.inputType.startsWith("deleteWordBackward")) tapKey("Backspace", e);
        else if (e.inputType.startsWith("deleteContentForward") || e.inputType.startsWith("deleteWordForward")) tapKey("Delete", e);
        else return;
        e.preventDefault();
      });
      el.addEventListener("compositionend", (e) => {
        if (e.data) sendKey(2, "", e.data, e);
        resetTextInput();
      });
      el.addEventListener("paste", (e) => {
        const text = e.clipboardData && e.clipboardData.getData("text/plain");
        if (text) sendKey(2, "", text, e);
        e.preventDefault();
      });
      document.body.appendChild(el);
      return el;
    };
    // The focused field's box on the canvas (CSS px), for a tap on it to bring the keyboard back.
    let textArea = null;
    // A finger is down on the canvas: a field focused now takes the input's focus in the touchend
    // (drawnui-cross 6ci). A focus during the press, from a frame drawn while the finger is held,
    // leaves iOS with a focused input and no keyboard.
    let touching = false;
    let focusOnTouchEnd = false;
    // `same`: the field that has the input moved (a scroll): the input only follows it.
    const openTextInput = (rect, same) => {
      const moved = same && textOpen && !!rect && !!textInput;
      textOpen = !!rect;
      textArea = rect;
      if (!rect) {
        if (textInput && document.activeElement === textInput) textInput.blur();
        nameTextInput();
        return;
      }
      textInput ??= makeTextInput();
      nameTextInput();
      placeTextInput(touching || (moved && tapFocused));
      if (moved) return;
      resetTextInput();
      textInput.enterKeyHint = textHint || "";
      if (touching) focusOnTouchEnd = true;
      else {
        tapFocused = false;
        textInput.focus({ preventScroll: true });
      }
      // A keyboard already open (another field had it) does not resize the viewport again.
      setTimeout(aboveKeyboard, 50);
    };
    // Where the hidden input sits (drawnui-cross 6ci): for a field focused by a touch, pinned at the
    // page's top-left (iOS pans the whole page to reveal an input over a field low on screen);
    // for a mouse or the keyboard, over the field, so an IME's candidate window shows by the text.
    const placeTextInput = (pinned) => {
      if (!textInput) return;
      const b = canvas.getBoundingClientRect();
      textInput.style.left = pinned || !textArea ? "0px" : `${Math.round(b.left + textArea[0])}px`;
      textInput.style.top = pinned || !textArea ? "0px" : `${Math.round(b.top + textArea[1])}px`;
    };
    // A phone's soft keyboard shrinks the visual viewport over the canvas: the scroll around the
    // focused field moves it into the part left visible (drawnui-cross 6cj).
    const aboveKeyboard = () => {
      const vv = window.visualViewport;
      // Also with no field focused: the keyboard closing takes the scroll's room away.
      if (!vv || lost || !module._dui_keyboard_cover) return;
      const b = canvas.getBoundingClientRect();
      // Canvas pixels per CSS pixel: the width, which a keyboard never changes.
      const k = b.width > 0 ? canvas.width / b.width : 1;
      module._dui_keyboard_cover(app, (vv.offsetTop - b.top) * k, (vv.offsetTop + vv.height - b.top) * k);
      requestFrame();
    };
    window.visualViewport?.addEventListener("resize", aboveKeyboard);
    // A mouse or pen click on the canvas moves the page focus away from the text input; while an
    // editor is focused it goes back at once (IME, paste). Never for a finger: a touch elsewhere (a
    // scroll) must not bring a closed soft keyboard back (drawnui-cross 6ci).
    window.addEventListener(
      "pointerup",
      (e) => {
        if (e.pointerType !== "touch" && textOpen && textInput && e.target === canvas) {
          tapFocused = false;
          placeTextInput(false);
          textInput.focus({ preventScroll: true });
        }
      },
      true,
    );
    // A tap (drawnui-cross 6ci): iOS opens the soft keyboard only for a focus() done inside the
    // tap's touchend. The tap's input is run now, in this event, so an editor it focuses opens the
    // text input here; a tap on the focused field gives the input its focus again (the user may
    // have closed the keyboard). That touchend is cancelled: the browser's mousedown / click that
    // follow it would move the focus to the page and take the keyboard away.
    canvas.addEventListener("touchstart", () => (touching = true), { passive: true });
    canvas.addEventListener("touchcancel", (e) => {
      if (e.touches.length > 0) return;
      touching = false;
      focusOnTouchEnd = false;
    });
    canvas.addEventListener(
      "touchend",
      (e) => {
        if (e.touches.length > 0) return;
        // The tap's input runs now; a field it focuses still asks for the focus here (below).
        if (!lost) {
          if (pending) cancelAnimationFrame(pending);
          pending = 0;
          draw(performance.now());
          // WebKit shows a WebGL frame drawn in a touch handler only with a later animation frame:
          // one is asked for, so the tap's result is on screen at once.
          requestFrame();
        }
        touching = false;
        const focus = focusOnTouchEnd;
        focusOnTouchEnd = false;
        if (!textOpen || !textInput) return;
        const t = e.changedTouches[0];
        const b = canvas.getBoundingClientRect();
        const onField = t && textArea && t.clientX >= b.left + textArea[0] && t.clientX <= b.left + textArea[0] + textArea[2] && t.clientY >= b.top + textArea[1] && t.clientY <= b.top + textArea[1] + textArea[3];
        if (!focus && !onField) return;
        // A focus() on the input that has it already does not raise the keyboard on iOS: blur, then focus.
        if (document.activeElement === textInput) textInput.blur();
        tapFocused = true;
        placeTextInput(true);
        textInput.focus({ preventScroll: true });
        e.preventDefault();
      },
      { passive: false },
    );

    // The accessibility overlay (React AccessibilityOverlay, DrawnUi.Blazor): the canvas is hidden
    // from assistive technology; invisible ARIA elements over it mirror the engine's snapshot.
    // They take no pointer events: hover and gestures reach the canvas, Tab / Enter / Space and
    // screen readers reach the elements and are routed back as a tap.
    if (!document.getElementById("drawnui-a11y-css")) {
      const css = document.createElement("style");
      css.id = "drawnui-a11y-css";
      css.textContent = `
.drawnui-a11y-overlay{position:absolute;overflow:hidden;pointer-events:none;user-select:none;-webkit-user-select:none}
.drawnui-a11y-node{position:absolute;margin:0;padding:0;border:0;background:transparent;color:transparent;overflow:hidden;white-space:nowrap;pointer-events:none;font:inherit;user-select:none;-webkit-user-select:none}
.drawnui-a11y-node:focus{outline:none}
.drawnui-a11y-node:focus-visible{outline:3px solid rgba(13,110,253,.85);outline-offset:1px;border-radius:3px}
.drawnui-a11y-overlay[data-ring="0"] .drawnui-a11y-node:focus-visible{outline:none}
.drawnui-a11y-node[role^="menuitem"]:focus-visible{outline:none}
.drawnui-a11y-node::selection,.drawnui-a11y-node *::selection{background:transparent;color:transparent}
.drawnui-a11y-text{overflow:visible}
.drawnui-a11y-text>span{position:absolute;white-space:pre;color:transparent;user-select:none;-webkit-user-select:none;pointer-events:none;line-height:1;font-kerning:none;font-feature-settings:"kern" 0,"liga" 0,"calt" 0;text-rendering:geometricPrecision}
.drawnui-a11y-text>span::selection{background:transparent;color:transparent}`;
      document.head.appendChild(css);
    }
    canvas.setAttribute("aria-hidden", "true");
    const overlay = document.createElement("div");
    overlay.className = "drawnui-a11y-overlay";
    canvas.insertAdjacentElement("afterend", overlay);
    // The outline of the node with the page focus shows as the engine's ring does: once the
    // keyboard is used. A focus the engine moves without a ring (a menu opened by a click) draws
    // none, until the next key.
    document.addEventListener("keydown", () => { overlay.dataset.ring = "1"; }, true);
    // The browser scrolls an overflow:hidden box to show a focused child: it stays on the canvas.
    overlay.addEventListener("scroll", () => {
      overlay.scrollTop = 0;
      overlay.scrollLeft = 0;
    });
    function placeOverlay() {
      // ResizeObserver runs after layout. Until it fires, the previous pixel size can
      // create scrollbars, shrinking the canvas and triggering another resize.
      // Let each fitting axis shrink with its containing block. Keep deliberately
      // oversized canvases accessible across their full scrollable area.
      const parent = overlay.offsetParent;
      const viewport = !parent || (parent === document.body && getComputedStyle(parent).position === "static");
      const bounds = viewport ? document.documentElement : parent;
      const x = canvas.offsetLeft, y = canvas.offsetTop;
      const w = canvas.clientWidth, h = canvas.clientHeight;
      const fitsX = x + w <= bounds.clientWidth;
      const fitsY = y + h <= bounds.clientHeight;
      overlay.style.left = fitsX ? `min(100%, ${x}px)` : `${x}px`;
      overlay.style.top = fitsY ? `min(100%, ${y}px)` : `${y}px`;
      overlay.style.width = `${w}px`;
      overlay.style.height = `${h}px`;
      overlay.style.maxWidth = fitsX ? `calc(100% - ${x}px)` : "none";
      overlay.style.maxHeight = fitsY ? `calc(100% - ${y}px)` : "none";
    }
    placeOverlay();
    // Selectable text takes pointer events: the wheel over it goes on to the canvas, so drawn
    // scrolls keep working.
    overlay.addEventListener(
      "wheel",
      (e) => {
        e.preventDefault();
        const { deltaX, deltaY, deltaMode, clientX, clientY, ctrlKey, shiftKey } = e;
        canvas.dispatchEvent(new WheelEvent("wheel", { deltaX, deltaY, deltaMode, clientX, clientY, ctrlKey, shiftKey, cancelable: true }));
      },
      { passive: false },
    );
    const a11yNodes = new Map();
    const activate = (id) => {
      module._dui_a11y_activate(app, Number(id));
      requestFrame();
    };
    // Arrow-key groups are one Tab stop (roving tabindex, C# IsTabStop): the item the keyboard was
    // on last, else the group's first; the nodes inside that item are stops, the others are not.
    const groupItems = new Map();
    const rove = () => {
      const current = new Map();
      for (const el of overlay.children) {
        const group = el.dataset.group;
        if (!group || el.dataset.kind !== "i") continue;
        const [g, item] = group.split(":");
        if (!current.has(g)) current.set(g, item);
        if (groupItems.get(g) === item) current.set(g, item);
      }
      for (const el of overlay.children) {
        if (el.dataset.kind !== "i") continue;
        const group = el.dataset.group;
        const [g, item] = group ? group.split(":") : [];
        el.tabIndex = !group || current.get(g) === item ? 0 : -1;
      }
    };
    // kind: "i" interactive (a tab stop), "t" selectable text lines, "p" plain.
    const makeA11yNode = (id, kind) => {
      const el = document.createElement("div");
      el.className = kind === "t" ? "drawnui-a11y-node drawnui-a11y-text" : "drawnui-a11y-node";
      el.dataset.kind = kind;
      // A screen reader's "show menu" (VoiceOver VO+Shift+M, the browser's own command on the
      // element it is on, a text line too): that control's context menu, as the Menu key opens it.
      // A mouse or finger on selectable text keeps the browser's menu (copy). The Menu key's own
      // contextmenu never gets here (dropped on the window above).
      el.addEventListener("contextmenu", (e) => {
        if (kind !== "i" && ["mouse", "touch", "pen"].includes(e.pointerType)) return;
        if (module._dui_a11y_context_menu && module._dui_a11y_context_menu(app, Number(id))) {
          e.preventDefault();
          requestFrame();
        }
      });
      if (kind === "i") {
        el.tabIndex = 0;
        el.style.fontSize = "0";
        el.dataset.id = id;
        el.addEventListener("click", () => activate(id));
        el.addEventListener("focus", () => {
          overlay.scrollTop = 0;
          overlay.scrollLeft = 0;
          const group = el.dataset.group;
          if (group) {
            const [g, item] = group.split(":");
            groupItems.set(g, item);
            rove();
          }
          // Leaving a text field through its node: it does not take the caret again.
          if (tabbingOut === id) tabbingOut = null;
          else module._dui_a11y_focus(app, Number(id), 1);
          requestFrame();
        });
        el.addEventListener("blur", (e) => {
          // A text field moved the page focus to its own input.
          if (textInput && e.relatedTarget === textInput) return;
          module._dui_a11y_focus(app, Number(id), 0);
          requestFrame();
        });
      }
      return el;
    };
    const setAttribute = (el, name, value) => (value == null || value === "" ? el.removeAttribute(name) : el.setAttribute(name, value));
    // Selectable text (React AccessibilityTextSelectable): one positioned span per drawn line, in
    // the drawn font. The browser shapes the invisible text its own way: each line is stretched
    // with letter-spacing to the drawn width, so a selection covers the glyphs end to end.
    const renderTextLines = (el, lines) => {
      el.textContent = "";
      const all = lines.split("\x1e");
      all.forEach((line, i) => {
        const [text, left, top, width, height, family, weight, size] = line.split("\x1f");
        const span = document.createElement("span");
        span.textContent = i < all.length - 1 ? `${text}\n` : text;
        span.dataset.width = width;
        Object.assign(span.style, {
          left: `${left}px`,
          top: `${top}px`,
          height: `${height}px`,
          lineHeight: `${height}px`,
          // Quoted: an alias like "Default" is a CSS keyword unquoted.
          fontFamily: family
            .split(",")
            .map((f) => `"${f.trim()}"`)
            .join(", "),
          fontWeight: weight,
          fontSize: `${size}px`,
        });
        el.appendChild(span);
      });
    };
    const stretchTextLines = (el) => {
      for (const span of el.children) {
        const want = Number(span.dataset.width);
        // Letter-spacing follows every character, the last one too (React divides by one less
        // and ends one spacing too wide).
        const n = [...span.textContent.replace(/\n$/, "")].length;
        span.style.letterSpacing = "0px";
        if (want <= 0 || n <= 0) continue;
        const have = span.getBoundingClientRect().width;
        if (Math.abs(have - want) > 0.5) span.style.letterSpacing = `${(want - have) / n}px`;
      }
    };
    const renderAccessibility = (message) => {
      // The pre-rendered copy of the page is for crawlers until the live overlay exists.
      document.getElementById("dui-static")?.remove();
      const stretch = [];
      const [head, ...rows] = message.split("\n");
      const nodes = rows.map((line) => line.split("\t"));
      // The active modal: the overlay is the dialog, its controls are the elements inside it.
      const [, modalRole, modalLabel] = head.split("\t");
      setAttribute(overlay, "role", modalRole);
      setAttribute(overlay, "aria-label", modalRole ? modalLabel : null);
      setAttribute(overlay, "aria-modal", modalRole ? "true" : null);
      // Gone nodes first: what stays is then moved only when the order changed, since moving the
      // focused element would take the focus away.
      const seen = new Set(nodes.map((n) => n[0]));
      for (const [id, el] of a11yNodes) {
        if (!seen.has(id)) {
          el.remove();
          a11yNodes.delete(id);
        }
      }
      nodes.forEach(([id, role, label, hint, left, top, width, height, interactive, pressed, live, group, value, expanded, typed, lines], i) => {
        const canInteract = interactive === "1";
        const kind = canInteract ? "i" : lines ? "t" : "p";
        let el = a11yNodes.get(id);
        if (el && el.dataset.kind !== kind) {
          el.remove();
          el = undefined;
        }
        const fresh = !el;
        if (!el) a11yNodes.set(id, (el = makeA11yNode(id, kind)));
        if (group) el.dataset.group = group;
        else delete el.dataset.group;
        el.setAttribute("role", role);
        // Static text is real (transparent) text; a name only where the role needs one.
        setAttribute(el, "aria-label", kind === "i" || (kind === "p" && role !== "text") ? label : null);
        setAttribute(el, "title", hint);
        const state = pressed === "-1" ? null : pressed === "1" ? "true" : "false";
        // The attribute that carries the state (DrawnUI Aria.PressedStateAttribute): checked for the
        // checkable roles, selected for options and tabs, pressed for the rest.
        const stateAttribute = ["switch", "checkbox", "radio", "menuitemcheckbox", "menuitemradio"].includes(role)
          ? "aria-checked"
          : role === "option" || role === "tab" ? "aria-selected" : "aria-pressed";
        for (const name of ["aria-checked", "aria-selected", "aria-pressed"]) setAttribute(el, name, name === stateAttribute ? state : null);
        setAttribute(el, "aria-live", live);
        setAttribute(el, "aria-disabled", interactive === "-" ? "true" : null);
        setAttribute(el, "aria-expanded", expanded === "-1" ? null : expanded === "1" ? "true" : "false");
        const [now, min, max, valueText] = value ? value.split("\x1f") : [];
        setAttribute(el, "aria-valuenow", now);
        setAttribute(el, "aria-valuemin", min);
        setAttribute(el, "aria-valuemax", max);
        setAttribute(el, "aria-valuetext", valueText);
        if (kind === "t") {
          if (el.dataset.lines !== lines) {
            el.dataset.lines = lines;
            renderTextLines(el, lines);
            stretch.push(el);
          }
        } else {
          // A text field's content is what was typed (its name is the label or placeholder).
          const text = role === "textbox" || role === "searchbox" ? typed || "" : label;
          // A live region that appears with its first text is read: browsers announce a change
          // inside a live region, not one that arrives already filled.
          if (fresh && live && text) requestAnimationFrame(() => (el.textContent = text));
          else if (el.textContent !== text) el.textContent = text;
        }
        Object.assign(el.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
        if (overlay.children[i] !== el) overlay.insertBefore(el, overlay.children[i] ?? null);
      });
      stretch.forEach(stretchTextLines);
      nameTextInput();
      rove();
    };

    // The browser's history and URL hash (React SkiaShell UseBrowserHistory): the hash at start,
    // then every back / forward with the depth its entry was pushed with.
    // Pre-rendered pages (DRAWNUI_PRERENDER): routes with a page of their own get its clean address
    // ("<app>/pong/" instead of "#/pong"); the app's folder is where "./" leads from the page's base.
    const pageOf = (() => {
      try {
        return JSON.parse(document.getElementById("dui-pages")?.textContent || "{}");
      } catch {
        return {};
      }
    })();
    const routeOf = Object.fromEntries(Object.entries(pageOf).map(([route, slug]) => [slug, route]));
    const appFolder = new URL("./", document.baseURI).href;
    const routeHere = () => {
      if (window.location.hash) return window.location.hash;
      const here = window.location.origin + window.location.pathname;
      if (!here.startsWith(appFolder)) return "";
      const slug = here.slice(appFolder.length).replace(/(^|\/)index\.html$/, "").replace(/\/$/, "");
      if (slug in routeOf) return "#/" + routeOf[slug];
      // A page the map does not know (an older build) still names its route.
      const named = slug && document.querySelector('meta[name="dui-route"]')?.content;
      return named ? "#/" + named : "";
    };
    const addressOf = (hash) => {
      if (hash === "#") return appFolder + window.location.search;
      const route = hash.startsWith("#/") ? hash.slice(2) : null;
      if (route !== null && route in pageOf) return appFolder + pageOf[route] + "/";
      return Object.keys(pageOf).length ? appFolder + hash : hash;
    };
    // The page's own title, kept for the home screen when the page opened there.
    const siteTitle = routeHere() ? null : document.title;
    const sendLocation = (popped) => {
      const bytes = encoder.encode(routeHere());
      const ptr = bytes.length ? module._dui_alloc(bytes.length) : 0;
      if (ptr) module.HEAPU8.set(bytes, ptr);
      module._dui_location(app, ptr, bytes.length, popped);
      if (ptr) module._dui_free(ptr, bytes.length);
      requestFrame();
    };
    if (useHistory) {
      sendLocation(-1);
      window.addEventListener("popstate", (e) => sendLocation((e.state && e.state.drawnui) || 0));
    }

    // The safe area (React Super.Insets): env(safe-area-inset-*) read from a probe element, at
    // start and on every resize.
    const insetsProbe = document.createElement("div");
    insetsProbe.style.cssText =
      "position:fixed;left:0;top:0;width:0;height:0;visibility:hidden;pointer-events:none;padding:env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left);";
    document.body.appendChild(insetsProbe);
    const sendInsets = () => {
      const cs = getComputedStyle(insetsProbe);
      const px = (v) => parseFloat(v) || 0;
      module._dui_safe_insets(app, px(cs.paddingLeft), px(cs.paddingTop), px(cs.paddingRight), px(cs.paddingBottom));
      requestFrame();
    };
    sendInsets();
    window.addEventListener("resize", sendInsets);

    // What the engine asked of the page during the frame.
    function applyOutput() {
      for (let p; (p = module._dui_poll_output(app)); ) {
        const message = module.UTF8ToString(p);
        const rest = message.slice(2);
        switch (message[0]) {
          case "c":
            canvas.style.cursor = ["", "pointer", "text", "col-resize", "row-resize"][Number(rest)] ?? "";
            break;
          case "t": {
            const parts = message.length > 1 ? rest.split(" ") : null;
            const area = parts && parts.slice(0, 5).map(Number);
            const previous = textNode;
            textNode = area && area.length > 4 ? area[4] : null;
            textHint = (parts && parts[5]) || "";
            openTextInput(area, area && previous === textNode);
            break;
          }
          case "f": {
            // The engine moved the keyboard (an arrow in a group, a popup that opened): the page
            // focus follows, with an outline only when the engine draws its ring.
            const [id, ring] = rest.split(" ");
            overlay.dataset.ring = ring === "0" ? "0" : "1";
            const node = a11yNodes.get(id);
            if (node) node.focus({ preventScroll: true });
            // A control with no node of its own (a game field, an emulator screen): the node that
            // had the page focus lets go, so keys and the outline do not stay on it.
            else if (overlay.contains(document.activeElement)) document.activeElement.blur();
            break;
          }
          case "p":
            if (navigator.clipboard) navigator.clipboard.writeText(rest).catch((e) => console.error("drawnui clipboard", e));
            break;
          case "u":
            window.open(rest, "_blank", "noopener");
            break;
          case "E": {
            // Fiddle::emit: the .NET player's message, so one embed-page listener serves every engine.
            const tab = rest.indexOf("\t");
            let data = null;
            try { data = JSON.parse(rest.slice(tab + 1)); } catch {}
            fiddleSend({ fiddle: rest.slice(0, tab), app: fiddleApp, data });
            break;
          }
          case "O":
            if (embedded) window.parent.postMessage({ fiddle: "open", url: rest }, "*");
            else location.href = rest;
            break;
          case "L": {
            const space = rest.indexOf(" ");
            const id = Number(rest.slice(0, space));
            const answer = (ok, text) => {
              const bytes = new TextEncoder().encode(text);
              const ptr = module._dui_alloc(bytes.length + 1);
              module.HEAPU8.set(bytes, ptr);
              module._dui_fiddle_loaded(id, ok, ptr, bytes.length);
              module._dui_free(ptr, bytes.length + 1);
              requestFrame();
            };
            fetch(rest.slice(space + 1), { headers: { Accept: "application/json" } })
              .then(async (r) => {
                if (!r.ok) return answer(0, "HTTP " + r.status);
                const text = await r.text();
                if (text.length > 256 * 1024) return answer(0, "response too large (> 256 KB)");
                answer(1, text);
              })
              .catch((e) => answer(0, String((e && e.message) || e)));
            break;
          }
          case "R":
            // Fiddle::ready: the held "ready" may go out after the next frame.
            requestFrame();
            requestAnimationFrame(() => window.dispatchEvent(new CustomEvent("drawnui-ready-released")));
            break;
          case "F": {
            // Cx::set_fullscreen. The output is applied in the animation frame right after the
            // tap or key, still inside the browser's user-activation window. A refusal (no user
            // input before it, an iPhone) tells the app the page stayed as it is.
            const page = document.documentElement;
            const enter = page.requestFullscreen || page.webkitRequestFullscreen;
            const exit = document.exitFullscreen || document.webkitExitFullscreen;
            const full = () => !!(document.fullscreenElement || document.webkitFullscreenElement);
            const refused = (e) => {
              console.warn("drawnui fullscreen", e);
              module._dui_fullscreen(app, full() ? 1 : 0);
              requestFrame();
            };
            try {
              const done = rest === "1" ? !full() && enter && enter.call(page) : full() && exit && exit.call(document);
              if (done && done.catch) done.catch(refused);
            } catch (e) {
              refused(e);
            }
            break;
          }
          case "T": {
            // The screen changed: "T 1 <app title>" home without a title of its own (the site's
            // title when the page opened on home), "T 0 <title>" any other screen.
            const own = rest.startsWith("1 ");
            document.title = (own && siteTitle) || rest.slice(2);
            break;
          }
          case "h": {
            if (!useHistory) break;
            // "push D HASH", "replace D HASH", "back"; no hash keeps the URL (React SkiaShell).
            const [op, depth, ...hash] = rest.split(" ");
            // "#" alone: the URL without a hash (React: pathname + search when the stack is empty).
            const joined = hash.join(" ");
            const url = !joined ? undefined : Object.keys(pageOf).length ? addressOf(joined) : joined === "#" ? window.location.pathname + window.location.search : joined;
            if (op === "back") history.back();
            else history[op === "push" ? "pushState" : "replaceState"]({ drawnui: Number(depth) }, "", url);
            break;
          }
          case "v":
            if (navigator.clipboard)
              navigator.clipboard
                .readText()
                .then((text) => text && sendKey(2, "", text, {}))
                .catch((e) => console.error("drawnui clipboard", e));
            break;
          case "a":
            renderAccessibility(message);
            break;
        }
      }
    }

    // The wheel is shared with the page: the app answers at once whether it used the event, and
    // only then the page is kept from scrolling. That needs a listener that is not passive.
    canvas.addEventListener(
      "wheel",
      (e) => {
        const rect = canvas.getBoundingClientRect();
        const scale = canvas.width / rect.width;
        // To pixels, then to notches: 100 pixels is one mouse notch in Chrome and Edge. The DOM
        // counts down as positive, the engine counts it as negative.
        const unit = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? 800 : 1;
        // The dominant axis and which one it is: a vertical scroll leaves horizontal events.
        const horizontal = Math.abs(e.deltaX) > Math.abs(e.deltaY);
        const dominant = horizontal ? e.deltaX : e.deltaY;
        const x = (e.clientX - rect.left) * scale;
        const y = (e.clientY - rect.top) * scale;
        // Bit 2: Ctrl or Cmd with it, also a touchpad pinch (browsers send it as Ctrl + wheel): zoom.
        const flags = (horizontal ? 1 : 0) | (e.ctrlKey || e.metaKey ? 2 : 0);
        if (module._dui_wheel_axis(app, x, y, (-dominant * unit) / 100, flags, e.timeStamp)) {
          e.preventDefault();
          requestFrame();
        }
      },
      { passive: false },
    );

    // A picture of what the canvas shows (share thumbnails): a frame is drawn and read in the same
    // task, while WebGL still holds it, so no preserveDrawingBuffer is needed and other frames pay
    // nothing. `type` and `quality` as canvas.toBlob.
    const snapshot = (type = "image/png", quality) =>
      new Promise((resolve, reject) =>
        requestAnimationFrame((time) => {
          if (lost) return reject(new Error("drawnui: the WebGL context is lost"));
          draw(time);
          canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("drawnui: no picture"))), type, quality);
        }),
      );

    // Hot reload (engine feature hot-reload, linked as an emscripten main module with FS exported):
    // swaps in the app of a side module, given as its bytes; the new app keeps the old one's state.
    // Resolves to dui_hot_swap's result (0 = swapped).
    const hotSwap = async (bytes, name = "app") => {
      const path = `/hot-${name}-${++hotSwaps}.wasm`;
      module.FS.writeFile(path, bytes);
      const p = utf8.encode(path + " ");
      const ptr = module._dui_alloc(p.length);
      module.HEAPU8.set(p, ptr);
      const result = module._dui_hot_swap(app, ptr);
      module._dui_free(ptr, p.length);
      if (result === 0) {
        sendFonts();
        if (useHistory) sendLocation(-1);
        pumpAssets();
      }
      requestFrame();
      return result;
    };
    let hotSwaps = 0;

    pumpAssets();
    requestFrame();
    // Fiddle::on_message: the embedding page talks to the running app with
    // iframe.contentWindow.postMessage({ fiddle: name, data }, '*'); the host's own names stay out.
    if (module._dui_fiddle_message) {
      window.addEventListener("message", (e) => {
        const m = e.data;
        if (!m || typeof m.fiddle !== "string" || m.fiddle === "ready" || m.fiddle === "open") return;
        let json;
        try { json = JSON.stringify(m.data ?? null); } catch { return; }
        const enc = new TextEncoder();
        const [n, j] = [enc.encode(m.fiddle), enc.encode(json)];
        const ptr = module._dui_alloc(n.length + j.length + 1);
        module.HEAPU8.set(n, ptr);
        module.HEAPU8.set(j, ptr + n.length);
        module._dui_fiddle_message(ptr, n.length, ptr + n.length, j.length);
        module._dui_free(ptr, n.length + j.length + 1);
        requestFrame();
      });
    }
    // Images whose load failed load again when the network is back (DrawnUi.Net CanReload).
    if (module._dui_online) {
      window.addEventListener("online", () => {
        module._dui_online(app);
        requestFrame();
      });
    }
    // Fiddle::hold_ready: the page that sends "ready" asks this first and, while it is true,
    // waits for the "drawnui-ready-released" event.
    const isHoldingReady = () => !!(module._dui_fiddle_holding && module._dui_fiddle_holding());
    return { module, app, requestFrame, snapshot, setMaxCanvasPixels, isHoldingReady, ...(module._dui_hot_swap ? { hotSwap } : {}) };
  },
};
