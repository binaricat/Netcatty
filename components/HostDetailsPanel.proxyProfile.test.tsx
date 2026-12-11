import test from "node:test";
import assert from "node:assert/strict";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { I18nProvider } from "../application/i18n/I18nProvider.tsx";
import type { Host, Identity, ProxyProfile } from "../types.ts";
import HostDetailsPanel, { parseOptionalPortInput } from "./HostDetailsPanel.tsx";
import { applyGroupDefaults } from "../domain/groupConfig.ts";
import { getActiveGlobalDefaultProxyProfileId, publishActiveGlobalDefaultProxyProfileId } from "../domain/globalDefaultProxy.ts";
import {
  mapProxySaveErrorKey,
  prepareProxyConfigForSave,
  prepareTelnetCredentialsForSave,
  resolveDetailsTelnetPort,
  resolvePrimaryProtocolSavePort,
  resolvePrimaryProtocolSwitchPort,
  validateProxyConfigForSave,
  nextFormAfterSelectProxyProfile,
  nextFormAfterClearHostChain,
  nextFormAfterRemoveHostFromChain,
  resolveDisplayProxyProfileId,
} from "./HostDetailsPanel.helpers.ts";
import { TooltipProvider } from "./ui/tooltip.tsx";

const hostWithMissingProxyProfile: Host = {
  id: "host-1",
  label: "DB",
  hostname: "db.example.com",
  username: "root",
  tags: [],
  os: "linux",
  port: 22,
  protocol: "ssh",
  authMethod: "password",
  proxyProfileId: "missing-proxy",
  createdAt: 1,
};

const renderHostDetails = (
  initialData: Host = hostWithMissingProxyProfile,
  options: { identities?: Identity[]; proxyProfiles?: ProxyProfile[] } = {},
) =>
  renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      { locale: "en" },
      React.createElement(
        TooltipProvider,
        null,
        React.createElement(HostDetailsPanel, {
          initialData,
          availableKeys: [],
          identities: options.identities ?? [],
          proxyProfiles: options.proxyProfiles ?? [],
          groups: [],
          managedSources: [],
          allTags: [],
          allHosts: [],
          terminalThemeId: "default",
          terminalFontSize: 14,
          onSave: () => {},
          onCancel: () => {},
        }),
      ),
    ),
  );

const findInputByValue = (markup: string, value: string) => {
  const match = markup.match(new RegExp(`<input(?=[^>]*value="${value}")[^>]*>`));
  assert.ok(match, `expected input with value ${value}`);
  return match[0];
};

const classTokens = (markup: string) => {
  const classMatch = markup.match(/class="([^"]*)"/);
  assert.ok(classMatch, "expected class attribute");
  return new Set(classMatch[1].split(/\s+/).filter(Boolean));
};

test("HostDetailsPanel shows a missing saved proxy without undefined fields", () => {
  const markup = renderHostDetails();

  assert.match(markup, /Missing saved proxy/);
  assert.doesNotMatch(markup, /undefined:undefined/);
});

test("HostDetailsPanel labels command proxy summaries consistently", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    proxyProfileId: undefined,
    proxyConfig: {
      type: "command",
      host: "",
      port: 0,
      command: "cloudflared access ssh --hostname %h --token secret",
    },
  });

  assert.match(markup, /ProxyCommand/);
  assert.doesNotMatch(markup, /COMMAND/);
  assert.doesNotMatch(markup, /cloudflared access ssh/);
  assert.doesNotMatch(markup, /--token secret/);
});

test("HostDetailsPanel displays the inherited global default proxy without a group proxy", () => {
  const previous = getActiveGlobalDefaultProxyProfileId();
  try {
    publishActiveGlobalDefaultProxyProfileId("global-proxy");
    const markup = renderHostDetails({ ...hostWithMissingProxyProfile, proxyProfileId: undefined }, {
      proxyProfiles: [{
        id: "global-proxy",
        label: "Global Office Proxy",
        config: { type: "http", host: "global-proxy.example.com", port: 8080 },
        createdAt: 1,
      }],
    });

    assert.match(markup, /Global Office Proxy/);
    assert.match(markup, /Inherited from group/);
    assert.doesNotMatch(markup, /Configure proxy/);

    const direct = renderHostDetails({ ...hostWithMissingProxyProfile, proxyProfileId: undefined, directProxy: true });
    assert.match(direct, /Direct \(no proxy\)/);
    assert.doesNotMatch(direct, /Global Office Proxy|Inherited from group/);
  } finally {
    publishActiveGlobalDefaultProxyProfileId(previous);
  }
});

test("HostDetailsPanel keeps explicitly cleared telnet credentials empty", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    protocol: "telnet",
    telnetEnabled: true,
    telnetPort: 23,
    username: "root",
    password: "ssh-password",
    telnetUsername: "",
    telnetPassword: "",
    proxyProfileId: undefined,
  });

  assert.match(markup, /placeholder="Telnet Username"[^>]*value=""/);
  assert.match(markup, /placeholder="Telnet Password"[^>]*value=""/);
  assert.doesNotMatch(markup, /placeholder="Telnet Username"[^>]*value="root"/);
  assert.doesNotMatch(markup, /placeholder="Telnet Password"[^>]*value="ssh-password"/);
});

test("HostDetailsPanel shows a selected telnet identity instead of manual telnet fields", () => {
  const markup = renderHostDetails(
    {
      ...hostWithMissingProxyProfile,
      protocol: "telnet",
      telnetEnabled: true,
      identityId: "ssh-identity",
      telnetIdentityId: "telnet-identity",
      telnetUsername: undefined,
      telnetPassword: undefined,
      proxyProfileId: undefined,
    },
    {
      identities: [{
        id: "ssh-identity",
        label: "SSH login",
        username: "ssh-user",
        authMethod: "password",
        password: "ssh-password",
        created: 1,
      }, {
        id: "telnet-identity",
        label: "Telnet login",
        username: "telnet-user",
        authMethod: "password",
        password: "telnet-password",
        created: 2,
      }],
    },
  );

  assert.match(markup, /telnet-user - Telnet login/);
  assert.doesNotMatch(markup, /placeholder="Telnet Username"/);
  assert.doesNotMatch(markup, /placeholder="Telnet Password"/);
});

test("prepareTelnetCredentialsForSave preserves selected telnet identity and clears manual telnet fields", () => {
  const saved = prepareTelnetCredentialsForSave({
    ...hostWithMissingProxyProfile,
    protocol: "telnet",
    telnetEnabled: true,
    identityId: "ssh-identity",
    telnetIdentityId: "telnet-identity",
    telnetUsername: "stale-telnet-user",
    telnetPassword: "stale-telnet-password",
    proxyProfileId: undefined,
  });

  assert.equal(saved.identityId, "ssh-identity");
  assert.equal(saved.telnetIdentityId, "telnet-identity");
  assert.equal(saved.telnetUsername, undefined);
  assert.equal(saved.telnetPassword, undefined);
});

test("HostDetailsPanel disables save when hostname is whitespace only", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    hostname: "   ",
    proxyProfileId: undefined,
  });

  assert.match(markup, /<button[^>]*disabled=""[^>]*aria-label="Save"/);
  assert.match(markup, />Save<\/button>/);
  assert.match(markup, /<button[^>]*disabled=""[^>]*>Save<\/button>/);
});

test("HostDetailsPanel gives the telnet port field the same roomy layout as SSH", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    protocol: "telnet",
    telnetEnabled: true,
    telnetPort: 2325,
    proxyProfileId: undefined,
  });

  const telnetMarkup = markup.slice(markup.indexOf("Telnet on"));
  const wrapperMatch = telnetMarkup.match(/<div class="([^"]*w-1\/2[^"]*)"/);
  assert.ok(wrapperMatch, "expected telnet port wrapper");
  const wrapperClasses = new Set(wrapperMatch[1].split(/\s+/).filter(Boolean));
  assert.ok(wrapperClasses.has("ml-auto"));
  assert.ok(wrapperClasses.has("w-1/2"));
  assert.ok(wrapperClasses.has("min-w-0"));
  assert.ok(wrapperClasses.has("justify-end"));
  const telnetPortInput = findInputByValue(markup, "2325");
  const inputClasses = classTokens(telnetPortInput);
  assert.ok(inputClasses.has("flex-1"));
  assert.ok(inputClasses.has("min-w-0"));
  assert.ok(inputClasses.has("text-center"));
  assert.equal(inputClasses.has("w-16"), false);
});

test("HostDetailsPanel displays inherited telnet port before falling back to 23", () => {
  const markup = renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      { locale: "en" },
      React.createElement(
        TooltipProvider,
        null,
        React.createElement(HostDetailsPanel, {
          initialData: {
            ...hostWithMissingProxyProfile,
            protocol: "telnet",
            telnetEnabled: true,
            telnetPort: undefined,
            port: undefined,
            group: "network",
            proxyProfileId: undefined,
          },
          availableKeys: [],
          identities: [],
          proxyProfiles: [],
          groups: ["network"],
          managedSources: [],
          allTags: [],
          allHosts: [],
          terminalThemeId: "default",
          terminalFontSize: 14,
          groupConfigs: [{ path: "network", telnetPort: 2325 }],
          onSave: () => {},
          onCancel: () => {},
        }),
      ),
    ),
  );

  const match = markup.match(/<input(?=[^>]*type="number")(?=[^>]*placeholder="2325")[^>]*>/);
  assert.ok(match, "expected number input with inherited placeholder 2325");
  assert.match(match[0], /value=""/);
});

test("HostDetailsPanel uses group telnet port instead of ssh port for optional telnet", () => {
  const markup = renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      { locale: "en" },
      React.createElement(
        TooltipProvider,
        null,
        React.createElement(HostDetailsPanel, {
          initialData: {
            ...hostWithMissingProxyProfile,
            protocol: "ssh",
            telnetEnabled: true,
            telnetPort: undefined,
            port: 2222,
            group: "network",
            proxyProfileId: undefined,
          },
          availableKeys: [],
          identities: [],
          proxyProfiles: [],
          groups: ["network"],
          managedSources: [],
          allTags: [],
          allHosts: [],
          terminalThemeId: "default",
          terminalFontSize: 14,
          groupConfigs: [{ path: "network", telnetPort: 2325 }],
          onSave: () => {},
          onCancel: () => {},
        }),
      ),
    ),
  );

  const telnetTabMarkup = markup.match(/data-primary-protocol="telnet"[\s\S]*?<\/button>/);
  assert.ok(telnetTabMarkup);
  // Multi-protocol SSH + Telnet host shows enabled dot on the unified Telnet tab
  assert.match(telnetTabMarkup[0], /rounded-full/);
  // No duplicate bottom Additional Protocols section
  assert.doesNotMatch(markup, /Additional Protocols/);
  // Resolved telnet port still prefers group telnetPort (2325) over host SSH port (2222)
  assert.equal(
    resolveDetailsTelnetPort(
      {
        ...hostWithMissingProxyProfile,
        protocol: "ssh",
        telnetEnabled: true,
        telnetPort: undefined,
        port: 2222,
        group: "network",
      },
      { telnetPort: 2325 },
    ),
    2325,
  );
});

test("HostDetailsPanel displays inherited telnet credentials", () => {
  const markup = renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      { locale: "en" },
      React.createElement(
        TooltipProvider,
        null,
        React.createElement(HostDetailsPanel, {
          initialData: {
            ...hostWithMissingProxyProfile,
            protocol: "telnet",
            telnetEnabled: true,
            telnetUsername: undefined,
            telnetPassword: undefined,
            username: "ssh-user",
            password: "ssh-password",
            group: "network",
            proxyProfileId: undefined,
          },
          availableKeys: [],
          identities: [],
          proxyProfiles: [],
          groups: ["network"],
          managedSources: [],
          allTags: [],
          allHosts: [],
          terminalThemeId: "default",
          terminalFontSize: 14,
          groupConfigs: [{
            path: "network",
            telnetUsername: "group-telnet-user",
            telnetPassword: "group-telnet-password",
          }],
          onSave: () => {},
          onCancel: () => {},
        }),
      ),
    ),
  );

  assert.match(markup, /placeholder="Telnet Username"[^>]*value="group-telnet-user"/);
  assert.match(markup, /placeholder="Telnet Password"[^>]*value="group-telnet-password"/);
  assert.doesNotMatch(markup, /placeholder="Telnet Username"[^>]*value="ssh-user"/);
  assert.doesNotMatch(markup, /placeholder="Telnet Password"[^>]*value="ssh-password"/);
});

test("parseOptionalPortInput clears empty port values", () => {
  assert.equal(parseOptionalPortInput(""), undefined);
  assert.equal(parseOptionalPortInput("2325"), 2325);
});

test("validateProxyConfigForSave rejects missing proxy identities", () => {
  assert.equal(
    validateProxyConfigForSave({
      proxyConfig: {
        type: "http",
        host: "proxy.example.com",
        port: 3128,
        identityId: "missing-identity",
      },
      identities: [],
    }),
    "missingIdentity",
  );
});

test("validateProxyConfigForSave rejects missing identities inside saved proxy profiles", () => {
  assert.equal(
    validateProxyConfigForSave({
      proxyProfileId: "profile-1",
      proxyProfiles: [{
        id: "profile-1",
        label: "Office Proxy",
        config: {
          type: "http",
          host: "proxy.example.com",
          port: 3128,
          identityId: "missing-identity",
        },
        createdAt: 1,
      }],
      identities: [],
    }),
    "missingIdentity",
  );
});

test("validateProxyConfigForSave rejects incomplete proxy identities", () => {
  assert.equal(
    validateProxyConfigForSave({
      proxyConfig: {
        type: "http",
        host: "proxy.example.com",
        port: 3128,
        identityId: "identity-1",
      },
      identities: [{
        id: "identity-1",
        label: "Proxy login",
        username: "proxy-user",
        authMethod: "password",
        created: 1,
      }],
    }),
    "incompleteIdentity",
  );
});

test("validateProxyConfigForSave rejects unreadable proxy identity passwords", () => {
  assert.equal(
    validateProxyConfigForSave({
      proxyConfig: {
        type: "http",
        host: "proxy.example.com",
        port: 3128,
        identityId: "identity-1",
      },
      identities: [{
        id: "identity-1",
        label: "Proxy login",
        username: "proxy-user",
        authMethod: "password",
        password: "enc:v1:djEwdGVzdAAAAAAAAAAAAAAAAA==",
        created: 1,
      }],
    }),
    "unreadableIdentity",
  );
});

test("prepareProxyConfigForSave returns a normalized proxy config for save handlers", () => {
  assert.deepEqual(
    prepareProxyConfigForSave({
      proxyConfig: {
        type: "http",
        host: " proxy.example.com ",
        port: "3128" as never,
        command: "cloudflared access ssh --hostname %h --token secret",
        username: " proxy-user ",
        password: "proxy-secret",
      },
      identities: [],
    }),
    {
      normalizedProxyConfig: {
        type: "http",
        host: "proxy.example.com",
        port: 3128,
        username: "proxy-user",
        password: "proxy-secret",
      },
    },
  );
});

test("prepareProxyConfigForSave returns identity errors before save handlers build output", () => {
  assert.deepEqual(
    prepareProxyConfigForSave({
      proxyProfileId: "profile-1",
      proxyProfiles: [{
        id: "profile-1",
        label: "Office Proxy",
        config: {
          type: "http",
          host: "proxy.example.com",
          port: 3128,
          identityId: "identity-1",
        },
        createdAt: 1,
      }],
      identities: [{
        id: "identity-1",
        label: "Proxy login",
        username: "",
        authMethod: "password",
        password: "enc:v1:djEwdGVzdAAAAAAAAAAAAAAAAA==",
        created: 1,
      }],
    }),
    { error: "incompleteIdentity" },
  );
});

test("resolvePrimaryProtocolSwitchPort only migrates opposite protocol defaults", () => {
  assert.equal(resolvePrimaryProtocolSwitchPort(22, "telnet", false, false), 23);
  assert.equal(resolvePrimaryProtocolSwitchPort(23, "ssh", false, false), 22);
  assert.equal(resolvePrimaryProtocolSwitchPort(2222, "telnet", false, false), 2222);
  assert.equal(resolvePrimaryProtocolSwitchPort(2323, "ssh", false, false), 2323);
  assert.equal(resolvePrimaryProtocolSwitchPort(undefined, "telnet", false, false), 23);
  assert.equal(resolvePrimaryProtocolSwitchPort(undefined, "ssh", false, false), 22);
  assert.equal(resolvePrimaryProtocolSwitchPort(22, "telnet", false, true), 22);
  assert.equal(resolvePrimaryProtocolSwitchPort(22, "telnet", true, false), 22);
});

test("resolvePrimaryProtocolSavePort falls back to telnet default for primary telnet", () => {
  assert.equal(resolvePrimaryProtocolSavePort("telnet", undefined, false, false), 23);
  assert.equal(resolvePrimaryProtocolSavePort("telnet", 2323, false, false), 2323);
  assert.equal(resolvePrimaryProtocolSavePort("ssh", undefined, false, false), 22);
  assert.equal(resolvePrimaryProtocolSavePort("ssh", undefined, true, false), undefined);
  assert.equal(resolvePrimaryProtocolSavePort("telnet", undefined, false, true), undefined);
  assert.equal(resolvePrimaryProtocolSavePort("telnet", undefined, true, false), undefined);
});

test("HostDetailsPanel does not offer to disable telnet when telnet is the primary protocol", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    protocol: "telnet",
    telnetEnabled: true,
    telnetPort: 23,
    proxyProfileId: undefined,
  });
  const telnetHeader = markup.match(/Telnet on[\s\S]*?Telnet Username/);

  assert.ok(telnetHeader);
  assert.doesNotMatch(telnetHeader[0], /hover:text-destructive/);
  assert.doesNotMatch(markup, /Additional Protocols/);
});

test("HostDetailsPanel shows color and icon controls in the connection settings", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    proxyProfileId: undefined,
    distroMode: "manual",
    manualDistro: "linux",
    iconColorMode: "manual",
    iconColor: "blue",
  });

  assert.match(markup, /Color &amp; Icon/);
  assert.match(markup, /Manual icon/);
  assert.match(markup, /Generic Linux/);
  assert.match(markup, /Icon color/);
  assert.match(markup, /Blue/);
  assert.match(markup, /IP or Hostname/);
});

test("HostDetailsPanel keeps empty notes collapsed below connection settings", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    proxyProfileId: undefined,
    notes: "",
  });

  assert.match(markup, /aria-label="Show notes editor"/);
  assert.doesNotMatch(markup, /placeholder="Hardware, project, customer, region, role\.\.\."/);
  assert.ok(
    markup.indexOf("IP or Hostname") < markup.indexOf("Notes"),
    "expected notes to render after connection settings",
  );
});

test("HostDetailsPanel expands notes when the host already has notes", () => {
  const markup = renderHostDetails({
    ...hostWithMissingProxyProfile,
    proxyProfileId: undefined,
    notes: "Runs nightly backups",
  });

  assert.match(markup, /aria-label="Hide notes editor"/);
  assert.match(markup, /Runs nightly backups/);
  assert.match(markup, /placeholder="Hardware, project, customer, region, role\.\.\."/);
  assert.ok(
    markup.indexOf("IP or Hostname") < markup.indexOf("Notes"),
    "expected notes to render after connection settings",
  );
});

const networkSshHost: Host = {
  ...hostWithMissingProxyProfile,
  proxyProfileId: undefined,
  group: "network",
};

const jumpHost: Host = {
  id: "jump-1",
  label: "Bastion",
  hostname: "bastion.example.com",
  username: "root",
  tags: [],
  os: "linux",
  port: 22,
  protocol: "ssh",
  authMethod: "password",
  createdAt: 1,
};

const hostOwnedJump: Host = {
  ...jumpHost,
  id: "jump-host",
  label: "Edge",
  hostname: "edge.example.com",
};

const renderHostDetailsWithGroup = (
  initialData: Host,
  groupConfig: Record<string, unknown>,
  extraHosts: Host[] = [],
) =>
  renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      { locale: "en" },
      React.createElement(
        TooltipProvider,
        null,
        React.createElement(HostDetailsPanel, {
          initialData,
          availableKeys: [],
          identities: [],
          proxyProfiles: [],
          groups: ["network"],
          managedSources: [],
          allTags: [],
          allHosts: extraHosts,
          terminalThemeId: "default",
          terminalFontSize: 14,
          groupConfigs: [{ path: "network", ...groupConfig }],
          onSave: () => {},
          onCancel: () => {},
        }),
      ),
    ),
  );

test("HostDetailsPanel displays inherited group HTTP proxy", () => {
  const markup = renderHostDetailsWithGroup(networkSshHost, {
    proxyConfig: { type: "http", host: "group-proxy.example.com", port: 8080 },
  });

  assert.match(markup, /group-proxy\.example\.com/);
  assert.match(markup, /Inherited from group/);
});

test("HostDetailsPanel host proxy override wins over the group proxy", () => {
  const markup = renderHostDetailsWithGroup({
    ...networkSshHost,
    proxyConfig: { type: "http", host: "host-proxy.example.com", port: 9090 },
  }, {
    proxyConfig: { type: "http", host: "group-proxy.example.com", port: 8080 },
  });

  assert.match(markup, /host-proxy\.example\.com/);
  assert.doesNotMatch(markup, /group-proxy\.example\.com/);
  assert.doesNotMatch(markup, /Inherited from group/);
});

test("HostDetailsPanel direct proxy hides inherited group proxy", () => {
  const markup = renderHostDetailsWithGroup({
    ...networkSshHost,
    directProxy: true,
  }, {
    proxyConfig: { type: "http", host: "group-proxy.example.com", port: 8080 },
  });

  assert.match(markup, /Direct \(no proxy\)/);
  assert.doesNotMatch(markup, /group-proxy\.example\.com/);
  assert.doesNotMatch(markup, /Inherited from group/);
});

test("HostDetailsPanel displays inherited group directProxy and hides global default proxy", () => {
  const previous = getActiveGlobalDefaultProxyProfileId();
  try {
    publishActiveGlobalDefaultProxyProfileId("global-proxy");
    const markup = renderHostDetailsWithGroup(networkSshHost, {
      directProxy: true,
    });

    assert.match(markup, /Direct \(no proxy\)/);
    assert.match(markup, /Inherited from group/);
    assert.doesNotMatch(markup, /Configure proxy/);

    const overridden = renderHostDetailsWithGroup({
      ...networkSshHost,
      proxyConfig: { type: "http", host: "host-proxy.example.com", port: 9090 },
    }, {
      directProxy: true,
    });

    assert.match(overridden, /host-proxy\.example\.com/);
    assert.doesNotMatch(overridden, /Direct \(no proxy\)/);
    assert.doesNotMatch(overridden, /Inherited from group/);
  } finally {
    publishActiveGlobalDefaultProxyProfileId(previous);
  }
});

test("HostDetailsPanel displays inherited group jump hosts", () => {
  const markup = renderHostDetailsWithGroup(networkSshHost, {
    hostChain: { hostIds: ["jump-1"] },
  }, [jumpHost]);

  assert.match(markup, /bastion\.example\.com/);
  assert.match(markup, /Inherited from group/);
});

test("HostDetailsPanel host jump-host override wins over the group chain", () => {
  const markup = renderHostDetailsWithGroup({
    ...networkSshHost,
    hostChain: { hostIds: ["jump-host"] },
  }, {
    hostChain: { hostIds: ["jump-1"] },
  }, [jumpHost, hostOwnedJump]);

  assert.match(markup, /edge\.example\.com/);
  assert.doesNotMatch(markup, /bastion\.example\.com/);
  assert.doesNotMatch(markup, /Inherited from group/);
});


test("selecting Custom while inheriting a saved proxy keeps a custom draft instead of the profile", () => {
  const group = { proxyProfileId: "office-proxy" };
  const next = nextFormAfterSelectProxyProfile(networkSshHost, undefined, group);

  assert.equal(next.proxyProfileId, undefined);
  assert.equal(next.directProxy, undefined);
  assert.deepEqual(next.proxyConfig, { type: "http", host: "", port: 8080 });
  assert.equal(resolveDisplayProxyProfileId(next, "office-proxy"), undefined);
  assert.equal(applyGroupDefaults(next, group).proxyProfileId, undefined);
});

test("removing the last hop of a multi-hop inherited chain keeps an empty override", () => {
  const group = { hostChain: { hostIds: ["jump-1", "jump-host"] } };
  const afterFirst = nextFormAfterRemoveHostFromChain(networkSshHost, 0, group);
  assert.deepEqual(afterFirst.hostChain, { hostIds: ["jump-host"] });

  const afterLast = nextFormAfterRemoveHostFromChain(afterFirst, 0, group);
  assert.deepEqual(afterLast.hostChain, { hostIds: [] });
  assert.deepEqual(applyGroupDefaults(afterLast, group).hostChain, { hostIds: [] });
});

test("clearing an inherited-only chain keeps an empty override instead of restoring group hops", () => {
  const group = { hostChain: { hostIds: ["jump-1", "jump-host"] } };
  const cleared = nextFormAfterClearHostChain(networkSshHost, group);
  assert.deepEqual(cleared.hostChain, { hostIds: [] });
  assert.deepEqual(applyGroupDefaults(cleared, group).hostChain, { hostIds: [] });
});

test("clearing an empty host-chain override restores group hops on the second clear", () => {
  const group = { hostChain: { hostIds: ["jump-1", "jump-host"] } };
  for (const hostChain of [undefined, { hostIds: ["jump-host"] }]) {
    const cleared = nextFormAfterClearHostChain({ ...networkSshHost, hostChain }, group);
    assert.deepEqual(cleared.hostChain, { hostIds: [] });

    const restored = nextFormAfterClearHostChain(cleared, group);
    assert.equal(restored.hostChain, undefined);
    assert.equal(Object.hasOwn(restored, "hostChain"), false);
    assert.deepEqual(applyGroupDefaults(restored, group).hostChain, group.hostChain);
  }
});

test("HostDetailsPanel custom proxy draft hides the inherited saved proxy", () => {
  const markup = renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      { locale: "en" },
      React.createElement(
        TooltipProvider,
        null,
        React.createElement(HostDetailsPanel, {
          initialData: {
            ...networkSshHost,
            proxyConfig: { type: "http", host: "", port: 8080 },
          },
          availableKeys: [],
          identities: [],
          proxyProfiles: [{
            id: "office-proxy",
            label: "Office Proxy",
            config: { type: "http", host: "office-proxy.example.com", port: 8080 },
            createdAt: 1,
          }],
          groups: ["network"],
          managedSources: [],
          allTags: [],
          allHosts: [],
          terminalThemeId: "default",
          terminalFontSize: 14,
          groupConfigs: [{ path: "network", proxyProfileId: "office-proxy" }],
          onSave: () => {},
          onCancel: () => {},
        }),
      ),
    ),
  );

  assert.doesNotMatch(markup, /Office Proxy/);
  assert.doesNotMatch(markup, /office-proxy\.example\.com/);
  assert.doesNotMatch(markup, /Inherited from group/);
});

test("HostDetailsPanel empty jump-host override hides the inherited group chain", () => {
  const markup = renderHostDetailsWithGroup({
    ...networkSshHost,
    hostChain: { hostIds: [] },
  }, {
    hostChain: { hostIds: ["jump-1", "jump-host"] },
  }, [jumpHost, hostOwnedJump]);

  assert.doesNotMatch(markup, /bastion\.example\.com/);
  assert.doesNotMatch(markup, /edge\.example\.com/);
  assert.doesNotMatch(markup, /Inherited from group/);
  assert.match(markup, /aria-label="Use group"/);
});

test("mapProxySaveErrorKey maps every proxy save validation error to its i18n key", () => {
  assert.equal(mapProxySaveErrorKey("required"), "hostDetails.proxyPanel.error.required");
  assert.equal(mapProxySaveErrorKey("port"), "proxyProfiles.error.port");
  assert.equal(mapProxySaveErrorKey("missingSaved"), "hostDetails.proxyPanel.missingSaved");
  assert.equal(mapProxySaveErrorKey("missingIdentity"), "hostDetails.proxyPanel.missingIdentity");
  assert.equal(mapProxySaveErrorKey("incompleteIdentity"), "hostDetails.proxyPanel.incompleteIdentity");
  assert.equal(mapProxySaveErrorKey("unreadableIdentity"), "hostDetails.proxyPanel.unreadableIdentity");
});
