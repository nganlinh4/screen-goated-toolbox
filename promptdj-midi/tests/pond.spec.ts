import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Ear, SILENCE } from '../src/music/ear';
import { LEAST_AMOUNT, MOST_INKS, Pond, amountFor, radiusFor } from '../src/pond/pond';
import { STYLES, inkFor, lettersOn, rgb } from '../src/pond/styles';

const WIDTH = 16 / 9;

function steps(pond: Pond, seconds: number, playing = true, dt = 1 / 60): void {
  for (let time = 0; time < seconds; time += dt) {
    pond.step(dt, playing ? { ...SILENCE, level: 0.6, hit: Math.round(time / dt) % 30 === 0 ? 0.8 : 0 } : SILENCE, playing);
    pond.after();
  }
}

test('pulling the edge to a size gives the amount that draws that size', () => {
  for (const amount of [LEAST_AMOUNT, 0.2, 0.5, 1]) assert.ok(Math.abs(amountFor(radiusFor(amount)) - amount) < 1e-9);
  assert.equal(amountFor(0), LEAST_AMOUNT);
  assert.equal(amountFor(9), 1);
});

test('six full drops stay inside the window and never lie on each other', () => {
  for (const dt of [1 / 60, 1 / 24]) {
    const pond = new Pond(WIDTH, false);
    for (let i = 0; i < MOST_INKS; i++) assert.ok(pond.drop(`i${i}`, `Ink ${i}`, '#123456', 0.35, pond.room().x, pond.room().y));
    assert.equal(pond.drop('more', 'More', '#123456', 0.3, 0.5, 0.5), null);
    steps(pond, 20, true, dt);
    for (const [i, a] of pond.inks.entries()) {
      assert.ok(a.x > 0 && a.x < WIDTH && a.y > 0.1 && a.y < 1, `${a.name} at ${a.x}, ${a.y}`);
      for (const b of pond.inks.slice(i + 1)) assert.ok(Math.hypot(a.x - b.x, a.y - b.y) > (a.radius + b.radius) * 0.8, `${a.name} on ${b.name}`);
    }
  }
});

test('the place of an ink is free again once it has dissolved', () => {
  const pond = new Pond(WIDTH, false);
  const ink = pond.drop('a', 'A', '#123456', 0.5, 0.5, 0.5)!;
  pond.take(ink);
  steps(pond, 0.2, false);
  assert.equal(pond.places[ink.ink], '#123456');
  steps(pond, 1.5, false);
  assert.equal(pond.places[ink.ink], null);
});

test('with reduced motion nothing splashes or taps', () => {
  const pond = new Pond(WIDTH, true);
  pond.drop('a', 'A', '#123456', 0.5, 0.5, 0.5);
  for (let i = 0; i < 120; i++) {
    const scene = pond.step(1 / 60, { ...SILENCE, level: 0.5, hit: 1, spark: 1 }, true);
    assert.equal(scene.specks.length, 0);
    assert.equal(scene.drops[0].tap, 0);
    pond.after();
  }
});

test('the ear hears a kick and then silence', () => {
  const ear = new Ear(), quiet = new Uint8Array(1024), kick = new Uint8Array(1024).fill(230, 0, 8);
  for (let i = 0; i < 60; i++) assert.equal(ear.hear(quiet, 24000, 1 / 60).hit, 0);
  assert.ok(ear.hear(kick, 24000, 1 / 60).hit > 0.5);
  assert.equal(ear.hear(kick, 24000, 1 / 60).hit, 0);
});

test('names can be read on every ink', () => {
  const light = (color: readonly number[]) => {
    const [r, g, b] = color.map(part => part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  for (const ink of [...STYLES.map(style => style.ink), ...['rain', 'Nhạc đỏ', '피아노'].map(inkFor)]) {
    const a = light(rgb(ink)), b = light(lettersOn(rgb(ink)));
    assert.ok((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) >= 3, ink);
  }
});
