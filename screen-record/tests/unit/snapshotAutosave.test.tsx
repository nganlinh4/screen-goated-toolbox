import "fake-indexeddb/auto";
import { renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useProjectPersistence } from "@/hooks/useProjectPersistence";
import { DEFAULT_BACKGROUND_CONFIG as backgroundConfig } from "@/lib/appUtils";
import { DEFAULT_WEBCAM_CONFIG as webcamConfig } from "@/lib/webcam";
import { idbCreateProjectBundle, idbGet, PROJECTS_STORE } from "@/lib/projectStorage";
import { projectManager } from "@/lib/projectManager";
import type { Project, ProjectComposition, VideoSegment } from "@/types/video";

vi.mock("@/lib/ipc", () => ({ invoke: vi.fn(async () => null), logToHost: vi.fn() }));

it("saves snapshot edits without deleting root media or duplicating managed video and audio", async () => {
  const id = "snapshot-autosave";
  const segment = { trimStart: 0, trimEnd: 5, zoomKeyframes: [], textSegments: [] } as VideoSegment;
  const common = { duration: 5, segment, backgroundConfig, webcamConfig, mousePositions: [] };
  const composition = {
    mode: "separate", selectedClipId: "clip", focusedClipId: "clip",
    clips: [
      { ...common, id: "root", role: "root", name: "Original" },
      { ...common, id: "clip", role: "snapshot", name: "Snapshot", rawVideoPath: "snapshot.mp4" },
    ],
  } as ProjectComposition;
  const media = new Blob(["original"]);
  const project = { ...common, id, name: id, createdAt: 1, lastModified: 1, composition,
    videoBlob: media, micAudioBlob: media, webcamBlob: media } as Project;
  await idbCreateProjectBundle(project);
  const stores = ["videos", "mic_audio", "webcam_videos"];
  for (const store of stores) expect(await idbGet(store, id)).toBeTruthy();
  projectManager.setActiveProjectId(id);
  const fetchMedia = vi.fn(async () => new Response("clip"));
  vi.stubGlobal("fetch", fetchMedia);
  try {
    const { result } = renderHook(() => useProjectPersistence({
      ...common, currentProjectId: id, currentProjectIdRef: { current: id }, projects: { refreshProjectEntry: vi.fn() },
      currentVideo: "media:clip", currentAudio: "media:clip", currentMicAudio: null, currentWebcamVideo: null,
      loadedClipId: "clip", currentProjectData: project, currentProjectDataRef: { current: project },
      segment: { ...segment, trimStart: 1 }, composition, generateThumbnail: () => undefined,
      currentRecordingMode: "withoutCursor", currentRawVideoPath: "snapshot.mp4",
      currentRawMicAudioPath: "", currentRawWebcamVideoPath: "", canvasRef: { current: null },
      isProjectTransitionRef: { current: false }, isSwitchingCompositionClipRef: { current: false },
      loadClipAssets: async () => null, commitPersistedComposition: vi.fn(),
    }));
    await result.current.persistCurrentProjectNow({ includeMedia: true, throwOnError: true, refreshList: false });
    const saved = await idbGet<Project>(PROJECTS_STORE, id);
    expect(saved?.composition?.clips[1].segment.trimStart).toBe(1);
    for (const store of stores) {
      expect.soft(await idbGet(store, id), store).toBeTruthy();
    }
    expect(fetchMedia).not.toHaveBeenCalled();
  } finally {
    projectManager.setActiveProjectId(null);
    vi.unstubAllGlobals();
  }
});
