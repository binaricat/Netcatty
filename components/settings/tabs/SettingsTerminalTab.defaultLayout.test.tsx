import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import React from "react";
import { normalizeTerminalSettings } from "../../../domain/models/terminal";
import {
  STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN,
  STORAGE_KEY_WORKSPACE_LAYOUT_PRESET,
} from "../../../infrastructure/config/storageKeys";
import { createDomRenderer, dispatchDomEvent, installDomEnvironment } from "../../test-support/renderReactDom";

function findClearDefaultLayoutButton(doc: Document): HTMLButtonElement | undefined {
  const buttons = [...doc.querySelectorAll("button")];
  return buttons.find((button) => {
    const label = `${button.textContent ?? ""} ${button.getAttribute("aria-label") ?? ""}`.trim();
    if (!/(clear|reset|remove|restore)/i.test(label)) return false;
    if (/(layout|preset)/i.test(label)) return true;

    const row = button.closest("[data-settings-anchor], .flex");
    const rowText = row?.textContent ?? "";
    return /(default|saved|side\s*panel|workspace).*layout|layout.*preset/i.test(rowText);
  });
}

async function setupSettingsTerminalTab(
  t: TestContext,
  initialStorage: Record<string, string>,
) {
  const env = installDomEnvironment();
  const values = new Map<string, string>(Object.entries(initialStorage));
  const fakeLocalStorage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
    removeItem: (key: string) => {
      values.delete(key);
    },
    clear: () => {
      values.clear();
    },
    key: (index: number) => Array.from(values.keys())[index] ?? null,
    get length() {
      return values.size;
    },
  };

  class NoopResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  const previous = new Map<string, PropertyDescriptor | undefined>();
  const globals: Record<string, unknown> = {
    localStorage: fakeLocalStorage,
    DocumentFragment: env.window.DocumentFragment,
    MutationObserver: env.window.MutationObserver,
    Element: env.window.Element,
    ResizeObserver: NoopResizeObserver,
    requestAnimationFrame: (callback: FrameRequestCallback) => setTimeout(() => callback(Date.now()), 0),
    cancelAnimationFrame: clearTimeout,
  };
  for (const [key, value] of Object.entries(globals)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }
  Object.defineProperty(env.window, "localStorage", {
    configurable: true,
    value: fakeLocalStorage,
  });

  const { default: SettingsTerminalTab } = await import("./SettingsTerminalTab");
  const { I18nProvider } = await import("../../../application/i18n/I18nProvider");
  const { Tabs } = await import("../../ui/tabs");
  const { TooltipProvider } = await import("../../ui/tooltip");
  const renderer = await createDomRenderer(env.document);

  t.after(async () => {
    await renderer.unmount();
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    env.cleanup();
  });

  await renderer.render(
    <I18nProvider locale="en">
      <TooltipProvider>
        <Tabs value="terminal">
          <SettingsTerminalTab
            terminalThemeId="netcatty-dark"
            setTerminalThemeId={() => {}}
            resolvedTheme="dark"
            followAppTerminalTheme={false}
            setFollowAppTerminalTheme={() => {}}
            terminalThemeDarkId="netcatty-dark"
            setTerminalThemeDarkId={() => {}}
            terminalThemeLightId="netcatty-light"
            setTerminalThemeLightId={() => {}}
            lightUiThemeId="light"
            darkUiThemeId="dark"
            terminalFontFamilyId="jetbrains-mono"
            setTerminalFontFamilyId={() => {}}
            terminalFontSize={14}
            setTerminalFontSize={() => {}}
            terminalSettings={normalizeTerminalSettings()}
            updateTerminalSetting={() => {}}
            terminalSidePanelAutoOpen={false}
            setTerminalSidePanelAutoOpen={() => {}}
            terminalSidePanelAutoOpenTab="scripts"
            setTerminalSidePanelAutoOpenTab={() => {}}
            localShellSidePanelAutoOpen={false}
            setLocalShellSidePanelAutoOpen={() => {}}
            localShellSidePanelAutoOpenTab="scripts"
            setLocalShellSidePanelAutoOpenTab={() => {}}
            availableFonts={[]}
            workspaceFocusStyle="dim"
            setWorkspaceFocusStyle={() => {}}
            globalDefaultProxyProfileId={undefined}
            setGlobalDefaultProxyProfileId={() => {}}
          />
        </Tabs>
      </TooltipProvider>
    </I18nProvider>,
  );

  return { env, values };
}

test("Settings > Terminal > Side panel provides a control to clear a saved default workspace layout (#4833)", async (t) => {
  const savedAiPreset = JSON.stringify({
    version: 1,
    layout: {
      root: { id: "pane-ai", type: "pane", tool: "ai" },
      focusedPaneId: "pane-ai",
    },
  });

  const { env, values } = await setupSettingsTerminalTab(t, {
    [STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN]: "false",
    [STORAGE_KEY_WORKSPACE_LAYOUT_PRESET]: savedAiPreset,
  });

  const clearButton = findClearDefaultLayoutButton(env.document);
  assert.ok(
    clearButton,
    "expected Settings > Terminal > Side panel to expose a clear/reset default layout button when a saved layout preset exists",
  );
  assert.equal(clearButton.disabled, false);

  await dispatchDomEvent(clearButton, new env.window.MouseEvent("click", { bubbles: true }));

  assert.equal(
    values.get(STORAGE_KEY_WORKSPACE_LAYOUT_PRESET) ?? null,
    null,
    "clicking clear/reset default layout must remove netcatty_workspace_layout_preset_v1 from localStorage",
  );

  const afterClearButton = findClearDefaultLayoutButton(env.document);
  assert.ok(
    !afterClearButton || afterClearButton.disabled,
    "clear/reset default layout control should be removed or disabled once no saved layout preset remains",
  );
});
