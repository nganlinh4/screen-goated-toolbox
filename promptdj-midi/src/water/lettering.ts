/**
 * Poster lettering: a name is broken into lines and every line is bent until the whole word
 * fills its drop. Each letter listens to its own part of the sound and grows heavier with it.
 */

import type { Skin } from '../pond/skin';

const FAMILY = "'Google Sans Flex', 'Segoe UI', system-ui, sans-serif";
export const SHEET = { width: 1024, row: 144, rows: 21 } as const;
/** Names fill this much of their drop. */
const FILL = 0.84;
const PIECES = 20;
const CORNERS = 8;
/** Widths the shared font can take, as the canvas names them. */
const WIDTHS: readonly [CanvasFontStretch, number][] = [
  ['ultra-condensed', 0.5], ['extra-condensed', 0.625], ['condensed', 0.75], ['semi-condensed', 0.875],
  ['normal', 1], ['semi-expanded', 1.125], ['expanded', 1.25], ['extra-expanded', 1.5],
];

interface Line { text: string[]; row: number; stretch: CanvasFontStretch; lean: string }
interface Name { lines: Line[] }

export interface Lettered {
  id: string;
  name: string;
  x: number;
  y: number;
  radius: number;
  /** How far the name is turned, in radians. */
  turn: number;
  /** Letters are squeezed together with their drop. */
  skin: Skin;
  color: readonly [number, number, number];
  /** 0 while the name is still forming, 1 once it is there. */
  shown: number;
}

/** Splits a name into at most three lines of about the same length. */
export function breakLines(name: string): string[] {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const most = Math.min(3, words.length);
  let best = [words.join(' ')], score = Infinity;
  const consider = (lines: string[]) => {
    const longest = Math.max(...lines.map(line => [...line].length));
    // A round drop likes two lines best. Long lines make thin letters.
    const value = longest + [0, 3.2, 0, 1.6][lines.length];
    if (value < score) { score = value; best = lines; }
  };
  const walk = (from: number, lines: string[]) => {
    if (from === words.length) return consider(lines);
    if (lines.length === most) return;
    for (let to = from + 1; to <= words.length; to++) walk(to, [...lines, words.slice(from, to).join(' ')]);
  };
  if (words.length) walk(0, []);
  return best;
}

/** The upper and lower edge of a line at x from -1 to 1, in drop radiuses, upwards. */
export function envelope(line: number, lines: number, x: number, sway: number): { x: number; top: number; bottom: number } {
  const arc = (at: number) => Math.sqrt(Math.max(0, 1 - at * at));
  if (lines === 1) {
    const at = x * 0.93, high = Math.min(arc(at), 0.60 + 0.06 * Math.cos(at * Math.PI));
    const lift = 0.03 * Math.sin(at * 2.6 + sway);
    return { x: at, top: high + lift, bottom: -high + lift };
  }
  const gap = 0.035;
  if (lines === 2) {
    const at = x * 0.90, seam = 0.07 * Math.sin(at * 2.6 + sway);
    return line === 0 ? { x: at, top: arc(at), bottom: seam + gap } : { x: at, top: seam - gap, bottom: -arc(at) };
  }
  const third = 0.30, upper = third + 0.05 * Math.sin(at3(x) + sway), lower = -third + 0.05 * Math.sin(at3(x) + sway + 1);
  if (line === 0) { const at = x * 0.80; return { x: at, top: arc(at), bottom: upper + gap }; }
  if (line === 2) { const at = x * 0.80; return { x: at, top: lower - gap, bottom: -arc(at) }; }
  return { x: x * 0.95, top: upper - gap, bottom: lower + gap };
}

const at3 = (x: number) => x * 2.4;

export class Lettering {
  /** One line at a time is drawn here and handed over. */
  private readonly strip: HTMLCanvasElement;
  private readonly pen: CanvasRenderingContext2D;
  private readonly names = new Map<string, Name>();
  private readonly rows: (string | null)[] = Array(SHEET.rows).fill(null);
  private corners = new Float32Array(0);

  constructor() {
    this.strip = document.createElement('canvas');
    this.strip.width = SHEET.width;
    this.strip.height = SHEET.row;
    // A canvas cannot ask for rounded letters itself. Inside the page it takes them from there.
    this.strip.style.display = 'none';
    document.body.append(this.strip);
    this.pen = this.strip.getContext('2d')!;
  }

  /** Draws the lines whose letters changed and hands each one over with its row. */
  write(wanted: readonly Lettered[], voices: readonly number[], hand: (strip: HTMLCanvasElement, row: number) => void): void {
    const ids = new Set(wanted.map(entry => `${entry.id}:${entry.name}`));
    for (const key of this.names.keys()) {
      if (ids.has(key)) continue;
      this.names.delete(key);
      this.rows.forEach((owner, row) => { if (owner === key) this.rows[row] = null; });
    }
    wanted.forEach((entry, place) => {
      const key = `${entry.id}:${entry.name}`;
      const name = this.names.get(key) ?? this.start(key, entry.name);
      name.lines.forEach((line, n) => {
        const weights = line.text.map((_, i) => weight(voices[(i * 3 + n * 5 + place * 2) % voices.length] ?? 0));
        const lean = weights.join();
        if (lean === line.lean) return;
        line.lean = lean;
        this.draw(line, weights);
        hand(this.strip, line.row);
      });
    });
  }

  forget(): void {
    for (const name of this.names.values()) for (const line of name.lines) line.lean = '';
  }

  /** The triangles for every name at its present place. */
  shapes(wanted: readonly Lettered[], time: number): Float32Array {
    const lines = wanted.reduce((sum, entry) => sum + (this.names.get(`${entry.id}:${entry.name}`)?.lines.length ?? 0), 0);
    const needed = lines * PIECES * 6 * CORNERS;
    if (this.corners.length !== needed) this.corners = new Float32Array(needed);
    let at = 0;
    const put = (x: number, y: number, u: number, v: number, color: readonly number[], alpha: number) => {
      this.corners.set([x, y, u, v, color[0] * alpha, color[1] * alpha, color[2] * alpha, alpha], at);
      at += CORNERS;
    };
    for (const entry of wanted) {
      const name = this.names.get(`${entry.id}:${entry.name}`);
      if (!name) continue;
      const size = entry.radius * FILL * (0.7 + 0.3 * entry.shown), cos = Math.cos(entry.turn), sin = Math.sin(entry.turn);
      name.lines.forEach((line, n) => {
        const edge = (piece: number) => envelope(n, name.lines.length, piece / PIECES * 2 - 1, time * 0.8 + entry.x * 5);
        const high = (line.row + 0.02) / SHEET.rows, low = (line.row + 0.98) / SHEET.rows;
        for (let piece = 0; piece < PIECES; piece++) {
          const a = edge(piece), b = edge(piece + 1), u0 = piece / PIECES, u1 = (piece + 1) / PIECES;
          const corner = (e: typeof a, top: boolean, u: number) => {
            const flat = top ? e.top : e.bottom, x = e.x * cos - flat * sin, y = e.x * sin + flat * cos;
            const here = size * (1 + Math.hypot(x, y) * (entry.skin.towards(x, y) / entry.radius - 1));
            put(entry.x + x * here, entry.y + y * here, u, top ? high : low, entry.color, entry.shown);
          };
          corner(a, true, u0); corner(a, false, u0); corner(b, true, u1);
          corner(b, true, u1); corner(a, false, u0); corner(b, false, u1);
        }
      });
    }
    return this.corners;
  }

  private start(key: string, text: string): Name {
    const broken = breakLines(text.toLocaleUpperCase());
    const lines = broken.map((line, n): Line => {
      const row = this.rows.indexOf(null);
      this.rows[row] = key;
      const letters = [...new Intl.Segmenter().segment(line)].map(part => part.segment);
      // What one letter has room for decides how wide the font should be.
      const middle = envelope(n, broken.length, 0, 0);
      const room = 2 * 0.9 / letters.length / (middle.top - middle.bottom);
      this.pen.font = `750 100px ${FAMILY}`;
      this.pen.fontStretch = 'normal';
      const natural = this.pen.measureText(line).width / letters.length / 71;
      const stretch = WIDTHS.reduce((best, width) => Math.abs(width[1] - room / natural) < Math.abs(best[1] - room / natural) ? width : best);
      return { text: letters, row, stretch: stretch[0], lean: '' };
    });
    const name = { lines };
    this.names.set(key, name);
    return name;
  }

  private draw(line: Line, weights: readonly number[]): void {
    const { pen } = this, whole = line.text.join('');
    pen.clearRect(0, 0, SHEET.width, SHEET.row);
    pen.fillStyle = '#fff';
    pen.fontStretch = line.stretch;
    const size = 100;
    pen.font = `700 ${size}px ${FAMILY}`;
    pen.fontStretch = line.stretch;
    const box = pen.measureText(whole);
    const tall = (SHEET.row * 0.94) / (box.actualBoundingBoxAscent + box.actualBoundingBoxDescent);
    const widths = line.text.map((letter, i) => {
      pen.font = `${weights[i]} ${size}px ${FAMILY}`;
      pen.fontStretch = line.stretch;
      return pen.measureText(letter).width;
    });
    const wide = (SHEET.width - 16) / widths.reduce((sum, width) => sum + width, 0);
    let x = 8;
    line.text.forEach((letter, i) => {
      pen.font = `${weights[i]} ${size}px ${FAMILY}`;
      pen.fontStretch = line.stretch;
      pen.setTransform(wide, 0, 0, tall, x, SHEET.row * 0.03 + box.actualBoundingBoxAscent * tall);
      pen.fillText(letter, 0, 0);
      x += widths[i] * wide;
    });
    pen.setTransform(1, 0, 0, 1, 0, 0);
  }
}

/** Few steps, so a letter is drawn again only when it looks different. */
function weight(voice: number): number {
  return 600 + Math.round(Math.min(1, Math.max(0, voice)) * 8) * 50;
}
