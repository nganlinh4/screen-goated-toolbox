import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppEffects, type UseAppEffectsParams } from "@/hooks/useAppEffects";
import { DEFAULT_WEBCAM_CONFIG } from "@/lib/webcam";

// The real modules paint background swatches at import, which jsdom cannot run.
vi.mock("@/lib/appUtils", () => ({ LAST_BG_CONFIG_KEY: "test-last-bg" }));
vi.mock("@/hooks/useVideoState", () => ({ saveCropPref: vi.fn() }));
import type { BackgroundConfig, ProjectComposition, VideoSegment } from "@/types/video";

function params(video: { paused: boolean }, persist: ReturnType<typeof vi.fn>, overrides: Partial<UseAppEffectsParams> = {}): UseAppEffectsParams {
  return {
    segment: { trimStart: 0, trimEnd: 5 } as VideoSegment,
    segmentRef: { current: null },
    backgroundConfig: {} as BackgroundConfig,
    webcamConfig: DEFAULT_WEBCAM_CONFIG,
    currentProjectId: "p1",
    currentProjectDataRef: { current: null },
    currentVideo: "video.mp4",
    persistRef: { current: persist },
    isRecording: false,
    showHotkeyDialog: false,
    onStopRecording: vi.fn(),
    handleStartRecording: vi.fn(),
    mousePositions: [],
    composition: null,
    currentRecordingMode: "withoutCursor",
    currentRawVideoPath: "raw.mp4",
    duration: 5,
    videoRef: { current: video as HTMLVideoElement },
    isProcessing: false,
    ...overrides,
  };
}

// Canvas changes also trigger an earlier metadata-only save.
const autosaves = (persist: ReturnType<typeof vi.fn>) =>
  persist.mock.calls.filter(([options]) => options?.includeMedia === true);

describe("editor autosave", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("saves an edit once playback pauses instead of dropping it", () => {
    const video = { paused: false };
    const persist = vi.fn(async () => {});
    const base = params(video, persist);
    const { rerender } = renderHook((p: UseAppEffectsParams) => useAppEffects(p), { initialProps: base });
    rerender({ ...base, duration: 7 });
    vi.advanceTimersByTime(3000);
    expect(autosaves(persist)).toHaveLength(0);

    video.paused = true;
    vi.advanceTimersByTime(10_000);
    expect(autosaves(persist)).toEqual([[expect.objectContaining({ refreshList: true, includeMedia: true })]]);
  });

  it("autosaves a camera-only change after the previous save settled", () => {
    const persist = vi.fn(async () => {});
    const base = params({ paused: true }, persist);
    const { rerender } = renderHook((p: UseAppEffectsParams) => useAppEffects(p), { initialProps: base });
    vi.advanceTimersByTime(4000);
    persist.mockClear();
    rerender({ ...base, webcamConfig: { ...DEFAULT_WEBCAM_CONFIG, mirror: true } });
    vi.advanceTimersByTime(4000);
    expect(autosaves(persist)).toHaveLength(1);
  });

  it("saves a timeline-only project and flushes its metadata on hide", () => {
    const persist = vi.fn(async () => {});
    const base = params({ paused: true }, persist, {
      currentVideo: null, segment: { mediaMode: "timelineOnly", trimStart: 0, trimEnd: 5 } as VideoSegment,
    });
    const { rerender } = renderHook((p: UseAppEffectsParams) => useAppEffects(p), { initialProps: base });
    vi.advanceTimersByTime(4000);
    expect(persist).not.toHaveBeenCalled();
    rerender({ ...base, segment: { ...base.segment!, trimEnd: 3 } });
    vi.advanceTimersByTime(4000);
    expect(autosaves(persist)).toHaveLength(1);
    persist.mockClear();
    window.dispatchEvent(new Event("pagehide"));
    expect(persist).toHaveBeenCalledWith({ refreshList: false, includeMedia: false });
  });

  it("does not persist clean opens or its own save result, and still saves the next composition edit", () => {
    const persist = vi.fn(async () => {});
    const base = params({ paused: true }, persist);
    const { rerender } = renderHook((p: UseAppEffectsParams) => useAppEffects(p), { initialProps: base });
    vi.advanceTimersByTime(5000);
    expect(persist).not.toHaveBeenCalled();
    const composition = { mode: "unified", clips: [] } as unknown as ProjectComposition;
    rerender({ ...base, composition });
    vi.advanceTimersByTime(3100);
    const saved = { ...composition };
    autosaves(persist)[0][0].onCommitted(saved);
    rerender({ ...base, composition: saved });
    vi.advanceTimersByTime(10000);
    expect(autosaves(persist)).toHaveLength(1);
    rerender({ ...base, composition: { ...saved, mode: "separate" } });
    vi.advanceTimersByTime(3100);
    expect(autosaves(persist)).toHaveLength(2);
  });

  it("waits for an export that started after the edit to finish", () => {
    const video = { paused: true };
    const persist = vi.fn(async () => {});
    const initialProps = params(video, persist);
    const base = { ...initialProps, duration: 6 };
    const { rerender } = renderHook((p: UseAppEffectsParams) => useAppEffects(p), { initialProps });
    rerender(base);
    vi.advanceTimersByTime(1000);
    rerender({ ...base, isProcessing: true });
    vi.advanceTimersByTime(5000);
    expect(autosaves(persist)).toHaveLength(0);
    rerender({ ...base, isProcessing: false });
    vi.advanceTimersByTime(5000);
    expect(autosaves(persist)).toHaveLength(1);
  });
});
