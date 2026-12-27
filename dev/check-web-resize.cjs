// Run with Playwright and Chromium installed: node dev/check-web-resize.cjs
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");

(async () => {
  const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL, ignoreDefaultArgs: ["--hide-scrollbars"] });
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.setContent(`<!doctype html><style>
      body { margin:0 }
      main { position:relative; width:1024px; height:960px; padding:8px; box-sizing:border-box }
      canvas { display:block; width:100%; height:100% }
    </style><main><canvas></canvas></main>`);
    await page.addScriptTag({ path: path.resolve(__dirname, "../drawnui/web/drawnui_host.js") });
    const sizes = await page.evaluate(async () => {
      const box = document.querySelector("main");
      const canvas = document.querySelector("canvas");
      const noop = () => 0;
      // Exercise real host layout without needing a wasm build.
      await DrawnUi.start({ canvas, history:false, imageWorker:false, create: () => ({
        HEAPU8: new Uint8Array(1024 * 960 * 4),
        _dui_create: () => 1, _dui_accelerated: noop, _dui_attach: noop, _dui_history: noop,
        _dui_window_focus: noop, _dui_system_theme: noop, _dui_fullscreen: noop,
        _dui_safe_insets: noop, _dui_resize: noop, _dui_frame: noop, _dui_pixels: noop,
        _dui_poll_image: noop, _dui_poll_request: noop, _dui_poll_output: noop, _dui_wake: () => -1,
      }) });
      const overlay = box.querySelector(".drawnui-a11y-overlay");
      const settle = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      await settle();
      box.style.width = "961px";
      box.style.height = "929px";
      // Inspect layout before ResizeObserver can correct stale pixel dimensions.
      const shrink = [box.scrollWidth, box.scrollHeight];
      const aligned = () => [overlay.offsetLeft, overlay.offsetTop, overlay.clientWidth, overlay.clientHeight];
      await settle();
      const fitted = aligned();
      canvas.style.width = "980px";
      await settle();
      return { shrink, fitted, oversized: aligned() };
    });
    assert.deepEqual(errors, []);
    assert.deepEqual(sizes.shrink, [961, 929]);
    assert.deepEqual(sizes.fitted, [8, 8, 945, 913]);
    assert.deepEqual(sizes.oversized, [8, 8, 980, 913]);
  } finally {
    await browser.close();
  }
})();
