/**
 * CJK IMEs (notably Sogou on macOS) often emit a keydown whose `event.key` is
 * still the half-width ASCII punctuation, then commit the full-width glyph via
 * an `input`/`insertText` event. xterm.js sends the keydown character and then
 * drops the input event because `_keyDownSeen` is set — so the PTY receives
 * "," instead of "，".
 * macOS Pinyin halfwidth mode does the inverse: keydown reports "，" but
 * insertText commits "," (#4653).
 *
 * Defer those keydowns to the following insertText. If no remap arrives before
 * keyup/blur, the original key is flushed. Composition (keyCode 229 /
 * isComposing) stays on xterm's CompositionHelper path.
 *
 * The deferral must never outlive the keystroke it was armed for: Windows IMEs
 * report `Process` / keyCode 229 as the keyup of a key they consumed (or drop
 * the keyup), so a deferral flushed only on an exact key match stayed armed and
 * blocked typed input from then on (#3103). Any real key release, and any later
 * unrelated keydown, now ends the deferral.
 */

export type ImeTextInputKeyEvent = {
  type?: string;
  key: string;
  code?: string;
  keyCode?: number;
  shiftKey?: boolean;
  altKey?: boolean;
  ctrlKey?: boolean;
  metaKey?: boolean;
  isComposing?: boolean;
};

export type ImeTextInputEvent = Pick<InputEvent, "data" | "inputType">;

/** Printable ASCII punctuation IMEs commonly remap to full-width forms. */
const ASCII_PUNCTUATION_RE = /^[\x21-\x2f\x3a-\x40\x5b-\x60\x7b-\x7e]$/;

/** Single Unicode punctuation glyphs, including CJK and full-width forms. */
const UNICODE_PUNCTUATION_RE = /^\p{P}$/u;

export function isAsciiPunctuationKey(key: string): boolean {
  return ASCII_PUNCTUATION_RE.test(key);
}

export function shouldDeferKeyDownForImeTextInput(
  event: ImeTextInputKeyEvent,
): boolean {
  if (event.type !== undefined && event.type !== "keydown") return false;
  if (event.isComposing === true || event.keyCode === 229) return false;
  if (event.altKey || event.ctrlKey || event.metaKey) return false;
  return isAsciiPunctuationKey(event.key) ||
    (event.key.charCodeAt(0) > 0x7f && UNICODE_PUNCTUATION_RE.test(event.key));
}

/**
 * Linux IMEs (fcitx + Sogou/Pinyin with inline preedit off) commit the
 * highlighted candidate when digit 1-9 or Space is pressed, but Chromium
 * dispatches the raw keydown first (#6036). For digits xterm sends "2" and
 * preventDefaults; for Space the same happens whenever a Kitty keyboard
 * protocol is active (a TUI such as herdr negotiates flags=7): Netcatty's own
 * encoder turns Space into CSI-u under report-all, and xterm's native Kitty
 * evaluator (used when that setting is off) sends Space straight from the
 * keydown for any non-zero flag set. Either way the browser then drops the
 * IME's Char event and the candidate is lost. Defer the key like punctuation:
 * insertText then commits the candidate (the IME's keypress is blocked by the
 * deferred physical code) and keyup flushes the raw key when no commit follows.
 * Digits are deferred on Linux only, and Space only on Linux when a Kitty path
 * would otherwise consume its keydown, so macOS/Windows entry and plain-shell
 * spaces keep their keydown latency.
 */
export function shouldDeferCandidateSelectionKeyDownForLinuxIme(
  event: ImeTextInputKeyEvent,
  isLinux: boolean,
  kittyConsumesSpaceKeyDown = false,
): boolean {
  if (!isLinux) return false;
  if (event.type !== undefined && event.type !== "keydown") return false;
  if (event.isComposing === true || event.keyCode === 229) return false;
  if (event.altKey || event.ctrlKey || event.metaKey) return false;
  if (
    kittyConsumesSpaceKeyDown &&
    !event.shiftKey &&
    event.key === " " &&
    (event.code === undefined || event.code === "Space")
  ) {
    return true;
  }
  // NumLock-off navigation still carries a Numpad1-9 physical code.
  return isAsciiDigitKey(event.key);
}

/** Key releases that carry no keystroke of their own. */
const MODIFIER_ONLY_KEY_RE =
  /^(Shift|Control|Alt|Meta|CapsLock|NumLock|ScrollLock|Hyper|Super|Fn|FnLock|Symbol|SymbolLock)$/;

export function isModifierOnlyKey(key: string): boolean {
  return MODIFIER_ONLY_KEY_RE.test(key);
}

/**
 * DOM keys that stand in for a key the IME consumed, mirroring the non-text
 * DOM keys the Kitty encoder already refuses to send as text.
 */
const IME_SENTINEL_KEYS = new Set(["Dead", "Process", "Unidentified", "Compose"]);

export function isImeSentinelKeyUp(event: ImeTextInputKeyEvent): boolean {
  if (event.type !== undefined && event.type !== "keyup") return false;
  return event.keyCode === 229 || IME_SENTINEL_KEYS.has(event.key);
}

/**
 * A deferred punctuation keystroke is over once any real key release arrives.
 * The IME remap (insertText) is dispatched before keyup, so a release means the
 * IME did not remap the key and the ASCII character must be flushed.
 *
 * The release key cannot be matched exactly: Windows IMEs report `Process` /
 * keyCode 229 as the release of a key they consumed, and some drop the release
 * entirely. Requiring an exact key match left the deferral armed, and the
 * armed deferral then blocked input (#3103). Composing releases are excluded —
 * an active composition still owns the keystroke and resolves it via
 * insertText.
 */
export function shouldFlushDeferredImeTextInputOnKeyUp(
  deferredKey: string | null | undefined,
  event: ImeTextInputKeyEvent,
): boolean {
  if (!deferredKey) return false;
  if (event.type !== undefined && event.type !== "keyup") return false;
  if (event.isComposing === true) return false;
  if (event.altKey || event.ctrlKey || event.metaKey) return false;
  return !isModifierOnlyKey(event.key);
}

/**
 * A deferral that outlived its own keystroke is stale — the IME swallowed the
 * release. Flush it when a new, unmodified, non-composing keydown for a
 * different key arrives so the pending ASCII character still reaches the PTY.
 * A same-key keydown is auto-repeat (or a second IME attempt) and keeps
 * re-arming instead.
 */
export function shouldFlushStaleDeferredImeTextInput(
  deferredKey: string | null | undefined,
  event: ImeTextInputKeyEvent,
): boolean {
  if (!deferredKey) return false;
  if (event.type !== undefined && event.type !== "keydown") return false;
  if (event.isComposing === true || event.keyCode === 229) return false;
  if (event.altKey || event.ctrlKey || event.metaKey) return false;
  if (isModifierOnlyKey(event.key)) return false;
  return event.key !== deferredKey;
}

/**
 * A modified keydown is a command (Ctrl+C, Alt+…), not the continuation of the
 * lost punctuation keystroke: flushing there would inject the ASCII character
 * in front of the interrupt or shortcut. Drop the stale deferral instead — the
 * keystroke was already lost to the IME.
 */
export function shouldDiscardStaleDeferredImeTextInput(
  deferredKey: string | null | undefined,
  event: ImeTextInputKeyEvent,
): boolean {
  if (!deferredKey) return false;
  if (event.type !== undefined && event.type !== "keydown") return false;
  if (event.isComposing === true || event.keyCode === 229) return false;
  return Boolean(event.altKey || event.ctrlKey || event.metaKey);
}

/**
 * How the keyup that ends a deferral relates to the deferred key.
 * - `deferred`: an IME sentinel stood in for the deferred key, so the paired
 *   release must be encoded from the deferred physical key.
 * - `own`: the release belongs to the deferred key itself (matched key or
 *   physical code), so it already pairs the press the flush emitted.
 * - `unrelated`: another held key was released; it keeps its own identity and
 *   the deferred press needs a separate synthesized release.
 */
export type DeferredKeyupReleaseMode = "deferred" | "own" | "unrelated";

export function resolveDeferredKeyupRelease(
  deferredKey: string | null | undefined,
  deferredCode: string | null | undefined,
  event: ImeTextInputKeyEvent,
): DeferredKeyupReleaseMode {
  if (!deferredKey) return "own";
  if (event.type !== undefined && event.type !== "keyup") return "own";
  if (event.altKey || event.ctrlKey || event.metaKey) return "own";
  if (isModifierOnlyKey(event.key)) return "own";
  if (event.key === deferredKey) return "own";
  if (event.code && deferredCode && event.code === deferredCode) return "own";
  if (isImeSentinelKeyUp(event)) return "deferred";
  return "unrelated";
}

export function shouldBlockKeyPressForImeTextInput(
  deferredKey: string | null | undefined,
  event: ImeTextInputKeyEvent,
  deferredKeyCode?: number | null,
  deferredCode?: string | null,
): boolean {
  if (!deferredKey || event.type !== "keypress") return false;
  // Composition keypresses carry no committable character on this path.
  if (event.isComposing === true || event.keyCode === 229) return true;
  // Only the deferred keystroke itself is suppressed. Blocking every keypress
  // while armed turned one stale deferral into a terminal that ignored all
  // typed input (#3103).
  //
  // Linux fcitx (Sogou) forwards the remap as a keypress whose `key`/`keyCode`
  // are already the full-width glyph: keydown "," (code Comma, 188) is deferred,
  // then keypress "，" arrives with keyCode 65292 on the same physical code
  // before the insertText commit. Matching the code keeps that keypress from
  // reaching xterm while insertText still delivers the glyph once.
  return (
    event.key === deferredKey ||
    (deferredKeyCode != null && event.keyCode === deferredKeyCode) ||
    (deferredCode != null && event.code === deferredCode)
  );
}

export function shouldCommitDeferredImeTextInput(
  deferredKey: string | null | undefined,
  event: ImeTextInputEvent,
): event is ImeTextInputEvent & { data: string } {
  return (
    Boolean(deferredKey) &&
    event.inputType === "insertText" &&
    typeof event.data === "string" &&
    event.data.length > 0
  );
}

/** Bare ASCII digits that Linux IMEs also use as candidate selection keys. */
const ASCII_DIGIT_RE = /^[1-9]$/;

export function isAsciiDigitKey(key: string): boolean {
  return ASCII_DIGIT_RE.test(key);
}

/** Space, which Linux IMEs also use to confirm the first candidate. */
export function isSpaceKey(key: string): boolean {
  return key === " ";
}

/**
 * True when insertText kept the deferred ASCII key (no CJK remap).
 * Those commits must not use Kitty composition encoding — under report-all
 * that emits unidentified CSI 0 u and drops press/release.
 */
export function isUnchangedDeferredImeTextInput(
  deferredKey: string | null | undefined,
  text: string,
): boolean {
  return deferredKey != null &&
    (
      isAsciiPunctuationKey(deferredKey) ||
      isAsciiDigitKey(deferredKey) ||
      isSpaceKey(deferredKey)
    ) &&
    text === deferredKey;
}


/** Keep native CSI-u for an unchanged key. xterm still owns its keyup. */
export function deferredNativeKittySequence(term: unknown, event: KeyboardEvent): string | null {
  const service = (term as {
    _core?: { _keyboardService?: {
      useKitty: boolean;
      useWin32InputMode: boolean;
      evaluateKeyDown?: (key: KeyboardEvent) => { key?: string };
    } };
  })._core?._keyboardService;
  if (!service?.useKitty || service.useWin32InputMode) return null;
  const sequence = service.evaluateKeyDown?.(event).key;
  return sequence?.startsWith("\x1b[") ? sequence : null;
}
