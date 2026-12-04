/**
 * Decode the byte escapes lsof emits for `-F n` name fields.
 *
 * lsof prints non-printable and non-ASCII bytes as \xHH, uses C escapes such
 * as \n and \t, and doubles a literal backslash. Its caret form is ambiguous
 * (a BEL byte and the literal characters "^G" produce the same output), so
 * callers must not navigate to a path it could have produced.
 */
function decodeLsofFileName(value) {
  if (typeof value !== 'string') return null;
  if (/\^[\x40-\x5f?]/.test(value)) return null;
  const bytes = [];
  const simpleEscapes = {
    b: 0x08,
    f: 0x0c,
    n: 0x0a,
    r: 0x0d,
    t: 0x09,
    v: 0x0b,
    '\\': 0x5c,
  };

  for (let index = 0; index < value.length;) {
    if (value[index] !== '\\') {
      const codePoint = value.codePointAt(index);
      // Reject lone surrogates instead of encoding them as U+FFFD.
      if (codePoint >= 0xd800 && codePoint <= 0xdfff) return null;
      const char = String.fromCodePoint(codePoint);
      bytes.push(...Buffer.from(char, 'utf8'));
      index += char.length;
      continue;
    }
    const escaped = value[index + 1];
    if (!escaped) return null;
    if (Object.prototype.hasOwnProperty.call(simpleEscapes, escaped)) {
      bytes.push(simpleEscapes[escaped]);
      index += 2;
      continue;
    }
    if (escaped === 'x') {
      const hex = value.slice(index + 2, index + 4);
      if (!/^[0-9a-fA-F]{2}$/.test(hex)) return null;
      bytes.push(Number.parseInt(hex, 16));
      index += 4;
      continue;
    }
    const octal = value.slice(index + 1).match(/^[0-7]{1,3}/)?.[0];
    if (octal) {
      const byte = Number.parseInt(octal, 8);
      if (byte > 0xff) return null;
      bytes.push(byte);
      index += 1 + octal.length;
      continue;
    }
    return null;
  }

  // A cwd is later replayed as `cd -- '<path>'` into an interactive shell.
  // Control bytes (backspace, tab, newline, DEL, ...) can erase that prefix
  // or split the command, so treat them as an undecodable path.
  for (const byte of bytes) {
    if (byte < 0x20 || byte === 0x7f) return null;
  }

  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(bytes));
  } catch {
    return null;
  }
}

module.exports = { decodeLsofFileName };
