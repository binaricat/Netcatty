import { parseTerminalActions } from "../../../domain/terminalKeyCodec";
import type { TerminalKeySendResult } from "../../../infrastructure/ai/terminalKeySenderRegistry";
import type { TerminalKeyEvent } from "../../../domain/terminalKeyCodec";
import type { TerminalKeyInput } from "./terminalKeyInput";
import { isTerminalReportSequence } from "./terminalReportSequence";

/** Keys that alone do not count as the user taking over a terminal_send_keys call. */
const MODIFIER_ONLY_KEYS = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock"]);

/** Whether a real keydown (`KeyboardEvent.key`) hands the terminal back to the user. */
export function isUserTakeoverKey(key: string): boolean {
  return !MODIFIER_ONLY_KEYS.has(key);
}

/**
 * Whether xterm input (`term.onData`) came from the user: typing and every kind
 * of paste (context menu, middle click). Automatic replies to the program's
 * queries and mouse reports (moving over a TUI) do not count.
 */
export function isUserTakeoverData(data: string): boolean {
  if (isTerminalReportSequence(data)) return false;
  // X10 (ESC [ M) and SGR (ESC [ < ... M/m) mouse reports.
  if (data.startsWith("\x1b[M")) return false;
  return !(data.startsWith("\x1b[<") && /^[0-9;]*[Mm]$/.test(data.slice(3)));
}

export type TerminalKeySendTarget = {
  sessionId: string;
  isConnected: () => boolean;
  /** True once the user has pressed a key or pasted in this terminal. */
  isPreempted: () => boolean;
  /** True once the chat that asked for the keys was stopped. */
  isCancelled: () => boolean;
  /** Live xterm `term.modes.applicationCursorKeysMode`. */
  applicationCursorKeys: () => boolean;
  /** Write one keystroke or typed text; false when the terminal no longer accepts input. */
  writeKey: (input: TerminalKeyInput) => boolean;
  /** Ctrl+C through the keyboard's interrupt path; false as for writeKey. */
  writeInterrupt: (keyEvent?: TerminalKeyEvent) => boolean;
  pause: (ms: number) => Promise<unknown>;
};

/**
 * Run terminal_send_keys actions in one terminal: validate them all first
 * (nothing is sent for an invalid call), then send them in order. Stops when
 * the chat is stopped, the user takes over or the terminal disconnects,
 * reporting how many keys were sent.
 */
export async function runTerminalKeySend(
  request: { actions: unknown; keyDelayMs?: number },
  target: TerminalKeySendTarget,
): Promise<TerminalKeySendResult> {
  if (!target.isConnected()) {
    return { ok: false, code: "SESSION_DISCONNECTED", error: `Terminal session "${target.sessionId}" is not connected.` };
  }
  const parsed = parseTerminalActions(request.actions, { keyDelayMs: Number(request.keyDelayMs) || 0 });
  if (parsed.ok === false) return { ok: false, code: "INVALID_ACTIONS", error: parsed.error };
  const { keyDelayMs } = parsed;
  let sent = 0;
  // Checked after every pause, so a takeover or disconnect during a wait ends
  // the call at once instead of after the remaining waits.
  const stopped = (): TerminalKeySendResult | null => {
    if (target.isCancelled()) {
      return { ok: false, code: "CANCELLED", sent, error: `Stopped after ${sent} key(s): the chat was stopped.` };
    }
    if (target.isPreempted()) {
      return { ok: false, code: "USER_PREEMPTED", sent, error: `Stopped after ${sent} key(s): the user typed in the terminal. Check with the user before continuing.` };
    }
    if (!target.isConnected()) {
      return { ok: false, code: "SESSION_DISCONNECTED", sent, error: `Terminal disconnected after ${sent} key(s).` };
    }
    return null;
  };
  for (const step of parsed.steps) {
    if (step.kind === "wait") {
      await target.pause(step.ms);
      const stop = stopped();
      if (stop) return stop;
      continue;
    }
    if (sent > 0 && keyDelayMs > 0) await target.pause(keyDelayMs);
    const stop = stopped();
    if (stop) return stop;
    // The cursor-key form is chosen now: the program may have switched modes
    // since the call began (e.g. `htop` started by an earlier key).
    const written = step.kind === "interrupt"
      ? target.writeInterrupt(step.keyEvent)
      : target.writeKey({
        data: step.applicationData && target.applicationCursorKeys() ? step.applicationData : step.data,
        ...(step.keyEvent ? { keyEvent: step.keyEvent } : {}),
        ...(step.text ? { text: step.text } : {}),
      });
    if (!written) {
      return { ok: false, code: "TERMINAL_UNAVAILABLE", sent, error: `Terminal stopped accepting input after ${sent} key(s).` };
    }
    sent += 1;
  }
  return { ok: true, sent, echo: parsed.echo };
}
