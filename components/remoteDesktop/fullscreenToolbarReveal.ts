export const FULLSCREEN_TOOLBAR_TOP_EDGE_PX = 4;
export const FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX = 56;
export const FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS = 320;
export const FULLSCREEN_TOOLBAR_HIDE_DELAY_MS = 180;

export interface FullscreenToolbarRect {
  top: number;
  left: number;
  right: number;
  width: number;
}

export interface FullscreenPointerSample {
  clientX: number;
  clientY: number;
  buttons: number;
}

export interface FullscreenToolbarPointerMoveState {
  revealed: boolean;
  pointerOverPill: boolean;
  hasEnteredPillSinceReveal: boolean;
  popoverOpen: boolean;
  dwellPending: boolean;
}

export type FullscreenToolbarPointerMoveAction =
  | 'start-dwell'
  | 'keep-dwell'
  | 'cancel-dwell'
  | 'keep-open'
  | 'schedule-hide'
  | 'noop';

export interface FullscreenToolbarZoneOptions {
  topEdgePx?: number;
  keepOpenYPx?: number;
}

function hasMeasuredWidth(
  containerRect: FullscreenToolbarRect | null,
): containerRect is FullscreenToolbarRect {
  return Boolean(containerRect && Number.isFinite(containerRect.width) && containerRect.width > 0);
}

export function isPointerInFullscreenTopEdge(
  pointer: FullscreenPointerSample,
  containerRect: FullscreenToolbarRect | null,
  topEdgePx = FULLSCREEN_TOOLBAR_TOP_EDGE_PX,
): boolean {
  if (!Number.isFinite(pointer.clientX) || !Number.isFinite(pointer.clientY)) {
    return false;
  }
  // Never start or sustain a top-edge dwell while a mouse button is pressed
  // (e.g. dragging a remote browser tab or snapping a window to the top edge).
  if (pointer.buttons !== 0) {
    return false;
  }
  if (hasMeasuredWidth(containerRect)) {
    if (pointer.clientX < containerRect.left || pointer.clientX > containerRect.right) {
      return false;
    }
    const relativeY = pointer.clientY - containerRect.top;
    return relativeY >= -1 && relativeY <= topEdgePx;
  }
  return pointer.clientY >= 0 && pointer.clientY <= topEdgePx;
}

export function isPointerInFullscreenKeepOpenBand(
  pointer: FullscreenPointerSample,
  containerRect: FullscreenToolbarRect | null,
  keepOpenYPx = FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX,
): boolean {
  if (!Number.isFinite(pointer.clientX) || !Number.isFinite(pointer.clientY)) {
    return false;
  }
  if (hasMeasuredWidth(containerRect)) {
    if (pointer.clientX < containerRect.left || pointer.clientX > containerRect.right) {
      return false;
    }
    const relativeY = pointer.clientY - containerRect.top;
    return relativeY >= -1 && relativeY <= keepOpenYPx;
  }
  return pointer.clientY >= 0 && pointer.clientY <= keepOpenYPx;
}

export function evaluateFullscreenToolbarPointerMove(
  pointer: FullscreenPointerSample,
  containerRect: FullscreenToolbarRect | null,
  state: FullscreenToolbarPointerMoveState,
  options?: FullscreenToolbarZoneOptions,
): FullscreenToolbarPointerMoveAction {
  const topEdgePx = options?.topEdgePx ?? FULLSCREEN_TOOLBAR_TOP_EDGE_PX;
  const keepOpenYPx = options?.keepOpenYPx ?? FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX;

  if (!state.revealed) {
    if (isPointerInFullscreenTopEdge(pointer, containerRect, topEdgePx)) {
      return state.dwellPending ? 'keep-dwell' : 'start-dwell';
    }
    return state.dwellPending ? 'cancel-dwell' : 'noop';
  }

  if (state.pointerOverPill || state.popoverOpen) {
    return 'keep-open';
  }

  if (isPointerInFullscreenTopEdge(pointer, containerRect, topEdgePx)) {
    return 'keep-open';
  }

  if (
    !state.hasEnteredPillSinceReveal
    && isPointerInFullscreenKeepOpenBand(pointer, containerRect, keepOpenYPx)
  ) {
    return 'keep-open';
  }

  return 'schedule-hide';
}

export function hasOpenToolbarPopover(barElement: Element | null): boolean {
  return Boolean(barElement?.querySelector('[aria-expanded="true"]'));
}

export function isEventTargetInsideToolbarOrPopover(
  target: EventTarget | null,
  barElement: Element | null,
): boolean {
  if (!target || typeof target !== 'object') {
    return false;
  }
  if (barElement && 'nodeType' in target && barElement.contains(target as Node)) {
    return true;
  }
  const element =
    'closest' in target && typeof (target as Element).closest === 'function'
      ? (target as Element)
      : 'parentElement' in target
        ? (target as Node).parentElement
        : null;
  return Boolean(element?.closest?.('[data-radix-popper-content-wrapper]'));
}
