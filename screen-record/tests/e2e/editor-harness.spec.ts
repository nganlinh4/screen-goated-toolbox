import { expect, test } from "@playwright/test";

test("loads the editor with mocked native IPC and synthetic fixture support", async ({ page }) => {
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".app-container")).toBeVisible();

  const summary = await page.evaluate(() => window.__SGT_TEST__?.loadSyntheticProject("small"));
  expect(summary).toMatchObject({
    projectId: "synthetic-small",
    subtitleCount: 12,
    narrationCount: 4,
    audioCount: 2,
  });

  await expect.poll(() => page.evaluate(() => window.__SGT_TEST__?.getEditorState())).toMatchObject(summary!);
  const preview = page.locator(".preview-canvas-element");
  await expect(preview).toBeVisible();
  await expect.poll(() => preview.evaluate((canvas: HTMLCanvasElement) => ({
    width: canvas.width, height: canvas.height,
    alpha: canvas.getContext("2d")?.getImageData(0, 0, 1, 1).data[3],
  }))).toEqual({ width: 1920, height: 1080, alpha: 255 });
});

test("keeps imported audio track label actions hidden until label hover", async ({ page }) => {
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".app-container")).toBeVisible();
  await page.evaluate(() => window.__SGT_TEST__?.loadSyntheticProject("small"));

  const label = page.locator(".timeline-label-imported-audio");
  const download = page.locator(".timeline-label-imported-audio .timeline-label-audio-download");
  const add = page.locator(".timeline-label-imported-audio-add");

  await expect(label).toBeVisible();
  await expect(download).toBeAttached();
  await expect(add).toBeAttached();
  await expect(download).toHaveCSS("opacity", "0");
  await expect(add).toHaveCSS("opacity", "0");

  await label.hover();
  await expect(download).toHaveCSS("opacity", "1");
  await expect(add).toHaveCSS("opacity", "1");
});

test("keeps the Device Audio delay popover open across its transparent hover bridge", async ({ page }) => {
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".app-container")).toBeVisible();
  await page.evaluate(() => window.__SGT_TEST__?.loadSyntheticProject("small"));

  const label = page.locator(".timeline-label-device-audio");
  const bridge = label.locator(".timeline-label-track-delay-hover-bridge");
  const popover = label.locator(".timeline-label-device-audio-delay-popover");

  await expect(label).toBeVisible();
  await expect(bridge).toBeAttached();
  await expect(popover).toHaveCSS("opacity", "0");
  await expect(bridge).toHaveCSS("pointer-events", "none");

  await label.hover();
  await expect(popover).toHaveCSS("opacity", "1");
  await expect(bridge).toHaveCSS("pointer-events", "auto");

  const bridgeBox = await bridge.boundingBox();
  const popoverBox = await popover.boundingBox();
  expect(bridgeBox).not.toBeNull();
  expect(popoverBox).not.toBeNull();
  if (!bridgeBox || !popoverBox) return;

  await page.mouse.move(
    bridgeBox.x + bridgeBox.width - 3,
    bridgeBox.y + 4,
    { steps: 8 },
  );
  await expect(popover).toHaveCSS("opacity", "1");

  await page.mouse.move(popoverBox.x + 8, popoverBox.y + 8, { steps: 8 });
  await expect(popover).toHaveCSS("opacity", "1");
});

test("exports every composition clip with text, subtitle, and webcam staging", async ({ page }) => {
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".app-container")).toBeVisible();
  await page.evaluate(() => window.__SGT_TEST__?.loadSyntheticProjectWithOptions({
    profile: "small",
    clipCount: 2,
    subtitleCount: 2,
    narrationCount: 1,
    audioCount: 1,
    durationSec: 2,
  }));

  await page.evaluate(() => window.__SGT_TEST__?.startExport());
  const exportCalls = await page.evaluate(() => (
    (window as Window & {
      __SGT_TEST_IPC_CALLS__?: Array<{ cmd: string; args?: Record<string, unknown> }>;
    }).__SGT_TEST_IPC_CALLS__ ?? []
  ).filter((call) => [
    "stage_export_data",
    "start_composition_export_server",
    "clear_export_staging",
  ].includes(call.cmd)));

  const request = exportCalls.find((call) => call.cmd === "start_composition_export_server");
  const clips = request?.args?.clips as Array<{
    clipId: string;
    segment: { textSegments?: unknown[]; subtitleSegments?: unknown[] };
    webcamVideoPath: string;
  }>;
  expect(clips).toHaveLength(2);
  expect(clips.map((clip) => clip.clipId)).toEqual(["root", "clip-1"]);
  for (const clip of clips) {
    expect(clip.segment.textSegments).toHaveLength(1);
    expect(clip.segment.subtitleSegments).toHaveLength(2);
    expect(clip.webcamVideoPath).toContain("synthetic-webcam");
  }

  const stagedJobIds = new Set(exportCalls
    .filter((call) => call.cmd === "stage_export_data")
    .map((call) => call.args?.jobId));
  expect(stagedJobIds).toEqual(new Set(["root", "clip-1"]));
  expect(exportCalls.filter((call) => call.cmd === "clear_export_staging")).toHaveLength(2);
});
