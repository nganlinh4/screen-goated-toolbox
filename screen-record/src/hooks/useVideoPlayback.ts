import {
  useState,
  useRef,
  useEffect,
  useEffectEvent,
  useCallback,
  useSyncExternalStore,
} from "react";
import { videoRenderer } from "@/lib/videoRenderer";
import { createVideoController } from "@/lib/videoController";
import { notifyUserError } from "@/lib/userNotifications";
import { PREVIEW_MEDIA_MOUNTED, type PreviewMediaElements } from "@/lib/previewMediaLifecycle";
import { cloneBackgroundConfig } from "@/lib/backgroundConfig";
import { thumbnailGenerator } from "@/lib/thumbnailGenerator";
import { getBaseTimelineThumbnailCount } from "@/lib/timelineThumbnailCount";
import { useTimelineOnlyPlayback } from "@/hooks/useTimelineOnlyPlayback";
import { getLruCacheValue, setLruCacheValue } from "@/lib/boundedCache";
import {
  getPreviewExportFrameRate,
  subscribePreviewExportFrameRate,
} from "@/lib/exportFrameRateStore";
import {
  buildPlaybackRenderOptions,
  getPlaybackRenderBackground,
  getPlaybackRenderSegment,
} from "./videoPlaybackRenderState";
import {
  BackgroundConfig,
  VideoSegment,
  MousePosition,
  WebcamConfig,
} from "@/types/video";

// ============================================================================
// useVideoPlayback
// ============================================================================
interface UseVideoPlaybackProps {
  segment: VideoSegment | null;
  backgroundConfig: BackgroundConfig;
  webcamConfig?: WebcamConfig;
  mousePositionsRef: { current: MousePosition[] };
  isCropping: boolean;
  isTimelineOnly: boolean;
  interactiveBackgroundPreview?: boolean;
}

const MAX_THUMBNAIL_STRIP_CACHE_ENTRIES = 4;

export function useVideoPlayback({
  segment,
  backgroundConfig,
  webcamConfig,
  mousePositionsRef,
  isCropping,
  isTimelineOnly,
  interactiveBackgroundPreview = false,
}: UseVideoPlaybackProps) {
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [isPlaying, setIsPlaying] = useState(false);
  const [isBuffering, setIsBuffering] = useState(false);
  const [isVideoReady, setIsVideoReady] = useState(false);
  const [thumbnails, setThumbnails] = useState<string[]>([]);
  const [currentVideo, setCurrentVideo] = useState<string | null>(null);
  const [currentAudio, setCurrentAudio] = useState<string | null>(null);
  const [currentMicAudio, setCurrentMicAudio] = useState<string | null>(null);
  const [currentWebcamVideo, setCurrentWebcamVideo] = useState<string | null>(
    null,
  );
  const outputFrameRate = useSyncExternalStore(
    subscribePreviewExportFrameRate,
    getPreviewExportFrameRate,
    getPreviewExportFrameRate,
  );

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const webcamVideoRef = useRef<HTMLVideoElement | null>(null);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const micAudioRef = useRef<HTMLAudioElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const tempCanvasRef = useRef<HTMLCanvasElement>(
    document.createElement("canvas"),
  );
  const videoControllerRef = useRef<ReturnType<typeof createVideoController> | undefined>(undefined);
  const currentVideoRef = useRef<string | null>(null);
  const currentAudioRef = useRef<string | null>(null);
  const currentMicAudioRef = useRef<string | null>(null);
  const currentWebcamVideoRef = useRef<string | null>(null);
  const thumbnailRequestIdRef = useRef(0);
  const thumbnailTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const thumbnailCacheRef = useRef<Map<string, string[]>>(new Map());
  const currentTimeRef = useRef(0);

  const getRequestedThumbnailCount = useCallback(
    (thumbnailSegment: VideoSegment | null | undefined) => {
      return getBaseTimelineThumbnailCount(thumbnailSegment);
    },
    [],
  );

  const renderTimelineOnlyFrame = useCallback((time: number) => {
    if (!segment || !videoRef.current || !canvasRef.current) return;
    void videoRenderer.drawFrame({
      video: videoRef.current,
      webcamVideo: webcamVideoRef.current,
      canvas: canvasRef.current,
      tempCanvas: tempCanvasRef.current,
      segment: segment.mediaMode === "timelineOnly" ? segment : { ...segment, mediaMode: "timelineOnly" },
      backgroundConfig: cloneBackgroundConfig(backgroundConfig),
      webcamConfig,
      mousePositions: mousePositionsRef.current,
      currentTime: time,
      outputFrameRate,
      interactiveBackgroundPreview,
    });
  }, [
    backgroundConfig,
    interactiveBackgroundPreview,
    mousePositionsRef,
    segment,
    outputFrameRate,
    webcamConfig,
  ]);

  const renderFrame = useCallback(() => {
    if (!segment || !videoRef.current || !canvasRef.current) return;
    if (isTimelineOnly) {
      renderTimelineOnlyFrame(currentTimeRef.current);
      return;
    }
    if (!videoRef.current.paused) return;

    videoRenderer.drawFrame({
      video: videoRef.current,
      webcamVideo: webcamVideoRef.current,
      canvas: canvasRef.current,
      tempCanvas: tempCanvasRef.current,
      segment: getPlaybackRenderSegment(segment, isCropping),
      backgroundConfig: getPlaybackRenderBackground(backgroundConfig, isCropping),
      webcamConfig,
      mousePositions: mousePositionsRef.current,
      currentTime: videoRef.current.currentTime,
      outputFrameRate,
      interactiveBackgroundPreview,
    });
  }, [
    segment,
    outputFrameRate,
    backgroundConfig,
    webcamConfig,
    interactiveBackgroundPreview,
    isCropping,
    isTimelineOnly,
    renderTimelineOnlyFrame,
  ]);

  const syncPreview = useCallback(() => {
    const video = videoRef.current;
    const canvas = canvasRef.current;
    if (!video || !canvas || !segment) return;
    if (isTimelineOnly) {
      renderTimelineOnlyFrame(currentTimeRef.current);
      return;
    }
    const renderOptions = buildPlaybackRenderOptions({
      segment, backgroundConfig, webcamConfig, mousePositions: mousePositionsRef.current,
      isCropping, outputFrameRate, interactiveBackgroundPreview,
    });
    // The controller schedules one frame when paused. A running loop reads
    // the updated render context on its next frame without restarting playback.
    videoControllerRef.current?.updateRenderOptions(renderOptions);
    videoRenderer.updateRenderContext({
      video,
      webcamVideo: webcamVideoRef.current,
      canvas,
      tempCanvas: tempCanvasRef.current,
      ...renderOptions,
      currentTime: video.currentTime,
    });
  }, [
    backgroundConfig,
    interactiveBackgroundPreview,
    isCropping,
    isTimelineOnly,
    mousePositionsRef,
    outputFrameRate,
    renderTimelineOnlyFrame,
    segment,
    webcamConfig,
  ]);

  // A lazy editor can attach after the render-options effect already ran.
  // Read the latest project without recreating the controller on every edit.
  const syncOnMount = useEffectEvent(syncPreview);
  useEffect(() => {
    let detach: (() => void) | undefined;
    let attachedVideo: HTMLVideoElement | null = null;
    let attachedCanvas: HTMLCanvasElement | null = null;
    const attach = (event?: Event) => {
      const elements = (event as CustomEvent<PreviewMediaElements> | undefined)?.detail;
      if (elements && (elements.video !== videoRef.current || elements.canvas !== canvasRef.current)) return;
      if (!videoRef.current || !canvasRef.current) return;
      if (attachedVideo === videoRef.current && attachedCanvas === canvasRef.current) return;
      detach?.();
      attachedVideo = videoRef.current;
      attachedCanvas = canvasRef.current;
      const controller = createVideoController({
        videoRef: videoRef.current,
        webcamVideoRef: webcamVideoRef.current || undefined,
        deviceAudioRef: audioRef.current || undefined,
        micAudioRef: micAudioRef.current || undefined,
        canvasRef: canvasRef.current,
        tempCanvasRef: tempCanvasRef.current,
        onTimeUpdate: setCurrentTime,
        onPlayingChange: setIsPlaying,
        onBufferingChange: setIsBuffering,
        onVideoReady: setIsVideoReady,
        onDurationChange: setDuration,
        onError: (detail) => notifyUserError("videoPlaybackFailed", detail),
        onMetadataLoaded: () => {
          // Segment updates flow through the editor history (useEditorHistory).
        },
      });
      videoControllerRef.current = controller;
      detach = () => {
        controller.destroy();
        if (videoControllerRef.current === controller) videoControllerRef.current = undefined;
      };
      if (elements) syncOnMount();
    };
    window.addEventListener(PREVIEW_MEDIA_MOUNTED, attach);
    attach();
    return () => { window.removeEventListener(PREVIEW_MEDIA_MOUNTED, attach); detach?.(); };
  }, []);

  const togglePlayPause = useCallback(() => {
    if (isTimelineOnly) {
      setIsPlaying((playing) => !playing);
      return;
    }
    videoControllerRef.current?.togglePlayPause();
  }, [isTimelineOnly]);

  const seek = useCallback((time: number) => {
    if (isTimelineOnly) {
      const safeDuration = Math.max(duration, segment?.trimEnd ?? 0, 0);
      const clamped = Math.max(0, Math.min(time, safeDuration));
      currentTimeRef.current = clamped;
      setCurrentTime(clamped);
      renderTimelineOnlyFrame(clamped);
      return;
    }
    videoControllerRef.current?.seek(time);
  }, [duration, isTimelineOnly, segment?.trimEnd, renderTimelineOnlyFrame]);

  const flushSeek = useCallback(() => {
    if (isTimelineOnly) return;
    videoControllerRef.current?.flushPendingSeek();
  }, [isTimelineOnly]);

  const generateThumbnail = useCallback((): string | undefined => {
    if (!canvasRef.current) return undefined;
    try {
      return canvasRef.current.toDataURL("image/jpeg", 0.5);
    } catch {
      return undefined;
    }
  }, []);

  const getThumbnailCacheKey = useCallback(
    (options?: {
      videoUrl?: string | null;
      filePath?: string;
      segment?: VideoSegment | null;
      thumbnailCount?: number;
    }) => {
      const sourceKey =
        options?.filePath?.trim() ||
        options?.videoUrl?.trim() ||
        currentVideo?.trim() ||
        "";
      const thumbnailSegment = options?.segment ?? segment;
      if (!sourceKey || !thumbnailSegment) return null;
      return JSON.stringify({
        sourceKey,
        thumbnailCount:
          options?.thumbnailCount ??
          getRequestedThumbnailCount(thumbnailSegment),
        trimStart: thumbnailSegment.trimStart,
        trimEnd: thumbnailSegment.trimEnd,
        trimSegments: (thumbnailSegment.trimSegments ?? []).map(
          (trimSegment) => ({
            startTime: trimSegment.startTime,
            endTime: trimSegment.endTime,
          }),
        ),
      });
    },
    [currentVideo, segment],
  );

  const generateThumbnailsForSource = useCallback(
    async (options?: {
      videoUrl?: string | null;
      filePath?: string;
      segment?: VideoSegment | null;
      deferMs?: number;
      thumbnailCount?: number;
    }) => {
      const videoUrl = options?.videoUrl ?? currentVideo;
      const thumbnailSegment = options?.segment ?? segment;
      if (!videoUrl || !thumbnailSegment) return;
      const requestedCount =
        options?.thumbnailCount ?? getRequestedThumbnailCount(thumbnailSegment);
      const requestId = ++thumbnailRequestIdRef.current;
      const cacheKey = getThumbnailCacheKey(options);
      const cachedThumbnails = cacheKey
        ? getLruCacheValue(thumbnailCacheRef.current, cacheKey)
        : undefined;
      if (thumbnailTimerRef.current) {
        clearTimeout(thumbnailTimerRef.current);
        thumbnailTimerRef.current = null;
      }
      if (cachedThumbnails && cachedThumbnails.length > 0) {
        setThumbnails(cachedThumbnails);
      }

      const run = async (attempt: number = 0): Promise<void> => {
        try {
          const sourceDuration = Math.max(duration, thumbnailSegment.trimEnd, 0.001);
          const newThumbnails = await thumbnailGenerator.generateSegmentThumbnails(
            videoUrl,
            thumbnailSegment,
            sourceDuration,
            requestedCount,
            {
              width: 240,
              height: 135,
              quality: 0.72,
              filePath: options?.filePath?.trim() || undefined,
            },
          );
          if (thumbnailRequestIdRef.current !== requestId) return;
          if (newThumbnails.length === 0) {
            throw new Error("No thumbnails were generated");
          }
          if (cacheKey) {
            setLruCacheValue(
              thumbnailCacheRef.current,
              cacheKey,
              newThumbnails,
              MAX_THUMBNAIL_STRIP_CACHE_ENTRIES,
            );
          }
          setThumbnails(newThumbnails);
        } catch (error) {
          if (thumbnailRequestIdRef.current !== requestId) return;
          if (cachedThumbnails && cachedThumbnails.length > 0) {
            setThumbnails(cachedThumbnails);
            return;
          }
          if (attempt < 1) {
            await new Promise((resolve) => window.setTimeout(resolve, 120));
            if (thumbnailRequestIdRef.current !== requestId) return;
            await run(attempt + 1);
            return;
          }
          const fallbackThumbnail = generateThumbnail();
          if (fallbackThumbnail) {
            const fallbackStrip = Array.from(
              { length: Math.max(1, requestedCount) },
              () => fallbackThumbnail,
            );
            if (cacheKey) {
              setLruCacheValue(
                thumbnailCacheRef.current,
                cacheKey,
                fallbackStrip,
                MAX_THUMBNAIL_STRIP_CACHE_ENTRIES,
              );
            }
            setThumbnails(fallbackStrip);
            return;
          }
          console.error("[Thumbnail] Failed to generate thumbnails", error);
        }
      };

      if ((options?.deferMs ?? 0) > 0) {
        thumbnailTimerRef.current = setTimeout(() => {
          thumbnailTimerRef.current = null;
          void run();
        }, options?.deferMs);
        return;
      }

      await run();
    },
    [
      currentVideo,
      duration,
      generateThumbnail,
      getRequestedThumbnailCount,
      getThumbnailCacheKey,
      segment,
    ],
  );

  const generateThumbnails = useCallback(
    async (filePathOverride?: string) => {
      await generateThumbnailsForSource({ filePath: filePathOverride });
    },
    [generateThumbnailsForSource],
  );

  const invalidateThumbnails = useCallback(() => {
    thumbnailRequestIdRef.current += 1;
    if (thumbnailTimerRef.current) {
      clearTimeout(thumbnailTimerRef.current);
      thumbnailTimerRef.current = null;
    }
    setThumbnails([]);
  }, []);

  useEffect(() => {
    return () => {
      if (thumbnailTimerRef.current) {
        clearTimeout(thumbnailTimerRef.current);
      }
      thumbnailCacheRef.current.clear();
    };
  }, []);

  useEffect(() => {
    currentTimeRef.current = currentTime;
  }, [currentTime]);

  useEffect(() => {
    if (!isTimelineOnly || !segment) return;
    const safeDuration = Math.max(segment.trimEnd, duration, 1);
    if (duration !== safeDuration) setDuration(safeDuration);
    setIsVideoReady(true);
    setCurrentVideo(null);
    setThumbnails((current) => current.length ? [] : current);
    if (currentTimeRef.current > safeDuration) {
      currentTimeRef.current = safeDuration;
      setCurrentTime(safeDuration);
    }
  }, [duration, isTimelineOnly, segment]);

  useTimelineOnlyPlayback({
    isTimelineOnly,
    isPlaying,
    segment,
    duration,
    currentTimeRef,
    setCurrentTime,
    setIsPlaying,
    renderFrame: renderTimelineOnlyFrame,
  });

  useEffect(syncPreview, [syncPreview]);

  // Cleanup URLs
  useEffect(() => {
    currentVideoRef.current = currentVideo;
  }, [currentVideo]);

  useEffect(() => {
    currentAudioRef.current = currentAudio;
  }, [currentAudio]);

  useEffect(() => {
    currentMicAudioRef.current = currentMicAudio;
  }, [currentMicAudio]);

  useEffect(() => {
    currentWebcamVideoRef.current = currentWebcamVideo;
  }, [currentWebcamVideo]);

  useEffect(() => {
    return () => {
      if (currentVideoRef.current?.startsWith("blob:")) {
        URL.revokeObjectURL(currentVideoRef.current);
      }
      if (currentAudioRef.current?.startsWith("blob:")) {
        URL.revokeObjectURL(currentAudioRef.current);
      }
      if (currentMicAudioRef.current?.startsWith("blob:")) {
        URL.revokeObjectURL(currentMicAudioRef.current);
      }
      if (currentWebcamVideoRef.current?.startsWith("blob:")) {
        URL.revokeObjectURL(currentWebcamVideoRef.current);
      }
    };
  }, []);

  return {
    currentTime,
    setCurrentTime,
    duration,
    setDuration,
    isPlaying,
    setIsPlaying,
    isBuffering,
    isVideoReady,
    setIsVideoReady,
    thumbnails,
    setThumbnails,
    currentVideo,
    setCurrentVideo,
    currentAudio,
    setCurrentAudio,
    currentMicAudio,
    setCurrentMicAudio,
    currentWebcamVideo,
    setCurrentWebcamVideo,
    videoRef,
    webcamVideoRef,
    audioRef,
    micAudioRef,
    canvasRef,
    tempCanvasRef,
    videoControllerRef,
    renderFrame,
    togglePlayPause,
    seek,
    flushSeek,
    generateThumbnail,
    generateThumbnails,
    generateThumbnailsForSource,
    invalidateThumbnails,
  };
}
