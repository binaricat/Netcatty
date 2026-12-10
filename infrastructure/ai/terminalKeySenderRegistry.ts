/**
 * Per-session keystroke senders registered by mounted terminals. Used by the
 * MCP terminal_send_keys tool (main → renderer "terminal.sendKeys" request).
 */

export interface TerminalKeySendRequest {
  sessionId: string;
  /** terminal_send_keys actions (validated by domain/terminalKeyCodec). */
  actions: unknown;
  keyDelayMs?: number;
}

export type TerminalKeySendResult =
  /** `echo`: how the actions were read, e.g. `"yes" Enter Down×2`. */
  | { ok: true; sent: number; echo: string }
  | { ok: false; code?: string; error: string; sent?: number };

/** `signal` aborts when the chat that asked for the keys is stopped. */
export type TerminalKeySender = (request: TerminalKeySendRequest, signal: AbortSignal) => Promise<TerminalKeySendResult>;

const senders = new Map<string, TerminalKeySender>();
const inFlight = new Map<string, AbortController>();

export function registerTerminalKeySender(sessionId: string, sender: TerminalKeySender): () => void {
  senders.set(sessionId, sender);
  return () => {
    if (senders.get(sessionId) === sender) senders.delete(sessionId);
  };
}

export async function sendTerminalKeys(request: TerminalKeySendRequest): Promise<TerminalKeySendResult> {
  const sender = senders.get(request.sessionId);
  if (!sender) {
    return {
      ok: false,
      code: 'TERMINAL_UNAVAILABLE',
      error: `Terminal session "${request.sessionId}" is not open in this window.`,
    };
  }
  // The main process allows one send per session, so one controller suffices.
  const controller = new AbortController();
  inFlight.set(request.sessionId, controller);
  try {
    return await sender(request, controller.signal);
  } finally {
    if (inFlight.get(request.sessionId) === controller) inFlight.delete(request.sessionId);
  }
}

/** Stop the keys still to be sent to a session (the chat was stopped). */
export function cancelTerminalKeySend(sessionId: string): boolean {
  const controller = inFlight.get(sessionId);
  controller?.abort();
  return Boolean(controller);
}
