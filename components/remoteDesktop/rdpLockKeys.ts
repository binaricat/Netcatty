export interface RdpLockKeyState {
  scrollLock: boolean;
  numLock: boolean;
  capsLock: boolean;
  kanaLock: boolean;
}

export interface ModifierStateEventLike {
  getModifierState?: (keyArg: string) => boolean;
  shiftKey?: boolean;
  ctrlKey?: boolean;
  altKey?: boolean;
  metaKey?: boolean;
  buttons?: number;
}

export interface LockKeyEventLike extends ModifierStateEventLike {
  code?: string;
  key?: string;
}

export interface RdpLockKeyPlatformInfo {
  platform?: string;
  userAgent?: string;
  userAgentData?: { platform?: string };
}

export interface RdpLockKeyReadOptions {
  /**
   * Override macOS detection (defaults to `isMacOsPlatform()`).
   * On macOS, Chromium reports `getModifierState('NumLock')` as `false` even
   * though numeric keypad keys produce digits, so `false` is not treated as
   * authoritative off.
   */
  isMac?: boolean;
  /**
   * NumLock value to preserve on macOS when `getModifierState('NumLock')`
   * reports `false`. Defaults to `true` so remote NumLock is not forced off.
   */
  fallbackNumLock?: boolean;
}

export interface RdpLockKeySynchronizerOptions {
  /**
   * Override macOS detection (defaults to `isMacOsPlatform()`).
   */
  isMac?: boolean;
}

export interface RdpLockKeySyncSession {
  synchronizeLockKeys?: (
    scrollLock: boolean,
    numLock: boolean,
    capsLock: boolean,
    kanaLock: boolean,
  ) => void;
}

export interface RdpLockKeySynchronizer {
  markNeedsSync: () => void;
  onSessionReady: (
    session: RdpLockKeySyncSession | null | undefined,
    options?: { viewOnly?: boolean },
  ) => boolean;
  onSessionClosed: () => void;
  onInputsReleased: () => void;
  syncFromEvent: (
    session: RdpLockKeySyncSession | null | undefined,
    event: ModifierStateEventLike | null | undefined,
    options?: {
      viewOnly?: boolean;
      force?: boolean;
      allowWhenModifiersHeld?: boolean;
      deferWhenButtonsHeld?: boolean;
    },
  ) => boolean;
  syncIfPendingFromEvent: (
    session: RdpLockKeySyncSession | null | undefined,
    event: ModifierStateEventLike | null | undefined,
    options?: {
      viewOnly?: boolean;
      allowWhenModifiersHeld?: boolean;
      deferWhenButtonsHeld?: boolean;
    },
  ) => boolean;
}

export interface RdpKeyboardDispatchOptions {
  phase: 'keydown' | 'keyup';
  viewOnly?: boolean;
  repeat?: boolean;
  scancode: number | null;
  sendScancode: (scancode: number) => void;
}

export interface RdpKeyboardDispatchResult {
  isLockKey: boolean;
  syncedLockKeys: boolean;
  sentScancode: boolean;
}

type RdpLockKeyName = 'CapsLock' | 'NumLock' | 'ScrollLock';
type ModifierKeyFamily = 'shift' | 'ctrl' | 'alt' | 'meta';

const RDP_LOCK_KEY_NAMES = new Set<string>(['CapsLock', 'NumLock', 'ScrollLock']);
const MODIFIER_FAMILY_BY_CODE = new Map<string, ModifierKeyFamily>([
  ['ShiftLeft', 'shift'],
  ['ShiftRight', 'shift'],
  ['ControlLeft', 'ctrl'],
  ['ControlRight', 'ctrl'],
  ['AltLeft', 'alt'],
  ['AltRight', 'alt'],
  ['MetaLeft', 'meta'],
  ['MetaRight', 'meta'],
]);
const MODIFIER_FAMILY_BY_KEY = new Map<string, ModifierKeyFamily>([
  ['Shift', 'shift'],
  ['Control', 'ctrl'],
  ['Alt', 'alt'],
  ['Meta', 'meta'],
]);
const activeShortcutLockKeysBySynchronizer = new WeakMap<RdpLockKeySynchronizer, Set<RdpLockKeyName>>();

function getDefaultPlatformInfo(): RdpLockKeyPlatformInfo | undefined {
  if (typeof navigator === 'undefined') {
    return undefined;
  }
  return navigator as RdpLockKeyPlatformInfo;
}

/**
 * Detects whether the current client runs on macOS using standard browser /
 * Electron renderer navigator properties, with an injectable parameter for tests.
 */
export function isMacOsPlatform(
  platformInfo: RdpLockKeyPlatformInfo | null | undefined = getDefaultPlatformInfo(),
): boolean {
  if (!platformInfo) return false;
  const uaPlatform = typeof platformInfo.userAgentData?.platform === 'string'
    ? platformInfo.userAgentData.platform.trim()
    : '';
  if (uaPlatform) {
    return /mac/i.test(uaPlatform);
  }
  const platform = typeof platformInfo.platform === 'string'
    ? platformInfo.platform.trim()
    : '';
  if (platform) {
    return /mac/i.test(platform);
  }
  const userAgent = typeof platformInfo.userAgent === 'string'
    ? platformInfo.userAgent.trim()
    : '';
  if (userAgent) {
    return /\bmac(?:intosh| os x|os)\b/i.test(userAgent);
  }
  return false;
}

function hasHeldModifierKeys(event: ModifierStateEventLike | null | undefined): boolean {
  return Boolean(event?.shiftKey || event?.ctrlKey || event?.altKey || event?.metaKey);
}

function getModifierKeyFamily(event: LockKeyEventLike | null | undefined): ModifierKeyFamily | null {
  if (!event) return null;
  if (typeof event.code === 'string') {
    const family = MODIFIER_FAMILY_BY_CODE.get(event.code);
    if (family) return family;
  }
  if (typeof event.key === 'string') {
    const family = MODIFIER_FAMILY_BY_KEY.get(event.key);
    if (family) return family;
  }
  return null;
}

function isInitialSoleModifierKeyDown(
  event: LockKeyEventLike | null | undefined,
  options: Pick<RdpKeyboardDispatchOptions, 'phase' | 'repeat'>,
): boolean {
  if (options.phase !== 'keydown' || options.repeat || !event) {
    return false;
  }
  const family = getModifierKeyFamily(event);
  if (!family) return false;
  switch (family) {
    case 'shift':
      return !event.ctrlKey && !event.altKey && !event.metaKey;
    case 'ctrl':
      return !event.shiftKey && !event.altKey && !event.metaKey;
    case 'alt':
      return !event.shiftKey && !event.ctrlKey && !event.metaKey;
    case 'meta':
      return !event.shiftKey && !event.ctrlKey && !event.altKey;
  }
}

function hasHeldPointerButtons(event: ModifierStateEventLike | null | undefined): boolean {
  return typeof event?.buttons === 'number' && event.buttons !== 0;
}

function getRdpLockKeyName(event: LockKeyEventLike | null | undefined): RdpLockKeyName | null {
  if (!event) return null;
  if (typeof event.code === 'string' && RDP_LOCK_KEY_NAMES.has(event.code)) {
    return event.code as RdpLockKeyName;
  }
  if (typeof event.key === 'string' && RDP_LOCK_KEY_NAMES.has(event.key)) {
    return event.key as RdpLockKeyName;
  }
  return null;
}

/**
 * Returns true when a keyboard event represents a lock key whose toggle state
 * needs to be synchronized with the remote RDP session.
 */
export function isRdpLockKeyEvent(event: LockKeyEventLike | null | undefined): boolean {
  return getRdpLockKeyName(event) !== null;
}

/**
 * Returns true when a lock-key event is invoked with Ctrl, Alt, or Meta held
 * (for example Ctrl+CapsLock / Alt+CapsLock in Japanese IME, or Ctrl+NumLock /
 * Ctrl+ScrollLock). Such shortcuts must forward their press/release scancodes
 * instead of being swallowed by a Synchronize PDU.
 */
export function isRdpLockKeyShortcutEvent(event: LockKeyEventLike | null | undefined): boolean {
  return (
    isRdpLockKeyEvent(event)
    && Boolean(event?.ctrlKey || event?.altKey || event?.metaKey)
  );
}

/**
 * Reads current lock-key states from a DOM KeyboardEvent or MouseEvent.
 * Returns null when the event does not expose `getModifierState`.
 *
 * On macOS, Chromium reports `getModifierState('NumLock')` as `false` because
 * macOS has no native NumLock toggle even though numeric keypad keys produce
 * digits. When `isMac` is true, `false` is not treated as authoritative off:
 * `fallbackNumLock` (defaulting to `true`) is preserved instead.
 *
 * W3C UI Events `EventModifierInit` / Chromium `getModifierState` does not
 * expose a standard Kana Lock modifier state, so `kanaLock` is always `false`.
 */
export function readRdpLockKeyState(
  event: ModifierStateEventLike | null | undefined,
  options?: RdpLockKeyReadOptions,
): RdpLockKeyState | null {
  if (!event || typeof event.getModifierState !== 'function') {
    return null;
  }
  const isMac = options?.isMac ?? isMacOsPlatform();
  try {
    const rawNumLock = Boolean(event.getModifierState('NumLock'));
    const numLock = isMac && !rawNumLock
      ? (options?.fallbackNumLock ?? true)
      : rawNumLock;
    return {
      scrollLock: Boolean(event.getModifierState('ScrollLock')),
      numLock,
      capsLock: Boolean(event.getModifierState('CapsLock')),
      kanaLock: false,
    };
  } catch {
    return null;
  }
}

export function areRdpLockKeyStatesEqual(
  a: RdpLockKeyState | null | undefined,
  b: RdpLockKeyState | null | undefined,
): boolean {
  if (!a || !b) return false;
  return (
    a.scrollLock === b.scrollLock
    && a.numLock === b.numLock
    && a.capsLock === b.capsLock
    && a.kanaLock === b.kanaLock
  );
}

/**
 * Synchronizes lock-key toggle states with the remote IronRDP session via
 * `session.synchronizeLockKeys(scroll_lock, num_lock, caps_lock, kana_lock)`.
 * Honors `viewOnly` and ignores errors when the session is unavailable or closing.
 */
export function synchronizeRdpLockKeys(
  session: RdpLockKeySyncSession | null | undefined,
  state: RdpLockKeyState | null | undefined,
  options?: { viewOnly?: boolean },
): boolean {
  if (options?.viewOnly) return false;
  if (!session || typeof session.synchronizeLockKeys !== 'function' || !state) {
    return false;
  }
  try {
    session.synchronizeLockKeys(
      state.scrollLock,
      state.numLock,
      state.capsLock,
      state.kanaLock,
    );
    return true;
  } catch {
    return false;
  }
}

/**
 * Stateful coordinator for built-in RDP lock-key synchronization across connect,
 * focus, pointer enter/move/click, and keyboard events.
 */
export function createRdpLockKeySynchronizer(
  options?: RdpLockKeySynchronizerOptions,
): RdpLockKeySynchronizer {
  const isMac = options?.isMac ?? isMacOsPlatform();
  const activeShortcutLockKeys = new Set<RdpLockKeyName>();
  let lastObserved: RdpLockKeyState | null = null;
  let lastSynced: RdpLockKeyState | null = null;
  let needsSync = true;

  const readEventState = (
    event: ModifierStateEventLike | null | undefined,
  ): RdpLockKeyState | null => {
    const fallbackNumLock = lastSynced?.numLock ?? lastObserved?.numLock ?? true;
    return readRdpLockKeyState(event, { isMac, fallbackNumLock });
  };

  const applyState = (
    session: RdpLockKeySyncSession | null | undefined,
    state: RdpLockKeyState | null,
    syncOptions?: { viewOnly?: boolean; force?: boolean; defer?: boolean },
  ): boolean => {
    if (!state) return false;
    lastObserved = state;
    if (syncOptions?.viewOnly) return false;
    // Per MS-RDPBCGR (TS_SYNC_EVENT / TS_FP_SYNC_EVENT), a Synchronize PDU
    // resets the remote server's keyboard state to all keys up. Defer syncing
    // while modifier keys or pointer buttons are held so chords like
    // Shift+Click or Shift+ArrowDown are not broken.
    if (syncOptions?.defer) {
      if (syncOptions.force || !areRdpLockKeyStatesEqual(lastSynced, state)) {
        needsSync = true;
      }
      return false;
    }
    if (!session) return false;
    if (!syncOptions?.force && !needsSync && areRdpLockKeyStatesEqual(lastSynced, state)) {
      return false;
    }
    const synced = synchronizeRdpLockKeys(session, state, syncOptions);
    if (synced) {
      lastSynced = state;
      needsSync = false;
    }
    return synced;
  };

  const synchronizer: RdpLockKeySynchronizer = {
    markNeedsSync() {
      needsSync = true;
    },

    onSessionReady(session, readyOptions) {
      activeShortcutLockKeys.clear();
      lastSynced = null;
      needsSync = true;
      if (!lastObserved || readyOptions?.viewOnly) {
        return false;
      }
      const synced = synchronizeRdpLockKeys(session, lastObserved, readyOptions);
      if (synced) {
        lastSynced = lastObserved;
      }
      // Keep needsSync=true so the first live DOM event after connect refreshes
      // in case local lock keys changed while connecting.
      needsSync = true;
      return synced;
    },

    onSessionClosed() {
      activeShortcutLockKeys.clear();
      lastSynced = null;
      needsSync = true;
    },

    onInputsReleased() {
      activeShortcutLockKeys.clear();
    },

    syncFromEvent(session, event, syncOptions) {
      const state = readEventState(event);
      const defer = (
        (!syncOptions?.allowWhenModifiersHeld && hasHeldModifierKeys(event))
        || (Boolean(syncOptions?.deferWhenButtonsHeld) && hasHeldPointerButtons(event))
      );
      return applyState(session, state, {
        viewOnly: syncOptions?.viewOnly,
        force: syncOptions?.force,
        defer,
      });
    },

    syncIfPendingFromEvent(session, event, syncOptions) {
      if (!needsSync) return false;
      const state = readEventState(event);
      const defer = (
        (!syncOptions?.allowWhenModifiersHeld && hasHeldModifierKeys(event))
        || (syncOptions?.deferWhenButtonsHeld !== false && hasHeldPointerButtons(event))
      );
      return applyState(session, state, {
        viewOnly: syncOptions?.viewOnly,
        force: true,
        defer,
      });
    },
  };

  activeShortcutLockKeysBySynchronizer.set(synchronizer, activeShortcutLockKeys);
  return synchronizer;
}

/**
 * Coordinates lock-key synchronization and scancode forwarding for a single
 * RDP keyboard event.
 *
 * For bare `CapsLock`, `NumLock`, and `ScrollLock` events, the Synchronize PDU
 * is authoritative: we invoke `synchronizeLockKeys` (which IronRDP serializes
 * onto `input_events_tx` in FIFO order alongside `applyInputs()` scancodes)
 * and do NOT forward the toggle scancode, preventing double-toggles on Windows
 * or stuck key-down state from macOS's asymmetric CapsLock keydown/keyup events.
 *
 * When a lock key is used as a modified shortcut (Ctrl / Alt / Meta held, such
 * as Ctrl+CapsLock or Alt+CapsLock in Japanese IME), press/release scancodes
 * are forwarded as before and `synchronizeLockKeys` is NOT called on that same
 * event. Subsequent non-lock events still perform ambient/pending lock-state
 * synchronization if needed.
 *
 * For all other keys, preserves existing scancode press/release forwarding and
 * syncs pending or drifted lock state before `keydown` scancodes.
 */
export function dispatchRdpKeyboardInput(
  synchronizer: RdpLockKeySynchronizer,
  session: RdpLockKeySyncSession | null | undefined,
  event: LockKeyEventLike | null | undefined,
  options: RdpKeyboardDispatchOptions,
): RdpKeyboardDispatchResult {
  const lockKeyName = getRdpLockKeyName(event);
  const isLockKey = lockKeyName !== null;
  if (options.viewOnly) {
    return { isLockKey, syncedLockKeys: false, sentScancode: false };
  }

  if (lockKeyName !== null) {
    const activeShortcuts = activeShortcutLockKeysBySynchronizer.get(synchronizer);
    const isShortcutChord = isRdpLockKeyShortcutEvent(event);
    const wasShortcutPressed = options.phase === 'keyup' && Boolean(activeShortcuts?.has(lockKeyName));
    if (isShortcutChord || wasShortcutPressed) {
      if (options.phase === 'keyup') {
        activeShortcuts?.delete(lockKeyName);
      }
      if (options.scancode === null) {
        return { isLockKey: true, syncedLockKeys: false, sentScancode: false };
      }
      options.sendScancode(options.scancode);
      if (options.phase === 'keydown') {
        activeShortcuts?.add(lockKeyName);
      }
      return { isLockKey: true, syncedLockKeys: false, sentScancode: true };
    }

    const syncedLockKeys = synchronizer.syncFromEvent(session, event, {
      viewOnly: options.viewOnly,
      force: options.phase === 'keyup' || !options.repeat,
      allowWhenModifiersHeld: true,
    });
    return { isLockKey: true, syncedLockKeys, sentScancode: false };
  }

  if (options.scancode === null) {
    return { isLockKey: false, syncedLockKeys: false, sentScancode: false };
  }

  const syncedLockKeys = options.phase === 'keydown'
    ? synchronizer.syncFromEvent(session, event, {
      viewOnly: options.viewOnly,
      allowWhenModifiersHeld: isInitialSoleModifierKeyDown(event, options),
    })
    : false;
  options.sendScancode(options.scancode);
  return { isLockKey: false, syncedLockKeys, sentScancode: true };
}
