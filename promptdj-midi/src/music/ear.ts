/** Hears the music the way the water needs it: how full it is, and when something hits. */

export interface Heard {
  /** From 0 to 1. */
  level: number;
  /** One voice for each part of the sound, from low to high. */
  voices: readonly number[];
  /** How hard the low end hit just now, or 0. */
  hit: number;
  /** How hard something bright hit just now, or 0. */
  spark: number;
}

export const SILENCE: Heard = { level: 0, voices: Array(12).fill(0), hit: 0, spark: 0 };

const VOICES = 12;
const LOWEST = 45;
const HIGHEST = 9000;

/** Notices a rise that stands out from the last two seconds. */
class Listener {
  private before = 0;
  private usual = 0;
  private wait = 0;

  constructor(private readonly pause: number, private readonly least: number) {}

  hear(now: number, dt: number): number {
    const rise = Math.max(0, now - this.before);
    this.before = Math.max(now, this.before - dt * 2.2);
    this.usual += (rise - this.usual) * Math.min(1, dt / 1.6);
    this.wait -= dt;
    if (this.wait > 0 || rise < this.least || rise < this.usual * 3.2) return 0;
    this.wait = this.pause;
    return Math.min(1, rise / 0.34);
  }
}

export class Ear {
  private readonly low = new Listener(0.17, 0.055);
  private readonly high = new Listener(0.10, 0.06);
  private readonly voices: number[] = Array(VOICES).fill(0);
  private level = 0;

  /** `spectrum` holds loudness from 0 to 255 for evenly spaced tones up to `highest`. */
  hear(spectrum: Uint8Array, highest: number, dt: number): Heard {
    const part = (from: number, to: number) => {
      const first = Math.max(1, Math.floor(from / highest * spectrum.length));
      const last = Math.max(first + 1, Math.ceil(to / highest * spectrum.length));
      let sum = 0;
      for (let i = first; i < last && i < spectrum.length; i++) sum += spectrum[i];
      return sum / (last - first) / 255;
    };
    for (let i = 0; i < VOICES; i++) {
      const from = LOWEST * (HIGHEST / LOWEST) ** (i / VOICES), to = LOWEST * (HIGHEST / LOWEST) ** ((i + 1) / VOICES);
      const now = Math.max(0, part(from, to) - 0.25) / 0.6;
      // Voices jump up at once and sink slowly, as a needle would.
      this.voices[i] = now > this.voices[i] ? now : this.voices[i] + (now - this.voices[i]) * Math.min(1, dt * 7);
    }
    const loud = part(60, 6000) * 1.3;
    this.level += (loud - this.level) * Math.min(1, dt * 6);
    return {
      level: Math.min(1, this.level),
      voices: this.voices,
      hit: this.low.hear(part(40, 170), dt),
      spark: this.high.hear(part(3500, 11000), dt),
    };
  }
}
