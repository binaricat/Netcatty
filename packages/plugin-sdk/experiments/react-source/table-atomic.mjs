import { box, flow, typography } from './layout.mjs';

// A nonwrapping flex row can supply the minimum width of an automatic
// column before the table's available width is known. A percentage fill
// inside a definite box does not affect the width of that box.
const containers = new Set(['div', 'span', 'section']);

export function containsBoxes(child) {
  const nested = child?.props?.attrs?.children;
  return containers.has(child?.props?.tag) && (Array.isArray(nested) || !!nested?.props?.attrs);
}

export function horizontalInset(layout) {
  const edges = layout.border === 'all' ? 2 : ['left', 'right'].includes(layout.border) ? 1 : 0;
  return (layout.pl ?? 0) + (layout.pr ?? 0) + edges * (layout.borderWidthPx ?? 1);
}

function textSize(tag, style, content) {
  if (typeof content !== 'string' || content.length > 128 || !/^[!-~]+(?: [!-~]+)*$/.test(content) ||
      !/^["']?JetBrains Mono["']?(?:,|$)/i.test(style['font-family'] ?? '')) return;
  const text = typography(tag, style);
  if (text.variant !== 'mono' || !text.fontSize || text.breakAll || text.breakWord) return;
  const unit = text.fontSize * 0.6 + (text.letterSpacingPx ?? 0);
  if (unit <= 0) return;
  const longest = text.noWrap ? content.length : Math.max(...content.split(' ').map(word => word.length));
  return { min: longest * unit, width: content.length * unit };
}

function minimum(item, parent, match, budget, depth = 0) {
  const { tag, attrs } = item?.props ?? {};
  if (!attrs || !containers.has(tag) || attrs.hidden || depth > 4 || --budget.left < 0) return;
  const style = match(tag, attrs.className, attrs, parent);
  const layout = box(style);
  if (layout.absolute || layout.flex != null || layout.maxWidth != null || style.display === 'none' ||
      (layout.minWidth != null && !Number.isFinite(layout.minWidth)) ||
      style.transform || style['flex-basis'] || layout.ml === 'auto' || layout.mr === 'auto') return;
  const margins = (layout.ml ?? 0) + (layout.mr ?? 0);
  const outer = width => Math.max(0, Math.max(layout.minWidth ?? 0, width) + margins);
  if (layout.width != null) {
    if (depth && Number.isFinite(layout.width) && layout.width > 0)
      return { width: outer(layout.width), fixed: true };
    return;
  }
  const content = attrs.children;
  const padding = horizontalInset(layout);
  if (typeof content === 'string') {
    // Only measure single unbreakable runs in the bundled monospace face.
    const size = textSize(tag, style, content);
    if (!size || size.min !== size.width || layout.clip) return;
    return { width: outer(padding + Math.ceil(size.width)) };
  }
  if (!['flex', 'inline-flex'].includes(style.display) || layout.clip) return;
  const row = flow(style);
  if (row.wrap || style['flex-wrap'] === 'wrap-reverse') return;
  const items = Array.isArray(content) ? content : [content];
  const stack = row.direction === 'col';
  let width = 0, fixed = false;
  for (const child of items) {
    const size = minimum(child, style, match, budget, depth + 1);
    if (!size) return;
    fixed ||= size.fixed;
    width = stack ? Math.max(width, size.width) : width + size.width;
  }
  if (!stack) width += (row.gap ?? 0) * Math.max(0, items.length - 1);
  return { width: outer(padding + width), fixed };
}

// Keep this pass bounded and local to a single table render. If a whole
// column is unmeasurable, retain equal shares and enforce only known minima.
export function atomicColumns(cells, count, table, match, metrics) {
  if (!match || table['table-layout'] === 'fixed' || cells.length > 256) return;
  const budget = { left: 512 };
  const tracks = Array.from({ length: count }, () => ({ minWidth: 0, width: 0 }));
  const solid = new Set();
  const unknown = new Set();
  const headers = [];
  let completeBody = true;
  let previous, style;
  for (let i = 0; i < cells.length; ++i) {
    const { start, path, attrs, tag } = cells[i];
    if (start !== i % count) return;
    if (previous !== path) {
      previous = path;
      style = table;
      for (const p of path) {
        if (--budget.left < 0) return;
        style = match(p.tag, p.attrs.className, p.attrs, style);
        if (style.display === 'none') return;
      }
    }
    const cell = match(tag, attrs.className, attrs, style, {
      firstChild: start === 0, lastChild: start === count - 1,
    });
    const layout = box(cell);
    if (layout.width != null || layout.maxWidth != null || layout.minWidth != null || cell.display === 'none') return;
    let size = textSize(tag, cell, attrs.children);
    const raw = attrs.children?.props;
    if (raw?.attrs && !raw.attrs.hidden && typeof raw.attrs.children === 'string' &&
        ['strong', 'b', 'span'].includes(raw.tag)) {
      const sub = match(raw.tag, raw.attrs.className, raw.attrs, cell);
      if (!sub.display && !sub.position)
        size = textSize(raw.tag, sub, raw.attrs.children);
    }
    if (!size && containsBoxes(attrs.children)) {
      size = minimum(attrs.children, cell, match, budget);
      if (budget.left < 0) return;
    }
    if (!size) {
      const content = attrs.children;
      const font = metrics && tag === 'th' && typography(tag, cell);
      if (font && typeof content === 'string' && content.length <= 96 &&
          /^[a-zA-Z0-9]+(?: [a-zA-Z0-9]+)*$/.test(content) && font.fontSize && font.variant === 'body' &&
          !font.breakAll && !font.breakWord && !font.truncate && !font.letterSpacingPx &&
          !cell['text-transform']) {
        const { fontSize, weight, controlFont, italic, tabularNumbers } = font;
        headers.push({ start, content, nowrap: font.noWrap, padding: horizontalInset(layout),
          face: { fontSize, weight, controlFont, italic, tabularNumbers } });
      } else completeBody = false;
      unknown.add(start);
      continue;
    }
    if (size.fixed) solid.add(start);
    const padding = horizontalInset(layout);
    if (!Number.isFinite(size.width) || Math.ceil(size.width) + padding > 65536) return;
    const track = tracks[start];
    track.minWidth = Math.max(track.minWidth, (size.min ?? size.width) + padding);
    track.width = Math.max(track.width, size.width + padding);
  }
  if (!solid.size || cells.length % count) return;
  const sizes = completeBody && headers.length && headers.length <= 12 && metrics(headers);
  if (sizes) {
    for (const [i, { start, padding }] of headers.entries()) {
      const track = tracks[start];
      track.minWidth = Math.max(track.minWidth, sizes[i].min + padding);
      track.width = Math.max(track.width, sizes[i].width + padding);
    }
    unknown.clear();
  }
  // Round outwards so snapping a fractional column edge cannot wrap
  // the last glyph. Use device pixels for measured tables (2x preview)
  // and the conservative whole-pixel bound for estimated columns.
  const ratio = globalThis.devicePixelRatio;
  const density = Number.isFinite(ratio) && ratio >= 1 && ratio <= 8 ? ratio : 2;
  const precision = sizes ? density : 1;
  for (const track of tracks) {
    track.minWidth = Math.ceil(track.minWidth * precision) / precision;
    track.width = Math.max(track.minWidth, track.width);
  }
  const known = tracks.every(track => track.width > 0);
  // Distribute room beyond the preferred size in proportion to the
  // columns' intrinsic widths. A partially measured text column (e.g.
  // a system-font heading above monospace values) uses the mean of its
  // measured and equal shares. Each column votes once; repeating a row
  // must never change its share. Don't estimate individual glyph widths.
  let pool = 0, pooled = 0;
  for (const i of unknown) if (!solid.has(i)) {
    pool += tracks[i].width;
    pooled++;
  }
  const scale = Math.max(1, ...tracks.map(track => track.width));
  for (const [i, track] of tracks.entries()) {
    if (!known) {
      Object.assign(track, { width: 0, flexGrow: 1, flexShrink: 0 });
      continue;
    }
    if (unknown.has(i) && !solid.has(i))
      track.width = Math.max(track.minWidth, (pool / pooled + track.width) / 2);
    track.flexGrow = track.width;
    // Flex shrink already multiplies by the base width. Normalize so
    // fully measured rows shrink in proportion to their wrap ranges.
    // Otherwise allow ordinary shrink up to the known minimum.
    track.flexShrink = pooled ? 1 : scale * (track.width - track.minWidth) / track.width;
  }
  return tracks;
}
