import assert from 'node:assert/strict';
import { test } from 'node:test';

import { SILENCE } from '../src/music/ear';
import { MOST_INKS, Pond } from '../src/pond/pond';
import { MELT_SECONDS, SINK_SECONDS, sinking } from '../src/pond/sink';
import { MOST_DROPS } from '../src/water/shaders';
import { ALL } from '../src/water/water';

const WIDTH = 16 / 9;

/** Lets time pass and gives every picture to `look`. */
function pass(pond: Pond, seconds: number, look: (scene: ReturnType<Pond['step']>) => void = () => undefined, dt = 1 / 60): void {
  for (let time = 0; time < seconds; time += dt) {
    look(pond.step(dt, SILENCE, false));
    pond.after();
  }
}

test('a drop that is taken out swells a little, shrinks to nothing and turns on the way', () => {
  const sizes = Array.from({ length: 45 }, (_, i) => sinking(i / 100).size);
  assert.equal(sizes[0], 1);
  assert.ok(Math.max(...sizes) > 1.05 && Math.max(...sizes) < 1.2);
  assert.ok(sizes.at(-1)! < 0.03 && Math.min(...sizes) > 0);
  assert.ok(Math.abs(sinking(SINK_SECONDS).turn) > 2);
});

test('the water sees a sinking drop until it is gone, and the music no longer does', () => {
  for (const dt of [1 / 100, 1 / 60, 1 / 24]) {
    const pond = new Pond(WIDTH, false), ink = pond.drop('a', 'A', '#123456', 0.5, 0.8, 0.55)!;
    pass(pond, 2, undefined, dt);
    const full = ink.radius, seen: number[] = [], presses: number[] = [], specks: number[] = [];
    let last = Infinity;
    pond.take(ink);
    assert.equal(pond.inks.length, 0);
    pass(pond, 1, scene => {
      specks.push(scene.specks.length);
      if (scene.drops.length === 0) return;
      seen.push(scene.drops[0].radius);
      presses.push(scene.drops[0].press);
      last = Math.max(...scene.drops[0].rim);
    }, dt);
    assert.ok(Math.abs(seen.length * dt - SINK_SECONDS) < 2 * dt, `${seen.length} pictures`);
    assert.ok(Math.max(...seen) > full * 1.04 && seen.at(-1)! < full * 0.03 && last < full * 0.05, `${seen.at(-1)} ${last}`);
    assert.ok(Math.min(...presses) < -0.05, 'the water flows in');
    assert.ok(specks.some(count => count > 0), 'a last small splash');
  }
});

test('leaving ink draws back from its edges, evenly at any speed, and is wiped off once at the end', () => {
  for (const dt of [1 / 100, 1 / 60, 1 / 24]) {
    const pond = new Pond(WIDTH, false), ink = pond.drop('a', 'A', '#123456', 0.5, 0.8, 0.55)!, other = pond.drop('b', 'B', '#654321', 0.5, 0.3, 0.55)!;
    pass(pond, 1, undefined, dt);
    pond.take(ink);
    const steps: number[] = [];
    pass(pond, 2, scene => { steps.push(scene.melted[ink.ink]); assert.equal(scene.melted[other.ink], 0); }, dt);
    const wiped = steps.indexOf(ALL), way = steps.slice(0, wiped).reduce((sum, step) => sum + step, 0);
    assert.ok(Math.abs(wiped * dt - MELT_SECONDS) < 2 * dt, `wiped after ${wiped * dt} s`);
    assert.ok(way > 0.3 && way < 0.45, `drew back ${way}`);
    assert.ok(steps.slice(wiped + 1).every(step => step === 0));
  }
});

test('with reduced motion a drop that is taken out is gone at once', () => {
  const pond = new Pond(WIDTH, true), ink = pond.drop('a', 'A', '#123456', 0.5, 0.8, 0.55)!;
  pass(pond, 1);
  pond.take(ink);
  assert.equal(pond.seen.length, 0);
});

test('a drop from its bottle stays in the hand and splashes only when it is let go', () => {
  const pond = new Pond(WIDTH, false), ink = pond.dip('a', 'A', '#123456', 0.5, 0.8, 0.2)!;
  ink.held = true;
  let splashed = 0, tapped = 0;
  const look = (scene: ReturnType<Pond['step']>) => { splashed += scene.specks.length; tapped += scene.drops[0].tap; };
  for (let i = 0; i < 60; i++) {
    ink.x = ink.homeX = 0.8 + i * 0.002;
    ink.y = ink.homeY = 0.2 + i * 0.005;
    pass(pond, 1 / 60, look);
  }
  assert.deepEqual([splashed, tapped], [0, 0]);
  assert.ok(ink.radius > 0.15, `it swelled to ${ink.radius}`);
  ink.held = false;
  pond.plunge(ink);
  pass(pond, 1, look);
  assert.equal(splashed, 16);
  assert.ok(tapped > 0);
});

test('quick hands can always swap inks, and never more are drawn than the water can show', () => {
  const pond = new Pond(WIDTH, false);
  let number = 0;
  const add = () => pond.drop(`i${number++}`, `Ink ${number}`, '#123456', 0.3, pond.room().x, pond.room().y);
  for (let i = 0; i < MOST_INKS; i++) assert.ok(add());
  assert.equal(add(), null);
  for (let round = 0; round < 12; round++) {
    for (let i = 0; i < 1 + round % 4; i++) pond.take(pond.inks[0]);
    while (!pond.full) assert.ok(add(), `round ${round}`);
    pass(pond, 0.05, scene => {
      assert.ok(scene.drops.length <= MOST_DROPS);
      assert.equal(new Set(scene.drops.map(drop => drop.ink)).size, scene.drops.length, 'every drop has an ink of its own');
    });
  }
  pass(pond, 2);
  assert.equal(pond.places.filter(Boolean).length, MOST_INKS);
});
