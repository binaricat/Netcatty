import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import {
  areRdpLockKeyStatesEqual,
  createRdpLockKeySynchronizer,
  dispatchRdpKeyboardInput,
  isMacOsPlatform,
  isRdpLockKeyEvent,
  isRdpLockKeyShortcutEvent,
  readRdpLockKeyState,
  synchronizeRdpLockKeys,
  type RdpLockKeySyncSession,
} from './rdpLockKeys';

type LockKeyCall = [scrollLock: boolean, numLock: boolean, capsLock: boolean, kanaLock: boolean];

function createMockSession(options?: { shouldThrow?: boolean }) {
  const calls: LockKeyCall[] = [];
  let shouldThrow = Boolean(options?.shouldThrow);
  const session: RdpLockKeySyncSession = {
    synchronizeLockKeys(scrollLock, numLock, capsLock, kanaLock) {
      if (shouldThrow) {
        throw new Error('session closed');
      }
      calls.push([scrollLock, numLock, capsLock, kanaLock]);
    },
  };
  return {
    session,
    calls,
    setShouldThrow(value: boolean) {
      shouldThrow = value;
    },
  };
}

function makeModifierEvent(states: {
  scrollLock?: boolean;
  numLock?: boolean;
  capsLock?: boolean;
  code?: string;
  key?: string;
  ctrlKey?: boolean;
  altKey?: boolean;
  metaKey?: boolean;
  shiftKey?: boolean;
  buttons?: number;
}) {
  return {
    code: states.code,
    key: states.key,
    ctrlKey: Boolean(states.ctrlKey),
    altKey: Boolean(states.altKey),
    metaKey: Boolean(states.metaKey),
    shiftKey: Boolean(states.shiftKey),
    buttons: states.buttons,
    getModifierState(keyArg: string): boolean {
      if (keyArg === 'ScrollLock') return Boolean(states.scrollLock);
      if (keyArg === 'NumLock') return Boolean(states.numLock);
      if (keyArg === 'CapsLock') return Boolean(states.capsLock);
      return false;
    },
  };
}

test('isMacOsPlatform detects macOS from userAgentData, platform, and userAgent', () => {
  assert.equal(isMacOsPlatform({ userAgentData: { platform: 'macOS' }, platform: 'Win32' }), true);
  assert.equal(isMacOsPlatform({ userAgentData: { platform: 'Windows' }, platform: 'MacIntel' }), false);
  assert.equal(isMacOsPlatform({ userAgentData: { platform: '' }, platform: 'MacIntel' }), true);
  assert.equal(isMacOsPlatform({ platform: 'MacIntel' }), true);
  assert.equal(isMacOsPlatform({ platform: 'MacARM64' }), true);
  assert.equal(isMacOsPlatform({ platform: 'Win32' }), false);
  assert.equal(isMacOsPlatform({ platform: 'Linux x86_64' }), false);
  assert.equal(
    isMacOsPlatform({
      platform: '',
      userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/126.0.0.0',
    }),
    true,
  );
  assert.equal(
    isMacOsPlatform({
      platform: '',
      userAgent: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/126.0.0.0',
    }),
    false,
  );
  assert.equal(
    isMacOsPlatform({
      platform: '',
      userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Machine/1.0',
    }),
    false,
  );
  assert.equal(isMacOsPlatform(null), false);
  assert.equal(isMacOsPlatform({}), false);
});

test('readRdpLockKeyState reads ScrollLock, NumLock, CapsLock from DOM KeyboardEvent and MouseEvent', () => {
  const dom = new JSDOM('<!doctype html><html><body></body></html>');
  const { KeyboardEvent, MouseEvent } = dom.window;

  const keyEvent = new KeyboardEvent('keydown', {
    code: 'CapsLock',
    key: 'CapsLock',
    modifierCapsLock: true,
    modifierNumLock: true,
    modifierScrollLock: false,
  });
  assert.deepEqual(readRdpLockKeyState(keyEvent, { isMac: false }), {
    scrollLock: false,
    numLock: true,
    capsLock: true,
    kanaLock: false,
  });

  const mouseEvent = new MouseEvent('mouseenter', {
    modifierScrollLock: true,
    modifierNumLock: false,
    modifierCapsLock: true,
  });
  assert.deepEqual(readRdpLockKeyState(mouseEvent, { isMac: false }), {
    scrollLock: true,
    numLock: false,
    capsLock: true,
    kanaLock: false,
  });

  // On macOS, getModifierState('NumLock') === false is not authoritative off.
  assert.deepEqual(readRdpLockKeyState(mouseEvent, { isMac: true }), {
    scrollLock: true,
    numLock: true,
    capsLock: true,
    kanaLock: false,
  });
  assert.deepEqual(readRdpLockKeyState(mouseEvent, { isMac: true, fallbackNumLock: false }), {
    scrollLock: true,
    numLock: false,
    capsLock: true,
    kanaLock: false,
  });
  assert.deepEqual(readRdpLockKeyState(keyEvent, { isMac: true, fallbackNumLock: false }), {
    scrollLock: false,
    numLock: true,
    capsLock: true,
    kanaLock: false,
  });
  // On Windows/Linux, fallbackNumLock is ignored and the real modifier state wins.
  assert.deepEqual(readRdpLockKeyState(mouseEvent, { isMac: false, fallbackNumLock: true }), {
    scrollLock: true,
    numLock: false,
    capsLock: true,
    kanaLock: false,
  });

  assert.equal(readRdpLockKeyState(null), null);
  assert.equal(readRdpLockKeyState({}), null);
  assert.equal(
    readRdpLockKeyState({
      getModifierState() {
        throw new Error('broken event');
      },
    }),
    null,
  );
});

test('isRdpLockKeyEvent matches CapsLock, NumLock, and ScrollLock by code or key', () => {
  assert.equal(isRdpLockKeyEvent({ code: 'CapsLock', key: 'CapsLock' }), true);
  assert.equal(isRdpLockKeyEvent({ code: 'NumLock', key: 'NumLock' }), true);
  assert.equal(isRdpLockKeyEvent({ code: 'ScrollLock', key: 'ScrollLock' }), true);
  assert.equal(isRdpLockKeyEvent({ code: 'CapsLock', key: 'Process' }), true);
  assert.equal(isRdpLockKeyEvent({ code: '', key: 'CapsLock' }), true);

  assert.equal(isRdpLockKeyEvent({ code: 'ShiftLeft', key: 'Shift' }), false);
  assert.equal(isRdpLockKeyEvent({ code: 'KeyA', key: 'a' }), false);
  assert.equal(isRdpLockKeyEvent(null), false);
});

test('isRdpLockKeyShortcutEvent matches lock keys combined with Ctrl, Alt, or Meta', () => {
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'CapsLock', key: 'CapsLock', ctrlKey: true }), true);
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'CapsLock', key: 'CapsLock', altKey: true }), true);
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'CapsLock', key: 'CapsLock', metaKey: true }), true);
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'NumLock', key: 'NumLock', ctrlKey: true }), true);
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'ScrollLock', key: 'ScrollLock', ctrlKey: true }), true);

  // Bare lock keys and Shift+CapsLock stay on the authoritative Synchronize PDU path.
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'CapsLock', key: 'CapsLock' }), false);
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'NumLock', key: 'NumLock' }), false);
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'ScrollLock', key: 'ScrollLock' }), false);
  assert.equal(isRdpLockKeyShortcutEvent(makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', shiftKey: true })), false);

  // Modified non-lock keys are not lock-key shortcuts.
  assert.equal(isRdpLockKeyShortcutEvent({ code: 'KeyA', key: 'a', ctrlKey: true }), false);
  assert.equal(isRdpLockKeyShortcutEvent(null), false);
});

test('synchronizeRdpLockKeys passes arguments in IronRDP (scroll, num, caps, kana) order and honors viewOnly', () => {
  const mock = createMockSession();
  const state = {
    scrollLock: true,
    numLock: false,
    capsLock: true,
    kanaLock: false,
  };

  assert.equal(synchronizeRdpLockKeys(mock.session, state, { viewOnly: true }), false);
  assert.deepEqual(mock.calls, []);

  assert.equal(synchronizeRdpLockKeys(mock.session, state), true);
  assert.deepEqual(mock.calls, [[true, false, true, false]]);

  assert.equal(synchronizeRdpLockKeys(null, state), false);
  assert.equal(synchronizeRdpLockKeys({}, state), false);
  assert.equal(synchronizeRdpLockKeys(mock.session, null), false);

  mock.setShouldThrow(true);
  assert.equal(synchronizeRdpLockKeys(mock.session, state), false);
});

test('areRdpLockKeyStatesEqual compares all four lock flags', () => {
  const base = { scrollLock: false, numLock: true, capsLock: true, kanaLock: false };
  assert.equal(areRdpLockKeyStatesEqual(base, { ...base }), true);
  assert.equal(areRdpLockKeyStatesEqual(base, { ...base, capsLock: false }), false);
  assert.equal(areRdpLockKeyStatesEqual(base, { ...base, numLock: false }), false);
  assert.equal(areRdpLockKeyStatesEqual(base, { ...base, scrollLock: true }), false);
  assert.equal(areRdpLockKeyStatesEqual(base, { ...base, kanaLock: true }), false);
  assert.equal(areRdpLockKeyStatesEqual(base, null), false);
});

test('createRdpLockKeySynchronizer syncs after session ready, on pointer enter, and after focus', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();

  // No DOM event seen before connect: onSessionReady does not guess lock states.
  assert.equal(sync.onSessionReady(mock.session), false);
  assert.deepEqual(mock.calls, []);

  // First pointer enter after connect syncs the live state.
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ numLock: true, capsLock: true }), { force: true }),
    true,
  );
  assert.deepEqual(mock.calls, [[false, true, true, false]]);

  // Steady-state mouse moves do not spam Synchronize PDUs.
  assert.equal(
    sync.syncIfPendingFromEvent(mock.session, makeModifierEvent({ numLock: true, capsLock: true })),
    false,
  );
  assert.equal(mock.calls.length, 1);

  // Focus invalidates sync state so the next pointer move or keystroke re-syncs.
  sync.markNeedsSync();
  assert.equal(
    sync.syncIfPendingFromEvent(mock.session, makeModifierEvent({ numLock: true, capsLock: false })),
    true,
  );
  assert.deepEqual(mock.calls, [
    [false, true, true, false],
    [false, true, false, false],
  ]);

  // Subsequent pointer enter always re-syncs (force: true).
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ numLock: true, capsLock: false }), { force: true }),
    true,
  );
  assert.equal(mock.calls.length, 3);
});

test('createRdpLockKeySynchronizer syncs pre-connect observed state when session becomes ready', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();

  // Pointer enters canvas while IronRDP is still connecting (session is null).
  assert.equal(
    sync.syncFromEvent(null, makeModifierEvent({ scrollLock: false, numLock: true, capsLock: true }), { force: true }),
    false,
  );

  // Session finishes connecting: immediately syncs the last observed state.
  assert.equal(sync.onSessionReady(mock.session), true);
  assert.deepEqual(mock.calls, [[false, true, true, false]]);

  // First live event after connect still refreshes in case lock state changed during handshake.
  assert.equal(
    sync.syncIfPendingFromEvent(mock.session, makeModifierEvent({ scrollLock: false, numLock: true, capsLock: false })),
    true,
  );
  assert.deepEqual(mock.calls, [
    [false, true, true, false],
    [false, true, false, false],
  ]);
});

test('createRdpLockKeySynchronizer handles Windows, X11, and macOS CapsLock keydown/keyup timing', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();
  sync.onSessionReady(mock.session);

  // Windows: CapsLock keydown already reports capsLock=true; repeat is deduplicated; keyup confirms true.
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: true }), { force: true }),
    true,
  );
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: true }), { force: false }),
    false,
  );
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: true }), { force: true }),
    true,
  );

  // Linux X11: keydown may still report pre-toggle state (true), keyup reports post-toggle state (false).
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: true }), { force: true }),
    true,
  );
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: false }), { force: true }),
    true,
  );

  // macOS: turning CapsLock ON fires keydown (true); turning OFF fires only keyup (false).
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: true }), { force: true }),
    true,
  );
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'CapsLock', capsLock: false }), { force: true }),
    true,
  );

  assert.deepEqual(mock.calls, [
    [false, false, true, false],
    [false, false, true, false],
    [false, false, true, false],
    [false, false, false, false],
    [false, false, true, false],
    [false, false, false, false],
  ]);
});

test('createRdpLockKeySynchronizer syncs before non-lock keydown only when pending or drifted', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();
  sync.onSessionReady(mock.session);

  // First keystroke after connect syncs current state.
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'KeyA', capsLock: false })),
    true,
  );
  // Next keystroke with same state does not send a redundant PDU.
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'KeyB', capsLock: false })),
    false,
  );
  // If local lock state drifted externally, next keystroke immediately syncs.
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ code: 'KeyC', capsLock: true })),
    true,
  );
  assert.deepEqual(mock.calls, [
    [false, false, false, false],
    [false, false, true, false],
  ]);
});

test('createRdpLockKeySynchronizer honors viewOnly and recovers after session throw or reconnect', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();

  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ capsLock: true }), { viewOnly: true, force: true }),
    false,
  );
  assert.equal(sync.onSessionReady(mock.session, { viewOnly: true }), false);
  assert.equal(
    sync.syncIfPendingFromEvent(mock.session, makeModifierEvent({ capsLock: true }), { viewOnly: true }),
    false,
  );
  assert.deepEqual(mock.calls, []);

  // Leaving view-only allows syncing, and throwing session keeps sync pending for retry.
  mock.setShouldThrow(true);
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ capsLock: true }), { viewOnly: false, force: true }),
    false,
  );
  mock.setShouldThrow(false);
  assert.equal(
    sync.syncIfPendingFromEvent(mock.session, makeModifierEvent({ capsLock: true }), { viewOnly: false }),
    true,
  );
  assert.deepEqual(mock.calls, [[false, false, true, false]]);

  // Closing and reconnecting resets per-session state.
  sync.onSessionClosed();
  const nextMock = createMockSession();
  assert.equal(sync.onSessionReady(nextMock.session), true);
  assert.deepEqual(nextMock.calls, [[false, false, true, false]]);
});

test('dispatchRdpKeyboardInput uses Synchronize PDU without forwarding toggle scancodes for lock keys', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();
  const scancodesSent: Array<{ phase: 'keydown' | 'keyup'; scancode: number }> = [];

  sync.onSessionReady(mock.session);
  // Seed initial state (all lock keys off) on pointer enter.
  sync.syncFromEvent(mock.session, makeModifierEvent({ capsLock: false, numLock: false, scrollLock: false }), {
    force: true,
  });
  mock.calls.length = 0;

  // macOS turning CapsLock ON: fires only keydown; must sync without enqueuing CapsLock scancode (0x003a).
  const macCapsOn = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(macCapsOn, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(mock.calls, [[false, false, true, false]]);
  assert.deepEqual(scancodesSent, []);

  // Repeat CapsLock keydown is deduplicated and still must NOT enqueue a scancode.
  const capsRepeat = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: true }),
    {
      phase: 'keydown',
      repeat: true,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(capsRepeat, { isLockKey: true, syncedLockKeys: false, sentScancode: false });
  assert.equal(mock.calls.length, 1);
  assert.deepEqual(scancodesSent, []);

  // NumLock and ScrollLock keydown/keyup also sync authoritatively with zero scancodes forwarded.
  const numDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'NumLock', key: 'NumLock', capsLock: true, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x0045,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  const scrollUp = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'ScrollLock', key: 'ScrollLock', capsLock: true, numLock: true, scrollLock: true }),
    {
      phase: 'keyup',
      scancode: 0x0046,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  assert.deepEqual(numDown, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(scrollUp, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(scancodesSent, []);

  // macOS turning CapsLock OFF: fires only keyup; syncs false with zero scancodes forwarded.
  const macCapsOff = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: false, numLock: true, scrollLock: true }),
    {
      phase: 'keyup',
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  assert.deepEqual(macCapsOff, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(scancodesSent, []);
  assert.deepEqual(mock.calls, [
    [false, false, true, false],
    [false, true, true, false],
    [true, true, true, false],
    [true, true, false, false],
  ]);
});

test('dispatchRdpKeyboardInput forwards scancodes without syncing for Ctrl/Alt/Meta lock-key shortcuts', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();
  const scancodesSent: Array<{ phase: 'keydown' | 'keyup'; scancode: number }> = [];

  sync.onSessionReady(mock.session);
  sync.syncFromEvent(mock.session, makeModifierEvent({ capsLock: false, numLock: true, scrollLock: false }), {
    force: true,
  });
  mock.calls.length = 0;

  // Ctrl+CapsLock (Japanese IME hiragana): forward press + release scancodes, never call synchronizeLockKeys.
  const ctrlCapsDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', ctrlKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  const ctrlCapsUp = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', ctrlKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keyup',
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  assert.deepEqual(ctrlCapsDown, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(ctrlCapsUp, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(mock.calls, []);

  // Alt+CapsLock (Japanese IME katakana): forward press + release scancodes, never call synchronizeLockKeys.
  const altCapsDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', altKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  const altCapsUp = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', altKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keyup',
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  assert.deepEqual(altCapsDown, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(altCapsUp, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(mock.calls, []);

  // Meta+CapsLock, Ctrl+NumLock, and Ctrl+ScrollLock also forward scancodes without syncing.
  const metaCapsDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', metaKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  const metaCapsUp = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', metaKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keyup',
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  const ctrlNumDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'NumLock', key: 'NumLock', ctrlKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x0045,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  const ctrlScrollDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'ScrollLock', key: 'ScrollLock', ctrlKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x0046,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(metaCapsDown, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(metaCapsUp, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(ctrlNumDown, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(ctrlScrollDown, { isLockKey: true, syncedLockKeys: false, sentScancode: true });

  // Releasing Ctrl before releasing NumLock / ScrollLock still forwards the matching keyup scancode without syncing.
  const numUpAfterCtrl = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'NumLock', key: 'NumLock', ctrlKey: false, capsLock: false, numLock: true }),
    {
      phase: 'keyup',
      scancode: 0x0045,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  const scrollUpAfterCtrl = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'ScrollLock', key: 'ScrollLock', ctrlKey: false, capsLock: false, numLock: true }),
    {
      phase: 'keyup',
      scancode: 0x0046,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  assert.deepEqual(numUpAfterCtrl, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(scrollUpAfterCtrl, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(mock.calls, []);

  // viewOnly still blocks lock-key shortcuts completely.
  const blockedShortcut = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', ctrlKey: true, capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      viewOnly: true,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(blockedShortcut, { isLockKey: true, syncedLockKeys: false, sentScancode: false });

  // If lock state drifted during a shortcut, the next non-lock keydown still performs ambient sync.
  const nextKeyDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'KeyA', key: 'a', capsLock: true, numLock: true }),
    {
      phase: 'keydown',
      scancode: 0x001e,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(nextKeyDown, { isLockKey: false, syncedLockKeys: true, sentScancode: true });
  assert.deepEqual(mock.calls, [[false, true, true, false]]);

  // Subsequent bare CapsLock still uses Synchronize PDU without forwarding toggle scancodes.
  const bareCapsDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(bareCapsDown, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(mock.calls, [
    [false, true, true, false],
    [false, true, false, false],
  ]);

  assert.deepEqual(scancodesSent, [
    { phase: 'keydown', scancode: 0x003a },
    { phase: 'keyup', scancode: 0x003a },
    { phase: 'keydown', scancode: 0x003a },
    { phase: 'keyup', scancode: 0x003a },
    { phase: 'keydown', scancode: 0x003a },
    { phase: 'keyup', scancode: 0x003a },
    { phase: 'keydown', scancode: 0x0045 },
    { phase: 'keydown', scancode: 0x0046 },
    { phase: 'keyup', scancode: 0x0045 },
    { phase: 'keyup', scancode: 0x0046 },
    { phase: 'keydown', scancode: 0x001e },
  ]);
});

test('onInputsReleased clears tracked shortcut lock keys so later bare keyup syncs normally', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: true });
  const mock = createMockSession();
  const scancodesSent: Array<{ phase: 'keydown' | 'keyup'; scancode: number }> = [];

  sync.onSessionReady(mock.session);
  sync.syncFromEvent(mock.session, makeModifierEvent({ capsLock: false, numLock: false }), { force: true });
  mock.calls.length = 0;

  // Ctrl+CapsLock keydown forwards scancode and tracks CapsLock as an active shortcut press.
  const shortcutDown = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', ctrlKey: true, capsLock: true, numLock: false }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(shortcutDown, { isLockKey: true, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(mock.calls, []);

  // Blur / hidden / grab-release calls releaseAllInputs() -> onInputsReleased().
  sync.onInputsReleased();

  // Later bare CapsLock keyup (e.g. macOS turning CapsLock off) syncs via Synchronize PDU with numLock=true preserved.
  const bareCapsUp = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: false, numLock: false }),
    {
      phase: 'keyup',
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  assert.deepEqual(bareCapsUp, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(mock.calls, [[false, true, false, false]]);
  assert.deepEqual(scancodesSent, [{ phase: 'keydown', scancode: 0x003a }]);
});

test('dispatchRdpKeyboardInput preserves scancodes for ordinary keys and honors viewOnly', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const events: string[] = [];
  const session: RdpLockKeySyncSession = {
    synchronizeLockKeys(scrollLock, numLock, capsLock, kanaLock) {
      events.push(`sync:${Number(scrollLock)}${Number(numLock)}${Number(capsLock)}${Number(kanaLock)}`);
    },
  };
  sync.onSessionReady(session);

  // First ordinary keydown after connect syncs pending lock state BEFORE sending scancode.
  const keyADown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyA', key: 'a', capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      scancode: 0x001e,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(keyADown, { isLockKey: false, syncedLockKeys: true, sentScancode: true });

  // Steady-state keydown sends scancode without redundant Synchronize PDU.
  const keyBDown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyB', key: 'b', capsLock: false, numLock: true }),
    {
      phase: 'keydown',
      scancode: 0x0030,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(keyBDown, { isLockKey: false, syncedLockKeys: false, sentScancode: true });

  // Ordinary keyup forwards scancode only.
  const keyBUp = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyB', key: 'b', capsLock: false, numLock: true }),
    {
      phase: 'keyup',
      scancode: 0x0030,
      sendScancode: (scancode) => events.push(`up:${scancode}`),
    },
  );
  assert.deepEqual(keyBUp, { isLockKey: false, syncedLockKeys: false, sentScancode: true });

  // Unknown non-lock key (scancode === null) sends nothing.
  const unknownKey = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'Unidentified', key: 'Unidentified', capsLock: true }),
    {
      phase: 'keydown',
      scancode: null,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(unknownKey, { isLockKey: false, syncedLockKeys: false, sentScancode: false });

  // viewOnly blocks both lock-key sync and scancode forwarding.
  const blockedLock = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: true }),
    {
      phase: 'keydown',
      viewOnly: true,
      scancode: 0x003a,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  const blockedChar = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyC', key: 'c', capsLock: true }),
    {
      phase: 'keydown',
      viewOnly: true,
      scancode: 0x002e,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(blockedLock, { isLockKey: true, syncedLockKeys: false, sentScancode: false });
  assert.deepEqual(blockedChar, { isLockKey: false, syncedLockKeys: false, sentScancode: false });

  assert.deepEqual(events, [
    'sync:0100',
    `down:${0x001e}`,
    `down:${0x0030}`,
    `up:${0x0030}`,
  ]);
});

test('macOS NumLock normalization defaults to true and never forces remote NumLock off', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: true });
  const mock = createMockSession();
  const scancodesSent: Array<{ phase: 'keydown' | 'keyup'; scancode: number }> = [];

  // Pre-connect pointer enter on macOS reports NumLock=false; must normalize to numLock=true.
  assert.equal(
    sync.syncFromEvent(null, makeModifierEvent({ numLock: false, capsLock: false, scrollLock: false }), {
      force: true,
    }),
    false,
  );
  assert.equal(sync.onSessionReady(mock.session), true);
  assert.deepEqual(mock.calls, [[false, true, false, false]]);

  // Pointer enter after connect with NumLock=false must still synchronize numLock=true.
  assert.equal(
    sync.syncFromEvent(mock.session, makeModifierEvent({ numLock: false, capsLock: false }), { force: true }),
    true,
  );
  assert.deepEqual(mock.calls, [
    [false, true, false, false],
    [false, true, false, false],
  ]);

  // First keystroke (e.g. Numpad1 after focus change) syncs with numLock=true before scancode.
  sync.markNeedsSync();
  const numpad1Down = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'Numpad1', key: '1', numLock: false, capsLock: false }),
    {
      phase: 'keydown',
      scancode: 0x004f,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  assert.deepEqual(numpad1Down, { isLockKey: false, syncedLockKeys: true, sentScancode: true });
  assert.deepEqual(scancodesSent, [{ phase: 'keydown', scancode: 0x004f }]);

  // CapsLock ON (keydown) and OFF (keyup) on macOS preserve numLock=true and do not forward scancodes.
  const capsOn = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', numLock: false, capsLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );
  const capsOff = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', numLock: false, capsLock: false }),
    {
      phase: 'keyup',
      scancode: 0x003a,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keyup', scancode }),
    },
  );
  // Pressing Clear / NumLock on macOS (where getModifierState('NumLock') stays false) also does not force off.
  const clearKey = dispatchRdpKeyboardInput(
    sync,
    mock.session,
    makeModifierEvent({ code: 'NumLock', key: 'Clear', numLock: false, capsLock: false }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x0045,
      sendScancode: (scancode) => scancodesSent.push({ phase: 'keydown', scancode }),
    },
  );

  assert.deepEqual(capsOn, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(capsOff, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(clearKey, { isLockKey: true, syncedLockKeys: true, sentScancode: false });
  assert.deepEqual(scancodesSent, [{ phase: 'keydown', scancode: 0x004f }]);
  assert.deepEqual(mock.calls, [
    [false, true, false, false],
    [false, true, false, false],
    [false, true, false, false],
    [false, true, true, false],
    [false, true, false, false],
    [false, true, false, false],
  ]);
  // Every Synchronize PDU sent on macOS must keep num_lock=true.
  assert.equal(mock.calls.every(([, numLock]) => numLock === true), true);
});

test('macOS first keystroke without prior pointer enter defaults num_lock to true', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: true });
  const events: string[] = [];
  const session: RdpLockKeySyncSession = {
    synchronizeLockKeys(scrollLock, numLock, capsLock, kanaLock) {
      events.push(`sync:${Number(scrollLock)}${Number(numLock)}${Number(capsLock)}${Number(kanaLock)}`);
    },
  };
  sync.onSessionReady(session);

  const firstKey = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'Numpad1', key: '1', numLock: false, capsLock: false }),
    {
      phase: 'keydown',
      scancode: 0x004f,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(firstKey, { isLockKey: false, syncedLockKeys: true, sentScancode: true });
  assert.deepEqual(events, ['sync:0100', `down:${0x004f}`]);
});

test('RdpCanvasView wires lock-key synchronization on connect, focus, pointer enter, and keyboard events', () => {
  const source = readFileSync(new URL('./RdpCanvasView.tsx', import.meta.url), 'utf8');

  assert.match(
    source,
    /import \{\s*createRdpLockKeySynchronizer,\s*dispatchRdpKeyboardInput,\s*isRdpLockKeyEvent,\s*isRdpLockKeyShortcutEvent,\s*\} from '\.\/rdpLockKeys'/,
  );
  assert.match(source, /sessionRef\.current = session;\s*lockKeySync\.onSessionReady\(session, \{ viewOnly: propsRef\.current\.viewOnly \}\);/);
  assert.match(source, /lockKeySync\.onInputsReleased\(\);/);
  assert.match(source, /if \(!e\.nativeEvent\.isComposing && isLockKey && !isRdpLockKeyShortcutEvent\(e\)\)/);
  assert.match(source, /onMouseEnter=\{handleMouseEnter\}/);
  assert.match(source, /window\.addEventListener\('focus', handleWindowFocus\)/);
  assert.match(
    source,
    /source: 'canvas',[\s\S]*?return;\s*\}\s*lockKeySync\.markNeedsSync\(\);\s*void syncLocalClipboardToRdp\(\);/,
  );
  assert.match(
    source,
    /source: 'ime',[\s\S]*?return;\s*\}\s*lockKeySync\.markNeedsSync\(\);\s*void syncLocalClipboardToRdp\(\);/,
  );
  // Keyboard handlers delegate to dispatchRdpKeyboardInput so lock keys use Synchronize PDU without forwarding toggle scancodes.
  assert.match(
    source,
    /dispatchRdpKeyboardInput\(lockKeySync, sessionRef\.current, e, \{\s*phase: 'keydown',\s*viewOnly: propsRef\.current\.viewOnly,\s*repeat: e\.repeat,\s*scancode,\s*sendScancode: \(code\) => \{\s*applyDeviceEvents\(\(mod\) => \[mod\.DeviceEvent\.keyPressed\(code\)\]\);\s*\},\s*\}\);/,
  );
  assert.match(
    source,
    /dispatchRdpKeyboardInput\(lockKeySync, sessionRef\.current, e, \{\s*phase: 'keyup',\s*viewOnly: propsRef\.current\.viewOnly,\s*scancode,\s*sendScancode: \(code\) => \{\s*applyDeviceEvents\(\(mod\) => \[mod\.DeviceEvent\.keyReleased\(code\)\]\);\s*\},\s*\}\);/,
  );
  // Guard against reintroducing scancode + immediate lock-key sync on the same event.
  assert.doesNotMatch(source, /applyDeviceEvents\(\(mod\) => \[mod\.DeviceEvent\.key(?:Pressed|Released)\(scancode\)\]\);\s*if \(isLockKey\)/);
});

test('suspended IronRDP input queue preserves FIFO ordering between keystrokes and lock-key syncs', () => {
  type QueuedFastPathEvent =
    | { kind: 'scancode'; phase: 'down' | 'up'; scancode: number }
    | { kind: 'sync'; scrollLock: boolean; numLock: boolean; capsLock: boolean; kanaLock: boolean };

  // Models IronRDP's `input_events_tx` queue while `Session::run()` is paused
  // (e.g. cooperative yield in 0001-session-responsiveness.patch or reactivation).
  const inputQueue: QueuedFastPathEvent[] = [];
  const session: RdpLockKeySyncSession = {
    synchronizeLockKeys(scrollLock, numLock, capsLock, kanaLock) {
      inputQueue.push({ kind: 'sync', scrollLock, numLock, capsLock, kanaLock });
    },
  };
  const sendDown = (scancode: number) => inputQueue.push({ kind: 'scancode', phase: 'down', scancode });
  const sendUp = (scancode: number) => inputQueue.push({ kind: 'scancode', phase: 'up', scancode });

  const sync = createRdpLockKeySynchronizer({ isMac: false });
  sync.onSessionReady(session);

  // Seed initial state: CapsLock OFF, NumLock ON.
  sync.syncFromEvent(session, makeModifierEvent({ capsLock: false, numLock: true }), { force: true });

  // While consumer is suspended: type 'a', enable CapsLock, type 'b', disable CapsLock, type 'c'.
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'KeyA', key: 'a', capsLock: false, numLock: true }), {
    phase: 'keydown',
    scancode: 0x001e,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'KeyA', key: 'a', capsLock: false, numLock: true }), {
    phase: 'keyup',
    scancode: 0x001e,
    sendScancode: sendUp,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: true, numLock: true }), {
    phase: 'keydown',
    repeat: false,
    scancode: 0x003a,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'KeyB', key: 'B', capsLock: true, numLock: true }), {
    phase: 'keydown',
    scancode: 0x0030,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'KeyB', key: 'B', capsLock: true, numLock: true }), {
    phase: 'keyup',
    scancode: 0x0030,
    sendScancode: sendUp,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', capsLock: false, numLock: true }), {
    phase: 'keydown',
    repeat: false,
    scancode: 0x003a,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'KeyC', key: 'c', capsLock: false, numLock: true }), {
    phase: 'keydown',
    scancode: 0x002e,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'KeyC', key: 'c', capsLock: false, numLock: true }), {
    phase: 'keyup',
    scancode: 0x002e,
    sendScancode: sendUp,
  });

  // Also test NumLock transition: Numpad1 (digit '1') -> NumLock OFF -> Numpad1 (navigation 'End').
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'Numpad1', key: '1', capsLock: false, numLock: true }), {
    phase: 'keydown',
    scancode: 0x004f,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'NumLock', key: 'NumLock', capsLock: false, numLock: false }), {
    phase: 'keydown',
    repeat: false,
    scancode: 0x0045,
    sendScancode: sendDown,
  });
  dispatchRdpKeyboardInput(sync, session, makeModifierEvent({ code: 'Numpad1', key: 'End', capsLock: false, numLock: false }), {
    phase: 'keydown',
    scancode: 0x004f,
    sendScancode: sendDown,
  });

  // Resume suspended consumer and simulate remote Windows RDP key translation.
  let remoteCaps = false;
  let remoteNum = false;
  const remoteOutput: string[] = [];
  for (const item of inputQueue) {
    if (item.kind === 'sync') {
      remoteCaps = item.capsLock;
      remoteNum = item.numLock;
    } else if (item.phase === 'down') {
      if (item.scancode === 0x001e) remoteOutput.push(remoteCaps ? 'A' : 'a');
      if (item.scancode === 0x0030) remoteOutput.push(remoteCaps ? 'B' : 'b');
      if (item.scancode === 0x002e) remoteOutput.push(remoteCaps ? 'C' : 'c');
      if (item.scancode === 0x004f) remoteOutput.push(remoteNum ? '1' : 'End');
    }
  }

  assert.deepEqual(remoteOutput, ['a', 'B', 'c', '1', 'End']);
});

test('cross-platform JSDOM KeyboardEvent/MouseEvent smoke: Linux X11 rollover, Windows, macOS, focus/viewOnly/reconnect', () => {
  const dom = new JSDOM('<!doctype html><html><body></body></html>');
  const { KeyboardEvent, MouseEvent } = dom.window;

  // 1. Linux X11: CapsLock keydown reports pre-toggle false; rollover KeyA before keyup reports true.
  {
    const log: string[] = [];
    const session: RdpLockKeySyncSession = {
      synchronizeLockKeys(_s, num, caps) {
        log.push(`sync:num=${Number(num)},caps=${Number(caps)}`);
      },
    };
    const sync = createRdpLockKeySynchronizer({ isMac: false });
    sync.onSessionReady(session);

    sync.syncFromEvent(session, new MouseEvent('mouseenter', { modifierNumLock: true, modifierCapsLock: false }), {
      force: true,
    });
    // X11 CapsLock keydown still reports capsLock=false.
    dispatchRdpKeyboardInput(
      sync,
      session,
      new KeyboardEvent('keydown', { code: 'CapsLock', key: 'CapsLock', modifierNumLock: true, modifierCapsLock: false }),
      { phase: 'keydown', repeat: false, scancode: 0x003a, sendScancode: (sc) => log.push(`down:${sc}`) },
    );
    // Rollover KeyA pressed before CapsLock keyup already sees capsLock=true -> drift syncs BEFORE KeyA scancode.
    dispatchRdpKeyboardInput(
      sync,
      session,
      new KeyboardEvent('keydown', { code: 'KeyA', key: 'A', modifierNumLock: true, modifierCapsLock: true }),
      { phase: 'keydown', scancode: 0x001e, sendScancode: (sc) => log.push(`down:${sc}`) },
    );
    // CapsLock keyup confirms capsLock=true.
    dispatchRdpKeyboardInput(
      sync,
      session,
      new KeyboardEvent('keyup', { code: 'CapsLock', key: 'CapsLock', modifierNumLock: true, modifierCapsLock: true }),
      { phase: 'keyup', scancode: 0x003a, sendScancode: (sc) => log.push(`up:${sc}`) },
    );

    assert.deepEqual(log, [
      'sync:num=1,caps=0',
      'sync:num=1,caps=0',
      'sync:num=1,caps=1',
      `down:${0x001e}`,
      'sync:num=1,caps=1',
    ]);
  }

  // 2. macOS + focus/viewOnly/reconnect lifecycle with real JSDOM events.
  {
    const calls: LockKeyCall[] = [];
    const makeSession = (): RdpLockKeySyncSession => ({
      synchronizeLockKeys(s, n, c, k) {
        calls.push([s, n, c, k]);
      },
    });
    const session1 = makeSession();
    const sync = createRdpLockKeySynchronizer({ isMac: true });
    sync.onSessionReady(session1);

    // Focus change + mousemove syncs pending state with macOS NumLock defaulted to true.
    sync.markNeedsSync();
    assert.equal(
      sync.syncIfPendingFromEvent(session1, new MouseEvent('mousemove', { modifierCapsLock: true, modifierNumLock: false })),
      true,
    );
    // Subsequent mousemove does not spam.
    assert.equal(
      sync.syncIfPendingFromEvent(session1, new MouseEvent('mousemove', { modifierCapsLock: true, modifierNumLock: false })),
      false,
    );
    // viewOnly suppresses sync while still recording observed state.
    assert.equal(
      sync.syncFromEvent(session1, new MouseEvent('mousedown', { modifierCapsLock: false, modifierNumLock: false }), {
        viewOnly: true,
        force: true,
      }),
      false,
    );
    // Reconnect replays latest observed state (caps=false, num=true) on the new session.
    sync.onSessionClosed();
    const session2 = makeSession();
    assert.equal(sync.onSessionReady(session2), true);

    assert.deepEqual(calls, [
      [false, true, true, false],
      [false, true, false, false],
    ]);
  }
});

test('createRdpLockKeySynchronizer defers sync while modifier keys or pointer buttons are held', () => {
  const dom = new JSDOM('<!doctype html><html><body></body></html>');
  const { MouseEvent } = dom.window;
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const mock = createMockSession();
  sync.onSessionReady(mock.session);

  // Pending sync must not fire during pointer events with any modifier key held.
  for (const modInit of [
    { shiftKey: true },
    { ctrlKey: true },
    { altKey: true },
    { metaKey: true },
  ]) {
    assert.equal(
      sync.syncFromEvent(
        mock.session,
        new MouseEvent('mousedown', { ...modInit, button: 0, buttons: 1, modifierNumLock: true, modifierCapsLock: true }),
      ),
      false,
    );
    assert.equal(
      sync.syncFromEvent(
        mock.session,
        new MouseEvent('mouseenter', { ...modInit, buttons: 0, modifierNumLock: true, modifierCapsLock: true }),
        { force: true, deferWhenButtonsHeld: true },
      ),
      false,
    );
    assert.equal(
      sync.syncIfPendingFromEvent(
        mock.session,
        new MouseEvent('mousemove', { ...modInit, buttons: 0, modifierNumLock: true, modifierCapsLock: true }),
      ),
      false,
    );
  }
  assert.deepEqual(mock.calls, []);

  // mouseenter and mousemove with mouse buttons held also defer pending sync.
  assert.equal(
    sync.syncFromEvent(
      mock.session,
      new MouseEvent('mouseenter', { buttons: 1, modifierNumLock: true, modifierCapsLock: true }),
      { force: true, deferWhenButtonsHeld: true },
    ),
    false,
  );
  assert.equal(
    sync.syncIfPendingFromEvent(
      mock.session,
      new MouseEvent('mousemove', { buttons: 1, modifierNumLock: true, modifierCapsLock: true }),
    ),
    false,
  );
  assert.deepEqual(mock.calls, []);

  // Once modifiers and buttons are released, the next clean mousemove flushes the deferred sync once.
  assert.equal(
    sync.syncIfPendingFromEvent(
      mock.session,
      new MouseEvent('mousemove', { buttons: 0, modifierNumLock: true, modifierCapsLock: true }),
    ),
    true,
  );
  assert.deepEqual(mock.calls, [[false, true, true, false]]);

  // Steady-state clean mousemove and steady-state clean mousedown do not spam PDUs.
  assert.equal(
    sync.syncIfPendingFromEvent(
      mock.session,
      new MouseEvent('mousemove', { buttons: 0, modifierNumLock: true, modifierCapsLock: true }),
    ),
    false,
  );
  assert.equal(
    sync.syncFromEvent(
      mock.session,
      new MouseEvent('mousedown', { button: 0, buttons: 1, modifierNumLock: true, modifierCapsLock: true }),
    ),
    false,
  );
  assert.equal(mock.calls.length, 1);

  // Forced mouseenter with a button or modifier held marks sync pending for the next clean event.
  assert.equal(
    sync.syncFromEvent(
      mock.session,
      new MouseEvent('mouseenter', { buttons: 1, modifierNumLock: true, modifierCapsLock: true }),
      { force: true, deferWhenButtonsHeld: true },
    ),
    false,
  );
  assert.equal(mock.calls.length, 1);
  assert.equal(
    sync.syncIfPendingFromEvent(
      mock.session,
      new MouseEvent('mousemove', { buttons: 0, modifierNumLock: true, modifierCapsLock: true }),
    ),
    true,
  );
  assert.equal(mock.calls.length, 2);

  // Drift observed during Shift+Click is deferred until a clean event arrives.
  assert.equal(
    sync.syncFromEvent(
      mock.session,
      new MouseEvent('mousedown', { shiftKey: true, button: 0, buttons: 1, modifierNumLock: true, modifierCapsLock: false }),
    ),
    false,
  );
  assert.equal(mock.calls.length, 2);
  assert.equal(
    sync.syncIfPendingFromEvent(
      mock.session,
      new MouseEvent('mousemove', { buttons: 0, modifierNumLock: true, modifierCapsLock: false }),
    ),
    true,
  );
  assert.deepEqual(mock.calls, [
    [false, true, true, false],
    [false, true, true, false],
    [false, true, false, false],
  ]);
});

test('dispatchRdpKeyboardInput defers sync on modified non-lock keydowns while preserving Shift+CapsLock', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const events: string[] = [];
  const session: RdpLockKeySyncSession = {
    synchronizeLockKeys(scrollLock, numLock, capsLock, kanaLock) {
      events.push(`sync:${Number(scrollLock)}${Number(numLock)}${Number(capsLock)}${Number(kanaLock)}`);
    },
  };
  sync.onSessionReady(session);

  // Modified non-lock keydowns (Shift+ArrowDown, Ctrl+C) while sync is pending must NOT send a
  // Synchronize PDU (which would release the held modifier on Windows), and must keep sync pending.
  const arrowDown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'ArrowDown', key: 'ArrowDown', shiftKey: true, numLock: true, capsLock: false }),
    {
      phase: 'keydown',
      scancode: 0xe050,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  const ctrlC = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyC', key: 'c', ctrlKey: true, numLock: true, capsLock: false }),
    {
      phase: 'keydown',
      scancode: 0x002e,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(arrowDown, { isLockKey: false, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(ctrlC, { isLockKey: false, syncedLockKeys: false, sentScancode: true });

  // Next unmodified keydown flushes the deferred lock-key sync BEFORE its scancode.
  const cleanKeyA = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyA', key: 'a', numLock: true, capsLock: false }),
    {
      phase: 'keydown',
      scancode: 0x001e,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(cleanKeyA, { isLockKey: false, syncedLockKeys: true, sentScancode: true });

  // Shift+CapsLock remains on the authoritative Synchronize PDU path without forwarding a toggle scancode.
  const shiftCapsDown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'CapsLock', key: 'CapsLock', shiftKey: true, numLock: true, capsLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x003a,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(shiftCapsDown, { isLockKey: true, syncedLockKeys: true, sentScancode: false });

  assert.deepEqual(events, [
    `down:${0xe050}`,
    `down:${0x002e}`,
    'sync:0100',
    `down:${0x001e}`,
    'sync:0110',
  ]);
});

test('dispatchRdpKeyboardInput syncs pending/drifted lock state before initial sole modifier press, but defers repeats and multi-modifier chords', () => {
  const sync = createRdpLockKeySynchronizer({ isMac: false });
  const events: string[] = [];
  const session: RdpLockKeySyncSession = {
    synchronizeLockKeys(scrollLock, numLock, capsLock, kanaLock) {
      events.push(`sync:${Number(scrollLock)}${Number(numLock)}${Number(capsLock)}${Number(kanaLock)}`);
    },
  };
  sync.onSessionReady(session);

  // Establish initial synced state (NumLock on, CapsLock off).
  sync.syncFromEvent(session, makeModifierEvent({ numLock: true, capsLock: false }), { force: true });
  events.length = 0;

  // User switches apps, toggles CapsLock externally, returns via keyboard, and immediately types Shift+A.
  sync.markNeedsSync();
  const initialShiftDown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'ShiftLeft', key: 'Shift', shiftKey: true, numLock: true, capsLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x002a,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  const shiftedKeyA = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'KeyA', key: 'a', shiftKey: true, numLock: true, capsLock: true }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x001e,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(initialShiftDown, { isLockKey: false, syncedLockKeys: true, sentScancode: true });
  assert.deepEqual(shiftedKeyA, { isLockKey: false, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(events, [
    'sync:0110',
    `down:${0x002a}`,
    `down:${0x001e}`,
  ]);

  // Repeat ShiftLeft while sync is pending/drifted must still defer sync.
  events.length = 0;
  sync.markNeedsSync();
  const repeatShiftDown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'ShiftLeft', key: 'Shift', shiftKey: true, numLock: true, capsLock: false }),
    {
      phase: 'keydown',
      repeat: true,
      scancode: 0x002a,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(repeatShiftDown, { isLockKey: false, syncedLockKeys: false, sentScancode: true });

  // Adding a second modifier (Ctrl already held + ShiftLeft keydown) must also defer sync.
  const ctrlPlusShiftDown = dispatchRdpKeyboardInput(
    sync,
    session,
    makeModifierEvent({ code: 'ShiftLeft', key: 'Shift', ctrlKey: true, shiftKey: true, numLock: true, capsLock: false }),
    {
      phase: 'keydown',
      repeat: false,
      scancode: 0x002a,
      sendScancode: (scancode) => events.push(`down:${scancode}`),
    },
  );
  assert.deepEqual(ctrlPlusShiftDown, { isLockKey: false, syncedLockKeys: false, sentScancode: true });
  assert.deepEqual(events, [
    `down:${0x002a}`,
    `down:${0x002a}`,
  ]);
});

test('vendored IronRDP WASM includes 0007 lock-key queue patch and instantiates cleanly', async () => {
  const pkgJson = JSON.parse(
    readFileSync(new URL('../../packages/netcatty-ironrdp-wasm/package.json', import.meta.url), 'utf8'),
  ) as { ironrdp?: { patches?: string[] } };
  assert.ok(
    pkgJson.ironrdp?.patches?.includes('0007-queue-synchronize-lock-keys.patch'),
    'packages/netcatty-ironrdp-wasm/package.json must record 0007-queue-synchronize-lock-keys.patch',
  );

  const patchText = readFileSync(
    new URL('../../scripts/ironrdp-web-patches/0007-queue-synchronize-lock-keys.patch', import.meta.url),
    'utf8',
  );
  assert.match(patchText, /enqueue_lock_key_sync\(&self\.input_events_tx/);

  const wasmBytes = readFileSync(
    new URL('../../packages/netcatty-ironrdp-wasm/ironrdp_web_bg.wasm', import.meta.url),
  );
  const wasmMod = await import('../../packages/netcatty-ironrdp-wasm/ironrdp_web.js');
  wasmMod.initSync({ module: wasmBytes });
  assert.equal(typeof wasmMod.Session.prototype.synchronizeLockKeys, 'function');
  assert.equal(typeof wasmMod.Session.prototype.applyInputs, 'function');
  assert.equal(typeof wasmMod.DeviceEvent.keyPressed, 'function');
  const tx = new wasmMod.InputTransaction();
  tx.addEvent(wasmMod.DeviceEvent.keyPressed(0x001e));
  tx.free();
});

