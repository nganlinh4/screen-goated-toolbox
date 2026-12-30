const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

function scene() {
  const events = [], callbacks = [];
  const entry = () => ({ ready: true, visible: true, fontReady: true, contentRevision: 1 });
  const cards = new Map([['1', entry()], ['2', entry()]]);
  let now = 0;
  const env = {
    activeFit: null, fitFrame: null, pendingFits: new Map(), cards,
    document: { fonts: { status: 'loaded' } },
    performance: { now: () => now }, window: {},
    reportCardDiagnostic: (id, card, phase) => events.push([id, phase]),
    requestAnimationFrame: callback => callbacks.push(callback)
  };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, 'acceptance_capture.js'), 'utf8'), env);
  return {
    env, events, cards, callbacks,
    mark(id, phase = 'final_fit_completed', revision) {
      env.window.__SGT_CAPTURE_PROGRESS__(id, cards.get(id), phase, { revision });
    },
    frame(duration = 16) {
      now += duration;
      for (const callback of callbacks.splice(0)) callback();
    }
  };
}

test('capture waits for current revisions and a settled paint across all visible cards', () => {
  const s = scene();
  s.mark('1');
  s.mark('1', 'interactive_surface_visible');
  s.frame();
  s.frame();
  assert.deepEqual(s.events, []);
  s.mark('2');
  s.frame();
  s.cards.get('2').contentRevision++;
  s.mark('2', 'final_fit_completed', 1);
  s.frame();
  s.frame();
  assert.deepEqual(s.events, []);
  s.mark('2');
  s.env.pendingFits.set('2', true);
  s.frame();
  s.env.pendingFits.clear();
  s.env.activeFit = {};
  s.frame();
  s.env.activeFit = null;
  s.env.document.fonts.status = 'loading';
  s.frame();
  s.env.document.fonts.status = 'loaded';
  s.frame();
  assert.deepEqual(s.events, []);
  s.frame();
  assert.deepEqual(s.events, [['1', 'interactive_scene_ready']]);
  assert.equal(s.callbacks.length, 0);
});

test('removed and replaced documents cannot satisfy a pending capture', () => {
  for (const replace of [false, true]) {
    const s = scene();
    s.mark('1', 'interactive_surface_visible');
    const old = s.cards.get('1');
    s.cards.delete('1');
    if (replace) s.cards.set('1', { ...old });
    s.frame();
    assert.equal(s.callbacks.length, 0);
    assert.deepEqual(s.events, []);
  }
});

test('each renderer must report fresh layout and a stalled one fails closed', () => {
  const s = scene();
  s.mark('1');
  s.mark('2');
  s.cards.get('2').awaitingSettledReveal = true;
  s.mark('1', 'interactive_surface_visible');
  s.frame(4000);
  assert.deepEqual(s.events, [['1', 'interactive_scene_timeout']]);
  assert.equal(s.callbacks.length, 0);
  const next = scene();
  next.mark('1', 'interactive_surface_visible');
  next.frame();
  next.frame();
  assert.deepEqual(next.events, []);
  next.cards.get('2').externalNavigation = true;
  next.mark('1');
  next.frame();
  next.frame();
  assert.deepEqual(next.events, [['1', 'interactive_scene_ready']]);
});
