const assert = require("node:assert/strict");
const EventEmitter = require("node:events");
const test = require("node:test");

const { registerHandlers } = require("./portForwardingBridge.cjs");

function createIpcMain() {
  const handlers = new Map();
  return {
    handlers,
    handle(channel, handler) {
      handlers.set(channel, handler);
    },
  };
}

function createSender(id) {
  const sender = new EventEmitter();
  sender.id = id;
  sender.isDestroyed = () => false;
  sender.sent = [];
  sender.send = (channel, payload) => sender.sent.push({ channel, payload });
  return sender;
}

test("worker mode routes every port-forward operation through the terminal worker", async () => {
  const ipcMain = createIpcMain();
  const requests = [];
  const terminalWorkerManager = {
    request(channel, payload, options) {
      requests.push({ channel, payload, options });
      if (channel === "netcatty:portforward:start") {
        return Promise.resolve({ tunnelId: payload.tunnelId, success: true });
      }
      if (channel === "netcatty:portforward:subscribe") {
        return Promise.resolve({ tunnelId: payload.tunnelId, status: "active" });
      }
      return Promise.resolve(null);
    },
    onWorkerExit() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(17);
  const event = { sender };
  const channels = [
    "netcatty:portforward:start",
    "netcatty:portforward:stop",
    "netcatty:portforward:status",
    "netcatty:portforward:subscribe",
    "netcatty:portforward:list",
    "netcatty:portforward:snapshot",
    "netcatty:portforward:subscribeRuntime",
    "netcatty:portforward:unsubscribeRuntime",
    "netcatty:portforward:stopAll",
    "netcatty:portforward:stopByRuleId",
  ];

  for (const channel of channels) {
    await ipcMain.handlers.get(channel)(event, { tunnelId: "pf-worker", ruleId: "rule-worker" });
  }

  assert.deepEqual(requests.map((entry) => entry.channel), channels);
  assert.ok(requests.every((entry) => entry.options.webContentsId === 17));
});

test("legacy mode keeps port-forward handlers in the main process", async () => {
  const ipcMain = createIpcMain();
  registerHandlers(ipcMain);

  assert.deepEqual(
    await ipcMain.handlers.get("netcatty:portforward:status")(
      { sender: createSender(19) },
      { tunnelId: "pf-legacy-missing" },
    ),
    { tunnelId: "pf-legacy-missing", status: "inactive" },
  );
  assert.deepEqual(await ipcMain.handlers.get("netcatty:portforward:list")(), []);
});

test("worker mode drops renderer subscriptions when their window is destroyed", async () => {
  const ipcMain = createIpcMain();
  const requests = [];
  const terminalWorkerManager = {
    request(channel, payload, options) {
      requests.push({ channel, payload, options });
      return Promise.resolve({ tunnelId: payload.tunnelId, status: "active" });
    },
    onWorkerExit() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(23);

  await ipcMain.handlers.get("netcatty:portforward:subscribe")(
    { sender },
    { tunnelId: "pf-destroyed" },
  );
  sender.emit("destroyed");
  await new Promise((resolve) => setImmediate(resolve));

  assert.equal(requests.at(-1).channel, "netcatty:portforward:unsubscribeSender");
  assert.deepEqual(requests.at(-1).payload, { webContentsId: 23 });
});

test("worker mode drops a renderer destroyed while its start request is pending", async () => {
  const ipcMain = createIpcMain();
  const requests = [];
  let finishStart;
  const startResult = new Promise((resolve) => { finishStart = resolve; });
  const terminalWorkerManager = {
    request(channel, payload, options) {
      requests.push({ channel, payload, options });
      if (channel === "netcatty:portforward:start") return startResult;
      return Promise.resolve({ removed: 1 });
    },
    onWorkerExit() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(29);
  let destroyed = false;
  sender.isDestroyed = () => destroyed;
  const pending = ipcMain.handlers.get("netcatty:portforward:start")(
    { sender },
    { tunnelId: "pf-pending-destroy", ruleId: "rule-pending-destroy" },
  );

  destroyed = true;
  sender.emit("destroyed");
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(requests.at(-1).channel, "netcatty:portforward:unsubscribeSender");
  finishStart({ tunnelId: "pf-pending-destroy", success: true });
  await pending;
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(requests.at(-1).channel, "netcatty:portforward:unsubscribeSender");
});

test("worker mode does not retain renderer lifecycle after a failed start", async () => {
  const ipcMain = createIpcMain();
  const terminalWorkerManager = {
    request(_channel, payload) {
      return Promise.resolve({
        tunnelId: payload.tunnelId,
        success: false,
        error: "bind failed",
      });
    },
    onWorkerExit() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(30);

  await ipcMain.handlers.get("netcatty:portforward:start")(
    { sender },
    { tunnelId: "pf-failed", ruleId: "rule-failed" },
  );

  assert.equal(sender.listenerCount("destroyed"), 0);
});

test("worker error terminal status releases the renderer subscription", async () => {
  const ipcMain = createIpcMain();
  let workerRendererEventListener;
  const terminalWorkerManager = {
    request(_channel, payload) {
      return Promise.resolve({ tunnelId: payload.tunnelId, success: true });
    },
    onWorkerRendererEvent(listener) {
      workerRendererEventListener = listener;
      return { dispose() {} };
    },
    onWorkerExit() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(32);

  await ipcMain.handlers.get("netcatty:portforward:start")(
    { sender },
    { tunnelId: "pf-error", ruleId: "rule-error" },
  );
  assert.equal(sender.listenerCount("destroyed"), 1);

  workerRendererEventListener({
    channel: "netcatty:portforward:status",
    payload: { tunnelId: "pf-error", status: "error", error: "remote closed" },
  });

  assert.equal(sender.listenerCount("destroyed"), 0);
});

test("worker crashes notify subscribed renderers and permit a replacement worker start", async () => {
  const ipcMain = createIpcMain();
  let workerExitListener;
  let starts = 0;
  const terminalWorkerManager = {
    request(channel, payload) {
      if (channel === "netcatty:portforward:start") {
        starts += 1;
        return Promise.resolve({ tunnelId: payload.tunnelId, success: true });
      }
      return Promise.resolve({ tunnelId: payload.tunnelId, status: "active" });
    },
    onWorkerExit(listener) {
      workerExitListener = listener;
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(31);
  const event = { sender };

  await ipcMain.handlers.get("netcatty:portforward:start")(
    event,
    { tunnelId: "pf-crash", ruleId: "rule-crash" },
  );
  workerExitListener(new Error("Terminal worker exited with code 9"));

  assert.deepEqual(sender.sent, [{
    channel: "netcatty:portforward:status",
    payload: {
      tunnelId: "pf-crash",
      status: "error",
      error: "Terminal worker exited with code 9",
    },
  }]);

  await ipcMain.handlers.get("netcatty:portforward:start")(
    event,
    { tunnelId: "pf-recovered", ruleId: "rule-crash" },
  );
  assert.equal(starts, 2);
});


for (const removal of ["stop", "stopAll", "stopByRuleId", "remove", "inactive", "error"]) {
  test(`worker ${removal} preserves runtime owner cleanup after the final tunnel`, async () => {
    const ipcMain = createIpcMain();
    const requests = [];
    let onRendererEvent;
    const terminalWorkerManager = {
      request(channel, payload, options) {
        requests.push({ channel, options });
        return Promise.resolve({ tunnelId: payload?.tunnelId, success: true, failed: 0 });
      },
      onWorkerRendererEvent(listener) { onRendererEvent = listener; },
    };
    registerHandlers(ipcMain, { terminalWorkerManager });
    const sender = createSender(40);
    const invoke = (method, payload = {}) => ipcMain.handlers.get(`netcatty:portforward:${method}`)({ sender }, payload);
    await invoke("subscribeRuntime");
    await invoke("start", { tunnelId: "last", ruleId: "rule-last" });
    if (["stop", "stopAll", "stopByRuleId"].includes(removal)) {
      await invoke(removal, { tunnelId: "last", ruleId: "rule-last" });
    } else {
      onRendererEvent({
        channel: removal === "remove" ? "netcatty:portforward:runtime" : "netcatty:portforward:status",
        payload: { tunnelId: "last", kind: removal, status: removal },
      });
    }
    assert.equal(sender.listenerCount("destroyed"), 1);
    sender.emit("destroyed");
    await Promise.resolve();
    assert.equal(requests.filter(({ channel }) => channel === "netcatty:portforward:unsubscribeSender").length, 1);
    assert.equal(sender.listenerCount("destroyed"), 0);
  });
}

test("worker last-tunnel removal releases lifecycle after explicit runtime unsubscribe", async () => {
  const ipcMain = createIpcMain();
  registerHandlers(ipcMain, { terminalWorkerManager: {
    request(_channel, payload) { return Promise.resolve({ tunnelId: payload?.tunnelId, success: true }); },
  } });
  const sender = createSender(41);
  const invoke = (method, payload = {}) => ipcMain.handlers.get(`netcatty:portforward:${method}`)({ sender }, payload);
  await invoke("subscribeRuntime");
  await invoke("start", { tunnelId: "last" });
  await invoke("stop", { tunnelId: "last" });
  assert.equal(sender.listenerCount("destroyed"), 1);
  await invoke("unsubscribeRuntime");
  assert.equal(sender.listenerCount("destroyed"), 0);
});

test("worker final-tunnel stop then renderer destruction prevents stale runtime event fanout", async (t) => {
  const bridge = require("./portForwardingBridge.cjs");
  const { createTerminalWorkerRuntime } = require("../terminalWorker/runtime.cjs");
  bridge._resetPortForwardRuntimeMetaForTests();
  bridge._clearPortForwardTunnelsForTests();
  t.after(() => {
    bridge._resetPortForwardRuntimeMetaForTests();
    bridge._clearPortForwardTunnelsForTests();
  });
  const events = [];
  let onRendererEvent;
  const runtime = createTerminalWorkerRuntime({ parentPort: {
    postMessage(message) { events.push(message); onRendererEvent?.(message); },
    on() {},
  } });
  const workerIpc = createIpcMain();
  bridge.registerHandlers(workerIpc);
  const mainIpc = createIpcMain();
  bridge.registerHandlers(mainIpc, { terminalWorkerManager: {
    request(channel, payload, options) {
      return workerIpc.handlers.get(channel)({ sender: runtime.createSender(options.webContentsId) }, payload);
    },
    onWorkerRendererEvent(listener) { onRendererEvent = listener; },
  } });
  const sender = createSender(42);
  const invoke = (method, payload = {}) => mainIpc.handlers.get(`netcatty:portforward:${method}`)({ sender }, payload);
  await invoke("subscribeRuntime");
  bridge._seedPortForwardTunnelForTests("fixture", { ruleId: "fixture", status: "active", type: "local" });
  await invoke("subscribe", { tunnelId: "fixture" });
  const stopped = await invoke("stop", { tunnelId: "fixture" });
  assert.equal(stopped.success, true);
  sender.emit("destroyed");
  await Promise.resolve();
  events.length = 0;
  bridge.publishTunnelStatus("another", { ruleId: "another", status: "active" }, "active");
  assert.deepEqual(events, []);
  assert.equal((await bridge.unsubscribePortForwardSender(null, { webContentsId: sender.id })).removed, 0);
});

test("idle port-forward subscriptions do not cold-start the worker and replay once started", async () => {
  const ipcMain = createIpcMain();
  const requests = [];
  let running = false;
  let onWorkerStartedListener = null;
  const terminalWorkerManager = {
    isRunning: () => running,
    onWorkerStarted(listener) {
      onWorkerStartedListener = listener;
      return { dispose() {} };
    },
    request(channel, payload, options) {
      requests.push({ channel, payload, options });
      return Promise.resolve({ epoch: "w", revision: 1, records: [] });
    },
    onWorkerExit() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(77);
  const event = { sender };

  const snapshot = await ipcMain.handlers.get("netcatty:portforward:subscribeRuntime")(event);
  assert.deepEqual(snapshot.records, []);
  assert.deepEqual(await ipcMain.handlers.get("netcatty:portforward:list")(event), []);
  assert.deepEqual(
    await ipcMain.handlers.get("netcatty:portforward:status")(event, { tunnelId: "missing" }),
    { tunnelId: "missing", status: "inactive" },
  );
  assert.equal(requests.length, 0, "idle port-forward calls must not wake the worker");

  running = true;
  onWorkerStartedListener?.();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(requests.length, 1);
  assert.equal(requests[0].channel, "netcatty:portforward:subscribeRuntime");
  assert.equal(requests[0].options.webContentsId, 77);
});

test("createWorkerPortForwardingAdapter routes Host Browser tunnels into the terminal worker and relays status", async () => {
  const { createWorkerPortForwardingAdapter } = require("./portForwardingBridge.cjs");
  const requests = [];
  let running = true;
  let onRendererEvent = null;
  let onWorkerExit = null;
  const terminalWorkerManager = {
    isRunning: () => running,
    request(channel, payload, options) {
      requests.push({ channel, payload, options });
      if (channel === "netcatty:portforward:start") {
        return Promise.resolve({ success: true, tunnelId: payload.tunnelId, localPort: 43210 });
      }
      return Promise.resolve({ success: true, tunnelId: payload.tunnelId });
    },
    onWorkerRendererEvent(listener) {
      onRendererEvent = listener;
      return { dispose() {} };
    },
    onWorkerExit(listener) {
      onWorkerExit = listener;
      return { dispose() {} };
    },
  };

  const adapter = createWorkerPortForwardingAdapter(terminalWorkerManager);
  const statuses = [];
  const unsubscribe = adapter.onTunnelStatus((ev) => statuses.push(ev));

  const sender = createSender(99);
  const res = await adapter.startPortForward({ sender }, {
    tunnelId: "host-browser-1",
    type: "dynamic",
    vpnConfig: { profileId: "vpn-1" },
  });
  assert.equal(res.success, true);
  assert.equal(res.localPort, 43210);
  assert.equal(requests[0].channel, "netcatty:portforward:start");
  assert.equal(requests[0].options.webContentsId, 99);
  assert.equal(requests[0].payload.vpnConfig.profileId, "vpn-1");

  // Unrelated tunnel events are ignored
  onRendererEvent({
    channel: "netcatty:portforward:status",
    payload: { tunnelId: "other-tunnel", status: "error", error: "ignored" },
  });
  assert.equal(statuses.length, 0);

  // Matching host-browser tunnel status is relayed
  onRendererEvent({
    channel: "netcatty:portforward:status",
    payload: { tunnelId: "host-browser-1", status: "error", error: "VPN tunnel closed" },
  });
  assert.deepEqual(statuses, [
    { tunnelId: "host-browser-1", status: "error", error: "VPN tunnel closed" },
  ]);

  // Worker exit notifies remaining active tunnels
  await adapter.startPortForward({ sender }, { tunnelId: "host-browser-2", type: "dynamic" });
  onWorkerExit(new Error("worker crashed"));
  assert.deepEqual(statuses[1], {
    tunnelId: "host-browser-2",
    status: "error",
    error: "worker crashed",
  });

  // Stopping while worker is down does not wake the worker
  running = false;
  const beforeStop = requests.length;
  const stopRes = await adapter.stopPortForward(null, { tunnelId: "host-browser-2" });
  assert.equal(stopRes.success, false);
  assert.equal(requests.length, beforeStop);

  unsubscribe();
});

test("direct main-process startPortForward rejects VPN-backed hosts while worker mode is active", async () => {
  const { startPortForward } = require("./portForwardingBridge.cjs");
  const ipcMain = createIpcMain();
  const terminalWorkerManager = {
    request() {
      return Promise.resolve({ success: true });
    },
    onWorkerExit() {
      return { dispose() {} };
    },
    onWorkerRendererEvent() {
      return { dispose() {} };
    },
  };
  registerHandlers(ipcMain, { terminalWorkerManager });
  const sender = createSender(101);
  try {
    const directVpn = await startPortForward({ sender }, {
      tunnelId: "plugin-vpn-direct",
      type: "local",
      hostname: "10.8.0.10",
      port: 22,
      username: "ops",
      vpnConfig: { profileId: "vpn-1", ovpnContent: "remote example.invalid 1194\n" },
    });
    assert.equal(directVpn.success, false);
    assert.match(directVpn.error, /worker VPN pool/i);

    const jumpVpn = await startPortForward({ sender }, {
      tunnelId: "plugin-vpn-jump",
      type: "local",
      hostname: "10.8.0.11",
      port: 22,
      username: "ops",
      jumpHosts: [
        {
          hostname: "10.8.0.1",
          port: 22,
          username: "bastion",
          vpnConfig: { profileId: "vpn-1", ovpnContent: "remote example.invalid 1194\n" },
        },
      ],
    });
    assert.equal(jumpVpn.success, false);
    assert.match(jumpVpn.error, /worker VPN pool/i);
  } finally {
    // Restore non-worker mode so module-level state does not leak to other tests
    registerHandlers(createIpcMain());
  }
});


