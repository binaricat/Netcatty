// The worker classifies source tokens. Native fields only receive bounded
// foreground ranges in the same UTF-16 coordinates as text selection.
import { DEFAULT_SQL_KEYWORDS, supportsCompletion } from './editor-input-completion.mjs';

const words = new Set(DEFAULT_SQL_KEYWORDS.join(' ').split(' ').concat([
  'ASC', 'DESC', 'FALSE', 'TRUE', 'ALL', 'OUTER', 'BY', 'NULL', 'OVER', 'PARTITION',
]));
const aggregate = new Set(['COUNT', 'SUM', 'MAX', 'MIN', 'AVG', 'COALESCE', 'LENGTH']);
// Electron inherits the vs / vs-dark predefined.sql and operator.sql colors.
// Its three non-transparent bracket colors repeat with nesting depth.
const light = { literal: 0xa31515ff, keyword: 0x0000ffff, comment: 0x008000ff,
  number: 0x098658ff, call: 0xc700c7ff, name: 0x0451a5ff, operator: 0x778899ff,
  brackets: [0x0431faff, 0x319331ff, 0x7b3814ff] };
const dark = { literal: 0xce9178ff, keyword: 0x569cd6ff, comment: 0x6a9955ff,
  number: 0xb5cea8ff, call: 0xff00ffff, name: 0x9cdcfeff, operator: 0x778899ff,
  brackets: [0xffd700ff, 0xda70d6ff, 0x179fffff] };

export function colorRanges(value, language, isDark) {
  const sql = supportsCompletion(language);
  if (!sql && language !== 'json') return [];
  const palette = isDark ? dark : light;
  const parts = [];
  let depth = 0;
  const text = value.slice(0, 131072);
  const tokens = /--[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|'(?:''|[^'])*(?:'|$)|"(?:\\[\s\S]|[^"\\])*(?:"|$)|`[^`]*(?:`|$)|[a-zA-Z_][\w$]*|\d+(?:\.\d+)?|[()*]/g;
  for (const match of text.matchAll(tokens)) {
    const token = match[0];
    const start = match.index;
    const end = start + token.length;
    let colorRgba;
    if (token[0] === '-' || token[0] === '/') colorRgba = palette.comment;
    else if (token[0] === '"') {
      let after = end;
      while (after < text.length && /\s/.test(text[after])) after++;
      colorRgba = sql || text[after] === ':' ? palette.name : palette.literal;
    } else if (token[0] === "'") colorRgba = palette.literal;
    else if (token[0] === '`') colorRgba = palette.name;
    else if (/^\d/.test(token)) colorRgba = palette.number;
    else if (sql) {
      const word = token.toUpperCase();
      if (aggregate.has(word)) colorRgba = palette.call;
      else if (word === 'JOIN' || token === '*') colorRgba = palette.operator;
      else if (token === '(') colorRgba = palette.brackets[depth++ % palette.brackets.length];
      else if (token === ')') colorRgba = depth ? palette.brackets[--depth % palette.brackets.length] : 0xff1212cc;
      else if (words.has(word)) colorRgba = palette.keyword;
    } else if (['null', 'true', 'false'].includes(token)) colorRgba = palette.keyword;
    if (colorRgba !== undefined) parts.push({ start, end, colorRgba });
    if (parts.length >= 512) break;
  }
  return parts;
}
