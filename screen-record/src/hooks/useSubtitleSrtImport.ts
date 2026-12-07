import { useCallback, useRef, useState } from "react";
import { importProjectLoadCurrent, importStartOwnerCurrent, type ImportProjectLoadResult, type ImportStartOwner } from './importProjectOwnership';
import { DEFAULT_BACKGROUND_CONFIG } from "@/lib/appUtils";
import { LocalizedError } from "@/lib/failureText";
import { userFailureMessage } from "@/lib/userNotifications";
import { useSettings } from "@/hooks/useSettings";
import { projectManager } from "@/lib/projectManager";
import { createAudioPlaceholderVideo } from "@/lib/mediaServer";
import {
  importSubtitleFileIntoSegment,
  parseSubtitleFile,
  readSubtitleFileText,
  type SubtitleFileFormat,
} from "@/lib/subtitleSrt";
import { createSubtitleTrackStateFromSegments } from "@/lib/subtitleTracks";
import type {
  BackgroundConfig,
  Project,
  SubtitleSegment,
  VideoSegment,
} from "@/types/video";

const SUBTITLE_PLACEHOLDER_BACKGROUND_CONFIG: BackgroundConfig = {
  ...DEFAULT_BACKGROUND_CONFIG,
  canvasMode: "custom",
  canvasWidth: 1920,
  canvasHeight: 1080,
};

export interface SubtitleImportPayload {
  fileName: string;
  content: string;
  format?: SubtitleFileFormat;
  mimeType?: string;
}

interface UseSubtitleImportOpts {
  segment: VideoSegment | null;
  getCurrentSegment?: () => VideoSegment | null;
  duration: number;
  getCurrentProjectId: () => string | null;
  captureStartOwner?: () => ImportStartOwner;
  setSegment: (segment: VideoSegment | null) => void;
  setActivePanel: (panel: "zoom" | "background" | "cursor" | "text" | "subtitles") => void;
  setEditingSubtitleId: (id: string | null) => void;
  onCreateSubtitleProject: (project: Project, owner?: ImportStartOwner) => ImportProjectLoadResult | Promise<ImportProjectLoadResult>;
  onImportedIntoCurrentProject?: (subtitles: SubtitleSegment[]) => void;
  onError?: (message: string) => void;
}

function buildSubtitleImportTraceId() {
  return `subtitle-import-${Date.now().toString(36)}-${Math.random()
    .toString(36)
    .slice(2, 8)}`;
}

function subtitleFileName(raw: string): string {
  const base = raw.split(/[\\/]/).pop() || "Imported Subtitles";
  return base.replace(/\.[^.]+$/, "") || "Imported Subtitles";
}

function subtitleDuration(subtitles: readonly SubtitleSegment[]): number {
  return Math.max(
    ...subtitles.map((subtitle) => subtitle.endTime).filter(Number.isFinite),
    1,
  );
}

function buildSubtitlePlaceholderSegment(
  subtitles: SubtitleSegment[],
  duration: number,
): VideoSegment {
  const safeDuration = Math.max(duration, 1);
  return {
    trimStart: 0,
    trimEnd: safeDuration,
    trimSegments: [
      { id: crypto.randomUUID(), startTime: 0, endTime: safeDuration },
    ],
    zoomKeyframes: [],
    textSegments: [],
    ...createSubtitleTrackStateFromSegments(subtitles),
    speedPoints: [
      { time: 0, speed: 1 },
      { time: safeDuration, speed: 1 },
    ],
    deviceAudioAvailable: false,
    micAudioAvailable: false,
    webcamAvailable: false,
    useCustomCursor: false,
    keystrokeMode: "off",
    keystrokeEvents: [],
    keyboardVisibilitySegments: [],
    keyboardMouseVisibilitySegments: [],
  };
}

export function useSubtitleImport(opts: UseSubtitleImportOpts) {
  const { t } = useSettings();
  const [isImporting, setIsImporting] = useState(false);
  const isImportingRef = useRef(false);

  const createSubtitleProject = useCallback(
    async (
      payload: SubtitleImportPayload,
      subtitles: SubtitleSegment[],
    ) => {
      const duration = subtitleDuration(subtitles);
      const segment = buildSubtitlePlaceholderSegment(subtitles, duration);
      const rootClipId = "root";
      const projectName = subtitleFileName(payload.fileName);
      const placeholder = await createAudioPlaceholderVideo(
        duration,
        buildSubtitleImportTraceId(),
      );
      const project = await projectManager.saveProject({
        name: projectName,
        segment,
        backgroundConfig: { ...SUBTITLE_PLACEHOLDER_BACKGROUND_CONFIG },
        mousePositions: [],
        recordingMode: "imported",
        duration,
        rawVideoPath: placeholder.path,
        composition: {
          mode: "separate",
          selectedClipId: rootClipId,
          focusedClipId: rootClipId,
          globalCanvasConfig: {
            canvasMode: "custom",
            canvasWidth: 1920,
            canvasHeight: 1080,
            autoSourceClipId: null,
          },
          clips: [
            {
              id: rootClipId,
              role: "root",
              name: projectName,
              duration,
              segment,
              backgroundConfig: { ...SUBTITLE_PLACEHOLDER_BACKGROUND_CONFIG },
              mousePositions: [],
              recordingMode: "imported",
              rawVideoPath: placeholder.path,
            },
          ],
          audioSegments: [],
          timelineOnly: false,
          placeholderVideoForSubtitles: true,
        },
      });
      return project;
    },
    [opts],
  );

  const importSubtitlePayloadForProject = useCallback(
    async (
      payload: SubtitleImportPayload,
      expectedProjectId: string | null,
      expectedOwner?: ImportStartOwner,
    ) => {
      const owner = expectedOwner === undefined ? opts.captureStartOwner?.() : expectedOwner;
      if (!importStartOwnerCurrent(owner)) return;
      if (isImportingRef.current) return;
      isImportingRef.current = true;
      setIsImporting(true);
      const traceId = buildSubtitleImportTraceId();
      try {
        if (opts.getCurrentProjectId() !== expectedProjectId || !importStartOwnerCurrent(owner)) {
          throw new LocalizedError("subtitleImportProjectChanged");
        }
        const currentSegment = opts.getCurrentSegment?.() ?? opts.segment;
        if (expectedProjectId && currentSegment) {
          const { segment, subtitles } = importSubtitleFileIntoSegment(
            currentSegment,
            payload,
            opts.duration,
          );
          if (subtitles.length === 0) {
            console.error(`[SubtitleImport:${traceId}] import failed: no valid subtitles found`);
            opts.onError?.(t.subtitleImportEmpty);
            return;
          }
          opts.setSegment(segment);
          opts.setEditingSubtitleId(subtitles[0]?.id ?? null);
          opts.setActivePanel("subtitles");
          opts.onImportedIntoCurrentProject?.(subtitles);
          return;
        }

        const subtitles = parseSubtitleFile(payload, 0);
        if (subtitles.length === 0) {
          console.error(`[SubtitleImport:${traceId}] import failed: no valid subtitles found`);
          opts.onError?.(t.subtitleImportEmpty);
          return;
        }
        const project = await createSubtitleProject(payload, subtitles);
        if (opts.getCurrentProjectId() !== expectedProjectId || !importStartOwnerCurrent(owner)) {
          throw new LocalizedError("subtitleImportProjectChanged");
        }
        if (!importProjectLoadCurrent(await opts.onCreateSubtitleProject(project, owner)) || opts.getCurrentProjectId() !== project.id) return;
        opts.setEditingSubtitleId(subtitles[0]?.id ?? null);
        opts.setActivePanel("subtitles");
      } catch (error) {
        if (error instanceof DOMException && error.name === "AbortError") return;
        opts.onError?.(userFailureMessage(t, `subtitle_import:${traceId}`, error, t.subtitleImportFailed));
      } finally {
        isImportingRef.current = false;
        setIsImporting(false);
      }
    },
    [createSubtitleProject, opts, t],
  );

  const importSubtitlePayload = useCallback(
    async (
      payload: SubtitleImportPayload,
      expectedProjectId = opts.getCurrentProjectId(),
      owner?: ImportStartOwner,
    ) => {
      return importSubtitlePayloadForProject(payload, expectedProjectId, owner);
    },
    [importSubtitlePayloadForProject, opts],
  );

  const importSubtitleSrtFile = useCallback(
    async (file: File) => {
      const expectedProjectId = opts.getCurrentProjectId();
      const owner = opts.captureStartOwner?.();
      if (!importStartOwnerCurrent(owner)) return;
      const content = await readSubtitleFileText(file);
      await importSubtitlePayloadForProject({
        fileName: file.name,
        content,
        mimeType: file.type,
      }, expectedProjectId, owner);
    },
    [importSubtitlePayloadForProject, opts],
  );

  return {
    isImporting,
    importSubtitleFile: importSubtitleSrtFile,
    importSubtitlePayload,
    importSubtitlePayloadForProject,
    importSubtitleSrtFile,
    importSubtitleSrtPayload: importSubtitlePayload,
  };
}

export const useSubtitleSrtImport = useSubtitleImport;
export type SubtitleSrtImportPayload = SubtitleImportPayload;
