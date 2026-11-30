"use strict";

const assert = require("node:assert/strict");
const EventEmitter = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { MessageChannel } = require("node:worker_threads");
const test = require("node:test");

const { PluginDatabase } = require("./database.cjs");
const { OFFICIAL_SOURCE } = require("./sourceIdentity.cjs");
const { createDefaultPluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
const { assertStorageParams } = require("./runtimeSupervisor.cjs");
const { PluginRpcRouter } = require("./rpcRouter.cjs");
const { PluginHostVaultService } = require("./hostVaultService.cjs");
const { PluginHostVaultDataBridge } = require("./hostVaultDataBridge.cjs");
const { PluginHostSshExecTransport } = require("./hostSshExecTransport.cjs");
const { PluginHostCapabilitiesService } = require("./hostCapabilitiesService.cjs");
const { PluginViewBadgeService } = require("./viewBadgeService.cjs");
const { HostDrawnViewHost } = require("./hostDrawnViewHost.cjs");
const { PLUGIN_CRASH_QUARANTINE_THRESHOLD, PLUGIN_CRASH_WINDOW_MS } = require("./constants.cjs");

test("full host stack tolerates unstripped Vault metadata without crashing or quarantining Monitor views", async (t) => {
  const { startPluginRuntime } = await import("./runtime/runtimePeer.mjs");
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-monitor-flow-"));
  const database = new PluginDatabase(path.join(tempRoot, "plugins.sqlite"));
  const pluginId = "com.binaricat.netcatty-monitor";
  const viewId = `${pluginId}.workbench`;
  const manifest = {
    manifestVersion: 1,
    id: pluginId,
    name: "netcatty-monitor",
    version: "0.2.2",
    publisher: "binaricat",
    license: "GPL-3.0-or-later",
    engines: { netcatty: ">=0.0.0", api: ">=0.1.0-internal.1 <0.2.0" },
    features: {
      required: ["views.host-drawn", "views.vault-pages", "vault.host-actions", "vault.host-exec", "vault.host-probe"],
    },
    main: { browser: "browser.js" },
    activationEvents: [`onView:${viewId}`],
    permissions: {
      required: ["views"],
      optional: ["storage", "vault.metadata", "vault.hostExec"],
    },
    contributes: {
      views: [{ id: viewId, title: "Monitor", location: "vault-page", icon: { kind: "theme", name: "gauge" } }],
    },
  };
  database.installVersion({
    pluginId,
    version: "0.2.2",
    manifest,
    archiveSha256: "a".repeat(64),
    packageRelativePath: `${pluginId}/0.2.2/package`,
    source: OFFICIAL_SOURCE,
  }, { enable: true });
  const resolvedSourceOwner = database.privateOwner(pluginId);

  const sender = new EventEmitter();
  sender.sent = [];
  sender.isDestroyed = () => false;
  sender.send = (channel, payload) => {
    sender.sent.push({ channel, payload });
  };
  const ownerWindow = new EventEmitter();
  ownerWindow.webContents = sender;
  ownerWindow.isDestroyed = () => false;

  const vaultDataBridge = new PluginHostVaultDataBridge({
    getWindow: () => ownerWindow,
    isLocked: () => false,
  });
  vaultDataBridge.setReady(sender, true);

  const origSend = sender.send.bind(sender);
  sender.send = (channel, payload) => {
    origSend(channel, payload);
    if (channel === "netcatty:plugins:vault-data-request") {
      queueMicrotask(() => {
        if (payload.kind === "prepareConnection") {
          vaultDataBridge.respond(sender, {
            requestId: payload.requestId,
            actionToken: payload.actionToken,
            ok: true,
            data: { connectionOptions: { hostId: payload.payload.hostId, hostname: "10.0.2.15", username: "ubuntu" } },
          });
          return;
        }
        if (payload.kind === "prepareProbeTarget") {
          vaultDataBridge.respond(sender, {
            requestId: payload.requestId,
            actionToken: payload.actionToken,
            ok: true,
            data: { hostname: "10.0.2.30", rdpPort: 3389, defaultProtocol: "rdp", rdpSecurityMode: "auto" },
          });
          return;
        }
        vaultDataBridge.respond(sender, {
          requestId: payload.requestId,
          actionToken: payload.actionToken,
          ok: true,
          data: {},
        });
      });
    }
  };

  const fakePortForwardBridge = {
    async startPortForward(_event, opts, hooks) {
      const conn = new EventEmitter();
      conn._remoteVer = "SSH-2.0-OpenSSH_9.6";
      conn._sock = { destroyed: false, writableEnded: false };
      await hooks.bindChannels({ conn, tunnelState: { status: "active", tunnelId: opts.tunnelId }, chainConnections: [] });
      return { success: true };
    },
    async stopPortForward() {
      return { success: true };
    },
  };
  const sshExecTransport = new PluginHostSshExecTransport({
    portForwardingBridge: fakePortForwardBridge,
    execCommand: async () => ({
      stdout: "OSFAM:linux|CPURAW:100 50 2 0|CORES:2|HOST:ubuntu-01|OS:Ubuntu 24.04",
      stderr: "",
      exitCode: 0,
      truncated: false,
    }),
    measurePing: async () => 14,
    getSender: () => sender,
  });

  const bindingObj = Object.freeze({ pluginId, runtimeId: "rt-1" });
  const interactionService = {
    owner: { id: 1 },
    ownerGeneration: 1,
    database,
    permissionEngine: { onDidRevoke: () => ({ dispose() {} }) },
    admitRequest() {},
    async request(params, context) {
      const selectOut = await vaultService.respond(
        { phase: "request", params, context },
        {
          action: "submit",
          resources: [
            // Fresh Vault host: port, os, and notes omitted (matching PluginHostActionResources.metadata)
            {
              resourceId: "host-fresh-1",
              revision: "rev-1",
              label: "fresh-win11-target",
              hostname: "10.0.2.15",
              username: "ubuntu",
              protocol: "ssh",
              group: "",
              tags: [],
            },
            {
              resourceId: "host-rdp-1",
              revision: "rev-2",
              label: "win11-rdp-box",
              hostname: "10.0.2.30",
              username: "Administrator",
              protocol: "rdp",
              group: "Windows",
              tags: ["win11"],
            },
          ],
        },
      );
      return selectOut.result;
    },
  };

  const vaultService = new PluginHostVaultService({
    sourceBinding: { resolve: async () => bindingObj, releaseRuntime() {}, shutdown() {} },
    interactionService,
    vaultDataBridge,
    sshExecTransport,
    database,
  });
  const capabilitiesService = new PluginHostCapabilitiesService({
    hostVaultService: vaultService,
    vaultDataBridge,
    sshSftpTransport: null,
    database,
    probeRemoteDesktopFn: async ({ protocol, port }) => ({
      reachable: true,
      protocol,
      port: port ?? 3389,
      rttMs: 11,
      bannerVerified: true,
      bannerDetail: "NLA / CredSSP",
      checkedAt: Date.now(),
    }),
  });
  const badgeService = new PluginViewBadgeService();

  const viewMessageListeners = new Set();
  const rpcRegistry = createDefaultPluginHostRpcRegistry({ assertStorageParams, database });
  vaultService.registerRpcCapabilities(rpcRegistry);
  capabilitiesService.registerRpcCapabilities(rpcRegistry);
  badgeService.registerRpcCapabilities(rpcRegistry);
  rpcRegistry.registerNotification("views.postMessage", async (params, context) => {
    for (const listener of viewMessageListeners) {
      listener({ pluginId: context.pluginId, viewId: params.viewId, message: params.message });
    }
  }, { metadata: { capability: "views", mutating: false, permission: "views" } });

  const routes = rpcRegistry.createRoutes({
    pluginId,
    pluginVersion: "0.2.2",
    runtimeId: "rt-1",
    runtimeKind: "browser",
    securityPrincipal: resolvedSourceOwner,
    sourceOwner: resolvedSourceOwner,
    manifest,
    logger: { write() {} },
  });

  const { port1, port2 } = new MessageChannel();
  const protocolErrors = [];
  let peer;
  const hostRouter = new PluginRpcRouter({
    pluginId,
    send: (message, transfer) => port1.postMessage(message, transfer),
    onProtocolError: (error) => {
      protocolErrors.push(error);
      database.recordCrash(pluginId, "0.2.2", PLUGIN_CRASH_WINDOW_MS, PLUGIN_CRASH_QUARANTINE_THRESHOLD);
    },
    requestHandlers: routes.requestHandlers,
    notificationHandlers: routes.notificationHandlers,
  });
  port1.on("message", (msg) => { void hostRouter.accept(msg); });

  const contributions = {
    onDidPostViewMessage: (fn) => {
      viewMessageListeners.add(fn);
      return { dispose: () => viewMessageListeners.delete(fn) };
    },
    onDidChange: () => ({ dispose() {} }),
    activateView: async () => ({
      plugin: { id: pluginId, activeVersion: "0.2.2" },
      view: { id: viewId },
      identity: { pluginId, pluginVersion: "0.2.2", runtimeId: "rt-1", runtimeKind: "browser", securityPrincipal: resolvedSourceOwner },
    }),
    assertViewActivationCurrent: () => ({ plugin: { id: pluginId } }),
    runtimeSupervisor: {
      notify: async (_id, method, params) => {
        hostRouter.notify(method, params);
      },
    },
  };
  const viewHost = new HostDrawnViewHost({
    electron: { BrowserWindow: { fromWebContents: (s) => (s === sender ? ownerWindow : null) } },
    contributionService: contributions,
    resources: { image: async () => ({ url: "data:image/png;base64,AAAA" }) },
  });

  t.after(async () => {
    await viewHost.shutdown();
    await peer?.dispose();
    hostRouter.close();
    port1.close();
    port2.close();
    badgeService.dispose?.();
    capabilitiesService.shutdown();
    vaultService.shutdown();
    database.close();
    fs.rmSync(tempRoot, { recursive: true, force: true });
  });

  const pluginLog = {};
  peer = await startPluginRuntime({
    port: port2,
    config: {
      pluginId,
      pluginVersion: "0.2.2",
      netcattyVersion: "1.0.0",
      apiVersion: "0.1.0-internal",
      enabledFeatures: manifest.features.required,
    },
    async loadPlugin() {
      return {
        default: {
          activate(context) {
            context.views.onDidReceiveMessage(viewId, (message) => {
              if (message?.kind !== "host-ui.open") return;
              const instanceId = message.instanceId;
              void (async () => {
                // Step 1: select hosts whose metadata omits port/os/notes
                const selected = await context.vault.selectHosts({ title: "Select Vault Hosts", durable: true });
                pluginLog.selectedCount = selected.hosts.length;

                // Step 2: intentionally replicate unpatched v0.2.2 mapVaultMetadata with undefined own properties
                const catalog = {};
                for (const item of selected.hosts) {
                  catalog[item.hostBindingToken] = {
                    hostId: item.hostBindingToken,
                    hostBindingToken: item.hostBindingToken,
                    label: item.metadata.label,
                    hostname: item.metadata.hostname,
                    port: item.metadata.port,
                    username: item.metadata.username,
                    protocol: item.metadata.protocol,
                    group: item.metadata.group,
                    tags: item.metadata.tags,
                    notes: item.metadata.notes,
                    os: item.metadata.os,
                  };
                }
                await context.storage.set("monitor:hosts", catalog);

                // Step 3: run host SSH exec + RDP probe + badge + HostDrawnView update with metric-chart
                const sshHost = selected.hosts[0];
                const rdpHost = selected.hosts[1];
                pluginLog.execOut = await context.vault.execHostCommand({
                  hostBindingToken: sshHost.hostBindingToken,
                  command: "echo OSFAM:linux",
                  timeoutMs: 5000,
                });
                pluginLog.probeOut = await context.vault.probeHost({
                  hostBindingToken: rdpHost.hostBindingToken,
                  protocol: "rdp",
                  timeoutMs: 5000,
                });
                await context.views.setBadge({ viewId, count: 1, tone: "warning", tooltip: "1 warning" });

                context.views.postMessage(viewId, {
                  kind: "host-ui.update",
                  instanceId,
                  sequence: 1,
                  css: ".nm-card{display:flex}",
                  mutations: [
                    [
                      0,
                      "~",
                      {
                        id: "chart-1",
                        type: 1,
                        element: "div",
                        attributes: {
                          "data-plugin-widget": "metric-chart",
                          "data-plugin-widget-props": JSON.stringify({
                            variant: "sparkline",
                            height: 30,
                            series: [{ id: "cpu", label: "CPU", points: [{ at: Date.now(), value: 25 }] }],
                          }),
                        },
                        children: [],
                      },
                      0,
                    ],
                  ],
                });
              })();
            });
          },
        },
      };
    },
  });

  await hostRouter.request("plugin.initialize", {
    netcattyVersion: "1.0.0",
    apiVersion: "0.1.0-internal",
    supportedFeatures: manifest.features.required,
  });
  await hostRouter.request("plugin.activate", {});
  await viewHost.open({ viewId, instanceId: "inst-1", scopeId: "vault-page", context: {} }, sender);

  const deadline = Date.now() + 3000;
  while (Date.now() < deadline && !sender.sent.some((m) => m.channel === "netcatty:plugins:host-ui-update")) {
    await new Promise((r) => setTimeout(r, 15));
  }

  assert.deepEqual(protocolErrors, []);
  assert.equal(hostRouter.closed, false);
  assert.equal(viewHost.instances.has("inst-1"), true);
  assert.equal(database.getActivePlugin(pluginId).runtime.quarantinedAt, null);
  assert.equal(pluginLog.selectedCount, 2);
  assert.match(pluginLog.execOut.stdout, /OSFAM:linux/);
  assert.equal(pluginLog.probeOut.reachable, true);
  assert.equal(badgeService.listBadges().length, 1);
  const savedHosts = database.getValue(pluginId, "monitor:hosts");
  const savedEntries = Object.values(savedHosts ?? {});
  assert.equal(savedEntries.length, 2);
  for (const hostEntry of savedEntries) {
    assert.equal(Object.hasOwn(hostEntry, "port"), false);
    assert.equal(Object.hasOwn(hostEntry, "notes"), false);
    assert.equal(Object.hasOwn(hostEntry, "os"), false);
  }
  const uiUpdates = sender.sent.filter((m) => m.channel === "netcatty:plugins:host-ui-update");
  assert.equal(uiUpdates.length, 1);
  assert.match(JSON.stringify(uiUpdates[0].payload), /metric-chart/);
});
