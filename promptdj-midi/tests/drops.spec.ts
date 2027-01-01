import assert from 'node:assert/strict';
import { test } from 'node:test';

import { SILENCE } from '../src/music/ear';
import { LEAST_AMOUNT, MOST_INKS, Pond } from '../src/pond/pond';
import { RING_SPACE, Rings } from '../src/pond/rings';
import { RIM, Skin, wallBetween } from '../src/pond/skin';
import { SHORTEST_STEP, pace } from '../src/stage';
import { CLEAR_WATER, LINE_INK } from '../src/water/water';

const RADIUS = 0.25;
const BEAT = { ...SILENCE, level: 0.6, hit: 0.8 };

function corner(skin: Skin, k: number): readonly [number, number] {
  const turn = k / RIM * Math.PI * 2, far = skin.rim[(k + RIM) % RIM];
  return [Math.cos(turn) * far, Math.sin(turn) * far];
}

/** The sharpest turn inwards on the way around the rim. A shape without dents only ever turns left. */
function dent(skin: Skin): number {
  return Math.max(...Array.from(skin.rim, (_, k) => {
    const [[ax, ay], [bx, by], [cx, cy]] = [corner(skin, k - 2), corner(skin, k), corner(skin, k + 2)];
    return ((by - ay) * (cx - bx) - (bx - ax) * (cy - by)) / RADIUS ** 2;
  }));
}

function rested(...walls: { x: number; y: number; far: number }[]): Skin {
  const skin = new Skin(RADIUS);
  for (let i = 0; i < 300; i++) skin.move(1 / 60, RADIUS, walls, { x: 0, y: 0 }, 0, true);
  return skin;
}

test('a pressed drop is flat on that side, keeps its size and never bends inwards', () => {
  const skin = rested({ x: 0, y: 1, far: 0.19 }, { x: 0.8, y: -0.6, far: 0.17 });
  assert.ok(skin.towards(0, 1) < 0.191 && skin.towards(0.8, -0.6) < 0.171, `${skin.towards(0, 1)}, ${skin.towards(0.8, -0.6)}`);
  assert.ok(dent(skin) < 1e-3, `dent ${dent(skin)}`);
  const area = skin.rim.reduce((sum, far) => sum + far * far, 0) / RIM;
  assert.ok(Math.abs(Math.sqrt(area) / RADIUS - 1) < 0.03, `size ${Math.sqrt(area) / RADIUS}`);
});

test('two drops that are pressed together share one border and never overlap', () => {
  const far = 0.36, small = 0.17;
  const left = rested(wallBetween(far, 0, RADIUS, small, 0.014)), right = new Skin(small);
  for (let i = 0; i < 300; i++) right.move(1 / 60, small, [wallBetween(-far, 0, small, RADIUS, 0.014)], { x: 0, y: 0 }, 0, true);
  for (let y = -0.1; y <= 0.1; y += 0.02) {
    const reach = (skin: Skin, side: number) => {
      let x = 0;
      while (Math.hypot(x, y) < skin.towards(side * x, y)) x += 0.001;
      return x;
    };
    assert.ok(reach(left, 1) + reach(right, -1) <= far, `at ${y}`);
  }
});

test('only one drop at a time lets go of a ring, and its rings stay far apart', () => {
  const pond = new Pond(16 / 9, false), starts = new Map<string, number>();
  for (let i = 0; i < 3; i++) pond.drop(`i${i}`, `Ink ${i}`, '#123456', 0.5, 0.35 + i * 0.5, 0.55);
  const before = new Map<string, number | null>();
  for (let frame = 0; frame < 60 * 30; frame++) {
    pond.step(1 / 60, frame % 30 === 0 ? BEAT : { ...BEAT, hit: 0 }, true);
    let now = 0;
    for (const ink of pond.inks) {
      if (ink.ring === CLEAR_WATER && before.get(ink.id) !== CLEAR_WATER) { now += 1; starts.set(ink.id, (starts.get(ink.id) ?? 0) + 1); }
      before.set(ink.id, ink.ring);
    }
    assert.ok(now <= 1, `${now} rings at once`);
    pond.after();
  }
  // Sixty beats used to make sixty rings and more around every drop.
  for (const [id, count] of starts) assert.ok(count >= 6 && count <= 24, `${id} let go of ${count} rings`);
});

test('a ring is broad, its outline is bold, and calm ink follows', () => {
  for (const radius of [0.08, 0.25]) {
    const rings = new Rings(), speed = 0.1, dt = 1 / 240, left = new Map<number | null, number>();
    assert.ok(rings.ready);
    rings.start(0.8, radius);
    for (let i = 0; i < 4000 && !rings.ready; i++) {
      const ink = rings.flow(dt, speed, radius);
      left.set(ink, (left.get(ink) ?? 0) + speed * dt);
    }
    assert.ok(left.get(CLEAR_WATER)! > 0.18 * radius && left.get(CLEAR_WATER)! < 0.3 * radius, `ring ${left.get(CLEAR_WATER)}`);
    assert.ok(left.get(LINE_INK)! > 0.045 * radius && left.get(LINE_INK)! < 0.08 * radius, `outline ${left.get(LINE_INK)}`);
    assert.ok(rings.ready && rings.away >= RING_SPACE, `calm ${rings.away}`);
  }
});

test('a drop that is thrown pushes the next one away, and the hand is stronger than any drop', () => {
  const pond = new Pond(16 / 9, false);
  const hit = pond.drop('a', 'A', '#123456', 0.5, 1.1, 0.55)!, thrown = pond.drop('b', 'B', '#654321', 0.5, 0.4, 0.55)!;
  for (let i = 0; i < 90; i++) { pond.step(1 / 60, SILENCE, false); pond.after(); }
  const from = hit.x;
  thrown.held = true;
  for (let i = 0; i < 60; i++) {
    const x = Math.min(0.9, 0.4 + i * 0.02);
    thrown.x = thrown.homeX = x;
    pond.step(1 / 60, SILENCE, false);
    assert.equal(thrown.x, x);
    if (i > 15 && x < 0.9) assert.ok(Math.abs(thrown.moveX - 1.2) < 0.02, `the water feels a speed of ${thrown.moveX}`);
    pond.after();
  }
  assert.ok(hit.x > from + 0.1, `moved ${hit.x - from}`);
  assert.ok(Math.min(...thrown.rim) < thrown.radius * 0.97, `pressed ${Math.min(...thrown.rim) / thrown.radius}`);
});

test('every window shape keeps all drops inside, and hours of wild play break nothing', () => {
  const pond = new Pond(16 / 9, false);
  for (let i = 0; i < MOST_INKS; i++) pond.drop(`i${i}`, `Ink ${i}`, '#123456', 0.5, 0.3 + i * 0.2, 0.5);
  let seed = 7;
  const chance = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (const width of [16 / 9, 0.9, 3.4, 1.5, 2.4]) {
    pond.reshape(width, 0.15);
    for (let frame = 0; frame < 60 * 60; frame++) {
      const ink = pond.inks[Math.floor(chance() * MOST_INKS)];
      if (frame < 60 * 50 && chance() < 0.1) { ink.speedX += chance() * 6 - 3; ink.speedY += chance() * 6 - 3; ink.amount = LEAST_AMOUNT + chance() * 0.5; }
      pond.step(chance() < 0.1 ? 1 / 24 : 1 / 60, frame % 30 === 0 ? BEAT : SILENCE, true);
      pond.after();
    }
    for (const ink of pond.inks) {
      assert.ok([ink.x, ink.y, ink.radius, ink.press, ...ink.rim].every(Number.isFinite), `${ink.name} is lost`);
      assert.ok(ink.x > 0 && ink.x < width && ink.y > 0.15 && ink.y < 1, `${ink.name} at ${ink.x}, ${ink.y} of ${width}`);
    }
  }
});

test('no drop stays under the window buttons of a narrow window', () => {
  const pond = new Pond(0.45, false);
  for (let i = 0; i < 3; i++) pond.drop(`i${i}`, `Ink ${i}`, '#123456', 0.4, 0.2, 0.95);
  pond.reshape(0.45, 0.2, 0.86);
  for (let frame = 0; frame < 600; frame++) { pond.step(1 / 60, SILENCE, true); pond.after(); }
  for (const ink of pond.inks) assert.ok(ink.y + ink.radius * 0.8 < 0.87, `${ink.name} reaches ${ink.y + ink.radius}`);
  assert.ok(pond.room().y < 0.86);
});

test('every usual screen shows 60 to 100 even pictures a second', () => {
  for (const hertz of [60, 75, 90, 100, 120, 144, 165, 180, 240]) {
    const every = Math.ceil(SHORTEST_STEP * hertz), shown = hertz / every;
    assert.ok(shown >= 60 && shown <= 100, `${shown} on ${hertz} Hz`);
    // The time of a picture is never exact. That must not make one come a turn earlier or later.
    assert.ok((every - 1) * 1.03 / hertz < SHORTEST_STEP && every * 0.97 / hertz > SHORTEST_STEP, `uneven on ${hertz} Hz`);
  }
});

test('the water stays awake for a while and then comes to rest slowly', () => {
  assert.equal(pace(0), 1);
  assert.equal(pace(14), 1);
  assert.ok(pace(17) > 0.3 && pace(17) < 0.7);
  assert.equal(pace(20), 0);
});
