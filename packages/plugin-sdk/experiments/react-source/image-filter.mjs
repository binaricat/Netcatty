// These operations are monotone on each sRGB channel, possibly decreasing.
// Only a constant black or white output can use the native alpha mask.
// Reject the entire chain on an unknown operation, including after saturation.
export function imageMask(filter) {
  if (typeof filter !== 'string' || !filter || filter.length > 256) return;
  const operation = /[ \t\n\r\f]*(brightness|contrast|invert)\([ \t\n\r\f]*(?:([+]?(?:\d*\.)?\d+(?:e[+-]?\d+)?)(%?))?[ \t\n\r\f]*\)[ \t\n\r\f]*/iy;
  let low = 0, high = 1;
  while (operation.lastIndex < filter.length) {
    const match = operation.exec(filter);
    if (!match) return;
    const amount = Number(match[2] ?? 1) / (match[3] ? 100 : 1);
    if (!Number.isFinite(amount)) return;
    const fn = match[1].toLowerCase();
    const apply = (value) => {
      const out = fn === 'brightness' ? value * amount :
        fn === 'contrast' ? (value - 0.5) * amount + 0.5 :
        value + Math.min(amount, 1) * (1 - 2 * value);
      return Math.max(0, Math.min(out, 1));
    };
    low = apply(low);
    high = apply(high);
  }
  if (low === 0 && high === 0) return 'black';
  if (low === 1 && high === 1) return 'white';
}
