const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const source = fs.readFileSync(path.join(__dirname, 'popup.js'), 'utf8');
const html = fs.readFileSync(path.join(__dirname, 'popup.html'), 'utf8');

async function harness() {
  const elements = new Map();
  const writes = [];
  const messages = [];
  const saved = { secretV8: 'derived-durable-key', port: 47800 };
  const get = id => {
    if (!elements.has(id)) elements.set(id, { value: '', addEventListener(name, fn) { this[name] = fn; } });
    return elements.get(id);
  };
  vm.runInNewContext(source, {
    document: { getElementById: get }, navigator: { userActivation: { isActive: true } },
    chrome: {
      storage: { local: { async get() { return { ...saved }; }, async set(values) { writes.push(values); Object.assign(saved, values); }, async remove() {} } },
      tabs: { async query() { return [{ id: 1 }]; } },
      runtime: { async sendMessage(message) { messages.push(message); } },
    },
  });
  await new Promise(resolve => setImmediate(resolve));
  return { get, writes, messages, saved };
}

test('saving connection settings never replaces the derived pairing key', async () => {
  const h = await harness();
  h.get('secret').value = 'contents of some key file';
  h.get('port').value = '47801';
  await h.get('save').click();
  assert.deepEqual(h.writes.map(values => Object.keys(values)), [['port']]);
  assert.equal(h.saved.secretV8, 'derived-durable-key');
  assert.equal(h.saved.port, 47801);
  assert.deepEqual(h.messages, ['reconnect']);
});

test('an invalid port is rejected without touching storage', async () => {
  const h = await harness();
  h.get('port').value = '70000';
  await h.get('save').click();
  assert.deepEqual(h.writes, []);
  assert.deepEqual(h.messages, []);
});

test('the popup offers no manual key entry and names no key file', () => {
  assert.equal(/id="secret"/.test(html), false);
  assert.equal(/cc_browser_\w+\.txt/.test(html), false);
});
