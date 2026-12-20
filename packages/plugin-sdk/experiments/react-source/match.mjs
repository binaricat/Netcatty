// The index owns static rules only. No per-element cache survives a detached view.
import { computeStyle } from './styles-values.mjs';

const context = Symbol('CSS ancestry');
const aliases = { class: 'className', for: 'htmlFor', readonly: 'readOnly', tabindex: 'tabIndex' };

function attribute(node, name, op, value, insensitive) {
  let raw = node.attrs[name];
  if (raw == null && Object.hasOwn(aliases, name)) raw = node.attrs[aliases[name]];
  if (raw == null || (raw === false && !/^(aria|data)-/.test(name))) return false;
  if (!op) return true;
  let actual = String(raw);
  if (insensitive) {
    actual = actual.toLowerCase();
    value = value.toLowerCase();
  }
  if (op === '=') return actual === value;
  if (!value) return false;
  if (op === '~=') return actual.split(/\s+/).includes(value);
  if (op === '|=') return actual === value || actual.startsWith(value + '-');
  if (op === '^=') return actual.startsWith(value);
  if (op === '$=') return actual.endsWith(value);
  return actual.includes(value);
}

function hasState(node, key) {
  const { state, attrs } = node;
  switch (key) {
    case 'root':
      return !node.parent;
    case 'first-child':
      return !!state.firstChild;
    case 'last-child':
      return !!state.lastChild;
    case 'only-child':
      return state.firstChild && state.lastChild;
    case 'focus-visible':
      return !!state.focusVisible;
    case 'focus':
      return state.focus || state.focusVisible;
    case 'focus-within':
      return state.focusWithin || state.focus || state.focusVisible;
    case 'disabled':
      return Boolean(attrs.disabled || state.disabled);
    case 'enabled':
      return (
        ['input', 'select', 'button', 'textarea', 'option'].includes(node.tag) &&
        !attrs.disabled &&
        !state.disabled
      );
    case 'checked':
      return Boolean(attrs.checked || attrs.selected || state.checked);
    default:
      return Boolean(state[key]);
  }
}

function matchesNode(tests, node, budget) {
  for (const [kind, key, ...args] of tests) {
    switch (kind) {
      case 'tag':
        if (key !== '*' && node.tag !== key) return false;
        break;
      case 'class':
        if (!node.classes.has(key)) return false;
        break;
      case 'id':
        if (node.attrs.id !== key) return false;
        break;
      case 'attr':
        if (!attribute(node, key, ...args)) return false;
        break;
      case 'state':
        if (!hasState(node, key)) return false;
        break;
      default: {
        const any = key.some((branch) => matches(branch, node, budget));
        if (kind === 'not' ? any : !any) return false;
      }
    }
  }
  return true;
}

// Evaluate right to left. Descendant and general sibling matches may backtrack.
function matches(chain, node, budget, i = chain.length - 1) {
  if (--budget.left < 0) throw new RangeError('CSS selector work limit exceeded');
  if (!matchesNode(chain[i][0], node, budget)) return false;
  if (i === 0) return true;
  const relation = chain[i - 1][1];
  const link = relation === '~' || relation === '+' ? 'previous' : 'parent';
  for (let next = node[link]; next; next = next[link]) {
    if (matches(chain, next, budget, i - 1)) return true;
    if (relation === '>' || relation === '+') break;
  }
  return false;
}

function attributes(needed, attrs, className) {
  const copy = Object.create(null);
  for (const key of needed) {
    const value = key === 'class' ? className : attrs[key];
    if (value != null && ['number', 'string', 'boolean'].includes(typeof value)) copy[key] = value;
  }
  return copy;
}

// Extract only keys relevant to selectors. Never retain React children, event
// handlers or arbitrary author objects through descendant and sibling links.
function dependencyKeys(rules) {
  const needed = new Set(['id', 'disabled', 'selected', 'checked']);
  let siblings = false;
  function collect(chain) {
    for (const [tests, relation] of chain) {
      if (relation === '+' || relation === '~') siblings = true;
      for (const [kind, key] of tests) {
        if (kind === 'attr') {
          needed.add(key);
          if (Object.hasOwn(aliases, key)) needed.add(aliases[key]);
        }
        if (Array.isArray(key)) key.forEach(collect);
      }
    }
  }
  for (const rule of rules) collect(rule.chain);
  return { needed, siblings };
}

// Index the compound owning each interactive state, including those left of
// a combinator. An ancestor can need events even if no declaration styles it.
export const interactionBits = { hover: 1, active: 2, focus: 4, 'focus-visible': 8, 'focus-within': 16 };
function interactionIndex(rules) {
  const byKey = new Map();
  function collect(chain, guard = []) {
    for (const [tests] of chain) {
      const basic = tests.filter(([kind]) => ['tag', 'class', 'id', 'attr'].includes(kind));
      if (tests === chain.at(-1)[0]) basic.push(...guard);
      let mask = 0;
      for (const [kind, key] of tests) {
        if (kind === 'state') mask |= interactionBits[key] ?? 0;
        if (Array.isArray(key)) for (const branch of key) collect(branch, basic);
      }
      if (!mask) continue;
      const id = basic.find(([kind]) => kind === 'id');
      const cls = basic.find(([kind]) => kind === 'class');
      const tag = basic.find(([kind]) => kind === 'tag');
      const key = id ? '#' + id[1] : cls ? '.' + cls[1] : (tag?.[1] ?? '*');
      if (!byKey.has(key)) byKey.set(key, []);
      byKey.get(key).push({ basic, mask });
    }
  }
  for (const rule of rules)
    if (!rule.target || ['before', 'after', 'placeholder', '-webkit-scrollbar'].includes(rule.target))
      collect(rule.chain);
  return byKey;
}

export function interactionMask(style) {
  return style?.[context]?.mask ?? 0;
}

function dimensions(parent, state) {
  const sizes = parent?.sizes ?? {};
  const { viewportWidth, viewportHeight, containerWidth, containerHeight } = state;
  if (viewportWidth == null && viewportHeight == null && containerWidth == null && containerHeight == null)
    return sizes;
  return {
    viewportWidth: viewportWidth ?? sizes.viewportWidth,
    viewportHeight: viewportHeight ?? sizes.viewportHeight,
    containerWidth: containerWidth ?? sizes.containerWidth,
    containerHeight: containerHeight ?? sizes.containerHeight,
  };
}

export function indexRules(rules) {
  const index = new Map();
  const { needed, siblings } = dependencyKeys(rules);
  rules.forEach((rule, order) => {
    if (!index.has(rule.key)) index.set(rule.key, []);
    const flag = rule.target === 'before' ? 1 : rule.target === 'after' ? 2 : 0;
    const generates = flag && rule.declarations.some(([name]) => name === 'content') ? flag : 0;
    index.get(rule.key).push({ ...rule, order, generates });
  });
  const reactions = interactionIndex(rules);
  match.siblings = siblings;
  match.interactive = reactions.size > 0;
  // Only content-bearing rules can generate a box. In particular a universal
  // box-sizing reset for *::before should not allocate an extra tree per node.
  match.generated = (style, target) => {
    const node = style?.[context];
    const flag = target === 'before' ? 1 : target === 'after' ? 2 : 0;
    if (!(node?.generated & flag)) return;
    return computeStyle(select(node, target), style);
  };
  const hasScrollbar = rules.some((rule) => rule.target === '-webkit-scrollbar');
  match.scrollbar = (style) => {
    const node = style?.[context];
    if (!hasScrollbar || !node) return;
    const found = select(node, '-webkit-scrollbar');
    if (found.length) return computeStyle(found, style);
  };
  const hasCorner = rules.some((rule) => rule.target === '-webkit-scrollbar-corner');
  const hasTrack = rules.some((rule) => rule.target === '-webkit-scrollbar-track');
  const hasThumb = rules.some((rule) => rule.target === '-webkit-scrollbar-thumb');
  match.scrollbarParts = (style) => {
    const node = style?.[context];
    if ((!hasTrack && !hasThumb && !hasCorner) || !node) return;
    // Electron updates the parts when an ordinary hover rule restyles
    // the scroller. Part-only rules do not subscribe every *:hover origin.
    // Direct handle hover always includes the origin's hover state.
    const active = node.state?.hover ? node : { ...node, state: { ...node.state, hover: true } };
    const corners = hasCorner ? select(node, '-webkit-scrollbar-corner') : [];
    const tracks = hasTrack ? select(node, '-webkit-scrollbar-track') : [];
    const base = hasThumb ? select(node, '-webkit-scrollbar-thumb') : [];
    const direct = hasThumb ? select(active, '-webkit-scrollbar-thumb', true) : [];
    if (!corners.length && !tracks.length && !base.length && !direct.length) return;
    const corner = corners.length ? computeStyle(corners, style) : undefined;
    const track = tracks.length ? computeStyle(tracks, style) : undefined;
    const thumb = base.length ? computeStyle(base, style) : undefined;
    const hover = direct.length === base.length && direct.every((v, i) => v === base[i])
      ? thumb : direct.length ? computeStyle(direct, style) : undefined;
    return { track, thumb, hover, corner };
  };
  const hasPlaceholder = rules.some((rule) => rule.target === 'placeholder');
  match.placeholder = (style) => {
    const node = style?.[context];
    if (!hasPlaceholder || !node || !['input', 'textarea'].includes(node.tag)) return;
    const found = select(node, 'placeholder');
    // A variable-only rule must not replace the native hint with the regular text color.
    if (!found.some((r) => r.declarations.some(([name]) => name === 'color'))) return;
    const hint = computeStyle(found, style);
    if (hint.color?.toLowerCase() === 'currentcolor') hint.color = style.color;
    return hint;
  };
  return match;
  function match(tag, className = '', attrs = {}, parentStyle, state = {}) {
    if (typeof className !== 'string') className = '';
    const parent = parentStyle?.[context];
    const previous = siblings ? state.previousSibling?.[context] : undefined;
    const classes = new Set(className.split(/\s+/).filter(Boolean));
    const { firstChild, lastChild, hover, active, focus, focusVisible, focusWithin, checked, disabled } =
      state;
    const node = {
      tag,
      mask: 0,
      generated: 0,
      classes,
      parent,
      previous,
      attrs: attributes(needed, attrs, className),
      sizes: dimensions(parent, state),
      state: { firstChild, lastChild, hover, active, focus, focusVisible, focusWithin, checked, disabled },
    };
    const found = select(node, state.pseudo ?? '');
    // Pseudo-elements inherit computed variables and text from their own
    // originating element, not the containing element behind it.
    const inherited = state.pseudo
      ? match(tag, className, attrs, parentStyle, { ...state, pseudo: undefined })
      : parentStyle;
    const style = computeStyle(
      found,
      inherited,
      state.pseudo ? undefined : attrs.style,
      state.pseudo ? undefined : state.variables,
      state.pseudo ? undefined : tag,
    );
    Object.defineProperty(style, context, { value: node });
    return style;
  }

  function select(node, target, thumbHover = false) {
    const { tag, attrs, classes } = node;
    const budget = { left: 16384 };
    const found = [];
    const visit = (key) => {
      if (!target && reactions.size) {
        for (const { basic, mask } of reactions.get(key) ?? []) {
          if ((node.mask & mask) !== mask && matchesNode(basic, node, budget)) node.mask |= mask;
        }
      }
      for (const rule of index.get(key) ?? []) {
        if (rule.thumbHover && !thumbHover) continue;
        if (rule.target !== target && (target || !rule.generates)) continue;
        const applicable = rule.conditions.every(([axis, mode, value]) => {
          const size = node.sizes[axis];
          return Number.isFinite(size) && (mode === 'max' ? size <= value : size >= value);
        });
        if (!applicable || !matches(rule.chain, node, budget)) continue;
        if (rule.target === target) found.push(rule);
        else node.generated |= rule.generates;
      }
    };
    visit('*');
    visit(tag);
    if (attrs.id) visit('#' + attrs.id);
    for (const name of classes) visit('.' + name);
    found.sort((a, b) => a.specificity - b.specificity || a.order - b.order);
    return found;
  }
}
