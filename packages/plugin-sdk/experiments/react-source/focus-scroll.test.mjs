import assert from 'node:assert/strict';
import { test } from 'node:test';
import { box } from './layout.mjs';

test('only hidden overflow can reveal focus without a native scrollbar', () => {
  for (const overflow of ['hidden', 'clip', 'auto', 'visible', 'scroll', undefined]) {
    const layout = box({ overflow });
    assert.equal(!!layout.clip, overflow === 'hidden' || overflow === 'clip');
    assert.equal(!!layout.focusScroll, overflow === 'hidden');
  }
});
