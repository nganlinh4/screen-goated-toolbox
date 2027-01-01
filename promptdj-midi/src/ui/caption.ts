/** The window's own buttons. Windows watches the middle one too, to offer its snap layouts there. */

import { maximizeAt, window_, type Frame } from '../host';
import { el } from './dom';
import { ICONS } from './icons';
import type { Speech } from './words';

export class Caption {
  private readonly minimize = el('button', { class: 'round', html: ICONS.remove });
  private readonly maximize = el('button', { class: 'round', html: ICONS.maximize, hidden: true });
  private readonly close = el('button', { class: 'round', html: ICONS.close });
  readonly root = el('nav', {}, this.minimize, this.maximize, this.close);
  private frame: Frame | null = null;

  constructor(private readonly speech: Speech, closing: () => void) {
    this.minimize.onclick = () => window_('minimize_window');
    this.maximize.onclick = () => window_('maximize_window');
    this.close.onclick = () => { closing(); window_('close_window'); };
    new ResizeObserver(() => this.point()).observe(this.root);
    addEventListener('resize', () => this.point());
    addEventListener('keydown', event => {
      if (event.key !== 'F11' && !(event.key === 'Escape' && this.frame?.full && event.target === document.body)) return;
      event.preventDefault();
      if (!event.repeat) window_('full_window');
    });
  }

  /** Called at the start and whenever the window stands differently. An app without this has no such button. */
  stand(frame: Frame): void {
    const other = this.frame?.maximized !== frame.maximized || this.frame.full !== frame.full;
    this.frame = frame;
    this.maximize.hidden = false;
    this.maximize.classList.toggle('over', frame.over);
    if (other) this.maximize.innerHTML = frame.maximized || frame.full ? ICONS.restore : ICONS.maximize;
    this.label();
  }

  /** In a narrow window these buttons would hide the name of a drop. */
  covers(): boolean {
    return this.root.offsetWidth > innerWidth * 0.2;
  }

  label(): void {
    const name = (button: HTMLElement, word: Parameters<Speech['say']>[0]) => { button.ariaLabel = this.speech.say(word); };
    name(this.minimize, 'minimize');
    name(this.maximize, this.frame?.maximized || this.frame?.full ? 'restore' : 'maximize');
    name(this.close, 'close');
  }

  private point(): void {
    if (this.frame) maximizeAt(this.maximize.getBoundingClientRect(), devicePixelRatio);
  }
}
