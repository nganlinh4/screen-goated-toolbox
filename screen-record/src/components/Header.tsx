import { Button } from '@/components/ui/button';
import { Keyboard, X, Download, FolderOpen, Loader2, CircleCheck } from '@/components/ui/MaterialIcon';
import type { Hotkey } from '@/hooks/useAppHooks';
import { formatTime } from '@/utils/helpers';
import { useSettings } from '@/hooks/useSettings';
import { useHeaderStatus } from '@/lib/headerStatus';
import { Tooltip } from '@/components/ui/Tooltip';
import { HeaderBreadcrumbSlot } from '@/components/header/HeaderBreadcrumbSlot';
import { HeaderWindowControls } from '@/components/header/HeaderWindowControls';
import { useWindowMaximized } from '@/components/header/useWindowMaximized';
import { RecordingSettings, type RecordingSettingsProps } from '@/components/header/RecordingSettings';

interface HeaderProps extends RecordingSettingsProps {
  isRecording: boolean;
  recordingDuration: number;
  currentVideo: string | null;
  isProcessing: boolean;
  hotkeys: Hotkey[];
  onRemoveHotkey: (index: number) => void;
  onOpenHotkeyDialog: () => void;
  onExport: () => void;
  rawButtonLabel: string;
  rawButtonPulse: boolean;
  rawButtonDisabled: boolean;
  onOpenRawVideoDialog: () => void;
  onOpenProjects: () => void;
  projectsButtonDisabled?: boolean;
  hideExport?: boolean;
  hideRawVideo?: boolean;
  sequenceBreadcrumb?: React.ReactNode;
  showProjectsDialog?: boolean;
}

export function Header({
  isRecording,
  recordingDuration,
  currentVideo,
  isProcessing,
  hotkeys,
  onRemoveHotkey,
  onOpenHotkeyDialog,
  onExport,
  rawButtonLabel,
  rawButtonPulse,
  rawButtonDisabled,
  onOpenRawVideoDialog,
  onOpenProjects,
  projectsButtonDisabled = false,
  hideExport = false,
  hideRawVideo = false,
  sequenceBreadcrumb,
  showProjectsDialog,
  ...settings
}: HeaderProps) {
  const { t } = useSettings();
  const headerStatus = useHeaderStatus();
  const { isWindowMaximized, scheduleRefresh: refreshWindowMaximized } = useWindowMaximized();

  return (
    <header
      className="app-header bg-[var(--surface)] border-b border-[var(--outline-variant)] select-none h-11 flex items-center justify-between cursor-default relative z-[20]"
      onMouseDown={(e) => {
        // Only the primary button moves or resizes the native window.
        if (e.button !== 0) return;
        const rect = e.currentTarget.getBoundingClientRect();
        const y = e.clientY - rect.top;
        const x = e.clientX - rect.left;
        const w = rect.width;
        if (y <= 5) {
          if (x <= 14) (window as any).ipc.postMessage('resize_nw');
          else if (x >= w - 14) (window as any).ipc.postMessage('resize_ne');
          else (window as any).ipc.postMessage('resize_n');
        } else {
          (window as any).ipc.postMessage('drag_window');
        }
      }}
      onMouseMove={(e) => {
        const rect = e.currentTarget.getBoundingClientRect();
        const y = e.clientY - rect.top;
        if (y <= 5) {
          const x = e.clientX - rect.left;
          const w = rect.width;
          if (x <= 14) e.currentTarget.style.cursor = 'nwse-resize';
          else if (x >= w - 14) e.currentTarget.style.cursor = 'nesw-resize';
          else e.currentTarget.style.cursor = 'ns-resize';
        } else {
          e.currentTarget.style.cursor = '';
        }
      }}
    >
      <div className="header-left flex items-center gap-2 px-4 h-full min-w-0 flex-1">
        {isRecording && (currentVideo || sequenceBreadcrumb) && (
          <span className="header-recording-status shrink-0 text-xs font-medium tabular-nums" role="status">
            {t.rec} · {formatTime(recordingDuration)}
          </span>
        )}
        {headerStatus && (
          <div
            key={headerStatus.id + headerStatus.type}
            className={`header-status-badge flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium shrink-0 animate-in fade-in slide-in-from-left-2 duration-200 ${
              headerStatus.type === 'success'
                ? 'border border-emerald-500/20 bg-emerald-500/10 text-emerald-400'
                : 'border border-[var(--primary-color)]/20 bg-[var(--primary-color)]/10 text-[var(--primary-color)]'
            }`}
          >
            {headerStatus.type === 'success'
              ? <CircleCheck className="w-3 h-3 shrink-0" />
              : <Loader2 className="w-3 h-3 shrink-0 animate-spin" />
            }
            <span className="header-status-message">{(t as Record<string, string>)[headerStatus.messageKey] ?? headerStatus.messageKey}</span>
          </div>
        )}

        {sequenceBreadcrumb && (
          <HeaderBreadcrumbSlot hidden={!!showProjectsDialog}>
            {sequenceBreadcrumb}
          </HeaderBreadcrumbSlot>
        )}
      </div>

      <div className="header-right flex items-center gap-2 h-full pl-2 shrink-0">
        {!isRecording && <div className="hotkey-list flex items-center gap-1.5 max-w-[22vw] overflow-x-auto thin-scrollbar justify-start">
          {hotkeys.map((h, i) => (
            <Button
              key={i}
              onMouseDown={(e) => e.stopPropagation()}
              onClick={() => onRemoveHotkey(i)}
              className="hotkey-chip ui-chip-button px-2 h-6 text-[11px] shrink-0"
              title={t.clickToRemove}
            >
              <span className="truncate max-w-[80px]">{h.name}</span>
              <X className="w-3 h-3 ml-1 shrink-0" />
            </Button>
          ))}
          <Button
            onMouseDown={(e) => e.stopPropagation()}
            onClick={onOpenHotkeyDialog}
            className="add-hotkey-btn ui-toolbar-button px-2 h-6 text-[11px] shrink-0 whitespace-nowrap"
            title={t.addHotkey}
            aria-label={t.addHotkey}
          >
            <Keyboard className="w-3 h-3 mr-1" />
            {t.addHotkey}
          </Button>
        </div>}

        <div className="header-actions flex items-center gap-2">
          {!isRecording && <RecordingSettings {...settings} />}
          {currentVideo && !hideRawVideo && (
            <Button
              onMouseDown={(e) => e.stopPropagation()}
              onClick={onOpenRawVideoDialog}
              disabled={rawButtonDisabled}
              title={rawButtonLabel}
                className={`raw-video-button ui-action-button h-7 text-[11px] font-medium transition-colors ${
                  rawButtonDisabled
                  ? 'ui-toolbar-button text-[var(--on-surface)]/35 cursor-not-allowed'
                  : ''
              } ${rawButtonPulse && !rawButtonDisabled ? 'raw-video-button-pulse' : ''}`}
              data-tone="success"
              data-active={rawButtonDisabled ? "false" : "true"}
              data-emphasis={rawButtonDisabled ? undefined : "strong"}
            >
              <span className="raw-button-label truncate">{rawButtonLabel}</span>
            </Button>
          )}
          {currentVideo && !hideExport && (
            <Tooltip content={t.export} side="bottom">
              <Button
                onMouseDown={(e) => e.stopPropagation()}
                onClick={onExport}
                disabled={isProcessing}
                className={`header-export-button ui-action-button flex items-center px-3 py-1.5 h-7 text-[11px] font-medium transition-all ${
                  isProcessing
                    ? 'bg-[var(--outline-variant)] text-[var(--outline)] cursor-not-allowed'
                    : ''
                }`}
                data-tone="primary"
                data-active={isProcessing ? "false" : "true"}
                data-emphasis={isProcessing ? undefined : "strong"}
              >
                <Download className="w-3.5 h-3.5 mr-1.5" />{t.export}
              </Button>
            </Tooltip>
          )}
          <Button
            variant="ghost"
            size="sm"
            onMouseDown={(e) => e.stopPropagation()}
            onClick={onOpenProjects}
            disabled={projectsButtonDisabled}
            className="projects-button ui-toolbar-button h-7 text-[11px]"
            data-disabled={projectsButtonDisabled ? "true" : undefined}
          >
            <FolderOpen className="w-3.5 h-3.5 mr-1.5" />{t.projects}
          </Button>
        </div>

        <HeaderWindowControls
          isWindowMaximized={isWindowMaximized}
          onMaximizeToggled={refreshWindowMaximized}
          t={t}
        />
      </div>
    </header>
  );
}
