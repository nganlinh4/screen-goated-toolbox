import { Video } from "@/components/ui/MaterialIcon";
import { useSettings } from "@/hooks/useSettings";
import { importMediaFiles, type DragDropOverlayProps } from "./DragDropOverlay";

export function RecordingHint({ media, disabled, shortcut }: {
  media: DragDropOverlayProps;
  disabled: boolean;
  shortcut?: string;
}) {
  const { t } = useSettings();
  return (
    <div className="no-video-state flex flex-col items-center px-6 text-center">
      <Video className="placeholder-video-icon mb-3 size-8 text-[var(--outline-variant)]" />
      <p className="recording-shortcut-hint text-sm font-medium text-on-surface">
        {shortcut ? t.recordingShortcutHint.replace("{key}", shortcut) : t.noVideoSelected}
      </p>
      <p className="recording-drop-hint mt-1 text-xs text-on-surface-variant">{t.startRecordingHint}</p>
      <label className="placeholder-import-btn mt-2 cursor-pointer rounded px-1 py-1 text-[11px] text-[var(--primary-color)] hover:underline">
        {t.importMedia}
        <input type="file" className="recording-media-picker sr-only" disabled={disabled}
          accept="video/*,audio/*,.mkv,.m4v,.srt,.vtt" onChange={(event) => {
            if (event.target.files) importMediaFiles(event.target.files, media);
            event.target.value = "";
          }} />
      </label>
    </div>
  );
}
