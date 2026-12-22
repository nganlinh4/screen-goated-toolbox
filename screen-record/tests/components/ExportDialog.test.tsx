import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ExportDialog } from "@/components/dialogs/ExportDialog";
import { invoke } from "@/lib/ipc";
import { videoExporter } from "@/lib/videoExporter";
import { getExportDefaults } from "@/lib/exportPreferences";
import type { BackgroundConfig, ExportOptions, VideoSegment } from "@/types/video";

vi.mock("@/lib/ipc", () => ({
  invoke: vi.fn(async (command: string) => {
    if (command === "get_default_export_dir") return "C:\\Users\\user\\Downloads";
    if (command === "get_export_capabilities") {
      return {
        pipeline: "zero_copy_gpu",
        nvenc_available: true,
        native_gif_available: true,
      };
    }
    return null;
  }),
}));

vi.mock("@/lib/videoExporter", async () => {
  const estimator = await import("@/lib/exportEstimator");
  return {
    computeResolutionOptions: estimator.computeResolutionOptions,
    computeGifResolutionOptions: estimator.computeGifResolutionOptions,
    GIF_MAX_WIDTH: estimator.GIF_MAX_WIDTH,
    computeBitrateSliderBounds: estimator.computeBitrateSliderBounds,
    getCanvasBaseDimensions: estimator.getCanvasBaseDimensions,
    resolveExportDimensions: estimator.resolveExportDimensions,
    estimateExportSize: estimator.estimateExportSize,
    videoExporter: {
      getExportCapabilities: vi.fn(async () => ({
        pipeline: "zero_copy_gpu",
        nvencAvailable: true,
        nativeGifAvailable: true,
      })),
    },
  };
});

const invokeMock = vi.mocked(invoke);
const getExportCapabilitiesMock = vi.mocked(videoExporter.getExportCapabilities);

const baseSegment: VideoSegment = {
  trimStart: 0,
  trimEnd: 8,
  trimSegments: [{ id: "full", startTime: 0, endTime: 8 }],
  zoomKeyframes: [],
  textSegments: [],
};

const background: BackgroundConfig = {
  scale: 1,
  borderRadius: 0,
  backgroundType: "solid",
};

const baseOptions: ExportOptions = {
  width: 0,
  height: 0,
  fps: 60,
  targetVideoBitrateKbps: 4500,
  outputDir: "C:\\Users\\user\\Downloads",
  format: "mp4",
};

function Harness({
  initial,
  sourceVideoFps = 50,
}: {
  initial: ExportOptions;
  sourceVideoFps?: number | null;
}) {
  const [exportOptions, setExportOptions] = useState(initial);
  return (
    <>
      <output data-testid="export-state">{JSON.stringify(exportOptions)}</output>
      <ExportDialog
        show
        onClose={() => {}}
        onExport={() => {}}
        exportOptions={exportOptions}
        setExportOptions={setExportOptions}
        segment={baseSegment}
        videoRef={{ current: null }}
        backgroundConfig={background}
        hasAudio
        sourceVideoFps={sourceVideoFps}
        trimmedDurationSec={8}
        autoCopyEnabled={false}
        onToggleAutoCopy={() => {}}
      />
    </>
  );
}

function readExportState(): ExportOptions {
  return JSON.parse(screen.getByTestId("export-state").textContent ?? "{}") as ExportOptions;
}

describe("ExportDialog format-safe defaults", () => {
  beforeEach(() => {
    invokeMock.mockClear();
    getExportCapabilitiesMock.mockClear();
    localStorage.removeItem("screen-record-export-fps-pref-v1");
    localStorage.removeItem("screen-record-export-defaults-v1");
  });

  it("keeps a chosen folder when the default folder request finishes later", async () => {
    let resolveDefault!: (dir: string) => void;
    invokeMock.mockImplementationOnce(() => new Promise<string>((resolve) => { resolveDefault = resolve; }));
    invokeMock.mockResolvedValueOnce("D:\\Chosen");
    render(<Harness initial={{ ...baseOptions, outputDir: "" }} />);
    fireEvent.click(screen.getByRole("button", { name: "Browse" }));
    await waitFor(() => expect(readExportState().outputDir).toBe("D:\\Chosen"));
    await act(async () => resolveDefault("C:\\Default"));
    expect(readExportState().outputDir).toBe("D:\\Chosen");
  });

  it("converts stale GIF state back to visible MP4 FPS and original resolution", async () => {
    render(<Harness initial={{ ...baseOptions, format: "mp4", fps: 10, width: 960, height: 540 }} />);

    await waitFor(() => {
      expect(readExportState()).toMatchObject({
        format: "mp4",
        fps: 50,
        width: 0,
        height: 0,
      });
    });
    expect(screen.getByRole("button", { name: /50 fps/i })).toHaveClass("ui-chip-button-active");
  });

  it("labels each choice group and exposes the selected tile as pressed", async () => {
    render(<Harness initial={{ ...baseOptions, format: "mp4", fps: 50 }} />);

    const formats = await screen.findByRole("group", { name: "Format" });
    expect(within(formats).getByRole("button", { name: "MP4" })).toHaveAttribute("aria-pressed", "true");
    expect(within(formats).getByRole("button", { name: "GIF" })).toHaveAttribute("aria-pressed", "false");

    const rates = screen.getByRole("group", { name: "Frame Rate" });
    await waitFor(() => {
      expect(within(rates).getByRole("button", { name: /50 fps/i })).toHaveAttribute("aria-pressed", "true");
    });

    const resolutions = screen.getByRole("group", { name: "Resolution" });
    const pressed = within(resolutions).getAllByRole("button", { pressed: true });
    expect(pressed).toHaveLength(1);
    expect(pressed[0]).toHaveClass("ui-choice-tile-active");
  });

  it("resets legacy combined export format to MP4 on dialog open", async () => {
    render(<Harness initial={{ ...baseOptions, format: "both", fps: 15 }} />);

    await waitFor(() => {
      expect(readExportState().format).toBe("mp4");
    });
  });

  it("keeps GIF inside GIF FPS and width caps, then restores MP4 source FPS on switch back", async () => {
    render(<Harness initial={{ ...baseOptions, format: "mp4", fps: 120 }} sourceVideoFps={48} />);

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: /gif/i }));
    });
    await waitFor(() => {
      expect(readExportState()).toMatchObject({
        format: "gif",
        fps: 24,
        width: 960,
        height: 540,
      });
    });

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: /mp4/i }));
    });
    await waitFor(() => {
      expect(readExportState()).toMatchObject({
        format: "mp4",
        fps: 48,
        width: 0,
        height: 0,
      });
    });
  });

  it("keeps match-recorded mode through an asynchronous metadata gap", async () => {
    localStorage.setItem("screen-record-export-fps-pref-v1", "50");
    const { rerender } = render(
      <Harness initial={{ ...baseOptions, fps: 50 }} sourceVideoFps={null} />,
    );

    expect(readExportState().fps).toBe(50);
    rerender(<Harness initial={{ ...baseOptions, fps: 50 }} sourceVideoFps={48} />);

    await waitFor(() => expect(readExportState().fps).toBe(48));
    expect(screen.getByRole("button", { name: /48 fps.*match recorded/i }))
      .toHaveClass("ui-chip-button-active");
  });

  it("persists match-recorded as intent instead of a resolved number", async () => {
    render(<Harness initial={{ ...baseOptions, fps: 60 }} sourceVideoFps={48} />);

    fireEvent.click(screen.getByRole("button", { name: /48 fps.*match recorded/i }));

    expect(JSON.parse(localStorage.getItem("screen-record-export-fps-pref-v1") ?? "{}"))
      .toEqual({ mode: "source", lastResolvedFps: 48 });
  });

  it("keeps an explicitly fixed FPS fixed across different source rates", async () => {
    const { rerender } = render(
      <Harness initial={{ ...baseOptions, fps: 50 }} sourceVideoFps={50} />,
    );
    fireEvent.click(screen.getByRole("button", { name: /^60 fps/i }));

    rerender(<Harness initial={{ ...baseOptions, fps: 60 }} sourceVideoFps={48} />);

    await waitFor(() => expect(readExportState().fps).toBe(60));
    expect(JSON.parse(localStorage.getItem("screen-record-export-fps-pref-v1") ?? "{}"))
      .toEqual({ mode: "fixed", fps: 60 });
  });

  it("loads export capabilities and default directory through IPC when needed", async () => {
    render(<Harness initial={{ ...baseOptions, outputDir: "", fps: 30 }} />);

    await waitFor(() => {
      expect(readExportState().outputDir).toBe("C:\\Users\\user\\Downloads");
    });
    expect(invokeMock).toHaveBeenCalledWith("get_default_export_dir");
    expect(getExportCapabilitiesMock).toHaveBeenCalled();
  });

  it("restores an explicit resolution after reopening without learning from initial state", async () => {
    const first = render(<Harness initial={baseOptions} />);
    fireEvent.click(screen.getByRole("button", { name: /^720p/ }));
    await waitFor(() => expect(readExportState().height).toBe(720));
    expect(getExportDefaults().mp4Height).toBe(720);
    first.unmount();
    render(<Harness initial={{ ...baseOptions, width: 640, height: 360 }} />);
    await waitFor(() => expect(readExportState()).toMatchObject({ width: 1280, height: 720 }));
    expect(getExportDefaults().mp4Height).toBe(720);
  });

  it("keeps automatic bitrate automatic and remembers explicit bitrate changes", async () => {
    render(<Harness initial={{ ...baseOptions, targetVideoBitrateKbps: 0 }} />);
    await waitFor(() => expect(readExportState().fps).toBe(50));
    expect(readExportState().targetVideoBitrateKbps).toBe(0);
    fireEvent.change(screen.getByRole("slider", { name: /bitrate/i }), { target: { value: "12000" } });
    expect(getExportDefaults().bitrateKbps).toBe(12000);
    fireEvent.click(screen.getByRole("button", { name: "Standard", exact: true }));
    expect(readExportState().targetVideoBitrateKbps).toBe(0);
    expect(getExportDefaults().bitrateKbps).toBe(0);
  });
});
