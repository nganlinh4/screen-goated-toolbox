import { useLayoutEffect } from "react";
import { act, fireEvent, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useTrackRangeSelect } from "@/components/timeline/useTrackRangeSelect";

const segments = [
  { id: "first", startTime: 1, endTime: 3 },
  { id: "last", startTime: 4, endTime: 7 },
];

function lane() {
  const timeline = document.createElement("div");
  timeline.className = "timeline-tracks";
  const track = document.createElement("div");
  const other = document.createElement("div");
  const panel = document.createElement("div");
  timeline.append(track, other);
  document.body.append(timeline, panel);
  track.getBoundingClientRect = () => new DOMRect(80, 0, 100, 30);
  const pointers = new Set<number>();
  track.setPointerCapture = (id) => { pointers.add(id); };
  track.releasePointerCapture = (id) => { pointers.delete(id); };
  track.hasPointerCapture = (id) => pointers.has(id);
  const onSelection = vi.fn();
  const onEmptyClick = vi.fn();
  const { result, rerender, unmount } = renderHook((signal) => {
    const controls = useTrackRangeSelect(segments, 10, onSelection, undefined, undefined, signal,
      { allowCtrlDragAnywhere: true, onEmptyClick });
    useLayoutEffect(() => { controls.trackRef.current = track; }, [controls.trackRef]);
    return controls;
  }, { initialProps: 0 });
  const point = (x: number, pointerId = 4, ctrlKey = true) => ({
    pointerId, ctrlKey, clientX: x + 80, target: track, currentTarget: track, button: 0,
    preventDefault: vi.fn(), stopPropagation: vi.fn(),
  } as unknown as React.PointerEvent<HTMLDivElement>);
  const down = (at: number, ctrl = true) => result.current.handleTrackPointerDown(point(at, 4, ctrl));
  const move = (at: number, id = 4) => result.current.handleTrackPointerMove(point(at, id));
  const up = (at: number, id = 4) => result.current.handleTrackPointerUp(point(at, id));
  const drag = () => {
    act(() => down(10));
    act(() => move(55));
    act(() => up(55));
  };
  return { track, other, panel, pointers, result, rerender, unmount, onSelection, onEmptyClick, down, move, up, drag };
}

afterEach(() => { document.body.replaceChildren(); });

describe("timeline range ownership", () => {
  it("preserves a range for panel edits and clears it in a different lane", () => {
    const l = lane();
    l.drag();
    fireEvent.pointerDown(l.panel);
    expect(l.result.current.selectedRange).toEqual({ startTime: 1, endTime: 5.5, source: "drag" });
    fireEvent.pointerDown(l.other);
    expect(l.result.current.selectedRange).toBeNull();
    l.unmount();
  });

  it("commits the release point even when down, move and up share one render", () => {
    const l = lane();
    act(() => l.result.current.addSegmentSelection("first"));
    act(() => { l.down(90); l.move(40); l.up(-4); });
    expect(l.result.current.selectedRange).toEqual({ startTime: 0, endTime: 9, source: "drag" });
    expect(l.result.current.selectedIds.size).toBe(0);
    act(() => l.result.current.addSegmentSelection("last"));
    expect(l.result.current.selectedRange).toBeNull();
    expect([...l.result.current.selectedIds]).toEqual(["last"]);
    l.unmount();
  });

  it("ignores other pointers and takes the last position on release", () => {
    const l = lane();
    act(() => l.down(10));
    act(() => { l.move(80, 7); l.up(100, 7); });
    expect(l.result.current.isDraggingRange.current).toBe(true);
    expect(l.result.current.rangeSelect?.endX).toBe(10);
    act(() => l.move(50));
    act(() => l.up(70));
    expect(l.result.current.selectedRange?.endTime).toBe(7);
    expect(l.pointers.size).toBe(0);
    l.unmount();
  });

  it.each(["pointercancel", "lostpointercapture"])("restores the previous selection on %s", (event) => {
    const l = lane();
    act(() => l.result.current.addSegmentSelection("last"));
    act(() => l.down(0, false));
    act(() => l.move(21));
    expect([...l.result.current.selectedIds]).toEqual(["first"]);
    fireEvent(l.track, new PointerEvent(event, { pointerId: 4, bubbles: true }));
    expect([...l.result.current.selectedIds]).toEqual(["last"]);
    expect(l.result.current.isDraggingRange.current).toBe(false);
    expect(l.result.current.rangeSelect).toBeNull();
    l.unmount();
  });

  it("cannot reinstate a range after Escape or an external reset", () => {
    const l = lane();
    for (const reset of [() => fireEvent.keyDown(window, { code: "Escape" }), () => l.rerender(1)]) {
      act(() => l.down(10));
      act(() => l.move(50));
      reset();
      act(() => l.up(70));
      expect(l.result.current.selectedRange).toBeNull();
      expect(l.pointers.size).toBe(0);
    }
    l.unmount();
  });

  it("avoids repeated identical sweep notifications and preserves a short empty click", () => {
    const l = lane();
    l.onSelection.mockClear();
    act(() => l.down(0, false));
    for (const at of [20, 22, 25]) act(() => l.move(at));
    act(() => l.up(26));
    expect(l.onSelection).toHaveBeenCalledExactlyOnceWith(["first"]);
    act(() => l.down(0, false));
    act(() => l.up(3));
    expect(l.onEmptyClick).toHaveBeenCalledExactlyOnceWith(0);
    expect([...l.result.current.selectedIds]).toEqual(["first"]);
    l.unmount();
  });
});
