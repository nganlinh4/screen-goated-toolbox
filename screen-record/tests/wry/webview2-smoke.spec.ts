import { expect, test, chromium, type BrowserContext, type Page } from "@playwright/test";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { wryScratchParent } from "./scratch";

const repoRoot = path.resolve(process.cwd(), "..");
const cdpPort = Number(process.env.SGT_WEBVIEW2_CDP_PORT ?? "9333");
const cdpUrl = process.env.SGT_WEBVIEW2_CDP_URL ?? `http://127.0.0.1:${cdpPort}`;
let launchedApp: ChildProcess | null = null;
let launchError: string | null = null;
let isolatedStateRoot: string | null = null;
let ownedParent: string | null = null;

const coldFirstUseTimeoutMs = 240_000;

test.setTimeout(coldFirstUseTimeoutMs + 60_000);

async function waitForCdpEndpoint(url: string, timeoutMs: number) {
  const deadline = Date.now() + timeoutMs;
  let lastError: unknown = null;
  while (Date.now() < deadline) {
    if (launchedApp && (launchedApp.exitCode !== null || launchedApp.signalCode)) {
      throw new Error("The recorder host exited before WebView2 became ready");
    }
    try {
      const response = await fetch(`${url}/json/version`);
      if (response.ok) return;
      lastError = new Error(`CDP version status ${response.status}`);
    } catch (error) {
      lastError = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  throw lastError instanceof Error ? lastError : new Error(`Timed out waiting for ${url}`);
}

async function findScreenRecordPage(context: BrowserContext, timeoutMs: number): Promise<Page | null> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    for (const page of context.pages()) {
      const title = await page.title().catch(() => "");
      if (title.includes("SGT Record") || page.url().startsWith("screenrecord://")) {
        return page;
      }
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  return null;
}

async function ensureDebugAppLaunched() {
  if (process.env.SGT_WEBVIEW2_CDP_URL) {
    await waitForCdpEndpoint(cdpUrl, coldFirstUseTimeoutMs);
    return;
  }

  const metadata = JSON.parse(execFileSync(
    "cargo",
    ["metadata", "--locked", "--no-deps", "--format-version", "1"],
    { cwd: repoRoot, encoding: "utf8", windowsHide: true },
  )) as { target_directory: string };
  const exePath = path.join(
    metadata.target_directory,
    process.env.CARGO_BUILD_TARGET ?? "",
    "debug",
    "screen-goated-toolbox.exe",
  );
  if (!fs.existsSync(exePath)) {
    launchError = `Missing ${exePath}. Run cargo build from the repository root first.`;
    return;
  }

  isolatedStateRoot = process.env.SGT_RUNTIME_STATE_ROOT || null;
  if (!isolatedStateRoot) {
    const parent = wryScratchParent(os.tmpdir());
    fs.mkdirSync(parent, { recursive: true });
    ownedParent = fs.realpathSync(parent);
    isolatedStateRoot = fs.mkdtempSync(path.join(ownedParent, `sgt-wry-smoke-${cdpPort}-`));
  }
  const webviewDataDir =
    process.env.SGT_SCREEN_RECORD_WEBVIEW2_DATA_DIR ||
    path.join(isolatedStateRoot, "wry-smoke-webview2", String(cdpPort));

  launchedApp = spawn(
    exePath,
    [
      "--screen-record-wry-smoke",
      "--screen-record-webview2-debug-port",
      String(cdpPort),
    ],
    {
      cwd: repoRoot,
      detached: true,
      env: {
        ...process.env,
        SGT_RUNTIME_STATE_ROOT: isolatedStateRoot,
        SGT_SCREEN_RECORD_WEBVIEW2_DATA_DIR: webviewDataDir,
      },
      stdio: "ignore",
    },
  );
  launchedApp.unref();
  await waitForCdpEndpoint(cdpUrl, coldFirstUseTimeoutMs);
}

test.beforeAll(async () => {
  // Playwright assigns setup hooks a separate timeout from the test itself.
  test.setTimeout(coldFirstUseTimeoutMs + 60_000);
  try {
    await ensureDebugAppLaunched();
  } catch (error) {
    launchError = error instanceof Error ? error.message : String(error);
  }
});

test.afterAll(async () => {
  if (launchedApp?.pid) {
    try {
      process.kill(-launchedApp.pid);
    } catch {
      try {
        launchedApp.kill();
      } catch {
        // Best effort cleanup; externally supplied CDP sessions are not owned here.
      }
    }
  }
  if (isolatedStateRoot && ownedParent) {
    const scratch = isolatedStateRoot;
    const parent = ownedParent;
    // WebView2 and the worker can still be flushing files after host exit.
    // Wait for their handles to close before removing our disposable profile.
    await expect(async () => {
      if (!fs.existsSync(scratch)) return;
      expect(path.dirname(fs.realpathSync(scratch))).toBe(parent);
      expect(fs.lstatSync(scratch).isSymbolicLink()).toBe(false);
      await fs.promises.rm(scratch, { recursive: true, force: true });
    }).toPass({ timeout: 20_000, intervals: [250, 500, 1000] });
  }
});

test("connects to the real Wry WebView2 shell over CDP", async () => {
  if (launchError) throw new Error(launchError);
  const browser = await chromium.connectOverCDP(cdpUrl);
  try {
    const context = browser.contexts()[0];
    expect(context, "WebView2 browser context should be available").toBeTruthy();
    const page = await findScreenRecordPage(context!, 15_000);
    expect(page, "WebView2 page should be available").toBeTruthy();
    await expect(page!.locator(".app-container")).toBeVisible();
    if (launchedApp && !process.env.SGT_RUNTIME_STATE_ROOT && !process.env.SGT_SCREEN_RECORD_WEBVIEW2_DATA_DIR) {
      const settings = page!.locator(".pre-record-trigger");
      await expect(page!.locator(".recording-shortcut-hint")).toBeVisible();
      await expect(page!.locator(".header-record-button, .start-recording-button, #panel-tab-camera")).toHaveCount(0);
      await settings.click();
      const capture = page!.locator(".recording-webcam-row input");
      await capture.uncheck();
      await page!.keyboard.press("Escape");
      await settings.click();
      await expect(capture).not.toBeChecked();
      const menu = page!.locator(".pre-record-settings");
      await expect(menu.getByRole("checkbox")).toHaveCount(3);
      await expect(menu.locator("details, input[type=range], .camera-panel-controls")).toHaveCount(0);
      await page!.keyboard.press("Escape");
      const clip = path.resolve("tests/e2e/fixtures/synthetic-1280x720.webm");
      await page!.locator(".recording-media-picker").setInputFiles(clip);
      await expect(page!.locator(".header-export-button")).toBeVisible({ timeout: 30_000 });
      await expect(page!.locator(".timeline-scroll-viewport")).toBeVisible();
      await page!.locator(".header-export-button").click();
      await expect(page!.locator(".export-confirm-btn")).toBeInViewport({ ratio: 1 });
      await page!.keyboard.press("Escape");
      await expect(page!.locator(".export-confirm-btn")).toHaveCount(0);
      await page!.locator(".projects-button").click();
      const projects = page!.locator(".projects-view");
      await expect(projects.locator(".projects-count")).toHaveText("1");
      await expect(projects.locator('[role="slider"], input[type="range"]')).toHaveCount(0);
      await expect(page!.locator(".projects-restore-clone")).toHaveCount(0);
      const thumbnail = projects.locator(".project-thumbnail img");
      await expect(thumbnail).toHaveCSS("opacity", "1");
      await expect.poll(() =>
        thumbnail.evaluate((image) => image instanceof HTMLImageElement && image.naturalWidth > 0),
      ).toBe(true);
      await projects.screenshot({ path: test.info().outputPath("projects.png"), animations: "disabled" });
      // Only the test-created profile can contain the synthetic import.
      expect(ownedParent).toBeTruthy();
      await projects.locator(".projects-clear-btn").click();
      await expect(projects.locator(".projects-empty-state")).toBeVisible();
      await expect(projects.locator(".projects-count")).toHaveText("0");
      await expect(projects.locator(".projects-clear-btn")).toHaveCount(0);
      expect(fs.existsSync(clip)).toBe(true);
    }
    await expect.poll(() => page!.evaluate(() => Boolean((window as { isWry?: boolean }).isWry))).toBe(true);
    await expect.poll(() => page!.evaluate(async () => {
      const faces = await document.fonts.load("400 16px 'Google Sans Flex'");
      return faces.some((face) =>
        face.family.replaceAll("'", "") === "Google Sans Flex" && face.status === "loaded"
      );
    })).toBe(true);
  } finally {
    await browser.close();
  }
});
