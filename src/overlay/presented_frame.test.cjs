const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, 'presented_frame.js'), 'utf8');

function page() {
  const observers = new Set();
  const timers = new Map();
  const listeners = new Set();
  const markers = [];
  let nextTimer = 0;
  const document = {
    hidden: false,
    createElement: () => {
      const attributes = {};
      const marker = {
        attributes, attached: false, style: {},
        setAttribute: (name, value) => { attributes[name] = value; },
        remove() { this.attached = false; },
      };
      return marker;
    },
    addEventListener: (_type, listener) => listeners.add(listener),
    removeEventListener: (_type, listener) => listeners.delete(listener),
    body: { append: marker => { marker.attached = true; markers.push(marker); } },
  };
  const context = {
    window: {}, document,
    setTimeout: (callback, delay) => { timers.set(++nextTimer, { callback, delay }); return nextTimer; },
    clearTimeout: id => timers.delete(id),
    PerformanceObserver: class {
      constructor(callback) { this.callback = callback; }
      observe(options) { this.options = options; observers.add(this); }
      disconnect() { observers.delete(this); }
    },
  };
  vm.runInNewContext(source, context);
  return {
    window: context.window, document, markers, timers, observers, listeners,
    present(identifier) {
      for (const observer of [...observers]) observer.callback({ getEntries: () => [{ identifier }] });
    },
    changeVisibility(hidden) {
      document.hidden = hidden;
      for (const listener of [...listeners]) listener();
    },
    expire() { for (const timer of [...timers.values()]) timer.callback(); },
    assertClean() {
      assert.equal(observers.size, 0);
      assert.equal(timers.size, 0);
      assert.equal(listeners.size, 0);
      assert.ok(markers.every(marker => !marker.attached));
    },
  };
}

test('completes only when its own marker is presented', () => {
  const p = page();
  const done = [];
  p.window.__sgtAfterPresent(() => done.push('first'));
  p.window.__sgtAfterPresent(() => done.push('second'));
  const [first, second] = p.markers.map(marker => marker.attributes.elementtiming);
  assert.notEqual(first, second);
  assert.deepEqual(done, []);
  p.present('something-else');
  assert.deepEqual(done, []);
  p.present(second);
  assert.deepEqual(done, ['second']);
  p.present(first);
  p.present(first);
  assert.deepEqual(done, ['second', 'first']);
  p.assertClean();
});

test('a reveal keeps waiting while the page is still hidden', () => {
  const p = page();
  p.document.hidden = true;
  let done = 0;
  p.window.__sgtAfterPresent(() => { done += 1; });
  p.changeVisibility(true);
  assert.equal(done, 0);
  p.changeVisibility(false);
  p.present(p.markers[0].attributes.elementtiming);
  assert.equal(done, 1);
  p.assertClean();
});

test('waiting for content to disappear ends when the page stops rendering', () => {
  const p = page();
  let done = 0;
  p.window.__sgtAfterPresent(() => { done += 1; }, { hiddenCounts: true });
  assert.equal(done, 0);
  p.changeVisibility(true);
  assert.equal(done, 1);
  p.window.__sgtAfterPresent(() => { done += 1; }, { hiddenCounts: true });
  assert.equal(done, 2);
  p.assertClean();
});

test('a missing presentation report cannot hold an overlay back forever', () => {
  const p = page();
  let done = 0;
  p.window.__sgtAfterPresent(() => { done += 1; });
  assert.deepEqual([...p.timers.values()].map(timer => timer.delay), [500]);
  p.expire();
  assert.equal(done, 1);
  p.assertClean();
});
