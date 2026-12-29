const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const repo = path.resolve(__dirname, '../../..');
const { chromium } = require(path.join(repo, 'screen-record/node_modules/playwright'));

test('hidden status frames start without a font and only failed faces refresh after installation', async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage();
    const requests = [];
    await page.route('**/*', route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ contentType: 'text/html', body: '<body>' });
      requests.push(url.search);
      if (url.searchParams.has('warm') || url.searchParams.has('ready')) {
        return route.fulfill({
          path: path.join(repo, 'assets/GoogleSansFlex-Web.woff2'),
          contentType: 'font/woff2',
        });
      }
      return route.fulfill({ status: 404, body: '' });
    });
    await page.goto('https://status.test/');
    await page.addScriptTag({ path: path.join(__dirname, 'frame_fonts.js') });
    const initial = await page.evaluate(async () => {
      const frames = {};
      for (const name of ['warm', 'cold']) {
        const frame = document.createElement('iframe');
        frame.hidden = true;
        frame.srcdoc = '<style>@font-face{font-family:"Google Sans Flex";font-weight:1 1000;' +
          'font-stretch:25% 151%;src:url("/font?v=1&' + name + '=1") format("woff2")}</style>';
        const loaded = new Promise(resolve => frame.onload = resolve);
        document.body.appendChild(frame);
        await loaded;
        frame.contentWindow.refits = 0;
        frame.contentWindow.fitTexts = () => frame.contentWindow.refits++;
        frames[name] = frame;
      }
      window.framesByName = frames;
      window.fonts = prepareStatusFonts(frames, new URL('/font?v=1', location).href);
      await window.fonts.warm();
      window.loadedFaces = () => Object.values(frames).map(frame =>
        [...frame.contentDocument.fonts].filter(face => face.status === 'loaded').length
      );
      return window.loadedFaces();
    });
    assert.deepEqual(initial, [1, 0]);
    assert.equal(requests.length, 2);
    await page.evaluate(() => {
      for (let i = 0; i < 4; i++) window.fonts.restore();
    });
    await page.waitForFunction(() => window.framesByName.cold.contentWindow.refits > 0, null, { timeout: 5000 });
    const restored = await page.evaluate(() => {
      window.fonts.restore();
      const widths = Object.values(window.framesByName).map(frame => {
        const ctx = frame.contentDocument.createElement('canvas').getContext('2d');
        ctx.font = '400 24px "Google Sans Flex", monospace';
        return ctx.measureText('0123456789 WWW iii').width;
      });
      return {
        loaded: window.loadedFaces(), widths,
        refits: Object.values(window.framesByName).map(frame => frame.contentWindow.refits),
      };
    });
    assert.deepEqual(restored.loaded, [1, 1]);
    assert.deepEqual(restored.refits, [0, 1]);
    assert.equal(restored.widths[0], restored.widths[1]);
    assert.equal(requests.length, 3);
    assert.equal(requests[2], '?v=1&ready=1');
  } finally {
    await browser.close();
  }
});
