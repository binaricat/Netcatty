// Only ordinary primitives cross the host boundary. Selection and durable
// cell state belong to the caller: offscreen cells unmount on either axis.
import { createElement as h, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Box, ScrollArea, Stack, Text } from '../../dist/hostReconciler.js';
import { maxDimension, maxExtent, rangeFor, scrollRequest, tracks } from './virtual-range.mjs';
export { virtualRange } from './virtual-range.mjs';

function spaces(axis, side, amount) {
  const result = [];
  for (let i = 0; i < amount; i += maxDimension) {
    const layout = { [axis]: Math.min(maxDimension, amount - i), flexShrink: 0 };
    result.push(h(Box, { key: side + i, layout }));
  }
  return result;
}

function windowContent(props, rows, columns) {
  const { renderCell, rowKey, columnKey, rowLayout, cellLayout, onCellClick, onCellDoubleClick, onCellContextMenu } = props;
  if (rows.items.length * columns.items.length > 1024)
    throw new RangeError('Virtual window exceeds 1024 cells');
  const before = spaces('height', 'top', (props.stickyHeight ?? 0) + rows.before);
  const after = spaces('height', 'bottom', rows.after);
  // The pinned prefix overlays the viewport, but its width still belongs
  // to the scroll track. Keep positions and indices relative to the data.
  const prefix = props.stickyWidth ?? 0;
  const rowWidth = prefix + columns.total;
  const left = spaces('width', 'left', prefix + columns.before);
  const right = spaces('width', 'right', columns.after);
  // Include horizontal spacers, which repeat for every mounted row.
  const perRow = 1 + left.length + right.length + columns.items.length * 3;
  if (1 + before.length + after.length + perRow * rows.items.length > 4096)
    throw new RangeError('Virtual window exceeds primitive budget');
  const body = rows.items.map(({ index: row, size: height }) => {
    const cells = columns.items.map(({ index: col, size: width }) => {
      const value = renderCell(row, col);
      const bind = fn => fn && ((_, event) => fn(row, col, event));
      return h(Stack, {
        key: 'col:' + (columnKey?.(col) ?? col),
        direction: 'col',
        layout: { ...cellLayout?.(row, col), width, height, flexShrink: 0, clip: true },
        onClick: bind(onCellClick),
        onDblclick: bind(onCellDoubleClick),
        onContextmenu: bind(onCellContextMenu),
      }, typeof value === 'string' || typeof value === 'number' ? h(Text, { truncate: true }, String(value)) : value);
    });
    return h(Stack, {
      key: 'row:' + (rowKey?.(row) ?? row),
      direction: 'row',
      layout: { ...rowLayout?.(row), flexShrink: 0, height, width: rowWidth <= maxDimension ? rowWidth : undefined,
        alignSelf: 'start' },
    }, ...left, ...cells, ...right);
  });
  return [...before, ...body, ...after];
}

function sameRange(a, b) {
  return a?.total === b.total && a.offset === b.offset &&
    a.items.length === b.items.length && a.items.every((item, i) =>
      item.index === b.items[i].index && item.size === b.items[i].size && item.offset === b.items[i].offset);
}

export function VirtualWindow(props) {
  const {
    rowCount, rowHeight, columnWidths, columnCount = columnWidths?.length ?? 1,
    columnWidth, width, height, overscanRows = 2, overscanColumns = 1,
    onWindowChange, onKeyDown, layout = {}, scrollTo, stickyWidth = 0, stickyHeight = 0,
  } = props;
  const [box, setBox] = useState({ width: 0, height: 0 });
  const [position, setPosition] = useState({ scrollLeft: 0, scrollTop: 0 });
  if (!Number.isFinite(stickyWidth) || stickyWidth < 0 || stickyWidth > maxDimension)
    throw new RangeError('Invalid sticky width');
  if (!Number.isFinite(stickyHeight) || stickyHeight < 0 || stickyHeight > maxDimension)
    throw new RangeError('Invalid sticky height');
  const outerWidth = Math.max(0, (width ?? box.width) - stickyWidth);
  // Include pinned headings in the scroll track, but keep offsets and
  // keyboard reveal distances relative to the unobscured data rectangle.
  const outerHeight = Math.max(0, (height ?? box.height) - stickyHeight);
  const verticalOnly = columnCount === 1 && columnWidth == null && !columnWidths;
  const bar = props.scrollbarWidth ?? 0;
  if (bar !== 0 && (!Number.isFinite(bar) || bar < 4 || bar > 24))
    throw new RangeError('Invalid scrollbar width');
  const rowAxis = useMemo(() => tracks(rowCount, rowHeight), [rowCount, rowHeight]);
  const fluidWidth = outerWidth - (rowAxis.total > outerHeight ? bar : 0);
  const colSize = columnWidths ?? columnWidth ?? (verticalOnly ? Math.max(1, fluidWidth) : undefined);
  const colAxis = useMemo(() => tracks(columnCount, colSize), [columnCount, colSize]);
  if (rowAxis.total + stickyHeight > maxExtent || colAxis.total + stickyWidth > maxExtent) throw new RangeError('Virtual extent exceeds pixel precision');
  // Measurements include the two tracks. Overflow on one axis can cause
  // the opposite axis to overflow too. Use the final clip for end-of-list
  // offsets, otherwise the heading and row markers stop before the cells.
  const overflowX = !verticalOnly && rowCount > 0 && colAxis.total > outerWidth;
  const overflowY = rowAxis.total > outerHeight - (overflowX ? bar : 0);
  const w = Math.max(0, outerWidth - (overflowY ? bar : 0));
  const horizontal = !verticalOnly && rowCount > 0 && colAxis.total > w;
  const hgt = Math.max(0, outerHeight - (horizontal ? bar : 0));
  const rows = useMemo(() => rangeFor(rowAxis, position.scrollTop, hgt, overscanRows),
    [rowAxis, position.scrollTop, hgt, overscanRows]);
  const columns = useMemo(() => rangeFor(colAxis, position.scrollLeft, w, overscanColumns),
    [colAxis, position.scrollLeft, w, overscanColumns]);
  const content = useMemo(() => w && hgt ? windowContent(props, rows, columns) : null,
    [w, hgt, stickyWidth, stickyHeight, rows.start, rows.end, columns.start, columns.end, rowAxis, colAxis,
      props.renderCell, props.rowKey, props.columnKey, props.rowLayout, props.cellLayout, props.onCellClick,
      props.onCellDoubleClick, props.onCellContextMenu]);
  const reported = useRef();
  useLayoutEffect(() => {
    // Callers can store the snapshot in state and supply fresh widths on
    // every render. Do not loop or retain a history of previous windows.
    if (!w || !hgt || !onWindowChange) {
      reported.current = undefined;
      return;
    }
    const prev = reported.current;
    if (prev?.width === w && prev.height === hgt && sameRange(prev.rows, rows) &&
      sameRange(prev.columns, columns)) return;
    reported.current = { rows, columns, width: w, height: hgt, scrollTop: rows.offset, scrollLeft: columns.offset };
    onWindowChange(reported.current);
  }, [rows, columns, w, hgt, onWindowChange]);

  // A request is an edge-triggered command, never a controlled position.
  const request = useMemo(() => scrollRequest(scrollTo, rowAxis, colAxis, w, hgt, columns.offset, rows.offset),
    [scrollTo?.request, !!w, !!hgt]);
  return h(ScrollArea, {
    layout: {
      width: width ?? '100%', height: height ?? '100%', flexShrink: 0,
      ...(onKeyDown ? { tabIndex: 0 } : {}), ...layout,
    },
    axis: verticalOnly ? 'y' : 'both',
    ...(bar ? {
      scrollbarWidth: bar,
      scrollbarThumbInset: Math.min(3, bar / 4),
      scrollbarTrackRgba: props.scrollbarTrackRgba,
      scrollbarThumbRgba: props.scrollbarThumbRgba,
      scrollbarThumbHoverRgba: props.scrollbarThumbHoverRgba,
    } : {}),
    scrollTo: request,
    onKeydown: onKeyDown && ((_, event) => onKeyDown(event)),
    onMeasure: width == null || height == null ? ({ width, height }) =>
      setBox(prev => prev.width === width && prev.height === height ? prev : { width, height }) : undefined,
    onScroll: ({ scrollTop, scrollLeft }) => {
      if (!Number.isFinite(scrollTop) || !Number.isFinite(scrollLeft)) return;
      setPosition(prev => prev.scrollLeft === scrollLeft && prev.scrollTop === scrollTop ? prev :
        { scrollLeft, scrollTop });
    },
  }, content);
}
