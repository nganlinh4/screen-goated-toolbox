import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import type {
  BackgroundConfig,
  Project,
  ProjectComposition,
  RecordingMode,
  VideoSegment,
  WebcamConfig,
} from "@/types/video";
import { useEditorHistory, type EditorHistorySnapshot } from "@/hooks/useEditorHistory";
import {
  applyCompositionToProject,
  applyRestoreToProject,
  isRootClip,
  keepRuntimeMediaState,
  planSnapshotRestore,
  preserveSilentAudioLanes,
  shallowObjectEqual,
  stampHistoryEntry,
  type HistoryClipOwner,
} from "@/hooks/appHistorySnapshot";
import {
  cloneBackgroundConfig,
  equalBackgroundConfig,
} from "@/lib/backgroundConfig";
import { cloneWebcamConfig } from "@/lib/webcam";

type CompositionSetter = (
  value:
    | ProjectComposition
    | null
    | ((prev: ProjectComposition | null) => ProjectComposition | null),
) => void;

type SegmentSetter = (
  value:
    | VideoSegment
    | null
    | ((prev: VideoSegment | null) => VideoSegment | null),
) => void;

interface UseAppHistoryStateOptions {
  onHistoryRestore?: () => void;
  backgroundConfig: BackgroundConfig;
  backgroundConfigRef: MutableRefObject<BackgroundConfig>;
  composition: ProjectComposition | null;
  currentProjectDataRef: MutableRefObject<Project | null>;
  currentRawMicAudioPath: string;
  currentRawVideoPath: string;
  currentRawWebcamVideoPath: string;
  currentRecordingMode: RecordingMode;
  duration: number;
  handleProjectRawVideoPathChange: (value: string) => void;
  isPlaying: boolean;
  isPlayingRef: MutableRefObject<boolean>;
  isProjectTransitionRef: MutableRefObject<boolean>;
  pendingSilentSegmentRef: MutableRefObject<VideoSegment | null>;
  pendingSilentSegmentTimerRef: MutableRefObject<number | null>;
  rawSetBackgroundConfig: (
    value: BackgroundConfig | ((prev: BackgroundConfig) => BackgroundConfig),
  ) => void;
  rawSetComposition: Dispatch<SetStateAction<ProjectComposition | null>>;
  rawSetCurrentRawMicAudioPath: Dispatch<SetStateAction<string>>;
  rawSetCurrentRawVideoPath: (value: string) => void;
  rawSetCurrentRawWebcamVideoPath: Dispatch<SetStateAction<string>>;
  rawSetCurrentRecordingMode: Dispatch<SetStateAction<RecordingMode>>;
  rawSetSegment: Dispatch<SetStateAction<VideoSegment | null>>;
  rawSetWebcamConfig: Dispatch<SetStateAction<WebcamConfig>>;
  segment: VideoSegment | null;
  segmentRef: MutableRefObject<VideoSegment | null>;
  setBackgroundConfigState: Dispatch<SetStateAction<BackgroundConfig>>;
  setCurrentProjectData: Dispatch<SetStateAction<Project | null>>;
  setLastRawSavedPath: (value: string) => void;
  setPreviewDuration: Dispatch<SetStateAction<number>>;
  webcamConfig: WebcamConfig;
  webcamConfigRef: MutableRefObject<WebcamConfig>;
}

export function useAppHistoryState({
  onHistoryRestore,
  backgroundConfig,
  backgroundConfigRef,
  composition,
  currentProjectDataRef,
  currentRawMicAudioPath,
  currentRawVideoPath,
  currentRawWebcamVideoPath,
  currentRecordingMode,
  duration,
  handleProjectRawVideoPathChange,
  isPlaying,
  isPlayingRef,
  isProjectTransitionRef,
  pendingSilentSegmentRef,
  pendingSilentSegmentTimerRef,
  rawSetBackgroundConfig,
  rawSetComposition,
  rawSetCurrentRawMicAudioPath,
  rawSetCurrentRawVideoPath,
  rawSetCurrentRawWebcamVideoPath,
  rawSetCurrentRecordingMode,
  rawSetSegment,
  rawSetWebcamConfig,
  segment,
  segmentRef,
  setBackgroundConfigState,
  setCurrentProjectData,
  setLastRawSavedPath,
  setPreviewDuration,
  webcamConfig,
  webcamConfigRef,
}: UseAppHistoryStateOptions) {
  const visualTransitionRef = useRef<MutableRefObject<boolean> | null>(null);
  const bindVisualTransition = useCallback((ref: MutableRefObject<boolean>) => {
    visualTransitionRef.current = ref;
  }, []);
  const isVisualTransition = useCallback(() =>
    isProjectTransitionRef.current || visualTransitionRef.current?.current === true,
  [isProjectTransitionRef]);
  const historyClipOwnerRef = useRef<HistoryClipOwner | null>(null);
  const bindHistoryClipOwner = useCallback((owner: HistoryClipOwner) => {
    historyClipOwnerRef.current = owner;
  }, []);
  const resolveLoadedClipId = useCallback(
    () => historyClipOwnerRef.current?.loadedClipIdRef.current ?? null,
    [],
  );
  const stampEntry = useCallback(() => stampHistoryEntry(historyClipOwnerRef.current), []);
  const reconcileRestore = useCallback(
    (target: EditorHistorySnapshot, current: EditorHistorySnapshot) =>
      keepRuntimeMediaState(target, current, resolveLoadedClipId()),
    [resolveLoadedClipId],
  );
  const clearPendingSilentSegment = useCallback(() => {
    if (pendingSilentSegmentTimerRef.current !== null) {
      window.clearTimeout(pendingSilentSegmentTimerRef.current);
      pendingSilentSegmentTimerRef.current = null;
    }
    pendingSilentSegmentRef.current = null;
  }, [pendingSilentSegmentRef, pendingSilentSegmentTimerRef]);

  // A snapshot's clip-local fields (segment, background, webcam, duration,
  // recording mode, raw media paths) are only ever applied while the clip its
  // edit applied to is loaded. Otherwise that clip is reloaded from the
  // restored composition and the loader installs them with its media.
  const applyHistorySnapshot = useCallback((snapshot: EditorHistorySnapshot) => {
    clearPendingSilentSegment();
    const plan = planSnapshotRestore(snapshot, resolveLoadedClipId());
    const restored = plan.kind === "reload"
      ? { ...snapshot, composition: plan.composition }
      : snapshot;
    rawSetComposition(restored.composition);
    if (plan.kind === "inPlace") {
      segmentRef.current = snapshot.segment;
      rawSetSegment(snapshot.segment);
      setBackgroundConfigState(cloneBackgroundConfig(snapshot.backgroundConfig));
      rawSetWebcamConfig(cloneWebcamConfig(snapshot.webcamConfig));
      setPreviewDuration(snapshot.duration);
      rawSetCurrentRecordingMode(snapshot.currentRecordingMode);
      rawSetCurrentRawVideoPath(snapshot.currentRawVideoPath);
      setLastRawSavedPath("");
      rawSetCurrentRawMicAudioPath(snapshot.currentRawMicAudioPath);
      rawSetCurrentRawWebcamVideoPath(snapshot.currentRawWebcamVideoPath);
    }
    const applyProject = (project: Project) => applyRestoreToProject(project, restored, plan);
    currentProjectDataRef.current = currentProjectDataRef.current
      ? applyProject(currentProjectDataRef.current)
      : currentProjectDataRef.current;
    setCurrentProjectData((prev) => prev ? applyProject(prev) : prev);
    if (plan.kind === "reload") {
      historyClipOwnerRef.current?.reloadClip(plan.clipId, plan.composition);
    }
  }, [
    clearPendingSilentSegment,
    currentProjectDataRef,
    resolveLoadedClipId,
    rawSetComposition,
    rawSetCurrentRawMicAudioPath,
    rawSetCurrentRawVideoPath,
    rawSetCurrentRawWebcamVideoPath,
    rawSetCurrentRecordingMode,
    rawSetSegment,
    rawSetWebcamConfig,
    setBackgroundConfigState,
    setCurrentProjectData,
    setLastRawSavedPath,
    setPreviewDuration,
    segmentRef,
  ]);

  const editorHistory = useEditorHistory({
    initialSnapshot: {
      backgroundConfig,
      composition,
      currentRawMicAudioPath,
      currentRawVideoPath,
      currentRawWebcamVideoPath,
      currentRecordingMode,
      duration,
      segment,
      webcamConfig,
    },
    applySnapshot: applyHistorySnapshot,
    stampEntry,
    reconcileRestore,
  });
  const {
    undo: undoHistory,
    redo: redoHistory,
    canUndo,
    canRedo,
    isBatching,
    beginBatch: beginHistoryBatch,
    commitBatch,
  } = editorHistory;
  const undo = useCallback(() => {
    if (!canUndo || isVisualTransition()) return;
    onHistoryRestore?.();
    undoHistory();
  }, [canUndo, isVisualTransition, onHistoryRestore, undoHistory]);
  const redo = useCallback(() => {
    if (!canRedo || isVisualTransition()) return;
    onHistoryRestore?.();
    redoHistory();
  }, [canRedo, isVisualTransition, onHistoryRestore, redoHistory]);
  const beginBatch = useCallback(() => {
    editorHistory.replaceSnapshot({
      backgroundConfig: backgroundConfigRef.current,
      webcamConfig: webcamConfigRef.current,
      ...(currentProjectDataRef.current
        ? { composition: currentProjectDataRef.current.composition ?? null } : {}),
    });
    beginHistoryBatch();
  }, [backgroundConfigRef, beginHistoryBatch, currentProjectDataRef, editorHistory, webcamConfigRef]);

  const resolveSegmentUpdate = useCallback((value: Parameters<SegmentSetter>[0]) => {
    const baseSegment =
      segmentRef.current ??
      currentProjectDataRef.current?.segment ??
      segment;
    const nextSegment = typeof value === "function"
      ? (value as (current: VideoSegment | null) => VideoSegment | null)(baseSegment)
      : value;
    return { baseSegment, nextSegment };
  }, [currentProjectDataRef, segment, segmentRef]);

  const mirrorSegmentToProject = useCallback((nextSegment: VideoSegment | null) => {
    if (!nextSegment || !currentProjectDataRef.current) return;
    currentProjectDataRef.current = {
      ...currentProjectDataRef.current,
      segment: nextSegment,
    };
    setCurrentProjectData(currentProjectDataRef.current);
  }, [currentProjectDataRef, setCurrentProjectData]);

  const setSegment = useCallback<SegmentSetter>((value) => {
    const { baseSegment, nextSegment } = resolveSegmentUpdate(value);
    if (nextSegment === baseSegment) return;
    clearPendingSilentSegment();
    editorHistory.setSegment(nextSegment);
    segmentRef.current = nextSegment;
    rawSetSegment(nextSegment);
    mirrorSegmentToProject(nextSegment);
  }, [
    clearPendingSilentSegment,
    editorHistory,
    mirrorSegmentToProject,
    rawSetSegment,
    resolveSegmentUpdate,
    segmentRef,
  ]);

  // Installs a loaded clip's segment as the new baseline: it is not an edit, so
  // it records no history entry, and it is never deferred behind playback (a
  // deferred write would pair the previous clip's segment with the new media).
  const installSegment = useCallback((nextSegment: VideoSegment | null) => {
    clearPendingSilentSegment();
    segmentRef.current = nextSegment;
    editorHistory.replaceSnapshot({ segment: nextSegment });
    rawSetSegment(nextSegment);
    mirrorSegmentToProject(nextSegment);
  }, [clearPendingSilentSegment, editorHistory, mirrorSegmentToProject, rawSetSegment, segmentRef]);

  const flushPendingSilentSegment = useCallback(() => {
    pendingSilentSegmentTimerRef.current = null;
    const nextSegment = pendingSilentSegmentRef.current;
    pendingSilentSegmentRef.current = null;
    rawSetSegment(nextSegment);
  }, [pendingSilentSegmentRef, pendingSilentSegmentTimerRef, rawSetSegment]);

  const setSegmentSilently = useCallback<SegmentSetter>((value) => {
    const { baseSegment, nextSegment } = resolveSegmentUpdate(value);
    if (nextSegment === baseSegment) return;
    segmentRef.current = nextSegment;
    editorHistory.replaceSnapshot({ segment: nextSegment });
    mirrorSegmentToProject(nextSegment);
    if (!isPlayingRef.current) {
      rawSetSegment(nextSegment);
      return;
    }
    pendingSilentSegmentRef.current = nextSegment;
    if (pendingSilentSegmentTimerRef.current === null) {
      pendingSilentSegmentTimerRef.current = window.setTimeout(flushPendingSilentSegment, 300);
    }
  }, [
    editorHistory,
    flushPendingSilentSegment,
    isPlayingRef,
    mirrorSegmentToProject,
    pendingSilentSegmentRef,
    pendingSilentSegmentTimerRef,
    rawSetSegment,
    resolveSegmentUpdate,
    segmentRef,
  ]);

  useEffect(() => {
    isPlayingRef.current = isPlaying;
    if (!isPlaying && pendingSilentSegmentRef.current) {
      if (pendingSilentSegmentTimerRef.current !== null) {
        window.clearTimeout(pendingSilentSegmentTimerRef.current);
      }
      flushPendingSilentSegment();
    }
  }, [
    flushPendingSilentSegment,
    isPlaying,
    isPlayingRef,
    pendingSilentSegmentRef,
    pendingSilentSegmentTimerRef,
  ]);

  const setComposition = useCallback<CompositionSetter>((value) => {
    const previous = currentProjectDataRef.current
      ? currentProjectDataRef.current.composition ?? null
      : composition;
    const next = preserveSilentAudioLanes(
      typeof value === "function" ? value(previous ?? null) : value,
      previous,
      currentProjectDataRef.current?.composition,
    );
    if (next === previous) return;
    editorHistory.setComposition(next);
    rawSetComposition(next);
    if (currentProjectDataRef.current) {
      currentProjectDataRef.current = applyCompositionToProject(
        currentProjectDataRef.current,
        next,
      );
      setCurrentProjectData(currentProjectDataRef.current);
    }
  }, [composition, currentProjectDataRef, editorHistory, rawSetComposition, setCurrentProjectData]);

  const setCompositionSilently = useCallback<CompositionSetter>((value) => {
    const previous = currentProjectDataRef.current
      ? currentProjectDataRef.current.composition ?? null
      : composition;
    const next = preserveSilentAudioLanes(
      typeof value === "function" ? value(previous ?? null) : value,
      previous,
      currentProjectDataRef.current?.composition,
    );
    if (next === previous) return;
    editorHistory.replaceSnapshot({ composition: next });
    rawSetComposition(next);
    if (currentProjectDataRef.current) {
      currentProjectDataRef.current = applyCompositionToProject(
        currentProjectDataRef.current,
        next,
      );
      setCurrentProjectData(currentProjectDataRef.current);
    }
  }, [composition, currentProjectDataRef, editorHistory, rawSetComposition, setCurrentProjectData]);

  const setEditorPreviewDuration = useCallback((value: number) => {
    const previous = currentProjectDataRef.current?.duration ?? duration;
    if (value === previous) return;
    editorHistory.setDuration(value);
    setPreviewDuration(value);
    if (currentProjectDataRef.current) {
      currentProjectDataRef.current = {
        ...currentProjectDataRef.current,
        duration: value,
      };
      setCurrentProjectData(currentProjectDataRef.current);
    }
  }, [currentProjectDataRef, duration, editorHistory, setCurrentProjectData, setPreviewDuration]);

  const handleEditorRawVideoPathChange = useCallback((value: string) => {
    const previous = currentProjectDataRef.current?.rawVideoPath ?? currentRawVideoPath;
    if (value === previous) return;
    editorHistory.setCurrentRawVideoPath(value);
    handleProjectRawVideoPathChange(value);
    if (currentProjectDataRef.current) {
      currentProjectDataRef.current = {
        ...currentProjectDataRef.current,
        rawVideoPath: value || undefined,
      };
      setCurrentProjectData(currentProjectDataRef.current);
    }
  }, [currentProjectDataRef, currentRawVideoPath, editorHistory, handleProjectRawVideoPathChange, setCurrentProjectData]);

  const setBackgroundConfig = useCallback((
    value: BackgroundConfig | ((prev: BackgroundConfig) => BackgroundConfig),
  ) => {
    if (isVisualTransition()) return;
    const previous = backgroundConfigRef.current;
    const next = typeof value === "function" ? value(previous) : value;
    if (next === previous || equalBackgroundConfig(next, previous)) return;
    editorHistory.replaceSnapshot({ backgroundConfig: previous, webcamConfig: webcamConfigRef.current,
      ...(currentProjectDataRef.current
        ? { composition: currentProjectDataRef.current.composition ?? null } : {}) });
    editorHistory.setBackgroundConfig(next);
    rawSetBackgroundConfig(next);
    if (currentProjectDataRef.current && isRootClip(currentProjectDataRef.current.composition)) {
      currentProjectDataRef.current = {
        ...currentProjectDataRef.current,
        backgroundConfig: next,
      };
      setCurrentProjectData(currentProjectDataRef.current);
    }
  }, [backgroundConfigRef, currentProjectDataRef, editorHistory, isVisualTransition, rawSetBackgroundConfig, setCurrentProjectData, webcamConfigRef]);

  const setWebcamConfig = useCallback((
    value: WebcamConfig | ((prev: WebcamConfig) => WebcamConfig),
  ) => {
    if (isVisualTransition()) return;
    const previous = webcamConfigRef.current;
    const next = typeof value === "function" ? value(previous) : value;
    if (next === previous || shallowObjectEqual(next, previous)) return;
    editorHistory.replaceSnapshot({ backgroundConfig: backgroundConfigRef.current, webcamConfig: previous,
      ...(currentProjectDataRef.current
        ? { composition: currentProjectDataRef.current.composition ?? null } : {}) });
    editorHistory.setWebcamConfig(next);
    rawSetWebcamConfig(next);
    if (currentProjectDataRef.current && isRootClip(currentProjectDataRef.current.composition)) {
      currentProjectDataRef.current = {
        ...currentProjectDataRef.current,
        webcamConfig: next,
      };
      setCurrentProjectData(currentProjectDataRef.current);
    }
  }, [backgroundConfigRef, currentProjectDataRef, editorHistory, isVisualTransition, rawSetWebcamConfig, setCurrentProjectData, webcamConfigRef]);

  useEffect(() => {
    editorHistory.replaceSnapshot({
      backgroundConfig,
      composition,
      currentRawMicAudioPath,
      currentRawVideoPath,
      currentRawWebcamVideoPath,
      currentRecordingMode,
      duration,
      segment: pendingSilentSegmentRef.current ?? segment,
      webcamConfig,
    });
  }, [
    backgroundConfig,
    composition,
    currentRawMicAudioPath,
    currentRawVideoPath,
    currentRawWebcamVideoPath,
    currentRecordingMode,
    duration,
    editorHistory,
    pendingSilentSegmentRef,
    segment,
    webcamConfig,
  ]);

  return {
    bindHistoryClipOwner,
    bindVisualTransition,
    beginBatch,
    canRedo,
    canUndo,
    commitBatch,
    editorHistory,
    handleEditorRawVideoPathChange,
    installSegment,
    isBatching,
    redo,
    setBackgroundConfig,
    setComposition,
    setCompositionSilently,
    setEditorPreviewDuration,
    setSegment,
    setSegmentSilently,
    setWebcamConfig,
    undo,
  };
}
