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

export type TerminalKeySender = (request: TerminalKeySendRequest) => Promise<TerminalKeySendResult>;

const senders = new Map<string, TerminalKeySender>();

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
  return sender(request);
}
