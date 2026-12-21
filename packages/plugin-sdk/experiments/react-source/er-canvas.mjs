import { createElement as h, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Stack, Text } from '../../dist/hostReconciler.js';
import { buildStandaloneErSvg, erCardRects, erRelationLabelText, erTableKey, placeErRelationLabel } from '../../dist/erFormat.js';
import { createSourceElement as el, useSourceVariables } from './runtime.mjs';
import { rgba } from './layout.mjs';
import { DrawingSurface } from './drawing-surface.mjs';
import { localPoint } from './drawing.mjs';
import { shortcut } from './data-grid-values.mjs';
import { origin, positions, fit, zoomBy, visibleCards, tableAt, links, visibleEdges, relationAt, strokes, dots } from './er-geometry.mjs';
import { cardsInView, controls, hoverLabel } from './er-parts.mjs';

const empty = [];
const frame = { position: 'relative', width: '100%', height: '100%', overflow: 'hidden', minWidth: 0, minHeight: 0 };
const absolute = { absolute: true, left: 0, right: 0, top: 0, bottom: 0, clip: true };

function palette(vars) {
  const token = (key, alpha = 1) => 'hsl(' + vars['--' + key] + ' / ' + alpha + ')';
  return {
    background: rgba(token('background')), card: rgba(token('card')), foreground: rgba(token('card-foreground')),
    border: rgba(token('border')), primary: rgba(token('primary')), muted: rgba(token('muted-foreground')),
    rule: rgba(token('border', 0.45)), header: rgba(token('muted')), dots: rgba(token('border', 0.55)),
    curve: rgba(token('muted-foreground', 0.65)), popover: rgba(token('popover')), popoverText: rgba(token('popover-foreground')),
    svg: {
      background: token('background'), border: token('border'), card: token('card'),
      cardForeground: token('card-foreground'), primary: token('primary'), muted: token('muted'),
      mutedForeground: token('muted-foreground'),
    },
  };
}

function detail(table) {
  return { table: table.name, ...(table.schema ? { schema: table.schema } : {}) };
}

export function PluginErCanvas({
  tables = empty, relations = empty, className, style, onTableClick, onTableDoubleClick, onExportSvg, onShortcut,
}) {
  const vars = useSourceVariables();
  const colors = useMemo(() => palette(vars), [vars]);
  const [box, measure] = useState(null);
  const [selected, choose] = useState(null);
  const [hovered, hover] = useState(null);
  const [view, move] = useState(origin);
  const [dragging, setDragging] = useState(false);
  const drag = useRef(null);
  const signature = useMemo(() => JSON.stringify(tables.map(t => [erTableKey(t), t.x, t.y])), [tables]);
  const [layout, setLayout] = useState(() => ({ signature, pos: positions(tables, relations) }));
  const pos = useMemo(() => signature === layout.signature ? layout.pos : positions(tables, relations, layout.pos),
    [signature, layout, tables, relations]);
  const cards = useMemo(() => erCardRects(tables, pos), [tables, pos]);
  const visible = useMemo(() => visibleCards(tables, cards, view, box), [tables, cards, view, box]);
  const edges = useMemo(() => links(tables, relations), [tables, relations]);
  const paths = useMemo(() => visibleEdges(edges, pos, view, box), [edges, pos, view, box]);
  const lines = useMemo(() => strokes(paths, colors, view.zoom, selected, hovered),
    [paths, colors, view.zoom, selected, hovered]);
  const backdrop = useMemo(() => ({ width, height }) => ({ commands: dots(width, height, colors.dots) }), [colors.dots]);
  const hit = hovered && paths.find(path => path.link === hovered);
  const label = hit && placeErRelationLabel(erRelationLabelText(hit.link.rel), hit.x, hit.y, cards);
  const ready = !!box?.width && !!box?.height;
  function cancel() {
    drag.current = null;
    setDragging(false);
  }
  useLayoutEffect(() => {
    cancel();
    hover(null);
    if (layout.signature !== signature) setLayout({ signature, pos });
    if (selected && !Object.hasOwn(pos, selected)) choose(null);
    if (ready) move(fit(cards, box));
  }, [signature, ready]);

  function reset() {
    cancel();
    const initial = positions(tables, relations);
    setLayout({ signature, pos: initial });
    move(fit(erCardRects(tables, initial), box));
  }
  function scale(factor, p) {
    if (!ready) return;
    move(current => zoomBy(current, p?.x ?? box.width / 2, p?.y ?? box.height / 2, factor));
  }
  function local(fn) {
    if (!ready) return;
    return (_, event) => {
      const p = localPoint(event, box);
      if (p) fn(p, event);
    };
  }
  function down(p, e) {
    if (e.button != null && e.button !== 0) return;
    const table = tables[tableAt(visible, p)];
    drag.current = { p, view, table, start: table ? pos[erTableKey(table)] : view, moved: false };
    setDragging(!table);
    hover(null);
  }
  function motion(p) {
    const d = drag.current;
    if (!d) return hover(tableAt(visible, p) < 0 ? relationAt(paths, p, view.zoom) : null);
    const dx = p.x - d.p.x, dy = p.y - d.p.y;
    if (!d.table) return move({ ...d.view, x: d.start.x + dx, y: d.start.y + dy });
    if (!d.moved && Math.abs(dx) <= 3 && Math.abs(dy) <= 3) return;
    d.moved = true;
    const next = { x: Math.round(d.start.x + dx / d.view.zoom), y: Math.round(d.start.y + dy / d.view.zoom) };
    setLayout({ signature, pos: { ...pos, [erTableKey(d.table)]: next } });
  }
  function up(p) {
    const d = drag.current;
    if (!d) return;
    motion(p);
    cancel();
    if (d.table && !d.moved) {
      choose(erTableKey(d.table));
      onTableClick?.(detail(d.table));
    }
  }
  function twice(p) {
    const table = tables[tableAt(visible, p)];
    if (table) onTableDoubleClick?.(detail(table));
  }
  function key(_, event) {
    const name = shortcut(event, false);
    if (name && onShortcut) {
      onShortcut({ shortcut: name });
      return { cancelBubble: true };
    }
  }
  return el('div', { className, style: { ...frame, ...style } },
    h(Stack, {
      layout: { ...absolute, tabIndex: 0, backgroundRgba: colors.background, cursor: dragging ? 'grabbing' : 'grab' },
      onMeasure: measure,
      onPointerdown: local(down), onPointerup: local(up), onPointermove: local(motion),
      onPointercancel: cancel, onDblclick: local(twice), onMouseleave: () => hover(null),
      onWheel: local((p, e) => scale(e.deltaY < 0 ? 1.1 : 0.9, p)), onKeydown: key,
    },
    !tables.length && h(Text, { tone: 'muted', textAlign: 'center', layout: {
      absolute: true, top: '50%', left: 0, right: 0,
    } }, 'No tables to visualize'),
    !!tables.length && h(DrawingSurface, { height: '100%', draw: backdrop }),
    ...lines.map((drawing, i) => h(Stack, { key: 'edge-' + i, layout: { ...absolute, drawing } })),
    ...cardsInView(tables, visible, view, box, colors, selected),
    hoverLabel(label, view, colors)),
    controls(view.zoom, colors, scale, () => move(fit(cards, box)), reset,
      () => onExportSvg?.({ svg: buildStandaloneErSvg(tables, relations, pos, colors.svg) })));
}
