// Plan direct JSX rows before React visits their cells. Preserve the source
// elements (including handlers, refs, keys and CSS ancestry); no host widget,
// persistent measurement subscriptions, retained cell registry or placeholder cells.
import { Children, Fragment, cloneElement, isValidElement } from 'react';
import { actionColumns, atomicColumns, containsBoxes, horizontalInset } from './table-atomic.mjs';

const MAX_TRACKS = 1000; // HTML colspan limit
const MAX_NODES = 4096;
const MAX_LENGTH = 65536;

function widthOf(value) {
  if (typeof value === 'string') {
    if (value.length > 32) return;
    const match = /^(\d*\.?\d+)(px|%)?$/.exec(value.trim());
    if (!match) return;
    value = Number(match[1]);
    if (match[2] === '%') return value <= 100 ? value + '%' : undefined;
  }
  if (Number.isFinite(value) && value >= 0 && value <= MAX_LENGTH) return value;
}

function spanOf(value) {
  if (typeof value === 'string' && /^\d{1,16}$/.test(value)) value = Number(value);
  return Number.isSafeInteger(value) && value > 0 ? Math.min(MAX_TRACKS, value) : 1;
}

// Round cumulative edges, not individual widths: three thirds sum to exactly
// 100%, and a spanning cell ends on the same edge as the cells above it.
function edges(widths, tableWidth, limits, gap) {
  let fixed = 0, percent = 0, auto = 0;
  for (const width of widths) {
    if (typeof width === 'number') fixed += width;
    else if (width) percent += parseFloat(width);
    else auto++;
  }
  // A known pixel width lets percentage tracks refer to the entire table.
  // With relative width, mixed tracks can only divide residual space.
  const known = typeof tableWidth === 'number';
  const available = known ? Math.max(0, tableWidth - fixed) : 100;
  const scale = known ? tableWidth / 100 : 1;
  const divisor = percent ? Math.min(scale, available / percent) : 0;
  const free = auto ? Math.max(0, available - percent * divisor) / auto : 0;
  const result = [{ px: 0, units: 0 }];
  let px = 0, share = 0;
  for (const width of widths) {
    if (typeof width === 'number') px += width;
    else {
      const value = width ? parseFloat(width) * divisor : free;
      if (known) px += value;
      else share += value / 100;
    }
    result.push({ px, units: Math.round(share * 100000) });
  }
  return (start, end) => {
    // A spanning cell also owns the gaps between the tracks it spans.
    const pixels = result[end].px - result[start].px + gap * (end - start - 1);
    const units = result[end].units - result[start].units;
    const track = { flexShrink: 0, minWidth: 0 };
    if (end === start + 1) Object.assign(track, limits[start]);
    if (!gap && !fixed && units) {
      track.width = units / 1000 + '%';
    } else if (!gap && units && !start && end === widths.length && result[end].units === 100000) {
      track.width = '100%';
    } else {
      // In a responsive mixed row, percent and auto tracks share the space
      // left after fixed pixels. A partial span may contain both kinds.
      track.width = Math.min(MAX_LENGTH, pixels);
      if (units) track.flexGrow = units / 10;
    }
    return track;
  };
}

function plan(children, layout, spacing, style, match, metrics) {
  let tableWidth = insetTable(layout, spacing);
  const widths = [];
  const cells = [];
  const limits = [];
  let candidate = false;
  let auto = true;
  // This is only a lower bound for a whole view: custom JSX, nested controls
  // and the surrounding shell are still validated by the host.
  let count = 1;
  function visit(nodes, row, depth, path = []) {
    if (depth > 32) throw new RangeError('Table nesting exceeds the surface limit');
    return Children.map(nodes, (child) => {
      if (!isValidElement(child)) return child;
      if (++count > MAX_NODES) throw new RangeError('Table exceeds the surface node limit');
      if (child.type === Fragment)
        return cloneElement(child, { children: visit(child.props.children, row, depth + 1, path) });
      const { tag, attrs } = child.props;
      if (!attrs || attrs.hidden || attrs.style?.display === 'none') return child;
      if (!row && ['thead', 'tbody', 'tfoot', 'tr'].includes(tag)) {
        const cursor = tag === 'tr' ? { column: 0 } : null;
        return cloneElement(child, {
          tableTrack: spacing,
          attrs: { ...attrs, children: visit(attrs.children, cursor, depth + 1, [...path, child.props]) },
        });
      }
      if (!row || (tag !== 'th' && tag !== 'td')) return child;
      if (typeof attrs.children === 'string' || typeof attrs.children === 'number') {
        if (++count > MAX_NODES) throw new RangeError('Table exceeds the surface node limit');
      }
      const start = row.column;
      const span = spanOf(attrs.colSpan);
      const end = (row.column += span);
      if (end > MAX_TRACKS) throw new RangeError('Table exceeds the column limit');
      if (widths.length < end) widths.length = end;
      if (span === 1) {
        widths[start] ??= widthOf(attrs.style?.width ?? attrs.width);
        const min = widthOf(attrs.style?.minWidth);
        const max = widthOf(attrs.style?.maxWidth);
        if (typeof min === 'number' || typeof max === 'number') {
          const limit = (limits[start] ??= {});
          if (typeof min === 'number') limit.minWidth = Math.max(min, limit.minWidth ?? 0);
          if (typeof max === 'number') limit.maxWidth = Math.min(max, limit.maxWidth ?? MAX_LENGTH);
        }
      }
      if (span !== 1 || attrs.rowSpan != null || widths[start] != null || limits[start]) auto = false;
      if (auto && tag === 'td' && containsBoxes(attrs.children)) candidate = true;
      const track = {};
      cells.push({ start, end, track, path, attrs, tag });
      return cloneElement(child, { tableTrack: track });
    });
  }
  const rows = visit(children, null, 0);
  const minima = (auto && candidate && atomicColumns(cells, widths.length, style, match, metrics))
    || (widths.every(width => width == null)
      && actionColumns(cells, widths.length, limits, style, match, metrics));
  if (minima) {
    const floor = minima.reduce((sum, col) => sum + col.minWidth, spacing.x * (minima.length - 1));
    if (!layout.minWidth || typeof layout.minWidth === 'number') {
      layout.minWidth = Math.min(MAX_LENGTH, Math.max(layout.minWidth ?? 0, horizontalInset(layout) + floor));
    }
    for (const { start, track } of cells)
      Object.assign(track, minima[start]);
    return rows;
  }
  const gap = spacing.x;
  if (typeof tableWidth === 'number')
    tableWidth = Math.max(0, tableWidth - gap * Math.max(0, widths.length - 1));
  const trackFor = edges(widths, tableWidth, limits, gap);
  for (const { start, end, track } of cells) Object.assign(track, trackFor(start, end));
  return rows;
}

// CSS border-spacing specifies horizontal then vertical space, unlike gap.
// Neither a browser table nor a separate table widget is required.
export function tableSpacing(value) {
  if (!value || typeof value !== 'string' || value.length > 64) return;
  const parts = value.trim().split(/\s+/);
  if (parts.length > 2 || !parts.every(s => /^(?:0|(?:\d*\.)?\d+px)$/.test(s))) return;
  const [x, y = x] = parts.map(parseFloat);
  if (x <= MAX_LENGTH && y <= MAX_LENGTH) return { x, y };
}

function insetTable(layout, { x, y }) {
  for (const key of ['pl', 'pr', 'pt', 'pb']) {
    const size = key === 'pl' || key === 'pr' ? x : y;
    if (size) layout[key] = Math.min(MAX_LENGTH, (layout[key] ?? 0) + size);
  }
  if (typeof layout.width !== 'number') return layout.width;
  return Math.max(0, layout.width - horizontalInset(layout));
}

// Called on each fresh layout from box(). Only table structure needs a
// direction override. Cells keep the normal text, stack and event paths.
export function tableFlow(tag, children, layout, tableTrack, style = {}, match, metrics) {
  if (tag === 'th' || tag === 'td') {
    if (tableTrack) {
      delete layout.flex;
      delete layout.maxWidth;
      delete layout.flexGrow;
      Object.assign(layout, tableTrack);
      // In a browser a taller sibling centers the other cells' content,
      // including a whole group of rows. Keep the cell itself stretched
      // so its borders and click target still cover the row.
      if ((containsBoxes(children) || (tableTrack.flexGrow && tableTrack.width > 0)) && (!style.display || style.display === 'table-cell')) {
        const align = style['vertical-align'] ?? 'middle';
        if (['middle', 'top', 'bottom'].includes(align)) {
          const justify = align === 'middle' ? 'center' : align === 'bottom' ? 'end' : 'start';
          return { flow: { direction: 'col', align: 'stretch', justify } };
        }
      }
    }
    return;
  }
  if (tag !== 'table' && tag !== 'tr' && tag !== 'thead' && tag !== 'tbody' && tag !== 'tfoot')
    return;
  layout.width ??= '100%';
  layout.flexShrink ??= 0;
  const spacing = (tag === 'table'
    ? style['border-collapse'] !== 'collapse' && tableSpacing(style['border-spacing'])
    : tableTrack) || { x: 0, y: 0 };
  const gap = tag === 'tr' ? spacing.x : spacing.y;
  return {
    children: tag === 'table' ? plan(children, layout, spacing, style, match, metrics) : children,
    flow: { direction: tag === 'tr' ? 'row' : 'col', align: 'stretch', ...(gap ? { gap } : {}) },
  };
}
