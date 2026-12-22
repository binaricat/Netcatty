// Only generate literal text. CSS functions, URLs and counters must not turn
// into resources or script execution in a plugin's isolated runtime.
export function generatedText(value) {
  if (typeof value !== 'string' || value.length > 16384) return;
  const quote = value[0];
  if ((quote !== '"' && quote !== "'") || value.length < 2 || value.at(-1) !== quote) return;
  let result = '';
  for (let i = 1; i < value.length - 1; i++) {
    let c = value[i];
    if (c === quote || c === '\r' || c === '\n' || c === '\f') return;
    if (c !== '\\') {
      result += c;
      continue;
    }
    if (++i >= value.length - 1) return;
    c = value[i];
    if (c === '\r' && value[i + 1] === '\n') i++;
    if (c === '\r' || c === '\n' || c === '\f') continue;
    const hex = /^[0-9a-fA-F]{1,6}/.exec(value.slice(i, i + 6))?.[0];
    if (!hex) {
      result += c;
      continue;
    }
    i += hex.length - 1;
    if (/[\t \n\r\f]/.test(value[i + 1])) {
      i++;
      if (value[i] === '\r' && value[i + 1] === '\n') i++;
    }
    const code = parseInt(hex, 16);
    result += String.fromCodePoint(
      !code || code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff) ? 0xfffd : code,
    );
  }
  return result;
}
