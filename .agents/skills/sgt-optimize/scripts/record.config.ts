/** Diagnostic video for isolated recorder browser flows. Never use its timings as a baseline. */
import fs from "node:fs";
import path from "node:path";
import base from "../../../../screen-record/playwright.config";

const project = path.resolve("screen-record");
const evidence = path.resolve(process.env.LOCALAPPDATA!, "SGT-Development", "cache", "evidence");
const run = fs.realpathSync(process.env.SGT_OPTIMIZE_RUN!);
if (path.dirname(run) !== evidence || !/^opt-recorder-[a-z0-9-]+$/.test(path.basename(run))) {
  throw new Error("Use a new recorder run in the managed evidence directory");
}
const metadata = JSON.parse(fs.readFileSync(path.join(run, "run.json"), "utf8"));
if (metadata.run !== path.basename(run) || metadata.flow !== "recorder") {
  throw new Error("Unexpected run manifest");
}
// Playwright cleans outputDir. Never give it an existing evidence directory.
const outputDir = path.join(run, "video");
// Workers load this module again after the controller reserves the output.
if (process.env.TEST_WORKER_INDEX === undefined) fs.mkdirSync(outputDir);
if (fs.realpathSync(outputDir) !== outputDir) throw new Error("Redirected video directory");
if (!base.webServer || Array.isArray(base.webServer)) throw new Error("Unexpected server configuration");
export default {
  ...base,
  testDir: path.join(project, "tests", "e2e"),
  outputDir,
  workers: 1,
  retries: 0,
  reporter: "list",
  use: { ...base.use, video: { mode: "on", size: { width: 1280, height: 720 } }, trace: "on" },
  webServer: { ...base.webServer, cwd: project, reuseExistingServer: false },
};
