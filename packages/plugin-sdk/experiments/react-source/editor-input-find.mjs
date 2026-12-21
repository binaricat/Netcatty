// Literal and bounded regular-expression search over the controlled document.
// Positions use the same UTF-16 units as selectionStart and never leave this mounted component.
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createSourceElement as el, useSourceLocale } from './runtime.mjs';
import { boundary, preserveCase } from './editor-input-case.mjs';

const limit = 512;
const docLimit = 131072;
const regexTimeBudgetMs = 150;
const toolbar = {
  display: 'flex', position: 'absolute', zIndex: 9, right: 6,
  flexDirection: 'column', width: 364, maxWidth: '96%', padding: 4, gap: 3,
  color: 'hsl(var(--popover-foreground))', background: 'hsl(var(--popover))',
  border: '1px solid hsl(var(--border))', borderRadius: 6, fontSize: 12,
};
const row = { display: 'flex', width: '100%', gap: 3, alignItems: 'center' };
const button = {
  flexShrink: 0, width: 24, height: 24, padding: 0, border: 'none',
  background: 'transparent', color: 'inherit', fontSize: 15, cursor: 'pointer',
};
const field = {
  minWidth: 0, flex: 1, height: 26, border: '1px solid hsl(var(--input))',
  color: 'hsl(var(--foreground))', background: 'hsl(var(--background))',
  fontSize: 13, padding: '2px 6px', borderRadius: 4,
};

function fold(text) {
  // Full lowercase expands U+0130 into two units. A simple, length-preserving
  // fold keeps subsequent matches aligned with the original caret positions.
  return text.replace(/\u0130/g, 'i').toLowerCase().replace(/\u03c2/g, '\u03c3');
}

export function findOffsets(text, query, matchCase = false, wholeWord = false) {
  if (!query || query.length > limit || text.length > 131072 || query.length > text.length)
    return new Uint32Array(0);
  // Linear even for repeated partial prefixes. Neither regexes nor an object
  // per match are needed (512 KiB maximum for a full one-character match).
  const body = matchCase ? text : fold(text);
  const term = matchCase ? query : fold(query);
  const prefix = new Uint16Array(term.length);
  const capacity = Math.floor(body.length / term.length);
  // A sparse one-letter search must not retain a document-sized buffer.
  let hits = new Uint32Array(Math.min(32, capacity));
  for (let i = 1, j = 0; i < term.length; ++i) {
    while (j && term[i] !== term[j]) j = prefix[j - 1];
    if (term[i] === term[j]) ++j;
    prefix[i] = j;
  }
  let count = 0;
  for (let i = 0, j = 0; i < body.length; ++i) {
    while (j && body[i] !== term[j]) j = prefix[j - 1];
    if (body[i] === term[j]) ++j;
    if (j === term.length) {
      const start = i + 1 - j;
      if (!wholeWord || (boundary(text, start) && boundary(text, i + 1))) {
        if (count === hits.length) {
          const next = new Uint32Array(Math.min(capacity, count * 2));
          next.set(hits);
          hits = next;
        }
        hits[count++] = start;
      }
      j = 0;
    }
  }
  return hits.subarray(0, count);
}

function claim(event) {
  event.preventDefault();
  event.stopPropagation();
}

function firstAtOrAfter(hits, anchor) {
  let left = 0, right = hits.length;
  while (left < right) {
    const mid = (left + right) >>> 1;
    if (hits[mid] < anchor) left = mid + 1;
    else right = mid;
  }
  return left < hits.length ? left : 0;
}

// Bound replacement output even for expanding case conversions (ß -> SS).
// Collect in chunks so a dense search cannot pin a string per occurrence.
export function replaceHits(text, hits, length, replacement, index, all, preserve = false) {
  if (index < 0 || index >= hits.length) return null;
  let size = text.length - length * (all ? hits.length : 1);
  if (!preserve && size + replacement.length * (all ? hits.length : 1) > 131072) return null;
  const chunks = [], parts = [];
  let end = 0;
  for (let i = all ? 0 : index; i < (all ? hits.length : index + 1); i++) {
    const pos = hits[i];
    const inserted = preserve ? preserveCase(text.slice(pos, pos + length), replacement) : replacement;
    size += inserted.length;
    if (size > 131072) return null;
    if (pos > end) parts.push(text.slice(end, pos));
    if (inserted) parts.push(inserted);
    end = pos + length;
    if (parts.length >= 256) {
      chunks.push(parts.join(''));
      parts.length = 0;
    }
  }
  chunks.push(parts.join(''), text.slice(end));
  return chunks.join('');
}

function readQuantifier(pattern, index) {
  const ch = pattern[index];
  if (ch === '*' || ch === '+') {
    const next = pattern[index + 1] === '?' ? index + 2 : index + 1;
    return { unbounded: true, repeating: true, next };
  }
  if (ch === '{') {
    const match = /^\{(\d+)(?:,(\d*))?\}/.exec(pattern.slice(index));
    if (match) {
      const min = Number(match[1]);
      const hasComma = match[0].includes(',');
      const max = hasComma ? (match[2] === '' ? Infinity : Number(match[2])) : min;
      const end = index + match[0].length;
      const next = pattern[end] === '?' ? end + 1 : end;
      return { unbounded: max > 16, repeating: max > 1, next };
    }
  }
  return null;
}

// Reject catastrophic nested quantifiers (such as (a+)+ or ([a-z]+){2,}) before
// executing RegExp so a pathological pattern cannot stall the plugin worker.
export function hasUnsafeBacktracking(pattern) {
  const stack = [{ hasUnbounded: false }];
  let inClass = false;
  for (let i = 0; i < pattern.length; i++) {
    const ch = pattern[i];
    if (ch === '\\') {
      i++;
      continue;
    }
    if (inClass) {
      if (ch === ']') inClass = false;
      continue;
    }
    if (ch === '[') {
      inClass = true;
      continue;
    }
    if (ch === '(') {
      stack.push({ hasUnbounded: false });
      continue;
    }
    if (ch === ')') {
      if (stack.length > 1) {
        const group = stack.pop();
        const quant = readQuantifier(pattern, i + 1);
        if (quant) {
          if (group.hasUnbounded && quant.repeating) return true;
          if (quant.unbounded) stack[stack.length - 1].hasUnbounded = true;
          i = quant.next - 1;
        }
        if (group.hasUnbounded) stack[stack.length - 1].hasUnbounded = true;
      }
      continue;
    }
    const quant = readQuantifier(pattern, i);
    if (quant) {
      if (quant.unbounded) stack[stack.length - 1].hasUnbounded = true;
      i = quant.next - 1;
    }
  }
  return false;
}

export function findMatches(text, query, { matchCase = false, wholeWord = false, regex = false } = {}) {
  if (!regex) {
    const starts = findOffsets(text, query, matchCase, wholeWord);
    return { starts, ends: null, length: query.length, regex: null, error: null };
  }
  const empty = new Uint32Array(0);
  if (!query || query.length > limit || text.length > docLimit) {
    return { starts: empty, ends: empty, length: 0, regex: null, error: null };
  }
  if (hasUnsafeBacktracking(query)) {
    return { starts: empty, ends: empty, length: 0, regex: null, error: 'unsafe-regex' };
  }
  let re;
  try {
    re = new RegExp(query, 'gm' + (matchCase ? '' : 'i'));
  } catch (err) {
    return { starts: empty, ends: empty, length: 0, regex: null, error: err?.message || 'Invalid regular expression' };
  }
  let starts = new Uint32Array(32);
  let ends = new Uint32Array(32);
  let count = 0;
  const maxIterations = text.length + 1;
  const deadline = Date.now() + regexTimeBudgetMs;
  for (let iter = 0; iter < maxIterations; iter++) {
    if ((iter & 63) === 63 && Date.now() > deadline) {
      return { starts: empty, ends: empty, length: 0, regex: null, error: 'regex-timeout' };
    }
    const match = re.exec(text);
    if (!match) break;
    const start = match.index;
    const end = start + match[0].length;
    if (!wholeWord || (boundary(text, start) && boundary(text, end))) {
      if (count === starts.length) {
        const nextSize = Math.min(docLimit + 1, count * 2);
        const nextStarts = new Uint32Array(nextSize);
        const nextEnds = new Uint32Array(nextSize);
        nextStarts.set(starts);
        nextEnds.set(ends);
        starts = nextStarts;
        ends = nextEnds;
      }
      starts[count] = start;
      ends[count] = end;
      count++;
      if (count > docLimit) break;
    }
    if (match[0].length === 0) {
      if (re.lastIndex >= text.length) break;
      const cp = text.codePointAt(re.lastIndex);
      re.lastIndex += cp !== undefined && cp > 0xffff ? 2 : 1;
    }
  }
  re.lastIndex = 0;
  return { starts: starts.subarray(0, count), ends: ends.subarray(0, count), length: 0, regex: re, error: null };
}

export function expandRegexReplacement(template, match, text) {
  let out = '';
  const maxGroup = match.length - 1;
  for (let i = 0; i < template.length; i++) {
    const ch = template[i];
    if (ch === '\\' && i + 1 < template.length) {
      const next = template[i + 1];
      if (next === 'n') { out += '\n'; i++; continue; }
      if (next === 't') { out += '\t'; i++; continue; }
      if (next === 'r') { out += '\r'; i++; continue; }
      if (next === '\\') { out += '\\'; i++; continue; }
    }
    if (ch === '$' && i + 1 < template.length) {
      const next = template[i + 1];
      if (next === '$') { out += '$'; i++; continue; }
      if (next === '&' || next === '0') { out += match[0]; i++; continue; }
      if (next === '`') { out += text.slice(0, match.index); i++; continue; }
      if (next === "'") { out += text.slice(match.index + match[0].length); i++; continue; }
      if (next === '<' && match.groups) {
        const close = template.indexOf('>', i + 2);
        if (close > i + 2) {
          const name = template.slice(i + 2, close);
          if (Object.hasOwn(match.groups, name)) out += match.groups[name] ?? '';
          i = close;
          continue;
        }
      }
      if (next >= '1' && next <= '9') {
        const two = i + 2 < template.length && template[i + 2] >= '0' && template[i + 2] <= '9'
          ? Number(template.slice(i + 1, i + 3))
          : 0;
        if (two > 0 && two <= maxGroup) {
          out += match[two] ?? '';
          i += 2;
          continue;
        }
        const one = Number(next);
        if (one <= maxGroup) {
          out += match[one] ?? '';
          i++;
          continue;
        }
      }
    }
    out += ch;
  }
  return out;
}

export function replaceRegexHits(text, starts, ends, re, replacement, index, all, preserve = false) {
  if (!re || index < 0 || index >= starts.length) return null;
  let size = text.length;
  const chunks = [], parts = [];
  let cursor = 0;
  let firstLength = 0;
  const from = all ? 0 : index;
  const to = all ? starts.length : index + 1;
  for (let i = from; i < to; i++) {
    const pos = starts[i];
    const matchEnd = ends[i];
    re.lastIndex = pos;
    const match = re.exec(text);
    if (!match || match.index !== pos || pos + match[0].length !== matchEnd) return null;
    const expanded = expandRegexReplacement(replacement, match, text);
    const inserted = preserve ? preserveCase(match[0], expanded) : expanded;
    if (i === from) firstLength = inserted.length;
    size += inserted.length - (matchEnd - pos);
    if (size > docLimit) return null;
    if (pos > cursor) parts.push(text.slice(cursor, pos));
    if (inserted) parts.push(inserted);
    cursor = matchEnd;
    if (parts.length >= 256) {
      chunks.push(parts.join(''));
      parts.length = 0;
    }
  }
  re.lastIndex = 0;
  chunks.push(parts.join(''), text.slice(cursor));
  return { value: chunks.join(''), firstLength };
}

export function FindBar({ value, input, range, close, below, initiallyExpanded, onChange, minimap = false }) {
  const zh = useSourceLocale()?.startsWith('zh');
  const seed = range?.selectedText;
  const [query, setQuery] = useState(seed && seed.length <= limit && !/[\r\n]/.test(seed) ? seed : '');
  const [anchor, setAnchor] = useState(range?.selectionStart ?? 0);
  const [expanded, setExpanded] = useState(Boolean(initiallyExpanded));
  const [replacement, setReplacement] = useState('');
  const [tooLong, setTooLong] = useState(false);
  const [matchCase, setMatchCase] = useState(false);
  const [wholeWord, setWholeWord] = useState(false);
  const [regex, setRegex] = useState(false);
  const [preserve, setPreserve] = useState(false);
  const pending = useRef(null);
  const selected = useRef(null);
  const search = useMemo(
    () => findMatches(value, query, { matchCase, wholeWord, regex }),
    [value, query, matchCase, wholeWord, regex],
  );
  const hits = search.starts;
  const index = useMemo(() => firstAtOrAfter(hits, anchor), [hits, anchor]);
  const count = hits.length;
  const label = zh ? '查找' : 'Find';
  function endOf(at) {
    return search.ends ? search.ends[at] : hits[at] + search.length;
  }
  function select(at) {
    if (count) {
      selected.current = hits[at];
      input.current?.setSelectionRange(hits[at], endOf(at));
    } else if (selected.current !== null) {
      // Remove a stale match without resetting the editor's original caret
      // when opening an empty search.
      const start = Math.min(selected.current, value.length);
      input.current?.setSelectionRange(start, start);
      selected.current = null;
    }
  }
  // External edits only refresh the count. Move the selection after a
  // replacement only if the author accepted exactly the requested value.
  useLayoutEffect(() => { select(index); }, [query, matchCase, wholeWord, regex]);
  useLayoutEffect(() => {
    const edit = pending.current;
    pending.current = null;
    if (edit?.value !== value || edit.query !== query) return;
    setAnchor(edit.caret);
    if (count && !edit.all) select(firstAtOrAfter(hits, edit.caret));
    else {
      selected.current = null;
      input.current?.setSelectionRange(edit.caret, edit.caret);
    }
  });
  function move(step) {
    if (!count) return;
    const next = (index + count + step) % count;
    setAnchor(hits[next]);
    select(next);
  }
  function replace(all) {
    if (!expanded || !onChange || !count || search.error || input.current?.value !== value) return;
    let next;
    let firstLength;
    if (regex) {
      const applied = replaceRegexHits(value, hits, search.ends, search.regex, replacement, index, all, preserve);
      next = applied ? applied.value : null;
      firstLength = applied ? applied.firstLength : 0;
    } else {
      next = replaceHits(value, hits, query.length, replacement, index, all, preserve);
      const start = hits[all ? 0 : index];
      const first = preserve ? preserveCase(value.slice(start, start + query.length), replacement) : replacement;
      firstLength = first.length;
    }
    setTooLong(next === null);
    if (next === null) return;
    if (next === value) return all ? undefined : move(1);
    const start = hits[all ? 0 : index];
    pending.current = { value: next, query, all, caret: start + firstLength };
    onChange({ value: next });
  }
  function toggle(set) {
    set(on => !on);
    setTooLong(false);
  }
  function keyDown(event) {
    if (event.defaultPrevented || event.isComposing) return;
    if (event.altKey && !event.ctrlKey && !event.shiftKey) {
      const key = event.key.toLowerCase();
      const set = key === 'c' ? setMatchCase : key === 'w' ? setWholeWord :
        key === 'r' ? setRegex : key === 'p' && expanded && onChange ? setPreserve : null;
      if (set) {
        claim(event);
        if (!event.repeat) toggle(set);
        return;
      }
    }
    if (expanded && onChange && (event.metaKey || event.ctrlKey) &&
        ((event.altKey && event.key === 'Enter') || (event.shiftKey && event.key === '1'))) {
      claim(event);
      if (!event.repeat) replace(event.key === 'Enter');
      return;
    }
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    if (event.key === 'Escape' && !event.shiftKey) {
      claim(event);
      close();
    } else if (event.key === 'Enter' && event.target.tagName === 'INPUT') {
      claim(event);
      move(event.shiftKey ? -1 : 1);
    }
  }
  function replacementKey(event) {
    if (event.defaultPrevented || event.isComposing || event.key !== 'Enter' ||
        event.shiftKey || event.altKey || event.ctrlKey) return;
    claim(event);
    if (!event.repeat) replace(event.metaKey);
  }
  const action = (title, icon, onClick, disabled = false) =>
    el('button', { type: 'button', title, style: button, onClick, disabled }, icon);
  const option = (title, icon, pressed, set) => el('button', {
    type: 'button', title, 'aria-pressed': pressed, onClick: () => toggle(set),
    style: { ...button, borderRadius: 4, fontSize: 12, fontWeight: 600,
      ...(pressed && { background: 'hsl(var(--primary))', color: 'hsl(var(--primary-foreground))' }) },
  }, icon);
  const focusReplacement = expanded && initiallyExpanded && Boolean(seed) && Boolean(onChange);
  const errorText = search.error === 'unsafe-regex'
    ? (zh ? '正则表达式存在嵌套量词风险' : 'Regular expression has unsafe nested quantifiers.')
    : search.error === 'regex-timeout'
      ? (zh ? '正则表达式匹配超时' : 'Regular expression timed out.')
      : search.error
        ? (zh ? '无效的正则表达式' : 'Invalid regular expression')
        : null;
  const barStyle = { ...toolbar, right: minimap ? 66 : 6, ...(below ? { bottom: 4 } : { top: 4 }) };
  return el('div', { role: 'dialog', 'aria-modal': false, style: barStyle, onKeyDown: keyDown },
    el('div', { style: row },
      el('input', {
        autoFocus: !focusReplacement, type: 'text', value: query, maxLength: limit,
        style: errorText ? { ...field, border: '1px solid hsl(var(--destructive))' } : field,
        placeholder: label,
        onChange(event) {
          if (event.isComposing) return;
          setQuery(event.currentTarget.value);
          setTooLong(false);
          setAnchor(range?.selectionStart ?? 0);
        },
      }),
      option(zh ? '区分大小写' : 'Match case', 'Aa', matchCase, setMatchCase),
      option(zh ? '全字匹配' : 'Match whole word', '|ab|', wholeWord, setWholeWord),
      option(zh ? '使用正则表达式' : 'Use regular expression', '.*', regex, setRegex),
      el('span', { style: { flexShrink: 0, padding: '0 4px', color: query && (!count || errorText) ?
        'hsl(var(--destructive))' : 'hsl(var(--muted-foreground))' } }, (count ? index + 1 : 0) + ' / ' + count),
      action(zh ? '上一个匹配项' : 'Previous match', '↑', () => move(-1), !count || Boolean(errorText)),
      action(zh ? '下一个匹配项' : 'Next match', '↓', () => move(1), !count || Boolean(errorText)),
      onChange && action(zh ? '切换替换' : 'Toggle replace', expanded ? '⌃' : '⌄', () => setExpanded(!expanded)),
      action(zh ? '关闭查找' : 'Close find', '×', close),
    ),
    errorText && el('span', { role: 'status', style: { color: 'hsl(var(--destructive))', fontSize: 11 } }, errorText),
    expanded && onChange && el('div', { style: row },
      el('input', {
        autoFocus: focusReplacement, type: 'text', value: replacement, maxLength: limit,
        style: field, placeholder: zh ? '替换' : 'Replace', onKeyDown: replacementKey,
        onChange(event) {
          if (event.isComposing) return;
          setReplacement(event.currentTarget.value);
          setTooLong(false);
        },
      }),
      option(zh ? '保留大小写' : 'Preserve case', 'AB', preserve, setPreserve),
      action(zh ? '替换当前项' : 'Replace one', '↵', () => replace(false), !count || Boolean(errorText)),
      action(zh ? '全部替换' : 'Replace all', '⇉', () => replace(true), !count || Boolean(errorText)),
    ),
    expanded && onChange && tooLong && el('span', { style: { color: 'hsl(var(--destructive))' } },
      zh ? '替换后文本过长，未修改' : 'Replacement too long. Text unchanged.'),
  );
}
