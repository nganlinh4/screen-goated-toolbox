/**
 * When a drop lets go of a ring. Every beat used to make all drops do it at once, and the many
 * narrow rings made people dizzy. Now the drops take turns, and a drop waits until a calm
 * stretch of ink lies behind its last ring. The few rings that are left are broad and bold.
 */

import { CLEAR_WATER, LINE_INK } from '../water/water';

/** How much calm ink lies behind a ring before the next one may start, in window heights. */
export const RING_SPACE = 0.1;
/**
 * How broad a ring and its dark outline are, as parts of the drop's radius. On its way a ring gets
 * longer and therefore thinner, so it has to start broad to still be one at the window's edge.
 */
const CLEAR_WIDTH = 0.13, LOUDER_WIDTH = 0.1, LINE_WIDTH = 0.05;

interface Band { ink: number; left: number }

/** The rings of one drop. */
export class Rings {
  private bands: Band[] = [];
  /** How far the end of the last ring is away from the rim. */
  away = Infinity;

  get ready(): boolean { return this.bands.length === 0 && this.away >= RING_SPACE; }

  /** Starts a wide clear ring with a thin dark line around the inside, like a drawn outline. */
  start(strength: number, radius: number): void {
    const clear = CLEAR_WIDTH + LOUDER_WIDTH * Math.min(1, strength);
    this.bands = [{ ink: CLEAR_WATER, left: clear * radius }, { ink: LINE_INK, left: LINE_WIDTH * radius }];
    this.away = 0;
  }

  /**
   * Lets the ink flow on and tells what leaves the rim now, or nothing. `speed` is how fast the
   * water moves away at the rim. A ring keeps the width it was given, however fast that is.
   */
  flow(dt: number, speed: number, radius: number): number | null {
    const band = this.bands[0];
    if (!band) {
      // Water is pushed away by area, so a ring slows down on its way.
      const far = radius + this.away;
      this.away = Math.sqrt(far * far + 2 * speed * radius * dt) - radius;
      return null;
    }
    band.left -= speed * dt;
    if (band.left <= 0) this.bands.shift();
    return band.ink;
  }
}

/** The drop whose turn it is at a strong beat: the one that waited longest. */
export function whoseTurn<T extends { rings: Rings; age: number }>(drops: readonly T[]): T | null {
  const ready = drops.filter(drop => drop.age > 0.5 && drop.rings.ready);
  return ready.reduce<T | null>((best, drop) => best && best.rings.away >= drop.rings.away ? best : drop, null);
}
