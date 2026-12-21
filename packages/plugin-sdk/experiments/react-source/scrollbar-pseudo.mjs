import { borderStroke, rgba } from './layout.mjs';
import { paintColor } from './styles-values.mjs';

// The native scroll area has a single optional thickness (4..24 px).
// Omitting it hides the decoration without changing scroll axes or offsets.
function thickness(value) {
  if (value === '0') return 0;
  if (typeof value !== 'string' || !/^(?:\d*\.)?\d+px$/.test(value)) return;
  const size = parseFloat(value);
  if (size === 0 || (size >= 4 && size <= 24)) return size;
}

// At build time we cannot tell whether a rule applies to a two-axis scroller.
// Keep ambiguous values and non-size properties in the diagnostic report.
export function supportedScrollbar(declarations) {
  if (declarations.length !== 2) return false;
  const { width, height } = Object.fromEntries(declarations);
  return thickness(width) !== undefined && thickness(width) === thickness(height);
}

export function scrollbarWidth(match, style, scrollX, scrollY) {
  const rule = match.scrollbar(style);
  const horizontal = scrollX ? (thickness(rule?.height) ?? 6) : 0;
  const vertical = scrollY ? (thickness(rule?.width) ?? 6) : 0;
  // Do not hide a visible axis when both axes share one native scrollbar.
  return Math.max(horizontal, vertical) || undefined;
}

function pixels(value, max) {
  if (value === '0') return 0;
  if (typeof value !== 'string' || !/^(?:\d*\.)?\d+px$/.test(value)) return;
  const n = parseFloat(value);
  if (n <= max) return n;
}

function transparentInset(border) {
  if (!border || /^(?:none|0|0px)$/.test(border)) return 0;
  const stroke = borderStroke(border);
  if (!stroke || stroke.width > 12) return;
  const color = rgba(stroke.color);
  if (color !== undefined && !(color & 255)) return stroke.width;
}

// Native hover is local to the scrollbar. No ancestor subscriptions are
// installed solely to style scrollbar parts, even inside :is() and :not().
function localState(chain, own = true) {
  return chain.every(([tests, relation]) => tests.every(([kind, key]) => {
    if (Array.isArray(key)) return key.every((branch) => localState(branch, own && !relation));
    return kind !== 'state' || (own && !relation && key === 'hover');
  }));
}

// Solid backgrounds cascade normally. The host exposes two thumb colors,
// one shared shape, and independent minimum lengths for the two axes.
export function supportedScrollbarPart(rule, declarations) {
  const thumb = rule.target === '-webkit-scrollbar-thumb';
  if (!thumb && !['-webkit-scrollbar-track', '-webkit-scrollbar-corner'].includes(rule.target)) return false;
  if (!localState(rule.chain)) return false;
  return declarations.every(([name, value]) => {
    if (name === 'background-color' || name === 'background' || name.startsWith('--')) return true;
    if (!thumb || rule.thumbHover) return false;
    switch (name) {
      case 'min-width':
      case 'min-height':
        return pixels(value, 512) !== undefined;
      case 'border-radius':
        return pixels(value, 65536) !== undefined;
      case 'background-clip':
        return ['border-box', 'padding-box', 'content-box'].includes(value);
      case 'border':
        return transparentInset(value) !== undefined;
      default:
        return false;
    }
  });
}

function background(part) {
  if (!part) return;
  const value = part['background-color'] ?? part.background;
  const color = value?.toLowerCase() === 'currentcolor' ? part.color : value;
  return paintColor(part, rgba(color));
}

export function scrollbarProps(match, style, scrollX, scrollY) {
  const scrollbarWidthPx = scrollbarWidth(match, style, scrollX, scrollY);
  const props = { scrollbarWidth: scrollbarWidthPx };
  if (!scrollbarWidthPx) return props;
  const parts = match.scrollbarParts(style);
  if (!parts) return props;
  const { track, thumb, hover, corner } = parts;
  if (scrollX && scrollY) props.scrollbarCornerRgba = background(corner);
  props.scrollbarTrackRgba = background(track);
  props.scrollbarThumbRgba = background(thumb);
  props.scrollbarThumbHoverRgba = hover === thumb ? props.scrollbarThumbRgba : background(hover);
  if (!thumb) return props;
  const x = scrollX ? pixels(thumb['min-width'], 512) : undefined;
  const y = scrollY ? pixels(thumb['min-height'], 512) : undefined;
  // Do not let a vertical-only minimum elongate a horizontal thumb.
  // Keep the shared property for equal minima and single-axis layouts.
  if (scrollX && scrollY && x !== y) {
    props.scrollbarThumbMinWidth = x;
    props.scrollbarThumbMinHeight = y;
  } else props.scrollbarThumbMinLength = x ?? y;
  const clipped = ['content-box', 'padding-box'].includes(thumb['background-clip']);
  props.scrollbarThumbInset = clipped ? transparentInset(thumb.border) : 0;
  // CSS rounds oversized corners to a pill. The native thumb is at most
  // 24px wide and likewise clips the radius to its final geometry.
  const radius = pixels(thumb['border-radius'] ?? '0', 65536);
  if (radius !== undefined) props.scrollbarThumbRadius = Math.min(24, radius);
  return props;
}
