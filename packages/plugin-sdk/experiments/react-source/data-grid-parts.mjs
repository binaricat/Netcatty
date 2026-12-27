import { createElement as h, useRef, useState } from 'react';
import { Stack, Text, Input, Checkbox, Box } from '../../dist/hostReconciler.js';
import { numeric, preview } from './data-grid-values.mjs';

export const rowHeight = 30, headerHeight = 34, gutterWidth = 64;
const fill = { height: '100%', width: '100%', clip: true };
const mono = { variant: 'mono', tabularNumbers: true, truncate: true };
// eslint-disable-next-line no-control-regex
const hint = value => preview(value, 255).replace(/[\x00-\x1f\x7f]/g, ' ').trim() || undefined;

function Marker({ palette, row, original, total, selected, select, context, top }) {
  const all = row == null;
  const inserted = !all && row >= original;
  const shift = useRef(false);
  const checked = all ? total > 0 && selected.size === total : selected.has(row);
  return h(Stack, {
    direction: 'row', align: 'center', justify: 'between',
    layout: {
      ...(all ? {} : { absolute: true, top, left: 0 }), width: gutterWidth, flexShrink: 0,
      height: all ? headerHeight : rowHeight, px: 8, border: 'right', backgroundRgba: all ? undefined : palette.background,
      borderRgba: all ? palette.border : palette.divider,
    },
    onContextmenu: all ? undefined : (_, event) => context(row, 0, event),
  },
  h(Checkbox, {
    checked, layout: { width: 14, height: 14, tabIndex: 0, tooltip: all ? 'Select all rows' : 'Select row ' + (row + 1) },
    onKeydown: (_, e) => {
      // Native checkboxes commit on Space release. Retain the range
      // modifier only, so one press cannot toggle both here and onChange.
      if (e.key === ' ' && !e.repeat) shift.current = !!e.shiftKey;
    },
    onPointerdown: (_, e) => { shift.current = !!e.shiftKey; },
    onPointercancel: () => { shift.current = false; },
    onFocusout: () => { shift.current = false; },
    onChange: (_, e) => { select(row, shift.current || e.shiftKey); shift.current = false; },
  }),
  h(Text, { ...mono, tone: inserted ? 'success' : 'muted', fontSize: 10 }, all ? '#' : inserted ? '+' : String(row + 1)));
}

function Column({ palette, col, item, left, order, reveal, resize, sort, viewport }) {
  const grip = useRef(null);
  const [overGrip, setOverGrip] = useState(false);
  const release = (_, e) => {
    if (grip.current?.id === e.pointerId) grip.current = null;
  };
  const [hover, setHover] = useState(false);
  const [focused, setFocused] = useState(false);
  const space = useRef(false);
  const fk = col.foreignKey;
  const title = col.name + (col.type ? ' (' + col.type + ')' : '') +
    (fk ? ' -> ' + [fk.schema, fk.table, fk.column].filter(Boolean).join('.') : '');
  const sorted = sort?.column === col.name;
  const sortable = col.sortable !== false;
  const caption = hint(title);
  // Like a button, Enter activates on press, Space on release. A key-up
  // after moving to another column must never sort the newly focused one.
  const keyboard = sortable ? {
    onFocusin: (_, e) => {
      if (!e.focusVisible) return;
      setFocused(true);
      if (left < 0 || left + item.size > viewport.width) reveal(undefined, item.index);
    },
    onFocusout: () => { space.current = false; setFocused(false); },
    onKeydown: (_, e) => {
      if (e.repeat || e.isComposing || e.altKey || e.ctrlKey || e.metaKey) return;
      if (e.key === 'Enter') order(col);
      if (e.key === ' ') space.current = true;
      if (e.key === 'Escape') space.current = false;
    },
    onKeyup: (_, e) => {
      if (e.key !== ' ') return;
      const activate = space.current;
      space.current = false;
      if (activate) order(col);
    },
  } : {};

  return h(Stack, {
    direction: 'row', align: 'center',
    onMouseenter: sortable ? () => setHover(true) : undefined,
    onMouseleave: sortable ? () => setHover(false) : undefined,
    layout: { absolute: true, left, top: 0, width: item.size, height: headerHeight, border: 'right', borderRgba: palette.divider, clip: true },
  },
  h(Stack, {
    direction: 'row', align: 'center', gap: 6,
    layout: { pl: 10, pr: sortable ? 0 : 4, height: '100%', flex: 1, minWidth: 0, clip: true, tooltip: caption,
      ...(sortable ? { tabIndex: 0, role: 'button', ariaLabel: caption } : {}),
      ...(sortable && focused ? { backgroundRgba: palette.selected } : {}),
      cursor: sortable ? 'pointer' : 'default' },
    ...keyboard,
    onClick: sortable ? () => order(col) : undefined,
  },
  col.primaryKey && h(Text, { fontSize: 10, tone: 'warning' }, 'PK'),
  !!fk && h(Text, { fontSize: 10, tone: 'primary' }, 'FK'),
  h(Text, { truncate: true, fontSize: 11, weight: 'medium', tone: sortable && (focused || hover) ? 'primary' : 'default', layout: { minWidth: 0, flexShrink: 1 } }, preview(col.name)),
  !!col.type && h(Text, { ...mono, fontSize: 10, tone: 'muted', layout: { minWidth: 0, flexShrink: 1 } }, preview(col.type))),
  // Sortable headings reserve their icon even before hover. The resize
  // handle occupies the rightmost 6px of the 10px cell padding.
  sortable && h(Stack, { align: 'center', justify: 'center',
    layout: { ml: 4, mr: 4, width: sorted ? 11 : 10, flexShrink: 0 } },
    sorted ? h(Text, { tone: 'primary', fontSize: 11 }, sort.direction === 'asc' ? '↑' : '↓') :
      (hover || focused) && h(Text, { tone: 'muted', fontSize: 10 }, '↕')),
  h(Box, {
    // Only a captured drag needs motion samples. Hover is independent of
    // sorting and applies to the narrow grip even on unsortable columns.
    layout: { width: 6, height: '100%', flexShrink: 0, cursor: 'col-resize', dragOnly: true,
      ...(overGrip ? { backgroundRgba: palette.active, opacity: 0.6 } : {}) },
    onMouseenter: () => setOverGrip(true),
    onMouseleave: () => setOverGrip(false),
    onPointerdown: (_, e) => {
      if (!grip.current && !e.button && Number.isFinite(e.x))
        grip.current = { x: e.x, width: item.size, id: e.pointerId };
    },
    onPointermove: (_, e) => {
      const d = grip.current;
      if (d && d.id === e.pointerId && Number.isFinite(e.x)) resize(col.name, d.width + e.x - d.x);
    },
    onPointerup: release,
    onPointercancel: release,
  }));
}

export function Header(props) {
  const { viewport, cols } = props;
  return h(Stack, {
    direction: 'row',
    // Paint above the scrolling rows, leaving the vertical track exposed.
    // Keep the header first in keyboard order.
    layout: { absolute: true, left: 0, top: 0, height: headerHeight, occlude: true, clip: true,
      width: viewport ? gutterWidth + viewport.width : '100%', backgroundRgba: props.palette.header,
      border: 'bottom', borderRgba: props.palette.border },
  },
  h(Marker, props),
  h(Stack, { layout: { width: viewport?.width ?? 0, minWidth: 0, height: '100%', clip: true } },
    viewport?.columns.items.map(item => {
      const col = cols[item.index];
      return col && h(Column, { ...props, key: col.index + ':' + col.name + ':' + (col.sortable !== false), col, item, left: item.offset - viewport.scrollLeft });
    })));
}

export function Gutter(props) {
  const { viewport, total } = props;
  return h(Stack, { layout: { absolute: true, left: 0, top: headerHeight, width: gutterWidth,
    height: viewport?.height ?? 0, backgroundRgba: props.palette.background, occlude: true, clip: true } },
    viewport?.rows.items.map(item => item.index < total && h(Marker, {
      ...props, key: props.rowKey(item.index), row: item.index, top: item.offset - viewport.scrollTop,
    })));
}

function Editor({ target, col, change, commit, keyDown, palette }) {
  return h(Stack, { direction: 'row', align: 'center', gap: 4, layout: { ...fill, px: 3 } },
    h(Input, {
      value: target.value, fontSize: 12,
      layout: { autoFocus: true, tabIndex: 0, height: 24, flex: 1, minWidth: 0, monospace: true, radiusPx: 4, border: 'all', borderRgba: palette.active, px: 6 },
      onChange: value => change(target, value),
      onKeydown: (_, e) => keyDown(e),
      onFocusout: () => commit(target),
    }),
    col.nullable !== false && h(Stack, {
      layout: { tooltip: 'Set value to NULL', surface: 'muted', radius: 'sm', cursor: 'pointer', px: 4, py: 2 },
      onPointerdown: (_, e) => { if (!e.button) commit(target, true); },
    }, h(Text, { fontSize: 10, tone: 'muted' }, 'NULL')));
}

export function BodyCell(props) {
  const { row, col, target, deleted, palette, active, value, dirty, onFkJump } = props;
  if (target) return h(Editor, props);
  const fk = col.foreignKey;
  const badge = value == null || typeof value === 'boolean';
  const surface = dirty ? 'warning-soft' : active ? 'primary-soft' : 'transparent';
  return h(Stack, {
    direction: 'row', align: 'center', gap: 4, justify: !badge && numeric(col, value) ? 'end' : 'start',
    layout: { ...fill, px: 10, surface, border: active || dirty ? 'all' : 'right',
      borderRgba: active ? palette.active : dirty ? 0xf59e0b80 : palette.rule,
      ...(active ? { borderWidthPx: 2 } : {}), tooltip: hint(value) },
  },
  h(Text, {
    ...mono, strikethrough: deleted, fontSize: badge ? 10 : 12, italic: value == null,
    tone: deleted ? 'danger' : value === true ? 'success' : badge ? 'muted' : 'default',
    layout: { minWidth: 0, flexShrink: 1, ...(badge ? { surface: value === true ? 'success-soft' : 'muted',
      radius: 'sm', px: 6, py: 2 } : {}) },
  }, preview(value)),
  fk && value != null && h(Stack, {
    layout: { ml: 'auto', cursor: 'pointer', flexShrink: 0,
      tooltip: hint('Jump to ' + [fk.schema, fk.table, fk.column].filter(Boolean).join('.') + ' = ' + preview(value)) },
    onClick: () => onFkJump?.({ rowIndex: row, colName: col.name, value, targetTable: fk.table,
      targetColumn: fk.column, ...(fk.schema ? { targetSchema: fk.schema } : {}) }),
  }, h(Text, { tone: 'primary', fontSize: 11 }, '↗')));
}
