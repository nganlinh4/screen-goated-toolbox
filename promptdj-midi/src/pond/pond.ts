/** What floats on the water: every style is a drop that presses its ink outwards. */

import type { Heard } from '../music/ear';
import { CLEAR_WATER, LINE_INK, type Drop, type Scene, type Speck, type Stroke } from '../water/water';
import { MOST_SPECKS } from '../water/shaders';

/** More inks than this only make mud, in the water and in the music. */
export const MOST_INKS = 6;
export const LEAST_AMOUNT = 0.06;
const PLACES = 7;
const SMALLEST = 0.085;
const LARGEST = 0.27;
const FADE_SECONDS = 1.1;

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
  /** An extra push that dies away, after a splash or a beat. */
  burst: number;
}

interface Flying extends Speck { wait: number }

export function radiusFor(amount: number): number {
  return SMALLEST + (LARGEST - SMALLEST) * Math.sqrt((amount - LEAST_AMOUNT) / (1 - LEAST_AMOUNT));
}

export function amountFor(radius: number): number {
  const part = Math.min(1, Math.max(0, (radius - SMALLEST) / (LARGEST - SMALLEST)));
  return LEAST_AMOUNT + (1 - LEAST_AMOUNT) * part * part;
}

export class Pond {
  readonly inks: Ink[] = [];
  /** The colour in each of the water's ink places. */
  readonly places: (string | null)[] = Array(PLACES).fill(null);
  private readonly leaving = new Float32Array(PLACES);
  private readonly fading = new Float32Array(8).fill(1);
  private flying: Flying[] = [];
  private landed: Flying[] = [];
  private stroke: Stroke | null = null;
  private ringLeft = 0;
  private ringInk = CLEAR_WATER;
  private afterRing = 0;
  private time = 0;
  private flash = 0;
  private currents = 0;
  private strongest = 0.35;

  constructor(public width: number, private readonly still: boolean, private readonly chance: () => number = Math.random) {}

  get full(): boolean { return this.inks.length >= MOST_INKS; }

  /** Puts an ink on the water. Returns nothing when there is no room for one more. */
  drop(id: string, name: string, color: string, amount: number, x: number, y: number): Ink | null {
    const place = this.places.indexOf(null);
    if (this.full || place < 0) return null;
    this.places[place] = color;
    const ink: Ink = {
      id, name, color, amount, x, y, homeX: x, homeY: y, speedX: 0, speedY: 0, radius: 0.01, ink: place,
      press: 0, ring: place, ringWidth: 0, tap: this.still ? 0 : 0.16, held: false, age: 0, burst: 1.5,
    };
    this.inks.push(ink);
    if (!this.still) this.splash(ink);
    return ink;
  }

  /** Lets an ink dissolve. */
  take(ink: Ink): void {
    const at = this.inks.indexOf(ink);
    if (at < 0) return;
    this.inks.splice(at, 1);
    this.leaving[ink.ink] = FADE_SECONDS;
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
    let best = { x: this.width / 2, y: 0.55 }, most = -Infinity;
    for (let i = 0; i < 60; i++) {
      const x = 0.24 + this.chance() * (this.width - 0.48), y = 0.34 + this.chance() * 0.42;
      const space = Math.min(...this.inks.map(ink => Math.hypot(ink.homeX - x, ink.homeY - y) - radiusFor(ink.amount)), 0.9);
      const value = space - 0.10 * Math.abs(x - this.width / 2) / this.width;
      if (value > most) { most = value; best = { x, y }; }
    }
    return best;
  }

  at(x: number, y: number): Ink | null {
    return this.inks.findLast(ink => Math.hypot(ink.x - x, ink.y - y) < ink.radius * 1.12) ?? null;
  }

  step(dt: number, heard: Heard, playing: boolean): Scene {
    this.time += dt;
    this.beat(dt, heard, playing);
    this.currents += ((playing ? 0.012 + 0.03 * heard.level : 0) - this.currents) * Math.min(1, dt * 1.5);
    for (const ink of this.inks) this.float(ink, dt, heard, playing);
    this.keepApart(dt);
    for (let place = 0; place < PLACES; place++) {
      if (this.leaving[place] <= 0) continue;
      this.leaving[place] -= dt;
      this.fading[place] = Math.exp(-dt * 4.5);
      if (this.leaving[place] <= 0) { this.fading[place] = 1; this.places[place] = null; }
    }
    this.land(dt);
    const stroke = this.stroke;
    this.stroke = null;
    return {
      drops: this.inks, specks: this.landed, stroke, fading: this.fading, calm: playing ? 0.55 : 1.3,
      currents: this.currents, flash: this.flash,
    };
  }

  /** Clears what may be used only once. */
  after(): void {
    for (const ink of this.inks) ink.tap = 0;
    this.landed = [];
  }

  private beat(dt: number, heard: Heard, playing: boolean): void {
    this.flash *= Math.exp(-dt * 9);
    this.ringLeft -= dt;
    this.afterRing -= dt;
    if (this.ringLeft <= 0 && this.ringInk === CLEAR_WATER && this.afterRing > 0) {
      // A wide clear ring is followed by a thin dark one, like a drawn outline.
      this.ringInk = LINE_INK;
      this.ringLeft = 0.045;
      this.afterRing = 0;
    }
    if (!playing) return;
    if (heard.spark > 0 && !this.still) this.flick(heard.spark);
    if (heard.hit === 0) return;
    this.strongest = Math.max(heard.hit, this.strongest * 0.93);
    const strong = heard.hit > this.strongest * 0.62;
    this.ringInk = strong ? CLEAR_WATER : LINE_INK;
    this.ringLeft = strong ? 0.07 + 0.10 * heard.hit : 0.05;
    this.afterRing = strong ? 1 : 0;
    this.flash = Math.max(this.flash, heard.hit);
    for (const ink of this.inks) {
      ink.burst = Math.max(ink.burst, (this.still ? 0.2 : 0.55) + heard.hit);
      if (!this.still) ink.tap = 0.022 + 0.05 * heard.hit;
    }
  }

  private float(ink: Ink, dt: number, heard: Heard, playing: boolean): void {
    ink.age += dt;
    const target = radiusFor(ink.amount) * (playing && !this.still ? 1 + 0.03 * heard.level + 0.05 * Math.min(1, ink.burst) : 1);
    ink.radius += (target - ink.radius) * Math.min(1, dt * (ink.age < 1 ? 5 : 9));
    ink.burst *= Math.exp(-dt * 5.5);
    const flow = playing ? 0.030 + 0.035 * heard.level : 0;
    ink.press = (flow + 0.17 * ink.burst) * ink.radius;
    ink.ring = this.ringLeft > 0 && ink.age > 0.5 ? this.ringInk : ink.ink;
    ink.ringWidth = this.ringLeft > 0 && this.ringInk === LINE_INK ? 0.0035 : 0.0055;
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

  /** Drops touch like soft balls, and the edges of the window are soft as well. */
  private keepApart(dt: number): void {
    const push = Math.min(1, dt * 7);
    for (const [i, a] of this.inks.entries()) {
      for (const b of this.inks.slice(i + 1)) {
        const dx = b.x - a.x || 0.001, dy = b.y - a.y, far = Math.hypot(dx, dy);
        const over = a.radius + b.radius + 0.045 - far;
        if (over <= 0) continue;
        const both = a.radius ** 2 + b.radius ** 2;
        for (const [ink, other, side] of [[a, b, -1], [b, a, 1]] as const) {
          if (ink.held) continue;
          const share = other.held ? 1 : other.radius ** 2 / both;
          const mx = side * dx / far * over * share * push, my = side * dy / far * over * share * push;
          ink.x += mx; ink.y += my;
          ink.homeX += mx * 0.6; ink.homeY += my * 0.6;
        }
      }
      if (a.held) continue;
      const room = a.radius * 0.9;
      const x = Math.min(this.width - room, Math.max(room, a.x)), y = Math.min(0.97 - room, Math.max(0.13 + room, a.y));
      a.x += (x - a.x) * push; a.y += (y - a.y) * push;
      a.homeX += (Math.min(this.width - room, Math.max(room, a.homeX)) - a.homeX) * push;
      a.homeY += (Math.min(0.97 - room, Math.max(0.13 + room, a.homeY)) - a.homeY) * push;
    }
  }

  /** Small droplets jump out of the water around a new drop and fall back in. */
  private splash(ink: Ink): void {
    const reach = radiusFor(ink.amount);
    for (let i = 0; i < 16; i++) {
      const turn = (i + this.chance()) / 16 * Math.PI * 2, far = reach * (1.25 + 1.1 * this.chance() ** 1.5);
      this.flying.push({
        x: ink.x + Math.cos(turn) * far, y: ink.y + Math.sin(turn) * far, radius: 0.005 + 0.016 * this.chance() ** 2,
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
        radius: 0.003 + 0.007 * this.chance() ** 2, ink, wait: 0.02 * i,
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
