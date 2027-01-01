/**
 * Plays the blocks of music as the engine makes them. Whenever one has been heard it asks for
 * another, so the engine is always the same few blocks ahead and rests when nobody listens.
 */

import type { Order } from '../host';
import type { Recorder } from './recorder';

export const SAMPLE_RATE = 48_000;
export const BLOCK_SECONDS = 0.16;
/** Reserves in blocks: what a quick PC needs, what a slow one needs, and the most. */
const QUICK = 5;
const SLOW = 13;
const MOST = 38;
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
  private reserve = QUICK;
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
    this.reserve = Math.max(this.reserve, blockMs < BLOCK_SECONDS * 1000 * 0.75 ? QUICK : SLOW);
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
    if (this.state === 'playing') return this.schedule(sound);
    this.waiting.push(sound);
    if (this.waiting.length < this.reserve) return;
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
      if (this.sources.size > 0) this.order({ do: 'more', take: this.take, blocks: 1 });
      else this.refill();
    };
  }

  /** The reserve ran out, so the next one is larger. */
  private refill(): void {
    this.reserve = Math.min(MOST, Math.ceil(this.reserve * 1.5));
    this.turn('filling');
    this.order({ do: 'more', take: this.take, blocks: this.reserve });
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
