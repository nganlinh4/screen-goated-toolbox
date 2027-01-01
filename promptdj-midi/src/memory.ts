/** What the page keeps between two visits. */

import { LEAST_AMOUNT, MOST_INKS } from './pond/pond';

export interface Kept {
  inks: { name: string; amount: number; x: number; y: number }[];
  /** Styles somebody wrote. Their bottles stay on the shelf. */
  own: string[];
  /** Styles of ours that somebody took off the shelf. */
  gone: string[];
  volume: number;
  drums: boolean;
  /** Whether the one hint was understood. */
  knows: boolean;
  /** Whether somebody was told how to clear the shelf. */
  clears: boolean;
}

const KEY = 'dj-ink';
const MOST_OWN = 40;
export const LONGEST_NAME = 120;

export const FIRST_VISIT: Kept = {
  inks: [
    { name: 'Bossa Nova', amount: 0.85, x: 0.28, y: 0.56 },
    { name: 'Lo-fi', amount: 0.45, x: 0.68, y: 0.70 },
    { name: 'Lush Strings', amount: 0.3, x: 0.70, y: 0.34 },
  ],
  own: [], gone: [], volume: 1, drums: true, knows: false, clears: false,
};

export function recall(store: Pick<Storage, 'getItem'>): Kept {
  try {
    const raw = JSON.parse(store.getItem(KEY) ?? 'null');
    if (!raw || !Array.isArray(raw.inks) || !Array.isArray(raw.own)) return FIRST_VISIT;
    const part = (value: unknown, least: number) => typeof value === 'number' && value >= least && value <= 1;
    return {
      inks: raw.inks.filter((ink: Kept['inks'][number]) => isName(ink?.name) && part(ink.amount, LEAST_AMOUNT) && part(ink.x, 0) && part(ink.y, 0)).slice(0, MOST_INKS),
      own: raw.own.filter(isName).slice(-MOST_OWN),
      gone: Array.isArray(raw.gone) ? raw.gone.filter(isName) : [],
      volume: part(raw.volume, 0) ? raw.volume : 1,
      drums: raw.drums !== false,
      knows: raw.knows === true,
      clears: raw.clears === true,
    };
  } catch {
    return FIRST_VISIT;
  }
}

export function keep(store: Pick<Storage, 'setItem'>, kept: Kept): void {
  try {
    store.setItem(KEY, JSON.stringify({ ...kept, own: kept.own.slice(-MOST_OWN) }));
  } catch {
    // A full disk only costs the next visit its memory.
  }
}

function isName(value: unknown): value is string {
  return typeof value === 'string' && value.trim() !== '' && value.length <= LONGEST_NAME;
}
