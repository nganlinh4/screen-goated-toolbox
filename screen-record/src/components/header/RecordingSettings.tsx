import { useEffect, useState, type ReactNode } from "react";
import * as Popover from "@radix-ui/react-popover";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { ChevronDown, Headphones, Mic, Monitor, SelectWindow, Video } from "@/components/ui/MaterialIcon";
import type { MonitorInfo } from "@/hooks/useAppHooks";
import { useCloseOnOutsidePress } from "@/hooks/useCloseOnOutsidePress";
import { useSettings } from "@/hooks/useSettings";
import { getWebcamCaptureEnabled, saveWebcamCaptureEnabled } from "@/lib/recordingDefaults";
import type { RecordingMode } from "@/types/video";
import type { RecordingAudioSelection } from "@/types/recordingAudio";
import { formatMonitorSummary } from "@/utils/helpers";
import { getCombinedFpsOptions, getPerfectFpsOptions } from "./captureFpsOptions";

export interface RecordingSettingsProps {
  recordingMode: RecordingMode;
  onRecordingModeChange: (mode: RecordingMode) => void;
  recordingAudioSelection: RecordingAudioSelection;
  isSelectingRecordingAudioApp: boolean;
  onToggleRecordingDeviceAudio: (enabled: boolean) => void;
  onToggleRecordingMicAudio: (enabled: boolean) => void;
  onSelectAllRecordingDeviceAudio: () => void;
  onRequestRecordingAudioAppSelection: () => void;
  captureSource: "monitor" | "window";
  captureTargetId: string;
  captureFps: number | null;
  monitors: MonitorInfo[];
  onSelectMonitorCapture: (monitorId: string, fps: number | null) => void;
  onSelectWindowCapture: (fps: number | null) => void;
}

function Choice({ active, onClick, children, title, disabled }: {
  active: boolean;
  onClick: () => void;
  children: ReactNode;
  title?: string;
  disabled?: boolean;
}) {
  return (
    <button type="button" aria-pressed={active} title={title} disabled={disabled} onClick={onClick}
      className={`recording-choice ui-segmented-button flex min-h-7 min-w-fit flex-1 items-center justify-center gap-1.5 whitespace-nowrap px-2 py-1 text-[11px] font-medium ${active ? "ui-segmented-button-active" : ""}`}>
      {children}
    </button>
  );
}

function CaptureOptions({ monitors, captureSource, captureTargetId, captureFps, onSelectMonitorCapture,
  onSelectWindowCapture, recordingMode, onRecordingModeChange }: RecordingSettingsProps) {
  const { t } = useSettings();
  const display = captureSource === "monitor";
  const primary = monitors.find((item) => item.is_primary) ?? monitors[0];
  const selected = captureTargetId ? monitors.find((item) => item.id === captureTargetId) : primary;
  const rates = display ? getPerfectFpsOptions(selected?.hz ?? 0) : getCombinedFpsOptions(monitors);
  if (captureFps !== null && !rates.includes(captureFps)) rates.push(captureFps);
  const selectDisplay = (monitor?: MonitorInfo) => {
    const valid = captureFps !== null && getPerfectFpsOptions(monitor?.hz ?? 0).includes(captureFps);
    onSelectMonitorCapture(monitor?.id ?? "", valid ? captureFps : null);
  };
  const setFps = (fps: number | null) => {
    if (display) onSelectMonitorCapture(captureTargetId, fps);
    else onSelectWindowCapture(fps);
  };

  return (
    <div className="capture-options space-y-2.5">
      <div className="capture-source-options ui-segmented flex" role="group" aria-label={t.captureTarget}>
        <Choice active={display} title={t.displayCapture} onClick={() => { if (!display) selectDisplay(primary); }}>
          <Monitor className="capture-display-icon size-4" />{t.displayCaptureShort}
        </Choice>
        <Choice active={!display} onClick={() => onSelectWindowCapture(captureFps)}>
          <SelectWindow className="capture-window-icon size-4" />{t.windowCapture}
        </Choice>
      </div>
      {display && monitors.length > 0 && (
        <div className="capture-display-list flex max-h-36 flex-col gap-1 overflow-y-auto thin-scrollbar">
          {!selected && <p role="alert" className="capture-unavailable text-xs">{t.monitorUnavailable}</p>}
          {monitors.map((monitor) => (
            <button key={monitor.id} type="button" aria-pressed={selected?.id === monitor.id}
              className="capture-monitor-card flex min-h-8 shrink-0 items-center gap-2 rounded-lg px-2 py-1 text-left text-[11px] hover:bg-[var(--ui-hover)] aria-pressed:bg-[var(--ui-surface-2)] aria-pressed:text-[var(--primary-color)]"
              onClick={() => selectDisplay(monitor)}>
              {monitor.thumbnail && monitors.length > 1 &&
                <img className="capture-monitor-thumb h-7 w-12 rounded object-cover" src={monitor.thumbnail} alt="" draggable={false} />}
              <span className="capture-monitor-name flex-1 truncate font-medium">{monitor.name}</span>
              <span className="capture-monitor-info text-on-surface-variant">{formatMonitorSummary(monitor, t)}</span>
            </button>
          ))}
        </div>
      )}
      <div className="capture-fps-row flex items-center gap-3">
        <span className="capture-rate-label text-xs text-on-surface-variant">FPS</span>
        <div className="capture-rate-options ui-segmented flex flex-1 flex-wrap" role="group" aria-label={t.frameRate}>
          <Choice active={captureFps === null} onClick={() => setFps(null)}>{t.autoOption}</Choice>
          {rates.map((fps) => <Choice key={fps} active={captureFps === fps} onClick={() => setFps(fps)}>{fps}</Choice>)}
        </div>
      </div>
      <div className="recording-mode-options ui-segmented flex" role="group" aria-label={t.tabCursor}>
        <Choice active={recordingMode === "withoutCursor"} onClick={() => onRecordingModeChange("withoutCursor")}
          title={t.recordingModeNoCursorDetail}>{t.recordingModeNoCursor}</Choice>
        <Choice active={recordingMode === "withCursor"} onClick={() => onRecordingModeChange("withCursor")}
          title={t.recordingModeWithCursorDetail}>{t.recordingModeWithCursor}</Choice>
      </div>
    </div>
  );
}

function InputOptions(props: RecordingSettingsProps) {
  const { t } = useSettings();
  const audio = props.recordingAudioSelection;
  const [camera, setCamera] = useState(getWebcamCaptureEnabled);
  const deviceApp = audio.deviceMode === "app" ? audio.selectedDeviceApp : null;
  return (
    <div className="recording-input-options mt-3 space-y-1 border-t border-[var(--ui-border)] pt-2">
      <label className="recording-device-row flex min-h-8 cursor-pointer items-center gap-2">
        <Headphones className="recording-device-icon size-4" />
        <span className="recording-device-label flex-1">{t.trackDeviceAudio}</span>
        <Checkbox checked={audio.deviceEnabled} onChange={(event) => props.onToggleRecordingDeviceAudio(event.target.checked)} />
      </label>
      {audio.deviceEnabled && (
        <div className="recording-device-choices ui-segmented flex" role="group" aria-label={t.recordingAudioSource}>
          <Choice active={!deviceApp} onClick={props.onSelectAllRecordingDeviceAudio}>{t.recordingAudioAll}</Choice>
          <Choice active={!!deviceApp} disabled={props.isSelectingRecordingAudioApp}
            title={deviceApp ? t.recordingAudioChangeApp : t.recordingAudioOneApp}
            onClick={props.onRequestRecordingAudioAppSelection}>
            <span className="recording-app-name max-w-32 truncate">
              {props.isSelectingRecordingAudioApp ? t.recordingAudioChoosingApp : deviceApp?.name ?? t.recordingAudioOneApp}
            </span>
          </Choice>
        </div>
      )}
      <label className="recording-mic-row flex min-h-8 cursor-pointer items-center gap-2">
        <Mic className="recording-mic-icon size-4" />
        <span className="recording-mic-label flex-1">{t.trackMicAudio}</span>
        <Checkbox checked={audio.micEnabled} onChange={(event) => props.onToggleRecordingMicAudio(event.target.checked)} />
      </label>
      <label className="recording-webcam-row flex min-h-8 cursor-pointer items-center gap-2">
        <Video className="recording-webcam-icon size-4" />
        <span className="recording-webcam-label flex-1">{t.cameraCapture}</span>
        <Checkbox checked={camera} onChange={(event) => {
          const enabled = event.target.checked;
          saveWebcamCaptureEnabled(enabled);
          setCamera(enabled);
        }} />
      </label>
    </div>
  );
}

export function RecordingSettings(props: RecordingSettingsProps) {
  const { t } = useSettings();
  const [open, setOpen] = useState(false);
  const { triggerRef, contentProps } = useCloseOnOutsidePress(open, () => setOpen(false));
  useEffect(() => {
    if (!open) return;
    const dismiss = () => setOpen(false);
    window.addEventListener("toggle-recording", dismiss, true);
    return () => window.removeEventListener("toggle-recording", dismiss, true);
  }, [open]);

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <Button ref={triggerRef} variant="ghost" size="sm" type="button" className="pre-record-trigger ui-toolbar-button h-7 gap-1 text-[11px]"
          onMouseDown={(event) => event.stopPropagation()}>
          {t.preRecordSettings}<ChevronDown className="pre-record-chevron size-3.5" />
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content align="end" sideOffset={6} collisionPadding={10} aria-label={t.preRecordSettings}
          className="pre-record-settings ui-surface-elevated thin-scrollbar z-[95] max-h-[var(--radix-popover-content-available-height)] w-[348px] max-w-[calc(100vw-20px)] overflow-y-auto overscroll-contain rounded-xl p-3.5 text-xs text-on-surface"
          {...contentProps}
          onMouseDown={(event) => event.stopPropagation()}>
          <CaptureOptions {...props} />
          <InputOptions {...props} />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
