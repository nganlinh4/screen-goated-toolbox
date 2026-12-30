import type {
  BackgroundConfig,
  MousePosition,
  Project,
  ProjectCanvasConfig,
  ProjectComposition,
  ProjectCompositionClip,
  ProjectCompositionMode,
  VideoSegment,
  WebcamConfig,
} from "@/types/video";
import { normalizeSubtitleTrackState } from "@/lib/subtitleTracks";

function getLegacyCompatibleAudioSegments(
  composition: ProjectComposition | null | undefined,
) {
  if (!composition) return [];
  const legacy = composition as ProjectComposition & {
    musicSegments?: ProjectComposition["audioSegments"];
  };
  return composition.audioSegments ?? legacy.musicSegments ?? [];
}

function cloneSegment(segment: VideoSegment): VideoSegment {
  return normalizeSubtitleTrackState(
    JSON.parse(JSON.stringify(segment)) as VideoSegment,
  );
}

function cloneBackgroundConfig(
  backgroundConfig: BackgroundConfig,
): BackgroundConfig {
  return JSON.parse(JSON.stringify(backgroundConfig)) as BackgroundConfig;
}

function cloneWebcamConfig(
  webcamConfig: WebcamConfig | null | undefined,
): WebcamConfig | undefined {
  if (!webcamConfig) return undefined;
  return JSON.parse(JSON.stringify(webcamConfig)) as WebcamConfig;
}

function cloneMousePositions(mousePositions: MousePosition[]): MousePosition[] {
  return JSON.parse(JSON.stringify(mousePositions)) as MousePosition[];
}

function cloneCanvasConfig(
  canvasConfig: ProjectCanvasConfig | null | undefined,
): ProjectCanvasConfig {
  return {
    canvasMode: canvasConfig?.canvasMode ?? "auto",
    canvasWidth: canvasConfig?.canvasWidth,
    canvasHeight: canvasConfig?.canvasHeight,
    autoSourceClipId: canvasConfig?.autoSourceClipId ?? null,
  };
}

export function getEffectiveCompositionMode(
  composition: Pick<ProjectComposition, "clips" | "mode"> | null | undefined,
): ProjectCompositionMode {
  if (!composition) return "separate";
  // Single-clip projects must never behave as hidden "unified" compositions,
  // otherwise live background/cursor edits can stop persisting to the root clip.
  return composition.clips.length <= 1 ? "separate" : composition.mode;
}

export function hasAudioSegments(
  composition: Pick<ProjectComposition, "audioSegments"> | null | undefined,
): boolean {
  return getLegacyCompatibleAudioSegments(composition as ProjectComposition | null | undefined).length > 0;
}

export function extractCanvasConfig(
  backgroundConfig: BackgroundConfig,
): ProjectCanvasConfig {
  return {
    canvasMode: backgroundConfig.canvasMode ?? "auto",
    canvasWidth: backgroundConfig.canvasWidth,
    canvasHeight: backgroundConfig.canvasHeight,
    autoSourceClipId: backgroundConfig.autoCanvasSourceId ?? null,
  };
}

export function applyCanvasConfig(
  backgroundConfig: BackgroundConfig,
  canvasConfig: ProjectCanvasConfig | null | undefined,
): BackgroundConfig {
  return {
    ...backgroundConfig,
    canvasMode: canvasConfig?.canvasMode ?? "auto",
    canvasWidth: canvasConfig?.canvasWidth,
    canvasHeight: canvasConfig?.canvasHeight,
    autoCanvasSourceId: canvasConfig?.autoSourceClipId ?? null,
  };
}

export function applyUnifiedPresentationConfig(
  clipBackgroundConfig: BackgroundConfig,
  presentationConfig: BackgroundConfig | null | undefined,
  canvasConfig: ProjectCanvasConfig | null | undefined,
): BackgroundConfig {
  return applyCanvasConfig(
    {
      ...clipBackgroundConfig,
      ...(presentationConfig ?? {}),
    },
    canvasConfig,
  );
}

export function normalizeCompositionClipToCanvas(
  clip: ProjectCompositionClip,
  canvasConfig: ProjectCanvasConfig | null | undefined,
): ProjectCompositionClip {
  const applied = applyCanvasConfig(clip.backgroundConfig, canvasConfig);
  // In auto canvas mode, only the source clip stays "auto". Other clips receive
  // the resolved dimensions as "custom" so they don't re-resolve from their own
  // (different) video dimensions when they become active.
  const isAutoSource =
    canvasConfig?.canvasMode === "auto" &&
    canvasConfig.autoSourceClipId === clip.id;
  if (canvasConfig?.canvasMode === "auto" && !isAutoSource) {
    applied.canvasMode = "custom";
    applied.autoCanvasSourceId = null;
  }
  return { ...clip, backgroundConfig: applied };
}

export function syncCompositionCanvasConfig(
  composition: ProjectComposition,
  canvasConfig: ProjectCanvasConfig | null | undefined,
): ProjectComposition {
  const normalizedCanvasConfig = cloneCanvasConfig(canvasConfig);
  return {
    ...composition,
    globalCanvasConfig: normalizedCanvasConfig,
    clips: composition.clips.map((clip) =>
      normalizeCompositionClipToCanvas(clip, normalizedCanvasConfig),
    ),
    globalPresentationConfig: composition.globalPresentationConfig
      ? applyCanvasConfig(
          composition.globalPresentationConfig,
          normalizedCanvasConfig,
        )
      : composition.globalPresentationConfig,
    globalBackgroundConfig: composition.globalBackgroundConfig
      ? applyCanvasConfig(
          composition.globalBackgroundConfig,
          normalizedCanvasConfig,
        )
      : composition.globalBackgroundConfig,
  };
}

export function createRootCompositionClip(
  project: Pick<
    Project,
    | "id"
    | "name"
    | "duration"
    | "thumbnail"
    | "segment"
    | "backgroundConfig"
    | "webcamConfig"
    | "mousePositions"
    | "recordingMode"
    | "rawVideoPath"
    | "rawMicAudioPath"
    | "rawWebcamVideoPath"
  >,
): ProjectCompositionClip {
  return {
    id: "root",
    role: "root",
    name: project.name,
    duration: project.duration ?? project.segment.trimEnd,
    sourceProjectId: project.id,
    sourceProjectName: project.name,
    thumbnail: project.thumbnail,
    segment: cloneSegment(project.segment),
    backgroundConfig: cloneBackgroundConfig(project.backgroundConfig),
    webcamConfig: cloneWebcamConfig(project.webcamConfig),
    mousePositions: cloneMousePositions(project.mousePositions),
    recordingMode: project.recordingMode,
    rawVideoPath: project.rawVideoPath,
    rawMicAudioPath: project.rawMicAudioPath,
    rawWebcamVideoPath: project.rawWebcamVideoPath,
  };
}

export function createCompositionSnapshotClip(
  project: Project,
): ProjectCompositionClip {
  return {
    id: crypto.randomUUID(),
    role: "snapshot",
    name: project.name,
    duration: project.duration ?? project.segment.trimEnd,
    sourceProjectId: project.id,
    sourceProjectName: project.name,
    thumbnail: project.thumbnail,
    segment: cloneSegment(project.segment),
    backgroundConfig: cloneBackgroundConfig(project.backgroundConfig),
    webcamConfig: cloneWebcamConfig(project.webcamConfig),
    mousePositions: cloneMousePositions(project.mousePositions),
    recordingMode: project.recordingMode,
    rawVideoPath: project.rawVideoPath,
    rawMicAudioPath: project.rawMicAudioPath,
    rawWebcamVideoPath: project.rawWebcamVideoPath,
  };
}

export function ensureProjectComposition(
  project: Pick<
    Project,
    | "id"
    | "name"
    | "duration"
    | "thumbnail"
    | "segment"
    | "backgroundConfig"
    | "webcamConfig"
    | "mousePositions"
    | "recordingMode"
    | "rawVideoPath"
    | "rawMicAudioPath"
    | "rawWebcamVideoPath"
    | "composition"
  >,
): ProjectComposition {
  const rootClip = createRootCompositionClip(project);
  const existing = project.composition;
  const clips = existing?.clips?.length
    ? existing.clips.map((clip) =>
        clip.role === "root" ? { ...clip, ...rootClip, id: clip.id } : clip,
      )
    : [rootClip];
  const hasRoot = clips.some((clip) => clip.role === "root");
  const normalizedClips = hasRoot ? clips : [rootClip, ...clips];
  const selectedClipId =
    existing?.selectedClipId &&
    normalizedClips.some((clip) => clip.id === existing.selectedClipId)
      ? existing.selectedClipId
      : rootClip.id;
  const focusedClipId =
    existing?.focusedClipId &&
    normalizedClips.some((clip) => clip.id === existing.focusedClipId)
      ? existing.focusedClipId
      : selectedClipId;
  let canvasConfig = cloneCanvasConfig(
    existing?.globalCanvasConfig ??
      extractCanvasConfig(project.backgroundConfig),
  );
  if (
    existing?.placeholderVideoForAudio ||
    existing?.placeholderVideoForSubtitles ||
    existing?.timelineOnly
  ) {
    canvasConfig = {
      canvasMode: "custom",
      canvasWidth: 1920,
      canvasHeight: 1080,
      autoSourceClipId: null,
    };
  }
  const hasValidAutoSource =
    !!canvasConfig.autoSourceClipId &&
    normalizedClips.some((clip) => clip.id === canvasConfig.autoSourceClipId);
  const autoSourceClipId =
    canvasConfig.canvasMode === "auto"
      ? hasValidAutoSource
        ? canvasConfig.autoSourceClipId
        : rootClip.id
      : null;
  const mode: ProjectCompositionMode =
    normalizedClips.length <= 1 ? "separate" : (existing?.mode ?? "separate");
  return syncCompositionCanvasConfig(
    {
      mode,
      selectedClipId,
      focusedClipId,
      clips: normalizedClips,
      unifiedSourceClipId:
        existing?.unifiedSourceClipId &&
        normalizedClips.some((clip) => clip.id === existing.unifiedSourceClipId)
          ? existing.unifiedSourceClipId
          : selectedClipId,
      globalCanvasConfig: canvasConfig,
      globalPresentationConfig: existing?.globalPresentationConfig
        ? cloneBackgroundConfig(existing.globalPresentationConfig)
        : existing?.globalBackgroundConfig
          ? cloneBackgroundConfig(existing.globalBackgroundConfig)
          : cloneBackgroundConfig(project.backgroundConfig),
      globalSegment: existing?.globalSegment
        ? cloneSegment(existing.globalSegment)
        : cloneSegment(project.segment),
      globalBackgroundConfig: existing?.globalBackgroundConfig
        ? cloneBackgroundConfig(existing.globalBackgroundConfig)
        : cloneBackgroundConfig(project.backgroundConfig),
      audioSegments: getLegacyCompatibleAudioSegments(existing).map((segment) => ({ ...segment })),
      audioTrackVolumePoints: existing?.audioTrackVolumePoints?.map((point) => ({ ...point })),
      narrationSegments: existing?.narrationSegments?.map((narration) => ({ ...narration })),
      narrationTrackVolumePoints: existing?.narrationTrackVolumePoints?.map((point) => ({ ...point })),
      retainedRemovedClips: existing?.retainedRemovedClips?.filter(
        (retained) => !normalizedClips.some((clip) => clip.id === retained.id),
      ),
      placeholderVideoForAudio: existing?.placeholderVideoForAudio,
      placeholderVideoForSubtitles: existing?.placeholderVideoForSubtitles,
      timelineOnly: existing?.timelineOnly,
    },
    {
      ...canvasConfig,
      autoSourceClipId,
    },
  );
}

/**
 * The background a clip renders with, on the canvas the preview draws it on.
 * Preview (clip loading) and export both resolve clips through this function.
 * In a multi-clip auto-canvas sequence only the auto source resolves the
 * canvas from its own video; every other clip draws on the shared canvas as
 * "custom", so its style pixels are relative to that canvas.
 */
export function getCompositionResolvedBackgroundConfig(
  composition: ProjectComposition,
  clipId: string,
): BackgroundConfig | null {
  const clip = getCompositionClip(composition, clipId);
  if (!clip) return null;
  const resolved = getEffectiveCompositionMode(composition) === "unified"
    ? applyUnifiedPresentationConfig(
        clip.backgroundConfig,
        composition.globalPresentationConfig ??
          composition.globalBackgroundConfig,
        composition.globalCanvasConfig,
      )
    : applyCanvasConfig(clip.backgroundConfig, composition.globalCanvasConfig);
  const autoSourceId = getCompositionAutoSourceClipId(composition);
  if (
    resolved.canvasMode === "auto" &&
    composition.clips.length > 1 &&
    autoSourceId &&
    autoSourceId !== clipId
  ) {
    return { ...resolved, canvasMode: "custom", autoCanvasSourceId: null };
  }
  return resolved;
}

export function getCompositionClipIndex(
  composition: ProjectComposition | null | undefined,
  clipId: string | null | undefined,
): number {
  if (!composition || !clipId) return -1;
  return composition.clips.findIndex((clip) => clip.id === clipId);
}

export function getCompositionRootClipId(
  composition: ProjectComposition | null | undefined,
): string | null {
  if (!composition) return null;
  return composition.clips.find((clip) => clip.role === "root")?.id ?? null;
}

export function getCompositionAutoSourceClipId(
  composition: ProjectComposition | null | undefined,
): string | null {
  if (!composition) return null;
  const configuredClipId = composition.globalCanvasConfig?.autoSourceClipId;
  if (
    configuredClipId &&
    composition.clips.some((clip) => clip.id === configuredClipId)
  ) {
    return configuredClipId;
  }
  return getCompositionRootClipId(composition);
}

export function getCompositionAdjacentClipIds(
  composition: ProjectComposition | null | undefined,
  clipId: string | null | undefined,
): { previousClipId: string | null; nextClipId: string | null } {
  const clipIndex = getCompositionClipIndex(composition, clipId);
  if (!composition || clipIndex < 0) {
    return {
      previousClipId: null,
      nextClipId: null,
    };
  }
  return {
    previousClipId: composition.clips[clipIndex - 1]?.id ?? null,
    nextClipId: composition.clips[clipIndex + 1]?.id ?? null,
  };
}

export function withCompositionSelection(
  composition: ProjectComposition,
  clipId: string,
): ProjectComposition {
  return {
    ...composition,
    selectedClipId: clipId,
    focusedClipId: clipId,
  };
}

export function updateCompositionClip(
  composition: ProjectComposition,
  clipId: string,
  updates: Partial<ProjectCompositionClip>,
): ProjectComposition {
  return {
    ...composition,
    clips: composition.clips.map((clip) => {
      if (clip.id !== clipId) return clip;
      // Synchronizing other clip metadata must not fork a second copy of every cue.
      if (!updates.segment || updates.segment === clip.segment) return { ...clip, ...updates };
      return { ...clip, ...updates, segment: normalizeSubtitleTrackState(updates.segment) };
    }),
  };
}

export function insertCompositionClip(
  composition: ProjectComposition,
  targetClipId: string | null,
  placement: "before" | "after",
  clip: ProjectCompositionClip,
): ProjectComposition {
  const clips = [...composition.clips];
  const targetIndex = targetClipId
    ? clips.findIndex((item) => item.id === targetClipId)
    : -1;
  const insertIndex =
    targetIndex < 0
      ? placement === "before"
        ? 0
        : clips.length
      : placement === "before"
        ? targetIndex
        : targetIndex + 1;
  clips.splice(insertIndex, 0, clip);
  return {
    ...composition,
    mode:
      composition.clips.length === 1
        ? "separate"
        : getEffectiveCompositionMode(composition),
    clips,
    selectedClipId: clip.id,
    focusedClipId: clip.id,
  };
}

export function removeCompositionClip(
  composition: ProjectComposition,
  clipId: string,
): ProjectComposition {
  const removedClip = composition.clips.find((clip) => clip.id === clipId);
  const clips = composition.clips.filter((clip) => clip.id !== clipId);
  const fallbackClipId = clips[0]?.id ?? null;
  return {
    ...composition,
    mode: clips.length <= 1 ? "separate" : getEffectiveCompositionMode(composition),
    clips,
    selectedClipId:
      composition.selectedClipId === clipId
        ? fallbackClipId
        : composition.selectedClipId,
    focusedClipId:
      composition.focusedClipId === clipId
        ? fallbackClipId
        : composition.focusedClipId,
    retainedRemovedClips: removedClip
      ? [
          ...(composition.retainedRemovedClips ?? []).filter(
            (clip) => clip.id !== removedClip.id,
          ),
          removedClip,
        ]
      : composition.retainedRemovedClips,
  };
}

export function setCompositionMode(
  composition: ProjectComposition,
  mode: ProjectCompositionMode,
): ProjectComposition {
  return {
    ...composition,
    mode: composition.clips.length <= 1 ? "separate" : mode,
  };
}

export function getCompositionClip(
  composition: ProjectComposition | null | undefined,
  clipId: string | null | undefined,
): ProjectCompositionClip | null {
  if (!composition || !clipId) return null;
  return composition.clips.find((clip) => clip.id === clipId) ?? null;
}
