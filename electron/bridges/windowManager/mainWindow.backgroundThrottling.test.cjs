const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const { EventEmitter } = require("node:events");
const { createMainWindowApi } = require("./mainWindow.cjs");
const { showDeferredWindow, waitForWindowToShow } = require("./firstShow.cjs");

function createWindowApiHarness() {
  const createdOptions = [];
  const throttlingCalls = [];
  let createdWindow = null;

  class WindowStub extends EventEmitter {
    constructor(options) {
      super();
      createdOptions.push(options);
      this.destroyed = false;
      this.webContents = Object.assign(new EventEmitter(), {
        id: 77,
        isDestroyed: () => this.destroyed,
        setWindowOpenHandler() {},
        openDevTools() {},
        getURL: () => "app://netcatty/index.html",
        setBackgroundThrottling: (throttled) => {
          throttlingCalls.push(throttled);
        },
      });
      createdWindow = this;
    }
    isDestroyed() { return this.destroyed; }
    isMaximized() { return false; }
    isFullScreen() { return false; }
    getBounds() { return { x: 0, y: 0, width: 1200, height: 800 }; }
    setBackgroundColor() {}
    setVibrancy() {}
    setOpacity() {}
    loadURL() { return Promise.resolve(); }
  }

  const api = createMainWindowApi({
    mainWindow: null,
    electronApp: null,
    currentTheme: "dark",
    isQuitting: false,
    pendingWindowStateWrite: null,
    queuedWindowState: null,
    DEFAULT_WINDOW_WIDTH: 1400,
    DEFAULT_WINDOW_HEIGHT: 900,
    MIN_WINDOW_WIDTH: 960,
    MIN_WINDOW_HEIGHT: 540,
    V8_CACHE_OPTIONS: "code",
    THEME_COLORS: { dark: { background: "#1a1a1a" }, light: { background: "#ffffff" } },
    unhealthyWebContentsIds: new Set(),
    rendererReadySeenByWebContentsId: new Set(),
    __dirname,
    URL,
    require,
    console: { error() {}, warn() {}, log() {} },
    setTimeout,
    clearTimeout,
    getGlobalShortcutBridge: () => ({
      handleWindowClose: () => false,
      pinTrayForHiddenLaunch() {},
      releaseHiddenLaunchTrayPin() {},
    }),
    getMainWindowCount: () => 1,
    debugLog() {},
    resolveFrontendBackgroundColor() { return "#1a1a1a"; },
    loadWindowState() { return null; },
    getDevRendererBaseUrl: (url) => url,
    getWindowBoundsState() { return null; },
    queueWindowStateSave() {},
    saveWindowStateSync() {},
    setupDeferredShow() {},
    createExternalOnlyWindowOpenHandler() { return {}; },
    createAppWindowOpenHandler() { return {}; },
    attachOAuthLoadingOverlay() {},
    registerWindowHandlers() {},
    requestWindowCommandClose() {},
    applyWindowOpacityToWindow() {},
    closeSettingsWindow() {},
    hideSettingsWindow() {},
    resolveLiveAppIcon() { return null; },
    registerMainWindow() {},
    unregisterMainWindow() {},
    registerAppContentWindow() {},
    unregisterAppContentWindow() {},
    notifyAppContentWindowClosed() {},
    hasEditorTabsForSource() { return false; },
    closeEditorTabsForSource() { return Promise.resolve({ success: true, cancelled: false }); },
    queryDirtyEditors() { return Promise.resolve(false); },
  });

  const electronModule = {
    BrowserWindow: WindowStub,
    nativeTheme: { shouldUseDarkColors: true },
    screen: {
      getPrimaryDisplay: () => ({
        workArea: { x: 0, y: 0, width: 1920, height: 1080 },
      }),
      getAllDisplays: () => [
        { workArea: { x: 0, y: 0, width: 1920, height: 1080 } },
      ],
      on() {},
      removeListener() {},
    },
    shell: {},
    ipcMain: { on() {}, handle() {}, removeListener() {} },
  };

  return {
    api,
    electronModule,
    createdOptions,
    throttlingCalls,
    getWindow: () => createdWindow,
  };
}

test("macOS mainWindow avoids transparent:true, uses followWindow vibrancy, and throttles on blur", async () => {
  const harness = createWindowApiHarness();

  await harness.api.createWindow(harness.electronModule, {
    app: {},
    preload: "/tmp/preload.cjs",
    devServerUrl: null,
    isDev: false,
    appIcon: null,
    isMac: true,
    electronDir: __dirname,
  });

  assert.equal(harness.createdOptions.length, 1);
  const opts = harness.createdOptions[0];
  assert.notEqual(opts.transparent, true, "macOS mainWindow must not set transparent: true unconditionally");
  assert.equal(opts.visualEffectState, "followWindow");
  assert.equal(opts.vibrancy, "hud");
  assert.equal(opts.webPreferences.backgroundThrottling, false);
  assert.deepEqual(harness.throttlingCalls, []);

  const win = harness.getWindow();
  win.emit("blur");
  win.emit("focus");
  win.emit("minimize");
  win.emit("restore");
  win.emit("hide");
  win.emit("show");

  assert.deepEqual(harness.throttlingCalls, [true, false, true, false, true, false]);
});

test("startHidden mainWindow starts with background throttling enabled until shown", async () => {
  const harness = createWindowApiHarness();

  await harness.api.createWindow(harness.electronModule, {
    app: {},
    preload: "/tmp/preload.cjs",
    devServerUrl: null,
    isDev: false,
    appIcon: null,
    isMac: true,
    electronDir: __dirname,
    startHidden: true,
  });

  assert.deepEqual(harness.throttlingCalls, [true]);
  harness.getWindow().emit("show");
  assert.deepEqual(harness.throttlingCalls, [true, false]);
});

test("settingsWindow and terminalPopupWindow align with macOS followWindow and blur throttling", () => {
  const settingsSource = readFileSync(path.join(__dirname, "settingsWindow.cjs"), "utf8");
  assert.doesNotMatch(settingsSource, /transparent:\s*isMac/);
  assert.match(settingsSource, /visualEffectState:\s*["']followWindow["']/);
  assert.doesNotMatch(settingsSource, /visualEffectState:\s*["']active["']/);

  const popupSource = readFileSync(path.join(__dirname, "terminalPopupWindow.cjs"), "utf8");
  assert.match(popupSource, /attachWindowBackgroundThrottling\(win\)/);
});

test("keep the background window throttled until focused", async () => {
  const harness = createWindowApiHarness();
  await harness.api.createWindow(harness.electronModule, {
    app: {}, preload: "/tmp/preload.cjs", isMac: true, electronDir: __dirname,
  });
  const win = harness.getWindow();
  let focused = false;
  win.isFocused = () => focused;
  win.emit("show");
  win.emit("restore");
  focused = true;
  win.emit("focus");
  win.destroyed = true;
  win.emit("hide");
  assert.deepEqual(harness.throttlingCalls, [true, false]);
});

test("finish startup and throttle a visible background window without native show", async () => {
  const harness = createWindowApiHarness();
  const win = await harness.api.createWindow(harness.electronModule, {
    app: {}, preload: "/tmp/preload.cjs", isMac: true, electronDir: __dirname,
  });
  let visible = false;
  win.isVisible = () => visible;
  win.isFocused = () => false;
  win.show = () => { visible = true; };
  const showListeners = win.listenerCount("show");
  const crashListeners = win.webContents.listenerCount("render-process-gone");
  const shown = waitForWindowToShow(win);
  showDeferredWindow(win);
  await shown;
  assert.equal(win.listenerCount("show"), showListeners);
  assert.equal(win.webContents.listenerCount("render-process-gone"), crashListeners);
  assert.deepEqual(harness.throttlingCalls, [true]);
  win.emit("show");
  assert.deepEqual(harness.throttlingCalls, [true]);
});

test("wait for native show when hidden and release listeners after startup", async () => {
  const win = new EventEmitter();
  win.isDestroyed = () => false;
  win.isVisible = () => false;
  win.show = () => {};
  const shown = waitForWindowToShow(win);
  showDeferredWindow(win);
  assert.equal(win.listenerCount("show"), 1);
  win.emit("show");
  await shown;
  assert.deepEqual(win.eventNames(), []);
});

test("resolve an already visible window and reject a destroyed window", async () => {
  const win = new EventEmitter();
  win.isVisible = () => true;
  await waitForWindowToShow(win);
  win.isDestroyed = () => true;
  await assert.rejects(waitForWindowToShow(win), /destroyed before first show/);
  assert.deepEqual(win.eventNames(), []);
});

test("reject and release listeners on early close or renderer crash", async () => {
  const win = new EventEmitter();
  win.webContents = new EventEmitter();
  const closed = waitForWindowToShow(win);
  win.emit("closed");
  await assert.rejects(closed, /closed before first show/);
  assert.deepEqual(win.eventNames(), []);
  assert.deepEqual(win.webContents.eventNames(), []);

  const crashed = waitForWindowToShow(win);
  win.webContents.emit("render-process-gone", {}, { reason: "crashed" });
  await assert.rejects(crashed, /before first show: crashed/);
  assert.deepEqual(win.eventNames(), []);
  assert.deepEqual(win.webContents.eventNames(), []);
});
