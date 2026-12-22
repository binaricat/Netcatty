import { boxTiming } from './transitions.mjs';
import { colorHex, letterSpacingPx, paintColor } from './styles-values.mjs';
export { imageMask } from './image-filter.mjs';

export const supportedCursor = /^(?:default|pointer|grab|grabbing|not-allowed|col-resize|row-resize)$/;

export function rgba(css) {
  if (!css) return;
  const hex = colorHex(css);
  if (hex) return parseInt(hex.slice(1) + (hex.length === 7 ? 'ff' : ''), 16);
}

function px(value, min = 0, max = 65536) {
  if (value === undefined || !/^-?(?:\d*\.)?\d+(?:px)?$/.test(value)) return;
  const n = parseFloat(value);
  return n >= min && n <= max ? n : undefined;
}

// A reset is supported, but deliberately leaves the native bound unset.
// Distinguish it from unsupported units when reporting CSS diagnostics.
export function boxSize(key, value) {
  if ((key === 'height' || key === 'width') && /^auto$/i.test(value)) return null;
  if ((key === 'max-height' || key === 'max-width') && /^none$/i.test(value)) return null;
  if (/^(100|\d{1,2}(?:\.\d{1,3})?)%$/.test(value)) return value;
  // Preserve fractional readings, including JS's exponential notation near zero.
  // Validate before rounding to the precision allowed by the host contract.
  if (typeof value === 'string' && value.length <= 64 && /^(?:\d*\.)?\d+(?:e[+-]?\d+)?%$/i.test(value)) {
    const n = parseFloat(value);
    if (n <= 100) return Number(n.toFixed(3)) + '%';
  }
  if (typeof value === 'string' && value !== '0' && !value.endsWith('px')) return;
  return px(value);
}

// One outer shadow. Reject unsupported units, multiple shadows and partial matches.
export function outerShadow(value) {
  if (!value || value.length > 512) return;
  const tokens = value.trim().split(/\s+/);
  const lengths = [];
  while (lengths.length < 4 && /^(?:0|-?(?:\d*\.)?\d+px)$/.test(tokens[0])) lengths.push(tokens.shift());
  const [x, y, blur = '0', spread = '0'] = lengths;
  const shadow = {
    x: px(x, -128, 128),
    y: px(y, -128, 128),
    blur: px(blur, 0, 64),
    spread: px(spread, -32, 32),
    colorRgba: rgba(tokens.join(' ')),
  };
  if (Object.values(shadow).every(Number.isFinite)) return shadow;
}

// A solid outer ring uses a zero-blur shadow, so focusing a control
// never changes its size. The single native shadow cannot draw a gap
// outside the box; keep nonzero offsets visible in diagnostics.
export function solidOutline(value, currentColor) {
  if (typeof value !== 'string' || value.length > 512) return;
  const match = /^((?:\d*\.)?\d+)px\s+solid\s+(.+)$/i.exec(value);
  if (!match) return;
  const spread = px(match[1], 0, 32);
  const colorRgba = rgba(match[2].toLowerCase() === 'currentcolor' ? currentColor : match[2]);
  if (spread && colorRgba !== undefined) return { x: 0, y: 0, blur: 0, spread, colorRgba };
}

// Leaf controls cannot host the decorative child layers used on containers.
// Paint around their border box without replacing an authored shadow.
function fieldOutline(layout, style, { focusVisible, dark }) {
  if (style.outline && style.outline !== 'auto') {
    const ring = solidOutline(style.outline, style.color);
    const offset = px(style['outline-offset'] ?? 0, -16, 16);
    if (!ring || offset == null || ring.spread < 0.25 || ring.spread > 16)
      return paintOutline(layout, style);
    const radius = layout.radiusPx || 0;
    layout.outlines = [{
      width: ring.spread, offset,
      radiusPx: radius ? Math.min(1024, Math.max(0, radius + offset + ring.spread)) : 0,
      colorRgba: paintColor(style, ring.colorRgba),
    }];
  } else if (focusVisible) {
    layout.outlines = [
      { width: 1, offset: 3, radiusPx: 4, colorRgba: dark ? 0x101010ff : 0xffffffff },
      { width: 2, offset: 1, radiusPx: 3, colorRgba: dark ? 0x99c8ffff : 0xe59700ff },
    ];
  }
}

function paintOutline(layout, style) {
  const ring = solidOutline(style.outline, style.color);
  if (!ring || !(ring.colorRgba & 255)) return;
  if (
    style['outline-offset'] === '-1px' &&
    layout.border === 'all' &&
    (layout.borderWidthPx ?? 1) === 1 &&
    !layout.dashed &&
    ring.spread >= 1
  ) {
    layout.borderRgba = ring.colorRgba;
    ring.spread -= 1;
  }
  if (ring.spread) layout.shadow = ring;
}

// The native box supports a uniform stroke or one edge. Keep the default
// width implicit, but preserve transparent borders as part of the box.
export function borderStroke(value) {
  if (typeof value !== 'string' || value.length > 512) return;
  const m = /^((?:\d*\.)?\d+)px\s+(solid|dashed)\s+(.+)$/i.exec(value);
  if (!m) return;
  const width = Number(m[1]);
  if (width > 32) return;
  return { width, dashed: m[2].toLowerCase() === 'dashed', color: m[3] };
}

const sides = ['top', 'right', 'bottom', 'left'];
function edges(layout, style, name, prefix) {
  const [a, b = a, c = a, d = b] = style[name]?.trim().split(/\s+/) ?? [];
  const values = [a, b, c, d];
  for (const [i, side] of sides.entries()) {
    const logical = side === 'left' ? 'start' : side === 'right' ? 'end' : undefined;
    const inline = logical && name === 'margin' ? style['margin-inline-' + logical] : undefined;
    const raw = style[prefix ? name + '-' + side : side] ?? inline ?? values[i];
    if (raw == null) continue;
    if (prefix === 'm' && raw === 'auto') {
      layout['m' + side[0]] = 'auto';
      continue;
    }
    const n = px(raw, prefix === 'p' ? 0 : -65536);
    if (n !== undefined) layout[prefix ? prefix + side[0] : side] = n;
  }
  if (name === 'margin' && layout.ml === 'auto' && layout.mr === 'auto' && b === 'auto' && d === 'auto') {
    delete layout.ml;
    delete layout.mr;
    layout.centerX = true;
  }
}

const dimensions = {
  width: 'width',
  height: 'height',
  'min-width': 'minWidth',
  'min-height': 'minHeight',
  'max-width': 'maxWidth',
  'max-height': 'maxHeight',
};
export function box(s, field) {
  const l = {};
  if (s[boxTiming]) l.easeMs = s[boxTiming];
  for (const k in dimensions) {
    if (s[k] === undefined) continue;
    const size = boxSize(k, s[k]);
    if (size != null) l[dimensions[k]] = size;
  }
  edges(l, s, 'padding', 'p');
  edges(l, s, 'margin', 'm');
  if (s.position === 'absolute' || s.position === 'fixed') {
    l.absolute = true;
    // Keep the React tree in source order, including composite children.
    // The host orders only the finished boxes and never reorders Tab stops.
    const layer = s['z-index'];
    if (/^[+-]?\d+$/.test(layer) && Number(layer) !== 0)
      l.layer = Math.max(-2147483648, Math.min(2147483647, Number(layer)));
    edges(l, s, 'inset', '');
  }
  if (/^1\s*\/\s*-1$/.test(s['grid-column'])) l.spanAllColumns = true;
  if (s.overflow === 'hidden' || s.overflow === 'clip') l.clip = true;
  // CSS clip cannot scroll. Hidden can reveal a keyboard destination,
  // but has no visible scrollbar and must not intercept the wheel.
  if (s.overflow === 'hidden') l.focusScroll = true;
  if (s['pointer-events'] !== 'none' && supportedCursor.test(s.cursor)) l.cursor = s.cursor;
  if (s.flex) {
    const [grow, shrink, basis] = s.flex.split(' ');
    if (grow === 'none') l.flexShrink = 0;
    else if (grow === 'auto') l.flexGrow = 1;
    else {
      if (!basis || /^0(?:px|%)?$/.test(basis)) l.flex = px(grow);
      else l.flexGrow = px(grow);
      if (shrink) l.flexShrink = px(shrink);
    }
  }
  if (s['flex-grow']) l.flexGrow = px(s['flex-grow']);
  if (s['flex-shrink']) l.flexShrink = px(s['flex-shrink']);
  if (l.centerX) l.width ??= '100%';
  if (s.opacity) l.opacity = px(s.opacity, 0, 1);
  if (s['border-radius']) l.radiusPx = px(s['border-radius']);
  if (['center', 'start', 'end', 'flex-start', 'flex-end', 'stretch', 'baseline'].includes(s['align-self']))
    l.alignSelf = s['align-self'];
  if (s['box-shadow']) {
    const shadow = outerShadow(s['box-shadow']);
    if (shadow) l.shadow = shadow;
  }
  if (s.background || s['background-color']) l.backgroundRgba = rgba(s['background-color'] ?? s.background);
  for (const side of ['all', ...sides]) {
    const border = s[side === 'all' ? 'border' : 'border-' + side];
    const stroke = borderStroke(border);
    if (!stroke?.width) continue;
    l.border = side;
    if (stroke.width !== 1) l.borderWidthPx = stroke.width;
    if (stroke.dashed) l.dashed = true;
    const color = s['border-color'] ?? stroke.color;
    l.borderRgba = rgba(color.toLowerCase() === 'currentcolor' ? s.color : color);
    break;
  }
  if (field) fieldOutline(l, s, field);
  else if (s.outline) paintOutline(l, s);
  if (l.backgroundRgba != null) l.backgroundRgba = paintColor(s, l.backgroundRgba);
  if (l.borderRgba != null) l.borderRgba = paintColor(s, l.borderRgba);
  if (l.shadow) l.shadow.colorRgba = paintColor(s, l.shadow.colorRgba);
  return l;
}
// The default control face uses Arial. Chromium rounds ascent, descent
// and line gap separately in device pixels (2x reference surface).
function controlLeading(size) {
  const em = (size * 2) / 2048;
  return (Math.round(em * 1854) + Math.round(em * 434) + Math.round(em * 67)) / 2;
}

export function typography(tag, s) {
  const spacing = letterSpacingPx(s['letter-spacing'], s['font-size']);
  const fontSize = px(s['font-size'], 1, 256);
  const mono = s['font-family']?.includes('monospace') || tag === 'code' || tag === 'kbd';
  const noWrap = ['nowrap', 'pre'].includes(s['white-space']);
  const preWrap = s['white-space'] === 'pre-wrap';
  const breakAll = s['word-break'] === 'break-all' && (preWrap || (s['white-space'] ?? 'normal') === 'normal');
  const controlFont = !mono && s['font-family'] === '-webkit-small-control';
  const line = s['line-height'] === 'normal' && tag !== 'textarea' ? '1.2' : s['line-height'];
  // JetBrains Mono has 1020 ascent and 300 descent per 1000 units.
  // Chromium rounds the two metrics separately for normal line boxes.
  const bundledMono = /^["']?JetBrains Mono["']?(?:,|$)/i.test(s['font-family'] ?? '');
  let lineHeight;
  // Only size the control's own automatic line box. Nested spans may
  // have independent fallback fonts, and explicit heights stay authored.
  if (s['line-height'] === 'normal' && fontSize && controlFont &&
      ['button', 'input', 'select'].includes(tag) && (!s.height || s.height === 'auto'))
    lineHeight = controlLeading(fontSize);
  else if (s['line-height'] === 'normal' && fontSize && bundledMono)
    lineHeight = Math.round(fontSize * 1.02) + Math.round(fontSize * 0.3);
  else lineHeight = line && fontSize && !isNaN(Number(line)) ? px(Number(line) * fontSize, 1, 1024) : px(line, 1, 1024);
  const weight =
    Number(s['font-weight']) || (tag === 'strong' || tag === 'b' || s['font-weight'] === 'bold' ? 700 : 400);
  return {
    ...(controlFont ? { controlFont: true } : {}),
    ...(spacing ? { letterSpacingPx: spacing } : {}),
    ...(s['font-style'] === 'italic' ? { italic: true } : {}),
    ...(s['text-decoration'] === 'line-through' ? { strikethrough: true } : {}),
    ...(!mono && s['font-variant-numeric'] === 'tabular-nums' ? { tabularNumbers: true } : {}),
    weight: weight >= 700 ? 'bold' : weight >= 600 ? 'semibold' : weight >= 500 ? 'medium' : 'normal',
    variant: mono ? 'mono' : /^h[123]$/.test(tag) ? tag : tag === 'small' ? 'caption' : 'body',
    ...(preWrap ? { preWrap: true } : {}),
    ...(breakAll
      ? { breakAll: true }
      : !noWrap && (s['word-break'] === 'break-word' || ['anywhere', 'break-word'].includes(s['overflow-wrap']))
        ? { breakWord: true }
        : {}),
    noWrap: noWrap || undefined,
    truncate: s['text-overflow'] === 'ellipsis' || undefined,
    textAlign: ['center', 'left', 'right'].includes(s['text-align']) ? s['text-align'] : undefined,
    colorRgba: paintColor(s, rgba(s.color)),
    fontSize,
    lineHeight,
  };
}
export function responsiveGrid(template) {
  // min(100%, Npx) still requires Npx for each additional column. The
  // native grid already shrinks its last remaining track to fit the pane.
  const match = /^repeat\(\s*auto-(fit|fill)\s*,\s*minmax\(\s*(?:(\d*\.?\d+)px|min\(\s*100%\s*,\s*(\d*\.?\d+)px\s*\))\s*,\s*1fr\s*\)\s*\)$/.exec(
    template,
  );
  if (!match) return;
  const minColumnWidth = px(match[2] ?? match[3], 1);
  if (minColumnWidth) return { minColumnWidth, collapseEmpty: match[1] === 'fit' };
}

// CSS specifies the vertical gap first, then the optional horizontal gap.
function gapFor(style, horizontal) {
  const explicit = style[horizontal ? 'column-gap' : 'row-gap'];
  if (explicit != null) return px(explicit);
  if (!style.gap) return;
  const parts = style.gap.trim().split(/\s+/, 3);
  if (parts.length > 2 || parts.some((value) => px(value) === undefined)) return;
  return px(horizontal ? (parts[1] ?? parts[0]) : parts[0]);
}

export function flow(s) {
  const row = s.display?.includes('flex') && !s['flex-direction']?.startsWith('column');
  const wrap = s['flex-wrap'] === 'wrap';
  const gap = gapFor(s, row || wrap || s.display?.includes('grid'));
  // The native layout uses gap for both axes unless rowGap overrides it.
  // A missing CSS axis defaults to zero even when the other one is set.
  const rowGap = gapFor(s, false) ?? 0;
  const spacing = (wrap || s.display?.includes('grid')) && rowGap !== (gap ?? 0)
    ? { gap, rowGap } : { gap };
  if (s.display?.includes('grid')) {
    const template = s['grid-template-columns'] ?? '';
    const responsive = responsiveGrid(template);
    const count = responsive ? 1 :
      Number(/^repeat\((\d+),/.exec(template)?.[1]) ||
      (template.match(/(?:minmax\([^)]+\)|\S+)/g)?.length ?? 1);
    return { columns: Math.min(count, 64), ...spacing, ...responsive };
  }
  const align = s['align-items']?.replace('flex-', '');
  const justify = s['justify-content']?.replace(/^(flex|space)-/, '');
  return {
    direction: row ? 'row' : 'col',
    ...spacing,
    wrap: wrap || undefined,
    align: ['start', 'end', 'center', 'baseline', 'stretch'].includes(align) ? align : undefined,
    justify: ['start', 'end', 'center', 'between', 'around', 'evenly'].includes(justify)
      ? justify
      : undefined,
  };
}
