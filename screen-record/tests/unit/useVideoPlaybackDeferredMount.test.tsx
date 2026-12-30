import React, { lazy, Suspense } from "react";
import { act, render, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useVideoPlayback } from "@/hooks/useVideoPlayback";
import { PreviewCanvas, type PreviewCanvasProps } from "@/components/PreviewCanvas";
import { createVideoController } from "@/lib/videoController";
import { videoRenderer } from "@/lib/videoRenderer";
import { createSyntheticProjectFixture } from "@/testHarness/syntheticProject";
import { notifyPreviewMediaMounted } from "@/lib/previewMediaLifecycle";

vi.mock("@/lib/videoRenderer", () => ({ videoRenderer: { drawFrame: vi.fn(), updateRenderContext: vi.fn() } }));
vi.mock("@/lib/videoController", () => ({ createVideoController: vi.fn() }));
vi.mock("@/lib/thumbnailGenerator", () => ({ thumbnailGenerator: {} }));
vi.mock("@/hooks/useSettings", () => ({ useSettings: () => ({ t: {} }) }));
vi.mock("@/components/ImportedAudioPlayers", () => ({ ImportedAudioPlayers: () => null }));

it("attaches the playback controller when a deferred editor mounts after its parent", async () => {
  const destroy = vi.fn();
  vi.mocked(createVideoController).mockReturnValue({ destroy } as unknown as ReturnType<typeof createVideoController>);
  let resolve!: (value: { default: React.ComponentType<{ playback: ReturnType<typeof useVideoPlayback> }> }) => void;
  const Deferred = lazy(() => new Promise<{ default: React.ComponentType<{ playback: ReturnType<typeof useVideoPlayback> }> }>((done) => { resolve = done; }));
  let renders = 0;
  let playback!: ReturnType<typeof useVideoPlayback>;
  function Parent() {
    renders += 1;
    playback = useVideoPlayback({ segment: null, backgroundConfig: {} as PreviewCanvasProps["backgroundConfig"], mousePositionsRef: { current: [] }, isCropping: false, isTimelineOnly: false });
    return <Suspense fallback={<div className="deferred-editor-fallback">Loading editor</div>}><Deferred playback={playback} /></Suspense>;
  }
  const view = render(<Parent />);
  expect(createVideoController).not.toHaveBeenCalled();
  await act(async () => resolve({ default: ({ playback: media }) => <PreviewCanvas {...{
    ...media,
    previewContainerRef: { current: null },
    previousPreloadVideoRef: { current: null },
    previousPreloadAudioRef: { current: null },
    nextPreloadVideoRef: { current: null },
    nextPreloadAudioRef: { current: null },
    isDraggingKeystrokeOverlayRef: { current: false },
    isResizingKeystrokeOverlayRef: { current: false },
    backgroundConfig: {},
    isTimelineOnly: false,
  } as unknown as PreviewCanvasProps} /> }));
  await waitFor(() => expect(playback.videoControllerRef.current).toBeDefined());
  expect(renders).toBe(1);
  expect(createVideoController).toHaveBeenCalledTimes(1);
  notifyPreviewMediaMounted(document.createElement("video"), document.createElement("canvas"));
  expect(createVideoController).toHaveBeenCalledTimes(1);
  view.unmount();
  expect(destroy).toHaveBeenCalledTimes(1);
});

it.each([true, false])("paints the latest project on deferred mount without a second draw, timeline only = %s", (isTimelineOnly) => {
  const controller = { destroy: vi.fn(), updateRenderOptions: vi.fn() };
  vi.mocked(createVideoController).mockReturnValue(controller as unknown as ReturnType<typeof createVideoController>);
  vi.mocked(videoRenderer.drawFrame).mockClear();
  const { segment, backgroundConfig } = createSyntheticProjectFixture();
  if (!isTimelineOnly) segment.mediaMode = undefined;
  const mousePositionsRef = { current: [] };
  const initialProps = { segment, backgroundConfig, mousePositionsRef, isCropping: false, isTimelineOnly };
  const { result, rerender, unmount } = renderHook(useVideoPlayback, { initialProps });
  const later = { ...segment, trimEnd: 42 };
  rerender({ ...initialProps, segment: later });
  expect(videoRenderer.drawFrame).not.toHaveBeenCalled();
  const video = document.createElement("video");
  const canvas = document.createElement("canvas");
  result.current.videoRef.current = video;
  result.current.canvasRef.current = canvas;
  act(() => notifyPreviewMediaMounted(video, canvas));
  act(() => notifyPreviewMediaMounted(video, canvas));
  const paint = isTimelineOnly ? videoRenderer.drawFrame : controller.updateRenderOptions;
  expect(paint).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ segment: later }));
  rerender({ ...initialProps, segment: { ...later, trimEnd: 50 } });
  expect(paint).toHaveBeenCalledTimes(2);
  if (!isTimelineOnly) expect(videoRenderer.drawFrame).not.toHaveBeenCalled();
  unmount();
});
