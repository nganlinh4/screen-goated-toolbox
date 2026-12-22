import { useState, useEffect, useId, useMemo } from 'react';
import { useExportDialogDefaults } from '@/hooks/useExportDialogDefaults';
import { MIN_VIDEO_BITRATE_KBPS, MAX_VIDEO_BITRATE_KBPS } from '@/lib/exportEstimator';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { FolderOpen } from '@/components/ui/MaterialIcon';
import { invoke } from '@/lib/ipc';
import { notifyUserError } from '@/lib/userNotifications';
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogBody,
  DialogFooter,
} from '@/components/ui/Dialog';
import { ExportOptions, VideoSegment, BackgroundConfig } from '@/types/video';
import {
  computeResolutionOptions,
  computeGifResolutionOptions,
  computeBitrateSliderBounds,
  getCanvasBaseDimensions,
  resolveExportDimensions,
  estimateExportSize,
  videoExporter,
  type ExportCapabilities,
  type ResolutionOption
} from '@/lib/videoExporter';
import { getTotalTrimDuration } from '@/lib/trimSegments';
import { useSettings } from '@/hooks/useSettings';
import {
  FIXED_EXPORT_FPS_VALUES,
  getSavedExportFpsPreference,
  saveExportFpsPreference,
} from '@/hooks/videoStatePreferences';

const GIF_FPS_VALUES: readonly number[] = [10, 15, 24];

const clampGifFps = (fps: number) => GIF_FPS_VALUES.includes(fps) ? fps : fps <= 10 ? 10 : fps <= 15 ? 15 : 24;

interface ExportDialogProps {
  show: boolean;
  onClose: () => void;
  onExport: () => void;
  exportOptions: ExportOptions;
  setExportOptions: React.Dispatch<React.SetStateAction<ExportOptions>>;
  segment: VideoSegment | null;
  videoRef: React.RefObject<HTMLVideoElement | null>;
  backgroundConfig: BackgroundConfig;
  hasAudio: boolean;
  sourceVideoFps?: number | null;
  trimmedDurationSec?: number;
  clipCount?: number;
  autoCopyEnabled: boolean;
  onToggleAutoCopy: (enabled: boolean) => void;
}

function formatDataSize(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatVideoBitrateKbps(kbps: number): string {
  if (kbps >= 1000) {
    return `${(kbps / 1000).toFixed(1)} Mbps`;
  }
  return `${Math.round(kbps)} kbps`;
}

function formatResolutionPLabel(height: number): string {
  const h = Math.max(1, Math.round(height));
  return `${h}p`;
}

export function ExportDialog({
  show,
  onClose,
  onExport,
  exportOptions,
  setExportOptions,
  segment,
  videoRef,
  backgroundConfig,
  hasAudio,
  sourceVideoFps,
  trimmedDurationSec,
  clipCount = 1,
  autoCopyEnabled,
  onToggleAutoCopy
}: ExportDialogProps) {
  const { t } = useSettings();
  const resolutionLabelId = useId();
  const formatLabelId = useId();
  const frameRateLabelId = useId();
  const [isPickingDir, setIsPickingDir] = useState(false);
  const [exportCapabilities, setExportCapabilities] = useState<ExportCapabilities | null>(null);
  const [capabilityProbeFailed, setCapabilityProbeFailed] = useState(false);
  const [fpsPreference, setFpsPreference] = useState(getSavedExportFpsPreference);

  useEffect(() => {
    if (!show || exportOptions.outputDir) return;

    let cancelled = false;
    invoke<string>('get_default_export_dir')
      .then((dir) => {
        if (dir && !cancelled) {
          setExportOptions(prev => prev.outputDir ? prev : { ...prev, outputDir: dir });
        }
      })
      .catch((e) => console.error('[Export] Failed to get default export dir:', e));
    return () => { cancelled = true; };
  }, [show, exportOptions.outputDir, setExportOptions]);

  useEffect(() => {
    if (!show) return;

    if (
      fpsPreference.mode === 'source' &&
      resolvedSourceFps !== null &&
      fpsPreference.lastResolvedFps !== resolvedSourceFps
    ) {
      const preference = { mode: 'source' as const, lastResolvedFps: resolvedSourceFps };
      setFpsPreference(preference);
      saveExportFpsPreference(preference);
    }

    let cancelled = false;
    setCapabilityProbeFailed(false);

    void videoExporter.getExportCapabilities()
      .then((caps) => {
        if (cancelled) return;
        setExportCapabilities(caps);
      })
      .catch((error) => {
        if (cancelled) return;
        console.warn('[ExportDialog] capability probe failed:', error);
        setCapabilityProbeFailed(true);
      });

    return () => {
      cancelled = true;
    };
  }, [show]);

  const handleBrowseOutputDir = async () => {
    try {
      setIsPickingDir(true);
      const selected = await invoke<string | null>('pick_export_folder', {
        initialDir: exportOptions.outputDir || null,
      });
      if (selected) {
        updateDefaults({ outputDir: selected });
        setExportOptions(prev => ({ ...prev, outputDir: selected }));
      }
    } catch (e) {
      notifyUserError('folderPickerFailed', e);
    } finally {
      setIsPickingDir(false);
    }
  };

  const vidW = videoRef.current?.videoWidth || 1920;
  const vidH = videoRef.current?.videoHeight || 1080;
  const { baseW, baseH } = getCanvasBaseDimensions(vidW, vidH, segment, backgroundConfig);
  const sourceResOptionW = baseW % 2 === 0 ? baseW : Math.max(2, baseW - 1);
  const sourceResOptionH = baseH % 2 === 0 ? baseH : Math.max(2, baseH - 1);
  const nativeSourceFps = typeof sourceVideoFps === 'number' && Number.isFinite(sourceVideoFps) && sourceVideoFps > 0
    ? sourceVideoFps
    : null;
  const resolvedSourceFps = nativeSourceFps !== null
    ? Math.round(nativeSourceFps)
    : null;
  const sourceFpsValue = resolvedSourceFps ?? 60;
  const sourceResLabel = `${sourceResOptionW}×${sourceResOptionH}`;
  const selectedFormat = exportOptions.format === 'gif' ? 'gif' : 'mp4';
  const isGif = selectedFormat === 'gif';
  const updateDefaults = useExportDialogDefaults(show, selectedFormat, baseW, baseH, setExportOptions);
  const mp4FpsChoiceValues = useMemo(
    () => Array.from(new Set([
      ...(fpsPreference.mode === 'fixed' ? [fpsPreference.fps] : []),
      ...FIXED_EXPORT_FPS_VALUES,
    ])).sort((a, b) => a - b),
    [fpsPreference]
  );
  const fpsChoices = isGif
    ? GIF_FPS_VALUES.map((fps) => ({ key: `gif-${fps}`, fps, isSource: false, disabled: false }))
    : [
        { key: 'source', fps: sourceFpsValue, isSource: true, disabled: resolvedSourceFps === null },
        ...mp4FpsChoiceValues.map((fps) => ({ key: `fixed-${fps}`, fps, isSource: false, disabled: false })),
      ];
  const resOptions = (
    isGif
      ? computeGifResolutionOptions(baseW, baseH)
      : computeResolutionOptions(baseW, baseH, vidH)
  ).slice().sort((a, b) => b.width - a.width || b.height - a.height);
  const { width: outW, height: outH } = resolveExportDimensions(exportOptions.width, exportOptions.height, baseW, baseH);
  const suggestedBitrateBounds = computeBitrateSliderBounds(outW, outH, exportOptions.fps);
  const targetVideoBitrateKbps = exportOptions.targetVideoBitrateKbps > 0
    ? Math.max(MIN_VIDEO_BITRATE_KBPS, Math.min(exportOptions.targetVideoBitrateKbps, MAX_VIDEO_BITRATE_KBPS))
    : suggestedBitrateBounds.recommendedKbps;
  const bitrateBounds = {
    ...suggestedBitrateBounds,
    minKbps: Math.max(MIN_VIDEO_BITRATE_KBPS, Math.min(suggestedBitrateBounds.minKbps, targetVideoBitrateKbps)),
    maxKbps: Math.max(suggestedBitrateBounds.maxKbps, targetVideoBitrateKbps),
  };
  const standardBitratePercent = bitrateBounds.maxKbps > bitrateBounds.minKbps
    ? ((bitrateBounds.recommendedKbps - bitrateBounds.minKbps) / (bitrateBounds.maxKbps - bitrateBounds.minKbps)) * 100
    : 0;
  const sourceDuration = videoRef.current?.duration || segment?.trimEnd || 0;
  const resolvedTrimmedDurationSec =
    typeof trimmedDurationSec === 'number'
      ? trimmedDurationSec
      : segment
        ? getTotalTrimDuration(segment, sourceDuration)
        : 0;
  const primaryEstimate = estimateExportSize({
    width: outW,
    height: outH,
    fps: exportOptions.fps,
    format: isGif ? 'gif' : 'mp4',
    targetVideoBitrateKbps,
    trimmedDurationSec: resolvedTrimmedDurationSec,
    hasAudio,
    backgroundConfig,
    segment
  });
  const sizeEstimate = primaryEstimate;
  const wantsTurbo = exportOptions.exportProfile === 'turbo_nv' || exportOptions.preferNvTurbo;
  const turboCodecLabel = (exportOptions.turboCodec || 'hevc').toUpperCase();
  const backendStatus = (() => {
    if (!exportCapabilities && !capabilityProbeFailed) {
      return {
        label: t.exportBackendDetecting,
        detail: '',
        tone: 'text-[var(--outline)]'
      };
    }
    if (capabilityProbeFailed) {
      return {
        label: t.exportBackendCpuX264,
        detail: t.exportBackendProbeFailedFallback,
        tone: 'text-amber-700 dark:text-amber-400'
      };
    }
    if (!exportCapabilities) {
      return {
        label: t.exportBackendCpuX264,
        detail: t.exportBackendNoCapabilityData,
        tone: 'text-amber-700 dark:text-amber-400'
      };
    }
    if (exportCapabilities.pipeline === 'zero_copy_gpu') {
      return {
        label: t.exportBackendZeroCopyGpu,
        detail: t.exportBackendMfH264Encode,
        tone: 'text-emerald-700 dark:text-emerald-400'
      };
    }
    if (wantsTurbo) {
      if (exportCapabilities.nvencAvailable) {
        return {
          label: `${t.exportBackendNvencTurbo} (${turboCodecLabel})`,
          detail: t.exportBackendNvencFallbackIfError,
          tone: 'text-emerald-700 dark:text-emerald-400'
        };
      }
      return {
        label: t.exportBackendCpuX264,
        detail: t.exportBackendNvencUnavailable,
        tone: 'text-amber-700 dark:text-amber-400'
      };
    }
    return {
      label: t.exportBackendCpuX264,
      detail: t.softwareEncode,
      tone: 'text-amber-700 dark:text-amber-400'
    };
  })();

  useEffect(() => {
    if (!show) return;

    // GIF has its own deliberately small FPS set. MP4 resolves the persisted
    // semantic preference only after source metadata exists, so a temporary
    // metadata gap can never turn "match recorded" into fixed 60 FPS.
    setExportOptions((prev) => {
      const gif = (prev.format || 'mp4') === 'gif';
      if (gif) {
        const fps = clampGifFps(prev.fps);
        return prev.fps === fps ? prev : { ...prev, fps };
      }
      const fps = fpsPreference.mode === 'source'
        ? resolvedSourceFps
        : fpsPreference.fps;
      if (fps === null || prev.fps === fps) return prev;
      return { ...prev, fps };
    });
  }, [show, setExportOptions, baseW, baseH, fpsPreference, resolvedSourceFps]);

  useEffect(() => {
    if (!show || exportOptions.format !== 'both') return;
    setExportOptions((prev) => ({ ...prev, format: 'mp4' }));
  }, [show, exportOptions.format, setExportOptions]);

  // Find currently selected resolution key, fall back to original (0x0)
  const selectedKey = `${exportOptions.width}x${exportOptions.height}`;

  return (
    <Dialog open={show} onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent size="max-w-[760px]">
        <DialogHeader>
          <DialogTitle>{t.exportOptions}</DialogTitle>
        </DialogHeader>

        <DialogBody className="export-dialog-body pt-4">
          <div className="export-dialog-grid grid gap-4 md:grid-cols-[minmax(0,1.45fr)_minmax(260px,0.95fr)]">
            <div className="export-dialog-main space-y-4">
              {clipCount > 1 && (
                <div className="export-chain-summary ui-inline-note rounded-2xl px-3 py-2 text-xs">
                  {t.exportChainSummary.replace('{count}', String(clipCount)).replace('{duration}', resolvedTrimmedDurationSec.toFixed(1))}
                </div>
              )}

              <div className="export-resolution-field">
                <div className="mb-2 flex items-center justify-between">
                  <span id={resolutionLabelId} className="text-xs font-medium text-[var(--on-surface-variant)]">{t.resolution}</span>
                </div>
                <div className="resolution-options grid grid-cols-3 gap-2" role="group" aria-labelledby={resolutionLabelId}>
                  {resOptions.map((opt: ResolutionOption) => {
                    const key = `${opt.width}x${opt.height}`;
                    const isSourceOption = !isGif && opt.width === sourceResOptionW && opt.height === sourceResOptionH;
                    const isSelected = selectedKey === key || (!isGif && exportOptions.width === 0 && exportOptions.height === 0 && isSourceOption);
                    return (
                      <button
                        key={key}
                        type="button"
                        aria-pressed={isSelected}
                        onClick={() => updateDefaults(isGif
                          ? { gifWidth: opt.width }
                          : { mp4Height: isSourceOption ? null : opt.height })}
                        className={`resolution-option ui-choice-tile min-h-[72px] rounded-2xl px-3 py-2 text-xs font-semibold flex flex-col items-center justify-center gap-0.5 relative ${
                          isSelected
                            ? 'ui-choice-tile-active text-[var(--on-surface)]'
                            : 'text-[var(--on-surface)]'
                        }`}
                      >
                        {isGif ? (
                          <>
                            <span>{opt.width}w</span>
                            <span className="text-[9px] opacity-70 font-mono">{opt.width}×{opt.height}</span>
                          </>
                        ) : (
                          <>
                            <span>{formatResolutionPLabel(isSourceOption ? sourceResOptionH : opt.height)}</span>
                            <span className="text-[9px] opacity-70 font-mono">
                              {isSourceOption ? sourceResLabel : `${opt.width}×${opt.height}`}
                            </span>
                            <span className={`text-[9px] opacity-70 ${isSourceOption ? 'block' : 'invisible'}`}>
                              {isSourceOption ? t.matchRecorded : '.'}
                            </span>
                          </>
                        )}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="export-compact-options grid gap-4 sm:grid-cols-2">
                <div className="export-format-field">
                  <div className="mb-2 flex items-center justify-between">
                    <span id={formatLabelId} className="text-xs font-medium text-[var(--on-surface-variant)]">{t.exportFormat}</span>
                  </div>
                  <div className="format-options flex gap-2" role="group" aria-labelledby={formatLabelId}>
                    {(['mp4', 'gif'] as const).map(fmt => (
                      <button
                        key={fmt}
                        type="button"
                        aria-pressed={selectedFormat === fmt}
                        onClick={() => {
                          updateDefaults({ format: fmt });
                          setExportOptions(prev => {
                            if (fmt === 'gif') {
                              const fps = clampGifFps(prev.fps);
                              return { ...prev, format: fmt, fps };
                            }
                            const fps = fpsPreference.mode === 'source'
                              ? (resolvedSourceFps ?? prev.fps)
                              : fpsPreference.fps;
                            return { ...prev, format: fmt, fps };
                          });
                        }}
                        className={`format-option ui-chip-button flex-1 rounded-xl py-2 text-xs font-medium ${
                          selectedFormat === fmt
                            ? 'ui-chip-button-active'
                            : ''
                        }`}
                      >
                        {fmt === 'mp4' ? t.exportFormatMp4 : t.exportFormatGif}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="export-fps-field">
                  <div className="mb-2 flex items-center justify-between">
                    <span id={frameRateLabelId} className="text-xs font-medium text-[var(--on-surface-variant)]">{t.frameRate}</span>
                  </div>
                  <div className="fps-options grid grid-cols-3 gap-2" role="group" aria-labelledby={frameRateLabelId}>
                    {fpsChoices.map(({ key, fps, isSource, disabled }) => {
                      const active = isGif
                        ? exportOptions.fps === fps
                        : isSource
                          ? fpsPreference.mode === 'source'
                          : fpsPreference.mode === 'fixed' && fpsPreference.fps === fps;
                      return (
                        <button
                          key={key}
                          type="button"
                          aria-pressed={active}
                          disabled={disabled}
                          onClick={() => {
                            if (isGif) {
                              setExportOptions(prev => ({ ...prev, fps }));
                              return;
                            }
                            const preference = isSource
                              ? { mode: 'source' as const, lastResolvedFps: fps }
                              : { mode: 'fixed' as const, fps };
                            setFpsPreference(preference);
                            saveExportFpsPreference(preference);
                            setExportOptions(prev => ({ ...prev, fps }));
                          }}
                          className={`fps-option ui-chip-button rounded-xl py-2 text-xs font-medium ${
                            active
                              ? 'ui-chip-button-active'
                              : ''
                          }`}
                        >
                          <div className="flex flex-col items-center leading-tight">
                            <span>{isSource && resolvedSourceFps === null ? '… fps' : `${fps} fps`}</span>
                            <span className={`text-[9px] opacity-70 ${isSource ? 'block' : 'invisible'}`}>{isSource ? t.matchRecorded : '.'}</span>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>

              {!isGif && <div className="export-bitrate-field">
                <span className="mb-2 block text-xs text-[var(--on-surface-variant)]">{t.videoBitrate}</span>
                <div className="bitrate-control ui-surface rounded-2xl p-3">
                  <div className="bitrate-display mb-3 flex items-center justify-between gap-3">
                    <span className="text-sm text-[var(--on-surface)] tabular-nums">
                      {formatVideoBitrateKbps(targetVideoBitrateKbps)}
                    </span>
                    <span className="bitrate-range text-[10px] text-[var(--on-surface-variant)] tabular-nums">
                      {formatVideoBitrateKbps(bitrateBounds.minKbps)} - {formatVideoBitrateKbps(bitrateBounds.maxKbps)}
                    </span>
                  </div>
                  <div className="bitrate-slider-row flex items-center gap-3">
                    <input
                      type="range"
                      aria-label={t.videoBitrate}
                      min={bitrateBounds.minKbps}
                      max={bitrateBounds.maxKbps}
                      step={bitrateBounds.stepKbps}
                      value={targetVideoBitrateKbps}
                      onChange={(e) => {
                        const bitrateKbps = Number(e.target.value);
                        updateDefaults({ bitrateKbps });
                        setExportOptions(prev => ({ ...prev, targetVideoBitrateKbps: bitrateKbps }));
                      }}
                      className="flex-1 h-1 rounded-sm"
                    />
                  </div>
                  <div className="bitrate-standard-marker relative mt-1 h-5">
                    <div
                      className="bitrate-standard-line absolute top-0 h-2 w-px bg-[var(--on-surface-variant)]/70"
                      style={{ left: `calc(${standardBitratePercent}% - 0.5px)` }}
                    />
                    <button
                      type="button"
                      aria-pressed={exportOptions.targetVideoBitrateKbps === 0}
                      onClick={() => {
                        updateDefaults({ bitrateKbps: 0 });
                        setExportOptions(prev => ({ ...prev, targetVideoBitrateKbps: 0 }));
                      }}
                      className="bitrate-standard-label absolute top-[8px] -translate-x-1/2 text-[10px] text-[var(--on-surface-variant)] whitespace-nowrap"
                      style={{ left: `${standardBitratePercent}%` }}
                    >
                      {t.standard}
                    </button>
                  </div>
                </div>
              </div>}
            </div>

            <div className="export-dialog-side space-y-4">
              <div className="export-summary-card ui-surface rounded-2xl p-4">
                <div className="mb-3 flex items-start justify-between gap-3">
                  <div>
                    <div className="text-[10px] uppercase tracking-[0.14em] text-[var(--on-surface-variant)]/70">{t.estimatedSize}</div>
                    <div className="mt-1 text-2xl font-semibold text-[var(--on-surface)] tabular-nums">
                      ~{formatDataSize(sizeEstimate.estimatedBytes)}
                    </div>
                  </div>
                  <div className="text-right text-[11px] text-[var(--on-surface-variant)]">
                    <div>{formatResolutionPLabel(outH)}</div>
                    <div>{exportOptions.fps} fps</div>
                  </div>
                </div>
                <div className="grid gap-2 text-[11px] text-[var(--on-surface-variant)]">
                  <div className="flex items-center justify-between gap-3">
                    <span>{t.duration}</span>
                    <span className="tabular-nums text-[var(--on-surface)]">{resolvedTrimmedDurationSec.toFixed(1)}s</span>
                  </div>
                  <div className="flex items-center justify-between gap-3">
                    <span>{t.exportFormat}</span>
                    <span className="text-[var(--on-surface)]">{selectedFormat === 'mp4' ? t.exportFormatMp4 : t.exportFormatGif}</span>
                  </div>
                  {clipCount > 1 && (
                    <div className="flex items-center justify-between gap-3">
                      <span>{t.projects}</span>
                      <span className="text-[var(--on-surface)]">{clipCount}</span>
                    </div>
                  )}
                </div>
                <div className="mt-4 border-t border-[var(--ui-border)] pt-3">
                  <div className="mb-1 text-[10px] uppercase tracking-[0.14em] text-[var(--on-surface-variant)]/70">{t.backendExport}</div>
                  <div className={`text-[11px] font-medium ${backendStatus.tone}`}>
                    {backendStatus.label}
                  </div>
                  {backendStatus.detail ? (
                    <div className="mt-1 text-[10px] text-[var(--on-surface-variant)]">
                      {backendStatus.detail}
                    </div>
                  ) : null}
                </div>
              </div>

              <div className="export-location-card ui-surface rounded-2xl p-4">
                <span className="mb-2 block text-xs text-[var(--on-surface-variant)]">{t.saveLocation}</span>
                <div className="export-location-stack space-y-2">
                  <div
                    className="export-location-value ui-input thin-scrollbar w-full overflow-x-auto whitespace-nowrap rounded-xl px-3 py-2 text-xs text-[var(--on-surface)]"
                    title={exportOptions.outputDir || ''}
                  >
                    {exportOptions.outputDir || '-'}
                  </div>
                  <div className="export-location-actions flex justify-end">
                    <Button
                      variant="outline"
                      onClick={handleBrowseOutputDir}
                      disabled={isPickingDir}
                      className="h-9 rounded-xl text-xs"
                    >
                      <FolderOpen className="w-3.5 h-3.5 mr-1.5" />
                      {isPickingDir ? t.browsing : t.browse}
                    </Button>
                  </div>
                </div>
                <label className="export-auto-copy-toggle mt-3 flex items-center gap-2 text-xs text-[var(--on-surface-variant)] hover:text-[var(--on-surface)] cursor-pointer transition-colors">
                  <Checkbox
                    checked={autoCopyEnabled}
                    onChange={(e) => onToggleAutoCopy(e.target.checked)}
                  />
                  <span>{isGif ? t.autoCopyGifAfterExport : t.autoCopyVideoAfterExport}</span>
                </label>
              </div>
            </div>
          </div>
        </DialogBody>

        <DialogFooter>
          <Button variant="outline" onClick={onClose} className="h-8 rounded-lg text-xs">{t.cancel}</Button>
          <Button
            onClick={onExport}
            disabled={isPickingDir}
            className="export-confirm-btn ui-action-button rounded-lg text-xs h-8"
            data-tone="primary"
            data-active="true"
            data-emphasis="strong"
          >
            {t.exportVideo}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
