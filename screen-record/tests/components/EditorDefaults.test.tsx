import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { CameraPanel } from "@/components/sidepanel/CameraPanel";
import { TextPanel } from "@/components/sidepanel/TextPanel";
import { getNewRecordingCameraConfig } from "@/lib/recordingDefaults";
import { DEFAULT_WEBCAM_CONFIG } from "@/lib/webcam";
import { buildStartRecordingRequest } from "@/lib/startRecordingRequest";
import { DEFAULT_RECORDING_AUDIO_SELECTION } from "@/types/recordingAudio";
import { getDefaultStyle, saveStyleDefault } from "@/lib/stylePreferences";
import { defaultSubtitleStyle } from "@/lib/subtitleDefaults";

beforeEach(() => localStorage.clear());

it("edits an existing webcam overlay without changing which sources get recorded", () => {
  const request = () => buildStartRecordingRequest({
    targetId: "1", targetType: "monitor", fps: undefined, recordingMode: "withoutCursor",
    audioSelection: DEFAULT_RECORDING_AUDIO_SELECTION,
  });
  const setWebcamConfig = vi.fn();
  const beginBatch = vi.fn();
  const commitBatch = vi.fn();
  render(<CameraPanel webcamConfig={{ ...DEFAULT_WEBCAM_CONFIG, visible: true }}
    setWebcamConfig={setWebcamConfig} beginBatch={beginBatch} commitBatch={commitBatch} />);
  expect(screen.queryByRole("checkbox", { name: "Record webcam" })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("checkbox", { name: "Show Camera" }));
  expect(getNewRecordingCameraConfig(true).visible).toBe(false);
  expect(request().webcamEnabled).toBe(true);
  const size = screen.getByRole("slider", { name: "Max Size" });
  fireEvent.pointerDown(size);
  fireEvent.change(size, { target: { value: "30" } });
  fireEvent.pointerUp(size);
  expect(beginBatch).toHaveBeenCalledOnce();
  expect(commitBatch).toHaveBeenCalledOnce();
  expect(setWebcamConfig).toHaveBeenCalledTimes(2);
});

it("saves explicit camera edits but does not learn from loading another project", () => {
  const props = { setWebcamConfig: vi.fn(), beginBatch: vi.fn(), commitBatch: vi.fn() };
  const first = render(<CameraPanel webcamConfig={DEFAULT_WEBCAM_CONFIG} {...props} />);
  fireEvent.click(screen.getByRole("checkbox", { name: "Mirror", exact: true }));
  expect(props.setWebcamConfig).toHaveBeenCalledOnce();
  expect(getNewRecordingCameraConfig(true)).toMatchObject({ mirror: true, visible: false });
  first.unmount();
  render(<CameraPanel webcamConfig={{ ...DEFAULT_WEBCAM_CONFIG, visible: true }} {...props} />);
  expect(getNewRecordingCameraConfig(true)).toMatchObject({ mirror: true, visible: false });
});

it("saves text styling only when edited, independently from subtitle styling", () => {
  const style = defaultSubtitleStyle();
  saveStyleDefault("text", { ...style, fontSize: 100 });
  const update = vi.fn();
  render(<TextPanel segment={{ trimStart: 0, trimEnd: 10, zoomKeyframes: [],
    textSegments: [{ id: "text", text: "Existing text", startTime: 0, endTime: 2, style }] }}
    editingTextId="text" onUpdateSegment={update} beginBatch={vi.fn()} commitBatch={vi.fn()} />);
  expect(getDefaultStyle("text", style).fontSize).toBe(100);
  fireEvent.change(screen.getByRole("slider", { name: /font size/i }), { target: { value: "130" } });
  expect(getDefaultStyle("text", style).fontSize).toBe(130);
  expect(defaultSubtitleStyle().fontSize).toBe(54);
  expect(update).toHaveBeenCalledWith(expect.objectContaining({
    textSegments: [expect.objectContaining({ text: "Existing text", startTime: 0, endTime: 2 })],
  }));
});
