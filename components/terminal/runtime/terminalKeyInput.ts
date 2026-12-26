import type { Terminal as XTerm } from "@xterm/xterm";
import type { Host } from "../../../domain/models";
import type { TerminalKeyEvent } from "../../../domain/terminalKeyCodec";
import type { KittyKeyboardEvent } from "./kittyKeyboardProtocol";
import { handleSerialLineModeInput } from "./serialLineInput";
import { formatSerialLocalEcho } from "./serialLocalEcho";
import { formatTelnetLocalEcho } from "./telnetLocalEcho";
import { mapTerminalBackspaceInput } from "./terminalBackspaceInput";

/**
 * One terminal_send_keys step: the legacy bytes, plus what produced them (a key
 * or typed text) so a program that negotiated the Kitty keyboard protocol can
 * be sent that encoding instead.
 */
export type TerminalKeyInput = { data: string; keyEvent?: TerminalKeyEvent; text?: true };

/** The Kitty encoders for the terminal's live keyboard mode. */
export type KittyKeyEncoder = {
  encodeKey: (event: KittyKeyboardEvent) => string | null;
  encodeText: (text: string) => string | null;
};

/**
 * Bytes for one input while the program has the Kitty keyboard protocol on, as
 * the keyboard path sends them: a key as press (and release, when the program
 * asked for event types), typed text as associated-text events when it asked
 * for every key, with line breaks as Enter. Anything the protocol leaves to
 * plain input keeps the legacy bytes.
 */
export function encodeKeyInputForKitty(
  input: TerminalKeyInput,
  kitty: KittyKeyEncoder,
  applicationCursorMode: boolean,
): string {
  if (input.keyEvent) {
    const event = { ...input.keyEvent, applicationCursorMode };
    const press = kitty.encodeKey({ ...event, type: "keydown" });
    if (press === null) return input.data;
    return press + (kitty.encodeKey({ ...event, type: "keyup" }) ?? "");
  }
  if (!input.text) return input.data;
  const enter: TerminalKeyInput = {
    data: "\r",
    keyEvent: { key: "Enter", ctrlKey: false, altKey: false, shiftKey: false, metaKey: false },
  };
  return input.data.split(/(\r)/).map((part) => {
    if (part === "\r") return encodeKeyInputForKitty(enter, kitty, applicationCursorMode);
    return part ? kitty.encodeText(part) ?? part : "";
  }).join("");
}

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
  /** Bytes for the terminal's live keyboard mode; absent or equal to `data` for legacy input. */
  encode?: (input: TerminalKeyInput) => string;
  /**
   * Serial character mode: the keyboard's tracking of the typed line, so a
   * Backspace erases a whole character on byte-oriented devices (`eraseChar`)
   * and its full width in the local echo (`cells`).
   */
  serialCharMode?: {
    backspace: () => { eraseChar?: string; cells: number };
    record: (data: string) => void;
  };
  /**
   * `sensitive`: typed at a password prompt, so logs and input interceptors
   * skip it. `serialEraseChar`: the character a Backspace erases (byte-oriented
   * serial devices).
   */
  writeToSession: (data: string, sensitive: boolean, serialEraseChar?: string) => void;
  writeToTerminal: (data: string) => void;
  notifyUserInput?: () => void;
};

/**
 * Deliver one programmatic keystroke (MCP terminal_send_keys) with the same
 * transport handling as the keyboard: serial line mode buffers until Enter,
 * serial/telnet local echo, the host's backspace mapping, password-prompt
 * sensitivity and the program's keyboard protocol. User-only side effects of
 * the keyboard path (broadcast, command history, sudo autofill) deliberately
 * do not apply.
 */
export function writeTerminalKeyInput(input: TerminalKeyInput, target: TerminalKeyInputTarget): void {
  const { data } = input;
  const sensitive = target.passwordPrompt?.current === true;
  // Submitting a line ends the password prompt, so typed text such as
  // "secret\nls\n" is secret only up to and including its first line break.
  const lineEnd = sensitive ? data.search(/[\r\n]/) : -1;
  if (lineEnd !== -1 && lineEnd < data.length - 1) {
    writeTerminalKeyInput({ ...input, data: data.slice(0, lineEnd + 1) }, target);
    writeTerminalKeyInput({ ...input, data: data.slice(lineEnd + 1) }, target);
    return;
  }
  const writeToSession = (bytes: string) => target.writeToSession(bytes, sensitive);
  if (/[\r\n]$/.test(data) && target.passwordPrompt) target.passwordPrompt.current = false;
  const bytes = target.encode ? target.encode(input) : data;
  if (bytes !== data) {
    // Keyboard-protocol sequences skip line mode and local echo, as on the
    // keyboard path.
    writeToSession(bytes);
    return;
  }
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
  const isBackspace = data === "\x7f" || data === "\b";
  const erase = isBackspace ? target.serialCharMode?.backspace() : undefined;
  target.writeToSession(mapTerminalBackspaceInput(data, target.backspaceBehavior), sensitive, erase?.eraseChar);
  target.serialCharMode?.record(data);
  const echo = target.protocol === "serial" && target.serialLocalEcho
    ? formatSerialLocalEcho(data, erase?.cells)
    : target.protocol === "telnet" && target.telnetLocalEcho
      ? formatTelnetLocalEcho(data)
      : "";
  if (echo) target.writeToTerminal(echo);
}
