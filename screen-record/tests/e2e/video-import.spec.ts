import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";

const fixture = readFileSync(new URL("./fixtures/synthetic-1280x720.webm", import.meta.url));
const headers = { "Access-Control-Allow-Origin": "*" };

test("imports a two-second video with no MIME type and preserves its stored edit bounds", async ({ page }) => {
  await page.route("**/import-video?*", (route) => route.fulfill({
    headers, json: { path: "fixture.webm", hasAudio: false },
  }));
  await page.route("**/?path=fixture.webm*", (route) => route.fulfill({
    headers, contentType: "video/webm", body: fixture,
  }));
  await page.goto("/?sgtTestHarness=1");
  await page.locator(".recording-media-picker").setInputFiles({
    name: "fixture.webm", mimeType: "", buffer: fixture,
  });
  await expect(page.locator(".header-export-button")).toBeVisible();
  // Playback can read the correct duration independently of a corrupted save.
  const bounds = await page.evaluate(async () => {
    const id = window.__SGT_TEST__!.getEditorState().projectId!;
    return new Promise((resolve, reject) => {
      const db = indexedDB.open("ScreenDemoDB");
      db.onerror = () => reject(db.error);
      db.onsuccess = () => {
        const record = db.result.transaction("projects").objectStore("projects").get(id);
        record.onerror = () => reject(record.error);
        record.onsuccess = () => {
          const { duration, segment } = record.result;
          resolve([duration, segment.trimEnd, segment.trimSegments[0].endTime, segment.speedPoints[1].time]);
        };
        db.result.close();
      };
    });
  });
  expect(bounds).toEqual([2, 2, 2, 2]);
});

test("a failed upload is explained and the picker can be used again", async ({ page }) => {
  await page.route("**/import-video?*", (route) => route.fulfill({
    headers, status: 400, body: "Unsupported container",
  }));
  await page.goto("/?sgtTestHarness=1");
  await page.locator(".recording-media-picker").setInputFiles({
    name: "unreadable.webm", mimeType: "video/webm", buffer: Buffer.from("invalid"),
  });
  await expect(page.getByText("Could not import the video.", { exact: false }).first()).toBeVisible();
  await expect(page.locator(".recording-media-picker")).toBeEnabled();
});
