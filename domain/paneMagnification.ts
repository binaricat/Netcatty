import type React from 'react';
import type { WorkspaceNode } from './models';

export type PaneMagnificationState = 'unavailable' | 'focusable' | 'focused';

export type PaneMagnificationController = {
  getState: () => PaneMagnificationState;
  toggle: () => boolean;
  focus: () => boolean;
  restore: () => boolean;
};

export type PaneMagnificationTarget =
  | { kind: 'terminal'; sessionId: string }
  | { kind: 'side-panel'; paneId: string; tool: string };

export type WorkspacePaneOuterEdges = {
  left: boolean;
  right: boolean;
  top: boolean;
  bottom: boolean;
};

/**
 * Pure threshold check matching resolvePaneMagnificationCandidate:
 * a surface with fewer than 2 total panes (e.g. a single terminal with no side
 * panel) is already full-size and must not magnify.
 */
export function canMagnifyPaneSurface(
  terminalPaneCount: number,
  sidePanelPaneCount: number,
): boolean {
  return terminalPaneCount + sidePanelPaneCount >= 2;
}

/**
 * Determine which outer edges of the workspace split tree a terminal session
 * touches, so focus borders can match the host window's rounded corners on
 * macOS without clipping while keeping interior split edges crisp.
 */
export function getWorkspacePaneOuterEdges(
  root: WorkspaceNode | null | undefined,
  sessionId: string,
): WorkspacePaneOuterEdges {
  const empty: WorkspacePaneOuterEdges = { left: false, right: false, top: false, bottom: false };
  if (!root) return empty;
  const walk = (node: WorkspaceNode, edges: WorkspacePaneOuterEdges): WorkspacePaneOuterEdges | null => {
    if (node.type === 'pane') {
      return node.sessionId === sessionId ? edges : null;
    }
    const count = node.children.length;
    for (let index = 0; index < count; index += 1) {
      const child = node.children[index];
      const childEdges: WorkspacePaneOuterEdges = node.direction === 'vertical'
        ? {
          left: edges.left && index === 0,
          right: edges.right && index === count - 1,
          top: edges.top,
          bottom: edges.bottom,
        }
        : {
          left: edges.left,
          right: edges.right,
          top: edges.top && index === 0,
          bottom: edges.bottom && index === count - 1,
        };
      const found = walk(child, childEdges);
      if (found) return found;
    }
    return null;
  };
  return walk(root, { left: true, right: true, top: true, bottom: true }) ?? empty;
}

/**
 * Animate magnification/restore only when the pane stays visible across the
 * state transition (user action on the active tab). Returning to an already
 * magnified tab must snap directly without replaying a zoom animation.
 */
export function shouldAnimatePaneMagnificationTransition({
  wasVisible,
  isVisible,
  wasMagnified,
  isMagnified,
}: {
  wasVisible: boolean;
  isVisible: boolean;
  wasMagnified: boolean;
  isMagnified: boolean;
}): boolean {
  return wasVisible && isVisible && wasMagnified !== isMagnified;
}

export type MagnifiedSurfaceBounds = {
  left: number;
  top: number;
  width: number;
  height: number;
  layoutOrigin: { left: number; top: number; width: number; height: number };
  animate: boolean;
};

/**
 * Merge a magnified surface measurement into existing state while ignoring
 * ResizeObserver notifications whose geometry has not actually changed (most
 * notably the initial observation callback delivered right after observe(),
 * which would otherwise overwrite `animate: true` and cancel user-triggered
 * zoom animations).
 */
export function resolveNextMagnifiedSurfaceBounds(
  current: MagnifiedSurfaceBounds | null,
  next: MagnifiedSurfaceBounds,
): MagnifiedSurfaceBounds {
  if (
    !next.animate
    && current
    && current.left === next.left
    && current.top === next.top
    && current.width === next.width
    && current.height === next.height
    && current.layoutOrigin.left === next.layoutOrigin.left
    && current.layoutOrigin.top === next.layoutOrigin.top
    && current.layoutOrigin.width === next.layoutOrigin.width
    && current.layoutOrigin.height === next.layoutOrigin.height
  ) {
    return current;
  }
  return next;
}

export function setTabMagnifiedPane(
  current: ReadonlyMap<string, PaneMagnificationTarget>,
  tabId: string,
  target: PaneMagnificationTarget | null,
): ReadonlyMap<string, PaneMagnificationTarget> {
  const existing = current.get(tabId);
  if (!target) {
    if (!existing) return current;
    const next = new Map(current);
    next.delete(tabId);
    return next;
  }
  const sameTarget = existing && existing.kind === target.kind && (
    existing.kind === 'terminal'
      ? target.kind === 'terminal' && existing.sessionId === target.sessionId
      : target.kind === 'side-panel' && existing.paneId === target.paneId && existing.tool === target.tool
  );
  if (sameTarget) return current;
  const next = new Map(current);
  next.set(tabId, target);
  return next;
}

export function pruneMagnifiedPanesByTab(
  current: ReadonlyMap<string, PaneMagnificationTarget>,
  terminalPanes: Array<{ tabId: string; sessionId: string }>,
  sidePanelPanes: Array<{ tabId: string; paneId: string }>,
): ReadonlyMap<string, PaneMagnificationTarget> {
  if (current.size === 0) return current;
  let changed = false;
  const next = new Map<string, PaneMagnificationTarget>();
  for (const [tabId, target] of current) {
    if (isPaneMagnificationSelectionValid({ tabId, target }, terminalPanes, sidePanelPanes)) {
      next.set(tabId, target);
    } else {
      changed = true;
    }
  }
  return changed ? next : current;
}

export function isPaneMagnificationSelectionValid(
  selection: { tabId: string; target: PaneMagnificationTarget },
  terminalPanes: Array<{ tabId: string; sessionId: string }>,
  sidePanelPanes: Array<{ tabId: string; paneId: string }>,
): boolean {
  return selection.target.kind === 'terminal'
    ? terminalPanes.some((pane) => (
      pane.tabId === selection.tabId && pane.sessionId === selection.target.sessionId
    ))
    : sidePanelPanes.some((pane) => (
      pane.tabId === selection.tabId && pane.paneId === selection.target.paneId
    ));
}

export function resolvePaneMagnificationCandidate({
  tabId,
  terminalSessionIds,
  focusedSessionId,
  sidePanelPanes,
  lastTarget,
  current,
}: {
  tabId: string;
  terminalSessionIds: string[];
  focusedSessionId?: string | null;
  sidePanelPanes: Array<{ id: string; tool: string }>;
  lastTarget?: PaneMagnificationTarget;
  current: { tabId: string; target: PaneMagnificationTarget } | null;
}): { target: PaneMagnificationTarget; focused: boolean } | null {
  if (!canMagnifyPaneSurface(terminalSessionIds.length, sidePanelPanes.length)) return null;
  const targetIsValid = (target: PaneMagnificationTarget) => (
    target.kind === 'terminal'
      ? terminalSessionIds.includes(target.sessionId)
      : sidePanelPanes.some((pane) => pane.id === target.paneId)
  );
  if (current?.tabId === tabId && targetIsValid(current.target)) {
    return { target: current.target, focused: true };
  }
  if (lastTarget && targetIsValid(lastTarget)) {
    if (lastTarget.kind === 'side-panel') {
      return { target: lastTarget, focused: false };
    }
    if (focusedSessionId && terminalSessionIds.includes(focusedSessionId)) {
      return {
        target: { kind: 'terminal', sessionId: focusedSessionId },
        focused: false,
      };
    }
    return { target: lastTarget, focused: false };
  }
  const terminalSessionId = focusedSessionId && terminalSessionIds.includes(focusedSessionId)
    ? focusedSessionId
    : terminalSessionIds[0];
  if (terminalSessionId) {
    return { target: { kind: 'terminal', sessionId: terminalSessionId }, focused: false };
  }
  const pane = sidePanelPanes[0];
  return pane
    ? { target: { kind: 'side-panel', paneId: pane.id, tool: pane.tool }, focused: false }
    : null;
}

export function getAvailablePaneMagnificationController(
  controllers: Array<PaneMagnificationController | null | undefined>,
): PaneMagnificationController | null {
  return controllers.find((controller) => (
    controller && controller.getState() !== 'unavailable'
  )) ?? null;
}

export function getPaneMagnificationShortcutLabel(
  keyBindings: Array<{ id: string; mac: string; pc: string }> | undefined,
  hotkeyScheme: 'mac' | 'pc' | 'disabled' | undefined,
): string {
  if (!keyBindings || !hotkeyScheme || hotkeyScheme === 'disabled') return '';
  const binding = keyBindings.find((entry) => entry.id === 'toggle-pane-zoom');
  return (hotkeyScheme === 'mac' ? binding?.mac : binding?.pc)?.replace(/ \+ /g, '+') ?? '';
}

export function snapCssRectToDevicePixels(
  left: number,
  top: number,
  right: number,
  bottom: number,
  devicePixelRatio = 1,
): { left: number; top: number; width: number; height: number } {
  const dpr = devicePixelRatio > 0 ? devicePixelRatio : 1;
  const snap = (value: number) => Math.round(value * dpr) / dpr;
  const snappedLeft = snap(left);
  const snappedTop = snap(top);
  const snappedRight = snap(right);
  const snappedBottom = snap(bottom);
  return {
    left: snappedLeft,
    top: snappedTop,
    width: Math.max(0, snappedRight - snappedLeft),
    height: Math.max(0, snappedBottom - snappedTop),
  };
}

export const PANE_MAGNIFICATION_DURATION_MS = 200;

export function resolvePaneMagnificationLayoutGeometry(
  original: React.CSSProperties,
  layoutOrigin?: { width?: number; height?: number },
): React.CSSProperties {
  const resolveLength = (value: string | number | undefined, parentSize?: number) => {
    if (typeof value === 'number') return `${value}px`;
    if (typeof value === 'string' && value.endsWith('%') && parentSize !== undefined) {
      return `${parseFloat(value) * parentSize / 100}px`;
    }
    return value;
  };
  return {
    left: resolveLength(original.left, layoutOrigin?.width),
    top: resolveLength(original.top, layoutOrigin?.height),
    width: resolveLength(original.width, layoutOrigin?.width),
    height: resolveLength(original.height, layoutOrigin?.height),
  };
}

export function resolvePaneMagnificationStyle(
  original: React.CSSProperties,
  magnified: boolean,
  surfaceBounds?: { left: number; top: number; width: number; height: number } | null,
  devicePixelRatio = 1,
  layoutOrigin?: { left: number; top: number; width?: number; height?: number },
  animate = true,
): React.CSSProperties {
  // Keep the fixed overlay and transition while restoring too, so the split
  // container cannot clip the pane before it has finished shrinking.
  // When restoring magnification after a tab switch (`animate = false`), skip
  // transition properties so the pane snaps immediately before paint.
  const transition: React.CSSProperties = surfaceBounds ? (
    animate
      ? {
        transitionProperty: 'left, top, width, height',
        transitionDuration: `${PANE_MAGNIFICATION_DURATION_MS}ms`,
        transitionTimingFunction: 'ease-out',
        zIndex: 50,
      }
      : {
        zIndex: 50,
      }
  ) : {};
  // Margins compensate for the containing-block switch without animating or
  // transforming the terminal and its descendants. Local split offsets then
  // keep the same viewport origin when fixed positioning starts or ends.
  const fixedOrigin: React.CSSProperties = {
    position: 'fixed',
    ...(layoutOrigin ? {
      marginLeft: `${layoutOrigin.left}px`,
      marginTop: `${layoutOrigin.top}px`,
    } : {}),
  };
  if (!magnified) {
    if (!surfaceBounds) return original;
    // Percentage lengths must keep using the layout parent when fixed.
    return {
      ...original,
      ...transition,
      ...fixedOrigin,
      ...resolvePaneMagnificationLayoutGeometry(original, layoutOrigin),
    };
  }
  if (surfaceBounds) {
    const snapped = snapCssRectToDevicePixels(
      surfaceBounds.left + 12,
      surfaceBounds.top + 12,
      surfaceBounds.left + surfaceBounds.width - 12,
      surfaceBounds.top + surfaceBounds.height - 12,
      devicePixelRatio,
    );
    return {
      ...transition,
      ...fixedOrigin,
      left: `${snapped.left - (layoutOrigin?.left ?? 0)}px`,
      top: `${snapped.top - (layoutOrigin?.top ?? 0)}px`,
      width: `${snapped.width}px`,
      height: `${snapped.height}px`,
      zIndex: 50,
    };
  }
  return {
    left: '12px',
    top: '12px',
    width: 'calc(100% - 24px)',
    height: 'calc(100% - 24px)',
    zIndex: 50,
  };
}

export function resolveTwoPaneMagnificationStyle(
  side: 'left' | 'right',
  wide: boolean,
  magnified: boolean,
): React.CSSProperties {
  if (magnified) {
    return {
      left: '12px',
      top: '12px',
      width: 'calc(100% - 24px)',
      height: 'calc(100% - 24px)',
      zIndex: 50,
    };
  }
  if (wide) {
    return {
      left: side === 'left' ? '0%' : '50%',
      top: '0%',
      width: '50%',
      height: '100%',
      zIndex: 10,
    };
  }
  return {
    left: '0%',
    top: side === 'left' ? '0%' : '50%',
    width: '100%',
    height: '50%',
    zIndex: 10,
  };
}
