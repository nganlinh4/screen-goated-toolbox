import { useState, useRef, useEffect, useCallback } from "react";
import { invoke } from "@/lib/ipc";
import { isCaptureFps } from "@/components/header/captureFpsOptions";
import type { PersistOptions } from "@/hooks/useSequenceComposition";
import {
  DEFAULT_RECORDING_AUDIO_SELECTION,
  normalizeRecordingAudioSelection,
  sanitizeRecordingAudioSelection,
  type RecordingAudioSelection,
} from "@/types/recordingAudio";
import { type RecordingMode, type VideoSegment } from "@/types/video";
import { type MonitorInfo } from "@/hooks/useAppHooks";
import { useSettings } from "@/hooks/useSettings";
import { userFailureMessage } from "@/lib/userNotifications";

export const RECORDING_MODE_KEY = "screen-record-recording-mode-v1";
export const CAPTURE_SOURCE_KEY = "screen-record-capture-source-v1";
export const RECORDING_AUDIO_KEY = "screen-record-recording-audio-v1";

export function getInitialRecordingMode(): RecordingMode {
  try {
    const raw = localStorage.getItem(RECORDING_MODE_KEY);
    if (raw === "withCursor" || raw === "withoutCursor") return raw;
  } catch {
    // ignore
  }
  return "withoutCursor";
}

export function getInitialCaptureSource(): "monitor" | "window" {
  try {
    const raw = localStorage.getItem(CAPTURE_SOURCE_KEY);
    if (raw === "monitor" || raw === "window") return raw;
  } catch {
    // ignore
  }
  return "monitor";
}

export function getInitialRecordingAudioSelection(): RecordingAudioSelection {
  try {
    const raw = localStorage.getItem(RECORDING_AUDIO_KEY);
    if (!raw) return { ...DEFAULT_RECORDING_AUDIO_SELECTION };
    return normalizeRecordingAudioSelection(JSON.parse(raw));
  } catch {
    return { ...DEFAULT_RECORDING_AUDIO_SELECTION };
  }
}

export interface UseRecordingControlsParams {
  monitors: MonitorInfo[];
  getMonitors: () => Promise<MonitorInfo[]>;
  isRecording: boolean;
  startNewRecording: (
    targetId: string,
    recordingMode: RecordingMode,
    targetType: "monitor" | "window",
    fps: number | undefined,
    audioSelection: RecordingAudioSelection,
  ) => Promise<void>;
  setError: (error: string) => void;
  currentProjectId: string | null;
  currentVideo: string | null;
  segment: VideoSegment | null;
  persistCurrentProjectNow: (options?: PersistOptions) => Promise<void>;
  setCurrentRawVideoPath: (path: string) => void;
  setCurrentRawMicAudioPath: (path: string) => void;
  setCurrentRawWebcamVideoPath: (path: string) => void;
  setLastRawSavedPath: (path: string) => void;
  setRawButtonSavedFlash: (flash: boolean) => void;
}

export function useRecordingControls({
  monitors,
  getMonitors,
  isRecording,
  startNewRecording,
  setError,
  currentProjectId,
  currentVideo,
  segment,
  persistCurrentProjectNow,
  setCurrentRawVideoPath,
  setCurrentRawMicAudioPath,
  setCurrentRawWebcamVideoPath,
  setLastRawSavedPath,
  setRawButtonSavedFlash,
}: UseRecordingControlsParams) {
  const { t } = useSettings();
  const [selectedRecordingMode, setSelectedRecordingMode] =
    useState<RecordingMode>(getInitialRecordingMode);
  const [captureSource, setCaptureSource] = useState<"monitor" | "window">(
    getInitialCaptureSource,
  );
  const [recordingAudioSelection, setRecordingAudioSelection] =
    useState<RecordingAudioSelection>(getInitialRecordingAudioSelection);
  const [isSelectingRecordingAudioApp, setIsSelectingRecordingAudioApp] =
    useState(false);
  // An empty preference means primary. "0" is a real display index.
  const [captureTargetId, setCaptureTargetId] = useState(() => {
    try {
      const id = localStorage.getItem("screen-record-capture-target-v1");
      return captureSource === "monitor" && id && /^\d+$/.test(id) ? id : "";
    } catch {
      return "";
    }
  });
  const [captureFps, setCaptureFps] = useState<number | null>(() => {
    try {
      const saved = localStorage.getItem("screen-record-capture-fps-v1");
      const fps = Number(saved);
      return isCaptureFps(fps) ? fps : null;
    } catch {
      return null;
    }
  });
  const captureFpsRef = useRef<number | null>(captureFps);
  const pendingWindowRecordingRef = useRef(false);
  const startPending = useRef(false);
  const audioPickerPending = useRef(false);

  // Persist selectedRecordingMode
  useEffect(() => {
    try {
      localStorage.setItem(RECORDING_MODE_KEY, selectedRecordingMode);
    } catch {
      // ignore persistence failures
    }
  }, [selectedRecordingMode]);

  // Persist captureSource
  useEffect(() => {
    try {
      localStorage.setItem(CAPTURE_SOURCE_KEY, captureSource);
    } catch {
      // ignore persistence failures
    }
  }, [captureSource]);

  // Persist recordingAudioSelection
  useEffect(() => {
    try {
      localStorage.setItem(
        RECORDING_AUDIO_KEY,
        JSON.stringify(
          sanitizeRecordingAudioSelection({
            ...recordingAudioSelection,
            // Process IDs do not survive a relaunch. Never broaden an app-only
            // selection to system-wide recording when that identity expires.
            deviceEnabled: recordingAudioSelection.deviceEnabled && recordingAudioSelection.deviceMode !== "app",
            selectedDeviceApp: null,
          }),
        ),
      );
    } catch {
      // ignore persistence failures
    }
  }, [recordingAudioSelection]);

  // Persist captureTargetId
  useEffect(() => {
    try {
      if (captureTargetId) localStorage.setItem("screen-record-capture-target-v1", captureTargetId);
      else localStorage.removeItem("screen-record-capture-target-v1");
    } catch (error) {
      console.warn("Unable to persist capture target", error);
    }
  }, [captureTargetId]);

  // Persist captureFps
  useEffect(() => {
    try {
      if (captureFps === null)
        localStorage.removeItem("screen-record-capture-fps-v1");
      else
        localStorage.setItem(
          "screen-record-capture-fps-v1",
          captureFps.toString(),
        );
    } catch (error) {
      console.warn("Unable to persist capture frame rate", error);
    }
    captureFpsRef.current = captureFps;
  }, [captureFps]);

  const handleSelectMonitorCapture = useCallback(
    (monitorId: string, fps: number | null) => {
      setCaptureSource("monitor");
      setCaptureFps(fps);
      captureFpsRef.current = fps;
      setCaptureTargetId(monitorId);
    },
    [],
  );

  const handleSelectWindowCapture = useCallback((fps: number | null) => {
    setCaptureSource("window");
    setCaptureFps(fps);
    captureFpsRef.current = fps;
    setCaptureTargetId("");
  }, []);

  const finalizeStartRecording = useCallback(
    async (targetId: string, targetType: "monitor" | "window") => {
      await startNewRecording(
        targetId,
        selectedRecordingMode,
        targetType,
        captureFpsRef.current ?? undefined,
        sanitizeRecordingAudioSelection(recordingAudioSelection),
      );
    },
    [recordingAudioSelection, selectedRecordingMode, startNewRecording],
  );

  const handleToggleRecordingDeviceAudio = useCallback((enabled: boolean) => {
    audioPickerPending.current = false;
    setIsSelectingRecordingAudioApp(false);
    setRecordingAudioSelection((prev) => ({
      ...prev,
      deviceEnabled: enabled,
    }));
  }, []);

  const handleToggleRecordingMicAudio = useCallback((enabled: boolean) => {
    setRecordingAudioSelection((prev) => ({
      ...prev,
      micEnabled: enabled,
    }));
  }, []);

  const handleSelectAllRecordingDeviceAudio = useCallback(() => {
    audioPickerPending.current = false;
    setIsSelectingRecordingAudioApp(false);
    setRecordingAudioSelection((prev) => ({
      ...prev,
      deviceEnabled: true,
      deviceMode: "all",
      selectedDeviceApp: null,
    }));
  }, []);

  const handleRequestRecordingAudioAppSelection = useCallback(async () => {
    if (audioPickerPending.current) return;
    audioPickerPending.current = true;
    setIsSelectingRecordingAudioApp(true);
    try {
      await invoke("show_recording_audio_app_selector");
    } catch (error) {
      console.error("[RecordingAudio] Failed to open app selector:", error);
      audioPickerPending.current = false;
      setIsSelectingRecordingAudioApp(false);
    }
  }, []);

  const handleSelectWindowForRecording = useCallback(
    async (windowId: string) => {
      if (!pendingWindowRecordingRef.current) return;
      pendingWindowRecordingRef.current = false;
      try {
        await finalizeStartRecording(windowId, "window");
      } catch (err) {
        setError(userFailureMessage(t, "start_recording_window", err, t.recordingStartFailed));
      }
    },
    [finalizeStartRecording, setError, t],
  );

  const handleStartRecording = useCallback(async () => {
    if (isRecording || pendingWindowRecordingRef.current || startPending.current || audioPickerPending.current) return;
    startPending.current = true;
    try {
      if (currentProjectId && segment) {
        let committed = false;
        try {
          await persistCurrentProjectNow({
            expectedProjectId: currentProjectId,
            refreshList: false,
            includeMedia: false,
            throwOnError: true,
            onCommitted: () => { committed = true; },
          });
        } catch {
          setError(t.projectSaveFailed);
          return;
        }
        if (!committed) {
          setError(t.projectSaveFailed);
          return;
        }
      }
      if (!currentVideo && !segment) {
        setCurrentRawVideoPath("");
        setCurrentRawMicAudioPath("");
        setCurrentRawWebcamVideoPath("");
        setLastRawSavedPath("");
      }
      setRawButtonSavedFlash(false);

      let finalTargetId = captureTargetId;
      if (captureSource === "monitor") {
        const monitorList =
          monitors.length > 0 ? monitors : await getMonitors();
        if (finalTargetId && !monitorList.some((m) => m.id === finalTargetId)) {
          setError(t.monitorUnavailable);
          return;
        }
        if (!finalTargetId) {
          const primary = monitorList.find((m) => m.is_primary) ?? monitorList[0];
          finalTargetId = primary?.id ?? "0";
        }
      }

      if (captureSource === "window") {
        pendingWindowRecordingRef.current = true;
        try {
          await invoke("show_window_selector");
        } catch (err) {
          pendingWindowRecordingRef.current = false;
          throw err;
        }
        return;
      }

      await finalizeStartRecording(finalTargetId, captureSource);
    } catch (err) {
      setError(userFailureMessage(t, "start_recording", err, t.recordingStartFailed));
    } finally {
      startPending.current = false;
    }
  }, [
    isRecording,
    currentProjectId,
    currentVideo,
    segment,
    persistCurrentProjectNow,
    captureSource,
    captureTargetId,
    monitors,
    getMonitors,
    finalizeStartRecording,
    setError,
    t,
    setCurrentRawVideoPath,
    setCurrentRawMicAudioPath,
    setCurrentRawWebcamVideoPath,
    setLastRawSavedPath,
    setRawButtonSavedFlash,
  ]);

  // Listen for window selections dispatched by the native overlay via IPC.
  useEffect(() => {
    const handler = (event: Event) => {
      const { windowId } = (event as CustomEvent<{ windowId: string }>).detail;
      void handleSelectWindowForRecording(windowId);
    };
    window.addEventListener("external-window-selected", handler);
    return () =>
      window.removeEventListener("external-window-selected", handler);
  }, [handleSelectWindowForRecording]);

  useEffect(() => {
    const handler = () => {
      pendingWindowRecordingRef.current = false;
    };
    window.addEventListener("external-window-selection-cancelled", handler);
    return () =>
      window.removeEventListener(
        "external-window-selection-cancelled",
        handler,
      );
  }, []);

  // recording-audio-app-selected IPC event
  useEffect(() => {
    const handler = (event: Event) => {
      const detail = (
        event as CustomEvent<{ pid: number; appName: string }>
      ).detail;
      if (!audioPickerPending.current) return;
      audioPickerPending.current = false;
      setIsSelectingRecordingAudioApp(false);
      if (!detail || !Number.isSafeInteger(detail.pid) || detail.pid <= 0 || detail.pid > 0xffffffff) return;
      setRecordingAudioSelection((prev) => ({
        ...prev,
        deviceEnabled: true,
        deviceMode: "app",
        selectedDeviceApp: {
          pid: detail.pid,
          name: detail.appName?.trim() || `PID ${detail.pid}`,
        },
      }));
    };
    window.addEventListener("external-recording-audio-app-selected", handler);
    return () => {
      window.removeEventListener(
        "external-recording-audio-app-selected",
        handler,
      );
    };
  }, []);

  // recording-audio-app-selection-cancelled IPC event
  useEffect(() => {
    const handler = () => {
      audioPickerPending.current = false;
      setIsSelectingRecordingAudioApp(false);
    };
    window.addEventListener(
      "external-recording-audio-app-selection-cancelled",
      handler,
    );
    return () => {
      window.removeEventListener(
        "external-recording-audio-app-selection-cancelled",
        handler,
      );
    };
  }, []);

  return {
    selectedRecordingMode,
    setSelectedRecordingMode,
    captureSource,
    setCaptureSource,
    captureTargetId,
    setCaptureTargetId,
    captureFps,
    setCaptureFps,
    captureFpsRef,
    recordingAudioSelection,
    setRecordingAudioSelection,
    isSelectingRecordingAudioApp,
    setIsSelectingRecordingAudioApp,
    pendingWindowRecordingRef,
    handleSelectMonitorCapture,
    handleSelectWindowCapture,
    finalizeStartRecording,
    handleToggleRecordingDeviceAudio,
    handleToggleRecordingMicAudio,
    handleSelectAllRecordingDeviceAudio,
    handleRequestRecordingAudioAppSelection,
    handleStartRecording,
  };
}
