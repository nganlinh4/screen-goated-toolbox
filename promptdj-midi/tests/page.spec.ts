import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FIRST_VISIT, keep, recall } from '../src/memory';
import { readKnob } from '../src/music/midi';
import { WORDS, Speech, pickLang } from '../src/ui/words';
import { breakLines, envelope } from '../src/water/lettering';
import * as shaders from '../src/water/shaders';

const store = (value: string | null) => ({ getItem: () => value });

test('the last visit comes back, and damaged memory starts fresh', () => {
  let saved = '';
  const kept = { ...FIRST_VISIT, volume: 0.4, drums: false, own: ['rain on tin'], gone: ['Funk'], knows: true, clears: true };
  keep({ setItem: (_, value) => { saved = value; } }, kept);
  assert.deepEqual(recall(store(saved)), kept);
  for (const bad of [null, '', '{', '[]', '{"inks":4,"own":[]}']) assert.deepEqual(recall(store(bad)), FIRST_VISIT);
  const odd = recall(store('{"inks":[null,{"name":"A","amount":9,"x":0,"y":0},{"name":"B","amount":0.5,"x":0.5,"y":0.5}],"own":[3,"ok"],"volume":"x"}'));
  assert.deepEqual(odd.inks.map(ink => ink.name), ['B']);
  assert.deepEqual([odd.own, odd.gone, odd.volume, odd.drums, odd.clears], [['ok'], [], 1, true, false]);
});

test('every language has every text with the same gaps', () => {
  const gaps = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map(match => match[1]).sort();
  for (const lang of ['vi', 'ko'] as const) {
    assert.deepEqual(Object.keys(WORDS[lang]).sort(), Object.keys(WORDS.en).sort());
    for (const key of Object.keys(WORDS.en) as (keyof typeof WORDS.en)[]) assert.deepEqual(gaps(WORDS[lang][key]), gaps(WORDS.en[key]), key);
  }
});

test('texts are filled in and unknown languages fall back to English', () => {
  const speech = new Speech();
  speech.lang = pickLang('fr-FR');
  assert.equal(speech.say('getting', { percent: 40 }), 'Downloading the music engine: 40%');
  assert.deepEqual(['vi', 'ko-KR', undefined].map(pickLang), ['vi', 'ko', 'en']);
});

test('only knobs count as knobs', () => {
  assert.deepEqual(readKnob(new Uint8Array([0xb2, 7, 127])), { number: 263, value: 1 });
  assert.equal(readKnob(new Uint8Array([0x90, 60, 100])), null);
  assert.equal(readKnob(new Uint8Array([0xb0, 7])), null);
});

test('names keep all their letters when they are broken into lines', () => {
  for (const name of ['Lo-fi', 'Vietnamese Military March', 'lo-fi with warm piano and rain', 'Supercalifragilistic', '슬픈 피아노 음악']) {
    const lines = breakLines(name);
    assert.equal(lines.join('').replace(/\s/g, ''), name.replace(/\s/g, ''));
    assert.ok(lines.length >= 1 && lines.length <= 3, name);
  }
});

test('lines of a name lie below each other inside the drop', () => {
  for (const lines of [1, 2, 3]) {
    for (let line = 0; line < lines; line++) {
      for (let x = 0; x <= 1; x += 0.25) {
        const here = envelope(line, lines, x, 0);
        assert.ok(here.top > here.bottom);
        assert.ok(Math.hypot(here.x, here.top) < 1.05 && Math.hypot(here.x, here.bottom) < 1.05);
        if (line > 0) assert.ok(envelope(line - 1, lines, x, 0).bottom >= here.top - 1e-9);
      }
    }
  }
});

test('no drawing program writes a list at once, which many phones refuse', () => {
  for (const [name, program] of Object.entries(shaders)) {
    if (typeof program === 'string') assert.doesNotMatch(program, /\b(float|int|[bi]?vec\d|mat\d)\s*\[\s*\d*\s*\]\s*\(/, name);
  }
});
