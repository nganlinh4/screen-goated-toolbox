import { useCallback, type MutableRefObject } from "react";
import type {
  AudioGainPoint,
  ImportedAudioSegment,
  NarrationSegment,
  Project,
  ProjectComposition,
  VideoSegment,
} from "@/types/video";
import { audioClipEnd } from "@/lib/audioSegmentTime";
import { resizeCompositionRootDuration, resizeSegmentDuration } from "@/lib/timelineDuration";
import { deleteNarrationTakes, updateNarrationTake } from "@/lib/narrationGroupTakes";
import { updateLiveNarrationSegments } from "@/lib/liveNarrationStreamStore";
import { markNarrationTakesDeleted } from "@/lib/narrationBatchRetirements";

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

interface TimelineTrackCallbacksOptions {
  applyCurrentComposition: (composition: ProjectComposition, reason: string) => void;
  composition: ProjectComposition | null;
  currentProjectDataRef: MutableRefObject<Project | null>;
  duration: number;
  isPlaceholderBackedProject: boolean;
  persistCurrentComposition: (reason: string) => void;
  segmentRef: MutableRefObject<VideoSegment | null>;
  setComposition: CompositionSetter;
  setEditorPreviewDuration: (duration: number) => void;
  setSegment: SegmentSetter;
  updateCurrentMusicSegments: (
    updater: (segments: ImportedAudioSegment[]) => ImportedAudioSegment[],
    reason: string,
    options?: { persist: boolean },
  ) => void;
  updateCurrentNarrationSegments: (
    updater: (segments: NarrationSegment[]) => NarrationSegment[],
    reason: string,
    options?: { persist: boolean },
  ) => void;
  updatePlaceholderProjectDuration: (
    duration: number,
    reason: string,
  ) => Promise<void>;
}

export function useTimelineTrackCallbacks({
  applyCurrentComposition,
  composition,
  currentProjectDataRef,
  duration,
  isPlaceholderBackedProject,
  persistCurrentComposition,
  segmentRef,
  setComposition,
  setEditorPreviewDuration,
  setSegment,
  updateCurrentMusicSegments,
  updateCurrentNarrationSegments,
  updatePlaceholderProjectDuration,
}: TimelineTrackCallbacksOptions) {
  const handleUpdateAudioSegment = useCallback((
    id: string,
    patch: Partial<ImportedAudioSegment>,
  ) => {
    if (isPlaceholderBackedProject && segmentRef.current) {
      const baseComposition =
        currentProjectDataRef.current?.composition ?? composition ?? null;
      if (!baseComposition) return;
      const audio = baseComposition.audioSegments ?? [];
      const index = audio.findIndex((segment) => segment.id === id);
      if (index === -1) return;
      const edited = { ...audio[index], ...patch };
      const nextAudioSegments = audio.slice();
      nextAudioSegments[index] = edited;
      const nextComposition = { ...baseComposition, audioSegments: nextAudioSegments };
      // Only the edited clip can extend the preview. Reconcile all tracks once on commit.
      const end = audioClipEnd(edited);
      if (end > segmentRef.current.trimEnd && Number.isFinite(end)) {
        const nextDuration = Math.max(duration, end, 1);
        const nextSegment = resizeSegmentDuration(segmentRef.current, nextDuration);
        setSegment(nextSegment);
        setEditorPreviewDuration(nextDuration);
        setComposition(resizeCompositionRootDuration(nextComposition, nextSegment, nextDuration));
      } else {
        setComposition(nextComposition);
      }
      return;
    }
    updateCurrentMusicSegments(
      (segments) =>
        segments.map((segment) =>
          segment.id === id ? { ...segment, ...patch } : segment,
        ),
      "update-audio-segment",
      { persist: false },
    );
  }, [
    composition,
    currentProjectDataRef,
    duration,
    isPlaceholderBackedProject,
    segmentRef,
    setComposition,
    setEditorPreviewDuration,
    setSegment,
    updateCurrentMusicSegments,
  ]);

  const handleDeleteAudioSegments = useCallback((ids: string[]) => {
    const idSet = new Set(ids);
    updateCurrentMusicSegments(
      (segments) => segments.filter((segment) => !idSet.has(segment.id)),
      "delete-audio-segments",
      { persist: true },
    );
  }, [updateCurrentMusicSegments]);

  const handleCommitAudioSegments = useCallback(() => {
    if (isPlaceholderBackedProject && segmentRef.current) {
      void updatePlaceholderProjectDuration(
        segmentRef.current.trimEnd,
        "commit-audio-segment-edit",
      );
      return;
    }
    persistCurrentComposition("commit-audio-segment-edit");
  }, [
    isPlaceholderBackedProject,
    persistCurrentComposition,
    segmentRef,
    updatePlaceholderProjectDuration,
  ]);

  const handleUpdateAudioTrackVolumePoints = useCallback((points: AudioGainPoint[]) => {
    const baseComposition = composition ?? currentProjectDataRef.current?.composition ?? null;
    if (!baseComposition) return;
    applyCurrentComposition(
      { ...baseComposition, audioTrackVolumePoints: points },
      "update-audio-track-volume",
    );
  }, [applyCurrentComposition, composition, currentProjectDataRef]);

  const handleUpdateNarrationSegment = useCallback((
    id: string,
    patch: Partial<NarrationSegment>,
  ) => {
    const update = (segments: NarrationSegment[]) => updateNarrationTake(segments, id, patch);
    updateCurrentNarrationSegments(
      update,
      "update-narration-segment",
      { persist: false },
    );
    updateLiveNarrationSegments(currentProjectDataRef.current?.id, update);
  }, [currentProjectDataRef, updateCurrentNarrationSegments]);

  const handleDeleteNarrationSegments = useCallback((ids: string[]) => {
    const update = (segments: NarrationSegment[]) => {
      const remaining = deleteNarrationTakes(segments, ids);
      const kept = new Set(remaining);
      const projectId = currentProjectDataRef.current?.id;
      if (projectId) markNarrationTakesDeleted(projectId, segments.filter((item) => !kept.has(item)));
      return remaining;
    };
    updateCurrentNarrationSegments(
      update,
      "delete-narration-segments",
      { persist: true },
    );
    updateLiveNarrationSegments(currentProjectDataRef.current?.id, update);
  }, [currentProjectDataRef, updateCurrentNarrationSegments]);

  const handleCommitNarrationSegments = useCallback(() => {
    if (isPlaceholderBackedProject && segmentRef.current) {
      void updatePlaceholderProjectDuration(
        segmentRef.current.trimEnd,
        "commit-narration-segment-edit",
      );
      return;
    }
    persistCurrentComposition("commit-narration-segment-edit");
  }, [
    isPlaceholderBackedProject,
    persistCurrentComposition,
    segmentRef,
    updatePlaceholderProjectDuration,
  ]);

  const handleUpdateNarrationTrackVolumePoints = useCallback((points: AudioGainPoint[]) => {
    const baseComposition = composition ?? currentProjectDataRef.current?.composition ?? null;
    if (!baseComposition) return;
    applyCurrentComposition(
      { ...baseComposition, narrationTrackVolumePoints: points },
      "update-narration-track-volume",
    );
  }, [applyCurrentComposition, composition, currentProjectDataRef]);

  return {
    handleCommitAudioSegments,
    handleCommitNarrationSegments,
    handleDeleteAudioSegments,
    handleDeleteNarrationSegments,
    handleUpdateAudioSegment,
    handleUpdateAudioTrackVolumePoints,
    handleUpdateNarrationSegment,
    handleUpdateNarrationTrackVolumePoints,
  };
}
