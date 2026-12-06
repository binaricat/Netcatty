"use strict";

const { describe, it } = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");

const {
  WINDOWS_IME_MESSAGES,
  WM_IME_COMPOSITION,
  WM_IME_NOTIFY,
  WM_IME_SETCONTEXT,
  WM_IME_STARTCOMPOSITION,
  WM_INPUTLANGCHANGEREQUEST,
  attachRemoteDesktopKeyboardGrab,
  hasRemoteDesktopKeyboardGrab,
  isRemoteDesktopImeSuppressed,
  setRemoteDesktopKeyboardGrabForWindow,
} = require("./remoteDesktopKeyboardGrab.cjs");

function createFakeWindow({ withWin32Hooks = false } = {}) {
  const win = new EventEmitter();
  const wc = new EventEmitter();
  const ignoreCalls = [];
  const sentEvents = [];
  const hookCalls = [];
  const unhookCalls = [];
  const hookedCallbacks = new Map();
  wc.isDestroyed = () => false;
  wc.setIgnoreMenuShortcuts = (flag) => ignoreCalls.push(flag);
  wc.send = (channel, payload) => sentEvents.push({ channel, payload });
  win.webContents = wc;
  win.isDestroyed = () => false;
  if (withWin32Hooks) {
    win.isWindowMessageHooked = (msg) => hookedCallbacks.has(msg);
    win.hookWindowMessage = (msg, cb) => {
      hookCalls.push(msg);
      hookedCallbacks.set(msg, cb);
    };
    win.unhookWindowMessage = (msg) => {
      unhookCalls.push(msg);
      hookedCallbacks.delete(msg);
    };
  }
  return { win, wc, ignoreCalls, sentEvents, hookCalls, unhookCalls, hookedCallbacks };
}

describe("attachRemoteDesktopKeyboardGrab", () => {
  it("keeps menu shortcuts ignored on before-input-event while active and auto-resets on lifecycle events", () => {
    const resetEvents = [
      ["window", "blur"],
      ["window", "hide"],
      ["window", "minimize"],
      ["wc", "render-process-gone"],
    ];

    for (const [target, eventName] of resetEvents) {
      const { win, wc, ignoreCalls, sentEvents } = createFakeWindow();
      attachRemoteDesktopKeyboardGrab(win);

      assert.equal(hasRemoteDesktopKeyboardGrab(win), false);
      assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
      assert.equal(hasRemoteDesktopKeyboardGrab(win), true);
      assert.equal(ignoreCalls.at(-1), true);

      wc.emit("before-input-event", {}, { type: "keyDown", key: "w", meta: true });
      assert.equal(ignoreCalls.at(-1), true);

      if (target === "window") {
        win.emit(eventName);
      } else {
        wc.emit(eventName, {}, { reason: "crashed" });
      }

      assert.equal(hasRemoteDesktopKeyboardGrab(win), false, `grab must reset on ${eventName}`);
      assert.equal(ignoreCalls.at(-1), false, `setIgnoreMenuShortcuts(false) must run on ${eventName}`);
      assert.deepEqual(sentEvents.at(-1), {
        channel: "netcatty:remote-desktop:keyboard-grab-changed",
        payload: { active: false },
      });
    }
  });

  it("resets on top-level non-in-place did-start-navigation but preserves grab on hash/subframe navigation", () => {
    const { win, wc, ignoreCalls } = createFakeWindow();
    attachRemoteDesktopKeyboardGrab(win);
    setRemoteDesktopKeyboardGrabForWindow(win, true);

    // In-place hash change should NOT clear grab
    wc.emit("did-start-navigation", {}, "app://netcatty/index.html#/terminal-popup", true, true);
    assert.equal(hasRemoteDesktopKeyboardGrab(win), true);

    // Subframe navigation should NOT clear grab
    wc.emit("did-start-navigation", {}, "app://netcatty/sub", false, false);
    assert.equal(hasRemoteDesktopKeyboardGrab(win), true);

    // Main-frame navigation MUST clear grab
    wc.emit("did-start-navigation", {}, "app://netcatty/index.html", false, true);
    assert.equal(hasRemoteDesktopKeyboardGrab(win), false);
    assert.equal(ignoreCalls.at(-1), false);
  });

  it("isolates grab state per window (mainWindow vs terminalPopupWindow)", () => {
    const main = createFakeWindow();
    const popup = createFakeWindow();
    attachRemoteDesktopKeyboardGrab(main.win);
    attachRemoteDesktopKeyboardGrab(popup.win);

    setRemoteDesktopKeyboardGrabForWindow(popup.win, true);
    assert.equal(hasRemoteDesktopKeyboardGrab(main.win), false);
    assert.equal(hasRemoteDesktopKeyboardGrab(popup.win), true);

    main.win.emit("blur");
    assert.equal(hasRemoteDesktopKeyboardGrab(popup.win), true);

    popup.win.emit("blur");
    assert.equal(hasRemoteDesktopKeyboardGrab(popup.win), false);
  });

  it("installs Windows IME hooks once and swallows IME messages only while grab is active", () => {
    const { win, hookCalls, unhookCalls, hookedCallbacks } = createFakeWindow({ withWin32Hooks: true });

    const detach1 = attachRemoteDesktopKeyboardGrab(win, { platform: "win32" });
    const detach2 = attachRemoteDesktopKeyboardGrab(win, { platform: "win32" });
    assert.equal(detach1, detach2);
    assert.deepEqual(hookCalls, [...WINDOWS_IME_MESSAGES]);
    assert.equal(hookedCallbacks.has(WM_IME_SETCONTEXT), true);
    assert.equal(hookedCallbacks.has(WM_IME_STARTCOMPOSITION), true);
    assert.equal(hookedCallbacks.has(WM_IME_COMPOSITION), true);
    assert.equal(hookedCallbacks.has(WM_IME_NOTIFY), true);
    assert.equal(hookedCallbacks.has(WM_INPUTLANGCHANGEREQUEST), true);

    // Grab inactive: IME messages pass through (not swallowed)
    assert.equal(isRemoteDesktopImeSuppressed(win), false);
    for (const msg of WINDOWS_IME_MESSAGES) {
      assert.equal(hookedCallbacks.get(msg)(Buffer.alloc(0), Buffer.alloc(0)), false);
    }

    // Grab active: IME messages are swallowed, and hooks are not re-installed
    assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
    assert.equal(isRemoteDesktopImeSuppressed(win), true);
    assert.equal(hookCalls.length, WINDOWS_IME_MESSAGES.length);
    for (const msg of WINDOWS_IME_MESSAGES) {
      assert.equal(hookedCallbacks.get(msg)(Buffer.alloc(0), Buffer.alloc(0)), true);
    }

    // Grab disabled explicitly: local IME restored and messages pass through again
    assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, false), true);
    assert.equal(isRemoteDesktopImeSuppressed(win), false);
    for (const msg of WINDOWS_IME_MESSAGES) {
      assert.equal(hookedCallbacks.get(msg)(Buffer.alloc(0), Buffer.alloc(0)), false);
    }

    // Detach unhooks all installed Windows IME messages
    detach1();
    assert.deepEqual(unhookCalls, [...WINDOWS_IME_MESSAGES]);
    assert.equal(hookedCallbacks.size, 0);
  });

  it("restores Windows local IME on blur/hide/minimize/render-process-gone/navigation and re-suppresses on next grab", () => {
    const lifecycleEvents = [
      ["window", "blur"],
      ["window", "hide"],
      ["window", "minimize"],
      ["wc", "render-process-gone"],
      ["wc", "did-start-navigation"],
    ];

    for (const [target, eventName] of lifecycleEvents) {
      const { win, wc, hookedCallbacks } = createFakeWindow({ withWin32Hooks: true });
      attachRemoteDesktopKeyboardGrab(win, { platform: "win32" });

      assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
      assert.equal(isRemoteDesktopImeSuppressed(win), true);
      assert.equal(hookedCallbacks.get(WM_IME_SETCONTEXT)(Buffer.alloc(0), Buffer.alloc(0)), true);

      if (target === "window") {
        win.emit(eventName);
      } else if (eventName === "did-start-navigation") {
        wc.emit(eventName, {}, "app://netcatty/index.html", false, true);
      } else {
        wc.emit(eventName, {}, { reason: "crashed" });
      }

      assert.equal(hasRemoteDesktopKeyboardGrab(win), false, `grab must reset on ${eventName}`);
      assert.equal(isRemoteDesktopImeSuppressed(win), false, `IME must be restored on ${eventName}`);
      assert.equal(
        hookedCallbacks.get(WM_IME_SETCONTEXT)(Buffer.alloc(0), Buffer.alloc(0)),
        false,
        `WM_IME_SETCONTEXT must pass through after ${eventName}`,
      );

      // Re-enabling grab after lifecycle reset suppresses IME again without re-hooking
      assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
      assert.equal(isRemoteDesktopImeSuppressed(win), true);
      assert.equal(hookedCallbacks.get(WM_IME_SETCONTEXT)(Buffer.alloc(0), Buffer.alloc(0)), true);
    }
  });

  it("is a no-op without throwing on macOS/Linux or when hookWindowMessage APIs are absent", () => {
    for (const platform of ["darwin", "linux"]) {
      const { win, hookCalls, unhookCalls } = createFakeWindow({ withWin32Hooks: true });
      const detach = attachRemoteDesktopKeyboardGrab(win, { platform });
      assert.equal(hookCalls.length, 0);
      assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
      assert.equal(isRemoteDesktopImeSuppressed(win), false);
      assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, false), true);
      detach();
      assert.equal(unhookCalls.length, 0);
    }

    // Windows window missing hookWindowMessage / unhookWindowMessage must not throw
    const { win } = createFakeWindow({ withWin32Hooks: false });
    const detach = attachRemoteDesktopKeyboardGrab(win, { platform: "win32" });
    assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
    assert.equal(isRemoteDesktopImeSuppressed(win), false);
    win.emit("blur");
    detach();
  });
});
