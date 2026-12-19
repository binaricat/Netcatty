import { createContext, createElement, useContext, useEffect, useRef, type ReactNode } from "react";
import Reconciler from "react-reconciler";
import { ConcurrentRoot, DefaultEventPriority } from "react-reconciler/constants.js";
import type { HostDrawnViewMessage, SemanticPrimitiveKind } from "@netcatty/plugin-contract";
import type { Disposable, PluginViews } from "./index.js";
import type { PluginWorkbenchShortcut } from "./hostReact.js";
import { insert, Item, remove, setHidden, Surface } from "./semanticTree.js";

export * from "./primitives.js";
export type {
  PluginWorkbenchShortcut,
  PluginPopoverProps,
  PluginCodeEditorCompletionColumn,
  PluginCodeEditorCompletionTable,
  PluginCodeEditorCompletionFunction,
  PluginCodeEditorCompletionSchema,
  PluginCodeEditorDiagnostic,
  PluginCodeEditorProps,
  PluginDataGridForeignKey,
  PluginDataGridColumn,
  PluginDataGridSort,
  PluginDataGridRow,
  PluginDataGridProps,
  PluginSplitPaneProps,
  PluginErColumn,
  PluginErTable,
  PluginErRelation,
  PluginErCanvasProps,
  PluginMetricChartColor,
  PluginMetricChartUnit,
  PluginMetricChartPoint,
  PluginMetricChartSeries,
  PluginMetricChartThreshold,
  PluginMetricChartProps,
  PluginBiChartType,
  PluginBiChartColor,
  PluginBiChartPalette,
  PluginBiChartValueFormat,
  PluginBiChartScatterPoint,
  PluginBiChartSeries,
  PluginBiChartActiveFilter,
  PluginBiChartDatumClickDetail,
  PluginBiChartExportSvgDetail,
  PluginBiChartExportPngDetail,
  PluginBiChartProps,
} from "./hostReact.js";
const Current = createContext<Surface | null>(null);

export function usePluginShortcuts(handler: (shortcut: PluginWorkbenchShortcut) => void) {
  const surface = useContext(Current);
  const current = useRef(handler);
  current.current = handler;
  useEffect(() => {
    if (!surface) return;
    const listener = (shortcut: PluginWorkbenchShortcut) => current.current(shortcut);
    surface.shortcuts.add(listener);
    return () => { surface.shortcuts.delete(listener); };
  }, [surface]);
}

type Config = Reconciler.HostConfig<SemanticPrimitiveKind, Record<string, unknown>, Surface,
  Item, Item, never, never, never, string, Surface, never, ReturnType<typeof setTimeout>, -1, null>;
let priority = 0;
const noop = () => {};
const config: Config = {
  isPrimaryRenderer: true,
  supportsMutation: true, supportsPersistence: false, supportsHydration: false,
  getRootHostContext: surface => surface,
  getChildHostContext: surface => surface,
  getPublicInstance: item => item.id,
  createInstance: (kind, props, surface) => new Item(surface, kind, props),
  createTextInstance: (text, surface) => new Item(surface, "text", {}, text),
  shouldSetTextContent: () => false,
  appendInitialChild: (parent, child) => { child.parent = parent; parent.children.push(child); },
  finalizeInitialChildren: () => false,
  prepareForCommit: () => null,
  resetAfterCommit: surface => surface.flush(),
  appendChild: insert, appendChildToContainer: insert,
  insertBefore: insert, insertInContainerBefore: insert,
  removeChild: remove, removeChildFromContainer: remove,
  clearContainer: root => { for (const child of [...root.children]) remove(root, child); },
  commitUpdate: (item, _kind, _old, props) => item.update(props),
  commitTextUpdate: (item, _old, text) => {
    item.text = text;
    if (item.root.nodes.has(item.id)) item.root.ops.push({ op: "setText", nodeId: item.id, text });
  },
  hideInstance: item => setHidden(item, true),
  hideTextInstance: item => setHidden(item, true),
  unhideInstance: item => setHidden(item, false),
  unhideTextInstance: item => setHidden(item, false),
  supportsMicrotasks: true,
  scheduleMicrotask: callback => queueMicrotask(callback),
  scheduleTimeout: (fn, ms) => setTimeout(fn, ms), cancelTimeout: id => clearTimeout(id), noTimeout: -1,
  getCurrentUpdatePriority: () => priority, setCurrentUpdatePriority: p => { priority = p; },
  resolveUpdatePriority: () => priority || DefaultEventPriority,
  NotPendingTransition: null,
  HostTransitionContext: createContext(null) as unknown as Config["HostTransitionContext"],
  requestPostPaintCallback: fn => setTimeout(() => fn(Date.now()), 0),
  maySuspendCommit: () => false, preloadInstance: () => true, startSuspendingCommit: noop,
  suspendInstance: noop, waitForCommitToBeReady: () => null, shouldAttemptEagerTransition: () => false,
  resolveEventTimeStamp: () => -1, resolveEventType: () => null, trackSchedulerEvent: noop,
  beforeActiveInstanceBlur: noop, afterActiveInstanceBlur: noop, prepareScopeUpdate: noop,
  getInstanceFromScope: () => null, getInstanceFromNode: () => null,
  preparePortalMount: noop, detachDeletedInstance: noop, resetFormInstance: noop,
};
const renderer = Reconciler({
  ...config,
  maySuspendCommitOnUpdate: () => false,
  maySuspendCommitInSyncRender: () => false,
} as Config);

export function registerHostReactView(views: PluginViews, viewId: string, render: () => ReactNode): Disposable {
  const active = new Map<string, { root: Reconciler.OpaqueRoot; surface: Surface }>();
  function close(id: string) {
    const view = active.get(id);
    if (!view) return;
    active.delete(id);
    view.surface.closed = true;
    renderer.updateContainerSync(null, view.root, null, null);
    renderer.flushSyncWork();
    renderer.flushPassiveEffects();
  }
  const subscription = views.onDidReceiveMessage(viewId, raw => {
    if (!raw || typeof raw !== "object" || Array.isArray(raw) || typeof raw.instanceId !== "string") return;
    const msg = raw as HostDrawnViewMessage;
    const id = msg.instanceId;
    if (msg.kind === "host-ui.close") return close(id);
    if (msg.kind === "host-ui.open") {
      close(id);
      const surface = new Surface(id, update => views.postMessage(viewId, update));
      const report = (error: Error) => console.error(error);
      const root = renderer.createContainer(surface, ConcurrentRoot, null, false, null, id, report, report, report, noop);
      active.set(id, { root, surface });
      renderer.updateContainerSync(createElement(Current.Provider, { value: surface }, createElement(render)), root, null, null);
      renderer.flushSyncWork();
      renderer.flushPassiveEffects();
    } else if (msg.kind === "host-ui.event") {
      const surface = active.get(id)?.surface;
      if (!surface) return;
      renderer.flushSyncFromReconciler(() => surface.dispatch(msg.event));
      // A controlled field can reject an edit without causing a React commit.
      surface.flush();
    }
  });
  return { dispose() {
    subscription.dispose();
    for (const id of active.keys()) close(id);
  } };
}
