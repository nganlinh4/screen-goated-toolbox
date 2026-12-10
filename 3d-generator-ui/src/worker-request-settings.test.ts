import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { generationSettings } from "./generation-mode.ts";
import { frozenGenerationSettings } from "./recovery-settings.ts";

type TopologyCase = {
  mode: "quality" | "fast";
  autoSegment: boolean;
  topology: string | null;
  expected: "triangle" | "quad" | null;
};

const fixture = JSON.parse(readFileSync(
  new URL("../../parity-fixtures/image-to-3d/worker-request-settings.json", import.meta.url),
  "utf8",
)) as {
  topologyCases: TopologyCase[];
  segmentationLevels: string[];
  legacySegmentationLevel: string;
  invalidSegmentationLevel: string;
};

const base = { polycount: 5_000, outputDir: "C:\\Creation Library" };

function frozen(overrides: Record<string, unknown>) {
  return frozenGenerationSettings({ ...base, ...overrides } as Parameters<typeof frozenGenerationSettings>[0]);
}

test("worker request topology resolves or fails closed like the shared fixture", () => {
  for (const row of fixture.topologyCases) {
    const settings = frozen({ generationMode: row.mode, autoSegment: row.autoSegment, topology: row.topology });
    const observed = settings
      ? generationSettings(settings.generationMode, settings.polycount, settings.autoSegment, settings.topology).topology
      : null;
    assert.equal(observed, row.expected, JSON.stringify(row));
  }
});

test("worker request separation levels survive recovery and invalid levels fail closed", () => {
  const settings = { generationMode: "quality", autoSegment: true };
  for (const level of fixture.segmentationLevels) {
    assert.equal(frozen({ ...settings, segmentationLevel: level })?.segmentationLevel, level);
  }
  assert.equal(frozen(settings)?.segmentationLevel, fixture.legacySegmentationLevel);
  assert.equal(frozen({ ...settings, segmentationLevel: fixture.invalidSegmentationLevel }), undefined);
});
