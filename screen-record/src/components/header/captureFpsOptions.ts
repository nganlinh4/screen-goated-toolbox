import { MonitorInfo } from "@/hooks/useAppHooks";

export function isCaptureFps(fps: number): boolean {
  return Number.isInteger(fps) && fps >= 1 && fps <= 240;
}

/** Exact divisors supported by the native recorder. */
export function getPerfectFpsOptions(hz: number): number[] {
  if (hz <= 0) return [];
  const options: number[] = [];
  for (let n = 1; n <= 4; n++) {
    const fps = hz / n;
    if (fps >= 30 && isCaptureFps(fps)) options.push(fps);
  }
  return options;
}

export function getCombinedFpsOptions(monitors: MonitorInfo[]): number[] {
  const set = new Set<number>();
  for (const monitor of monitors) {
    for (const fps of getPerfectFpsOptions(monitor.hz)) {
      set.add(fps);
    }
  }
  return Array.from(set).sort((a, b) => a - b);
}
