import { createElement as h } from 'react';
import { Stack, Text, Button, Box } from '../../dist/hostReconciler.js';
import {
  abbreviateSqlType, erTableKey, ER_CARD_WIDTH as width,
  ER_CARD_HEADER_HEIGHT as header, ER_CARD_ROW_HEIGHT as row,
} from '../../dist/erFormat.js';
import { drawing } from './drawing.mjs';
import { project } from './er-geometry.mjs';

const shadow = { x: 0, y: 2, blur: 6, spread: 0, colorRgba: 0x00000020 };
const truncate = (text, max) => text.length > max ? text.slice(0, max - 1) + '…' : text;

function badge(pk, left, z) {
  return h(Text, {
    textAlign: 'center', weight: 'bold', noWrap: true, fontSize: 9 * z, lineHeight: 14 * z,
    colorRgba: pk ? 0xd97706ff : 0x2563ebff,
    layout: {
      absolute: true, left: left * z, top: 5 * z, width: 22 * z, height: 14 * z,
      radiusPx: 3 * z, backgroundRgba: pk ? 0xf59e0b33 : 0x3b82f633,
    },
  }, pk ? 'PK' : 'FK');
}

function column(c, i, top, z, colors) {
  const indent = (c.isPk ? 26 : 0) + (c.isFk ? 26 : 0);
  const name = truncate(c.name, indent === 52 ? 12 : indent ? 15 : 19);
  const type = abbreviateSqlType(c.type) + (c.nullable ? '?' : '');
  const available = width - 20 - indent;
  const typeWidth = Math.min(available * 0.55, type.length * 6.2 + 3);
  const text = { variant: 'mono', truncate: true, lineHeight: row * z };
  return h(Stack, {
    key: i, layout: {
      absolute: true, top, left: 0, width: width * z, height: row * z,
      tooltip: truncate(c.name + ': ' + c.type + (c.nullable ? ' NULL' : ' NOT NULL'), 220)
        // eslint-disable-next-line no-control-regex
        .replace(/[\u0000-\u001f\u007f]/g, ' '),
    },
  },
  i > 0 && h(Box, { layout: {
    absolute: true, top: 0, left: 8 * z, right: 8 * z, height: 0.75 * z, backgroundRgba: colors.rule,
  } }),
  c.isPk && badge(true, 8, z), c.isFk && badge(false, c.isPk ? 34 : 8, z),
  h(Text, { ...text, fontSize: 11 * z, colorRgba: colors.foreground,
    layout: { absolute: true, top: 0, left: (10 + indent) * z, width: (available - typeWidth) * z } }, name),
  h(Text, { ...text, fontSize: 10 * z, colorRgba: colors.muted, textAlign: 'right',
    layout: { absolute: true, top: 0, right: 10 * z, width: typeWidth * z } }, type));
}

export function cardsInView(tables, visible, view, box, colors, selected) {
  const result = [];
  const z = view.zoom;
  for (const { i, rect, start, count, limit } of visible) {
    const table = tables[i];
    const key = erTableKey(table);
    const active = key === selected;
    const top = Math.max(-40, rect.top);
    const clip = rect.top - top;
    const cells = [];
    for (let j = start; j < start + limit; j++) {
      const y = clip + (header + j * row) * z;
      if (count > limit && j === start + limit - 1) {
        cells.push(h(Text, { key: 'more', colorRgba: colors.muted, fontSize: 11 * z, lineHeight: row * z,
          layout: { absolute: true, top: y, left: 10 * z } }, '… +' + (count - limit + 1)));
      } else cells.push(column(table.columns[j], j, y, z, colors));
    }
    result.push(h(Stack, {
      key: 'card:' + key, layout: {
        absolute: true, left: rect.left, width: rect.width, top,
        height: Math.min(box.height + 40, rect.top + rect.height) - top,
        border: 'all', borderRgba: active ? colors.primary : colors.border, radiusPx: 8 * z,
        borderWidthPx: (active ? 2 : 1) * z, shadow, clip: true,
        backgroundRgba: colors.card, cursor: 'pointer',
      },
    }, clip + header * z > 0 && h(Text, {
      weight: 'semibold', fontSize: 12 * z, lineHeight: header * z, colorRgba: colors.foreground, truncate: true,
      layout: { absolute: true, top: clip, left: 0, right: 0, px: 12 * z, height: header * z,
        backgroundRgba: colors.header, border: 'bottom', borderRgba: colors.border },
    }, key), ...cells));
  }
  return result;
}

export function hoverLabel(label, view, colors) {
  if (!label) return null;
  const rect = project(label, view);
  if (Math.abs(rect.left) > 65536 || Math.abs(rect.top) > 65536) return null;
  return h(Text, { variant: 'mono', textAlign: 'center', noWrap: true, fontSize: 10 * view.zoom,
    lineHeight: rect.height, colorRgba: colors.popoverText, layout: {
      absolute: true, ...rect, clip: true, radiusPx: 4 * view.zoom,
      backgroundRgba: colors.popover, border: 'all', borderRgba: colors.primary,
    } }, label.text);
}

function icon(action, color) {
  const pen = drawing();
  const line = points => pen.stroke(points, color, 1);
  if (action === 'Zoom in' || action === 'Zoom out') {
    const ring = [];
    for (let i = 0; i <= 16; i++) {
      const a = i * Math.PI / 8;
      ring.push(5 + 4 * Math.cos(a), 5 + 4 * Math.sin(a));
    }
    line(ring); line([8, 8, 12, 12]); line([3, 5, 7, 5]);
    if (action === 'Zoom in') line([5, 3, 5, 7]);
  } else if (action === 'Fit to view') {
    line([1, 12, 5, 8]); line([1, 8, 1, 12, 5, 12]);
    line([12, 1, 8, 5]); line([8, 1, 12, 1, 12, 5]);
  } else if (action === 'Reset layout') {
    line([1, 1, 1, 5, 5, 5]);
    line([1, 5, 3, 2, 6, 1, 9, 2, 11, 4, 11, 8, 9, 10, 6, 11, 3, 10, 2, 8]);
  } else {
    line([1, 8, 1, 12, 12, 12, 12, 8]); line([6.5, 1, 6.5, 9]); line([3, 5, 6.5, 9, 10, 5]);
  }
  return h(Box, { layout: { width: 13, height: 13, drawing: pen.build() } });
}

export function controls(zoom, colors, scale, fit, reset, save) {
  function button(title, onClick, label) {
    return h(Button, {
      variant: 'plain', title, onClick,
      layout: { height: 24, radiusPx: 4, tooltip: title, tabIndex: 0 },
    }, h(Stack, {
      direction: 'row', align: 'center', justify: 'center', gap: 4,
      layout: { height: 24, minWidth: 24, px: 5 },
    }, icon(title, colors.muted),
    label && h(Text, { fontSize: 11, noWrap: true, colorRgba: colors.muted }, label)));
  }
  const rule = () => h(Box, { layout: { height: 16, width: 1, backgroundRgba: colors.border } });
  return h(Stack, {
    direction: 'row', align: 'center', gap: 4,
    layout: { absolute: true, right: 12, top: 12, layer: 20, occlude: true, px: 4, py: 4,
      radiusPx: 8, backgroundRgba: colors.background, border: 'all', borderRgba: colors.border, shadow },
  },
  button('Zoom in', () => scale(1.2)),
  h(Text, { variant: 'mono', fontSize: 11, textAlign: 'center', colorRgba: colors.muted,
    layout: { minWidth: 40 } }, Math.round(zoom * 100) + '%'),
  button('Zoom out', () => scale(1 / 1.2)), rule(),
  button('Fit to view', fit, 'Fit'), button('Reset layout', reset), rule(),
  button('Export SVG', save, 'Export SVG'));
}
