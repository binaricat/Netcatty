// V1 metric charts are composed in the guest from generic stacks, text and
// local-coordinate drawing commands. No chart props travel to the host.
import { createElement as h, Fragment, memo, useCallback, useMemo, useState } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';
import { useSourceVariables } from './runtime.mjs';
import { themeVariables } from './styles-values.mjs';
import { rgba } from './layout.mjs';
import { DrawingSurface } from './drawing-surface.mjs';
import { drawing } from './drawing.mjs';
import {
  bars,
  formatClockTime,
  formatMetricValue,
  geometry,
  hoverSnapshot,
  metricModel,
} from './metric-chart-model.mjs';

const cover = { absolute: true, left: 0, top: 0, right: 0, bottom: 0 };
const defaults = themeVariables();
function palette(vars) {
  const token = (name) => rgba('hsl(' + vars?.[name] + ')') ?? rgba('hsl(' + defaults[name] + ')');
  return {
    background: token('--background'),
    foreground: token('--foreground'),
    muted: token('--muted-foreground'),
    border: token('--border'),
    popover: token('--popover'),
    series: (value) =>
      rgba(value) ?? token(value === 'hsl(var(--primary))' ? '--primary' : '--muted-foreground'),
  };
}
const opacity = (color, value) => color - (color % 256) + Math.round(255 * value);
const rounded = (v) => Number(v.toFixed(2));

function entry(s, i, colors, snapshot) {
  const value = snapshot ? snapshot.hits[i]?.value : s.latestValue;
  return h(
    Stack,
    {
      key: i,
      direction: 'row',
      align: 'center',
      justify: snapshot ? 'between' : 'start',
      gap: 6,
      layout: { minWidth: 0 },
    },
    h(Stack, {
      layout: { width: 8, height: 8, flexShrink: 0, radiusPx: 4, backgroundRgba: colors.series(s.color) },
    }),
    h(
      Text,
      {
        fontSize: 11,
        noWrap: true,
        truncate: true,
        colorRgba: colors.muted,
        layout: { minWidth: 0, flexGrow: snapshot ? 1 : 0 },
      },
      s.label,
    ),
    h(
      Text,
      {
        fontSize: 11,
        noWrap: true,
        variant: 'mono',
        weight: snapshot ? 'medium' : undefined,
        colorRgba: colors.foreground,
        layout: { flexShrink: 0 },
      },
      formatMetricValue(value, s.unit),
    ),
  );
}

function plotLine(line, model, box, colors, i) {
  const color = colors.series(line.color);
  const fill = model.variant === 'area' || model.spark;
  // A complete continuous trace needs <=362 samples after bucketing.
  // Bound fragmented input per line too, preserving the newest complete
  // segments, never drawing a line across missing readings.
  const paths = [];
  let used = 0;
  for (let j = line.runs.length - 1; j >= 0; j--) {
    const run = line.runs[j];
    if (run.length < 2) continue;
    used += run.length * 2 * (fill ? 2 : 1) + (fill ? 4 : 0);
    if (used > 3072 || paths.length >= (fill ? 64 : 128)) break;
    const path = [];
    for (const p of run) path.push(rounded(box.x(p.at)), rounded(box.y(p.value)));
    paths.push(path);
  }
  if (!paths.length) return null;
  paths.reverse();
  const pen = drawing();
  // SVG uses objectBoundingBox, so each uninterrupted area fades from its
  // own highest point to the baseline, independently of adjacent runs.
  if (fill) {
    const start = opacity(color, model.spark ? 0.28 : 0.24);
    const end = opacity(color, 0.01);
    for (const path of paths) pen.area(path, box.bottom, start, end);
  }
  for (const path of paths) pen.stroke(path, color, model.spark ? 1.5 : 1.75);
  return h(Stack, { key: i, layout: { ...cover, drawing: pen.build() } });
}

function label(text, colorRgba, left, top, width, textAlign, fontSize = 10) {
  return h(
    Text,
    {
      fontSize,
      lineHeight: 12,
      colorRgba,
      variant: fontSize === 10 ? 'mono' : undefined,
      noWrap: true,
      textAlign,
      layout: { absolute: true, left, top, width },
    },
    String(text),
  );
}

function ruleBounds(left, top, length, vertical) {
  return {
    absolute: true,
    left: left - (vertical ? 0.5 : 0),
    top: top - (vertical ? 0 : 0.5),
    width: vertical ? 1 : length,
    height: vertical ? length : 1,
  };
}

// Keep one two-point path for the entire rule, even in wide viewports.
// Fall back to a solid border above the maximum supported dash count.
const Rule = memo(function Rule({ left, top, length, color, dash, gap, vertical }) {
  if (dash && length <= 2048 * (dash + gap)) {
    // Use the same plot origin as the series. A one-pixel layout box
    // rounds its offset before painting and shifts fractional guides.
    const points = vertical ? [left, top, left, top + length] : [left, top, left + length, top];
    const path = drawing().stroke(points, color, 1, [dash, gap]).build();
    return h(Stack, { layout: { ...cover, drawing: path } });
  }
  const layout = ruleBounds(left, top, length, vertical);
  layout.border = vertical ? 'left' : 'top';
  layout.borderRgba = color;
  return h(Stack, { layout });
});

function plot(model, colors, width, emptyText) {
  const box = geometry(model, width);
  // V1 anchors ticks to the plot. The minimum scale span used for sample
  // coordinates must not squeeze all three ticks together for tiny ranges.
  const ys = model.axes ? [box.top, box.top + box.h / 2, box.bottom] : [];
  const xs = model.axes ? [model.start, model.start + (model.end - model.start) / 2, model.end] : [];
  return h(
    Stack,
    { key: 'plot', layout: cover },
    model.grid &&
      ys.map((y, i) =>
        h(Rule, {
          key: i,
          left: box.left,
          top: y,
          length: box.w,
          color: opacity(colors.border, 0.55),
          dash: i === 2 ? 0 : 2,
          gap: 3,
        }),
      ),
    model.thresholds.map(({ value, label: text, tone }, i) => {
      if (value < model.min || value > model.max) return null;
      const y = box.y(value);
      const color = tone === 'critical' ? 0xf43f5eff : 0xf59e0bff;
      return h(
        Fragment,
        { key: i },
        h(Rule, { left: box.left, top: y, length: box.w, color: opacity(color, 0.75), dash: 4, gap: 3 }),
        text && !model.spark
          ? label(text, color, box.left, Math.max(box.top, y - 12), box.w - 2, 'right', 9)
          : null,
      );
    }),
    model.variant === 'bar'
      ? bars(model, box).map(({ color, ...bounds }, i) =>
          h(Stack, {
            key: i,
            layout: {
              absolute: true,
              ...bounds,
              radiusPx: 1.5,
              backgroundRgba: opacity(colors.series(color), 0.85),
            },
          }),
        )
      : model.series.map((line, i) => plotLine(line, model, box, colors, i)),
    ys.map((y, i) =>
      h(Fragment, { key: i }, label(box.labels[i], colors.muted, 0, y - 6, box.left - 6, 'right')),
    ),
    xs.map((v, i) =>
      h(
        Fragment,
        { key: i },
        label(
          formatClockTime(v),
          colors.muted,
          box.left + (i * (box.w - 54)) / 2,
          model.plotHeight - 14,
          54,
          ['left', 'center', 'right'][i],
        ),
      ),
    ),
    !model.hasData && !model.spark
      ? h(
          Stack,
          { layout: cover, align: 'center', justify: 'center' },
          h(Text, { fontSize: 12, colorRgba: colors.muted }, emptyText ?? 'Waiting for samples...'),
        )
      : null,
  );
}

function overlay(model, colors, width, pointer) {
  const box = geometry(model, width);
  const snap = hoverSnapshot(model, box, pointer);
  if (!snap && model.variant === 'bar') return null;
  const pen = drawing();
  for (const [i, line] of model.series.entries()) {
    const p = snap ? snap.hits[i] : line.runs.at(-1)?.at(-1);
    if (!p) continue;
    const xy = [box.x(p.at), box.y(p.value)];
    if (snap) pen.dots(xy, colors.background, 4.25);
    pen.dots(xy, colors.series(line.color), snap ? 2.75 : model.spark ? 2 : 2.5);
  }
  const commands = pen.build();
  if (!snap) return { commands };
  const left = Math.max(4, snap.x > width * 0.62 ? snap.x - 168 : Math.min(width - 164, snap.x + 10));
  return h(
    Stack,
    { key: 'overlay', layout: cover },
    h(Rule, {
      left: snap.x,
      top: box.top,
      length: box.h,
      color: opacity(colors.muted, 0.55),
      dash: 2,
      gap: 2,
      vertical: true,
    }),
    h(Stack, { layout: { ...cover, drawing: commands } }),
    h(
      Stack,
      {
        direction: 'col',
        gap: 2,
        layout: {
          absolute: true,
          top: 4,
          left,
          minWidth: 140,
          maxWidth: 200,
          radiusPx: 6,
          border: 'all',
          borderRgba: opacity(colors.border, 0.8),
          backgroundRgba: opacity(colors.popover, 0.95),
          shadow: { x: 0, y: 4, blur: 6, spread: -1, colorRgba: 0x0000001a },
          px: 10,
          py: 6,
        },
      },
      h(
        Text,
        { fontSize: 10, variant: 'mono', colorRgba: colors.muted, layout: { mb: 2 } },
        formatClockTime(snap.at),
      ),
      model.series.map((line, i) => entry(line, i, colors, snap)),
    ),
  );
}

export function PluginMetricChart(props) {
  const vars = useSourceVariables();
  const colors = useMemo(() => palette(vars), [vars]);
  const model = useMemo(() => metricModel(props), [props]);
  const [pointer, setPointer] = useState(null);
  const draw = useCallback(
    ({ width }) => plot(model, colors, width, props.emptyText),
    [model, colors, props.emptyText],
  );
  const active = model.hasData && model.interactive;
  return h(
    Stack,
    {
      direction: 'col',
      layout: { width: '100%', height: model.height, minWidth: 0, flexShrink: 0, clip: true },
    },
    model.legend
      ? h(
          Stack,
          {
            direction: 'row',
            align: 'center',
            gap: 12,
            layout: { height: 24, px: 4, clip: true, flexShrink: 0 },
          },
          model.series.map((line, i) => entry(line, i, colors)),
        )
      : null,
    model.hasData || !model.spark || model.axes || model.thresholds.length
      ? h(DrawingSurface, {
          height: model.plotHeight,
          draw,
          overlay: ({ width }) => overlay(model, colors, width, pointer),
          onPointerMove: active ? ({ x }) => setPointer(x) : undefined,
          onMouseLeave: active ? () => setPointer(null) : undefined,
        })
      : null,
  );
}
