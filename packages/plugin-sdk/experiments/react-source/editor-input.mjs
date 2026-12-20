// All editor behavior is local to this React component. The host receives
// an ordinary multiline control, buttons and text, never an editor model.
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { extractCurrentSqlStatement } from '../../dist/sqlStatement.js';
import { createSourceElement as el, useSourceVariables } from './runtime.mjs';
import { FindBar } from './editor-input-find.mjs';
import { EditorMinimap, MINIMAP_WIDTH } from './editor-input-minimap.mjs';
import { colorRanges } from './editor-input-colors.mjs';
import { complete, supportsCompletion } from './editor-input-completion.mjs';

const box = {
  display: 'flex', flexDirection: 'column', minWidth: 0, minHeight: 0,
  position: 'relative', width: '100%', overflow: 'hidden',
};

const leading = 20;
const inset = 8;
const field = {
  ...box, height: '100%', background: 'transparent', border: 'none',
  borderRadius: 0, padding: `${inset}px 9px`, resize: 'none', lineHeight: leading + 'px', fontFamily: 'var(--font-mono, monospace)', fontSize: 13,
};

const numbered = { ...field, paddingLeft: 65 };
const gutter = {
  position: 'absolute', left: 0, width: 39, pointerEvents: 'none',
  color: 'hsl(var(--muted-foreground))', fontFamily: field.fontFamily,
  fontSize: field.fontSize, lineHeight: field.lineHeight, textAlign: 'right',
};

function lineCount(text, end = text.length) {
  let count = 1;
  for (let at = text.indexOf('\n'); at >= 0 && at < end; at = text.indexOf('\n', at + 1)) count++;
  return count;
}

function numbers(total, offset, relative, active) {
  // Render a bounded slice even for documents with thousands of blank lines.
  const first = Math.floor(offset / leading) + 1;
  const labels = [];
  for (let n = first; n <= total && n < first + 96; n++) {
    const label = relative && n !== relative ? Math.abs(n - relative) : n;
    labels.push(el('div', {
      key: n, style: {
        height: leading, flexShrink: 0, textAlign: 'right',
        color: n === active ? 'hsl(var(--foreground))' : gutter.color,
      },
    }, String(label)));
  }
  return el('div', { style: { ...gutter, top: inset - (offset % leading) } }, ...labels);
}

const listStyle = {
  ...box, position: 'absolute', top: 28, left: 8, zIndex: 8,
  width: 288, maxHeight: '85%', overflowY: 'auto', padding: 4,
  background: 'hsl(var(--popover))', color: 'hsl(var(--popover-foreground))',
  border: '1px solid hsl(var(--border))', borderRadius: 6,
};

function validRange(event) {
  const { selectionStart: a, selectionEnd: b } = event.nativeEvent;
  const value = event.currentTarget.value;
  if (!Number.isInteger(a) || !Number.isInteger(b) || a < 0 || b < a || b > value.length) return;
  return { selectionStart: a, selectionEnd: b, selectedText: value.slice(a, b) };
}

function claim(e) {
  e.preventDefault();
  e.stopPropagation();
}

export function PluginCodeEditor({
  className, height, style, value = '', language = 'sql', readOnly, placeholder, onChange,
  lineNumbers = 'on', wordWrap = 'off', minimap = false, onSelection, onExecute, onFormat, onShortcut, completionSchema, diagnostics,
}) {
  const locked = Boolean(readOnly || !onChange);
  const showMinimap = Boolean(minimap);
  const canSuggest = !locked && supportsCompletion(language);
  const input = useRef(null);
  const pending = useRef(null);
  const pointing = useRef(false);
  const editSerial = useRef(0);
  const [edit, setEdit] = useState(null);
  // Correlate only an accepted controlled edit. A rejected proposal or an
  // unrelated value (e.g. tab change) must never inherit its undo history.
  if (edit && (locked || edit.value !== value)) setEdit(null);
  function applyEdit(change) {
    if (locked || change.value === value) return;
    editSerial.current = editSerial.current % 0x7fffffff + 1;
    setEdit({ id: editSerial.current, value: change.value });
    onChange(change);
  }
  const [find, setFind] = useState(null);
  const [suggestions, setSuggestions] = useState(null);
  const menu = canSuggest && suggestions?.value === value ? suggestions : null;
  const variables = useSourceVariables();
  const dark = parseFloat(variables?.['--background']?.split(/\s+/)[2]) < 50;
  const decorations = useMemo(() => colorRanges(value, language, dark), [value, language, dark]);
  const [offset, setOffset] = useState(0);
  const [activeLine, setActiveLine] = useState(1);
  const total = useMemo(() => lineCount(value), [value]);
  const numberedLines = lineNumbers !== 'off' && wordWrap === 'off';
  const execute = Boolean(onExecute);
  const format = Boolean(onFormat) && !locked;
  const shortcut = Boolean(onShortcut);
  const open = Boolean(menu);
  const retainedKeys = useMemo(() => {
    const keys = ['mod+f'];
    if (execute) keys.push('mod+enter');
    if (format) keys.push('mod+shift+f', 'alt+shift+f');
    if (shortcut) keys.push('mod+t', 'mod+w');
    if (canSuggest) keys.push('ctrl+space');
    if (open) keys.push('arrowup', 'arrowdown', 'enter', 'tab');
    return keys;
  }, [execute, format, shortcut, canSuggest, open]);

  useLayoutEffect(() => {
    const edit = pending.current;
    pending.current = null;
    if (edit?.value === value) input.current?.setSelectionRange(edit.caret, edit.caret);
    if (!menu && suggestions) setSuggestions(null);
  }, [value, menu, suggestions]);

  function dismiss() {
    pointing.current = false;
    setSuggestions(null);
  }
  function accept(item) {
    if (!menu || locked || menu.caret !== input.current?.selectionEnd) return dismiss();
    const next = value.slice(0, menu.start) + item.insert + value.slice(menu.caret);
    pending.current = { value: next, caret: menu.start + item.insert.length };
    dismiss();
    applyEdit({ value: next });
  }
  function change(event) {
    const next = event.currentTarget.value;
    const range = validRange(event);
    // A paste, IME commit, undo or selection replacement is not a
    // single typed completion trigger. Keep the user's exact value.
    const caret = range?.selectionEnd;
    const trigger = canSuggest && caret > 0 && range.selectionStart === caret
      && next.length === value.length + 1 && /[\w.$]/.test(next[caret - 1]);
    setSuggestions(trigger ? complete(next, caret, completionSchema) : null);
    onChange({ value: next });
  }
  function select(event) {
    const range = validRange(event);
    if (!range) return;
    if (menu && (range.selectionStart !== menu.caret || range.selectionEnd !== menu.caret)) dismiss();
    if (numberedLines || showMinimap) setActiveLine(lineCount(value, range.selectionEnd));
    onSelection?.(range);
  }
  function keyDown(event) {
    if (event.isComposing || event.defaultPrevented) return;
    const mod = event.ctrlKey || event.metaKey;
    const plain = !mod && !event.altKey && !event.shiftKey;
    const key = event.key.toLowerCase();
    const range = validRange(event);
    if (menu && plain && ['arrowdown', 'arrowup', 'enter', 'tab', 'escape'].includes(key)) {
      claim(event);
      if (key === 'escape') return dismiss();
      const length = menu.items.length;
      if (key === 'arrowdown' || key === 'arrowup') {
        const active = (menu.active + (key === 'arrowdown' ? 1 : -1) + length) % length;
        return setSuggestions({ ...menu, active });
      }
      return accept(menu.items[menu.active]);
    }
    const replace = !locked && !event.shiftKey && (
      (event.metaKey && event.altKey && key === 'f') ||
      (event.ctrlKey && !event.altKey && key === 'h')
    );
    if (replace || (mod && !event.altKey && !event.shiftKey && key === 'f')) {
      claim(event);
      dismiss();
      if (!event.repeat) {
        // Keep controls stationary during navigation. Start below a selection
        // in the first visible rows, which the floating bar could otherwise hide.
        const y = (lineCount(value, range?.selectionStart ?? 0) - 1) * leading - offset;
        const below = Boolean(range?.selectedText) && y >= -leading && y < 4 * leading;
        setFind({ range, replace, below, key: event.nativeEvent.eventId });
      }
      return;
    }
    if (find && plain && key === 'escape') {
      claim(event);
      setFind(null);
      return;
    }
    if (canSuggest && event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey && key === ' ') {
      claim(event);
      if (range && !range.selectedText)
        setSuggestions(complete(value, range.selectionEnd, completionSchema));
      return;
    }
    if (mod && !event.altKey && !event.shiftKey && key === 'enter' && onExecute) {
      claim(event);
      dismiss();
      // A missing selection must never cause the whole document to run.
      if (!range || event.repeat || event.currentTarget.value !== value) return;
      const { selectedText, selectionEnd } = range;
      const currentStatement = selectedText.trim() || extractCurrentSqlStatement(value, selectionEnd);
      if (currentStatement) onExecute({ value, selectedText, currentStatement });
      return;
    }
    if (event.shiftKey && (mod !== event.altKey) && key === 'f' && !locked && onFormat) {
      claim(event);
      dismiss();
      if (!event.repeat) onFormat({ value });
      return;
    }
    if (onShortcut && (plain && key === 'escape' ||
        mod && !event.altKey && !event.shiftKey && ['s', 't', 'k', 'w'].includes(key))) {
      claim(event);
      onShortcut({ shortcut: key === 'escape' ? key : 'mod+' + key });
    }
  }
  const marker = diagnostics?.[0];
  const baseFieldStyle = numberedLines ? numbered : field;
  const textareaStyle = showMinimap ? { ...baseFieldStyle, paddingRight: 9 + MINIMAP_WIDTH } : baseFieldStyle;
  const parsedHeight = typeof height === 'number' && Number.isFinite(height)
    ? height
    : typeof height === 'string' && /^\d+(?:\.\d+)?px$/.test(height)
      ? parseFloat(height)
      : undefined;
  function jumpToLine(targetLine, charOffset) {
    setActiveLine(targetLine);
    setOffset(Math.max(0, (targetLine - 1) * leading));
    input.current?.setSelectionRange(charOffset, charOffset);
  }
  // A label around the list returns pointer focus to the text field after
  // accepting a completion, without any imperative host focus API.
  return el('label', {
    className,
    style: { ...box, height: height ?? '100%', ...style },
  }, el('textarea', {
    ref: input, 'data-plugin-edit-request': edit?.id, retainedKeys, decorations, softWrap: wordWrap !== 'off',
    style: textareaStyle, readOnly: locked, value, placeholder,
    onScroll: numberedLines || showMinimap ? (event) => setOffset(Math.max(0, event.currentTarget.scrollTop || 0)) : undefined,
    onChange: locked ? undefined : change,
    onSelect: select, onKeyDown: keyDown,
    onBlur: () => { if (!pointing.current) dismiss(); },
  }),
  numberedLines && numbers(total, offset, lineNumbers === 'relative' ? activeLine : 0, activeLine),
  numberedLines && activeLine <= total && Math.abs((activeLine - 1) * leading - offset) < 2048 && el('div', {
    style: {
      position: 'absolute', top: inset + (activeLine - 1) * leading - offset,
      left: numbered.paddingLeft, right: showMinimap ? MINIMAP_WIDTH : 0, height: leading, pointerEvents: 'none',
      background: 'hsl(var(--foreground) / 0.025)',
    },
  }),
  showMinimap && el(EditorMinimap, {
    value, totalLines: total, scrollTop: offset, leading, activeLine,
    viewportHeight: parsedHeight, dark, variables, onJump: jumpToLine,
  }),
  menu && el('div', {
    style: listStyle,
    onMouseEnter: () => { pointing.current = true; },
    onMouseLeave: () => { pointing.current = false; },
  }, ...menu.items.map((item, index) => el('div', {
    key: item.label,
    onClick: () => accept(item),
    style: {
      display: 'flex', alignItems: 'center', justifyContent: 'space-between',
      height: 24, flexShrink: 0, gap: 8, padding: '0 8px', fontSize: 12,
      cursor: 'pointer', borderRadius: 4, background: menu.active === index ? 'hsl(var(--accent))' : 'transparent',
    },
  }, el('span', {}, item.label), el('span', { style: { color: 'hsl(var(--muted-foreground))' } }, item.detail)))),
  find && el(FindBar, {
    key: find.key, range: find.range, input, value, close: () => setFind(null),
    below: find.below, initiallyExpanded: find.replace, onChange: locked ? undefined : applyEdit, minimap: showMinimap,
  }),
  marker && el('div', {
    title: marker.message,
    style: {
      position: 'absolute', bottom: 3, right: showMinimap ? MINIMAP_WIDTH + 6 : 6, padding: '2px 6px', fontSize: 11,
      maxWidth: '90%', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis',
      background: 'hsl(var(--background))', color: marker.severity === 'error' ? 'hsl(var(--destructive))' : 'hsl(var(--muted-foreground))',
    },
  }, marker.line + ':' + marker.column + ' ' + marker.message));
}
