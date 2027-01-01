/** The shelf along the bottom: play, the ink bottles and the few switches. */

import type { Style } from '../pond/styles';
import { el, still } from './dom';
import { ICONS } from './icons';
import type { Lift } from './lift';
import type { Speech, Word } from './words';

export interface ShelfEvents {
  play(): void;
  pick(style: Style, from: DOMRect): void;
  add(from: DOMRect): void;
  drums(on: boolean): void;
  record(): void;
  picture(): void;
  midi(): void;
  volume(volume: number): void;
}

export interface ShelfState {
  playing: boolean;
  /** From 0 to 1 while the engine is being fetched, otherwise nothing. */
  progress: number | null;
  waiting: boolean;
  drums: boolean;
  recording: string | null;
  volume: number;
  full: boolean;
  midi: boolean;
}

/** The other bottles close a gap, or make one, in this time. */
const SLIDE_MS = 260;

export class Shelf {
  readonly root: HTMLElement;
  private readonly playButton = el('button', { class: 'play' });
  private readonly bottles = el('div', { class: 'bottles' });
  private readonly addButton = el('button', { class: 'round add', html: ICONS.add });
  private readonly drumsButton = el('button', { class: 'pill' });
  private readonly recordButton = el('button', { class: 'pill record' });
  private readonly pictureButton = el('button', { class: 'round picture', html: ICONS.image });
  private readonly midiButton = el('button', { class: 'round midi', html: ICONS.piano });
  private readonly volumeIcon = el('span', { class: 'speaker' });
  private readonly volumeSlider = el('input', { type: 'range', min: 0, max: 1, step: 0.01 });
  private readonly shown = new Map<string, HTMLElement>();

  constructor(private readonly speech: Speech, private readonly lift: Lift, private readonly events: ShelfEvents) {
    const box = (element: Element) => element.getBoundingClientRect();
    this.playButton.onclick = () => events.play();
    this.addButton.onclick = () => events.add(box(this.addButton));
    this.drumsButton.onclick = () => events.drums(this.drumsButton.ariaPressed !== 'true');
    this.recordButton.onclick = () => events.record();
    this.pictureButton.onclick = () => events.picture();
    this.midiButton.onclick = () => events.midi();
    this.volumeSlider.oninput = () => events.volume(Number(this.volumeSlider.value));
    this.bottles.addEventListener('wheel', event => {
      if (event.deltaX === 0) { this.bottles.scrollLeft += event.deltaY; event.preventDefault(); }
    }, { passive: false });
    this.root = el('footer', {}, this.playButton, this.bottles, this.addButton, this.drumsButton, this.recordButton,
      this.pictureButton, this.midiButton, el('label', { class: 'volume' }, this.volumeIcon, this.volumeSlider));
  }

  /** The bottles that are still full, which are the styles not in the water. */
  fill(styles: readonly Style[]): void {
    const names = new Set(styles.map(style => style.name)), gone = [...this.shown.keys()].filter(name => !names.has(name));
    if (gone.length === 0 && styles.length === this.shown.size) return;
    const before = new Map([...this.shown.values()].map(bottle => [bottle, bottle.offsetLeft]));
    for (const name of gone) { this.shown.get(name)!.remove(); this.shown.delete(name); }
    let next = this.bottles.firstElementChild;
    for (const style of styles) {
      const bottle = this.shown.get(style.name) ?? this.make(style);
      if (bottle === next) next = next.nextElementSibling;
      else this.bottles.insertBefore(bottle, next);
    }
    if (before.size > 0 && !still) this.slide(before);
  }

  /** Shows the bottle of a style without its ink, or with it again. */
  empty(name: string, empty: boolean): void {
    this.shown.get(name)?.classList.toggle('empty', empty);
  }

  /** Brings the bottle of a style into view, still empty, and tells where its ink will be. */
  expect(name: string): { x: number; y: number } | null {
    const bottle = this.shown.get(name), row = this.bottles;
    if (!bottle) return null;
    this.empty(name, true);
    const middle = bottle.offsetLeft + bottle.offsetWidth / 2 - row.clientWidth / 2;
    const left = Math.min(row.scrollWidth - row.clientWidth, Math.max(0, middle)), ink = bottle.firstElementChild!.getBoundingClientRect();
    const at = { x: ink.x + ink.width / 2 + row.scrollLeft - left, y: ink.y + ink.height / 2 };
    row.scrollTo({ left, behavior: 'smooth' });
    return at;
  }

  private make(style: Style): HTMLElement {
    const bottle = el('button', { class: 'bottle', style: `--ink: ${style.ink}` }, el('i'), style.name);
    this.lift.watch(bottle, style, () => {
      if (!bottle.classList.contains('empty')) this.events.pick(style, bottle.firstElementChild!.getBoundingClientRect());
    });
    this.shown.set(style.name, bottle);
    return bottle;
  }

  /** Lets every bottle glide from where it was, and new ones appear in the gap. */
  private slide(before: ReadonlyMap<HTMLElement, number>): void {
    for (const bottle of this.shown.values()) {
      const was = before.get(bottle), way = (was ?? 0) - bottle.offsetLeft;
      if (was === undefined) bottle.animate([{ opacity: 0 }, { opacity: 1 }], SLIDE_MS);
      else if (way !== 0) bottle.animate([{ translate: `${way}px 0` }, { translate: '0 0' }], { duration: SLIDE_MS, easing: 'cubic-bezier(.3, .9, .3, 1)' });
    }
  }

  show(state: ShelfState): void {
    const { speech } = this;
    const name = (button: HTMLElement, word: Word) => { button.title = button.ariaLabel = speech.say(word); };
    const busy = state.playing || state.waiting || state.progress !== null;
    swap(this.playButton, 'icon', busy ? 'pause' : 'play', () => { this.playButton.innerHTML = busy ? ICONS.pause : ICONS.play; });
    name(this.playButton, busy ? 'pause' : 'play');
    this.playButton.classList.toggle('waiting', state.waiting && state.progress === null);
    this.playButton.style.setProperty('--done', String(state.progress ?? 0));
    name(this.addButton, 'add_style');
    name(this.pictureButton, 'save_picture');
    name(this.midiButton, 'midi');
    this.midiButton.ariaPressed = String(state.midi);
    this.drumsButton.textContent = speech.say('drums');
    this.drumsButton.ariaPressed = String(state.drums);
    this.recordButton.textContent = state.recording ?? speech.say('record');
    this.recordButton.ariaLabel = speech.say(state.recording === null ? 'record' : 'stop_recording');
    this.recordButton.ariaPressed = String(state.recording !== null);
    this.volumeSlider.ariaLabel = speech.say('volume');
    this.volumeSlider.value = String(state.volume);
    this.volumeSlider.style.setProperty('--done', String(state.volume));
    const silent = state.volume === 0;
    swap(this.volumeIcon, 'icon', String(silent), () => { this.volumeIcon.innerHTML = silent ? ICONS.volumeOff : ICONS.volumeUp; });
    this.bottles.classList.toggle('full', state.full);
  }
}

/** Changes the content only when it is another one, so nothing flickers. */
function swap(element: HTMLElement, key: string, value: string, change: () => void): void {
  if (element.dataset[key] === value) return;
  element.dataset[key] = value;
  change();
}
