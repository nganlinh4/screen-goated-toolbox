/** Draws the pond again and again, as well as this PC can, and falls asleep when nobody plays with it. */

import { Ear, SILENCE, type Heard } from './music/ear';
import type { Ink, Pond } from './pond/pond';
import { lettersOn, rgb } from './pond/styles';
import { Lettering, type Lettered } from './water/lettering';
import { Effort } from './water/effort';
import { LINE_INK, QUALITIES, Water } from './water/water';

const WATERS = {
  light: { water: '#F3F8F9', line: '#161B52' },
  dark: { water: '#0B1030', line: '#FFD98A' },
} as const;
export type Theme = keyof typeof WATERS;

/**
 * Pictures that come sooner than this after the last one are left out. So every usual screen, from
 * 60 to 240 Hz, shows 60 to 100 pictures a second, evenly, and a fast screen costs no more.
 */
export const SHORTEST_STEP = 1 / 105;
const LONGEST_STEP = 1 / 24;
/** Without music or a hand, the water stays awake this long and then slowly comes to rest. */
const AWAKE = 15;
const DOZING = 4;
const FORMING_SECONDS = 0.8;
/** While the window is pulled to another size, the water is fitted this often. */
const FIT_EVERY_MS = 90;
/** How long the graphics driver may take to come back before the page starts over. */
const DRIVER_MS = 4000;

/** How fast time passes on the water: 1 while it is awake, and less and less until it rests. */
export function pace(quiet: number): number {
  const left = Math.min(1, Math.max(0, (AWAKE + DOZING - quiet) / DOZING));
  return left * left * (3 - 2 * left);
}

export interface StageHost {
  playing(): boolean;
  /** How high the shelf reaches, as a part of the window's height. */
  floor(): number;
  /** Up to where drops may float, in the same measure. */
  top(): number;
  /** The drop under the hand. */
  near(): Ink | null;
  /** A picture was drawn. */
  drawn(): void;
  /** The graphics driver went away and did not come back. */
  lost(): void;
}

export class Stage {
  private water: Water;
  private readonly lettering = new Lettering();
  private readonly ear = new Ear();
  private readonly effort = new Effort(QUALITIES.length - 1);
  private readonly colors = new Float32Array(36);
  private readonly spectrum: Uint8Array<ArrayBuffer>;
  private frame = 0;
  private before = 0;
  private time = 0;
  private quiet = 0;
  private fitted = -Infinity;
  private fitting = 0;
  private blind = 0;
  theme: Theme = 'light';

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly pond: Pond,
    private readonly analyser: AnalyserNode,
    private readonly host: StageHost,
  ) {
    this.water = new Water(canvas);
    this.spectrum = new Uint8Array(analyser.frequencyBinCount);
    new ResizeObserver(() => this.fitSoon()).observe(canvas);
    canvas.addEventListener('webglcontextlost', event => this.goBlind(event));
    canvas.addEventListener('webglcontextrestored', () => this.seeAgain());
    document.addEventListener('visibilitychange', () => this.wake());
    this.fit();
  }

  /** Call whenever somebody touches the water or something changes. */
  wake(): void {
    this.quiet = 0;
    if (this.frame !== 0 || this.blind !== 0 || document.hidden) return;
    this.before = performance.now();
    this.frame = requestAnimationFrame(now => this.next(now));
  }

  /** The picture as it is now. */
  picture(): Promise<Blob> {
    this.draw(0);
    return new Promise((done, fail) => this.canvas.toBlob(blob => blob ? done(blob) : fail(new Error('no picture')), 'image/png'));
  }

  /** Draws every letter again, for a font that arrived late. */
  reletter(): void {
    this.lettering.forget();
    this.wake();
  }

  /** The shelf may stand higher or lower now. */
  refit(): void {
    this.fitSoon();
  }

  private next(now: number): void {
    this.frame = 0;
    if (document.hidden || this.blind !== 0) return;
    const playing = this.host.playing(), speed = playing ? 1 : pace(this.quiet);
    if (speed <= 0) return;
    // The next picture is asked for first, so trouble with this one never stops the water.
    this.frame = requestAnimationFrame(later => this.next(later));
    const gone = (now - this.before) / 1000;
    if (gone < SHORTEST_STEP) return;
    this.before = now;
    const dt = Math.min(gone, LONGEST_STEP);
    this.quiet = playing ? 0 : this.quiet + dt;
    this.step(dt * Math.max(speed, 0.01), playing ? this.listen(dt) : SILENCE, playing);
    this.host.drawn();
    const quality = this.effort.after(gone);
    if (quality !== this.water.step) this.water.resize(quality);
  }

  private step(dt: number, heard: Heard, playing: boolean): void {
    this.time += dt;
    const scene = this.pond.step(dt, heard, playing);
    this.water.move(dt, scene);
    this.pond.after();
    this.letter(heard);
    this.draw(scene.flash);
  }

  private listen(dt: number): Heard {
    this.analyser.getByteFrequencyData(this.spectrum);
    return this.ear.hear(this.spectrum, this.analyser.context.sampleRate / 2, dt);
  }

  private letter(heard: Heard): void {
    const names = this.pond.seen.map((ink): Lettered => ({
      id: ink.id, name: ink.name, x: ink.x, y: ink.y, radius: ink.radius, turn: ink.turn, skin: ink.skin, color: lettersOn(rgb(ink.color)), shown: Math.min(1, ink.age / FORMING_SECONDS),
    }));
    this.lettering.write(names, heard.voices, (strip, row) => this.water.setLetters(strip, row));
    this.water.setShapes(this.lettering.shapes(names, this.time));
  }

  private draw(flash: number): void {
    const { water, line } = WATERS[this.theme];
    this.pond.places.forEach((color, place) => { if (color) this.colors.set([...rgb(color), 1], place * 4); });
    this.colors.set([...rgb(line), 1], LINE_INK * 4);
    this.colors.set([...rgb(water), 0], (LINE_INK + 1) * 4);
    const near = this.host.near();
    this.water.draw({ colors: this.colors, night: this.theme === 'dark', lit: near ? this.pond.inks.indexOf(near) : -1 }, flash);
  }

  private fitSoon(): void {
    if (this.fitting !== 0) return;
    const wait = Math.max(0, this.fitted + FIT_EVERY_MS - performance.now());
    this.fitting = window.setTimeout(() => { this.fitting = 0; this.fit(); }, wait);
  }

  private fit(): void {
    this.fitted = performance.now();
    if (this.blind !== 0 || this.canvas.clientWidth === 0 || this.canvas.clientHeight === 0) return;
    this.water.resize();
    this.pond.reshape(this.water.width, this.host.floor(), this.host.top());
    this.wake();
  }

  /** The graphics driver started again and took the water along. It usually comes back. */
  private goBlind(event: Event): void {
    event.preventDefault();
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.blind = window.setTimeout(() => this.host.lost(), DRIVER_MS);
  }

  /** Only the ink around the drops is gone. The drops, their names and the music go on. */
  private seeAgain(): void {
    clearTimeout(this.blind);
    this.blind = 0;
    this.water = new Water(this.canvas);
    this.lettering.forget();
    this.fit();
  }
}
