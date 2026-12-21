// Single-precision pixel offsets are exact to 2^24. Each individual
// primitive has a smaller dimension limit and must be split when needed.
export const maxDimension = 65536;
export const maxExtent = 2 ** 24;

function sizeOf(value) {
  if (!Number.isFinite(value) || value < 1 || value > maxDimension)
    throw new RangeError('Invalid virtual item size');
  return value;
}

export function tracks(count, size) {
  if (!Number.isSafeInteger(count) || count < 0 || count > maxExtent)
    throw new RangeError('Invalid virtual track count');
  let edge;
  if (Array.isArray(size)) {
    if (size.length !== count || count > maxDimension)
      throw new RangeError('Invalid virtual track sizes');
    const edges = new Float64Array(count + 1);
    for (let i = 0; i < count; i++) edges[i + 1] = edges[i] + sizeOf(size[i]);
    edge = i => edges[i];
  } else {
    sizeOf(size);
    edge = i => i * size;
  }
  const total = edge(count);
  if (total > maxExtent) throw new RangeError('Virtual extent exceeds pixel precision');
  return { count, total, edge };
}

// Lower bound of the first item whose right (bottom) edge is past offset.
// At the far edge, count only items whose left (top) edge is strictly inside.
function bound(axis, point, end) {
  let low = 0, high = axis.count;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (end ? axis.edge(mid) >= point : axis.edge(mid + 1) > point) high = mid;
    else low = mid + 1;
  }
  return low;
}

export function rangeFor(axis, offset, viewport, overscan) {
  if (!Number.isFinite(offset) || !Number.isFinite(viewport) || viewport < 0 || viewport > maxDimension ||
      !Number.isSafeInteger(overscan) || overscan < 0 || overscan > 256)
    throw new RangeError('Invalid virtual viewport');
  const { total, count, edge } = axis;
  offset = Math.min(Math.max(0, offset), Math.max(0, total - viewport));
  const first = bound(axis, offset, false);
  const last = viewport ? bound(axis, offset + viewport, true) : first;
  const start = viewport ? Math.max(0, first - overscan) : first;
  const end = viewport ? Math.min(count, last + overscan) : first;
  if (end - start > 1024) throw new RangeError('Virtual window exceeds 1024 items');
  const items = [];
  for (let index = start; index < end; index++)
    items.push({ index, offset: edge(index), size: edge(index + 1) - edge(index) });
  return { first, last, start, end, before: edge(start), after: total - edge(end), total, offset, items };
}

/** Visible [first,last) and mounted [start,end) ranges, in logical pixels. */
export function virtualRange({ count, size, offset = 0, viewport, overscan = 0 }) {
  return rangeFor(tracks(count, size), offset, viewport, overscan);
}

// Keep a fully visible target in place. Oversized cells align to their start.
function reveal(index, axis, viewport, offset) {
  if (index == null || !axis.count) return offset;
  if (!Number.isSafeInteger(index)) throw new RangeError('Invalid virtual target index');
  index = Math.min(axis.count - 1, Math.max(0, index));
  return Math.min(axis.edge(index), Math.max(offset, axis.edge(index + 1) - viewport));
}

export function scrollRequest(target, rows, columns, width, height, left, top) {
  if (!target || !width || !height) return;
  const { request } = target;
  if (!Number.isInteger(request) || request < 1 || request > 2147483647)
    throw new RangeError('Invalid scroll request');
  left = target.left ?? reveal(target.column, columns, width, left);
  top = target.top ?? reveal(target.row, rows, height, top);
  if (!Number.isFinite(left) || !Number.isFinite(top)) throw new RangeError('Invalid scroll offset');
  return {
    left: Math.max(0, Math.min(columns.total - width, left)),
    top: Math.max(0, Math.min(rows.total - height, top)),
    request,
  };
}
