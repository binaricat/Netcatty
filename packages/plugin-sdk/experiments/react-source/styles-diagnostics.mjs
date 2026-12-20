import { tableSpacing } from './table-flow.mjs';
import { imageMask } from './image-filter.mjs';
// This gate checks values against the primitives currently drawn by layout.mjs.
// Unknown values must remain visible in the build report, even if matching works.
import { timing } from './transitions.mjs';
import { borderStroke, boxSize, outerShadow, responsiveGrid, solidOutline, supportedCursor } from './layout.mjs';
import { supportsFiniteColumns } from './mixed-grid.mjs';
import { supportsTransform } from './transforms.mjs';
import { generatedText } from './styles-content.mjs';
import { colorHex, letterSpacingPx, resolvedRadius, variableResolver, themeVariables } from './styles-values.mjs';

const px = /^(?:0|(?:\d*\.)?\d+px)$/;
const number = /^(?:\d*\.)?\d+$/;
const borderKey = /^border(?:-(?:top|right|bottom|left))?$/;
const absentBorder = /^(?:none|0(?:px)?)$/;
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
export function previewChecks(declarations) {
  const variables = new Map();
  for (const [key, value] of declarations) {
    if (!key.startsWith('--')) continue;
    if (variables.has(key) && variables.get(key) !== value) variables.set(key, 'initial');
    else variables.set(key, value);
  }
  const resolve = ['light', 'dark'].map((theme) => variableResolver(variables, themeVariables(theme)));
  return (key, value, group = [], tag) => {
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
    // Only a proven image can use a native mask. A parent filter
    // acts on its composited subtree, including any unmasked images.
    // Inspect literal chains only. A custom property in an unrelated
    // selector cannot prove a mask, and its fallback could contain a blur.
    if (key === 'filter')
      return /^none$/i.test(value) || (tag === 'img' && imageMask(value) !== undefined);
    if (key.startsWith('--')) return true;
    // Keep combinations with unsupported whitespace modes diagnostic.
    if (key === 'word-break' && value === 'break-all') {
      const space = Object.fromEntries(group)['white-space'];
      return !space || ['normal', 'nowrap', 'pre', 'pre-wrap'].includes(space);
    }
    if (key === 'z-index') {
      // No reordering of in-flow flex/grid items. If position is set by
      // another selector, keep the warning until its cascade is known.
      const { position } = Object.fromEntries(group);
      return value === 'auto' || (position === 'absolute' && resolve.every((fn) => {
        const layer = fn(value);
        return /^[+-]?\d+$/.test(layer) && Number(layer) >= -2147483648 && Number(layer) <= 2147483647;
      }));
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
      const rules = Object.fromEntries(group);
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
  };
}
