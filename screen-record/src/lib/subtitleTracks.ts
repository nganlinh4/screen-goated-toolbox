import type {
  SubtitleChainItem,
  SubtitleSegment,
  SubtitleTrack,
  SubtitleViewState,
  VideoSegment,
} from '@/types/video';
import { getSubtitleLanguageLabel } from '@/lib/subtitleLanguageOptions';
import { cloneSubtitleSegment, cloneSubtitleSegments } from '@/lib/subtitleTrackFragments';

export const ORIGINAL_SUBTITLE_TRACK_ID = 'subtitle-track-original';
/** Prefix of the non-active tracks that keep captions recovered from older saved projects. */
export const RECOVERED_SUBTITLE_TRACK_PREFIX = 'subtitle-track-recovered:';

export function buildSubtitleTrackLabel(index: number): string {
  let value = Math.max(0, Math.floor(index));
  let label = '';
  do {
    label = String.fromCharCode(65 + (value % 26)) + label;
    value = Math.floor(value / 26) - 1;
  } while (value >= 0);
  return label;
}

function sanitizeTrackIdPart(value: string): string {
  return value
    .trim()
    .toLocaleLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '') || 'translation';
}

export function getTranslationSubtitleTrackId(targetLanguage: string): string {
  return `subtitle-track-translation-${sanitizeTrackIdPart(targetLanguage)}`;
}

export function buildDefaultSubtitleCustomChain(): SubtitleChainItem[] {
  return [{ type: 'track', trackId: ORIGINAL_SUBTITLE_TRACK_ID }];
}

export function createSubtitleTrackStateFromSegments(
  segments: readonly SubtitleSegment[] = [],
): Pick<VideoSegment, 'subtitleTracks' | 'activeSubtitleView' | 'subtitleCustomChain' | 'subtitleSegments'> {
  const originalTrack: SubtitleTrack = {
    id: ORIGINAL_SUBTITLE_TRACK_ID,
    kind: 'original',
    slotLabel: null,
    targetLanguage: null,
    segments: cloneSubtitleSegments(segments),
  };
  return {
    subtitleTracks: [originalTrack],
    activeSubtitleView: {
      kind: 'track',
      trackId: ORIGINAL_SUBTITLE_TRACK_ID,
    },
    subtitleCustomChain: buildDefaultSubtitleCustomChain(),
    subtitleSegments: cloneSubtitleSegments(originalTrack.segments),
  };
}

function sortSubtitleTracks(tracks: readonly SubtitleTrack[]): SubtitleTrack[] {
  return [...tracks].sort((left, right) => {
    if (left.kind === 'original' && right.kind !== 'original') return -1;
    if (left.kind !== 'original' && right.kind === 'original') return 1;
    const leftLabel = left.kind === 'translation'
      ? getSubtitleTrackLabel(left)
      : '';
    const rightLabel = right.kind === 'translation'
      ? getSubtitleTrackLabel(right)
      : '';
    return leftLabel.localeCompare(rightLabel);
  });
}

function ensureOriginalTrack(tracks: readonly SubtitleTrack[], legacySegments: SubtitleSegment[]): SubtitleTrack[] {
  if (tracks.some((track) => track.id === ORIGINAL_SUBTITLE_TRACK_ID)) {
    return [...tracks];
  }
  return [
    {
      id: ORIGINAL_SUBTITLE_TRACK_ID,
      kind: 'original',
      slotLabel: null,
      targetLanguage: null,
      segments: legacySegments,
    },
    ...tracks,
  ];
}

function normalizeTrackSegments(track: SubtitleTrack): SubtitleTrack {
  return {
    ...track,
    segments: cloneSubtitleSegments(track.segments ?? []),
  };
}

function readTracks(segment: VideoSegment): SubtitleTrack[] {
  const legacySegments = Array.isArray(segment.subtitleSegments)
    ? segment.subtitleSegments
    : [];
  const sourceTracks = Array.isArray(segment.subtitleTracks)
    ? segment.subtitleTracks.map((track) => track.segments ? track : { ...track, segments: [] })
    : [];
  return sortSubtitleTracks(ensureOriginalTrack(sourceTracks, legacySegments));
}

function normalizeActiveView(tracks: readonly SubtitleTrack[], activeView?: SubtitleViewState): SubtitleViewState {
  if (activeView?.kind === 'custom') {
    return { kind: 'custom' };
  }
  const requestedTrackId = activeView?.trackId;
  const resolvedTrack = tracks.find((track) => track.id === requestedTrackId)
    ?? tracks.find((track) => track.id === ORIGINAL_SUBTITLE_TRACK_ID)
    ?? tracks[0]
    ?? null;
  return {
    kind: 'track',
    trackId: resolvedTrack?.id ?? ORIGINAL_SUBTITLE_TRACK_ID,
  };
}

function normalizeCustomChain(
  tracks: readonly SubtitleTrack[],
  chain: readonly SubtitleChainItem[] | undefined,
): SubtitleChainItem[] {
  if (!Array.isArray(chain) || chain.length === 0) {
    return buildDefaultSubtitleCustomChain();
  }
  const availableTrackIds = new Set(tracks.map((track) => track.id));
  const filtered = chain.filter((item) =>
    item.type === 'delimiter' || availableTrackIds.has(item.trackId),
  );
  return filtered.length > 0 ? filtered : buildDefaultSubtitleCustomChain();
}

function buildCustomSubtitleSegments(
  tracks: readonly SubtitleTrack[],
  chain: readonly SubtitleChainItem[],
): SubtitleSegment[] {
  const tracksById = new Map(tracks.map((track) => [track.id, track]));
  const originalTrack = tracksById.get(ORIGINAL_SUBTITLE_TRACK_ID) ?? tracks[0];
  if (!originalTrack) return [];
  const textByTrackAndSegment = new Map(
    tracks.map((track) => [
      track.id,
      new Map(track.segments.map((segment) => [segment.id, segment.text.trim()])),
    ]),
  );
  return originalTrack.segments.map((segment) => {
    const originalText = segment.text;
    let text = '';
    for (const item of chain) {
      if (item.type === 'delimiter') {
        text += item.value ?? '';
        continue;
      }
      const translated = textByTrackAndSegment
        .get(item.trackId)
        ?.get(segment.id);
      text += translated || originalText;
    }
    return {
      ...cloneSubtitleSegment(segment),
      text,
    };
  });
}

const visibleSubtitleCache = new WeakMap<VideoSegment, SubtitleSegment[]>();

export function normalizeSubtitleTrackState(segment: VideoSegment): VideoSegment {
  const subtitleTracks = readTracks(segment).map(normalizeTrackSegments);
  const activeSubtitleView = normalizeActiveView(subtitleTracks, segment.activeSubtitleView);
  const subtitleCustomChain = normalizeCustomChain(subtitleTracks, segment.subtitleCustomChain);
  const activeTrack = subtitleTracks.find((track) => track.id === activeSubtitleView.trackId)
    ?? subtitleTracks[0]
    ?? null;
  const subtitleSegments = activeSubtitleView.kind === 'custom'
    ? buildCustomSubtitleSegments(subtitleTracks, subtitleCustomChain)
    : cloneSubtitleSegments(activeTrack?.segments ?? []);
  return {
    ...segment,
    subtitleTracks,
    activeSubtitleView,
    subtitleCustomChain,
    subtitleSegments,
  };
}

export function getSubtitleTracks(segment: VideoSegment | null | undefined): SubtitleTrack[] {
  if (!segment) return [];
  if (
    Array.isArray(segment.subtitleTracks) &&
    segment.subtitleTracks.some((track) => track.id === ORIGINAL_SUBTITLE_TRACK_ID)
  ) {
    return segment.subtitleTracks;
  }
  // Like canonical tracks, legacy cues are borrowed for reads. Only an
  // explicit normalization needs independently editable track snapshots.
  return readTracks(segment);
}

export function getOriginalSubtitleTrack(segment: VideoSegment | null | undefined): SubtitleTrack | null {
  return getSubtitleTracks(segment).find((track) => track.id === ORIGINAL_SUBTITLE_TRACK_ID) ?? null;
}

export function getSubtitleTrack(
  segment: VideoSegment | null | undefined,
  trackId: string | null | undefined,
): SubtitleTrack | null {
  if (!trackId) return null;
  return getSubtitleTracks(segment).find((track) => track.id === trackId) ?? null;
}

export function findTranslationTrackByLanguage(
  segment: VideoSegment | null | undefined,
  targetLanguage: string | null | undefined,
): SubtitleTrack | null {
  if (!targetLanguage) return null;
  return getSubtitleTracks(segment).find(
    (track) => track.kind === 'translation' && track.targetLanguage === targetLanguage,
  ) ?? null;
}

export function getActiveSubtitleView(segment: VideoSegment | null | undefined): SubtitleViewState {
  if (!segment) {
    return { kind: 'track', trackId: ORIGINAL_SUBTITLE_TRACK_ID };
  }
  if (segment.activeSubtitleView) {
    return segment.activeSubtitleView;
  }
  return normalizeActiveView(getSubtitleTracks(segment));
}

export function getActiveSubtitleTrack(segment: VideoSegment | null | undefined): SubtitleTrack | null {
  const activeView = getActiveSubtitleView(segment);
  if (activeView.kind !== 'track') return null;
  return getSubtitleTrack(segment, activeView.trackId) ?? getOriginalSubtitleTrack(segment);
}

export function getVisibleSubtitleSegments(segment: VideoSegment | null | undefined): SubtitleSegment[] {
  if (!segment) return [];
  const hasCanonicalTracks =
    Array.isArray(segment.subtitleTracks) &&
    segment.subtitleTracks.some((track) => track.id === ORIGINAL_SUBTITLE_TRACK_ID);
  if (!hasCanonicalTracks && Array.isArray(segment.subtitleSegments)) {
    return segment.subtitleSegments;
  }
  const cached = visibleSubtitleCache.get(segment);
  if (cached) return cached;
  const tracks = getSubtitleTracks(segment);
  const activeSubtitleView = normalizeActiveView(tracks, segment.activeSubtitleView);
  const visible = activeSubtitleView.kind === 'custom'
    ? buildCustomSubtitleSegments(
        tracks,
        normalizeCustomChain(tracks, segment.subtitleCustomChain),
      )
    : (
        tracks.find((track) => track.id === activeSubtitleView.trackId)
          ?? tracks.find((track) => track.id === ORIGINAL_SUBTITLE_TRACK_ID)
          ?? tracks[0]
      )?.segments ?? [];
  visibleSubtitleCache.set(segment, visible);
  return visible;
}

export function setActiveSubtitleTrackView(segment: VideoSegment, trackId: string): VideoSegment {
  return normalizeSubtitleTrackState({
    ...segment,
    activeSubtitleView: {
      kind: 'track',
      trackId,
    },
  });
}

export function setActiveSubtitleCustomView(segment: VideoSegment): VideoSegment {
  return normalizeSubtitleTrackState({
    ...segment,
    activeSubtitleView: { kind: 'custom' },
  });
}

export function updateAllSubtitleTracks(
  segment: VideoSegment,
  updater: (track: SubtitleTrack) => SubtitleTrack,
): VideoSegment {
  const normalized = normalizeSubtitleTrackState(segment);
  return normalizeSubtitleTrackState({
    ...normalized,
    subtitleTracks: normalized.subtitleTracks?.map(updater),
  });
}

export function upsertSubtitleTrack(segment: VideoSegment, nextTrack: SubtitleTrack): VideoSegment {
  const normalized = normalizeSubtitleTrackState(segment);
  const currentTracks = normalized.subtitleTracks ?? [];
  const existingIndex = currentTracks.findIndex((track) => track.id === nextTrack.id);
  const subtitleTracks = existingIndex >= 0
    ? currentTracks.map((track) => (track.id === nextTrack.id ? normalizeTrackSegments(nextTrack) : track))
    : sortSubtitleTracks([...currentTracks, normalizeTrackSegments(nextTrack)]);
  return normalizeSubtitleTrackState({
    ...normalized,
    subtitleTracks,
  });
}

/**
 * Removes a track's items from a custom chain together with the separator that
 * joined each one to a neighbouring track. A chain left without any track
 * would show only delimiters, so it falls back to the default chain.
 */
function removeTrackFromCustomChain(
  chain: readonly SubtitleChainItem[],
  trackId: string,
): SubtitleChainItem[] {
  const items = [...chain];
  const isTrack = (item: SubtitleChainItem | undefined) => item?.type === 'track';
  const indexOfRemoved = () => items.findIndex((item) => item.type === 'track' && item.trackId === trackId);
  for (let index = indexOfRemoved(); index !== -1; index = indexOfRemoved()) {
    const separatorAfter = items[index + 1]?.type === 'delimiter' && items.slice(index + 2).some(isTrack);
    const separatorBefore = items[index - 1]?.type === 'delimiter' && items.slice(0, index - 1).some(isTrack);
    if (separatorAfter) items.splice(index, 2);
    else if (separatorBefore) items.splice(index - 1, 2);
    else items.splice(index, 1);
  }
  return items.some(isTrack) ? items : buildDefaultSubtitleCustomChain();
}

export function removeSubtitleTrack(segment: VideoSegment, trackId: string): VideoSegment {
  if (trackId === ORIGINAL_SUBTITLE_TRACK_ID) {
    return normalizeSubtitleTrackState(segment);
  }
  const normalized = normalizeSubtitleTrackState(segment);
  return normalizeSubtitleTrackState({
    ...normalized,
    subtitleTracks: (normalized.subtitleTracks ?? []).filter((track) => track.id !== trackId),
    subtitleCustomChain: removeTrackFromCustomChain(normalized.subtitleCustomChain ?? [], trackId),
  });
}

export function setSubtitleCustomChain(
  segment: VideoSegment,
  subtitleCustomChain: SubtitleChainItem[],
): VideoSegment {
  return normalizeSubtitleTrackState({
    ...segment,
    subtitleCustomChain,
  });
}

export function createTranslationTrack(
  segment: VideoSegment,
  targetLanguage: string,
  slotLabel?: string | null,
): SubtitleTrack {
  const originalTrack = getOriginalSubtitleTrack(segment);
  return {
    id: getTranslationSubtitleTrackId(targetLanguage),
    kind: 'translation',
    slotLabel: slotLabel ?? null,
    targetLanguage,
    segments: cloneSubtitleSegments(originalTrack?.segments ?? []),
  };
}

export function getSubtitleTrackLabel(track: SubtitleTrack): string {
  if (track.kind === 'original') return 'Original';
  if (track.id.startsWith(RECOVERED_SUBTITLE_TRACK_PREFIX)) return track.slotLabel || 'Recovered';
  if (track.targetLanguage) {
    return getSubtitleLanguageLabel(track.targetLanguage);
  }
  return 'Translation';
}
