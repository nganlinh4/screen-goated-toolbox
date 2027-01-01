/**
 * Pulls a style out of its bottle. A droplet hangs on the hand, and where the hand reaches the
 * water it becomes a real drop. Let go of above the shelf, it goes back.
 */

import type { Style } from '../pond/styles';
import { el, still } from './dom';

export interface LiftEvents {
  /** The hand wants to pull this one out. */
  allowed(): boolean;
  /** The hand is above the water. */
  wet(event: PointerEvent): boolean;
  /** Puts the drop into the water and into the hand, or tells that the hand is busy. */
  dip(style: Style, event: PointerEvent): boolean;
  /** Let go of above the water before it was in there. */
  fall(style: Style, from: DOMRect): void;
}

/** A mouse that moved this far, in pixels, pulls. */
const PULL = 6;
const HOME_MS = 220;

interface Pull { pointer: number; style: Style; bottle: HTMLElement; x: number; y: number; droplet: HTMLElement | null }

export class Lift {
  private pull: Pull | null = null;
  /** The press that ends now was a pull and no click. */
  private pulled = false;

  constructor(private readonly over: HTMLElement, private readonly events: LiftEvents) {}

  /** Makes the bottle one that can be pulled from. `pick` is what a click does. */
  watch(bottle: HTMLElement, style: Style, pick: () => void): void {
    bottle.addEventListener('pointerdown', event => this.down(event, bottle, style));
    bottle.addEventListener('pointermove', event => this.move(event));
    bottle.addEventListener('pointerup', event => this.up(event, true));
    bottle.addEventListener('pointercancel', event => this.up(event, false));
    bottle.addEventListener('lostpointercapture', event => this.up(event, false));
    // A key clicks too, and never pulls.
    bottle.addEventListener('click', event => { if (!this.pulled || event.detail === 0) pick(); });
  }

  /** Lets go of a bottle that was only held. Says whether nothing is on its way out of one. */
  release(): boolean {
    if (this.pull?.droplet) return false;
    this.pull = null;
    this.pulled = true;
    return true;
  }

  private down(event: PointerEvent, bottle: HTMLElement, style: Style): void {
    if (event.button !== 0 || this.pull) return;
    this.pulled = false;
    bottle.setPointerCapture(event.pointerId);
    this.pull = { pointer: event.pointerId, style, bottle, x: event.clientX, y: event.clientY, droplet: null };
  }

  private move(event: PointerEvent): void {
    const { pull } = this;
    if (!pull || event.pointerId !== pull.pointer) return;
    if (!pull.droplet) {
      const across = event.clientX - pull.x, up = pull.y - event.clientY;
      // A finger that goes sideways scrolls the shelf.
      const far = event.pointerType === 'touch' ? up > PULL && up > Math.abs(across) * 0.6 : Math.hypot(across, up) > PULL;
      if (!far) return;
      this.pulled = true;
      if (!this.events.allowed()) { this.pull = null; return; }
      pull.bottle.classList.add('empty');
      pull.droplet = el('i', { class: 'falling lifted', style: `--ink: ${pull.style.ink}` });
      this.over.append(pull.droplet);
    }
    pull.droplet.style.left = `${event.clientX}px`;
    pull.droplet.style.top = `${event.clientY}px`;
    if (!this.events.wet(event) || !this.events.dip(pull.style, event)) return;
    pull.droplet.remove();
    this.pull = null;
  }

  private up(event: PointerEvent, here: boolean): void {
    const { pull } = this;
    if (!pull || event.pointerId !== pull.pointer) return;
    this.pull = null;
    const { droplet, bottle, style } = pull;
    if (!droplet) return;
    const from = droplet.getBoundingClientRect();
    if (here && this.events.wet(event)) {
      droplet.remove();
      return this.events.fall(style, from);
    }
    const home = bottle.firstElementChild!.getBoundingClientRect();
    const way = `${home.x + home.width / 2 - from.x - from.width / 2}px ${home.y + home.height / 2 - from.y - from.height / 2}px`;
    void droplet.animate({ translate: way, scale: 0.5 }, { duration: still ? 0 : HOME_MS, easing: 'cubic-bezier(.5,0,.8,.6)' }).finished.catch(() => undefined)
      .then(() => { droplet.remove(); bottle.classList.remove('empty'); });
  }
}
