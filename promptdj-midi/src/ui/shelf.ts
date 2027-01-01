/** The shelf along the bottom: play, the ink bottles and the few switches. */

import type { Style } from '../pond/styles';
import { el } from './dom';
import { ICONS } from './icons';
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
  private shown = '';

  constructor(private readonly speech: Speech, private readonly events: ShelfEvents) {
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
    const key = styles.map(style => style.name + style.ink).join('|');
    if (key === this.shown) return;
    this.shown = key;
    this.bottles.replaceChildren(...styles.map(style => {
      const bottle = el('button', { class: 'bottle', style: `--ink: ${style.ink}` }, el('i'), style.name);
      bottle.onclick = () => this.events.pick(style, bottle.firstElementChild!.getBoundingClientRect());
      return bottle;
    }));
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
