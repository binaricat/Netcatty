// Per mounted element, never a global registry of events or host nodes.
import { useLayoutEffect, useMemo, useReducer } from 'react';
import { interactionBits as bits, interactionMask } from './match.mjs';

const { hover, active, focus, 'focus-visible': visible, 'focus-within': within } = bits;
const focusMask = focus | visible | within;
// On pointer focus Electron still matches :focus-visible for fields that
// accept keyboard input. Keep the event sent to author handlers unchanged.
const nonTextInputs = new Set(['button', 'checkbox', 'color', 'file', 'hidden', 'image', 'radio', 'range', 'reset', 'submit']);
function showsFieldFocus(tag, type) {
  return tag === 'textarea' || tag === 'select' ||
    (tag === 'input' && !nonTextInputs.has(String(type ?? '').toLowerCase()));
}

const slot = Symbol('interaction slot');
const noEvents = (props = {}) => props;

export function interactionState(mask) {
  return {
    hover: !!(mask & hover),
    active: !!(mask & active),
    focus: !!(mask & focus),
    focusVisible: !!(mask & visible),
    focusWithin: !!(mask & within),
  };
}

// A parent only tracks actively changing child slots. Store numeric state, not
// child props or closures. Parent/child hover may overlap when crossing slots.
export function createInteractionNode(parent, key, siblings = false) {
  return {
    parent,
    key,
    siblings,
    mask: 0,
    own: 0,
    state: 0,
    hover: 0,
    active: 0,
    within: 0,
    invalidate: null,
    children: null,
  };
}

function change(node, own, mask = node.mask) {
  if (node.own === own && node.mask === mask) return;
  node.mask = mask;
  const previous = node.own;
  node.own = own;
  const delta = (bit) => Number(!!(own & bit)) - Number(!!(previous & bit));
  let dirty;
  const overDelta = delta(hover),
    downDelta = delta(active),
    focusDelta = delta(focus);
  const bubble = overDelta || downDelta || focusDelta;
  for (let n = node; n; n = bubble ? n.parent : null) {
    n.hover += overDelta;
    n.active += downDelta;
    n.within += focusDelta;
    const next =
      ((n.own & (focus | visible)) |
        (n.hover ? hover : 0) |
        (n.active ? active : 0) |
        (n.within ? within : 0)) &
      n.mask;
    if (next === n.state) continue;
    n.state = next;
    if (n.parent && n.key != null) {
      if (next) (n.parent.children ??= new Map()).set(n.key, next);
      else n.parent.children?.delete(n.key);
    }
    // A direct sibling selector needs its previous sibling recomputed before
    // matching. Otherwise invalidate only the highest affected subtree.
    if (n.invalidate) dirty = n.siblings && n.key != null ? n.parent : n;
  }
  dirty?.invalidate?.();
}

export function mountInteraction(node, mask, invalidate) {
  node.invalidate = invalidate;
  change(node, node.own, mask);
  return () => {
    node.invalidate = null;
    change(node, 0, 0);
    if (node.key != null) node.parent?.children?.delete(node.key);
  };
}

export function interactionEvents(node, mask, tag, attrs = {}, props = {}, ancestors) {
  const focusable =
    ['input', 'select', 'textarea', 'button'].includes(tag) ||
    attrs.tabIndex != null ||
    typeof attrs.onClick === 'function';
  // Keep leave/blur subscribed if props change during an interaction.
  let relevant = mask | node.own;
  // During initial render a parent has not committed its effects yet. The
  // React adapter passes the parent scope directly, without reading live state.
  if (ancestors === undefined) {
    for (let p = node.parent; p; p = p.parent) relevant |= p.mask & within;
  } else relevant |= ancestors & within;
  if (!relevant) return props;
  const result = { ...props };
  function listen(name, update) {
    result[name] = (value, raw) => {
      if (!node.invalidate) return;
      change(node, update(node.own, raw ?? value));
      return props[name]?.(value, raw);
    };
  }
  if (relevant & hover) {
    listen('onMouseenter', (s) => s | hover);
    listen('onMouseleave', (s) => s & ~(hover | active));
  }
  if (attrs.disabled) return result;
  // A focused checkbox can switch between pointer and keyboard without
  // blurring. Update its appearance without firing another author focus event.
  const checkbox = tag === 'input' && attrs.type === 'checkbox' && (relevant & visible);
  if (checkbox) {
    listen('onKeydown', (s, e) => (s & focus) && e?.key === ' ' ? s | visible : s);
  }
  if ((relevant & active) || (checkbox && (node.own & visible))) {
    listen('onPointerdown', (s, e) => {
      if (e?.button > 0) return s;
      const state = checkbox ? s & ~visible : s;
      return relevant & active ? state | active : state;
    });
  }
  if (relevant & active) {
    listen('onPointerup', (s) => s & ~active);
    listen('onPointercancel', (s) => s & ~active);
  }
  if (focusable && relevant & focusMask) {
    const showOnClick = showsFieldFocus(tag, attrs.type);
    listen('onFocusin', (s, e) => (s & ~visible) | focus | (showOnClick || e?.focusVisible ? visible : 0));
    listen('onFocusout', (s) => s & ~(focus | visible | active));
  }
  return result;
}

export function useInteractionStyle(root, parent, tag, attrs, computed, focusRequest) {
  const { match } = root;
  const [, invalidate] = useReducer((v) => v + 1, 0);
  const meta = computed?.[slot];
  const key = meta?.key;
  const ancestor = parent?.node;
  const checkbox = tag === 'input' && attrs.type === 'checkbox';
  const node = useMemo(
    () => (match.interactive || checkbox ? createInteractionNode(ancestor, key, match.siblings) : null),
    [ancestor, key, match, checkbox],
  );
  let style = computed;
  if (!style || (node && !node.siblings && meta?.state !== node.state)) {
    const base = parent ? { firstChild: meta?.firstChild, lastChild: meta?.lastChild } : root;
    style = match(
      tag,
      attrs.className,
      attrs,
      parent?.style,
      node?.state ? { ...base, ...interactionState(node.state) } : base,
    );
  }
  const passthrough = style['pointer-events'] === 'none';
  const mask = interactionMask(style) | (checkbox ? visible : 0);
  const localMask = mask | (parent?.delegated ?? 0);
  const inert = !!(attrs.inert || parent?.inert);
  const hidden = inert || !!attrs.hidden || style.display === 'none' || style.visibility === 'hidden';
  useLayoutEffect(() => {
    if (node && !hidden) return mountInteraction(node, 0, invalidate);
  }, [node, hidden]);
  // A class name change can alter the applicable rules without moving focus.
  useLayoutEffect(() => {
    if (node && !hidden) {
      let own = attrs.disabled ? node.own & hover : node.own;
      // A click on the label reaches the field via its one-use receipt.
      if (focusRequest && node.lastLabelClick !== focusRequest && attrs.type === 'checkbox') {
        node.lastLabelClick = focusRequest;
        own &= ~visible;
      }
      change(node, passthrough ? own & ~(hover | active) : own, mask);
    }
  }, [node, hidden, mask, !!attrs.disabled, passthrough, focusRequest, attrs.type]);
  return {
    style,
    node,
    invalidate,
    focusVisible: !!(node?.state & visible),
    inert,
    ancestors: mask | (parent?.ancestors ?? 0),
    tracksPress: !passthrough && !!((localMask | (node?.own ?? 0)) & active),
    // A passthrough box has no native hover or press listeners. Subscribe
    // the first targetable descendant instead. change() bubbles its state
    // up to the interested ancestors without registering the whole subtree.
    delegated: passthrough ? localMask & (hover | active) : 0,
    child(key, tag, attrs, position) {
      const state = node?.children?.get(key) ?? 0;
      const child = match(
        tag,
        attrs.className,
        attrs,
        style,
        state ? { ...position, ...interactionState(state) } : position,
      );
      if (node)
        Object.defineProperty(child, slot, {
          value: { key, state, firstChild: position.firstChild, lastChild: position.lastChild },
        });
      return child;
    },
    events: node
      ? (props) => interactionEvents(node, localMask, tag, attrs, props, parent?.ancestors ?? 0)
      : noEvents,
  };
}
