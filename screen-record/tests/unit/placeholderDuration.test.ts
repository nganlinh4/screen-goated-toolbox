import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { setNarrationProjectId } from "@/hooks/narrationProjectOwnership";
import { useTimelineTrackCallbacks } from "@/hooks/useTimelineTrackCallbacks";
import { useTimelineWorkspaceComposition } from "@/hooks/useTimelineWorkspaceComposition";
import { createAudioPlaceholderVideo } from "@/lib/mediaServer";
import { projectManager } from "@/lib/projectManager";
import { getTimelineContentEnd } from "@/lib/timelineDuration";
import type { VideoController } from "@/lib/videoController";
import { createSyntheticProjectFixture } from "@/testHarness/syntheticProject";
import type { ProjectComposition, VideoSegment } from "@/types/video";

vi.mock("@/lib/mediaServer", () => ({
  createAudioPlaceholderVideo: vi.fn(async () => ({ path: "replacement.mp4" })),
  getMediaServerUrl: vi.fn(async (path: string) => path),
}));
vi.mock("@/lib/projectManager", () => ({
  projectManager: { createEditorWriteIntent: vi.fn(() => ({})), updateProject: vi.fn(async () => true) },
}));

function workspace(timelineOnly = false) {
  const project = createSyntheticProjectFixture({ audioCount: 1, narrationCount: 0, subtitleCount: 0 });
  const segment = project.segment;
  segment.mediaMode = timelineOnly ? "timelineOnly" : undefined;
  const composition = project.composition!;
  composition.placeholderVideoForAudio = !timelineOnly;
  composition.timelineOnly = timelineOnly;
  const audio = composition.audioSegments![0];
  audio.outPoint = 10;
  audio.playbackRate = 1;
  const currentProjectIdRef = { current: project.id as string | null };
  const currentProjectDataRef = { current: project };
  const segmentRef = { current: segment };
  const setComposition = vi.fn((next: unknown) => {
    currentProjectDataRef.current = { ...currentProjectDataRef.current, composition: next as ProjectComposition };
  });
  const setSegment = vi.fn((next: unknown) => {
    segmentRef.current = next as VideoSegment;
  });
  const loadVideo = vi.fn(async () => "video");
  const video = document.createElement("video");
  Object.defineProperty(video, "duration", { value: 30 });
  const options = {
    composition, currentProjectDataRef, currentProjectIdRef, currentProjectId: project.id,
    duration: 30, currentTime: 3, editorHistory: { replaceSnapshot: vi.fn() },
    handleEditorRawVideoPathChange: vi.fn(), isPlaceholderBackedProject: true, isPlaying: false,
    refreshProjectEntry: vi.fn().mockResolvedValue(undefined), rawSetComposition: vi.fn(), rawSetSegment: vi.fn(),
    segmentRef, setComposition, setSegment, setCompositionSilently: vi.fn(), setCurrentProjectData: vi.fn(),
    setCurrentVideo: vi.fn(), setEditorPreviewDuration: vi.fn(), videoRef: { current: video },
    videoControllerRef: { current: { loadVideo } as unknown as VideoController },
  };
  const { result, unmount } = renderHook(() => {
    const state = useTimelineWorkspaceComposition(options);
    const controls = useTimelineTrackCallbacks({ ...options, ...state });
    return { ...state, ...controls };
  });
  return { ...options, segment, audio, loadVideo, ...result.current, unmount };
}

function delayEncode() {
  let release!: (value: { path: string }) => void;
  vi.mocked(createAudioPlaceholderVideo).mockReturnValueOnce(new Promise(resolve => { release = resolve; }));
  return (path: string) => release({ path });
}

beforeEach(() => vi.clearAllMocks());

describe("audio project timing", () => {
  it("keeps the video, trims and speed curve when the audio fits", async () => {
    const lane = workspace();
    const { audio, segment, currentProjectDataRef } = lane;
    act(() => lane.handleUpdateAudioSegment(audio.id, { playbackRate: 2 }));
    expect(lane.setSegment).not.toHaveBeenCalled();
    expect(currentProjectDataRef.current.composition!.audioSegments![0].playbackRate).toBe(2);
    await act(() => lane.updatePlaceholderProjectDuration(30, "commit"));
    expect(createAudioPlaceholderVideo).not.toHaveBeenCalled();
    expect(lane.loadVideo).not.toHaveBeenCalled();
    expect(projectManager.updateProject).toHaveBeenCalledOnce();
    expect(lane.refreshProjectEntry).toHaveBeenCalledExactlyOnceWith(lane.currentProjectId);
    expect(lane.segmentRef.current).toBe(segment);
    expect(currentProjectDataRef.current.composition!.clips[0].segment).toBe(segment);
    lane.unmount();
  });

  it("extends a source-free project without creating video or changing its media mode", async () => {
    const lane = workspace(true);
    act(() => lane.handleUpdateAudioSegment(lane.audio.id, { startTime: 29, playbackRate: 2 }));
    expect(lane.setEditorPreviewDuration).toHaveBeenCalledWith(34);
    await act(() => lane.updatePlaceholderProjectDuration(30, "commit"));
    expect(createAudioPlaceholderVideo).not.toHaveBeenCalled();
    expect(lane.currentProjectDataRef.current).toMatchObject({
      duration: 34, segment: { mediaMode: "timelineOnly" },
      composition: { timelineOnly: true, clips: [{ duration: 34 }] },
    });
    lane.unmount();
  });

  it("shares a real extension across pending commits and publishes only the latest edit", async () => {
    const lane = workspace();
    const finish = delayEncode();
    lane.handleUpdateAudioSegment(lane.audio.id, { startTime: 32 });
    const first = lane.updatePlaceholderProjectDuration(42, "first");
    lane.handleUpdateAudioSegment(lane.audio.id, { inPoint: 1 });
    const second = lane.updatePlaceholderProjectDuration(42, "second");
    expect(createAudioPlaceholderVideo).toHaveBeenCalledExactlyOnceWith(42, expect.any(String));
    finish("longer.mp4");
    await Promise.all([first, second]);
    expect(projectManager.updateProject).toHaveBeenCalledOnce();
    expect(lane.currentProjectDataRef.current).toMatchObject({
      duration: 42, rawVideoPath: "longer.mp4",
      composition: {
        audioSegments: [{ startTime: 32, inPoint: 1 }],
        clips: [{ duration: 42, rawVideoPath: "longer.mp4" }],
      },
    });
    expect(lane.loadVideo).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ videoUrl: "longer.mp4" }));
    lane.unmount();
  });

  it("discards an older encode that finishes after a more recent resize", async () => {
    const lane = workspace();
    const finish = delayEncode();
    const older = lane.updatePlaceholderProjectDuration(38, "first");
    await lane.updatePlaceholderProjectDuration(45, "second");
    finish("stale.mp4");
    await older;
    expect(lane.currentProjectDataRef.current.duration).toBe(45);
    expect(lane.loadVideo).toHaveBeenCalledOnce();
    expect(projectManager.updateProject).toHaveBeenCalledOnce();
    lane.unmount();
  });

  it("rejects a previous owner even if the same project is reopened", async () => {
    const lane = workspace();
    const finish = delayEncode();
    const next = lane.updatePlaceholderProjectDuration(40, "resize");
    setNarrationProjectId(lane.currentProjectIdRef, null);
    setNarrationProjectId(lane.currentProjectIdRef, lane.currentProjectId);
    finish("old.mp4");
    await next;
    expect(lane.loadVideo).not.toHaveBeenCalled();
    expect(projectManager.updateProject).not.toHaveBeenCalled();
    lane.unmount();
  });

  it("computes large track bounds without exhausting the argument stack", () => {
    const { segment } = createSyntheticProjectFixture({ subtitleCount: 1 });
    const subtitle = segment.subtitleSegments![0];
    segment.subtitleTracks = undefined;
    segment.subtitleSegments = Array(250_000).fill(subtitle);
    segment.subtitleSegments.push({ ...subtitle, endTime: Number.NaN }, { ...subtitle, endTime: 140 });
    expect(getTimelineContentEnd(segment)).toBe(140);
  });
});
