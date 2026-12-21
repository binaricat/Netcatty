import { tableSpacing } from './table-flow.mjs';
import { imageMask } from './image-filter.mjs';
// This gate checks values against the primitives currently drawn by layout.mjs.
// Unknown values must remain visible in the build report, even if matching works.
import { timing } from './transitions.mjs';
import { borderStroke, boxSize, outerShadow, responsiveGrid, solidOutline, supportedCursor } from './layout.mjs';
import { mixedColumns, supportsFiniteColumns } from './mixed-grid.mjs';
import { borderTriangle } from './projection.mjs';
import { supportsTransform, transform } from './transforms.mjs';
import { generatedText } from './styles-content.mjs';
import { colorHex, letterSpacingPx, resolvedRadius, variableResolver, themeVariables } from './styles-values.mjs';

const px = /^(?:0|(?:\d*\.)?\d+px)$/;
const number = /^(?:\d*\.)?\d+$/;
const borderKey = /^border(?:-(?:top|right|bottom|left))?$/;
const absentBorder = /^(?:none|0(?:px)?)$/;
const colorProp = /^(?:background(?:-color)?|color|border(?:-top|-right|-bottom|-left)?-color)$/;
const bareHsl = /^\d+(?:\.\d+)?\s+\d+(?:\.\d+)?%\s+\d+(?:\.\d+)?%$/;
const willChangeTokens = new Set(['transform', 'opacity', 'scroll-position', 'contents']);
const formControls = new Set(['input', 'textarea', 'select']);

function isSignedInt32(value) {
  return typeof value === 'string' && /^[+-]?\d+$/.test(value) &&
    Number(value) >= -2147483648 && Number(value) <= 2147483647;
}

function isBoundedPercent(value) {
  if (typeof value !== 'string' || !/^-?(?:\d*\.)?\d+%$/.test(value)) return false;
  const n = parseFloat(value);
  return Number.isFinite(n) && Math.abs(n) <= 1000;
}

function isBrightnessFilter(value) {
  if (typeof value !== 'string' || value.length > 80) return false;
  const m = /^brightness\(\s*((?:\d*\.)?\d+)(%?)\s*\)$/i.exec(value);
  if (!m) return false;
  const amount = Number(m[1]) / (m[2] ? 100 : 1);
  return Number.isFinite(amount) && amount >= 0;
}

export function isHalfTurnTransform(value) {
  const t = transform({ transform: value });
  return !!t && Math.abs(t.rotateDeg % 360) === 180;
}

function splitTopLevel(input, delimiter) {
  const parts = [];
  let depth = 0, quote = '', start = 0;
  for (let i = 0; i < input.length; i++) {
    const c = input[i];
    if (c === '\\') { i++; continue; }
    if (quote) { if (c === quote) quote = ''; continue; }
    if (c === '"' || c === "'") quote = c;
    else if (c === '(') depth++;
    else if (c === ')') { if (--depth < 0) return; }
    else if (depth === 0 && (delimiter === ',' ? c === ',' : /\s/.test(c))) {
      const part = input.slice(start, i).trim();
      if (part) parts.push(part);
      else if (delimiter === ',') return;
      start = i + 1;
    }
  }
  if (depth !== 0 || quote) return;
  const tail = input.slice(start).trim();
  if (tail) parts.push(tail);
  else if (delimiter === ',') return;
  return parts;
}

function validTextShadow(value) {
  if (typeof value !== 'string' || !value || value.length > 1024) return false;
  const items = splitTopLevel(value.trim(), ',');
  if (!items || !items.length || items.length > 8) return false;
  const len = /^(?:0|-?(?:\d*\.)?\d+px)$/;
  for (const item of items) {
    const tokens = splitTopLevel(item, ' ');
    if (!tokens || tokens.length < 2 || tokens.length > 4) return false;
    let firstLen = tokens.findIndex((t) => len.test(t));
    if (firstLen === -1) return false;
    let endLen = firstLen;
    while (endLen < tokens.length && len.test(tokens[endLen])) endLen++;
    const lengths = tokens.slice(firstLen, endLen);
    if (lengths.length < 2 || lengths.length > 3) return false;
    if (firstLen > 0 && endLen < tokens.length) return false;
    const x = parseFloat(lengths[0]), y = parseFloat(lengths[1]);
    const blur = lengths[2] !== undefined ? parseFloat(lengths[2]) : 0;
    if (!(Math.abs(x) <= 128 && Math.abs(y) <= 128 && blur >= 0 && blur <= 64)) return false;
    const rest = [...tokens.slice(0, firstLen), ...tokens.slice(endLen)];
    if (rest.length > 1) return false;
    if (rest.length === 1 && !colorHex(rest[0])) return false;
  }
  return true;
}

function validWillChange(value) {
  if (typeof value !== 'string' || !value || value.length > 128) return false;
  const trimmed = value.trim().toLowerCase();
  if (trimmed === 'auto') return true;
  const parts = trimmed.split(/\s*,\s*/);
  return parts.length >= 1 && parts.length <= 4 && parts.every((p) => willChangeTokens.has(p));
}

function isBorderTriangleGroup(group, resolve) {
  const map = Object.fromEntries(group);
  if (!/^0(?:px)?$/.test(map.width ?? '') || !/^0(?:px)?$/.test(map.height ?? '')) return false;
  if (map['border-radius'] && !/^0(?:px)?$/.test(map['border-radius'])) return false;
  return resolve.every((fn) => {
    const resolved = {};
    for (const [k, v] of group) {
      const r = fn(v);
      if (r === undefined) return false;
      resolved[k] = r;
    }
    const bg = resolved['background-color'] ?? resolved.background;
    if (bg) {
      const hex = colorHex(bg);
      if (!hex || !(hex.length === 9 && hex.endsWith('00'))) return false;
    }
    return !!borderTriangle(resolved);
  });
}
const checks = {
  display: /^(?:flex|inline-flex|block|grid|none)$/,
  'box-sizing': /^border-box$/,
  'flex-direction': /^(row|column)$/,
  'flex-wrap': /^(wrap|nowrap)$/,
  'align-self': /^(?:auto|center|(?:flex-)?(?:start|end)|stretch|baseline)$/,
  'align-items': /^(?:center|(?:flex-)?(?:start|end)|stretch|baseline)$/,
  'justify-content': /^(?:center|(?:flex-)?(?:start|end)|space-(?:between|around|evenly))$/,
  flex: /^(?:none|auto|\d+(?: \d+(?: (?:0%?|(?:\d*\.)?\d+px|auto))?)?)$/,
  'flex-basis': /^(?:\d*\.)?\d+px$/,
  'flex-grow': number,
  'flex-shrink': number,
  position: /^(absolute|relative)$/,
  cursor: supportedCursor,
  // As in the V1 host, none opts non-field drag surfaces into capture.
  // Other browser touch/zoom negotiation is not represented.
  'touch-action': /^(?:auto|none)$/,
  'user-select': /^(?:none|text)$/,
  'border-radius': px,
  opacity: /^(?:1|0|0?\.\d+)$/,
  font: /^(?:inherit|initial|unset)$/,
  'font-style': /^(?:normal|italic)$/,
  'font-variant-numeric': /^(?:normal|tabular-nums)$/,
  'text-decoration': /^(?:none|line-through)$/,
  'grid-column': /^(?:auto|1\s*\/\s*-1)$/,
  'font-family': /\b(?:monospace|sans-serif|inherit)$/,
  'font-size': px,
  'font-weight': /^(?:[4-7]00|normal|bold)$/,
  'line-height': /^(?:(?:\d*\.)?\d+(?:px)?|inherit|normal)$/,
  'white-space': /^(normal|nowrap|pre-wrap)$/,
  'word-break': /^(normal|break-word)$/,
  'overflow-wrap': /^(normal|break-word)$/,
  'list-style': /^(none|disc)$/,
  'list-style-type': /^(none|disc)$/,
  'text-align': /^(?:left|center|right)$/,
  'text-overflow': /^ellipsis$/,
  'text-transform': /^(?:none|uppercase|lowercase)$/i,
  overflow: /^(?:hidden|clip|visible|auto|scroll)$/,
  'overflow-x': /^(?:auto|scroll)$/,
  'overflow-y': /^(?:auto|scroll)$/,
};

function supported(key, value) {
  if (key === 'transition') return timing(value) !== undefined;
  if (!value) return false;
  if (key === 'border-collapse') return value === 'separate';
  if (key === 'border-spacing') return !!tableSpacing(value);
  if (key === 'text-shadow') return value === 'none';
  if (/^margin-inline-(?:start|end)$/.test(key)) return value === 'auto' || px.test(value.replace(/^-/, ''));
  if (key === 'grid-template-columns') return !!responsiveGrid(value) || supportsFiniteColumns(value);
  if (key === 'transform-origin') return supportsTransform(key, value);
  // Rotation requires known geometry and a solid fill, not just a parsed angle.
  if (key === 'transform') return supportsTransform(key, value) && !/rotate\(/i.test(value);
  if (key === 'outline') return value === 'none' || !!solidOutline(value);
  if (key === 'outline-offset') return /^0(?:px)?$/.test(value);
  if (key === 'box-shadow') return value === 'none' || !!outerShadow(value);
  if (key === 'color' && value === 'inherit') return true;
  if (/^border-(?:top|right|bottom|left)-color$/.test(key)) return !!colorHex(value);
  if (key === 'content') return value === 'none' || value === 'normal' || generatedText(value) !== undefined;
  if (Object.hasOwn(checks, key)) return checks[key].test(value);
  if (/^(?:(?:min|max)-)?(?:width|height)$/.test(key)) return boxSize(key, value) !== undefined;
  if (
    /^(padding|margin|inset)(?:-(?:top|right|bottom|left))?$/.test(key) ||
    /^(top|right|bottom|left)$/.test(key)
  ) {
    const items = value.split(/\s+/);
    if (items.length > (['padding', 'margin', 'inset'].includes(key) ? 4 : 1)) return false;
    if (key.startsWith('margin')) return items.every((v) => v === 'auto' || px.test(v.replace(/^-/, '')));
    return items.every((v) => px.test(key.startsWith('padding') ? v : v.replace(/^-/, '')));
  }
  if (/^(?:background(?:-color)?|color|border-color)$/.test(key)) return !!colorHex(value);
  if (borderKey.test(key)) {
    if (absentBorder.test(value)) return true;
    const stroke = borderStroke(value);
    return !!stroke && !!colorHex(stroke.color);
  }
  return false;
}

// Test unambiguous local variables under both default theme palettes. This is a
// syntax check only. Rendering still resolves scope separately on every node.
export function styleDiagnostics(declarations) {
  const variables = new Map();
  for (const [key, value] of declarations) {
    if (!key.startsWith('--')) continue;
    if (variables.has(key) && variables.get(key) !== value) variables.set(key, 'initial');
    else variables.set(key, value);
  }
  const resolve = ['light', 'dark'].map((theme) => variableResolver(variables, themeVariables(theme)));
  function check(key, value, group = [], tag, context = {}) {
    if (key === 'accent-color')
      return tag === 'checkbox' && resolve.every((fn) => {
        const color = fn(value);
        return ['auto', 'initial', 'unset', 'inherit'].includes(color) || !!colorHex(color);
      });
    if (key === 'resize')
      return resolve.every((fn) => {
        const resolved = fn(value);
        return resolved === 'none' || (tag === 'textarea' && resolved === 'vertical');
      });
    if (key === 'pointer-events')
      return resolve.every((fn) => {
        const resolved = fn(value);
        if (resolved === 'auto') return true;
        return resolved === 'none' && !formControls.has(tag) && !context.includesFormControl;
      });
    if (key === 'vertical-align')
      return resolve.every((fn) => {
        const resolved = fn(value);
        return resolved === 'baseline' ||
          ((tag === 'td' || tag === 'th' || context.onlyTableCells) &&
            ['top', 'middle', 'bottom'].includes(resolved));
      });
    // Only a proven image can use a native mask. A parent filter
    // acts on its composited subtree, including any unmasked images.
    // Inspect literal chains only. A custom property in an unrelated
    // selector cannot prove a mask, and its fallback could contain a blur.
    if (key === 'filter')
      return /^none$/i.test(value) || (tag === 'img' && imageMask(value) !== undefined);
    if (key === 'transform' && tag === 'img' && isHalfTurnTransform(value))
      return true;
    if (key.startsWith('--')) return true;
    // Keep combinations with unsupported whitespace modes diagnostic.
    if (key === 'word-break' && value === 'break-all') {
      const space = Object.fromEntries(group)['white-space'];
      return !space || ['normal', 'nowrap', 'pre', 'pre-wrap'].includes(space);
    }
    if (key === 'z-index') {
      // No reordering of in-flow flex/grid items. If position is set by
      // another selector, keep the warning unless unconditionally proven absolute.
      const { position } = Object.fromEntries(group);
      const effectivePosition = position ?? (context.alwaysAbsolute ? 'absolute' : undefined);
      return value === 'auto' || (effectivePosition === 'absolute' && resolve.every((fn) => isSignedInt32(fn(value))));
    }
    if (key === 'letter-spacing') {
      const size = Object.fromEntries(group)['font-size'];
      return resolve.every((fn) => {
        const spacing = fn(value);
        return ['initial', 'inherit', 'unset'].includes(spacing) ||
          letterSpacingPx(spacing, size && fn(size)) !== undefined;
      });
    }
    if (borderKey.test(key) && !absentBorder.test(value)) {
      // Sides with different widths/colors cannot share one native border.
      // Keep these diagnostic even if a separate projection handles a shape.
      if (group.some(([name, v]) => name !== key && borderKey.test(name) && !absentBorder.test(v)))
        return false;
    }
    if (key === 'gap' || key === 'row-gap' || key === 'column-gap') {
      return resolve.every((fn) => {
        const parts = fn(value)?.split(/\s+/);
        if (!parts || !parts.every((part) => px.test(part) && parseFloat(part) <= 65536)) return false;
        return parts.length <= (key === 'gap' ? 2 : 1);
      });
    }
    if (key === 'border-radius' && !px.test(value)) {
      const { width, height } = Object.fromEntries(group);
      return resolve.every((fn) =>
        supported(key, resolvedRadius(fn(value), width && fn(width), height && fn(height))),
      );
    }
    if (!value.includes('(')) return supported(key, value);
    return resolve.every((fn) => supported(key, fn(value)));
  }

  // Classify genuinely non-blocking render hints and runtime-projected cases
  // separately from unsupported blocking errors. Never swallow arbitrary syntax.
  function hint(key, value, group = [], context = {}) {
    if (!value) return;
    if (key === '-webkit-font-smoothing' && /^antialiased$/i.test(value)) {
      return {
        requested: 'antialiased',
        fallback: 'platform-default',
        reason: 'Native text smoothing cannot be selected per element. Stroke weight may differ.',
      };
    }
    if (key === 'will-change' && validWillChange(value)) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Native compositor manages layer caching automatically.',
      };
    }
    if (key === 'text-shadow' && resolve.every((fn) => validTextShadow(fn(value)))) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Native text rendering omits text-shadow; text remains readable without drop shadow.',
      };
    }
    if (colorProp.test(key) && value.includes('var(') && resolve.every((fn) => bareHsl.test(fn(value) ?? ''))) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Custom property resolves to raw HSL channels without hsl(); ignored as invalid at computed-value time, matching browser CSS.',
      };
    }
    if (key === 'vertical-align' && resolve.every((fn) => /^(?:top|middle|bottom|text-top|text-bottom)$/.test(fn(value) ?? ''))) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Native layout aligns flex items and table cells directly; inline baseline vertical-align uses container alignment.',
      };
    }
    const map = Object.fromEntries(group);
    if (key === 'outline-offset' && /^-?\d+px$/.test(value)) {
      const n = Number.parseInt(value, 10);
      const outline = map.outline;
      if (n >= -32 && n <= 32 && outline && resolve.every((fn) => !!solidOutline(fn(outline)))) {
        return {
          requested: value,
          fallback: 'platform-default',
          reason: 'Bounded outline-offset is painted on controls via native/outset outline layers; non-control boxes fall back to zero offset.',
        };
      }
    }
    if (key === 'filter') {
      if (imageMask(value) !== undefined) {
        if (context.observedOnlyImg) {
          return {
            requested: value,
            fallback: 'platform-default',
            reason: 'Monotone black/white mask applies natively to matching images; non-image matches fall back to paint color masking.',
          };
        }
        return;
      }
      if (!context.explicitImg && !context.observedOnlyImg && isBrightnessFilter(value)) {
        return {
          requested: value,
          fallback: 'platform-default',
          reason: 'Brightness filter adjusts painted colors in the subtree; raster image children use explicit masks.',
        };
      }
    }
    if (key === 'transform' && context.observedOnlyImg && isHalfTurnTransform(value)) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Half-turn rotation applies natively to matching images via rotate180.',
      };
    }
    if (key === 'z-index' && !map.position && context.hasAbsoluteModifier &&
        resolve.every((fn) => isSignedInt32(fn(value)))) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'z-index applies when positioned absolutely; in-flow paint order follows source order.',
      };
    }
    if (/^(?:top|right|bottom|left)$/.test(key)) {
      const effectivePosition = map.position ?? (context.alwaysAbsolute ? 'absolute' : undefined);
      if (effectivePosition === 'absolute' && resolve.every((fn) => isBoundedPercent(fn(value)))) {
        return {
          requested: value,
          fallback: 'platform-default',
          reason: 'Percentage absolute inset resolves against a fixed pixel parent extent in projection.',
        };
      }
    }
    if (borderKey.test(key) && !absentBorder.test(value) && isBorderTriangleGroup(group, resolve)) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Zero-size multi-sided border is projected as a filled triangle polygon.',
      };
    }
    if (key === 'grid-template-columns' && resolve.every((fn) => !!mixedColumns(fn(value)))) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Mixed grid with auto tracks lays out via SDK mixedGrid; intrinsic widths for arbitrary nested components require runtime measurement.',
      };
    }
    if (key === 'display' && value === 'inline-block' && map.overflow === 'hidden' &&
        resolve.every((fn) => Number.isFinite(boxSize('width', fn(map.width ?? ''))) &&
          Number.isFinite(boxSize('height', fn(map.height ?? ''))))) {
      return {
        requested: value,
        fallback: 'platform-default',
        reason: 'Sized clipped inline-block boxes are handled by SDK inlineBoxes and blockified inside flex/grid containers.',
      };
    }
  }

  return { check, hint };
}

export function previewChecks(declarations) {
  return styleDiagnostics(declarations).check;
}
