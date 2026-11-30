import assert from 'node:assert/strict';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { buildSync } from 'esbuild';
import { JSDOM } from 'jsdom';

test('Ctrl+N opens AddToWorkspaceDialog inside a workspace and passes through to standalone PTY across terminal modes', async () => {
  const root = fileURLToPath(new URL('../../..', import.meta.url));
  const bundle = buildSync({
    stdin: {
      contents: `
        export { createXTermRuntime } from "./components/terminal/runtime/createXTermRuntime";
        export { DEFAULT_TERMINAL_SETTINGS } from "./domain/models/terminal";
        export { DEFAULT_KEY_BINDINGS, matchesKeyBinding } from "./domain/models/keyBindings";
        export { executeHotkeyActionImpl, handleGlobalHotkeyKeyDownImpl } from "./application/app/AppHandlers";
      `,
      loader: 'ts',
      resolveDir: root,
    },
    bundle: true,
    format: 'iife',
    globalName: 'runtimeTest',
    platform: 'browser',
    write: false,
    alias: {
      'node:diagnostics_channel': path.join(root, 'infrastructure/shims/nodeDiagnosticsChannel.ts'),
      diagnostics_channel: path.join(root, 'infrastructure/shims/nodeDiagnosticsChannel.ts'),
    },
    define: { 'import.meta.env.DEV': 'false', 'import.meta.env.PROD': 'true', 'import.meta': '{}' },
  }).outputFiles[0].text;

  const dom = new JSDOM('<body/>', {
    url: 'http://localhost',
    runScripts: 'outside-only',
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
      const {
        createXTermRuntime,
        DEFAULT_TERMINAL_SETTINGS,
        DEFAULT_KEY_BINDINGS,
        matchesKeyBinding,
        executeHotkeyActionImpl,
        handleGlobalHotkeyKeyDownImpl,
      } = runtimeTest;
      const ref = (current) => ({ current });

      let activeTabId = 'session-1';
      const dialogCalls = [];
      const workspaces = [{ id: 'workspace-1', title: 'Workspace 1' }];
      const sessions = [{ id: 'session-1' }, { id: 'ws-sess', workspaceId: 'workspace-1' }];

      const onGlobalKeyDown = (e) => {
        handleGlobalHotkeyKeyDownImpl(
          () => ({
            HOTKEY_DEBUG: false,
            closeTabKeyStr: 'Ctrl + W',
            hotkeyScheme: 'pc',
            keyBindings: DEFAULT_KEY_BINDINGS,
            matchesKeyBinding,
            executeHotkeyAction: (action, event) =>
              executeHotkeyActionImpl(
                () => ({
                  activeTabStore: { getActiveTabId: () => activeTabId },
                  editorTabs: [],
                  orderedTabs: ['session-1', 'workspace-1'],
                  sessions,
                  settings: { showSftpTab: true, shellOnlyTabNumberShortcuts: false },
                  setAddToWorkspaceDialog: (value) => dialogCalls.push(value),
                  toEditorTabId: (id) => 'editor:' + id,
                  workspaces,
                }),
                action,
                event,
              ),
          }),
          e,
        );
      };
      window.addEventListener('keydown', onGlobalKeyDown, true);

      const modes = [
        { name: 'legacy', kitty: false, setup: '' },
        { name: 'netcatty-kitty', kitty: true, setup: '\\x1b[>1u' },
        { name: 'win32', kitty: false, setup: '\\x1b[?9001h' },
      ];

      const modeResults = [];
      try {
        for (const mode of modes) {
          const container = document.createElement('div');
          document.body.appendChild(container);
          const writes = [];
          const host = { id: 'h-' + mode.name, label: mode.name, hostname: 'localhost', protocol: 'local', sshInputCompatibility: false };
          const runtime = createXTermRuntime({
            container,
            host,
            getHost: () => host,
            sessionId: 'session-1',
            sessionRef: ref('session-1'),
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
            kittyKeyboardProtocolEnabled: mode.kitty,
          });
          try {
            if (mode.setup) {
              await new Promise((resolve) => runtime.term.write(mode.setup, resolve));
            }

            // 1. Standalone terminal: Ctrl+N passes through to the PTY.
            activeTabId = 'session-1';
            writes.length = 0;
            dialogCalls.length = 0;
            const standaloneEvent = new KeyboardEvent('keydown', {
              bubbles: true,
              cancelable: true,
              key: 'n',
              code: 'KeyN',
              keyCode: 78,
              ctrlKey: true,
            });
            runtime.term.textarea.dispatchEvent(standaloneEvent);
            runtime.term.textarea.dispatchEvent(new KeyboardEvent('keyup', {
              bubbles: true,
              key: 'n',
              code: 'KeyN',
              keyCode: 78,
              ctrlKey: true,
            }));
            const standalone = {
              dialogCalls: [...dialogCalls],
              writes: [...writes],
            };

            // 2. Active workspace: Ctrl+N opens AddToWorkspaceDialog and leaks zero PTY bytes.
            activeTabId = 'workspace-1';
            writes.length = 0;
            dialogCalls.length = 0;
            const workspaceEvent = new KeyboardEvent('keydown', {
              bubbles: true,
              cancelable: true,
              key: 'n',
              code: 'KeyN',
              keyCode: 78,
              ctrlKey: true,
            });
            runtime.term.textarea.dispatchEvent(workspaceEvent);
            const workspace = {
              prevented: workspaceEvent.defaultPrevented,
              dialogCalls: [...dialogCalls],
              writes: [...writes],
            };

            modeResults.push({ mode: mode.name, standalone, workspace });
          } finally {
            runtime.dispose();
            container.remove();
          }
        }
      } finally {
        window.removeEventListener('keydown', onGlobalKeyDown, true);
      }
      return JSON.stringify(modeResults);
    })()`);

    const parsed = JSON.parse(results);
    for (const entry of parsed) {
      assert.deepEqual(entry.standalone.dialogCalls, [], `${entry.mode}: standalone must not open dialog`);
      if (entry.mode === 'legacy') {
        assert.deepEqual(entry.standalone.writes, ['\x0e'], 'legacy standalone must emit Ctrl+N (\\x0e)');
      } else if (entry.mode === 'netcatty-kitty') {
        assert.deepEqual(entry.standalone.writes, ['\x1b[110;5u'], 'kitty standalone must emit Kitty Ctrl+N');
      } else if (entry.mode === 'win32') {
        assert.ok(entry.standalone.writes.length > 0, 'win32 standalone must emit Win32 Ctrl+N record');
      }

      assert.equal(entry.workspace.prevented, true, `${entry.mode}: workspace Ctrl+N must be prevented`);
      assert.deepEqual(entry.workspace.dialogCalls, [{ mode: 'append', workspaceId: 'workspace-1' }]);
      assert.deepEqual(entry.workspace.writes, [], `${entry.mode}: workspace Ctrl+N must emit zero PTY bytes`);
    }
  } finally {
    dom.window.close();
  }
});
