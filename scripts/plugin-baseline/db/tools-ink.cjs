// Reject an unpainted menu even if the DOM and hit tests are already ready.
// Compare each item to the blank padding on the same row at native scale.
function checkToolsInk(bitmap, stride, tools) {
  if (!tools.popup) return;
  for (const item of tools.items) {
    const bg = 4 * (Math.floor(2 * item.y + item.height) * stride + Math.floor(2 * item.x + 4));
    for (const part of ['icon', 'text']) {
      const rect = item[part];
      let ink = 0;
      for (let y = Math.ceil(2 * rect.y); y < 2 * (rect.y + rect.height); y++) {
        for (let x = Math.ceil(2 * rect.x); x < 2 * (rect.x + rect.width); x++) {
          const pixel = 4 * (y * stride + x);
          if (Math.abs(bitmap[pixel + 1] - bitmap[bg + 1]) > 48) ink++;
        }
      }
      if (ink < (part === 'text' ? 100 : 25)) throw Error('Missing ' + part + ': ' + item.label);
    }
  }
  // V1 reserves space between the groups but paints no line there.
  // Sample the same strip above and below to exclude an extra divider.
  const { x, y, width } = tools.separator;
  for (let column = 2 * x; column < 2 * (x + width); column++) {
    const base = 4 * ((2 * y - 4) * stride + column);
    for (let row = -1; row <= 2; row++) {
      const pixel = 4 * ((2 * y + row) * stride + column);
      if (Math.abs(bitmap[pixel + 1] - bitmap[base + 1]) > 3)
        throw Error('Unexpected divider inside Tools menu');
    }
  }
}
module.exports = { checkToolsInk };
