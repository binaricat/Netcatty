import {
  createReplaySgrTracker,
  createTerminalTextRenderer,
} from "@/domain/terminalLogSanitizer.shared.cjs";

type CsiSequence = {
  raw: string;
  end: number;
  final: string;
  params: string;
};

const ESC = "\x1b";
const BEL = "\x07";
const ST = "\x9c";
const CSI = "\x9b";
const MAX_PENDING_ESCAPE_CHARS = 4096;
const MAX_BUFFERED_SCREEN_LINES = 1000;
const MAX_BUFFERED_SCREEN_CELLS = 100_000;

type ControlStringMode = "osc" | "string";

export type ReplaySafeTerminalLogSanitizerOptions = {
  /** Seed when attaching mid-TUI so live redraws stay omitted until leave. */
  alternateScreenActive?: boolean;
  /** Upper bound on cells buffered by the post-clear virtual screen. */
  maxBufferedCells?: number;
};

export interface ReplaySafeTerminalLogSanitizer {
  append(input: string): string;
  finish(): string;
}

const isCsiFinal = (ch: string): boolean => ch >= "@" && ch <= "~";

const isEscIntermediateByte = (ch: string): boolean => {
  const code = ch.charCodeAt(0);
  return code >= 0x20 && code <= 0x2f;
};

const readCsiSequence = (input: string, index: number): CsiSequence | null => {
  const isEscCsi = input[index] === ESC && input[index + 1] === "[";
  const isC1Csi = input[index] === CSI;
  if (!isEscCsi && !isC1Csi) return null;

  const paramsStart = isEscCsi ? index + 2 : index + 1;
  for (let i = paramsStart; i < input.length; i += 1) {
    if (isCsiFinal(input[i])) {
      return {
        raw: input.slice(index, i + 1),
        end: i + 1,
        final: input[i],
        params: input.slice(paramsStart, i),
      };
    }
  }

  return null;
};

const startsCsiSequence = (input: string, index: number): boolean =>
  (input[index] === ESC && input[index + 1] === "[") || input[index] === CSI;

const isEscControlStringIntroducer = (ch: string): boolean =>
  ch === "]" || ch === "P" || ch === "_" || ch === "^" || ch === "X";

const isC1ControlStringIntroducer = (ch: string): boolean =>
  ch === "\x90" || ch === "\x98" || ch === "\x9d" || ch === "\x9e" || ch === "\x9f";

const getControlStringStart = (
  input: string,
  index: number,
): { mode: ControlStringMode; dataStart: number } | null => {
  const ch = input[index];

  if (ch === ESC) {
    const introducer = input[index + 1];
    if (!isEscControlStringIntroducer(introducer)) return null;
    return {
      mode: introducer === "]" ? "osc" : "string",
      dataStart: index + 2,
    };
  }

  if (isC1ControlStringIntroducer(ch)) {
    return {
      mode: ch === "\x9d" ? "osc" : "string",
      dataStart: index + 1,
    };
  }

  return null;
};

const parseCsiParams = (params: string): Array<number | undefined> => {
  const parameterBytes = params.replace(/[?><=]/g, "").replace(/[ -/]+$/g, "");
  if (!parameterBytes) return [];
  return parameterBytes.split(";").map((part) => {
    if (!part) return undefined;
    const n = Number.parseInt(part, 10);
    return Number.isFinite(n) ? n : undefined;
  });
};

const normalizedPosition = (value: number | undefined): number => Math.max(1, value ?? 1);

const isCursorHomeSequence = (sequence: CsiSequence): boolean => {
  if (sequence.final !== "H" && sequence.final !== "f") return false;
  const values = parseCsiParams(sequence.params);
  return normalizedPosition(values[0]) === 1 && normalizedPosition(values[1]) === 1;
};

const isCursorMovementSequence = (sequence: CsiSequence): boolean =>
  sequence.final === "A"
  || sequence.final === "B"
  || sequence.final === "C"
  || sequence.final === "D"
  || sequence.final === "E"
  || sequence.final === "F"
  || sequence.final === "H"
  || sequence.final === "f"
  || sequence.final === "G"
  || sequence.final === "`"
  || sequence.final === "d"
  || sequence.final === "a"
  || sequence.final === "e";

const isCursorStateSequence = (sequence: CsiSequence): boolean =>
  sequence.final === "s"
  || sequence.final === "u"
  || (
    (sequence.final === "h" || sequence.final === "l")
    && sequence.params.includes("?")
    && parseCsiParams(sequence.params).includes(1048)
  );

const isUnsafeCursorReplaySequence = (sequence: CsiSequence): boolean =>
  isCursorMovementSequence(sequence) || isCursorStateSequence(sequence);

const getEraseDisplayMode = (sequence: CsiSequence): number | null => {
  if (sequence.final !== "J") return null;
  const values = parseCsiParams(sequence.params);
  return values[0] ?? 0;
};

const isEraseSequence = (sequence: CsiSequence): boolean =>
  sequence.final === "J" || sequence.final === "K" || sequence.final === "X";

const isSgrSequence = (sequence: CsiSequence): boolean =>
  sequence.final === "m" && !/[?><= -/]/.test(sequence.params);

const isSafePendingAfterCursorHomeSequence = (sequence: CsiSequence): boolean =>
  !isUnsafeCursorReplaySequence(sequence) && !isEraseSequence(sequence);

const getAlternateScreenMode = (sequence: CsiSequence): "enter" | "exit" | null => {
  if (sequence.final !== "h" && sequence.final !== "l") return null;
  if (!sequence.params.includes("?")) return null;
  const isAlternateScreen = parseCsiParams(sequence.params).some((value) =>
    value === 47 || value === 1047 || value === 1049,
  );
  if (!isAlternateScreen) return null;
  return sequence.final === "h" ? "enter" : "exit";
};

const isC1SingleCharCursorControl = (ch: string): boolean =>
  ch === "\x84" || ch === "\x85" || ch === "\x8d";

// ESC or any C1 control (0x80-0x9f): every branch of the sanitizer's parser
// that can rewrite output starts at one of these characters.
// eslint-disable-next-line no-control-regex
const REPLAY_CONTROL_CANDIDATE = /[\u001b\u0080-\u009f]/;
// eslint-disable-next-line no-control-regex
const REPLAY_CONTROL_CANDIDATE_SCAN = /[\u001b\u0080-\u009f]/g;

const hasReplayControlCandidate = (input: string): boolean =>
  REPLAY_CONTROL_CANDIDATE.test(input);

/** Index of the next ESC/C1 control at or after `from`, or -1. */
const nextReplayControlCandidate = (input: string, from: number): number => {
  REPLAY_CONTROL_CANDIDATE_SCAN.lastIndex = from;
  const match = REPLAY_CONTROL_CANDIDATE_SCAN.exec(input);
  return match === null ? -1 : match.index;
};

class ReplaySafeTerminalLogSanitizerImpl implements ReplaySafeTerminalLogSanitizer {
  private pendingInput = "";
  private pendingCursorHome = "";
  private pendingAfterCursorHome = "";
  private replaySafePendingAfterCursorHome = "";
  private pendingAfterCursorHomeOverflowed = false;
  private controlStringMode: ControlStringMode | null = null;
  private controlStringEscPending = false;
  private discardingCsi = false;
  private alternateScreenActive: boolean;
  private hasVisibleOutput = false;
  private lastOutputChar = "";
  // Once a clear/RIS protects earlier history, render subsequent output on the
  // shared virtual screen so cursor moves (e.g. Windows ConPTY CUP redraws)
  // become visual lines instead of overwriting history or gluing text together.
  private screen: ReturnType<typeof createTerminalTextRenderer> | null = null;
  private pendingScreenSeparator = false;
  private preScreenSgr = createReplaySgrTracker();
  private readonly maxBufferedCells: number;

  constructor(options: ReplaySafeTerminalLogSanitizerOptions = {}) {
    this.alternateScreenActive = options.alternateScreenActive === true;
    this.maxBufferedCells =
      typeof options.maxBufferedCells === "number"
      && Number.isFinite(options.maxBufferedCells)
      && options.maxBufferedCells > 0
        ? Math.floor(options.maxBufferedCells)
        : MAX_BUFFERED_SCREEN_CELLS;
  }

  append(input: string): string {
    let output = "";
    const data = this.pendingInput + input;
    this.pendingInput = "";

    const appendOutput = (next: string, visible: boolean) => {
      if (!next) return;
      output += next;
      if (visible) this.hasVisibleOutput = true;
      this.lastOutputChar = next[next.length - 1];
    };

    const emitScreenText = (text: string, screenBoundary: boolean) => {
      if (!text) {
        if (screenBoundary && this.hasVisibleOutput) {
          this.pendingScreenSeparator = true;
        }
        return;
      }
      const prefix = this.pendingScreenSeparator ? "\r\n" : "";
      this.pendingScreenSeparator = screenBoundary;
      appendOutput(prefix + text, true);
    };

    const drainScreen = () => {
      if (!this.screen) return;
      const segments = this.screen.drainReplayAnsi({
        maxBufferedLines: MAX_BUFFERED_SCREEN_LINES,
        maxBufferedCells: this.maxBufferedCells,
      });
      for (const segment of segments) {
        emitScreenText(segment.text, segment.screenBoundary);
      }
    };

    if (
      !this.alternateScreenActive
      && !this.pendingCursorHome
      && !this.discardingCsi
      && !this.controlStringMode
      && !hasReplayControlCandidate(data)
    ) {
      if (this.screen) {
        if (data) {
          this.screen.feed(data);
          drainScreen();
        }
        return output;
      }
      appendOutput(data, true);
      return output;
    }

    const trackEmittedCsiSgr = (csiText: string) => {
      for (let idx = 0; idx < csiText.length;) {
        const seq = readCsiSequence(csiText, idx);
        if (!seq) break;
        if (isSgrSequence(seq)) {
          this.preScreenSgr.apply(seq.params);
        }
        idx = seq.end;
      }
    };

    const flushPendingCursorHome = () => {
      if (!this.pendingCursorHome) return;
      appendOutput(this.pendingCursorHome, false);
      if (this.pendingAfterCursorHome) {
        trackEmittedCsiSgr(this.pendingAfterCursorHome);
        appendOutput(this.pendingAfterCursorHome, false);
      }
      this.pendingCursorHome = "";
      this.pendingAfterCursorHome = "";
      this.replaySafePendingAfterCursorHome = "";
      this.pendingAfterCursorHomeOverflowed = false;
    };

    const enterProtectedScreen = (preservePendingControls: boolean, resetSgr = false) => {
      const preservedControls = preservePendingControls ? this.replaySafePendingAfterCursorHome : "";
      const initialSgr = resetSgr ? "" : this.preScreenSgr.toAnsiSgr();
      const needsReplaySgrReset = this.preScreenSgr.hasActiveStyle();
      this.preScreenSgr.reset();
      this.pendingCursorHome = "";
      this.pendingAfterCursorHome = "";
      this.replaySafePendingAfterCursorHome = "";
      this.pendingAfterCursorHomeOverflowed = false;
      const needsLineBreak = this.hasVisibleOutput && !/[\r\n]$/.test(this.lastOutputChar);
      if (needsReplaySgrReset) {
        appendOutput("\x1b[0m", false);
      }
      if (this.hasVisibleOutput) {
        if (needsLineBreak) {
          appendOutput("\r\n", false);
        }
        this.pendingScreenSeparator = true;
      }
      this.screen = createTerminalTextRenderer({
        preserveClearedScreens: true,
        maxBufferedLines: MAX_BUFFERED_SCREEN_LINES,
        maxBufferedCells: this.maxBufferedCells,
      });
      if (initialSgr) {
        this.screen.feed(initialSgr);
      }
      if (preservedControls) {
        this.screen.feed(preservedControls);
      }
    };

    for (let i = 0; i < data.length;) {
      if (this.discardingCsi) {
        i = this.consumeDiscardedCsi(data, i);
        continue;
      }

      if (this.controlStringMode) {
        i = this.consumeControlString(data, i);
        continue;
      }

      const controlStringStart = getControlStringStart(data, i);
      if (controlStringStart) {
        this.controlStringMode = controlStringStart.mode;
        this.controlStringEscPending = false;
        i = controlStringStart.dataStart;
        continue;
      }

      const sequence = readCsiSequence(data, i);

      if (!sequence && startsCsiSequence(data, i)) {
        this.setPendingEscapeInput(data.slice(i));
        break;
      }

      if (sequence) {
        const alternateScreenMode = getAlternateScreenMode(sequence);
        if (alternateScreenMode) {
          this.alternateScreenActive = alternateScreenMode === "enter";
          if (alternateScreenMode === "enter") {
            this.pendingCursorHome = "";
            this.pendingAfterCursorHome = "";
            this.replaySafePendingAfterCursorHome = "";
            this.pendingAfterCursorHomeOverflowed = false;
          }
          i = sequence.end;
          continue;
        }

        if (this.alternateScreenActive) {
          i = sequence.end;
          continue;
        }

        if (this.screen) {
          this.screen.feed(sequence.raw);
          drainScreen();
          i = sequence.end;
          continue;
        }

        if (isCursorHomeSequence(sequence)) {
          if (!this.pendingCursorHome) {
            flushPendingCursorHome();
          }
          this.pendingCursorHome = sequence.raw;
          i = sequence.end;
          continue;
        }

        const eraseMode = getEraseDisplayMode(sequence);
        if (eraseMode !== null) {
          if (eraseMode === 3 || eraseMode === 1) {
            enterProtectedScreen(false);
          } else if (eraseMode === 2 || (eraseMode === 0 && this.pendingCursorHome)) {
            enterProtectedScreen(true);
          } else {
            flushPendingCursorHome();
            appendOutput(sequence.raw, false);
          }
          i = sequence.end;
          continue;
        }

        if (this.pendingCursorHome) {
          this.appendPendingAfterCursorHome(sequence);
          i = sequence.end;
          continue;
        }

        flushPendingCursorHome();
        if (isSgrSequence(sequence)) {
          this.preScreenSgr.apply(sequence.params);
        }
        appendOutput(sequence.raw, false);
        i = sequence.end;
        continue;
      }

      if (this.alternateScreenActive) {
        if (data[i] === ESC && i + 1 >= data.length) {
          this.setPendingEscapeInput(data.slice(i));
          break;
        }
        // RIS (ESC c) fully resets the terminal, including leaving the
        // alternate screen. Process it before the omit-scan skip so later
        // shell output is not dropped from the connection log.
        if (data[i] === ESC && data[i + 1] === "c") {
          this.alternateScreenActive = false;
          if (this.screen) {
            this.screen.feed("\x1bc");
            drainScreen();
          } else {
            enterProtectedScreen(false, true);
          }
          i += 2;
          continue;
        }
        const nextControl = nextReplayControlCandidate(data, i + 1);
        i = nextControl === -1 ? data.length : nextControl;
        continue;
      }

      if (this.screen) {
        if (isC1SingleCharCursorControl(data[i])) {
          this.screen.feed(data[i]);
          drainScreen();
          i += 1;
          continue;
        }

        if (data[i] === ESC) {
          if (i + 1 >= data.length) {
            this.setPendingEscapeInput(data.slice(i));
            break;
          }
          if (isEscIntermediateByte(data[i + 1])) {
            let j = i + 1;
            while (j < data.length && isEscIntermediateByte(data[j])) {
              j += 1;
            }
            if (j >= data.length) {
              if (j - i > MAX_PENDING_ESCAPE_CHARS) {
                i = j;
                continue;
              }
              this.setPendingEscapeInput(data.slice(i));
              break;
            }
            i = j + 1;
            continue;
          }
          this.screen.feed(data.slice(i, i + 2));
          drainScreen();
          i += 2;
          continue;
        }

        const nextControl = nextReplayControlCandidate(data, i + 1);
        const end = nextControl === -1 ? data.length : nextControl;
        this.screen.feed(data.slice(i, end));
        drainScreen();
        i = end;
        continue;
      }

      if (data[i] === ESC) {
        if (i + 1 >= data.length) {
          this.setPendingEscapeInput(data.slice(i));
          break;
        }

        if (data[i + 1] === "c") {
          this.alternateScreenActive = false;
          enterProtectedScreen(false, true);
          i += 2;
          continue;
        }
      }

      // Plain span: no branch above can trigger until the next ESC/C1
      // control. Hop there with a native scan and append it in one slice.
      flushPendingCursorHome();
      const nextControl = nextReplayControlCandidate(data, i + 1);
      const end = nextControl === -1 ? data.length : nextControl;
      appendOutput(data.slice(i, end), true);
      i = end;
    }

    return output;
  }

  finish(): string {
    this.pendingInput = "";
    this.controlStringMode = null;
    this.controlStringEscPending = false;
    this.discardingCsi = false;

    let output = "";
    if (this.screen) {
      const text = this.screen.finishReplayAnsi();
      if (text) {
        const prefix = this.pendingScreenSeparator ? "\r\n" : "";
        this.pendingScreenSeparator = false;
        output = prefix + text;
        this.hasVisibleOutput = true;
        this.lastOutputChar = output[output.length - 1];
      }
      return output;
    }

    if (this.pendingCursorHome) {
      output = this.pendingCursorHome + this.pendingAfterCursorHome;
      this.lastOutputChar = output[output.length - 1];
      this.pendingCursorHome = "";
      this.pendingAfterCursorHome = "";
      this.replaySafePendingAfterCursorHome = "";
      this.pendingAfterCursorHomeOverflowed = false;
    }
    return output;
  }

  private appendPendingAfterCursorHome(sequence: CsiSequence): void {
    if (this.pendingAfterCursorHomeOverflowed) return;

    const nextLength = this.pendingAfterCursorHome.length + sequence.raw.length;
    if (nextLength > MAX_PENDING_ESCAPE_CHARS) {
      this.pendingAfterCursorHome = "";
      this.replaySafePendingAfterCursorHome = "";
      this.pendingAfterCursorHomeOverflowed = true;
      return;
    }

    this.pendingAfterCursorHome += sequence.raw;
    if (isSafePendingAfterCursorHomeSequence(sequence)) {
      this.replaySafePendingAfterCursorHome += sequence.raw;
    }
  }

  private setPendingEscapeInput(input: string): void {
    if (input.length > MAX_PENDING_ESCAPE_CHARS) {
      this.pendingInput = "";
      this.discardingCsi = true;
      return;
    }
    this.pendingInput = input;
  }

  private consumeDiscardedCsi(input: string, index: number): number {
    for (let i = index; i < input.length; i += 1) {
      if (isCsiFinal(input[i])) {
        this.discardingCsi = false;
        return i + 1;
      }
    }

    return input.length;
  }

  private consumeControlString(input: string, index: number): number {
    let i = index;

    if (this.controlStringEscPending) {
      if (input[i] === "\\") {
        this.controlStringMode = null;
        this.controlStringEscPending = false;
        return i + 1;
      }
      this.controlStringEscPending = false;
    }

    for (; i < input.length; i += 1) {
      if (this.controlStringMode === "osc" && input[i] === BEL) {
        this.controlStringMode = null;
        return i + 1;
      }
      if (input[i] === ST) {
        this.controlStringMode = null;
        return i + 1;
      }
      if (input[i] === ESC) {
        if (i + 1 >= input.length) {
          this.controlStringEscPending = true;
          return input.length;
        }
        if (input[i + 1] === "\\") {
          this.controlStringMode = null;
          return i + 2;
        }
      }
    }

    return input.length;
  }
}

export const createReplaySafeTerminalLogSanitizer = (
  options: ReplaySafeTerminalLogSanitizerOptions = {},
): ReplaySafeTerminalLogSanitizer =>
  new ReplaySafeTerminalLogSanitizerImpl(options);

/**
 * Convert terminal output into a form that can be replayed in LogView without
 * allowing shell `clear` / ED2 / ED3 controls to wipe earlier log history.
 */
export function createReplaySafeTerminalLog(input: string): string {
  const sanitizer = createReplaySafeTerminalLogSanitizer();
  return sanitizer.append(input) + sanitizer.finish();
}
