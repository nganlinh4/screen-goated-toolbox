/** What the page and the app around it tell each other. The app is a window on Windows, or a phone's. */

export interface Prompt { text: string; weight: number }

export type Order =
  /** Only to a phone: the page listens now. */
  | { do: 'hello' }
  | { do: 'get' }
  | { do: 'play'; take: number; prompts: Prompt[]; blocks: number; drums: boolean }
  | { do: 'steer'; take: number; prompts: Prompt[]; drums: boolean }
  | { do: 'more'; take: number; blocks: number }
  /** The music keeps running out, so a quicker way to make it is welcome. */
  | { do: 'hurry' }
  | { do: 'stop' }
  /** Only to a phone: what its notification and its lock screen show. */
  | { do: 'now'; playing: boolean; names: string }
  /** Only to a phone: the next messages are the pieces of this file. */
  | { do: 'file'; name: string; bytes: number };

export type Engine =
  /** `unable` means that this device can never make the music in time. */
  | { state: 'missing' | 'starting' | 'failed' | 'unable' }
  | { state: 'getting'; percent: number }
  /** The device has no room for the engine: so many megabytes are missing. */
  | { state: 'full'; megabytes: number }
  | { state: 'ready'; blockMs: number };

export interface Settings { lang?: string; theme?: string }

/** How the window stands. `over` is the mouse on the maximize button, which Windows itself watches. */
export interface Frame { maximized: boolean; full: boolean; over: boolean }

/** How far the bars and the camera of a phone reach into the page, in pixels. */
export interface Edges { top: number; right: number; bottom: number; left: number }

export interface News {
  engine(engine: Engine): void;
  music(take: number, sound: Int16Array<ArrayBuffer>): void;
  settings(settings: Settings): void;
  frame(frame: Frame): void;
  /** The page is in a phone. Comes at the start and whenever the phone is turned. */
  phone(edges: Edges): void;
  /** Somebody used a button of the phone or of the headphones. */
  remote(play: boolean): void;
  /** The phone has put the file into Downloads, or could not. */
  kept(saved: boolean): void;
  /** The window is closing. */
  silence(): void;
}

interface Bridge {
  postMessage(message: string | ArrayBuffer): void;
  /** A phone answers here. Windows sends its news to the page itself. */
  onmessage?: (event: MessageEvent<string | ArrayBuffer>) => void;
}

const bridge = () => (window as { ipc?: Bridge }).ipc;

export function order(what: Order): void {
  bridge()?.postMessage(JSON.stringify(what));
}

export function window_(what: 'drag_window' | 'window_menu' | 'minimize_window' | 'maximize_window' | 'full_window' | 'close_window'): void {
  bridge()?.postMessage(what);
}

/** Tells where the maximize button is, in screen pixels from the window's corner. */
export function maximizeAt(box: DOMRect, scale: number): void {
  const [x, y, width, height] = [box.x, box.y, box.width, box.height].map(length => Math.round(length * scale));
  bridge()?.postMessage(`maximize_at ${x} ${y} ${width} ${height}`);
}

export function piece(part: ArrayBuffer): void {
  bridge()?.postMessage(part);
}

/** Only the app itself can send messages into this page. */
export function listen(news: News): void {
  window.addEventListener('message', event => {
    if (event.origin !== location.origin || typeof event.data !== 'object' || event.data === null) return;
    hear(news, event.data);
  });
  const phone = bridge();
  if (phone && 'onmessage' in phone) {
    phone.onmessage = ({ data }) => {
      if (typeof data === 'string') hear(news, JSON.parse(data));
      // A block of music: the number of its take, and then the samples.
      else news.music(new Uint32Array(data, 0, 1)[0], new Int16Array(data, 4));
    };
    order({ do: 'hello' });
  }
}

function hear(news: News, { type, ...rest }: { type?: string; [part: string]: unknown }): void {
  if (type === 'dj-engine') news.engine(rest as unknown as Engine);
  else if (type === 'dj-music') news.music(rest.take as number, samples(rest.sound as string));
  else if (type === 'dj-settings') news.settings(rest as Settings);
  else if (type === 'dj-window') news.frame(rest as unknown as Frame);
  else if (type === 'dj-phone') news.phone(rest as unknown as Edges);
  else if (type === 'dj-remote') news.remote(rest.play === true);
  else if (type === 'dj-kept') news.kept(rest.saved === true);
  else if (type === 'dj-silence') news.silence();
}

function samples(base64: string): Int16Array<ArrayBuffer> {
  const text = atob(base64), bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  return new Int16Array(bytes.buffer);
}
