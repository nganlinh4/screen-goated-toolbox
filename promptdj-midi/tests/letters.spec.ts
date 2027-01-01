import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

test('no rule sets the font and the rounded letters together, or the build undoes the rounding', () => {
  const css = readFileSync(new URL('../index.css', import.meta.url), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, name, body]) => ({ name: name.trim(), body }));
  assert.ok(rules.some(rule => rule.body.includes("font-variation-settings: 'ROND' 100")));
  const mixed = rules.filter(rule => /(^|[;\s])font\s*:/.test(rule.body) && rule.body.includes('font-variation-settings'));
  assert.deepEqual(mixed.map(rule => rule.name), []);
});
