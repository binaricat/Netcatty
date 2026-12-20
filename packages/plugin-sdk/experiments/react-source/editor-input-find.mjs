// Literal search over the controlled document. The positions use the same
// UTF-16 units as selectionStart and never leave this mounted component.
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createSourceElement as el, useSourceLocale } from './runtime.mjs';
import { boundary, preserveCase } from './editor-input-case.mjs';

const limit = 512;
const toolbar = {
  display: 'flex', position: 'absolute', zIndex: 9, right: 6,
  flexDirection: 'column', width: 338, maxWidth: '96%', padding: 4, gap: 3,
  color: 'hsl(var(--popover-foreground))', background: 'hsl(var(--popover))',
  border: '1px solid hsl(var(--border))', borderRadius: 6, fontSize: 12,
};
const above = { ...toolbar, top: 4 };
const belowSelection = { ...toolbar, bottom: 4 };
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

export function FindBar({ value, input, range, close, below, initiallyExpanded, onChange }) {
  const zh = useSourceLocale()?.startsWith('zh');
  const seed = range?.selectedText;
  const [query, setQuery] = useState(seed && seed.length <= limit && !/[\r\n]/.test(seed) ? seed : '');
  const [anchor, setAnchor] = useState(range?.selectionStart ?? 0);
  const [expanded, setExpanded] = useState(Boolean(initiallyExpanded));
  const [replacement, setReplacement] = useState('');
  const [tooLong, setTooLong] = useState(false);
  const [matchCase, setMatchCase] = useState(false);
  const [wholeWord, setWholeWord] = useState(false);
  const [preserve, setPreserve] = useState(false);
  const pending = useRef(null);
  const selected = useRef(null);
  const hits = useMemo(() => findOffsets(value, query, matchCase, wholeWord), [value, query, matchCase, wholeWord]);
  const index = useMemo(() => firstAtOrAfter(hits, anchor), [hits, anchor]);
  const count = hits.length;
  const label = zh ? '查找' : 'Find';
  function select(at) {
    if (count) {
      selected.current = hits[at];
      input.current?.setSelectionRange(hits[at], hits[at] + query.length);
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
  useLayoutEffect(() => { select(index); }, [query, matchCase, wholeWord]);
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
    if (!expanded || !onChange || !count || input.current?.value !== value) return;
    const next = replaceHits(value, hits, query.length, replacement, index, all, preserve);
    setTooLong(next === null);
    if (next === null) return;
    if (next === value) return all ? undefined : move(1);
    const start = hits[all ? 0 : index];
    const first = preserve ? preserveCase(value.slice(start, start + query.length), replacement) : replacement;
    pending.current = { value: next, query, all, caret: start + first.length };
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
        key === 'p' && expanded && onChange ? setPreserve : null;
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
  return el('div', { role: 'dialog', 'aria-modal': false, style: below ? belowSelection : above, onKeyDown: keyDown },
    el('div', { style: row },
      el('input', {
        autoFocus: !focusReplacement, type: 'text', value: query, maxLength: limit, style: field, placeholder: label,
        onChange(event) {
          if (event.isComposing) return;
          setQuery(event.currentTarget.value);
          setTooLong(false);
          setAnchor(range?.selectionStart ?? 0);
        },
      }),
      option(zh ? '区分大小写' : 'Match case', 'Aa', matchCase, setMatchCase),
      option(zh ? '全字匹配' : 'Match whole word', '|ab|', wholeWord, setWholeWord),
      el('span', { style: { flexShrink: 0, padding: '0 4px', color: query && !count ?
        'hsl(var(--destructive))' : 'hsl(var(--muted-foreground))' } }, (count ? index + 1 : 0) + ' / ' + count),
      action(zh ? '上一个匹配项' : 'Previous match', '↑', () => move(-1), !count),
      action(zh ? '下一个匹配项' : 'Next match', '↓', () => move(1), !count),
      onChange && action(zh ? '切换替换' : 'Toggle replace', expanded ? '⌃' : '⌄', () => setExpanded(!expanded)),
      action(zh ? '关闭查找' : 'Close find', '×', close),
    ),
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
      action(zh ? '替换当前项' : 'Replace one', '↵', () => replace(false), !count),
      action(zh ? '全部替换' : 'Replace all', '⇉', () => replace(true), !count),
    ),
    expanded && onChange && tooLong && el('span', { style: { color: 'hsl(var(--destructive))' } },
      zh ? '替换后文本过长，未修改' : 'Replacement too long. Text unchanged.'),
  );
}
