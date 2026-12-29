import { expect, test } from "@playwright/test";

test("the host controls retention and projects can be deleted directly", async ({ page }, testInfo) => {
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".app-container")).toBeVisible();
  const dialogs: string[] = [];
  page.on("dialog", async dialog => {
    dialogs.push(dialog.message());
    await dialog.dismiss();
  });
  await page.evaluate(async () => {
    const source = "/src/lib/projectStorage.ts";
    const { idbCreateProjectBundle } = await import(source);
    const now = Date.now();
    for (let i = 0; i < 12; i++) {
      await idbCreateProjectBundle({
        id: "entry-" + i, name: "Project " + (i + 1), createdAt: now + i, lastModified: now + i,
        mousePositions: [], duration: 30, videoBlob: i === 0 ? new Blob(["media"]) : undefined,
      });
    }
    window.postMessage({ type: "sr-set-settings", projectLimit: 10 }, "*");
  });
  await page.locator(".projects-button").click();
  const view = page.locator(".projects-view");
  const count = view.locator(".projects-count");
  await expect(count).toHaveText("11");
  await expect(view.locator('[data-project-id="entry-0"]')).toBeVisible();
  await expect(view.locator('[data-project-id="entry-1"]')).toHaveCount(0);
  await expect(view.locator('input[type="range"], [role="slider"]')).toHaveCount(0);
  await page.evaluate(() => {
    window.postMessage({ type: "sr-set-settings", projectLimit: 10, includeRecordedProjects: true }, "*");
  });
  await expect(count).toHaveText("10");
  await expect(view.locator('[data-project-id="entry-0"]')).toHaveCount(0);
  for (const [lang, theme, width] of [
    ["en", "light", 1080], ["vi", "dark", 780], ["ko", "light", 740],
  ] as const) {
    await page.setViewportSize({ width, height: 600 });
    await page.evaluate(([lang, theme]) => {
      window.postMessage({ type: "sr-set-settings", lang, theme }, "*");
    }, [lang, theme]);
    await expect(page.locator("html")).toHaveAttribute("lang", lang);
    const clear = view.locator(".projects-clear-btn");
    await expect(clear).toBeInViewport({ ratio: 1 });
    await expect(view.locator(".projects-window-actions")).toBeInViewport({ ratio: 1 });
    await expect(view.locator(".projects-header")).toHaveJSProperty("scrollLeft", 0);
    await expect.poll(() => view.locator(".projects-header").evaluate(e => e.scrollWidth - e.clientWidth)).toBe(0);
    await view.screenshot({ path: testInfo.outputPath("projects-" + lang + ".png"), animations: "disabled" });
  }
  await view.locator(".project-card").first().hover();
  await view.locator(".project-delete-btn").first().click();
  await expect(count).toHaveText("9");
  await view.locator(".projects-clear-btn").click();
  await expect(view.locator(".projects-empty-state")).toBeVisible();
  await expect(count).toHaveText("0");
  await expect(view.locator(".projects-clear-btn")).toHaveCount(0);
  expect(dialogs).toEqual([]);
});
