import React, { createContext, memo, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { LazyLoadBoundary } from '../ui/lazy-load-boundary';
import { PluginViewPopover } from './PluginViewPopover';
import { PluginSplitPane } from './primitives/PluginSplitPane';
import { parseWidgetPropsJson, PluginSlottedWidget, type SlottedWidgetKind } from './primitives/PluginWidgetRenderer';
import { matchWorkbenchShortcut } from './primitives/shortcuts';
import type { PluginSplitPaneWidgetProps } from './primitives/types';
import { createPortal } from 'react-dom';
import { isValidatedPluginRemoteTree } from '../../application/state/pluginRemoteTree';
import { getTerminalFileDropTarget } from '../../application/state/terminalFileDrop';
import { validatePluginRemoteTree } from '@/domain/pluginRemoteTreePolicy.cjs';
import { validatePluginStylesheet } from '@/domain/pluginViewStylePolicy.cjs';

type RemoteElementNode = {
  id: string; type: 1; element: string; attributes: Record<string, string>; children: RemoteNode[];
};
type RemoteNode = { id: string; type: 3; data: string } | { id: string; type: 8; data: string } | RemoteElementNode;

export type PluginSurfaceEvent = import('@netcatty/plugin-contract').HostDrawnViewEvent;

const MAX_EVENT_VALUE_LENGTH = 131072;
const SCROLL_THROTTLE_MS = 60;
const POINTER_MOVE_THROTTLE_MS = 24;
const POINTER_MOVE_BACKPRESSURE_MAX_MS = 96;
const WHEEL_THROTTLE_MS = 24;
const SURFACE_EVENTS = [
  'click', 'dblclick', 'contextmenu',
  'pointerdown', 'pointermove', 'pointerup', 'pointercancel',
  'wheel',
  'input', 'change',
  'keydown', 'keyup',
  'focusin', 'focusout',
  'compositionstart', 'compositionupdate', 'compositionend',
  'submit', 'reset',
  'scroll',
] as const;
const SURFACE_EVENT_SET = new Set<string>(SURFACE_EVENTS);
// Its value is the terminal session that gets the files. The plugin itself never sees them.
const FILE_DROP_ATTRIBUTE = 'data-plugin-file-drop';
const FILE_DROP_ACTIVE_ATTRIBUTE = 'data-plugin-file-drop-active';
const SLOTTED_WIDGET_KINDS = new Set<string>(['code-editor', 'data-grid', 'er-canvas', 'metric-chart', 'bi-chart']);

const ATTRIBUTE_NAMES: Record<string, string> = { class: 'className', for: 'htmlFor', readonly: 'readOnly', tabindex: 'tabIndex', maxlength: 'maxLength', minlength: 'minLength', colspan: 'colSpan', rowspan: 'rowSpan', autocomplete: 'autoComplete' };
const BOOLEAN_ATTRIBUTES = new Set(['checked', 'disabled', 'readonly', 'required', 'multiple', 'selected', 'open']);
const preventFormSubmit = (event: React.FormEvent) => event.preventDefault();

const SurfaceContext = createContext<{
  css: string;
  onEvent(event: PluginSurfaceEvent): void;
  depth: number;
  shadowHost: HTMLDivElement | null;
  authorizeFileDrop?(): Promise<void>;
}>({ css: '', onEvent: () => {}, depth: 0, shadowHost: null });

function remoteText(nodes: RemoteNode[]): string {
  return nodes.map((node) => (node.type === 3 ? node.data : node.type === 1 ? remoteText(node.children) : '')).join('');
}

function parseOptionalNumber(raw: string | undefined): number | undefined {
  if (raw === undefined || raw === '') return undefined;
  const parsed = Number(raw);
  return Number.isFinite(parsed) ? parsed : undefined;
}

const ResourceLoader = createContext<((path: string) => Promise<string>) | undefined>(undefined);

function buildRemoteElementProps(node: RemoteElementNode): Record<string, unknown> {
  const props: Record<string, unknown> = { 'data-netcatty-remote-node': node.id };
  let inlineStyle: string | undefined;
  for (const [name, value] of Object.entries(node.attributes)) {
    if (name === 'src' || (node.element === 'option' && name === 'selected')) continue;
    if (name === 'style') { inlineStyle = value; continue; }
    if (name === 'data-netcatty-remote-node') continue;
    props[ATTRIBUTE_NAMES[name] ?? name] = BOOLEAN_ATTRIBUTES.has(name) ? true : value;
    // Lets the plugin's CSS show its drop hint only in versions that support it
    if (name === FILE_DROP_ATTRIBUTE) props['data-plugin-file-drop-ready'] = '';
  }
  // The policy validated this declaration list before this component rendered.
  props.ref = (el: HTMLElement | null) => { if (el) { if (inlineStyle === undefined) el.removeAttribute('style'); else el.setAttribute('style', inlineStyle); } };
  if (node.element === 'form') props.onSubmit = preventFormSubmit;
  return props;
}

const RemotePopoverElement = memo(function RemotePopoverElement({ node, settled }: { node: RemoteElementNode; settled: boolean }): React.ReactNode {
  const surface = useContext(SurfaceContext);
  const loadImage = useContext(ResourceLoader);
  if (surface.depth >= 1) return null;
  const attrs = node.attributes;
  return (
    <PluginViewPopover
      anchor={attrs['data-plugin-anchor'] ?? ''}
      anchorX={parseOptionalNumber(attrs['data-plugin-anchor-x'])}
      anchorY={parseOptionalNumber(attrs['data-plugin-anchor-y'])}
      width={parseOptionalNumber(attrs['data-plugin-popover-width'])}
      maxHeight={parseOptionalNumber(attrs['data-plugin-popover-max-height'])}
      open={Object.hasOwn(attrs, 'open')}
      dismiss={() => surface.onEvent({ nodeId: node.id, type: 'dismiss' })}
    >
      <PluginRemoteSurface
        tree={{ children: node.children }}
        css={surface.css}
        onEvent={surface.onEvent}
        settled={settled}
        loadImage={loadImage}
        authorizeFileDrop={surface.authorizeFileDrop}
        depth={surface.depth + 1}
      />
    </PluginViewPopover>
  );
});

const RemoteSplitPaneElement = memo(function RemoteSplitPaneElement({ node, settled }: { node: RemoteElementNode; settled: boolean }): React.ReactNode {
  const { onEvent } = useContext(SurfaceContext);
  const rawWidgetProps = node.attributes['data-plugin-widget-props'];
  const parsed = useMemo(
    () => parseWidgetPropsJson<PluginSplitPaneWidgetProps>(rawWidgetProps),
    [rawWidgetProps],
  );
  const elementChildren = node.children.filter((child) => child.type === 1 || (child.type === 3 && child.data.length > 0));
  const firstChild = elementChildren[0] ? renderRemoteNode(elementChildren[0], settled) : null;
  const secondChild = elementChildren[1] ? renderRemoteNode(elementChildren[1], settled) : null;
  const emit = useCallback(
    (widgetEvent: string, detail?: Record<string, unknown>) => {
      onEvent({
        nodeId: node.id,
        type: 'widget',
        widgetEvent,
        detail: detail as PluginSurfaceEvent['detail'],
      });
    },
    [onEvent, node.id],
  );
  return (
    <PluginSplitPane
      {...parsed}
      nodeId={node.id}
      className={node.attributes.class}
      inlineStyle={node.attributes.style}
      firstChild={firstChild}
      secondChild={secondChild}
      onWidgetEvent={emit}
    />
  );
});

const RemoteSlottedWidgetElement = memo(function RemoteSlottedWidgetElement({ node, kind }: { node: RemoteElementNode; kind: SlottedWidgetKind }): React.ReactNode {
  const { onEvent, shadowHost } = useContext(SurfaceContext);
  const slotName = `nc-widget-${node.id}`;
  const emit = useCallback(
    (widgetEvent: string, detail?: Record<string, unknown>) => {
      onEvent({
        nodeId: node.id,
        type: 'widget',
        widgetEvent,
        detail: detail as PluginSurfaceEvent['detail'],
      });
    },
    [onEvent, node.id],
  );

  const wrapperProps = buildRemoteElementProps(node);
  const origRef = wrapperProps.ref as ((el: HTMLElement | null) => void) | undefined;
  const hasExplicitStyle = Object.hasOwn(node.attributes, 'style');
  wrapperProps.ref = (el: HTMLElement | null) => {
    origRef?.(el);
    if (el && !hasExplicitStyle) {
      el.setAttribute('style', 'display:flex;flex-direction:column;width:100%;height:100%;min-width:0;min-height:0;overflow:hidden');
    }
  };

  return (
    <>
      {React.createElement(
        'div',
        wrapperProps,
        React.createElement('slot', { name: slotName, style: { display: 'contents' } }),
      )}
      {shadowHost && createPortal(
        <div
          slot={slotName}
          data-plugin-widget-host={kind}
          data-plugin-widget-node={node.id}
          className="flex h-full w-full min-h-0 min-w-0 flex-col overflow-hidden"
        >
          <PluginSlottedWidget
            kind={kind}
            rawProps={node.attributes['data-plugin-widget-props']}
            onWidgetEvent={emit}
          />
        </div>,
        shadowHost,
      )}
    </>
  );
});

const resolvedImageCache = new WeakMap<(path: string) => Promise<string>, Map<string, string>>();
const IMAGE_RETRY_DELAYS_MS = [150, 400, 1000] as const;
const TRANSPARENT_PLACEHOLDER_SRC = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';

function getCachedImageUrl(loader: ((path: string) => Promise<string>) | undefined, imagePath: string | undefined): string | undefined {
  if (!loader || !imagePath) return undefined;
  return resolvedImageCache.get(loader)?.get(imagePath);
}

function setCachedImageUrl(loader: (path: string) => Promise<string>, imagePath: string, url: string) {
  let map = resolvedImageCache.get(loader);
  if (!map) {
    map = new Map();
    resolvedImageCache.set(loader, map);
  }
  if (map.size >= 256) {
    const oldest = map.keys().next().value;
    if (oldest !== undefined) map.delete(oldest);
  }
  map.set(imagePath, url);
}

const RemoteImageElement = memo(function RemoteImageElement({ node }: { node: RemoteElementNode }): React.ReactNode {
  const loadImage = useContext(ResourceLoader);
  const imagePath = node.attributes.src?.slice(6);
  const [imageUrl, setImageUrl] = useState<string | undefined>(() => getCachedImageUrl(loadImage, imagePath));
  useEffect(() => {
    let cancelled = false;
    let retryTimer: ReturnType<typeof setTimeout> | undefined;
    const cached = getCachedImageUrl(loadImage, imagePath);
    if (cached) {
      setImageUrl(cached);
      return () => { cancelled = true; };
    }
    setImageUrl(undefined);
    if (imagePath && loadImage) {
      const attemptLoad = (attempt: number) => {
        void loadImage(imagePath).then((url) => {
          if (cancelled) return;
          setCachedImageUrl(loadImage, imagePath, url);
          setImageUrl(url);
        }).catch(() => {
          if (cancelled) return;
          const delay = IMAGE_RETRY_DELAYS_MS[attempt];
          if (delay !== undefined) {
            retryTimer = setTimeout(() => { if (!cancelled) attemptLoad(attempt + 1); }, delay);
          }
        });
      };
      attemptLoad(0);
    }
    return () => {
      cancelled = true;
      if (retryTimer !== undefined) clearTimeout(retryTimer);
    };
  }, [imagePath, loadImage]);
  const props = buildRemoteElementProps(node);
  if (imageUrl) {
    props.src = imageUrl;
  } else {
    // Use a transparent 1x1 placeholder while loading so Chromium never flashes
    // a broken-image icon or raw alt text before the rasterized asset arrives.
    props.src = TRANSPARENT_PLACEHOLDER_SRC;
    props.alt = '';
    props['data-plugin-image-loading'] = 'true';
  }
  return React.createElement('img', props);
});

const RemoteSelectElement = memo(function RemoteSelectElement({ node, settled }: { node: RemoteElementNode; settled: boolean }): React.ReactNode {
  const attrs = node.attributes;
  const isMultiple = Object.hasOwn(attrs, 'multiple');
  const remoteSelection = isMultiple
    ? JSON.stringify(node.children.filter((child) => child.type === 1 && child.element === 'option' && Object.hasOwn(child.attributes, 'selected')).map((child) => child.type === 1 ? child.attributes.value ?? remoteText(child.children).replace(/[\t\n\f\r ]+/g, ' ').trim() : ''))
    : '[]';
  const [localSelection, setLocalSelection] = useState<string[]>(() => (isMultiple ? JSON.parse(remoteSelection) : []));
  useEffect(() => { if (settled && isMultiple) setLocalSelection(JSON.parse(remoteSelection)); }, [isMultiple, remoteSelection, settled]);
  const remoteValue = attrs.value;
  const [localValue, setLocalValue] = useState(remoteValue ?? '');
  useEffect(() => { if (settled && remoteValue !== undefined) setLocalValue(remoteValue); }, [remoteValue, settled]);
  const props = buildRemoteElementProps(node);
  if (isMultiple) props.value = localSelection;
  else if (remoteValue !== undefined) props.value = localValue;
  props.autoComplete = 'off';
  props.onChange = (event: React.ChangeEvent<HTMLSelectElement>) => {
    setLocalValue(event.currentTarget.value);
    if (event.currentTarget.multiple) setLocalSelection([...event.currentTarget.selectedOptions].map((option) => option.value));
  };
  return React.createElement('select', props, ...node.children.map((child) => renderRemoteNode(child, settled)));
});

const RemoteInputElement = memo(function RemoteInputElement({ node, settled }: { node: RemoteElementNode; settled: boolean }): React.ReactNode {
  const attrs = node.attributes;
  const remoteValue = attrs.value ?? (node.element === 'textarea' ? remoteText(node.children) : undefined);
  const remoteChecked = Object.hasOwn(attrs, 'checked');
  const [localValue, setLocalValue] = useState(remoteValue ?? '');
  const [localChecked, setLocalChecked] = useState(remoteChecked);
  useEffect(() => { if (settled && remoteValue !== undefined) setLocalValue(remoteValue); }, [remoteValue, settled]);
  useEffect(() => { if (settled) setLocalChecked(remoteChecked); }, [remoteChecked, settled]);
  const props = buildRemoteElementProps(node);
  if (remoteValue !== undefined) props.value = localValue;
  props.autoComplete = 'off';
  if (node.element === 'input' && ['checkbox', 'radio'].includes(attrs.type ?? '')) props.checked = localChecked;
  props.onChange = (event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    setLocalValue(event.currentTarget.value);
    if (event.currentTarget instanceof event.currentTarget.ownerDocument.defaultView!.HTMLInputElement) setLocalChecked(event.currentTarget.checked);
  };
  // React treats textarea text specially; do not wrap it in components.
  return React.createElement(node.element, props);
});

const RemotePlainElement = memo(function RemotePlainElement({ node, settled }: { node: RemoteElementNode; settled: boolean }): React.ReactNode {
  const props = buildRemoteElementProps(node);
  // React treats option text specially; do not wrap it in components.
  if (node.element === 'option') return React.createElement(node.element, props, remoteText(node.children));
  return React.createElement(node.element, props, ...node.children.map((child) => renderRemoteNode(child, settled)));
});

function renderRemoteNode(node: RemoteNode, settled: boolean): React.ReactNode {
  if (node.type === 3) return node.data;
  if (node.type === 8) return null;
  if (node.attributes['data-plugin-popover'] === 'true') return <RemotePopoverElement key={node.id} node={node} settled={settled} />;
  const widgetKind = node.attributes['data-plugin-widget'];
  if (widgetKind === 'split-pane') return <RemoteSplitPaneElement key={node.id} node={node} settled={settled} />;
  if (widgetKind && SLOTTED_WIDGET_KINDS.has(widgetKind)) {
    return <RemoteSlottedWidgetElement key={node.id} node={node} kind={widgetKind as SlottedWidgetKind} />;
  }
  if (node.element === 'img') return <RemoteImageElement key={node.id} node={node} />;
  if (node.element === 'select') return <RemoteSelectElement key={node.id} node={node} settled={settled} />;
  if (node.element === 'input' || node.element === 'textarea') return <RemoteInputElement key={node.id} node={node} settled={settled} />;
  return <RemotePlainElement key={node.id} node={node} settled={settled} />;
}

function readSelectionRange(
  target: HTMLElement,
  view: Window & typeof globalThis,
): { selectionStart: number; selectionEnd: number } | undefined {
  const isTextInput =
    target instanceof view.HTMLTextAreaElement
    || (target instanceof view.HTMLInputElement && ['text', 'search', 'url', 'tel', 'password', ''].includes(target.type));
  if (!isTextInput) return undefined;
  try {
    const start = target.selectionStart;
    const end = target.selectionEnd;
    if (typeof start === 'number' && typeof end === 'number' && Number.isFinite(start) && Number.isFinite(end)) {
      return {
        selectionStart: Math.max(0, Math.min(MAX_EVENT_VALUE_LENGTH, Math.floor(start))),
        selectionEnd: Math.max(0, Math.min(MAX_EVENT_VALUE_LENGTH, Math.floor(end))),
      };
    }
  } catch {
    // Non-selectable input types throw InvalidStateError.
  }
  return undefined;
}

function readSurfacePoint(
  event: MouseEvent,
  surfaceEl: HTMLElement | null,
): { x: number; y: number } {
  const rect = surfaceEl?.getBoundingClientRect();
  const rawX = rect ? event.clientX - rect.left : event.clientX;
  const rawY = rect ? event.clientY - rect.top : event.clientY;
  return {
    x: Number.isFinite(rawX) ? Math.round(rawX) : 0,
    y: Number.isFinite(rawY) ? Math.round(rawY) : 0,
  };
}

function readModifierKeys(event: MouseEvent | WheelEvent): {
  ctrlKey?: true;
  metaKey?: true;
  altKey?: true;
  shiftKey?: true;
} {
  return {
    ...(event.ctrlKey ? { ctrlKey: true as const } : {}),
    ...(event.metaKey ? { metaKey: true as const } : {}),
    ...(event.altKey ? { altKey: true as const } : {}),
    ...(event.shiftKey ? { shiftKey: true as const } : {}),
  };
}

function readPointerId(event: Event): number {
  const raw = (event as PointerEvent).pointerId;
  if (typeof raw === 'number' && Number.isFinite(raw)) {
    return Math.max(-2147483648, Math.min(2147483647, Math.trunc(raw)));
  }
  return 1;
}

function readPointerType(event: Event): 'mouse' | 'pen' | 'touch' | undefined {
  const raw = (event as PointerEvent).pointerType;
  return raw === 'mouse' || raw === 'pen' || raw === 'touch' ? raw : undefined;
}

function readPointerButton(event: MouseEvent): number {
  return typeof event.button === 'number' && Number.isFinite(event.button)
    ? Math.max(-1, Math.min(32, Math.trunc(event.button)))
    : 0;
}

function readPointerButtons(event: MouseEvent): number {
  return typeof event.buttons === 'number' && Number.isFinite(event.buttons)
    ? Math.max(0, Math.min(65535, Math.trunc(event.buttons)))
    : 0;
}

function roundWheelDelta(value: number): number {
  return Number.isFinite(value) ? Math.round(value * 100) / 100 : 0;
}

function isScrollableOverflowValue(value: string | undefined): boolean {
  return value === 'auto' || value === 'scroll' || value === 'overlay';
}

function readOverflowToken(value: string | undefined, axis: 'x' | 'y'): string | undefined {
  if (!value) return undefined;
  const parts = value.trim().split(/\s+/);
  return axis === 'y' ? (parts[1] ?? parts[0]) : parts[0];
}

function readAxisOverflow(
  el: HTMLElement,
  style: CSSStyleDeclaration | undefined,
  axis: 'x' | 'y',
): string | undefined {
  // Prefer a scrollable value from computed or inline styles. Some test DOMs
  // report the initial `visible` computed overflow even when the element has
  // an inline `overflow: auto` shorthand.
  const candidates = [
    axis === 'y' ? style?.overflowY : style?.overflowX,
    axis === 'y' ? el.style.overflowY : el.style.overflowX,
    readOverflowToken(style?.overflow, axis),
    readOverflowToken(el.style.overflow, axis),
  ];
  for (const value of candidates) {
    if (isScrollableOverflowValue(value)) return value;
  }
  return candidates.find((value) => value && value !== 'visible') ?? candidates[0];
}

function canElementScrollForWheel(
  el: HTMLElement,
  view: Window & typeof globalThis,
  deltaX: number,
  deltaY: number,
): boolean {
  const style = view.getComputedStyle?.(el);
  const canScrollY = deltaY !== 0
    && isScrollableOverflowValue(readAxisOverflow(el, style, 'y'))
    && el.scrollHeight > el.clientHeight + 1;
  const canScrollX = deltaX !== 0
    && isScrollableOverflowValue(readAxisOverflow(el, style, 'x'))
    && el.scrollWidth > el.clientWidth + 1;
  return canScrollY || canScrollX;
}

/**
 * Wheel vs native scroll rule:
 * Walk ancestors inside the shadow root (and then the surface's own scroll host
 * unless a non-scrollable element declares `touch-action: none` to claim canvas
 * gestures). If an ancestor has `overflow: auto|scroll|overlay` with actual
 * overflow along the wheel axis, leave the event to native scrolling (existing
 * throttled `scroll` events still forward). Otherwise `preventDefault()` so the
 * surrounding workbench does not steal the gesture, and forward coalesced `wheel`.
 */
function hasScrollableAncestorForWheel(
  target: HTMLElement,
  shadow: ShadowRoot,
  host: HTMLElement | null,
  view: Window & typeof globalThis,
  deltaX: number,
  deltaY: number,
): boolean {
  let current: HTMLElement | null = target;
  let hitGestureBoundary = false;
  while (current) {
    if (canElementScrollForWheel(current, view, deltaX, deltaY)) return true;
    const touchAction = view.getComputedStyle?.(current)?.touchAction || current.style.touchAction;
    if (touchAction === 'none') {
      hitGestureBoundary = true;
      break;
    }
    const parent = current.parentElement;
    if (!parent || parent.getRootNode() !== shadow) break;
    current = parent;
  }
  if (!hitGestureBoundary && host && canElementScrollForWheel(host, view, deltaX, deltaY)) {
    return true;
  }
  // Nested popover surfaces live in a portaled PluginViewPopover panel. That
  // panel (not the inner overflow-auto host) is often the only element with a
  // bounded max-height, so include it when deciding who owns the wheel.
  if (!hitGestureBoundary) {
    const popover = (host ?? target).closest?.('[data-plugin-view-popover]') as HTMLElement | null;
    if (popover && canElementScrollForWheel(popover, view, deltaX, deltaY)) return true;
  }
  return false;
}

type ActivePointerGesture = {
  nodeId: string;
  pointerId: number;
  capturedElement: HTMLElement | null;
  lastSentX: number;
  lastSentY: number;
  lastMoveSentAt: number;
  pendingMove: PluginSurfaceEvent | null;
  pendingMoveSince: number;
  moveTimer: ReturnType<typeof setTimeout> | null;
};

/** Host-owned DOM, kept inside a closed shadow root and a clipped stacking context. */
export function PluginRemoteSurface({ tree, css, onEvent, settled = true, loadImage, authorizeFileDrop, depth = 0 }: { depth?: number; authorizeFileDrop?(): Promise<void>; tree: unknown; css: string; settled?: boolean; loadImage?(path: string): Promise<string>; onEvent(event: PluginSurfaceEvent): void }) {
  const checkedTree = useMemo(() => {
    if (isValidatedPluginRemoteTree(tree)) return tree as { children: RemoteNode[] };
    try {
      validatePluginRemoteTree(tree);
      return tree as { children: RemoteNode[] };
    } catch { return null; }
  }, [tree]);
  const checkedCss = useMemo(() => {
    try {
      return validatePluginStylesheet(css);
    } catch { return null; }
  }, [css]);
  if (!checkedTree || checkedCss === null) return <p role="alert" className="p-4 text-sm text-destructive">Unable to display plugin view.</p>;
  return (
    <LazyLoadBoundary name="Plugin view" fallback={<p role="alert" className="p-4 text-sm text-destructive">Unable to display plugin view.</p>}>
      <ResourceLoader.Provider value={loadImage}>
        <ValidatedPluginRemoteSurface tree={checkedTree} css={checkedCss} onEvent={onEvent} settled={settled} depth={depth} authorizeFileDrop={authorizeFileDrop} />
      </ResourceLoader.Provider>
    </LazyLoadBoundary>
  );
}

const SHADOW_BASE_SCROLLBAR_CSS = [
  '*::-webkit-scrollbar{width:6px;height:6px}',
  '*::-webkit-scrollbar-track,*::-webkit-scrollbar-corner{background:transparent}',
  '*::-webkit-scrollbar-thumb{min-height:28px;border:1px solid transparent;border-radius:999px;background-color:transparent;background-clip:content-box}',
  '*:hover::-webkit-scrollbar-thumb{background-color:hsl(var(--muted-foreground) / 0.24)}',
  '*::-webkit-scrollbar-thumb:hover{background-color:hsl(var(--muted-foreground) / 0.45)}',
].join('');

function ValidatedPluginRemoteSurface({ tree, css, onEvent, settled, depth, authorizeFileDrop }: { authorizeFileDrop?(): Promise<void>; settled: boolean; depth: number; tree: { children: RemoteNode[] }; css: string; onEvent(event: PluginSurfaceEvent): void }) {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const hostRef = useRef<HTMLDivElement>(null);
  const onEventRef = useRef(onEvent); onEventRef.current = onEvent;
  const settledRef = useRef(settled); settledRef.current = settled;
  const flushPendingMovesRef = useRef<(() => void) | null>(null);
  const shadowRef = useRef<ShadowRoot | null>(null);
  const [shadow, setShadow] = useState<ShadowRoot | null>(null);
  const [shadowHost, setShadowHost] = useState<HTMLDivElement | null>(null);

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    // The same DOM node can be mounted twice in React Strict Mode.
    const root = shadowRef.current ?? host.attachShadow({ mode: 'closed' });
    shadowRef.current = root;
    setShadow(root);
    setShadowHost(host);
  }, []);

  useEffect(() => {
    if (settled) flushPendingMovesRef.current?.();
  }, [settled]);

  const surfaceContextValue = useMemo(
    () => ({ css, onEvent, depth, shadowHost, authorizeFileDrop }),
    [css, onEvent, depth, shadowHost, authorizeFileDrop],
  );

  useEffect(() => {
    if (!shadow) return;
    const view = shadow.ownerDocument.defaultView;
    const scrollTimers = new Map<string, ReturnType<typeof setTimeout>>();
    const pendingScroll = new Map<string, PluginSurfaceEvent>();
    const activeGestures = new Map<number, ActivePointerGesture>();
    const handledPointerEvents = new WeakSet<Event>();
    let windowPointerListenersAttached = false;
    let wheelTimer: ReturnType<typeof setTimeout> | null = null;
    let pendingWheel: PluginSurfaceEvent | null = null;
    let lastWheelSentAt = 0;

    const flushScroll = (nodeId: string) => {
      scrollTimers.delete(nodeId);
      const evt = pendingScroll.get(nodeId);
      if (evt) {
        pendingScroll.delete(nodeId);
        onEventRef.current(evt);
      }
    };

    const flushWheel = () => {
      if (wheelTimer !== null) {
        clearTimeout(wheelTimer);
        wheelTimer = null;
      }
      const evt = pendingWheel;
      pendingWheel = null;
      if (!evt || ((evt.deltaX ?? 0) === 0 && (evt.deltaY ?? 0) === 0)) return;
      lastWheelSentAt = Date.now();
      onEventRef.current(evt);
    };

    const emitGestureMove = (gesture: ActivePointerGesture, moveEvent: PluginSurfaceEvent, now: number) => {
      if (gesture.moveTimer !== null) {
        clearTimeout(gesture.moveTimer);
        gesture.moveTimer = null;
      }
      gesture.pendingMove = null;
      gesture.pendingMoveSince = 0;
      if (moveEvent.x === gesture.lastSentX && moveEvent.y === gesture.lastSentY) return;
      gesture.lastSentX = moveEvent.x ?? gesture.lastSentX;
      gesture.lastSentY = moveEvent.y ?? gesture.lastSentY;
      gesture.lastMoveSentAt = now;
      onEventRef.current(moveEvent);
    };

    const scheduleGestureMoveFlush = (gesture: ActivePointerGesture) => {
      if (gesture.moveTimer !== null || !gesture.pendingMove) return;
      const now = Date.now();
      const throttleWait = Math.max(0, POINTER_MOVE_THROTTLE_MS - (now - gesture.lastMoveSentAt));
      const backpressureWait = settledRef.current
        ? 0
        : Math.max(0, POINTER_MOVE_BACKPRESSURE_MAX_MS - (now - gesture.pendingMoveSince));
      const delay = Math.max(1, throttleWait, backpressureWait);
      gesture.moveTimer = setTimeout(() => {
        gesture.moveTimer = null;
        if (activeGestures.get(gesture.pointerId) !== gesture || !gesture.pendingMove) return;
        const tickNow = Date.now();
        const elapsed = tickNow - gesture.lastMoveSentAt;
        const waitedEnough = settledRef.current || tickNow - gesture.pendingMoveSince >= POINTER_MOVE_BACKPRESSURE_MAX_MS;
        if (elapsed >= POINTER_MOVE_THROTTLE_MS && waitedEnough) {
          emitGestureMove(gesture, gesture.pendingMove, tickNow);
        } else {
          scheduleGestureMoveFlush(gesture);
        }
      }, delay);
    };

    const releaseGesture = (gesture: ActivePointerGesture) => {
      if (gesture.moveTimer !== null) {
        clearTimeout(gesture.moveTimer);
        gesture.moveTimer = null;
      }
      gesture.pendingMove = null;
      gesture.pendingMoveSince = 0;
      if (gesture.capturedElement) {
        try {
          gesture.capturedElement.releasePointerCapture?.(gesture.pointerId);
        } catch {
          // Capture may already have been released natively.
        }
        gesture.capturedElement = null;
      }
      activeGestures.delete(gesture.pointerId);
      if (activeGestures.size === 0) detachWindowPointerListeners();
    };

    /**
     * Active pointer gestures are tracked at the host surface so plugin drags
     * continue after leaving the originating node or surface (plugin-side
     * setPointerCapture cannot capture the visible host pointer). Moves skip
     * unchanged coordinates, coalesce under POINTER_MOVE_THROTTLE_MS, and adapt
     * to host-ui acknowledgedEvent backpressure via `settled`.
     */
    const onGesturePointerEvent = (event: Event) => {
      if (!view || activeGestures.size === 0 || handledPointerEvents.has(event)) return;
      const pointerId = readPointerId(event);
      const gesture = activeGestures.get(pointerId);
      if (!gesture) return;
      handledPointerEvents.add(event);

      const isMouseLike = event instanceof view.MouseEvent;
      const coords = isMouseLike
        ? readSurfacePoint(event, surfaceRef.current ?? hostRef.current)
        : { x: gesture.lastSentX, y: gesture.lastSentY };
      const pointerType = readPointerType(event);
      const button = isMouseLike ? readPointerButton(event) : -1;
      const buttons = isMouseLike ? readPointerButtons(event) : 0;
      const modifiers = isMouseLike ? readModifierKeys(event) : {};

      if (event.type === 'pointermove') {
        const moveEvent: PluginSurfaceEvent = {
          nodeId: gesture.nodeId,
          type: 'pointermove',
          ...coords,
          pointerId: gesture.pointerId,
          button,
          buttons,
          ...(pointerType ? { pointerType } : {}),
          ...modifiers,
        };
        if (gesture.pendingMove === null && coords.x === gesture.lastSentX && coords.y === gesture.lastSentY) {
          return;
        }
        const now = Date.now();
        const elapsed = now - gesture.lastMoveSentAt;
        const canSendNow =
          elapsed >= POINTER_MOVE_THROTTLE_MS
          && (settledRef.current || (gesture.pendingMoveSince > 0 && now - gesture.pendingMoveSince >= POINTER_MOVE_BACKPRESSURE_MAX_MS));
        if (canSendNow) {
          emitGestureMove(gesture, moveEvent, now);
        } else {
          gesture.pendingMove = moveEvent;
          if (gesture.pendingMoveSince === 0) gesture.pendingMoveSince = now;
          scheduleGestureMoveFlush(gesture);
        }
        return;
      }

      if (event.type === 'pointerup' && gesture.pendingMove) {
        emitGestureMove(gesture, gesture.pendingMove, Date.now());
      }
      releaseGesture(gesture);
      onEventRef.current({
        nodeId: gesture.nodeId,
        type: event.type as 'pointerup' | 'pointercancel',
        ...coords,
        pointerId: gesture.pointerId,
        button,
        buttons,
        ...(pointerType ? { pointerType } : {}),
        ...modifiers,
      });
    };

    const onWindowBlur = (event: Event) => {
      if (!view || event.target !== view || activeGestures.size === 0) return;
      for (const gesture of [...activeGestures.values()]) {
        const { nodeId, pointerId, lastSentX, lastSentY } = gesture;
        releaseGesture(gesture);
        onEventRef.current({
          nodeId,
          type: 'pointercancel',
          x: lastSentX,
          y: lastSentY,
          pointerId,
          button: -1,
          buttons: 0,
        });
      }
    };

    const attachWindowPointerListeners = () => {
      if (!view || windowPointerListenersAttached) return;
      windowPointerListenersAttached = true;
      view.addEventListener('pointermove', onGesturePointerEvent, true);
      view.addEventListener('pointerup', onGesturePointerEvent, true);
      view.addEventListener('pointercancel', onGesturePointerEvent, true);
      view.addEventListener('blur', onWindowBlur, false);
    };

    const detachWindowPointerListeners = () => {
      if (!view || !windowPointerListenersAttached) return;
      windowPointerListenersAttached = false;
      view.removeEventListener('pointermove', onGesturePointerEvent, true);
      view.removeEventListener('pointerup', onGesturePointerEvent, true);
      view.removeEventListener('pointercancel', onGesturePointerEvent, true);
      view.removeEventListener('blur', onWindowBlur, false);
    };

    flushPendingMovesRef.current = () => {
      const now = Date.now();
      for (const gesture of activeGestures.values()) {
        if (!gesture.pendingMove) continue;
        const elapsed = now - gesture.lastMoveSentAt;
        if (elapsed >= POINTER_MOVE_THROTTLE_MS) {
          emitGestureMove(gesture, gesture.pendingMove, now);
        } else {
          if (gesture.moveTimer !== null) {
            clearTimeout(gesture.moveTimer);
            gesture.moveTimer = null;
          }
          scheduleGestureMoveFlush(gesture);
        }
      }
    };

    const listener = (event: Event) => {
      if (!view || !SURFACE_EVENT_SET.has(event.type)) return;

      if (event.type === 'pointermove' || event.type === 'pointerup' || event.type === 'pointercancel') {
        onGesturePointerEvent(event);
        return;
      }

      const target = event.target;
      if (!(target instanceof view.HTMLElement)) return;

      // Closed-shadow events hide their editable target from window capture.
      if (event.type === 'focusin') {
        hostRef.current?.toggleAttribute(
          'data-plugin-editing',
          target.matches('input, textarea, select, [contenteditable]') || Boolean(target.closest('.monaco-editor')),
        );
      }
      if (event.type === 'focusout') hostRef.current?.removeAttribute('data-plugin-editing');

      // Internal events inside slotted host-rendered widgets or split-pane dividers are handled by the widget itself.
      if (
        target.closest('[data-plugin-widget-host]')
        || target.closest('[data-split-handle]')
        || SLOTTED_WIDGET_KINDS.has(target.dataset.pluginWidget ?? '')
      ) return;

      if (event.type === 'submit') event.preventDefault();
      if (event.type === 'contextmenu') event.preventDefault();
      if (event.type === 'keydown' && event instanceof view.KeyboardEvent) {
        const sc = matchWorkbenchShortcut(event, { includeUndoRedo: false });
        if (sc === 'mod+k' || sc === 'mod+s') {
          event.preventDefault();
        }
      }

      const nodeId = target.dataset.netcattyRemoteNode
        ?? (event.type === 'keydown' ? (shadow.querySelector('[data-netcatty-remote-node]') as HTMLElement | null)?.dataset.netcattyRemoteNode : undefined);
      if (!nodeId) return;

      if (event.type === 'pointerdown') {
        if (!(event instanceof view.MouseEvent)) return;
        const pointerId = readPointerId(event);
        const existing = activeGestures.get(pointerId);
        if (existing) releaseGesture(existing);

        const coords = readSurfacePoint(event, surfaceRef.current ?? hostRef.current);
        const pointerType = readPointerType(event);
        const button = readPointerButton(event);
        const buttons = readPointerButtons(event);
        const modifiers = readModifierKeys(event);

        // Engage native pointer capture only on non-control elements that explicitly
        // declare `touch-action: none` so text selection, native form controls, and
        // normal button click cancellation stay intact. Window capture listeners still
        // sustain cross-node/cross-surface drags for every remote node.
        let capturedElement: HTMLElement | null = null;
        if (!target.matches('input, textarea, select, option')) {
          const touchAction = view.getComputedStyle?.(target)?.touchAction || target.style.touchAction;
          if (touchAction === 'none') {
            try {
              target.setPointerCapture?.(pointerId);
              capturedElement = target;
            } catch {
              // Synthetic or unsupported pointer capture environments rely on window listeners.
            }
          }
        }

        activeGestures.set(pointerId, {
          nodeId,
          pointerId,
          capturedElement,
          lastSentX: coords.x,
          lastSentY: coords.y,
          lastMoveSentAt: 0,
          pendingMove: null,
          pendingMoveSince: 0,
          moveTimer: null,
        });
        attachWindowPointerListeners();

        onEventRef.current({
          nodeId,
          type: 'pointerdown',
          ...coords,
          pointerId,
          button,
          buttons,
          ...(pointerType ? { pointerType } : {}),
          ...modifiers,
        });
        return;
      }

      if (event.type === 'wheel') {
        const wheel = event as WheelEvent;
        const deltaX = roundWheelDelta(wheel.deltaX);
        const deltaY = roundWheelDelta(wheel.deltaY);
        if (deltaX === 0 && deltaY === 0) return;

        if (hasScrollableAncestorForWheel(target, shadow, hostRef.current, view, deltaX, deltaY)) {
          return;
        }
        event.preventDefault();

        const rawMode = wheel.deltaMode;
        const deltaMode = typeof rawMode === 'number' && Number.isFinite(rawMode)
          ? Math.max(0, Math.min(2, Math.trunc(rawMode)))
          : 0;
        const coords = readSurfacePoint(wheel, surfaceRef.current ?? hostRef.current);
        const modifiers = readModifierKeys(wheel);
        const nextWheel: PluginSurfaceEvent = {
          nodeId,
          type: 'wheel',
          ...coords,
          deltaX,
          deltaY,
          deltaMode,
          ...modifiers,
        };

        const now = Date.now();
        if (!pendingWheel && now - lastWheelSentAt >= WHEEL_THROTTLE_MS) {
          lastWheelSentAt = now;
          onEventRef.current(nextWheel);
          return;
        }
        if (
          pendingWheel
          && pendingWheel.nodeId === nodeId
          && pendingWheel.deltaMode === deltaMode
          && Boolean(pendingWheel.ctrlKey) === Boolean(modifiers.ctrlKey)
          && Boolean(pendingWheel.metaKey) === Boolean(modifiers.metaKey)
          && Boolean(pendingWheel.altKey) === Boolean(modifiers.altKey)
          && Boolean(pendingWheel.shiftKey) === Boolean(modifiers.shiftKey)
        ) {
          pendingWheel = {
            ...pendingWheel,
            ...coords,
            deltaX: roundWheelDelta((pendingWheel.deltaX ?? 0) + deltaX),
            deltaY: roundWheelDelta((pendingWheel.deltaY ?? 0) + deltaY),
          };
        } else {
          if (pendingWheel) flushWheel();
          pendingWheel = nextWheel;
        }
        if (wheelTimer === null) {
          const delay = Math.max(1, WHEEL_THROTTLE_MS - (Date.now() - lastWheelSentAt));
          wheelTimer = setTimeout(flushWheel, delay);
        }
        return;
      }

      if (event.type === 'scroll') {
        const scrollEvent: PluginSurfaceEvent = {
          nodeId,
          type: 'scroll' as PluginSurfaceEvent['type'],
          scrollTop: Math.max(0, Math.round(target.scrollTop)),
          scrollLeft: Math.max(0, Math.round(target.scrollLeft)),
          clientHeight: Math.max(0, Math.round(target.clientHeight)),
          clientWidth: Math.max(0, Math.round(target.clientWidth)),
        };
        pendingScroll.set(nodeId, scrollEvent);
        if (!scrollTimers.has(nodeId)) {
          scrollTimers.set(nodeId, setTimeout(() => flushScroll(nodeId), SCROLL_THROTTLE_MS));
        }
        return;
      }

      const value = target instanceof view.HTMLInputElement || target instanceof view.HTMLTextAreaElement || target instanceof view.HTMLSelectElement ? target.value : undefined;
      const values = target instanceof view.HTMLSelectElement && target.multiple ? [...target.selectedOptions].map((option) => option.value) : undefined;
      const checkedValue = target instanceof view.HTMLInputElement && ['checkbox', 'radio'].includes(target.type) ? target.checked : undefined;
      if (value !== undefined && value.length > MAX_EVENT_VALUE_LENGTH) return;

      const keyboard = event instanceof view.KeyboardEvent && event.key.length <= 64
        ? { key: event.key, ctrlKey: event.ctrlKey, metaKey: event.metaKey, altKey: event.altKey, shiftKey: event.shiftKey }
        : {};

      let pointerCoords: { x: number; y: number } | undefined;
      if ((event.type === 'dblclick' || event.type === 'contextmenu') && event instanceof view.MouseEvent) {
        pointerCoords = readSurfacePoint(event, surfaceRef.current ?? hostRef.current);
      }

      const selection =
        event.type === 'input' || event.type === 'change' || event.type === 'keyup' || event.type === 'keydown'
          ? readSelectionRange(target, view)
          : undefined;

      onEventRef.current({
        nodeId,
        type: event.type as PluginSurfaceEvent['type'],
        ...(value === undefined ? {} : { value }),
        ...(checkedValue === undefined ? {} : { checked: checkedValue }),
        ...keyboard,
        ...(pointerCoords ?? {}),
        ...(selection ?? {}),
        ...(values ? { values } : {}),
        ...(event instanceof view.CompositionEvent ? { data: event.data.slice(0, 8192) } : {}),
      });
    };

    for (const event of SURFACE_EVENTS) {
      shadow.addEventListener(event, listener, event === 'wheel' ? { capture: true, passive: false } : true);
    }
    // Chromium only treats wheel as cancelable when a non-passive listener is
    // registered on a real element. A closed ShadowRoot listener alone can see
    // `cancelable: false`, so also listen on the shadow host (no-op targeting;
    // the shadow capture listener still owns forwarding).
    const shadowHostEl = hostRef.current;
    const hostWheelOptions: AddEventListenerOptions = { capture: true, passive: false };
    const hostWheelListener = (_event: Event) => {};
    shadowHostEl?.addEventListener('wheel', hostWheelListener, hostWheelOptions);

    // When a full-bleed plugin view is visible and focus sits on document.body (e.g.
    // right after tab switch or drawer close), forward global Cmd/Ctrl+K / Cmd/Ctrl+S
    // into the plugin so its Command Palette and Save shortcuts work reliably.
    const onWindowKeyDown = (event: KeyboardEvent) => {
      if (depth !== 0 || event.defaultPrevented) return;
      const surfaceEl = surfaceRef.current;
      if (!surfaceEl || !surfaceEl.closest('[data-plugin-chrome="full-bleed"]')) return;
      const rect = surfaceEl.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const doc = surfaceEl.ownerDocument;
      const hasHostModal = [...doc.querySelectorAll('[role=dialog][aria-modal=true]:not([data-plugin-dialog])')].some((dialog) => {
        const r = dialog.getBoundingClientRect();
        return r.width > 0 && r.height > 0;
      });
      if (hasHostModal) return;
      const active = doc.activeElement;
      const focusInsideHostChrome = active
        && active !== doc.body
        && active !== doc.documentElement
        && !surfaceEl.contains(active)
        && !active.closest?.('[data-plugin-view-slot]');
      if (focusInsideHostChrome) return;
      const sc = matchWorkbenchShortcut(event, { includeUndoRedo: false });
      if (sc !== 'mod+k' && sc !== 'mod+s') return;
      const rootNodeId = (shadow.querySelector('[data-netcatty-remote-node]') as HTMLElement | null)?.dataset.netcattyRemoteNode;
      if (!rootNodeId) return;
      event.preventDefault();
      onEventRef.current({
        nodeId: rootNodeId,
        type: 'keydown',
        key: event.key,
        ctrlKey: event.ctrlKey,
        metaKey: event.metaKey,
        altKey: event.altKey,
        shiftKey: event.shiftKey,
      });
    };
    view?.addEventListener('keydown', onWindowKeyDown, false);

    return () => {
      flushPendingMovesRef.current = null;
      view?.removeEventListener('keydown', onWindowKeyDown, false);
      shadowHostEl?.removeEventListener('wheel', hostWheelListener, hostWheelOptions);
      // The retained plugin session keeps its SDK DOM when this surface unmounts
      // (tab hide). Send pointercancel so plugin drags do not stay stuck.
      for (const gesture of [...activeGestures.values()]) {
        const { nodeId, pointerId, lastSentX, lastSentY } = gesture;
        releaseGesture(gesture);
        onEventRef.current({
          nodeId,
          type: 'pointercancel',
          x: lastSentX,
          y: lastSentY,
          pointerId,
          button: -1,
          buttons: 0,
        });
      }
      detachWindowPointerListeners();
      if (wheelTimer !== null) clearTimeout(wheelTimer);
      wheelTimer = null;
      pendingWheel = null;
      for (const timer of scrollTimers.values()) clearTimeout(timer);
      scrollTimers.clear();
      pendingScroll.clear();
      for (const event of SURFACE_EVENTS) shadow.removeEventListener(event, listener, true);
    };
  }, [shadow, depth]);

  useEffect(() => {
    const view = shadow?.ownerDocument.defaultView;
    if (!shadow || !view || !authorizeFileDrop) return;
    let active: Element | null = null;
    let lastEntered: EventTarget | null = null;
    // Chromium also reports "Files" while an image of this page is dragged
    let draggedFromPage = false;
    const setActive = (next: Element | null) => {
      if (next === active) return;
      active?.removeAttribute(FILE_DROP_ACTIVE_ATTRIBUTE);
      next?.setAttribute(FILE_DROP_ACTIVE_ATTRIBUTE, '');
      active = next;
    };
    const findDrop = (event: DragEvent) => {
      if (draggedFromPage || !event.dataTransfer?.types.includes('Files')) return null;
      // The path also covers host widgets, which are slotted in from outside the shadow root
      const area = event.composedPath().find((node): node is Element => (
        node instanceof view.Element && shadow.contains(node) && node.hasAttribute(FILE_DROP_ATTRIBUTE)
      ));
      const target = area && getTerminalFileDropTarget(area.getAttribute(FILE_DROP_ATTRIBUTE)!);
      return area && target ? { area, target } : null;
    };
    const accept = (event: DragEvent) => {
      const found = findDrop(event);
      if (found) {
        event.preventDefault();
        // Widgets such as the code editor would insert the file themselves
        event.stopPropagation();
      }
      return found;
    };
    const onDragOver = (event: Event) => {
      const drag = event as DragEvent;
      lastEntered = drag.target;
      const found = accept(drag);
      setActive(found?.area ?? null);
      if (found) drag.dataTransfer!.dropEffect = 'copy';
    };
    const onDragLeave = (event: Event) => {
      // The next element is entered before this one is left
      if (event.target === lastEntered) setActive(null);
    };
    const onDrop = (event: Event) => {
      const found = accept(event as DragEvent);
      setActive(null);
      found?.target.drop((event as DragEvent).dataTransfer!, authorizeFileDrop);
    };
    // Runs last. A prevented dragstart is a native file drag, for example from the local SFTP pane.
    const onPageDragStart = (event: Event) => { draggedFromPage = !event.defaultPrevented; };
    const onPageDragEnd = () => { draggedFromPage = false; };
    // There is no dragend if the dragged element was removed, but the mouse does not move during a drag.
    const pageDragEndEvents = ['dragend', 'pointerdown', 'mousemove'];
    shadow.addEventListener('dragenter', onDragOver, true);
    shadow.addEventListener('dragover', onDragOver, true);
    shadow.addEventListener('dragleave', onDragLeave, true);
    shadow.addEventListener('drop', onDrop, true);
    view.addEventListener('dragstart', onPageDragStart);
    for (const type of pageDragEndEvents) view.addEventListener(type, onPageDragEnd, true);
    return () => {
      setActive(null);
      shadow.removeEventListener('dragenter', onDragOver, true);
      shadow.removeEventListener('dragover', onDragOver, true);
      shadow.removeEventListener('dragleave', onDragLeave, true);
      shadow.removeEventListener('drop', onDrop, true);
      view.removeEventListener('dragstart', onPageDragStart);
      for (const type of pageDragEndEvents) view.removeEventListener(type, onPageDragEnd, true);
    };
  }, [shadow, authorizeFileDrop]);

  const baseStyleElement = useMemo(() => <style>{SHADOW_BASE_SCROLLBAR_CSS}</style>, []);
  const pluginStyleElement = useMemo(() => <style>{css}</style>, [css]);

  return (
    <SurfaceContext.Provider value={surfaceContextValue}>
      <div ref={surfaceRef} className="h-full w-full min-h-0 min-w-0 overflow-hidden [contain:paint] isolate relative" data-plugin-remote-surface>
        <div ref={hostRef} className="h-full min-h-0 overflow-auto [container-type:inline-size] [&::-webkit-scrollbar]:w-1.5 [&::-webkit-scrollbar]:h-1.5 [&::-webkit-scrollbar-track]:bg-transparent [&::-webkit-scrollbar-corner]:bg-transparent [&::-webkit-scrollbar-thumb]:rounded-full [&::-webkit-scrollbar-thumb]:bg-transparent hover:[&::-webkit-scrollbar-thumb]:bg-muted-foreground/25" />
        {shadow && createPortal(<>{baseStyleElement}{pluginStyleElement}{tree.children.map((node) => renderRemoteNode(node, settled))}</>, shadow)}
      </div>
    </SurfaceContext.Provider>
  );
}
