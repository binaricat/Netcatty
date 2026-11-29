/* eslint-disable @typescript-eslint/no-explicit-any */
import { Activity, FolderTree, Globe2, History, Maximize2, MessageSquare, Minimize2, NotebookText, Palette, PanelsTopLeft, Play, Save, SplitSquareHorizontal, SplitSquareVertical, X } from 'lucide-react';
import {
  buildSidePanelChromeThemeFromTerminalTheme,
  buildTerminalSidePanelCssVars,
} from '../../infrastructure/theme/terminalAppearanceTokens';
import { injectTerminalLayerChromeSurfaceVars } from '../../infrastructure/theme/terminalAppearanceVars';
import React, { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import * as SelectPrimitive from '@radix-ui/react-select';

import { activeTabStore, useActiveTabId } from '../../application/state/activeTabStore';
import {
  getSidePanelLiveSnapshot,
  subscribeSidePanelLiveSnapshot,
} from '../../application/state/sidePanelLiveStore';
import {
  reorderTerminalSidePanelTab,
  fitTerminalSidePanelTabs,
  TERMINAL_SIDE_PANEL_TAB_DEFAULT_ORDER,
  type TerminalSidePanelTabId,
  useTerminalSidePanelTabOrder,
} from '../../application/state/terminalSidePanelTabs';
import {
  clampTerminalSidePanelHeight,
  clampTerminalSidePanelWidth,
  getTerminalSidePanelAvailableHeight,
  getTerminalSidePanelAvailableWidth,
  getTerminalSidePanelMaxShownTools,
  getTerminalSidePanelMaxHeight,
  getTerminalSidePanelMaxWidth,
  TERMINAL_SIDE_PANEL_MIN_HEIGHT,
  TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT,
} from '../../application/state/terminalSidePanelWidth';
import { terminalLayoutSuppressStore } from '../../application/state/terminalLayoutSuppressStore';
import { AI_PANEL_FORCE_HIDE_SHELL } from '../ai/aiPanelDiagnostics';

import {
  ToolbarCustomizeContextMenu,
  ToolbarOverflowMenu,
} from '../ui/toolbar-item-layout';
import { Tooltip, TooltipContent, TooltipTrigger } from '../ui/tooltip';
import { Popover, PopoverClose, PopoverContent, PopoverTrigger } from '../ui/popover';
import { Select, SelectContent, SelectItem } from '../ui/select';
import type { SidePanelTab } from './TerminalLayerSupport';
import {
  MAX_SIDE_PANEL_PANES,
  canSplitSidePanelPaneAtSize,
  collectSidePanelPanes,
  isPluginSidePanelTool,
  getFocusedSidePanelPane,
  getSidePanelNodeMinimumPixels,
  getSidePanelSplitResizeBounds,
  SIDE_PANEL_SPLIT_DIVIDER_PIXELS,
  SIDE_PANEL_DOCK_POSITIONS,
  type SidePanelDockPosition,
  type SidePanelLayout,
  type SidePanelLayoutNode,
  type SidePanelSplitDirection,
  type SidePanelSplitNode,
} from '../../domain/sidePanelLayout';
import { terminalLayerSidePanelStableCtxEqual } from './terminalLayerViewMemo';
import { PersistentSidePanelPortal, SidePanelMountedContent } from './terminalLayerSidePanelSlots';
import { usePluginTerminalSidebar } from '../../application/state/usePluginTerminalSidebar';
import { PluginTerminalSidebarPageHost } from '../plugins/PluginTerminalSidebar';
import { PluginContributionIcon } from '../plugins/PluginContributionIcon';
import { getPaneMagnificationShortcutLabel } from '../../domain/paneMagnification';
import { isRemoteDesktopProtocol } from '../../domain/remoteDesktop';

const MemoizedSidePanelMountedContent = memo(
  SidePanelMountedContent,
  (prev, next) => (
    prev.paneHosts === next.paneHosts
    && prev.parkingHost === next.parkingHost
    && terminalLayerSidePanelStableCtxEqual(prev.ctx, next.ctx)
  ),
);
MemoizedSidePanelMountedContent.displayName = 'MemoizedSidePanelMountedContent';

type SidePanelContext = Record<string, any>;
const SIDE_PANEL_TAB_DRAG_MIME = 'application/x-netcatty-sidepanel-tab';

type SidePanelTabItem = {
  id: SidePanelTab;
  label: string;
  icon: React.ReactNode;
  onClick: () => void;
};

export function listenForSidePanelPaneFocus(
  target: EventTarget,
  onFocus: () => void,
): () => void {
  target.addEventListener('pointerdown', onFocus);
  target.addEventListener('focusin', onFocus);
  return () => {
    target.removeEventListener('pointerdown', onFocus);
    target.removeEventListener('focusin', onFocus);
  };
}

export function resolveMagnifiedSidePanelHosts<K, T>(
  paneHosts: ReadonlyMap<K, T>,
  magnifiedPane: { tool: K } | null,
  overlayHost: T | null,
): ReadonlyMap<K, T> {
  if (!magnifiedPane || !overlayHost) return paneHosts;
  return new Map(paneHosts).set(magnifiedPane.tool, overlayHost);
}

function SidePanelPaneHost({
  node,
  focused,
  paneCount,
  label,
  onClose,
  onFocus,
  onHostChange,
  closePaneLabel,
  separator,
  mutedColor,
}: {
  node: Extract<SidePanelLayoutNode, { type: 'pane' }>;
  focused: boolean;
  paneCount: number;
  label: string;
  onClose: (paneId: string) => void;
  onFocus: (paneId: string) => void;
  onHostChange: (tool: SidePanelTab, host: HTMLElement | null) => void;
  closePaneLabel: string;
  separator: string;
  mutedColor: string;
}) {
  const hostRef = useRef<HTMLDivElement>(null);

  // Registration happens after commit and only when the actual host changes.
  // This avoids state writes from ref callbacks and provides a parking window
  // for portals while a pane tree is being replaced.
  useLayoutEffect(() => {
    const host = hostRef.current;
    onHostChange(node.tool, host);
    const stopListening = host
      ? listenForSidePanelPaneFocus(host, () => onFocus(node.id))
      : null;
    return () => {
      stopListening?.();
      onHostChange(node.tool, null);
    };
  }, [node.id, node.tool, onFocus, onHostChange]);

  return (
    <div
      className="h-full w-full min-h-0 min-w-0 overflow-hidden flex flex-col relative"
      data-section="terminal-side-panel-pane"
      data-pane-id={node.id}
      data-pane-tool={node.tool}
      data-focused={focused ? 'true' : 'false'}
      onMouseDown={() => onFocus(node.id)}
      onFocusCapture={() => onFocus(node.id)}
    >
      {paneCount > 1 && (
        <div
          className="h-7 px-2 flex items-center gap-2 shrink-0 select-none"
          style={{
            borderBottom: `1px solid ${separator}`,
            boxShadow: focused ? `inset 2px 0 0 ${mutedColor}` : undefined,
          }}
        >
          <span className="text-[11px] font-medium truncate flex-1">{label}</span>
          <button
            type="button"
            className="h-5 w-5 shrink-0 grid place-items-center rounded-sm opacity-70 hover:opacity-100 hover:bg-white/10"
            aria-label={`${closePaneLabel}: ${label}`}
            onMouseDown={(event) => event.stopPropagation()}
            onClick={(event) => {
              event.stopPropagation();
              onClose(node.id);
            }}
          >
            <X size={12} />
          </button>
        </div>
      )}
      <div
        ref={hostRef}
        className="relative flex-1 min-h-0 min-w-0 overflow-hidden [contain:strict]"
        data-section="terminal-side-panel-pane-content"
      />
    </div>
  );
}

function SidePanelSplitView({
  node,
  children,
  onResize,
  separator,
  resizeLabel,
}: {
  node: SidePanelSplitNode;
  children: React.ReactNode[];
  onResize: (splitId: string, sizes: number[]) => void;
  separator: string;
  resizeLabel: string;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const normalizedSizes = useMemo(() => {
    const total = node.sizes.reduce((sum, size) => sum + size, 0) || 1;
    return node.children.map((_, index) => (node.sizes[index] ?? 1) / total);
  }, [node.children, node.sizes]);
  const [previewSizes, setPreviewSizes] = useState<number[] | null>(null);
  const renderedSizes = previewSizes ?? normalizedSizes;

  useLayoutEffect(() => () => {
    resizeCleanupRef.current?.();
  }, []);

  const startResize = useCallback((event: React.MouseEvent, index: number) => {
    event.preventDefault();
    event.stopPropagation();
    const container = containerRef.current;
    if (!container) return;
    const rect = container.getBoundingClientRect();
    const axisLength = (node.direction === 'vertical' ? rect.width : rect.height)
      - Math.max(0, node.children.length - 1) * SIDE_PANEL_SPLIT_DIVIDER_PIXELS;
    if (axisLength <= 0) return;

    resizeCleanupRef.current?.();
    terminalLayoutSuppressStore.begin();
    const startClient = node.direction === 'vertical' ? event.clientX : event.clientY;
    const startSizes = [...normalizedSizes];
    const pairSize = startSizes[index] + startSizes[index + 1];
    const { firstMin, firstMax } = getSidePanelSplitResizeBounds(
      node,
      index,
      pairSize,
      axisLength,
    );
    let frame: number | null = null;
    let pendingClient = startClient;

    let latestSizes = startSizes;
    const updatePreview = () => {
      frame = null;
      const delta = (pendingClient - startClient) / axisLength;
      const first = Math.max(firstMin, Math.min(firstMax, startSizes[index] + delta));
      const next = [...startSizes];
      next[index] = first;
      next[index + 1] = pairSize - first;
      latestSizes = next;
      setPreviewSizes(next);
    };
    const onMouseMove = (moveEvent: MouseEvent) => {
      pendingClient = node.direction === 'vertical' ? moveEvent.clientX : moveEvent.clientY;
      if (frame === null) frame = requestAnimationFrame(updatePreview);
    };
    let cleanedUp = false;
    const cleanup = () => {
      if (cleanedUp) return;
      cleanedUp = true;
      if (frame !== null) cancelAnimationFrame(frame);
      frame = null;
      terminalLayoutSuppressStore.end();
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      window.removeEventListener('blur', finish);
      if (resizeCleanupRef.current === cleanup) resizeCleanupRef.current = null;
    };
    const finish = () => {
      if (frame !== null) {
        cancelAnimationFrame(frame);
        updatePreview();
      }
      onResize(node.id, latestSizes);
      setPreviewSizes(null);
      cleanup();
    };
    const onMouseUp = () => finish();
    resizeCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', onMouseUp);
    window.addEventListener('blur', finish);
  }, [node, normalizedSizes, onResize]);

  return (
    <div
      ref={containerRef}
      className={node.direction === 'vertical'
        ? 'h-full w-full min-h-0 min-w-0 flex flex-row overflow-hidden'
        : 'h-full w-full min-h-0 min-w-0 flex flex-col overflow-hidden'}
      data-section="terminal-side-panel-split"
      data-split-id={node.id}
      data-split-direction={node.direction}
    >
      {children.map((child, index) => (
        <React.Fragment key={node.children[index].id}>
          <div
            className="min-h-0 min-w-0 overflow-hidden relative"
            style={{ flexBasis: 0, flexGrow: renderedSizes[index] }}
          >
            {child}
          </div>
          {index < children.length - 1 && (
            <div
              className={node.direction === 'vertical'
                ? "group relative w-px shrink-0 cursor-ew-resize z-20 after:content-[''] after:absolute after:inset-y-0 after:left-1/2 after:w-2 after:-translate-x-1/2"
                : "group relative h-px shrink-0 cursor-ns-resize z-20 after:content-[''] after:absolute after:inset-x-0 after:top-1/2 after:h-2 after:-translate-y-1/2"}
              data-section="terminal-side-panel-split-resizer"
              role="separator"
              tabIndex={0}
              aria-label={resizeLabel}
              aria-orientation={node.direction === 'vertical' ? 'vertical' : 'horizontal'}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(
                (renderedSizes[index] / (renderedSizes[index] + renderedSizes[index + 1])) * 100,
              )}
              onMouseDown={(event) => startResize(event, index)}
              onKeyDown={(event) => {
                const decrease = node.direction === 'vertical'
                  ? event.key === 'ArrowLeft'
                  : event.key === 'ArrowUp';
                const increase = node.direction === 'vertical'
                  ? event.key === 'ArrowRight'
                  : event.key === 'ArrowDown';
                if (!decrease && !increase) return;
                event.preventDefault();
                const next = [...renderedSizes];
                const pairSize = next[index] + next[index + 1];
                const rect = containerRef.current?.getBoundingClientRect();
                const axisLength = (node.direction === 'vertical'
                  ? (rect?.width ?? 0)
                  : (rect?.height ?? 0))
                  - Math.max(0, node.children.length - 1) * SIDE_PANEL_SPLIT_DIVIDER_PIXELS;
                const { firstMin, firstMax } = getSidePanelSplitResizeBounds(
                  node,
                  index,
                  pairSize,
                  axisLength,
                );
                const first = Math.max(
                  firstMin,
                  Math.min(firstMax, next[index] + (decrease ? -0.04 : 0.04)),
                );
                next[index] = first;
                next[index + 1] = pairSize - first;
                onResize(node.id, next);
              }}
            >
              <div
                className={node.direction === 'vertical'
                  ? 'absolute inset-y-0 left-1/2 w-px -translate-x-1/2 group-hover:w-0.5'
                  : 'absolute inset-x-0 top-1/2 h-px -translate-y-1/2 group-hover:h-0.5'}
                style={{ backgroundColor: separator }}
              />
            </div>
          )}
        </React.Fragment>
      ))}
    </div>
  );
}

export function SidePanelLayoutTree({
  node,
  layout,
  paneCount,
  labels,
  onClose,
  onFocus,
  onHostChange,
  onResize,
  separator,
  accent,
  closePaneLabel,
  resizeLabel,
}: {
  node: SidePanelLayoutNode;
  layout: SidePanelLayout;
  paneCount: number;
  labels: ReadonlyMap<SidePanelTab, string>;
  onClose: (paneId: string) => void;
  onFocus: (paneId: string) => void;
  onHostChange: (tool: SidePanelTab, host: HTMLElement | null) => void;
  onResize: (splitId: string, sizes: number[]) => void;
  separator: string;
  accent: string;
  closePaneLabel: string;
  resizeLabel: string;
}): React.ReactNode {
  if (node.type === 'pane') {
    return (
      <SidePanelPaneHost
        node={node}
        focused={layout.focusedPaneId === node.id}
        paneCount={paneCount}
        label={labels.get(node.tool) ?? node.tool}
        onClose={onClose}
        onFocus={onFocus}
        onHostChange={onHostChange}
        closePaneLabel={closePaneLabel}
        separator={separator}
        mutedColor={accent}
      />
    );
  }

  return (
    <SidePanelSplitView
      node={node}
      onResize={onResize}
      separator={separator}
      resizeLabel={resizeLabel}
    >
      {node.children.map((child) => (
        <SidePanelLayoutTree
          key={child.id}
          node={child}
          layout={layout}
          paneCount={paneCount}
          labels={labels}
          onClose={onClose}
          onFocus={onFocus}
          onHostChange={onHostChange}
          onResize={onResize}
          separator={separator}
          accent={accent}
          closePaneLabel={closePaneLabel}
          resizeLabel={resizeLabel}
        />
      ))}
    </SidePanelSplitView>
  );
}

function SidePanelSplitMenu({
  direction,
  items,
  occupiedTools,
  disabled,
  onSelect,
  t,
  buttonColor,
}: {
  direction: SidePanelSplitDirection;
  items: SidePanelTabItem[];
  occupiedTools: ReadonlySet<SidePanelTab>;
  disabled: boolean;
  onSelect: (tool: SidePanelTab, direction: SidePanelSplitDirection) => void;
  t: (key: string) => string;
  buttonColor: string;
}) {
  const available = items.filter((item) => !occupiedTools.has(item.id));
  const label = direction === 'horizontal'
    ? t('terminal.layer.splitHorizontal')
    : t('terminal.layer.splitVertical');

  return (
    <Popover>
      <Tooltip>
        <TooltipTrigger asChild>
          <PopoverTrigger asChild>
            <button
              type="button"
              disabled={disabled || available.length === 0}
              className="h-7 w-7 rounded-md p-0 grid place-items-center disabled:opacity-35"
              style={{ color: buttonColor }}
              aria-label={label}
            >
              {direction === 'horizontal'
                ? <SplitSquareVertical size={15} />
                : <SplitSquareHorizontal size={15} />}
            </button>
          </PopoverTrigger>
        </TooltipTrigger>
        <TooltipContent side="bottom">{label}</TooltipContent>
      </Tooltip>
      <PopoverContent align="end" side="bottom" className="w-52 p-1">
        <div className="px-2 py-1.5 text-xs text-muted-foreground">
          {t('terminal.layer.openInNewSplit')}
        </div>
        {available.map((item) => (
          <PopoverClose asChild key={item.id}>
            <button
              type="button"
              className="w-full flex items-center gap-2 px-2 py-1.5 text-xs rounded-sm hover:bg-secondary text-left"
              onClick={() => onSelect(item.id, direction)}
            >
              <span className="shrink-0">{item.icon}</span>
              <span className="truncate">{item.label}</span>
            </button>
          </PopoverClose>
        ))}
      </PopoverContent>
    </Popover>
  );
}

function SidePanelDockSelect({
  position,
  onSelect,
  t,
  buttonColor,
}: {
  position: SidePanelDockPosition;
  onSelect: (position: SidePanelDockPosition) => void;
  t: (key: string) => string;
  buttonColor: string;
}) {
  const labels = {
    left: 'terminal.layer.dockLeft',
    right: 'terminal.layer.dockRight',
    bottom: 'terminal.layer.dockBottom',
  };

  return (
    <Select value={position} onValueChange={(value) => onSelect(value as SidePanelDockPosition)}>
      <Tooltip>
        <TooltipTrigger asChild>
          <SelectPrimitive.Trigger
            className="grid h-7 w-7 shrink-0 place-items-center rounded-md bg-transparent p-0 hover:opacity-80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            style={{ color: buttonColor }}
            aria-label={t('terminal.layer.choosePanelPosition')}
          >
            <PanelsTopLeft size={15} />
          </SelectPrimitive.Trigger>
        </TooltipTrigger>
        <TooltipContent side="bottom">{t('terminal.layer.choosePanelPosition')}</TooltipContent>
      </Tooltip>
      <SelectContent align="end" side="bottom" className="min-w-[7rem]" hideScrollButtons>
        {SIDE_PANEL_DOCK_POSITIONS.map((dock) => (
          <SelectItem key={dock} value={dock}>{t(labels[dock])}</SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

export function getTerminalSidePanelShellWidth({
  activeSidePanelTab,
  forceHideAiShell,
  isSidePanelOpenForCurrentTab,
  resizePreviewWidth,
  sidePanelWidth,
}: {
  activeSidePanelTab: SidePanelTab | null;
  forceHideAiShell: boolean;
  isSidePanelOpenForCurrentTab: boolean;
  resizePreviewWidth: number | null;
  sidePanelWidth: number;
}): number {
  if (forceHideAiShell && activeSidePanelTab === 'ai') return 0;
  return isSidePanelOpenForCurrentTab
    ? (resizePreviewWidth ?? sidePanelWidth)
    : 0;
}

function hasMountedSidePanelContent(ctx: SidePanelContext): boolean {
  const {
    mountedAiTabIds,
    browserMountedTabIds = [],
    mountedSftpTabIds,
    notesMountedTabIds,
    scriptsMountedTabIds,
    systemMountedTabIds,
    themeMountedTabIds,
    sidePanelOpenTabs,
  } = ctx;

  const anyHistoryOpen = sidePanelOpenTabs instanceof Map
    && Array.from((sidePanelOpenTabs as Map<string, SidePanelTab>).values()).includes('history');
  const anyNotesOpen = sidePanelOpenTabs instanceof Map
    && Array.from((sidePanelOpenTabs as Map<string, SidePanelTab>).values()).includes('notes');
  const anyPluginOpen = ctx.sidePanelLayouts instanceof Map
    && [...(ctx.sidePanelLayouts as Map<string, SidePanelLayout>).values()]
      .some((layout) => collectSidePanelPanes(layout.root).some((pane) => isPluginSidePanelTool(pane.tool)));

  return !(
    browserMountedTabIds.length === 0
    && mountedSftpTabIds.length === 0
    && mountedAiTabIds.length === 0
    && notesMountedTabIds.length === 0
    && scriptsMountedTabIds.length === 0
    && systemMountedTabIds.length === 0
    && themeMountedTabIds.length === 0
    && !anyHistoryOpen
    && !anyNotesOpen
    && !anyPluginOpen
  );
}

const EMPTY_SIDE_PANEL_LAYOUTS: ReadonlyMap<string, SidePanelLayout> = new Map();

function TerminalLayerSidePanelSectionInner({ ctx }: { ctx: SidePanelContext }) {
  const pluginSidebar = usePluginTerminalSidebar({ layouts: ctx.sidePanelLayouts ?? EMPTY_SIDE_PANEL_LAYOUTS,
    getSession: ctx.getActiveTerminalSessionId ?? (() => null),
    isTerminalTab: (tabId) => (ctx.sessions ?? []).some((session: { id: string }) => session.id === tabId) || !!ctx.workspaceById?.has(tabId),
    select: (tool) => ctx.handleSwitchSidePanelTab?.(tool),
    withdraw: (tabId, paneId, tool) => ctx.handleWithdrawPluginSidebarPane?.(tabId, paneId, tool) });
  if (!hasMountedSidePanelContent(ctx)) {
    // Keep AI scope maintenance alive even with zero mounted tool panels so
    // merge/dissolve handoff still runs when the user closed AI before the
    // workspace topology change.
    const AISidePanelStateRoot = ctx.AISidePanelStateRoot as
      | React.ComponentType<{
        validAIScopeTargetIds: Set<string>;
        workspaces: import('../../types').Workspace[];
        children: React.ReactNode;
      }>
      | undefined;
    if (!AISidePanelStateRoot) return null;
    return (
      <AISidePanelStateRoot
        validAIScopeTargetIds={ctx.validAIScopeTargetIds as Set<string>}
        workspaces={ctx.workspaces as import('../../types').Workspace[]}
      >
        {null}
      </AISidePanelStateRoot>
    );
  }
  return <TerminalLayerSidePanelInner ctx={ctx} pluginSidebar={pluginSidebar} />;
}

/** Skip chrome rebuilds when only live/workspace-focus ticks change. */
export const TerminalLayerSidePanelSection = memo(
  TerminalLayerSidePanelSectionInner,
  (prev, next) => terminalLayerSidePanelStableCtxEqual(prev.ctx, next.ctx),
);
TerminalLayerSidePanelSection.displayName = 'TerminalLayerSidePanelSection';

function TerminalLayerSidePanelInner({ ctx, pluginSidebar }: { ctx: SidePanelContext; pluginSidebar: ReturnType<typeof usePluginTerminalSidebar> }) {
  const activeTabId = useActiveTabId();
  const sidePanelOpenTabs = ctx.sidePanelOpenTabs as Map<string, SidePanelTab>;
  const sidePanelLayouts = ctx.sidePanelLayouts as Map<string, SidePanelLayout>;
  const isSidePanelOpenForCurrentTab = activeTabId ? sidePanelOpenTabs.has(activeTabId) : false;
  const isSidePanelOpenRef = useRef(isSidePanelOpenForCurrentTab);
  isSidePanelOpenRef.current = isSidePanelOpenForCurrentTab;
  const activeSidePanelTab = activeTabId ? sidePanelOpenTabs.get(activeTabId) ?? null : null;
  const activeSidePanelLayout = activeTabId ? sidePanelLayouts.get(activeTabId) ?? null : null;

  const {
    Button: Btn,
    cn,
    followAppTerminalTheme,
    handleCloseSidePanel,
    handleOpenAI,
    handleOpenHistory,
    handleOpenNotes,
    handleSwitchSidePanelTab,
    handleOpenBrowser,
    handleOpenScripts,
    handleOpenSystem,
    handleOpenTheme,
    handleFocusSidePanelPane,
    handleMagnifySidePanelPane,
    handleRestoreMagnifiedPane,
    handleSplitSidePanelPane,
    handleCloseSidePanelPane,
    handleResizeSidePanelSplit,
    handleToggleSftpFromBar,
    resolvedPreviewTheme: ctxResolvedPreviewTheme,
    setSidePanelPosition,
    setSidePanelWidth,
    persistSidePanelWidth,
    setSidePanelHeight,
    persistSidePanelHeight,
    sidePanelPosition,
    sidePanelWidth,
    sidePanelHeight,
    t,
    terminalTheme,
    hotkeyScheme,
    keyBindings,
    magnifiedPane,
  } = ctx;

  // Live theme & focused session metadata when panel is open — stable memo
  // no longer receives focus-driven resolvedPreviewTheme via ctx.
  const subscribeLivePanel = isSidePanelOpenForCurrentTab;
  const liveSnapshot = useSyncExternalStore(
    (listener) => subscribeSidePanelLiveSnapshot(subscribeLivePanel, listener),
    () => getSidePanelLiveSnapshot(subscribeLivePanel),
    () => getSidePanelLiveSnapshot(subscribeLivePanel),
  );
  const resolvedPreviewTheme = followAppTerminalTheme
    ? null
    : (subscribeLivePanel
      ? (liveSnapshot.resolvedPreviewTheme ?? ctxResolvedPreviewTheme)
      : ctxResolvedPreviewTheme);

  const [resizePreviewWidth, setResizePreviewWidth] = useState<number | null>(null);
  const [resizePreviewHeight, setResizePreviewHeight] = useState<number | null>(null);
  const isBottomDock = sidePanelPosition === 'bottom';
  const shellRef = useRef<HTMLDivElement>(null);
  const shellResizeCleanupRef = useRef<(() => void) | null>(null);
  const updateAvailableSurfaceRef = useRef<() => void>(() => {});
  const [availableSurfaceWidth, setAvailableSurfaceWidth] = useState(0);
  const availableSurfaceWidthRef = useRef(availableSurfaceWidth);
  // Full terminal-layer width; unlike `availableSurfaceWidth` this does not
  // subtract the workspace focus sidebar (relevant for the bottom dock).
  const [terminalLayerWidth, setTerminalLayerWidth] = useState(0);
  const [availableSurfaceHeight, setAvailableSurfaceHeight] = useState(0);
  const availableSurfaceHeightRef = useRef(availableSurfaceHeight);
  const [paneHosts, setPaneHosts] = useState<Map<SidePanelTab, HTMLElement>>(new Map());
  const [parkingHost, setParkingHost] = useState<HTMLElement | null>(null);
  const [overlayRoot, setOverlayRoot] = useState<HTMLElement | null>(null);
  const [overlayHost, setOverlayHost] = useState<HTMLElement | null>(null);
  const parkingHostRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    setParkingHost(parkingHostRef.current);
    return () => setParkingHost(null);
  }, []);
  useLayoutEffect(() => () => {
    shellResizeCleanupRef.current?.();
  }, []);
  useLayoutEffect(() => {
    const shell = shellRef.current;
    const terminalLayer = shell?.parentElement;
    if (!terminalLayer) return undefined;
    setOverlayRoot(terminalLayer);

    let observedFocusSidebar: Element | null = null;
    let observedComposeBar: Element | null = null;
    let observedWorkspaceColumn: Element | null = null;
    let deferredWhileSuppressed = false;
    const scheduleAvailableWidthUpdate = () => {
      if (!isSidePanelOpenRef.current) return;
      if (terminalLayoutSuppressStore.getActive()) {
        deferredWhileSuppressed = true;
        return;
      }
      updateAvailableWidth();
    };
    const resizeObserver = typeof ResizeObserver === 'undefined'
      ? null
      : new ResizeObserver(() => scheduleAvailableWidthUpdate());
    const mutationObserver = typeof MutationObserver === 'undefined'
      ? null
      : new MutationObserver(() => scheduleAvailableWidthUpdate());
    const updateAvailableWidth = () => {
      const focusSidebar = terminalLayer.querySelector('[data-section="terminal-workspace-sidebar"]');
      if (resizeObserver && focusSidebar !== observedFocusSidebar) {
        if (observedFocusSidebar) resizeObserver.unobserve(observedFocusSidebar);
        observedFocusSidebar = focusSidebar;
        if (focusSidebar) resizeObserver.observe(focusSidebar);
      }
      // The workspace compose bar is a flex-shrink-0 sibling of the terminal
      // area inside the workspace column; re-discover it on mount/unmount and
      // measure it on its own resize so the dock never starves the terminal.
      const composeBar = terminalLayer.querySelector('[data-section="terminal-compose-bar"]');
      if (resizeObserver && composeBar !== observedComposeBar) {
        if (observedComposeBar) resizeObserver.unobserve(observedComposeBar);
        observedComposeBar = composeBar;
        if (composeBar) resizeObserver.observe(composeBar);
      }
      const workspaceColumn = terminalLayer.querySelector(
        '[data-section="terminal-workspace-column"]',
      );
      // MutationObserver has no unobserve; observe() on a node replaces its
      // previous registration, so only newly seen columns need registering.
      if (mutationObserver && workspaceColumn && workspaceColumn !== observedWorkspaceColumn) {
        observedWorkspaceColumn = workspaceColumn;
        mutationObserver.observe(workspaceColumn, { childList: true });
      }
      const layerWidth = terminalLayer.getBoundingClientRect().width;
      const nextWidth = getTerminalSidePanelAvailableWidth(
        layerWidth,
        focusSidebar?.getBoundingClientRect().width ?? 0,
      );
      setTerminalLayerWidth((current) => current === layerWidth ? current : layerWidth);
      availableSurfaceWidthRef.current = nextWidth;
      setAvailableSurfaceWidth((current) => current === nextWidth ? current : nextWidth);
      // Bottom dock shares the full terminal layer height; only the host-tree
      // sidebar overlaps horizontally. The compose bar is a flex-shrink-0
      // sibling below the terminal area, though, so its height is reserved
      // too — otherwise the MIN_TERMINAL_HEIGHT floor applies to the whole
      // workspace row and a tall compose bar can collapse the terminal.
      const nextHeight = getTerminalSidePanelAvailableHeight(
        terminalLayer.getBoundingClientRect().height,
        composeBar?.getBoundingClientRect().height ?? 0,
      );
      availableSurfaceHeightRef.current = nextHeight;
      setAvailableSurfaceHeight((current) => current === nextHeight ? current : nextHeight);
    };
    updateAvailableSurfaceRef.current = updateAvailableWidth;

    resizeObserver?.observe(terminalLayer);
    mutationObserver?.observe(terminalLayer, { childList: true });
    // The focus sidebar is nested inside the workspace row wrapper, so a
    // focus-mode toggle mutates the wrapper rather than the terminal layer
    // (whose own dimensions stay unchanged). Watch the wrapper as well so the
    // nested sidebar is discovered and observed when it mounts/unmounts.
    const workspaceRow = terminalLayer.querySelector(
      '[data-section="terminal-workspace-row"]',
    );
    if (workspaceRow) mutationObserver?.observe(workspaceRow, { childList: true });
    const unsubscribeSuppress = terminalLayoutSuppressStore.subscribe(() => {
      if (deferredWhileSuppressed && !terminalLayoutSuppressStore.getActive()) {
        deferredWhileSuppressed = false;
        if (!isSidePanelOpenRef.current) return;
        updateAvailableWidth();
      }
    });
    return () => {
      unsubscribeSuppress();
      resizeObserver?.disconnect();
      mutationObserver?.disconnect();
      observedFocusSidebar = null;
      observedComposeBar = null;
      observedWorkspaceColumn = null;
      updateAvailableSurfaceRef.current = () => {};
      setOverlayRoot(null);
    };
  }, []);
  // The compose bar mounts inside the terminal pane, below the observed
  // workspace column. Remeasure when it opens/closes, when the side panel opens,
  // or when the active tab changes while open; the ResizeObserver above then
  // follows subsequent compose-bar height drags.
  useLayoutEffect(() => {
    if (!isSidePanelOpenForCurrentTab) return undefined;
    updateAvailableSurfaceRef.current();
    // The compose bar is rendered by a sibling subtree. Its mount can land
    // after this layout effect, so measure again once that commit has painted.
    const frame = requestAnimationFrame(() => {
      if (!isSidePanelOpenRef.current) return;
      updateAvailableSurfaceRef.current();
    });
    return () => cancelAnimationFrame(frame);
  }, [activeTabId, ctx.isComposeBarOpen, isSidePanelOpenForCurrentTab]);
  const handlePaneHostChange = useCallback((tool: SidePanelTab, host: HTMLElement | null) => {
    setPaneHosts((current) => {
      if (host && current.get(tool) === host) return current;
      if (!host && !current.has(tool)) return current;
      const next = new Map(current);
      if (host) next.set(tool, host);
      else next.delete(tool);
      return next;
    });
  }, []);
  const {
    sidePanelTabOrder,
    setSidePanelTabOrder,
    layout: sidePanelTabLayout,
    setPlacement: setSidePanelTabPlacement,
    move: moveSidePanelTab,
    resetLayout: resetSidePanelTabLayout,
    partition: partitionSidePanelTabs,
  } = useTerminalSidePanelTabOrder(pluginSidebar.pages.map((page) => page.tool));
  const availableSidePanelTabs = useMemo(() => [
    ...TERMINAL_SIDE_PANEL_TAB_DEFAULT_ORDER, ...pluginSidebar.pages.map((page) => page.tool),
  ], [pluginSidebar.pages]);
  const availableSidePanelTabSet = useMemo(() => new Set<SidePanelTab>(availableSidePanelTabs), [availableSidePanelTabs]);
  const resolvedSidePanelTerminalTheme = useMemo(() => (
    followAppTerminalTheme
      ? terminalTheme
      : (resolvedPreviewTheme ?? terminalTheme)
  ), [followAppTerminalTheme, resolvedPreviewTheme, terminalTheme]);
  const sidePanelTheme = useMemo(
    () => buildSidePanelChromeThemeFromTerminalTheme(resolvedSidePanelTerminalTheme),
    [resolvedSidePanelTerminalTheme],
  );
  const sidePanelCssVars = useMemo(
    () => buildTerminalSidePanelCssVars(resolvedSidePanelTerminalTheme),
    [resolvedSidePanelTerminalTheme],
  );

  useLayoutEffect(() => {
    if (!isSidePanelOpenForCurrentTab) return;
    const chromeTheme = followAppTerminalTheme
      ? terminalTheme
      : (resolvedPreviewTheme ?? terminalTheme);
    injectTerminalLayerChromeSurfaceVars(chromeTheme);
  }, [
    followAppTerminalTheme,
    isSidePanelOpenForCurrentTab,
    resolvedPreviewTheme,
    terminalTheme,
  ]);

  const [dragOverSidePanelTab, setDragOverSidePanelTab] = useState<{
    tab: TerminalSidePanelTabId;
    placement: 'before' | 'after';
  } | null>(null);
  const draggedSidePanelTabRef = useRef<TerminalSidePanelTabId | null>(null);
  const activePaneCount = activeSidePanelLayout
    ? collectSidePanelPanes(activeSidePanelLayout.root).length
    : 0;
  const isAiShellForceHidden = AI_PANEL_FORCE_HIDE_SHELL
    && activeSidePanelTab === 'ai'
    && activePaneCount <= 1;
  const requestedShellWidth = getTerminalSidePanelShellWidth({
    activeSidePanelTab,
    forceHideAiShell: AI_PANEL_FORCE_HIDE_SHELL && activePaneCount <= 1,
    isSidePanelOpenForCurrentTab,
    resizePreviewWidth,
    sidePanelWidth,
  });
  // Bottom dock reuses the same open/hidden gating with the height axis.
  const requestedShellHeight = getTerminalSidePanelShellWidth({
    activeSidePanelTab,
    forceHideAiShell: AI_PANEL_FORCE_HIDE_SHELL && activePaneCount <= 1,
    isSidePanelOpenForCurrentTab,
    resizePreviewWidth: resizePreviewHeight,
    sidePanelWidth: sidePanelHeight,
  });
  const sidePanelContentMinimumWidth = activeSidePanelLayout
    ? getSidePanelNodeMinimumPixels(activeSidePanelLayout.root, 'vertical')
    : 0;
  const sidePanelContentMinimumHeight = activeSidePanelLayout
    ? getSidePanelNodeMinimumPixels(activeSidePanelLayout.root, 'horizontal')
      // The shared toolbar sits above the pane tree and consumes shell height.
      + TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT
    : 0;
  const shellWidth = requestedShellWidth > 0
    ? clampTerminalSidePanelWidth(
      requestedShellWidth,
      availableSurfaceWidth,
      sidePanelContentMinimumWidth,
    )
    : 0;
  const shellHeight = requestedShellHeight > 0
    ? clampTerminalSidePanelHeight(
      requestedShellHeight,
      availableSurfaceHeight,
      sidePanelContentMinimumHeight,
    )
    : 0;
  const shellSize = isBottomDock ? shellHeight : shellWidth;

  const handleSidePanelResizeStart = useCallback((event: React.MouseEvent) => {
    if (!isSidePanelOpenForCurrentTab) return;
    event.preventDefault();
    shellResizeCleanupRef.current?.();
    terminalLayoutSuppressStore.begin();
    if (sidePanelPosition === 'bottom') {
      const startY = event.clientY;
      const startHeight = shellRef.current?.getBoundingClientRect().height ?? shellHeight;
      let lastHeight = startHeight;
      let rafId: number | null = null;

      // Dragging the top edge upward grows the bottom-docked panel.
      const onMouseMove = (moveEvent: MouseEvent) => {
        lastHeight = clampTerminalSidePanelHeight(
          startHeight + (startY - moveEvent.clientY),
          availableSurfaceHeightRef.current,
          sidePanelContentMinimumHeight,
        );
        if (rafId !== null) return;
        rafId = requestAnimationFrame(() => {
          rafId = null;
          setResizePreviewHeight(lastHeight);
        });
      };
      let cleanedUp = false;
      const cleanup = () => {
        if (cleanedUp) return;
        cleanedUp = true;
        if (rafId !== null) cancelAnimationFrame(rafId);
        rafId = null;
        terminalLayoutSuppressStore.end();
        window.removeEventListener('mousemove', onMouseMove);
        window.removeEventListener('mouseup', finish);
        window.removeEventListener('blur', finish);
        if (shellResizeCleanupRef.current === cleanup) shellResizeCleanupRef.current = null;
      };
      const finish = () => {
        // A narrow viewport may temporarily force the shell below its saved
        // height. A click or blur must not overwrite that preference.
        if (lastHeight !== startHeight && lastHeight >= TERMINAL_SIDE_PANEL_MIN_HEIGHT) {
          setSidePanelHeight(lastHeight);
          persistSidePanelHeight(lastHeight);
        }
        setResizePreviewHeight(null);
        cleanup();
      };
      shellResizeCleanupRef.current = cleanup;
      window.addEventListener('mousemove', onMouseMove);
      window.addEventListener('mouseup', finish);
      window.addEventListener('blur', finish);
      return;
    }
    const startX = event.clientX;
    const startWidth = shellRef.current?.getBoundingClientRect().width ?? shellWidth;
    let lastWidth = startWidth;
    let rafId: number | null = null;

    const onMouseMove = (moveEvent: MouseEvent) => {
      const delta = moveEvent.clientX - startX;
      lastWidth = clampTerminalSidePanelWidth(
        startWidth + (sidePanelPosition === 'left' ? delta : -delta),
        availableSurfaceWidthRef.current,
        sidePanelContentMinimumWidth,
      );
      if (rafId !== null) return;
      rafId = requestAnimationFrame(() => {
        rafId = null;
        setResizePreviewWidth(lastWidth);
      });
    };
    let cleanedUp = false;
    const cleanup = () => {
      if (cleanedUp) return;
      cleanedUp = true;
      if (rafId !== null) cancelAnimationFrame(rafId);
      rafId = null;
      terminalLayoutSuppressStore.end();
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', finish);
      window.removeEventListener('blur', finish);
      if (shellResizeCleanupRef.current === cleanup) shellResizeCleanupRef.current = null;
    };
    const finish = () => {
      setSidePanelWidth(lastWidth);
      persistSidePanelWidth(lastWidth);
      setResizePreviewWidth(null);
      cleanup();
    };
    shellResizeCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', finish);
    window.addEventListener('blur', finish);
  }, [
    isSidePanelOpenForCurrentTab,
    persistSidePanelHeight,
    persistSidePanelWidth,
    setSidePanelHeight,
    setSidePanelWidth,
    sidePanelContentMinimumHeight,
    sidePanelContentMinimumWidth,
    sidePanelPosition,
    shellHeight,
    shellWidth,
  ]);

  const handleSidePanelTabDragStart = useCallback((event: React.DragEvent, tab: TerminalSidePanelTabId) => {
    draggedSidePanelTabRef.current = tab;
    setDragOverSidePanelTab(null);
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData(SIDE_PANEL_TAB_DRAG_MIME, tab);
    event.dataTransfer.setData('text/plain', tab);
  }, []);

  const handleSidePanelTabDrop = useCallback((event: React.DragEvent, targetTab: TerminalSidePanelTabId) => {
    if (!Array.from(event.dataTransfer.types).includes(SIDE_PANEL_TAB_DRAG_MIME)) return;
    event.preventDefault();
    const transferredTab = event.dataTransfer.getData(SIDE_PANEL_TAB_DRAG_MIME) as TerminalSidePanelTabId;
    const draggedTab = draggedSidePanelTabRef.current ?? transferredTab;
    draggedSidePanelTabRef.current = null;
    setDragOverSidePanelTab(null);
    if (!availableSidePanelTabSet.has(draggedTab)) return;

    const nextOrder = reorderTerminalSidePanelTab(
      sidePanelTabOrder,
      draggedTab,
      targetTab,
      dragOverSidePanelTab?.tab === targetTab ? dragOverSidePanelTab.placement : 'before',
    );
    if (nextOrder !== sidePanelTabOrder) {
      setSidePanelTabOrder(nextOrder);
    }
  }, [availableSidePanelTabSet, dragOverSidePanelTab, setSidePanelTabOrder, sidePanelTabOrder]);

  const handleSidePanelTabDragOver = useCallback((event: React.DragEvent, targetTab: TerminalSidePanelTabId) => {
    if (!Array.from(event.dataTransfer.types).includes(SIDE_PANEL_TAB_DRAG_MIME)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'move';
    const rect = event.currentTarget.getBoundingClientRect();
    const placement = event.clientX > rect.left + (rect.width / 2) ? 'after' : 'before';
    setDragOverSidePanelTab((current) => {
      if (current?.tab === targetTab && current.placement === placement) return current;
      return { tab: targetTab, placement };
    });
  }, []);

  const handleSidePanelTabDragLeave = useCallback((event: React.DragEvent, targetTab: TerminalSidePanelTabId) => {
    if (dragOverSidePanelTab?.tab !== targetTab) return;
    const nextTarget = event.relatedTarget as Node | null;
    if (nextTarget && event.currentTarget.contains(nextTarget)) return;
    setDragOverSidePanelTab(null);
  }, [dragOverSidePanelTab]);

  const focusedSession = useMemo(() => {
    const sessionsList = (ctx.sessions ?? []) as Array<{ id: string; protocol?: string; remoteDesktopCompanion?: boolean }>;
    const targetId = liveSnapshot.focusedSessionId ?? activeTabId;
    return sessionsList.find((session) => session.id === targetId) ?? null;
  }, [activeTabId, ctx.sessions, liveSnapshot.focusedSessionId]);
  const isFocusedRemoteDesktop = isRemoteDesktopProtocol(focusedSession?.protocol);
  const canUseSftpOnRemoteDesktop = Boolean(focusedSession?.remoteDesktopCompanion);

  const sidePanelTabItems = useMemo<SidePanelTabItem[]>(() => {
    const allItems: SidePanelTabItem[] = [
      { id: 'sftp' as const, label: t('terminal.layer.sftp'), icon: <FolderTree size={15} />, onClick: handleToggleSftpFromBar },
      { id: 'browser' as const, label: t('terminal.browser.title'), icon: <Globe2 size={15} />, onClick: handleOpenBrowser },
      { id: 'scripts' as const, label: t('terminal.layer.scripts'), icon: <Play size={15} />, onClick: handleOpenScripts },
      { id: 'history' as const, label: t('terminal.layer.history'), icon: <History size={15} />, onClick: handleOpenHistory },
      { id: 'theme' as const, label: t('terminal.layer.theme'), icon: <Palette size={15} />, onClick: handleOpenTheme },
      { id: 'system' as const, label: t('terminal.layer.system'), icon: <Activity size={15} />, onClick: handleOpenSystem },
      { id: 'notes' as const, label: t('terminal.layer.notes'), icon: <NotebookText size={15} />, onClick: handleOpenNotes },
      { id: 'ai' as const, label: t('terminal.layer.aiChat'), icon: <MessageSquare size={15} />, onClick: handleOpenAI },
      ...pluginSidebar.pages.map((page) => ({ id: page.tool, label: `${page.title} · ${page.pluginName}`,
        icon: <PluginContributionIcon pluginId={page.pluginId} icon={page.icon} size={15} />,
        onClick: () => handleSwitchSidePanelTab?.(page.tool) })),
    ];
    if (!isFocusedRemoteDesktop) return allItems;
    // Exclude terminal-only side panels on VNC/RDP tabs; keep AI, Notes, and SSH companion SFTP.
    return allItems.filter((item) => item.id === 'ai' || item.id === 'notes' || (canUseSftpOnRemoteDesktop && item.id === 'sftp'));
  }, [
    canUseSftpOnRemoteDesktop,
    handleOpenAI,
    handleOpenHistory,
    handleOpenNotes,
    handleOpenBrowser,
    handleOpenScripts,
    handleOpenSystem,
    handleOpenTheme,
    handleToggleSftpFromBar,
    isFocusedRemoteDesktop,
    t,
    handleSwitchSidePanelTab,
    pluginSidebar.pages,
  ]);
  const sidePanelTabItemById = useMemo(
    () => new Map(sidePanelTabItems.map((item) => [item.id, item])),
    [sidePanelTabItems],
  );
  const sidePanelToolLabels = useMemo(
    () => new Map(sidePanelTabItems.map((item) => [item.id, item.label])),
    [sidePanelTabItems],
  );
  const occupiedSidePanelTools = useMemo(
    () => new Set(activeSidePanelLayout
      ? collectSidePanelPanes(activeSidePanelLayout.root).map((pane) => pane.tool)
      : []),
    [activeSidePanelLayout],
  );
  const focusedPane = activeSidePanelLayout
    ? getFocusedSidePanelPane(activeSidePanelLayout)
    : null;
  const focusedPaneHost = focusedPane ? paneHosts.get(focusedPane.tool) ?? null : null;
  const activeSidePanelPanes = useMemo(
    () => activeSidePanelLayout ? collectSidePanelPanes(activeSidePanelLayout.root) : [],
    [activeSidePanelLayout],
  );
  const activeMagnifiedPane = !!activeTabId && magnifiedPane?.tabId === activeTabId
    ? magnifiedPane
    : null;
  const magnifiedSidePane = activeMagnifiedPane?.target.kind === 'side-panel'
    ? activeSidePanelPanes.find((pane) => pane.id === activeMagnifiedPane.target.paneId) ?? null
    : null;
  const sidePaneMagAnimRef = useRef<{
    tabId: string | null;
    paneId: string | null;
    animate: boolean;
  }>({
    tabId: activeTabId ?? null,
    paneId: magnifiedSidePane?.id ?? null,
    animate: false,
  });
  if (
    sidePaneMagAnimRef.current.tabId !== (activeTabId ?? null)
    || sidePaneMagAnimRef.current.paneId !== (magnifiedSidePane?.id ?? null)
  ) {
    const sameTab = sidePaneMagAnimRef.current.tabId === (activeTabId ?? null);
    const entering = !!magnifiedSidePane && sidePaneMagAnimRef.current.paneId !== magnifiedSidePane.id;
    sidePaneMagAnimRef.current = {
      tabId: activeTabId ?? null,
      paneId: magnifiedSidePane?.id ?? null,
      animate: sameTab && entering,
    };
  }
  const animateMagnifiedSidePane = sidePaneMagAnimRef.current.animate;
  const paneMagnificationShortcutLabel = getPaneMagnificationShortcutLabel(keyBindings, hotkeyScheme);
  const [showMagnificationHint, setShowMagnificationHint] = useState(false);
  useEffect(() => {
    if (!magnifiedSidePane || !sidePaneMagAnimRef.current.animate) {
      setShowMagnificationHint(false);
      return undefined;
    }
    setShowMagnificationHint(true);
    const timerId = window.setTimeout(() => setShowMagnificationHint(false), 1800);
    return () => window.clearTimeout(timerId);
  }, [magnifiedSidePane]);
  const panePortalHosts = useMemo(() => {
    return resolveMagnifiedSidePanelHosts(paneHosts, magnifiedSidePane, overlayHost);
  }, [magnifiedSidePane, overlayHost, paneHosts]);
  const [focusedPaneSplitAvailability, setFocusedPaneSplitAvailability] = useState({
    horizontal: false,
    vertical: false,
  });
  useLayoutEffect(() => {
    const pane = focusedPaneHost?.closest<HTMLElement>('[data-section="terminal-side-panel-pane"]');
    if (!pane) {
      setFocusedPaneSplitAvailability((current) => (
        !current.horizontal && !current.vertical
          ? current
          : { horizontal: false, vertical: false }
      ));
      return undefined;
    }
    const update = () => {
      const rect = pane.getBoundingClientRect();
      const next = {
        horizontal: canSplitSidePanelPaneAtSize(rect.height),
        vertical: canSplitSidePanelPaneAtSize(rect.width),
      };
      setFocusedPaneSplitAvailability((current) => (
        current.horizontal === next.horizontal && current.vertical === next.vertical
          ? current
          : next
      ));
    };
    update();
    if (typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(update);
    observer.observe(pane);
    return () => observer.disconnect();
  }, [focusedPaneHost]);

  const handleSplitSidePanelSelect = useCallback((
    tool: SidePanelTab,
    direction: SidePanelSplitDirection,
  ) => {
    const pane = focusedPaneHost?.closest<HTMLElement>('[data-section="terminal-side-panel-pane"]');
    if (!pane) return;
    const rect = pane.getBoundingClientRect();
    const availableAxisLength = direction === 'vertical' ? rect.width : rect.height;
    handleSplitSidePanelPane(tool, direction, availableAxisLength);
  }, [focusedPaneHost, handleSplitSidePanelPane]);

  const { shown: configuredShownSidePanelTabs, collapsed: configuredCollapsedSidePanelTabs } = useMemo(() => {
    const partition = partitionSidePanelTabs(availableSidePanelTabs);
    const parts = {
      shown: partition.shown as SidePanelTab[],
      collapsed: partition.collapsed as SidePanelTab[],
      hidden: partition.hidden as SidePanelTab[],
    };
    // If an external path opens a hidden tab, still show its chip while active.
    if (
      activeSidePanelTab &&
      !parts.shown.includes(activeSidePanelTab) &&
      !parts.collapsed.includes(activeSidePanelTab)
    ) {
      return {
        shown: [...parts.shown, activeSidePanelTab],
        collapsed: parts.collapsed,
        hidden: parts.hidden.filter((id) => id !== activeSidePanelTab),
      };
    }
    return parts;
  }, [activeSidePanelTab, availableSidePanelTabs, partitionSidePanelTabs]);
  // Bottom dock spans the full layer width (below the workspace focus
  // sidebar row), so measure tab overflow against the terminal layer itself.
  const sidePanelTabFitWidth = isBottomDock ? terminalLayerWidth : shellWidth;
  const { shown: shownSidePanelTabs, collapsed: collapsedSidePanelTabs } = useMemo(
    () => fitTerminalSidePanelTabs({
      shown: configuredShownSidePanelTabs,
      collapsed: configuredCollapsedSidePanelTabs,
      active: activeSidePanelTab,
      maxShown: getTerminalSidePanelMaxShownTools(sidePanelTabFitWidth),
    }),
    [
      activeSidePanelTab,
      configuredCollapsedSidePanelTabs,
      configuredShownSidePanelTabs,
      sidePanelTabFitWidth,
    ],
  );

  const sidePanelCustomizeItems = useMemo(
    () =>
      sidePanelTabOrder.filter((tabId) => availableSidePanelTabSet.has(tabId)).map((tabId) => {
        const item = sidePanelTabItemById.get(tabId);
        return {
          id: tabId,
          label: item?.label ?? tabId,
          icon: item?.icon,
        };
      }),
    [availableSidePanelTabSet, sidePanelTabItemById, sidePanelTabOrder],
  );

  return (
    <>
    <div
      ref={shellRef}
      inert={activeMagnifiedPane ? true : undefined}
      style={{
        ...(isBottomDock
          ? {
            height: shellSize,
            maxHeight: getTerminalSidePanelMaxHeight(availableSurfaceHeight),
          }
          : {
            width: shellSize,
            maxWidth: getTerminalSidePanelMaxWidth(availableSurfaceWidth),
          }),
        contain: 'layout paint style',
      }}
      className={cn(
        'flex-shrink-0 relative z-20',
        isBottomDock ? 'w-full' : 'h-full',
        shellSize === 0 && 'overflow-hidden',
        // Bottom dock: the section is the first child of the outer flex-col
        // (stable tree position across dock changes); order-last keeps it
        // visually below the workspace row. Side dock: order-last moves it to
        // the right edge when docked right.
        (sidePanelPosition === 'right' || isBottomDock) && 'order-last',
      )}
      data-section="terminal-side-panel-shell"
      data-side-panel-position={sidePanelPosition}
    >
      {isSidePanelOpenForCurrentTab && !isAiShellForceHidden && (
        <div
          className={cn(
            'absolute z-30',
            isBottomDock
              ? 'left-0 w-full h-2 cursor-ns-resize top-[-3px]'
              : cn(
                'top-0 h-full w-2 cursor-ew-resize',
                sidePanelPosition === 'left' ? 'right-[-3px]' : 'left-[-3px]',
              ),
          )}
          data-section="terminal-side-panel-resizer"
          onMouseDown={handleSidePanelResizeStart}
        />
      )}
      <div
        className={cn(
          'h-full flex flex-col overflow-hidden',
          !isSidePanelOpenForCurrentTab && 'pointer-events-none',
        )}
        data-section={isSidePanelOpenForCurrentTab ? 'terminal-side-panel' : undefined}
        data-open={isSidePanelOpenForCurrentTab ? 'true' : 'false'}
        data-side-panel-tab={isSidePanelOpenForCurrentTab ? (activeSidePanelTab ?? undefined) : undefined}
        style={{
          ...sidePanelCssVars,
          // Keep native form controls (AI/Codex composer textarea) in sync when a
          // light terminal theme remaps --background under dark app chrome.
          colorScheme: resolvedSidePanelTerminalTheme.type,
          backgroundColor: sidePanelTheme.termBg,
          color: sidePanelTheme.termFg,
          ...(isSidePanelOpenForCurrentTab && sidePanelPosition === 'left'
            ? { borderRight: `1px solid ${sidePanelTheme.separator}` }
            : {}),
          ...(isSidePanelOpenForCurrentTab && sidePanelPosition === 'right'
            ? { borderLeft: `1px solid ${sidePanelTheme.separator}` }
            : {}),
          ...(isSidePanelOpenForCurrentTab && isBottomDock
            ? { borderTop: `1px solid ${sidePanelTheme.separator}` }
            : {}),
        }}
      >
        {isSidePanelOpenForCurrentTab && !isAiShellForceHidden && (
          <ToolbarCustomizeContextMenu
            items={sidePanelCustomizeItems}
            placementOf={(id) => sidePanelTabLayout.placement[id] ?? 'show'}
            onSetPlacement={(id, placement) => {
              const next = setSidePanelTabPlacement(
                id,
                placement,
                availableSidePanelTabs,
              );
              // Only close when hide actually stuck (not reverted by requireReachable).
              if (activeSidePanelTab === id && (next.placement[id] ?? 'show') === 'hide') {
                handleCloseSidePanel?.();
              }
            }}
            onMove={(id, direction) =>
              moveSidePanelTab(id, direction, availableSidePanelTabs)
            }
            onReset={resetSidePanelTabLayout}
            t={t}
            className="flex h-9 items-center px-1.5 py-1 flex-shrink-0 gap-1 w-full"
            dataSection="terminal-side-panel-tabs"
            style={{
              backgroundColor: sidePanelTheme.termBg,
              borderBottom: `1px solid ${sidePanelTheme.separator}`,
            }}
          >
              {shownSidePanelTabs.map((tabId) => {
                const item = sidePanelTabItemById.get(tabId as TerminalSidePanelTabId);
                if (!item) return null;
                const isActive = activeSidePanelTab === item.id;
                const showDropIndicator = dragOverSidePanelTab?.tab === item.id
                  && draggedSidePanelTabRef.current !== null
                  && draggedSidePanelTabRef.current !== item.id;
                return (
                  <Tooltip key={item.id}>
                    <TooltipTrigger asChild>
                      <Btn
                        variant="ghost"
                        size="icon"
                        draggable
                        aria-label={item.label}
                        data-tab-id={item.id}
                        data-tab-type="sidepanel"
                        data-state={isActive ? 'active' : 'inactive'}
                        className="netcatty-tab relative h-7 w-7 rounded-md p-0 hover:bg-transparent"
                        style={{
                          backgroundColor: isActive
                            ? `color-mix(in srgb, ${sidePanelTheme.accent} 24%, transparent)`
                            : 'transparent',
                          color: isActive
                            ? sidePanelTheme.termFg
                            : sidePanelTheme.mutedFg,
                        }}
                        onClick={item.onClick}
                        onDragStart={(event: React.DragEvent) => handleSidePanelTabDragStart(event, item.id)}
                        onDragOver={(event: React.DragEvent) => handleSidePanelTabDragOver(event, item.id)}
                        onDragLeave={(event: React.DragEvent) => handleSidePanelTabDragLeave(event, item.id)}
                        onDrop={(event: React.DragEvent) => handleSidePanelTabDrop(event, item.id)}
                        onDragEnd={() => {
                          draggedSidePanelTabRef.current = null;
                          setDragOverSidePanelTab(null);
                        }}
                      >
                        {showDropIndicator && (
                          <span
                            aria-hidden="true"
                            className={cn(
                              'pointer-events-none absolute top-1 bottom-1 w-0.5 rounded-none',
                              dragOverSidePanelTab?.placement === 'after' ? 'right-0' : 'left-0',
                            )}
                            style={{ backgroundColor: sidePanelTheme.accent }}
                          />
                        )}
                        {item.icon}
                      </Btn>
                    </TooltipTrigger>
                    {/* bottom: left-docked panel tooltips must not cover macOS traffic lights (#2095) */}
                    <TooltipContent side="bottom">{item.label}</TooltipContent>
                  </Tooltip>
                );
              })}
              <ToolbarOverflowMenu
                hasItems={collapsedSidePanelTabs.length > 0}
                label={t('common.more')}
                orientation="horizontal"
                buttonClassName="h-7 w-7 rounded-md p-0 hover:bg-transparent"
                contentClassName="min-w-[10rem] p-1"
              >
                <div className="flex flex-col min-w-[10rem]">
                  {collapsedSidePanelTabs.map((tabId) => {
                    const item = sidePanelTabItemById.get(tabId as TerminalSidePanelTabId);
                    if (!item) return null;
                    const isActive = activeSidePanelTab === item.id;
                    // Leaf click is closed by ToolbarOverflowMenu onClick capture.
                    return (
                      <button
                        key={item.id}
                        type="button"
                        className={cn(
                          'w-full flex items-center gap-2 px-2 py-1.5 text-xs rounded-sm hover:bg-secondary transition-colors text-left',
                          isActive && 'bg-secondary font-medium',
                        )}
                        onClick={item.onClick}
                      >
                        <span className="shrink-0">{item.icon}</span>
                        <span className="truncate">{item.label}</span>
                      </button>
                    );
                  })}
                </div>
              </ToolbarOverflowMenu>
              <div className="flex-1" />
              {focusedPane && (
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Btn
                      variant="ghost"
                      size="icon"
                      className="h-7 w-7 rounded-md p-0 hover:bg-transparent"
                      style={{ color: sidePanelTheme.mutedFg }}
                      aria-label={t('terminal.paneMagnification.magnify')}
                      onClick={() => handleMagnifySidePanelPane(focusedPane.id)}
                    >
                      <Maximize2 size={15} />
                    </Btn>
                  </TooltipTrigger>
                  <TooltipContent side="bottom">
                    {t('terminal.paneMagnification.magnify')}
                  </TooltipContent>
                </Tooltip>
              )}
              <SidePanelSplitMenu
                direction="horizontal"
                items={sidePanelTabItems}
                occupiedTools={occupiedSidePanelTools}
                disabled={
                  !activeSidePanelLayout
                  || activePaneCount >= MAX_SIDE_PANEL_PANES
                  || !focusedPaneSplitAvailability.horizontal
                }
                onSelect={handleSplitSidePanelSelect}
                t={t}
                buttonColor={sidePanelTheme.mutedFg}
              />
              <SidePanelSplitMenu
                direction="vertical"
                items={sidePanelTabItems}
                occupiedTools={occupiedSidePanelTools}
                disabled={
                  !activeSidePanelLayout
                  || activePaneCount >= MAX_SIDE_PANEL_PANES
                  || !focusedPaneSplitAvailability.vertical
                }
                onSelect={handleSplitSidePanelSelect}
                t={t}
                buttonColor={sidePanelTheme.mutedFg}
              />
              <Tooltip>
                <TooltipTrigger asChild>
                  <Btn
                    variant="ghost"
                    size="icon"
                    className="h-7 w-7 rounded-md p-0 hover:bg-transparent"
                    style={{ color: sidePanelTheme.mutedFg }}
                    disabled={!activeSidePanelLayout || !ctx.onSaveWorkspaceLayoutAsDefault}
                    aria-label={t('terminal.layer.saveLayoutAsDefault')}
                    onClick={() => {
                      if (activeSidePanelLayout) {
                        ctx.onSaveWorkspaceLayoutAsDefault?.(activeSidePanelLayout);
                      }
                    }}
                  >
                    <Save size={15} />
                  </Btn>
                </TooltipTrigger>
                <TooltipContent side="bottom">
                  {t('terminal.layer.saveLayoutAsDefault')}
                </TooltipContent>
              </Tooltip>
              <SidePanelDockSelect
                position={sidePanelPosition}
                onSelect={setSidePanelPosition}
                t={t}
                buttonColor={sidePanelTheme.mutedFg}
              />
              <Tooltip>
                <TooltipTrigger asChild>
                  <Btn
                    variant="ghost"
                    size="icon"
                    className="h-7 w-7 shrink-0 rounded-md p-0 hover:bg-transparent"
                    style={{ color: sidePanelTheme.mutedFg }}
                    onClick={handleCloseSidePanel}
                  >
                    <X size={15} />
                  </Btn>
                </TooltipTrigger>
                <TooltipContent side="bottom">{t('terminal.layer.closePanel')}</TooltipContent>
              </Tooltip>
          </ToolbarCustomizeContextMenu>
        )}
        <div className="flex-1 min-h-0 min-w-0 relative overflow-hidden" data-section="terminal-side-panel-content">
          {isSidePanelOpenForCurrentTab && activeSidePanelLayout && (
            <SidePanelLayoutTree
              node={activeSidePanelLayout.root}
              layout={activeSidePanelLayout}
              paneCount={activePaneCount}
              labels={sidePanelToolLabels}
              onClose={handleCloseSidePanelPane}
              onFocus={handleFocusSidePanelPane}
              onHostChange={handlePaneHostChange}
              onResize={handleResizeSidePanelSplit}
              separator={sidePanelTheme.separator}
              accent={sidePanelTheme.accent}
              closePaneLabel={t('terminal.layer.closePane')}
              resizeLabel={t('terminal.layer.resizeSplit')}
            />
          )}
          <div
            ref={parkingHostRef}
            className="hidden absolute inset-0 overflow-hidden [content-visibility:hidden] [contain:strict]"
            aria-hidden="true"
            data-section="terminal-side-panel-parking"
          />
          <MemoizedSidePanelMountedContent
            ctx={ctx}
            paneHosts={panePortalHosts}
            parkingHost={parkingHost}
          />
          {activeTabId && pluginSidebar.sessionId && activeSidePanelPanes.map((pane) => {
            const page = pluginSidebar.pages.find((item) => item.tool === pane.tool);
            const target = panePortalHosts.get(pane.tool) ?? parkingHost;
            if (!page || !target) return null;
            const sessionId = pluginSidebar.sessionId!;
            return <PersistentSidePanelPortal key={`${activeTabId}:${pane.id}:${sessionId}`} portalKey={`plugin-${pane.id}`} target={target}>
              <PluginTerminalSidebarPageHost page={page} tabId={activeTabId} sessionId={sessionId}
                showHeader={activePaneCount === 1}
                getSession={ctx.getActiveTerminalSessionId}
                unavailable={() => ctx.handleWithdrawPluginSidebarPane?.(activeTabId, pane.id, page.tool)}
                focused={() => { if (activeTabStore.getActiveTabId() === activeTabId) ctx.handleFocusSidePanelPane?.(pane.id); }} />
            </PersistentSidePanelPortal>;
          })}
        </div>
      </div>
    </div>
    {overlayRoot && magnifiedSidePane && createPortal(
      <div className="absolute inset-0 z-[70]" data-section="pane-magnification-overlay">
        <div
          className="absolute inset-0 bg-background/55 backdrop-blur-[1px]"
          aria-hidden="true"
          data-section="pane-magnification-backdrop"
        />
        <div
          className={cn(
            "absolute inset-3 flex flex-col overflow-hidden rounded-md bg-background shadow-2xl [clip-path:inset(0_round_0.375rem)]",
            animateMagnifiedSidePane && "animate-in fade-in zoom-in-95 duration-150",
          )}
          style={{
            backgroundColor: sidePanelTheme.termBg,
            color: sidePanelTheme.termFg,
          }}
        >
          <div
            className="flex h-8 items-center gap-2 border-b px-2"
            style={{ borderColor: sidePanelTheme.separator }}
          >
            <span className="min-w-0 flex-1 truncate text-xs font-medium">
              {sidePanelToolLabels.get(magnifiedSidePane.tool) ?? magnifiedSidePane.tool}
            </span>
            <button
              type="button"
              className="grid h-6 w-6 place-items-center rounded hover:bg-white/10"
              aria-label={t('terminal.paneMagnification.restore')}
              onClick={handleRestoreMagnifiedPane}
            >
              <Minimize2 size={14} />
            </button>
          </div>
          <div
            ref={setOverlayHost}
            className="relative flex-1 min-h-0 overflow-hidden [contain:strict]"
            data-section="pane-magnification-content"
          />
          <div
            aria-hidden="true"
            data-section="pane-magnification-stroke"
            className="pointer-events-none absolute inset-0 z-50"
            style={{
              boxSizing: 'border-box',
              border: '1px solid hsl(var(--primary))',
              borderRadius: 'inherit',
            }}
          />
        </div>
        {showMagnificationHint && (
          <div
            className="pointer-events-none absolute bottom-4 right-4 z-[80] rounded border border-border/70 bg-background/90 px-2 py-1 text-[10px] text-muted-foreground shadow-sm animate-in fade-in duration-150"
            data-section="pane-magnification-hint"
          >
            {t('terminal.paneMagnification.hint')}: {sidePanelToolLabels.get(magnifiedSidePane.tool) ?? magnifiedSidePane.tool}
            {paneMagnificationShortcutLabel ? ` · ${paneMagnificationShortcutLabel}` : ''}
          </div>
        )}
      </div>,
      overlayRoot,
    )}
    </>
  );
}
