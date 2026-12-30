// Experimental JSX target. Only the primitives used by this probe may be emitted.
import {
  createContext,
  createElement as h,
  Fragment,
  useContext,
  Children,
  useState,
  useEffect,
  useLayoutEffect,
  useMemo,
  cloneElement,
} from 'react';
import {
  Grid,
  Select,
  Divider,
  usePluginViewport,
  Stack,
  Text,
  Image,
  Input,
  Textarea,
  Checkbox,
  Button,
  Popover,
  ScrollArea,
  registerHostReactView as register,
  usePluginShortcuts,
} from '../../dist/hostReconciler.js';

import { PLUGIN_ACCESSIBLE_ROLES } from '@netcatty/plugin-contract';
import { inlineBoxes } from './styles-inline.mjs';
import { inkTiming } from './transitions.mjs';
import { displayText, paintColor, themeVariables } from './styles-values.mjs';
import { box, flow, imageMask, rgba, typography } from './layout.mjs';
import { RenderError } from './render-error.mjs';
import { VerticalTextarea, verticalEdges } from './textarea-resize.mjs';
import { headerMetrics } from './header-metrics.mjs';
import { tableFlow } from './table-flow.mjs';
import { mixedGrid } from './mixed-grid.mjs';
import { rotatedLabel } from './rotated-label.mjs';
import { imageHalfTurn } from './image-orientation.mjs';
import { project, scaleText } from './projection.mjs';
import { bindCheckboxLabel, bindNumericField, createEventNode, createPointerCapture, eventProps, pointerGesture } from './events.mjs';
import { FirstLayout, firstLayout } from './first-layout.mjs';
import { useMeasuredRef } from './measurement.mjs';
import { basicViews, validAnchor } from './boundary.mjs';
import { buttonContentLayout, generatedContent, outsetStrokes } from './pseudo.mjs';
import { scrollbarProps } from './scrollbar-pseudo.mjs';
import { useInteractionStyle } from './interaction-style.mjs';
import { viewLifetime } from './view-lifetime.mjs';
import { indexRules } from './match.mjs';

export { Fragment, usePluginShortcuts };
export { useViewVisible, useVisibleInterval } from '../../dist/hostReconciler.js';
const Styles = createContext(null);
export function useSourceVariables() { return useContext(Styles)?.variables; }
export function useSourceLocale() { return useContext(Styles)?.locale; }
const Parent = createContext(null);
const environments = new WeakMap();
export function bindEnvironment(views, environment, clipboard, activation, operations) {
  environments.set(views, { environment, clipboard, activation, operations });
}
export function registerHostReactView(views, id, render, rules = []) {
  return registerSemanticView(basicViews(views), id, render, rules, views);
}

export function registerSemanticView(views, id, render, rules = [], owner = views) {
  const match = indexRules(rules);
  const { environment, clipboard, activation, operations } = environments.get(owner) ?? {};
  const Root = viewLifetime(render, activation, operations);
  function View() {
    const size = usePluginViewport();
    const frame = useMemo(() => firstLayout(clipboard), []);
    useEffect(() => () => frame.events.close(), [frame]);
    const [theme, setTheme] = useState(environment);
    useEffect(() => {
      if (!environment?.onDidChange) return;
      const sub = environment.onDidChange((e) => setTheme({ ...e }));
      return () => sub.dispose();
    }, []);
    const value = useMemo(
      () => ({
        match,
        frame,
        locale: theme?.locale,
        viewportWidth: size?.width,
        viewportHeight: size?.height,
        // Like Electron, the root surface establishes an inline-size container.
        containerWidth: size?.width,
        dark: ['dark', 'midnight'].includes(theme?.theme),
        variables: { ...themeVariables(theme?.theme ?? 'light'), ...theme?.themeTokens },
      }),
      [size, theme, frame],
    );
    return h(FirstLayout.Provider, { value: frame }, h(Styles.Provider, { value }, h(Root)));
  }
  // Unmount the entire failed view, including its timers and subscriptions.
  return register(views, id, () => h(RenderError, null, h(View)), { compactIds: true });
}

export function createSourceElement(type, props, ...children) {
  if (typeof type !== 'string') return h(type, props, ...children);
  const { key, ...attrs } = props ?? {};
  if (children.length) attrs.children = h(Fragment, null, ...children).props.children;
  return h(type === 'table' ? AutoTable : Element, { tag: type, attrs, key });
}

export function jsx(type, props, key) {
  return typeof type === 'string'
    ? h(type === 'table' ? AutoTable : Element, { tag: type, attrs: props, key })
    : h(type, key === undefined ? props : { ...props, key });
}
export const jsxs = jsx;

function decorative(props) {
  return props['aria-hidden'] === true || props['aria-hidden'] === 'true';
}

function label(node, first = false) {
  if (typeof node === 'string' || typeof node === 'number') return String(node);
  if (Array.isArray(node)) {
    const parts = node.map((child) => label(child, first)).filter(Boolean);
    return first ? parts[0] : parts.join('');
  }
  const props = node?.props?.attrs ?? node?.props;
  if (props && (first || node.props?.tag === 'img') && decorative(props)) return '';
  return props ? label(props.children, first) || props.alt || '' : '';
}

function optionsOf(children, group, disabled = false) {
  return Children.toArray(children).flatMap((child) => {
    if (child.type === Fragment) return optionsOf(child.props.children, group, disabled);
    const { tag, attrs } = child.props ?? {};
    if (tag === 'optgroup') return optionsOf(attrs.children, attrs.label, attrs.disabled);
    if (tag !== 'option') return [];
    const text = label(attrs.children);
    return [
      {
        value: String(attrs.value ?? text),
        label: attrs.label ?? text,
        disabled: disabled || attrs.disabled,
        group,
      },
    ];
  });
}

// Preserve safe ids so an anchor can be measured before its menu first opens.
function anchorName(id, required = false) {
  if (typeof id !== 'string' || !id) return;
  if (validAnchor(id)) return id;
  if (required) throw new Error('Popover anchors require a short alphanumeric id');
}

const pointerEvents = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'contextmenu', 'dblclick'];
const commonEvents = ['mouseenter', 'mouseleave', 'focusin', 'focusout', 'keydown', 'keyup'];

// For labels entirely outside the control face's script coverage, let the
// system select a single face. This avoids applying Latin baseline metrics
// to fallback-only glyph runs. Keep mixed labels on the normal shaping path.
function fallbackOnly(value) {
  return typeof value === 'string' &&
      /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u.test(value) &&
      // ASCII math symbols also use the control face. Keep punctuation
      // (including a trailing ellipsis) with the surrounding fallback text.
      !/[a-zA-Z0-9+<=>|~]/.test(value);
}
function selectableRun(node) {
  for (let n = node; n; n = n.parent)
    if (n.tag === 'button' || n.tag === 'select') return false;
  return true;
}
function textRun(style, text, child, extra) {
  const value = displayText(style, child);
  const props = { ...text, ...extra };
  // The default control face lacks Han and kana glyphs. Their fallback
  // contributes both ascent and descent, including on mixed-script lines.
  // Match Chromium's separate rounding at 2x (1060/340 units per em).
  if (props.controlFont && style['line-height'] === 'normal' && props.fontSize &&
      typeof value === 'string' && /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u.test(value)) {
    const em = props.fontSize * 2;
    const height = (Math.round(em * 1.06) + Math.round(em * 0.34)) / 2;
    props.lineHeight = Math.max(props.lineHeight ?? 0, height);
  }
  if (props.controlFont && fallbackOnly(value)) delete props.controlFont;
  // A single Latin word has no normal line break opportunity. Rounding a
  // fractional control width to the device grid must not split its last glyph.
  if (props.controlFont && !props.layout && typeof value === 'string' && value.length <= 256 &&
      /^[\p{Script=Latin}\p{Mark}\p{Number}_]+$/u.test(value) &&
      !['break-all', 'break-word'].includes(style['word-break']) &&
      !['anywhere', 'break-word'].includes(style['overflow-wrap']))
    props.noWrap = true;
  if (style[inkTiming] && props.colorRgba != null) {
    props.layout = { ...props.layout, easeMs: { ...props.layout?.easeMs, color: style[inkTiming] } };
  }
  return h(Text, props, value);
}

// Keep explicit hover text independent of the control's accessible name.
// Bound work even when a plugin supplies a very long title.
function boundedLabel(title) {
  if (typeof title !== 'string') return;
  let text = '';
  let count = 0;
  for (const ch of title) {
    if (++count > 512) break;
    const code = ch.codePointAt(0);
    text += code < 32 || code === 127 || (code >= 0xd800 && code <= 0xdfff) ? ' ' : ch;
  }
  return text.trim() || undefined;
}

// Give a directly wrapped control the text of its label. Collect plain
// captions only, without evaluating author components or retaining their
// elements in the field. Bound traversal even for deeply nested decorations.
function fieldCaption(children) {
  let text = '';
  let remaining = 512;
  function visit(value, depth) {
    if (depth > 32 || --remaining < 0 || text.length >= 1024) return;
    if (typeof value === 'string' || typeof value === 'number') {
      text += ' ' + String(value).slice(0, 1024 - text.length);
    } else if (Array.isArray(value)) {
      for (const child of value) {
        if (remaining <= 0 || text.length >= 1024) break;
        visit(child, depth + 1);
      }
    } else if (value?.type === Fragment) {
      visit(value.props.children, depth + 1);
    } else if (value?.type === Element) {
      const { tag, attrs } = value.props;
      // Overlays (such as editor completions, diagnostics and line numbers)
      // are transient content. They must not rename the field during scroll.
      if (attrs.style?.position === 'absolute' || attrs.style?.position === 'fixed' || attrs.onClick) return;
      if (attrs.hidden || attrs.inert || decorative(attrs) ||
          attrs.style?.display === 'none' || attrs.style?.visibility === 'hidden') return;
      if (['span', 'strong', 'small', 'b', 'i', 'em', 'code', 'div'].includes(tag))
        visit(attrs.children, depth + 1);
    }
  }
  visit(children, 0);
  return boundedLabel(text.trim().replace(/\s+/g, ' '));
}

// Accessibility metadata never opts a node into focus, events or modal behavior.
function describe(layout, tag, p) {
  const label = boundedLabel(p['aria-label']);
  if (label) layout.ariaLabel = label;
  if (p.role === 'status' && p['aria-live'] === 'off') layout.role = 'group';
  else if (PLUGIN_ACCESSIBLE_ROLES.includes(p.role)) layout.role = p.role;
  else if (p.role == null && /^h[1-6]$/.test(tag)) layout.role = 'heading';
  else if (label && tag === 'nav') layout.role = 'navigation';
  else if (label && tag === 'section') layout.role = 'region';
  // A native status region needs a current, bounded announcement. Reuse
  // caption traversal so this never reads control values or evaluates JSX.
  if (layout.role === 'heading' && /^h[1-6]$/.test(tag)) layout.headingLevel = Number(tag[1]);
  if ((layout.role === 'status' || layout.role === 'heading') && !label) {
    const message = fieldCaption(p.children);
    if (message) layout.ariaLabel = message;
  }
  for (const [attr, key] of accessibilityStates) {
    const value = p[attr];
    if (value === true || value === 'true') layout[key] = true;
    else if (value === false || value === 'false') layout[key] = false;
    else if (key === 'ariaPressed' && value === 'mixed') layout[key] = value;
  }
  if (tag === 'button') {
    const popup = p['aria-haspopup'];
    if (popup === true || popup === 'true') return 'menu';
    if (['menu', 'listbox', 'tree', 'grid', 'dialog'].includes(popup)) return popup;
  }
}
const accessibilityStates = [
  ['aria-selected', 'ariaSelected'],
  ['aria-expanded', 'ariaExpanded'],
  ['aria-pressed', 'ariaPressed'],
];

// Keep the receipt on the mounted target, not in a process-wide id map.
function LabelledField({ owner, children }) {
  const [focusRequest, focus] = useState();
  useLayoutEffect(() => {
    if (!owner) return;
    owner.focusField = focus;
    return () => { delete owner.focusField; };
  }, [owner]);
  return owner ? cloneElement(children, { focusRequest }) : children;
}

function NumericField({ node, field }) {
  useLayoutEffect(() => {
    if (!field.props.disabled && !field.props.readOnly) return bindNumericField(node);
  }, [node, field]);
  return field;
}

function horizontalEdges(layout) {
  const sides = layout.border === 'all' ? 2 : ['left', 'right'].includes(layout.border) ? 1 : 0;
  return (layout.pl ?? 0) + (layout.pr ?? 0) + sides * (layout.borderWidthPx ?? 1);
}

// A native input stretches to fill its container. In a wrapping row the
// browser first measures the preferred width of an auto-sized column. For
// the default macOS control face (Arial), Blink uses the average advance
// for all but the last character and reserves the ascent for the last.
function sizeAutoField(layout, attrs, text, minWidth, scale) {
  if (layout.absolute || layout.width != null || !text.controlFont || !text.fontSize ||
      !['text', 'email', 'tel', 'url'].includes(attrs.type ?? 'text')) return;
  const requested = typeof attrs.size === 'string' ? Number(attrs.size) : attrs.size;
  const chars = Number.isSafeInteger(requested) && requested > 0 ? requested : 20;
  const ratio = globalThis.devicePixelRatio;
  const pixels = Number.isFinite(ratio) && ratio >= 1 && ratio <= 8 ? ratio : 2;
  const em = text.fontSize * pixels;
  const advance = Math.max(em / 2, Math.round(em / 2));
  const ascent = Math.round(em * 1854 / 2048);
  const content = Math.ceil((chars - 1) * advance + ascent) / pixels;
  const preferred = Math.min(65536, content * scale + horizontalEdges(layout));
  if (preferred <= minWidth) return;
  layout.width = preferred;
  layout.maxWidth ??= '100%';
}

// Native fields normally fill the available space. When an auto-sized
// flex item wraps a field with a definite width, that width also contributes
// to the item's automatic minimum. An absolute adornment adds no width.
function fieldMinimum(style, attrs, scale) {
  if (attrs.hidden || attrs.type === 'hidden' || style.display === 'none' ||
      style.visibility === 'hidden' || style.transform) return 0;
  const child = box(style);
  if (child.absolute || !Number.isFinite(child.width) || child.flex != null) return 0;
  const width = Math.max(Number.isFinite(child.minWidth) ? child.minWidth : 0,
    Math.min(child.width, Number.isFinite(child.maxWidth) ? child.maxWidth : Infinity));
  return (width + (Number(child.ml) || 0) + (Number(child.mr) || 0)) * scale;
}

function AutoTable(props) {
  const [sample, setSample] = useState(null);
  return h(Element, { ...props, sample, setSample });
}

function Element({ tag, attrs: p, computed, tableTrack, focusRequest, caption, sample, setSample }) {
  const root = useContext(Styles);
  const parent = useContext(Parent);
  const interaction = useInteractionStyle(root, parent?.interaction, tag, p, computed, focusRequest);
  const { style } = interaction;
  const hidden = p.hidden || style.display === 'none' || style.visibility === 'hidden';
  const node = hidden ? null : createEventNode(tag, p, parent?.node);
  // Native form fields keep their own text selection and control gestures.
  const dragSurface = style['touch-action'] === 'none' && !['input', 'textarea', 'select'].includes(tag);
  const gesture = !interaction.inert && pointerGesture(node, interaction.tracksPress, dragSurface);
  const captures = !!gesture;
  if (gesture === 'drag') node.dragSurface = true;
  const capture = useMemo(() => (captures ? createPointerCapture() : null), [captures]);
  useLayoutEffect(() => capture?.release, [capture]);
  capture?.bind(node);
  const handle = useMeasuredRef(hidden ? null : p.ref, interaction.invalidate, root.frame,
    !hidden && tag === 'textarea', node?.target.dataset);
  const selection = handle?.selection;
  if (hidden) return null;
  node.scope = root.frame.events;
  handle?.bind(node);
  selection?.bind(node);
  const layout = box(style, tag === 'input' && p.type === 'checkbox'
    ? { focusVisible: interaction.focusVisible, dark: root.dark } : undefined);
  if (parent?.inlineMargins && style.display === 'inline-block')
    parent.inlineMargins(layout);
  // A page may opt in to workspace shortcuts before a control has focus.
  // Never promote markers from detached popovers or nested content.
  if (!root.portal && !parent?.node?.parent && p['data-plugin-chrome'] === 'full-bleed' &&
      ['div', 'main', 'section', 'article'].includes(tag)) layout.pageChrome = 'full-bleed';
  // Normal block flow stacks children at their intrinsic height. The
  // column used for this in GPUI would otherwise shrink rows to the
  // viewport even when the author requested scrolling.
  if (parent?.blockScroll && !layout.absolute) layout.flexShrink ??= 0;
  // The scroll area's extra content wrapper measures children before flex
  // distribution. Keep a zero-basis child with an explicit minimum from
  // contributing its descendants' full intrinsic height to that wrapper.
  if (parent?.scrollColumn && layout.flex > 0 && layout.height == null &&
      layout.minHeight != null && !layout.absolute) layout.height = 0;
  // Defaults of the isolated browser document. Resolve each side after
  // author styles so a reset or a single overridden margin wins.
  if (tag === 'p' && (!style.display || style.display === 'block')) {
    const em = typography(tag, style).fontSize;
    if (em != null) {
      layout.mt ??= em;
      layout.mb ??= em;
    }
  }
  if (tag === 'input' && p.type === 'checkbox') {
    layout.width ??= 13;
    layout.height ??= 13;
    layout.mt ??= 3;
    layout.mr ??= 3;
    layout.mb ??= 3;
    layout.ml ??= 4;
  }
  // GPUI's outer shadow also paints underneath a transparent box. A
  // shadowed portal surface sits directly on the opaque menu background.
  if (root.portal && !parent && layout.shadow && layout.backgroundRgba == null)
    layout.backgroundRgba = rgba('hsl(' + root.variables['--popover'] + ')');
  const metrics = setSample && headerMetrics(root.frame, sample, setSample);
  const table = tableFlow(tag, p.children, layout, tableTrack, style, root.match, metrics?.read);
  const projection = project(layout, style, parent?.projection);
  // A positioned overlay shields its underlying siblings from clicks and
  // scrolls. Decorative layers must still allow input through.
  if (layout.absolute && Number(style['z-index']) > 0 && style['pointer-events'] !== 'none')
    layout.occlude = true;
  const inert = !!(p.inert || parent?.inert);
  // Decorative content still lays out and handles input. Descendants
  // cannot opt back in by setting aria-hidden=false inside this wrapper.
  const ariaHidden = inert || !!parent?.ariaHidden || decorative(p);
  const ariaHasPopup = ariaHidden ? undefined : describe(layout, tag, p);
  if (!ariaHidden && caption && !layout.ariaLabel) layout.ariaLabel = caption;
  if (!inert && style['pointer-events'] !== 'none' && p.title) {
    const hint = boundedLabel(p.title);
    if (hint) layout.tooltip = hint;
  }
  // A drawer can restore focus without trapping Tab. Older unlabelled
  // dialogs use a centered full overlay with a translucent backdrop.
  if (!inert && (p.role === 'dialog' || p.role === 'alertdialog' || layout.occlude)) {
    const modal = p['aria-modal'];
    const backdrop = layout.occlude && layout.backgroundRgba != null &&
      (layout.backgroundRgba & 255) > 0 && (layout.backgroundRgba & 255) < 255 &&
      style['align-items'] === 'center' && style['justify-content'] === 'center' &&
      layout.left === 0 && layout.right === 0 && layout.top === 0 && layout.bottom === 0;
    if (modal === true || modal === 'true' || (modal == null && (p.role === 'alertdialog' || backdrop)))
      layout.modal = true;
    if (layout.modal || p.role === 'dialog' || p.role === 'alertdialog') layout.dialog = true;
  }
  const nativeControl = ['input', 'textarea', 'select', 'button'].includes(tag);
  // A negative tab index still permits pointer focus. Inert descendants
  // must also release any existing focus while they are unavailable.
  if (!inert && (nativeControl || p.tabIndex != null || p.onClick)) {
    const index = Number(p.tabIndex ?? (nativeControl ? 0 : -1));
    layout.tabIndex = !Number.isInteger(index) ? -1 : Math.max(-1, Math.min(32767, index));
    if (p.autoFocus) layout.autoFocus = true;
  }
  const events = (...extra) => {
    const measure = handle ? { onMeasure: handle.measure } : {};
    if (inert) return measure;
    if (style['pointer-events'] === 'none') node.passthrough = true;
    // A pointer listener captures its own box, never a decorative child.
    const types = [...commonEvents, ...extra];
    if (tag === 'textarea') types.push('select', 'scroll');
    // Native hit testing must distinguish a click on the backdrop from a
    // click on a plain child. Buttons already own their full label region.
    for (let n = node; n; n = n.parent) {
      if (n !== node && n.tag === 'button' && !n.passthrough) break;
      if (n.listeners.has('click')) {
        types.push('click');
        break;
      }
    }
    // A child opting back into hit testing is the only target through
    // which passthrough ancestors can receive bubbling pointer events.
    for (let n = node; n; n = n.parent?.passthrough ? n.parent : null) {
      for (const type of pointerEvents) if (n.listeners.has(type)) types.push(type);
      if (n.listeners.has('wheel')) types.push('wheel');
    }
    // When the child owns the press, continue routing captured movement to
    // ancestor handlers through the same event path until release.
    // :active owns the native press too. Let it bubble to author gestures.
    if (interaction.tracksPress) types.push('pointerdown');
    const press = types.includes('pointerdown');
    if (press) types.push('pointermove', 'pointerup', 'pointercancel');
    const captureDrag = press && (dragSurface || node.dragSurface);
    const handlers = interaction.events(eventProps(node, types, captureDrag));
    // V1 only sends pointer movement as part of an active drag. Leave
    // ordinary hover, including authored chart tips, on its regular path.
    if (captureDrag && !node.passthrough && handlers.onPointermove &&
        (dragSurface || !node.listeners.has('pointermove'))) layout.dragOnly = true;
    if (node.passthrough) {
      // Keep ancestors on the event path so an explicitly targetable child
      // still bubbles. Keyboard focus remains available independently.
      for (const key of Object.keys(handlers))
        if (/^on(?:Mouse|Pointer|Click|Dblclick|Contextmenu|Wheel)/.test(key)) delete handlers[key];
    }
    return Object.assign(measure, handlers);
  };
  const { placeholder, readOnly } = p;
  const disabled = inert || p.disabled;
  const children = table?.children ?? p.children;
  if (tag === 'input' || tag === 'textarea' || tag === 'select') {
    if (focusRequest && !disabled) layout.focusRequest = focusRequest;
    const fieldText = typography(tag, style);
    if (fieldText.variant === 'mono') layout.monospace = true;
    if (tag === 'input' && parent?.autoFieldMin != null)
      sizeAutoField(layout, p, fieldText, parent.autoFieldMin, projection.scale);
    const props = {
      disabled,
      layout,
      ...events(...(tag === 'input' ? ['change', 'submit'] : ['change'])),
    };
    if (p.type === 'checkbox') {
      const accent = style['accent-color'];
      const color = accent?.toLowerCase() === 'currentcolor' ? style.color : accent;
      const accentRgba = paintColor(style, rgba(color));
      if (accentRgba !== undefined) props.accentRgba = accentRgba;
      return h(Checkbox, { ...props, checked: p.checked });
    }
    const value = String(p.value ?? p.defaultValue ?? '');
    if (tag === 'select') {
      delete layout.pt;
      delete layout.pb;
      const styled = (layout.border === 'all' && layout.borderRgba != null) ||
        (layout.backgroundRgba != null && layout.radiusPx != null);
      if (!styled) {
        delete layout.pl;
        delete layout.pr;
      }
      const options = optionsOf(children);
      return h(Select, {
        ...props,
        controlFont: fieldText.controlFont,
        fontSize: fieldText.fontSize,
        options,
        value: p.value == null ? String(p.defaultValue ?? options[0]?.value ?? '') : value,
        placeholder,
      });
    }
    const multiline = tag === 'textarea';
    const count = multiline && (typeof p.rows === 'number' || typeof p.rows === 'string') ? Number(p.rows) : 0;
    const rows = Number.isInteger(count) && count > 0 ? Math.min(512, count) : undefined;
    // CSS-framed fields fill their content box. Size it from the requested
    // rows and add the edges once. Leave native unstyled textareas alone.
    const resize = multiline && style.resize === 'vertical';
    if (resize && layout.backgroundRgba == null) layout.radiusPx ??= 0;
    const framed = layout.radiusPx != null || layout.backgroundRgba != null;
    if (layout.height == null && (multiline ? framed : typeof layout.minHeight === 'number')) {
      const { lineHeight, fontSize } = fieldText;
      const normal = (fontSize ?? 12) * 1.2;
      const line = lineHeight ?? (multiline ? Math.round(normal) : Math.ceil(normal));
      const content = (multiline ? rows ?? 2 : 1) * line * projection.scale;
      const intrinsic = content + verticalEdges(layout);
      const min = Number.isFinite(layout.minHeight) ? layout.minHeight : 0;
      const max = Number.isFinite(layout.maxHeight) ? layout.maxHeight : 65536;
      layout.height = Math.max(min, Math.min(max, intrinsic));
    }
    const type = ['text', 'search', 'number', 'password'].includes(p.type) ? p.type : undefined;
    const hint = placeholder ? root.match.placeholder(style) : undefined;
    // Masked text is always painted as bullets, independent of its script.
    const visibleText = value ? (type === 'password' ? '•' : value) : placeholder;
    const editRequest = p['data-plugin-edit-request'];
    const field = h(multiline ? Textarea : Input, {
      ...(multiline && Number.isInteger(editRequest) && editRequest > 0 && editRequest <= 0x7fffffff
        ? { editRequest } : {}),
      ...props,
      ...selection?.props,
      ...(multiline && Array.isArray(p.retainedKeys) ? { retainedKeys: p.retainedKeys } : {}),
      ...(multiline && typeof p.softWrap === 'boolean' ? { softWrap: p.softWrap } : {}),
      ...(multiline && Array.isArray(p.decorations) ? { decorations: p.decorations } : {}),
      value,
      placeholder,
      maxLength: node.target.maxLength >= 0 && (multiline || type !== 'number') ? node.target.maxLength : undefined,
      fontSize: fieldText.fontSize,
      lineHeight: fieldText.lineHeight,
      ...(!multiline && fieldText.controlFont && !fallbackOnly(visibleText) ? { controlFont: true } : {}),
      placeholderRgba: hint ? typography(tag, hint).colorRgba : undefined,
      readOnly,
      ...(multiline ? { rows } : { type }),
    });
    if (node.numeric && node.form) return h(NumericField, { node, field });
    return resize ? h(VerticalTextarea, { field, dark: root.dark }) : field;
  }
  if (tag === 'img')
    return h(Image, {
      ...events(),
      src: p.src,
      rotate180: imageHalfTurn(style, projection, parent?.projection),
      maskColor: imageMask(style.filter),
      alt: p.alt,
      layout,
      width: typeof layout.width === 'number' ? layout.width : (p.width ?? 18),
      height: typeof layout.height === 'number' ? layout.height : (p.height ?? 18),
    });
  if (tag === 'hr') return h(Divider, { layout, ...events() });
  const text = scaleText(typography(tag, style), projection.scale);
  // A block's anonymous line box includes a strut in the parent font,
  // even when all the inline text uses smaller type. Flex/grid items
  // establish independent boxes and must keep their own leading.
  if (parent?.strut > text.lineHeight && tag === 'span' && !layout.absolute &&
      (!style.display || style.display === 'inline'))
    text.lineHeight = parent.strut;
  const generated = generatedContent(root.match, style, layout, projection);
  const simple = typeof children === 'number' || typeof children === 'string';
  // Keep syntax-highlight spans and ordinary UI labels lightweight. A
  // plain code sample can be copied unless an ancestor suppresses selection.
  if (!inert && style['pointer-events'] !== 'none' &&
      (style['user-select'] === 'text' || (simple && tag === 'code' && style['user-select'] == null)))
    text.selectable = selectableRun(node) || undefined;
  const clickable = tag === 'button';
  const marker = tag === 'li' && parent?.node.tag === 'ul' &&
    (style['list-style-type'] ?? style['list-style']) !== 'none' &&
    (!style.display || style.display === 'list-item');
  const scrollX = ['auto', 'scroll'].includes(style['overflow-x'] ?? style.overflow);
  const scrollY = ['auto', 'scroll'].includes(style['overflow-y'] ?? style.overflow);
  if (
    !generated && !clickable && !marker && !table?.flow && simple && !scrollX && !scrollY &&
    !['grid', 'flex', 'inline-flex'].includes(style.display)
  ) {
    // A centered caption in a fixed-height inline row can be squeezed
    // between icons. If a second line cannot fit, keep the complete string
    // in the tree and elide only the painted overflow.
    if (parent?.captionHeight > 0 && parent.captionHeight < 2 * text.lineHeight &&
        tag === 'span' && typeof children === 'string' && !layout.absolute &&
        layout.width == null && layout.height == null && !text.noWrap && !text.preWrap &&
        !text.breakAll && !text.breakWord && !style['text-overflow'] && !style.overflow)
      text.truncate = true;
    if (layout.absolute && style.transform && !p.ref && p.tabIndex == null) {
      const value = displayText(style, children);
      const rotated = typeof value === 'string' && rotatedLabel(style, text, layout, value, projection.scale);
      if (rotated)
        return h(Stack, { layout: rotated.outer, ...events() }, h(Text, rotated.label, value));
      // A centered, single-line caption may be wider than its anchor.
      // Flex layout otherwise caps even nowrap text at the parent's edge.
      // Only expand unpainted, passive boxes without asymmetric padding.
      if (style['pointer-events'] === 'none' && text.noWrap && text.truncate &&
          layout.shiftX === -0.5 && layout.left != null && layout.right == null &&
          layout.width == null && Number.isFinite(layout.maxWidth) &&
          !layout.backgroundRgba && !layout.shadow && !layout.border && !layout.outlines &&
          !layout.tooltip && (layout.pl ?? 0) === (layout.pr ?? 0) && !node.listeners.size) {
        layout.width = layout.maxWidth;
        text.textAlign = 'center';
      }
    }
    return textRun(style, text, children, { layout, ...events() });
  }
  // A flex container lays out adjacent text as one anonymous item. React
  // splits literals and expressions into separate children.
  const items = [];
  for (const child of Children.toArray(children)) {
    // A conditional such as name && <Heading /> can return the empty
    // string. React creates no text node for it. Keep 0 and real spaces.
    if (child === '') continue;
    if (typeof child === 'string' || typeof child === 'number') {
      if (typeof items.at(-1) === 'string') items[items.length - 1] += child;
      else items.push(String(child));
    } else items.push(child);
  }
  const elements = items.filter((c) => typeof c === 'object');
  let labelled, captionTarget;
  if (tag === 'label' && !inert) {
    const field = elements.find((item) => item.type === Element &&
      ['input', 'textarea', 'select'].includes(item.props.tag) &&
      item.props.attrs.type !== 'hidden' &&
      (p.htmlFor == null || p.htmlFor === item.props.attrs.id));
    if (field) {
      captionTarget = field;
      const { attrs } = field.props;
      labelled = field;
      if (attrs.type === 'checkbox') bindCheckboxLabel(node, attrs);
      else if (!attrs.disabled && !attrs.inert && !node.listeners.has('click')) node.listeners.set('click', {});
    }
  }
  let previousSibling;
  let fieldWidth = 0;
  let content = items.map((child, i) => {
    if (typeof child === 'number' || typeof child === 'string')
      return textRun(style, text, child, { key: i });
    if (child.type !== Element && child.type !== AutoTable) return child;
    const { tag, attrs } = child.props;
    const computed = interaction.child(child.key, tag, attrs, {
      firstChild: child === elements[0],
      lastChild: child === elements.at(-1),
      previousSibling,
    });
    previousSibling = computed;
    if (tag === 'input' && layout.minWidth == null && layout.width == null &&
        style.display?.includes('flex') && parent?.style.display?.includes('flex') &&
        !parent.style['flex-direction']?.startsWith('column') &&
        !layout.absolute && !layout.clip && !scrollX && !scrollY && layout.flex == null)
      fieldWidth = Math.max(fieldWidth, fieldMinimum(computed, attrs, projection.scale));
    const element = child === captionTarget
      ? cloneElement(child, { computed, caption: fieldCaption(items) })
      : cloneElement(child, { computed });
    return child === labelled
      ? h(LabelledField, { key: child.key, owner: attrs.disabled || attrs.inert ? undefined : node }, element)
      : element;
  });
  if (fieldWidth > 0) {
    const limit = Number.isFinite(layout.maxWidth) ? layout.maxWidth : 65536;
    layout.minWidth = Math.min(fieldWidth + horizontalEdges(layout), limit);
  }
  // Outside markers are not part of the inline content. Wrapped lines
  // start at the same edge, and clicks still belong to the list item.
  if (marker) {
    const width = Math.ceil(text.fontSize ?? 12);
    content.unshift(h(Text, {
      ...text, key: '::marker', textAlign: 'center',
      layout: { absolute: true, top: layout.pt ?? 0, left: -width, width },
    }, '•'));
  }
  if (generated?.before) content.unshift(generated.before);
  if (generated?.after) content.push(generated.after);
  if (metrics?.sample) content.push(metrics.sample);
  const inline = !table && !scrollX && !scrollY && !clickable && projection.scale === 1
    ? inlineBoxes(tag, style, text, content, Element) : undefined;
  // Keep the anonymous line group at its intrinsic height. The parent can
  // be taller than its lines; wrapping directly on it stretches each line.
  if (inline) content = h(Stack, { ...inline.props, layout: { flexShrink: 0 } }, content);
  let props = table?.flow ?? (inline ? { direction: 'col' } : flow(style));
  if (props.columns && !props.minColumnWidth) {
    const grid = mixedGrid(style, props, content, (cell, children) => h(Stack, cell, children));
    if (grid) ({ props, content } = grid);
  }
  const wrapper = props.columns ? Grid : Stack;
  let result;
  if (clickable) {
    // In a horizontal flex row the automatic minimum of an unwrapped
    // button is its content width. A 100% field can shrink beside it.
    const container = parent?.style;
    if (simple && style['white-space'] === 'nowrap' &&
        ['flex', 'inline-flex'].includes(container?.display) &&
        !container['flex-direction']?.startsWith('column') &&
        layout.minWidth == null && layout.width == null && !layout.clip &&
        !scrollX && !layout.flex && style['text-overflow'] !== 'ellipsis')
      layout.flexShrink ??= 0;
    const strokes = outsetStrokes(style, layout);
    const title = layout.ariaLabel || p.title || label(children, true);
    // Keep the action title and hover hint stable. For accessibility the
    // button's visible caption (including description) precedes its title.
    if (!ariaHidden && !layout.ariaLabel && children !== title) {
      const name = fieldCaption(children);
      if (name && name !== title) layout.ariaLabel = name;
    }
    if (!style.display || (simple && ['block', 'inline-block'].includes(style.display))) {
      const align = style['text-align'];
      const justify = align === 'left' ? 'start' : align === 'right' ? 'end' : 'center';
      Object.assign(props, { direction: 'row', align: 'center', justify });
    }
    result = h(
      Button,
      { title, disabled, anchorId: anchorName(p.id), variant: 'plain', layout, ariaHasPopup, ...events('click') },
      strokes,
      h(wrapper, { ...props, layout: buttonContentLayout(layout, strokes) }, content),
    );
  } else if (scrollX || scrollY) {
    // Native scrolling measures the immediate child. A fixed 100% row
    // hides overflow of non-shrinking buttons from the scroll handle.
    const stretch = scrollX && props.direction === 'row' && !props.wrap
      ? { minWidth: '100%', alignSelf: 'start' }
      : { width: '100%' };
    const inner = { flexShrink: 0, flexGrow: 1, ...stretch };
    for (const key of ['pt', 'pr', 'pb', 'pl']) {
      if (layout[key] != null) {
        inner[key] = layout[key];
        delete layout[key];
      }
    }
    result = h(
      ScrollArea,
      {
        layout,
        ...scrollbarProps(root.match, style, scrollX, scrollY),
        axis: scrollX ? (scrollY ? 'both' : 'x') : 'y',
        ...events('scroll'),
      },
      h(wrapper, { ...props, layout: inner }, content),
    );
  } else result = h(wrapper, { ...props, layout, ...events() }, content);
  const strut = (!style.display || style.display === 'block') &&
    ['div', 'section', 'p', 'header', 'footer', 'article'].includes(tag) ? text.lineHeight : undefined;
  const scrollColumn = scrollY && style.display?.includes('flex') &&
    style['flex-direction'] === 'column';
  const blockScroll = scrollY && (!style.display || style.display === 'block');
  const row = parent?.style;
  const fixedHeight = layout.height === '100%' ? parent?.fixedHeight : layout.height;
  const captionHeight = Number.isFinite(fixedHeight) && style.display === 'inline-flex' &&
    style['align-items'] === 'center' && !style['flex-direction']?.startsWith('column') &&
    !style['flex-wrap']?.startsWith('wrap') && !scrollY
    ? fixedHeight - (layout.pt ?? 0) - (layout.pb ?? 0) : undefined;
  const autoFieldMin = row?.['flex-wrap'] === 'wrap' && row.display?.includes('flex') &&
    !row['flex-direction']?.startsWith('column') && style.display?.includes('flex') &&
    style['flex-direction'] === 'column' && !layout.absolute && layout.width == null &&
    layout.flex == null && !layout.flexGrow ? (layout.minWidth ?? 0) : undefined;
  return h(Parent.Provider, { value: { style, node, interaction, inert, ariaHidden, projection, strut, blockScroll, scrollColumn, fixedHeight, captionHeight, autoFieldMin, inlineMargins: inline?.margins } }, result);
}

export { PluginSplitPane } from './split-pane.mjs';

// Like the V1 portal, the popup has its own ancestry, event path and
// inline-size container. It shares the plugin's theme and view lifetime.
function PortalContent({ children }) {
  const root = useContext(Styles);
  const [width, setWidth] = useState();
  const measure = useMemo(
    () => (box) => {
      if (Number.isFinite(box?.width) && box.width > 0)
        setWidth((prev) => (prev === box.width ? prev : box.width));
    },
    [],
  );
  const context = useMemo(() => ({ ...root, portal: true, containerWidth: width }), [root, width]);
  return h(Styles.Provider, { value: context },
    h(Parent.Provider, { value: null },
      h(Stack, { direction: 'col', layout: { width: '100%' }, onMeasure: measure }, children)));
}

export function PluginPopover({ anchor, anchorX, anchorY, width, maxHeight, open, onClose, children }) {
  const root = useContext(Styles);
  const parent = useContext(Parent);
  if (!open || root.portal || parent?.inert) return null;
  const clampedX =
    Number.isFinite(anchorX) && Number.isFinite(root?.viewportWidth) && root.viewportWidth > 0
      ? Math.max(0, Math.min(anchorX, root.viewportWidth))
      : anchorX;
  const clampedY =
    Number.isFinite(anchorY) && Number.isFinite(root?.viewportHeight) && root.viewportHeight > 0
      ? Math.max(0, Math.min(anchorY, root.viewportHeight))
      : anchorY;
  return h(
    Popover,
    { anchor: anchorName(anchor, true), anchorX: clampedX, anchorY: clampedY, width, maxHeight, open, onClose },
    h(PortalContent, null, children),
  );
}

export { PluginDataGrid } from './data-grid.mjs';
export { PluginErCanvas } from './er-canvas.mjs';
export { PluginCodeEditor } from './editor-input.mjs';
export { PluginBiChart } from './bi-chart.mjs';
export { PluginMetricChart } from './metric-chart.mjs';

export { VirtualWindow, virtualRange } from './virtual-window.mjs';
export { DrawingSurface } from './drawing-surface.mjs';
export { drawing, linear, localPoint, ticks, nearestX, sampleLine, zoomAt } from './drawing.mjs';
