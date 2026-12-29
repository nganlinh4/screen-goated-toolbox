const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { chromium } = require("../../screen-record/node_modules/playwright");

for (const [app, tool, labels] of [
  ["image_to_svg", "svg", ["Delete all SVG files", "모든 SVG 파일 삭제", "Xóa tất cả tệp SVG"]],
  ["three_d_generator", "3d", ["Delete all projects", "모든 프로젝트 삭제", "Xóa tất cả dự án"]],
]) {
  test(app + " deletes saved results once per click and reconciles a partial failure", async () => {
    const fixture = path.resolve(__dirname, "../../parity-fixtures", tool === "3d" ? "image-to-3d" : "image-to-svg", "state-contract.json");
    const contract = JSON.parse(fs.readFileSync(fixture, "utf8"));
    assert.equal(contract.history.deleteAllRequiresConfirmation, false);
    const bundled = path.resolve(__dirname, "../../src/overlay", app, "dist");
    const browser = await chromium.launch({ headless: true });
    try {
      for (const [index, language] of ["en", "ko", "vi"].entries()) {
        const page = await browser.newPage({ viewport: { width: 880, height: 540 } });
        const errors = [];
        page.setDefaultTimeout(6000);
        page.on("pageerror", error => errors.push(error.message));
        await page.route("**/*", route => {
          const url = new URL(route.request().url());
          if (url.hostname !== "ui.invalid" ||
              !["/", "/assets/index.js", "/assets/index.css"].includes(url.pathname)) {
            return route.abort();
          }
          return route.fulfill({ path: path.join(bundled, url.pathname === "/" ? "index.html" : url.pathname) });
        });
        await page.addInitScript(({ tool, language, theme }) => {
          window.__SGT_CONTEXT__ = { language, theme };
          let entries = [1, 2].map(i => ({
            id: String(i), tool, sourcePath: "source-" + i + ".png",
            outputName: "item-" + i, outputPath: "result-" + i + (tool === "3d" ? ".glb" : ".svg"),
            createdAtMs: i,
          }));
          window.deletions = 0;
          window.invoke = async command => {
            if (command === "history_results") return entries;
            if (command === "image_asset_url" || command === "svg_asset_url") return { url: "" };
            if (command === "read_asset" || command === "model_asset_url") throw new Error("No preview");
            if (command === "job_statuses") return [];
            if (command === "default_output_dir") return "";
            if (command === "recovery_pending") return false;
            if (command === "delete_all_history_results") {
              window.deletions++;
              if (window.deletions === 1) {
                await new Promise(resolve => { window.releaseDeletion = resolve; });
                entries = entries.slice(1);
                throw new Error("Result is in use");
              }
              entries = [];
            }
          };
        }, { tool, language, theme: index === 1 ? "dark" : "light" });
        await page.goto("https://ui.invalid/");
        const clear = page.locator("#deleteAllHistory");
        await clear.waitFor({ state: "visible" });
        assert.equal((await clear.innerText()).trim(), labels[index]);
        assert.equal(await page.locator(".queue-item").count(), 2);
        if (process.env.SGT_STORAGE_CAPTURES) {
          await page.locator(".queue-rail").screenshot({
            path: path.join(process.env.SGT_STORAGE_CAPTURES, tool + "-" + language + ".png"),
          });
        }
        const layout = await clear.evaluate(button => {
          const box = button.getBoundingClientRect();
          const rail = button.closest(".queue-rail").getBoundingClientRect();
          const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
          return {
            inside: box.left >= rail.left && box.right <= rail.right && box.bottom <= rail.bottom,
            clipped: button.scrollWidth > button.clientWidth, reachable: button.contains(hit),
            target: hit?.className, bottom: box.bottom, right: box.right,
          };
        });
        assert(layout.inside && !layout.clipped && layout.reachable, JSON.stringify(layout));
        await clear.click();
        assert.equal(await clear.isDisabled(), true);
        await clear.evaluate(button => button.click());
        assert.equal(await page.evaluate(() => window.deletions), 1);
        assert.equal(await page.locator('[role="alertdialog"]').count(), 0);
        await page.evaluate(() => window.releaseDeletion());
        await page.waitForFunction(() => document.querySelectorAll(".queue-item").length === 1);
        await clear.click();
        await clear.waitFor({ state: "hidden" });
        assert.equal(await page.locator(".queue-item").count(), 0);
        assert.equal(await page.evaluate(() => window.deletions), 2);
        assert.deepEqual(errors, []);
        await page.close();
      }
    } finally {
      await browser.close();
    }
  });
}
