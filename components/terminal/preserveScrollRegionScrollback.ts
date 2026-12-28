import type { IDisposable, IParser, Terminal as XTerm } from "@xterm/xterm";

type CsiParam = number | number[];

type ScrollRegionTerminal = XTerm & {
  parser: Pick<IParser, "registerCsiHandler">;
};

type InternalTerminal = XTerm & {
  _core?: {
    buffer?: {
      lines?: {
        length: number;
        maxLength?: number;
      };
      scrollTop: number;
      scrollBottom: number;
      x?: number;
    };
    scroll?: (eraseAttr: unknown, isWrapped?: boolean) => void;
    _inputHandler?: {
      _eraseAttrData?: () => unknown;
      _dirtyRowTracker?: {
        markRangeDirty?: (y1: number, y2: number) => void;
      };
    };
  };
};

const readSingleCountParam = (params: readonly CsiParam[]): number | null => {
  if (params.length === 0) return 1;
  if (params.length > 1) return null;
  const first = params[0];
  if (Array.isArray(first)) return null;
  if (typeof first !== "number" || !Number.isFinite(first)) return null;
  return Math.max(1, Math.floor(first));
};

export const canPreserveTopAnchoredScrollRegion = (
  term: XTerm,
  options: { requirePartialBottomMargin?: boolean } = {},
): boolean => {
  if (term.buffer.active.type !== "normal") return false;
  const internalBuffer = (term as InternalTerminal)._core?.buffer;
  if (!internalBuffer) return false;
  const { scrollTop, scrollBottom } = internalBuffer;
  if (typeof scrollTop !== "number" || typeof scrollBottom !== "number") {
    return false;
  }
  if (scrollTop !== 0) return false;
  if (scrollBottom <= 0 || scrollBottom >= term.rows) return false;
  if (options.requirePartialBottomMargin && scrollBottom >= term.rows - 1) {
    return false;
  }
  const lines = internalBuffer.lines;
  if (typeof lines?.maxLength === "number" && lines.maxLength <= term.rows) {
    // Scrollback is disabled; let xterm's default in-region scroll handle it.
    return false;
  }
  return true;
};

/**
 * Scroll a top-anchored normal-screen region (`scrollTop === 0`) upward while
 * preserving lines evicted from row 0 in xterm's native scrollback buffer.
 *
 * `BufferService.scroll()` already supports `scrollTop === 0` with a partial
 * `scrollBottom < rows - 1` (inserting blank lines at `scrollBottom` while
 * advancing `ybase` and keeping pinned bottom status rows untouched), whereas
 * xterm.js `InputHandler.scrollUp` (`CSI S`) and `deleteLines` (`CSI M`)
 * bypass it and discard top rows (xterm.js#6195). Routing top-anchored scrolls
 * through `_core.scroll()` preserves native scrollback and scrollbar updates.
 */
export const scrollTopAnchoredRegionIntoScrollback = (
  term: XTerm,
  count: number,
  options: { requirePartialBottomMargin?: boolean; resetCursorColumn?: boolean } = {},
): boolean => {
  if (!canPreserveTopAnchoredScrollRegion(term, options)) {
    return false;
  }

  const internal = term as InternalTerminal;
  const internalBuffer = internal._core?.buffer;
  const scroll = internal._core?.scroll;
  const eraseAttr = internal._core?._inputHandler?._eraseAttrData?.();

  if (!internalBuffer || typeof scroll !== "function" || eraseAttr === undefined) {
    return false;
  }

  const scrollBottom = internalBuffer.scrollBottom;
  const regionHeight = scrollBottom - internalBuffer.scrollTop + 1;
  const iterations = Math.max(1, Math.min(regionHeight, Math.floor(count)));

  for (let step = 0; step < iterations; step += 1) {
    scroll.call(internal._core, eraseAttr, false);
  }

  if (options.resetCursorColumn && typeof internalBuffer.x === "number") {
    internalBuffer.x = 0;
  }
  internal._core?._inputHandler?._dirtyRowTracker?.markRangeDirty?.(0, scrollBottom);

  return true;
};

/**
 * Preserve native scrollback when normal-screen apps scroll a top-anchored
 * region (`scrollTop === 0`) via `CSI Ps S` (SU) or via `CSI Ps M` (DL) at
 * row 0 inside a partial bottom-margin scroll region (e.g. a pinned status bar).
 */
export const installScrollRegionScrollbackHandlers = (
  term: ScrollRegionTerminal,
): IDisposable => {
  const scrollUpDisposable = term.parser.registerCsiHandler({ final: "S" }, (params) => {
    const count = readSingleCountParam(params);
    if (count === null) return false;
    return scrollTopAnchoredRegionIntoScrollback(term, count);
  });

  const deleteLinesDisposable = term.parser.registerCsiHandler({ final: "M" }, (params) => {
    if (term.buffer.active.cursorY !== 0) return false;
    const count = readSingleCountParam(params);
    if (count === null) return false;
    return scrollTopAnchoredRegionIntoScrollback(term, count, {
      requirePartialBottomMargin: true,
      resetCursorColumn: true,
    });
  });

  return {
    dispose: () => {
      scrollUpDisposable.dispose();
      deleteLinesDisposable.dispose();
    },
  };
};
