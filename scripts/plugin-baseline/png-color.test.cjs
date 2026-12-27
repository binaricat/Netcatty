const { test } = require('node:test');
const assert = require('node:assert/strict');
const { crc32, deflateSync } = require('node:zlib');
const { pngColorTags } = require('./png-color.cjs');

function chunk(type, data = Buffer.alloc(0)) {
  const part = Buffer.alloc(12 + data.length);
  part.writeUInt32BE(data.length);
  part.write(type, 4);
  data.copy(part, 8);
  part.writeUInt32BE(crc32(part.subarray(4, -4)), part.length - 4);
  return part;
}

function png(...tags) {
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', Buffer.from('00000001000000010802000000', 'hex')),
    ...tags,
    chunk('IDAT', deflateSync(Buffer.from([0, 0, 128, 255]))),
    chunk('IEND'),
  ]);
}

test('only metadata chunks are reported, with no edits to the fixture', () => {
  const bare = png(chunk('tEXt', Buffer.from('comment\0sRGB and iCCP')));
  assert.deepEqual(pngColorTags(bare), {});
  const tagged = png(chunk('sRGB', Buffer.of(0)), chunk('gAMA', Buffer.from('0000b18f', 'hex')));
  const before = Buffer.from(tagged);
  assert.deepEqual(Object.keys(pngColorTags(tagged)), ['sRGB', 'gAMA']);
  assert.deepEqual(tagged, before);
});

test('different encoded display profiles are distinguishable even with the same name', () => {
  const profile = value => png(chunk('iCCP',
    Buffer.concat([Buffer.from('Display\0\0'), deflateSync(Buffer.from(value))])));
  assert.deepEqual(pngColorTags(profile('a')), pngColorTags(profile('a')));
  assert.notEqual(pngColorTags(profile('a')).iCCP, pngColorTags(profile('b')).iCCP);
});

test('truncated, invalid and duplicate metadata are rejected', () => {
  assert.throws(() => pngColorTags(Buffer.alloc(0)), /Expected PNG/);
  assert.throws(() => pngColorTags(png().subarray(0, 22)), /Truncated PNG/);
  assert.throws(() => pngColorTags(png().subarray(0, 33)), /Missing PNG/);
  const tag = chunk('sRGB', Buffer.of(0));
  assert.throws(() => pngColorTags(png(tag, tag)), /Duplicate PNG/);
});
