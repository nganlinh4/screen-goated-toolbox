/**
 * Plays the blocks of music as the engine makes them. It keeps a reserve of blocks that are made
 * or ordered, so the engine is always the same few ahead and rests when nobody listens.
 *
 * A short reserve follows the hand quickly, a long one survives a busy PC. So it grows as soon as
 * the music comes late, before anybody hears a gap, and shrinks again after a calm while.
 */

import type { Order } from '../host';
import type { Recorder } from './recorder';

export const SAMPLE_RATE = 48_000;
export const BLOCK_SECONDS = 0.16;
/** Blocks to have before the music starts, unless the PC is slow. */
const START = 8;
/** Reserves in blocks: the least on a quick PC, the least on a slow one, and the most. */
const QUICK = 5;
const SLOW = 13;
const MOST = 38;
/** With this share of the reserve left, the music comes late. */
const LATE = 0.4;
/** Punctual blocks after which the reserve may be one shorter: about 16 seconds. */
const CALM = 100;
/** Gaps in one piece of music that prove the engine cannot keep up. */
const TOO_MANY_GAPS = 3;
const FADE_SECONDS = 0.14;

export type Playing = 'silent' | 'filling' | 'playing';

export class Player {
  readonly context: AudioContext;
  /** Everything that is heard, before the volume. */
  readonly tap: GainNode;
  private readonly volume: GainNode;
  private sources = new Set<AudioBufferSourceNode>();
  private waiting: Int16Array<ArrayBuffer>[] = [];
  private take = 0;
  private shortest = QUICK;
  private reserve = START;
  /** Blocks that are ordered and not here yet. */
  private due = 0;
  private late = false;
  private punctual = 0;
  private gaps = 0;
  private end = 0;
  private loudness = 1;
  state: Playing = 'silent';

  constructor(
    private readonly order: (what: Order) => void,
    private readonly recorder: Recorder,
    private readonly changed: (state: Playing) => void,
    context = new AudioContext({ sampleRate: SAMPLE_RATE, latencyHint: 'playback' }),
  ) {
    this.context = context;
    this.tap = context.createGain();
    this.volume = context.createGain();
    this.tap.connect(this.volume);
    this.volume.connect(context.destination);
  }

  /** The engine says how long one block takes it. */
  measure(blockMs: number): void {
    this.shortest = blockMs < BLOCK_SECONDS * 1000 * 0.75 ? QUICK : SLOW;
    this.reserve = this.start;
  }

  setVolume(volume: number): void {
    this.loudness = volume;
    this.volume.gain.setTargetAtTime(volume, this.context.currentTime, 0.02);
  }

  /** Starts new music. Returns its number, which steers it. */
  play(prompts: { text: string; weight: number }[], drums: boolean): number {
    this.silence();
    void this.context.resume();
    this.tap.gain.cancelScheduledValues(this.context.currentTime);
    this.tap.gain.setValueAtTime(1, this.context.currentTime);
    this.take += 1;
    this.turn('filling');
    this.due = this.reserve;
    this.late = false;
    this.punctual = 0;
    this.gaps = 0;
    this.order({ do: 'play', take: this.take, prompts, blocks: this.reserve, drums });
    return this.take;
  }

  steer(prompts: { text: string; weight: number }[], drums: boolean): void {
    if (this.state !== 'silent') this.order({ do: 'steer', take: this.take, prompts, drums });
  }

  stop(): void {
    if (this.state === 'silent') return;
    this.order({ do: 'stop' });
    const now = this.context.currentTime;
    this.tap.gain.cancelScheduledValues(now);
    this.tap.gain.setValueAtTime(1, now);
    this.tap.gain.linearRampToValueAtTime(0, now + FADE_SECONDS);
    for (const source of this.sources) { source.onended = null; source.stop(now + FADE_SECONDS); }
    this.recorder.cut(now + FADE_SECONDS);
    this.sources.clear();
    this.waiting = [];
    this.take += 1;
    this.turn('silent');
    const { take } = this;
    // A sleeping output uses no power.
    setTimeout(() => { if (this.take === take) void this.context.suspend(); }, 1000);
  }

  hear(take: number, sound: Int16Array<ArrayBuffer>): void {
    if (take !== this.take || this.state === 'silent') return;
    this.due -= 1;
    if (this.state === 'playing') return this.schedule(sound);
    this.waiting.push(sound);
    if (this.waiting.length < this.start) return;
    this.end = this.context.currentTime + 0.05;
    const ready = this.waiting;
    this.waiting = [];
    this.turn('playing');
    for (const block of ready) this.schedule(block);
  }

  private schedule(sound: Int16Array<ArrayBuffer>): void {
    const { context } = this, frames = sound.length / 2;
    const buffer = context.createBuffer(2, frames, SAMPLE_RATE);
    for (const side of [0, 1]) {
      const channel = buffer.getChannelData(side);
      for (let i = 0; i < frames; i++) channel[i] = sound[i * 2 + side] / 32768;
    }
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(this.tap);
    source.start(this.end);
    this.recorder.add(this.end, sound);
    this.end += frames / SAMPLE_RATE;
    this.sources.add(source);
    source.onended = () => {
      this.sources.delete(source);
      if (this.state !== 'playing') return;
      if (this.sources.size > 0) this.watch();
      else this.gap();
      this.orderMore();
    };
  }

  /** Changes the reserve by how much of it is left. */
  private watch(): void {
    const left = this.sources.size;
    if (left <= Math.ceil(this.reserve * LATE)) {
      this.punctual = 0;
      if (!this.late) this.grow();
      this.late = true;
      return;
    }
    this.late = false;
    this.punctual = left >= this.reserve - 2 ? this.punctual + 1 : 0;
    if (this.punctual < CALM || this.reserve === this.shortest) return;
    this.reserve -= 1;
    this.punctual = 0;
  }

  /** The music ran out. It goes on as soon as it could start, and the longer reserve fills up meanwhile. */
  private gap(): void {
    this.grow();
    this.late = false;
    this.turn('filling');
    this.gaps += 1;
    if (this.gaps === TOO_MANY_GAPS) this.order({ do: 'hurry' });
  }

  private get start(): number { return Math.max(START, this.shortest); }

  private grow(): void {
    this.reserve = Math.min(MOST, Math.ceil(this.reserve * 1.5));
  }

  private orderMore(): void {
    const blocks = this.reserve - this.due - this.sources.size;
    if (blocks <= 0) return;
    this.due += blocks;
    this.order({ do: 'more', take: this.take, blocks });
  }

  private silence(): void {
    for (const source of this.sources) { source.onended = null; source.stop(); }
    this.sources.clear();
    this.waiting = [];
  }

  private turn(state: Playing): void {
    if (this.state === state) return;
    this.state = state;
    this.changed(state);
  }

  get level(): number { return this.loudness; }
}
