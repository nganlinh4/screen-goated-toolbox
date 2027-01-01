/** Puts pictures and recordings into Downloads. A browser does that itself, a phone app has to help. */

import { order, piece } from './host';
import { el } from './ui/dom';

const PIECE_BYTES = 1 << 20;

export class Keeper {
  onPhone = false;
  private waiting: ((saved: boolean) => void)[] = [];

  /** Says whether the file is there. */
  async save(file: Blob, name: string): Promise<boolean> {
    if (!this.onPhone) return download(file, name);
    const saved = new Promise<boolean>(done => this.waiting.push(done));
    order({ do: 'file', name, bytes: file.size });
    for (let at = 0; at < file.size; at += PIECE_BYTES) piece(await file.slice(at, at + PIECE_BYTES).arrayBuffer());
    return saved;
  }

  /** The phone answers in the order it was asked. */
  answer(saved: boolean): void {
    this.waiting.shift()?.(saved);
  }
}

function download(file: Blob, name: string): boolean {
  const link = el('a', { href: URL.createObjectURL(file), download: name });
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  return true;
}
