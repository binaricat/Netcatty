import assert from "node:assert/strict";
import test from "node:test";
import { act, create, type ReactTestInstance, type ReactTestRenderer } from "react-test-renderer";
import { I18nProvider } from "../application/i18n/I18nProvider";
import type { Host } from "../domain/models";
import HostDetailsPanel from "./HostDetailsPanel";
import { HostDetailsSettingRow } from "./host-details/HostDetailsSection";
import { installDomEnvironment } from "./test-support/renderReactDom";
import { AsidePanelFooter } from "./ui/aside-panel";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { TooltipProvider } from "./ui/tooltip";

const autoHost: Host = {
  id: "host-auto-1",
  label: "Windows Agent Host",
  hostname: "server.example.com",
  port: 22,
  username: "alice",
  authMethod: "auto",
  authPolicyVersion: 1,
  tags: [],
  os: "linux",
  protocol: "ssh",
};

function collectText(node: ReactTestInstance): string {
  return node.children
    .map((child) => (typeof child === "string" ? child : collectText(child)))
    .join(" ");
}

test("HostDetailsPanel probes SSH agent in default auto mode and warns when unavailable", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const dom = installDomEnvironment();
  const previousRaf = globalThis.requestAnimationFrame;
  const previousCancelRaf = globalThis.cancelAnimationFrame;
  globalThis.requestAnimationFrame = (callback) => setTimeout(() => callback(0), 0) as unknown as number;
  globalThis.cancelAnimationFrame = (id) => clearTimeout(id);

  const checkCalls: Array<Record<string, unknown> | undefined> = [];
  (window as unknown as { netcatty?: Record<string, unknown> }).netcatty = {
    checkSshAgent: async (options?: Record<string, unknown>) => {
      checkCalls.push(options);
      return {
        running: false,
        startupType: "stopped",
        error: "SSH Agent pipe not connectable",
      };
    },
  };

  let renderer: ReactTestRenderer | undefined;
  let savedHost: Host | undefined;
  try {
    await act(async () => {
      renderer = create(
        <I18nProvider locale="en">
          <TooltipProvider>
            <HostDetailsPanel
              initialData={autoHost}
              availableKeys={[]}
              identities={[]}
              proxyProfiles={[]}
              groups={[]}
              groupConfigs={[]}
              allHosts={[autoHost]}
              terminalThemeId="default"
              terminalFontSize={14}
              layout="inline"
              onSave={(value) => { savedHost = value; }}
              onCancel={() => {}}
            />
          </TooltipProvider>
        </I18nProvider>,
      );
    });

    await act(async () => t.mock.timers.tick(200));
    assert.equal(checkCalls.length, 1);
    assert.equal(checkCalls[0]?.hostname, "server.example.com");
    assert.equal(checkCalls[0]?.username, "alice");
    assert.equal(checkCalls[0]?.identityAgent, undefined);

    const renderedText = collectText(renderer!.root);
    assert.match(renderedText, /System SSH agent is unavailable/);

    const socketRow = renderer!.root
      .findAllByType(HostDetailsSettingRow)
      .find((node) => node.props.label === "Agent Socket");
    assert.ok(socketRow, "expected Agent Socket setting row in auto mode");
    const socketInput = socketRow.findByType(Input);

    await act(async () => socketInput.props.onFocus?.());
    await act(async () => socketInput.props.onChange({ target: { value: "none" } }));
    assert.equal(socketRow.findByType(Input).props.value, "none", "输入路径途中不能卸载输入框");
    for (const value of ["custom", "\\\\.\\pipe\\custom-agent"]) {
      await act(async () => socketInput.props.onChange({ target: { value } }));
      await act(async () => t.mock.timers.tick(100));
    }
    await act(async () => socketInput.props.onBlur?.());
    assert.equal(checkCalls.length, 1, "输入期间不应按字符发起检查");
    await act(async () => t.mock.timers.tick(100));
    assert.equal(checkCalls.length, 2);
    assert.equal(checkCalls.at(-1)?.identityAgent, "\\\\.\\pipe\\custom-agent");

    await act(async () => {
      socketInput.props.onChange({ target: { value: "" } });
    });

    await act(async () => {
      const buttons = renderer!.root.findByType(AsidePanelFooter).findAllByType(Button);
      await buttons[buttons.length - 1].props.onClick();
    });

    assert.ok(savedHost, "save must emit the updated host");
    assert.equal(savedHost.identityAgent, undefined);
    assert.equal(savedHost.useSshAgent, undefined);
  } finally {
    if (renderer) await act(async () => { renderer!.unmount(); });
    globalThis.requestAnimationFrame = previousRaf;
    globalThis.cancelAnimationFrame = previousCancelRaf;
    dom.cleanup();
  }
});
