/** What the page and the Windows app tell each other. */

export interface Prompt { text: string; weight: number }

export type Order =
  | { do: 'get' }
  | { do: 'play'; take: number; prompts: Prompt[]; blocks: number; drums: boolean }
  | { do: 'steer'; take: number; prompts: Prompt[]; drums: boolean }
  | { do: 'more'; take: number; blocks: number }
  /** The music keeps running out, so a quicker way to make it is welcome. */
  | { do: 'hurry' }
  | { do: 'stop' };

export type Engine =
  | { state: 'missing' | 'starting' | 'failed' }
  | { state: 'getting'; percent: number }
  | { state: 'ready'; blockMs: number };

export interface Settings { lang?: string; theme?: string }

export interface News {
  engine(engine: Engine): void;
  music(take: number, sound: Int16Array<ArrayBuffer>): void;
  settings(settings: Settings): void;
  /** The window is closing. */
  silence(): void;
}

interface Bridge { postMessage(message: string): void }

const bridge = () => (window as { ipc?: Bridge }).ipc;

export function order(what: Order): void {
  bridge()?.postMessage(JSON.stringify(what));
}

export function window_(what: 'drag_window' | 'minimize_window' | 'close_window'): void {
  bridge()?.postMessage(what);
}

/** Only the app itself can send messages into this page. */
export function listen(news: News): void {
  window.addEventListener('message', event => {
    if (event.origin !== location.origin || typeof event.data !== 'object' || event.data === null) return;
    const { type, ...rest } = event.data;
    if (type === 'dj-engine') news.engine(rest as Engine);
    else if (type === 'dj-music') news.music(rest.take, samples(rest.sound));
    else if (type === 'dj-settings') news.settings(rest as Settings);
    else if (type === 'dj-silence') news.silence();
  });
}

function samples(base64: string): Int16Array<ArrayBuffer> {
  const text = atob(base64), bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  return new Int16Array(bytes.buffer);
}
