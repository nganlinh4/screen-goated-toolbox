/**
 * The hand on the water. On a drop it carries it, on the edge of a drop it makes it larger or
 * smaller, and everywhere else it stirs.
 */

import { LEAST_AMOUNT, amountFor, type Ink, type Pond } from './pond';

export interface HandEvents {
  /** An amount changed, or a drop was touched. */
  touched(ink: Ink): void;
  changed(): void;
  /** A drop was carried or shrunk away. */
  out(ink: Ink): void;
  /** Two quick clicks, on a drop or on clear water. */
  write(ink: Ink | null, x: number, y: number): void;
  /** The strip at the top is the title bar of the window. */
  carryWindow(): void;
  windowMenu(): void;
  /** The hand did anything at all, also just passing over the water. */
  moved(): void;
}

const ROD = 0.055;
const WAKE = 0.03;
/** The strip at the top that moves the window, in pixels: always, and where no drop is. */
const HANDLE = 20;
const FREE_HANDLE = 44;
/** A drop that is pulled smaller than this, as a part of the largest one, is taken out. */
const GONE = 0.045;

export class Hand {
  private what: { kind: 'carry' | 'pull'; ink: Ink; dx: number; dy: number } | { kind: 'stir' } | null = null;
  private last: { x: number; y: number } | null = null;
  private pointer = -1;
  near: Ink | null = null;

  constructor(private readonly water: HTMLElement, private readonly pond: Pond, private readonly events: HandEvents) {
    water.addEventListener('pointerdown', event => this.down(event));
    water.addEventListener('pointermove', event => this.move(event));
    for (const name of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) water.addEventListener(name, event => this.up(event));
    water.addEventListener('pointerleave', () => { if (!this.what) this.look(null); });
    water.addEventListener('dblclick', event => {
      const at = this.place(event), ink = pond.at(at.x, at.y);
      if (!this.onHandle(event, ink) && (ink || at.y > pond.floor)) events.write(ink, at.x, at.y);
    });
    water.addEventListener('contextmenu', event => {
      const at = this.place(event);
      event.preventDefault();
      if (this.onHandle(event, pond.at(at.x, at.y))) events.windowMenu();
    });
    water.addEventListener('wheel', event => {
      const at = this.place(event), ink = pond.at(at.x, at.y);
      if (!ink) return;
      event.preventDefault();
      events.moved();
      this.set(ink, ink.amount * Math.exp(-event.deltaY * 0.0014));
    }, { passive: false });
  }

  set(ink: Ink, amount: number): void {
    ink.amount = Math.min(1, Math.max(LEAST_AMOUNT, amount));
    this.events.touched(ink);
    this.events.changed();
  }

  private place(event: MouseEvent): { x: number; y: number } {
    const box = this.water.getBoundingClientRect();
    return { x: (event.clientX - box.left) / box.height, y: 1 - (event.clientY - box.top) / box.height };
  }

  private edge(ink: Ink, x: number, y: number): boolean {
    return Math.hypot(ink.x - x, ink.y - y) > ink.skin.towards(x - ink.x, y - ink.y) * 0.84;
  }

  private onHandle(event: MouseEvent, ink: Ink | null): boolean {
    return event.clientY - this.water.getBoundingClientRect().top < (ink ? HANDLE : FREE_HANDLE);
  }

  private down(event: PointerEvent): void {
    if (event.button !== 0 || this.what) return;
    const { x, y } = this.place(event), ink = this.pond.at(x, y);
    this.events.moved();
    if (this.onHandle(event, ink)) return this.events.carryWindow();
    this.pointer = event.pointerId;
    this.water.setPointerCapture(event.pointerId);
    this.last = { x, y };
    if (!ink) { this.what = { kind: 'stir' }; return; }
    this.what = { kind: this.edge(ink, x, y) ? 'pull' : 'carry', ink, dx: ink.x - x, dy: ink.y - y };
    ink.held = this.what.kind === 'carry';
    this.look(ink);
    this.events.touched(ink);
  }

  private move(event: PointerEvent): void {
    const at = this.place(event);
    const { what, last } = this;
    if (what && event.pointerId !== this.pointer) return;
    this.last = at;
    this.events.moved();
    if (!what) {
      this.look(this.pond.at(at.x, at.y), at);
      // Even a passing hand leaves a light wake.
      if (last && !this.near) this.pond.stir({ fromX: last.x, fromY: last.y, x: at.x, y: at.y, width: WAKE });
      return;
    }
    if (what.kind === 'stir') {
      if (last) this.pond.stir({ fromX: last.x, fromY: last.y, x: at.x, y: at.y, width: ROD });
    } else if (what.kind === 'carry') {
      const { ink } = what;
      ink.x = ink.homeX = at.x + what.dx;
      ink.y = ink.homeY = at.y + what.dy;
      // Let go of in the middle of a throw, it flies on a little.
      if (last) { ink.speedX = (at.x - last.x) * 12; ink.speedY = (at.y - last.y) * 12; }
      this.water.classList.toggle('returning', at.y < this.pond.floor);
    } else {
      const radius = Math.hypot(what.ink.x - at.x, what.ink.y - at.y);
      what.ink.amount = amountFor(radius, this.pond.scale);
      this.water.classList.toggle('returning', radius < GONE * this.pond.scale);
      this.events.changed();
    }
  }

  private up(event: PointerEvent): void {
    if (event.pointerId !== this.pointer) return;
    const { what } = this;
    this.what = null;
    this.pointer = -1;
    this.water.classList.remove('returning');
    if (!what || what.kind === 'stir') return;
    what.ink.held = false;
    const { x, y } = this.place(event);
    const gone = what.kind === 'carry' ? y < this.pond.floor : Math.hypot(what.ink.x - x, what.ink.y - y) < GONE * this.pond.scale;
    if (gone && event.type !== 'pointercancel') this.events.out(what.ink);
    else this.events.changed();
  }

  private look(ink: Ink | null, at?: { x: number; y: number }): void {
    this.near = ink;
    const onEdge = ink && at && this.edge(ink, at.x, at.y);
    this.water.style.cursor = !ink ? '' : onEdge ? edgeCursor(at!.x - ink.x, at!.y - ink.y) : 'grab';
  }
}

function edgeCursor(dx: number, dy: number): string {
  const turn = Math.round(Math.atan2(dy, dx) / (Math.PI / 4));
  return ['ew-resize', 'nesw-resize', 'ns-resize', 'nwse-resize'][((turn % 4) + 4) % 4];
}
