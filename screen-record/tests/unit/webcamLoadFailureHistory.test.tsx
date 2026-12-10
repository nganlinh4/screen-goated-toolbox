import { act, renderHook } from "@testing-library/react";
import { useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { keepRuntimeMediaState } from "@/hooks/appHistorySnapshot";
import { useAppHistoryState } from "@/hooks/useAppHistoryState";
import { useClipMediaCache } from "@/hooks/useClipMediaCache";
import { DEFAULT_BACKGROUND_CONFIG } from "@/lib/appUtils";
import { DEFAULT_WEBCAM_CONFIG } from "@/lib/webcam";
import type { VideoController } from "@/lib/videoController";
import type { EditorHistorySnapshot } from "@/hooks/useEditorHistory";
import type { Project, ProjectCompositionClip, VideoSegment } from "@/types/video";

vi.mock("@/lib/videoRenderer", () => ({ videoRenderer: { drawFrame: vi.fn() } }));
vi.mock("@/lib/mediaServer", () => ({
  getMediaServerUrl: vi.fn(),
  writeBlobToTempMediaFile: vi.fn(),
}));

// Contract: a webcam file that fails to load turns the webcam track off as a
// fact about the media, not as an edit. It records no undo step, so undo can
// never re-enable a webcam whose file is missing.

const initialSegment = { trimStart: 0, trimEnd: 10, webcamAvailable: true } as VideoSegment;
const noop = () => {};

function useEditorWithWebcam(webcamElement: HTMLVideoElement) {
  const [segment, rawSetSegment] = useState<VideoSegment | null>(initialSegment);
  const [currentWebcamVideo, setCurrentWebcamVideo] = useState<string | null>("blob:webcam");
  const segmentRef = useRef<VideoSegment | null>(segment);
  const project = useRef<Project | null>({
    id: "project", name: "Project", createdAt: 1, lastModified: 1, duration: 10,
    segment: initialSegment, backgroundConfig: DEFAULT_BACKGROUND_CONFIG,
    webcamConfig: DEFAULT_WEBCAM_CONFIG, mousePositions: [],
  });
  const webcamVideoRef = useRef<HTMLVideoElement | null>(webcamElement);
  const videoControllerRef = useRef<VideoController | undefined>(undefined);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const history = useAppHistoryState({
    backgroundConfig: DEFAULT_BACKGROUND_CONFIG, backgroundConfigRef: { current: DEFAULT_BACKGROUND_CONFIG },
    webcamConfig: DEFAULT_WEBCAM_CONFIG, webcamConfigRef: { current: DEFAULT_WEBCAM_CONFIG },
    composition: null, currentProjectDataRef: project, currentRawMicAudioPath: "", currentRawVideoPath: "",
    currentRawWebcamVideoPath: "webcam.mp4", currentRecordingMode: "withoutCursor", duration: 10,
    handleProjectRawVideoPathChange: noop, isPlaying: false, isPlayingRef: { current: false },
    isProjectTransitionRef: { current: false }, pendingSilentSegmentRef: { current: null },
    pendingSilentSegmentTimerRef: { current: null }, rawSetBackgroundConfig: noop, rawSetComposition: noop,
    rawSetCurrentRawMicAudioPath: noop, rawSetCurrentRawVideoPath: noop,
    rawSetCurrentRawWebcamVideoPath: noop, rawSetCurrentRecordingMode: noop,
    rawSetSegment, rawSetWebcamConfig: noop, segment, segmentRef,
    setBackgroundConfigState: noop, setCurrentProjectData: noop,
    setLastRawSavedPath: noop, setPreviewDuration: noop,
  });
  useClipMediaCache({
    composition: null, currentProjectData: project.current, currentProjectDataRef: project,
    currentVideo: null, currentAudio: null, currentMicAudio: null, currentWebcamVideo,
    setCurrentVideo: noop, setCurrentAudio: noop, setCurrentMicAudio: noop, setCurrentWebcamVideo,
    setPreviewDuration: noop, setThumbnails: noop, generateThumbnailsForSource: async () => {},
    invalidateThumbnails: noop, setSegmentSilently: history.setSegmentSilently,
    installSegment: history.installSegment, videoControllerRef, webcamVideoRef,
    canvasRef, tempCanvasRef: canvasRef, applyLoadedBackgroundConfig: noop, setWebcamConfig: noop,
    setMousePositions: noop, setCurrentRecordingMode: noop, handleProjectRawVideoPathChange: noop,
    setCurrentRawMicAudioPath: noop, setCurrentRawWebcamVideoPath: noop, currentProjectId: "project",
  });
  return { currentWebcamVideo, history, project, segment };
}

describe("webcam load failure", () => {
  it("turns the webcam off without recording an undo step", () => {
    const webcam = document.createElement("video");
    const { result } = renderHook(() => useEditorWithWebcam(webcam));

    act(() => { webcam.dispatchEvent(new Event("error")); });

    expect(result.current.currentWebcamVideo).toBeNull();
    expect(result.current.segment?.webcamAvailable).toBe(false);
    expect(result.current.project.current?.segment.webcamAvailable).toBe(false);
    expect(result.current.history.canUndo).toBe(false);
    act(() => result.current.history.undo());
    expect(result.current.segment?.webcamAvailable).toBe(false);
  });

  it("keeps the webcam off when a later edit is undone", () => {
    const webcam = document.createElement("video");
    const { result } = renderHook(() => useEditorWithWebcam(webcam));

    act(() => { webcam.dispatchEvent(new Event("error")); });
    act(() => result.current.history.setSegment((prev) => prev && { ...prev, trimEnd: 8 }));
    expect(result.current.history.canUndo).toBe(true);

    act(() => result.current.history.undo());
    expect(result.current.segment?.trimEnd).toBe(10);
    expect(result.current.segment?.webcamAvailable).toBe(false);
    expect(result.current.history.canUndo).toBe(false);
  });

  it("keeps the webcam off when undo or redo crosses the failure", () => {
    const webcam = document.createElement("video");
    const { result } = renderHook(() => useEditorWithWebcam(webcam));

    act(() => result.current.history.setSegment((prev) => prev && { ...prev, trimEnd: 8 }));
    act(() => { webcam.dispatchEvent(new Event("error")); });
    act(() => result.current.history.undo());
    expect(result.current.segment?.trimEnd).toBe(10);
    expect(result.current.segment?.webcamAvailable).toBe(false);
    expect(result.current.project.current?.segment.webcamAvailable).toBe(false);

    act(() => result.current.history.redo());
    expect(result.current.segment?.trimEnd).toBe(8);
    expect(result.current.segment?.webcamAvailable).toBe(false);
  });
});

describe("keepRuntimeMediaState", () => {
  const clip = (id: string, webcamPath: string, webcamAvailable: boolean): ProjectCompositionClip => ({
    id, role: id === "a" ? "root" : "snapshot", name: id, duration: 10,
    segment: { ...initialSegment, webcamAvailable }, backgroundConfig: DEFAULT_BACKGROUND_CONFIG,
    mousePositions: [], rawWebcamVideoPath: webcamPath,
  });
  const snapshot = (
    clips: ProjectCompositionClip[],
    overrides: Partial<EditorHistorySnapshot> = {},
  ): EditorHistorySnapshot => ({
    segment: clips[0].segment,
    composition: { mode: "separate", selectedClipId: "a", focusedClipId: "a", clips },
    backgroundConfig: DEFAULT_BACKGROUND_CONFIG, webcamConfig: DEFAULT_WEBCAM_CONFIG, duration: 10,
    currentRecordingMode: "withoutCursor", currentRawVideoPath: "a.mp4", currentRawMicAudioPath: "",
    currentRawWebcamVideoPath: clips[0].rawWebcamVideoPath ?? "", ...overrides,
  });

  it("keeps each clip's observed webcam availability for the same webcam media", () => {
    const target = snapshot([
      clip("a", "a-cam.mp4", true), clip("b", "b-cam.mp4", true), clip("c", "c-cam.mp4", true),
    ], { clipId: "a" });
    const current = snapshot([
      clip("a", "a-cam.mp4", true), clip("b", "b-cam.mp4", false), clip("c", "c-cam.mp4", true),
    ]);
    // The loaded clip's failure reached the editor before its composition entry.
    const editorFailed = { ...current, segment: { ...initialSegment, webcamAvailable: false } };

    const kept = keepRuntimeMediaState(target, editorFailed, "a");
    expect(kept.segment?.webcamAvailable).toBe(false);
    expect(kept.composition?.clips.map((entry) => entry.segment.webcamAvailable))
      .toEqual([false, false, true]);
    expect(kept.composition?.clips[2]).toBe(target.composition?.clips[2]);
  });

  it("restores a snapshot's own availability when its clip used other webcam media", () => {
    const target = snapshot([clip("a", "old-cam.mp4", true)], { clipId: "a" });
    const current = snapshot([clip("a", "new-cam.mp4", false)]);
    expect(keepRuntimeMediaState(target, current, "a")).toBe(target);
  });
});
