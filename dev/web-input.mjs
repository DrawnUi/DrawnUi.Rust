// Browser check of text input (examples/webinput), in Chromium and WebKit:
//   node dev/web-input.mjs <url of the built webinput page>
// Text goes in with insertText, as an input method sends it: it arrives only through the text input
// (Latin keys would also reach the engine from the overlay).
// Needs the `playwright` (or `playwright-core`) package where node finds it (NODE_PATH) and its browsers installed.
// 1. Tab to the field, Enter opens it, typed text arrives.
// 2. Enter on a button that focuses the field from code, typed text arrives.
// 3. Enter on a button that shows a hidden field and focuses it in the same key event.
// 4. A click into the field, typed text arrives, Tab leaves it for "After".
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const load = (name) => { try { return require(name); } catch { return null; } };
const { chromium, webkit } = load("playwright") ?? require("playwright-core");

const url = process.argv[2];
if (!url) throw new Error("usage: node dev/web-input.mjs <url>");

const typed = (page) => page.evaluate(() => [...document.querySelectorAll('[role="text"]')].map((e) => e.getAttribute("aria-label") || e.textContent).find((t) => t.startsWith("typed:")) ?? "");
const active = (page) =>
  page.evaluate(() => {
    const a = document.activeElement;
    return a ? `${a.tagName}${a.dataset.drawnuiTextInput !== undefined ? "[text-input]" : ""} ${a.getAttribute("aria-label") ?? ""}` : "none";
  });
const until = async (page, f, ms = 3000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await f()) return true;
    await page.waitForTimeout(50);
  }
  return false;
};

let failed = 0;
const check = (name, ok, detail) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok ? "" : `: ${detail}`}`);
  if (!ok) failed++;
};

for (const [kind, type] of [["chromium", chromium], ["webkit", webkit]]) {
  const browser = await type.launch();
  const page = await (await browser.newContext({ viewport: { width: 600, height: 500 } })).newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));

  // 1. Keyboard: Tab to the field, Enter, type.
  await page.goto(url);
  await until(page, async () => (await page.locator('[aria-label="Before"]').count()) > 0, 15000);
  await page.locator('[aria-label="Before"]').focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(300);
  const focusAfterEnter = await active(page);
  await page.keyboard.insertText("hello");
  check(`${kind}: Enter, then typing`, await until(page, async () => (await typed(page)) === "typed:hello"), `${await typed(page)}, focus ${focusAfterEnter}`);

  // 2. Keyboard: Enter on "Edit", which focuses the field from code, type.
  await page.goto(url);
  await until(page, async () => (await page.locator('[aria-label="Edit"]').count()) > 0, 15000);
  await page.locator('[aria-label="Edit"]').focus();
  await page.keyboard.press("Enter");
  await page.waitForTimeout(300);
  const focusAfterEdit = await active(page);
  await page.keyboard.insertText("world");
  check(`${kind}: Enter on a button that focuses the field, then typing`, await until(page, async () => (await typed(page)) === "typed:world"), `${await typed(page)}, focus ${focusAfterEdit}`);

  // 3. Keyboard: Enter on "Open panel", which shows a hidden field and focuses it, type.
  await page.goto(url);
  await until(page, async () => (await page.locator('[aria-label="Open panel"]').count()) > 0, 15000);
  await page.locator('[aria-label="Open panel"]').focus();
  await page.keyboard.press("Enter");
  await page.waitForTimeout(300);
  const focusAfterPanel = await active(page);
  await page.keyboard.insertText("panel");
  check(`${kind}: Enter shows a hidden field and focuses it, then typing`, await until(page, async () => (await typed(page)) === "typed:panel"), `${await typed(page)}, focus ${focusAfterPanel}`);

  // 4. Mouse: click into the field, type, Tab out.
  await page.goto(url);
  await until(page, async () => (await page.locator('[aria-label="Name"]').count()) > 0, 15000);
  const box = await page.locator('[aria-label="Name"]').boundingBox();
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.waitForTimeout(300);
  await page.keyboard.insertText("abc");
  check(`${kind}: click, then typing`, await until(page, async () => (await typed(page)) === "typed:abc"), await typed(page));
  await page.keyboard.press("Tab");
  check(`${kind}: Tab leaves the field`, await until(page, async () => (await active(page)).endsWith("After")), await active(page));

  check(`${kind}: no page errors`, errors.length === 0, errors.join("; "));
  await browser.close();
}
process.exit(failed ? 1 : 0);
