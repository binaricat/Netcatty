const assert = require("node:assert/strict");
const test = require("node:test");
const { EventEmitter } = require("node:events");
const {
  RENDERER_CRASH_RECOVERY_DELAY_MS,
  RENDERER_CRASH_RECOVERY_MAX_RELOADS,
  createCrashRecoveryTracker,
  createMainWindowApi,
  isRecoverableRendererCrashReason,
} = require("./mainWindow.cjs");

test("createCrashRecoveryTracker allows bounded reloads within window and resets after window expires", () => {
  let now = 1000;
  const tracker = createCrashRecoveryTracker({
    maxReloads: 3,
    windowMs: 60_000,
    now: () => now,
  });

  assert.deepEqual(tracker.tryAcquireReload(), { allowed: true, attempt: 1, maxReloads: 3 });
  now += 500;
  assert.deepEqual(tracker.tryAcquireReload(), { allowed: true, attempt: 2, maxReloads: 3 });
  now += 500;
  assert.deepEqual(tracker.tryAcquireReload(), { allowed: true, attempt: 3, maxReloads: 3 });
  now += 500;
  assert.deepEqual(tracker.tryAcquireReload(), { allowed: false, attempt: 3, maxReloads: 3 });

  // Once the sliding window elapses, recovery reloads are allowed again.
  now += 60_000;
  assert.deepEqual(tracker.tryAcquireReload(), { allowed: true, attempt: 1, maxReloads: 3 });
});

test("isRecoverableRendererCrashReason only accepts crashed and oom", () => {
  assert.equal(isRecoverableRendererCrashReason("crashed"), true);
  assert.equal(isRecoverableRendererCrashReason("oom"), true);
  assert.equal(isRecoverableRendererCrashReason("clean-exit"), false);
  assert.equal(isRecoverableRendererCrashReason("killed"), false);
  assert.equal(isRecoverableRendererCrashReason("integrity-failure"), false);
  assert.equal(isRecoverableRendererCrashReason(undefined), false);
});

test("mainWindow auto-reloads on crashed/oom up to the cap, ignores non-crash reasons, and cancels on close", async () => {
  const scheduled = [];
  let nextTimerId = 1;
  const fakeSetTimeout = (fn, delay) => {
    const entry = { id: nextTimerId++, fn, delay, cleared: false };
    scheduled.push(entry);
    return entry;
  };
  const fakeClearTimeout = (entry) => {
    if (entry) entry.cleared = true;
  };

  let reloadCount = 0;
  const loadUrlCalls = [];
  let currentUrl = "app://netcatty/index.html";

  class WindowStub extends EventEmitter {
    constructor() {
      super();
      this.destroyed = false;
      this.webContents = Object.assign(new EventEmitter(), {
        id: 42,
        isDestroyed: () => this.destroyed,
        setWindowOpenHandler() {},
        openDevTools() {},
        getURL: () => currentUrl,
        reload: () => {
          reloadCount += 1;
        },
      });
    }
    isDestroyed() { return this.destroyed; }
    isMaximized() { return false; }
    isFullScreen() { return false; }
    getBounds() { return { x: 0, y: 0, width: 1200, height: 800 }; }
    setBackgroundColor() {}
    loadURL(url) {
      loadUrlCalls.push(url);
      return Promise.resolve();
    }
  }

  const unhealthyWebContentsIds = new Set();
  const api = createMainWindowApi({
    mainWindow: null,
    electronApp: null,
    currentTheme: "dark",
    isQuitting: false,
    pendingWindowStateWrite: null,
    queuedWindowState: null,
    DEFAULT_WINDOW_WIDTH: 1400,
    DEFAULT_WINDOW_HEIGHT: 900,
    MIN_WINDOW_WIDTH: 1100,
    MIN_WINDOW_HEIGHT: 640,
    V8_CACHE_OPTIONS: "code",
    THEME_COLORS: { dark: {}, light: {} },
    unhealthyWebContentsIds,
    rendererReadySeenByWebContentsId: new Set(),
    __dirname,
    URL,
    require,
    console: { error() {}, warn() {}, log() {} },
    setTimeout: fakeSetTimeout,
    clearTimeout: fakeClearTimeout,
    getGlobalShortcutBridge: () => ({ handleWindowClose: () => false }),
    getMainWindowCount: () => 1,
    debugLog() {},
    resolveFrontendBackgroundColor() { return null; },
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
    shouldCloseWindowFromInput() { return false; },
    registerMainWindow() {},
    unregisterMainWindow() {},
    registerAppContentWindow() {},
    unregisterAppContentWindow() {},
    notifyAppContentWindowClosed() {},
    applyWindowOpacityToWindow() {},
    closeSettingsWindow() {},
    hideSettingsWindow() {},
  });

  const win = await api.createWindow(
    { BrowserWindow: WindowStub, nativeTheme: {}, app: {}, screen: {}, shell: {}, ipcMain: new EventEmitter() },
    { preload: "/tmp/preload.cjs", isDev: false, isMac: false, electronDir: __dirname },
  );

  // Initial loadURL call for app://netcatty/index.html
  assert.deepEqual(loadUrlCalls, ["app://netcatty/index.html"]);

  // Non-recoverable reasons do not schedule a reload
  win.webContents.emit("render-process-gone", {}, { reason: "clean-exit", exitCode: 0 });
  win.webContents.emit("render-process-gone", {}, { reason: "killed", exitCode: 15 });
  assert.equal(scheduled.length, 0);

  // First RENDERER_CRASH_RECOVERY_MAX_RELOADS crashes trigger bounded reloads
  for (let i = 0; i < RENDERER_CRASH_RECOVERY_MAX_RELOADS; i += 1) {
    const reason = i === 1 ? "oom" : "crashed";
    win.webContents.emit("render-process-gone", {}, { reason, exitCode: -36861 });
    assert.equal(scheduled.length, i + 1);
    assert.equal(scheduled[i].delay, RENDERER_CRASH_RECOVERY_DELAY_MS);
    scheduled[i].fn();
  }
  assert.equal(reloadCount, RENDERER_CRASH_RECOVERY_MAX_RELOADS);

  // Additional crash beyond the cap does NOT schedule another reload (no infinite loop)
  win.webContents.emit("render-process-gone", {}, { reason: "crashed", exitCode: -36861 });
  assert.equal(scheduled.length, RENDERER_CRASH_RECOVERY_MAX_RELOADS);
  assert.equal(reloadCount, RENDERER_CRASH_RECOVERY_MAX_RELOADS);

  // Also test fallback to loadURL when getURL() is empty and cancellation on window close
  currentUrl = "";
  const win2 = await api.createWindow(
    { BrowserWindow: WindowStub, nativeTheme: {}, app: {}, screen: {}, shell: {}, ipcMain: new EventEmitter() },
    { preload: "/tmp/preload.cjs", isDev: false, isMac: false, electronDir: __dirname },
  );
  win2.webContents.emit("render-process-gone", {}, { reason: "crashed", exitCode: -36861 });
  const fallbackTimer = scheduled[scheduled.length - 1];
  fallbackTimer.fn();
  assert.equal(loadUrlCalls[loadUrlCalls.length - 1], "app://netcatty/index.html");

  // Pending crash reload timer is cleared if window closes before timer fires
  win2.webContents.emit("render-process-gone", {}, { reason: "crashed", exitCode: -36861 });
  const pendingTimer = scheduled[scheduled.length - 1];
  assert.equal(pendingTimer.cleared, false);
  win2.destroyed = true;
  win2.emit("closed");
  assert.equal(pendingTimer.cleared, true);
});
