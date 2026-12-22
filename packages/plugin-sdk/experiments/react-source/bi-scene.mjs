// One display list for painting, hit testing and export. No browser or DOM.
import { colorHex } from './styles-colors.mjs';
import { themeVariables } from './styles-values.mjs';
import { linear } from './drawing.mjs';
import {
  formatBiValue as format,
  isDatumMatched,
  niceDomain,
  resolveColor,
  truncateLabel,
} from './bi-model.mjs';

export function rgba(color, variables) {
  const css = color.replace(/var\((--[a-z-]+)\)/g, (_, name) => variables[name] ?? '0 0% 50%');
  const hex = colorHex(css) ?? '#64748b';
  return parseInt(hex.slice(1).padEnd(8, 'f'), 16);
}

const opacity = (c, a) => ((c & 0xffffff00) | Math.round(255 * a)) >>> 0;
const rect = (x, y, w, h) => [x, y, x + w, y, x + w, y + h, x, y + h];
function contains(p, x, y) {
  let inside = false;
  for (let i = 0, j = p.length - 2; i < p.length; j = i, i += 2) {
    if (p[i + 1] > y !== p[j + 1] > y && x < ((p[j] - p[i]) * (y - p[i + 1])) / (p[j + 1] - p[i + 1]) + p[i])
      inside = !inside;
  }
  return inside;
}
export function hitTest(scene, { x, y }) {
  for (let i = scene.hits.length - 1; i >= 0; i--) {
    const { points: p, radius: r, detail } = scene.hits[i];
    if (r ? (p[0] - x) ** 2 + (p[1] - y) ** 2 <= r * r : contains(p, x, y)) return detail;
  }
}

export function chartScene(model, width, variables = themeVariables('light')) {
  const { series, categories, height, type, palette, showDataLabels, activeFilter } = model;
  const commands = [],
    labels = [],
    hits = [];
  const scene = { width, height, commands, labels, hits };
  const color = (c) => rgba(c, variables);
  const muted = color('hsl(var(--muted-foreground))'),
    fg = color('hsl(var(--foreground))');
  const border = color('hsl(var(--border))');
  const fill = (points, colorRgba) => commands.push({ kind: 'fill', points, colorRgba });
  const line = (points, colorRgba = border, size = 1) =>
    commands.push({ kind: 'stroke', points, colorRgba, size });
  function label(x, y, text, align = 'center', colorRgba = muted, fontSize = 10, textRotationDeg = 0) {
    if (!text || labels.length >= 768) return;
    const w = Math.min(
      width,
      Math.ceil([...String(text)].reduce((s, c) => s + (c.codePointAt(0) > 255 ? 1.1 : 0.69), 0) * fontSize) +
        5,
    );
    const left = x - (align === 'right' ? w : align === 'center' ? w / 2 : 0);
    labels.push({
      x: textRotationDeg ? left : Math.max(0, Math.min(width - w, left)),
      y: y - fontSize * (textRotationDeg ? 1 : 0.65),
      ...(textRotationDeg ? { textRotationDeg } : {}),
      text: String(text),
      width: w,
      textAlign: align,
      fontSize,
      colorRgba,
    });
  }
  function datum(s, i, points, radius, extra) {
    const category = extra?.label || categories[i] || '#' + (i + 1);
    const detail = {
      seriesIndex: s.index,
      seriesName: s.name,
      datumIndex: i,
      category,
      value: extra?.y ?? s.data[i],
    };
    if (extra) Object.assign(detail, { x: extra.x, y: extra.y });
    hits.push({ points, radius, detail });
    return isDatumMatched(activeFilter, s.index, i, category);
  }
  function dot(points, c, r) {
    const last = commands.at(-1);
    if (last?.kind === 'dots' && last.colorRgba === c && last.size === r && last.points.length < 4096)
      last.points.push(...points);
    else commands.push({ kind: 'dots', points: points.slice(), colorRgba: c, size: r });
  }
  const primary = series[0];
  if (!primary) return scene;
  if (type === 'pie' || type === 'donut' || type === 'funnel') {
    const slices = categories.map((cat, i) => ({
      cat,
      i,
      value: Math.max(0, primary.data[i] ?? 0),
      c: color(resolveColor(undefined, palette, i)),
    }));
    if (type === 'funnel') {
      const max = Math.max(1e-9, ...slices.map((s) => s.value));
      const left = 24 + Math.min(140, Math.round(width * 0.26)),
        w = Math.max(80, width - left - 106),
        cx = left + w / 2;
      const h = Math.max(20, (height - 28) / slices.length);
      for (const { cat, i, value, c } of slices) {
        const y = 14 + i * h;
        if (y >= height) break;
        const a = (w * Math.max(0.14, value / max)) / 2;
        const b =
          i + 1 < slices.length
            ? (w * Math.max(0.12, slices[i + 1].value / max)) / 2
            : Math.max(w * 0.05, a * 0.78);
        const p = [cx - a, y, cx + a, y, cx + b, y + h - 3, cx - b, y + h - 3];
        fill(p, datum(primary, i, p) ? c : opacity(c, 0.3));
        label(left - 10, y + h / 2, truncateLabel(cat, 16), 'right', fg, 11);
        label(left + w + 8, y + h / 2, format(value, primary.format, primary.currency), 'left', fg);
        label(cx, y + h / 2, ((value / max) * 100).toFixed(1) + '%', 'center', 0xffffffff);
      }
      return scene;
    }
    const total = slices.reduce((n, s) => n + s.value, 0);
    const side = width >= 380,
      cx = width * (side ? 0.34 : 0.5),
      cy = height / 2,
      r = Math.max(36, Math.min(cx - 24, cy - 20, 128));
    const inner = type === 'donut' ? r * model.ratio : 0;
    let start = -Math.PI / 2,
      row = 0;
    for (const { cat, i, value, c } of slices) {
      if (!value) continue;
      const angle = (2 * Math.PI * value) / total,
        n = Math.max(2, Math.ceil((angle * r) / 3)),
        p = [];
      const arc = (j, d) =>
        p.push(cx + Math.cos(start + (angle * j) / n) * d, cy + Math.sin(start + (angle * j) / n) * d);
      for (let j = 0; j <= n; j++) arc(j, r);
      if (inner) for (let j = n; j >= 0; j--) arc(j, inner);
      else p.push(cx, cy);
      fill(p, datum(primary, i, p) ? c : opacity(c, 0.3));
      if (showDataLabels && angle > 0.2)
        label(
          cx + Math.cos(start + angle / 2) * (r + inner) * 0.55,
          cy + Math.sin(start + angle / 2) * (r + inner) * 0.55,
          Math.round((value / total) * 100) + '%',
          'center',
          0xffffffff,
        );
      if (side && row * 20 + 25 < height) {
        const x = width * 0.66,
          y = 20 + 20 * row++;
        fill(rect(x, y - 4, 8, 8), c);
        label(x + 14, y, truncateLabel(cat, Math.max(5, Math.floor((width - x - 78) / 7))), 'left', fg, 11);
        label(width - 12, y, ((value / total) * 100).toFixed(1) + '%', 'right');
        hits.push({ points: rect(x, y - 9, width - x, 18), detail: hits.at(-1).detail });
      }
      start += angle;
    }
    if (inner && total) label(cx, cy, format(total, primary.format, primary.currency), 'center', fg, 14);
    return scene;
  }
  const horizontal = type === 'horizontal-bar',
    combo = type === 'combo',
    scatter = type === 'scatter';
  const stacked = type === 'stacked-bar',
    hasRight = combo && series.some((s) => s.yAxis === 'right');
  const left = horizontal
    ? Math.min(148, Math.max(84, Math.round(width * 0.24)))
    : model.yAxisLabel
      ? 64
      : 52;
  const right = width - (hasRight ? (model.yAxisRightLabel ? 64 : 52) : 16);
  const rotateX = !horizontal && !scatter && categories.length > Math.max(6, Math.floor((right - left) / 62));
  const padBottom = horizontal
    ? model.xAxisLabel
      ? 36
      : 24
    : rotateX
      ? model.xAxisLabel
        ? 68
        : 54
      : model.xAxisLabel
        ? 44
        : 30;
  const top = 14,
    bottom = height - padBottom;
  const count = Math.max(1, categories.length);
  // One stroke replaces up to thousands of tiny circles. Leave room for
  // other drawings in the same view, including multi-card dashboards.
  let remaining = 2048;
  const grid = (x, y, length, vertical, ink, solid = false) => {
    const marks = Math.ceil(length / 5);
    const points = [x, y, vertical ? x : x + length, vertical ? y + length : y];
    if (solid || marks > remaining || marks <= 0) return line(points, ink);
    remaining -= marks;
    commands.push({ kind: 'stroke', points, colorRgba: ink, size: 1, dash: [2, 3] });
  };
  const axis = (s) => (hasRight && s.yAxis === 'right' ? 1 : 0);
  const limits = [
    [0, 0],
    [0, 0],
  ];
  let xmin = Infinity,
    xmax = -Infinity;
  const sums = categories.map(() => [0, 0]);
  for (const s of series) {
    const d = limits[axis(s)];
    if (scatter) {
      for (const { x, y } of s.points) {
        xmin = Math.min(xmin, x);
        xmax = Math.max(xmax, x);
        d[0] = Math.min(y, d[0]);
        d[1] = Math.max(y, d[1]);
      }
      continue;
    }
    for (let i = 0; i < categories.length; i++) {
      const v = s.data[i];
      if (v == null) continue;
      const val = stacked ? (sums[i][v < 0 ? 0 : 1] += v) : v;
      d[0] = Math.min(val, d[0]);
      d[1] = Math.max(val, d[1]);
    }
  }
  const scales = limits.slice(0, hasRight ? 2 : 1).map(([min, max], i) => {
    const d = niceDomain(min, max);
    const scale = linear([d.min, d.max], horizontal ? [left, right] : [bottom, top]);
    const source = series.find((s) => axis(s) === i);
    for (const tick of d.ticks) {
      const at = scale(tick),
        text = format(tick, source?.format, source?.currency);
      if (!i && model.showGrid)
        grid(
          horizontal ? at : left,
          horizontal ? top : at,
          horizontal ? bottom - top : right - left,
          horizontal,
          opacity(border, tick === 0 ? 0.9 : 0.6),
          tick === 0 && !scatter,
        );
      if (horizontal) label(at, bottom + 14, text);
      else label(i ? right + 8 : left - 8, at, text, i ? 'left' : 'right');
    }
    return scale;
  });
  label((left + right) / 2, height - 9, model.xAxisLabel);
  if (!horizontal) label(14, (top + bottom) / 2, model.yAxisLabel, 'center', muted, 10, -90);
  if (hasRight) label(width - 12, (top + bottom) / 2, model.yAxisRightLabel, 'center', muted, 10, 90);
  if (scatter) {
    if (!Number.isFinite(xmin)) return scene;
    const d = niceDomain(xmin, xmax, false),
      sx = linear([d.min, d.max], [left, right]);
    for (const tick of d.ticks) {
      const x = sx(tick);
      if (model.showGrid) grid(x, top, bottom - top, true, opacity(border, 0.45));
      label(x, bottom + 14, format(tick));
    }
    for (const s of series) {
      const c = color(s.color);
      s.points.forEach((pt, i) => {
        const p = [sx(pt.x), scales[0](pt.y)];
        dot(p, opacity(c, datum(s, i, p, pt.size + 2, pt) ? 0.8 : 0.2), pt.size);
      });
    }
    return scene;
  }
  const band = (horizontal ? bottom - top : right - left) / count;
  const edgeAligned = (type === 'line' || type === 'area') && count > 1;
  const center = (i) =>
    edgeAligned ? left + (i / (count - 1)) * (right - left) : (horizontal ? top : left) + band * (i + 0.5);
  const maxTicksX = Math.max(2, Math.floor((right - left) / (rotateX ? 34 : 68)));
  const stride = Math.max(1, Math.ceil(horizontal ? 15 / band : count / maxTicksX));
  categories.forEach((cat, i) => {
    if (i % stride && (horizontal || i !== count - 1)) return;
    if (horizontal) label(left - 9, center(i), truncateLabel(cat, 18), 'right');
    else if (rotateX) label(center(i), bottom + 14, truncateLabel(cat, 14), 'right', muted, 10, -35);
    else label(center(i), bottom + 11, truncateLabel(cat, 16));
  });
  const isBar = (s) => horizontal || stacked || type === 'bar' || (combo && s.renderAs === 'bar');
  const bars = series.filter(isBar);
  // Center the painted group, excluding the trailing gap. Stacked
  // segments share their exact edges and do not have a gap.
  const countBars = Math.max(1, bars.length);
  const group = Math.min(band * 0.72, horizontal ? 34 : stacked ? 48 : 64);
  const step = horizontal ? Math.max(4, group / countBars) : Math.max(4.5, group / countBars);
  const extent = stacked ? group : Math.max(3, step - 1.5);
  const span = stacked ? group : step * countBars - (horizontal ? 0 : 1.5);
  const base = categories.map(() => [0, 0]);
  bars.forEach((s, j) => {
    const scale = scales[axis(s)],
      c = color(s.color);
    categories.forEach((_, i) => {
      const v = s.data[i];
      if (v == null) return;
      const sign = v < 0 ? 0 : 1,
        from = stacked ? base[i][sign] : 0;
      if (stacked) base[i][sign] += v;
      const a = scale(from),
        b = scale(from + v),
        pos = center(i) - span / 2 + (stacked ? 0 : j * step);
      const start = Math.min(a, b),
        length = Math.max(1.5, Math.abs(a - b));
      const p = horizontal ? rect(start, pos, length, extent) : rect(pos, start, extent, length);
      fill(p, opacity(c, datum(s, i, p) ? 0.88 : 0.28));
      if (showDataLabels)
        label(
          horizontal ? b + 5 : pos + extent / 2,
          horizontal ? pos + extent / 2 : b - 7,
          format(v, s.format, s.currency),
          horizontal ? 'left' : 'center',
          fg,
        );
    });
  });
  for (const s of series.filter((s) => !isBar(s))) {
    const c = color(s.color),
      scale = scales[axis(s)];
    const area = type === 'area' || (combo && s.renderAs === 'area');
    // Budget for two coordinates per marker, plus both the fill and stroke
    // on area series. Gaps only shorten runs. Reduce intermediate curve
    // samples rather than dropping data or rejecting the entire view.
    const samples = Math.max(1, Math.floor((64000 / series.length / count - 2) / (area ? 4 : 2)));
    let segment = [];
    function flush() {
      if (segment.length > 2) {
        const path = model.smooth ? smoothPath(segment, samples) : segment;
        if (area) fill([...path, path.at(-2), scale(0), path[0], scale(0)], opacity(c, 0.14));
        line(path, c, 2);
      }
      segment = [];
    }
    categories.forEach((_, i) => {
      const v = s.data[i];
      if (v == null) {
        flush();
        return;
      }
      segment.push(center(i), scale(v));
    });
    flush();
    categories.forEach((_, i) => {
      const v = s.data[i];
      if (v == null) return;
      const p = [center(i), scale(v)],
        match = datum(s, i, p, 7);
      if (count <= 24) {
        const ring = color('hsl(var(--card))');
        dot(p, match ? ring : opacity(ring, 0.25), 3.75);
        dot(p, match ? c : opacity(c, 0.25), 2.25);
      } else if (!match || showDataLabels) dot(p, match ? c : opacity(c, 0.25), 3);
      if (showDataLabels) label(p[0], p[1] - 10, format(v, s.format, s.currency), 'center', fg);
    });
  }
  return scene;
}

// Flatten a smooth segment with a bounded number of samples per interval.
function smoothPath(p, samples) {
  const out = p.slice(0, 2),
    n = Math.min(samples, 8, Math.floor(4000 / p.length));
  for (let i = 2; i < p.length; i += 2) {
    for (let j = 1; j <= n; j++) {
      const t = j / n,
        u = t * t * (3 - 2 * t);
      out.push(p[i - 2] + t * (p[i] - p[i - 2]), p[i - 1] + u * (p[i + 1] - p[i - 1]));
    }
  }
  return out;
}
