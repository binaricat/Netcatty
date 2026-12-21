import assert from 'node:assert/strict';
import { test } from 'node:test';
import { typography } from './layout.mjs';
import { indexRules } from './match.mjs';
import { compileRules } from './style.mjs';

const match = indexRules(
  compileRules(
    `
      main {font-family: system-ui; line-height: 1.5; font-size: 12.5px}
      .system {font-family: system-ui}
      .fixed {height:28px}
      .inherit {font: inherit}
      .absolute {line-height: 19px}
      .ratio {line-height: 1.2}
      .mono {font-family: "JetBrains Mono", monospace}
    `,
    'controls.css',
  ),
);
const root = match('main');

test('normal control leading matches measured 2x Arial metrics from 8 through 20 px', () => {
  // Independent Chromium measurements of a borderless, unpadded control
  // containing a single Latin word, in half-pixel font size increments.
  const heights = [
    9, 10, 10.5, 11, 11.5, 12, 13, 13.5, 14, 14.5, 15.5, 15.5, 16, 16.5, 17, 18, 18.5, 19, 19.5, 20, 21,
    21, 21.5, 22, 22.5,
  ];
  for (const [index, expected] of heights.entries()) {
    const fontSize = 8 + index / 2;
    const button = match('button', '', { style: { fontSize } }, root);
    assert.equal(typography('button', button).lineHeight, expected, String(fontSize));
  }
});

test('normal control leading respects explicit values, alternate fonts and inheritance', () => {
  for (const tag of ['button', 'input', 'select']) {
    const text = (cls) => typography(tag, match(tag, cls, {}, root));
    assert.equal(text('').lineHeight, 14.5);
    assert.equal(text('inherit').lineHeight, 18.75);
    assert.equal(text('absolute').lineHeight, 19);
    assert.equal(text('ratio').lineHeight, 15);
    assert.equal(text('system').lineHeight, 15);
    assert.equal(text('fixed').lineHeight, 15);
    assert.equal(text('mono').variant, 'mono');
    const button = match(tag, '', {}, root);
    assert.equal(typography('kbd', match('kbd', '', {}, button)).controlFont, undefined);
  }
  assert.equal(typography('textarea', match('textarea', '', {}, root)).controlFont, undefined);
});
