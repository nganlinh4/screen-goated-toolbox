const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

test('host frames preserve the page command contract for unit and structured messages', () => {
  const context = { window: {} };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, 'host_frames.js'), 'utf8'), context);
  const commands = [];
  context.installHostFrames(command => commands.push(command));
  const cards = [{ id: 1, body: '道路 "🍃"\n'.repeat(3000), controls: { type: 'nested' } }];
  context.window.applyHostFrame({ snapshot: { cards } });
  context.window.applyHostFrame('recording_hide');
  context.window.applyHostFrame({ progress_remove_before_capture: { request_id: 73 } });
  assert.equal(commands[0].cards, cards);
  assert.deepEqual(JSON.parse(JSON.stringify(commands)), [
    { type: 'snapshot', cards },
    { type: 'recording_hide' },
    { type: 'progress_remove_before_capture', request_id: 73 }
  ]);
});
