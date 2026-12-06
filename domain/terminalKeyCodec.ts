/**
 * Validates and encodes terminal_send_keys actions into terminal input.
 *
 * Actions mirror remote_desktop_act (domain/remoteDesktopActionCodec.ts):
 *   { type: "type", text }            typed exactly, case kept
 *   { type: "key", key, repeat? }     key or chord, same names as remote_desktop_act
 *   { type: "wait", ms }              fixed pause
 * Key names are parsed by the shared parseKeyChord, so both tools accept the
 * same vocabulary (case-insensitive, with aliases such as Esc/Escape, Up/ArrowUp).
 *
 * Bytes follow xterm defaults so the program sees what a real keypress sends,
 * including CSI modifier parameters for Shift/Alt/Ctrl + navigation keys.
 * Unmodified arrows/Home/End carry both cursor-mode forms; the sender picks one
 * when the key is sent, since a program can switch modes mid-call (DECCKM).
 *
 * Zero I/O, zero React/DOM imports.
 */

import { parseKeyChord, type ParsedKeyChord } from './remoteDesktopActionCodec';

const TERMINAL_ACTIONS_MAX = 32;
export const TERMINAL_ACTIONS_MAX_TEXT_CHARS = 4096;
const TERMINAL_ACTIONS_MAX_REPEAT = 50;
const TERMINAL_ACTIONS_MAX_WAIT_MS = 3000;
const TERMINAL_ACTIONS_MAX_TOTAL_WAIT_MS = 10_000;
const TERMINAL_ACTIONS_MAX_KEY_DELAY_MS = 500;
/** Upper bound on one call's pacing (waits + key delays), keeps sends short. */
const TERMINAL_ACTIONS_MAX_DURATION_MS = 15_000;
const ECHO_TEXT_MAX_CHARS = 32;

/**
 * A key as a DOM KeyboardEvent would describe it, so the terminal can encode it
 * for a keyboard protocol the program negotiated (Kitty) instead of `data`.
 */
export interface TerminalKeyEvent {
  key: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

export type TerminalKeyStep =
  /**
   * Bytes to write, as the keyboard sends them (the host's backspace mapping
   * applies on write). `applicationData` replaces them while the program has
   * application cursor keys on (xterm `term.modes.applicationCursorKeysMode`).
   * `keyEvent` is set for key actions, `text` for typed text.
   */
  | { kind: 'data'; data: string; applicationData?: string; keyEvent?: TerminalKeyEvent; text?: true }
  /** Ctrl+C: delivered through the terminal's interrupt path like a real Ctrl+C. */
  | { kind: 'interrupt'; keyEvent?: TerminalKeyEvent }
  | { kind: 'wait'; ms: number };

export interface TerminalKeyEncodeOptions {
  /** Pause between sent steps; counted against the duration cap. */
  keyDelayMs?: number;
}

export type TerminalActionsParseResult =
  /** `keyDelayMs`: the clamped pause to apply between sent steps. */
  | { ok: true; steps: TerminalKeyStep[]; echo: string; keyDelayMs: number }
  | { ok: false; error: string };

// Final byte for CSI 1;<mod><final> and for unmodified CSI/SS3 forms.
const CURSOR_FINAL: Readonly<Record<string, string>> = {
  ArrowUp: 'A',
  ArrowDown: 'B',
  ArrowRight: 'C',
  ArrowLeft: 'D',
  Home: 'H',
  End: 'F',
};

// CSI <code>~ keys.
const TILDE_CODE: Readonly<Record<string, number>> = {
  Insert: 2,
  Delete: 3,
  PageUp: 5,
  PageDown: 6,
  F5: 15,
  F6: 17,
  F7: 18,
  F8: 19,
  F9: 20,
  F10: 21,
  F11: 23,
  F12: 24,
};

// F1-F4 use SS3 P-S unmodified and CSI 1;<mod>P-S modified.
const F1_TO_F4_FINAL: Readonly<Record<string, string>> = { F1: 'P', F2: 'Q', F3: 'R', F4: 'S' };

const CTRL_SYMBOLS: Readonly<Record<string, string>> = {
  '@': '\x00',
  '[': '\x1b',
  '\\': '\x1c',
  ']': '\x1d',
  '^': '\x1e',
  '_': '\x1f',
  '?': '\x7f',
};

type Encoded = { ok: true; step: TerminalKeyStep } | { ok: false; error: string };

function noEncoding(key: string): Encoded {
  return { ok: false, error: `key "${key}" has no terminal encoding. Use Enter, Tab, Esc, Backspace, Space, arrows, Home, End, PageUp, PageDown, Insert, Delete, F1-F12, a character, or Ctrl/Alt/Shift combinations of these.` };
}

/** xterm modifier parameter: 1 + Shift(1) + Alt(2) + Ctrl(4). */
function modifierParam(chord: ParsedKeyChord): number {
  let value = 1;
  if (chord.modifiers.includes('shift')) value += 1;
  if (chord.modifiers.includes('alt') || chord.modifiers.includes('meta')) value += 2;
  if (chord.modifiers.includes('ctrl')) value += 4;
  return value;
}

function encodeChord(rawKey: string, chord: ParsedKeyChord): Encoded {
  const { mainKey } = chord;
  const ctrl = chord.modifiers.includes('ctrl');
  const shift = chord.modifiers.includes('shift');
  const alt = chord.modifiers.includes('alt') || chord.modifiers.includes('meta');
  const modified = chord.modifiers.length > 0;
  const altPrefix = alt ? '\x1b' : '';
  const data = (value: string): Encoded => ({ ok: true, step: { kind: 'data', data: value } });

  const cursorFinal = CURSOR_FINAL[mainKey];
  if (cursorFinal) {
    if (modified) return data(`\x1b[1;${modifierParam(chord)}${cursorFinal}`);
    return { ok: true, step: { kind: 'data', data: `\x1b[${cursorFinal}`, applicationData: `\x1bO${cursorFinal}` } };
  }
  const tildeCode = TILDE_CODE[mainKey];
  if (tildeCode !== undefined) {
    return data(modified ? `\x1b[${tildeCode};${modifierParam(chord)}~` : `\x1b[${tildeCode}~`);
  }
  const fFinal = F1_TO_F4_FINAL[mainKey];
  if (fFinal) return data(modified ? `\x1b[1;${modifierParam(chord)}${fFinal}` : `\x1bO${fFinal}`);

  switch (mainKey) {
    case 'Enter':
      return data(`${altPrefix}\r`);
    case 'Tab':
      return data(shift ? `${altPrefix}\x1b[Z` : `${altPrefix}\t`);
    case 'Escape':
      return data(`${altPrefix}\x1b`);
    case 'Backspace':
      return data(ctrl ? `${altPrefix}\x08` : `${altPrefix}\x7f`);
    case 'Space':
      return data(ctrl ? `${altPrefix}\x00` : `${altPrefix} `);
    default:
      break;
  }

  if ([...mainKey].length !== 1) return noEncoding(rawKey);
  if (ctrl) {
    if (shift) return noEncoding(rawKey);
    if (/^[a-z]$/i.test(mainKey)) {
      const letter = mainKey.toUpperCase();
      if (letter === 'C' && !alt) return { ok: true, step: { kind: 'interrupt' } };
      return data(`${altPrefix}${String.fromCharCode(letter.charCodeAt(0) - 64)}`);
    }
    const symbol = CTRL_SYMBOLS[mainKey];
    return symbol === undefined ? noEncoding(rawKey) : data(`${altPrefix}${symbol}`);
  }
  if (shift) {
    if (!/^[a-z]$/i.test(mainKey)) return noEncoding(rawKey);
    return data(`${altPrefix}${mainKey.toUpperCase()}`);
  }
  if (alt) return data(`\x1b${mainKey}`);
  // A bare one-character key keeps the case the caller wrote ("A" types A).
  const trimmed = rawKey.trim();
  return data([...trimmed].length === 1 ? trimmed : mainKey);
}

function keyEventFor(rawKey: string, chord: ParsedKeyChord): TerminalKeyEvent {
  const has = (modifier: ParsedKeyChord['modifiers'][number]) => chord.modifiers.includes(modifier);
  let key = chord.mainKey === 'Space' ? ' ' : chord.mainKey;
  let shiftKey = has('shift');
  if (/^[a-z]$/i.test(key)) {
    const bare = rawKey.trim();
    // A bare letter keeps the case written ("Q" is Shift+q); with modifiers the
    // DOM reports the letter in the case Shift gives it.
    if (chord.modifiers.length === 0 && /^[a-z]$/i.test(bare)) {
      key = bare;
      shiftKey = bare !== bare.toLowerCase();
    } else {
      key = shiftKey ? key.toUpperCase() : key.toLowerCase();
    }
  }
  return { key, ctrlKey: has('ctrl'), altKey: has('alt'), shiftKey, metaKey: has('meta') };
}

/** Encode one key spec, e.g. "Enter", "Ctrl+C", "Shift+Tab", "Down". */
export function encodeTerminalKey(rawKey: string): Encoded {
  const chord = parseKeyChord(rawKey);
  if (!chord) return { ok: false, error: `unrecognized key "${rawKey}".` };
  if (['Ctrl', 'Alt', 'Shift', 'Meta'].includes(chord.mainKey)) {
    return { ok: false, error: `key "${rawKey}" is only a modifier; combine it, e.g. "Ctrl+C".` };
  }
  const encoded = encodeChord(rawKey, chord);
  if (encoded.ok === false || encoded.step.kind === 'wait') return encoded;
  return { ok: true, step: { ...encoded.step, keyEvent: keyEventFor(rawKey, chord) } };
}

function echoText(text: string): string {
  const shown = text.length > ECHO_TEXT_MAX_CHARS ? `${text.slice(0, ECHO_TEXT_MAX_CHARS)}…` : text;
  return JSON.stringify(shown);
}

function parseActionList(raw: unknown): { ok: true; list: unknown[] } | { ok: false; error: string } {
  let list = raw;
  if (typeof raw === 'string') {
    try {
      list = JSON.parse(raw.trim());
    } catch (err) {
      return { ok: false, error: `actions must be valid JSON: ${err instanceof Error ? err.message : 'parse error'}.` };
    }
  }
  if (!Array.isArray(list) || list.length === 0) {
    return { ok: false, error: `actions must be an array of 1-${TERMINAL_ACTIONS_MAX} actions.` };
  }
  if (list.length > TERMINAL_ACTIONS_MAX) {
    return { ok: false, error: `Too many actions (${list.length}). Maximum is ${TERMINAL_ACTIONS_MAX} per call.` };
  }
  return { ok: true, list };
}

/**
 * Validate every action before anything is sent (all or nothing) and expand
 * repeats into steps. Errors name the action: `Action #2: ...`.
 */
export function parseTerminalActions(
  raw: unknown,
  options: TerminalKeyEncodeOptions = {},
): TerminalActionsParseResult {
  const parsedList = parseActionList(raw);
  if (parsedList.ok === false) return { ok: false, error: parsedList.error };
  const list = (parsedList as { list: unknown[] }).list;

  const steps: TerminalKeyStep[] = [];
  const echo: string[] = [];
  let textChars = 0;
  let waitMs = 0;
  for (const [index, entry] of list.entries()) {
    const label = `Action #${index + 1}`;
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
      return { ok: false, error: `${label}: must be an object such as {"type":"key","key":"Enter"}.` };
    }
    const action = entry as Record<string, unknown>;
    switch (action.type) {
      case 'type': {
        if (typeof action.text !== 'string' || action.text.length === 0) {
          return { ok: false, error: `${label}: type "text" must be a non-empty string.` };
        }
        textChars += action.text.length;
        if (textChars > TERMINAL_ACTIONS_MAX_TEXT_CHARS) {
          return { ok: false, error: `${label}: text exceeds ${TERMINAL_ACTIONS_MAX_TEXT_CHARS} characters per call.` };
        }
        // Newlines become Enter (CR), like a keyboard.
        steps.push({ kind: 'data', data: action.text.replace(/\r\n|\n/g, '\r'), text: true });
        echo.push(echoText(action.text));
        break;
      }
      case 'key': {
        if (typeof action.key !== 'string' || !action.key) {
          return { ok: false, error: `${label}: key "key" must be a non-empty string.` };
        }
        const repeatRaw = action.repeat ?? 1;
        if (typeof repeatRaw !== 'number' || !Number.isInteger(repeatRaw) || repeatRaw < 1 || repeatRaw > TERMINAL_ACTIONS_MAX_REPEAT) {
          return { ok: false, error: `${label}: repeat must be an integer from 1 to ${TERMINAL_ACTIONS_MAX_REPEAT}.` };
        }
        const encoded = encodeTerminalKey(action.key);
        if (encoded.ok === false) return { ok: false, error: `${label}: ${encoded.error}` };
        for (let i = 0; i < repeatRaw; i += 1) steps.push(encoded.step);
        echo.push(repeatRaw > 1 ? `${action.key}×${repeatRaw}` : action.key);
        break;
      }
      case 'wait': {
        if (typeof action.ms !== 'number' || !Number.isFinite(action.ms) || action.ms < 0) {
          return { ok: false, error: `${label}: wait "ms" must be a non-negative number.` };
        }
        const ms = Math.min(TERMINAL_ACTIONS_MAX_WAIT_MS, Math.round(action.ms));
        waitMs += ms;
        if (waitMs > TERMINAL_ACTIONS_MAX_TOTAL_WAIT_MS) {
          return { ok: false, error: `${label}: waits total more than ${TERMINAL_ACTIONS_MAX_TOTAL_WAIT_MS} ms per call.` };
        }
        steps.push({ kind: 'wait', ms });
        echo.push(`wait${ms}ms`);
        break;
      }
      default:
        return { ok: false, error: `${label}: unsupported type "${String(action.type ?? '')}". Allowed: type, key, wait.` };
    }
  }

  const keyDelayMs = Math.max(0, Math.min(TERMINAL_ACTIONS_MAX_KEY_DELAY_MS, Math.floor(options.keyDelayMs ?? 0)));
  const sendSteps = steps.filter((step) => step.kind !== 'wait').length;
  const durationMs = waitMs + keyDelayMs * Math.max(0, sendSteps - 1);
  if (durationMs > TERMINAL_ACTIONS_MAX_DURATION_MS) {
    return { ok: false, error: `Waits and keyDelayMs add up to ${durationMs} ms; maximum is ${TERMINAL_ACTIONS_MAX_DURATION_MS} ms per call. Split the actions across calls.` };
  }
  return { ok: true, steps, echo: echo.join(' '), keyDelayMs };
}
