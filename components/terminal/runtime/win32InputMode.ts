import type { Terminal as XTerm } from "@xterm/xterm";

import type { KittyKeyboardEvent } from "./kittyKeyboardProtocol";

/**
 * Unassigned/sentinel Win32 virtual key codes injected by clipboard managers
 * (e.g. KwikPaste 0xE8, TieZ/PowerToys 0xFF) and AutoHotkey menu-masking
 * scripts (0x07, 0xE8, 0xFF) to suppress Win/Alt menu activation, plus VK 0x00.
 *
 * In ConPTY Win32 input mode, xterm.js falls back to `event.keyCode` when
 * `event.code === ""` and emits `CSI <vk>;0;0;..._`, which PowerShell's
 * PSReadLine misinterprets as stray characters (PowerShell/PSReadLine#2036, #4861).
 */
const WIN32_SYNTHETIC_DUMMY_KEY_CODES = new Set([0x00, 0x07, 0xe8, 0xff]);

export const isWin32SyntheticDummyKeyEvent = (
  event: Pick<KeyboardEvent, "key" | "code"> & { keyCode?: number },
): boolean => (
  event.key === "Unidentified"
  && event.code === ""
  && typeof event.keyCode === "number"
  && WIN32_SYNTHETIC_DUMMY_KEY_CODES.has(event.keyCode)
);

export const dispatchWin32InputModeEvent = (
  term: Pick<XTerm, "textarea">,
  event: KittyKeyboardEvent,
): boolean => {
  const textarea = term.textarea;
  const KeyboardEventConstructor = textarea?.ownerDocument.defaultView?.KeyboardEvent;
  if (!textarea || !KeyboardEventConstructor) return false;

  const syntheticEvent = new KeyboardEventConstructor(event.type ?? "keydown", {
    key: event.key,
    code: event.code,
    location: event.location,
    repeat: event.repeat,
    isComposing: event.isComposing,
    shiftKey: event.shiftKey,
    altKey: event.altKey,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    bubbles: true,
    cancelable: true,
  });
  if (event.keyCode !== undefined && syntheticEvent.keyCode !== event.keyCode) {
    Object.defineProperty(syntheticEvent, "keyCode", { value: event.keyCode });
  }
  if (event.getModifierState) {
    Object.defineProperty(syntheticEvent, "getModifierState", {
      value: (key: string) => event.getModifierState?.(key) === true,
    });
  }

  // xterm's internal CoreBrowserTerminal focuses its textarea for key-up
  // events. A broadcast is transport, not user focus navigation, so suppress
  // that synchronous DOM focus side effect while the target encodes the event.
  const ownFocus = Object.getOwnPropertyDescriptor(textarea, "focus");
  Object.defineProperty(textarea, "focus", {
    value: () => undefined,
    configurable: true,
  });
  try {
    textarea.dispatchEvent(syntheticEvent);
  } finally {
    if (ownFocus) Object.defineProperty(textarea, "focus", ownFocus);
    else delete (textarea as HTMLTextAreaElement & { focus?: () => void }).focus;
  }
  return true;
};
