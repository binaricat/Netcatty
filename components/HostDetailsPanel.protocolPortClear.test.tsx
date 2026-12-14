import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { act, create, type ReactTestRenderer } from "react-test-renderer";
import { I18nProvider } from "../application/i18n/I18nProvider";
import type { GroupConfig, Host } from "../types";
import GroupDetailsPanel from "./GroupDetailsPanel";
import HostDetailsPanel from "./HostDetailsPanel";
import { installDomEnvironment } from "./test-support/renderReactDom";
import { AsidePanelFooter } from "./ui/aside-panel";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { TooltipProvider } from "./ui/tooltip";

function withDomEnv<T>(fn: () => Promise<T>): Promise<T> {
  const dom = installDomEnvironment();
  const previousRaf = globalThis.requestAnimationFrame;
  const previousCancelRaf = globalThis.cancelAnimationFrame;
  globalThis.requestAnimationFrame = (callback) => setTimeout(() => callback(0), 0) as unknown as number;
  globalThis.cancelAnimationFrame = (id) => clearTimeout(id);
  return fn().finally(() => {
    globalThis.requestAnimationFrame = previousRaf;
    globalThis.cancelAnimationFrame = previousCancelRaf;
    dom.cleanup();
  });
}

test("standalone VNC port stays editable for 1-2 digit prefixes, empty clear, and :N display input", async () => {
  await withDomEnv(async () => {
    let renderer: ReactTestRenderer | undefined;
    const saved: Host[] = [];
    const vncHost: Host = {
      id: "vnc-standalone",
      label: "VNC Box",
      hostname: "vnc.example.com",
      port: 5900,
      username: "",
      protocol: "vnc",
      tags: [],
      os: "linux",
      vncConfig: { port: 5900 },
    };

    try {
      await act(async () => {
        renderer = create(
          <I18nProvider locale="en">
            <TooltipProvider>
              <HostDetailsPanel
                initialData={vncHost}
                availableKeys={[]}
                identities={[]}
                groups={[]}
                terminalThemeId="default"
                terminalFontSize={14}
                layout="inline"
                onSave={(value) => saved.push(value)}
                onCancel={() => {}}
              />
            </TooltipProvider>
          </I18nProvider>,
        );
      });

      const getVncPortInput = () =>
        renderer!.root.findAllByType(Input).find((input) => input.props.placeholder === "5900 or :0")!;
      const clickSave = async () => {
        await act(async () => {
          const saveBtn = renderer!.root
            .findAllByType(Button)
            .find((btn) => btn.props["aria-label"] === "Save")!;
          await saveBtn.props.onClick();
        });
      };

      assert.equal(getVncPortInput().props.value, "5900");

      // Deleting last two digits of 5900 must keep "59", not auto-fill "5959"
      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "59" } });
      });
      assert.equal(getVncPortInput().props.value, "59");

      // Continuing to type 5990 works cleanly
      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "599" } });
      });
      assert.equal(getVncPortInput().props.value, "599");
      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "5990" } });
      });
      assert.equal(getVncPortInput().props.value, "5990");

      // Fully clearing stays "" even after blur, and saving applies default 5900
      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "" } });
      });
      assert.equal(getVncPortInput().props.value, "");
      await act(async () => {
        getVncPortInput().props.onBlur();
      });
      assert.equal(getVncPortInput().props.value, "");
      await clickSave();
      assert.equal(saved.length, 1);
      assert.equal(saved[0].port, 5900);

      // Typing ":2" keeps ":2" while editing and stores 5902 without requiring blur
      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: ":2" } });
      });
      assert.equal(getVncPortInput().props.value, ":2");
      await clickSave();
      assert.equal(saved.length, 2);
      assert.equal(saved[1].port, 5902);

      // Blurring ":2" normalizes draft to "5902"
      await act(async () => {
        getVncPortInput().props.onBlur();
      });
      assert.equal(getVncPortInput().props.value, "5902");
    } finally {
      if (renderer) await act(async () => { renderer!.unmount(); });
    }
  });
});

test("companion VNC and companion RDP port inputs can be cleared and VNC does not rewrite 59 to 5959", async () => {
  await withDomEnv(async () => {
    let renderer: ReactTestRenderer | undefined;
    const saved: Host[] = [];
    const sshHostWithCompanions: Host = {
      id: "ssh-with-desktops",
      label: "Workstation",
      hostname: "ws.example.com",
      port: 22,
      username: "admin",
      password: "secret",
      authMethod: "password",
      protocol: "ssh",
      tags: [],
      os: "linux",
      vncConfig: { enabled: true, port: 5900, defaultConnect: true },
      rdpConfig: { enabled: true, port: 3389 },
    };

    try {
      await act(async () => {
        renderer = create(
          <I18nProvider locale="en">
            <TooltipProvider>
              <HostDetailsPanel
                initialData={sshHostWithCompanions}
                availableKeys={[]}
                identities={[]}
                groups={[]}
                terminalThemeId="default"
                terminalFontSize={14}
                layout="inline"
                onSave={(value) => saved.push(value)}
                onCancel={() => {}}
              />
            </TooltipProvider>
          </I18nProvider>,
        );
      });

      const getVncPortInput = () =>
        renderer!.root.findAllByType(Input).find((input) => input.props.placeholder === "5900 or :0")!;

      assert.equal(getVncPortInput().props.value, "5900");

      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "59" } });
      });
      assert.equal(getVncPortInput().props.value, "59");

      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "" } });
      });
      assert.equal(getVncPortInput().props.value, "");
      await act(async () => {
        getVncPortInput().props.onBlur();
      });
      assert.equal(getVncPortInput().props.value, "");

      // Switch to companion RDP tab and clear the RDP port
      const rdpTab = renderer!.root.findAll(
        (node) => node.type === "button" && node.props["data-primary-protocol"] === "rdp",
      )[0];
      await act(async () => {
        rdpTab.props.onClick();
      });

      const getRdpPortInput = () =>
        renderer!.root.findAllByType(Input).find((input) => input.props.placeholder === "3389")!;

      assert.equal(getRdpPortInput().props.value, 3389);
      await act(async () => {
        getRdpPortInput().props.onChange({ target: { value: "" } });
      });
      assert.equal(getRdpPortInput().props.value, "");

      await act(async () => {
        const saveBtn = renderer!.root
          .findAllByType(Button)
          .find((btn) => btn.props["aria-label"] === "Save")!;
        await saveBtn.props.onClick();
      });

      assert.equal(saved.length, 1);
      assert.equal(saved[0].vncConfig?.port, undefined);
      assert.equal(saved[0].rdpConfig?.port, undefined);
    } finally {
      if (renderer) await act(async () => { renderer!.unmount(); });
    }
  });
});

test("group VNC port preserves 59 prefix, empty clear, and :2 display conversion", async () => {
  await withDomEnv(async () => {
    let renderer: ReactTestRenderer | undefined;
    let savedConfig: GroupConfig | undefined;

    try {
      await act(async () => {
        renderer = create(
          <I18nProvider locale="en">
            <TooltipProvider>
              <GroupDetailsPanel
                groupPath="Desktops"
                config={{ path: "Desktops", vncConfig: { enabled: true, port: 5900 } }}
                availableKeys={[]}
                identities={[]}
                allHosts={[]}
                groups={["Desktops"]}
                terminalThemeId="default"
                terminalFontSize={14}
                layout="inline"
                onSave={(value) => {
                  savedConfig = value;
                }}
                onCancel={() => {}}
              />
            </TooltipProvider>
          </I18nProvider>,
        );
      });

      const getVncPortInput = () =>
        renderer!.root.findAllByType(Input).find((input) => input.props.placeholder === "5900 or :0")!;

      assert.equal(getVncPortInput().props.value, "5900");

      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "59" } });
      });
      assert.equal(getVncPortInput().props.value, "59");

      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: "" } });
      });
      assert.equal(getVncPortInput().props.value, "");

      await act(async () => {
        getVncPortInput().props.onChange({ target: { value: ":2" } });
      });
      assert.equal(getVncPortInput().props.value, ":2");

      const footerSaveBtn = renderer!.root.findByType(AsidePanelFooter).findByType(Button);
      await act(async () => {
        footerSaveBtn.props.onClick();
      });

      assert.ok(savedConfig);
      assert.equal(savedConfig.vncConfig?.port, 5902);
    } finally {
      if (renderer) await act(async () => { renderer!.unmount(); });
    }
  });
});

test("host Telnet port input can be cleared for standalone and companion Telnet and shows group default placeholder", async () => {
  await withDomEnv(async () => {
    let renderer: ReactTestRenderer | undefined;
    const saved: Host[] = [];
    const standaloneTelnetHost: Host = {
      id: "telnet-standalone",
      label: "Switch",
      hostname: "sw.example.com",
      port: 23,
      telnetPort: 23,
      telnetEnabled: true,
      username: "",
      protocol: "telnet",
      tags: [],
      os: "linux",
    };

    try {
      await act(async () => {
        renderer = create(
          <I18nProvider locale="en">
            <TooltipProvider>
              <HostDetailsPanel
                initialData={standaloneTelnetHost}
                availableKeys={[]}
                identities={[]}
                groups={[]}
                terminalThemeId="default"
                terminalFontSize={14}
                layout="inline"
                onSave={(value) => saved.push(value)}
                onCancel={() => {}}
              />
            </TooltipProvider>
          </I18nProvider>,
        );
      });

      const getTelnetPortInput = () =>
        renderer!.root.findAllByType(Input).find((input) => input.props.placeholder === "23")!;

      assert.equal(getTelnetPortInput().props.value, 23);

      await act(async () => {
        getTelnetPortInput().props.onChange({ target: { value: "" } });
      });
      assert.equal(getTelnetPortInput().props.value, "");

      // Saving empty standalone Telnet still uses default 23
      await act(async () => {
        const saveBtn = renderer!.root
          .findAllByType(Button)
          .find((btn) => btn.props["aria-label"] === "Save")!;
        await saveBtn.props.onClick();
      });
      assert.equal(saved.length, 1);
      assert.equal(saved[0].port, 23);
    } finally {
      if (renderer) await act(async () => { renderer!.unmount(); });
    }

    // Companion Telnet on SSH host with group telnetPort default
    const companionTelnetHost: Host = {
      id: "ssh-plus-telnet",
      label: "Router",
      hostname: "rtr.example.com",
      port: 2222,
      telnetPort: 2300,
      telnetEnabled: true,
      username: "admin",
      password: "secret",
      authMethod: "password",
      protocol: "ssh",
      group: "Network",
      tags: [],
      os: "linux",
    };
    const savedCompanion: Host[] = [];

    try {
      await act(async () => {
        renderer = create(
          <I18nProvider locale="en">
            <TooltipProvider>
              <HostDetailsPanel
                initialData={companionTelnetHost}
                availableKeys={[]}
                identities={[]}
                groups={["Network"]}
                groupConfigs={[{ path: "Network", telnetEnabled: true, telnetPort: 2323 }]}
                terminalThemeId="default"
                terminalFontSize={14}
                layout="inline"
                onSave={(value) => savedCompanion.push(value)}
                onCancel={() => {}}
              />
            </TooltipProvider>
          </I18nProvider>,
        );
      });

      const telnetTab = renderer!.root.findAll(
        (node) => node.type === "button" && node.props["data-primary-protocol"] === "telnet",
      )[0];
      await act(async () => {
        telnetTab.props.onClick();
      });

      const getTelnetPortInput = () =>
        renderer!.root.findAllByType(Input).find((input) => input.props.placeholder === "2323")!;

      assert.equal(getTelnetPortInput().props.value, 2300);

      await act(async () => {
        getTelnetPortInput().props.onChange({ target: { value: "" } });
      });
      assert.equal(getTelnetPortInput().props.value, "");

      await act(async () => {
        const saveBtn = renderer!.root
          .findAllByType(Button)
          .find((btn) => btn.props["aria-label"] === "Save")!;
        await saveBtn.props.onClick();
      });

      assert.equal(savedCompanion.length, 1);
      assert.equal(savedCompanion[0].port, 2222);
      assert.equal(savedCompanion[0].telnetPort, undefined);
    } finally {
      if (renderer) await act(async () => { renderer!.unmount(); });
    }
  });
});
