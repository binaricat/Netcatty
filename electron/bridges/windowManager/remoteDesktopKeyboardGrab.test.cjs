"use strict";

const { describe, it } = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");

const {
  attachRemoteDesktopKeyboardGrab,
  hasRemoteDesktopKeyboardGrab,
  setRemoteDesktopKeyboardGrabForWindow,
} = require("./remoteDesktopKeyboardGrab.cjs");

function createFakeWindow() {
  const win = new EventEmitter();
  const wc = new EventEmitter();
  const ignoreCalls = [];
  const sentEvents = [];
  wc.isDestroyed = () => false;
  wc.setIgnoreMenuShortcuts = (flag) => ignoreCalls.push(flag);
  wc.send = (channel, payload) => sentEvents.push({ channel, payload });
  win.webContents = wc;
  win.isDestroyed = () => false;
  return { win, wc, ignoreCalls, sentEvents };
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

  it("is idempotent on repeat attach and cleans up listeners on detach", () => {
    const { win, wc, ignoreCalls, sentEvents } = createFakeWindow();

    const detach1 = attachRemoteDesktopKeyboardGrab(win);
    const detach2 = attachRemoteDesktopKeyboardGrab(win);
    assert.equal(detach1, detach2);
    assert.equal(win.listenerCount("blur"), 1);
    assert.equal(wc.listenerCount("before-input-event"), 1);

    assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
    assert.equal(hasRemoteDesktopKeyboardGrab(win), true);

    detach1();
    detach1();
    assert.equal(hasRemoteDesktopKeyboardGrab(win), false);
    assert.equal(win.listenerCount("blur"), 0);
    assert.equal(win.listenerCount("hide"), 0);
    assert.equal(win.listenerCount("minimize"), 0);
    assert.equal(wc.listenerCount("render-process-gone"), 0);
    assert.equal(wc.listenerCount("did-start-navigation"), 0);
    assert.equal(wc.listenerCount("before-input-event"), 0);

    // Subsequent lifecycle events after detach do not send grab-changed or toggle shortcuts
    const ignoreCountBefore = ignoreCalls.length;
    const sentCountBefore = sentEvents.length;
    win.emit("blur");
    wc.emit("before-input-event", {}, { type: "keyDown", key: "w", meta: true });
    assert.equal(ignoreCalls.length, ignoreCountBefore);
    assert.equal(sentEvents.length, sentCountBefore);

    // Can be re-attached cleanly after detach
    const detach3 = attachRemoteDesktopKeyboardGrab(win);
    assert.notEqual(detach3, detach1);
    assert.equal(setRemoteDesktopKeyboardGrabForWindow(win, true), true);
    win.emit("blur");
    assert.equal(hasRemoteDesktopKeyboardGrab(win), false);
    detach3();
  });
});
