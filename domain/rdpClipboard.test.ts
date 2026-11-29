import assert from 'node:assert/strict';
import test from 'node:test';
import { fingerprintRdpClipboardPng, selectRdpClipboardData } from './rdpClipboard';

const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47]);
const emptyState = { lastText: '', lastPngFingerprint: null };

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

test('text and PNG echo guards are independent', () => {
  const result = selectRdpClipboardData({
    ...emptyState,
    text: 'new text',
    pngBytes,
    lastPngFingerprint: fingerprintRdpClipboardPng(pngBytes),
  });
  assert.equal(result.text, 'new text');
  assert.equal(result.pngBytes, null);
  const imageResult = selectRdpClipboardData({
    ...emptyState,
    text: 'same text',
    lastText: 'same text',
    pngBytes,
  });
  assert.equal(imageResult.text, null);
  assert.equal(imageResult.pngBytes, pngBytes);
});

test('empty clipboard formats are ignored even when forced', () => {
  assert.deepEqual(selectRdpClipboardData({
    ...emptyState,
    text: undefined,
    pngBytes: new Uint8Array(),
    force: true,
  }), { text: null, pngBytes: null, pngFingerprint: null });
});
