// Keep V1 input bounds, default colors and unit formatting in sync with
// components/plugins/primitives/PluginMetricChart.tsx. No DOM or host dependencies.
const MAX_SERIES = 16;
const MAX_POINTS_PER_SERIES = 2000;
const MAX_THRESHOLDS = 8;
const MIN_HEIGHT = 24;
const MAX_HEIGHT = 480;
const DOWNSAMPLE_BUCKETS = 180;
const COLOR_MAP = {
  primary: 'hsl(var(--primary))',
  sky: '#0ea5e9',
  emerald: '#10b981',
  amber: '#f59e0b',
  violet: '#8b5cf6',
  rose: '#f43f5e',
  cyan: '#06b6d4',
  muted: 'hsl(var(--muted-foreground))',
};
const DEFAULT_COLOR_CYCLE = ['sky', 'emerald', 'amber', 'violet', 'rose', 'cyan', 'primary', 'muted'];
function resolveColor(color, index) {
  if (color && Object.hasOwn(COLOR_MAP, color)) {
    return COLOR_MAP[color];
  }
  return COLOR_MAP[DEFAULT_COLOR_CYCLE[index % DEFAULT_COLOR_CYCLE.length]];
}
export function formatMetricValue(value, unit = '') {
  if (value == null || !Number.isFinite(value)) return '--';
  if (unit === '%') {
    return `${value.toFixed(value >= 100 || value === 0 ? 0 : 1)}%`;
  }
  if (unit === 'ms') {
    return value >= 1000 ? `${(value / 1000).toFixed(2)} s` : `${Math.round(value)} ms`;
  }
  if (unit === 'temp') {
    return `${value.toFixed(1)} C`;
  }
  if (unit === 'bytes/s' || unit === 'bytes') {
    const suffix = unit === 'bytes/s' ? '/s' : '';
    const abs = Math.abs(value);
    if (abs >= 1024 ** 3) return `${(value / 1024 ** 3).toFixed(2)} GiB${suffix}`;
    if (abs >= 1024 ** 2) return `${(value / 1024 ** 2).toFixed(1)} MiB${suffix}`;
    if (abs >= 1024) return `${(value / 1024).toFixed(1)} KiB${suffix}`;
    return `${Math.round(value)} B${suffix}`;
  }
  if (unit === 'count') {
    if (Math.abs(value) >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`;
    if (Math.abs(value) >= 1_000) return `${(value / 1_000).toFixed(1)}k`;
    return Number.isInteger(value) ? String(value) : value.toFixed(1);
  }
  return Math.abs(value) >= 100 ? value.toFixed(0) : value.toFixed(1);
}
export function formatClockTime(epochMs) {
  if (!Number.isFinite(epochMs)) return '';
  const date = new Date(epochMs);
  if (Number.isNaN(date.getTime())) return '';
  const hh = String(date.getHours()).padStart(2, '0');
  const mm = String(date.getMinutes()).padStart(2, '0');
  const ss = String(date.getSeconds()).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}
function sanitizeSeries(raw) {
  if (!Array.isArray(raw)) return [];
  const limited = raw.slice(0, MAX_SERIES);
  const seenIds = new Set();
  return limited
    .filter((item) => Boolean(item && typeof item === 'object'))
    .map((item, idx) => {
      const rawPoints = Array.isArray(item.points) ? item.points.slice(-MAX_POINTS_PER_SERIES) : [];
      const points = [];
      for (const pt of rawPoints) {
        if (!pt || typeof pt !== 'object' || typeof pt.at !== 'number' || !Number.isFinite(pt.at)) continue;
        const val = typeof pt.value === 'number' && Number.isFinite(pt.value) ? pt.value : null;
        points.push({ at: pt.at, value: val });
      }
      points.sort((a, b) => a.at - b.at);
      let latestValue = null;
      for (let i = points.length - 1; i >= 0; i -= 1) {
        if (points[i].value !== null) {
          latestValue = points[i].value;
          break;
        }
      }
      const baseId = typeof item.id === 'string' && item.id ? item.id : `series-${idx}`;
      const uniqueId = seenIds.has(baseId) ? `${baseId}-${idx}` : baseId;
      seenIds.add(uniqueId);
      return {
        id: uniqueId,
        label: typeof item.label === 'string' && item.label ? item.label : `Series ${idx + 1}`,
        color: resolveColor(item.color, idx),
        unit: item.unit ?? '',
        points,
        latestValue,
      };
    });
}
function sanitizeThresholds(raw) {
  if (!Array.isArray(raw)) return [];
  return raw
    .slice(0, MAX_THRESHOLDS)
    .filter((t) =>
      Boolean(
        t &&
          typeof t === 'object' &&
          typeof t.value === 'number' &&
          Number.isFinite(t.value) &&
          (t.tone === 'warning' || t.tone === 'critical'),
      ),
    );
}

const finite = Number.isFinite;
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const positive = (v, otherwise) => (finite(v) && v > 0 ? v : otherwise);
const padded = (v) => (finite(v * 1.1) ? v * 1.1 : v);

// Keep the complete bounded samples for hover. Thin only long continuous
// runs in the visible range, never join across a missing sample.
function runs(samples, start, end, gap) {
  const result = [];
  let run = [];
  for (const point of samples) {
    if (point.at < start || point.at > end) continue;
    if (run.length && (point.value === null || point.at - run.at(-1).at > gap)) {
      result.push(run);
      run = [];
    }
    if (point.value !== null) run.push(point);
  }
  if (run.length) result.push(run);
  return result.map((items) => {
    if (items.length <= DOWNSAMPLE_BUCKETS) return items;
    const span = Math.max(1, end - start);
    const keep = new Set([items[0], items.at(-1)]);
    let bin = -1,
      min,
      max;
    for (const item of items) {
      const col = Math.min(
        DOWNSAMPLE_BUCKETS - 1,
        Math.floor(((item.at - start) / span) * DOWNSAMPLE_BUCKETS),
      );
      if (bin !== col) {
        if (min) {
          keep.add(min);
          keep.add(max);
        }
        bin = col;
        min = max = item;
      } else {
        if (item.value < min.value) min = item;
        if (item.value > max.value) max = item;
      }
    }
    keep.add(min);
    keep.add(max);
    return items.filter((item) => keep.has(item));
  });
}

export function metricModel(props) {
  const series = sanitizeSeries(props.series);
  const thresholds = sanitizeThresholds(props.thresholds);
  const variant = props.variant ?? 'area',
    spark = variant === 'sparkline';
  const axes = props.showAxes ?? !spark,
    grid = props.showGrid ?? !spark;
  const legend = props.showLegend ?? (!spark && series.length > 1);
  const interactive = props.interactive ?? !spark;
  const height = clamp(finite(props.height) ? props.height : spark ? 40 : 160, MIN_HEIGHT, MAX_HEIGHT);
  const plotHeight = Math.max(20, height - (legend ? 24 : 0));
  const unit = series[0]?.unit ?? '';
  let earliest = Infinity,
    latest = -Infinity,
    lowest = Infinity,
    highest = -Infinity;
  for (const line of series)
    for (const { at, value } of line.points) {
      earliest = Math.min(at, earliest);
      latest = Math.max(at, latest);
      if (value != null) {
        lowest = Math.min(lowest, value);
        highest = Math.max(highest, value);
      }
    }
  const hasData = finite(highest);
  const end = finite(props.endAt) ? props.endAt : finite(latest) ? latest : Date.now();
  const duration = positive(
    props.rangeMs,
    finite(earliest) && end > earliest ? Math.max(1000, end - earliest) : 300000,
  );
  const start = finite(end - duration) && finite(end - (end - duration)) ? end - duration : end - 300000;
  const gap = Math.max(5000, positive(props.intervalMs, 5000) * 2.5);
  let min = finite(props.min) ? props.min : lowest < 0 ? padded(lowest) : 0;
  const peak = Math.max(hasData ? highest : 1, ...thresholds.map((t) => t.value));
  let max = finite(props.max)
    ? props.max
    : unit === '%' && highest <= 100
      ? 100
      : peak <= min
        ? min + (unit === 'ms' ? 10 : 1)
        : padded(peak);
  if (!finite(max - min) || max <= min) {
    min = 0;
    max = 100;
  }
  for (const item of series) item.runs = runs(item.points, start, end, gap);
  return {
    variant,
    spark,
    axes,
    grid,
    legend,
    interactive,
    height,
    plotHeight,
    unit,
    hasData,
    series,
    thresholds,
    start,
    end,
    gap,
    min,
    max,
  };
}

export function geometry(model, width) {
  const { axes, spark, plotHeight, start, end, min, max } = model;
  // 10px JetBrains Mono advances 6px per ASCII character. The V1
  // 46px label slot clips the significant digits on rate/size axes.
  // Preserve both endpoints for ordinary labels, grow only if needed.
  const labels = axes ? [max, min + (max - min) / 2, min].map((n) => formatMetricValue(n, model.unit)) : [];
  const gutter = Math.max(52, ...labels.map((v) => 6 + 6 * v.length));
  const left = axes ? Math.max(52, Math.min(gutter, Math.round(width) - 32)) : spark ? 2 : 8,
    top = spark ? 3 : 10;
  const w = Math.max(20, Math.round(width) - left - (axes ? 12 : spark ? 2 : 8));
  const h = Math.max(12, plotHeight - top - (axes ? 22 : spark ? 3 : 8));
  const y = (value) => top + h - ((clamp(value, min, max) - min) / Math.max(1e-9, max - min)) * h;
  const x = (at) => left + clamp((at - start) / Math.max(1, end - start), 0, 1) * w;
  return { left, top, w, h, labels, right: left + w, bottom: top + h, y, x };
}

export function hoverSnapshot(model, box, x) {
  if (!model.hasData || !model.interactive || !finite(x) || x < box.left || x > box.right) return;
  const { start, end, gap } = model;
  const target = start + ((x - box.left) / box.w) * (end - start);
  const tolerance = Math.max(gap, (end - start) * 0.04);
  let snapped;
  const hits = model.series.map((line) => {
    let closest,
      best = tolerance;
    // In a tie V1 selects the later sample. Null readings never snap.
    for (const p of line.points) {
      if (p.value === null || p.at < start || p.at > end) continue;
      const diff = Math.abs(target - p.at);
      if (diff <= best) {
        best = diff;
        closest = p;
      }
    }
    if (closest) snapped ??= closest.at;
    return closest;
  });
  if (snapped !== undefined) return { hits, at: snapped, x: box.x(snapped) };
}

export function bars(model, box) {
  const groups = new Set();
  for (const line of model.series)
    for (const p of line.points)
      if (p.at >= model.start && p.at <= model.end && p.value !== null) groups.add(p.at);
  const times = [...groups].sort((a, b) => a - b).filter((_, i) => i % Math.ceil(groups.size / 48) === 0);
  if (!times.length) return [];
  const group = Math.max(4, box.w / times.length);
  const inner = Math.max(2, (group * 0.78) / model.series.length);
  const result = [];
  for (const [i, t] of times.entries()) {
    model.series.forEach((line, j) => {
      const p = line.points.find((pt) => pt.at === t);
      if (p?.value == null) return;
      const height = Math.max(1, box.bottom - box.y(p.value));
      const left = box.left + (i + 0.11) * group + j * inner;
      result.push({
        left,
        top: box.bottom - height,
        width: Math.max(1.5, inner - 1),
        height,
        color: line.color,
      });
    });
  }
  return result;
}
