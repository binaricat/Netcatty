import assert from "node:assert/strict";
import test from "node:test";
import React, { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { JSDOM } from "jsdom";

import {
  STORAGE_KEY_ACCENT_MODE,
  STORAGE_KEY_TERM_FOLLOW_APP_THEME,
  STORAGE_KEY_TERM_FONT_FAMILY,
  STORAGE_KEY_TERM_THEME,
  STORAGE_KEY_TERM_THEME_DARK,
  STORAGE_KEY_TERM_THEME_LIGHT,
  STORAGE_KEY_THEME,
  STORAGE_KEY_UI_FONT_FAMILY,
  STORAGE_KEY_UI_THEME_DARK,
  STORAGE_KEY_UI_THEME_LIGHT,
} from "../../infrastructure/config/storageKeys.ts";
import { DARK_UI_THEMES, LIGHT_UI_THEMES } from "../../infrastructure/config/uiThemes.ts";
import { TERMINAL_THEMES } from "../../infrastructure/config/terminalThemes.ts";
import { useSettingsState } from "./useSettingsState.ts";

type WindowId = "A" | "B";
type IpcPayload = { key: string; value: unknown };
type SettingsHandle = ReturnType<typeof useSettingsState>;

interface TwoWindowEnv {
  dom: JSDOM;
  getSettings: (id: WindowId) => SettingsHandle;
  actInWindow: (id: WindowId, fn: () => void) => Promise<void>;
  ipcInbox: Record<WindowId, IpcPayload[]>;
  storageInbox: Record<WindowId, Array<{ key: string; newValue: string | null }>>;
  ipcSentBy: Record<WindowId, IpcPayload[]>;
  storageWritesBy: Record<WindowId, Array<{ key: string; value: string }>>;
  deliverNextIpc: (to: WindowId) => Promise<boolean>;
  flushNextIpcSync: (to: WindowId) => boolean;
  deliverNextStorage: (to: WindowId) => Promise<boolean>;
  drainAll: (maxSteps?: number) => Promise<{ steps: number; hitCap: boolean }>;
  clearLogs: () => void;
}

const withTwoSettingsWindows = async (
  run: (env: TwoWindowEnv) => Promise<void>,
) => {
  const dom = new JSDOM("<!doctype html><html><body></body></html>", { url: "http://localhost" });
  const globalAny = globalThis as Record<string, unknown>;
  const saved = {
    window: Object.getOwnPropertyDescriptor(globalThis, "window"),
    document: Object.getOwnPropertyDescriptor(globalThis, "document"),
    localStorage: Object.getOwnPropertyDescriptor(globalThis, "localStorage"),
    StorageEvent: Object.getOwnPropertyDescriptor(globalThis, "StorageEvent"),
    CustomEvent: Object.getOwnPropertyDescriptor(globalThis, "CustomEvent"),
    actEnv: Object.getOwnPropertyDescriptor(globalThis, "IS_REACT_ACT_ENVIRONMENT"),
  };

  Object.defineProperty(globalThis, "window", { configurable: true, value: dom.window });
  Object.defineProperty(globalThis, "document", { configurable: true, value: dom.window.document });
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: dom.window.localStorage });
  Object.defineProperty(globalThis, "StorageEvent", { configurable: true, value: dom.window.StorageEvent });
  Object.defineProperty(globalThis, "CustomEvent", { configurable: true, value: dom.window.CustomEvent });
  Object.defineProperty(globalAny, "IS_REACT_ACT_ENVIRONMENT", { configurable: true, value: true });

  let activeWindow: WindowId = "A";
  const ipcListeners: Record<WindowId, Set<(payload: IpcPayload) => void>> = {
    A: new Set(),
    B: new Set(),
  };
  const storageListeners: Record<WindowId, Set<(event: StorageEvent) => void>> = {
    A: new Set(),
    B: new Set(),
  };
  const ipcInbox: Record<WindowId, IpcPayload[]> = { A: [], B: [] };
  const storageInbox: Record<WindowId, Array<{ key: string; newValue: string | null }>> = {
    A: [],
    B: [],
  };
  const ipcSentBy: Record<WindowId, IpcPayload[]> = { A: [], B: [] };
  const storageWritesBy: Record<WindowId, Array<{ key: string; value: string }>> = {
    A: [],
    B: [],
  };

  // Capture per-window storage listeners when each window mounts.
  const origAddEventListener = dom.window.addEventListener.bind(dom.window);
  const origRemoveEventListener = dom.window.removeEventListener.bind(dom.window);
  dom.window.addEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) => {
    if (type === "storage" && typeof listener === "function") {
      storageListeners[activeWindow].add(listener as (event: StorageEvent) => void);
      return;
    }
    return origAddEventListener(type, listener, options);
  }) as typeof dom.window.addEventListener;
  dom.window.removeEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions) => {
    if (type === "storage" && typeof listener === "function") {
      storageListeners.A.delete(listener as (event: StorageEvent) => void);
      storageListeners.B.delete(listener as (event: StorageEvent) => void);
      return;
    }
    return origRemoveEventListener(type, listener, options);
  }) as typeof dom.window.removeEventListener;

  // Intercept localStorage.setItem to track per-window writes and queue cross-window StorageEvents.
  const storageProto = Object.getPrototypeOf(dom.window.localStorage) as Storage;
  const origSetItem = storageProto.setItem;
  Object.defineProperty(storageProto, "setItem", {
    configurable: true,
    writable: true,
    value: function (this: Storage, key: string, value: string) {
      const prev = this.getItem(key);
      origSetItem.call(this, key, value);
      const strValue = String(value);
      storageWritesBy[activeWindow].push({ key, value: strValue });
      if (prev !== strValue) {
        const peer: WindowId = activeWindow === "A" ? "B" : "A";
        storageInbox[peer].push({ key, newValue: strValue });
      }
    },
  });

  // Simulated Electron IPC bridge: broadcasts to the OTHER window only (like windowManager.cjs).
  dom.window.netcatty = {
    notifySettingsChanged: (payload: IpcPayload) => {
      const sender = activeWindow;
      const peer: WindowId = sender === "A" ? "B" : "A";
      ipcSentBy[sender].push(payload);
      ipcInbox[peer].push(payload);
    },
    onSettingsChanged: (cb: (payload: IpcPayload) => void) => {
      const owner = activeWindow;
      ipcListeners[owner].add(cb);
      return () => {
        ipcListeners[owner].delete(cb);
      };
    },
    setTheme: async () => true,
    setLanguage: async () => true,
  } as unknown as Window["netcatty"];

  const handles: Partial<Record<WindowId, SettingsHandle>> = {};
  function makeProbe(id: WindowId) {
    return function SettingsWindowProbe() {
      handles[id] = useSettingsState({ enableSystemEffects: false });
      return null;
    };
  }

  const containerA = dom.window.document.createElement("div");
  const containerB = dom.window.document.createElement("div");
  dom.window.document.body.appendChild(containerA);
  dom.window.document.body.appendChild(containerB);
  const rootA: Root = createRoot(containerA);
  const rootB: Root = createRoot(containerB);

  const actInWindow = async (id: WindowId, fn: () => void) => {
    activeWindow = id;
    await act(async () => {
      fn();
    });
  };

  const flushNextIpcSync = (to: WindowId): boolean => {
    const msg = ipcInbox[to].shift();
    if (!msg) return false;
    for (const listener of ipcListeners[to]) {
      listener(msg);
    }
    return true;
  };

  const deliverNextIpc = async (to: WindowId): Promise<boolean> => {
    let delivered = false;
    await actInWindow(to, () => {
      delivered = flushNextIpcSync(to);
    });
    return delivered;
  };

  const deliverNextStorage = async (to: WindowId): Promise<boolean> => {
    const entry = storageInbox[to].shift();
    if (!entry) return false;
    const ev = new dom.window.StorageEvent("storage", {
      key: entry.key,
      newValue: entry.newValue,
      storageArea: dom.window.localStorage,
    });
    await actInWindow(to, () => {
      for (const listener of storageListeners[to]) {
        listener(ev);
      }
    });
    return true;
  };

  const drainAll = async (maxSteps = 400) => {
    let steps = 0;
    while (
      steps < maxSteps &&
      (ipcInbox.A.length > 0 || ipcInbox.B.length > 0 || storageInbox.A.length > 0 || storageInbox.B.length > 0)
    ) {
      steps += 1;
      if (ipcInbox.B.length > 0) {
        await deliverNextIpc("B");
      } else if (ipcInbox.A.length > 0) {
        await deliverNextIpc("A");
      } else if (storageInbox.B.length > 0) {
        await deliverNextStorage("B");
      } else if (storageInbox.A.length > 0) {
        await deliverNextStorage("A");
      }
    }
    return {
      steps,
      hitCap: steps >= maxSteps,
    };
  };

  const clearLogs = () => {
    ipcInbox.A.length = 0;
    ipcInbox.B.length = 0;
    storageInbox.A.length = 0;
    storageInbox.B.length = 0;
    ipcSentBy.A.length = 0;
    ipcSentBy.B.length = 0;
    storageWritesBy.A.length = 0;
    storageWritesBy.B.length = 0;
  };

  const ProbeA = makeProbe("A");
  const ProbeB = makeProbe("B");

  try {
    await actInWindow("A", () => {
      rootA.render(React.createElement(ProbeA));
    });
    await actInWindow("B", () => {
      rootB.render(React.createElement(ProbeB));
    });
    clearLogs();

    await run({
      dom,
      getSettings: (id) => {
        const handle = handles[id];
        assert.ok(handle, `window ${id} settings handle must be mounted`);
        return handle;
      },
      actInWindow,
      ipcInbox,
      storageInbox,
      ipcSentBy,
      storageWritesBy,
      deliverNextIpc,
      flushNextIpcSync,
      deliverNextStorage,
      drainAll,
      clearLogs,
    });
  } finally {
    await actInWindow("A", () => {
      rootA.unmount();
    });
    await actInWindow("B", () => {
      rootB.unmount();
    });
    Object.defineProperty(storageProto, "setItem", {
      configurable: true,
      writable: true,
      value: origSetItem,
    });
    containerA.remove();
    containerB.remove();
    dom.window.close();
    for (const [key, desc] of Object.entries(saved)) {
      const targetKey = key === "actEnv" ? "IS_REACT_ACT_ENVIRONMENT" : key;
      if (desc) {
        Object.defineProperty(globalThis, targetKey, desc);
      } else {
        delete globalAny[targetKey];
      }
    }
  }
};

test("20 rapid app theme and UI palette switches across 2 windows produce zero echo broadcasts and converge cleanly (#4565)", async () => {
  await withTwoSettingsWindows(async (env) => {
    const darkIds = DARK_UI_THEMES.map((t) => t.id);
    const lightIds = LIGHT_UI_THEMES.map((t) => t.id);
    assert.ok(darkIds.length >= 2 && lightIds.length >= 2);

    let lastTheme: "light" | "dark" = "dark";
    let lastDarkId = darkIds[0];
    let lastLightId = lightIds[0];
    let lastAccentMode: "theme" | "custom" = "theme";

    for (let i = 0; i < 20; i += 1) {
      const nextTheme: "light" | "dark" = i % 2 === 0 ? "dark" : "light";
      const nextDarkId = darkIds[i % darkIds.length];
      const nextLightId = lightIds[i % lightIds.length];
      const nextAccentMode: "theme" | "custom" = i % 3 === 0 ? "custom" : "theme";
      lastTheme = nextTheme;
      lastDarkId = nextDarkId;
      lastLightId = nextLightId;
      lastAccentMode = nextAccentMode;

      await env.actInWindow("A", () => {
        const a = env.getSettings("A");
        a.setTheme(nextTheme);
        a.setDarkUiThemeId(nextDarkId);
        a.setLightUiThemeId(nextLightId);
        a.setAccentMode(nextAccentMode);
      });

      // Interleave partial delivery to Window B while Window A is still switching rapidly.
      if (i % 2 === 0) {
        await env.deliverNextIpc("B");
      }
      if (i % 5 === 0) {
        await env.deliverNextStorage("B");
      }
    }

    const result = await env.drainAll();
    assert.equal(result.hitCap, false, "cross-window theme sync must terminate without looping");

    // Window A must have written to localStorage and broadcast via IPC.
    assert.ok(env.ipcSentBy.A.length >= 20, "Window A must broadcast its local theme changes");
    assert.ok(env.storageWritesBy.A.length >= 20, "Window A must persist its local theme changes");
    // Window B must NEVER echo IPC or write back to localStorage for incoming updates.
    assert.deepEqual(env.ipcSentBy.B, [], "Window B must emit zero IPC echo broadcasts");
    assert.deepEqual(env.storageWritesBy.B, [], "Window B must perform zero localStorage write-backs");

    // Both windows and localStorage converge to the 20th theme selection.
    const a = env.getSettings("A");
    const b = env.getSettings("B");
    assert.equal(a.theme, lastTheme);
    assert.equal(b.theme, lastTheme);
    assert.equal(a.darkUiThemeId, lastDarkId);
    assert.equal(b.darkUiThemeId, lastDarkId);
    assert.equal(a.lightUiThemeId, lastLightId);
    assert.equal(b.lightUiThemeId, lastLightId);
    assert.equal(a.accentMode, lastAccentMode);
    assert.equal(b.accentMode, lastAccentMode);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_THEME), lastTheme);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_UI_THEME_DARK), lastDarkId);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_UI_THEME_LIGHT), lastLightId);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_ACCENT_MODE), lastAccentMode);
  });
});

test("20 rapid terminal theme, follow-app, and font switches across 2 windows produce zero echoes and converge (#4565)", async () => {
  await withTwoSettingsWindows(async (env) => {
    const termIds = TERMINAL_THEMES.slice(0, 10).map((t) => t.id);
    const uiFonts = ["mona-sans", "space-grotesk", "inter", "system-ui"];
    const termFonts = ["jetbrains-mono", "fira-code", "menlo", "auto"];

    let lastTermId = termIds[0];
    let lastTermDarkId = termIds[0];
    let lastTermLightId = termIds[0];
    let lastFollowApp = false;
    let lastTermFont = termFonts[0];
    let lastUiFont = uiFonts[0];

    for (let i = 0; i < 20; i += 1) {
      lastTermId = termIds[i % termIds.length];
      lastTermDarkId = termIds[(i + 1) % termIds.length];
      lastTermLightId = termIds[(i + 2) % termIds.length];
      lastFollowApp = i % 2 === 0;
      lastTermFont = termFonts[i % termFonts.length];
      lastUiFont = uiFonts[i % uiFonts.length];

      await env.actInWindow("A", () => {
        const a = env.getSettings("A");
        a.setTerminalThemeId(lastTermId);
        a.setTerminalThemeDarkId(lastTermDarkId);
        a.setTerminalThemeLightId(lastTermLightId);
        a.setFollowAppTerminalTheme(lastFollowApp);
        a.setTerminalFontFamilyId(lastTermFont);
        a.setUiFontFamilyId(lastUiFont);
      });

      if (i % 3 === 0) {
        await env.deliverNextIpc("B");
        await env.deliverNextStorage("B");
      }
    }

    const result = await env.drainAll();
    assert.equal(result.hitCap, false);
    assert.ok(env.ipcSentBy.A.length >= 20, "Window A must broadcast local terminal theme/font changes");
    assert.ok(env.storageWritesBy.A.length >= 20, "Window A must persist local terminal theme/font changes");
    assert.deepEqual(env.ipcSentBy.B, [], "Window B must emit zero IPC echo broadcasts");
    assert.deepEqual(env.storageWritesBy.B, [], "Window B must perform zero localStorage write-backs");

    const a = env.getSettings("A");
    const b = env.getSettings("B");
    assert.equal(a.terminalThemeId, lastTermId);
    assert.equal(b.terminalThemeId, lastTermId);
    assert.equal(a.terminalThemeDarkId, lastTermDarkId);
    assert.equal(b.terminalThemeDarkId, lastTermDarkId);
    assert.equal(a.terminalThemeLightId, lastTermLightId);
    assert.equal(b.terminalThemeLightId, lastTermLightId);
    assert.equal(a.followAppTerminalTheme, lastFollowApp);
    assert.equal(b.followAppTerminalTheme, lastFollowApp);
    assert.equal(a.terminalFontFamilyId, lastTermFont);
    assert.equal(b.terminalFontFamilyId, lastTermFont);
    assert.equal(a.uiFontFamilyId, lastUiFont);
    assert.equal(b.uiFontFamilyId, lastUiFont);

    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_TERM_THEME), lastTermId);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_TERM_THEME_DARK), lastTermDarkId);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_TERM_THEME_LIGHT), lastTermLightId);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_TERM_FOLLOW_APP_THEME), String(lastFollowApp));
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_TERM_FONT_FAMILY), lastTermFont);
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_UI_FONT_FAMILY), lastUiFont);
  });
});

test("delayed stale StorageEvents cannot revert a peer window after newer writes committed", async () => {
  await withTwoSettingsWindows(async (env) => {
    const initialA = env.getSettings("A");
    const nonDefaultDarks = DARK_UI_THEMES.map((t) => t.id).filter((id) => id !== initialA.darkUiThemeId);
    const nonDefaultTerms = TERMINAL_THEMES.map((t) => t.id).filter((id) => id !== initialA.terminalThemeId);
    const dark1 = nonDefaultDarks[0];
    const dark2 = nonDefaultDarks[1];
    const term1 = nonDefaultTerms[0];
    const term2 = nonDefaultTerms[1];

    // Window A switches twice away from defaults (system -> light -> dark);
    // localStorage ends up at dark + dark2 + term2.
    await env.actInWindow("A", () => {
      env.getSettings("A").setTheme("light");
      env.getSettings("A").setDarkUiThemeId(dark1);
      env.getSettings("A").setTerminalThemeId(term1);
    });
    await env.actInWindow("A", () => {
      env.getSettings("A").setTheme("dark");
      env.getSettings("A").setDarkUiThemeId(dark2);
      env.getSettings("A").setTerminalThemeId(term2);
    });

    // Deliver all IPCs first so Window B is already at the latest state (dark, dark2, term2).
    while (env.ipcInbox.B.length > 0) {
      await env.deliverNextIpc("B");
    }
    assert.equal(env.getSettings("B").theme, "dark");
    assert.equal(env.getSettings("B").darkUiThemeId, dark2);
    assert.equal(env.getSettings("B").terminalThemeId, term2);

    // Verify stale StorageEvents from the first switch (light, dark1, term1) are queued.
    const staleEvents = env.storageInbox.B.filter(
      (e) =>
        (e.key === STORAGE_KEY_THEME && e.newValue === "light")
        || (e.key === STORAGE_KEY_UI_THEME_DARK && e.newValue === dark1)
        || (e.key === STORAGE_KEY_TERM_THEME && e.newValue === term1),
    );
    assert.equal(staleEvents.length, 3, "expected all 3 stale StorageEvents to be queued");

    // Delivering every queued StorageEvent must NOT revert Window B at any step.
    while (env.storageInbox.B.length > 0) {
      await env.deliverNextStorage("B");
      assert.equal(env.getSettings("B").theme, "dark");
      assert.equal(env.getSettings("B").darkUiThemeId, dark2);
      assert.equal(env.getSettings("B").terminalThemeId, term2);
    }

    assert.deepEqual(env.ipcSentBy.B, []);
    assert.deepEqual(env.storageWritesBy.B, []);
  });
});

test("genuine local theme edits from either window still persist and sync cleanly in both directions", async () => {
  await withTwoSettingsWindows(async (env) => {
    const dark1 = DARK_UI_THEMES[1].id;
    const dark2 = DARK_UI_THEMES[2].id;
    const term1 = TERMINAL_THEMES[1].id;
    const term2 = TERMINAL_THEMES[2].id;

    // 1. Local edit in Window A -> syncs to Window B with zero echo back to A.
    await env.actInWindow("A", () => {
      const a = env.getSettings("A");
      a.setTheme("light");
      a.setDarkUiThemeId(dark1);
      a.setTerminalThemeId(term1);
      a.setFollowAppTerminalTheme(false);
    });
    await env.drainAll();
    assert.equal(env.getSettings("B").theme, "light");
    assert.equal(env.getSettings("B").darkUiThemeId, dark1);
    assert.equal(env.getSettings("B").terminalThemeId, term1);
    assert.equal(env.getSettings("B").followAppTerminalTheme, false);
    assert.deepEqual(env.ipcSentBy.B, []);

    // 2. Now a genuine local edit in Window B -> MUST persist and broadcast to Window A!
    env.clearLogs();
    await env.actInWindow("B", () => {
      const b = env.getSettings("B");
      b.setTheme("dark");
      b.setDarkUiThemeId(dark2);
      b.setTerminalThemeId(term2);
      b.setFollowAppTerminalTheme(true);
    });
    assert.ok(
      env.ipcSentBy.B.some((m) => m.key === STORAGE_KEY_THEME && m.value === "dark"),
      "local theme edit in Window B must broadcast via IPC",
    );
    assert.ok(
      env.ipcSentBy.B.some((m) => m.key === STORAGE_KEY_UI_THEME_DARK && m.value === dark2),
      "local dark UI theme edit in Window B must broadcast via IPC",
    );
    assert.ok(
      env.ipcSentBy.B.some((m) => m.key === STORAGE_KEY_TERM_THEME && m.value === term2),
      "local terminal theme edit in Window B must broadcast via IPC",
    );
    assert.ok(
      env.ipcSentBy.B.some((m) => m.key === STORAGE_KEY_TERM_FOLLOW_APP_THEME && m.value === "true"),
      "local follow-app toggle in Window B must broadcast via IPC",
    );

    await env.drainAll();
    assert.equal(env.getSettings("A").theme, "dark");
    assert.equal(env.getSettings("A").darkUiThemeId, dark2);
    assert.equal(env.getSettings("A").terminalThemeId, term2);
    assert.equal(env.getSettings("A").followAppTerminalTheme, true);
    assert.deepEqual(env.ipcSentBy.A, [], "Window A must emit zero echo broadcasts when receiving Window B edits");
    assert.deepEqual(env.storageWritesBy.A, [], "Window A must not write back to localStorage on incoming updates");
  });
});

test("mixed incoming and local appearance updates in the same render batch only persist and broadcast the local field", async () => {
  await withTwoSettingsWindows(async (env) => {
    const incomingLight = LIGHT_UI_THEMES[1].id;
    const localDark = DARK_UI_THEMES[2].id;

    // Window A changes lightUiThemeId -> queues IPC to Window B.
    await env.actInWindow("A", () => {
      env.getSettings("A").setLightUiThemeId(incomingLight);
    });

    // Window B receives incoming lightUiThemeId AND makes a local darkUiThemeId change in the SAME React batch.
    await env.actInWindow("B", () => {
      assert.equal(env.flushNextIpcSync("B"), true);
      env.getSettings("B").setDarkUiThemeId(localDark);
    });

    assert.equal(env.getSettings("B").lightUiThemeId, incomingLight);
    assert.equal(env.getSettings("B").darkUiThemeId, localDark);
    assert.deepEqual(env.ipcSentBy.B, [
      { key: STORAGE_KEY_UI_THEME_DARK, value: localDark },
    ]);
    assert.deepEqual(env.storageWritesBy.B, [
      { key: STORAGE_KEY_UI_THEME_DARK, value: localDark },
    ]);
  });
});
