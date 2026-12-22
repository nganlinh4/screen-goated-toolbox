import { Button } from "@/components/ui/button";
import { saveCameraDefaults } from "@/lib/recordingDefaults";
import { Checkbox } from "@/components/ui/checkbox";
import { PanelCard } from "@/components/layout/PanelCard";
import { SettingRow } from "@/components/layout/SettingRow";
import { Slider } from "@/components/ui/Slider";
import { useSettings } from "@/hooks/useSettings";
import type { WebcamConfig, WebcamPosition } from "@/types/video";

interface CameraPanelProps {
  webcamConfig: WebcamConfig;
  setWebcamConfig: React.Dispatch<React.SetStateAction<WebcamConfig>>;
  beginBatch: () => void;
  commitBatch: () => void;
}

function ToggleRow({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="camera-toggle-row flex items-center justify-between gap-3 rounded-xl border border-[var(--ui-border)] bg-[var(--ui-surface-2)] px-3 py-2">
      <span className="text-[11px] text-on-surface-variant">{label}</span>
      <Checkbox
        checked={checked}
        onChange={(event) => onChange(event.currentTarget.checked)}
      />
    </label>
  );
}

const POSITION_OPTIONS: WebcamPosition[] = ["topLeft", "topRight", "bottomLeft", "bottomRight"];

export function CameraPanel({ webcamConfig, setWebcamConfig, beginBatch, commitBatch }: CameraPanelProps) {
  const { t } = useSettings();
  const updateConfig = (updates: Partial<WebcamConfig>) => {
    saveCameraDefaults({ ...webcamConfig, ...updates });
    setWebcamConfig((prev) => ({ ...prev, ...updates }));
  };
  return (
    <PanelCard className="camera-panel">
      <h2 className="camera-overlay-title mb-3 text-xs font-medium uppercase tracking-wide text-on-surface-variant">
        {t.cameraSettings}
      </h2>
      <div className="camera-panel-controls space-y-3">
        <ToggleRow
          label={t.cameraShow}
          checked={webcamConfig.visible}
          onChange={(checked) => updateConfig({ visible: checked })}
        />

        <SettingRow label={t.cameraPosition} className="camera-position-field">
          <div className="camera-position-grid grid grid-cols-2 gap-2">
            {POSITION_OPTIONS.map((position) => {
              const isActive = webcamConfig.position === position;
              return (
                <Button
                  key={position}
                  type="button"
                  size="sm"
                  variant={isActive ? "default" : "outline"}
                  className="camera-position-button h-8"
                  onClick={() => updateConfig({ position })}
                  aria-pressed={isActive}
                >
                  {t[position]}
                </Button>
              );
            })}
          </div>
        </SettingRow>

        <ToggleRow
          label={t.cameraMirror}
          checked={webcamConfig.mirror}
          onChange={(checked) => updateConfig({ mirror: checked })}
        />
        <ToggleRow
          label={t.cameraAutoSize}
          checked={webcamConfig.autoSizeDuringZoom}
          onChange={(checked) => updateConfig({ autoSizeDuringZoom: checked })}
        />

        <SettingRow
          label={t.cameraMaxSize}
          valueDisplay={`${Math.round(webcamConfig.maxSizePercent)}%`}
          className="camera-max-size-field"
        >
          <Slider
            min={10}
            max={34}
            step={1}
            value={webcamConfig.maxSizePercent}
            onGestureStart={beginBatch}
            onGestureEnd={commitBatch}
            onChange={(value) =>
              updateConfig({
                maxSizePercent: value,
                minSizePercent: Math.min(value, webcamConfig.minSizePercent),
              })
            }
          />
        </SettingRow>

        <SettingRow
          label={t.cameraMinSize}
          valueDisplay={`${Math.round(webcamConfig.minSizePercent)}%`}
          className="camera-min-size-field"
        >
          <Slider
            min={8}
            max={Math.min(28, webcamConfig.maxSizePercent)}
            step={1}
            value={webcamConfig.minSizePercent}
            disabled={!webcamConfig.autoSizeDuringZoom}
            onGestureStart={beginBatch}
            onGestureEnd={commitBatch}
            onChange={(value) =>
              updateConfig({
                minSizePercent: Math.min(value, webcamConfig.maxSizePercent),
              })
            }
          />
        </SettingRow>

        <SettingRow
          label={t.roundness}
          valueDisplay={`${Math.round(webcamConfig.roundnessPx)}px`}
          className="camera-roundness-field"
        >
          <Slider
            min={0}
            max={80}
            step={1}
            value={webcamConfig.roundnessPx}
            onGestureStart={beginBatch}
            onGestureEnd={commitBatch}
            onChange={(value) => updateConfig({ roundnessPx: value })}
          />
        </SettingRow>

        <SettingRow
          label={t.shadow}
          valueDisplay={`${Math.round(webcamConfig.shadowPx)}px`}
          className="camera-shadow-field"
        >
          <Slider
            min={0}
            max={48}
            step={1}
            value={webcamConfig.shadowPx}
            onGestureStart={beginBatch}
            onGestureEnd={commitBatch}
            onChange={(value) => updateConfig({ shadowPx: value })}
          />
        </SettingRow>
      </div>
    </PanelCard>
  );
}
