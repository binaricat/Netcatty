import { createElement as h, useMemo, useEffect, useState, useRef } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';
import { createSourceElement as el, useSourceVariables } from './runtime.mjs';
import { chartModel, formatBiValue } from './bi-model.mjs';
import { chartScene, hitTest, rgba } from './bi-scene.mjs';
import { canExportPng, drawingPng, exportPaths } from './drawing-export.mjs';
import { localPoint } from './drawing.mjs';

const clip = { absolute: true, top: 0, left: 0, right: 0, bottom: 0, clip: true };
export function batches(commands) {
  const groups = [];
  let batch = [],
    used = 0,
    total = 0;
  for (const cmd of commands) {
    if (batch.length >= 128 || used + cmd.points.length > 16384) {
      groups.push(batch);
      batch = [];
      used = 0;
    }
    used += cmd.points.length;
    total += cmd.points.length;
    if (total > 65536) throw new RangeError('Chart exceeds the drawing limit');
    batch.push(cmd);
  }
  if (batch.length) groups.push(batch);
  return groups;
}
const hex = (c) => '#' + c.toString(16).padStart(8, '0');
const escape = (text) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
export function chartSvg(scene) {
  const { width, height, commands, labels } = scene;
  const parts = [
    '<svg xmlns="http://www.w3.org/2000/svg" width="' +
      width +
      '" height="' +
      height +
      '" viewBox="0 0 ' +
      width +
      ' ' +
      height +
      '">',
  ];
  let gradientId = 0;
  for (const { kind, ink: c, points, size, dash, endInk } of exportPaths(commands)) {
    if (kind === 'dots') {
      for (let i = 0; i < points.length; i += 2)
        parts.push(
          '<circle cx="' + points[i] + '" cy="' + points[i + 1] + '" r="' + size + '" fill="' + c + '"/>',
        );
    } else {
      const pts = points.map((n) => Number(n.toFixed(2))).join(' ');
      if (kind === 'stroke') {
        const pattern = dash ? ` stroke-dasharray="${dash[0]} ${dash[1]}"` : '';
        parts.push(`<polyline points="${pts}" fill="none" stroke="${c}" stroke-width="${size}"${pattern}/>`);
      } else {
        let fill = c;
        if (endInk !== undefined) {
          const id = 'gradient-' + gradientId++;
          parts.push(
            `<defs><linearGradient id="${id}" x1="0%" y1="0%" x2="0%" y2="100%">`,
            `<stop offset="0" stop-color="${c}"/><stop offset="1" stop-color="${endInk}"/>`,
            '</linearGradient></defs>',
          );
          fill = `url(#${id})`;
        }
        parts.push(`<polygon points="${pts}" fill="${fill}"/>`);
      }
    }
  }
  for (const l of labels) {
    const a = l.textAlign === 'center' ? 'middle' : l.textAlign === 'right' ? 'end' : 'start';
    const x = l.x + l.width * (a === 'middle' ? 0.5 : a === 'end' ? 1 : 0);
    const angle = l.textRotationDeg;
    if (angle !== undefined && (!Number.isFinite(angle) || Math.abs(angle) > 180))
      throw new RangeError('Invalid text rotation');
    const transform = angle ? ` transform="rotate(${angle} ${x} ${l.y + l.fontSize})"` : '';
    parts.push(
      '<text' +
        transform +
        ' x="' +
        x +
        '" y="' +
        (l.y + l.fontSize) +
        '" text-anchor="' +
        a +
        '" fill="' +
        hex(l.colorRgba) +
        '" font-family="sans-serif" font-size="' +
        l.fontSize +
        '">' +
        escape(l.text) +
        '</text>',
    );
  }
  return parts.join('') + '</svg>';
}

function paint(scene, inset) {
  if (!scene) return null;
  return h(
    Stack,
    { layout: { ...clip, left: inset, right: inset } },
    batches(scene.commands).map((drawing, i) => h(Stack, { key: i, layout: { ...clip, drawing } })),
    scene.labels.map(({ x, y, text, width, ...style }, i) =>
      h(Text, { key: i, ...style, noWrap: true, layout: { absolute: true, left: x, top: y, width } }, text),
    ),
  );
}
function tooltip(hover, scene, model) {
  if (!hover || hover.scene !== scene) return null;
  const { x, y, detail } = hover;
  const s = model.series.find((s) => s.index === detail.seriesIndex);
  if (!s) return null;
  const width = Math.min(scene.width, 186);
  const left = x + width + 12 > scene.width ? Math.max(0, x - width - 12) : x + 12;
  return h(
    Stack,
    {
      layout: {
        absolute: true,
        left,
        top: Math.min(y + 8, scene.height - 54),
        width,
        surface: 'background',
        border: 'all',
        radius: 'md',
        px: 8,
        py: 6,
      },
    },
    h(Text, { fontSize: 11, noWrap: true }, detail.category),
    h(
      Text,
      { fontSize: 11, noWrap: true },
      s.name + '  ' + formatBiValue(detail.value, s.format, s.currency),
    ),
  );
}

export function PluginBiChart(p) {
  const variables = useSourceVariables();
  const [hidden, setHidden] = useState(() => new Set());
  const [hover, setHover] = useState(null);
  const pressed = useRef(null);
  const [box, setBox] = useState(null);
  const model = useMemo(() => chartModel(p), [p]);
  const filtered = useMemo(
    () => ({ ...model, series: model.series.filter((s) => !hidden.has(s.id)) }),
    [model, hidden],
  );
  // The original full-width SVG centers a viewBox two pixels narrower
  // than its measured slot. Preserve the native fit in very narrow panes.
  const inset = box?.width >= 242 ? 1 : 0;
  const scene = useMemo(
    () => (box?.width > 0 ? chartScene(filtered, box.width - 2 * inset, variables) : null),
    [filtered, box?.width, inset, variables],
  );
  const base = useMemo(() => paint(scene, inset), [scene, inset]);
  useEffect(() => {
    pressed.current = null;
    setHover((old) => (old?.scene === scene ? old : null));
  }, [scene]);
  useEffect(() => {
    setHidden((old) => {
      if (!old.size) return old;
      const ids = new Set(model.series.map((s) => s.id));
      return [...old].some((id) => !ids.has(id)) ? new Set([...old].filter((id) => ids.has(id))) : old;
    });
  }, [model]);
  function pointAt(e) {
    if (!scene || !box) return;
    const p = localPoint(e, box);
    if (!p) return;
    const detail = hitTest(scene, { x: p.x - inset, y: p.y });
    if (detail) return { ...p, detail, scene };
  }
  const legend =
    p.showLegend !== false && model.series.length > 1 && !['pie', 'donut', 'funnel'].includes(model.type);
  const empty = scene && !scene.hits.length;
  const exportable = p.exportable !== false && scene && !empty;
  const svg = exportable && p.onExportSvg;
  const png = exportable && p.onExportPng && canExportPng();
  const file =
    (model.title || '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 48) || 'bi-' + model.type;
  const busy = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  async function exportPng() {
    if (busy.current || !mounted.current) return;
    busy.current = true;
    const suggestedName = file + '.png';
    try {
      let dataUrl;
      const backgroundRgba = rgba('hsl(var(--card))', variables);
      try {
        dataUrl = await drawingPng(scene, { backgroundRgba });
      } catch {
        // Retry at logical resolution when double resolution exceeds the budget.
        if (!mounted.current) return;
        try {
          dataUrl = await drawingPng(scene, { backgroundRgba, scale: 1 });
        } catch {
          // Fall back to returning suggestedName without a pre-rendered data URL.
        }
      }
      if (mounted.current)
        p.onExportPng({ suggestedName, downloadedByHost: false, ...(dataUrl ? { dataUrl } : {}) });
    } finally {
      busy.current = false;
    }
  }
  const ink = rgba('hsl(var(--muted-foreground))', variables);
  const download = [
    [5.5, 1, 5.5, 7],
    [3, 4.5, 5.5, 7, 8, 4.5],
    [1, 6, 1, 9, 10, 9, 10, 6],
  ].map((points) => ({ kind: 'stroke', colorRgba: ink, size: 1, points }));
  const exportButton = (label, onClick) =>
    el(
      'button',
      {
        type: 'button',
        title: 'Export ' + label,
        style: {
          display: 'inline-flex',
          alignItems: 'center',
          gap: 4,
          fontWeight: 500,
          fontSize: 10.5,
          color: 'hsl(var(--muted-foreground))',
          padding: '3px 6px',
          height: 24,
        },
        onClick,
      },
      h(Stack, { layout: { width: 11, height: 11, drawing: download } }),
      label,
    );
  return h(
    Stack,
    {
      layout: {
        // The original widget is clipped to its containing slot. A
        // definite height constrains the frame, not the plot coordinates.
        width: '100%',
        height: '100%',
        minWidth: 0,
        minHeight: 0,
        clip: true,
        backgroundRgba: rgba('hsl(var(--card))', variables),
      },
    },
    (model.title || model.subtitle || svg || png) &&
      h(
        Stack,
        { direction: 'row', align: 'center', gap: 4, layout: { px: 12, pt: 10, pb: 4, flexShrink: 0 } },
        h(
          Stack,
          { layout: { flex: 1, minWidth: 0 } },
          model.title && h(Text, { fontSize: 12, noWrap: true }, model.title),
          model.subtitle && h(Text, { fontSize: 11, noWrap: true, tone: 'muted' }, model.subtitle),
        ),
        svg &&
          exportButton('SVG', () => p.onExportSvg({ svg: chartSvg(scene), suggestedName: file + '.svg' })),
        png && exportButton('PNG', exportPng),
      ),
    legend &&
      h(
        Stack,
        {
          direction: 'row',
          align: 'center',
          gap: 12,
          rowGap: 4,
          wrap: true,
          layout: { px: 12, pb: 4, clip: true, flexShrink: 0 },
        },
        model.series.map((s) =>
          h(
            Stack,
            {
              key: s.index,
              direction: 'row',
              align: 'center',
              gap: 6,
              layout: { cursor: 'pointer', minWidth: 0, opacity: hidden.has(s.id) ? 0.4 : 1 },
              onClick: () =>
                setHidden((old) => {
                  const next = new Set(old);
                  if (next.has(s.id)) next.delete(s.id);
                  else next.add(s.id);
                  return next;
                }),
            },
            h(Stack, {
              layout: { width: 8, height: 8, radiusPx: 4, backgroundRgba: rgba(s.color, variables) },
            }),
            h(Text, { fontSize: 11, lineHeight: 11 * 1.45, tone: 'muted', noWrap: true, strikethrough: hidden.has(s.id) }, s.name),
          ),
        ),
      ),
    h(
      Stack,
      {
        layout: { width: '100%', height: model.height, clip: true, flexShrink: 0 },
        onMeasure({ left, top, width, height }) {
          setBox((b) =>
            b?.width === width && b.height === height && b.left === left && b.top === top
              ? b
              : { left, top, width, height },
          );
        },
        onPointermove: (_, e) => setHover(pointAt(e) ?? null),
        onMouseleave: () => setHover(null),
        onPointerdown: (_, e) => {
          pressed.current = pointAt(e)?.detail;
        },
        onPointercancel: () => {
          pressed.current = null;
        },
        onPointerup: (_, e) => {
          const before = pressed.current;
          pressed.current = null;
          if (before && pointAt(e)?.detail === before) p.onDatumClick?.(before);
        },
      },
      empty
        ? h(
            Stack,
            { justify: 'center', align: 'center', layout: clip },
            h(Text, { tone: 'muted', fontSize: 12 }, p.emptyText ?? 'No data available'),
          )
        : base,
      tooltip(hover, scene, model),
    ),
  );
}
