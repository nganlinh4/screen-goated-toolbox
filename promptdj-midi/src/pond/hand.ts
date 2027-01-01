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
  /** The strip at the top is the title bar of the window, where there is a window. */
  inWindow(): boolean;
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

interface Place { x: number; y: number }

type Doing =
  | { kind: 'stir' }
  | { kind: 'pull'; ink: Ink; dx: number; dy: number }
  /** A `fresh` drop came out of its bottle and has not fallen yet. */
  | { kind: 'carry'; ink: Ink; dx: number; dy: number; fresh: boolean }
  /** Two fingers hold a drop. `reach` is its size for every unit between them. */
  | { kind: 'pinch'; ink: Ink; dx: number; dy: number; reach: number };

export class Hand {
  private what: Doing | null = null;
  private last: Place | null = null;
  private pointer = -1;
  private readonly fingers = new Map<number, Place>();
  near: Ink | null = null;

  constructor(private readonly water: HTMLElement, private readonly pond: Pond, private readonly events: HandEvents) {
    water.addEventListener('pointerdown', event => this.down(event));
    water.addEventListener('pointermove', event => this.move(event));
    for (const name of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) water.addEventListener(name, event => this.up(event));
    // A finger that was lifted leaves its drop marked, so that the button on it can be pressed.
    water.addEventListener('pointerleave', event => { if (!this.what && event.pointerType !== 'touch') this.look(null); });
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

  /** Nobody holds or stirs anything. */
  get free(): boolean { return this.what === null; }

  /** Takes a drop that was just pulled out of its bottle. From now on it is carried like any other. */
  hold(ink: Ink, event: PointerEvent): void {
    this.grasp(event, this.place(event));
    this.what = { kind: 'carry', ink, dx: 0, dy: 0, fresh: true };
    ink.held = true;
    this.look(ink);
    this.events.touched(ink);
  }

  /** Where on the water something on the screen is. */
  place({ clientX, clientY }: { clientX: number; clientY: number }): Place {
    const box = this.water.getBoundingClientRect();
    return { x: (clientX - box.left) / box.height, y: 1 - (clientY - box.top) / box.height };
  }

  private edge(ink: Ink, x: number, y: number): boolean {
    return Math.hypot(ink.x - x, ink.y - y) > ink.skin.towards(x - ink.x, y - ink.y) * 0.84;
  }

  private onHandle(event: MouseEvent, ink: Ink | null): boolean {
    return this.events.inWindow() && event.clientY - this.water.getBoundingClientRect().top < (ink ? HANDLE : FREE_HANDLE);
  }

  private down(event: PointerEvent): void {
    if (event.button !== 0) return;
    const { x, y } = this.place(event), ink = this.pond.at(x, y);
    if (this.what) {
      this.fingers.set(event.pointerId, { x, y });
      return this.pinch();
    }
    this.events.moved();
    if (this.onHandle(event, ink)) return this.events.carryWindow();
    this.grasp(event, { x, y });
    if (!ink) { this.what = { kind: 'stir' }; return this.look(null); }
    const way = { ink, dx: ink.x - x, dy: ink.y - y };
    this.what = this.edge(ink, x, y) ? { kind: 'pull', ...way } : { kind: 'carry', ...way, fresh: false };
    ink.held = this.what.kind === 'carry';
    this.look(ink);
    this.events.touched(ink);
  }

  /** All that this finger does next belongs to the water, wherever it goes. */
  private grasp(event: PointerEvent, at: Place): void {
    this.fingers.set(event.pointerId, at);
    this.pointer = event.pointerId;
    this.water.setPointerCapture(event.pointerId);
    this.last = at;
  }

  /** A second finger came down. Together they make the drop between them larger or smaller. */
  private pinch(): void {
    const { what } = this, hold = this.grip();
    if (!what || !hold || what.kind === 'pinch') return;
    const ink = what.kind === 'stir' ? this.pond.at(hold.x, hold.y) : what.ink;
    if (!ink) return;
    if (what.kind === 'carry' && what.fresh) this.pond.plunge(ink);
    this.what = { kind: 'pinch', ink, dx: ink.x - hold.x, dy: ink.y - hold.y, reach: ink.radius / Math.max(hold.apart, 0.01) };
    ink.held = true;
    this.look(ink);
    this.events.touched(ink);
  }

  /** The middle between two fingers and how far they are apart. */
  private grip(): { x: number; y: number; apart: number } | null {
    const [a, b] = this.fingers.values();
    return b ? { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, apart: Math.hypot(a.x - b.x, a.y - b.y) } : null;
  }

  private move(event: PointerEvent): void {
    const at = this.place(event);
    const { what, last } = this;
    if (this.fingers.has(event.pointerId)) this.fingers.set(event.pointerId, at);
    if (what?.kind === 'pinch') return this.stretch(what);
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
      this.resize(what.ink, Math.hypot(what.ink.x - at.x, what.ink.y - at.y));
    }
  }

  private stretch(what: Doing & { kind: 'pinch' }): void {
    const hold = this.grip();
    if (!hold) return;
    this.events.moved();
    what.ink.x = what.ink.homeX = hold.x + what.dx;
    what.ink.y = what.ink.homeY = hold.y + what.dy;
    this.resize(what.ink, hold.apart * what.reach);
  }

  private resize(ink: Ink, radius: number): void {
    ink.amount = amountFor(radius, this.pond.scale);
    this.water.classList.toggle('returning', radius < GONE * this.pond.scale);
    this.events.changed();
  }

  private up(event: PointerEvent): void {
    const { what } = this, hold = this.grip();
    if (!this.fingers.delete(event.pointerId) && event.pointerId !== this.pointer) return;
    if (what?.kind !== 'pinch' && event.pointerId !== this.pointer) return;
    this.what = null;
    this.last = null;
    this.pointer = -1;
    this.water.classList.remove('returning');
    if (!what || what.kind === 'stir') return;
    what.ink.held = false;
    const { x, y } = this.place(event);
    const radius = what.kind === 'pinch' ? (hold?.apart ?? 1) * what.reach : Math.hypot(what.ink.x - x, what.ink.y - y);
    const gone = what.kind === 'carry' ? y < this.pond.floor : radius < GONE * this.pond.scale;
    if (gone && event.type !== 'pointercancel') return this.events.out(what.ink);
    if (what.kind === 'carry' && what.fresh) this.pond.plunge(what.ink);
    this.events.changed();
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
