import type {
  ImportedAudioSegment,
  NarrationSegment,
  ProjectComposition,
  SubtitleSegment,
  TextSegment,
  VideoSegment,
} from "@/types/video";
import { getVisibleSubtitleSegments } from "@/lib/subtitleTracks";
import { materializeNarrationGroupTakes } from "@/lib/narrationGroupTakes";
import { audioClipEnd, type AudioTiming } from "@/lib/audioSegmentTime";

function maxSegmentEnd(segments: readonly TextSegment[] | readonly SubtitleSegment[] | undefined) {
  let end = 0;
  if (segments) {
    for (const segment of segments) {
      if (Number.isFinite(segment.endTime) && segment.endTime > end) end = segment.endTime;
    }
  }
  return end;
}

function audioLikeEnd(segments: readonly AudioTiming[] | undefined) {
  let end = 0;
  if (segments) {
    for (const segment of segments) {
      const time = audioClipEnd(segment);
      if (Number.isFinite(time) && time > end) end = time;
    }
  }
  return end;
}

export function getImportedAudioEnd(audioSegments: readonly ImportedAudioSegment[] | undefined) {
  return audioLikeEnd(audioSegments);
}

export function getNarrationEnd(narrationSegments: readonly NarrationSegment[] | undefined) {
  return audioLikeEnd(materializeNarrationGroupTakes(narrationSegments));
}

export function getTimelineContentEnd(
  segment: VideoSegment | null | undefined,
  audioSegments?: readonly ImportedAudioSegment[],
  narrationSegments?: readonly NarrationSegment[],
) {
  const audioEnd = getImportedAudioEnd(audioSegments);
  const narrationEnd = getNarrationEnd(narrationSegments);
  if (!segment) return Math.max(1, audioEnd, narrationEnd);
  return Math.max(
    1,
    maxSegmentEnd(segment.textSegments),
    maxSegmentEnd(getVisibleSubtitleSegments(segment)),
    audioEnd,
    narrationEnd,
  );
}

export function resizeSegmentDuration(segment: VideoSegment, duration: number): VideoSegment {
  const safeDuration = Math.max(duration, 1);
  return {
    ...segment,
    trimStart: 0,
    trimEnd: safeDuration,
    trimSegments: [
      {
        id: segment.trimSegments?.[0]?.id ?? crypto.randomUUID(),
        startTime: 0,
        endTime: safeDuration,
      },
    ],
    speedPoints: [
      { time: 0, speed: 1 },
      { time: safeDuration, speed: 1 },
    ],
  };
}

export function resizeCompositionRootDuration(
  composition: ProjectComposition | null | undefined,
  segment: VideoSegment,
  duration: number,
  rawVideoPath?: string,
): ProjectComposition | null {
  if (!composition) return null;
  const safeDuration = Math.max(duration, 1);
  return {
    ...composition,
    clips: composition.clips.map((clip) =>
      clip.id === "root"
        ? {
            ...clip,
            ...(rawVideoPath ? { rawVideoPath } : {}),
            duration: safeDuration,
            segment,
          }
        : clip,
    ),
    globalSegment: composition.globalSegment ? segment : composition.globalSegment,
  };
}
