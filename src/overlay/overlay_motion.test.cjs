// Overlays move when something happens and stop drawing when nothing does.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = file => fs.readFileSync(path.join(__dirname, file), 'utf8');
const between = (text, start, end) => {
  const from = text.indexOf(start);
  const to = text.indexOf(end, from);
  assert.ok(from >= 0 && to >= 0, `missing ${from < 0 ? start : end}`);
  return text.slice(from, to + end.length);
};
const unescapeFormat = text => text.replaceAll('{{', '{').replaceAll('}}', '}');

// Accepts any property read, write, or call, like a DOM node nobody looks at.
const anything = () => new Proxy(function () {}, {
  get: (target, key) => (key === Symbol.toPrimitive ? () => 0 : key in target ? target[key] : anything()),
  set: (target, key, value) => { target[key] = value; return true; },
  apply: () => anything(),
});

// A 100 Hz display on a controlled clock.
function display() {
  let time = 0;
  let queue = [];
  return {
    requestAnimationFrame: callback => queue.push(callback),
    get pending() { return queue.length; },
    get now() { return time; },
    skip(ms) { time += ms; },
    run(milliseconds) {
      const end = time + milliseconds;
      while (time < end) {
        time += 10;
        for (const callback of queue.splice(0)) callback(time);
      }
    },
  };
}

function countingCanvas(size) {
  const context = anything();
  const canvas = { ...size, frames: 0, getContext: () => context };
  context.clearRect = () => { canvas.frames += 1; };
  return canvas;
}

function realtimeWaveform(screen) {
  const canvas = countingCanvas({ width: 90, height: 24 });
  const source = between(read('../../ui-shared/live-translate/realtime_overlay/logic.js'),
    'const volumeCanvas =', 'window.updateVolume = updateVolume;');
  const window = {};
  vm.runInNewContext(source, {
    window, document: { getElementById: () => canvas }, requestAnimationFrame: screen.requestAnimationFrame,
  });
  return { canvas, level: window.updateVolume };
}

function recordingWaveform(screen) {
  const canvas = countingCanvas({ width: 200, height: 60 });
  const status = { writes: 0, set innerText(value) { this.writes += 1; } };
  const source = unescapeFormat(between(read('recording/ui.rs'),
    'const volumeCanvas =', '\n        wakeWaveform();\n')).replace('{is_dark}', 'true');
  const scope = {
    document: { getElementById: () => canvas }, requestAnimationFrame: screen.requestAnimationFrame,
    currentState: '', statusEl: status, pauseBtn: anything(), iconPause: anything(), iconPlay: anything(),
    TEXT_PROC: 'p', TEXT_PAUSED: 'u', TEXT_INIT: 'i', TEXT_WAIT: 'w', TEXT_REC: 'r',
  };
  vm.runInNewContext(source, scope);
  return { canvas, status, state: scope.updateState };
}

for (const [name, start] of [
  ['live translate', screen => realtimeWaveform(screen)],
  ['recording', screen => {
    const wave = recordingWaveform(screen);
    return { canvas: wave.canvas, level: rms => wave.state('recording', rms) };
  }],
]) {
  test(`${name}: the waveform rests in silence and wakes for sound`, () => {
    const screen = display();
    const { canvas, level } = start(screen);
    level(0);
    screen.run(1000);
    assert.equal(screen.pending, 0, 'silence keeps drawing');
    assert.ok(canvas.frames >= 1, 'the resting row is drawn');

    level(0.1);
    const before = canvas.frames;
    screen.run(1000);
    const drawn = canvas.frames - before;
    assert.ok(drawn >= 45 && drawn <= 55, `${drawn} frames a second on a 100 Hz display`);

    level(0.001);
    screen.run(6000);
    assert.equal(screen.pending, 0, 'room noise keeps drawing');
  });
}

test('live translate resumes with only the visible bars after suspension', () => {
  const spec = JSON.parse(read('../../parity-fixtures/live-translate/waveform.json'));
  const screen = display();
  const { canvas, level } = realtimeWaveform(screen);
  const ctx = canvas.getContext('2d');
  const heights = [];
  ctx.roundRect = (x, y, width, height) => heights.push(height);
  level(spec.idleRms);
  screen.run(1000);
  assert.equal(canvas.frames, 1);
  assert.ok(heights.length && heights.every(h => h === spec.restHeight));
  level(spec.activeRms);
  screen.run(1000);
  assert.ok(canvas.frames - 1 <= spec.maxActiveDrawsPerSecond);
  heights.length = 0;
  screen.skip(spec.pauseMs);
  screen.run(1000 / spec.displayHz);
  assert.ok(heights.length > 0 && heights.length <= spec.barCount);
  assert.ok(heights.every(h => h === spec.activeHeight));
  level(spec.idleRms);
  screen.run(4000);
  assert.equal(screen.pending, 0);
});

test('recording: repeated levels do not rewrite the labels, and a pause stops the wave', () => {
  const screen = display();
  const wave = recordingWaveform(screen);
  for (let update = 0; update < 50; update += 1) wave.state('recording', 0.1);
  assert.equal(wave.status.writes, 1);
  screen.run(200);
  wave.state('paused', 0.1);
  screen.run(100);
  assert.equal(screen.pending, 0);
  wave.state('processing', 0);
  screen.run(1000);
  assert.ok(screen.pending > 0, 'processing keeps moving');
});

test('recording: bars never appear before the microphone is live', () => {
  const screen = display();
  const wave = recordingWaveform(screen);
  for (const state of ['warmup', 'initializing']) {
    wave.state(state, 0.4);
    screen.run(1500);
    assert.equal(screen.pending, 0, `${state} keeps drawing`);
  }
  wave.state('recording', 0);
  screen.run(500);
  assert.equal(screen.pending, 0, 'a silent recording starts with bars');
});

test('rehearsal: every overlay is drawn once, and a real command ends it at once', async () => {
  const stage = { document: {} };
  vm.runInNewContext(`${read('status_compositor/rehearsal.js')}\nthis.create = createRehearsal;`, stage);
  const start = () => {
    const log = [];
    const waiting = [];
    const rehearsal = stage.create({
      invoke: (frame, method, first) => log.push(`${frame}.${method}(${first})`),
      place: () => {}, reveal: () => log.push('reveal'), clear: () => log.push('clear'),
      played: () => new Promise((resolve, reject) => waiting.push({ resolve, reject })),
      finished: () => log.push('finished'),
    });
    return { log, waiting, rehearsal, done: rehearsal.run() };
  };

  const whole = start();
  assert.ok(!whole.log.includes('selection.updateState(true)'), 'the resting look is drawn first');
  for (let scene = 0; scene < 2; scene += 1) {
    whole.waiting[scene].resolve();
    await new Promise(setImmediate);
  }
  await whole.done;
  assert.ok(whole.log.includes('selection.updateState(true)'));
  assert.deepEqual(whole.log.slice(-2), ['clear', 'finished']);

  const interrupted = start();
  interrupted.rehearsal.end();
  assert.deepEqual(interrupted.log.slice(-2), ['clear', 'finished']);
  const settled = interrupted.log.length;
  interrupted.waiting[0].resolve();
  await interrupted.done;
  assert.equal(interrupted.log.length, settled, 'an ended rehearsal touches a real overlay');

  const broken = start();
  broken.waiting[0].reject(new Error('lost'));
  await assert.rejects(broken.done);
  assert.deepEqual(broken.log.slice(-2), ['clear', 'finished']);
});

function wheel() {
  const posted = [];
  const presented = [];
  const classes = new Set();
  const button = anything();
  button.classList = {
    add: name => classes.add(name), remove: name => classes.delete(name),
  };
  const timers = [];
  const window = {
    ipc: { postMessage: message => posted.push(message) },
    __sgtAfterPresent: done => presented.push(done),
  };
  const source = between(read('preset_wheel/script.rs'), "let currentRequestId = '';", "if (e.key === 'Escape') dismiss();\n});");
  vm.runInNewContext(source, {
    window, requestAnimationFrame: () => {},
    setTimeout: callback => timers.push(callback), setInterval: () => 1, clearInterval: () => {},
    document: { getElementById: () => anything(), querySelector: selector => selector === '.dismiss-btn' ? button : anything(),
      querySelectorAll: () => [], addEventListener: () => {} },
  });
  return { window, posted, presented, classes, timers };
}

test('wheel: a new request is ready only once its own content is on screen', () => {
  const { window, posted, presented, classes, timers } = wheel();
  window.updateContent('', 'Cancel', '1');
  assert.deepEqual(posted, []);
  window.updateContent('', 'Cancel', '1');
  assert.equal(presented.length, 1, 'the host repeats a request it already made');
  presented.shift()();
  assert.deepEqual(posted, ['ready_to_show:1']);
  timers.splice(0).forEach(callback => callback());
  assert.ok(classes.has('visible'));

  window.clearContent('1');
  assert.ok(!classes.has('visible'), 'the last button would flash in the next wheel');
  window.updateContent('', 'Cancel', '2');
  window.updateContent('', 'Cancel', '3');
  presented.shift()();
  assert.deepEqual(posted, ['ready_to_show:1'], 'a replaced request stays silent');
  presented.shift()();
  assert.deepEqual(posted, ['ready_to_show:1', 'ready_to_show:3']);
});

test('orb: only a visible orb draws, on a canvas the size of the orb', () => {
  const screen = display();
  const canvases = [];
  const element = tag => {
    if (tag !== 'canvas') return anything();
    const canvas = countingCanvas({ width: 0, height: 0 });
    canvas.style = {};
    canvas.addEventListener = () => {};
    canvases.push(canvas);
    return canvas;
  };
  const visible = element('canvas');
  const window = { ipc: { postMessage: () => {} } };
  const script = between(read('computer_control/orb/orb.html'), '(() => {', "postIPC({type:'orbReady'});\n})();");
  vm.runInNewContext(script, {
    window, innerWidth: 2560, innerHeight: 1080, devicePixelRatio: 1,
    performance: { now: () => screen.now }, requestAnimationFrame: screen.requestAnimationFrame,
    addEventListener: () => {}, setTimeout: () => 0, clearTimeout: () => {},
    Path2D: class { moveTo() {} quadraticCurveTo() {} },
    document: { getElementById: id => (id === 'c' ? visible : anything()), createElement: element },
  });
  assert.equal(screen.pending, 0, 'an orb that was never shown draws');
  assert.ok(visible.width < 300, `${visible.width} px canvas for a 31 px orb`);

  window.cc.show();
  screen.run(2000);
  const before = visible.frames;
  screen.run(1000);
  const drawn = visible.frames - before;
  assert.ok(drawn >= 45 && drawn <= 55, `${drawn} frames a second on a 100 Hz display`);

  window.cc.hide();
  screen.run(1000);
  assert.equal(screen.pending, 0, 'a dismissed orb keeps drawing');
  window.cc.show();
  screen.run(100);
  assert.ok(screen.pending > 0, 'the orb returns');
});

test('status page: a frame keeps its shape on a display with other scaling', () => {
  const context = {};
  vm.runInNewContext(`${read('status_compositor/frame_placement.js')}; this.placeFrame = placeFrame;`, context);
  const design = { width: 280, height: 70 };
  const place = (rect, page, size = design) => {
    const frame = { style: {} };
    context.placeFrame(frame, rect, page, size);
    return frame.style;
  };
  const page = { x: -1920, y: 0, scale: 1.25 };

  const primary = place({ x: 100, y: 200, width: 350, height: 88 }, page);
  assert.equal(primary.transform, 'none', 'the usual case pays for a scaled layer');
  assert.equal(primary.left, `${2020 / 1.25}px`);

  for (const scale of [1, 1.5, 2, 3]) {
    const style = place({ x: 0, y: 0, width: 280 * scale, height: 70 * scale }, page);
    assert.deepEqual([style.width, style.height], ['280px', '70px'], 'contents are laid out differently');
    const fit = Number(style.transform.match(/scale\((.+)\)/)[1]);
    assert.ok(Math.abs(280 * fit * page.scale - 280 * scale) < 1e-6, `wrong size at ${scale}`);
  }

  const notices = place({ x: 0, y: 0, width: 1500, height: 500 }, page, null);
  assert.deepEqual([notices.width, notices.height, notices.transform], ['1200px', '400px', 'none']);
});
