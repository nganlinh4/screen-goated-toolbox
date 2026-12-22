import { useEffect, useState, useCallback } from "react";
import { AudioLines, Captions, Film } from '@/components/ui/MaterialIcon';
import { useSettings } from "@/hooks/useSettings";

type DragKind = "video" | "audio" | "subtitle" | "either" | "none";

export interface DragDropOverlayProps {
  disabled?: boolean;
  onDropVideo: (file: File) => void;
  onDropAudio?: (file: File) => void;
  onDropAudios?: (files: File[]) => void;
  onDropSubtitle?: (file: File) => void;
  onDropSubtitleSrt?: (file: File) => void;
}

const AUDIO_EXT_RE = /\.(mp3|wav|m4a|flac|ogg|oga|aac|alac|aiff|aif|wma|opus|mka)$/i;
const SUBTITLE_EXT_RE = /\.(srt|vtt)$/i;
const SUBTITLE_MIME_TYPES = new Set(['application/x-subrip', 'text/vtt']);

function fileLooksLikeAudio(file: File): boolean {
  if (file.type.startsWith("audio/")) return true;
  return AUDIO_EXT_RE.test(file.name);
}

function fileLooksLikeSubtitle(file: File): boolean {
  return SUBTITLE_EXT_RE.test(file.name) || SUBTITLE_MIME_TYPES.has(file.type);
}

function classifyDragItems(items: DataTransferItemList | undefined): DragKind {
  if (!items || items.length === 0) return "none";
  let sawVideo = false;
  let sawAudio = false;
  let sawSubtitle = false;
  for (let i = 0; i < items.length; i += 1) {
    const it = items[i];
    if (it.kind !== "file") continue;
    if (it.type.startsWith("video/")) sawVideo = true;
    else if (it.type.startsWith("audio/")) sawAudio = true;
    else if (SUBTITLE_MIME_TYPES.has(it.type)) sawSubtitle = true;
  }
  const kinds = [sawVideo, sawAudio, sawSubtitle].filter(Boolean).length;
  if (kinds > 1) return "either";
  if (sawVideo) return "video";
  if (sawAudio) return "audio";
  if (sawSubtitle) return "subtitle";
  // Browsers can leave .type empty for some audio files (e.g. m4a). Defer
  // discrimination until drop, where we have the filename to inspect.
  return "either";
}

const VIDEO_EXT_RE = /\.(mp4|mov|webm|mkv|avi|m4v|wmv)$/i;

export function importMediaFiles(
  files: FileList,
  { onDropVideo, onDropAudio, onDropAudios, onDropSubtitle, onDropSubtitleSrt }: DragDropOverlayProps,
) {
  const list = Array.from(files);
  const subtitle = list.find(fileLooksLikeSubtitle);
  const importSubtitle = onDropSubtitle ?? onDropSubtitleSrt;
  if (subtitle && importSubtitle) return importSubtitle(subtitle);
  const video = list.find((file) => file.type.startsWith("video/") ||
    (!fileLooksLikeAudio(file) && VIDEO_EXT_RE.test(file.name)));
  if (video) return onDropVideo(video);
  const audio = list.filter(fileLooksLikeAudio);
  if (audio.length > 1 && onDropAudios) return onDropAudios(audio);
  if (audio.length) onDropAudio?.(audio[0]);
}

export function DragDropOverlay({
  disabled,
  onDropVideo,
  onDropAudio,
  onDropAudios,
  onDropSubtitle,
  onDropSubtitleSrt,
}: DragDropOverlayProps) {
  const { t } = useSettings();
  const [dragCount, setDragCount] = useState(0);
  const [dragKind, setDragKind] = useState<DragKind>("none");
  const isVisible = dragCount > 0 && !disabled;

  const handleDragEnter = useCallback((e: DragEvent) => {
    e.preventDefault();
    if (disabled) return;
    if (!e.dataTransfer?.types.includes("Files")) return;
    setDragCount(c => c + 1);
    setDragKind(classifyDragItems(e.dataTransfer?.items));
  }, [disabled]);

  const handleDragLeave = useCallback((e: DragEvent) => {
    e.preventDefault();
    setDragCount(c => {
      const next = Math.max(0, c - 1);
      if (next === 0) setDragKind("none");
      return next;
    });
  }, []);

  const handleDragOver = useCallback((e: DragEvent) => {
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
  }, []);

  const handleDrop = useCallback((e: DragEvent) => {
    e.preventDefault();
    setDragCount(0);
    setDragKind("none");
    if (disabled) return;

    const files = e.dataTransfer?.files;
    if (!files) return;

    importMediaFiles(files, { onDropVideo, onDropAudio, onDropAudios, onDropSubtitle, onDropSubtitleSrt });
  }, [disabled, onDropVideo, onDropAudio, onDropAudios, onDropSubtitle, onDropSubtitleSrt]);

  useEffect(() => {
    window.addEventListener("dragenter", handleDragEnter);
    window.addEventListener("dragleave", handleDragLeave);
    window.addEventListener("dragover", handleDragOver);
    window.addEventListener("drop", handleDrop);
    return () => {
      window.removeEventListener("dragenter", handleDragEnter);
      window.removeEventListener("dragleave", handleDragLeave);
      window.removeEventListener("dragover", handleDragOver);
      window.removeEventListener("drop", handleDrop);
    };
  }, [handleDragEnter, handleDragLeave, handleDragOver, handleDrop]);

  if (!isVisible) return null;

  const audioCapable = !!onDropAudio;
  const subtitleCapable = !!(onDropSubtitle ?? onDropSubtitleSrt);
  const showAudio = audioCapable && (dragKind === "audio" || dragKind === "either");
  const showSubtitle = subtitleCapable && (dragKind === "subtitle" || dragKind === "either");
  const showVideo = dragKind === "video" || dragKind === "either" || !audioCapable;
  const cta = subtitleCapable && dragKind === "subtitle"
    ? t.dropSubtitleHere
    : audioCapable
    ? dragKind === "audio"
      ? t.dropAudioHere
      : dragKind === "video"
        ? t.dropVideoHere
        : t.dropMediaHere
    : t.dropVideoHere;

  return (
    <div className="drag-drop-overlay fixed inset-0 z-[200] flex items-center justify-center" style={{ background: 'color-mix(in srgb, var(--surface) 70%, transparent)', backdropFilter: 'blur(8px)' }}>
      <div className="drag-drop-content flex flex-col items-center gap-3 p-8 rounded-2xl border-2 border-dashed" style={{ borderColor: 'var(--primary-color)', background: 'color-mix(in srgb, var(--surface) 90%, transparent)' }}>
        <div className="drag-drop-icons flex items-center gap-3">
          {showVideo && <Film className="w-10 h-10" style={{ color: 'var(--primary-color)' }} />}
          {showAudio && <AudioLines className="w-10 h-10" style={{ color: 'var(--primary-color)' }} />}
          {showSubtitle && <Captions className="w-10 h-10" style={{ color: 'var(--primary-color)' }} />}
        </div>
        <p className="text-sm font-medium" style={{ color: 'var(--on-surface)' }}>{cta}</p>
      </div>
    </div>
  );
}
