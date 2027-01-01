import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Order } from '../src/host';
import { Player } from '../src/music/player';
import { Recorder } from '../src/music/recorder';

const FRAMES = 7680;
const block = (value = 100) => new Int16Array(FRAMES * 2).fill(value);

/** An output whose clock moves only when the test says so. */
function output() {
  const sources: { start: number; length: number; stopped: number | null; onended: (() => void) | null }[] = [];
  const gain = () => ({ gain: { setTargetAtTime() {}, cancelScheduledValues() {}, setValueAtTime() {}, linearRampToValueAtTime() {} }, connect() {} });
  const context = {
    currentTime: 0, destination: {}, createGain: gain, resume: async () => {}, suspend: async () => {},
    createBuffer: (_: number, frames: number) => ({ frames, getChannelData: () => new Float32Array(frames) }),
    createBufferSource: () => {
      const source = {
        buffer: null as { frames: number } | null, start: 0, length: 0, stopped: null as number | null, onended: null as (() => void) | null, connect() {},
      };
      sources.push(source);
      return Object.assign(source, {
        start(at: number) { Object.assign(source, { start: at, length: source.buffer!.frames / 48000 }); },
        stop(at = 0) { source.stopped = at; },
      });
    },
  };
  const until = (time: number) => {
    for (const source of [...sources]) {
      if (source.stopped === null && source.start + source.length <= time && source.onended) {
        context.currentTime = source.start + source.length;
        const done = source.onended;
        source.onended = null;
        done();
      }
    }
    context.currentTime = time;
  };
  return { context, sources, until };
}

function setup() {
  const { context, sources, until } = output(), orders: Order[] = [], states: string[] = [];
  const recorder = new Recorder(() => context.currentTime);
  const player = new Player(order => orders.push(order), recorder, state => states.push(state), context as unknown as AudioContext);
  return { player, recorder, orders, states, sources, until, context };
}

const mix = [{ text: 'Funk', weight: 1 }];

test('the volume changes what is heard and not what is recorded', async () => {
  const { player, recorder, context } = setup(), set: number[] = [];
  const { volume } = player as unknown as { volume: { gain: { setTargetAtTime(value: number): void } } };
  volume.gain.setTargetAtTime = value => { set.push(value); };
  recorder.start();
  const take = player.play(mix, true);
  for (const loudness of [0.1, 0, 0.75, 1, 1]) {
    player.setVolume(loudness);
    player.hear(take, block(1000));
  }
  context.currentTime = 10;
  const sound = new Int16Array((await recorder.stop()!.arrayBuffer()).slice(44));
  assert.equal(sound.length, 5 * FRAMES * 2);
  assert.ok(sound.every(value => value === 1000));
  assert.deepEqual(set, [0.1, 0, 0.75, 1, 1]);
});

test('music starts once the whole reserve is there, without gaps', () => {
  const { player, orders, states, sources } = setup();
  const take = player.play(mix, true);
  assert.deepEqual(orders[0], { do: 'play', take, prompts: mix, blocks: 5, drums: true });
  for (let i = 0; i < 4; i++) player.hear(take, block());
  assert.equal(sources.length, 0);
  player.hear(take, block());
  assert.deepEqual(states, ['filling', 'playing']);
  sources.slice(1).forEach((source, i) => assert.ok(Math.abs(source.start - sources[i].start - 0.16) < 1e-9));
});

test('every heard block asks for one more', () => {
  const { player, orders, until } = setup();
  const take = player.play(mix, true);
  for (let i = 0; i < 5; i++) player.hear(take, block());
  until(0.4);
  assert.deepEqual(orders.slice(1), [{ do: 'more', take, blocks: 1 }, { do: 'more', take, blocks: 1 }]);
});

test('a reserve that ran out comes back larger', () => {
  const { player, orders, states, until } = setup();
  const take = player.play(mix, true);
  for (let i = 0; i < 5; i++) player.hear(take, block());
  until(2);
  assert.equal(states.at(-1), 'filling');
  assert.deepEqual(orders.at(-1), { do: 'more', take, blocks: 8 });
});

test('a slow PC gets a longer reserve', () => {
  const { player, orders } = setup();
  player.measure(150);
  player.play(mix, true);
  assert.equal((orders[0] as { blocks: number }).blocks, 13);
});

test('sound that was made before stopping is never played', () => {
  const { player, sources } = setup();
  const take = player.play(mix, true);
  player.stop();
  for (let i = 0; i < 9; i++) player.hear(take, block());
  assert.equal(sources.length, 0);
  const next = player.play(mix, true);
  assert.notEqual(next, take);
  player.hear(take, block());
  assert.equal(player.state, 'filling');
});

test('a recording holds what was heard between its start and its end', async () => {
  const { player, recorder, until, context } = setup();
  const take = player.play(mix, true);
  for (let i = 0; i < 5; i++) player.hear(take, block(i + 1));
  until(0.05 + 0.08);
  recorder.start();
  until(0.05 + 0.40);
  const wav = new DataView(await recorder.stop()!.arrayBuffer());
  assert.equal(wav.getUint32(40, true), Math.round(0.32 * 48000) * 4);
  assert.equal(wav.byteLength, 44 + wav.getUint32(40, true));
  assert.equal(wav.getInt16(44, true), 1);
  assert.equal(wav.getInt16(wav.byteLength - 2, true), 3);
  assert.ok(context.currentTime > 0);
});

test('a pause leaves no silence in a recording and no sound that was cut', async () => {
  const { player, recorder, until } = setup();
  recorder.start();
  const first = player.play(mix, true);
  for (let i = 0; i < 5; i++) player.hear(first, block(7));
  until(0.05 + 0.16);
  player.stop();
  until(100);
  const second = player.play(mix, true);
  for (let i = 0; i < 5; i++) player.hear(second, block(9));
  until(100.05 + 0.16);
  const wav = new DataView(await recorder.stop()!.arrayBuffer());
  const seconds = wav.getUint32(40, true) / 4 / 48000;
  assert.ok(Math.abs(seconds - (0.16 + 0.14 + 0.16)) < 0.001, String(seconds));
});

test('without sound there is no recording', () => {
  const { recorder } = setup();
  recorder.start();
  assert.equal(recorder.stop(), null);
  assert.equal(recorder.recording, false);
});
