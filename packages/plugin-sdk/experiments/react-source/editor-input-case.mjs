// The editor's default word separators include punctuation, but not the
// underscore in an identifier. Either side of a separator is a boundary.
const breaks = " \t\r\n`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";
export function boundary(text, offset) {
  return offset === 0 || offset === text.length ||
    breaks.includes(text[offset - 1]) || breaks.includes(text[offset]);
}

function compatible(source, target, separator) {
  if (!source.includes(separator) || !target.includes(separator)) return false;
  return source.split(separator).length === target.split(separator).length;
}

// Apply casing independently to matching snake_case and kebab-case segments.
// A mixed identifier without an unambiguous delimiter uses its initial only.
export function preserveCase(source, target) {
  if (!target || !source) return target;
  const snake = compatible(source, target, '_');
  const kebab = compatible(source, target, '-');
  if (snake !== kebab) {
    const separator = snake ? '_' : '-';
    const words = source.split(separator);
    return target.split(separator).map((part, i) => preserveCase(words[i], part)).join(separator);
  }
  if (source === source.toUpperCase()) return target.toUpperCase();
  if (source === source.toLowerCase()) return target.toLowerCase();
  if (source[0] !== source[0].toLowerCase()) return target[0].toUpperCase() + target.slice(1);
  if (source[0] !== source[0].toUpperCase()) return target[0].toLowerCase() + target.slice(1);
  return target;
}
