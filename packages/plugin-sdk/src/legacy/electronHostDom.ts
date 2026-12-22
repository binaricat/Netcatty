// Electron API 0.1 only. Never load this adapter from the semantic entry point.
import { remoteId } from '@remote-dom/core/elements';
import type { HostDrawnViewEvent, JsonValue } from '@netcatty/plugin-contract';
import type { Disposable, PluginViews } from '../index.js';

const ROOT_ID = '~';
const MUTATION_INSERT = 0;
const MUTATION_REMOVE = 1;
const MUTATION_TEXT = 2;
const MUTATION_PROPERTY = 3;
const PROPERTY_ATTRIBUTE = 2;

type SerializedRemoteNode =
  | { id: string; type: 3 | 8; data: string }
  | { id: string; type: 1; element: string; attributes: Record<string, string>; children: SerializedRemoteNode[] };

type DomMutationRecord =
  | [typeof MUTATION_INSERT, string, SerializedRemoteNode, number]
  | [typeof MUTATION_REMOVE, string, number]
  | [typeof MUTATION_TEXT, string, string]
  | [typeof MUTATION_PROPERTY, string, string, string | null, typeof PROPERTY_ATTRIBUTE];

function readElementAttributes(el: Element): Record<string, string> {
  if (el.tagName.includes('-')) return {};
  const attrs: Record<string, string> = {};
  for (let i = 0; i < el.attributes.length; i++) {
    const attr = el.attributes[i]!;
    attrs[attr.name] = attr.value;
  }
  return attrs;
}

function listLiveChildren(parent: Node): Node[] {
  const children: Node[] = [];
  for (let child = parent.firstChild; child; child = child.nextSibling) {
    if (child.nodeType === 1 || child.nodeType === 3 || child.nodeType === 8) {
      children.push(child);
    }
  }
  return children;
}

/** Longest strictly increasing subsequence of prior sibling indices to minimize host moves. */
function longestIncreasingNodeSet(items: ReadonlyArray<{ node: Node; oldIndex: number }>): Set<Node> {
  if (items.length === 0) return new Set();
  const tails: number[] = [];
  const prev = new Array<number>(items.length).fill(-1);
  for (let i = 0; i < items.length; i++) {
    const target = items[i]!.oldIndex;
    let lo = 0;
    let hi = tails.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (items[tails[mid]!]!.oldIndex < target) lo = mid + 1;
      else hi = mid;
    }
    if (lo > 0) prev[i] = tails[lo - 1]!;
    tails[lo] = i;
  }
  const keep = new Set<Node>();
  for (let cur = tails.length > 0 ? tails[tails.length - 1]! : -1; cur !== -1; cur = prev[cur]!) {
    keep.add(items[cur]!.node);
  }
  return keep;
}

type ControlPropertyTarget = {
  ctor: 'HTMLInputElement' | 'HTMLTextAreaElement' | 'HTMLSelectElement' | 'HTMLOptionElement';
  prop: string;
  kind?: 'setter' | 'method';
};

const CONTROL_PROPERTY_TARGETS: readonly ControlPropertyTarget[] = [
  { ctor: 'HTMLInputElement', prop: 'value' },
  { ctor: 'HTMLInputElement', prop: 'checked' },
  { ctor: 'HTMLInputElement', prop: 'valueAsNumber' },
  { ctor: 'HTMLInputElement', prop: 'valueAsDate' },
  { ctor: 'HTMLInputElement', prop: 'stepUp', kind: 'method' },
  { ctor: 'HTMLInputElement', prop: 'stepDown', kind: 'method' },
  { ctor: 'HTMLInputElement', prop: 'setRangeText', kind: 'method' },
  { ctor: 'HTMLTextAreaElement', prop: 'value' },
  { ctor: 'HTMLTextAreaElement', prop: 'setRangeText', kind: 'method' },
  { ctor: 'HTMLSelectElement', prop: 'value' },
  { ctor: 'HTMLSelectElement', prop: 'selectedIndex' },
  { ctor: 'HTMLOptionElement', prop: 'selected' },
];

const CONTROL_TAG_NAMES = new Set(['INPUT', 'TEXTAREA', 'SELECT', 'OPTION']);
const CONTROL_EVENT_TYPES = ['input', 'change', 'reset'] as const;

type ControlWatcher = {
  container: HTMLElement;
  onMutation: () => void;
};

type WindowPatchState = {
  watchers: Set<ControlWatcher>;
  restores: Array<() => void>;
};

const windowControlPatches = new WeakMap<object, WindowPatchState>();

/**
 * MutationObserver does not fire on programmatic DOM property writes such as
 * `input.value = ...`, `checkbox.checked = ...`, or `option.selected = ...`.
 * Ref-count a single prototype setter hook per Window so all mounted plugin
 * views sync async control updates immediately with zero polling, and restore
 * the original descriptors once the last view closes.
 */
function subscribeControlPropertyMutations(container: HTMLElement, onMutation: () => void): () => void {
  const win = (container.ownerDocument?.defaultView ?? globalThis) as unknown as Record<string, { prototype?: object } | undefined>;
  let state = windowControlPatches.get(win);
  if (!state) {
    state = { watchers: new Set(), restores: [] };
    const activeState = state;
    const notify = (target: Node) => {
      for (const watcher of activeState.watchers) {
        if (watcher.container.contains(target)) watcher.onMutation();
      }
    };
    for (const { ctor, prop, kind = 'setter' } of CONTROL_PROPERTY_TARGETS) {
      const prototype = win[ctor]?.prototype;
      if (!prototype) continue;
      const descriptor = Object.getOwnPropertyDescriptor(prototype, prop);
      if (!descriptor?.configurable) continue;
      if (kind === 'method') {
        if (typeof descriptor.value !== 'function') continue;
        const originalMethod = descriptor.value as (this: Node, ...args: unknown[]) => unknown;
        Object.defineProperty(prototype, prop, {
          ...descriptor,
          value(this: Node, ...args: unknown[]) {
            const result = originalMethod.apply(this, args);
            notify(this);
            return result;
          },
        });
      } else {
        if (!descriptor.set) continue;
        const originalSet = descriptor.set;
        Object.defineProperty(prototype, prop, {
          ...descriptor,
          set(this: Node, value: unknown) {
            originalSet.call(this, value);
            notify(this);
          },
        });
      }
      activeState.restores.push(() => {
        Object.defineProperty(prototype, prop, descriptor);
      });
    }
    windowControlPatches.set(win, state);
  }
  const watcher: ControlWatcher = { container, onMutation };
  state.watchers.add(watcher);
  let disposed = false;
  return () => {
    if (disposed) return;
    disposed = true;
    state!.watchers.delete(watcher);
    if (state!.watchers.size === 0) {
      windowControlPatches.delete(win);
      for (const restore of state!.restores) restore();
      state!.restores.length = 0;
    }
  };
}

const MAX_PLUGIN_CSS_LENGTH = 131072;
const MAX_PLUGIN_EVENT_VALUE_LENGTH = 131072;

function createForwardedPointerEvent(
  win: (Window & typeof globalThis) | null,
  eventType: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
  event: HostDrawnViewEvent,
  pointerId: number,
): Event {
  const pointerType = event.pointerType ?? 'mouse';
  const button = typeof event.button === 'number' && Number.isFinite(event.button)
    ? Math.trunc(event.button)
    : (eventType === 'pointermove' || eventType === 'pointercancel' ? -1 : 0);
  const buttons = typeof event.buttons === 'number' && Number.isFinite(event.buttons)
    ? Math.trunc(event.buttons)
    : 0;
  const init: PointerEventInit = {
    bubbles: true,
    cancelable: eventType !== 'pointercancel',
    composed: true,
    clientX: event.x ?? 0,
    clientY: event.y ?? 0,
    button,
    buttons,
    ctrlKey: Boolean(event.ctrlKey),
    metaKey: Boolean(event.metaKey),
    altKey: Boolean(event.altKey),
    shiftKey: Boolean(event.shiftKey),
    pointerId,
    pointerType,
    isPrimary: true,
  };
  const PointerCtor = win?.PointerEvent ?? (typeof PointerEvent === 'function' ? PointerEvent : undefined);
  const MouseCtor = win?.MouseEvent ?? MouseEvent;
  const created = PointerCtor ? new PointerCtor(eventType, init) : new MouseCtor(eventType, init);
  // JSDOM either omits PointerEvent or aliases it to MouseEvent, which drops pointer* fields.
  if ((created as PointerEvent).pointerId !== pointerId) {
    Object.defineProperty(created, 'pointerId', { value: pointerId, configurable: true });
  }
  if ((created as PointerEvent).pointerType !== pointerType) {
    Object.defineProperty(created, 'pointerType', { value: pointerType, configurable: true });
  }
  if ((created as PointerEvent).isPrimary !== true) {
    Object.defineProperty(created, 'isPrimary', { value: true, configurable: true });
  }
  return created;
}

function createForwardedWheelEvent(
  win: (Window & typeof globalThis) | null,
  event: HostDrawnViewEvent,
): Event {
  const deltaX = typeof event.deltaX === 'number' && Number.isFinite(event.deltaX) ? event.deltaX : 0;
  const deltaY = typeof event.deltaY === 'number' && Number.isFinite(event.deltaY) ? event.deltaY : 0;
  const deltaMode = typeof event.deltaMode === 'number' && Number.isFinite(event.deltaMode) ? Math.trunc(event.deltaMode) : 0;
  const init: WheelEventInit = {
    bubbles: true,
    cancelable: true,
    composed: true,
    clientX: event.x ?? 0,
    clientY: event.y ?? 0,
    deltaX,
    deltaY,
    deltaZ: 0,
    deltaMode,
    ctrlKey: Boolean(event.ctrlKey),
    metaKey: Boolean(event.metaKey),
    altKey: Boolean(event.altKey),
    shiftKey: Boolean(event.shiftKey),
  };
  const WheelCtor = win?.WheelEvent ?? (typeof WheelEvent === 'function' ? WheelEvent : undefined);
  const MouseCtor = win?.MouseEvent ?? MouseEvent;
  const created = WheelCtor ? new WheelCtor('wheel', init) : new MouseCtor('wheel', init);
  if ((created as WheelEvent).deltaX !== deltaX) {
    Object.defineProperty(created, 'deltaX', { value: deltaX, configurable: true });
  }
  if ((created as WheelEvent).deltaY !== deltaY) {
    Object.defineProperty(created, 'deltaY', { value: deltaY, configurable: true });
  }
  if ((created as WheelEvent).deltaZ !== 0) {
    Object.defineProperty(created, 'deltaZ', { value: 0, configurable: true });
  }
  if ((created as WheelEvent).deltaMode !== deltaMode) {
    Object.defineProperty(created, 'deltaMode', { value: deltaMode, configurable: true });
  }
  return created;
}

function matchShortcutFromKeyEvent(event: HostDrawnViewEvent, isTextControl: boolean): string | null {
  const key = event.key ?? '';
  if (key === 'Escape' && !event.metaKey && !event.ctrlKey && !event.altKey) return 'escape';
  const mod = Boolean(event.metaKey || event.ctrlKey);
  if (!mod || event.altKey) return null;
  const lower = key.toLowerCase();
  if (lower === 'k' && !event.shiftKey) return 'mod+k';
  if (lower === 's' && !event.shiftKey) return 'mod+s';
  if (lower === 't' && !event.shiftKey) return 'mod+t';
  if (lower === 'w' && !event.shiftKey) return 'mod+w';
  if (!isTextControl) {
    if (lower === 'z' && event.shiftKey) return 'mod+shift+z';
    if (lower === 'z' && !event.shiftKey) return 'mod+z';
    if (lower === 'y' && event.ctrlKey && !event.metaKey && !event.shiftKey) return 'mod+shift+z';
  }
  return null;
}

/** Build ordinary DOM in the isolated runtime; only validated data reaches the visible host. */
export function registerHostDomView(views: PluginViews, viewId: string, mount: (container: HTMLElement, stateScope: string) => (() => void) | void, css = ''): Disposable {
  if (css.length > MAX_PLUGIN_CSS_LENGTH) throw new TypeError('Plugin CSS exceeds the view limit');
  type View = {
    container: HTMLDivElement;
    unmount: () => void;
    domObserver: MutationObserver;
    flushObserver: MutationObserver;
    disposeWatchers: () => void;
    clearMirror: () => void;
    elementsById: Map<string, Element>;
    controlElements: Set<Element>;
    syncElementIndex: () => void;
    scheduleFlush: () => void;
    flushScheduled: boolean;
    supportsOptionalCss: boolean;
    sequence: number;
    acknowledgedEvent: number;
    sentAck: number;
    controls: Map<string, string>;
    pointerAncestors: Map<number, Element[]>;
  };
  const instances = new Map<string, View>();
  const close = (id: string) => {
    const view = instances.get(id); if (!view) return;
    instances.delete(id);
    view.disposeWatchers();
    view.flushObserver.disconnect();
    view.domObserver.disconnect();
    view.clearMirror();
    view.elementsById.clear();
    view.controlElements.clear();
    view.controls.clear();
    view.pointerAncestors.clear();
    try {
      view.unmount();
    } finally {
      view.container.remove();
    }
  };
  const sendEvent = (view: View, event: HostDrawnViewEvent) => {
    view.syncElementIndex();
    const eventType = event.type;
    const lookedUp = view.elementsById.get(event.nodeId);
    if (
      eventType === 'pointerdown'
      || eventType === 'pointermove'
      || eventType === 'pointerup'
      || eventType === 'pointercancel'
    ) {
      const pointerId = typeof event.pointerId === 'number' && Number.isFinite(event.pointerId)
        ? Math.trunc(event.pointerId)
        : 1;
      let target: HTMLElement | null = lookedUp instanceof HTMLElement && lookedUp.isConnected ? lookedUp : null;
      if (eventType === 'pointerdown') {
        if (!target) return;
        const chain: Element[] = [];
        let cur: Element | null = target;
        while (cur && view.container.contains(cur)) {
          chain.push(cur);
          if (cur === view.container) break;
          cur = cur.parentElement;
        }
        view.pointerAncestors.set(pointerId, chain);
      } else {
        if (!target) {
          const chain = view.pointerAncestors.get(pointerId);
          if (chain) {
            const surviving = chain.find((node): node is HTMLElement => node instanceof HTMLElement && node.isConnected);
            target = surviving ?? (view.container.isConnected ? view.container : null);
          }
        }
        if (eventType === 'pointerup' || eventType === 'pointercancel') {
          view.pointerAncestors.delete(pointerId);
        }
        if (!target) return;
      }
      const win = target.ownerDocument?.defaultView as (Window & typeof globalThis) | null;
      target.dispatchEvent(createForwardedPointerEvent(win, eventType, event, pointerId));
      return;
    }
    const element = lookedUp;
    if (!element || !(element instanceof HTMLElement)) return;
    if (eventType === 'wheel') {
      const win = element.ownerDocument?.defaultView as (Window & typeof globalThis) | null;
      element.dispatchEvent(createForwardedWheelEvent(win, event));
      return;
    }
    if (eventType === 'dismiss') { element.dispatchEvent(new Event('netcatty-dismiss')); return; }
    if (eventType === 'widget') {
      const widgetEvent = new CustomEvent('netcatty-widget-event', {
        bubbles: false,
        cancelable: true,
        detail: { widgetEvent: event.widgetEvent, detail: event.detail },
      });
      element.dispatchEvent(widgetEvent);
      if (!widgetEvent.defaultPrevented && event.widgetEvent === 'shortcut' && event.detail && typeof event.detail === 'object' && !Array.isArray(event.detail)) {
        const shortcut = (event.detail as Record<string, unknown>).shortcut;
        if (typeof shortcut === 'string') {
          element.dispatchEvent(new CustomEvent('netcatty-shortcut', { bubbles: true, detail: { shortcut } }));
        }
      }
      return;
    }
    if (eventType === 'dblclick') {
      element.dispatchEvent(new MouseEvent('dblclick', {
        bubbles: true,
        cancelable: true,
        clientX: event.x ?? 0,
        clientY: event.y ?? 0,
      }));
      return;
    }
    if (eventType === 'contextmenu') {
      element.dispatchEvent(new MouseEvent('contextmenu', {
        bubbles: true,
        cancelable: true,
        button: 2,
        clientX: event.x ?? 0,
        clientY: event.y ?? 0,
      }));
      return;
    }
    if (eventType === 'scroll') {
      try {
        if (typeof event.scrollTop === 'number') element.scrollTop = event.scrollTop;
        if (typeof event.scrollLeft === 'number') element.scrollLeft = event.scrollLeft;
      } catch { /* scroll properties may be read-only in synthetic DOM */ }
      element.dispatchEvent(new CustomEvent('scroll', {
        bubbles: false,
        detail: {
          scrollTop: event.scrollTop ?? 0,
          scrollLeft: event.scrollLeft ?? 0,
          clientHeight: event.clientHeight ?? 0,
          clientWidth: event.clientWidth ?? 0,
        },
      }));
      return;
    }
    if (eventType === 'click') {
      // The host already performed native checkbox/label behavior. Reproduce it
      // once for React's click-based change handler, without a second toggle.
      if (element instanceof HTMLInputElement && ['checkbox', 'radio'].includes(element.type) && event.checked !== undefined) {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'checked')?.set?.call(element, !event.checked);
      }
      if (element instanceof HTMLInputElement && ['checkbox', 'radio'].includes(element.type)) element.click();
      else {
        // The visible host performs label and form defaults. Dispatch callbacks
        // here with defaults cancelled, so one user action runs only once.
        const click = new MouseEvent('click', { bubbles: true, cancelable: true });
        const preventDefault = (action: Event) => action.preventDefault();
        view.container.addEventListener('click', preventDefault, { once: true });
        try { element.dispatchEvent(click); } finally { view.container.removeEventListener('click', preventDefault); }
      }
      return;
    }
    if (eventType === 'reset' && element instanceof HTMLFormElement) { element.reset(); return; }
    if (eventType === 'submit') { const action = new Event(eventType, { bubbles: true, cancelable: true }); action.preventDefault(); element.dispatchEvent(action); return; }
    if (eventType === 'keydown' || eventType === 'keyup') {
      const isTextControl = element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement;
      if (isTextControl && typeof event.selectionStart === 'number' && typeof event.selectionEnd === 'number') {
        try { element.setSelectionRange(event.selectionStart, event.selectionEnd); } catch { /* selection unsupported for input type */ }
      }
      element.dispatchEvent(new KeyboardEvent(eventType, { key: event.key ?? '', ctrlKey: event.ctrlKey, metaKey: event.metaKey, altKey: event.altKey, shiftKey: event.shiftKey, bubbles: true, cancelable: true }));
      if (eventType === 'keydown') {
        const shortcut = matchShortcutFromKeyEvent(event, isTextControl);
        if (shortcut) {
          element.dispatchEvent(new CustomEvent('netcatty-shortcut', { bubbles: true, detail: { shortcut } }));
        }
      }
      return;
    }
    if (eventType.startsWith('composition')) { element.dispatchEvent(new CompositionEvent(eventType, { data: event.data ?? '', bubbles: true })); return; }
    if (eventType === 'focusin' || eventType === 'focusout') { element.dispatchEvent(new FocusEvent(eventType, { bubbles: true })); return; }
    if (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement || element instanceof HTMLSelectElement) {
      if (element instanceof HTMLSelectElement && element.multiple && event.values) {
        for (const option of element.options) option.selected = event.values.includes(option.value);
      }
      if (!(element instanceof HTMLSelectElement && element.multiple) && event.value !== undefined && event.value.length <= MAX_PLUGIN_EVENT_VALUE_LENGTH) {
        const prototype = element instanceof HTMLInputElement ? HTMLInputElement.prototype
          : element instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLSelectElement.prototype;
        Object.getOwnPropertyDescriptor(prototype, 'value')?.set?.call(element, event.value);
      }
      if ((element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement)
        && typeof event.selectionStart === 'number' && typeof event.selectionEnd === 'number') {
        try { element.setSelectionRange(event.selectionStart, event.selectionEnd); } catch { /* selection unsupported for input type */ }
      }
      if (element instanceof HTMLInputElement && typeof event.checked === 'boolean') {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'checked')?.set?.call(element, event.checked);
      }
      element.dispatchEvent(new Event(eventType, { bubbles: true, cancelable: true }));
    }
  };
  const subscription = views.onDidReceiveMessage(viewId, (message) => {
    if (!message || typeof message !== 'object' || Array.isArray(message) || typeof message.instanceId !== 'string') return;
    const id = message.instanceId;
    if (message.kind === 'host-ui.open') {
      if (instances.has(id)) return;
      const container = document.createElement('div'); document.body.appendChild(container);
      const elementsById = new Map<string, Element>();
      const controlElements = new Set<Element>();
      const childrenByParent = new Map<Node, Node[]>([[container, []]]);
      const parentByNode = new Map<Node, Node>();
      const attrsByElement = new Map<Element, Record<string, string>>();
      const textByNode = new Map<Node, string>();
      const pendingMutations: DomMutationRecord[] = [];
      let view: View;
      const nodeIdOf = (node: Node): string => (node === container ? ROOT_ID : remoteId(node));
      const mirrorDepth = (node: Node): number => {
        let depth = 0;
        for (let cur: Node | undefined = node; (cur = parentByNode.get(cur)); ) depth++;
        return depth;
      };
      const unregisterSubtree = (node: Node) => {
        parentByNode.delete(node);
        textByNode.delete(node);
        if (node.nodeType !== 1) return;
        const el = node as Element;
        const nodeId = remoteId(el);
        if (elementsById.get(nodeId) === el) elementsById.delete(nodeId);
        controlElements.delete(el);
        view.controls.delete(nodeId);
        attrsByElement.delete(el);
        const children = childrenByParent.get(el);
        if (children) {
          for (const child of children) unregisterSubtree(child);
          childrenByParent.delete(el);
        }
      };
      const registerAndSerialize = (node: Node): SerializedRemoteNode => {
        const nodeId = remoteId(node);
        if (node.nodeType === 3 || node.nodeType === 8) {
          const data = (node as Text | Comment).data;
          textByNode.set(node, data);
          return { id: nodeId, type: node.nodeType, data };
        }
        const el = node as Element;
        elementsById.set(nodeId, el);
        if (CONTROL_TAG_NAMES.has(el.tagName)) controlElements.add(el);
        const attrs = readElementAttributes(el);
        attrsByElement.set(el, attrs);
        const childNodes = listLiveChildren(el);
        childrenByParent.set(el, childNodes);
        const children: SerializedRemoteNode[] = [];
        for (const child of childNodes) {
          parentByNode.set(child, el);
          children.push(registerAndSerialize(child));
        }
        return { id: nodeId, type: 1, element: el.localName, attributes: attrs, children };
      };
      // Reconcile against the tracked host mirror instead of @remote-dom/core's
      // RemoteMutationObserver, whose post-batch previousSibling lookups corrupt
      // host indices and re-insert still-attached nodes when siblings reorder.
      const reconcileRecords = (records: readonly MutationRecord[]) => {
        const dirtyParents = new Set<Node>();
        const dirtyAttrNodes = new Set<Element>();
        const dirtyTextNodes = new Set<Node>();
        for (const record of records) {
          if (record.type === 'childList') dirtyParents.add(record.target);
          else if (record.type === 'attributes' && record.target instanceof Element && !record.target.tagName.includes('-')) {
            dirtyAttrNodes.add(record.target);
          } else if (record.type === 'characterData' && (record.target.nodeType === 3 || record.target.nodeType === 8)) {
            dirtyTextNodes.add(record.target);
          }
        }
        if (dirtyParents.size > 0) {
          const orderedParents = [...dirtyParents]
            .filter((parent) => childrenByParent.has(parent))
            .sort((a, b) => mirrorDepth(a) - mirrorDepth(b));
          // Phase 1: emit removals for every detached or cross-parent-moved child
          // before inserting into new parents so no node ID is ever duplicated.
          for (const parent of orderedParents) {
            const mirrorChildren = childrenByParent.get(parent);
            if (!mirrorChildren) continue;
            const parentId = nodeIdOf(parent);
            for (let i = mirrorChildren.length - 1; i >= 0; i--) {
              const child = mirrorChildren[i]!;
              if (child.parentNode !== parent) {
                pendingMutations.push([MUTATION_REMOVE, parentId, i]);
                mirrorChildren.splice(i, 1);
                unregisterSubtree(child);
              }
            }
          }
          // Phase 2: reorder kept siblings using LIS removals + forward insertions,
          // and serialize newly attached subtrees at their settled post-batch state.
          for (const parent of orderedParents) {
            const mirrorChildren = childrenByParent.get(parent);
            if (!mirrorChildren || (parent !== container && !container.contains(parent))) continue;
            const live = listLiveChildren(parent);
            if (mirrorChildren.length === live.length && mirrorChildren.every((child, index) => child === live[index])) {
              continue;
            }
            const oldIndexByNode = new Map<Node, number>();
            for (let i = 0; i < mirrorChildren.length; i++) oldIndexByNode.set(mirrorChildren[i]!, i);
            const keptOrder: Array<{ node: Node; oldIndex: number }> = [];
            for (const child of live) {
              const oldIndex = oldIndexByNode.get(child);
              if (oldIndex !== undefined) keptOrder.push({ node: child, oldIndex });
            }
            const stableNodes = longestIncreasingNodeSet(keptOrder);
            const parentId = nodeIdOf(parent);
            for (let i = mirrorChildren.length - 1; i >= 0; i--) {
              const child = mirrorChildren[i]!;
              if (!stableNodes.has(child)) {
                pendingMutations.push([MUTATION_REMOVE, parentId, i]);
                mirrorChildren.splice(i, 1);
                unregisterSubtree(child);
              }
            }
            for (let i = 0; i < live.length; i++) {
              const child = live[i]!;
              if (mirrorChildren[i] === child) continue;
              // Defensive cleanup in case a custom node shifted without a parent childList record.
              const staleParent = parentByNode.get(child);
              if (staleParent) {
                const staleSiblings = childrenByParent.get(staleParent);
                const staleIdx = staleSiblings ? staleSiblings.indexOf(child) : -1;
                if (staleIdx !== -1 && staleSiblings) {
                  pendingMutations.push([MUTATION_REMOVE, nodeIdOf(staleParent), staleIdx]);
                  staleSiblings.splice(staleIdx, 1);
                }
                unregisterSubtree(child);
              }
              parentByNode.set(child, parent);
              const serialized = registerAndSerialize(child);
              mirrorChildren.splice(i, 0, child);
              pendingMutations.push([MUTATION_INSERT, parentId, serialized, i]);
            }
          }
        }
        // Phase 3: emit attribute and text deltas for surviving mirrored nodes.
        for (const el of dirtyAttrNodes) {
          if (!parentByNode.has(el)) continue;
          const prevAttrs = attrsByElement.get(el) ?? {};
          const nextAttrs = readElementAttributes(el);
          const elId = remoteId(el);
          let changed = false;
          for (const name of Object.keys(prevAttrs)) {
            if (!Object.hasOwn(nextAttrs, name)) {
              pendingMutations.push([MUTATION_PROPERTY, elId, name, null, PROPERTY_ATTRIBUTE]);
              changed = true;
            }
          }
          for (const [name, value] of Object.entries(nextAttrs)) {
            if (prevAttrs[name] !== value) {
              pendingMutations.push([MUTATION_PROPERTY, elId, name, value, PROPERTY_ATTRIBUTE]);
              changed = true;
            }
          }
          if (changed) attrsByElement.set(el, nextAttrs);
        }
        for (const node of dirtyTextNodes) {
          if (!parentByNode.has(node)) continue;
          const nextData = (node as Text | Comment).data;
          if (textByNode.get(node) !== nextData) {
            textByNode.set(node, nextData);
            pendingMutations.push([MUTATION_TEXT, remoteId(node), nextData]);
          }
        }
      };
      const send = (records: readonly MutationRecord[]) => {
        if (instances.get(id) !== view) return;
        const queued = domObserver.takeRecords();
        if (records.length > 0 || queued.length > 0) reconcileRecords(queued.length > 0 ? [...records, ...queued] : records);
        const mutations: unknown[] = pendingMutations.splice(0, pendingMutations.length);
        const live = new Set<string>();
        for (const control of controlElements) {
          if (!container.contains(control)) {
            controlElements.delete(control);
            continue;
          }
          const node = control as HTMLInputElement;
          const nodeId = remoteId(node); live.add(nodeId);
          const properties: Record<string, string | null> = node.tagName === 'OPTION'
            ? { selected: (node as unknown as HTMLOptionElement).selected ? '' : null }
            : { value: node.value, ...(node.tagName === 'INPUT' && ['checkbox', 'radio'].includes(node.type) ? { checked: node.checked ? '' : null } : {}) };
          const signature = JSON.stringify(properties);
          if (view.controls.get(nodeId) === signature) continue;
          view.controls.set(nodeId, signature);
          for (const [name, value] of Object.entries(properties)) mutations.push([MUTATION_PROPERTY, nodeId, name, value, PROPERTY_ATTRIBUTE]);
        }
        for (const nodeId of view.controls.keys()) if (!live.has(nodeId)) view.controls.delete(nodeId);
        if (!mutations.length && view.sentAck === view.acknowledgedEvent) return;
        const safeMutations = JSON.parse(JSON.stringify(mutations)) as JsonValue;
        const nextSequence = view.sequence + 1;
        const includeCss = !view.supportsOptionalCss || view.sequence === 0;
        views.postMessage(viewId, {
          kind: 'host-ui.update',
          instanceId: id,
          sequence: nextSequence,
          acknowledgedEvent: view.acknowledgedEvent,
          ...(includeCss ? { css } : {}),
          mutations: safeMutations,
        } as JsonValue);
        view.sequence = nextSequence;
        view.sentAck = view.acknowledgedEvent;
      };
      const domObserver = new MutationObserver((records) => {
        send(records);
      });
      const syncElementIndex = () => {
        const pending = domObserver.takeRecords();
        if (pending.length > 0) reconcileRecords(pending);
      };
      const clearMirror = () => {
        childrenByParent.clear();
        parentByNode.clear();
        attrsByElement.clear();
        textByNode.clear();
        pendingMutations.length = 0;
      };
      // Created after domObserver so DOM MutationObserver creation-order delivery
      // guarantees structural insertions precede control flushes.
      const flushNode = document.createTextNode('');
      let flushToggle = 0;
      const flushObserver = new MutationObserver(() => {
        view.flushScheduled = false;
        if (instances.get(id) !== view) return;
        send([]);
      });
      const scheduleFlush = () => {
        if (view.flushScheduled || instances.get(id) !== view) return;
        view.flushScheduled = true;
        flushToggle ^= 1;
        flushNode.data = String(flushToggle);
      };
      const onControlEvent = () => scheduleFlush();
      for (const eventType of CONTROL_EVENT_TYPES) container.addEventListener(eventType, onControlEvent, true);
      const disposePropertyWatcher = subscribeControlPropertyMutations(container, scheduleFlush);
      const disposeWatchers = () => {
        disposePropertyWatcher();
        for (const eventType of CONTROL_EVENT_TYPES) container.removeEventListener(eventType, onControlEvent, true);
      };
      view = {
        container,
        unmount: () => {},
        domObserver,
        flushObserver,
        disposeWatchers,
        clearMirror,
        elementsById,
        controlElements,
        syncElementIndex,
        scheduleFlush,
        flushScheduled: false,
        supportsOptionalCss: message.supportsOptionalCss === true,
        sequence: 0,
        acknowledgedEvent: 0,
        sentAck: 0,
        controls: new Map(),
        pointerAncestors: new Map(),
      };
      instances.set(id, view);
      domObserver.observe(container, { subtree: true, childList: true, attributes: true, characterData: true });
      flushObserver.observe(flushNode, { characterData: true });
      const mountRoot = document.createElement('div');
      mountRoot.setAttribute('style', 'min-height:100%;height:100%');
      // Attach mountRoot before mount() so initial React layout effects see
      // isConnected === true and container.contains(target) === true while
      // MutationObserver microtask batching still delivers the first paint atomically.
      container.appendChild(mountRoot);
      try {
        const cleanup = mount(mountRoot, typeof message.stateScope === 'string' ? message.stateScope : viewId);
        if (typeof cleanup === 'function') view.unmount = cleanup;
      } catch (error) {
        close(id);
        throw error;
      }
      // A valid component may render nothing; complete initial loading on the
      // next microtask if mount produced no DOM mutations.
      void Promise.resolve().then(() => {
        if (instances.get(id) === view && view.sequence === 0) {
          const nextSequence = view.sequence + 1;
          views.postMessage(viewId, { kind: 'host-ui.update', instanceId: id, sequence: nextSequence, css, mutations: [] });
          view.sequence = nextSequence;
        }
      });
    } else if (message.kind === 'host-ui.close') close(id);
    else if (message.kind === 'host-ui.event') {
      const view = instances.get(id);
      if (view && message.event && typeof message.event === 'object' && !Array.isArray(message.event)) {
        const event = message.event as unknown as HostDrawnViewEvent;
        view.acknowledgedEvent = event.eventId ?? view.acknowledgedEvent;
        sendEvent(view, event);
        view.scheduleFlush();
      }
    }
  });
  return {
    dispose() {
      subscription.dispose();
      let firstError: unknown;
      for (const id of [...instances.keys()]) {
        try {
          close(id);
        } catch (error) {
          firstError ??= error;
        }
      }
      if (firstError !== undefined) throw firstError;
    },
  };
}
