const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { chromium } = require("../../screen-record/node_modules/playwright");

// Where the page is built. The app gets a copy, which a fresh checkout does not have.
const bundled = path.resolve(__dirname, "../../translation-gummy-ui/dist");
function stringsFor(language) {
  const dir = path.resolve(__dirname, "../../src/gui/locale", language);
  const source = fs.readFileSync(path.join(dir, "translation_gummy.rs"), "utf8");
  const get = key => source.match(new RegExp('translation_gummy_' + key + ': "([^"]*)"'))?.[1];
  return {
    title: get("title"), firstProfile: get("first_profile"), secondProfile: get("second_profile"),
    languageLabel: get("language_label"), accentLabel: get("accent_label"), toneLabel: get("tone_label"),
    hotkeyLabel: get("hotkey_label"), setHotkey: get("hotkey_set"), clearHotkey: get("hotkey_clear"),
    apply: get("apply"), start: get("start"), stop: get("stop"), transcriptTitle: get("transcript_title"),
    inputChip: get("input_chip"), outputChip: get("output_chip"), noTranscript: get("no_transcript_yet"),
    clearAll: fs.readFileSync(path.join(dir, "workspace.rs"), "utf8").match(/clear_all_history_btn: "([^"]+)"/)[1],
    guide: "", guideOk: "", chatHistory: "", currentModel: "", currentVoice: "", deleteItem: "",
  };
}

test("transcripts show their count and clear directly in a compact window", async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    for (const language of ["en", "ko", "vi"]) {
      const page = await browser.newPage({ viewport: { width: 480, height: 340 } });
      const errors = [];
      page.setDefaultTimeout(5000);
      page.on("pageerror", error => errors.push(error.message));
      await page.route("**/*", route => {
        const url = new URL(route.request().url());
        if (url.hostname !== "ui.invalid" ||
            !["/", "/assets/index.js", "/assets/index.css"].includes(url.pathname)) {
          return route.abort();
        }
        return route.fulfill({ path: path.join(bundled, url.pathname === "/" ? "index.html" : url.pathname) });
      });
      const strings = stringsFor(language);
      await page.addInitScript(({ strings, darkMode }) => {
        window.calls = [];
        window.__TG_INITIAL_STATE__ = {
          strings, darkMode, statusLabel: "", connectionState: "stopped", isRunning: false, dirty: false,
          guideSeen: true, audioLevel: 0, canToggle: true, canApply: true, hotkeys: [],
          volumePercent: 100, volumeRestorePercent: 100, ttsModel: "", ttsVoice: "",
          draft: { first: { language: "English", accent: "", tone: "" }, second: { language: "Korean", accent: "", tone: "" } },
          transcripts: [
            { id: 1, role: "input", isFinal: true, text: "Hello", lang: "en" },
            { id: 2, role: "output", isFinal: true, text: "안녕하세요", lang: "ko" },
          ],
        };
        window.invoke = async cmd => {
          window.calls.push(cmd);
          if (cmd === "clear_transcripts") window.__TG_SET_STATE({ ...window.__TG_INITIAL_STATE__, transcripts: [] });
        };
      }, { strings, darkMode: language === "ko" });
      await page.goto("https://ui.invalid/");
      const clear = page.getByRole("button", { name: strings.clearAll, exact: true });
      await clear.waitFor();
      assert.equal(await page.locator(".transcript-card input[type=range]").count(), 0);
      const title = page.locator("#transcriptTitle");
      assert.equal(await title.innerText(), strings.transcriptTitle + " · 2");
      if (process.env.SGT_STORAGE_CAPTURES) {
        await page.screenshot({
          path: path.join(process.env.SGT_STORAGE_CAPTURES, "transcripts-" + language + ".png"),
          animations: "disabled",
        });
      }
      await clear.click();
      assert.deepEqual(await page.evaluate(() => window.calls), ["clear_transcripts"]);
      assert.equal(await title.innerText(), strings.transcriptTitle + " · 0");
      assert.equal(await clear.isDisabled(), true);
      assert.deepEqual(errors, []);
      await page.close();
    }
  } finally {
    await browser.close();
  }
});
