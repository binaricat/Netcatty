const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');

// A PNG's metadata describes the output, not the space in which the layers
// were composited. Keep this diagnostic separate from all pixel comparisons.
// Fingerprint the encoded chunks without expanding profiles or image data.
const colorChunks = new Set(['iCCP', 'sRGB', 'cICP', 'gAMA', 'cHRM']);
function pngColorTags(bytes) {
  assert.equal(bytes.subarray(0, 8).toString('hex'), '89504e470d0a1a0a', 'Expected PNG');
  const tags = {};
  for (let pos = 8; pos + 12 <= bytes.length;) {
    const bytesInChunk = bytes.readUInt32BE(pos);
    const type = bytes.toString('latin1', pos + 4, pos + 8);
    const end = pos + 8 + bytesInChunk;
    assert(end + 4 <= bytes.length, 'Truncated PNG chunk');
    // PNG color tags precede the first frame.
    if (type === 'IDAT') return tags;
    if (colorChunks.has(type)) {
      assert(!Object.hasOwn(tags, type), 'Duplicate PNG color tag');
      tags[type] = createHash('sha256').update(bytes.subarray(pos + 8, end)).digest('hex');
    }
    pos = end + 4;
  }
  throw new Error('Missing PNG image data');
}

module.exports = { pngColorTags };
