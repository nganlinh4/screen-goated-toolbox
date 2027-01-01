/** Draws the pond again and again, as well as this PC can, and rests when nothing moves. */

import { Ear, SILENCE, type Heard } from './music/ear';
import type { Pond } from './pond/pond';
import { lettersOn, rgb } from './pond/styles';
import { Lettering, type Lettered } from './water/lettering';
import { LINE_INK, QUALITIES, Water } from './water/water';

const WATERS = {
  light: { water: '#F3F8F9', line: '#161B52' },
  dark: { water: '#0B1030', line: '#FFD98A' },
} as const;
export type Theme = keyof typeof WATERS;

/** Sixty pictures a second are enough, also on a screen that could show more. */
const SHORTEST_STEP = 1 / 66;
const LONGEST_STEP = 1 / 24;
/** Slower than this is not smooth, so the next picture may be simpler. */
const SLOW_STEP = 1 / 40;
const PATIENCE = 1.2;
const REST_AFTER = 6;
const FORMING_SECONDS = 0.8;

export class Stage {
  private readonly water: Water;
  private readonly lettering = new Lettering();
  private readonly ear = new Ear();
  private readonly colors = new Float32Array(36);
  private readonly spectrum: Uint8Array<ArrayBuffer>;
  private frame = 0;
  private before = 0;
  private time = 0;
  private slow = 0;
  private quiet = 0;
  theme: Theme = 'light';

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly pond: Pond,
    private readonly analyser: AnalyserNode,
    private readonly playing: () => boolean,
    private readonly drawn: () => void,
  ) {
    this.water = new Water(canvas);
    this.spectrum = new Uint8Array(analyser.frequencyBinCount);
    new ResizeObserver(() => this.resize()).observe(canvas);
    canvas.addEventListener('webglcontextlost', event => { event.preventDefault(); cancelAnimationFrame(this.frame); });
    canvas.addEventListener('webglcontextrestored', () => location.reload());
    document.addEventListener('visibilitychange', () => this.wake());
    this.resize();
  }

  /** Call whenever something changes. Without this a quiet pond stands still and costs nothing. */
  wake(): void {
    this.quiet = 0;
    if (this.frame !== 0 || document.hidden) return;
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

  step(dt: number, heard: Heard, playing: boolean): void {
    this.time += dt;
    const scene = this.pond.step(dt, heard, playing);
    this.water.move(dt, scene);
    this.pond.after();
    this.letter(heard);
    this.draw(scene.flash);
  }

  private next(now: number): void {
    this.frame = 0;
    const gone = (now - this.before) / 1000;
    if (gone >= SHORTEST_STEP) {
      this.before = now;
      const dt = Math.min(gone, LONGEST_STEP), playing = this.playing();
      this.step(dt, playing ? this.listen(dt) : SILENCE, playing);
      this.drawn();
      this.judge(gone);
      this.quiet = playing ? 0 : this.quiet + dt;
    }
    if (this.quiet < REST_AFTER && !document.hidden) this.frame = requestAnimationFrame(later => this.next(later));
  }

  /** Makes the picture simpler when this PC cannot keep up. */
  private judge(gone: number): void {
    if (gone > 0.5) return;
    this.slow = Math.max(0, this.slow + (gone > SLOW_STEP ? gone : -gone * 0.5));
    if (this.slow < PATIENCE || this.water.step >= QUALITIES.length - 1) return;
    this.slow = 0;
    this.water.resize(this.water.step + 1);
  }

  private listen(dt: number): Heard {
    this.analyser.getByteFrequencyData(this.spectrum);
    return this.ear.hear(this.spectrum, this.analyser.context.sampleRate / 2, dt);
  }

  private letter(heard: Heard): void {
    const names = this.pond.inks.map((ink): Lettered => ({
      id: ink.id, name: ink.name, x: ink.x, y: ink.y, radius: ink.radius, color: lettersOn(rgb(ink.color)), shown: Math.min(1, ink.age / FORMING_SECONDS),
    }));
    this.lettering.write(names, heard.voices, (strip, row) => this.water.setLetters(strip, row));
    this.water.setShapes(this.lettering.shapes(names, this.time));
  }

  private draw(flash: number): void {
    const { water, line } = WATERS[this.theme];
    this.pond.places.forEach((color, place) => { if (color) this.colors.set([...rgb(color), 1], place * 4); });
    this.colors.set([...rgb(line), 1], LINE_INK * 4);
    this.colors.set([...rgb(water), 0], (LINE_INK + 1) * 4);
    this.water.draw({ colors: this.colors, night: this.theme === 'dark' }, flash);
  }

  private resize(): void {
    if (this.canvas.clientWidth === 0 || this.canvas.clientHeight === 0) return;
    const before = this.pond.width;
    this.water.resize();
    this.pond.width = this.water.width;
    for (const ink of this.pond.inks) { ink.homeX *= this.pond.width / before; ink.x *= this.pond.width / before; }
    this.wake();
  }
}
