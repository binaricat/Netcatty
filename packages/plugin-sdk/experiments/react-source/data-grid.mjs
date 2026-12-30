// A source component, not a distinct host node. All data, edits, sorting
// decisions and clipboard permissions stay with the caller.
import { createElement as h, useContext, useState, useRef, useMemo, useLayoutEffect } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';
import { createSourceElement as el, useSourceVariables } from './runtime.mjs';
import { FirstLayout } from './first-layout.mjs';
import { rgba } from './layout.mjs';
import { VirtualWindow } from './virtual-window.mjs';
import { cell, copied, display, rowIdentity, shortcut, visibleColumns, width } from './data-grid-values.mjs';
import { BodyCell, Header, Gutter, gutterWidth, rowHeight, headerHeight } from './data-grid-parts.mjs';

const empty = [];
const consumed = { cancelBubble: true };
const directions = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };
const frame = {
  // VirtualWindow reveals focused columns. A second scroll offset on
  // this frame would move the sticky gutter and the scrollbar with it.
  display: 'flex', flexDirection: 'column', overflow: 'clip', width: '100%', height: '100%',
  minWidth: 0, minHeight: 0, background: 'hsl(var(--background))',
};

export function PluginDataGrid({ rows = empty, columns = empty, ...options }) {
  const props = { ...options, rows };
  const view = useContext(FirstLayout);
  const { className, style, hiddenColumns, deletedRowIndices, selectedRowIndices,
    insertedRows = empty, editable, loading, emptyMessage = 'No rows returned', sort } = options;
  const total = rows.length + insertedRows.length;
  const cols = useMemo(() => visibleColumns(columns, hiddenColumns), [columns, hiddenColumns]);
  const deleted = useMemo(() => new Set(deletedRowIndices), [deletedRowIndices]);
  const selected = useMemo(() => new Set(selectedRowIndices?.filter(i => Number.isInteger(i) && i >= 0 && i < total)),
    [selectedRowIndices, total]);
  const [custom, setCustom] = useState(new Map());
  const widths = useMemo(() => cols.map(col => custom.get(col.name) ?? width(col.width)), [cols, custom]);
  const [viewport, setViewport] = useState(null);
  const [activeCell, setActive] = useState(null);
  const [editor, setEditor] = useState(null);
  const draft = useRef(null);
  const lastRow = useRef(null);
  const lastSort = useRef(null);
  const [jump, setJump] = useState();
  const [returnFocus, setReturnFocus] = useState(false);
  // Events address a mounted cell by node ID, but callbacks and drafts
  // address the current array by index. Invalidate both when a slot changes
  // identity. Only inspect mounted or active rows, even for very large grids.
  const field = options.rowKeyField;
  const identity = useMemo(() => rowIdentity(columns, field), [columns, field]);
  function rowKey(index) {
    if (!identity) return index;
    const inserted = index >= rows.length;
    const row = inserted ? insertedRows[index - rows.length] : rows[index];
    return (inserted ? 'insert:' : 'row:') + index + ':' + identity(row);
  }
  const position = (row, column) => ({ row, column, name: cols[column].name, key: rowKey(row) });
  const validRow = target => target && target.row < total && target.key === rowKey(target.row);
  const valid = target => validRow(target) && cols[target.column]?.name === target.name;
  const active = valid(activeCell) ? activeCell : null;
  const canEdit = row => editable && row >= 0 && row < total && !deleted.has(row);
  const editing = valid(editor) && canEdit(editor.row) ? editor : null;
  useLayoutEffect(() => {
    if (activeCell && !active) setActive(null);
    if (editor && !editing) cancel();
    if (!validRow(lastRow.current)) lastRow.current = null;
  });
  useLayoutEffect(() => {
    // Drop width overrides for columns removed from a changing result set.
    if (!custom.size) return;
    const names = new Set(columns.map(col => col.name));
    const current = new Map([...custom].filter(([name]) => names.has(name)));
    if (current.size !== custom.size) setCustom(current);
  }, [columns, custom]);

  function reveal(row, column) {
    setJump(prev => ({ row, column, request: ((prev?.request ?? 0) % 2147483647) + 1 }));
  }
  function cancel() {
    draft.current = null;
    setEditor(null);
  }
  function commit(target, asNull = false) {
    if (!target || target !== draft.current || !valid(target) || !canEdit(target.row)) return;
    if (asNull && cols[target.column].nullable === false) return;
    cancel();
    props.onCellEdit?.({ rowIndex: target.row, colName: target.name,
      value: asNull ? null : target.value, isNull: asNull });
  }
  function begin(row, column) {
    const col = cols[column];
    if (!canEdit(row) || !col) return;
    const { value } = cell(props, row, col);
    const target = position(row, column);
    setReturnFocus(false);
    setActive(target);
    const next = { ...target, value: value == null ? '' : display(value) };
    draft.current = next;
    setEditor(next);
    reveal(row, column);
  }
  function change(target, value) {
    if (!target || draft.current !== target) return;
    const next = { ...target, value };
    draft.current = next;
    setEditor(next);
  }
  function choose(row, column, twice = false) {
    if (editing && editing.row === row && editing.column === column) return;
    commit(editing);
    const col = cols[column];
    if (twice && canEdit(row)) return begin(row, column);
    const detail = { rowIndex: row, colName: col.name, value: cell(props, row, col).value };
    if (twice) return props.onCellDoubleClick?.(detail);
    setActive(position(row, column));
    props.onCellSelect?.(detail);
  }
  function context(row, column, e) {
    props.onCellContextMenu?.({ rowIndex: row, colName: cols[column].name,
      x: Math.round(e.x ?? 0), y: Math.round(e.y ?? 0) });
  }
  function select(row, shift) {
    if (!total || !props.onRowSelect) return;
    if (row == null) {
      props.onRowSelect({ selectedRowIndices: selected.size === total ? [] : Array.from({ length: total }, (_, i) => i) });
      return;
    }
    const next = new Set(selected);
    const anchor = lastRow.current?.row;
    if (shift && anchor != null && anchor < total) {
      for (let i = Math.min(anchor, row); i <= Math.max(anchor, row); i++) next.add(i);
    } else if (next.has(row)) next.delete(row);
    else next.add(row);
    lastRow.current = { row, key: rowKey(row) };
    props.onRowSelect({ selectedRowIndices: [...next].sort((a, b) => a - b) });
  }
  function order(col) {
    if (col.sortable === false) return;
    const now = performance.now();
    if (lastSort.current != null && now >= lastSort.current && now - lastSort.current < 500) return;
    lastSort.current = now;
    const direction = sort?.column === col.name && sort.direction === 'asc' ? 'desc' : 'asc';
    props.onSortChange?.({ column: col.name, direction });
  }
  function resize(name, size) {
    const next = width(size);
    setCustom(prev => prev.get(name) === next ? prev : new Map(prev).set(name, next));
  }
  function keyDown(e) {
    const action = shortcut(e, editing);
    if (action) {
      if (!props.onShortcut) return;
      props.onShortcut({ shortcut: action });
      return consumed;
    }
    const { key } = e;
    if (editing) {
      if (key === 'Escape') { cancel(); setReturnFocus(true); }
      if (key === 'Enter' || key === 'Tab') {
        commit(editing);
        const next = editing.column + (e.shiftKey ? -1 : 1);
        if (key === 'Tab' && cols[next]) begin(editing.row, next);
        else setReturnFocus(true);
      }
      return consumed;
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && key?.toLowerCase() === 'c') {
      const detail = copied(props, cols, selected, active, props.onCellCopy ? Infinity : 65536);
      if (!detail) return;
      // An author handler owns the copy, including formatting or redaction.
      // Never retry a denied write or issue a second clipboard request.
      if (props.onCellCopy) props.onCellCopy(detail);
      else void view?.events.writeText(detail.text).catch(() => {});
      return consumed;
    }
    if (!active) return;
    const { row, column } = active;
    if (Object.hasOwn(directions, key)) {
      const [dr, dc] = directions[key];
      const r = row + dr, c = column + dc;
      if (r < 0 || r >= total || !cols[c]) return;
      setActive(position(r, c));
      reveal(r, c);
    } else if (key === 'Enter' || key?.toLowerCase() === 'f2') begin(row, column);
    else if (['Delete', 'Backspace', 'delete', 'backspace'].includes(key) && canEdit(row) && cols[column].nullable !== false) {
      props.onCellEdit?.({ rowIndex: row, colName: active.name, value: null, isNull: true });
    }
  }

  const variables = useSourceVariables();
  const palette = useMemo(() => {
    const token = (name, alpha = 1) => rgba('hsl(' + variables?.['--' + name] + ' / ' + alpha + ')');
    const background = token('background');
    // The isolated Electron widget uses the platform's light/dark scroll
    // tracks, independent of the accent color.
    const dark = ((background >>> 24) * 299 + (background >>> 16 & 255) * 587 +
      (background >>> 8 & 255) * 114) < 128000;
    return {
      track: dark ? 0x2b2b2bff : 0xfafafaff,
      thumb: dark ? 0x6b6b6bff : 0xc1c1c1ff,
      hoverThumb: dark ? 0x939393ff : 0x898989ff,
      background, header: token('muted'), zebra: token('muted', 0.2), active: token('primary'),
      selected: token('primary', 0.1), removed: token('destructive', 0.1),
      rule: token('border', 0.5), border: token('border'), divider: token('border', 0.7),
    };
  }, [variables]);
  const rowLayout = row => ({
    minWidth: '100%', border: 'bottom', borderRgba: palette.rule,
    backgroundRgba: deleted.has(row) ? palette.removed : row >= rows.length ? 0x10b9811a :
      selected.has(row) ? palette.selected : row % 2 ? palette.zebra : undefined,
  });
  const shared = { palette, viewport, cols, rowKey, total, selected, select, sort, order, reveal, resize, context, original: rows.length };
  const renderCell = (row, column) => {
    const col = cols[column];
    const target = editing?.row === row && editing.column === column ? editing : null;
    return h(BodyCell, {
      palette, col, row, ...cell(props, row, col), target, change, commit, keyDown,
      active: active?.row === row && active.column === column,
      deleted: deleted.has(row),
      onFkJump: props.onFkJump,
    });
  };
  return el('div', { className, 'data-plugin-widget': 'data-grid', style: { ...frame, ...style } },
    !!cols.length && h(Header, shared),
    !!cols.length && h(Stack, { direction: 'row', layout: { flex: 1, minHeight: 0, clip: true } },
      h(VirtualWindow, {
        stickyWidth: gutterWidth, stickyHeight: headerHeight, rowCount: total, rowHeight, columnWidths: widths, renderCell, rowLayout, rowKey,
        scrollbarWidth: 15, scrollbarTrackRgba: palette.track,
        scrollbarThumbRgba: palette.thumb, scrollbarThumbHoverRgba: palette.hoverThumb,
        layout: { flex: 1, minWidth: 0, autoFocus: returnFocus }, onWindowChange: setViewport, scrollTo: jump,
        onKeyDown: keyDown,
        onCellClick: (r, c) => choose(r, c), onCellDoubleClick: (r, c) => choose(r, c, true),
        onCellContextMenu: context,
      }),
      h(Gutter, shared)),
    (!cols.length || !total) && h(Text, { tone: 'muted', textAlign: 'center', fontSize: 12,
      layout: { absolute: true, top: headerHeight + 32, left: 0, right: 0 } }, emptyMessage),
    loading && h(Text, { tone: 'muted', fontSize: 11,
      layout: { absolute: true, top: 4, right: 8, surface: 'background', border: 'all', radius: 'sm', px: 8, py: 2 } }, 'Loading...'));
}
