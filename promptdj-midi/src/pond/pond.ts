/** What floats on the water: every style is a drop that presses its ink outwards. */

import type { Heard } from '../music/ear';
import { ALL, CLEAR_WATER, LINE_INK, type Drop, type Scene, type Speck, type Stroke } from '../water/water';
import { MOST_SPECKS } from '../water/shaders';
import { Rings, whoseTurn } from './rings';
import { MELT_SECONDS, SINK_SECONDS, melting, sinking } from './sink';
import { Skin, wallBetween, type Wall } from './skin';

/** More inks than this only make mud, in the water and in the music. */
export const MOST_INKS = 6;
export const LEAST_AMOUNT = 0.06;
const PLACES = 7;
const SMALLEST = 0.085;
const LARGEST = 0.27;
/** A drop that comes out of its bottle into the hand begins this large. */
const DROPLET = 0.03;
/** The thin line of water between two drops that touch. */
const SEAM = 0.014;
/** Two drops that are pressed together still keep this part of their distance. */
const CLOSEST = 0.76;
/** The water's upper edge: drops may come this close to it. */
const TOP = 0.985;

export interface Ink extends Drop {
  readonly id: string;
  name: string;
  color: string;
  /** How much of this style is in the music, from LEAST_AMOUNT to 1. */
  amount: number;
  homeX: number;
  homeY: number;
  speedX: number;
  speedY: number;
  held: boolean;
  age: number;
  /** How far the letters are turned. Only a drop that sinks turns them. */
  turn: number;
  /** An extra push that dies away, after a splash or a beat. */
  burst: number;
  readonly skin: Skin;
  readonly rings: Rings;
  /** Where it was at the end of the last step. The hand may have carried it since. */
  was: { x: number; y: number; radius: number };
}

interface Flying extends Speck { wait: number }

/** A drop that was taken out and is not gone yet. */
interface Sinking { ink: Ink; from: number; seconds: number }

/** `scale` is 1 in a wide window and less where the water has little room. */
export function radiusFor(amount: number, scale = 1): number {
  return scale * (SMALLEST + (LARGEST - SMALLEST) * Math.sqrt((amount - LEAST_AMOUNT) / (1 - LEAST_AMOUNT)));
}

export function amountFor(radius: number, scale = 1): number {
  const part = Math.min(1, Math.max(0, (radius / scale - SMALLEST) / (LARGEST - SMALLEST)));
  return LEAST_AMOUNT + (1 - LEAST_AMOUNT) * part * part;
}

export class Pond {
  readonly inks: Ink[] = [];
  private going: Sinking[] = [];
  /** The colour in each of the water's ink places. */
  readonly places: (string | null)[] = Array(PLACES).fill(null);
  /** How long the ink in a place still melts. */
  private readonly leaving = new Float32Array(PLACES);
  private readonly melted = new Float32Array(PLACES + 1);
  private flying: Flying[] = [];
  private landed: Flying[] = [];
  private stroke: Stroke | null = null;
  private time = 0;
  private flash = 0;
  private currents = 0;
  private strongest = 0.35;

  private size = { width: 1, floor: 0.09, top: TOP };

  constructor(width: number, private readonly still: boolean, private readonly chance: () => number = Math.random) {
    this.size.width = width;
  }

  /** Everything is measured in window heights, so this is how wide the window is. */
  get width(): number { return this.size.width; }

  /** How high the shelf reaches. A drop below this line goes back into its bottle. */
  get floor(): number { return this.size.floor; }

  /** How much smaller drops are than in a wide window, so that all of them fit into any. */
  get scale(): number {
    return Math.min(1.1, Math.max(0.3, Math.sqrt(this.size.width * (this.size.top - this.size.floor) / 1.43)));
  }

  /** The window has another shape now. Drops belong between the shelf along the bottom and `top`. */
  reshape(width: number, floor: number, top = 1): void {
    const wider = width / this.size.width;
    this.size = { width, floor, top: Math.min(TOP, top) };
    for (const ink of this.inks) { ink.homeX *= wider; ink.x *= wider; ink.was.x *= wider; }
  }

  get full(): boolean { return this.inks.length >= MOST_INKS; }

  /** Every drop that can be seen, and the ones that are just sinking come last. */
  get seen(): readonly Ink[] { return this.going.length === 0 ? this.inks : [...this.inks, ...this.going.map(one => one.ink)]; }

  /** Puts an ink on the water. Returns nothing when there is no room for one more. */
  drop(id: string, name: string, color: string, amount: number, x: number, y: number): Ink | null {
    const ink = this.add(id, name, color, amount, x, y, 0.01);
    if (ink) this.plunge(ink);
    return ink;
  }

  /** The same for an ink that the hand holds. It only swells, until `plunge` lets it fall. */
  dip(id: string, name: string, color: string, amount: number, x: number, y: number): Ink | null {
    return this.add(id, name, color, amount, x, y, DROPLET);
  }

  /** A new drop falls into the water. */
  plunge(ink: Ink): void {
    ink.burst = 1.5;
    if (this.still) return;
    ink.tap = 0.16;
    this.splash(ink, 16, radiusFor(ink.amount));
  }

  private add(id: string, name: string, color: string, amount: number, x: number, y: number, radius: number): Ink | null {
    if (this.full) return null;
    const place = this.freePlace();
    this.places[place] = color;
    const ink: Ink = {
      id, name, color, amount, x, y, homeX: x, homeY: y, speedX: 0, speedY: 0, radius, ink: place,
      press: 0, moveX: 0, moveY: 0, ring: null, tap: 0, held: false, age: 0, turn: 0, burst: 0,
      was: { x, y, radius }, skin: new Skin(radius), rings: new Rings(), get rim() { return this.skin.rim; },
    };
    this.inks.push(ink);
    return ink;
  }

  /** There is one more place than inks. Somebody quick gets the one whose last ink is nearly gone. */
  private freePlace(): number {
    const free = this.places.indexOf(null);
    if (free >= 0) return free;
    const used = new Set(this.inks.map(ink => ink.ink));
    const place = [...this.leaving.keys()].filter(one => !used.has(one)).reduce((best, one) => this.leaving[one] < this.leaving[best] ? one : best);
    this.going = this.going.filter(one => one.ink.ink !== place);
    this.leaving[place] = 0;
    this.melted[place] = ALL;
    return place;
  }

  /** Takes an ink out. The water swallows the drop, and what it left behind dissolves. */
  take(ink: Ink): void {
    const at = this.inks.indexOf(ink);
    if (at < 0) return;
    this.inks.splice(at, 1);
    this.leaving[ink.ink] = MELT_SECONDS;
    if (!this.still) this.going.push({ ink, from: ink.radius, seconds: 0 });
  }

  recolor(ink: Ink, color: string): void {
    ink.color = color;
    this.places[ink.ink] = color;
  }

  /** The hand drags the water along. */
  stir(stroke: Stroke): void {
    if (this.stroke) Object.assign(this.stroke, { x: stroke.x, y: stroke.y });
    else this.stroke = { ...stroke };
    // Drops are heavy, but a hand that passes close takes them along a little.
    for (const ink of this.inks) {
      const near = Math.exp(-(((stroke.x - ink.x) ** 2 + (stroke.y - ink.y) ** 2) / (ink.radius * ink.radius)));
      ink.speedX += (stroke.x - stroke.fromX) * near * 5;
      ink.speedY += (stroke.y - stroke.fromY) * near * 5;
    }
  }

  /** The best empty spot for a new drop: far from the others and from the edges. */
  room(): { x: number; y: number } {
    const { floor, top } = this.size, side = Math.min(0.24 * this.scale, this.width * 0.4), high = top - floor;
    let best = { x: this.width / 2, y: floor + high * 0.5 }, most = -Infinity;
    for (let i = 0; i < 60; i++) {
      const x = side + this.chance() * (this.width - 2 * side), y = floor + high * (0.28 + this.chance() * 0.47);
      const space = Math.min(...this.inks.map(ink => Math.hypot(ink.homeX - x, ink.homeY - y) - this.radius(ink)), 0.9);
      const value = space - 0.10 * Math.abs(x - this.width / 2) / this.width;
      if (value > most) { most = value; best = { x, y }; }
    }
    return best;
  }

  at(x: number, y: number): Ink | null {
    return this.inks.findLast(ink => Math.hypot(ink.x - x, ink.y - y) < ink.skin.towards(x - ink.x, y - ink.y) * 1.12) ?? null;
  }

  private radius(ink: Ink): number { return radiusFor(ink.amount, this.scale); }

  step(dt: number, heard: Heard, playing: boolean): Scene {
    this.time += dt;
    this.beat(dt, heard, playing);
    this.currents += ((playing ? 0.012 + 0.03 * heard.level : 0) - this.currents) * Math.min(1, dt * 1.5);
    for (const ink of this.inks) this.float(ink, dt, heard, playing);
    this.meet(dt);
    const flow = playing ? 0.030 + 0.035 * heard.level : 0;
    for (const ink of this.inks) this.push(ink, dt, flow);
    for (const one of this.going) this.sink(one, dt);
    for (let place = 0; place < PLACES; place++) {
      if (this.leaving[place] <= 0) continue;
      this.melted[place] = melting(MELT_SECONDS - this.leaving[place]) * dt;
      this.leaving[place] -= dt;
      if (this.leaving[place] <= 0) { this.melted[place] = ALL; this.places[place] = null; }
    }
    this.land(dt);
    const stroke = this.stroke;
    this.stroke = null;
    return {
      drops: this.seen, specks: this.landed, stroke, melted: this.melted, calm: playing ? 0.55 : 1.3,
      currents: this.currents, flash: this.flash,
    };
  }

  /** Clears what may be used only once. */
  after(): void {
    for (const ink of this.inks) ink.tap = 0;
    this.going = this.going.filter(one => one.seconds < SINK_SECONDS);
    this.landed = [];
    this.melted.fill(0);
  }

  private beat(dt: number, heard: Heard, playing: boolean): void {
    this.flash *= Math.exp(-dt * 9);
    if (!playing) return;
    if (heard.spark > 0 && !this.still) this.flick(heard.spark);
    if (heard.hit === 0) return;
    this.strongest = Math.max(heard.hit, this.strongest * 0.93);
    if (heard.hit > this.strongest * 0.62) {
      const next = whoseTurn(this.inks);
      next?.rings.start(heard.hit, next.radius);
    }
    this.flash = Math.max(this.flash, heard.hit);
    for (const ink of this.inks) {
      ink.burst = Math.max(ink.burst, (this.still ? 0.2 : 0.55) + heard.hit);
      if (!this.still) ink.tap = 0.022 + 0.05 * heard.hit;
    }
  }

  private float(ink: Ink, dt: number, heard: Heard, playing: boolean): void {
    ink.age += dt;
    const target = this.radius(ink) * (playing && !this.still ? 1 + 0.03 * heard.level + 0.05 * Math.min(1, ink.burst) : 1);
    ink.radius += (target - ink.radius) * Math.min(1, dt * (ink.age < 1 ? 5 : 9));
    ink.burst *= Math.exp(-dt * 5.5);
    if (ink.held) return;
    const sway = this.still ? 0 : 0.10, turn = this.time * 0.35 + ink.ink * 2.1;
    ink.speedX += (4.5 * (ink.homeX - ink.x) + sway * Math.sin(turn)) * dt;
    ink.speedY += (4.5 * (ink.homeY - ink.y) + sway * Math.cos(turn * 0.8)) * dt;
    const drag = Math.exp(-dt * 2.6);
    ink.speedX *= drag;
    ink.speedY *= drag;
    ink.x += ink.speedX * dt;
    ink.y += ink.speedY * dt;
  }

  /** Drops that meet press each other flat, and the heavier one pushes the lighter one away. */
  private meet(dt: number): void {
    for (const [i, a] of this.inks.entries()) {
      for (const b of this.inks.slice(i + 1)) {
        const dx = b.x - a.x || 0.001, dy = b.y - a.y, far = Math.hypot(dx, dy), touch = a.radius + b.radius + SEAM;
        if (far >= touch || (a.held && b.held)) continue;
        const x = dx / far, y = dy / far, deep = touch - far, small = Math.min(a.radius, b.radius);
        const closing = (b.speedX - a.speedX) * x + (b.speedY - a.speedY) * y;
        const force = 48 * deep * (1 + 4 * deep / small) - 3.5 * closing;
        // What is left of too deep a press is taken away at once.
        const inside = Math.max(0, CLOSEST * touch - far) * Math.min(1, dt * 16);
        const both = a.radius ** 2 + b.radius ** 2;
        for (const [ink, other, side] of [[a, b, -1], [b, a, 1]] as const) {
          if (ink.held) continue;
          const share = side * (other.held ? 1 : other.radius ** 2 / both);
          ink.speedX += x * force * share * dt; ink.speedY += y * force * share * dt;
          ink.x += x * inside * share; ink.y += y * inside * share;
          // It settles where it was pushed to.
          const rest = deep * share * Math.min(1, dt * 2.5);
          ink.homeX += x * rest; ink.homeY += y * rest;
        }
      }
    }
    const push = Math.min(1, dt * 7), { width, floor, top } = this.size;
    for (const ink of this.inks) {
      if (ink.held) continue;
      const room = Math.min(ink.radius * 0.88, width / 2), low = floor + 0.02 + room, high = Math.max(low, top - room);
      const within = (x: number, y: number) => [Math.min(width - room, Math.max(room, x)), Math.min(high, Math.max(low, y))] as const;
      const [x, y] = within(ink.x, ink.y), [homeX, homeY] = within(ink.homeX, ink.homeY);
      ink.x += (x - ink.x) * push; ink.y += (y - ink.y) * push;
      ink.homeX += (homeX - ink.homeX) * push; ink.homeY += (homeY - ink.homeY) * push;
    }
  }

  /** Whatever a drop did since the last step pushes the water, and its skin follows. */
  private push(ink: Ink, dt: number, flow: number): void {
    const speed = flow + 0.17 * ink.burst;
    this.shove(ink, dt, speed);
    ink.ring = ink.rings.flow(dt, speed, ink.radius);
    const walls: Wall[] = [];
    for (const other of this.inks) {
      if (other === ink || Math.hypot(other.x - ink.x, other.y - ink.y) > ink.radius + other.radius + 0.06) continue;
      walls.push(wallBetween(other.x - ink.x, other.y - ink.y, ink.radius, other.radius, SEAM));
    }
    const { width } = this.size;
    for (const [x, y, far] of [[-1, 0, ink.x], [1, 0, width - ink.x], [0, 1, 1 - ink.y]] as const) {
      if (far < ink.radius + 0.04) walls.push({ x, y, far: far - SEAM / 2 });
    }
    ink.skin.move(dt, ink.radius, walls, { x: ink.moveX, y: ink.moveY }, this.time * 0.9 + ink.ink * 2.1, !this.still);
  }

  /** The water closes over a drop: what flows in pulls the ink around it along. */
  private sink(one: Sinking, dt: number): void {
    const { ink } = one, before = ink.radius, { size, turn } = sinking(one.seconds += dt);
    ink.radius = one.from * size;
    ink.turn = turn;
    ink.ring = null;
    ink.skin.scale(ink.radius / before);
    this.shove(ink, dt, 0);
    if (one.seconds < SINK_SECONDS) return;
    ink.tap = 0.2;
    this.splash(ink, 7, 0.045);
  }

  /** How a drop that moves and grows pushes the water. `speed` is what flows out of its rim. */
  private shove(ink: Ink, dt: number, speed: number): void {
    const limit = (speed: number) => Math.min(2.5, Math.max(-2.5, speed)), { x, y, radius, was } = ink;
    // The moves of a mouse arrive unevenly, and water has no use for that.
    const soon = Math.min(1, dt * 24);
    ink.moveX += (limit((x - was.x) / dt) - ink.moveX) * soon;
    ink.moveY += (limit((y - was.y) / dt) - ink.moveY) * soon;
    ink.press = (speed + limit((radius - was.radius) / dt)) * radius;
    ink.was = { x, y, radius };
  }

  /** Small droplets jump out of the water around a drop and fall back in. */
  private splash(ink: Ink, many: number, reach: number): void {
    for (let i = 0; i < many; i++) {
      const turn = (i + this.chance()) / many * Math.PI * 2, far = reach * (1.25 + 1.1 * this.chance() ** 1.5);
      this.flying.push({
        x: ink.x + Math.cos(turn) * far, y: ink.y + Math.sin(turn) * far, radius: 0.008 + 0.02 * this.chance() ** 2,
        ink: this.chance() < 0.2 ? LINE_INK : ink.ink, wait: 0.10 + 0.25 * (far / reach - 1),
      });
    }
  }

  /** Bright sounds flick a few dots over the water, as a marbler does with a wet brush. */
  private flick(force: number): void {
    if (this.inks.length === 0) return;
    const x = this.chance() * this.width, y = 0.15 + 0.85 * this.chance();
    const ink = this.chance() < 0.45 ? CLEAR_WATER : this.inks[Math.floor(this.chance() * this.inks.length)].ink;
    for (let i = 0; i < 1 + Math.round(3 * force); i++) {
      this.flying.push({
        x: x + (this.chance() - 0.5) * 0.16, y: y + (this.chance() - 0.5) * 0.16,
        radius: 0.006 + 0.011 * this.chance() ** 2, ink, wait: 0.02 * i,
      });
    }
  }

  private land(dt: number): void {
    for (const speck of this.flying) speck.wait -= dt;
    const down = this.flying.filter(speck => speck.wait <= 0).slice(0, MOST_SPECKS);
    this.landed.push(...down);
    this.flying = this.flying.filter(speck => !down.includes(speck));
  }
}
