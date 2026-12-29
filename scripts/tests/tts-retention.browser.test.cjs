const { test } = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("../../screen-record/node_modules/playwright");

const bundled = path.resolve(__dirname, "../../src/overlay/tts_playground/dist");

// Check the delivered bundle at the minimum window size. DOM-only tests
// cannot detect a button hidden behind the player's export controls.
test("clip removal and export controls have separate hit targets during playback", async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    for (const [uiLanguage, theme, recent, clearRecent] of [
      ["en", "light", "Recent clips", "Clear All"],
      ["vi", "dark", "Clip gần đây", "Dọn tất cả"],
      ["ko", "light", "최근 클립", "모두 삭제"],
    ]) {
      const page = await browser.newPage({ viewport: { width: 820, height: 540 } });
      page.setDefaultTimeout(5000);
      const errors = [];
      page.on("pageerror", error => errors.push(error.message));
      await page.route("**/*", route => {
        const url = new URL(route.request().url());
        if (url.hostname !== "ui.invalid" ||
            !["/", "/assets/index.js", "/assets/index.css"].includes(url.pathname)) {
          return route.abort();
        }
        return route.fulfill({ path: path.join(bundled, url.pathname === "/" ? "index.html" : url.pathname) });
      });
      await page.addInitScript(state => {
        const current = {
          id: "0", durationSec: 12, text: "Clip", voiceLabel: "Voice", createdLabel: "12:30", sampleRate: 24000,
        };
        window.calls = [];
        window.invoke = async (cmd, args) => { window.calls.push([cmd, args]); };
        window.__TTS_INITIAL_STATE__ = {
          ...state,
          player: {
            current, isPlaying: true, positionSec: 6,
            recent: Array.from({ length: 10 }, (_, i) => ({ ...current, id: String(i) })),
          },
        };
      }, { theme, uiLanguage, strings: { recent, clearRecent } });
      await page.goto("https://ui.invalid/");
      const clear = page.getByRole("button", { name: clearRecent, exact: true });
      await clear.waitFor();
      assert.equal(await page.locator(".tts-recent input[type=range]").count(), 0);
      const occluded = await page.evaluate(() => {
        const buttons = document.querySelectorAll(".tts-recent-controls button, .tts-exports button");
        return [...buttons].filter(button => {
          const { x, y, width, height } = button.getBoundingClientRect();
          return !button.contains(document.elementFromPoint(x + width / 2, y + height / 2));
        }).map(button => button.className);
      });
      assert.deepEqual(occluded, [], uiLanguage);
      assert.ok(await page.locator(".tts-recent-list").evaluate(el => el.clientHeight >= 30));
      assert.deepEqual(await page.evaluate(() => window.calls), []);
      if (process.env.SGT_STORAGE_CAPTURES) {
        await page.screenshot({ path: path.join(process.env.SGT_STORAGE_CAPTURES, "clips-" + uiLanguage + ".png") });
      }
      await clear.click();
      assert.deepEqual(await page.evaluate(() => window.calls), [["clear_recent", {}]]);
      assert.equal(await page.getByRole("dialog").count(), 0);
      assert.deepEqual(errors, []);
      await page.close();
    }
  } finally {
    await browser.close();
  }
});
