/**
 * The skin of a drop: its rim in many directions, each one on a spring. Against a neighbour or
 * the edge of the window it flattens, bulges out where there is room, and wobbles on for a while.
 */

/** Directions a rim is known in. The first one is to the right, the next ones turn upwards. */
export const RIM = 64;

const TURN = Math.PI * 2;
const COS = Float32Array.from({ length: RIM }, (_, k) => Math.cos(k / RIM * TURN));
const SIN = Float32Array.from({ length: RIM }, (_, k) => Math.sin(k / RIM * TURN));

/** 2.6 wobbles a second that die away after about three. */
const STIFF = (TURN * 2.6) ** 2;
const TAUT = 2400;
const LOSS = 6.5;
/** A squeezed drop may get this much wider elsewhere. */
const MOST_BULGE = 1.22;
/** No wall comes closer to the middle than this part of the radius. */
const CORE = 0.34;

/** A flat side: where it stands, seen from the middle of the drop, as a direction and a distance. */
export interface Wall { x: number; y: number; far: number }

/** Where two round drops would share a wall: closer to the smaller one. Seen from the first. */
export function wallBetween(dx: number, dy: number, radius: number, other: number, seam: number): Wall {
  const far = Math.hypot(dx, dy) || 1e-3;
  return { x: dx / far, y: dy / far, far: (far * far + radius * radius - other * other) / (2 * far) - seam / 2 };
}

function eighth(value: number): number {
  const second = value * value, fourth = second * second;
  return fourth * fourth;
}

export class Skin {
  /** The distance from the middle to the rim in every direction, in window heights. */
  readonly rim = new Float32Array(RIM);
  private readonly speed = new Float32Array(RIM);
  private readonly wanted = new Float32Array(RIM);
  private readonly free = new Float32Array(RIM);

  constructor(radius: number) {
    this.rim.fill(radius);
  }

  /** `swift` is how the drop moves: it grows longer that way. Without `loose` nothing wobbles. */
  move(dt: number, radius: number, walls: readonly Wall[], swift: { x: number; y: number }, breath: number, loose: boolean): void {
    this.want(radius, walls, swift, loose ? breath : 0);
    const { rim, speed, wanted } = this;
    if (!loose) {
      for (let k = 0; k < RIM; k++) rim[k] += (wanted[k] - rim[k]) * Math.min(1, dt * 12);
      return;
    }
    const steps = Math.ceil(dt * 90), part = dt / steps, kept = Math.exp(-LOSS * part);
    for (let step = 0; step < steps; step++) {
      for (let k = 0; k < RIM; k++) {
        // Being taut smooths the wobble and leaves the shape alone that it comes to rest in.
        const next = (k + 1) % RIM, last = (k + RIM - 1) % RIM, off = rim[k] - wanted[k];
        const beside = rim[next] - wanted[next] + rim[last] - wanted[last] - 2 * off;
        speed[k] = (speed[k] + (TAUT * beside - STIFF * off) * part) * kept;
      }
      for (let k = 0; k < RIM; k++) rim[k] = Math.min(radius * 1.7, Math.max(radius * 0.2, rim[k] + speed[k] * part));
    }
  }

  /** Makes the whole drop larger or smaller at once, in the shape it has. */
  scale(part: number): void {
    for (let k = 0; k < RIM; k++) this.rim[k] *= part;
  }

  /** The distance to the rim towards a point, seen from the middle. */
  towards(x: number, y: number): number {
    const place = ((Math.atan2(y, x) / TURN + 1) % 1) * RIM, before = Math.floor(place), part = place - before;
    return this.rim[before % RIM] * (1 - part) + this.rim[(before + 1) % RIM] * part;
  }

  /** The shape it would rest in: as large as it is round, and pressed flat by its walls. */
  private want(radius: number, walls: readonly Wall[], swift: { x: number; y: number }, breath: number): void {
    const { free, wanted } = this;
    const fast = Math.hypot(swift.x, swift.y), long = Math.min(0.16, fast * 0.20);
    for (let k = 0; k < RIM; k++) {
      const ahead = fast > 1e-4 ? (swift.x * COS[k] + swift.y * SIN[k]) / fast : 0;
      const turn = k / RIM * TURN;
      // Standing waves, which swell and sink without ever turning round.
      const swell = 0.013 * Math.sin(3 * turn + 1) * Math.sin(breath) + 0.016 * Math.sin(2 * turn) * Math.sin(breath * 0.7 + 2);
      free[k] = radius * (1 + swell + long * (2 * ahead * ahead - 1) + 0.5 * long * Math.max(0, -ahead) ** 3);
    }
    let bulge = 1;
    for (let round = 0; round < 3; round++) {
      let area = 0;
      for (let k = 0; k < RIM; k++) {
        // The round drop and its flat sides are blended as an 8-norm. That rounds the corners and
        // can never bend the rim inwards, because a norm of convex shapes is convex.
        let tight = eighth(1 / (free[k] * bulge));
        for (const wall of walls) {
          const facing = wall.x * COS[k] + wall.y * SIN[k];
          if (facing > 0) tight += eighth(facing / Math.max(wall.far, radius * CORE));
        }
        const far = 1 / Math.sqrt(Math.sqrt(Math.sqrt(tight)));
        wanted[k] = far;
        area += far * far;
      }
      if (walls.length === 0) return;
      bulge = Math.min(MOST_BULGE, bulge * Math.sqrt(radius * radius * RIM / area));
    }
  }
}
