import { authorDataKey, emptyDataset } from './data-attributes.mjs';
import { rect } from './measurement.mjs';
import { numberRules, numberSnapshot, numberStep } from './number-input.mjs';
// Source-level events live entirely in the plugin. Each React render builds
// a chain of listeners, never a global registry of nodes or closures.
const names = {
  click: 'Click',
  dblclick: 'DoubleClick',
  contextmenu: 'ContextMenu',
  keydown: 'KeyDown',
  keyup: 'KeyUp',
  focusin: 'Focus',
  focusout: 'Blur',
  pointerdown: 'PointerDown',
  pointermove: 'PointerMove',
  pointerup: 'PointerUp',
  pointercancel: 'PointerCancel',
  mouseenter: 'MouseEnter',
  mouseleave: 'MouseLeave',
  wheel: 'Wheel',
  scroll: 'Scroll',
  change: 'Change',
  select: 'Select',
  input: 'Input',
  compositionstart: 'CompositionStart',
  compositionupdate: 'CompositionUpdate',
  compositionend: 'CompositionEnd',
  submit: 'Submit',
  reset: 'Reset',
  dismiss: 'Close',
};
const registrations = new Map();
for (const [type, name] of Object.entries(names)) {
  registrations.set('on' + name, [type, 'handler']);
  registrations.set('on' + name + 'Capture', [type, 'capture']);
}
const submitFields = new Set([
  'text',
  'search',
  'tel',
  'url',
  'email',
  'password',
  'number',
  'date',
  'time',
  'datetime-local',
  'month',
  'week',
]);
const fields = new Set(['input', 'textarea', 'select']);
const local = new Set(['mouseenter', 'mouseleave', 'dismiss']);
const modifiers = { Control: 'ctrlKey', Alt: 'altKey', Shift: 'shiftKey', Meta: 'metaKey' };

function lengthLimit(raw) {
  const value = typeof raw === 'string' && /^[0-9]+$/.test(raw) ? Number(raw) : raw;
  return Number.isInteger(value) && value >= 0 && value <= 131072 ? value : -1;
}

export function createEventNode(tag, attrs = {}, parent = null, element) {
  const listeners = new Map();
  let dataset;
  for (const key of Object.keys(attrs)) {
    if (!element && key.startsWith('data-')) {
      const name = authorDataKey(key);
      const value = attrs[key];
      if (name !== undefined &&
          (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean'))
        (dataset ??= Object.create(null))[name] = String(value);
      continue;
    }
    const registration = registrations.get(key);
    if (!registration || typeof attrs[key] !== 'function') continue;
    const [type, phase] = registration;
    const pair = listeners.get(type) ?? {};
    pair[phase] = attrs[key];
    listeners.set(type, pair);
  }
  const type = attrs.type ?? (tag === 'button' ? 'submit' : tag === 'input' ? 'text' : '');
  const target = element ?? {
    tagName: tag.toUpperCase(),
    dataset: dataset ? Object.freeze(dataset) : emptyDataset,
    id: attrs.id ?? '',
    name: attrs.name ?? '',
    type,
    disabled: !!attrs.disabled,
    readOnly: !!attrs.readOnly,
    value: String(attrs.value ?? attrs.defaultValue ?? ''),
    checked: !!(attrs.checked ?? attrs.defaultChecked),
  };
  if (!element && (tag === 'input' || tag === 'textarea')) target.maxLength = lengthLimit(attrs.maxLength);
  return {
    tag,
    type,
    parent,
    target,
    noValidate: tag === 'form' && !!attrs.noValidate,
    formNoValidate: !!attrs.formNoValidate,
    numeric: tag === 'input' && type === 'number' ? numberRules(attrs) : undefined,
    listeners,
    disabled: !!attrs.disabled,
    readOnly: !!attrs.readOnly,
    form: tag === 'form' ? null : parent?.tag === 'form' ? parent : parent?.form,
  };
}

// A label can activate its wrapped control even when the click lands on
// decoration or text. Keep the association on this render's event path.
export function bindCheckboxLabel(label, attrs) {
  if (label.tag !== 'label' || attrs?.type !== 'checkbox' || attrs.disabled || attrs.inert) return;
  label.checkbox = createEventNode('input', attrs, label);
  if (!label.listeners.has('click')) label.listeners.set('click', {});
}

function activateLabel(node, eventId) {
  for (let n = node; n; n = n.parent) {
    if (fields.has(n.tag) || n.tag === 'button' || n.tag === 'a') return;
    if (n.tag !== 'label') continue;
    // The host consumes this request only with the matching user click.
    // A checkbox also has a default action after receiving focus.
    if (n.focusField && Number.isInteger(eventId) && eventId > 0 && eventId <= 0x7fffffff)
      n.focusField(eventId);
    const control = n.checkbox;
    if (!control) return;
    const checked = !control.target.checked;
    const click = dispatchEvent(control, { type: 'click', checked });
    if (!click?.defaultPrevented) dispatchEvent(control, { type: 'input', checked });
    return;
  }
}

function submitAction(node) {
  if (!node.form) return;
  while (node.tag !== 'button' && node.tag !== 'input') {
    if (!node.parent || node.tag === 'form') return;
    node = node.parent;
  }
  if (node.disabled) return;
  if (node.type === 'submit' || node.type === 'reset') return node.type;
}

function controlEvent(type, value) {
  if (typeof value === 'boolean') return { type, checked: value };
  if (typeof value === 'string') return { type, value };
  if (type === 'scroll') return { type, scrollTop: value?.scrollTop, scrollLeft: value?.scrollLeft };
  return { type };
}

// The host already captures presses with follow-up subscriptions. Expose
// that gesture without subscribing idle move traffic or disabling hover.
// Require both termination paths so no claim can outlive a cancelled drag.
export function pointerGesture(node, tracksPress, dragSurface) {
  if (!node || node.disabled || fields.has(node.tag)) return;
  const own = node.listeners.has('pointerdown');
  if (own && dragSurface) return 'drag';
  // A styled :active target or a targetable island in a pointer-events:none
  // layer can start a press on an ancestor's behalf. Share that press, but
  // don't turn ordinary descendants into independent hit targets.
  for (let n = node.parent; n && (own || tracksPress || n.passthrough); n = n.parent) {
    if (n.capture && n.listeners.has('pointerdown')) return n.dragSurface ? 'drag' : 'capture';
  }
  if (!own) return;
  for (let n = node; n; n = n.parent) {
    if (n.listeners.has('pointermove') && n.listeners.has('pointerup') &&
        n.listeners.has('pointercancel')) return 'capture';
  }
}

// GPUI acquires the native drag on the accepted press, before plugin code
// sees it. Only a handler reached by that press can claim it. Remember
// opaque identities across renders, never event paths, nodes or callbacks.
export function createPointerCapture() {
  const token = Symbol();
  let gesture;
  function release() {
    if (gesture && (gesture.source === token || gesture.owner === token)) gesture.id = undefined;
    gesture = undefined;
  }
  function setPointerCapture(id) {
    if (id === undefined || id !== gesture?.id) throw new Error('No matching active pointer');
    gesture.owner = token;
  }
  function hasPointerCapture(id) {
    return id !== undefined && id === gesture?.id && gesture.owner === token;
  }
  return {
    release,
    bind(node) {
      Object.assign(node.target, { setPointerCapture, hasPointerCapture });
      node.capture = this;
    },
    start(raw) {
      release();
      if (raw.button === 0 && raw.buttons === 1 && Number.isSafeInteger(raw.pointerId))
        gesture = { id: raw.pointerId, source: token };
    },
    share(ancestor) {
      ancestor.join(gesture);
    },
    join(press) {
      if (press === gesture) return;
      release();
      gesture = press;
    },
    route(node, id) {
      if (id !== undefined && gesture?.id === id && gesture.source === token &&
          gesture.owner && gesture.owner !== token) {
        for (let n = node.parent; n; n = n.parent)
          if (n.capture?.owns(gesture)) return n;
      }
      return node;
    },
    owns(press) {
      return gesture === press && press.owner === token;
    },
    end(id) {
      if (gesture?.source === token && gesture.id === id) release();
    },
  };
}

// Restrict registrations to those admitted for the underlying primitive.
// Surface.dispatch translates input to change and dismiss to close, and
// lowercases the first character after "on" in every subscription name.
export function eventProps(node, allowed, captureDrag = false) {
  const props = {};
  if (node.disabled) return props;
  const types = new Set();
  for (let n = node; n; n = n.parent) {
    for (const type of n.listeners.keys()) {
      if (n !== node && local.has(type)) continue;
      if (type === 'input' || type === 'change') {
        if (fields.has(node.tag) && !node.readOnly) types.add('change');
      } else if (type === 'submit' || type === 'reset') {
        if (node.tag === 'form' || (node.tag === 'input' && submitFields.has(node.type) && type === 'submit'))
          types.add(type);
        if (submitAction(node) === type) types.add('click');
      } else {
        types.add(type === 'dismiss' ? 'close' : type);
      }
    }
  }
  // A manual drag can install its move and release listeners on the view
  // during pointerdown. Subscribe in advance so the native press acquires
  // capture even when no per-element move handler exists yet.
  if (captureDrag && types.has('pointerdown')) {
    types.add('pointermove');
    types.add('pointerup');
    types.add('pointercancel');
  }
  // Clearing a native search consumes Escape before it can bubble to the
  // window. Let the surface route the original key to page shortcuts even
  // when the field itself only listens to changes.
  if (node.tag === 'input' && node.type === 'search' && !node.readOnly) types.add('keydown');
  if (node.numeric?.increment !== undefined && types.has('change')) types.add('keydown');
  for (const type of types) {
    if (allowed && !allowed.includes(type)) continue;
    const rawType = type === 'close' ? 'dismiss' : type;
    props['on' + type[0].toUpperCase() + type.slice(1)] = (value, raw) => {
      if (raw && raw.type !== rawType && !(rawType === 'change' && raw.type === 'input')) return;
      const event = raw ?? controlEvent(rawType, value);
      if (type === 'pointerdown') node.capture?.start(event);
      const owner = node.capture && (type === 'pointermove' || type === 'pointerup' || type === 'pointercancel')
        ? node.capture.route(node, event.pointerId) : node;
      try {
        return node.scope ? node.scope.run(dispatchEvent, owner, event) : dispatchEvent(owner, event);
      } finally {
        if (type === 'pointerup' || type === 'pointercancel') node.capture?.end(event.pointerId);
      }
    };
  }
  return props;
}

function snapshot(node, raw) {
  const { target } = node;
  const { targetLeft: left, targetTop: top, clientWidth: width, clientHeight: height } = raw;
  const measured = [left, top, width, height].every(Number.isFinite) && width >= 0 && height >= 0;
  if (!measured && !fields.has(node.tag) && raw.type !== 'scroll') return target;
  const state = { ...target };
  if (measured) {
    // Immutable frame values, no retained host element or live layout calls.
    state.getBoundingClientRect = () => rect({ left, top, width, height });
  }
  for (const key of [
    'value',
    'checked',
    'selectionStart',
    'selectionEnd',
    'scrollTop',
    'scrollLeft',
    'clientHeight',
    'clientWidth',
  ]) {
    if (raw[key] !== undefined) state[key] = raw[key];
  }
  if (Array.isArray(raw.values)) state.selectedOptions = raw.values.map((value) => ({ value }));
  node.selection?.snapshot(state, raw);
  if (node.numeric) numberSnapshot(state, node.numeric);
  return state;
}

function synthetic(type, target, raw) {
  const event = {
    type: type === 'focusin' ? 'focus' : type === 'focusout' ? 'blur' : type,
    target,
    nativeEvent: raw,
    bubbles: !local.has(type) && type !== 'scroll',
    cancelable: !type.startsWith('composition') && !['scroll', 'focusin', 'focusout'].includes(type),
    defaultPrevented: false,
    cancelBubble: false,
    preventDefault() {
      if (this.cancelable) this.defaultPrevented = true;
    },
    stopPropagation() {
      this.cancelBubble = true;
    },
    isDefaultPrevented() {
      return this.defaultPrevented;
    },
    isPropagationStopped() {
      return this.cancelBubble;
    },
    getModifierState(name) {
      return Object.hasOwn(modifiers, name) && this[modifiers[name]];
    },
    key: raw.key ?? '',
    code: raw.code ?? '',
    repeat: !!raw.repeat,
    isComposing: !!raw.isComposing,
    ctrlKey: !!raw.ctrlKey,
    altKey: !!raw.altKey,
    shiftKey: !!raw.shiftKey,
    metaKey: !!raw.metaKey,
    clientX: raw.x ?? 0,
    clientY: raw.y ?? 0,
    button: raw.button ?? 0,
    buttons: raw.buttons ?? 0,
    pointerId: raw.pointerId,
    pointerType: raw.pointerType,
    data: raw.data,
    deltaX: raw.deltaX ?? 0,
    deltaY: raw.deltaY ?? 0,
    deltaMode: raw.deltaMode ?? 0,
  };
  return event;
}

function propagate(node, type, raw, target) {
  const event = synthetic(type, target, raw);
  const path = [];
  for (let n = node; n; n = local.has(type) ? null : n.parent) path.push(n);
  function invoke(n, capture) {
    const pair = n.listeners.get(type);
    const listener = capture ? pair?.capture : pair?.handler;
    if (typeof listener !== 'function') return;
    if (type === 'pointerdown' && n !== node && n.capture) node.capture?.share(n.capture);
    event.currentTarget = n === node ? target : n.target;
    event.eventPhase = n === node ? 2 : capture ? 1 : 3;
    if (n === node && fields.has(node.tag) && (type === 'input' || type === 'change')) {
      // React can run a functional state updater after propagation. Give the
      // field listener its own event with the already detached value snapshot.
      // Ancestor handlers must never inherit that field as their currentTarget.
      const edit = { ...event };
      try {
        listener(edit);
      } finally {
        event.cancelBubble = edit.cancelBubble;
        event.defaultPrevented = edit.defaultPrevented;
        edit.eventPhase = 0;
      }
      return;
    }
    listener(event);
  }
  try {
    for (let i = path.length - 1; i >= 0 && !event.cancelBubble; i--) invoke(path[i], true);
    for (let i = 0; i < path.length && !event.cancelBubble; i++) {
      if (i && !event.bubbles) break;
      invoke(path[i], false);
    }
  } finally {
    event.currentTarget = null;
    event.eventPhase = 0;
  }
  return event;
}

// Register committed fields only. React can abandon an in-progress render,
// and a sibling can leave the form without re-rendering the form itself.
export function bindNumericField(node) {
  const fields = node.form.numericFields ??= new Set();
  fields.add(node);
  return () => { fields.delete(node); };
}

function formAction(node, type, raw) {
  const form = node.tag === 'form' ? node : node.form;
  if (type === 'submit' && !form.noValidate && !node.formNoValidate) {
    for (const field of form.numericFields ?? []) {
      if (!snapshot(field, field === node ? raw : {}).checkValidity()) return;
    }
  }
  return propagate(form, type, raw, form.target);
}

// An input primitive can signal implicit form submission. A button reports
// only click, so its default action runs here unless the click was cancelled.
export function dispatchEvent(node, raw) {
  if (node.disabled || !raw || !Object.hasOwn(names, raw.type)) return;
  if (node.readOnly && (raw.type === 'change' || raw.type === 'input')) return;
  if ((raw.type === 'submit' || raw.type === 'reset') && (node.form || node.tag === 'form')) {
    return formAction(node, raw.type, raw);
  }
  const target = snapshot(node, raw);
  const event = propagate(node, raw.type, raw, target);
  if (raw.type.startsWith('pointer')) node.scope?.emit(event);
  if (raw.type === 'input') return propagate(node, 'change', raw, target);
  if (raw.type === 'keydown' && node.numeric && !node.readOnly) {
    const value = numberStep(event, node.numeric);
    if (value !== undefined) dispatchEvent(node, { type: 'input', value });
  }
  if (raw.type === 'click' && !event.defaultPrevented) activateLabel(node, raw.eventId);
  const action = raw.type === 'click' && !event.defaultPrevented && submitAction(node);
  if (action) return formAction(node, action, { type: action });
  return event;
}
