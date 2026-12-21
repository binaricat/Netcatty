import assert from 'node:assert/strict';
import test from 'node:test';
import { I18nProvider } from '../../application/i18n/I18nProvider';
import type {
  RemoteDesktopBridgeApi,
  RemoteDesktopKeyboardGrabChangedEvent,
} from './remoteDesktopHelpers';
import type { Host } from '../../types';
import {
  createDomRenderer,
  dispatchDomEvent,
  installDomEnvironment,
  runWithAct,
} from '../test-support/renderReactDom';
import type { RemoteDesktopPaneProps } from './RemoteDesktopPane';

function buildS2cReady(qemuExtendedKeyEvent = true): ArrayBuffer {
  const json = JSON.stringify({
    width: 1280,
    height: 800,
    name: 'ubuntu-desktop',
    securityName: 'TLS',
    supports: { qemuExtendedKeyEvent },
  });
  const payload = new TextEncoder().encode(json);
  const buf = new Uint8Array(1 + payload.byteLength);
  buf[0] = 0x01;
  buf.set(payload, 1);
  return buf.buffer;
}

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

function createVncHost(): Host {
  return {
    id: 'host-vnc-1',
    label: 'Ubuntu VNC',
    hostname: '10.0.0.10',
    port: 5900,
    username: '',
    protocol: 'vnc',
    tags: [],
    os: 'linux',
    vncConfig: {
      enabled: true,
      port: 5900,
      scalingMode: 'fit',
      viewOnly: false,
      clipboardSync: true,
      showRemoteCursor: true,
    },
  };
}

interface PaneHarness {
  env: ReturnType<typeof installDomEnvironment>;
  bridge: RemoteDesktopBridgeApi;
  sentFrames: Uint8Array[];
  grabCalls: boolean[];
  keyboardLockEvents: string[];
  emitGrabChanged: (payload: RemoteDesktopKeyboardGrabChangedEvent) => Promise<void>;
  setFullscreen: (active: boolean) => Promise<void>;
  getSocket: () => {
    onmessage: ((ev: { data: ArrayBuffer }) => void) | null;
    onclose: ((ev: { reason?: string }) => void) | null;
  } | null;
  getPaneRoot: () => HTMLElement;
  getGrabButton: () => HTMLButtonElement;
  rerender: (overrides?: Partial<RemoteDesktopPaneProps>) => Promise<void>;
  cleanup: () => Promise<void>;
}

async function mountConnectedVncPane(
  overrides: Partial<RemoteDesktopPaneProps> = {},
): Promise<PaneHarness> {
  const env = installDomEnvironment();
  const win = env.window;
  const doc = env.document;
  const sentFrames: Uint8Array[] = [];
  const grabCalls: boolean[] = [];
  const keyboardLockEvents: string[] = [];
  const grabListeners = new Set<(payload: RemoteDesktopKeyboardGrabChangedEvent) => void>();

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

  const globals = {
    WebSocket: MockWebSocket,
    ResizeObserver: MockResizeObserver,
    Element: win.Element,
    NodeFilter: win.NodeFilter,
    HTMLInputElement: win.HTMLInputElement,
    SVGElement: win.SVGElement,
    requestAnimationFrame: (cb: FrameRequestCallback) => win.setTimeout(() => cb(Date.now()), 0),
    cancelAnimationFrame: (id: number) => win.clearTimeout(id),
    fetch: () => new Promise(() => {}),
  };
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const [key, value] of Object.entries(globals)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }
  Object.assign(win, { WebSocket: MockWebSocket, ResizeObserver: MockResizeObserver });
  Object.defineProperty(win.HTMLCanvasElement.prototype, 'getContext', {
    configurable: true,
    value: () => ({
      canvas: null,
      putImageData: () => {},
      drawImage: () => {},
      clearRect: () => {},
    }),
  });
  Object.defineProperty(win.HTMLCanvasElement.prototype, 'toDataURL', {
    configurable: true,
    value: () => 'data:image/png;base64,iVBORw0KGgo=',
  });

  Object.defineProperty(win.navigator, 'keyboard', {
    configurable: true,
    value: {
      lock: (...args: unknown[]) => {
        keyboardLockEvents.push(args.length === 0 ? 'lock:all' : `lock:${JSON.stringify(args[0])}`);
        return Promise.resolve();
      },
      unlock: () => {
        keyboardLockEvents.push('unlock');
      },
    },
  });

  let currentFullscreenEl: Element | null = null;
  Object.defineProperty(doc, 'fullscreenElement', {
    configurable: true,
    get: () => currentFullscreenEl,
  });

  const rdBridge: RemoteDesktopBridgeApi = {
    start: async (options) => ({
      sessionId: options.sessionId,
      protocol: options.protocol,
      wsUrl: 'ws://127.0.0.1:45678/rd?token=test',
      port: options.port,
    }),
    stop: async () => ({ success: true }),
    testConnection: async () => ({
      ok: true,
      protocol: 'vnc',
      host: '10.0.0.10',
      port: 5900,
      rttMs: 1,
      checkedAt: Date.now(),
    }),
    cancelTestConnection: async () => ({ ok: true }),
    respondCertDecision: async () => ({ success: true }),
    setKeyboardGrab: async (active) => {
      grabCalls.push(active);
      return { success: true, active };
    },
    saveClipboardFile: async () => ({ ok: true }),
    openSystemClient: async () => ({ ok: true }),
    stopSystemTunnel: async () => ({ ok: true }),
    getLocalDisplays: async () => [],
    rdpdrPickFolder: async () => ({ ok: false, canceled: true }),
    rdpdrRegisterDrives: async () => ({ ok: true, registered: [], rejected: [] }),
    rdpdrOp: async (_sessionId, req) => ({
      op: req.op,
      deviceId: req.deviceId,
      completionId: req.completionId,
      status: 0,
    }),
    rdpdrCleanup: async () => ({ ok: true }),
    onCertVerify: () => () => {},
    onStatus: () => () => {},
    onStats: () => () => {},
    onKeyboardGrabChanged: (cb) => {
      grabListeners.add(cb);
      return () => {
        grabListeners.delete(cb);
      };
    },
  };

  Object.defineProperty(win, 'netcatty', {
    configurable: true,
    writable: true,
    value: { remoteDesktop: rdBridge },
  });

  const baseProps: RemoteDesktopPaneProps = {
    sessionId: 'rdp-dom-test-1',
    protocol: 'vnc',
    host: createVncHost(),
    keys: [],
    identities: [],
    isVisible: true,
    isFocused: true,
    ...overrides,
  };

  const [{ RemoteDesktopPane }, { TooltipProvider }] = await Promise.all([
    import('./RemoteDesktopPane'),
    import('../ui/tooltip'),
  ]);
  const renderer = await createDomRenderer(doc);
  const renderPane = async (nextProps: RemoteDesktopPaneProps) => {
    await renderer.render(
      <I18nProvider locale="en">
        <TooltipProvider>
          <RemoteDesktopPane {...nextProps} />
        </TooltipProvider>
      </I18nProvider>,
    );
  };

  const cleanup = async () => {
    try {
      await renderer.unmount();
    } finally {
      for (const [key, descriptor] of previous) {
        if (descriptor) Object.defineProperty(globalThis, key, descriptor);
        else Reflect.deleteProperty(globalThis, key);
      }
      env.cleanup();
    }
  };

  const flushTimer = () => runWithAct(() => new Promise<void>((resolve) => win.setTimeout(resolve, 0)));
  try {
    await renderPane(baseProps);
    // Allow React to commit wsUrl between backend startup and canvas connection.
    await flushTimer();
    await flushTimer();
    assert.ok(activeSocket, 'VNC WebSocket should have been opened');
    await runWithAct(() => activeSocket?.onmessage?.({ data: buildS2cReady(true) }));
  } catch (error) {
    await cleanup();
    throw error;
  }

  const getPaneRoot = () => {
    const el = doc.querySelector<HTMLElement>('[data-section="remote-desktop-pane"]');
    assert.ok(el, 'remote desktop pane root must exist');
    return el;
  };

  const getGrabButton = () => {
    const btn = doc.querySelector<HTMLButtonElement>(
      'button[aria-label="Keys: Local"], button[aria-label="Keys: Remote"]',
    );
    assert.ok(btn, 'keyboard grab toolbar button must exist');
    return btn;
  };

  return {
    env,
    bridge: rdBridge,
    sentFrames,
    grabCalls,
    keyboardLockEvents,
    getSocket: () => activeSocket,
    getPaneRoot,
    getGrabButton,
    async emitGrabChanged(payload) {
      await runWithAct(() => {
        for (const cb of [...grabListeners]) {
          cb(payload);
        }
      });
    },
    async setFullscreen(active) {
      currentFullscreenEl = active ? getPaneRoot() : null;
      await dispatchDomEvent(doc, new win.Event('fullscreenchange'));
    },
    async rerender(nextOverrides = {}) {
      await renderPane({ ...baseProps, ...nextOverrides });
    },
    cleanup,
  };
}

test('RemoteDesktopPane DOM: transient blur suspends grab + releases held inputs, and window focus restores Remote grab', async () => {
  const harness = await mountConnectedVncPane();
  try {
    const { env, grabCalls, sentFrames, getPaneRoot, getGrabButton } = harness;

    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
    await dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(grabCalls, [true]);
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Remote');
    assert.equal(getPaneRoot().getAttribute('data-remote-desktop-capture'), 'true');

    const canvas = env.document.querySelector('canvas');
    assert.ok(canvas, 'VNC canvas must be mounted');
    sentFrames.length = 0;
    await dispatchDomEvent(
      canvas,
      new env.window.KeyboardEvent('keydown', { key: 'Shift', code: 'ShiftLeft', shiftKey: true, bubbles: true }),
    );
    assert.equal(decodeVncKeyFrames(sentFrames).some((k) => k.down === true), true);

    sentFrames.length = 0;
    await harness.emitGrabChanged({ active: false, reason: 'blur' });

    assert.equal(
      decodeVncKeyFrames(sentFrames).some((k) => k.down === false),
      true,
      'releaseAllInputs() must send key-up for held keys on blur',
    );
    assert.equal(getPaneRoot().getAttribute('data-remote-desktop-capture'), null);
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Remote');
    assert.deepEqual(grabCalls, [true]);

    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    assert.deepEqual(grabCalls, [true, true]);
    assert.equal(getPaneRoot().getAttribute('data-remote-desktop-capture'), 'true');
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Remote');
  } finally {
    await harness.cleanup();
  }
});

test('Restore once when focus precedes visibility', async () => {
  const harness = await mountConnectedVncPane();
  try {
    const { env, getGrabButton, grabCalls } = harness;
    await dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
    await harness.emitGrabChanged({ active: false, reason: 'blur' });
    Object.defineProperty(env.document, 'visibilityState', { configurable: true, value: 'hidden' });
    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    assert.deepEqual(grabCalls, [true]);
    Object.defineProperty(env.document, 'visibilityState', { configurable: true, value: 'visible' });
    await dispatchDomEvent(env.document, new env.window.Event('visibilitychange'));
    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    assert.deepEqual(grabCalls, [true, true]);
  } finally {
    await harness.cleanup();
  }
});

test('Ignore stale failures but return to local mode when the current grab fails', async () => {
  const harness = await mountConnectedVncPane();
  try {
    const { bridge, env, getGrabButton, getPaneRoot } = harness;
    const toggle = () => dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
    const setGrab = bridge.setKeyboardGrab;
    bridge.setKeyboardGrab = async () => ({ success: false, active: false });
    await toggle();
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
    assert.equal(getPaneRoot().hasAttribute('data-remote-desktop-capture'), false);

    let reject!: () => void;
    bridge.setKeyboardGrab = () => new Promise((_, fail) => { reject = fail; });
    await toggle();
    bridge.setKeyboardGrab = setGrab;
    await toggle();
    await toggle();
    await runWithAct(() => reject());
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Remote');
    assert.equal(getPaneRoot().getAttribute('data-remote-desktop-capture'), 'true');
  } finally {
    await harness.cleanup();
  }
});

test('Disconnecting a local background session preserves the foreground grab', async () => {
  const harness = await mountConnectedVncPane();
  try {
    await harness.rerender({ isVisible: false });
    await runWithAct(() => harness.getSocket()?.onclose?.({ reason: 'closed by remote' }));
    assert.deepEqual(harness.grabCalls, []);
  } finally {
    await harness.cleanup();
  }
});

test('RemoteDesktopPane DOM: hard resets (hide, minimize, navigation, legacy payload) clear Remote intent permanently', async () => {
  for (const payload of [
    { active: false, reason: 'hide' as const },
    { active: false, reason: 'minimize' as const },
    { active: false, reason: 'navigation' as const },
    { active: false, reason: 'render-process-gone' as const },
    { active: false },
  ]) {
    const harness = await mountConnectedVncPane();
    try {
      const { env, grabCalls, getGrabButton, getPaneRoot } = harness;

      await dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
      assert.deepEqual(grabCalls, [true]);

      // The native window blurs before it hides or minimizes.
      await harness.emitGrabChanged({ active: false, reason: 'blur' });
      await harness.emitGrabChanged(payload);

      assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
      assert.equal(getPaneRoot().getAttribute('data-remote-desktop-capture'), null);

      await dispatchDomEvent(env.window, new env.window.Event('focus'));
      assert.deepEqual(grabCalls, [true]);
      assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
    } finally {
      await harness.cleanup();
    }
  }
});

test('Releasing while blurred preserves local mode regardless of click and focus order', async () => {
  const harness = await mountConnectedVncPane();
  try {
    const { env, grabCalls, getGrabButton } = harness;
    const toggle = () => dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
    await toggle();
    await harness.emitGrabChanged({ active: false, reason: 'blur' });
    await toggle();
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    assert.deepEqual(grabCalls, [true, false]);

    await toggle();
    await harness.emitGrabChanged({ active: false, reason: 'blur' });
    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    await toggle();
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
    assert.deepEqual(grabCalls, [true, false, true, true, false]);
  } finally {
    await harness.cleanup();
  }
});

const releaseScenarios: Record<string, (harness: PaneHarness) => Promise<void>> = {
  'pressing Ctrl+Alt+Shift': async ({ env }) => {
    const canvas = env.document.querySelector('canvas')!;
    await dispatchDomEvent(canvas, new env.window.KeyboardEvent('keydown', {
      key: 'Shift', code: 'ShiftLeft', ctrlKey: true, altKey: true, shiftKey: true, bubbles: true,
    }));
  },
  'double tapping right Alt': async ({ env }) => {
    const canvas = env.document.querySelector('canvas')!;
    for (let i = 0; i < 2; i++) {
      await dispatchDomEvent(canvas, new env.window.KeyboardEvent('keyup', {
        key: 'Alt', code: 'AltRight', bubbles: true,
      }));
    }
  },
  'disconnecting while blurred': async ({ emitGrabChanged, getSocket }) => {
    await emitGrabChanged({ active: false, reason: 'blur' });
    await runWithAct(() => getSocket()?.onclose?.({ reason: 'closed by remote' }));
  },
  'entering read-only mode': async ({ env }) => {
    const options = Array.from(env.document.querySelectorAll('button')).find(
      (button) => button.getAttribute('aria-label') === 'Quality & Input Options',
    );
    assert.ok(options);
    await dispatchDomEvent(options, new env.window.MouseEvent('click', { bubbles: true }));
    const viewOnlySwitch = env.document.querySelector('[role="switch"]');
    assert.ok(viewOnlySwitch);
    await dispatchDomEvent(viewOnlySwitch, new env.window.MouseEvent('click', { bubbles: true }));
  },
  'opening the AI panel': async ({ env }) => {
    const askAi = env.document.querySelector('button[data-testid="remote-desktop-ask-ai-btn"]');
    assert.ok(askAi);
    await dispatchDomEvent(askAi, new env.window.MouseEvent('click', { bubbles: true }));
  },
  'switching tabs while blurred': async ({ emitGrabChanged, rerender }) => {
    await emitGrabChanged({ active: false, reason: 'blur' });
    await rerender({ isVisible: false });
    await rerender({ isVisible: true });
  },
  'switching splits while blurred': async ({ emitGrabChanged, rerender }) => {
    await emitGrabChanged({ active: false, reason: 'blur' });
    await rerender({ isFocused: false });
    await rerender({ isFocused: true });
  },
};

for (const [reason, release] of Object.entries(releaseScenarios)) {
  test(`Refocusing stays local after ${reason}`, async () => {
    const harness = await mountConnectedVncPane({ onAskAi: () => {} });
    try {
      const { env, grabCalls, getGrabButton } = harness;
      await dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
      await release(harness);
      assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
      assert.deepEqual(grabCalls, [true, false]);
      await dispatchDomEvent(env.window, new env.window.Event('focus'));
      assert.deepEqual(grabCalls, [true, false]);
    } finally {
      await harness.cleanup();
    }
  });
}

test('RemoteDesktopPane DOM: fullscreen locks Escape in Local mode and locks all keys when Keys: Remote is active', async () => {
  const harness = await mountConnectedVncPane();
  try {
    const { env, keyboardLockEvents, getGrabButton } = harness;

    await harness.setFullscreen(true);
    assert.deepEqual(keyboardLockEvents, ['lock:["Escape"]']);

    await dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(keyboardLockEvents, ['lock:["Escape"]', 'unlock', 'lock:all']);

    await harness.emitGrabChanged({ active: false, reason: 'blur' });
    assert.deepEqual(keyboardLockEvents.slice(3), ['unlock', 'lock:["Escape"]']);
    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    assert.deepEqual(keyboardLockEvents.slice(5), ['unlock', 'lock:all']);
    await dispatchDomEvent(getGrabButton(), new env.window.MouseEvent('click', { bubbles: true }));
    assert.deepEqual(keyboardLockEvents.slice(7), ['unlock', 'lock:["Escape"]']);

    await harness.setFullscreen(false);
    assert.deepEqual(keyboardLockEvents.at(-1), 'unlock');
  } finally {
    await harness.cleanup();
  }
});

test('RemoteDesktopPane DOM: Keys: Local CJK IME mode stays unaffected across canvas clicks and window blur/focus', async () => {
  const harness = await mountConnectedVncPane();
  try {
    const { env, grabCalls, getGrabButton } = harness;
    const canvas = env.document.querySelector('canvas');
    const imeInput = env.document.querySelector<HTMLTextAreaElement>('textarea[aria-label="VNC keyboard input"]');
    assert.ok(canvas && imeInput, 'VNC canvas and hidden IME textarea must exist');

    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
    assert.equal(imeInput.readOnly, false);

    await dispatchDomEvent(canvas, new env.window.MouseEvent('mousedown', { bubbles: true }));
    await dispatchDomEvent(canvas, new env.window.MouseEvent('click', { bubbles: true }));
    assert.ok(env.document.activeElement === imeInput, 'Clicking the canvas in local mode focuses the IME input');
    assert.deepEqual(grabCalls, []);
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');

    await harness.emitGrabChanged({ active: false, reason: 'blur' });
    await dispatchDomEvent(env.window, new env.window.Event('focus'));
    assert.deepEqual(grabCalls, []);
    assert.equal(getGrabButton().getAttribute('aria-label'), 'Keys: Local');
  } finally {
    await harness.cleanup();
  }
});
