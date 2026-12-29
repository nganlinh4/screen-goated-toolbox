const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('../../../../../screen-record/node_modules/playwright');

// Exercise the shipped page in isolation. IPC ends at this in-memory collector.
function orbPage() {
  const read = name => fs.readFileSync(path.join(__dirname, name), 'utf8');
  const symbols = ['keyboard', 'volume_up', 'volume_off', 'mic', 'stop', 'close'];
  const icons = Object.fromEntries(symbols.map(name =>
    [name, read('../../../../../ui-shared/material-symbols/' + name + '.svg')]));
  const scripts = ['stage', 'ink', 'notes', 'canvas', 'around'].map(name =>
    '<script>' + read(name + '.js') + '</script>');
  return read('../../orb/orb.html')
    .replace('/*STAGE_CSS*/', () => read('stage.css'))
    .replace('<!--STAGE-->', () =>
      '<script type="application/json" id="stage-icons">' + JSON.stringify(icons) + '</script>' +
      '<script>window.messages=[];window.ipc={postMessage:s=>messages.push(JSON.parse(s))}</script>' +
      scripts.join(''));
}

test('text-only status persists across captions and the same orb accepts input in both modes', async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1024, height: 640 } });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.setContent(orbPage());
    await page.evaluate(() => {
      Stage.command({ mode: 'Text only', id: 0, state: 'ready', label: 'Ready' });
      Stage.resting('Listening');
      Stage.labels('Stop task', 'End session');
      window.cc.show();
    });
    await page.waitForFunction(() => {
      window.cc.openCmd();
      return document.getElementById('cmd').offsetHeight > 0;
    });
    const job = page.locator('#job');
    const overlapsInput = await page.evaluate(() => {
      const box = document.querySelector('#cmd').getBoundingClientRect();
      const status = document.querySelector('#job').getBoundingClientRect();
      return box.bottom > status.top && box.top < status.bottom;
    });
    assert.equal(overlapsInput, false);
    const checkButtons = async (soundCount) => {
      assert.equal(await job.locator('.keyboard:visible').count(), 1);
      assert.equal(await job.getByRole('button', { name: 'Stop task' }).count(), 1);
      assert.equal(await job.getByRole('button', { name: 'End session' }).count(), 1);
      assert.equal(await job.locator('.sound:visible').count(), soundCount);
    };
    assert.match(await job.innerText(), /Ready/);
    await checkButtons(0);
    const submit = async (text) => {
      await page.locator('#cmd').fill(text);
      await page.locator('#cmd').press('Enter');
      assert.equal(await page.locator('#cmd').isVisible(), false);
      assert.equal(await page.evaluate(() => messages.filter(m => m.type === 'command').at(-1).text), text);
    };
    await submit('α');
    await page.evaluate(() => {
      Stage.command({ mode: 'Text only', id: 1, state: 'running', label: 'Running', detail: '' });
      Stage.near(true);
      Stage.switches(true, true);
      Stage.job('Active');
      Stage.say('Reply', false);
    });
    await checkButtons(0);
    assert.match(await job.innerText(), /#1 Running/);
    assert.equal(await job.evaluate(el => {
      const rect = el.getBoundingClientRect();
      const o = window.cc.where();
      return rect.right <= innerWidth && rect.top >= 0 && rect.bottom < o.y - o.r;
    }), true);
    await page.evaluate(() => {
      Stage.command({ mode: 'Text only', id: 1, state: 'done', label: 'Done', detail: '<b>Result</b>' });
      Stage.hush(0);
      Stage.job(null);
      Stage.near(false);
      Stage.clear();
    });
    await page.waitForFunction(() => !document.querySelector('#speech.on'));
    assert.match(await job.innerText(), /#1 Done/);
    assert.equal(await job.locator('.detail').innerText(), '<b>Result</b>');
    assert.equal(await job.locator('b').count(), 0);
    assert.equal(await job.evaluate(el => getComputedStyle(el).opacity), '1');
    await job.getByRole('button', { name: 'Stop task' }).click();
    assert.equal(await page.evaluate(() => messages.filter(m => m.type === 'stop').length), 1);
    await page.evaluate(() => Stage.command({mode:'GUI test', id:2, state:'stopped', label:'Stopped'}));
    await job.getByRole('button', { name: 'End session' }).click();
    assert.equal(await page.evaluate(() => messages.filter(m => m.type === 'endSession').length), 1);
    await page.evaluate(() => {
      Stage.command(null);
      Stage.near(true);
      window.cc.openCmd();
    });
    await checkButtons(2);
    assert.equal(await job.innerText(), 'Listening');
    await submit('β');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
