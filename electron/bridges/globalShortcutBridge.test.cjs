const test = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");

let pendingImmediates;
test.beforeEach((context) => {
  pendingImmediates = [];
  context.mock.method(global, "setImmediate", (fn, ...args) => {
    pendingImmediates.push(() => fn(...args));
  });
});

function flushImmediates() {
  for (const fn of pendingImmediates.splice(0)) fn();
}

function withPatchedTimers(run) {
  const originalSetTimeout = global.setTimeout;
  const originalClearTimeout = global.clearTimeout;
  let nextTimerId = 1;
  let now = 0;
  const timers = new Map();

  global.setTimeout = (fn, delay, ...args) => {
    const id = nextTimerId++;
    timers.set(id, { fn: () => fn(...args), due: now + delay });
    return id;
  };

  global.clearTimeout = (id) => {
    timers.delete(id);
  };

  const flushNextTimer = () => {
    const nextEntry = timers.entries().next().value;
    if (!nextEntry) return false;
    const [id, { fn, due }] = nextEntry;
    timers.delete(id);
    now = Math.max(now, due);
    fn();
    return true;
  };

  const getPendingTimerCount = () => timers.size;
  const advanceTimersByTime = (ms) => {
    const target = now + ms;
    while (true) {
      const next = [...timers.entries()]
        .filter(([, timer]) => timer.due <= target)
        .sort((a, b) => a[1].due - b[1].due)[0];
      if (!next) break;
      const [id, { fn, due }] = next;
      timers.delete(id);
      now = due;
      fn();
    }
    now = target;
  };

  return Promise.resolve()
    .then(() => run({ flushNextTimer, getPendingTimerCount, advanceTimersByTime }))
    .finally(() => {
      global.setTimeout = originalSetTimeout;
      global.clearTimeout = originalClearTimeout;
    });
}

function withPatchedDateNow(initialValue, run) {
  const originalDateNow = Date.now;
  let currentValue = initialValue;

  Date.now = () => currentValue;

  return Promise.resolve()
    .then(() =>
      run({
        setNow(nextValue) {
          currentValue = nextValue;
        },
      }))
    .finally(() => {
      Date.now = originalDateNow;
    });
}

function loadBridge() {
  const bridgePath = require.resolve("./globalShortcutBridge.cjs");
  delete require.cache[bridgePath];
  return require("./globalShortcutBridge.cjs");
}

function createElectronStub() {
  class FakeTray {
    constructor() {
      this.handlers = new Map();
      this.contextMenu = null;
      this.contextMenuPopped = false;
    }

    setToolTip() {}
    setContextMenu(menu) {
      this.contextMenu = menu;
    }
    popUpContextMenu() {
      this.contextMenuPopped = true;
    }
    destroy() {}

    on(eventName, handler) {
      this.handlers.set(eventName, handler);
    }
  }

  return {
    Tray: FakeTray,
    Menu: {
      buildFromTemplate(template) {
        return { template };
      },
    },
    BrowserWindow: {
      getAllWindows() {
        return [];
      },
    },
    globalShortcut: {
      register() {
        return true;
      },
      unregister() {},
    },
    nativeImage: {
      createFromPath() {
        return {
          resize() {
            return this;
          },
          setTemplateImage() {},
          addRepresentation() {},
        };
      },
      createEmpty() {
        return {};
      },
    },
    app: {
      dock: {
        menu: null,
        setMenu(menu) {
          this.menu = menu;
        },
      },
      getAppPath() {
        return process.cwd();
      },
      quit() {},
    },
  };
}

function createAppLockControllerStub(initialState = { locked: false, reason: null }) {
  const listeners = new Set();
  const state = {
    locked: initialState.locked === true,
    reason: initialState.reason ?? null,
  };
  return {
    setLockedCalls: [],
    state,
    setLocked(reason) {
      this.setLockedCalls.push(reason);
      state.locked = true;
      state.reason = reason;
      for (const listener of listeners) {
        try {
          listener({ ...state });
        } catch {
          // ignore
        }
      }
      return { ...state };
    },
    getRuntimeState() {
      return { ...state };
    },
    unlock() {
      state.locked = false;
      state.reason = null;
      for (const listener of listeners) {
        try {
          listener({ ...state });
        } catch {
          // ignore
        }
      }
      return { ...state };
    },
    subscribe(listener) {
      if (typeof listener !== "function") return () => {};
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

function createIpcMainStub() {
  const handlers = new Map();
  return {
    handlers,
    handle(channel, handler) {
      handlers.set(channel, handler);
    },
  };
}

class FakeWindow extends EventEmitter {
  constructor({ fullscreen = false } = {}) {
    super();
    this.fullscreen = fullscreen;
    this.hideCalls = 0;
    this.showCalls = 0;
    this.focusCalls = 0;
    this.restoreCalls = 0;
    this.setFullScreenCalls = [];
    this.destroyed = false;
    this.minimized = false;
    this.visible = true;
    this.focused = true;
    this.sentMessages = [];
    this.webContents = {
      send: (channel, ...args) => {
        this.sentMessages.push([channel, ...args]);
      },
    };
  }

  isDestroyed() {
    return this.destroyed;
  }

  isFullScreen() {
    return this.fullscreen;
  }

  setFullScreen(nextValue) {
    this.setFullScreenCalls.push(nextValue);
    if (nextValue) {
      this.fullscreen = true;
    }
  }

  isMinimized() {
    return this.minimized;
  }

  restore() {
    this.restoreCalls += 1;
    this.minimized = false;
  }

  isVisible() {
    return this.visible;
  }

  isFocused() {
    return this.focused;
  }

  hide() {
    this.hideCalls += 1;
    this.visible = false;
    this.focused = false;
  }

  show() {
    this.showCalls += 1;
    this.visible = true;
    this.emit("show");
  }

  focus() {
    this.focusCalls += 1;
    this.focused = true;
  }
}

async function withPlatform(platform, run) {
  const original = Object.getOwnPropertyDescriptor(process, "platform");
  Object.defineProperty(process, "platform", { configurable: true, value: platform });
  try {
    return await run();
  } finally {
    Object.defineProperty(process, "platform", original);
  }
}

async function enableCloseToTray(bridge, electronModule = createElectronStub(), extraDeps = {}) {
  bridge.init({
    electronModule,
    getMainWindow: () => electronModule.BrowserWindow.getAllWindows()[0] ?? null,
    ...extraDeps,
  });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);
  await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });
  return { ipcMain, electronModule };
}

test("handleWindowClose allows normal close when close-to-tray is disabled", () => {
  const bridge = loadBridge();
  const win = new FakeWindow();
  let prevented = false;

  const result = bridge.handleWindowClose({ preventDefault() { prevented = true; } }, win);

  assert.equal(result, false);
  assert.equal(prevented, false);
  assert.equal(win.hideCalls, 0);
});

test("close-to-tray on a mac fullscreen window defers hide until after leave-full-screen and the trailing show", async () => {
  // Observed macOS sequence after the red close on a fullscreen window:
  //   setFullScreen(false) → (animation) → leave-full-screen → trailing show
  // Hiding before the trailing show causes macOS to pop the window back
  // during the final space transition. The fix waits for the trailing show
  // (or a fallback timer) before calling win.hide().
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      await enableCloseToTray(bridge);

      const win = new FakeWindow({ fullscreen: true });
      let prevented = false;

      const result = bridge.handleWindowClose({ preventDefault() { prevented = true; } }, win);

      assert.equal(result, true);
      assert.equal(prevented, true);
      assert.deepEqual(win.setFullScreenCalls, [false]);
      assert.equal(win.hideCalls, 0);
      // Watchdog timer is pending. No show listener yet — macOS's
      // pre-leave-full-screen internal `show` events must not trigger hide.
      assert.equal(getPendingTimerCount(), 1);
      assert.equal(win.listenerCount("show"), 0);

      // Spurious early show (mid-animation) does nothing.
      win.emit("show");
      assert.equal(win.hideCalls, 0);
      assert.equal(getPendingTimerCount(), 1);

      // leave-full-screen arrives. Watchdog cancelled; now we arm a `show`
      // listener + trailing-show fallback timer. Still no hide.
      win.fullscreen = false;
      win.emit("leave-full-screen");
      assert.equal(win.hideCalls, 0);
      assert.equal(getPendingTimerCount(), 1);
      assert.equal(win.listenerCount("show"), 1);

      // Trailing show from macOS finalizing the space transition runs the hide.
      win.emit("show");
      assert.equal(win.hideCalls, 1);
      assert.equal(win.listenerCount("show"), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
      assert.equal(getPendingTimerCount(), 0);
    });
  });
});

test("fallback timer hides the window when the trailing show never arrives", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      await enableCloseToTray(bridge);

      const win = new FakeWindow({ fullscreen: true });

      bridge.handleWindowClose({ preventDefault() {} }, win);
      win.fullscreen = false;
      win.emit("leave-full-screen");

      // Watchdog cleared; trailing-show fallback timer is pending.
      assert.equal(getPendingTimerCount(), 1);
      assert.equal(win.hideCalls, 0);
      assert.equal(win.listenerCount("show"), 1);

      // No show ever arrives. Fallback timer runs.
      flushNextTimer();

      assert.equal(win.hideCalls, 1);
      assert.equal(win.listenerCount("show"), 0);
      assert.equal(getPendingTimerCount(), 0);
    });
  });
});

test("watchdog forces the hide path if leave-full-screen never arrives", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      await enableCloseToTray(bridge);

      const win = new FakeWindow({ fullscreen: true });

      bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(getPendingTimerCount(), 1);

      // Watchdog fires (simulates 5s with no leave-full-screen). It forces
      // the leave path — which arms the trailing-show listener + fallback.
      flushNextTimer();
      assert.equal(win.hideCalls, 0);
      assert.equal(getPendingTimerCount(), 1);
      assert.equal(win.listenerCount("show"), 1);

      // Trailing-show fallback fires → hide.
      flushNextTimer();
      assert.equal(win.hideCalls, 1);
      assert.equal(getPendingTimerCount(), 0);
    });
  });
});

test("app activate clears a pending fullscreen hide", async () => {
  // Regression for the close-to-tray + fullscreen bug where the internal
  // `show` emitted during the fullscreen exit animation was cancelling the
  // hide. main.cjs's app.on("activate") handler now calls into this bridge
  // to cancel the pending hide when the user actually re-activates the app.
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      await enableCloseToTray(bridge);

      const win = new FakeWindow({ fullscreen: true });

      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);

      bridge.clearPendingFullscreenHide(win);

      assert.equal(getPendingTimerCount(), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
      assert.deepEqual(bridge.__testOnly?.getAppLockController?.().setLockedCalls ?? [], []);
      assert.equal(flushNextTimer(), false);
      assert.equal(win.hideCalls, 0);
    });
  });
});

test("focusing a visible window cancels a pending fullscreen hide", async () => {
  await withPatchedTimers(async ({ getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      const win = new FakeWindow({ fullscreen: true });
      win.focused = false;
      electronModule.BrowserWindow.getAllWindows = () => [win];
      let toggleWindow = null;
      electronModule.globalShortcut.register = (_accelerator, handler) => {
        toggleWindow = handler;
        return true;
      };
      const { ipcMain } = await enableCloseToTray(bridge, electronModule, {
        getMainWindow: () => win,
      });

      await ipcMain.handlers.get("netcatty:globalHotkey:register")(null, { hotkey: "Ctrl + `" });
      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);

      toggleWindow();

      assert.equal(win.focusCalls, 1);
      assert.equal(getPendingTimerCount(), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
    });
  });
});

test("openMainWindow cancels a pending fullscreen hide before showing the window", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      const win = new FakeWindow({ fullscreen: true });
      win.show = function showWithoutEmit() {
        this.showCalls += 1;
        this.visible = true;
      };
      electronModule.BrowserWindow.getAllWindows = () => [win];
      const { ipcMain } = await enableCloseToTray(bridge, electronModule, {
        getMainWindow: () => win,
      });

      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);

      await ipcMain.handlers.get("netcatty:trayPanel:openMainWindow")();

      assert.equal(win.showCalls, 1);
      assert.equal(getPendingTimerCount(), 0);

      const flushed = flushNextTimer();
      assert.equal(flushed, false);
      assert.equal(win.hideCalls, 0);
    });
  });
});

test("openMainWindow notifies renderer to lock on reopen", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  const win = new FakeWindow();
  electronModule.BrowserWindow.getAllWindows = () => [win];
  const { ipcMain } = await enableCloseToTray(bridge, electronModule);

  await ipcMain.handlers.get("netcatty:trayPanel:openMainWindow")();

  assert.deepEqual(win.sentMessages, [["netcatty:app-lock:reopen"]]);
});

test("tray session menu reveal cancels a pending fullscreen hide before focusing a session", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const appLockController = createAppLockControllerStub();
    const win = new FakeWindow({ fullscreen: true });
    win.show = function showWithoutEmit() {
      this.showCalls += 1;
      this.visible = true;
    };
    electronModule.BrowserWindow.getAllWindows = () => [win];
    bridge.init({
      electronModule,
      getMainWindow: () => win,
      getAppLockController: () => appLockController,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await withPlatform("darwin", async () => {
      await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });
      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);
    });

    await withPlatform("linux", async () => {
      await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
        sessions: [{ id: "s1", label: "dev", hostLabel: "dev.example", status: "connected" }],
      });

      const sessionItem = bridge.getTray().contextMenu.template
        .filter((item) => typeof item.click === "function")
        .find((item) => String(item.label).includes("dev.example"));
      sessionItem.click();
      await Promise.resolve();

      assert.equal(win.showCalls, 1);
      assert.equal(getPendingTimerCount(), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
      assert.equal(flushNextTimer(), false);
      assert.equal(win.hideCalls, 0);
      assert.deepEqual(appLockController.setLockedCalls, []);
      assert.deepEqual(win.sentMessages.slice(0, 2), [
        ["netcatty:app-lock:reopen"],
        ["netcatty:tray:focusSession", "s1"],
      ]);
    });
  });
});

test("tray menu click on a popped-out tab does not focus or show the hidden main window", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  const win = new FakeWindow({ visible: false });
  electronModule.BrowserWindow.getAllWindows = () => [win];
  bridge.init({ electronModule, getMainWindow: () => win });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);

  await withPlatform("linux", async () => {
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });
    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      sessions: [{
        id: "s-pop",
        label: "prod",
        hostLabel: "prod.example",
        status: "connected",
        aiHidden: false,
        poppedOut: true,
      }],
    });

    const sessionItem = bridge.getTray().contextMenu.template
      .filter((item) => typeof item.click === "function")
      .find((item) => String(item.label).includes("prod.example"));
    assert.ok(sessionItem);
    sessionItem.click();
    await Promise.resolve();

    assert.equal(win.showCalls, 0);
    assert.deepEqual(win.sentMessages, [["netcatty:tray:focusSession", "s-pop"]]);
    bridge.cleanup();
  });
});

test("tray port-forward menu reveal cancels a pending fullscreen hide before toggling", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const appLockController = createAppLockControllerStub();
    const win = new FakeWindow({ fullscreen: true });
    win.show = function showWithoutEmit() {
      this.showCalls += 1;
      this.visible = true;
    };
    electronModule.BrowserWindow.getAllWindows = () => [win];
    bridge.init({
      electronModule,
      getAppLockController: () => appLockController,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await withPlatform("darwin", async () => {
      await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });
      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);
    });

    await withPlatform("linux", async () => {
      await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
        portForwardRules: [{
          id: "pf1",
          label: "ssh",
          type: "local",
          localPort: 8080,
          remoteHost: "host",
          remotePort: 80,
          status: "active",
        }],
      });

      const portForwardItem = bridge.getTray().contextMenu.template
        .filter((item) => typeof item.click === "function")
        .find((item) => String(item.label).includes("ssh"));
      portForwardItem.click();

      assert.equal(win.showCalls, 1);
      assert.equal(getPendingTimerCount(), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
      assert.equal(flushNextTimer(), false);
      assert.equal(win.hideCalls, 0);
      assert.deepEqual(appLockController.setLockedCalls, []);
      assert.deepEqual(win.sentMessages.slice(0, 2), [
        ["netcatty:app-lock:reopen"],
        ["netcatty:tray:togglePortForward", "pf1", false],
      ]);
    });
  });
});

test("closing the window clears a pending fullscreen hide", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      await enableCloseToTray(bridge);

      const win = new FakeWindow({ fullscreen: true });

      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);
      assert.equal(win.listenerCount("leave-full-screen"), 1);
      assert.equal(win.listenerCount("closed"), 1);

      win.destroyed = true;
      win.emit("closed");

      assert.equal(getPendingTimerCount(), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
      assert.equal(flushNextTimer(), false);
      assert.equal(win.hideCalls, 0);
    });
  });
});

test("disabling close-to-tray clears a pending fullscreen hide", async () => {
  await withPatchedTimers(async ({ flushNextTimer, getPendingTimerCount }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      const win = new FakeWindow({ fullscreen: true });
      electronModule.BrowserWindow.getAllWindows = () => [win];
      const { ipcMain } = await enableCloseToTray(bridge, electronModule, {
        getMainWindow: () => win,
      });

      const result = bridge.handleWindowClose({ preventDefault() {} }, win);
      assert.equal(result, true);
      assert.equal(getPendingTimerCount(), 1);

      await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: false });

      assert.equal(getPendingTimerCount(), 0);
      assert.equal(win.listenerCount("leave-full-screen"), 0);
      assert.equal(win.listenerCount("closed"), 0);
      assert.equal(flushNextTimer(), false);
      assert.equal(win.hideCalls, 0);
    });
  });
});

test("handleWindowClose hides immediately when tray close is used outside fullscreen", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    await enableCloseToTray(bridge);

    const win = new FakeWindow({ fullscreen: false });
    let prevented = false;

    const result = bridge.handleWindowClose({ preventDefault() { prevented = true; } }, win);

    assert.equal(result, true);
    assert.equal(prevented, true);
    assert.deepEqual(win.setFullScreenCalls, []);
    assert.equal(win.hideCalls, 1);
  });
});

test("handleWindowClose locks app runtime before hiding to tray", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const appLockController = createAppLockControllerStub();
    bridge.init({
      electronModule: createElectronStub(),
      getAppLockController: () => appLockController,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });

    const win = new FakeWindow({ fullscreen: false });
    bridge.handleWindowClose({ preventDefault() {} }, win);

    assert.deepEqual(appLockController.setLockedCalls, ["background"]);
    assert.equal(win.hideCalls, 1);
  });
});

test("handleWindowClose stays in close-to-tray mode even if hide fails", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const appLockController = createAppLockControllerStub();
    bridge.init({
      electronModule: createElectronStub(),
      getAppLockController: () => appLockController,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });

    const win = new FakeWindow({ fullscreen: false });
    win.hide = function failingHide() {
      throw new Error("hide failed");
    };
    let prevented = false;

    const result = bridge.handleWindowClose({ preventDefault() { prevented = true; } }, win);

    assert.equal(result, true);
    assert.equal(prevented, true);
    assert.equal(win.visible, true);
    assert.deepEqual(appLockController.setLockedCalls, []);
  });
});

test("tray icon event registration is platform-dependent", async () => {
  // Test win32 platform
  await withPlatform("win32", async () => {
    const bridge = loadBridge();
    await enableCloseToTray(bridge);
    const trayInstance = bridge.getTray();
    assert.ok(trayInstance, "Tray instance should be created");
    assert.ok(trayInstance.handlers.has("click"), "win32 tray should have click handler");
    assert.ok(trayInstance.handlers.has("right-click"), "win32 tray should have right-click handler");
    assert.equal(trayInstance.contextMenu, null, "win32 tray should not set a context menu");
    bridge.cleanup();
  });

  // Test Linux platform
  await withPlatform("linux", async () => {
    const bridge = loadBridge();
    const { ipcMain } = await enableCloseToTray(bridge);
    const trayInstance = bridge.getTray();
    assert.ok(trayInstance, "Tray instance should be created");
    assert.ok(trayInstance.handlers.has("click"), "linux tray should have click handler");
    assert.ok(!trayInstance.handlers.has("right-click"), "linux tray should not use right-click handler");
    assert.ok(trayInstance.contextMenu, "linux tray should have a native context menu");
    const labels = trayInstance.contextMenu.template.map((item) => item.label);
    assert.ok(labels.includes("Open Main Window"), "linux context menu should include Open Main Window");
    assert.ok(labels.includes("Quit"), "linux context menu should include Quit");

    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      sessions: [{ id: "s1", label: "dev", hostLabel: "dev.example", status: "connected" }],
    });
    const updatedLabels = trayInstance.contextMenu.template
      .map((item) => item.label)
      .filter(Boolean);
    assert.ok(
      updatedLabels.some((label) => label.includes("dev.example")),
      "linux context menu should rebuild when tray menu data changes",
    );

    const win = new FakeWindow();
    win.minimized = true;
    const initializedElectronModule = {
        ...createElectronStub(),
        BrowserWindow: {
          getAllWindows() {
            return [win];
          },
        },
      };
    bridge.init({
      electronModule: initializedElectronModule,
      getMainWindow: () => win,
      getAppLockController: () => null,
    });
    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      sessions: [{ id: "s1", label: "dev", hostLabel: "dev.example", status: "connected" }],
      portForwardRules: [{ id: "pf1", label: "ssh", type: "local", localPort: 8080, remoteHost: "host", remotePort: 80, status: "active" }],
    });
    const clickableItems = bridge.getTray().contextMenu.template.filter((item) => typeof item.click === "function");
    const sessionItem = clickableItems.find((item) => String(item.label).includes("dev.example"));
    const portForwardItem = clickableItems.find((item) => String(item.label).includes("ssh"));

    sessionItem.click();
    await Promise.resolve();
    assert.deepEqual(win.sentMessages.slice(0, 2), [
      ["netcatty:app-lock:reopen"],
      ["netcatty:tray:focusSession", "s1"],
    ]);

    win.sentMessages = [];
    portForwardItem.click();
    assert.deepEqual(win.sentMessages.slice(0, 2), [
      ["netcatty:app-lock:reopen"],
      ["netcatty:tray:togglePortForward", "pf1", false],
    ]);
    bridge.cleanup();
  });

  // Locked runtime defers the toggle until unlock, while still reopening the window.
  await withPlatform("linux", async () => {
    const bridge = loadBridge();
    const appLockController = createAppLockControllerStub();
    const win = new FakeWindow();
    win.minimized = true;
    const initializedElectronModule = {
        ...createElectronStub(),
        BrowserWindow: {
          getAllWindows() {
            return [win];
          },
        },
      };
    bridge.init({
      electronModule: initializedElectronModule,
      getMainWindow: () => win,
      getAppLockController: () => appLockController,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });
    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      portForwardRules: [{
        id: "pf1",
        label: "ssh",
        type: "local",
        localPort: 8080,
        remoteHost: "host",
        remotePort: 80,
        status: "active",
      }],
    });

    const portForwardItem = bridge.getTray().contextMenu.template
      .filter((item) => typeof item.click === "function")
      .find((item) => String(item.label).includes("ssh"));
    appLockController.setLocked("background");
    portForwardItem.click();

    assert.deepEqual(win.sentMessages, [
      ["netcatty:app-lock:reopen"],
    ], "toggle must not fire while runtime is locked");
    assert.equal(bridge.__getPendingPortForwardTogglesForTests().length, 1);

    appLockController.unlock();
    assert.deepEqual(win.sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:tray:togglePortForward", "pf1", false],
    ], "queued toggle flushes after unlock");
    assert.equal(bridge.__getPendingPortForwardTogglesForTests().length, 0);
    bridge.cleanup();
  });

  // Test other platform (darwin)
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    await enableCloseToTray(bridge);
    const trayInstance = bridge.getTray();
    assert.ok(trayInstance, "Tray instance should be created");
    assert.ok(trayInstance.handlers.has("click"), "darwin tray should have click handler");
    assert.ok(!trayInstance.handlers.has("right-click"), "darwin tray should not have right-click handler");
    assert.equal(trayInstance.contextMenu, null, "darwin tray should not set a context menu");
    bridge.cleanup();
  });
});

test("native tray sends an explicit stop for a runtime-present error rule", async () => {
  await withPlatform("linux", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const win = new FakeWindow();
    win.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [win];
    const { ipcMain } = await enableCloseToTray(bridge, electronModule);

    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      portForwardRules: [{
        id: "cleanup-failed-rule",
        label: "Cleanup failed",
        type: "local",
        localPort: 8080,
        remoteHost: "127.0.0.1",
        remotePort: 80,
        status: "error",
        canStop: true,
      }],
    });

    const ruleItem = bridge.getTray().contextMenu.template.find(
      (item) => item.label?.includes("Cleanup failed"),
    );
    assert.ok(ruleItem);
    ruleItem.click();
    assert.deepEqual(sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:tray:togglePortForward", "cleanup-failed-rule", false],
    ]);
    bridge.cleanup();
  });
});

test("mac dock menu lists saved hosts and forwards connect actions", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const win = new FakeWindow();
    win.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [win];

    bridge.init({
      electronModule,
      getMainWindow: () => win,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      hosts: [
        { id: "plain", label: "Plain Host", hostname: "plain.example" },
        { id: "pinned", label: "Pinned Host", hostname: "pinned.example", pinned: true },
        { id: "recent", label: "Recent Host", hostname: "recent.example", lastConnectedAt: 20 },
      ],
    });

    const dockTemplate = electronModule.app.dock.menu?.template ?? [];
    const connectionMenu = dockTemplate.find((item) => item.label === "New Connection");

    assert.ok(connectionMenu, "dock menu should expose a new connection submenu");
    assert.deepEqual(
      connectionMenu.submenu.map((item) => item.label),
      ["Pinned Host", "Recent Host", "Plain Host"],
    );

    await connectionMenu.submenu[0].click();

    assert.deepEqual(sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:trayPanel:connectToHost", "pinned"],
    ]);
  });
});

test("mac dock host connections wait until App Lock is unlocked", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const appLockController = createAppLockControllerStub();
    const sentMessages = [];
    const win = new FakeWindow();
    win.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [win];

    bridge.init({
      electronModule,
      getMainWindow: () => win,
      getAppLockController: () => appLockController,
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      hosts: [{ id: "target", label: "Target Host", hostname: "target.example" }],
    });

    const unlockedTemplate = electronModule.app.dock.menu.template;
    const staleHostItem = unlockedTemplate
      .find((item) => item.label === "New Connection")
      .submenu[0];
    appLockController.setLocked("manual");

    const lockedTemplate = electronModule.app.dock.menu.template;
    const lockedConnectionMenu = lockedTemplate.find((item) => item.label === "New Connection");
    assert.equal(lockedConnectionMenu.enabled, false);
    assert.deepEqual(lockedConnectionMenu.submenu.map((item) => item.label), ["No Saved Hosts"]);

    await staleHostItem.click();
    assert.deepEqual(sentMessages, [["netcatty:app-lock:reopen"]]);

    appLockController.unlock();
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:trayPanel:connectToHost", "target"],
    ]);
    bridge.cleanup();
  });
});

test("mac dock host click creates a main window when none exists", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const createdWin = new FakeWindow();
    createdWin.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [];
    let createCalls = 0;

    bridge.init({
      electronModule,
      ensureMainWindow: async () => {
        createCalls += 1;
        return createdWin;
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      hosts: [
        { id: "target", label: "Target Host", hostname: "target.example" },
      ],
    });

    const dockTemplate = electronModule.app.dock.menu?.template ?? [];
    const connectionMenu = dockTemplate.find((item) => item.label === "New Connection");

    await connectionMenu.submenu[0].click();

    assert.equal(createCalls, 1);
    assert.deepEqual(sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:trayPanel:connectToHost", "target"],
    ]);
  });
});

test("mac dock host click waits for a newly created main window to be ready", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const createdWin = new FakeWindow();
    createdWin.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [];
    let releaseReady;

    bridge.init({
      electronModule,
      ensureMainWindow: async () => createdWin,
      sendWhenRendererReady: async (win, channel, payload) => {
        assert.equal(win, createdWin);
        await new Promise((resolve) => {
          releaseReady = resolve;
        });
        win.webContents.send(channel, payload);
        return { success: true };
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      hosts: [
        { id: "target", label: "Target Host", hostname: "target.example" },
      ],
    });

    const dockTemplate = electronModule.app.dock.menu?.template ?? [];
    const connectionMenu = dockTemplate.find((item) => item.label === "New Connection");
    const clickPromise = connectionMenu.submenu[0].click();

    for (let i = 0; i < 5 && !releaseReady; i += 1) {
      await Promise.resolve();
    }
    assert.deepEqual(sentMessages, [["netcatty:app-lock:reopen"]]);

    releaseReady();
    await clickPromise;

    assert.deepEqual(sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:trayPanel:connectToHost", "target"],
    ]);
  });
});

test("mac dock host click waits for a tracked main window to be ready", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const win = new FakeWindow();
    win.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [win];
    let releaseReady;
    let createCalls = 0;

    bridge.init({
      electronModule,
      getMainWindow: () => win,
      ensureMainWindow: async () => {
        createCalls += 1;
        return win;
      },
      sendWhenRendererReady: async (target, channel, payload) => {
        assert.equal(target, win);
        await new Promise((resolve) => {
          releaseReady = resolve;
        });
        target.webContents.send(channel, payload);
        return { success: true };
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
      hosts: [
        { id: "target", label: "Target Host", hostname: "target.example" },
      ],
    });

    const dockTemplate = electronModule.app.dock.menu?.template ?? [];
    const connectionMenu = dockTemplate.find((item) => item.label === "New Connection");
    const clickPromise = connectionMenu.submenu[0].click();

    for (let i = 0; i < 5 && !releaseReady; i += 1) {
      await Promise.resolve();
    }
    assert.equal(createCalls, 0);
    assert.deepEqual(sentMessages, [["netcatty:app-lock:reopen"]]);

    releaseReady();
    await clickPromise;

    assert.deepEqual(sentMessages, [
      ["netcatty:app-lock:reopen"],
      ["netcatty:trayPanel:connectToHost", "target"],
    ]);
  });
});

test("mac dock open main window creates a main window when none exists", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const createdWin = new FakeWindow();
    electronModule.BrowserWindow.getAllWindows = () => [];
    let createCalls = 0;

    bridge.init({
      electronModule,
      ensureMainWindow: async () => {
        createCalls += 1;
        return createdWin;
      },
    });

    const dockTemplate = electronModule.app.dock.menu?.template ?? [];
    const openMainItem = dockTemplate.find((item) => item.label === "Open Main Window");

    await openMainItem.click();

    assert.equal(createCalls, 1);
    assert.equal(createdWin.showCalls, 1);
  });
});

test("tray panel open main window creates a main window when none exists", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const createdWin = new FakeWindow();
    electronModule.BrowserWindow.getAllWindows = () => [];
    let createCalls = 0;

    bridge.init({
      electronModule,
      ensureMainWindow: async () => {
        createCalls += 1;
        return createdWin;
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    await ipcMain.handlers.get("netcatty:trayPanel:openMainWindow")();

    assert.equal(createCalls, 1);
    assert.equal(createdWin.showCalls, 1);
  });
});

test("tray panel session jump waits for a newly created main window to be ready", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const createdWin = new FakeWindow();
    createdWin.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [];
    let releaseReady;

    bridge.init({
      electronModule,
      ensureMainWindow: async () => createdWin,
      sendWhenRendererReady: async (win, channel, payload) => {
        assert.equal(win, createdWin);
        await new Promise((resolve) => {
          releaseReady = resolve;
        });
        win.webContents.send(channel, payload);
        return { success: true };
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    const jumpPromise = ipcMain.handlers.get("netcatty:trayPanel:jumpToSession")(null, "session-1");

    for (let i = 0; i < 5 && !releaseReady; i += 1) {
      await Promise.resolve();
    }
    assert.deepEqual(sentMessages, []);

    releaseReady();
    await jumpPromise;

    assert.deepEqual(sentMessages, [["netcatty:trayPanel:jumpToSession", "session-1"]]);
  });
});

test("tray panel session close forwards without focusing the main window", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const mainWin = new FakeWindow();
    mainWin.visible = false;
    mainWin.focused = false;
    mainWin.webContents = {
      send(channel, ...args) {
        sentMessages.push([channel, ...args]);
      },
    };
    electronModule.BrowserWindow.getAllWindows = () => [mainWin];
    let createCalls = 0;

    bridge.init({
      electronModule,
      getMainWindow: () => mainWin,
      ensureMainWindow: async () => {
        createCalls += 1;
        return mainWin;
      },
      sendWhenRendererReady: async (win, channel, payload) => {
        assert.equal(win, mainWin);
        win.webContents.send(channel, payload);
        return { success: true };
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    const result = await ipcMain.handlers.get("netcatty:trayPanel:closeSession")(null, "session-1");

    assert.deepEqual(result, { success: true });
    assert.deepEqual(sentMessages, [["netcatty:trayPanel:closeSession", "session-1"]]);
    assert.equal(createCalls, 0);
    assert.equal(mainWin.showCalls, 0);
    assert.equal(mainWin.focusCalls, 0);
    assert.equal(mainWin.isVisible(), false);
  });
});

test("tray panel session close does not create a missing main window", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    electronModule.BrowserWindow.getAllWindows = () => [];
    let createCalls = 0;

    bridge.init({
      electronModule,
      getMainWindow: () => null,
      ensureMainWindow: async () => {
        createCalls += 1;
        return new FakeWindow();
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);

    const result = await ipcMain.handlers.get("netcatty:trayPanel:closeSession")(null, "stale-session");

    assert.deepEqual(result, { success: false, error: "Main window is not available" });
    assert.equal(createCalls, 0);
  });
});

test("tray menu updates refresh an already open tray panel", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];

    class FakePanelWindow extends FakeWindow {
      constructor() {
        super();
        const webContents = new EventEmitter();
        webContents.send = (channel, ...args) => {
          sentMessages.push([channel, ...args]);
        };
        this.webContents = webContents;
      }

      async loadURL() {}
      getBounds() { return { width: 360, height: 520 }; }
      setBounds() {}
      destroy() { this.destroyed = true; }
    }

    FakePanelWindow.getAllWindows = () => [];
    electronModule.BrowserWindow = FakePanelWindow;
    electronModule.screen = {
      getDisplayNearestPoint: () => ({ workArea: { x: 0, y: 0, width: 1440, height: 900 } }),
    };

    const { ipcMain } = await enableCloseToTray(bridge, electronModule);
    const trayInstance = bridge.getTray();
    trayInstance.getBounds = () => ({ x: 100, y: 0, width: 24, height: 24 });
    trayInstance.handlers.get("click")();

    sentMessages.length = 0;
    const sessions = [{ id: "remaining", label: "Remaining", status: "connected" }];
    await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, { sessions });

    assert.deepEqual(sentMessages, [["netcatty:trayPanel:setMenuData", {
      sessions,
      portForwardRules: [],
      hosts: [],
    }]]);
    bridge.cleanup();
  });
});

test("toggleWindowVisibility show path delegates to showAndFocusMainWindow on win32", async () => {
  await withPlatform("win32", async () => {
    const windowManagerPath = require.resolve("./windowManager.cjs");
    const actualWindowManager = require(windowManagerPath);
    const showCalls = [];
    let appFocusCalls = 0;

    require.cache[windowManagerPath].exports = {
      ...actualWindowManager,
      showAndFocusMainWindow(win) {
        showCalls.push(win);
        return true;
      },
    };

    try {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      electronModule.app.focus = () => {
        appFocusCalls += 1;
      };
      const win = new FakeWindow();
      win.visible = false;
      win.focused = false;
      electronModule.BrowserWindow.getAllWindows = () => [win];
      let toggleWindow = null;
      electronModule.globalShortcut.register = (_accelerator, handler) => {
        toggleWindow = handler;
        return true;
      };
      const { ipcMain } = await enableCloseToTray(bridge, electronModule);
      await ipcMain.handlers.get("netcatty:globalHotkey:register")(null, { hotkey: "Ctrl + `" });

      assert.ok(toggleWindow, "expected global hotkey handler to register");
      toggleWindow();

      assert.equal(showCalls.length, 1);
      assert.equal(showCalls[0], win);
      assert.equal(appFocusCalls, 1);
      assert.equal(win.showCalls, 0, "should not call bare win.show()");
      assert.equal(win.focusCalls, 0, "should not call bare win.focus()");
    } finally {
      require.cache[windowManagerPath].exports = actualWindowManager;
    }
  });
});

test("openMainWindow delegates to showAndFocusMainWindow on win32", async () => {
  await withPlatform("win32", async () => {
    const windowManagerPath = require.resolve("./windowManager.cjs");
    const actualWindowManager = require(windowManagerPath);
    const showCalls = [];

    require.cache[windowManagerPath].exports = {
      ...actualWindowManager,
      showAndFocusMainWindow(win) {
        showCalls.push(win);
        return true;
      },
    };

    try {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      electronModule.app.focus = () => {};
      const win = new FakeWindow();
      win.visible = false;
      electronModule.BrowserWindow.getAllWindows = () => [win];
      const { ipcMain } = await enableCloseToTray(bridge, electronModule, {
        getMainWindow: () => win,
      });

      await ipcMain.handlers.get("netcatty:trayPanel:openMainWindow")();

      assert.equal(showCalls.length, 1);
      assert.equal(showCalls[0], win);
      assert.equal(win.showCalls, 0);
      assert.equal(win.focusCalls, 0);
    } finally {
      require.cache[windowManagerPath].exports = actualWindowManager;
    }
  });
});

test("toggleWindowVisibility focuses visible-but-unfocused windows via showAndFocusMainWindow", async () => {
  await withPlatform("win32", async () => {
    const windowManagerPath = require.resolve("./windowManager.cjs");
    const actualWindowManager = require(windowManagerPath);
    const showCalls = [];

    require.cache[windowManagerPath].exports = {
      ...actualWindowManager,
      showAndFocusMainWindow(win) {
        showCalls.push(win);
        return true;
      },
    };

    try {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      electronModule.app.focus = () => {};
      const win = new FakeWindow();
      win.visible = true;
      win.focused = false;
      electronModule.BrowserWindow.getAllWindows = () => [win];
      let toggleWindow = null;
      electronModule.globalShortcut.register = (_accelerator, handler) => {
        toggleWindow = handler;
        return true;
      };
      const { ipcMain } = await enableCloseToTray(bridge, electronModule);
      await ipcMain.handlers.get("netcatty:globalHotkey:register")(null, { hotkey: "Ctrl + `" });

      toggleWindow();

      assert.equal(showCalls.length, 1);
      assert.equal(win.hideCalls, 0);
    } finally {
      require.cache[windowManagerPath].exports = actualWindowManager;
    }
  });
});

function installFakeTrayPanelWindow(electronModule, { getBoundsSize } = {}) {
  class FakePanelWindow extends EventEmitter {
    constructor(opts = {}) {
      super();
      FakePanelWindow.instances.push(this);
      this.opts = opts;
      this.bounds = {
        x: 0,
        y: 0,
        width: opts.width,
        height: opts.height,
      };
      this.setBoundsCalls = [];
      this.destroyed = false;
      this.visible = false;
      this.showCalls = 0;
      this.focusCalls = 0;
      this.loadURLCalls = [];
      this.sentMessages = [];
      const webContents = new EventEmitter();
      webContents.send = (...args) => this.sentMessages.push(args);
      this.webContents = webContents;
    }

    async loadURL(url) { this.loadURLCalls.push(url); }
    getBounds() {
      if (getBoundsSize) return { ...this.bounds, ...getBoundsSize };
      return { ...this.bounds };
    }
    setBounds(next) {
      this.setBoundsCalls.push({ ...next });
      this.bounds = { ...this.bounds, ...next };
    }
    isDestroyed() {
      return this.destroyed;
    }
    isVisible() {
      return this.visible;
    }
    show() {
      this.showCalls += 1;
      this.visible = true;
      this.emit("show");
    }
    hide() {
      this.visible = false;
    }
    focus() { this.focusCalls += 1; }
    destroy() {
      this.destroyed = true;
      this.emit("closed");
    }
  }

  FakePanelWindow.instances = [];
  FakePanelWindow.getAllWindows = () => [];
  electronModule.BrowserWindow = FakePanelWindow;
  return FakePanelWindow;
}

function createTrayPanelTestContext() {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  const FakePanelWindow = installFakeTrayPanelWindow(electronModule);
  electronModule.screen = {
    getDisplayNearestPoint: () => ({ workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
  };
  return { bridge, electronModule, FakePanelWindow };
}

test("Windows tray creation pre-warms a hidden panel and the first right-click reuses it immediately", async () => {
  await withPlatform("win32", async () => {
    const { bridge, electronModule, FakePanelWindow } = createTrayPanelTestContext();
    try {
      const { ipcMain } = await enableCloseToTray(bridge, electronModule);
      assert.ok(bridge.getTray());
      assert.equal(FakePanelWindow.instances.length, 0, "warm-up must yield first");
      flushImmediates();
      const panel = bridge.getTrayPanelWindow();
      assert.equal(FakePanelWindow.instances.length, 1);
      assert.equal(panel.opts.show, false);
      assert.equal(panel.loadURLCalls.length, 1);
      assert.match(panel.loadURLCalls[0], /#\/tray$/);
      assert.equal(panel.showCalls, 0);
      assert.equal(panel.focusCalls, 0);

      panel.webContents.emit("did-finish-load");
      assert.equal(panel.visible, false);
      assert.equal(panel.showCalls, 0);
      await ipcMain.handlers.get("netcatty:tray:updateMenuData")(null, {
        sessions: [{ id: "warm-session", label: "Warm session", status: "connected" }],
      });
      panel.sentMessages.length = 0;
      bridge.getTray().handlers.get("right-click")();
      assert.equal(bridge.getTrayPanelWindow(), panel);
      assert.equal(panel.showCalls, 1);
      assert.equal(panel.focusCalls, 1);
      assert.equal(FakePanelWindow.instances.length, 1);
      assert.equal(panel.loadURLCalls.length, 1);
      assert.ok(panel.sentMessages.some(([channel, data]) =>
        channel === "netcatty:trayPanel:setMenuData" && data.sessions[0]?.id === "warm-session"));
      assert.ok(panel.sentMessages.some(([channel]) => channel === "netcatty:app-lock:reopen"));
    } finally {
      bridge.cleanup();
    }
  });
});

for (const cancelPendingShow of [false, true]) {
  test(`Windows right-click during pre-warm ${cancelPendingShow ? "can cancel a pending show" : "waits for did-finish-load"}`, async () => {
    await withPlatform("win32", async () => {
      const { bridge, electronModule, FakePanelWindow } = createTrayPanelTestContext();
      try {
        await enableCloseToTray(bridge, electronModule);
        flushImmediates();
        const panel = bridge.getTrayPanelWindow();
        const rightClick = bridge.getTray().handlers.get("right-click");
        rightClick();
        assert.equal(panel.showCalls, 0);
        assert.equal(panel.focusCalls, 0);
        if (cancelPendingShow) rightClick();
        panel.webContents.emit("did-finish-load");
        assert.equal(panel.showCalls, cancelPendingShow ? 0 : 1);
        assert.equal(panel.focusCalls, cancelPendingShow ? 0 : 1);
        assert.equal(FakePanelWindow.instances.length, 1);
      } finally {
        bridge.cleanup();
      }
    });
  });
}

for (const idleDestroyMs of [undefined, "20000"]) {
  test(`Windows pre-warmed tray panel ${idleDestroyMs ? "can opt into idle destruction before the first right-click" : "stays warm past 20s without interaction by default"}`, async () => {
    const previous = process.env.NETCATTY_TRAY_IDLE_DESTROY_MS;
    if (idleDestroyMs === undefined) delete process.env.NETCATTY_TRAY_IDLE_DESTROY_MS;
    else process.env.NETCATTY_TRAY_IDLE_DESTROY_MS = idleDestroyMs;
    try {
      await withPatchedTimers(async ({ advanceTimersByTime, getPendingTimerCount }) => {
        await withPlatform("win32", async () => {
          const { bridge, electronModule, FakePanelWindow } = createTrayPanelTestContext();
          try {
            await enableCloseToTray(bridge, electronModule);
            flushImmediates();
            const panel = bridge.getTrayPanelWindow();
            assert.ok(panel);
            assert.equal(panel.visible, false);
            assert.equal(panel.showCalls, 0);
            assert.equal(getPendingTimerCount(), idleDestroyMs ? 1 : 0);
            advanceTimersByTime(19_999);
            assert.equal(panel.destroyed, false);
            assert.equal(bridge.getTrayPanelWindow(), panel);
            if (idleDestroyMs) {
              advanceTimersByTime(1_001);
              assert.equal(panel.destroyed, true);
              assert.equal(bridge.getTrayPanelWindow(), null);
              bridge.getTray().handlers.get("right-click")();
              const replacement = bridge.getTrayPanelWindow();
              assert.notEqual(replacement, panel);
              assert.equal(FakePanelWindow.instances.length, 2);
              assert.equal(replacement.showCalls, 0);
              replacement.webContents.emit("did-finish-load");
              assert.equal(replacement.showCalls, 1);
              assert.equal(replacement.focusCalls, 1);
            } else {
              advanceTimersByTime(60_000);
              assert.equal(panel.destroyed, false);
              assert.equal(bridge.getTrayPanelWindow(), panel);
              assert.equal(getPendingTimerCount(), 0);
            }
          } finally {
            bridge.cleanup();
          }
        });
      });
    } finally {
      if (previous === undefined) delete process.env.NETCATTY_TRAY_IDLE_DESTROY_MS;
      else process.env.NETCATTY_TRAY_IDLE_DESTROY_MS = previous;
    }
  });
}

for (const idleDestroyMs of [undefined, "20000"]) {
  test(`Windows hidden tray panel ${idleDestroyMs ? "can opt into idle destruction" : "stays warm past 20s by default"}`, async () => {
    const previous = process.env.NETCATTY_TRAY_IDLE_DESTROY_MS;
    if (idleDestroyMs === undefined) delete process.env.NETCATTY_TRAY_IDLE_DESTROY_MS;
    else process.env.NETCATTY_TRAY_IDLE_DESTROY_MS = idleDestroyMs;
    try {
      await withPatchedTimers(async ({ advanceTimersByTime, getPendingTimerCount }) => {
        await withPlatform("win32", async () => {
          const { bridge, electronModule, FakePanelWindow } = createTrayPanelTestContext();
          try {
            await enableCloseToTray(bridge, electronModule);
            flushImmediates();
            const panel = bridge.getTrayPanelWindow();
            panel.webContents.emit("did-finish-load");
            const rightClick = bridge.getTray().handlers.get("right-click");
            rightClick();
            rightClick();
            assert.equal(panel.visible, false);
            assert.equal(getPendingTimerCount(), idleDestroyMs ? 1 : 0);
            advanceTimersByTime(19_999);
            assert.equal(panel.destroyed, false);
            advanceTimersByTime(1_001);
            assert.equal(panel.destroyed, Boolean(idleDestroyMs));
            rightClick();
            if (idleDestroyMs) {
              const replacement = bridge.getTrayPanelWindow();
              assert.notEqual(replacement, panel);
              assert.equal(FakePanelWindow.instances.length, 2);
              assert.equal(replacement.showCalls, 0);
              replacement.webContents.emit("did-finish-load");
              assert.equal(replacement.showCalls, 1);
              assert.equal(replacement.focusCalls, 1);
            } else {
              assert.equal(bridge.getTrayPanelWindow(), panel);
              assert.equal(FakePanelWindow.instances.length, 1);
              assert.equal(panel.loadURLCalls.length, 1);
              assert.equal(panel.showCalls, 2);
              assert.equal(panel.focusCalls, 2);
            }
          } finally {
            bridge.cleanup();
          }
        });
      });
    } finally {
      if (previous === undefined) delete process.env.NETCATTY_TRAY_IDLE_DESTROY_MS;
      else process.env.NETCATTY_TRAY_IDLE_DESTROY_MS = previous;
    }
  });
}

test("hiding the tray icon destroys the pre-warmed panel and restoring it pre-warms again", async () => {
  await withPlatform("win32", async () => {
    const { bridge, electronModule, FakePanelWindow } = createTrayPanelTestContext();
    try {
      const { ipcMain } = await enableCloseToTray(bridge, electronModule);
      flushImmediates();
      const panel = bridge.getTrayPanelWindow();
      await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
      assert.equal(panel.destroyed, true);
      assert.equal(bridge.getTrayPanelWindow(), null);
      flushImmediates();
      assert.equal(FakePanelWindow.instances.length, 1);

      await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: true });
      flushImmediates();
      const replacement = bridge.getTrayPanelWindow();
      assert.notEqual(replacement, panel);
      assert.equal(FakePanelWindow.instances.length, 2);
      assert.equal(replacement.loadURLCalls.length, 1);
      bridge.getTray().handlers.get("right-click")();
      panel.webContents.emit("did-finish-load");
      assert.equal(replacement.showCalls, 0, "a destroyed panel's late load cannot show its replacement");
      replacement.webContents.emit("did-finish-load");
      assert.equal(replacement.showCalls, 1);
      bridge.cleanup();
      assert.equal(replacement.destroyed, true);
      assert.equal(bridge.getTrayPanelWindow(), null);
    } finally {
      bridge.cleanup();
    }
  });
});

test("tray pre-warm is skipped without a tray and after removal before the deferred callback", async () => {
  await withPlatform("win32", async () => {
    const { bridge, electronModule, FakePanelWindow } = createTrayPanelTestContext();
    bridge.init({ electronModule, getMainWindow: () => null });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    try {
      flushImmediates();
      assert.equal(FakePanelWindow.instances.length, 0);
      await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: true });
      await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
      flushImmediates();
      assert.equal(FakePanelWindow.instances.length, 0);
      assert.equal(bridge.getTrayPanelWindow(), null);
      await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: true });
      bridge.cleanup();
      flushImmediates();
      assert.equal(FakePanelWindow.instances.length, 0);
    } finally {
      bridge.cleanup();
    }
  });
});

test("Windows right-click places the designed panel above the taskbar from event bounds", async () => {
  await withPlatform("win32", async () => {
    const { placeTrayPanel } = require("./trayPanelBounds.cjs");
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const FakePanelWindow = installFakeTrayPanelWindow(electronModule, {
      getBoundsSize: { width: 720, height: 1040 },
    });
    const workArea = { x: 0, y: 0, width: 1920, height: 1040 };
    const eventBounds = { x: 1680, y: 1044, width: 24, height: 24 };
    electronModule.screen = {
      getCursorScreenPoint: () => ({ x: 1690, y: 1050 }),
      getDisplayNearestPoint: () => ({ workArea }),
    };

    try {
      await enableCloseToTray(bridge, electronModule);
      const trayInstance = bridge.getTray();
      trayInstance.getBounds = () => ({ x: 0, y: 0, width: 0, height: 0 });
      trayInstance.handlers.get("right-click")({}, eventBounds);

      assert.equal(FakePanelWindow.instances.length, 1);
      assert.equal(FakePanelWindow.instances[0].opts.width, 360);
      assert.equal(FakePanelWindow.instances[0].opts.height, 520);
      assert.deepEqual(
        FakePanelWindow.instances[0].setBoundsCalls[0],
        placeTrayPanel({ anchor: eventBounds, workArea, width: 360, height: 520 }),
      );
    } finally {
      bridge.cleanup();
    }
  });
});

test("Windows right-click ignores a y=0 tray.getBounds lie and uses the cursor", async () => {
  await withPlatform("win32", async () => {
    const { placeTrayPanel } = require("./trayPanelBounds.cjs");
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const FakePanelWindow = installFakeTrayPanelWindow(electronModule);
    const workArea = { x: 0, y: 0, width: 1920, height: 1040 };
    const cursor = { x: 1700, y: 1040 };
    electronModule.screen = {
      getCursorScreenPoint: () => cursor,
      getDisplayNearestPoint: () => ({ workArea }),
    };

    try {
      await enableCloseToTray(bridge, electronModule);
      const trayInstance = bridge.getTray();
      trayInstance.getBounds = () => ({ x: 1680, y: 0, width: 24, height: 24 });
      trayInstance.handlers.get("right-click")({});

      assert.deepEqual(
        FakePanelWindow.instances[0].setBoundsCalls[0],
        placeTrayPanel({
          anchor: { x: cursor.x, y: cursor.y, width: 1, height: 1 },
          workArea,
          width: 360,
          height: 520,
        }),
      );
    } finally {
      bridge.cleanup();
    }
  });
});

test("Windows tray activation keeps event bounds when the cursor is on another monitor", async () => {
  await withPlatform("win32", async () => {
    const { placeTrayPanel } = require("./trayPanelBounds.cjs");
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const FakePanelWindow = installFakeTrayPanelWindow(electronModule);
    const workArea = { x: 0, y: 0, width: 1920, height: 1040 };
    const eventBounds = { x: 1680, y: 1044, width: 24, height: 24 };
    const nearestCalls = [];
    electronModule.screen = {
      getCursorScreenPoint: () => ({ x: 2600, y: 400 }),
      getDisplayNearestPoint: (point) => {
        nearestCalls.push(point);
        return { workArea };
      },
    };

    try {
      await enableCloseToTray(bridge, electronModule);
      const trayInstance = bridge.getTray();
      trayInstance.getBounds = () => ({ x: 0, y: 0, width: 0, height: 0 });
      trayInstance.handlers.get("right-click")({}, eventBounds);

      assert.deepEqual(nearestCalls[0], { x: eventBounds.x, y: eventBounds.y });
      assert.deepEqual(
        FakePanelWindow.instances[0].setBoundsCalls[0],
        placeTrayPanel({ anchor: eventBounds, workArea, width: 360, height: 520 }),
      );
    } finally {
      bridge.cleanup();
    }
  });
});

test("macOS tray click still opens the panel below a top menu-bar icon", async () => {
  await withPlatform("darwin", async () => {
    const { placeTrayPanel } = require("./trayPanelBounds.cjs");
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const FakePanelWindow = installFakeTrayPanelWindow(electronModule);
    const workArea = { x: 0, y: 25, width: 1440, height: 875 };
    const eventBounds = { x: 900, y: 0, width: 24, height: 24 };
    electronModule.screen = {
      getCursorScreenPoint: () => ({ x: 910, y: 8 }),
      getDisplayNearestPoint: () => ({ workArea }),
    };

    try {
      await enableCloseToTray(bridge, electronModule);
      const trayInstance = bridge.getTray();
      trayInstance.getBounds = () => eventBounds;
      trayInstance.handlers.get("click")({}, eventBounds);

      assert.deepEqual(
        FakePanelWindow.instances[0].setBoundsCalls[0],
        placeTrayPanel({ anchor: eventBounds, workArea, width: 360, height: 520 }),
      );
    } finally {
      bridge.cleanup();
    }
  });
});

test("pinTrayForHiddenLaunch creates a tray even when close-to-tray is off", () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });

  try {
    assert.equal(bridge.getTray(), null);
    bridge.pinTrayForHiddenLaunch();
    assert.notEqual(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("a hidden-launch tray pin survives close-to-tray being turned off", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);

  try {
    bridge.pinTrayForHiddenLaunch();
    assert.notEqual(bridge.getTray(), null, "hidden-launch cold start must have a tray");

    // The renderer's close-to-tray effect runs on mount and can disable the
    // preference before the pin is released — the tray must not disappear,
    // or a hidden auto-launch becomes an unreachable zombie process.
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: false });
    assert.notEqual(bridge.getTray(), null, "the pin must outlive close-to-tray being disabled");
  } finally {
    bridge.cleanup();
  }
});

test("releasing the hidden-launch tray pin keeps the visible tray when close-to-tray is off", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);

  try {
    bridge.pinTrayForHiddenLaunch();
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: false });
    assert.notEqual(bridge.getTray(), null);

    bridge.releaseHiddenLaunchTrayPin();

    assert.notEqual(bridge.getTray(), null, "show-tray-icon=on keeps the tray visible");
  } finally {
    bridge.cleanup();
  }
});

test("releasing the hidden-launch tray pin hides the icon when requested", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);

  try {
    bridge.pinTrayForHiddenLaunch();
    await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
    assert.notEqual(bridge.getTray(), null, "the hidden launch keeps its recovery icon");

    bridge.releaseHiddenLaunchTrayPin();

    assert.equal(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("releasing the hidden-launch tray pin keeps the tray if close-to-tray is on", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });
  const { ipcMain } = await enableCloseToTray(bridge, electronModule);

  try {
    bridge.pinTrayForHiddenLaunch();
    assert.notEqual(bridge.getTray(), null);

    bridge.releaseHiddenLaunchTrayPin();

    assert.notEqual(bridge.getTray(), null, "close-to-tray=on should keep the tray regardless of the pin");
    void ipcMain;
  } finally {
    bridge.cleanup();
  }
});

test("releaseHiddenLaunchTrayPin is a no-op when the pin was never set", () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });

  try {
    assert.doesNotThrow(() => bridge.releaseHiddenLaunchTrayPin());
    assert.equal(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("setCloseToTray(false) keeps a visible tray without hiding the window on close", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  const { ipcMain } = await enableCloseToTray(bridge, electronModule);

  try {
    assert.notEqual(bridge.getTray(), null);
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: false });
    assert.notEqual(bridge.getTray(), null);
    assert.equal(bridge.handleWindowClose({ preventDefault() { assert.fail("close was prevented"); } }, new FakeWindow()), false);
  } finally {
    bridge.cleanup();
  }
});

test("setShowTrayIcon(false) destroys the tray even when close-to-tray stays on", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  const { ipcMain } = await enableCloseToTray(bridge, electronModule);

  try {
    assert.notEqual(bridge.getTray(), null);
    const result = await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
    assert.deepEqual(result, { success: true, enabled: false });
    assert.equal(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("handleWindowClose still hides to tray after the icon was hidden by preference", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const { ipcMain } = await enableCloseToTray(bridge, electronModule);

    try {
      await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
      assert.equal(bridge.getTray(), null);

      const win = new FakeWindow({ fullscreen: false });
      let prevented = false;
      const result = bridge.handleWindowClose({ preventDefault() { prevented = true; } }, win);

      assert.equal(result, true);
      assert.equal(prevented, true);
      assert.equal(win.hideCalls, 1);
    } finally {
      bridge.cleanup();
    }
  });
});

test("setShowTrayIcon(true) restores the tray when close-to-tray is on", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  const { ipcMain } = await enableCloseToTray(bridge, electronModule);

  try {
    await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
    assert.equal(bridge.getTray(), null);
    await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: true });
    assert.notEqual(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("setShowTrayIcon(true) creates a tray when close-to-tray is off", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);

  try {
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: false });
    await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: true });
    assert.notEqual(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("setCloseToTray(true) does not recreate the tray while the icon is hidden by preference", async () => {
  const bridge = loadBridge();
  const electronModule = createElectronStub();
  bridge.init({ electronModule, getMainWindow: () => null });
  const ipcMain = createIpcMainStub();
  bridge.registerHandlers(ipcMain);

  try {
    await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
    await ipcMain.handlers.get("netcatty:tray:setCloseToTray")(null, { enabled: true });
    assert.equal(bridge.getTray(), null);
  } finally {
    bridge.cleanup();
  }
});

test("tray panel forwarding start reaches the main renderer coordinator", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const sentMessages = [];
    const mainWin = new FakeWindow();
    mainWin.webContents = { send: (...args) => sentMessages.push(args) };
    electronModule.BrowserWindow.getAllWindows = () => [mainWin];
    bridge.init({ electronModule, getMainWindow: () => mainWin });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    const result = await ipcMain.handlers.get("netcatty:trayPanel:startPortForward")(null, "reconnect-rule");
    assert.deepEqual(result, { success: true });
    assert.ok(sentMessages.some((args) =>
      args[0] === "netcatty:trayPanel:startPortForward" && args[1] === "reconnect-rule"));
  });
});


test("tray panel forwarding waits for a newly created main renderer", async () => {
  await withPlatform("darwin", async () => {
    const bridge = loadBridge();
    const electronModule = createElectronStub();
    const mainWin = new FakeWindow();
    let main = null;
    let releaseReady;
    let delivered = false;
    const ready = new Promise((resolve) => { releaseReady = resolve; });
    electronModule.BrowserWindow.getAllWindows = () => main ? [main] : [];
    bridge.init({
      electronModule,
      getMainWindow: () => main,
      ensureMainWindow: async () => { main = mainWin; return mainWin; },
      sendWhenRendererReady: async (win, channel, ruleId) => {
        assert.equal(win, mainWin);
        assert.equal(channel, "netcatty:trayPanel:startPortForward");
        assert.equal(ruleId, "new-main-rule");
        await ready;
        delivered = true;
        return { success: true };
      },
    });
    const ipcMain = createIpcMainStub();
    bridge.registerHandlers(ipcMain);
    const pending = ipcMain.handlers.get("netcatty:trayPanel:startPortForward")(null, "new-main-rule");
    assert.equal(delivered, false);
    releaseReady();
    assert.deepEqual(await pending, { success: true });
    assert.equal(delivered, true);
  });
});

function createRecordingTrayElectron(scaleHolder) {
  const electronModule = createElectronStub();
  const resizes = [];
  const crops = [];
  let scaleListener = null;
  const variantWidth = 10;
  const variantHeight = 10;
  const variantBitmap = Buffer.alloc(variantWidth * variantHeight * 4);
  for (let y = 2; y <= 7; y += 1) {
    for (let x = 2; x <= 7; x += 1) {
      variantBitmap[(y * variantWidth + x) * 4 + 3] = 255;
    }
  }
  class RecordingTray {
    constructor(image) {
      this.image = image;
      this.handlers = new Map();
      this.setImageCalls = [];
    }

    setToolTip() {}
    setContextMenu(menu) {
      this.contextMenu = menu;
    }
    setImage(image) {
      this.image = image;
      this.setImageCalls.push(image);
    }
    destroy() {}
    on(eventName, handler) {
      this.handlers.set(eventName, handler);
    }
  }
  electronModule.Tray = RecordingTray;
  electronModule.screen = {
    getPrimaryDisplay() {
      return { scaleFactor: scaleHolder.scale };
    },
    on(eventName, handler) {
      if (eventName === "display-metrics-changed") scaleListener = handler;
    },
    removeListener(eventName, handler) {
      if (eventName === "display-metrics-changed" && scaleListener === handler) {
        scaleListener = null;
      }
    },
  };
  electronModule.nativeImage = {
    createFromPath(filePath) {
      return {
        kind: "path",
        filePath,
        resize(opts) {
          resizes.push(opts);
          return {
            kind: "resized-path",
            filePath,
            ...opts,
            setTemplateImage() {},
            addRepresentation() {},
            isEmpty() {
              return false;
            },
          };
        },
        setTemplateImage() {},
        addRepresentation() {},
        isEmpty() {
          return false;
        },
      };
    },
    createFromBuffer(buffer) {
      return {
        kind: "buffer",
        bytes: buffer.length,
        getSize() {
          return { width: variantWidth, height: variantHeight };
        },
        toBitmap() {
          return variantBitmap;
        },
        crop(rect) {
          crops.push(rect);
          return {
            kind: "cropped",
            rect,
            isEmpty() {
              return false;
            },
            resize(opts) {
              resizes.push(opts);
              return {
                kind: "resized-buffer",
                bytes: buffer.length,
                rect,
                ...opts,
                isEmpty() {
                  return false;
                },
              };
            },
          };
        },
        resize(opts) {
          resizes.push(opts);
          return {
            kind: "resized-buffer",
            bytes: buffer.length,
            ...opts,
            isEmpty() {
              return false;
            },
          };
        },
        isEmpty() {
          return false;
        },
      };
    },
    createEmpty() {
      return { kind: "empty" };
    },
  };
  return {
    electronModule,
    resizes,
    crops,
    fireScaleChange() {
      scaleListener?.();
    },
  };
}

function applyIconVariant(variant) {
  const appIconManager = require("./appIconManager.cjs");
  return appIconManager.applyAppIconVariant(variant, {
    app: { isPackaged: false },
    BrowserWindow: { getAllWindows: () => [] },
    nativeImage: {
      createFromBuffer: () => ({}),
      createFromPath: () => ({}),
    },
    appPath: process.cwd(),
    isMac: false,
  });
}

test("windows tray follows the selected app icon and keeps the ico for original", async () => {
  await withPlatform("win32", async () => {
    const appIconManager = require("./appIconManager.cjs");
    const bridge = loadBridge();
    const scaleHolder = { scale: 1.5 };
    const { electronModule, resizes, crops, fireScaleChange } = createRecordingTrayElectron(scaleHolder);
    try {
      appIconManager.initializeAppIconManager(process.cwd(), { preferPublic: true, isMac: false });
      await enableCloseToTray(bridge, electronModule);
      const trayInstance = bridge.getTray();
      assert.match(trayInstance.image.filePath, /tray-icon\.ico$/);
      assert.equal(resizes.length, 0);

      assert.equal(applyIconVariant("bright"), true);
      assert.equal(bridge.updateTrayIcon(), true);
      assert.equal(trayInstance.image.kind, "resized-buffer");
      assert.deepEqual(crops[0], { x: 1, y: 1, width: 8, height: 8 });
      assert.deepEqual(resizes.at(-1), { width: 24, height: 24, quality: "best" });

      scaleHolder.scale = 2;
      fireScaleChange();
      assert.deepEqual(resizes.at(-1), { width: 32, height: 32, quality: "best" });

      assert.equal(applyIconVariant("original"), true);
      assert.equal(bridge.updateTrayIcon(), true);
      assert.match(trayInstance.image.filePath, /tray-icon\.ico$/);
    } finally {
      bridge.cleanup();
      appIconManager.initializeAppIconManager(process.cwd(), { preferPublic: true, isMac: false });
    }
  });
});

test("non-windows trays ignore the app icon variant", async () => {
  await withPlatform("darwin", async () => {
    const appIconManager = require("./appIconManager.cjs");
    const bridge = loadBridge();
    const { electronModule } = createRecordingTrayElectron({ scale: 1 });
    try {
      appIconManager.initializeAppIconManager(process.cwd(), { preferPublic: true, isMac: false });
      await enableCloseToTray(bridge, electronModule);
      const trayInstance = bridge.getTray();
      assert.match(trayInstance.image.filePath, /tray-iconTemplate\.png$/);
      assert.equal(applyIconVariant("bright"), true);
      assert.equal(bridge.updateTrayIcon(), false);
      assert.equal(trayInstance.setImageCalls.length, 0);
      assert.match(trayInstance.image.filePath, /tray-iconTemplate\.png$/);
    } finally {
      bridge.cleanup();
      appIconManager.initializeAppIconManager(process.cwd(), { preferPublic: true, isMac: false });
    }
  });
});

function bitmapWithOpaqueRect(width, height, opaque) {
  const bitmap = Buffer.alloc(width * height * 4);
  for (let y = opaque.y; y < opaque.y + opaque.height; y += 1) {
    for (let x = opaque.x; x < opaque.x + opaque.width; x += 1) {
      bitmap[(y * width + x) * 4 + 3] = 255;
    }
  }
  return bitmap;
}

test("tray icon crop drops the transparent margin and keeps a full-bleed image", () => {
  const bridge = loadBridge();
  const crops = [];
  const marginImage = {
    getSize() {
      return { width: 10, height: 10 };
    },
    toBitmap() {
      return bitmapWithOpaqueRect(10, 10, { x: 2, y: 2, width: 6, height: 6 });
    },
    crop(rect) {
      crops.push(rect);
      return { cropped: true, rect, isEmpty() { return false; } };
    },
  };
  const cropped = bridge.__cropTransparentMarginForTests(marginImage);
  assert.equal(cropped.cropped, true);
  assert.deepEqual(crops, [{ x: 1, y: 1, width: 8, height: 8 }]);

  let cropCalls = 0;
  const fullBleed = {
    getSize() {
      return { width: 4, height: 4 };
    },
    toBitmap() {
      return bitmapWithOpaqueRect(4, 4, { x: 0, y: 0, width: 4, height: 4 });
    },
    crop() {
      cropCalls += 1;
      return { isEmpty() { return false; } };
    },
  };
  assert.equal(bridge.__cropTransparentMarginForTests(fullBleed), fullBleed);
  assert.equal(cropCalls, 0);
});

function withPatchedIntervals(run) {
  const originalSetInterval = global.setInterval;
  const originalClearInterval = global.clearInterval;
  let nextIntervalId = 1;
  let createdCount = 0;
  const intervals = new Map();

  global.setInterval = (fn, delay, ...args) => {
    const id = nextIntervalId++;
    createdCount += 1;
    intervals.set(id, { fn: () => fn(...args), delay });
    return id;
  };

  global.clearInterval = (id) => {
    intervals.delete(id);
  };

  const tickIntervals = () => {
    for (const entry of [...intervals.values()]) {
      entry.fn();
    }
  };

  return Promise.resolve()
    .then(() =>
      run({
        getActiveIntervalCount: () => intervals.size,
        getCreatedIntervalCount: () => createdCount,
        tickIntervals,
      }))
    .finally(() => {
      global.setInterval = originalSetInterval;
      global.clearInterval = originalClearInterval;
    });
}

test("tray panel refresh timer clears on blur, hide, and closed (resetting panel state on closed)", async () => {
  await withPatchedIntervals(async ({ getActiveIntervalCount, tickIntervals }) => {
    await withPlatform("darwin", async () => {
      const bridge = loadBridge();
      const electronModule = createElectronStub();
      const sentMessages = [];
      const createdWindows = [];

      class FakePanelWindow extends FakeWindow {
        constructor() {
          super();
          this.visible = false;
          this.focused = false;
          createdWindows.push(this);
          const webContents = new EventEmitter();
          webContents.send = (channel, ...args) => {
            sentMessages.push([channel, ...args]);
          };
          this.webContents = webContents;
        }

        async loadURL() {}
        getBounds() { return { width: 360, height: 520 }; }
        setBounds() {}
        destroy() { this.destroyed = true; }
      }

      FakePanelWindow.getAllWindows = () => [];
      electronModule.BrowserWindow = FakePanelWindow;
      electronModule.screen = {
        getDisplayNearestPoint: () => ({ workArea: { x: 0, y: 0, width: 1440, height: 900 } }),
      };

      try {
        await enableCloseToTray(bridge, electronModule);
        const trayInstance = bridge.getTray();
        trayInstance.getBounds = () => ({ x: 100, y: 0, width: 24, height: 24 });

        // Open tray panel -> starts 1s refresh timer.
        trayInstance.handlers.get("click")();
        assert.equal(createdWindows.length, 1);
        const firstWin = createdWindows[0];
        assert.equal(getActiveIntervalCount(), 1);
        firstWin.webContents.emit("did-finish-load");
        assert.equal(firstWin.isVisible(), true);

        sentMessages.length = 0;
        tickIntervals();
        assert.deepEqual(sentMessages, [["netcatty:trayPanel:refresh"]]);

        // Normal dismissal via blur must call hideTrayPanel() and clear the refresh timer.
        firstWin.emit("blur");
        assert.equal(firstWin.isVisible(), false);
        assert.equal(getActiveIntervalCount(), 0);
        sentMessages.length = 0;
        tickIntervals();
        assert.deepEqual(sentMessages, []);

        // Re-open, then simulate external/OS hide event without hideTrayPanel().
        trayInstance.handlers.get("click")();
        assert.equal(firstWin.isVisible(), true);
        assert.equal(getActiveIntervalCount(), 1);
        firstWin.visible = false;
        firstWin.emit("hide");
        assert.equal(getActiveIntervalCount(), 0);

        // Re-open, then close the panel window: must clear timer and reset panel state.
        trayInstance.handlers.get("click")();
        assert.equal(getActiveIntervalCount(), 1);
        firstWin.destroyed = true;
        firstWin.emit("closed");
        assert.equal(getActiveIntervalCount(), 0);
        assert.equal(bridge.getTrayPanelWindow(), null);

        // Next click must recreate the panel window and wait for did-finish-load
        // (proving trayPanelReady and trayPanelShowWhenReady were reset on closed).
        trayInstance.handlers.get("click")();
        assert.equal(createdWindows.length, 2);
        const secondWin = createdWindows[1];
        assert.equal(secondWin.showCalls, 0);
        assert.equal(getActiveIntervalCount(), 1);
        secondWin.webContents.emit("did-finish-load");
        assert.equal(secondWin.showCalls, 1);
      } finally {
        bridge.cleanup();
      }
    });
  });
});

test("destroyTray hides tray panel, clears refresh timer, cancels pending show, and unbinds Windows scale listener", async () => {
  await withPatchedIntervals(async ({ getActiveIntervalCount }) => {
    await withPlatform("win32", async () => {
      const appIconManager = require("./appIconManager.cjs");
      const bridge = loadBridge();
      const scaleHolder = { scale: 1 };
      const { electronModule, resizes, fireScaleChange } = createRecordingTrayElectron(scaleHolder);
      const createdWindows = [];

      class FakePanelWindow extends FakeWindow {
        constructor() {
          super();
          this.visible = false;
          this.focused = false;
          createdWindows.push(this);
          const webContents = new EventEmitter();
          webContents.send = () => {};
          this.webContents = webContents;
        }

        async loadURL() {}
        getBounds() { return { width: 360, height: 520 }; }
        setBounds() {}
        destroy() { this.destroyed = true; }
      }

      FakePanelWindow.getAllWindows = () => [];
      electronModule.BrowserWindow = FakePanelWindow;
      electronModule.screen.getDisplayNearestPoint = () => ({
        workArea: { x: 0, y: 0, width: 1440, height: 900 },
      });

      try {
        appIconManager.initializeAppIconManager(process.cwd(), { preferPublic: true, isMac: false });
        assert.equal(applyIconVariant("bright"), true);
        const { ipcMain } = await enableCloseToTray(bridge, electronModule);
        const trayInstance = bridge.getTray();
        assert.ok(trayInstance);

        // Open tray panel on Windows via right-click before did-finish-load completes.
        trayInstance.handlers.get("right-click")(null, { x: 1200, y: 860, width: 24, height: 24 });
        assert.equal(createdWindows.length, 1);
        const panelWin = createdWindows[0];
        assert.equal(getActiveIntervalCount(), 1);

        // Hiding the tray icon calls destroyTray() while the app stays alive.
        await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: false });
        assert.equal(bridge.getTray(), null);
        assert.equal(getActiveIntervalCount(), 0);
        assert.equal(panelWin.hideCalls, 1);

        // Late did-finish-load must not pop the panel back open.
        panelWin.webContents.emit("did-finish-load");
        assert.equal(panelWin.showCalls, 0);

        // Scale listener must have been unbound by destroyTray().
        const resizeCountAfterDestroy = resizes.length;
        scaleHolder.scale = 2;
        fireScaleChange();
        assert.equal(resizes.length, resizeCountAfterDestroy);

        // Re-enabling the tray icon re-binds the scale listener cleanly.
        await ipcMain.handlers.get("netcatty:tray:setShowTrayIcon")(null, { enabled: true });
        assert.ok(bridge.getTray());
        const resizeCountAfterRecreate = resizes.length;
        scaleHolder.scale = 1.5;
        fireScaleChange();
        assert.ok(resizes.length > resizeCountAfterRecreate);
      } finally {
        bridge.cleanup();
        appIconManager.initializeAppIconManager(process.cwd(), { preferPublic: true, isMac: false });
      }
    });
  });
});
