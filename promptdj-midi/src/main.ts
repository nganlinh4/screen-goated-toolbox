import { listen, order, window_, type Engine, type Prompt } from './host';
import { Keeper } from './keeper';
import { LONGEST_NAME, keep, recall } from './memory';
import { Midi, type Knob } from './music/midi';
import { BLOCK_SECONDS, Player } from './music/player';
import { Recorder } from './music/recorder';
import { Hand } from './pond/hand';
import { LEAST_AMOUNT, Pond, type Ink } from './pond/pond';
import { SINK_SECONDS } from './pond/sink';
import { STYLES, inkFor, type Style } from './pond/styles';
import { Stage } from './stage';
import { Caption } from './ui/caption';
import { el, still } from './ui/dom';
import { Floats } from './ui/floats';
import { Lift } from './ui/lift';
import { Sleeve, clock, peel } from './ui/sheet';
import { Shelf } from './ui/shelf';
import { Speech, pickLang, type Word } from './ui/words';

const STEER_EVERY_MS = 90;
const FALL_MS = 420;
/** What is left of a drop that sank jumps out of the closing water and back into its bottle. */
const HOME = { duration: 480, delay: SINK_SECONDS * 1000 - 60 } as const;
const NEW_AMOUNT = 0.45;
/** A phone's keyboard covers the lower part of the page. */
const ABOVE_KEYBOARD = 0.3;

const kept = recall(localStorage);
const speech = new Speech();
const pond = new Pond(innerWidth / innerHeight, still);
const canvas = el('canvas');
const over = el('main', {}, canvas);
const note = el('p', { class: 'note', role: 'status' });

let engine: Engine = { state: 'missing' };
/** The person wants music, and the engine may still be on its way. */
let wanted = false;
let touched: Ink | null = null;
let number = 0;
/** Drops that are still on their way to the water. */
let coming = kept.inks.length;
let noteTimer = 0;
const knobs = new Map<number, string>();
const keeper = new Keeper();

const recorder = new Recorder(() => player.context.currentTime);
const player = new Player(order, recorder, () => { stage?.wake(); show(); });
const analyser = player.context.createAnalyser();
analyser.fftSize = 2048;
analyser.smoothingTimeConstant = 0.55;
player.tap.connect(analyser);
player.setVolume(kept.volume);

const sleeve = new Sleeve(speech, (file, name) => void save(file, name), pause);
sleeve.setVolume(kept.volume);
const midi = new Midi(turnKnob, () => show());
let midiOn = false;

const lift = new Lift(over, {
  allowed: () => {
    if (pond.full) say('full');
    return !pond.full;
  },
  wet: event => hand.place(event).y > pond.floor,
  dip: (style, event) => {
    const at = hand.place(event), ink = hand.free ? pond.dip(`ink-${number++}`, style.name, style.ink, NEW_AMOUNT, at.x, at.y) : null;
    if (!ink) return false;
    hand.hold(ink, event);
    stage?.wake();
    show();
    return true;
  },
  fall: (style, from) => pour(style, from, hand.place({ clientX: from.x + from.width / 2, clientY: from.y + from.height / 2 })),
});
const shelf = new Shelf(speech, lift, {
  play: () => wanted ? pause() : play(),
  pick: (style, from) => pour(style, from),
  forget,
  add: from => write(null, pond.room(), from),
  drums: on => { kept.drums = on; player.steer(prompts(), on); remember(); show(); },
  record: () => void record(),
  picture: () => void picture(),
  midi: () => void connectMidi(),
  volume: volume => { kept.volume = volume; player.setVolume(volume); sleeve.setVolume(volume); remember(); show(); },
});
const floats = new Floats(speech, { set: (ink, amount) => hand.set(ink, amount), out: takeOut, write: ink => write(ink, ink) });
const hand = new Hand(canvas, pond, {
  touched: ink => { touched = ink; },
  changed: () => { kept.knows = true; begin(); steer(); },
  out: takeOut,
  write: (ink, x, y) => write(ink, { x, y }),
  inWindow: () => !keeper.onPhone,
  carryWindow: () => window_('drag_window'),
  windowMenu: () => window_('window_menu'),
  moved: () => stage?.wake(),
});

const caption = new Caption(speech, () => player.stop());
over.append(floats.root, note, caption.root, shelf.root, sleeve.root);
document.body.append(over);

const stage = open();
show();

function open(): Stage | null {
  try {
    return new Stage(canvas, pond, analyser, {
      playing: () => player.state === 'playing',
      floor: () => (innerHeight - shelf.root.offsetTop + 10) / innerHeight,
      top: () => caption.covers() ? 1 - caption.root.getBoundingClientRect().bottom / innerHeight : 1,
      drawn: () => floats.show(pond.inks, hand.near, innerHeight),
      near: () => hand.near,
      lost: () => location.reload(),
    });
  } catch (error) {
    console.error('[DJ]', error);
    say('no_water', {}, 0);
    return null;
  }
}

// ---- Music

function prompts(): Prompt[] {
  return pond.inks.map(ink => ({ text: ink.name, weight: ink.amount }));
}

function play(): void {
  if (pond.inks.length === 0 && coming === 0) return say('empty');
  wanted = true;
  if (engine.state !== 'ready') order({ do: 'get' });
  begin();
  show();
}

/** Starts the music once the engine is ready and there is something to play. */
function begin(): void {
  if (wanted && engine.state === 'ready' && player.state === 'silent' && pond.inks.length > 0) player.play(prompts(), kept.drums);
}

function pause(): void {
  wanted = false;
  player.stop();
  show();
}

let steering = 0;
/** Tells the engine about the new mix, but not more often than it can follow. */
function steer(): void {
  stage?.wake();
  if (steering !== 0) return;
  steering = window.setTimeout(() => {
    steering = 0;
    if (pond.inks.length > 0) player.steer(prompts(), kept.drums);
    remember();
    show();
  }, STEER_EVERY_MS);
}

function hearEngine(next: Engine): void {
  const before = engine.state;
  engine = next;
  if (next.state === 'ready') {
    player.measure(next.blockMs);
    if (next.blockMs > BLOCK_SECONDS * 1000) say('slow');
    begin();
  } else if (next.state === 'starting') {
    // Started again after trouble: what it was playing is gone.
    player.stop();
  } else if (next.state === 'failed') {
    if (wanted) say(before === 'getting' ? 'failed_get' : 'failed');
    pause();
  } else if (next.state === 'full') {
    say('no_room', { megabytes: next.megabytes });
    pause();
  } else if (next.state === 'unable') {
    say('unable', {}, 0);
    pause();
  } else if (next.state === 'missing' && wanted) {
    // The engine was offered, and nobody wants to have it now.
    pause();
  }
  show();
}

// ---- Ink

function pour(style: Style, from?: DOMRect, at = pond.room(), amount = NEW_AMOUNT): void {
  if (pond.full) return say('full');
  const land = () => {
    const ink = pond.drop(`ink-${number++}`, style.name, style.ink, amount, at.x, at.y);
    if (ink) touched = ink;
    else shelf.empty(style.name, false);
    begin();
    steer();
  };
  if (!from || still) return land();
  shelf.empty(style.name, true);
  const end = { x: at.x * innerHeight, y: (1 - at.y) * innerHeight };
  const falling = el('i', { class: 'falling', style: `--ink: ${style.ink}; left: ${end.x}px; top: ${end.y}px` });
  over.append(falling);
  const start = `translate(${from.x + from.width / 2 - end.x}px, ${from.y + from.height / 2 - end.y}px)`;
  coming += 1;
  // It jumps out of its bottle towards the eye and then falls away into the water.
  falling.animate([
    { transform: `${start} scale(0.5)`, easing: 'cubic-bezier(.2,.7,.3,1)' },
    { transform: `translate(0, -9vh) scale(2.6)`, offset: 0.55, easing: 'cubic-bezier(.6,0,1,.6)' },
    { transform: 'translate(0, 0) scale(0.35)' },
  ], { duration: FALL_MS }).finished.catch(() => undefined).then(() => { falling.remove(); coming -= 1; land(); });
}

function takeOut(ink: Ink): void {
  pond.take(ink);
  if (touched === ink) touched = pond.inks.at(-1) ?? null;
  for (const [knob, id] of knobs) if (id === ink.id) knobs.delete(knob);
  if (pond.inks.length === 0 && wanted) pause();
  steer();
  show();
  if (!still) goHome(ink);
  if (kept.clears) return;
  // Now there is one more bottle on the shelf, which is when somebody may want fewer.
  kept.clears = true;
  say(keeper.onPhone ? 'hint_shelf_touch' : 'hint_shelf');
}

/** Takes a style off the shelf. Writing its name brings it back. */
function forget({ name }: Style): void {
  kept.own = kept.own.filter(own => own !== name);
  if (STYLES.some(style => style.name === name)) kept.gone = [...kept.gone, name];
  kept.clears = true;
  say('forgotten', { name });
  remember();
  show();
}

/** The opposite way of `pour`: out of the water towards the eye and down into the bottle. */
function goHome({ name, color, x, y }: Ink): void {
  const start = { x: x * innerHeight, y: (1 - y) * innerHeight }, home = shelf.expect(name);
  if (!home) return;
  const jumping = el('i', { class: 'falling', style: `--ink: ${color}; left: ${start.x}px; top: ${start.y}px` });
  over.append(jumping);
  const [far, deep] = [home.x - start.x, home.y - start.y];
  void jumping.animate([
    { transform: 'scale(0)', easing: 'cubic-bezier(.1,.7,.4,1)' },
    { transform: `translate(${far * 0.4}px, calc(${Math.min(0, deep * 0.2)}px - 9vh)) scale(2.2)`, offset: 0.5, easing: 'cubic-bezier(.6,0,.9,.7)' },
    { transform: `translate(${far}px, ${deep}px) scale(0.5)` },
  ], { ...HOME, fill: 'backwards' }).finished.catch(() => undefined).then(() => { jumping.remove(); shelf.empty(name, false); });
}

/** Opens a small field on the water to write a style, for a new ink or for one that is there. */
function write(ink: Ink | null, at: { x: number; y: number }, from?: DOMRect): void {
  if (!ink && pond.full) return say('full');
  over.querySelector('.write')?.remove();
  const field = el('input', { class: 'write', maxlength: LONGEST_NAME, placeholder: speech.say('name_style'), 'aria-label': speech.say('name_style') });
  field.value = ink?.name ?? '';
  const half = Math.min(190, innerWidth / 2);
  field.style.left = `${Math.min(innerWidth - half, Math.max(half, at.x * innerHeight))}px`;
  field.style.top = `${Math.min(1 - at.y, keeper.onPhone ? ABOVE_KEYBOARD : 1) * innerHeight}px`;
  let open = true;
  const finish = (take: boolean) => {
    if (!open) return;
    open = false;
    const name = field.value.trim().replace(/\s+/g, ' ');
    field.remove();
    if (!take || name === '' || name === ink?.name) return;
    const known = STYLES.find(style => style.name.toLowerCase() === name.toLowerCase());
    if (known) kept.gone = kept.gone.filter(gone => gone !== known.name);
    else kept.own = [...kept.own.filter(own => own !== name), name];
    const style = known ?? { name, ink: inkFor(name) };
    if (!ink) return pour(style, from, from ? pond.room() : at);
    ink.name = style.name;
    ink.age = 0.2;
    pond.recolor(ink, style.ink);
    steer();
  };
  field.onkeydown = event => {
    if (event.isComposing) return;
    if (event.key === 'Enter') finish(true);
    else if (event.key === 'Escape') finish(false);
  };
  field.onblur = () => finish(true);
  over.append(field);
  field.focus();
  field.select();
}

// ---- Recording and pictures

function names(): string {
  const list = [...pond.inks].sort((a, b) => b.amount - a.amount).map(ink => ink.name);
  return list.length < 2 ? list.join('') : `${list.slice(0, -1).join(', ')}${speech.say('and')}${list.at(-1)}`;
}

function fileName(): string {
  const now = new Date(), two = (value: number) => String(value).padStart(2, '0');
  const plain = names().replace(/[\\/:*?"<>|]/g, '').slice(0, 80) || 'DJ';
  return `${plain} ${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())} ${two(now.getHours())}.${two(now.getMinutes())}.${two(now.getSeconds())}`;
}

async function record(): Promise<void> {
  if (!recorder.recording) {
    recorder.start();
    if (!wanted) play();
    return show();
  }
  const title = names(), file = fileName(), music = recorder.stop();
  show();
  if (!music || !stage) return say('no_sound');
  const print = await stage.picture();
  await peel(over, print, still);
  sleeve.open(music, print, title, file);
}

async function picture(): Promise<void> {
  if (!stage) return;
  const file = fileName(), print = await stage.picture();
  await peel(over, print, still);
  await save(print, `${file}.png`);
}

async function save(file: Blob, name: string): Promise<void> {
  say(await keeper.save(file, name) ? 'saved' : 'not_saved');
}

// ---- MIDI

async function connectMidi(): Promise<void> {
  try {
    const devices = await midi.connect();
    midiOn = true;
    if (devices.length > 0) say('midi_ready', { name: devices.join(', ') });
    else say('midi_none');
  } catch (error) {
    console.warn('[DJ] MIDI', error);
    say('midi_none');
  }
  show();
}

/** A knob that belongs to nobody takes the ink that was touched last. */
function turnKnob({ number: knob, value }: Knob): void {
  let ink = pond.inks.find(one => one.id === knobs.get(knob));
  if (!ink) {
    ink = touched ?? pond.inks.at(-1);
    if (!ink) return;
    knobs.set(knob, ink.id);
    say('midi_bound', { name: ink.name });
  }
  const last = touched;
  hand.set(ink, LEAST_AMOUNT + value * (1 - LEAST_AMOUNT));
  touched = last;
}

// ---- What is shown

function say(word: Word, parts: Record<string, string | number> = {}, seconds = 5): void {
  clearTimeout(noteTimer);
  note.dataset.word = word;
  note.textContent = speech.say(word, parts);
  noteTimer = seconds > 0 ? window.setTimeout(() => { delete note.dataset.word; show(); }, seconds * 1000) : 0;
}

function show(): void {
  const progress = wanted && engine.state === 'getting' ? engine.percent / 100 : null;
  const waiting = wanted && player.state !== 'playing';
  tellPhone();
  const ours = STYLES.filter(style => !kept.gone.includes(style.name)), own = kept.own.map(name => ({ name, ink: inkFor(name) }));
  shelf.fill([...ours, ...own].filter(style => !pond.inks.some(ink => ink.name === style.name)));
  shelf.show({
    playing: wanted && player.state === 'playing', progress, waiting, drums: kept.drums, volume: kept.volume, full: pond.full, midi: midiOn,
    recording: recorder.recording ? clock(recorder.seconds) : null,
  });
  if (note.dataset.word) return;
  const status = progress !== null ? speech.say('getting', { percent: Math.round(progress * 100) })
    : waiting ? speech.say(engine.state === 'ready' ? 'filling' : 'starting')
      : pond.inks.length === 0 && number > 0 ? speech.say('empty')
        : kept.knows ? '' : speech.say(keeper.onPhone ? 'hint_touch' : 'hint');
  if (note.textContent !== status) note.textContent = status;
}

let told = '';
/** What the phone shows while the page is out of sight. */
function tellPhone(): void {
  const now = { playing: wanted, names: names() }, key = JSON.stringify(now);
  if (!keeper.onPhone || key === told) return;
  told = key;
  order({ do: 'now', ...now });
}

let remembering = 0;
function remember(): void {
  clearTimeout(remembering);
  remembering = window.setTimeout(() => {
    kept.inks = pond.inks.map(ink => ({ name: ink.name, amount: ink.amount, x: Math.min(1, Math.max(0, ink.homeX / pond.width)), y: Math.min(1, Math.max(0, ink.homeY)) }));
    keep(localStorage, kept);
  }, 400);
}

setInterval(() => { if (recorder.recording) show(); }, 500);

listen({
  engine: hearEngine,
  music: (take, sound) => player.hear(take, sound),
  silence: pause,
  phone: edges => {
    keeper.onPhone = true;
    const { style, dataset } = document.documentElement;
    dataset.phone = '';
    for (const [edge, pixels] of Object.entries(edges)) style.setProperty(`--${edge}`, `${pixels}px`);
    stage?.refit();
    show();
  },
  remote: on => { if (on !== wanted) on ? play() : pause(); },
  kept: saved => keeper.answer(saved),
  frame: frame => caption.stand(frame),
  settings: ({ lang, theme }) => {
    speech.lang = pickLang(lang);
    document.documentElement.lang = speech.lang;
    document.documentElement.dataset.theme = theme === 'dark' ? 'dark' : 'light';
    if (stage) stage.theme = theme === 'dark' ? 'dark' : 'light';
    stage?.wake();
    caption.label();
    show();
  },
});

// The first inks fall one after the other once their letters can be drawn.
void document.fonts.load("700 40px 'Google Sans Flex'").catch(() => undefined).then(() => {
  stage?.reletter();
  kept.inks.forEach((ink, i) => setTimeout(() => {
    coming -= 1;
    pour({ name: ink.name, ink: inkFor(ink.name) }, undefined, { x: ink.x * pond.width, y: ink.y }, ink.amount);
  }, still ? 0 : 250 + i * 380));
});
