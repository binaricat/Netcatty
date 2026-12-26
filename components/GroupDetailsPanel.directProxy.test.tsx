import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { act, create, type ReactTestRenderer } from "react-test-renderer";

import { I18nProvider } from "../application/i18n/I18nProvider.tsx";
import type { GroupConfig } from "../types.ts";
import GroupDetailsPanel from "./GroupDetailsPanel.tsx";
import { ProxyPanel } from "./host-details/ProxyPanel.tsx";
import { AsidePanel } from "./ui/aside-panel.tsx";
import { Badge } from "./ui/badge.tsx";
import { TooltipProvider } from "./ui/tooltip.tsx";
import { installDomEnvironment } from "./test-support/renderReactDom.tsx";

async function mountGroupDetails(config: GroupConfig | undefined) {
  const environment = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
  const previous = environment.IS_REACT_ACT_ENVIRONMENT;
  const dom = installDomEnvironment();
  const previousRaf = globalThis.requestAnimationFrame;
  const previousCancelRaf = globalThis.cancelAnimationFrame;
  globalThis.requestAnimationFrame = (callback) => setTimeout(() => callback(0), 0) as unknown as number;
  globalThis.cancelAnimationFrame = (id) => clearTimeout(id);
  environment.IS_REACT_ACT_ENVIRONMENT = true;
  let renderer: ReactTestRenderer | undefined;
  let saved: GroupConfig | undefined;

  await act(async () => {
    renderer = create(
      <I18nProvider locale="en">
        <TooltipProvider>
          <GroupDetailsPanel
            groupPath={config?.path ?? "corp/local"}
            config={config}
            availableKeys={[]}
            identities={[]}
            proxyProfiles={[]}
            allHosts={[]}
            groups={["corp", "corp/local"]}
            groupConfigs={[
              { path: "corp", proxyConfig: { type: "http", host: "corp-proxy.example.com", port: 8080 } },
              ...(config ? [config] : []),
            ]}
            terminalThemeId="default"
            terminalFontSize={14}
            onSave={(value) => { saved = value; }}
            onCancel={() => {}}
          />
        </TooltipProvider>
      </I18nProvider>,
    );
  });

  const cleanup = async () => {
    if (renderer) await act(async () => { renderer!.unmount(); });
    globalThis.requestAnimationFrame = previousRaf;
    globalThis.cancelAnimationFrame = previousCancelRaf;
    dom.cleanup();
    environment.IS_REACT_ACT_ENVIRONMENT = previous;
  };

  return {
    get root() {
      return renderer!.root;
    },
    getSaved: () => saved,
    cleanup,
  };
}

const findProxySummaryButton = (root: ReactTestRenderer["root"]) =>
  root.findAllByType("button").find((button) => {
    const badges = button.findAllByType(Badge);
    return badges.some((badge) =>
      badge.props.children === "HTTP" || badge.props.children === "Direct (no proxy)",
    );
  });

test("GroupDetailsPanel lets a child group choose Direct (no proxy) and persists directProxy", async () => {
  const harness = await mountGroupDetails({
    path: "corp/local",
    protocol: "ssh",
    proxyConfig: { type: "http", host: "old-proxy.example.com", port: 8080 },
  });
  try {
    const proxyButton = findProxySummaryButton(harness.root);
    assert.ok(proxyButton, "Proxy summary button should be rendered");

    await act(async () => {
      proxyButton.props.onClick();
    });

    const proxyPanel = harness.root.findByType(ProxyPanel);
    assert.equal(typeof proxyPanel.props.onSelectDirectProxy, "function");
    assert.equal(proxyPanel.props.directProxy, undefined);

    await act(async () => {
      proxyPanel.props.onSelectDirectProxy!();
    });

    const updatedPanel = harness.root.findByType(ProxyPanel);
    assert.equal(updatedPanel.props.directProxy, true);
    assert.equal(updatedPanel.props.proxyConfig, undefined);
    assert.equal(updatedPanel.props.selectedProxyProfileId, undefined);

    await act(async () => {
      updatedPanel.props.onBack();
    });

    const proxyButtonAfter = findProxySummaryButton(harness.root);
    assert.ok(proxyButtonAfter);
    const badge = proxyButtonAfter.findByType(Badge);
    assert.equal(badge.props.children, "Direct (no proxy)");

    await act(async () => {
      harness.root.findByType(AsidePanel).props.actions.props.onClick();
    });

    const saved = harness.getSaved();
    assert.ok(saved, "onSave should be called");
    assert.equal(saved.directProxy, true);
    assert.equal(saved.proxyConfig, undefined);
    assert.equal(saved.proxyProfileId, undefined);
  } finally {
    await harness.cleanup();
  }
});

test("GroupDetailsPanel clears directProxy when removed in ProxyPanel so parent proxy applies again", async () => {
  const harness = await mountGroupDetails({
    path: "corp/local",
    directProxy: true,
  });
  try {
    const proxyButton = findProxySummaryButton(harness.root);
    assert.ok(proxyButton, "SSH section and Proxy summary should open automatically for directProxy groups");
    assert.equal(proxyButton.findByType(Badge).props.children, "Direct (no proxy)");

    await act(async () => {
      proxyButton.props.onClick();
    });

    const proxyPanel = harness.root.findByType(ProxyPanel);
    assert.equal(proxyPanel.props.directProxy, true);

    await act(async () => {
      proxyPanel.props.onClearProxy();
    });

    assert.equal(harness.root.findByType(ProxyPanel).props.directProxy, undefined);

    await act(async () => {
      harness.root.findByType(ProxyPanel).props.onBack();
    });

    await act(async () => {
      harness.root.findByType(AsidePanel).props.actions.props.onClick();
    });

    const saved = harness.getSaved();
    assert.ok(saved, "onSave should be called");
    assert.equal(saved.directProxy, undefined);
    assert.equal(saved.proxyConfig, undefined);
    assert.equal(saved.proxyProfileId, undefined);
  } finally {
    await harness.cleanup();
  }
});

test("GroupDetailsPanel persists vpnProfileId and directVpn on save", async () => {
  const { VpnSelector } = await import("./host-details/VpnPanel");
  const harness = await mountGroupDetails({
    path: "corp/local",
    protocol: "ssh",
  });
  try {
    const vpnSelector = harness.root.findByType(VpnSelector);
    await act(async () => {
      vpnSelector.props.onChange({ vpnProfileId: "vpn-work-1", directVpn: false });
    });

    await act(async () => {
      harness.root.findByType(AsidePanel).props.actions.props.onClick();
    });

    const saved = harness.getSaved();
    assert.ok(saved, "onSave should be called");
    assert.equal(saved.vpnProfileId, "vpn-work-1");
    assert.equal(saved.directVpn, undefined);

    await act(async () => {
      harness.root.findByType(VpnSelector).props.onChange({ vpnProfileId: undefined, directVpn: true });
    });
    await act(async () => {
      harness.root.findByType(AsidePanel).props.actions.props.onClick();
    });

    const savedDirect = harness.getSaved();
    assert.ok(savedDirect, "onSave should be called for directVpn");
    assert.equal(savedDirect.directVpn, true);
    assert.equal(savedDirect.vpnProfileId, undefined);
  } finally {
    await harness.cleanup();
  }
});
