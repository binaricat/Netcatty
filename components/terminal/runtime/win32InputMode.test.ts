import assert from "node:assert/strict";
import { createRequire } from "node:module";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { buildSync } from "esbuild";
import { JSDOM } from "jsdom";
import type { Terminal as XTermType } from "@xterm/xterm";

import {
  dispatchWin32InputModeEvent,
  isWin32SyntheticDummyKeyEvent,
} from "./win32InputMode";

const require = createRequire(import.meta.url);
const { Terminal: XTerm } = require("@xterm/xterm") as {
  Terminal: typeof XTermType;
};

const write = (term: XTermType, data: string): Promise<void> => new Promise((resolve) => {
  term.write(data, resolve);
});

test("xterm ignores ConPTY's Win32 input request unless the extension is enabled", async () => {
  const term = new XTerm({ allowProposedApi: true });

  await write(term, "\u001b[?9001h");

  assert.equal(term.modes.win32InputMode, false);
  term.dispose();
});

test("xterm preserves modified Enter keys as Win32 input records for ConPTY", async () => {
  const dom = new JSDOM(
    "<!doctype html><html><body><div id=terminal></div><div id=source></div></body></html>",
    {
    pretendToBeVisual: true,
    },
  );
  const window = dom.window;
  window.matchMedia = () => ({
    matches: true,
    media: "",
    onchange: null,
    addListener() {},
    removeListener() {},
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent: () => true,
  });
  window.HTMLCanvasElement.prototype.getContext = (() => ({
    createLinearGradient: () => ({}),
    measureText: () => ({
      width: 10,
      actualBoundingBoxDescent: 2,
      actualBoundingBoxAscent: 8,
    }),
    fillRect() {},
    clearRect() {},
    getImageData: () => ({ data: new Uint8ClampedArray([0, 0, 0, 255]) }),
  })) as typeof window.HTMLCanvasElement.prototype.getContext;

  const globals = [
    "window",
    "document",
    "navigator",
    "HTMLElement",
    "HTMLCanvasElement",
    "KeyboardEvent",
    "Event",
    "MouseEvent",
    "CompositionEvent",
    "InputEvent",
  ] as const;
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const name of globals) {
    previous.set(name, Object.getOwnPropertyDescriptor(globalThis, name));
    Object.defineProperty(globalThis, name, {
      value: window[name],
      configurable: true,
    });
  }
  previous.set("devicePixelRatio", Object.getOwnPropertyDescriptor(globalThis, "devicePixelRatio"));
  Object.defineProperty(globalThis, "devicePixelRatio", { value: 1, configurable: true });
  previous.set("ResizeObserver", Object.getOwnPropertyDescriptor(globalThis, "ResizeObserver"));
  Object.defineProperty(globalThis, "ResizeObserver", {
    value: class {
      observe() {}
      disconnect() {}
    },
    configurable: true,
  });

  const term = new XTerm({
    allowProposedApi: true,
    cols: 80,
    rows: 24,
    vtExtensions: { kittyKeyboard: true, win32InputMode: true },
  });
  try {
    term.open(window.document.getElementById("terminal") as HTMLElement);
    const sent: string[] = [];
    term.onData((data) => sent.push(data));

    await write(term, "\u001b[?9001h");
    await write(term, "\u001b[>2u");
    assert.equal(term.modes.win32InputMode, true);

    for (const modifiers of [
      {},
      { shiftKey: true },
      { ctrlKey: true },
      { altKey: true },
    ]) {
      term.textarea?.dispatchEvent(new window.KeyboardEvent("keydown", {
        key: "Enter",
        code: "Enter",
        keyCode: 13,
        bubbles: true,
        cancelable: true,
        ...modifiers,
      }));
    }
    term.textarea?.dispatchEvent(new window.KeyboardEvent("keyup", {
      key: "Enter",
      code: "Enter",
      keyCode: 13,
      shiftKey: true,
      bubbles: true,
      cancelable: true,
    }));

    assert.deepEqual(sent, [
      "\u001b[13;28;13;1;0;1_",
      "\u001b[13;28;13;1;16;1_",
      "\u001b[13;28;10;1;8;1_",
      "\u001b[13;28;13;1;2;1_",
      "\u001b[13;28;13;0;16;1_",
    ]);

    const sourceTerm = new XTerm({ allowProposedApi: true, cols: 80, rows: 24 });
    try {
      sourceTerm.open(window.document.getElementById("source") as HTMLElement);
      sourceTerm.focus();
      assert.equal(window.document.activeElement, sourceTerm.textarea);
      sent.length = 0;
      const shiftEnter = {
        key: "Enter",
        code: "Enter",
        keyCode: 13,
        shiftKey: true,
      };
      dispatchWin32InputModeEvent(term, { type: "keydown", ...shiftEnter });
      dispatchWin32InputModeEvent(term, { type: "keyup", ...shiftEnter });
      assert.equal(window.document.activeElement, sourceTerm.textarea);
      assert.deepEqual(sent, [
        "\u001b[13;28;13;1;16;1_",
        "\u001b[13;28;13;0;16;1_",
      ]);
    } finally {
      sourceTerm.dispose();
    }

    // Netcatty consumes shortcuts and local controls before xterm. Their
    // releases must be consumed too, otherwise ConPTY receives an orphaned
    // native key-up after a Ctrl+C interrupt or sudo/autocomplete Enter.
    sent.length = 0;
    const forwardedKeys = new Set<string>();
    let pendingKeyDownIdentity: string | null = null;
    term.onData((data) => {
      if (
        pendingKeyDownIdentity &&
        data.startsWith("\u001b[") &&
        data.endsWith("_")
      ) {
        forwardedKeys.add(pendingKeyDownIdentity);
        pendingKeyDownIdentity = null;
      }
    });
    term.attachCustomKeyEventHandler((event) => {
      const identity = event.code || event.key;
      if (event.type === "keyup") {
        pendingKeyDownIdentity = null;
        return forwardedKeys.delete(identity);
      }
      if (event.type !== "keydown") return true;
      const consumed =
        (event.ctrlKey && event.key.toLowerCase() === "c") ||
        (event.key === "Enter" && !event.shiftKey);
      if (consumed) return false;
      pendingKeyDownIdentity = identity;
      return true;
    });

    for (const event of [
      new window.KeyboardEvent("keydown", {
        key: "c", code: "KeyC", keyCode: 67, ctrlKey: true, bubbles: true, cancelable: true,
      }),
      new window.KeyboardEvent("keyup", {
        key: "c", code: "KeyC", keyCode: 67, ctrlKey: true, bubbles: true, cancelable: true,
      }),
      new window.KeyboardEvent("keydown", {
        key: "Enter", code: "Enter", keyCode: 13, bubbles: true, cancelable: true,
      }),
      new window.KeyboardEvent("keyup", {
        key: "Enter", code: "Enter", keyCode: 13, bubbles: true, cancelable: true,
      }),
      new window.KeyboardEvent("keydown", {
        key: "Process", code: "KeyA", keyCode: 229, bubbles: true, cancelable: true,
      }),
      new window.KeyboardEvent("keyup", {
        key: "Process", code: "KeyA", keyCode: 229, bubbles: true, cancelable: true,
      }),
    ]) {
      term.textarea?.dispatchEvent(event);
    }
    assert.deepEqual(sent, []);
  } finally {
    term.dispose();
    dom.window.close();
    for (const [name, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  }
});

test("isWin32SyntheticDummyKeyEvent matches unassigned/sentinel dummy VKs with Unidentified key and empty code (#4861)", () => {
  for (const keyCode of [0x00, 0x07, 0xe8, 0xff]) {
    assert.equal(
      isWin32SyntheticDummyKeyEvent({ key: "Unidentified", code: "", keyCode }),
      true,
      `keyCode ${keyCode} should be treated as a synthetic dummy key`,
    );
    assert.equal(
      isWin32SyntheticDummyKeyEvent({
        key: "Unidentified",
        code: "",
        keyCode,
        altKey: true,
        metaKey: true,
      } as Pick<KeyboardEvent, "key" | "code" | "keyCode">),
      true,
      `keyCode ${keyCode} with modifiers should still be treated as a synthetic dummy key`,
    );
  }
});

test("isWin32SyntheticDummyKeyEvent preserves IME keys, VK_PACKET, mapped codes, and normal keys (#4861)", () => {
  const nonDummyCases: Array<{
    name: string;
    event: { key: string; code: string; keyCode?: number };
  }> = [
    { name: "IME VK_PROCESSKEY (Process)", event: { key: "Process", code: "", keyCode: 229 } },
    { name: "IME VK_PROCESSKEY (Unidentified)", event: { key: "Unidentified", code: "", keyCode: 229 } },
    { name: "VK_PACKET (231)", event: { key: "Unidentified", code: "", keyCode: 231 } },
    { name: "Unidentified with physical code (0xE8)", event: { key: "Unidentified", code: "KeyA", keyCode: 0xe8 } },
    { name: "Unidentified with non-empty code (0xFF)", event: { key: "Unidentified", code: "Unidentified", keyCode: 0xff } },
    { name: "Unidentified with function code (0x07)", event: { key: "Unidentified", code: "F13", keyCode: 0x07 } },
    { name: "Normal character key with keyCode 0", event: { key: "a", code: "", keyCode: 0 } },
    { name: "Named key with dummy keyCode", event: { key: "Enter", code: "", keyCode: 0xe8 } },
    { name: "Empty key with dummy keyCode", event: { key: "", code: "", keyCode: 0xff } },
    { name: "Unidentified with normal keyCode", event: { key: "Unidentified", code: "", keyCode: 65 } },
    { name: "Unidentified with undefined keyCode", event: { key: "Unidentified", code: "" } },
  ];

  for (const { name, event } of nonDummyCases) {
    assert.equal(isWin32SyntheticDummyKeyEvent(event), false, name);
  }
});

test("xterm in Win32 input mode drops synthetic dummy VKs when guarded while preserving normal keys (#4861)", async () => {
  const dom = new JSDOM(
    "<!doctype html><html><body><div id=terminal></div></body></html>",
    { pretendToBeVisual: true },
  );
  const window = dom.window;
  window.matchMedia = () => ({
    matches: true,
    media: "",
    onchange: null,
    addListener() {},
    removeListener() {},
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent: () => true,
  });
  window.HTMLCanvasElement.prototype.getContext = (() => ({
    createLinearGradient: () => ({}),
    measureText: () => ({
      width: 10,
      actualBoundingBoxDescent: 2,
      actualBoundingBoxAscent: 8,
    }),
    fillRect() {},
    clearRect() {},
    getImageData: () => ({ data: new Uint8ClampedArray([0, 0, 0, 255]) }),
  })) as typeof window.HTMLCanvasElement.prototype.getContext;

  const globals = [
    "window",
    "document",
    "navigator",
    "HTMLElement",
    "HTMLCanvasElement",
    "KeyboardEvent",
    "Event",
    "MouseEvent",
    "CompositionEvent",
    "InputEvent",
  ] as const;
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const name of globals) {
    previous.set(name, Object.getOwnPropertyDescriptor(globalThis, name));
    Object.defineProperty(globalThis, name, {
      value: window[name],
      configurable: true,
    });
  }
  previous.set("devicePixelRatio", Object.getOwnPropertyDescriptor(globalThis, "devicePixelRatio"));
  Object.defineProperty(globalThis, "devicePixelRatio", { value: 1, configurable: true });
  previous.set("ResizeObserver", Object.getOwnPropertyDescriptor(globalThis, "ResizeObserver"));
  Object.defineProperty(globalThis, "ResizeObserver", {
    value: class {
      observe() {}
      disconnect() {}
    },
    configurable: true,
  });

  const term = new XTerm({
    allowProposedApi: true,
    cols: 80,
    rows: 24,
    vtExtensions: { kittyKeyboard: true, win32InputMode: true },
  });
  try {
    term.open(window.document.getElementById("terminal") as HTMLElement);
    const sent: string[] = [];
    term.onData((data) => sent.push(data));

    await write(term, "\u001b[?9001h");
    assert.equal(term.modes.win32InputMode, true);

    // Confirm xterm's unguarded Win32InputMode emits CSI <vk>;0;0;..._ for dummy VKs.
    term.textarea?.dispatchEvent(new window.KeyboardEvent("keydown", {
      key: "Unidentified",
      code: "",
      keyCode: 232,
      altKey: true,
      bubbles: true,
      cancelable: true,
    }));
    assert.deepEqual(sent, ["\u001b[232;0;0;1;2;1_"]);

    sent.length = 0;
    term.attachCustomKeyEventHandler((event) => {
      if (term.modes.win32InputMode && isWin32SyntheticDummyKeyEvent(event)) {
        return false;
      }
      return true;
    });

    for (const [keyCode, modifiers] of [
      [232, { altKey: true }],
      [255, { metaKey: true }],
      [7, {}],
      [0, {}],
    ] as const) {
      for (const type of ["keydown", "keypress", "keyup"] as const) {
        const event = new window.KeyboardEvent(type, {
          key: "Unidentified",
          code: "",
          keyCode,
          bubbles: true,
          cancelable: true,
          ...modifiers,
        });
        term.textarea?.dispatchEvent(event);
        assert.equal(event.defaultPrevented, false, `${type} ${keyCode} must not preventDefault`);
      }
    }
    assert.deepEqual(sent, []);

    term.textarea?.dispatchEvent(new window.KeyboardEvent("keydown", {
      key: "Enter",
      code: "Enter",
      keyCode: 13,
      bubbles: true,
      cancelable: true,
    }));
    term.textarea?.dispatchEvent(new window.KeyboardEvent("keyup", {
      key: "Enter",
      code: "Enter",
      keyCode: 13,
      bubbles: true,
      cancelable: true,
    }));
    assert.deepEqual(sent, [
      "\u001b[13;28;13;1;0;1_",
      "\u001b[13;28;13;0;0;1_",
    ]);
  } finally {
    term.dispose();
    dom.window.close();
    for (const [name, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  }
});

test("createXTermRuntime preserves Win32 punctuation and drops dummy keys (#4919, #4861)", async () => {
  const root = fileURLToPath(new URL("../../..", import.meta.url));
  const bundle = buildSync({
    stdin: {
      contents: `
        export { createXTermRuntime } from "./components/terminal/runtime/createXTermRuntime";
        export { DEFAULT_TERMINAL_SETTINGS } from "./domain/models/terminal";
        export { DEFAULT_KEY_BINDINGS } from "./domain/models/keyBindings";
      `,
      loader: "ts",
      resolveDir: root,
    },
    bundle: true,
    format: "iife",
    globalName: "runtimeTest",
    platform: "browser",
    write: false,
    alias: {
      "node:diagnostics_channel": path.join(root, "infrastructure/shims/nodeDiagnosticsChannel.ts"),
      "diagnostics_channel": path.join(root, "infrastructure/shims/nodeDiagnosticsChannel.ts"),
    },
    define: { "import.meta.env.DEV": "false", "import.meta.env.PROD": "true", "import.meta": "{}" },
  }).outputFiles[0].text;

  const dom = new JSDOM("<body/>", {
    url: "http://localhost",
    runScripts: "outside-only",
    pretendToBeVisual: true,
  });
  Object.assign(dom.window, { structuredClone });
  try {
    dom.window.eval(`
      Object.defineProperty(navigator, 'platform', { configurable: true, value: 'Win32' });
      Object.defineProperty(navigator, 'userAgent', {
        configurable: true,
        value: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/148.0.0.0 Safari/537.36',
      });
      window.matchMedia = () => ({ matches: false, addListener(){}, removeListener(){}, addEventListener(){}, removeEventListener(){} });
      window.ResizeObserver = window.IntersectionObserver = class { observe(){} unobserve(){} disconnect(){} };
      HTMLCanvasElement.prototype.getContext = function(type) {
        if (type !== '2d') return null;
        return new Proxy(
          {
            canvas: this,
            measureText: () => ({ width: 8, fontBoundingBoxAscent: 12, fontBoundingBoxDescent: 3 }),
            getImageData: () => ({ data: new Uint8ClampedArray(4) }),
            createLinearGradient: () => ({ addColorStop(){} }),
          },
          { get: (target, key) => (key in target ? target[key] : () => {}) },
        );
      };
    `);
    dom.window.eval(bundle);

    const results = await dom.window.eval(`(async () => {
      const { createXTermRuntime, DEFAULT_TERMINAL_SETTINGS, DEFAULT_KEY_BINDINGS } = runtimeTest;
      const ref = (current) => ({ current });
      const container = document.createElement('div');
      document.body.appendChild(container);
      const writes = [];
      let bubbled = 0;
      container.addEventListener('keydown', () => { bubbled += 1; });
      container.addEventListener('keyup', () => { bubbled += 1; });

      const host = { id: 'win32-local', label: 'PowerShell', hostname: 'localhost', protocol: 'local', sshInputCompatibility: false };
      const runtime = createXTermRuntime({
        container,
        host,
        getHost: () => host,
        sessionId: 'win32-local',
        sessionRef: ref('win32-local'),
        statusRef: ref('connected'),
        fontFamilyId: 'jetbrains-mono',
        resolvedFontFamily: 'monospace',
        fontSize: 14,
        terminalTheme: { colors: { background: '#111111', foreground: '#eeeeee', cursor: '#ffffff', selection: '#444444' } },
        terminalSettingsRef: ref({ ...DEFAULT_TERMINAL_SETTINGS, rendererType: 'dom', fontLigatures: false, cursorBlink: false }),
        terminalBackend: { writeToSession: (_id, data) => writes.push(data), resizeSession(){}, openExternalAvailable: false },
        hotkeySchemeRef: ref('pc'),
        keyBindingsRef: ref(DEFAULT_KEY_BINDINGS),
        onHotkeyActionRef: ref(undefined),
        terminalContextActionsRef: ref({}),
        snippetsRef: ref([]),
        onSnippetShortkeyRef: ref(undefined),
        isBroadcastEnabledRef: ref(false),
        onBroadcastInputRef: ref(undefined),
        commandBufferRef: ref(''),
        requestSearchFocus: () => {},
        kittyKeyboardProtocolEnabled: false,
      });

      try {
        await new Promise((resolve) => runtime.term.write('\\x1b[?9001h', resolve));
        const win32Enabled = runtime.term.modes.win32InputMode;
        writes.length = 0;
        bubbled = 0;

        const prevented = [];
        const dispatch = (type, init) => {
          const ev = new KeyboardEvent(type, { bubbles: true, cancelable: true, ...init });
          runtime.term.textarea.dispatchEvent(ev);
          prevented.push(ev.defaultPrevented);
        };

        // Dummy VKs from KwikPaste (0xE8), TieZ/PowerToys (0xFF), AutoHotkey (0x07), and 0x00.
        dispatch('keydown', { key: 'Unidentified', code: '', keyCode: 232, altKey: true });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 232, altKey: true });
        dispatch('keydown', { key: 'Unidentified', code: '', keyCode: 255, metaKey: true });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 255, metaKey: true });
        dispatch('keydown', { key: 'Unidentified', code: '', keyCode: 7 });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 7 });
        dispatch('keydown', { key: 'Unidentified', code: '', keyCode: 0 });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 0 });
        // Unpaired dummy keyup on focus return must also be dropped.
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 232 });
        const dummyWrites = [...writes];
        const dummyBubbled = bubbled;
        const dummyPrevented = [...prevented];

        // Dummy keyup while VK_PACKET (231) is pressed must not leak or steal its forwarded entry.
        writes.length = 0;
        dispatch('keydown', { key: 'Unidentified', code: '', keyCode: 231 });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 232 });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 231 });
        const packetWrites = [...writes];

        // Normal keydowns/keyups continue emitting Win32 input sequences even if a dummy key fires mid-press.
        writes.length = 0;
        dispatch('keydown', { key: 'a', code: 'KeyA', keyCode: 65 });
        dispatch('keydown', { key: 'Unidentified', code: '', keyCode: 232 });
        dispatch('keyup', { key: 'Unidentified', code: '', keyCode: 232 });
        dispatch('keyup', { key: 'a', code: 'KeyA', keyCode: 65 });
        const normalWrites = [...writes];

        writes.length = 0;
        const dollar = { key: '$', code: 'Digit4', keyCode: 52, shiftKey: true };
        const underscore = { key: '_', code: 'Minus', keyCode: 189, shiftKey: true };
        const commit = data => runtime.term.textarea.dispatchEvent(new InputEvent('input', {
          inputType: 'insertText', data, bubbles: true, composed: true,
        }));
        dispatch('keydown', dollar);
        commit('$');
        dispatch('keyup', dollar);
        dispatch('keydown', underscore);
        dispatch('keyup', underscore);
        const punctuation = writes.splice(0);

        dispatch('keydown', dollar);
        commit('￥');
        dispatch('keyup', { key: 'Process', code: 'Digit4', keyCode: 229 });
        const remapped = writes.splice(0);

        dispatch('keydown', underscore);
        dispatch('keyup', { key: 'Process', code: '', keyCode: 229 });
        const sentinel = writes.splice(0);

        return JSON.stringify({
          punctuation, remapped, sentinel,
          win32Enabled,
          dummyWrites,
          dummyBubbled,
          dummyPrevented,
          packetWrites,
          normalWrites,
        });
      } finally {
        runtime.dispose();
      }
    })()`);

    const parsed = JSON.parse(results);
    assert.equal(parsed.win32Enabled, true);
    assert.deepEqual(parsed.punctuation, [
      "\u001b[52;5;36;1;16;1_", "\u001b[52;5;36;0;16;1_",
      "\u001b[189;12;95;1;16;1_", "\u001b[189;12;95;0;16;1_",
    ]);
    assert.deepEqual(parsed.remapped, ["￥"]);
    assert.deepEqual(parsed.sentinel, parsed.punctuation.slice(2));
    assert.deepEqual(parsed.dummyWrites, []);
    assert.equal(parsed.dummyBubbled, 9);
    assert.deepEqual(parsed.dummyPrevented, Array(9).fill(false));
    assert.deepEqual(parsed.packetWrites, [
      "\u001b[231;0;0;1;0;1_",
      "\u001b[231;0;0;0;0;1_",
    ]);
    assert.deepEqual(parsed.normalWrites, [
      "\u001b[65;30;97;1;0;1_",
      "\u001b[65;30;97;0;0;1_",
    ]);
  } finally {
    dom.window.close();
  }
});
