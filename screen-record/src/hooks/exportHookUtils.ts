import { ExportArtifact, ExportOptions } from "@/types/video";
import { getSavedExportFpsPref } from "./videoStatePreferences";
import { getExportDefaults } from "@/lib/exportPreferences";
import { describeFailure } from "@/lib/failureText";
import type { Translations } from "@/i18n";

export interface NativeVideoMetadataProbe {
  width: number;
  height: number;
  fps: number;
  fpsNum: number;
  fpsDen: number;
}

export function createInitialExportOptions(): ExportOptions {
  const defaults = getExportDefaults();
  return {
    width: 0,
    height: 0,
    fps: getSavedExportFpsPref(),
    targetVideoBitrateKbps: defaults.bitrateKbps,
    speed: 1,
    exportProfile: "turbo_nv",
    preferNvTurbo: true,
    qualityGatePercent: 3,
    turboCodec: "hevc",
    preRenderPolicy: "aggressive",
    outputDir: defaults.outputDir,
    format: defaults.format,
  };
}

/**
 * The export dialog already says "Export failed"; its body names the cause in
 * plain words (disk full, file in use, encoder or GPU unavailable, ...), or
 * the generic sentence when nothing names one. Raw pipeline text is logged by
 * the caller, never shown.
 */
export function getExportFailureMessage(t: Translations, error: unknown): string {
  const { headline, cause } = describeFailure(t, error, t.exportUnknownFailure);
  return cause ?? headline;
}

export function normalizeExportArtifacts(
  result:
    | {
        status?: string;
        path?: string;
        artifacts?: ExportArtifact[];
      }
    | undefined,
): ExportArtifact[] {
  if (Array.isArray(result?.artifacts) && result.artifacts.length > 0) {
    return result.artifacts;
  }
  if (typeof result?.path === "string" && result.path) {
    return [
      {
        format: result.path.toLowerCase().endsWith(".gif") ? "gif" : "mp4",
        path: result.path,
        primary: true,
      },
    ];
  }
  return [];
}
