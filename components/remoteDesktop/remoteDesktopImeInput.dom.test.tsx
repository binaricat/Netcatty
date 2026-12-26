import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { initSync, SessionBuilder, type InputTransaction, type Session } from '@netcatty/ironrdp-wasm';
import React from 'react';
import { I18nProvider } from '../../application/i18n/I18nProvider';
import {
  createDomRenderer,
  dispatchDomEvent,
  installDomEnvironment,
  runWithAct,
} from '../test-support/renderReactDom';
import { RdpCanvasView } from './RdpCanvasView';
import type { RemoteDesktopCanvasHandle } from './remoteDesktopHelpers';
import { VncCanvasView } from './VncCanvasView';
import { X11_KEYSYM } from './vncKeymap';

type DecodedVncKey =
  | { kind: 'key'; keysym: number; down: boolean }
  | { kind: 'qemu'; keysym: number; keycode: number; down: boolean };

function decodeVncKeyFrames(frames: Uint8Array[]): DecodedVncKey[] {
  const out: DecodedVncKey[] = [];
  for (const buf of frames) {
    const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
    if (buf[0] === 0x11 && buf.byteLength === 6) {
      out.push({ kind: 'key', keysym: view.getUint32(1, false), down: buf[5] === 1 });
    } else if (buf[0] === 0x12 && buf.byteLength === 10) {
      out.push({
        kind: 'qemu',
        keysym: view.getUint32(1, false),
        keycode: view.getUint32(5, false),
        down: buf[9] === 1,
      });
    }
  }
  return out;
}

function buildS2cReady(qemuExtendedKeyEvent: boolean): ArrayBuffer {
  const json = JSON.stringify({
    width: 1280,
    height: 800,
    name: 'mint-linux',
    securityName: 'TLS',
    supports: { qemuExtendedKeyEvent },
  });
  const payload = new TextEncoder().encode(json);
  const buf = new Uint8Array(1 + payload.byteLength);
  buf[0] = 0x01;
  buf.set(payload, 1);
  return buf.buffer;
}

function installCanvasAndWsMocks(win: Window & typeof globalThis) {
  const sentFrames: Uint8Array[] = [];
  let activeSocket: MockWebSocket | null = null;

  class MockWebSocket {
    static CONNECTING = 0;
    static OPEN = 1;
    static CLOSING = 2;
    static CLOSED = 3;

    readyState = MockWebSocket.OPEN;
    binaryType = 'arraybuffer';
    onmessage: ((ev: { data: ArrayBuffer }) => void) | null = null;
    onerror: (() => void) | null = null;
    onclose: ((ev: { reason?: string }) => void) | null = null;

    constructor(public url: string) {
      activeSocket = this;
    }

    send(data: Uint8Array) {
      sentFrames.push(new Uint8Array(data));
    }

    close() {
      this.readyState = MockWebSocket.CLOSED;
    }
  }

  class MockResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  const prevWs = globalThis.WebSocket;
  const prevRo = globalThis.ResizeObserver;
  const prevFetch = globalThis.fetch;

  Object.defineProperty(globalThis, 'WebSocket', { configurable: true, writable: true, value: MockWebSocket });
  Object.defineProperty(win, 'WebSocket', { configurable: true, writable: true, value: MockWebSocket });
  Object.defineProperty(globalThis, 'ResizeObserver', { configurable: true, writable: true, value: MockResizeObserver });
  Object.defineProperty(win, 'ResizeObserver', { configurable: true, writable: true, value: MockResizeObserver });
  Object.defineProperty(globalThis, 'fetch', {
    configurable: true,
    writable: true,
    value: () => new Promise(() => {}),
  });

  Object.defineProperty(win.HTMLCanvasElement.prototype, 'getContext', {
    configurable: true,
    value: () => ({
      canvas: null,
      putImageData: () => {},
      drawImage: () => {},
      clearRect: () => {},
    }),
  });

  return {
    sentFrames,
    getSocket: () => activeSocket,
    restore() {
      Object.defineProperty(globalThis, 'WebSocket', { configurable: true, writable: true, value: prevWs });
      Object.defineProperty(globalThis, 'ResizeObserver', { configurable: true, writable: true, value: prevRo });
      Object.defineProperty(globalThis, 'fetch', { configurable: true, writable: true, value: prevFetch });
    },
  };
}

function makeKeyboardEvent(
  win: Window & typeof globalThis,
  type: 'keydown' | 'keyup',
  init: {
    key: string;
    code: string;
    shiftKey?: boolean;
    ctrlKey?: boolean;
    altKey?: boolean;
    metaKey?: boolean;
    isComposing?: boolean;
  },
): KeyboardEvent {
  const ev = new win.KeyboardEvent(type, {
    key: init.key,
    code: init.code,
    shiftKey: init.shiftKey ?? false,
    ctrlKey: init.ctrlKey ?? false,
    altKey: init.altKey ?? false,
    metaKey: init.metaKey ?? false,
    bubbles: true,
    cancelable: true,
  });
  if (init.isComposing) {
    Object.defineProperty(ev, 'isComposing', { configurable: true, value: true });
  }
  return ev;
}

function makeCompositionEvent(
  win: Window & typeof globalThis,
  type: 'compositionstart' | 'compositionupdate' | 'compositionend',
  data: string,
): Event {
  const ev = new win.Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(ev, 'data', { configurable: true, value: data });
  return ev;
}

test('VncCanvasView DOM integration: focus routing, letterbox click, IME bypass in Remote, local IME in Local, and no stuck keys', async () => {
  const env = installDomEnvironment();
  const mocks = installCanvasAndWsMocks(env.window);
  const renderer = await createDomRenderer(env.document);
  const handleRef = React.createRef<RemoteDesktopCanvasHandle>();
  let releaseGrabCount = 0;

  const renderVnc = async (overrides: Partial<React.ComponentProps<typeof VncCanvasView>> = {}) => {
    await renderer.render(
      <VncCanvasView
        ref={handleRef}
        wsUrl="ws://127.0.0.1:9999/rd?token=test"
        isVisible={true}
        displayMode="fit"
        viewOnly={false}
        clipboardSyncEnabled={false}
        showRemoteCursor={true}
        keyboardGrabActive={false}
        onRequestReleaseGrab={() => { releaseGrabCount += 1; }}
        onConnected={() => {}}
        onDesktopResize={() => {}}
        onError={() => {}}
        onDisconnected={() => {}}
        {...overrides}
      />,
    );
  };

  try {
    await renderVnc({ keyboardGrabActive: false });
    await runWithAct(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    const ws = mocks.getSocket();
    assert.ok(ws, 'VNC WebSocket should connect');
    await runWithAct(() => {
      ws.onmessage?.({ data: buildS2cReady(true) });
    });

    const container = env.document.querySelector('canvas')?.parentElement as HTMLDivElement;
    const textarea = env.document.querySelector('textarea') as HTMLTextAreaElement;
    const canvas = env.document.querySelector('canvas') as HTMLCanvasElement;
    assert.ok(container && textarea && canvas, 'container, textarea, and canvas should exist');

    // Keys: Local defaults: canvas excluded from tab order, textarea editable
    assert.equal(canvas.tabIndex, -1);
    assert.equal(textarea.readOnly, false);
    assert.equal(textarea.getAttribute('tabindex'), null);

    // Clicking canvas in Local mode focuses textarea; stray canvas.focus() redirects back
    await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    assert.equal(env.document.activeElement, textarea);
    await runWithAct(() => {
      canvas.focus();
    });
    assert.equal(env.document.activeElement, textarea);

    // Clicking container letterbox after focus drops back to body restores textarea focus in Local mode
    await runWithAct(() => {
      textarea.blur();
    });
    await dispatchDomEvent(container, new env.window.MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
    assert.equal(env.document.activeElement, textarea);

    // Local IME composition works normally in Keys: Local
    mocks.sentFrames.length = 0;
    await dispatchDomEvent(textarea, makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'KeyN', isComposing: true }));
    await dispatchDomEvent(textarea, makeKeyboardEvent(env.window, 'keydown', { key: 'Dead', code: 'Backquote' }));
    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), []);

    textarea.value = '\u4f60';
    await dispatchDomEvent(textarea, makeCompositionEvent(env.window, 'compositionend', '\u4f60'));
    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), [
      { kind: 'key', keysym: 0x01004f60, down: true },
      { kind: 'key', keysym: 0x01004f60, down: false },
    ]);
    assert.equal(textarea.value, '');

    // Toggling Keys: Remote ON releases held keys, clears textarea, and focuses canvas
    mocks.sentFrames.length = 0;
    await dispatchDomEvent(textarea, makeKeyboardEvent(env.window, 'keydown', { key: 'a', code: 'KeyA' }));
    textarea.value = 'stale_preedit';

    await renderVnc({ keyboardGrabActive: true });

    assert.equal(env.document.activeElement, canvas);
    assert.equal(canvas.tabIndex, 0);
    assert.equal(textarea.readOnly, true);
    assert.equal(textarea.tabIndex, -1);
    assert.equal(textarea.getAttribute('inputmode'), 'none');
    assert.equal(textarea.value, '');
    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), [
      { kind: 'qemu', keysym: 0x61, keycode: 0x1e, down: true },
      { kind: 'qemu', keysym: 0x61, keycode: 0x1e, down: false },
    ]);

    // Stray textarea.focus() redirects to canvas; letterbox click restores canvas focus
    await runWithAct(() => {
      textarea.focus();
    });
    assert.equal(env.document.activeElement, canvas);
    await runWithAct(() => {
      canvas.blur();
    });
    await dispatchDomEvent(container, new env.window.MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
    assert.equal(env.document.activeElement, canvas);

    // Remote mode forwards ShiftLeft, Ctrl+Space, Dead keys, and Process/isComposing pinyin keys cleanly
    mocks.sentFrames.length = 0;
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Shift', code: 'ShiftLeft', shiftKey: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: 'Shift', code: 'ShiftLeft' }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Control', code: 'ControlLeft', ctrlKey: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: ' ', code: 'Space', ctrlKey: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: ' ', code: 'Space', ctrlKey: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: 'Control', code: 'ControlLeft' }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'KeyN', isComposing: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: 'n', code: 'KeyN' }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'Space', isComposing: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: ' ', code: 'Space' }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'Digit1', isComposing: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: '1', code: 'Digit1' }));

    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), [
      { kind: 'qemu', keysym: X11_KEYSYM.Shift_L, keycode: 0x2a, down: true },
      { kind: 'qemu', keysym: X11_KEYSYM.Shift_L, keycode: 0x2a, down: false },
      { kind: 'qemu', keysym: X11_KEYSYM.Control_L, keycode: 0x1d, down: true },
      { kind: 'qemu', keysym: X11_KEYSYM.Space, keycode: 0x39, down: true },
      { kind: 'qemu', keysym: X11_KEYSYM.Space, keycode: 0x39, down: false },
      { kind: 'qemu', keysym: X11_KEYSYM.Control_L, keycode: 0x1d, down: false },
      { kind: 'qemu', keysym: 0x6e, keycode: 0x31, down: true },
      { kind: 'qemu', keysym: 0x6e, keycode: 0x31, down: false },
      { kind: 'qemu', keysym: X11_KEYSYM.Space, keycode: 0x39, down: true },
      { kind: 'qemu', keysym: X11_KEYSYM.Space, keycode: 0x39, down: false },
      { kind: 'qemu', keysym: 0x31, keycode: 0x02, down: true },
      { kind: 'qemu', keysym: 0x31, keycode: 0x02, down: false },
    ]);

    // Stray compositionend during Remote mode is suppressed and cleared
    mocks.sentFrames.length = 0;
    textarea.value = '\u4f60';
    await dispatchDomEvent(textarea, makeCompositionEvent(env.window, 'compositionend', '\u4f60'));
    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), []);
    assert.equal(textarea.value, '');

    // Non-QEMU RFB server path still maps Process keysyms via domCodeToVncKeysym
    await runWithAct(() => {
      ws.onmessage?.({ data: buildS2cReady(false) });
    });
    mocks.sentFrames.length = 0;
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'KeyA', shiftKey: true, isComposing: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keyup', { key: 'A', code: 'KeyA' }));
    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), [
      { kind: 'key', keysym: 0x41, down: true },
      { kind: 'key', keysym: 0x41, down: false },
    ]);

    // Ctrl+Alt+Shift releases modifiers, notifies parent, and restores textarea focus when grab flips off
    mocks.sentFrames.length = 0;
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Control', code: 'ControlLeft', ctrlKey: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Alt', code: 'AltLeft', ctrlKey: true, altKey: true }));
    await dispatchDomEvent(canvas, makeKeyboardEvent(env.window, 'keydown', { key: 'Shift', code: 'ShiftLeft', ctrlKey: true, altKey: true, shiftKey: true }));
    assert.equal(releaseGrabCount, 1);
    assert.deepEqual(decodeVncKeyFrames(mocks.sentFrames), [
      { kind: 'key', keysym: X11_KEYSYM.Control_L, down: true },
      { kind: 'key', keysym: X11_KEYSYM.Alt_L, down: true },
      { kind: 'key', keysym: X11_KEYSYM.Control_L, down: false },
      { kind: 'key', keysym: X11_KEYSYM.Alt_L, down: false },
    ]);

    await renderVnc({ keyboardGrabActive: false });
    assert.equal(env.document.activeElement, textarea);

    // Hidden tab does not steal focus when grab releases
    const otherTabInput = env.document.createElement('input');
    env.document.body.appendChild(otherTabInput);
    await renderVnc({ keyboardGrabActive: true, isVisible: true });
    assert.equal(env.document.activeElement, canvas);
    otherTabInput.focus();
    await renderVnc({ keyboardGrabActive: false, isVisible: false });
    assert.equal(env.document.activeElement, otherTabInput);
  } finally {
    await renderer.unmount();
    mocks.restore();
    env.cleanup();
  }
});

test('RdpCanvasView DOM integration: focus routing, letterbox click, IME bypass in Remote, local IME in Local, and grab release', async (t) => {
  const env = installDomEnvironment();
  const mocks = installCanvasAndWsMocks(env.window);
  const renderer = await createDomRenderer(env.document);
  const handleRef = React.createRef<RemoteDesktopCanvasHandle>();
  let releaseGrabCount = 0;
  const inputLog: string[] = [];
  const syncCalls: Array<[boolean, boolean, boolean, boolean]> = [];
  let onConnected!: () => void;
  const connected = new Promise<void>((resolve) => { onConnected = resolve; });

  const renderRdp = async (overrides: Partial<React.ComponentProps<typeof RdpCanvasView>> = {}) => {
    await renderer.render(
      <I18nProvider locale="en">
        <RdpCanvasView
          ref={handleRef}
          sessionId="rdp-dom-test-1"
          wsUrl="ws://127.0.0.1:9999/rd?token=test"
          hostname="10.0.0.1"
          port={3389}
          username="admin"
          password="secret"
          domain=""
          rdpConfig={{
            resolutionMode: 'fit',
            width: 1280,
            height: 800,
            colorDepth: 32,
            audioEnabled: false,
            clipboardSync: false,
            clipboardFilesEnabled: false,
            securityMode: 'auto',
            ignoreCertErrors: false,
            multiMonitorMode: 'single',
          }}
          autoFallbackStage="none"
          isVisible={true}
          displayMode="fit"
          viewOnly={false}
          clipboardSyncEnabled={false}
          audioMuted={true}
          audioVolume={0}
          keyboardGrabActive={false}
          onRequestReleaseGrab={() => { releaseGrabCount += 1; }}
          onConnected={() => {}}
          onDesktopResize={() => {}}
          onError={() => {}}
          onDisconnected={() => {}}
          {...overrides}
        />
      </I18nProvider>,
    );
  };

  try {
    initSync({ module: readFileSync(new URL('../../packages/netcatty-ironrdp-wasm/ironrdp_web_bg.wasm', import.meta.url)) });
    t.mock.method(SessionBuilder.prototype, 'connect', async () => ({
      desktopSize: () => ({ width: 1280, height: 800, free() {} }),
      run: () => new Promise(() => {}),
      releaseAllInputs() {},
      shutdown() {},
      synchronizeLockKeys: (scrollLock, numLock, capsLock, kanaLock) => {
        inputLog.push('sync');
        syncCalls.push([scrollLock, numLock, capsLock, kanaLock]);
      },
      applyInputs: (transaction: InputTransaction) => {
        inputLog.push('input');
        transaction.free();
      },
    }) as unknown as Session);
    await renderRdp({ keyboardGrabActive: false, onConnected });
    await runWithAct(() => connected);
    const textarea = env.document.querySelector('textarea') as HTMLTextAreaElement;
    const canvas = env.document.querySelector('canvas') as HTMLCanvasElement;
    const container = textarea.parentElement as HTMLDivElement;
    assert.ok(container && textarea && canvas);

    await t.test('synchronizes lock keys before pressing, not during a drag', async () => {
      t.mock.method(canvas, 'getBoundingClientRect', () => new env.window.DOMRect(0, 0, 1280, 800));
      env.window.requestAnimationFrame = (callback) => env.window.setTimeout(() => callback(0), 0);
      env.window.cancelAnimationFrame = (id) => env.window.clearTimeout(id);
      for (const keyboardGrabActive of [false, true]) {
        await renderRdp({ keyboardGrabActive });
        inputLog.length = 0;
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
          bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 10, clientY: 10,
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
          bubbles: true, buttons: 1, clientX: 30, clientY: 30,
        }));
        await runWithAct(() => new Promise<void>((resolve) => {
          env.window.requestAnimationFrame(() => resolve());
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseup', {
          bubbles: true, cancelable: true, button: 0, clientX: 30, clientY: 30,
        }));
        assert.deepEqual(inputLog, ['sync', 'input', 'input', 'input'], `keyboard grab: ${keyboardGrabActive}`);
      }
    });

    await t.test('Shift+Click and Ctrl/Alt/Meta+Click do not send synchronizeLockKeys before mouseButtonPressed', async () => {
      t.mock.method(canvas, 'getBoundingClientRect', () => new env.window.DOMRect(0, 0, 1280, 800));
      env.window.requestAnimationFrame = (callback) => env.window.setTimeout(() => callback(0), 0);
      env.window.cancelAnimationFrame = (id) => env.window.clearTimeout(id);

      for (const keyboardGrabActive of [false, true]) {
        await renderRdp({ keyboardGrabActive });
        const keyTarget = keyboardGrabActive ? canvas : textarea;

        // First normal click focuses input and syncs lock keys once; container onClick must not re-dirty sync.
        inputLog.length = 0;
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
          bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 10, clientY: 10,
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseup', {
          bubbles: true, cancelable: true, button: 0, clientX: 10, clientY: 10,
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('click', {
          bubbles: true, cancelable: true, button: 0, clientX: 10, clientY: 10,
        }));
        assert.equal(env.document.activeElement, keyTarget);

        // Shift+Click, Ctrl+Click, Alt+Click, and Meta+Click must NEVER send synchronizeLockKeys.
        const chords: Array<{
          label: string;
          key: string;
          code: string;
          modInit: { shiftKey?: boolean; ctrlKey?: boolean; altKey?: boolean; metaKey?: boolean };
        }> = [
          { label: 'Shift+Click', key: 'Shift', code: 'ShiftLeft', modInit: { shiftKey: true } },
          { label: 'Ctrl+Click', key: 'Control', code: 'ControlLeft', modInit: { ctrlKey: true } },
          { label: 'Alt+Click', key: 'Alt', code: 'AltLeft', modInit: { altKey: true } },
          { label: 'Meta+Click', key: 'Meta', code: 'MetaLeft', modInit: { metaKey: true } },
        ];

        for (const chord of chords) {
          inputLog.length = 0;
          await dispatchDomEvent(keyTarget, makeKeyboardEvent(env.window, 'keydown', {
            key: chord.key,
            code: chord.code,
            ...chord.modInit,
          }));
          await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
            bubbles: true, buttons: 0, clientX: 40, clientY: 40, ...chord.modInit,
          }));
          await runWithAct(() => new Promise<void>((resolve) => {
            env.window.requestAnimationFrame(() => resolve());
          }));
          await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
            bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 40, clientY: 40, ...chord.modInit,
          }));
          await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseup', {
            bubbles: true, cancelable: true, button: 0, clientX: 40, clientY: 40, ...chord.modInit,
          }));
          await dispatchDomEvent(canvas, new env.window.MouseEvent('click', {
            bubbles: true, cancelable: true, button: 0, clientX: 40, clientY: 40, ...chord.modInit,
          }));
          await dispatchDomEvent(keyTarget, makeKeyboardEvent(env.window, 'keyup', {
            key: chord.key,
            code: chord.code,
          }));
          assert.equal(
            inputLog.includes('sync'),
            false,
            `${chord.label} (keyboardGrab=${keyboardGrabActive}) must not send synchronizeLockKeys`,
          );
          assert.ok(inputLog.includes('input'), `${chord.label} must still send mouse/key inputs`);
        }

        // Right after window focus marks needsSync=true, pressing initial ShiftLeft syncs BEFORE
        // sending ShiftLeft's scancode, and never syncs again while Shift is held during Shift+Click.
        await dispatchDomEvent(env.window, new env.window.Event('focus'));
        inputLog.length = 0;
        await dispatchDomEvent(keyTarget, makeKeyboardEvent(env.window, 'keydown', {
          key: 'Shift', code: 'ShiftLeft', shiftKey: true,
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
          bubbles: true, buttons: 0, clientX: 60, clientY: 60, shiftKey: true,
        }));
        await runWithAct(() => new Promise<void>((resolve) => {
          env.window.requestAnimationFrame(() => resolve());
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
          bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 60, clientY: 60, shiftKey: true,
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseup', {
          bubbles: true, cancelable: true, button: 0, clientX: 60, clientY: 60, shiftKey: true,
        }));
        await dispatchDomEvent(keyTarget, makeKeyboardEvent(env.window, 'keyup', {
          key: 'Shift', code: 'ShiftLeft',
        }));
        assert.equal(inputLog[0], 'sync', 'initial ShiftLeft keydown should sync before sending Shift scancode');
        assert.equal(
          inputLog.slice(1).includes('sync'),
          false,
          'no synchronizeLockKeys may fire once Shift is held during Shift+Click',
        );

        // If window focus marks needsSync=true while Shift is already held, Shift+Click defers sync
        // until a clean event arrives after Shift is released.
        await dispatchDomEvent(keyTarget, makeKeyboardEvent(env.window, 'keydown', {
          key: 'Shift', code: 'ShiftLeft', shiftKey: true,
        }));
        await dispatchDomEvent(env.window, new env.window.Event('focus'));
        inputLog.length = 0;
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
          bubbles: true, buttons: 0, clientX: 65, clientY: 65, shiftKey: true,
        }));
        await runWithAct(() => new Promise<void>((resolve) => {
          env.window.requestAnimationFrame(() => resolve());
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
          bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 65, clientY: 65, shiftKey: true,
        }));
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseup', {
          bubbles: true, cancelable: true, button: 0, clientX: 65, clientY: 65, shiftKey: true,
        }));
        await dispatchDomEvent(keyTarget, makeKeyboardEvent(env.window, 'keyup', {
          key: 'Shift', code: 'ShiftLeft',
        }));
        assert.equal(inputLog.includes('sync'), false, 'pending sync must defer during Shift+Click');

        // Releasing Shift and moving the pointer cleanly flushes the deferred sync once.
        inputLog.length = 0;
        await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
          bubbles: true, buttons: 0, clientX: 70, clientY: 70,
        }));
        // Finish this move before the next scenario resets the shared input log.
        await runWithAct(() => new Promise<void>((resolve) => {
          env.window.requestAnimationFrame(() => resolve());
        }));
        assert.equal(inputLog[0], 'sync', 'clean mousemove after Shift release should flush deferred sync');
      }
    });

    await t.test('mousemove and mouseenter with held Shift or mouse buttons defer sync until clean event', async () => {
      t.mock.method(canvas, 'getBoundingClientRect', () => new env.window.DOMRect(0, 0, 1280, 800));
      env.window.requestAnimationFrame = (callback) => env.window.setTimeout(() => callback(0), 0);
      env.window.cancelAnimationFrame = (id) => env.window.clearTimeout(id);
      await renderRdp({ keyboardGrabActive: false });

      // Mark sync pending via window focus.
      await dispatchDomEvent(env.window, new env.window.Event('focus'));
      inputLog.length = 0;

      // mouseenter / mousemove while Shift or mouse buttons are held must not send synchronizeLockKeys.
      // React synthesizes onMouseEnter from bubbling mouseover events entering from outside the root (relatedTarget: null).
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseover', {
        bubbles: true, relatedTarget: null, shiftKey: true, buttons: 0, modifierNumLock: true,
      }));
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseover', {
        bubbles: true, relatedTarget: null, buttons: 1, modifierNumLock: true,
      }));
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
        bubbles: true, shiftKey: true, buttons: 0, clientX: 80, clientY: 80, modifierNumLock: true,
      }));
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
        bubbles: true, buttons: 1, clientX: 90, clientY: 90, modifierNumLock: true,
      }));
      await dispatchDomEvent(container, new env.window.MouseEvent('mousedown', {
        bubbles: true, cancelable: true, shiftKey: true, button: 0, buttons: 1, modifierNumLock: true,
      }));
      await runWithAct(() => new Promise<void>((resolve) => {
        env.window.requestAnimationFrame(() => resolve());
      }));
      assert.equal(inputLog.includes('sync'), false);

      // Clean mousemove with no modifiers and no buttons flushes pending sync exactly once.
      inputLog.length = 0;
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
        bubbles: true, buttons: 0, clientX: 100, clientY: 100, modifierNumLock: true,
      }));
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
        bubbles: true, buttons: 0, clientX: 110, clientY: 110, modifierNumLock: true,
      }));
      await runWithAct(() => new Promise<void>((resolve) => {
        env.window.requestAnimationFrame(() => resolve());
      }));
      assert.equal(inputLog.filter((item) => item === 'sync').length, 1);

      // Even when already synced, mouseenter while dragging (buttons !== 0) defers sync until release.
      inputLog.length = 0;
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseover', {
        bubbles: true, relatedTarget: null, buttons: 1, modifierNumLock: true,
      }));
      assert.equal(inputLog.includes('sync'), false);
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousemove', {
        bubbles: true, buttons: 0, clientX: 120, clientY: 120, modifierNumLock: true,
      }));
      // Finish this move before the next scenario resets the shared input log.
      await runWithAct(() => new Promise<void>((resolve) => {
        env.window.requestAnimationFrame(() => resolve());
      }));
      assert.equal(inputLog.filter((item) => item === 'sync').length, 1);
    });

    await t.test('normal lock-key synchronization still works on window focus, lock toggles, and clean enter/click after drift', async () => {
      t.mock.method(canvas, 'getBoundingClientRect', () => new env.window.DOMRect(0, 0, 1280, 800));
      await renderRdp({ keyboardGrabActive: false });

      // Clean mouseenter syncs lock state.
      inputLog.length = 0;
      syncCalls.length = 0;
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mouseover', {
        bubbles: true, relatedTarget: null, buttons: 0, modifierCapsLock: false, modifierNumLock: true, modifierScrollLock: false,
      }));
      assert.deepEqual(inputLog, ['sync']);
      assert.deepEqual(syncCalls, [[false, true, false, false]]);

      // CapsLock, NumLock, and ScrollLock toggles sync without forwarding toggle scancodes.
      inputLog.length = 0;
      syncCalls.length = 0;
      await dispatchDomEvent(textarea, new env.window.KeyboardEvent('keydown', {
        bubbles: true, cancelable: true, code: 'CapsLock', key: 'CapsLock',
        modifierCapsLock: true, modifierNumLock: true, modifierScrollLock: false,
      }));
      await dispatchDomEvent(textarea, new env.window.KeyboardEvent('keydown', {
        bubbles: true, cancelable: true, code: 'NumLock', key: 'NumLock',
        modifierCapsLock: true, modifierNumLock: false, modifierScrollLock: false,
      }));
      await dispatchDomEvent(textarea, new env.window.KeyboardEvent('keydown', {
        bubbles: true, cancelable: true, code: 'ScrollLock', key: 'ScrollLock',
        modifierCapsLock: true, modifierNumLock: false, modifierScrollLock: true,
      }));
      assert.deepEqual(inputLog, ['sync', 'sync', 'sync']);
      assert.deepEqual(syncCalls, [
        [false, true, true, false],
        [false, false, true, false],
        [true, false, true, false],
      ]);

      // Clean click after lock-key drift syncs before mouseButtonPressed; repeated clean click without drift does not re-sync.
      inputLog.length = 0;
      syncCalls.length = 0;
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
        bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 20, clientY: 20,
        modifierCapsLock: false, modifierNumLock: true, modifierScrollLock: false,
      }));
      assert.deepEqual(inputLog, ['sync', 'input']);
      assert.deepEqual(syncCalls, [[false, true, false, false]]);

      inputLog.length = 0;
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
        bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 25, clientY: 25,
        modifierCapsLock: false, modifierNumLock: true, modifierScrollLock: false,
      }));
      assert.deepEqual(inputLog, ['input']);

      // Window focus marks sync pending so the next clean click syncs before pressing.
      await dispatchDomEvent(env.window, new env.window.Event('focus'));
      inputLog.length = 0;
      await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', {
        bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: 30, clientY: 30,
        modifierCapsLock: false, modifierNumLock: true, modifierScrollLock: false,
      }));
      assert.deepEqual(inputLog, ['sync', 'input']);
    });
    await renderRdp({ keyboardGrabActive: false });

    // Local mode defaults and canvas -> textarea redirect
    assert.equal(canvas.tabIndex, -1);
    assert.equal(textarea.readOnly, false);
    await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    assert.equal(env.document.activeElement, textarea);
    await runWithAct(() => {
      canvas.focus();
    });
    assert.equal(env.document.activeElement, textarea);

    // Local mode skips composing/Process keydown
    const localProcessEv = makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'KeyN', isComposing: true });
    await dispatchDomEvent(textarea, localProcessEv);
    assert.equal(localProcessEv.defaultPrevented, false);

    // Remote mode blurs/clears textarea, focuses canvas, and restores canvas focus on letterbox click
    textarea.value = 'ni';
    await renderRdp({ keyboardGrabActive: true });
    assert.equal(env.document.activeElement, canvas);
    assert.equal(canvas.tabIndex, 0);
    assert.equal(textarea.readOnly, true);
    assert.equal(textarea.tabIndex, -1);
    assert.equal(textarea.getAttribute('inputmode'), 'none');
    assert.equal(textarea.value, '');

    await runWithAct(() => {
      textarea.focus();
    });
    assert.equal(env.document.activeElement, canvas);
    await runWithAct(() => {
      canvas.blur();
    });
    await dispatchDomEvent(container, new env.window.MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
    assert.equal(env.document.activeElement, canvas);

    // Remote mode forwards Process/isComposing keydown by physical scancode and suppresses compositionend
    const remoteProcessEv = makeKeyboardEvent(env.window, 'keydown', { key: 'Process', code: 'KeyN', isComposing: true });
    await dispatchDomEvent(canvas, remoteProcessEv);
    assert.equal(remoteProcessEv.defaultPrevented, true);

    textarea.value = '\u4f60';
    await dispatchDomEvent(textarea, makeCompositionEvent(env.window, 'compositionend', '\u4f60'));
    assert.equal(textarea.value, '');

    // Emergency release restores textarea focus
    const releaseEv = makeKeyboardEvent(env.window, 'keydown', {
      key: 'Shift',
      code: 'ShiftLeft',
      ctrlKey: true,
      altKey: true,
      shiftKey: true,
    });
    await dispatchDomEvent(canvas, releaseEv);
    assert.equal(releaseEv.defaultPrevented, true);
    assert.equal(releaseGrabCount, 1);

    await renderRdp({ keyboardGrabActive: false });
    assert.equal(env.document.activeElement, textarea);
    assert.equal(canvas.tabIndex, -1);
    assert.equal(textarea.readOnly, false);
  } finally {
    await renderer.unmount();
    mocks.restore();
    env.cleanup();
  }
});
