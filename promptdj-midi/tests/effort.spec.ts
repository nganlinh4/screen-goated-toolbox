import assert from 'node:assert/strict';
import { test } from 'node:test';

import { Effort } from '../src/water/effort';

/** Lets time pass. `cost` tells how long the next picture takes on this device. */
function watch(effort: Effort, seconds: number, cost: (level: number, number: number) => number): number[] {
  const shown: number[] = [];
  for (let time = 0, n = 0; time < seconds; n++) {
    const gone = cost(effort.level, n);
    time += gone;
    shown.push(effort.after(gone));
  }
  return shown;
}
/** A screen shows whole steps only. */
const onScreen = (work: number) => Math.max(1, Math.ceil(work * 60 - 1e-6)) / 60;

test('a strong device keeps the finest picture, also after a single stop', () => {
  const effort = new Effort(3);
  assert.deepEqual(new Set(watch(effort, 60, (_, n) => n % 400 === 399 ? 0.09 : 1 / 60)), new Set([0]));
});

test('a weak device finds the finest picture that is smooth, even when one step down shows nothing yet', () => {
  const work = [0.030, 0.021, 0.014, 0.008];
  const effort = new Effort(3);
  watch(effort, 12, level => onScreen(work[level]));
  assert.equal(effort.level, 2);
  // It tries the finer one again, but more and more rarely.
  const shown = watch(effort, 600, level => onScreen(work[level]));
  assert.equal(effort.level, 2);
  assert.ok(shown.filter(level => level < 2).length / shown.length < 0.05);
});

test('a device that is never smooth shows the simplest picture', () => {
  const effort = new Effort(3);
  watch(effort, 30, level => [0.20, 0.13, 0.09, 0.05][level]);
  assert.equal(effort.level, 3);
});

test('stops that come from elsewhere do not cost the picture', () => {
  const effort = new Effort(3);
  const shown = watch(effort, 300, (_, n) => n % 5 === 0 ? 0.06 : 1 / 60);
  assert.equal(effort.level, 0);
  assert.ok(shown.filter(level => level > 0).length / shown.length < 0.15);
});

test('the fine picture comes back after a busy time', () => {
  const effort = new Effort(3);
  const busy = [0.040, 0.030, 0.022, 0.012];
  watch(effort, 15, level => onScreen(busy[level]));
  assert.ok(effort.level > 0);
  watch(effort, 90, () => 1 / 60);
  assert.equal(effort.level, 0);
});
