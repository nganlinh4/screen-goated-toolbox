import { Blob as NodeBlob } from "node:buffer";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { projectManager } from "@/lib/projectManager";
import { invoke } from "@/lib/ipc";
import {
  buildCompositionAssetKey, idbCreateProjectBundle, idbDeleteProjectBundle,
  idbGet, idbPut, openProjectDB, PROJECTS_STORE,
} from "@/lib/projectStorage";
import { canPrune, ProjectRetention } from "@/lib/projectRetention";
import { beginAudioImportWrite, finishAudioImportWrite } from "@/lib/audioImportWriteFence";
import type { Project } from "@/types/video";

vi.mock("@/lib/ipc", () => ({ invoke: vi.fn(async () => undefined) }));

function record(index: number, overrides: Partial<Project> = {}): Project {
  return {
    id: `p${index}`, name: `Project ${index}`, createdAt: index, lastModified: index,
    duration: 1, segment: { trimStart: 0, trimEnd: 1, trimSegments: [] },
    backgroundConfig: { scale: 100, borderRadius: 0, backgroundType: "solid" },
    mousePositions: [], ...overrides,
  } as Project;
}

async function populate(count: number, overrides: (index: number) => Partial<Project> = () => ({})) {
  for (let i = 0; i < count; i++) await idbCreateProjectBundle(record(i, overrides(i)));
}

beforeEach(async () => {
  const db = await openProjectDB();
  await new Promise<void>((resolve, reject) => {
    const tx = db.transaction(Array.from(db.objectStoreNames), "readwrite");
    for (const name of db.objectStoreNames) tx.objectStore(name).clear();
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error);
  });
  projectManager.setActiveProjectId(null);
  await projectManager.applyHostLimit(100);
  vi.mocked(invoke).mockClear();
});

describe("project retention safety", () => {
  it("clears a batch with one reference scan, protecting shared paths and newer projects", async () => {
    await populate(5, index => ({
      rawVideoPath: index < 2 ? "duplicate.mp4" : index === 2 ? "take.mp4" : "kept.mp4",
    }));
    const scan = vi.spyOn(IDBObjectStore.prototype, "getAll");
    try {
      await projectManager.deleteProjects(["p0", "p1", "p2", "p3", "p3"]);
      expect(scan).toHaveBeenCalledTimes(1);
      expect(vi.mocked(invoke).mock.calls).toEqual([
        ["delete_file", { path: "duplicate.mp4" }],
        ["delete_file", { path: "take.mp4" }],
      ]);
    } finally {
      scan.mockRestore();
    }
    expect((await projectManager.getProjects()).map(row => row.id)).toEqual(["p4"]);
  });

  it("still retires only unshared files after a partially blocked batch", async () => {
    await populate(3, index => ({ rawVideoPath: index ? "retained.mp4" : "deleted.mp4" }));
    const fence = beginAudioImportWrite("p2");
    try {
      await expect(projectManager.deleteProjects(["p0", "p1", "p2"])).rejects.toThrow();
      expect(vi.mocked(invoke).mock.calls).toEqual([["delete_file", { path: "deleted.mp4" }]]);
      expect((await projectManager.getProjects()).map(row => row.id)).toEqual(["p2"]);
    } finally {
      finishAudioImportWrite(fence, false);
    }
  });

  it.each(["audioSegments", "narrationSegments"] as const)("keeps the only media in %s until opted in", async (track) => {
    await populate(11, index => index ? {} : {
      composition: { mode: "separate", clips: [], [track]: [{ id: "take", rawAudioPath: "take.wav" }] } as unknown as Project["composition"],
    });
    await projectManager.applyHostLimit(10);
    expect(await projectManager.getProjects()).toHaveLength(11);
    expect(invoke).not.toHaveBeenCalled();
    await projectManager.applyHostLimit(10, true);
    expect(await projectManager.getProjects()).toHaveLength(10);
    expect(vi.mocked(invoke).mock.calls).toEqual([["delete_file", { path: "take.wav" }]]);
  });

  it("protects IndexedDB-only media including previously removed snapshots", async () => {
    const media = new NodeBlob(["recording"]) as unknown as Blob;
    await populate(13, index => index === 0 ? { videoBlob: media } : index === 1 ? {
      composition: { mode: "separate", clips: [], retainedRemovedClips: [
        { role: "snapshot", id: "clip" },
      ] } as unknown as Project["composition"],
    } : {});
    const key = buildCompositionAssetKey("p1", "clip");
    await idbPut("composition_audio", media, key);
    await projectManager.applyHostLimit(10);
    expect(await idbGet("videos", "p0")).not.toBeNull();
    expect(await idbGet("composition_audio", key)).not.toBeNull();
    expect(await idbGet(PROJECTS_STORE, "p2")).toBeNull();
    expect(await projectManager.getProjects()).toHaveLength(12);
    await projectManager.applyHostLimit(10, true);
    expect(await idbGet("videos", "p0")).toBeNull();
    expect(await idbGet("composition_audio", key)).toBeNull();
    expect(await projectManager.getProjects()).toHaveLength(10);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("never replaces an active, opening or importing target with a newer project", async () => {
    await populate(14, index => ({ rawVideoPath: `take-${index}.mp4` }));
    projectManager.setActiveProjectId("p0");
    const release = projectManager.holdProject("p1");
    const fence = beginAudioImportWrite("p2");
    try {
      await projectManager.applyHostLimit(10, true);
      expect((await projectManager.getProjects()).map(row => row.id)).toEqual(
        [...Array.from({ length: 10 }, (_, index) => "p" + (13 - index)), "p2", "p1", "p0"],
      );
      expect(vi.mocked(invoke).mock.calls).toEqual([["delete_file", { path: "take-3.mp4" }]]);
    } finally {
      release();
      finishAudioImportWrite(fence, false);
      projectManager.setActiveProjectId(null);
    }
  });

  it("retains every shared file and removes each unshared path only once", async () => {
    await populate(13, index => index < 2 ? { rawVideoPath: "take.mp4", rawMicAudioPath: "C:/clips/A.wav" }
      : index === 12 ? { rawMicAudioPath: "c:\\clips\\a.wav" } : {});
    await projectManager.applyHostLimit(10, true);
    expect(await projectManager.getProjects()).toHaveLength(10);
    expect(vi.mocked(invoke).mock.calls).toEqual([["delete_file", { path: "take.mp4" }]]);
  });

  it("keeps edits, refuses a stale count and rechecks blob writes in the same transaction", async () => {
    await populate(11);
    const candidate = record(0);
    const attempt = () => idbDeleteProjectBundle(candidate.id, candidate, undefined, undefined,
      tx => canPrune(tx, candidate, { limit: 10, includeRecordings: false }));
    await idbPut(PROJECTS_STORE, record(0, { lastModified: 2 }));
    expect(await attempt()).toBe(false);
    await idbPut(PROJECTS_STORE, candidate);
    await idbPut("audio", new NodeBlob(["audio"]), "p0");
    expect(await attempt()).toBe(false);
    await idbDeleteProjectBundle("p1", record(1));
    expect(await idbDeleteProjectBundle("p0", candidate, undefined, undefined,
      tx => canPrune(tx, candidate, { limit: 10, includeRecordings: true }))).toBe(false);
    expect(await projectManager.getProjects()).toHaveLength(10);
  });

  it("interrupts an in-flight transaction when its project opens or the saved policy changes", async () => {
    const retention = new ProjectRetention();
    retention.update(10, true);
    const original = retention.current;
    for (const invalidate of [() => retention.hold("p0")(), () => retention.update(10, false)]) {
      const removal = retention.removal(original, record(0))!;
      const abort = vi.fn();
      const release = removal.onInvalidated(abort);
      invalidate();
      expect(abort).toHaveBeenCalledOnce();
      expect(removal.allowed()).toBe(false);
      release();
    }
    expect(retention.removal(original, record(0))).toBeNull();
  });

  it("protects recordings from an absent or invalid setting and a superseded cleanup", async () => {
    await populate(11, () => ({ rawVideoPath: "take.mp4" }));
    await projectManager.applyHostLimit(0, true);
    await projectManager.applyHostLimit(10);
    await Promise.all([projectManager.applyHostLimit(10, true), projectManager.applyHostLimit(10, false)]);
    expect(await projectManager.getProjects()).toHaveLength(11);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("applies a saved limit when reopening an already migrated store", async () => {
    await populate(11);
    vi.resetModules();
    vi.stubGlobal("__SR_INITIAL_PROJECT_LIMIT__", 10);
    try {
      const { projectManager: reopened } = await import("@/lib/projectManager");
      expect(await reopened.getProjects()).toHaveLength(10);
      expect(await idbGet(PROJECTS_STORE, "p0")).toBeNull();
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
