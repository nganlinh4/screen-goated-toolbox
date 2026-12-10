import { act, renderHook } from "@testing-library/react";
import { useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { planSnapshotRestore } from "@/hooks/appHistorySnapshot";
import { useAppHistoryState } from "@/hooks/useAppHistoryState";
import type { EditorHistorySnapshot } from "@/hooks/useEditorHistory";
import { DEFAULT_BACKGROUND_CONFIG } from "@/lib/appUtils";
import {
  getCompositionClip,
  updateCompositionClip,
  withCompositionSelection,
} from "@/lib/projectComposition";
import { DEFAULT_WEBCAM_CONFIG } from "@/lib/webcam";
import type {
  Project,
  ProjectComposition,
  ProjectCompositionClip,
  VideoSegment,
} from "@/types/video";

// Contract: a history snapshot records the clip loaded when it was taken and
// its clip-local fields are only ever applied while that clip is loaded.
// Ctrl+Z (or Ctrl+Y) that reaches a snapshot of another clip restores the
// composition and reloads that clip; the clip currently loaded is not touched.

function segment(trimEnd: number): VideoSegment {
  return { trimStart: 0, trimEnd } as VideoSegment;
}

function clip(id: string, trimEnd: number): ProjectCompositionClip {
  return {
    id,
    role: id === "a" ? "root" : "snapshot",
    name: id,
    duration: 20,
    segment: segment(trimEnd),
    backgroundConfig: { ...DEFAULT_BACKGROUND_CONFIG },
    mousePositions: [],
    rawVideoPath: `${id}.mp4`,
  };
}

const initialComposition: ProjectComposition = {
  mode: "separate",
  selectedClipId: "a",
  focusedClipId: "a",
  clips: [clip("a", 10), clip("b", 8)],
};

function useSequenceHistory() {
  const [segmentState, rawSetSegment] = useState<VideoSegment | null>(initialComposition.clips[0].segment);
  const [composition, rawSetComposition] = useState<ProjectComposition | null>(initialComposition);
  const [rawVideoPath, rawSetCurrentRawVideoPath] = useState("a.mp4");
  const segmentRef = useRef<VideoSegment | null>(segmentState);
  const project = useRef<Project | null>({
    id: "project", name: "Project", createdAt: 1, lastModified: 1, duration: 10,
    segment: segmentState!, backgroundConfig: DEFAULT_BACKGROUND_CONFIG,
    webcamConfig: DEFAULT_WEBCAM_CONFIG, mousePositions: [], composition: initialComposition,
    rawVideoPath: "a.mp4",
  });
  const loadedClipIdRef = useRef<string | null>("a");
  const loadingClipIdRef = useRef<string | null>(null);
  // History reloads a clip by starting its (asynchronous) load.
  const [reloadClip] = useState(() => vi.fn((clipId: string) => {
    loadingClipIdRef.current = clipId;
  }));
  const history = useAppHistoryState({
    backgroundConfig: DEFAULT_BACKGROUND_CONFIG, backgroundConfigRef: { current: DEFAULT_BACKGROUND_CONFIG },
    webcamConfig: DEFAULT_WEBCAM_CONFIG, webcamConfigRef: { current: DEFAULT_WEBCAM_CONFIG },
    composition, currentProjectDataRef: project, currentRawMicAudioPath: "", currentRawVideoPath: rawVideoPath,
    currentRawWebcamVideoPath: "", currentRecordingMode: "withoutCursor", duration: 10,
    handleProjectRawVideoPathChange: rawSetCurrentRawVideoPath, isPlaying: false, isPlayingRef: { current: false },
    isProjectTransitionRef: { current: false }, pendingSilentSegmentRef: { current: null },
    pendingSilentSegmentTimerRef: { current: null }, rawSetBackgroundConfig: vi.fn(), rawSetComposition,
    rawSetCurrentRawMicAudioPath: vi.fn(), rawSetCurrentRawVideoPath,
    rawSetCurrentRawWebcamVideoPath: vi.fn(), rawSetCurrentRecordingMode: vi.fn(),
    rawSetSegment, rawSetWebcamConfig: vi.fn(), segment: segmentState, segmentRef,
    setBackgroundConfigState: vi.fn(), setCurrentProjectData: vi.fn(),
    setLastRawSavedPath: vi.fn(), setPreviewDuration: vi.fn(),
  });
  history.bindHistoryClipOwner({
    loadedClipIdRef, resolveLoadingClipId: () => loadingClipIdRef.current, reloadClip,
  });

  // What selecting a clip does before its media is ready: a silent focus
  // change, then a load that has not finished yet.
  const beginLoading = (clipId: string) => {
    history.setCompositionSilently((previous) => withCompositionSelection(previous!, clipId));
    loadingClipIdRef.current = clipId;
  };
  // What the clip loader does once a clip's media is ready (no history).
  const finishLoading = (clipId: string) => {
    const loaded = getCompositionClip(project.current?.composition, clipId)!;
    history.installSegment(loaded.segment);
    rawSetCurrentRawVideoPath(loaded.rawVideoPath ?? "");
    loadedClipIdRef.current = clipId;
    loadingClipIdRef.current = null;
  };
  const switchTo = (clipId: string) => {
    beginLoading(clipId);
    finishLoading(clipId);
  };
  // A composition edit, such as renaming a clip on the sequence strip.
  const renameClip = (clipId: string, name: string) => {
    history.setComposition((previous) => updateCompositionClip(previous!, clipId, { name }));
  };
  // What the composition sync effect writes after an edit of the loaded clip.
  const editLoaded = (next: VideoSegment) => {
    history.setSegment(next);
    history.setCompositionSilently((previous) =>
      updateCompositionClip(previous!, loadedClipIdRef.current!, { segment: next }));
  };
  return { segment: segmentState, composition, rawVideoPath, history, reloadClip,
    beginLoading, switchTo, finishLoading, editLoaded, renameClip };
}

describe("history clip ownership", () => {
  it("records no history entry when a clip is loaded", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.switchTo("b"));
    expect(result.current.segment?.trimEnd).toBe(8);
    expect(result.current.history.canUndo).toBe(false);
  });

  it("undoes the loaded clip's own edits in place", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.editLoaded(segment(6)));
    act(() => result.current.history.undo());
    expect(result.current.segment?.trimEnd).toBe(10);
    expect(result.current.reloadClip).not.toHaveBeenCalled();
  });

  it("undo after a clip switch reloads the edited clip and never writes it onto the loaded clip", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.editLoaded(segment(6)));
    act(() => result.current.switchTo("b"));
    act(() => result.current.history.undo());

    // Clip B stays exactly as loaded: segment and media path are B's.
    expect(result.current.segment?.trimEnd).toBe(8);
    expect(result.current.rawVideoPath).toBe("b.mp4");
    // Clip A's edit is undone in the composition, and A is reloaded to show it.
    expect(result.current.reloadClip).toHaveBeenCalledTimes(1);
    const [clipId, restored] = result.current.reloadClip.mock.calls[0] as [string, ProjectComposition];
    expect(clipId).toBe("a");
    expect(restored.focusedClipId).toBe("a");
    expect(getCompositionClip(restored, "a")?.segment.trimEnd).toBe(10);
    expect(getCompositionClip(restored, "b")?.segment.trimEnd).toBe(8);
    expect(result.current.composition).toBe(restored);

    // Once A is loaded, redo reloads B again rather than applying B's state to A.
    act(() => result.current.finishLoading("a"));
    expect(result.current.segment?.trimEnd).toBe(10);
    act(() => result.current.history.redo());
    expect(result.current.segment?.trimEnd).toBe(10);
    expect(result.current.rawVideoPath).toBe("a.mp4");
    const [redoClipId, redone] = result.current.reloadClip.mock.calls[1] as [string, ProjectComposition];
    expect(redoClipId).toBe("b");
    expect(getCompositionClip(redone, "a")?.segment.trimEnd).toBe(6);
    expect(getCompositionClip(redone, "b")?.segment.trimEnd).toBe(8);
  });

  it("undoes the newly loaded clip's own edits before reaching the previous clip", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.editLoaded(segment(6)));
    act(() => result.current.switchTo("b"));
    act(() => result.current.editLoaded(segment(4)));
    act(() => result.current.history.undo());
    expect(result.current.segment?.trimEnd).toBe(8);
    expect(result.current.rawVideoPath).toBe("b.mp4");
    expect(result.current.reloadClip).not.toHaveBeenCalled();
    act(() => result.current.history.undo());
    expect(result.current.segment?.trimEnd).toBe(8);
    expect(result.current.reloadClip).toHaveBeenCalledWith("a", expect.anything());
  });
});

// Contract: an edit made while a clip's media is still loading belongs to the
// clip being loaded (the composition already focuses it), not to the clip the
// editor still shows; the previous clip's editor state never reaches it.
describe("history clip ownership during a load", () => {
  const clipName = (composition: ProjectComposition | null, clipId: string) =>
    getCompositionClip(composition, clipId)?.name;

  it("undoes an edit made while a selected clip loads without reloading the previous clip", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.beginLoading("b"));
    act(() => result.current.renameClip("b", "Renamed"));
    act(() => result.current.finishLoading("b"));
    act(() => result.current.history.undo());

    expect(result.current.reloadClip).not.toHaveBeenCalled();
    expect(clipName(result.current.composition, "b")).toBe("b");
    expect(result.current.composition?.focusedClipId).toBe("b");
    expect(result.current.segment?.trimEnd).toBe(8);
    expect(result.current.rawVideoPath).toBe("b.mp4");
  });

  it("reloads the loading clip from its own entry, never with the previous clip's segment", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.beginLoading("b"));
    act(() => result.current.renameClip("b", "Renamed"));
    act(() => result.current.finishLoading("b"));
    act(() => result.current.switchTo("a"));
    act(() => result.current.history.undo());

    expect(result.current.reloadClip).toHaveBeenCalledTimes(1);
    const [clipId, restored] = result.current.reloadClip.mock.calls[0] as [string, ProjectComposition];
    expect(clipId).toBe("b");
    expect(restored.focusedClipId).toBe("b");
    expect(clipName(restored, "b")).toBe("b");
    expect(getCompositionClip(restored, "b")?.segment.trimEnd).toBe(8);
    // Clip A, still loaded until B's reload finishes, is not touched.
    expect(result.current.segment?.trimEnd).toBe(10);
    expect(result.current.rawVideoPath).toBe("a.mp4");
  });

  it("stamps an edit made during a history reload with the clip being restored", () => {
    const { result } = renderHook(useSequenceHistory);
    act(() => result.current.editLoaded(segment(6)));
    act(() => result.current.switchTo("b"));
    act(() => result.current.history.undo());
    expect(result.current.reloadClip).toHaveBeenLastCalledWith("a", expect.anything());

    act(() => result.current.renameClip("a", "Renamed"));
    act(() => result.current.finishLoading("a"));
    expect(result.current.segment?.trimEnd).toBe(10);
    act(() => result.current.history.undo());

    expect(result.current.reloadClip).toHaveBeenCalledTimes(1);
    expect(clipName(result.current.composition, "a")).toBe("a");
    expect(result.current.composition?.focusedClipId).toBe("a");
    expect(result.current.segment?.trimEnd).toBe(10);
    expect(result.current.rawVideoPath).toBe("a.mp4");
  });
});

describe("planSnapshotRestore", () => {
  const snapshot = (overrides: Partial<EditorHistorySnapshot>): EditorHistorySnapshot => ({
    segment: segment(3), composition: initialComposition, backgroundConfig: DEFAULT_BACKGROUND_CONFIG,
    webcamConfig: DEFAULT_WEBCAM_CONFIG, duration: 10, currentRecordingMode: "withoutCursor",
    currentRawVideoPath: "a.mp4", currentRawMicAudioPath: "", currentRawWebcamVideoPath: "",
    ...overrides,
  });

  it("applies in place for the loaded clip or an unstamped snapshot", () => {
    expect(planSnapshotRestore(snapshot({ clipId: "a" }), "a")).toEqual({ kind: "inPlace" });
    expect(planSnapshotRestore(snapshot({}), "b")).toEqual({ kind: "inPlace" });
  });

  it("reloads another clip with the snapshot's segment folded into its entry", () => {
    const plan = planSnapshotRestore(snapshot({ clipId: "a" }), "b");
    expect(plan.kind).toBe("reload");
    if (plan.kind !== "reload") return;
    expect(plan.clipId).toBe("a");
    expect(plan.composition.focusedClipId).toBe("a");
    expect(getCompositionClip(plan.composition, "a")?.segment.trimEnd).toBe(3);
  });

  it("restores only the composition when the snapshot's clip is gone", () => {
    expect(planSnapshotRestore(snapshot({ clipId: "removed" }), "b")).toEqual({ kind: "compositionOnly" });
  });

  it("never applies a pending snapshot's clip-local fields", () => {
    const pending = snapshot({ clipId: "b", clipStatePending: true });
    expect(planSnapshotRestore(pending, "b")).toEqual({ kind: "compositionOnly" });
    const plan = planSnapshotRestore(pending, "a");
    expect(plan).toMatchObject({ kind: "reload", clipId: "b", withClipState: false });
    if (plan.kind !== "reload") return;
    expect(getCompositionClip(plan.composition, "b")?.segment.trimEnd).toBe(8);
  });
});
