import type { MutableRefObject } from "react";
import type { Project, ProjectComposition, VideoSegment } from "@/types/video";
import type { EditorHistorySnapshot } from "@/hooks/useEditorHistory";
import { cloneBackgroundConfig } from "@/lib/backgroundConfig";
import {
  getCompositionClip,
  updateCompositionClip,
  withCompositionSelection,
} from "@/lib/projectComposition";
import { cloneWebcamConfig } from "@/lib/webcam";

/**
 * The editor's clip loader as seen by history. Snapshots record the clip their
 * edit applied to; a snapshot's clip-local fields are only ever applied while
 * that clip is loaded.
 */
export interface HistoryClipOwner {
  loadedClipIdRef: MutableRefObject<string | null>;
  /** Clip whose media is loading into the editor right now, if any. */
  resolveLoadingClipId: () => string | null;
  /** Loads `clipId` into the editor from `composition` (asynchronous). */
  reloadClip: (clipId: string, composition: ProjectComposition) => void;
}

export type HistoryEntryStamp = Pick<EditorHistorySnapshot, "clipId" | "clipStatePending">;

/**
 * The clip an edit applies to. While a clip's media loads, the composition
 * already focuses it, so an edit belongs to the loading clip; the editor's
 * clip-local fields still hold the previous clip, so they are marked pending.
 */
export function stampHistoryEntry(owner: HistoryClipOwner | null): HistoryEntryStamp {
  const loaded = owner?.loadedClipIdRef.current ?? null;
  const loading = owner?.resolveLoadingClipId() ?? null;
  return {
    clipId: loading ?? loaded,
    clipStatePending: loading !== null && loading !== loaded,
  };
}

/**
 * How a snapshot is restored given the clip currently loaded in the editor:
 * - `inPlace`: the snapshot belongs to the loaded clip (or to no clip); every
 *   field is applied directly.
 * - `reload`: the snapshot belongs to another clip of its composition. The
 *   composition is restored with that clip focused, then that clip is
 *   reloaded; the snapshot's clip-local fields never touch the loaded clip.
 *   With `withClipState` the snapshot's segment is folded into the clip's
 *   entry first; without it (a pending snapshot) the entry is used as stored.
 * - `compositionOnly`: only the composition is restored, because the
 *   snapshot's clip no longer exists, or because the snapshot is pending and
 *   its clip is the one loaded (the editor already holds that clip's state).
 */
export type SnapshotRestorePlan =
  | { kind: "inPlace" }
  | { kind: "reload"; clipId: string; composition: ProjectComposition; withClipState: boolean }
  | { kind: "compositionOnly" };

export function planSnapshotRestore(
  snapshot: EditorHistorySnapshot,
  loadedClipId: string | null,
): SnapshotRestorePlan {
  const ownerClipId = snapshot.clipId ?? null;
  const pending = snapshot.clipStatePending === true;
  if (!ownerClipId || (!pending && (!loadedClipId || ownerClipId === loadedClipId))) {
    return { kind: "inPlace" };
  }
  const ownerClip = getCompositionClip(snapshot.composition, ownerClipId);
  if (!snapshot.composition || !ownerClip) return { kind: "compositionOnly" };
  if (pending && ownerClipId === loadedClipId) return { kind: "compositionOnly" };
  const focused = withCompositionSelection(snapshot.composition, ownerClipId);
  if (pending) {
    return { kind: "reload", clipId: ownerClipId, composition: focused, withClipState: false };
  }
  // The segment can be newer than the composition entry when two edits land in
  // one tick (the composition sync runs after render), so the snapshot wins.
  const composition = snapshot.segment
    ? updateCompositionClip(focused, ownerClipId, { segment: snapshot.segment })
    : focused;
  return { kind: "reload", clipId: ownerClipId, composition, withClipState: true };
}

/** The project as a restore leaves it: clip-local fields only with clip state. */
export function applyRestoreToProject(
  project: Project,
  snapshot: EditorHistorySnapshot,
  plan: SnapshotRestorePlan,
): Project {
  const withClipState = plan.kind === "inPlace" || (plan.kind === "reload" && plan.withClipState);
  return withClipState
    ? applySnapshotToProject(project, snapshot)
    : applyCompositionToProject(project, snapshot.composition);
}

/**
 * Keeps what the editor observed about the media at runtime when history
 * restores a snapshot. A webcam file that failed to load turns the track off
 * silently (`webcamAvailable: false`); that is a fact about the file, not an
 * edit, so undo or redo must not turn it back on. A snapshot whose clip uses
 * other webcam media keeps its own value.
 */
export function keepRuntimeMediaState(
  target: EditorHistorySnapshot,
  current: EditorHistorySnapshot,
  loadedClipId: string | null,
): EditorHistorySnapshot {
  const mediaKey = (clipId: string | null | undefined, webcamPath: string | undefined) =>
    JSON.stringify([clipId ?? null, webcamPath ?? ""]);
  const observed = new Map<string, boolean | undefined>();
  for (const clip of current.composition?.clips ?? []) {
    observed.set(mediaKey(clip.id, clip.rawWebcamVideoPath), clip.segment.webcamAvailable);
  }
  // The editor's segment is newer than its composition entry (synced after render).
  if (current.segment) {
    observed.set(
      mediaKey(loadedClipId, current.currentRawWebcamVideoPath),
      current.segment.webcamAvailable,
    );
  }
  const keep = (segment: VideoSegment, key: string): VideoSegment => {
    if (!observed.has(key)) return segment;
    const webcamAvailable = observed.get(key);
    return segment.webcamAvailable === webcamAvailable ? segment : { ...segment, webcamAvailable };
  };

  // A pending snapshot's clip-local fields are not its clip's; they are never applied.
  const segment = target.segment && !target.clipStatePending
    ? keep(target.segment, mediaKey(target.clipId ?? loadedClipId, target.currentRawWebcamVideoPath))
    : target.segment;
  let clipsChanged = false;
  const clips = target.composition?.clips.map((clip) => {
    const kept = keep(clip.segment, mediaKey(clip.id, clip.rawWebcamVideoPath));
    if (kept === clip.segment) return clip;
    clipsChanged = true;
    return { ...clip, segment: kept };
  });
  const composition = target.composition && clips && clipsChanged
    ? { ...target.composition, clips }
    : target.composition;
  return segment === target.segment && composition === target.composition
    ? target
    : { ...target, segment, composition };
}

export function shallowObjectEqual<T extends object>(left: T, right: T) {
  if (left === right) return true;
  const leftKeys = Object.keys(left) as Array<keyof T>;
  const rightKeys = Object.keys(right) as Array<keyof T>;
  return leftKeys.length === rightKeys.length &&
    leftKeys.every((key) => Object.is(left[key], right[key]));
}

export function isRootClip(composition: ProjectComposition | null | undefined): boolean {
  if (!composition || composition.clips.length <= 1) return true;
  return (composition.focusedClipId ?? composition.selectedClipId ?? "root") === "root";
}

export function applyCompositionToProject(
  project: Project,
  composition: ProjectComposition | null,
): Project {
  return {
    ...project,
    composition: composition ?? undefined,
  };
}

/** Project fields that mirror the snapshot's loaded clip. */
function applySnapshotToProject(
  project: Project,
  snapshot: EditorHistorySnapshot,
): Project {
  const isRoot = isRootClip(snapshot.composition);
  return {
    ...project,
    backgroundConfig: isRoot
      ? cloneBackgroundConfig(snapshot.backgroundConfig) : project.backgroundConfig,
    composition: snapshot.composition ?? undefined,
    duration: snapshot.duration,
    rawMicAudioPath: snapshot.currentRawMicAudioPath || undefined,
    rawVideoPath: snapshot.currentRawVideoPath || undefined,
    rawWebcamVideoPath: snapshot.currentRawWebcamVideoPath || undefined,
    segment: snapshot.segment ?? project.segment,
    webcamConfig: isRoot
      ? cloneWebcamConfig(snapshot.webcamConfig) : project.webcamConfig,
  };
}

export function preserveSilentAudioLanes(
  nextComposition: ProjectComposition | null,
  previousComposition: ProjectComposition | null | undefined,
  projectComposition: ProjectComposition | null | undefined,
) {
  if (!nextComposition) return nextComposition;
  const fallbackComposition = projectComposition ?? previousComposition;
  if (!fallbackComposition) return nextComposition;
  const audioSegments =
    nextComposition.audioSegments === undefined &&
    fallbackComposition.audioSegments !== undefined
      ? fallbackComposition.audioSegments
      : nextComposition.audioSegments;
  const audioTrackVolumePoints =
    nextComposition.audioTrackVolumePoints === undefined &&
    fallbackComposition.audioTrackVolumePoints !== undefined
      ? fallbackComposition.audioTrackVolumePoints
      : nextComposition.audioTrackVolumePoints;
  const narrationSegments =
    nextComposition.narrationSegments === undefined &&
    fallbackComposition.narrationSegments !== undefined
      ? fallbackComposition.narrationSegments
      : nextComposition.narrationSegments;
  const narrationTrackVolumePoints =
    nextComposition.narrationTrackVolumePoints === undefined &&
    fallbackComposition.narrationTrackVolumePoints !== undefined
      ? fallbackComposition.narrationTrackVolumePoints
      : nextComposition.narrationTrackVolumePoints;
  const retainedSource = nextComposition.retainedRemovedClips ??
    fallbackComposition.retainedRemovedClips;
  const activeClipIds = new Set(nextComposition.clips.map((clip) => clip.id));
  const filteredRetained = retainedSource?.filter(
    (retained) => !activeClipIds.has(retained.id),
  );
  const retainedRemovedClips =
    retainedSource && filteredRetained?.length === retainedSource.length
      ? retainedSource
      : filteredRetained;

  if (
    audioSegments === nextComposition.audioSegments &&
    audioTrackVolumePoints === nextComposition.audioTrackVolumePoints &&
    narrationSegments === nextComposition.narrationSegments &&
    narrationTrackVolumePoints === nextComposition.narrationTrackVolumePoints &&
    retainedRemovedClips === nextComposition.retainedRemovedClips
  ) {
    return nextComposition;
  }
  return {
    ...nextComposition,
    audioSegments,
    audioTrackVolumePoints,
    narrationSegments,
    narrationTrackVolumePoints,
    retainedRemovedClips,
  };
}
