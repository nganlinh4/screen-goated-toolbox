import { describe, expect, it, vi } from "vitest";
import { loadClipMediaIntoEditorCore, type LoadClipMediaCoreParams } from "@/hooks/useClipMediaCache/helpers";
import { DEFAULT_BACKGROUND_CONFIG } from "@/lib/appUtils";
import { getCanvasBaseDimensions } from "@/lib/exportEstimator";
import { DEFAULT_WEBCAM_CONFIG } from "@/lib/webcam";
import type { VideoController } from "@/lib/videoController";
import type {
  BackgroundConfig,
  Project,
  ProjectComposition,
  ProjectCompositionClip,
  VideoSegment,
} from "@/types/video";

vi.mock("@/lib/videoRenderer", () => ({ videoRenderer: { drawFrame: vi.fn() } }));
vi.mock("@/lib/mediaServer", () => ({ writeBlobToTempMediaFile: vi.fn() }));

function clip(id: string, trimEnd: number): ProjectCompositionClip {
  return {
    id,
    role: id === "a" ? "root" : "snapshot",
    name: id,
    duration: 20,
    segment: { trimStart: 0, trimEnd } as VideoSegment,
    backgroundConfig: { ...DEFAULT_BACKGROUND_CONFIG, canvasMode: "auto", borderRadius: 40 },
    mousePositions: [],
    rawVideoPath: `${id}.mp4`,
  };
}

// Clip "a" (1920x1080) is the auto-canvas source; clip "b" is 2560x1440.
const composition: ProjectComposition = {
  mode: "separate",
  selectedClipId: "b",
  focusedClipId: "b",
  globalCanvasConfig: { canvasMode: "auto", canvasWidth: 1920, canvasHeight: 1080, autoSourceClipId: "a" },
  clips: [clip("a", 10), clip("b", 8)],
};

function loadParams(overrides: Partial<LoadClipMediaCoreParams>): LoadClipMediaCoreParams {
  const target = composition.clips[1];
  const controller = {
    duration: 20,
    loadVideo: vi.fn(async () => undefined),
    loadDeviceAudio: vi.fn(async () => undefined),
    loadMicAudio: vi.fn(async () => undefined),
    loadWebcamVideo: vi.fn(async () => undefined),
  } as unknown as VideoController;
  return {
    projectId: "project",
    clip: target,
    project: { id: "project", composition } as Project,
    nextComposition: composition,
    clipPreviewDuration: 20,
    clipThumbnailPlaceholder: null,
    isLatestRequest: () => true,
    resolveCurrentClip: () => target,
    clipUrlCacheRef: { current: new Map() },
    currentVideo: null,
    currentAudio: null,
    currentMicAudio: null,
    currentWebcamVideo: null,
    webcamVideoRef: { current: null },
    videoControllerRef: { current: controller },
    invalidateThumbnails: vi.fn(),
    loadClipAssets: vi.fn(async () => null),
    getClipMediaUrls: vi.fn(async () => ({
      videoUrl: "media://b.mp4", audioUrl: null, micAudioUrl: null, webcamVideoUrl: null,
    })),
    drawPreloadedClipFrame: vi.fn(),
    preferPreloadedFrame: true,
    deferThumbnailsMs: 0,
    setCurrentVideo: vi.fn(),
    setCurrentAudio: vi.fn(),
    setCurrentMicAudio: vi.fn(),
    setCurrentWebcamVideo: vi.fn(),
    setPreviewDuration: vi.fn(),
    installSegment: vi.fn(),
    setThumbnails: vi.fn(),
    applyLoadedBackgroundConfig: vi.fn(),
    setWebcamConfig: vi.fn(),
    setMousePositions: vi.fn(),
    setCurrentRecordingMode: vi.fn(),
    handleProjectRawVideoPathChange: vi.fn(),
    setCurrentRawMicAudioPath: vi.fn(),
    setCurrentRawWebcamVideoPath: vi.fn(),
    setLoadedClipId: vi.fn(),
    generateThumbnailsForSource: vi.fn(async () => undefined),
    ...overrides,
  };
}

describe("clip media load", () => {
  it("installs the clip's segment through the history-free setter", async () => {
    const params = loadParams({});
    await loadClipMediaIntoEditorCore(params);
    expect(params.installSegment).toHaveBeenCalledWith(composition.clips[1].segment);
    expect(params.setWebcamConfig).toHaveBeenCalledWith(DEFAULT_WEBCAM_CONFIG);
    expect(params.handleProjectRawVideoPathChange).toHaveBeenCalledWith("b.mp4");
    expect(params.setLoadedClipId).toHaveBeenCalledWith("b");
  });

  it("previews a non-source clip on the shared canvas that export scales from", async () => {
    const params = loadParams({});
    await loadClipMediaIntoEditorCore(params);
    const applied = vi.mocked(params.applyLoadedBackgroundConfig).mock.calls[0][0] as BackgroundConfig;
    expect(applied).toMatchObject({ canvasMode: "custom", canvasWidth: 1920, canvasHeight: 1080, borderRadius: 40 });
    expect(getCanvasBaseDimensions(2560, 1440, null, applied)).toEqual({ baseW: 1920, baseH: 1080 });
    const preloaded = vi.mocked(params.drawPreloadedClipFrame).mock.calls[0][1];
    expect(preloaded).toMatchObject({ canvasMode: "custom", canvasWidth: 1920, canvasHeight: 1080 });
  });
});
