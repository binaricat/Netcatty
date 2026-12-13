import type { Terminal } from '@xterm/xterm';
import type { TerminalTheme } from '../../domain/models';
import { forceSyncRenderAfterResize } from './terminalHelpers';

type PendingUpdate = {
  theme: TerminalTheme;
  getTerminal: () => Terminal | null;
  options?: TerminalThemeApplyOptions;
};

type TerminalThemeApplyOptions = {
  /** Let the terminal canvas show the background image layer underneath. */
  transparentBackground?: boolean;
  /** Restore the user's contrast setting when the image is not active. */
  minimumContrastRatio?: number;
};

const pendingBySession = new Map<string, PendingUpdate>();
let flushScheduled = false;

export function applyTerminalThemeSync(
  term: Terminal,
  theme: TerminalTheme,
  options?: TerminalThemeApplyOptions,
): void {
  const transparentBackground = options?.transparentBackground ?? false;
  term.options.theme = {
    ...theme.colors,
    background: transparentBackground
      ? 'rgba(0, 0, 0, 0)'
      : theme.colors.background,
    selectionBackground: theme.colors.selection,
    scrollbarSliderBackground: theme.colors.foreground + '33',
    scrollbarSliderHoverBackground: theme.colors.foreground + '66',
    scrollbarSliderActiveBackground: theme.colors.foreground + '80',
  };
  if (typeof options?.minimumContrastRatio === 'number') {
    term.options.minimumContrastRatio = transparentBackground
      ? 1
      : options.minimumContrastRatio;
  }
  forceSyncRenderAfterResize(term);
}

function flushPendingUpdates(): void {
  flushScheduled = false;
  const entries = [...pendingBySession.entries()];
  pendingBySession.clear();

  for (const [, update] of entries) {
    const term = update.getTerminal();
    if (!term) continue;
    applyTerminalThemeSync(term, update.theme, update.options);
  }
}

export function cancelTerminalThemeUpdate(sessionId: string): void {
  pendingBySession.delete(sessionId);
}

export function scheduleTerminalThemeUpdate(
  sessionId: string,
  theme: TerminalTheme,
  _options: { visible: boolean; focused: boolean },
  getTerminal: () => Terminal | null,
  applyOptions?: TerminalThemeApplyOptions,
): void {
  pendingBySession.set(sessionId, {
    theme,
    getTerminal,
    options: applyOptions,
  });

  if (flushScheduled) return;
  flushScheduled = true;
  queueMicrotask(flushPendingUpdates);
}

export function resetTerminalThemeSchedulerForTests(): void {
  pendingBySession.clear();
  flushScheduled = false;
}
