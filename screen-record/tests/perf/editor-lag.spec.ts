import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const testDir = path.dirname(fileURLToPath(import.meta.url));
const budgets = JSON.parse(
  fs.readFileSync(path.join(testDir, "budgets.json"), "utf8"),
) as {
  syntheticHuge: {
    loadProjectMs: number;
    dragP95FrameDeltaMs: number;
    wheelFirstVisualMs: number;
    wheelAnchorDriftPx: number;
    wheelP95FrameDeltaMs: number;
    wheelMaxLongTaskMs: number;
    audioPanelSpeedScrubMs: number;
    audioPanelTrimScrubMs: number;
    audioPanelControlP95FrameDeltaMs: number;
    audioPanelControlMaxLongTaskMs: number;
    projectsOpenMs: number;
    projectsOpenMaxLongTaskMs: number;
    maxLongTaskMs: number;
    longTaskCount: number;
    subtitleDomBlocks: number;
    audioDomBlocks: number;
    narrationDomBlocks: number;
    totalTimelineBlocks: number;
  };
};

async function loadHugeFixture(page: import("@playwright/test").Page) {
  const pageErrors: string[] = [];
  page.on("pageerror", (error) => {
    pageErrors.push(error.stack || error.message);
  });
  await page.goto("/?sgtTestHarness=1");
  await expect(page.locator(".app-container")).toBeVisible();

  await page.evaluate(() => window.__SGT_TEST__!.resetPerf());
  await page.evaluate(() => window.__SGT_TEST__!.startAction("load:huge"));
  const loadStart = Date.now();
  const summary = await page.evaluate(() => window.__SGT_TEST__!.loadSyntheticProject("huge"));
  const issueProjectMs = Date.now() - loadStart;
  await page.evaluate(() => window.__SGT_TEST__!.endAction("load:huge"));

  expect(summary).toMatchObject({
    projectId: "synthetic-huge",
    subtitleCount: 10_000,
    narrationCount: 1_000,
    audioCount: 80,
  });
  try {
    await expect(page.locator(".timeline-scroll-viewport")).toBeVisible({ timeout: 20_000 });
  } catch (error) {
    throw new Error(`Timeline did not mount. Page errors:\n${pageErrors.slice(0, 5).join("\n\n")}`, {
      cause: error,
    });
  }

  await expect.poll(() => page.evaluate(() => window.__SGT_TEST__!.getEditorState())).toMatchObject(summary);
  await expect(page.locator(".preview-canvas-element")).toHaveJSProperty("width", 1920);
  return { loadProjectMs: Date.now() - loadStart, issueProjectMs };
}

async function dragLane(page: import("@playwright/test").Page, selector: string, selection: string) {
  const lane = page.locator(selector);
  const { start, end, y } = await lane.evaluate((track) => {
    const box = track.getBoundingClientRect();
    const viewport = track.closest(".timeline-scroll-viewport")!.getBoundingClientRect();
    const left = Math.max(box.left, viewport.left, 0);
    const right = Math.min(box.right, viewport.right, window.innerWidth);
    const y = box.top + box.height / 2;
    const start = left + (right - left) * 0.32;
    const end = left + (right - left) * 0.56;
    if (end - start < 4 || !track.contains(document.elementFromPoint(start, y))) {
      throw new Error("Timeline lane is not reachable at the drag origin");
    }
    return { start, end, y };
  });
  await page.mouse.move(start, y);
  // Ctrl selects a time range for both canvas and DOM-backed tracks.
  await page.keyboard.down("Control");
  try {
    await page.mouse.down();
    for (let i = 1; i <= 80; i += 1) {
      await page.mouse.move(start + (end - start) * i / 80, y + (i % 7));
    }
  } finally {
    await page.mouse.up();
    await page.keyboard.up("Control");
  }
  const result = lane.locator(selection);
  await expect(result).toBeVisible();
  const bounds = await result.evaluate((range) => {
    const { left, right } = range.getBoundingClientRect();
    return { left, right };
  });
  expect(Math.abs(bounds.left - start)).toBeLessThanOrEqual(2);
  expect(Math.abs(bounds.right - end)).toBeLessThanOrEqual(2);
  return { start, end, ...bounds };
}

// Timing runs have no video or trace overhead. Capture those separately.
test.use({ video: "off", trace: "off" });
test.afterEach(async ({ page }) => {
  expect((await page.pageErrors()).map((error) => error.message)).toEqual([]);
});

async function finishProbe(page: import("@playwright/test").Page, details: Record<string, unknown>) {
  const { frames, perf } = await page.evaluate(() => {
    const harness = window.__SGT_TEST__;
    if (!harness) throw new Error("Editor probe is missing");
    return { frames: harness.stopPerfProbe(), perf: harness.getPerfSnapshot() };
  });
  const worstTaskMs = Math.max(0, ...perf.longTasks.map((task) => task.duration));
  const metrics = {
    ...details, frames, worstTaskMs, longTasks: perf.longTasks.length,
    renderCounters: perf.renderCounters,
    actions: perf.events.filter((event) => event.duration !== undefined),
  };
  fs.writeFileSync(test.info().outputPath("metrics.json"), JSON.stringify(metrics, null, 2));
  expect(frames.sampleCount).toBeGreaterThan(0);
  expect(frames.p95FrameDeltaMs).toBeGreaterThan(0);
  return { frames, perf, worstTaskMs };
}

async function getDomStats(page: import("@playwright/test").Page) {
  return page.evaluate(() => window.__SGT_TEST__!.getDomStats());
}

async function getTimelineCanvasWidth(page: import("@playwright/test").Page) {
  return page.evaluate(() => {
    const canvas = document.querySelector<HTMLElement>(".timeline-canvas");
    return canvas?.getBoundingClientRect().width ?? 0;
  });
}

async function getPlayheadViewportX(page: import("@playwright/test").Page) {
  return page.evaluate(() => {
    const viewport = document.querySelector<HTMLElement>(".timeline-scroll-viewport");
    const playhead = document.querySelector<HTMLElement>(".playhead");
    if (!viewport || !playhead) return null;
    return playhead.getBoundingClientRect().left - viewport.getBoundingClientRect().left;
  });
}

async function getWheelAnchorTime(page: import("@playwright/test").Page, xRatio = 0.55) {
  return page.evaluate((ratio) => {
    const viewport = document.querySelector<HTMLElement>(".timeline-scroll-viewport");
    const canvas = document.querySelector<HTMLElement>(".timeline-canvas");
    const duration = window.__SGT_TEST__!.getEditorState().duration ?? 0;
    if (!viewport || !canvas || duration <= 0) return 0;

    const bleedPx = 16;
    const rect = viewport.getBoundingClientRect();
    const visibleWidth = Math.max(viewport.clientWidth - bleedPx * 2, 1);
    const pointerContentX = Math.max(
      0,
      Math.min(visibleWidth, rect.width * ratio - bleedPx),
    );
    const contentWidth = Math.max(canvas.getBoundingClientRect().width, 1);
    return Math.max(
      0,
      Math.min(duration, ((viewport.scrollLeft + pointerContentX) / contentWidth) * duration),
    );
  }, xRatio);
}

async function dispatchWheelZoomAndMeasure(page: import("@playwright/test").Page, xRatio = 0.55) {
  return page.evaluate(async (ratio) => {
    const viewport = document.querySelector<HTMLElement>(".timeline-scroll-viewport");
    const canvas = document.querySelector<HTMLElement>(".timeline-canvas");
    const playhead = document.querySelector<HTMLElement>(".playhead");
    if (!viewport || !canvas || !playhead) {
      return { firstVisualMs: Number.POSITIVE_INFINITY, width: 0, playheadX: null };
    }

    const rect = viewport.getBoundingClientRect();
    const start = performance.now();
    viewport.dispatchEvent(
      new WheelEvent("wheel", {
        bubbles: true,
        cancelable: true,
        clientX: rect.left + rect.width * ratio,
        clientY: rect.top + rect.height * 0.5,
        deltaY: -180,
      }),
    );
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

    return {
      firstVisualMs: performance.now() - start,
      width: canvas.getBoundingClientRect().width,
      playheadX: playhead.getBoundingClientRect().left - viewport.getBoundingClientRect().left,
    };
  }, xRatio);
}

async function wheelZoom(page: import("@playwright/test").Page) {
  const box = await page.locator(".timeline-scroll-viewport").boundingBox();
  expect(box).toBeTruthy();
  if (!box) return;
  await page.mouse.move(box.x + box.width * 0.55, box.y + box.height * 0.5);
  for (let i = 0; i < 12; i += 1) {
    await page.mouse.wheel(0, -180);
  }
}

async function openProjectsAndMeasure(
  page: import("@playwright/test").Page,
  timeoutMs: number,
) {
  return page.evaluate(async (timeout) => {
    const button = document.querySelector<HTMLElement>(".projects-button");
    if (!button) return Number.POSITIVE_INFINITY;
    const start = performance.now();
    button.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    while (performance.now() - start <= timeout) {
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
      const view = document.querySelector<HTMLElement>(".projects-view");
      if (view && view.offsetParent !== null) {
        return performance.now() - start;
      }
    }
    return Number.POSITIVE_INFINITY;
  }, timeoutMs);
}

async function scrubRangeAndMeasure(
  page: import("@playwright/test").Page,
  selector: string,
  values: number[],
) {
  return page.evaluate(
    async ({ selector: rangeSelector, values: nextValues }) => {
      const slider = document.querySelector<HTMLInputElement>(rangeSelector);
      const valueSetter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      if (!slider || !valueSetter) throw new Error(`Missing slider ${rangeSelector}`);
      slider.focus({ preventScroll: true });
      const startedAt = performance.now();
      for (const value of nextValues) {
        valueSetter.call(slider, String(value));
        slider.dispatchEvent(new Event("input", { bubbles: true, cancelable: true }));
        await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
      }
      const releasedAt = performance.now();
      slider.blur();
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
      const nextFrame = performance.now();
      return { elapsedMs: nextFrame - startedAt, releaseMs: nextFrame - releasedAt };
    },
    { selector, values },
  );
}

test("synthetic huge editor wheel zoom responds on the next frame", async ({ page }) => {
  await loadHugeFixture(page);
  const initialDom = await getDomStats(page);
  expect(initialDom.totalTimelineBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.totalTimelineBlocks);

  const initialWidth = await getTimelineCanvasWidth(page);
  const box = await page.locator(".timeline-scroll-viewport").boundingBox();
  expect(box).toBeTruthy();
  if (!box) return;
  const anchorTime = await getWheelAnchorTime(page, 0.55);
  await page.evaluate((time) => window.__SGT_TEST__!.setCurrentTime(time), anchorTime);
  await page.waitForTimeout(50);
  const playheadBeforeWheel = await getPlayheadViewportX(page);
  expect(playheadBeforeWheel).not.toBeNull();

  await page.evaluate(() => window.__SGT_TEST__!.startPerfProbe());
  const firstWheel = await dispatchWheelZoomAndMeasure(page, 0.55);
  expect(firstWheel.width).toBeGreaterThan(initialWidth * 1.01);
  const firstVisualMs = firstWheel.firstVisualMs;
  const playheadAfterFirstWheel = firstWheel.playheadX;
  expect(playheadAfterFirstWheel).not.toBeNull();

  await page.mouse.move(box.x + box.width * 0.55, box.y + box.height * 0.5);
  for (let i = 0; i < 11; i += 1) {
    await page.mouse.wheel(0, -180);
  }
  await page.waitForTimeout(300);
  const finalDom = await getDomStats(page);
  const playheadAfterWheelSettled = await getPlayheadViewportX(page);

  const { frames, worstTaskMs } = await finishProbe(page, {
    firstVisualMs, playheadBeforeWheel, playheadAfterFirstWheel, playheadAfterWheelSettled, initialDom, finalDom,
  });
  expect(playheadAfterWheelSettled).not.toBeNull();
  expect(firstVisualMs).toBeLessThanOrEqual(budgets.syntheticHuge.wheelFirstVisualMs);
  expect(Math.abs((playheadAfterFirstWheel ?? 0) - (playheadBeforeWheel ?? 0))).toBeLessThanOrEqual(
    budgets.syntheticHuge.wheelAnchorDriftPx,
  );
  expect(Math.abs((playheadAfterWheelSettled ?? 0) - (playheadAfterFirstWheel ?? 0))).toBeLessThanOrEqual(
    budgets.syntheticHuge.wheelAnchorDriftPx,
  );
  expect(frames.p95FrameDeltaMs).toBeLessThanOrEqual(budgets.syntheticHuge.wheelP95FrameDeltaMs);
  expect(worstTaskMs).toBeLessThanOrEqual(
    budgets.syntheticHuge.wheelMaxLongTaskMs,
  );
  expect(finalDom.totalTimelineBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.totalTimelineBlocks);
});

test("synthetic huge audio panel speed and trim scrubs stay responsive", async ({ page }) => {
  await loadHugeFixture(page);
  await wheelZoom(page);
  const clips = page.locator(".audio-track-segment");
  const clip = clips.nth(Math.floor(await clips.count() / 2));
  const audioId = await clip.getAttribute("data-audio-segment-id");
  expect(audioId).toBeTruthy();
  await clip.click();
  const selected = page.locator('.audio-track-segment[data-selected="true"]');
  const clipWidth = async () => {
    await expect(selected).toHaveAttribute("data-audio-segment-id", audioId!);
    return selected.evaluate((node) => parseFloat((node as HTMLElement).style.width));
  };
  await expect(page.locator(".audio-panel-single-editor")).toBeVisible();

  await page.evaluate(() => window.__SGT_TEST__!.startPerfProbe());

  const originalWidth = await clipWidth();
  await page.evaluate(() => window.__SGT_TEST__!.startAction("scrub:audio-speed"));
  const { elapsedMs: speedMs, releaseMs: speedReleaseMs } = await scrubRangeAndMeasure(
    page,
    ".audio-panel-speed-slider",
    Array.from({ length: 40 }, (_, index) => 1 + index * 0.025),
  );
  await page.evaluate(() => window.__SGT_TEST__!.endAction("scrub:audio-speed"));

  const speedWidth = await clipWidth();
  await page.evaluate(() => window.__SGT_TEST__!.startAction("scrub:audio-trim"));
  const { elapsedMs: trimMs, releaseMs: trimReleaseMs } = await scrubRangeAndMeasure(
    page,
    ".audio-panel-trim-start-slider",
    Array.from({ length: 40 }, (_, index) => index * 0.015),
  );
  await page.evaluate(() => window.__SGT_TEST__!.endAction("scrub:audio-trim"));

  await page.waitForTimeout(120);

  const trimWidth = await clipWidth();
  const { frames, worstTaskMs } = await finishProbe(page, {
    speedMs, trimMs, speedReleaseMs, trimReleaseMs, originalWidth, speedWidth, trimWidth,
  });
  const state = await page.evaluate(() => window.__SGT_TEST__!.getEditorState());
  expect(state.duration).toBeGreaterThanOrEqual(600);
  expect(state).toMatchObject({ audioCount: 80, narrationCount: 1000, subtitleCount: 10_000 });
  expect(trimWidth).toBeGreaterThan(0);
  expect(speedWidth).toBeLessThan(originalWidth);
  expect(trimWidth).toBeLessThan(speedWidth);
  expect(speedMs).toBeLessThanOrEqual(budgets.syntheticHuge.audioPanelSpeedScrubMs);
  expect(trimMs).toBeLessThanOrEqual(budgets.syntheticHuge.audioPanelTrimScrubMs);
  expect(frames.p95FrameDeltaMs).toBeLessThanOrEqual(
    budgets.syntheticHuge.audioPanelControlP95FrameDeltaMs,
  );
  expect(worstTaskMs).toBeLessThanOrEqual(
    budgets.syntheticHuge.audioPanelControlMaxLongTaskMs,
  );
});

test("synthetic huge editor fixture stays within attributed lag budget", async ({ page }) => {
  const { loadProjectMs, issueProjectMs } = await loadHugeFixture(page);

  const initialDom = await getDomStats(page);
  expect(initialDom.subtitleBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.subtitleDomBlocks);
  expect(initialDom.audioBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.audioDomBlocks);
  expect(initialDom.narrationBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.narrationDomBlocks);
  expect(initialDom.totalTimelineBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.totalTimelineBlocks);

  await page.evaluate(() => window.__SGT_TEST__!.startPerfProbe());

  await page.evaluate(() => window.__SGT_TEST__!.startAction("wheel-zoom"));
  await wheelZoom(page);
  await page.evaluate(() => window.__SGT_TEST__!.endAction("wheel-zoom"));

  await page.evaluate(() => window.__SGT_TEST__!.startAction("drag:subtitle"));
  const subtitle = await dragLane(page, ".subtitle-track", ".subtitle-selected-range");
  await page.evaluate(() => window.__SGT_TEST__!.endAction("drag:subtitle"));

  await page.evaluate(() => window.__SGT_TEST__!.startAction("drag:audio"));
  const audio = await dragLane(page, ".audio-track", ".audio-track-selected-range");
  await page.evaluate(() => window.__SGT_TEST__!.endAction("drag:audio"));
  await expect(page.locator(".subtitle-selected-range")).toHaveCount(0);

  await page.evaluate(() => window.__SGT_TEST__!.startAction("drag:narration"));
  const narration = await dragLane(page, ".narration-track", ".narration-track-selected-range");
  await page.evaluate(() => window.__SGT_TEST__!.endAction("drag:narration"));
  await expect(page.locator(".audio-track-selected-range")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.locator(".narration-track-selected-range")).toHaveCount(0);

  await page.waitForTimeout(300);
  const finalDom = await getDomStats(page);

  const { frames, perf, worstTaskMs } = await finishProbe(page, {
    loadProjectMs, issueProjectMs, initialDom, finalDom, subtitle, audio, narration,
  });
  expect(loadProjectMs).toBeLessThanOrEqual(budgets.syntheticHuge.loadProjectMs);
  expect(perf.events.some((entry) => entry.label === "drag:subtitle" && typeof entry.duration === "number")).toBe(true);
  expect(perf.renderCounters?.SubtitleTrack ?? 0).toBeGreaterThan(0);
  expect(frames.p95FrameDeltaMs).toBeLessThanOrEqual(budgets.syntheticHuge.dragP95FrameDeltaMs);
  expect(worstTaskMs).toBeLessThanOrEqual(
    budgets.syntheticHuge.maxLongTaskMs,
  );
  expect(perf.longTasks.length).toBeLessThanOrEqual(budgets.syntheticHuge.longTaskCount);
  expect(finalDom.totalTimelineBlocks).toBeLessThanOrEqual(budgets.syntheticHuge.totalTimelineBlocks);
});

test("synthetic huge editor opens Projects without blocking the UI", async ({ page }) => {
  await loadHugeFixture(page);
  await page.evaluate(() => window.__SGT_TEST__!.startPerfProbe());

  const openMs = await openProjectsAndMeasure(page, budgets.syntheticHuge.projectsOpenMs);
  await expect(page.locator(".projects-view")).toBeVisible({
    timeout: budgets.syntheticHuge.projectsOpenMs,
  });

  await page.waitForTimeout(120);

  const { worstTaskMs } = await finishProbe(page, { openMs });
  expect(openMs).toBeLessThanOrEqual(budgets.syntheticHuge.projectsOpenMs);
  expect(worstTaskMs).toBeLessThanOrEqual(
    budgets.syntheticHuge.projectsOpenMaxLongTaskMs,
  );
});
