import type { ImportedAudioSegment } from '@/types/video';

/** The playback rate used to map source-audio seconds to timeline seconds. */
export function audioSegmentPlaybackRate(rate: number | undefined): number {
  return typeof rate === 'number' && Number.isFinite(rate) && rate > 0 ? rate : 1;
}

export type AudioTiming = Pick<ImportedAudioSegment, 'startTime' | 'inPoint' | 'outPoint' | 'playbackRate'>;

export function audioClipEnd(segment: AudioTiming): number {
  const trimmed = Math.max(segment.outPoint - segment.inPoint, 0);
  return segment.startTime + trimmed / audioSegmentPlaybackRate(segment.playbackRate);
}

export function appendAudioSegments(
  existing: readonly ImportedAudioSegment[],
  incoming: readonly ImportedAudioSegment[],
): ImportedAudioSegment[] {
  let cursor = existing.reduce((end, segment) => Math.max(end, audioClipEnd(segment)), 0);
  const placed = incoming.map((segment) => {
    const next = { ...segment, startTime: cursor };
    cursor = audioClipEnd(next);
    return next;
  });
  return [...existing, ...placed];
}
