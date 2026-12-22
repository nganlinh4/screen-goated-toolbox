import { expect, test } from "@playwright/test";
import { syntheticVideoUrl } from "./fixtures/synthetic-video";

test("keeps the preview, last track and export controls usable at minimum size", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 500 });
  await page.goto("/?sgtTestHarness=1");
  await page.locator(".app-container").waitFor();
  await page.evaluate(() => window.__SGT_TEST__?.loadSyntheticProject("small"));
  const url = await syntheticVideoUrl(page, "1280x720");
  await page.evaluate((source) => window.__SGT_TEST__?.setCurrentVideoSource(source), url);
  const preview = page.locator(".video-preview-container");
  await expect(page.locator(".header-export-button")).toBeVisible();
  expect((await preview.boundingBox())!.height).toBeGreaterThan(130);
  const timeline = page.locator(".timeline-container");
  await timeline.hover();
  await page.mouse.wheel(0, 600);
  await expect(page.locator(".timeline-ruler")).toBeInViewport({ ratio: 0.9 });
  await page.locator(".header-export-button").click();
  await expect(page.locator(".export-confirm-btn")).toBeInViewport({ ratio: 1 });
  await page.locator(".export-dialog-body").evaluate((body) => { body.scrollTop = body.scrollHeight; });
  await expect(page.locator(".export-confirm-btn")).toBeInViewport({ ratio: 1 });
});

test("uses one pre-recording menu and starts and stops only through the recorder hotkey", async ({ page }) => {
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".recording-shortcut-hint")).toContainText("Set a hotkey");
  await expect(page.locator(".timeline-container, #panel-tab-camera, .header-record-button, .start-recording-button")).toHaveCount(0);
  const settings = page.getByRole("button", { name: "Pre-recording settings" });
  await settings.click();
  const capture = page.getByRole("checkbox", { name: "Record webcam" });
  await expect(capture).toBeChecked();
  await capture.press("Space");
  await page.locator(".recording-mic-row input").check();
  await page.locator(".recording-mode-options button").last().click();
  const menu = page.locator(".pre-record-settings");
  await expect(menu.getByRole("checkbox")).toHaveCount(3);
  await expect(menu.locator("details, input[type=range], .camera-panel-controls")).toHaveCount(0);
  await page.reload();
  await settings.click();
  await expect(capture).not.toBeChecked();
  await expect(page.locator(".recording-mic-row input")).toBeChecked();
  await expect(page.locator(".recording-mode-options button").last()).toHaveAttribute("aria-pressed", "true");
  await expect(menu.getByRole("checkbox")).toHaveCount(3);
  await expect(menu.getByRole("checkbox", { name: "Mirror" })).toHaveCount(0);
  await page.evaluate(() => {
    const host = window as Window & { invoke: (command: string, args?: unknown) => Promise<unknown> };
    const invoke = host.invoke;
    host.invoke = async (command, args) => {
      if (command === "start_recording") {
        sessionStorage.setItem("start", JSON.stringify(args));
        return null;
      }
      if (command === "stop_recording") {
        sessionStorage.setItem("stop", "1");
        throw new Error("Unavailable test recording");
      }
      return invoke(command, args);
    };
  });
  const toggle = () => page.evaluate(() => window.dispatchEvent(new Event("toggle-recording")));
  await toggle();
  await expect(page.locator(".recording-state")).toBeVisible();
  await expect(page.locator(".pre-record-settings, .header-record-button")).toHaveCount(0);
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("start")!))).toMatchObject({
    webcamEnabled: false, micEnabled: true, targetType: "monitor", includeCursor: true,
  });
  await toggle();
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem("stop"))).toBe("1");
  await expect(page.locator(".recording-retry-button")).toBeVisible();
});

test("webcam appearance is edited in the clip editor only", async ({ page }) => {
  await page.goto("/?sgtTestHarness=1");
  await page.locator(".app-container").waitFor();
  await page.evaluate(() => window.__SGT_TEST__?.loadSyntheticProject("small"));
  await page.locator("#panel-tab-camera").click();
  const editor = page.locator(".camera-panel");
  await editor.getByRole("button", { name: "Top left" }).click();
  await editor.getByRole("checkbox", { name: "Mirror" }).check();
  await page.locator(".pre-record-trigger").click();
  const menu = page.locator(".pre-record-settings");
  await expect(menu.getByRole("checkbox", { name: "Record webcam" })).toBeChecked();
  await expect(menu.locator("details, input[type=range], .camera-panel-controls")).toHaveCount(0);
  await menu.getByRole("checkbox", { name: "Record webcam" }).uncheck();
  await page.keyboard.press("Escape");
  await expect(editor.getByRole("checkbox", { name: "Mirror" })).toBeChecked();
  await expect(editor.getByRole("button", { name: "Top left" })).toHaveAttribute("aria-pressed", "true");
});

test("input controls stay reachable at compact window sizes in both themes", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 500 });
  await page.goto("/?sgtTestHarness=1");
  for (const [theme, lang] of [["dark", "en"], ["light", "vi"], ["dark", "ko"]]) {
    await page.evaluate(([theme, lang]) => {
      window.postMessage({ type: "sr-set-settings", theme, lang }, "*");
    }, [theme, lang]);
    await expect(page.locator("html")).toHaveAttribute("lang", lang);
    const settings = page.locator(".pre-record-trigger");
    await expect(settings).toBeInViewport({ ratio: 1 });
    if (lang === "vi") await expect(settings).toHaveText("Cài đặt trước quay");
    await settings.press("Enter");
    await expect(page.locator(".pre-record-settings input[type=checkbox]")).toHaveCount(3);
    for (const selector of [".window-btn-close", ".capture-source-options", ".recording-mode-options",
      ".recording-device-row", ".recording-webcam-row", ".recording-mic-row"]) {
      const control = page.locator(selector);
      await control.scrollIntoViewIfNeeded();
      await expect(control).toBeInViewport({ ratio: 0.95 });
    }
    await page.keyboard.press("Escape");
    await expect(settings).toBeFocused();
  }
});
