const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('../screen-record/node_modules/playwright');

const repo = path.resolve(__dirname, '..');
const source = fs.readFileSync(path.join(repo, 'src/overlay/recording/ui.rs'), 'utf8');
const layout = fs.readFileSync(path.join(repo, 'src/overlay/recording/layout.rs'), 'utf8');
const [width, height] = ['WIDTH', 'HEIGHT'].map(name => Number(layout.match(new RegExp(`const ${name}: f64 = ([\\d.]+)`))[1]));
const STATES = { recording: 'recording', processing: 'processing', warmup: 'starting', initializing: 'connecting', paused: 'paused' };
const SHORTCUTS = ['Esc', 'Esc / Ctrl + Q', 'Esc / Ctrl + Shift + K', 'Esc / Ctrl + Page Down'];
// Longer than any pill could show: it may be cut, but must not push anything aside.
const ENDLESS_SHORTCUT = 'Esc / Ctrl + Alt + Shift + Windows + Page Down';

function wording(language) {
  const locale = fs.readFileSync(path.join(repo, `src/gui/locale/${language}/shell.rs`), 'utf8');
  return Object.fromEntries([...Object.values(STATES), 'subtext']
    .map(name => [name, locale.match(new RegExp(`recording_(?:status_)?${name}: "([^"]+)"`))[1]]));
}
const font = fs.readFileSync(path.join(repo, 'assets/GoogleSansFlex-VariableFont_GRAD,ROND,opsz,slnt,wdth,wght.ttf')).toString('base64');

function documentHtml(dark, words) {
  const icon = name => fs.readFileSync(path.join(repo, `ui-shared/material-symbols/${name}.svg`), 'utf8');
  const values = {
    font_css: `@font-face {font-family:'Google Sans Flex';font-weight:1 1000;font-stretch:25% 151%;src:url(data:font/ttf;base64,${font}) format('truetype');}`,
    is_dark: dark,
    container_bg: dark ? '#121212' : '#fafafa', container_border: dark ? '#333' : '#ddd',
    text_color: dark ? 'white' : '#222', subtext_color: dark ? '#bbb' : '#666',
    btn_bg: dark ? '#222' : '#eee', btn_hover_bg: dark ? '#333' : '#ddd',
    btn_color: dark ? '#ccc' : '#333', text_shadow: 'none',
    tx_rec: words.recording, tx_proc: words.processing, tx_wait: words.starting, tx_init: words.connecting,
    tx_paused: words.paused, tx_sub: words.subtext.replace('{hotkey}', 'Esc'),
    icon_play: icon('play_arrow'), icon_pause: icon('pause'),
    icon_close: icon('close'),
    control_ownership: fs.readFileSync(path.join(repo, 'src/overlay/recording/control_ownership.js'), 'utf8'),
    fit_letters: fs.readFileSync(path.join(repo, 'src/overlay/recording/fit_letters.js'), 'utf8'),
  };
  return source.slice(source.indexOf('<!DOCTYPE html>'), source.indexOf('</html>') + 7)
    .replaceAll('{{', '{').replaceAll('}}', '}')
    .replace(/(?<!\$)\{(\w+)\}/g, (match, name) => name in values ? values[name] : match);
}

// Everything the pill shows, in one language and theme, on a display of one scaling.
async function checkPill(browser, { language, dark, deviceScaleFactor }) {
  const words = wording(language);
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.setContent(documentHtml(dark, words), { waitUntil: 'domcontentloaded' });
  await page.evaluate(async () => {
    await document.fonts.ready;
    document.body.classList.add('visible');
    barHeights.forEach((_, index) => barHeights[index] = 6 + (index * 17) % 48);
  });
  for (const state of Object.keys(STATES)) {
    for (const shortcut of [...SHORTCUTS, ENDLESS_SHORTCUT]) {
      const hint = words.subtext.replace('{hotkey}', shortcut);
      const seen = await page.evaluate(([state, hint]) => {
        updateState(state, 0);
        updateSubtext(hint);
        const box = element => {
          const { left, top, right, bottom } = element.getBoundingClientRect();
          return { left, top, right, bottom };
        };
        const line = selector => {
          const element = document.querySelector(selector);
          const range = document.createRange();
          range.selectNodeContents(element);
          return { text: element.textContent, size: getComputedStyle(element).fontSize,
            rendered: range.getBoundingClientRect().width, available: element.getBoundingClientRect().width };
        };
        const row = ['.text-group', '#volume-canvas'].map(selector => box(document.querySelector(selector)));
        return { status: line('.status-text'), hint: line('.sub-text'), row,
          buttons: [...document.querySelectorAll('.container [class*="btn"]')].map(box), pill: box(document.querySelector('.container')) };
      }, [state, hint]);
      const where = JSON.stringify({ language, state, shortcut, deviceScaleFactor, seen });
      assert.equal(seen.status.text, words[STATES[state]], where);
      assert.equal(seen.hint.text, hint, where);
      assert.equal(seen.status.size, '15px', where);
      assert.ok(seen.status.rendered <= seen.status.available + 0.1, where);
      if (shortcut === ENDLESS_SHORTCUT) assert.ok(parseFloat(seen.hint.size) >= 8, where);
      else {
        assert.ok(seen.hint.rendered <= seen.hint.available + 0.1, where);
        // The longest ones may shrink a little once the letters are at their narrowest.
        assert.ok(parseFloat(seen.hint.size) >= 9, where);
      }
      const parts = [...seen.row, ...seen.buttons];
      assert.ok(parts.length >= 4, where);
      for (const part of parts) {
        assert.ok(part.left >= seen.pill.left && part.right <= seen.pill.right, where);
      }
      parts.sort((a, b) => a.left - b.left);
      parts.slice(1).forEach((part, index) => assert.ok(part.left >= parts[index].right - 0.1, `overlap: ${where}`));
      assert.ok(seen.pill.left >= 0 && seen.pill.top >= 0 && seen.pill.right <= width && seen.pill.bottom <= height, where);
    }
  }
  // The last state is "paused": its waveform must not move.
  const waveform = () => page.locator('#volume-canvas').evaluate(canvas => canvas.toDataURL());
  const before = await waveform();
  await page.waitForTimeout(100);
  assert.equal(await waveform(), before);
  const output = process.env.SGT_RECORDING_UI_EVIDENCE_DIR;
  if (output) {
    fs.mkdirSync(output, { recursive: true });
    await page.screenshot({ path: path.join(output, `recording-${language}-${dark ? 'dark' : 'light'}-${deviceScaleFactor}x.png`) });
  }
  assert.deepEqual(errors, []);
  await page.close();
}

(async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    const cases = ['en', 'vi', 'ko'].flatMap(language => [
      { language, dark: true, deviceScaleFactor: 1 }, { language, dark: false, deviceScaleFactor: 1.25 },
      { language, dark: true, deviceScaleFactor: 1.5 }, { language, dark: false, deviceScaleFactor: 2.5 },
    ]);
    await Promise.all(cases.map(options => checkPill(browser, options)));
    console.log(`PASS: the ${width}x${height} recording pill holds every state, language and shortcut at 100-250% scaling; paused waveforms remain frozen.`);
  } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
