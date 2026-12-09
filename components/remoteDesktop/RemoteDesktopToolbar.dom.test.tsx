import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { I18nProvider } from '../../application/i18n/I18nProvider';
import {
  createDomRenderer,
  dispatchDomEvent,
  installDomEnvironment,
  runWithAct,
} from '../test-support/renderReactDom';
import { TooltipProvider } from '../ui/tooltip';
import {
  FULLSCREEN_TOOLBAR_HIDE_DELAY_MS,
  FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX,
  FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS,
  FULLSCREEN_TOOLBAR_TOP_EDGE_PX,
} from './fullscreenToolbarReveal';
import { RemoteDesktopToolbar, type RemoteDesktopToolbarProps } from './RemoteDesktopToolbar';

function createBaseProps(overrides: Partial<RemoteDesktopToolbarProps> = {}): RemoteDesktopToolbarProps {
  return {
    protocol: 'rdp',
    hostLabel: 'win11-prod',
    status: 'connected',
    isFullscreen: true,
    keyboardGrabActive: false,
    onToggleKeyboardGrab: () => {},
    onSendSpecialKey: () => {},
    onTypeClipboard: () => {},
    displayMode: 'dynamic',
    onChangeDisplayMode: () => {},
    clipboardSyncEnabled: true,
    onToggleClipboardSync: () => {},
    quality: 'auto',
    onChangeQuality: () => {},
    viewOnly: false,
    onToggleViewOnly: () => {},
    onScreenshotCopy: () => {},
    onScreenshotSave: () => {},
    onToggleFullscreen: () => {},
    onReconnect: () => {},
    onDisconnect: () => {},
    ...overrides,
  };
}

function renderHarness(props: RemoteDesktopToolbarProps) {
  return (
    <I18nProvider locale="en">
      <TooltipProvider>
        <div data-testid="pane-root">
          <RemoteDesktopToolbar {...props} />
          <canvas data-testid="remote-canvas" />
        </div>
      </TooltipProvider>
    </I18nProvider>
  );
}

function stubFullscreenRect(wrapper: Element) {
  Object.defineProperty(wrapper, 'getBoundingClientRect', {
    configurable: true,
    value: () => ({
      top: 0,
      left: 0,
      right: 1920,
      bottom: 42,
      width: 1920,
      height: 42,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    }),
  });
}

function getPill(document: Document): HTMLElement {
  const pill = document.querySelector<HTMLElement>('[data-testid="remote-desktop-fullscreen-toolbar-pill"]');
  assert.ok(pill, 'fullscreen toolbar pill should exist');
  return pill;
}

function dispatchMouseMove(
  win: Window & typeof globalThis,
  clientX: number,
  clientY: number,
  buttons = 0,
) {
  return dispatchDomEvent(
    win,
    new win.MouseEvent('mousemove', { clientX, clientY, buttons, bubbles: true }),
  );
}

test('RemoteDesktopToolbar DOM: top edge has no pointer-events-auto blocker when hidden and immediate clicks never reveal toolbar', async (t) => {
  const env = installDomEnvironment();
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const renderer = await createDomRenderer(env.document);

  try {
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: true })));

    const wrapper = env.document.querySelector('[data-testid="remote-desktop-fullscreen-toolbar-wrapper"]');
    assert.ok(wrapper, 'fullscreen wrapper should render');
    stubFullscreenRect(wrapper);

    // Verify no pointer-events-auto element exists anywhere inside the fullscreen wrapper when hidden.
    assert.equal(wrapper.className.includes('pointer-events-none'), true);
    assert.equal(wrapper.className.includes('pointer-events-auto'), false);
    assert.equal(wrapper.querySelector('.pointer-events-auto'), null);

    const pill = getPill(env.document);
    assert.equal(pill.getAttribute('data-revealed'), 'false');
    assert.equal(pill.className.includes('pointer-events-none'), true);
    assert.equal(pill.className.includes('pointer-events-auto'), false);

    // Move to y=2 (remote browser tab / title bar) and click immediately on <canvas>.
    const canvas = env.document.querySelector<HTMLCanvasElement>('[data-testid="remote-canvas"]');
    assert.ok(canvas, 'canvas should exist');
    let canvasClicks = 0;
    canvas.addEventListener('mousedown', () => {
      canvasClicks += 1;
    });

    await dispatchMouseMove(env.window, 300, 2);
    await runWithAct(() => {
      t.mock.timers.tick(50);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    await dispatchDomEvent(
      canvas,
      new env.window.MouseEvent('mousedown', { clientX: 300, clientY: 2, button: 0, bubbles: true }),
    );
    assert.equal(canvasClicks, 1);

    // Waiting well past the dwell timeout after clicking must NOT reveal the toolbar.
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS + 500);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    // Dragging with a mouse button pressed at y=0 (e.g. Windows Snap) must also NOT reveal.
    await dispatchMouseMove(env.window, 400, 0, 1);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS + 500);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');
  } finally {
    await renderer.unmount();
    t.mock.timers.reset();
    env.cleanup();
  }
});

test('RemoteDesktopToolbar DOM: top-edge dwell reveals toolbar, early move/blur cancels, and hover/click hides cleanly', async (t) => {
  const env = installDomEnvironment();
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const renderer = await createDomRenderer(env.document);

  try {
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: true })));
    const wrapper = env.document.querySelector('[data-testid="remote-desktop-fullscreen-toolbar-wrapper"]');
    assert.ok(wrapper);
    stubFullscreenRect(wrapper);

    const pill = getPill(env.document);
    const canvas = env.document.querySelector<HTMLCanvasElement>('[data-testid="remote-canvas"]');
    assert.ok(canvas);

    // Moving away before dwell completes cancels reveal.
    await dispatchMouseMove(env.window, 960, FULLSCREEN_TOOLBAR_TOP_EDGE_PX);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS - 40);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    await dispatchMouseMove(env.window, 960, FULLSCREEN_TOOLBAR_TOP_EDGE_PX + 20);
    await runWithAct(() => {
      t.mock.timers.tick(500);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    // Window blur before dwell completes cancels reveal.
    await dispatchMouseMove(env.window, 960, 1);
    await runWithAct(() => {
      t.mock.timers.tick(100);
    });
    await dispatchDomEvent(env.window, new env.window.Event('blur'));
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS + 200);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    // Dwelling inside top edge (with minor jitter) reveals after FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS.
    await dispatchMouseMove(env.window, 960, 2);
    await runWithAct(() => {
      t.mock.timers.tick(100);
    });
    await dispatchMouseMove(env.window, 962, 1);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS - 101);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    await runWithAct(() => {
      t.mock.timers.tick(1);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');
    assert.equal(pill.className.includes('pointer-events-auto'), true);

    // Moving downward into the remote desktop without entering the pill hides it after hide delay.
    await dispatchMouseMove(env.window, 960, FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX + 40);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_HIDE_DELAY_MS - 1);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    await runWithAct(() => {
      t.mock.timers.tick(1);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    // Re-reveal, hover onto the pill, leave pill, then re-enter before hide delay -> stays open.
    await dispatchMouseMove(env.window, 960, 0);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseover', { bubbles: true }));
    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseout', { bubbles: true, relatedTarget: canvas }));
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_HIDE_DELAY_MS - 40);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    // Re-enter pill cancels pending hide.
    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseover', { bubbles: true }));
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_HIDE_DELAY_MS + 200);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    // Clicking on <canvas> while revealed hides toolbar immediately.
    await dispatchDomEvent(
      canvas,
      new env.window.MouseEvent('mousedown', { clientX: 500, clientY: 300, button: 0, bubbles: true }),
    );
    assert.equal(pill.getAttribute('data-revealed'), 'false');
  } finally {
    await renderer.unmount();
    t.mock.timers.reset();
    env.cleanup();
  }
});

test('RemoteDesktopToolbar DOM: open toolbar popover keeps revealed pill open while interacting', async (t) => {
  const env = installDomEnvironment();
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const renderer = await createDomRenderer(env.document);

  try {
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: true })));
    const wrapper = env.document.querySelector('[data-testid="remote-desktop-fullscreen-toolbar-wrapper"]');
    assert.ok(wrapper);
    stubFullscreenRect(wrapper);

    const pill = getPill(env.document);
    const canvas = env.document.querySelector<HTMLCanvasElement>('[data-testid="remote-canvas"]');
    assert.ok(canvas);

    // Reveal the toolbar via top-edge dwell.
    await dispatchMouseMove(env.window, 960, 1);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    // Simulate an open toolbar popover trigger (`aria-expanded="true"`) and portaled Radix popper.
    const sendKeysBtn = pill.querySelector<HTMLButtonElement>('button[aria-label="Send Keys"]');
    assert.ok(sendKeysBtn, 'Send Keys trigger button should exist');
    sendKeysBtn.setAttribute('aria-expanded', 'true');

    const popperWrapper = env.document.createElement('div');
    popperWrapper.setAttribute('data-radix-popper-content-wrapper', '');
    const popperItem = env.document.createElement('button');
    popperWrapper.appendChild(popperItem);
    env.document.body.appendChild(popperWrapper);

    // Leaving pill to move into popover content below must NOT hide the toolbar.
    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseover', { bubbles: true }));
    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseout', { bubbles: true, relatedTarget: popperItem }));
    await dispatchMouseMove(env.window, 960, 180);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_HIDE_DELAY_MS + 200);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    // Clicking inside the portaled popover must NOT hide the toolbar.
    await dispatchDomEvent(
      popperItem,
      new env.window.MouseEvent('mousedown', { clientX: 960, clientY: 180, button: 0, bubbles: true }),
    );
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    // Once the popover closes, moving outside hides the toolbar cleanly.
    sendKeysBtn.setAttribute('aria-expanded', 'false');
    await dispatchMouseMove(env.window, 960, 220);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_HIDE_DELAY_MS);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    popperWrapper.remove();
  } finally {
    await renderer.unmount();
    t.mock.timers.reset();
    env.cleanup();
  }
});

test('RemoteDesktopToolbar DOM: pinned fullscreen, non-fullscreen, and cleanup on exit/unmount behave cleanly', async (t) => {
  const env = installDomEnvironment();
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const renderer = await createDomRenderer(env.document);

  let activeWindowMoveListeners = 0;
  let activeWindowPointerDownListeners = 0;
  let activeWindowMouseDownListeners = 0;
  let activeWindowBlurListeners = 0;
  let activeDocumentLeaveListeners = 0;

  const origWinAdd = env.window.addEventListener.bind(env.window);
  const origWinRemove = env.window.removeEventListener.bind(env.window);
  const origDocAdd = env.document.addEventListener.bind(env.document);
  const origDocRemove = env.document.removeEventListener.bind(env.document);

  env.window.addEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) => {
    if (type === 'mousemove') activeWindowMoveListeners += 1;
    if (type === 'pointerdown') activeWindowPointerDownListeners += 1;
    if (type === 'mousedown') activeWindowMouseDownListeners += 1;
    if (type === 'blur') activeWindowBlurListeners += 1;
    return origWinAdd(type, listener, options);
  }) as typeof env.window.addEventListener;

  env.window.removeEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions) => {
    if (type === 'mousemove') activeWindowMoveListeners -= 1;
    if (type === 'pointerdown') activeWindowPointerDownListeners -= 1;
    if (type === 'mousedown') activeWindowMouseDownListeners -= 1;
    if (type === 'blur') activeWindowBlurListeners -= 1;
    return origWinRemove(type, listener, options);
  }) as typeof env.window.removeEventListener;

  env.document.addEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) => {
    if (type === 'mouseleave') activeDocumentLeaveListeners += 1;
    return origDocAdd(type, listener, options);
  }) as typeof env.document.addEventListener;

  env.document.removeEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions) => {
    if (type === 'mouseleave') activeDocumentLeaveListeners -= 1;
    return origDocRemove(type, listener, options);
  }) as typeof env.document.removeEventListener;

  try {
    // Non-fullscreen mode renders normal bar with zero fullscreen hover listeners.
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: false })));
    assert.equal(env.document.querySelector('[data-testid="remote-desktop-fullscreen-toolbar-wrapper"]'), null);
    assert.equal(activeWindowMoveListeners, 0);
    assert.equal(activeWindowBlurListeners, 0);
    assert.equal(activeDocumentLeaveListeners, 0);
    const baselinePointerDownListeners = activeWindowPointerDownListeners;
    const baselineMouseDownListeners = activeWindowMouseDownListeners;

    // Enter fullscreen -> listeners attached, pill hidden.
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: true })));
    const wrapper = env.document.querySelector('[data-testid="remote-desktop-fullscreen-toolbar-wrapper"]');
    assert.ok(wrapper);
    stubFullscreenRect(wrapper);
    const pill = getPill(env.document);
    const canvas = env.document.querySelector<HTMLCanvasElement>('[data-testid="remote-canvas"]');
    assert.ok(canvas);

    assert.equal(activeWindowMoveListeners, 1);
    assert.equal(activeWindowPointerDownListeners, baselinePointerDownListeners + 1);
    assert.equal(activeWindowMouseDownListeners, baselineMouseDownListeners + 1);
    assert.equal(activeWindowBlurListeners, 1);
    assert.equal(activeDocumentLeaveListeners, 1);

    // Reveal then click Pin -> stays revealed, window dwell listeners cleaned up while pinned.
    await dispatchMouseMove(env.window, 960, 1);
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    const pinBtn = env.document.querySelector<HTMLButtonElement>('[data-testid="remote-desktop-fullscreen-pin-btn"]');
    assert.ok(pinBtn);
    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseover', { bubbles: true }));
    await dispatchDomEvent(pinBtn, new env.window.MouseEvent('click', { bubbles: true }));

    assert.equal(pill.getAttribute('data-revealed'), 'true');
    assert.equal(activeWindowMoveListeners, 0);
    assert.equal(activeWindowPointerDownListeners, baselinePointerDownListeners);
    assert.equal(activeWindowMouseDownListeners, baselineMouseDownListeners);

    // Clicking canvas while pinned keeps toolbar visible.
    await dispatchDomEvent(
      canvas,
      new env.window.MouseEvent('mousedown', { clientX: 500, clientY: 300, button: 0, bubbles: true }),
    );
    assert.equal(pill.getAttribute('data-revealed'), 'true');

    // Hovering back onto pill and clicking Unpin keeps pill visible until mouse leaves pill.
    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseover', { bubbles: true }));
    await dispatchDomEvent(pinBtn, new env.window.MouseEvent('click', { bubbles: true }));
    assert.equal(pill.getAttribute('data-revealed'), 'true');
    assert.equal(activeWindowMoveListeners, 1);
    assert.equal(activeWindowPointerDownListeners, baselinePointerDownListeners + 1);
    assert.equal(activeWindowMouseDownListeners, baselineMouseDownListeners + 1);

    await dispatchDomEvent(pill, new env.window.MouseEvent('mouseout', { bubbles: true, relatedTarget: canvas }));
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_HIDE_DELAY_MS);
    });
    assert.equal(pill.getAttribute('data-revealed'), 'false');

    // Start a dwell timer, then exit fullscreen before dwell completes -> timers & listeners cleaned up.
    await dispatchMouseMove(env.window, 960, 0);
    await runWithAct(() => {
      t.mock.timers.tick(100);
    });
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: false })));
    assert.equal(activeWindowMoveListeners, 0);
    assert.equal(activeWindowPointerDownListeners, baselinePointerDownListeners);
    assert.equal(activeWindowMouseDownListeners, baselineMouseDownListeners);
    assert.equal(activeWindowBlurListeners, 0);
    assert.equal(activeDocumentLeaveListeners, 0);

    // Re-entering fullscreen after waiting starts hidden (stale dwell did not fire).
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS + 200);
    });
    await renderer.render(renderHarness(createBaseProps({ isFullscreen: true })));
    const pillAfterReenter = getPill(env.document);
    assert.equal(pillAfterReenter.getAttribute('data-revealed'), 'false');

    // Start another dwell timer, then unmount -> all fullscreen listeners removed cleanly.
    await dispatchMouseMove(env.window, 960, 0);
    await renderer.unmount();
    assert.equal(activeWindowMoveListeners, 0);
    assert.equal(activeWindowPointerDownListeners, baselinePointerDownListeners);
    assert.equal(activeWindowMouseDownListeners, baselineMouseDownListeners);
    assert.equal(activeWindowBlurListeners, 0);
    assert.equal(activeDocumentLeaveListeners, 0);

    // Advancing timers after unmount must not throw or leak.
    await runWithAct(() => {
      t.mock.timers.tick(FULLSCREEN_TOOLBAR_REVEAL_DWELL_MS + 500);
    });
  } finally {
    t.mock.timers.reset();
    env.cleanup();
  }
});
