// Port of the V1 chart data limits, palettes, formatting and axis steps.
const MAX_SERIES = 12;
const MAX_CATEGORIES = 500;
const MAX_SCATTER_POINTS = 1500;
const MIN_HEIGHT = 160;
const MAX_HEIGHT = 640;
const DEFAULT_HEIGHT = 280;
const ALLOWED_TYPES = new Set([
  'bar',
  'horizontal-bar',
  'stacked-bar',
  'line',
  'area',
  'pie',
  'donut',
  'scatter',
  'funnel',
  'combo',
]);
const COLOR_MAP = {
  primary: 'hsl(var(--primary))',
  sky: '#0ea5e9',
  emerald: '#10b981',
  amber: '#f59e0b',
  violet: '#8b5cf6',
  rose: '#f43f5e',
  cyan: '#06b6d4',
  indigo: '#6366f1',
  teal: '#14b8a6',
  orange: '#f97316',
  slate: '#64748b',
  muted: 'hsl(var(--muted-foreground))',
};
const PALETTES = {
  default: [
    'primary',
    'emerald',
    'amber',
    'violet',
    'rose',
    'cyan',
    'indigo',
    'teal',
    'orange',
    'sky',
    'slate',
    'muted',
  ],
  categorical: [
    'sky',
    'emerald',
    'amber',
    'rose',
    'violet',
    'teal',
    'orange',
    'indigo',
    'cyan',
    'primary',
    'slate',
    'muted',
  ],
  cool: ['sky', 'cyan', 'teal', 'indigo', 'violet', 'emerald', 'primary', 'slate'],
  warm: ['amber', 'orange', 'rose', 'violet', 'emerald', 'sky', 'slate'],
  monochrome: ['primary', 'sky', 'indigo', 'slate', 'muted', 'cyan'],
};
const CURRENCY_SYMBOLS = {
  USD: '$',
  EUR: '€',
  GBP: '£',
  CNY: '¥',
  JPY: '¥',
  KRW: '₩',
  INR: '₹',
};
function clampText(value, maxLen) {
  if (typeof value !== 'string') return '';
  return value.trim().slice(0, maxLen);
}
function truncateLabel(text, maxChars) {
  if (text.length <= maxChars) return text;
  return `${text.slice(0, Math.max(1, maxChars - 1))}…`;
}
function resolveColor(explicit, palette, index) {
  if (explicit && Object.hasOwn(COLOR_MAP, explicit)) {
    return COLOR_MAP[explicit];
  }
  const cycle = PALETTES[palette] ?? PALETTES.default;
  return COLOR_MAP[cycle[index % cycle.length]];
}
export function formatBiValue(value, format = 'compact', currency = 'USD') {
  if (value == null || !Number.isFinite(value)) return '--';
  const abs = Math.abs(value);
  const sign = value < 0 ? '-' : '';
  if (format === 'percent') {
    const pct = abs <= 1 && abs > 0 ? value * 100 : value;
    return `${pct.toFixed(Math.abs(pct) >= 100 || pct === 0 ? 0 : 1)}%`;
  }
  if (format === 'ms') {
    if (abs >= 1000) return `${(value / 1000).toFixed(2)} s`;
    return `${Math.round(value)} ms`;
  }
  if (format === 'bytes') {
    if (abs >= 1024 ** 3) return `${(value / 1024 ** 3).toFixed(2)} GiB`;
    if (abs >= 1024 ** 2) return `${(value / 1024 ** 2).toFixed(1)} MiB`;
    if (abs >= 1024) return `${(value / 1024).toFixed(1)} KiB`;
    return `${Math.round(value)} B`;
  }
  const compactStr = (num) => {
    const a = Math.abs(num);
    const s = num < 0 ? '-' : '';
    if (a >= 1_000_000_000) return `${s}${(a / 1_000_000_000).toFixed(1)}B`;
    if (a >= 1_000_000) return `${s}${(a / 1_000_000).toFixed(1)}M`;
    if (a >= 10_000) return `${s}${(a / 1_000).toFixed(1)}K`;
    if (a >= 1_000) return `${s}${(a / 1_000).toFixed(2).replace(/\.?0+$/, '')}K`;
    if (Number.isInteger(num)) return String(num);
    return a >= 100 ? num.toFixed(0) : num.toFixed(2).replace(/\.?0+$/, '');
  };
  if (format === 'currency') {
    const iso = typeof currency === 'string' && /^[A-Z]{3}$/.test(currency) ? currency : 'USD';
    const sym = CURRENCY_SYMBOLS[iso] ?? `${iso} `;
    return `${sign}${sym}${compactStr(abs)}`;
  }
  if (format === 'number') {
    if (Number.isInteger(value)) return value.toLocaleString('en-US');
    return value.toLocaleString('en-US', { maximumFractionDigits: 2 });
  }
  return compactStr(value);
}
function niceDomain(minVal, maxVal, includeZero = true) {
  let lo = includeZero ? Math.min(0, minVal) : minVal;
  let hi = includeZero ? Math.max(0, maxVal) : maxVal;
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) {
    return { min: 0, max: 100, ticks: [0, 25, 50, 75, 100] };
  }
  if (lo === hi) {
    if (hi === 0) {
      hi = 100;
    } else if (hi > 0) {
      lo = includeZero ? 0 : hi * 0.8;
      hi = hi * 1.2;
    } else {
      lo = lo * 1.2;
      hi = includeZero ? 0 : hi * 0.8;
    }
  }
  const span = hi - lo;
  const rawStep = span / 4;
  const mag = 10 ** Math.floor(Math.log10(Math.max(rawStep, 1e-9)));
  const norm = rawStep / mag;
  const step = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
  const niceMin = Math.floor(lo / step) * step;
  const niceMax = Math.ceil(hi / step) * step;
  const ticks = [];
  for (let v = niceMin; v <= niceMax + step * 0.001 && ticks.length < 8; v += step) {
    ticks.push(Math.abs(v) < 1e-10 ? 0 : Number(v.toPrecision(10)));
  }
  return { min: niceMin, max: niceMax, ticks };
}
function sanitizeSeries(rawSeries, palette, defaultFormat, defaultCurrency) {
  if (!Array.isArray(rawSeries)) return [];
  return rawSeries
    .slice(0, MAX_SERIES)
    .filter((s) => Boolean(s && typeof s === 'object'))
    .map((s, idx) => {
      const data = Array.isArray(s.data)
        ? s.data.slice(0, MAX_CATEGORIES).map((v) => (typeof v === 'number' && Number.isFinite(v) ? v : null))
        : [];
      const points = [];
      if (Array.isArray(s.points)) {
        for (const pt of s.points.slice(0, MAX_SCATTER_POINTS)) {
          if (!pt || typeof pt !== 'object') continue;
          if (
            typeof pt.x !== 'number' ||
            !Number.isFinite(pt.x) ||
            typeof pt.y !== 'number' ||
            !Number.isFinite(pt.y)
          )
            continue;
          const rawSize = typeof pt.size === 'number' && Number.isFinite(pt.size) ? pt.size : 5;
          points.push({
            x: pt.x,
            y: pt.y,
            label: clampText(pt.label, 80),
            size: Math.max(3, Math.min(14, rawSize)),
          });
        }
      }
      const renderAs =
        s.renderAs === 'bar' || s.renderAs === 'line' || s.renderAs === 'area'
          ? s.renderAs
          : idx === 0
            ? 'bar'
            : 'line';
      const yAxis = s.yAxis === 'right' ? 'right' : 'left';
      return {
        index: idx,
        id: clampText(s.id, 80) || `series-${idx}`,
        name: clampText(s.name, 80) || `Series ${idx + 1}`,
        color: resolveColor(s.color, palette, idx),
        data,
        points,
        renderAs,
        yAxis,
        format: s.format ?? defaultFormat,
        currency: s.currency ?? defaultCurrency,
      };
    });
}
function isDatumMatched(filter, seriesIndex, datumIndex, category) {
  if (!filter) return true;
  if (filter.seriesIndex !== undefined && filter.seriesIndex !== seriesIndex) return false;
  if (filter.datumIndex !== undefined && filter.datumIndex !== datumIndex) return false;
  if (filter.category !== undefined && filter.category !== category) return false;
  return true;
}

export { niceDomain, resolveColor, truncateLabel, isDatumMatched };

export function chartModel(p) {
  const palette = Object.hasOwn(PALETTES, p.palette) ? p.palette : 'default';
  const type = ALLOWED_TYPES.has(p.type) ? p.type : 'bar';
  const series = sanitizeSeries(p.series, palette, p.valueFormat ?? 'compact', p.currency ?? 'USD');
  const categories =
    Array.isArray(p.categories) && p.categories.length
      ? p.categories.slice(0, MAX_CATEGORIES).map((c, i) => clampText(String(c ?? ''), 120) || '#' + (i + 1))
      : Array.from({ length: Math.max(0, ...series.map((s) => s.data.length)) }, (_, i) => '#' + (i + 1));
  const height = Number.isFinite(p.height)
    ? Math.max(MIN_HEIGHT, Math.min(MAX_HEIGHT, Math.round(p.height)))
    : DEFAULT_HEIGHT;
  return {
    type,
    series,
    categories,
    palette,
    height,
    title: clampText(p.title, 120),
    subtitle: clampText(p.subtitle, 200),
    xAxisLabel: clampText(p.xAxisLabel, 80),
    yAxisLabel: clampText(p.yAxisLabel, 80),
    yAxisRightLabel: clampText(p.yAxisRightLabel, 80),
    showGrid: p.showGrid !== false,
    showDataLabels: !!p.showDataLabels,
    smooth: !!p.smooth,
    activeFilter: p.activeFilter,
    ratio: Number.isFinite(p.donutInnerRatio) ? Math.max(0.45, Math.min(0.75, p.donutInnerRatio)) : 0.62,
  };
}
