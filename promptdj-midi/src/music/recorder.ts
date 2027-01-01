/**
 * Keeps the music exactly as the engine made it: no loss, the volume does not matter, and
 * pauses leave no silence behind.
 */

const RATE = 48_000;
const FRAME_BYTES = 4;
/** Sound is handed to the browser in pieces of ten seconds, which it may keep on disk. */
const PIECE_BYTES = RATE * FRAME_BYTES * 10;

interface Block { from: number; sound: Int16Array<ArrayBuffer> }

export class Recorder {
  private from: number | null = null;
  /** Blocks that are not fully heard yet. Stopping may still cut them. */
  private ahead: Block[] = [];
  private loose: Int16Array<ArrayBuffer>[] = [];
  private looseBytes = 0;
  private pieces: Blob[] = [];
  private bytes = 0;

  constructor(private readonly now: () => number) {}

  get recording(): boolean { return this.from !== null; }
  /** Seconds of sound kept so far. */
  get seconds(): number { return this.bytes / FRAME_BYTES / RATE; }

  start(): void {
    this.from = this.now();
    this.loose = [];
    this.looseBytes = 0;
    this.pieces = [];
    this.bytes = 0;
  }

  /** Every block that will be played, whether or not anybody records. */
  add(from: number, sound: Int16Array<ArrayBuffer>): void {
    this.ahead.push({ from, sound });
    this.settle(this.now());
  }

  /** Nothing after this moment is heard. */
  cut(at: number): void {
    this.settle(at, true);
    this.ahead = [];
  }

  /** Returns the recording, or nothing when there was no sound. */
  stop(): Blob | null {
    this.settle(this.now(), true);
    this.from = null;
    this.flush();
    if (this.bytes === 0) return null;
    const wav = new Blob([header(this.bytes), ...this.pieces], { type: 'audio/wav' });
    this.pieces = [];
    return wav;
  }

  private settle(until: number, cutting = false): void {
    while (this.ahead.length > 0) {
      const { from, sound } = this.ahead[0], frames = sound.length / 2, to = from + frames / RATE;
      if (to > until && !cutting) return;
      if (from >= until) return;
      if (to <= until) this.ahead.shift();
      if (this.from !== null) {
        const first = Math.max(0, Math.round((this.from - from) * RATE));
        const last = Math.min(frames, Math.round((until - from) * RATE));
        if (last > first) this.keep(sound.slice(first * 2, last * 2));
      }
      if (to > until) return;
    }
  }

  private keep(sound: Int16Array<ArrayBuffer>): void {
    this.loose.push(sound);
    this.looseBytes += sound.byteLength;
    this.bytes += sound.byteLength;
    if (this.looseBytes >= PIECE_BYTES) this.flush();
  }

  private flush(): void {
    if (this.loose.length > 0) this.pieces.push(new Blob(this.loose));
    this.loose = [];
    this.looseBytes = 0;
  }
}

function header(bytes: number): ArrayBuffer {
  const view = new DataView(new ArrayBuffer(44));
  const write = (at: number, text: string) => [...text].forEach((letter, i) => view.setUint8(at + i, letter.charCodeAt(0)));
  write(0, 'RIFF');
  view.setUint32(4, 36 + bytes, true);
  write(8, 'WAVEfmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 2, true);
  view.setUint32(24, RATE, true);
  view.setUint32(28, RATE * FRAME_BYTES, true);
  view.setUint16(32, FRAME_BYTES, true);
  view.setUint16(34, 16, true);
  write(36, 'data');
  view.setUint32(40, bytes, true);
  return view.buffer;
}
