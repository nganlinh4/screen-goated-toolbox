import { act, renderHook } from "@testing-library/react";
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRecordingControls, type UseRecordingControlsParams } from "@/hooks/useRecordingControls";

type HostWindow = Window & { invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };

afterEach(() => {
  delete (window as HostWindow).invoke;
  localStorage.clear();
});

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) return sourceFiles(full);
    return /\.(ts|tsx)$/.test(name) ? [full] : [];
  });
}

describe("window capture selection", () => {
  function controls(overrides: Partial<UseRecordingControlsParams> = {}) {
    const params: UseRecordingControlsParams = {
      monitors: ["0", "1", "2"].map((id) => ({ id, name: id, is_primary: id === "1",
        width: 1200, height: 800, x: 0, y: 0, hz: 60 })),
      getMonitors: vi.fn(async () => []), isRecording: false, startNewRecording: vi.fn(async () => undefined),
      setError: vi.fn(), currentProjectId: null, currentVideo: null, segment: null,
      persistCurrentProjectNow: vi.fn(async () => undefined),
      setCurrentRawVideoPath: vi.fn(), setCurrentRawMicAudioPath: vi.fn(), setCurrentRawWebcamVideoPath: vi.fn(),
      setLastRawSavedPath: vi.fn(), setRawButtonSavedFlash: vi.fn(),
      ...overrides,
    };
    return { params, ...renderHook(() => useRecordingControls(params)) };
  }

  it("keeps the old project when its save fails or is superseded", async () => {
    const persist = vi.fn(async (options?: { throwOnError?: boolean }) => {
      if (options?.throwOnError) throw new Error("write failed");
    });
    const { params, result } = controls({ currentProjectId: "active", currentVideo: "blob:active",
      segment: { trimEnd: 3 } as UseRecordingControlsParams["segment"], persistCurrentProjectNow: persist });
    await act(async () => result.current.handleStartRecording());
    expect(params.startNewRecording).not.toHaveBeenCalled();
    expect(params.setError).toHaveBeenCalled();
  });

  it.each([["0", "0"], ["2", "2"], [null, "1"]])(
    "restores monitor %s including index zero", async (saved, expected) => {
      if (saved) localStorage.setItem("screen-record-capture-target-v1", saved);
      localStorage.setItem("screen-record-capture-fps-v1", "30bad");
      const { params, result } = controls();
      await act(async () => result.current.handleStartRecording());
      expect(params.startNewRecording).toHaveBeenCalledWith(expected, expect.anything(), "monitor", undefined, expect.anything());
    },
  );

  it("does not silently record a different display after disconnection", async () => {
    localStorage.setItem("screen-record-capture-target-v1", "999");
    const { params, result } = controls();
    await act(async () => result.current.handleStartRecording());
    expect(params.startNewRecording).not.toHaveBeenCalled();
    expect(params.setError).toHaveBeenCalledWith(expect.stringContaining("display"));
  });

  it("preserves the selected audio app when a replacement selection is cancelled", async () => {
    (window as HostWindow).invoke = vi.fn(async () => null);
    const { result } = controls();
    await act(async () => result.current.handleRequestRecordingAudioAppSelection());
    act(() => { window.dispatchEvent(new CustomEvent("external-recording-audio-app-selected",
      { detail: { pid: 12, appName: "Selected" } })); });
    await act(async () => result.current.handleRequestRecordingAudioAppSelection());
    act(() => { window.dispatchEvent(new Event("external-recording-audio-app-selection-cancelled")); });
    expect(result.current.recordingAudioSelection).toMatchObject({ deviceMode: "app", selectedDeviceApp: { pid: 12 } });
    act(() => result.current.handleToggleRecordingDeviceAudio(false));
    act(() => result.current.handleToggleRecordingDeviceAudio(true));
    expect(result.current.recordingAudioSelection).toMatchObject({ deviceMode: "app", selectedDeviceApp: { pid: 12 } });
    const reopened = controls();
    expect(reopened.result.current.recordingAudioSelection.deviceEnabled).toBe(false);
  });

  it("starts a window recording from the native selector without any frontend window polling", async () => {
    localStorage.setItem("screen-record-capture-source-v1", "window");
    const invoke = vi.fn(async (_cmd: string) => null);
    (window as HostWindow).invoke = invoke;
    const setIntervalSpy = vi.spyOn(window, "setInterval");
    const startNewRecording = vi.fn(async () => undefined);
    const { result } = controls({ monitors: [], startNewRecording });
    act(() => result.current.handleSelectWindowCapture(null));
    await act(async () => { await result.current.handleStartRecording(); });
    expect(invoke).toHaveBeenCalledWith("show_window_selector", undefined);

    await act(async () => {
      window.dispatchEvent(new CustomEvent("external-window-selected", { detail: { windowId: "hwnd-42" } }));
      await Promise.resolve();
    });
    expect(startNewRecording).toHaveBeenCalledWith("hwnd-42", expect.anything(), "window", undefined, expect.anything());
    expect(invoke.mock.calls.map(([cmd]) => cmd)).not.toContain("get_windows");
    expect(setIntervalSpy).not.toHaveBeenCalled();
  });

  it("has no frontend caller of the retired in-app window list", () => {
    const srcRoot = path.resolve(import.meta.dirname, "../../src");
    const offenders = sourceFiles(srcRoot).filter((file) => {
      const text = readFileSync(file, "utf8");
      return /["']get_windows["']|WindowSelectDialog|showWindowSelect/.test(text);
    });
    expect(offenders).toEqual([]);
  });
});
