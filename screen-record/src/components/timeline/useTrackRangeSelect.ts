import { useState, useCallback, useEffect, useRef } from 'react';
import {
  normalizeSelectionRange,
  type TrackSelectionRange,
} from '@/lib/timelineSegmentSelection';
import { isDeleteKey, isEditableKeyTarget, isHoveredPointDeleteClaimed } from './timelineDeleteKeys';

export interface RangeSelectState {
  startX: number;
  endX: number;
  startTime: number;
  endTime: number;
}

export interface TrackRangeSelect {
  selectedIds: Set<string>;
  selectedRange: TrackSelectionRange | null;
  rangeSelect: RangeSelectState | null;
  activeDragMode: 'sweep-select' | 'ctrl-range' | null;
  trackRef: React.RefObject<HTMLDivElement | null>;
  isDraggingRange: React.MutableRefObject<boolean>;
  clearSelection: () => void;
  onSegmentPointerDown: () => void;
  addSegmentSelection: (
    id: string,
    options?: { shiftKey?: boolean; ctrlKey?: boolean },
  ) => void;
  handleTrackPointerDown: (e: React.PointerEvent<HTMLDivElement>) => void;
  handleTrackPointerMove: (e: React.PointerEvent<HTMLDivElement>) => void;
  handleTrackPointerUp: (e: React.PointerEvent<HTMLDivElement>) => void;
}

interface ActiveDrag {
  pointerId: number;
  mode: 'sweep-select' | 'ctrl-range';
  startX: number;
  startTime: number;
  initialIds: Set<string>;
  initialRange: TrackSelectionRange | null;
}

function trackPoint(event: React.PointerEvent<HTMLDivElement>, duration: number) {
  const rect = event.currentTarget.getBoundingClientRect();
  if (rect.width <= 0) return null;
  const x = Math.max(0, Math.min(rect.width, event.clientX - rect.left));
  return { x, time: (x / rect.width) * duration };
}

function clearIds(ids: Set<string>) {
  return ids.size ? new Set<string>() : ids;
}

/**
 * Shared drag-to-select hook for segment-based timeline tracks.
 * Supports additive click selection plus explicit swept-range selection.
 */
export function useTrackRangeSelect<T extends { id: string; startTime: number; endTime: number }>(
  segments: T[],
  duration: number,
  onSelectionChange?: (ids: string[]) => void,
  onRangeChange?: (range: TrackSelectionRange | null) => void,
  onDeleteSelected?: (ids: string[]) => void,
  clearSignal?: number,
  options?: {
    allowBackgroundRangeSelect?: boolean;
    allowCtrlDragAnywhere?: boolean;
    onEmptyClick?: (time: number) => void;
  },
): TrackRangeSelect {
  const [selectedIds, setSelectedIds] = useState(() => new Set<string>());
  const [selectedRange, setSelectedRange] = useState<TrackSelectionRange | null>(null);
  const [rangeSelect, setRangeSelect] = useState<RangeSelectState | null>(null);
  const trackRef = useRef<HTMLDivElement>(null);
  const isDraggingRange = useRef(false);
  const isPointerInsideTrack = useRef(false);
  const active = useRef<ActiveDrag | null>(null);

  const endDrag = useCallback(() => {
    const drag = active.current;
    if (!drag) return;
    active.current = null;
    isDraggingRange.current = false;
    setRangeSelect(null);
    const track = trackRef.current;
    if (track?.hasPointerCapture(drag.pointerId)) track.releasePointerCapture(drag.pointerId);
  }, []);

  const clearSelection = useCallback(() => {
    endDrag();
    setSelectedIds(clearIds);
    setSelectedRange(null);
  }, [endDrag]);

  // External clear signal — parent increments to force clear
  const lastClearSignal = useRef(clearSignal ?? 0);
  useEffect(() => {
    if (clearSignal !== undefined && clearSignal !== lastClearSignal.current) {
      lastClearSignal.current = clearSignal;
      clearSelection();
    }
  }, [clearSelection, clearSignal]);

  const safeDuration = Math.max(duration, 0.001);
  const allowBackgroundRangeSelect = options?.allowBackgroundRangeSelect ?? true;
  const allowCtrlDragAnywhere = options?.allowCtrlDragAnywhere ?? false;
  const onEmptyClick = options?.onEmptyClick;

  const selectSwept = useCallback((t1: number, t2: number) => {
    const lo = Math.min(t1, t2);
    const hi = Math.max(t1, t2);
    const ids = new Set<string>();
    for (const seg of segments) {
      if (seg.endTime > lo && seg.startTime < hi) ids.add(seg.id);
    }
    setSelectedRange(null);
    setSelectedIds((previous) => {
      if (ids.size !== previous.size) return ids;
      for (const id of ids) if (!previous.has(id)) return ids;
      return previous;
    });
  }, [segments]);

  const addSegmentSelection = useCallback((
    id: string,
    options?: { shiftKey?: boolean; ctrlKey?: boolean },
  ) => {
    const target = segments.find((segment) => segment.id === id);
    if (!target || active.current) return;
    setSelectedRange(null);
    setSelectedIds((prev) => {
      if (options?.shiftKey) {
        const next = new Set(prev);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      }
      return prev.size === 1 && prev.has(id) ? prev : new Set([id]);
    });
  }, [segments]);

  const onSegmentPointerDown = useCallback(() => {
    if (!active.current) setSelectedRange(null);
  }, []);

  // Notify parent when selection changes
  useEffect(() => {
    onSelectionChange?.(Array.from(selectedIds));
  }, [selectedIds, onSelectionChange]);

  useEffect(() => {
    onRangeChange?.(selectedRange);
  }, [selectedRange, onRangeChange]);

  useEffect(() => {
    const track = trackRef.current;
    if (!track) return undefined;
    const handlePointerEnter = () => {
      isPointerInsideTrack.current = true;
    };
    const handlePointerLeave = () => {
      isPointerInsideTrack.current = false;
    };
    const cancel = (event: PointerEvent) => {
      const drag = active.current;
      if (!drag || event.target !== track || drag.pointerId !== event.pointerId) return;
      endDrag();
      setSelectedIds(drag.initialIds);
      setSelectedRange(drag.initialRange);
    };
    track.addEventListener('pointercancel', cancel);
    track.addEventListener('lostpointercapture', cancel);
    track.addEventListener('pointerenter', handlePointerEnter);
    track.addEventListener('pointerleave', handlePointerLeave);
    return () => {
      track.removeEventListener('pointerenter', handlePointerEnter);
      track.removeEventListener('pointerleave', handlePointerLeave);
      track.removeEventListener('pointercancel', cancel);
      track.removeEventListener('lostpointercapture', cancel);
    };
  }, [endDrag]);

  // Keyboard handler for selected segment tracks.
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (isEditableKeyTarget(e.target)) return;
      if ((e.ctrlKey || e.metaKey) && e.code === 'KeyA' && isPointerInsideTrack.current && segments.length > 0) {
        e.preventDefault();
        e.stopPropagation();
        endDrag();
        setSelectedIds(new Set(segments.map((segment) => segment.id)));
        setSelectedRange(null);
        return;
      }
      if (isDeleteKey(e) && selectedIds.size > 0 && !isHoveredPointDeleteClaimed()) {
        e.preventDefault();
        e.stopPropagation();
        onDeleteSelected?.(Array.from(selectedIds));
        clearSelection();
        return;
      }
      if (e.code === 'Escape') clearSelection();
    };
    window.addEventListener('keydown', handleKeyDown, true);
    return () => window.removeEventListener('keydown', handleKeyDown, true);
  }, [clearSelection, endDrag, segments, selectedIds, onDeleteSelected]);

  // Working in another timeline lane ends this lane's selection, so its stale
  // selection cannot take a later Delete meant for that lane.
  const hasSelection = selectedIds.size > 0 || selectedRange !== null;
  useEffect(() => {
    if (!hasSelection) return undefined;
    const handlePointerDown = (e: PointerEvent) => {
      const track = trackRef.current;
      const target = e.target instanceof Element ? e.target : null;
      if (!track || !target || track.contains(target)) return;
      const lanes = track.closest('.timeline-tracks');
      if (!lanes?.contains(target)) return;
      if (!active.current) clearSelection();
    };
    window.addEventListener('pointerdown', handlePointerDown, true);
    return () => window.removeEventListener('pointerdown', handlePointerDown, true);
  }, [clearSelection, hasSelection]);

  const handleTrackPointerDown = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || active.current) return;
    const ctrl = allowCtrlDragAnywhere && e.ctrlKey;
    if (!ctrl && (!allowBackgroundRangeSelect || e.target !== e.currentTarget)) return;
    const point = trackPoint(e, safeDuration);
    if (!point) return;
    const { x, time } = point;
    if (!ctrl && segments.some(seg => time >= seg.startTime && time <= seg.endTime)) return;

    e.preventDefault();
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    active.current = {
      pointerId: e.pointerId,
      mode: ctrl ? 'ctrl-range' : 'sweep-select',
      startX: x,
      startTime: time,
      initialIds: selectedIds,
      initialRange: selectedRange,
    };
    isDraggingRange.current = true;
    setRangeSelect({ startX: x, endX: x, startTime: time, endTime: time });
  }, [allowBackgroundRangeSelect, allowCtrlDragAnywhere, safeDuration, segments, selectedIds, selectedRange]);

  const handleTrackPointerMove = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    const drag = active.current;
    if (!drag || drag.pointerId !== e.pointerId) return;
    e.stopPropagation();
    const point = trackPoint(e, safeDuration);
    if (!point) return;
    const { x, time } = point;
    setRangeSelect(prev => prev && (prev.endX !== x || prev.endTime !== time)
      ? { ...prev, endX: x, endTime: time }
      : prev);
    if (drag.mode === 'sweep-select' && Math.abs(x - drag.startX) >= 4) {
      selectSwept(drag.startTime, time);
    }
  }, [safeDuration, selectSwept]);

  const handleTrackPointerUp = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    const drag = active.current;
    if (!drag || drag.pointerId !== e.pointerId) return;
    e.stopPropagation();
    const point = trackPoint(e, safeDuration);
    endDrag();

    // A release may precede the next render or the last coalesced move.
    if (!point || Math.abs(point.x - drag.startX) < 4) {
      setSelectedIds(drag.initialIds);
      setSelectedRange(drag.mode === 'ctrl-range' && point ? null : drag.initialRange);
      if (point && drag.mode === 'sweep-select') onEmptyClick?.(drag.startTime);
      return;
    }
    if (drag.mode === 'ctrl-range') {
      setSelectedIds(clearIds);
      setSelectedRange(normalizeSelectionRange({ startTime: drag.startTime, endTime: point.time }, 'drag'));
    } else {
      selectSwept(drag.startTime, point.time);
    }
  }, [endDrag, onEmptyClick, safeDuration, selectSwept]);

  return {
    selectedIds,
    selectedRange,
    rangeSelect,
    activeDragMode: active.current?.mode ?? null,
    trackRef,
    isDraggingRange,
    clearSelection,
    onSegmentPointerDown,
    addSegmentSelection,
    handleTrackPointerDown,
    handleTrackPointerMove,
    handleTrackPointerUp,
  };
}
