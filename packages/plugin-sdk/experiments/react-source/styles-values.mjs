import { imageMask } from './image-filter.mjs';
import { applyTiming, inkTiming } from './transitions.mjs';
import { evaluate } from './styles-colors.mjs';
export { colorHex } from './styles-colors.mjs';

// Fallbacks for the Electron reference runner's two default presets.
// Passing the current host tokens also works for custom themes.
const defaults = {
  light: {
    background: '216 33% 96%',
    foreground: '222 47% 12%',
    card: '0 0% 100%',
    primary: '208 100% 50%',
    primaryForeground: '0 0% 100%',
    secondary: '220 16% 90%',
    muted: '220 16% 90%',
    mutedForeground: '220 10% 45%',
    destructive: '0 70% 50%',
    border: '220 16% 82%',
    accentForeground: '0 0% 0%',
  },
  dark: {
    background: '220 28% 10%',
    foreground: '210 40% 95%',
    card: '220 22% 12%',
    primary: '200 100% 61%',
    primaryForeground: '220 40% 96%',
    secondary: '220 16% 16%',
    muted: '220 16% 16%',
    mutedForeground: '220 10% 70%',
    destructive: '0 70% 50%',
    border: '220 22% 18%',
    accentForeground: '0 0% 0%',
    secondaryForeground: '210 40% 90%',
    destructiveForeground: '210 40% 96%',
  },
};
export function themeVariables(theme = 'dark') {
  const t =
    theme && typeof theme === 'object'
      ? theme
      : defaults[theme === 'light' || theme === 'snow' ? 'light' : 'dark'];
  const primary = t.accent ?? t.primary;
  const foreground = t.accentForeground ?? t.primaryForeground;
  return {
    '--background': t.background,
    '--foreground': t.foreground,
    '--card': t.card,
    '--card-foreground': t.cardForeground ?? t.foreground,
    '--popover': t.popover ?? t.card,
    '--popover-foreground': t.popoverForeground ?? t.foreground,
    '--primary': primary,
    '--primary-foreground': foreground,
    '--accent': primary,
    '--accent-foreground': foreground,
    '--secondary': t.secondary,
    '--secondary-foreground': t.secondaryForeground ?? t.foreground,
    '--muted': t.muted,
    '--muted-foreground': t.mutedForeground,
    '--destructive': t.destructive,
    '--destructive-foreground': t.destructiveForeground ?? t.primaryForeground,
    '--border': t.border,
    '--input': t.input ?? t.border,
    '--ring': primary,
    '--radius': '8px',
    '--font-sans': '-apple-system,sans-serif',
    '--font-mono': '"JetBrains Mono",monospace',
  };
}

// Apply only during painting. Keep authored values intact for event targets,
// accessible labels, input editing and option selection.
export function displayText(style, value) {
  if (typeof value !== 'string') return value;
  switch (style['text-transform']?.toLowerCase()) {
    case 'uppercase':
      return value.toUpperCase();
    case 'lowercase':
      return value.toLowerCase();
    default:
      return value;
  }
}

// A parent filters the painted subtree, not the inherited CSS color.
// Keep only the gain and the clipping ceiling, never the ancestor chain.
const brightness = Symbol('paint brightness');
function brightnessFor(value, parent) {
  if (!value || value.length > 80) return parent;
  const match = /^brightness\(\s*((?:\d*\.)?\d+)(%?)\s*\)$/i.exec(value);
  if (!match) return parent;
  const local = Number(match[1]) / (match[2] ? 100 : 1);
  if (local === 1) return parent;
  const gain = parent?.gain ?? 1;
  return { gain: Math.min(255, local * gain), ceiling: Math.min(parent?.ceiling ?? 255, 255 * gain) };
}

export function paintColor(style, value) {
  if (value === undefined) return;
  const effect = style[brightness] ?? brightnessFor(style.filter);
  if (!effect) return value;
  if (effect.mask) return ((effect.mask === 'white' ? 0xffffff00 : 0) | (value & 255)) >>> 0;
  const channel = (shift) => Math.round(Math.min(effect.ceiling, ((value >>> shift) & 255) * effect.gain));
  return ((channel(24) << 24) | (channel(16) << 16) | (channel(8) << 8) | (value & 255)) >>> 0;
}

const variables = Symbol('computed variables');
const inherited = new Set(
  'accent-color border-collapse border-spacing color cursor pointer-events direction font-family font-size font-style font-weight font-variant-numeric letter-spacing line-height list-style list-style-type text-align text-transform user-select visibility white-space word-break overflow-wrap'.split(
    ' ',
  ),
);
const unitless = new Set(
  'opacity z-index flex flex-shrink flex-grow font-weight line-height order grid-column grid-row'.split(' '),
);

// A later shorthand resets previously cascaded longhands. Keep a winning
// declaration at its last position, including inline and important overrides.
const sides = ['top', 'right', 'bottom', 'left'];
const borders = sides.map((side) => 'border-' + side);
const borderColors = borders.map((key) => key + '-color');
const resets = {
  padding: sides.map((s) => 'padding-' + s),
  margin: sides.map((s) => 'margin-' + s),
  inset: sides,
  gap: ['row-gap', 'column-gap'],
  border: [...borders, ...borderColors, 'border-color'],
  'border-color': borderColors,
  ...Object.fromEntries(borders.map((key) => [key, [key + '-color']])),
  background: ['background-color', 'background-clip'],
  flex: ['flex-grow', 'flex-shrink', 'flex-basis'],
  overflow: ['overflow-x', 'overflow-y'],
};
// A percentage corner is elliptical except on a square. Only turn it
// into a native circular radius when both dimensions are known.
export function resolvedRadius(value, width, height) {
  if (!value) return value;
  if (/\s/.test(value)) {
    const corners = value.split(/\s+/).map((v) => (v === '0' ? '0px' : v));
    if (corners.length > 4 || !corners.every((v) => v === corners[0])) return value;
    value = corners[0];
  }
  if (!/^(?:\d*\.)?\d+%$/.test(value) || !/^(?:\d*\.)?\d+px$/.test(width) || width !== height) return value;
  const size = parseFloat(width);
  if (!(size > 0 && size <= 65536)) return value;
  return (size * Math.min(50, parseFloat(value))) / 100 + 'px';
}

// The host accepts a single side and color. Keep each override on its own
// side so it cannot recolor an unrelated border or create a missing one.
function applySideColors(style, cascade) {
  const wholeBorder = style.border && !/^(?:none|0(?:px)?)(?: |$)/.test(style.border);
  let general = wholeBorder ? undefined : style['border-color'];
  let applied = false;
  for (const name of cascade.keys()) {
    // The shorthand supplies its own color if it follows border-color.
    if (name === 'border-color') general = undefined;
    if (!style[name] || !borders.includes(name)) continue;
    const color = style[name + '-color'] ?? general;
    if (color)
      style[name] = style[name].replace(
        /^([.\d]+px\s+(?:solid|dashed|dotted))(?:\s.*)?$/,
        (_, prefix) => prefix + ' ' + color,
      );
    applied = true;
  }
  if (!wholeBorder && applied) delete style['border-color'];
}

// Positive pixel bases map to the main-axis starting size. Keep separate
// and cross-axis dimensions intact; never size an out-of-flow child.
function applyFlexBasis(style, parent) {
  if (parent?.display !== 'flex' && parent?.display !== 'inline-flex') return;
  if (style.position === 'absolute' || style.position === 'fixed' || style.display === 'none') return;
  const axis = parent['flex-direction']?.startsWith('column') ? 'height' : 'width';
  if (style[axis] && !/^(?:auto|0(?:px)?)$/.test(style[axis])) return;
  const parts = style.flex?.split(/\s+/);
  const basis = style['flex-basis'] ?? parts?.[2];
  if (!/^(?:\d*\.)?\d+px$/.test(basis) || !(parseFloat(basis) > 0 && parseFloat(basis) <= 65536)) return;
  if (parts && style['flex-basis'] && /^\d+$/.test(parts[0])) {
    // A numeric shorthand without a third token would otherwise reset
    // the basis to zero when translated to native flex growth.
    style.flex = [parts[0], parts[1] ?? '1', basis].join(' ');
  }
  style[axis] = basis;
}

function declare(map, key, value) {
  map.delete(key);
  map.set(key, value);
}

export function inlineDeclarations(style, local) {
  if (!style || typeof style !== 'object') return;
  for (const [key, v] of Object.entries(style)) {
    const custom = key.startsWith('--');
    const name = custom ? key : key.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
    if (typeof v === 'number' && Number.isFinite(v))
      declare(local, name, String(v) + (custom || unitless.has(name) || !v ? '' : 'px'));
    if (typeof v === 'string' && v.trim()) declare(local, name, v.trim());
  }
}

function computeVariables(raw, inheritedVars) {
  if (!raw.size) return inheritedVars;
  const result = Object.assign(Object.create(null), inheritedVars);
  const seen = new Set(),
    path = [],
    invalid = new Set();
  function resolve(name) {
    if (!raw.has(name) || seen.has(name)) return result[name];
    if (path.length >= 32) return;
    const loop = path.indexOf(name);
    if (loop !== -1) {
      for (const key of path.slice(loop)) invalid.add(key);
      return;
    }
    path.push(name);
    const value = raw.get(name);
    const computed =
      value === 'inherit' || value === 'unset'
        ? inheritedVars?.[name]
        : value === 'initial'
          ? undefined
          : evaluate(value, resolve);
    result[name] = invalid.has(name) ? undefined : computed;
    path.pop();
    seen.add(name);
    return result[name];
  }
  for (const name of raw.keys()) resolve(name);
  return result;
}

export function variableResolver(raw, theme) {
  const vars = computeVariables(raw, theme);
  return (value) => evaluate(value, (key) => vars?.[key]);
}

const controls = new Set(['button', 'input', 'select', 'textarea']);
const fontProperties = [
  'font-size',
  'font-weight',
  'font-style',
  'font-family',
  'font-variant-numeric',
  'line-height',
];
function inherit(style, key, parent) {
  if (parent?.[key] === undefined) delete style[key];
  else style[key] = parent[key];
}

// Resolve em against the declaring element once. A descendant with another
// font size inherits the computed length. Bare numbers are already resolved.
export function letterSpacingPx(value, fontSize = '16px') {
  let spacing = value;
  if (typeof value === 'string') {
    if (/^normal$/i.test(value)) return 0;
    const match = /^([+-]?(?:\d*\.)?\d+)(px|em)?$/i.exec(value);
    if (!match) return;
    spacing = Number(match[1]);
    if (!match[2] && spacing !== 0) return;
    if (match[2]?.toLowerCase() === 'em') {
      if (!/^(?:\d*\.)?\d+px$/i.test(fontSize)) return;
      const size = parseFloat(fontSize);
      if (size < 1 || size > 256) return;
      spacing *= size;
    }
  }
  if (Number.isFinite(spacing) && spacing >= -16 && spacing <= 64) return spacing;
}

export function computeStyle(found, parent, inline, theme, tag) {
  const style = Object.create(null);
  if (parent) for (const key of inherited) if (Object.hasOwn(parent, key)) style[key] = parent[key];
  // UA defaults precede author rules and also apply to nested spans.
  if (tag === 'pre') {
    style['white-space'] = 'pre';
    style['font-family'] = 'monospace';
  }
  if (tag === 'h4' || tag === 'th') style['font-weight'] = 'bold';
  if (tag === 'i' || tag === 'em') style['font-style'] = 'italic';
  if (tag === 's' || tag === 'del') style['text-decoration'] = 'line-through';
  // Browser controls start with their own font shorthand. They do not
  // inherit a tall paragraph line height unless the author opts in.
  // Descendants may change fonts. Resolve normal leading at the leaf.
  if (controls.has(tag) && style['line-height'] != null) style['line-height'] = 'normal';
  const cascade = new Map(),
    important = new Map(),
    custom = new Map();
  if (theme)
    for (const [name, value] of Object.entries(theme))
      if (name.startsWith('--') && typeof value === 'string') custom.set(name, value);
  for (const rule of found)
    for (const [key, value, priority] of rule.declarations) {
      declare(priority ? important : cascade, key, value);
    }
  inlineDeclarations(inline, cascade);
  for (const [key, value] of important) declare(cascade, key, value);
  // Chromium supplies its own single-line control face. Let nested labels inherit it,
  // but never override an author's font shorthand or explicit family.
  if ((tag === 'button' || tag === 'select' || tag === 'input') && !cascade.has('font') && !cascade.has('font-family'))
    style['font-family'] = '-webkit-small-control';
  for (const [key, value] of cascade) if (key.startsWith('--')) custom.set(key, value);
  const vars = computeVariables(custom, parent?.[variables]);
  Object.defineProperty(style, variables, { value: vars });
  const lookup = (name) => vars?.[name];
  for (const [name, value] of cascade) {
    if (name.startsWith('--')) continue;
    if (Object.hasOwn(resets, name)) for (const key of resets[name]) delete style[key];
    const computed = evaluate(value, lookup);
    if (name === 'font' && ['inherit', 'initial', 'unset'].includes(computed)) {
      for (const key of fontProperties) inherit(style, key, computed === 'initial' ? null : parent);
    } else if (computed === 'initial') delete style[name];
    else if (computed === 'inherit' || (computed === 'unset' && inherited.has(name)))
      inherit(style, name, parent);
    else if (computed !== undefined && computed !== 'unset') style[name] = computed;
  }
  // Flex and grid items are blockified after the cascade. Keep inline
  // semantics in ordinary text flow. Use the actual parent, not a guess
  // based on a selector or on the shape of the child.
  if (style.display === 'inline-block' &&
      (style.position === 'absolute' || ['flex', 'inline-flex', 'grid'].includes(parent?.display)))
    style.display = 'block';
  // Simple block buttons use a centered anonymous label by default.
  // Flex/grid buttons already position their children via their container.
  if (tag === 'button' && ['block', 'inline-block'].includes(style.display) &&
      !cascade.has('text-align')) style['text-align'] = 'center';
  if (typeof style['letter-spacing'] === 'string') {
    const spacing = letterSpacingPx(style['letter-spacing'], style['font-size']);
    if (spacing === undefined) inherit(style, 'letter-spacing', parent);
    else style['letter-spacing'] = spacing;
  }
  if (style.flex || style['flex-basis']) applyFlexBasis(style, parent);
  if (style['border-radius'])
    style['border-radius'] = resolvedRadius(style['border-radius'], style.width, style.height);
  if (
    style['border-color'] ||
    style['border-top-color'] ||
    style['border-right-color'] ||
    style['border-bottom-color'] ||
    style['border-left-color']
  )
    applySideColors(style, cascade);
  // A decoration extends through nested text even when the child supplies
  // 'none'. Absolute boxes and atomic inline boxes start a new context.
  if (parent?.['text-decoration'] === 'line-through' && !controls.has(tag) &&
      style.position !== 'absolute' && style.position !== 'fixed' &&
      !['inline-block', 'inline-flex', 'inline-grid'].includes(style.display))
    style['text-decoration'] = 'line-through';
  if (style.transition || parent?.[inkTiming]) {
    const color = cascade.get('color');
    applyTiming(style, parent, !color || color === 'inherit' || color === 'unset');
  }
  // An image filter covers its own box, including translucent borders
  // and shadows. Preserve alpha in exactly the same way as for the pixels.
  const mask = tag === 'img' && imageMask(style.filter);
  const effect = mask ? { mask } : brightnessFor(style.filter, parent?.[brightness]);
  if (effect) Object.defineProperty(style, brightness, { value: effect });
  return style;
}
