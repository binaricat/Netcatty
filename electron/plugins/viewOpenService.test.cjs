"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");

const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
const { PluginViewOpenService, VIEW_OPEN_MAX_PARAMS_BYTES } = require("./viewOpenService.cjs");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");

function makeContext(overrides = {}) {
  const pluginId = overrides.pluginId ?? "com.example.database";
  return {
    pluginId,
    pluginVersion: "1.0.0",
    runtimeId: overrides.runtimeId ?? "runtime-1",
    signal: overrides.signal,
    assertActive: overrides.assertActive ?? (async () => {}),
    manifest: overrides.manifest ?? {
      id: pluginId,
      features: {
        required: overrides.requiredFeatures ?? ["views.host-drawn", "views.vault-pages", "views.terminal-sidebar"],
        optional: overrides.optionalFeatures ?? [],
      },
      contributes: {
        views: [
          { id: `${pluginId}.workbench`, title: "Database", location: "vault-page" },
          { id: `${pluginId}.connection`, title: "Connection", location: "modal" },
          { id: `${pluginId}.sidebar`, title: "Sidebar", location: "terminal-sidebar" },
          { id: `${pluginId}.tab`, title: "Tab", location: "tab" },
        ],
      },
    },
  };
}

function makeHarness(options = {}) {
  const bridgeCalls = [];
  const activateCalls = [];
  let locked = Boolean(options.locked);
  const sender = { isDestroyed: () => false };
  const win = { webContents: sender, isDestroyed: () => false };
  const vaultDataBridge = options.vaultDataBridge ?? {
    owner: sender,
    getWindow: () => win,
    async request(kind, payload) {
      bridgeCalls.push({ kind, payload });
      if (options.bridgeError) throw options.bridgeError;
      return options.bridgeResult ?? { opened: true, focused: true, location: payload.location };
    },
  };
  const hostDrawnViewHost = options.hostDrawnViewHost ?? {
    async activateViewInstances(call) {
      activateCalls.push(call);
      if (options.activateError) throw options.activateError;
      return options.activateResult ?? { activated: 1 };
    },
  };
  const service = new PluginViewOpenService({
    vaultDataBridge,
    hostDrawnViewHost,
    supportedFeatures: options.supportedFeatures ?? ["views.host-drawn", "views.vault-pages", "views.terminal-sidebar"],
    getWindow: () => win,
    isLocked: () => locked,
    activateTimeoutMs: options.activateTimeoutMs ?? 50,
  });
  return {
    service,
    bridgeCalls,
    activateCalls,
    sender,
    setLocked(next) { locked = next; },
  };
}

test("PluginViewOpenService opens own vault-page, delivers activation params, and returns honest result", async () => {
  const h = makeHarness();
  const ctx = makeContext();

  const withParams = await h.service.open({
    viewId: "com.example.database.workbench",
    params: { connectionId: "conn-1", action: "connect" },
  }, ctx);
  assert.deepEqual(withParams, { opened: true, focused: true, location: "vault-page" });
  assert.deepEqual(h.bridgeCalls, [
    { kind: "views.open", payload: { viewId: "com.example.database.workbench", location: "vault-page" } },
  ]);
  assert.equal(h.activateCalls.length, 1);
  assert.equal(h.activateCalls[0].pluginId, "com.example.database");
  assert.equal(h.activateCalls[0].viewId, "com.example.database.workbench");
  assert.equal(h.activateCalls[0].sender, h.sender);
  assert.equal(h.activateCalls[0].hasParams, true);
  assert.deepEqual(h.activateCalls[0].params, { connectionId: "conn-1", action: "connect" });

  // Omitting params sets hasParams=false and still delivers host-ui.activate
  const withoutParams = await h.service.open({ viewId: "com.example.database.connection" }, ctx);
  assert.deepEqual(withoutParams, { opened: true, focused: true, location: "modal" });
  assert.equal(h.activateCalls[1].hasParams, false);
  assert.equal("params" in h.activateCalls[1], false);
});

test("PluginViewOpenService rejects other plugin's view and undeclared own view with notFound", async () => {
  const h = makeHarness();
  const ctx = makeContext();

  await assert.rejects(
    () => h.service.open({ viewId: "com.other.plugin.workbench" }, ctx),
    (err) => err?.code === RPC_ERRORS.notFound,
  );
  await assert.rejects(
    () => h.service.open({ viewId: "com.example.database.nonexistent" }, ctx),
    (err) => err?.code === RPC_ERRORS.notFound,
  );
  assert.equal(h.bridgeCalls.length, 0);
  assert.equal(h.activateCalls.length, 0);
});

test("PluginViewOpenService enforces location-specific feature negotiation", async () => {
  const h = makeHarness();

  // vault-page requires views.vault-pages
  await assert.rejects(
    () => h.service.open({ viewId: "com.example.database.workbench" }, makeContext({ requiredFeatures: ["views.host-drawn"] })),
    (err) => err?.code === RPC_ERRORS.unsupported && err.message.includes("views.vault-pages"),
  );

  // terminal-sidebar requires views.terminal-sidebar
  await assert.rejects(
    () => h.service.open({ viewId: "com.example.database.sidebar" }, makeContext({ requiredFeatures: ["views.host-drawn", "views.vault-pages"] })),
    (err) => err?.code === RPC_ERRORS.unsupported && err.message.includes("views.terminal-sidebar"),
  );

  // modal / tab require views.host-drawn
  await assert.rejects(
    () => h.service.open({ viewId: "com.example.database.connection" }, makeContext({ requiredFeatures: ["views.vault-pages"] })),
    (err) => err?.code === RPC_ERRORS.unsupported && err.message.includes("views.host-drawn"),
  );

  // Host without views.vault-pages supported also rejects even if manifest lists it as optional
  const unsupportedHost = makeHarness({ supportedFeatures: ["views.host-drawn"] });
  await assert.rejects(
    () => unsupportedHost.service.open(
      { viewId: "com.example.database.workbench" },
      makeContext({ requiredFeatures: ["views.host-drawn"], optionalFeatures: ["views.vault-pages"] }),
    ),
    (err) => err?.code === RPC_ERRORS.unsupported && err.message.includes("views.vault-pages"),
  );
  assert.equal(h.bridgeCalls.length, 0);
});

test("PluginViewOpenService rejects locked app with failedPrecondition and malformed/oversize params with invalidArgument", async () => {
  const h = makeHarness({ locked: true });
  const ctx = makeContext();

  await assert.rejects(
    () => h.service.open({ viewId: "com.example.database.workbench" }, ctx),
    (err) => err?.code === RPC_ERRORS.failedPrecondition && /locked/i.test(err.message),
  );

  h.setLocked(false);
  for (const invalid of [
    null,
    {},
    { viewId: "" },
    { viewId: "com.example.database.workbench", extra: true },
    { viewId: "com.example.database.workbench", params: { blob: "x".repeat(VIEW_OPEN_MAX_PARAMS_BYTES + 1) } },
  ]) {
    await assert.rejects(
      () => h.service.open(invalid, ctx),
      (err) => err?.code === RPC_ERRORS.invalidArgument,
    );
  }
  assert.equal(h.bridgeCalls.length, 0);
});

test("PluginViewOpenService fails honestly with unavailable when surface or live instance does not appear", async () => {
  const noInstance = makeHarness({ activateResult: { activated: 0 } });
  await assert.rejects(
    () => noInstance.service.open({ viewId: "com.example.database.workbench" }, makeContext()),
    (err) => err?.code === RPC_ERRORS.unavailable,
  );

  const bridgeFailed = makeHarness({
    bridgeError: new PluginRpcError(RPC_ERRORS.unavailable, "Vault data host is unavailable"),
  });
  await assert.rejects(
    () => bridgeFailed.service.open({ viewId: "com.example.database.workbench" }, makeContext()),
    (err) => err?.code === RPC_ERRORS.unavailable,
  );
});

test("PluginViewOpenService registers views.open under views permission without requiring workspace permissions", async () => {
  const h = makeHarness();
  const registry = new PluginHostRpcRegistry();
  const authRequests = [];
  registry.use(async (ctx, next) => {
    authRequests.push(ctx.authorization);
    return next();
  });
  h.service.registerRpcCapabilities(registry);

  const ctx = makeContext({ requiredFeatures: ["views.vault-pages"] });
  const routes = registry.createRoutes({
    pluginId: ctx.pluginId,
    pluginVersion: ctx.pluginVersion,
    runtimeId: ctx.runtimeId,
    runtimeKind: "browser",
    manifest: ctx.manifest,
  });

  const result = await routes.requestHandlers["views.open"](
    { viewId: "com.example.database.workbench", params: { connectionId: "db-1" } },
    {},
  );
  assert.deepEqual(result, { opened: true, focused: true, location: "vault-page" });
  assert.equal(authRequests.length, 1);
  assert.equal(authRequests[0].permission, "views");
});
