/** What a keyboard and a screen reader find on the water, and the edge a hand can pull. */

import type { Ink } from '../pond/pond';
import { el } from './dom';
import { ICONS } from './icons';
import type { Speech } from './words';

export interface FloatEvents {
  set(ink: Ink, amount: number): void;
  out(ink: Ink): void;
  write(ink: Ink): void;
}

interface Float { root: HTMLElement; remove: HTMLButtonElement; place: string }

export class Floats {
  readonly root = el('div', { class: 'floats' });
  private readonly floats = new Map<string, Float>();

  constructor(private readonly speech: Speech, private readonly events: FloatEvents) {}

  /** `height` is the window's, in pixels. */
  show(inks: readonly Ink[], near: Ink | null, height: number): void {
    for (const [id, float] of this.floats) {
      if (inks.some(ink => ink.id === id)) continue;
      float.root.remove();
      this.floats.delete(id);
    }
    for (const ink of inks) {
      const float = this.floats.get(ink.id) ?? this.add(ink);
      // The button sits on the rim, also where the drop is pressed flat.
      float.root.style.setProperty('--out', (ink.skin.towards(1, 1) / ink.radius).toFixed(2));
      const size = Math.round(ink.radius * 2 * height);
      const place = `translate(${Math.round(ink.x * height)}px, ${Math.round((1 - ink.y) * height)}px) translate(-50%, -50%)`;
      if (place + size !== float.place) {
        float.place = place + size;
        float.root.style.transform = place;
        float.root.style.width = float.root.style.height = `${size}px`;
      }
      float.root.classList.toggle('near', ink === near && !ink.held);
      float.root.ariaLabel = this.speech.say('amount', { name: ink.name });
      float.root.ariaValueNow = String(Math.round(ink.amount * 100));
      float.remove.title = float.remove.ariaLabel = this.speech.say('remove', { name: ink.name });
    }
  }

  focus(ink: Ink): void {
    this.floats.get(ink.id)?.root.focus();
  }

  private add(ink: Ink): Float {
    const remove = el('button', { html: ICONS.close });
    remove.onclick = () => this.events.out(ink);
    const root = el('div', { class: 'float', role: 'slider', tabindex: 0, 'aria-valuemin': 0, 'aria-valuemax': 100 }, remove);
    root.onkeydown = event => {
      if (event.target !== root) return;
      const step = { ArrowUp: 0.05, ArrowRight: 0.05, ArrowDown: -0.05, ArrowLeft: -0.05, PageUp: 0.2, PageDown: -0.2 }[event.key];
      if (step) this.events.set(ink, ink.amount + step);
      else if (event.key === 'Delete' || event.key === 'Backspace') this.events.out(ink);
      else if (event.key === 'Enter') this.events.write(ink);
      else return;
      event.preventDefault();
    };
    this.root.append(root);
    const float = { root, remove, place: '' };
    this.floats.set(ink.id, float);
    return float;
  }
}
