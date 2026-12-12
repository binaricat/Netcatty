const maxTextBytes = 256 * 1024;
const textExtensions = new Set(['txt', 'md', 'csv', 'tsv', 'json']);

export function chatTextFileExtension(name) {
  return name.slice(name.lastIndexOf('.') + 1).toLowerCase();
}

/** Never treat a model-supplied file name as a path. Keep contents as text. */
export function validateChatTextFile(value) {
  if (!value || typeof value !== 'object' || Object.keys(value).length !== 2
    || !Object.hasOwn(value, 'name') || !Object.hasOwn(value, 'content')) return null;
  const { name, content } = value;
  if (typeof name !== 'string' || name.length > 128 || name !== name.trim()
    || name.startsWith('.') || !name.includes('.') || /[/\\:<>"|?*\p{Cc}\p{Cf}]/u.test(name)
    || /^(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:[ .]|$)/i.test(name)
    || !textExtensions.has(chatTextFileExtension(name))) return null;
  if (typeof content !== 'string' || content.length > maxTextBytes || content.includes('\0')
    || new globalThis.TextEncoder().encode(content).byteLength > maxTextBytes) return null;
  return { name, content };
}
