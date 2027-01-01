/** Paper on the water: it is laid down, lifted off, and the picture is on it. */

import { SAMPLE_RATE } from '../music/player';
import { el } from './dom';
import { ICONS } from './icons';
import type { Speech } from './words';

/** Lays paper on the water and peels it off towards the shelf. */
export async function peel(over: HTMLElement, picture: Blob, still: boolean): Promise<void> {
  if (still) return;
  const url = URL.createObjectURL(picture);
  const print = el('img', { class: 'print', src: url, alt: '' });
  const paper = el('div', { class: 'paper' }, print);
  await print.decode().catch(() => undefined);
  over.append(paper);
  await Promise.all(paper.getAnimations({ subtree: true }).map(animation => animation.finished)).catch(() => undefined);
  paper.remove();
  URL.revokeObjectURL(url);
}

/** No line may end here, so that no name is torn apart at its hyphen. */
const TOGETHER = '\u2060';

/** What comes out of a recording: the music in a sleeve with its own picture. */
export class Sleeve {
  readonly root = el('dialog', { class: 'sleeve' });
  private urls: string[] = [];
  private readonly sound = el('audio', { controls: true });

  constructor(private readonly speech: Speech, private readonly save: (file: Blob, name: string) => void, listening: () => void) {
    this.sound.addEventListener('play', listening);
    this.root.addEventListener('close', () => this.empty());
    this.root.addEventListener('click', event => { if (event.target === this.root) this.root.close(); });
  }

  setVolume(volume: number): void {
    this.sound.volume = volume;
  }

  open(music: Blob, picture: Blob, names: string, file: string): void {
    this.empty();
    const url = (blob: Blob) => { const made = URL.createObjectURL(blob); this.urls.push(made); return made; };
    const { speech } = this;
    this.sound.src = url(music);
    const button = (icon: string, words: string, blob: Blob, name: string) => {
      const made = el('button', { class: 'pill', html: icon });
      made.append(words);
      made.onclick = () => this.save(blob, name);
      return made;
    };
    const close = el('button', { class: 'round', html: ICONS.close, title: speech.say('close'), 'aria-label': speech.say('close') });
    close.onclick = () => this.root.close();
    this.root.replaceChildren(
      el('img', { src: url(picture), alt: '' }),
      el('div', {}, el('h2', {}, names.replaceAll('-', `${TOGETHER}-${TOGETHER}`)), el('p', {}, clock((music.size - 44) / 4 / SAMPLE_RATE)), this.sound,
        el('div', { class: 'row' }, button(ICONS.download, speech.say('save_music'), music, `${file}.wav`), button(ICONS.image, speech.say('save_picture'), picture, `${file}.png`))),
      close,
    );
    this.root.ariaLabel = speech.say('recording_of', { names });
    this.root.showModal();
  }

  private empty(): void {
    this.sound.pause();
    this.sound.removeAttribute('src');
    this.urls.splice(0).forEach(url => URL.revokeObjectURL(url));
  }
}

export function clock(seconds: number): string {
  const whole = Math.floor(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}
