import assert from 'node:assert/strict';
import test from 'node:test';
import { readLocalRdpClipboard } from './rdpClipboard';

const pngBytes = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);

function pngItem(): ClipboardItem {
  return {
    presentationStyle: 'unspecified',
    types: ['image/png'],
    getType: async (type: string) => {
      assert.equal(type, 'image/png');
      return new Blob([pngBytes], { type });
    },
  };
}

test('RDP clipboard reads PNG bytes even when image-only clipboard text reads fail', async () => {
  const result = await readLocalRdpClipboard({
    readText: async () => { throw new Error('No text representation'); },
    read: async () => [pngItem()],
  });

  assert.equal(result.text, '');
  assert.deepEqual(result.pngBytes, pngBytes);
});

test('RDP clipboard preserves both text and PNG bytes', async () => {
  const result = await readLocalRdpClipboard({
    readText: async () => 'image caption',
    read: async () => [pngItem()],
  });

  assert.deepEqual(result, { text: 'image caption', pngBytes });
});

test('RDP clipboard preserves text when image reads are unavailable or denied', async () => {
  for (const read of [undefined, async () => { throw new Error('Permission denied'); }]) {
    const result = await readLocalRdpClipboard({ readText: async () => 'hello', read });
    assert.deepEqual(result, { text: 'hello', pngBytes: null });
  }
});

test('RDP clipboard skips non-PNG items and finds a later PNG item', async () => {
  const result = await readLocalRdpClipboard({
    readText: async () => '',
    read: async () => [
      {
        presentationStyle: 'unspecified',
        types: ['text/html'],
        getType: async () => assert.fail('Non-PNG data should not be read'),
      },
      pngItem(),
    ],
  });

  assert.deepEqual(result, { text: '', pngBytes });
});

test('RDP clipboard preserves text when extracting the PNG fails', async () => {
  const result = await readLocalRdpClipboard({
    readText: async () => 'hello',
    read: async () => [{
      presentationStyle: 'unspecified',
      types: ['image/png'],
      getType: async () => { throw new Error('Image unavailable'); },
    }],
  });

  assert.deepEqual(result, { text: 'hello', pngBytes: null });
});

test('RDP clipboard handles empty and unavailable clipboards', async () => {
  assert.deepEqual(
    await readLocalRdpClipboard({ readText: async () => '', read: async () => [] }),
    { text: '', pngBytes: null },
  );
  assert.deepEqual(await readLocalRdpClipboard(undefined), { text: '', pngBytes: null });
});
