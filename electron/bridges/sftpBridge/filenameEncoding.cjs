const { TextDecoder } = require("node:util");

const utf8Decoder = new TextDecoder("utf-8", { fatal: true });

const isValidUtf8 = (buffer) => {
  try {
    utf8Decoder.decode(buffer);
    return true;
  } catch {
    return false;
  }
};

const hasThreeOrFourByteUtf8Lead = (buffer) => {
  if (!buffer || typeof buffer.length !== "number") return false;
  for (let i = 0; i < buffer.length; i += 1) {
    if (buffer[i] >= 0xe0 && buffer[i] <= 0xf4) return true;
  }
  return false;
};

const hasThreeOrFourByteUtf8 = (buffer) => (
  hasThreeOrFourByteUtf8Lead(buffer) && isValidUtf8(buffer)
);

const detectEncodingFromList = (items) => {
  // Invalid UTF-8 bytes indicate a legacy GB18030 listing.
  // Valid UTF-8 containing at least one 3-byte or 4-byte sequence (e.g. CJK)
  // positively identifies UTF-8, allowing auto mode to demote a sticky GB18030
  // session. Empty, ASCII-only, and 2-byte-only UTF-8 listings (which can
  // collide with valid 2-byte GB18030 bytes such as 0xc3 0xab) are ambiguous,
  // so return null to preserve the session's previous encoding.
  if (!items || items.length === 0) {
    return null;
  }
  let hasStrongUtf8 = false;
  for (const item of items) {
    const raw = item?.filenameRaw || (item?.filename ? Buffer.from(item.filename, "utf8") : null);
    if (!raw) continue;
    if (!isValidUtf8(raw)) {
      return "gb18030";
    }
    if (!hasStrongUtf8 && hasThreeOrFourByteUtf8Lead(raw)) {
      hasStrongUtf8 = true;
    }
  }
  return hasStrongUtf8 ? "utf-8" : null;
};

module.exports = {
  isValidUtf8,
  hasThreeOrFourByteUtf8,
  detectEncodingFromList,
};
