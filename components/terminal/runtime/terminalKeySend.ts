import { parseTerminalActions } from "../../../domain/terminalKeyCodec";
import type { TerminalKeySendResult } from "../../../infrastructure/ai/terminalKeySenderRegistry";

/** Keys that alone do not count as the user taking over a terminal_send_keys call. */
const MODIFIER_ONLY_KEYS = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock"]);

/** Whether a real keydown (`KeyboardEvent.key`) hands the terminal back to the user. */
export function isUserTakeoverKey(key: string): boolean {
  return !MODIFIER_ONLY_KEYS.has(key);
}

export type TerminalKeySendTarget = {
  sessionId: string;
  isConnected: () => boolean;
  /** True once the user has pressed a key or pasted in this terminal. */
  isPreempted: () => boolean;
  /** Live xterm `term.modes.applicationCursorKeysMode`. */
  applicationCursorKeys: () => boolean;
  /** Write one keystroke; false when the terminal no longer accepts input. */
  writeKey: (data: string) => boolean;
  /** Ctrl+C through the keyboard's interrupt path; false as for writeKey. */
  writeInterrupt: () => boolean;
  pause: (ms: number) => Promise<unknown>;
};

/**
 * Run terminal_send_keys actions in one terminal: validate them all first
 * (nothing is sent for an invalid call), then send them in order. Stops when
 * the user takes over or the terminal disconnects, reporting how many keys
 * were sent.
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
  for (const step of parsed.steps) {
    if (step.kind === "wait") {
      await target.pause(step.ms);
      continue;
    }
    if (sent > 0 && keyDelayMs > 0) await target.pause(keyDelayMs);
    if (target.isPreempted()) {
      return { ok: false, code: "USER_PREEMPTED", sent, error: `Stopped after ${sent} key(s): the user typed in the terminal. Check with the user before continuing.` };
    }
    if (!target.isConnected()) {
      return { ok: false, code: "SESSION_DISCONNECTED", sent, error: `Terminal disconnected after ${sent} key(s).` };
    }
    // The cursor-key form is chosen now: the program may have switched modes
    // since the call began (e.g. `htop` started by an earlier key).
    const written = step.kind === "interrupt"
      ? target.writeInterrupt()
      : target.writeKey(step.applicationData && target.applicationCursorKeys() ? step.applicationData : step.data);
    if (!written) {
      return { ok: false, code: "TERMINAL_UNAVAILABLE", sent, error: `Terminal stopped accepting input after ${sent} key(s).` };
    }
    sent += 1;
  }
  return { ok: true, sent, echo: parsed.echo };
}
