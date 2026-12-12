import assert from 'node:assert/strict';
import test from 'node:test';
import { buildRdpClipboardItemData, fingerprintRdpClipboardPng, nextRdpClipboardGuardState, selectRdpClipboardData, shouldPushLocalClipboardToRdp } from './rdpClipboard';

const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47]);
const emptyState = { lastText: '', lastPngFingerprint: null };

test('automatic local clipboard sync preserves staged file offers', () => {
  assert.equal(shouldPushLocalClipboardToRdp({
    clipboardSyncEnabled: true, viewOnly: false, stagedLocalFileCount: 2,
  }), false);
});

test('explicit local clipboard push can replace staged files', () => {
  assert.equal(shouldPushLocalClipboardToRdp({
    clipboardSyncEnabled: true, viewOnly: false, stagedLocalFileCount: 2, force: true,
  }), true);
});

test('disabled clipboard sync blocks automatic pushes but allows explicit pushes', () => {
  for (const stagedLocalFileCount of [0, 2]) {
    const input = { clipboardSyncEnabled: false, viewOnly: false, stagedLocalFileCount };
    assert.equal(shouldPushLocalClipboardToRdp(input), false);
    assert.equal(shouldPushLocalClipboardToRdp({ ...input, force: true }), true);
  }
});

test('view-only mode blocks local clipboard pushes even when forced', () => {
  for (const clipboardSyncEnabled of [false, true]) {
    for (const stagedLocalFileCount of [0, 2]) {
      for (const force of [false, true]) {
        assert.equal(shouldPushLocalClipboardToRdp({
          clipboardSyncEnabled, viewOnly: true, stagedLocalFileCount, force,
        }), false);
      }
    }
  }
});

test('automatic local clipboard sync is allowed with no staged files', () => {
  assert.equal(shouldPushLocalClipboardToRdp({
    clipboardSyncEnabled: true, viewOnly: false, stagedLocalFileCount: 0,
  }), true);
});

test('mixed remote clipboard data preserves both local formats and does not echo on refocus', async () => {
  const snapshot = { text: 'caption', pngBytes };
  const data = buildRdpClipboardItemData(snapshot);
  assert.deepEqual(Object.keys(data).sort(), ['image/png', 'text/plain']);
  assert.equal(data['image/png'].type, 'image/png');
  assert.equal(data['text/plain'].type, 'text/plain');
  const localSnapshot = {
    text: await data['text/plain'].text(),
    pngBytes: new Uint8Array(await data['image/png'].arrayBuffer()),
  };
  assert.deepEqual(localSnapshot, snapshot);
  assert.deepEqual(selectRdpClipboardData({
    ...nextRdpClipboardGuardState(snapshot),
    ...localSnapshot,
  }), { text: null, pngBytes: null, pngFingerprint: null });
});

test('local clipboard item data preserves image-only, text-only and empty text formats', async () => {
  const imageData = buildRdpClipboardItemData({ text: null, pngBytes });
  assert.deepEqual(Object.keys(imageData), ['image/png']);
  assert.deepEqual(new Uint8Array(await imageData['image/png'].arrayBuffer()), pngBytes);
  for (const text of ['hello', '']) {
    const textData = buildRdpClipboardItemData({ text, pngBytes: null });
    assert.deepEqual(Object.keys(textData), ['text/plain']);
    assert.equal(await textData['text/plain'].text(), text);
  }
});

test('image-only RDP clipboard data is sent', () => {
  assert.deepEqual(selectRdpClipboardData({ ...emptyState, text: '', pngBytes }), {
    text: null,
    pngBytes,
    pngFingerprint: fingerprintRdpClipboardPng(pngBytes),
  });
});

test('the last pushed or received PNG is skipped unless forced', () => {
  const input = {
    ...emptyState,
    text: null,
    pngBytes: new Uint8Array(pngBytes),
    lastPngFingerprint: fingerprintRdpClipboardPng(pngBytes),
  };
  assert.equal(selectRdpClipboardData(input).pngBytes, null);
  assert.deepEqual(selectRdpClipboardData({ ...input, force: true }).pngBytes, pngBytes);
  assert.notEqual(fingerprintRdpClipboardPng(new Uint8Array([1, 2, 3, 4])), input.lastPngFingerprint);
});

test('text-only RDP clipboard behavior is unchanged', () => {
  const input = { ...emptyState, text: 'hello', pngBytes: null };
  assert.equal(selectRdpClipboardData(input).text, 'hello');
  assert.equal(selectRdpClipboardData({ ...input, lastText: 'hello' }).text, null);
  assert.equal(selectRdpClipboardData({ ...input, lastText: 'hello', force: true }).text, 'hello');
});

test('text and PNG are selected together', () => {
  const result = selectRdpClipboardData({ ...emptyState, text: 'caption', pngBytes });
  assert.equal(result.text, 'caption');
  assert.equal(result.pngBytes, pngBytes);
});

test('a changed clipboard snapshot sends every present format', () => {
  const result = selectRdpClipboardData({
    ...emptyState,
    text: 'new text',
    pngBytes,
    lastPngFingerprint: fingerprintRdpClipboardPng(pngBytes),
  });
  assert.equal(result.text, 'new text');
  assert.equal(result.pngBytes, pngBytes);
  const imageResult = selectRdpClipboardData({
    ...emptyState,
    text: 'same text',
    lastText: 'same text',
    pngBytes,
  });
  assert.equal(imageResult.text, 'same text');
  assert.equal(imageResult.pngBytes, pngBytes);
});

test('text then image then the same text replaces each clipboard snapshot', () => {
  const imageResult = selectRdpClipboardData({
    lastText: 'B', lastPngFingerprint: null, text: null, pngBytes,
  });
  const pngFingerprint = fingerprintRdpClipboardPng(pngBytes);
  assert.deepEqual(imageResult, { text: null, pngBytes, pngFingerprint });
  const imageState = nextRdpClipboardGuardState(imageResult);
  assert.deepEqual(imageState, { lastText: '', lastPngFingerprint: pngFingerprint });

  const textResult = selectRdpClipboardData({ ...imageState, text: 'B', pngBytes: null });
  assert.deepEqual(textResult, { text: 'B', pngBytes: null, pngFingerprint: null });
  const textState = nextRdpClipboardGuardState(textResult);
  assert.deepEqual(textState, { lastText: 'B', lastPngFingerprint: null });
  assert.deepEqual(selectRdpClipboardData({ ...textState, text: null, pngBytes }), imageResult);
});

test('text-only replacement sends unchanged text when the previous snapshot included a PNG', () => {
  assert.deepEqual(selectRdpClipboardData({
    lastText: 'B',
    lastPngFingerprint: fingerprintRdpClipboardPng(pngBytes),
    text: 'B',
    pngBytes: null,
  }), { text: 'B', pngBytes: null, pngFingerprint: null });
});

test('image-only replacement sends the same PNG when the previous snapshot included text', () => {
  const pngFingerprint = fingerprintRdpClipboardPng(pngBytes);
  assert.deepEqual(selectRdpClipboardData({
    lastText: 'B',
    lastPngFingerprint: pngFingerprint,
    text: null,
    pngBytes,
  }), { text: null, pngBytes, pngFingerprint });
});

test('an identical text and PNG snapshot is skipped unless forced', () => {
  const pngFingerprint = fingerprintRdpClipboardPng(pngBytes);
  const input = {
    lastText: 'B',
    lastPngFingerprint: pngFingerprint,
    text: 'B',
    pngBytes: new Uint8Array(pngBytes),
  };
  assert.deepEqual(selectRdpClipboardData(input), {
    text: null, pngBytes: null, pngFingerprint: null,
  });
  assert.deepEqual(selectRdpClipboardData({ ...input, force: true }), {
    text: 'B', pngBytes, pngFingerprint,
  });
  assert.deepEqual(nextRdpClipboardGuardState(input), {
    lastText: 'B', lastPngFingerprint: pngFingerprint,
  });
});

test('an empty clipboard snapshot clears both guard fields and sends nothing', () => {
  const input = { text: undefined, pngBytes: new Uint8Array() };
  assert.deepEqual(nextRdpClipboardGuardState(input), emptyState);
  assert.deepEqual(selectRdpClipboardData({ ...emptyState, ...input }), {
    text: null, pngBytes: null, pngFingerprint: null,
  });
});

test('empty clipboard formats are ignored even when forced', () => {
  assert.deepEqual(selectRdpClipboardData({
    ...emptyState,
    text: undefined,
    pngBytes: new Uint8Array(),
    force: true,
  }), { text: null, pngBytes: null, pngFingerprint: null });
});
