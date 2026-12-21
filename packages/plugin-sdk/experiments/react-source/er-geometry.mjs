// Coordinates and hit testing stay in the plugin. The native drawing layer
// receives only clipped paths, dots, and ordinary positioned text.
import {
  erCardHeight, erRelationLabelWidth, erRelationLabelText, erTableKey,
  ER_CARD_WIDTH as width, ER_CARD_HEADER_HEIGHT as header, ER_CARD_ROW_HEIGHT as row,
} from '../../dist/erFormat.js';
import { drawing } from './drawing.mjs';

export const origin = { x: 0, y: 0, zoom: 1 };
export function positions(tables, relations, previous = null) {
  const gap = relations.reduce((n, r) => Math.max(n, erRelationLabelWidth(erRelationLabelText(r)) + 32), 160);
  const down = Array.from({ length: Math.max(1, Math.min(4, Math.ceil(Math.sqrt(tables.length)))) }, () => 40);
  const result = Object.create(null);
  tables.forEach((table, i) => {
    const key = erTableKey(table);
    const slot = i % down.length;
    const pinned = Number.isFinite(table.x) && Number.isFinite(table.y);
    const point = pinned
      ? { x: table.x, y: table.y }
      : { x: 40 + slot * (width + gap), y: down[slot] };
    if (!pinned) down[slot] += erCardHeight(table) + 80;
    result[key] = previous && Object.hasOwn(previous, key) ? previous[key] : point;
  });
  return result;
}

export function fit(cards, box) {
  if (!cards.length || !box?.width || !box?.height) return origin;
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  for (const card of cards) {
    left = Math.min(left, card.x);
    right = Math.max(right, card.x + card.width);
    top = Math.min(top, card.y);
    bottom = Math.max(bottom, card.y + card.height);
  }
  const zoom = Math.max(0.25, Math.min(1.15,
    (box.width - 96) / Math.max(1, right - left),
    (box.height - 96) / Math.max(1, bottom - top)));
  return { zoom, x: (box.width - zoom * (left + right)) / 2, y: (box.height - zoom * (top + bottom)) / 2 };
}

export function zoomBy(view, x, y, factor) {
  const zoom = Math.max(0.25, Math.min(2.5, view.zoom * factor));
  return { zoom, x: x - (x - view.x) * zoom / view.zoom, y: y - (y - view.y) * zoom / view.zoom };
}

export function project(rect, view) {
  return {
    left: view.x + rect.x * view.zoom, top: view.y + rect.y * view.zoom,
    width: rect.width * view.zoom, height: rect.height * view.zoom,
  };
}

// Bound the on-screen nodes, never the underlying data. Keep frontmost cards
// first when clipping an overlapping stack and use that same list for picking.
export function visibleCards(tables, cards, view, box) {
  const visible = [];
  if (!box?.width || !box?.height) return visible;
  const stride = row * view.zoom;
  for (let i = cards.length - 1; i >= 0 && visible.length < 80; i--) {
    const rect = project(cards[i], view);
    if (rect.left + rect.width <= 0 || rect.left >= box.width ||
        rect.top + rect.height <= 0 || rect.top >= box.height) continue;
    const first = rect.top + header * view.zoom;
    const start = Math.max(0, Math.floor(-first / stride));
    const end = Math.min(tables[i].columns.length, Math.ceil((box.height - first) / stride));
    visible.push({ i, rect, start, count: Math.max(0, end - start) });
  }
  // Short cards can use their whole share, then divide the remaining rows
  // across large cards so one long list cannot blank out the next table.
  let remaining = 220;
  let slots = visible.length;
  for (const card of [...visible].sort((a, b) => a.count - b.count)) {
    card.limit = Math.min(card.count, Math.floor(remaining / slots--));
    remaining -= card.limit;
  }
  return visible.reverse();
}

export function tableAt(visible, p) {
  return visible.findLast(({ rect: r }) => p.x >= r.left && p.x < r.left + r.width &&
    p.y >= r.top && p.y < r.top + r.height)?.i ?? -1;
}

export function links(tables, relations) {
  const names = new Map(), keys = new Map();
  for (const table of tables) {
    const key = erTableKey(table);
    keys.set(key, table);
    if (!names.has(table.name)) names.set(table.name, table);
  }
  function anchor(key, column) {
    const t = keys.get(key) ?? names.get(key);
    if (!t) return;
    return {
      key: erTableKey(t),
      y: header + row * (0.5 + Math.max(0, t.columns.findIndex(c => c.name === column))),
    };
  }
  const result = [];
  for (const rel of relations) {
    const from = anchor(rel.fromTable, rel.fromColumn);
    const to = anchor(rel.toTable, rel.toColumn);
    if (from && to) result.push({ rel, from, to });
  }
  return result;
}

// Sample the same cubic that is written to the standalone SVG. Matching
// samples for painting and hit testing keep the hover corridor stable.
export function visibleEdges(links, positions, view, box) {
  if (!box) return [];
  const paths = [];
  for (const link of links) {
    const { from, to } = link;
    const a = positions[from.key], b = positions[to.key];
    const right = b.x >= a.x;
    const x0 = a.x + (right ? width : 0), x1 = b.x + (right ? 0 : width);
    const y0 = a.y + from.y, y1 = b.y + to.y;
    const dx = Math.max(48, Math.abs(x1 - x0) * 0.45) * (right ? 1 : -1);
    if (view.y + Math.max(y0, y1) * view.zoom < -8 || view.y + Math.min(y0, y1) * view.zoom > box.height + 8 ||
        view.x + (Math.max(x0, x1) + Math.abs(dx)) * view.zoom < -8 ||
        view.x + (Math.min(x0, x1) - Math.abs(dx)) * view.zoom > box.width + 8) continue;
    const points = [];
    for (let i = 0; i <= 24; i++) {
      const t = i / 24, s = 1 - t;
      const x = x0 * s*s*s + 3 * (x0 + dx) * t*s*s + 3 * (x1 - dx) * t*t*s + x1 * t*t*t;
      const y = y0 * (1 + 2 * t) * s*s + y1 * (1 + 2 * s) * t*t;
      points.push(view.x + x * view.zoom, view.y + y * view.zoom);
    }
    if (!points.every(v => Number.isFinite(v) && Math.abs(v) <= 65536)) continue;
    paths.push({ link, points, x: (x0 + x1) / 2, y: (y0 + y1) / 2 });
    // Keep dense and overlapping graphs inside the per-frame drawing limit.
    if (paths.length >= 256) break;
  }
  return paths;
}

export function relationAt(paths, p, zoom) {
  for (let i = paths.length - 1; i >= 0; i--) {
    const a = paths[i].points;
    for (let j = 0; j + 3 < a.length; j += 2) {
      const x = p.x - a[j], y = p.y - a[j + 1];
      const dx = a[j + 2] - a[j], dy = a[j + 3] - a[j + 1];
      const t = Math.max(0, Math.min(1, (x*dx + y*dy) / (dx*dx + dy*dy || 1)));
      if ((x - t*dx)**2 + (y - t*dy)**2 <= (7 * zoom)**2) return paths[i].link;
    }
  }
  return null;
}

export function strokes(paths, colors, zoom, selected, hovered) {
  const layers = [];
  for (let start = 0; start < paths.length; start += 32) {
    const d = drawing();
    for (const { points, link } of paths.slice(start, start + 32)) {
      const active = hovered === link || selected === link.from.key || selected === link.to.key;
      const color = active ? colors.primary : colors.muted;
      d.stroke(points, active ? color : colors.curve, zoom * (active ? 2.2 : 1.4))
        .dots(points.slice(0, 2), color, 3.5 * zoom)
        .dots(points.slice(-2), color, 4.4 * zoom)
        .dots(points.slice(-2), colors.background, 2.6 * zoom);
    }
    layers.push(d.build());
  }
  return layers;
}

export function dots(width, height, color) {
  const points = [];
  const step = Math.max(20, Math.ceil(Math.sqrt(width * height / 7000)));
  for (let x = 1; x < width && points.length < 16384; x += step)
    for (let y = 1; y < height && points.length < 16384; y += step) points.push(x, y);
  return points.length ? drawing().dots(points, color, 1).build() : [];
}
