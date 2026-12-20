// Geometry stays in plugin space. Coordinates are flat [x0, y0, x1, y1, ...]
// arrays so a frame doesn't allocate a separate object per vertex.
const finite = Number.isFinite;
function span(pair) {
  if (pair?.length !== 2 || !finite(pair[0]) || !finite(pair[1]) || !finite(pair[1] - pair[0]))
    throw new RangeError('Expected a finite interval');
  return pair[1] - pair[0];
}

export function linear(domain, range) {
  const dx = span(domain);
  const dy = span(range);
  const x = domain[0];
  const y = range[0];
  const scale = (value) => y + dy * (dx === 0 ? 0.5 : (value - x) / dx);
  scale.invert = (value) => x + dx * (dy === 0 ? 0.5 : (value - y) / dy);
  return scale;
}

// Equal intervals, including both endpoints. Callers choose label formatting.
export function ticks(domain, count = 5) {
  const delta = span(domain);
  if (!Number.isInteger(count) || count < 1 || count > 128) throw new RangeError('Invalid interval count');
  if (!delta) return [domain[0]];
  return Array.from({ length: count + 1 }, (_, i) =>
    i === count ? domain[1] : domain[0] + delta * (i / count),
  );
}

export function localPoint(event, rect) {
  const x = (event.clientX ?? event.x) - rect.left;
  const y = (event.clientY ?? event.y) - rect.top;
  if (![x, y, rect.width, rect.height].every(finite) || rect.width <= 0 || rect.height <= 0) return;
  return { x, y, width: rect.width, height: rect.height };
}

// Scale around a coordinate in data space, sliding the window only if it
// would cross a limit. A factor > 1 zooms in. Descending domains are valid.
export function zoomAt(domain, anchor, factor, limits) {
  const dx = span(domain);
  if (!finite(anchor) || !finite(factor) || factor <= 0) throw new RangeError('Invalid zoom');
  const length = Math.abs(dx / factor);
  let start = anchor + (Math.min(...domain) - anchor) / factor;
  let end = start + length;
  if (limits) {
    const extent = Math.abs(span(limits));
    const lo = Math.min(...limits),
      hi = Math.max(...limits);
    if (length >= extent) {
      start = lo;
      end = hi;
    } else if (start < lo) {
      start = lo;
      end = lo + length;
    } else if (end > hi) {
      end = hi;
      start = hi - length;
    }
  }
  if (!finite(start) || !finite(end)) throw new RangeError('Zoom outside numeric range');
  return dx < 0 ? [end, start] : [start, end];
}

function countPairs(points) {
  const n = points.length / 2;
  if (!Number.isSafeInteger(n) || n < 0) throw new RangeError('Expected coordinate pairs');
  return n;
}

// Return the vertex index, not a scalar offset. Query the original sorted
// samples, not the decimated path, so hover values retain full precision.
export function nearestX(points, x) {
  const n = countPairs(points);
  if (!n || !finite(x)) return -1;
  const sign = points[0] <= points[points.length - 2] ? 1 : -1;
  let low = 0,
    high = n;
  while (low < high) {
    const mid = Math.floor((low + high) / 2);
    if (sign * points[2 * mid] < sign * x) low = mid + 1;
    else high = mid;
  }
  if (low === n) return n - 1;
  if (low && Math.abs(points[low * 2 - 2] - x) <= Math.abs(points[low * 2] - x)) return low - 1;
  return low;
}

// Reduce a continuous path by retaining its endpoints and local extrema
// in source order. Break discontinuous data into separate paths first.
export function sampleLine(points, budget) {
  const n = countPairs(points);
  if (!Number.isInteger(budget) || budget < 2 || budget > 8192) throw new RangeError('Invalid path budget');
  if (n <= budget) return points;
  const result = [points[0], points[1]];
  const buckets = Math.floor((budget - 2) / 2);
  for (let i = 0; i < buckets; i++) {
    const from = 1 + Math.floor((i * (n - 2)) / buckets);
    const to = 1 + Math.floor(((i + 1) * (n - 2)) / buckets);
    let min = from,
      max = from;
    for (let j = from + 1; j < to; j++) {
      if (points[j * 2 + 1] < points[min * 2 + 1]) min = j;
      if (points[j * 2 + 1] >= points[max * 2 + 1]) max = j;
    }
    if (min > max) [min, max] = [max, min];
    result.push(points[2 * min], points[2 * min + 1]);
    if (min !== max) result.push(points[2 * max], points[2 * max + 1]);
  }
  result.push(points[points.length - 2], points[points.length - 1]);
  return result;
}

const MAX_COORDS = 16384;
const MAX_PATH = 4096;
const MAX_COMMANDS = 128;
function coordinate(value) {
  if (!finite(value) || Math.abs(value) > 65536) throw new RangeError('Invalid drawing coordinate');
  return value;
}

// When adjacent filled areas meet at a fractional x, antialiasing that
// vertical edge twice leaves a hairline. End on a whole pixel, interpolating
// on the source segment. No source samples are replaced or dropped.
function areaCut(points, start, stop) {
  for (let i = stop - 2; i > start + 2; i -= 2) {
    const a = points[i - 2],
      b = points[i];
    if (Number.isInteger(b)) return { stop: i + 2 };
    const x = a < b ? Math.floor(b) : Math.ceil(b);
    if (x === a) return { stop: i };
    const fraction = (x - a) / (b - a);
    if (fraction > 0 && fraction < 1) {
      const y = points[i - 1] + (points[i + 1] - points[i - 1]) * fraction;
      return { stop: i, extra: [x, y] };
    }
  }
  return { stop };
}

// Snapshot and split only when a command exceeds the path limit. Reuse the
// last point for joined strokes and areas, never for independent dots.
export function drawing() {
  const commands = [];
  let used = 0;
  function append(kind, points, colorRgba, size, base, endColorRgba, dash) {
    const n = countPairs(points);
    const area = base !== undefined;
    if (n < (kind === 'dots' ? 1 : kind === 'stroke' || area ? 2 : 3))
      throw new RangeError('Not enough vertices');
    if (!Number.isInteger(colorRgba) || colorRgba < 0 || colorRgba > 0xffffffff)
      throw new RangeError('Invalid drawing color');
    if (size !== undefined && (!finite(size) || size < 0.25 || size > 64))
      throw new RangeError('Invalid drawing size');
    if (endColorRgba !== undefined &&
        (!Number.isInteger(endColorRgba) || endColorRgba < 0 || endColorRgba > 0xffffffff))
      throw new RangeError('Invalid gradient color');
    if (dash !== undefined) {
      if (n !== 2 || !Array.isArray(dash) || dash.length !== 2 ||
          ![dash[0], dash[1]].every(v => finite(v) && v >= 1 && v <= 1024))
        throw new RangeError('Invalid dash pattern or vertices');
      const length = Math.hypot(coordinate(points[2]) - coordinate(points[0]),
                                coordinate(points[3]) - coordinate(points[1]));
      if (length > (dash[0] + dash[1]) * 2048) throw new RangeError('Dash budget exceeded');
    }
    const extra = area ? 4 : 0;
    if (kind === 'fill' && !area && points.length > MAX_PATH) throw new RangeError('Polygon too large');
    if (used + points.length > MAX_COORDS) throw new RangeError('Drawing budget exceeded');
    const pending = [];
    let start = 0,
      total = 0,
      previous = [];
    while (start < points.length) {
      const path = previous;
      const limit = Math.min(points.length, start + MAX_PATH - extra - path.length);
      const cut = area && limit < points.length ? areaCut(points, start, limit) : { stop: limit };
      for (let i = start; i < cut.stop; i++) path.push(coordinate(points[i]));
      if (cut.extra) path.push(...cut.extra);
      previous = kind === 'dots' ? [] : path.slice(-2);
      if (area) path.push(path[path.length - 2], base, path[0], base);
      total += path.length;
      if (used + total > MAX_COORDS || commands.length + pending.length >= MAX_COMMANDS)
        throw new RangeError('Drawing budget exceeded');
      const command = { kind, points: path, colorRgba };
      if (size !== undefined) command.size = size;
      if (endColorRgba !== undefined) command.endColorRgba = endColorRgba;
      if (dash !== undefined) command.dash = [dash[0], dash[1]];
      pending.push(command);
      start = cut.stop;
    }
    commands.push(...pending);
    used += total;
    return api;
  }
  const api = {
    stroke: (points, color, width, dash) => append('stroke', points, color, width, undefined, undefined, dash),
    fill: (points, color, endColor) => append('fill', points, color, undefined, undefined, endColor),
    area: (points, baseline, color, endColor) => append('fill', points, color, undefined, coordinate(baseline), endColor),
    dots: (points, color, radius) => append('dots', points, color, radius),
    build: () => commands.slice(),
  };
  return api;
}
