const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, challenge, frame, decrypt, until } = require('./bridge_harness.cjs');

const never = new Promise(() => {});

async function connected(options = {}) {
  const h = await harness({ secret: 'durable', ...options });
  const state = challenge(h.sock, 'durable', 'secret');
  await until(() => h.sock.sent.length === 2);
  h.sock.receive(frame('durable', state, 1, { type: 'ready' }));
  await until(() => h.sock.sent.length === 3);
  let sequence = 1;
  const bodies = () => h.sock.sent.filter(item => item.type === 'secure').map(item => decrypt('durable', state, item));
  return Object.assign(h, {
    send(body) { h.sock.receive(frame('durable', state, ++sequence, body)); },
    bodies,
    reply: id => bodies().find(body => body.id === id),
    terminal: token => bodies().find(body => body.type === 'effect_terminal' && body.effectToken === token),
    readyFor: id => bodies().some(body => body.type === 'cdp_dispatch_ready' && body.requestId === id),
    dispatched: method => h.operations.filter(op => op[0] === 'cdp' && op[2] === method).length,
  });
}

const command = (id, method, tabId = 12) => ({ type: 'cdp', id, tabId, method, effectToken: `dialog-${id}`, timeoutMs: 10000 });

async function granted(h, id, method) {
  h.send(command(id, method));
  await until(() => h.readyFor(id));
  h.send({ type: 'cdp_dispatch_grant', requestId: id, remainingMs: 5000 });
}

test('a dialog that opens during a dispatch settles it at once as possibly performed', async () => {
  const h = await connected({ commandHook: (_, method) => method === 'Input.dispatchMouseEvent' ? never : {} });
  await granted(h, 90, 'Input.dispatchMouseEvent');
  await until(() => h.dispatched('Input.dispatchMouseEvent') === 1);
  assert.equal(h.dispatched('Page.enable'), 1, 'attachment subscribes to dialog events');

  h.debuggerEvents.handler({ tabId: 12 }, 'Page.javascriptDialogOpening', { type: 'confirm', message: 'Discard changes?', url: 'https://example.com/' });
  await until(() => h.reply(90) && h.terminal('dialog-90'));
  const reply = h.reply(90);
  assert.equal(reply.ok, false);
  assert.equal(reply.code, 'ERR_BROWSER_JAVASCRIPT_DIALOG_OPEN');
  assert.equal(reply.effectMayHaveOccurred, true);
  assert.deepEqual({ ...reply.dialog }, { type: 'confirm', message: 'Discard changes?' });
  assert.equal(h.terminal('dialog-90').effectMayHaveOccurred, true);
});

test('page commands are refused before dispatch while a dialog is open, and resume after it closes', async () => {
  const h = await connected();
  await granted(h, 80, 'Runtime.evaluate');
  await until(() => h.reply(80));
  h.debuggerEvents.handler({ tabId: 12 }, 'Page.javascriptDialogOpening', { type: 'alert', message: 'Saved' });

  h.send(command(91, 'Runtime.evaluate'));
  await until(() => h.reply(91) && h.terminal('dialog-91'));
  assert.equal(h.reply(91).code, 'ERR_BROWSER_JAVASCRIPT_DIALOG_OPEN');
  assert.equal(h.reply(91).effectMayHaveOccurred, false);
  assert.equal(h.readyFor(91), false, 'a refused command never asks for admission');
  assert.equal(h.terminal('dialog-91').effectMayHaveOccurred, false);
  assert.equal(h.dispatched('Runtime.evaluate'), 1);

  // The dialog handler itself is still dispatched.
  await granted(h, 92, 'Page.handleJavaScriptDialog');
  await until(() => h.reply(92));
  assert.equal(h.reply(92).ok, true);

  h.debuggerEvents.handler({ tabId: 12 }, 'Page.javascriptDialogClosed', { result: true });
  await granted(h, 93, 'Runtime.evaluate');
  await until(() => h.reply(93));
  assert.equal(h.reply(93).ok, true);
  assert.equal(h.dispatched('Runtime.evaluate'), 2);
});

test('a dialog in one tab does not block another tab', async () => {
  const h = await connected();
  h.debuggerEvents.handler({ tabId: 12 }, 'Page.javascriptDialogOpening', { type: 'alert', message: 'x' });
  h.send(command(94, 'Runtime.evaluate', 13));
  await until(() => h.readyFor(94));
  h.send({ type: 'cdp_dispatch_grant', requestId: 94, remainingMs: 5000 });
  await until(() => h.reply(94));
  assert.equal(h.reply(94).ok, true);
});

test('a started command the browser never answers settles at its bound and frees the channel', async () => {
  const h = await connected({ commandHook: (_, method) => method === 'Runtime.evaluate' ? never : {} });
  await granted(h, 95, 'Runtime.evaluate');
  await until(() => h.dispatched('Runtime.evaluate') === 1);
  // The bound fires shortly before the host's own 5 s deadline.
  const bound = h.timers.find(timer => !timer.cleared && timer.ms > 4000 && timer.ms <= 4750);
  assert.ok(bound, 'a started command has a bound');
  assert.equal(h.reply(95), undefined);
  bound.fn();
  await until(() => h.reply(95) && h.terminal('dialog-95'));
  assert.equal(h.reply(95).ok, false);
  assert.equal(h.reply(95).code, 'ERR_BROWSER_EFFECT_UNSETTLED');
  assert.equal(h.reply(95).effectMayHaveOccurred, true);
  assert.equal(h.terminal('dialog-95').effectMayHaveOccurred, true);

  await granted(h, 96, 'Input.dispatchKeyEvent');
  await until(() => h.reply(96));
  assert.equal(h.reply(96).ok, true);
});

test('a command answered within its bound clears the bound', async () => {
  const h = await connected();
  await granted(h, 97, 'Runtime.evaluate');
  await until(() => h.reply(97));
  assert.equal(h.reply(97).ok, true);
  assert.equal(h.timers.some(timer => !timer.cleared && timer.ms > 4000 && timer.ms <= 4750), false);
});
