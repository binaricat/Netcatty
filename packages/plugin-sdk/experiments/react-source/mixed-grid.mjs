import { box, typography } from './layout.mjs';
import { inputGroup } from './grid-auto-group.mjs';

// Keep responsive and equal fractional tracks on the native grid path.
export function mixedColumns(value) {
  if (typeof value !== 'string' || value.length > 2048 || value.includes('repeat(')) return;
  const terms = value
    .trim()
    .replace(/minmax\(\s*0(?:px)?\s*,\s*(\d*\.?\d+fr)\s*\)/g, '$1')
    .split(/\s+/);
  if (terms.length < 2 || terms.length > 64) return;
  if (terms[0].endsWith('fr') && terms.every((v) => v === terms[0])) return;
  const tracks = [];
  for (const term of terms) {
    if (term === 'auto') {
      tracks.push({ flexShrink: 0 });
      continue;
    }
    const part = /^(\d*\.?\d+)(px|fr)$/.exec(term);
    if (!part) return;
    const n = Number(part[1]);
    if (!(n > 0 && n <= 65536)) return;
    tracks.push(part[2] === 'fr' ? { flex: n, minWidth: 0 } : { width: n, flexShrink: 0 });
  }
  return tracks;
}

const autoTrack = (track) => track.width == null && track.flex == null;

// Blink's TextFieldIntrinsicInlineSize reserves the widest glyph for the
// last character. macOS uses the ascent as that upper bound. Round in
// device pixels; the native source preview targets a 2x Mac viewport.
function inputContentWidth(style, size, chars) {
  if (!/^["']?JetBrains Mono["']?(?:,|$)/i.test(style['font-family'] ?? '')) return chars * size * 0.6;
  const ratio = globalThis.devicePixelRatio;
  const scale = Number.isFinite(ratio) && ratio >= 1 && ratio <= 8 ? ratio : 2;
  const advance = size * scale * 0.6;
  const average = Math.max(advance, Math.round(advance));
  const ascent = Math.round(size * scale * 1.02);
  return Math.ceil(Math.fround(average * (chars - 1) + Math.max(average, ascent))) / scale;
}

// A percentage-width input has no definite width during automatic sizing.
// Use HTML's size (20 characters by default) and the same edges as box().
// Only combine rows when the track can be determined without measuring the
// subtree. Keep the view's limited measurement slots for the author's refs.
function preferredTrack(item, multiple) {
  const { tag, attrs, computed } = item.props ?? {};
  if (!attrs || !computed) return;
  const field = box(computed);
  const margins = (Number(field.ml) || 0) + (Number(field.mr) || 0);
  const min = Number.isFinite(field.minWidth) ? field.minWidth : 0;
  const max = Number.isFinite(field.maxWidth) ? field.maxWidth : 65536;
  const outer = (width) => Math.min(65536, Math.max(0, margins + Math.max(min, Math.min(max, width))));
  if (Number.isFinite(field.width)) {
    if (!multiple) return;
    const width = outer(field.width);
    return { width, minWidth: width };
  }
  const text = typography(tag, computed);
  if (text.variant !== 'mono' || !text.fontSize) return;
  const sides = field.border === 'all' ? 2 : ['left', 'right'].includes(field.border) ? 1 : 0;
  const edges = (field.pl ?? 0) + (field.pr ?? 0) + sides * (field.borderWidthPx ?? 1);
  let content;
  if (
    tag === 'input' &&
    ['text', 'password', 'tel', 'email', 'url'].includes(attrs.type ?? 'text') &&
    (!computed.width || computed.width === 'auto' || computed.width === '100%')
  ) {
    const size = typeof attrs.size === 'string' ? Number(attrs.size) : attrs.size;
    const chars = Number.isSafeInteger(size) && size > 0 ? size : 20;
    content = inputContentWidth(computed, text.fontSize, chars);
  } else if (
    multiple &&
    ['label', 'span', 'div', 'code'].includes(tag) &&
    (!computed.width || computed.width === 'auto') &&
    typeof attrs.children === 'string' &&
    /^[!-~]+(?: [!-~]+)*$/.test(attrs.children)
  ) {
    // ASCII only: combining marks and fallback glyphs need text shaping.
    content = attrs.children.length * (text.fontSize * 0.6 + (text.letterSpacingPx ?? 0));
  } else return;
  return {
    width: outer(edges + content),
    minWidth: outer(0),
    zeroBase: tag === 'input' && computed.width === '100%' && field.minWidth === 0 && !field.ml && !field.mr,
  };
}

// Static diagnostics cannot distinguish intrinsic controls, proportional
// fields and arbitrary nested content. Keep reporting automatic widths.
export function supportsFiniteColumns(template) {
  if (typeof template !== 'string' || template.length > 2048) return false;
  const repeat = /^repeat\((\d+),\s*(?:1fr|minmax\(0,\s*1fr\))\)$/.exec(template);
  if (repeat) return Number(repeat[1]) >= 1 && Number(repeat[1]) <= 64;
  if (/^1fr(?:\s+1fr)*$/.test(template)) return template.split(/\s+/).length <= 64;
  const tracks = mixedColumns(template);
  return !!tracks && !tracks.some(autoTrack);
}

// Rows share one track plan. Even the last row must reserve its vacant
// tracks and gaps. The shared widths never outlive this render pass.
export function mixedGrid(style, props, content, stack) {
  const tracks = mixedColumns(style['grid-template-columns']);
  if (!tracks || !content.length) return;
  const items = [],
    under = [],
    over = [];
  for (const item of content) {
    const child = item.props?.computed;
    if (child?.display === 'none' || item.props?.attrs?.hidden) continue;
    if (child?.position === 'absolute' || child?.position === 'fixed' || item.props?.layout?.absolute)
      (Number(child?.['z-index']) < 0 ? under : over).push(item);
    else items.push(item);
  }
  const columns = tracks.length;
  const count = Math.ceil(items.length / columns);
  if (!count) return;
  const align = style['align-items']?.replace('flex-', '');
  const row = {
    direction: 'row',
    gap: props.gap,
    align: ['start', 'end', 'center', 'baseline'].includes(align) ? align : 'stretch',
  };
  // Reject an impossible surface before allocating any generated nodes.
  const nodes = 1 + under.length + over.length + items.length + count * columns + (count > 1 ? count : 0);
  if (nodes > 4096) throw new RangeError('Grid exceeds the surface node limit');
  const shared = tracks.slice();
  let allZeroBase = true;
  for (let i = 0; i < items.length; i++) {
    const column = i % columns;
    if (!autoTrack(tracks[column])) continue;
    const preferred = preferredTrack(items[i], count > 1);
    if (!preferred?.zeroBase) allZeroBase = false;
    if (!preferred) {
      if (count > 1) return;
      const computed = items[i].props?.computed;
      if (
        computed &&
        (/^0(?:px)?$/.test(computed['min-width'] ?? '') ||
          computed['text-overflow'] === 'ellipsis' ||
          computed.overflow === 'hidden' ||
          computed.overflow === 'clip' ||
          (computed['max-width'] && computed['max-width'] !== 'none'))
      ) {
        shared[column] = { minWidth: 0, flexShrink: 1 };
      }
      continue;
    }
    const current = shared[column];
    shared[column] = {
      width: Math.max(current.width ?? 0, preferred.width),
      minWidth: Math.max(current.minWidth ?? 0, preferred.minWidth),
      flexShrink: 1,
    };
  }
  const stretch =
    !tracks.some((track) => track.flex) &&
    (!style['justify-content'] || ['stretch', 'normal'].includes(style['justify-content']));
  // Keep the existing per-cell layout when the extra row container
  // would exceed the node budget. Keys stay stable as field sizes change.
  const group = allZeroBase && nodes + count <= 4096 && inputGroup(tracks, shared, props.gap);
  const cells = (start) => {
    const list = shared.map((layout, column) => {
      const item = items[start + column];
      const key = item ? (item.key ?? start + column) : 'empty:' + column;
      if (stretch && autoTrack(tracks[column])) layout = { ...layout, flexGrow: 1 };
      if (group && column >= group.start && column < group.end)
        layout = { flex: 1, minWidth: 0, maxWidth: layout.width };
      return stack({ key, layout, direction: 'col' }, item);
    });
    if (group) {
      const fields = list.splice(group.start, group.end - group.start);
      list.splice(group.start, 0, stack({ ...row, layout: group.layout, key: 'automatic:' + group.start }, fields));
    }
    return list;
  };
  if (count === 1) return { props: row, content: [...under, ...cells(0), ...over] };
  const rows = Array.from({ length: count }, (_, i) =>
    stack({ ...row, key: 'row:' + i, layout: { flexShrink: 0 } }, cells(i * columns)),
  );
  return {
    props: { direction: 'col', gap: props.rowGap ?? props.gap, align: 'stretch' },
    content: [...under, ...rows, ...over],
  };
}
