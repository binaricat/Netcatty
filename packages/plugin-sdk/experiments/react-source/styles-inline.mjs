import { cloneElement } from 'react';
import { Text } from '../../dist/hostReconciler.js';
import { boxSize } from './layout.mjs';

// An empty or clipped inline block uses its bottom margin edge as baseline.
// Even a line containing only these boxes includes the parent font's strut.
// Use the faces' ascent/descent in em units. Chromium rounds the metrics
// separately at 2x before splitting the remaining leading around the line.
function strut(style, text) {
  if (/^0(?:px)?$/.test(style['font-size'])) return { baseline: 0, descent: 0 };
  const family = style['font-family']?.split(',', 1)[0].trim().replace(/^['"]|['"]$/g, '');
  const em = 2 * (text.fontSize ?? 16);
  let metrics;
  if (!family || /^(?:system-ui|-apple-system|BlinkMacSystemFont)$/i.test(family))
    metrics = [1980 / 2048, 432 / 2048];
  else if (/^Arial$/i.test(family)) metrics = [1854 / 2048, 434 / 2048];
  else if (/^JetBrains Mono$/i.test(family)) metrics = [1.02, 0.3];
  else return;
  const up = Math.round(em * metrics[0]);
  const down = Math.round(em * metrics[1]);
  const line = /^0(?:px)?$/.test(style['line-height']) ? 0 : text.lineHeight ?? (up + down) / 2;
  const baseline = Math.floor(line + (up - down) / 2) / 2;
  return { baseline, descent: Math.max(0, line - baseline) };
}

const containers = new Set(['div', 'section', 'p', 'header', 'footer', 'article', 'main', 'aside', 'nav']);

// Each simple Latin letter or digit in the bundled mono face advances
// 600 units per 1000 em. Other words may need shaping or line breaks.
function atomicWord(item, style, text) {
  const p = item.props;
  return !p.layout && p.variant === 'mono' && p.fontSize && p.fontSize === text.fontSize &&
    p.lineHeight === text.lineHeight && p.lineHeight >= p.fontSize && !p.letterSpacingPx &&
    typeof p.children === 'string' && /^[a-zA-Z0-9]{1,128}$/.test(p.children) &&
    /^["']?JetBrains Mono["']?(?:,|$)/i.test(style['font-family'] ?? '') &&
    (!style['word-break'] || style['word-break'] === 'normal') &&
    (!style['overflow-wrap'] || style['overflow-wrap'] === 'normal');
}

// A component boundary or an unknown baseline needs full inline layout.
export function inlineBoxes(tag, style, text, content, Element) {
  if ((content[0]?.type !== Element && !(content[0]?.type === Text && content[1]?.type === Element)) ||
      (style.display ? style.display !== 'block' : !containers.has(tag)) ||
      (style.direction && style.direction !== 'ltr')) return;
  let visible = false, words = false;
  for (const item of content) {
    if (item.type === Text && atomicWord(item, style, text)) {
      words = true;
      continue;
    }
    if (item.type !== Element) return;
    const { computed: s, attrs, tag } = item.props;
    if (!s) return;
    if (attrs.hidden || s.display === 'none') continue;
    if (s.display !== 'inline-block' || (tag !== 'span' && tag !== 'div') ||
        (s.overflow !== 'hidden' && attrs.children != null) ||
        (s['vertical-align'] && s['vertical-align'] !== 'baseline') ||
        s.margin || s['margin-top'] || s['margin-bottom'] || s.position === 'fixed' ||
        s['max-height'] || s['min-height'] || s.transform || s.flex || s['flex-grow'] ||
        !Number.isFinite(boxSize('width', s.width))) return;
    const h = boxSize('height', s.height);
    if (!Number.isFinite(h)) return;
    visible = true;
  }
  if (!visible) return;
  const line = strut(style, text);
  if (!line) return;
  // The native text measure rounds each run upward. Use the unrounded
  // width for line breaks, retaining the original React key and content.
  if (words) {
    for (const [index, item] of content.entries()) {
      if (item.type !== Text) continue;
      const width = item.props.children.length * text.fontSize * 0.6;
      content[index] = cloneElement(item, { noWrap: true, layout: { width, flexShrink: 0 } });
    }
  }
  const align = style['text-align'];
  return {
    props: {
      direction: 'row',
      align: 'end',
      wrap: !['nowrap', 'pre'].includes(style['white-space']),
      justify: align === 'center' ? 'center' : align === 'right' ? 'end' : 'start',
    },
    // Each line is at least as tall as the parent's strut. Align the
    // bottoms so taller neighbours lift the line's baseline. Use the live
    // height as a hovered or pressed box can resize without a parent render.
    margins(layout) {
      if (!Number.isFinite(layout.height)) return;
      layout.mt = Math.max(0, line.baseline - layout.height);
      layout.mb = line.descent;
      layout.flexShrink = 0;
    },
  };
}
