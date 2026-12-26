import assert from 'node:assert/strict';
import test from 'node:test';

import { arrayBufferToBase64 } from './EncryptionService.ts';

test('sync Base64 preserves byte ranges and padding across chunk boundaries', () => {
  const data = Uint8Array.from({ length: 100_000 }, (_, index) => index % 256);
  assert.equal(arrayBufferToBase64(data.buffer), Buffer.from(data).toString('base64'));

  for (const length of [0, 1, 2, 3, 24_575, 24_576, 24_577, 98_306]) {
    const view = data.subarray(7, 7 + length);
    const expected = Buffer.from(view).toString('base64');
    assert.equal(arrayBufferToBase64(view), expected);
    // Exercise the fallback even on runtimes with native Base64 support.
    Object.defineProperty(view, 'toBase64', { value: undefined });
    assert.equal(arrayBufferToBase64(view), expected);
  }
});
