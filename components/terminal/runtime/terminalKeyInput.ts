import type { Terminal as XTerm } from "@xterm/xterm";
import type { Host } from "../../../domain/models";
import { handleSerialLineModeInput } from "./serialLineInput";
import { formatSerialLocalEcho } from "./serialLocalEcho";
import { formatTelnetLocalEcho } from "./telnetLocalEcho";
import { mapTerminalBackspaceInput } from "./terminalBackspaceInput";

export type TerminalKeyInputTarget = {
  protocol?: Host["protocol"];
  backspaceBehavior?: Host["backspaceBehavior"];
  serialLineMode?: boolean;
  serialLocalEcho?: boolean;
  serialLineBuffer?: { current: string };
  telnetLocalEcho?: boolean;
  /** True while a password prompt is showing; Enter ends it, as on the keyboard. */
  passwordPrompt?: { current: boolean };
  term?: XTerm | null;
  /** `sensitive`: typed at a password prompt, so logs and input interceptors skip it. */
  writeToSession: (data: string, sensitive: boolean) => void;
  writeToTerminal: (data: string) => void;
  notifyUserInput?: () => void;
};

/**
 * Deliver one programmatic keystroke (MCP terminal_send_keys) with the same
 * transport handling as the keyboard: serial line mode buffers until Enter,
 * serial/telnet local echo, the host's backspace mapping and password-prompt
 * sensitivity. User-only side effects of the keyboard path (broadcast, command
 * history, sudo autofill) deliberately do not apply.
 */
export function writeTerminalKeyInput(data: string, target: TerminalKeyInputTarget): void {
  const sensitive = target.passwordPrompt?.current === true;
  const writeToSession = (bytes: string) => target.writeToSession(bytes, sensitive);
  if ((data === "\r" || data === "\n") && target.passwordPrompt) target.passwordPrompt.current = false;
  if (target.protocol === "serial" && target.serialLineMode && target.serialLineBuffer) {
    // Buffered keys write nothing yet, so tell the auto-login detector that
    // someone took over, as the keyboard path does. Submit and Ctrl+C write.
    if (data !== "\r" && data !== "\n" && data !== "\x03") target.notifyUserInput?.();
    handleSerialLineModeInput(data, {
      bufferRef: target.serialLineBuffer,
      localEcho: target.serialLocalEcho,
      writeToSession,
      writeToTerminal: target.writeToTerminal,
      term: target.term,
    });
    return;
  }
  writeToSession(mapTerminalBackspaceInput(data, target.backspaceBehavior));
  const echo = target.protocol === "serial" && target.serialLocalEcho
    ? formatSerialLocalEcho(data)
    : target.protocol === "telnet" && target.telnetLocalEcho
      ? formatTelnetLocalEcho(data)
      : "";
  if (echo) target.writeToTerminal(echo);
}
