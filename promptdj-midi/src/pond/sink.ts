/** How a drop goes that is taken out: it draws a breath, and then the water swallows it. */

export const SINK_SECONDS = 0.44;
/** How far its letters turn in the whirl, in radians. */
const WHIRL = 2.6;
const SMALLEST_PART = 0.02;
/** What else of its ink is on the water melts away from the edges in this time. */
export const MELT_SECONDS = 1.25;

/** Its size after so many seconds, as a part of what it was, and how far it has turned. */
export function sinking(seconds: number): { size: number; turn: number } {
  const part = Math.min(1, seconds / SINK_SECONDS);
  return { size: Math.max(SMALLEST_PART, 1 - part * part * (2.7 * part - 1.7)), turn: -WHIRL * part ** 3 };
}

/**
 * How fast the edges of leaving ink draw back after so many seconds, in window heights a second.
 * They begin slowly, and by the end even a wide field of ink has melted to threads and is gone.
 */
export function melting(seconds: number): number {
  return 0.05 + 0.75 * Math.min(1, seconds / MELT_SECONDS) ** 2;
}
