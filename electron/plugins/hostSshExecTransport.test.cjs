"use strict";

const assert = require("node:assert/strict");
const EventEmitter = require("node:events");
const test = require("node:test");

const {
  PluginHostSshExecTransport,
  DEFAULT_PLUGIN_SSH_TCP_CONNECT_TIMEOUT_MS,
  DEFAULT_PLUGIN_SSH_AUTH_READY_TIMEOUT_MS,
  DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS,
} = require("./hostSshExecTransport.cjs");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");

function createFakeConn(sockOverrides = {}) {
  const conn = new EventEmitter();
  conn._remoteVer = "SSH-2.0-OpenSSH_9.6";
  if (sockOverrides !== null) {
    conn._sock = {
      destroyed: false,
      writableEnded: false,
      readableEnded: false,
      writableFinished: false,
      writable: true,
      readyState: "open",
      ...sockOverrides,
    };
  }
  return conn;
}

function defaultPrepareConnection(hostId) {
  return Promise.resolve({
    hostId,
    hostname: "10.0.0.10",
    port: 22,
    username: "ubuntu",
  });
}

function createBaseExecArgs(overrides = {}) {
  return {
    runtimeId: "rt-1",
    pluginId: "com.example.monitor",
    hostId: "host-1",
    command: "uptime",
    timeoutMs: 10_000,
    maxOutputBytes: 64 * 1024,
    prepareConnection: defaultPrepareConnection,
    ...overrides,
  };
}

test("last-waiter abort during in-flight dial stops tunnel, clears pendingDials, and allows fresh retry", async () => {
  const sender = { id: 1 };
  let dialCount = 0;
  const stoppedTunnels = [];
  const inflightStops = new Map();

  const portForwardingBridge = {
    startPortForward(_event, opts, hooks) {
      dialCount += 1;
      const attempt = dialCount;
      if (attempt === 1) {
        // First dial hangs until stopPortForward tears it down.
        return new Promise((resolve) => {
          inflightStops.set(opts.tunnelId, () => {
            resolve({ tunnelId: opts.tunnelId, success: false, cancelled: true });
          });
        });
      }
      const conn = createFakeConn();
      return hooks.bindChannels({
        conn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      }).then(() => ({ success: true }));
    },
    async stopPortForward(event, { tunnelId }) {
      stoppedTunnels.push({ sender: event?.sender, tunnelId });
      const cancel = inflightStops.get(tunnelId);
      if (cancel) {
        inflightStops.delete(tunnelId);
        cancel();
      }
      return { success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async (_conn, command) => ({ stdout: `ok:${command}`, stderr: "", code: 0 }),
    measurePing: async () => 5,
    getSender: () => sender,
  });

  const abort1 = new AbortController();
  const p1 = transport.exec(createBaseExecArgs({ command: "first", signal: abort1.signal }));

  // Wait until startPortForward has been entered for attempt 1.
  while (dialCount < 1) await new Promise((r) => setTimeout(r, 5));
  assert.equal(transport.pendingDials.size, 1);

  abort1.abort(new PluginRpcError(RPC_ERRORS.deadlineExceeded, "Plugin request deadline exceeded"));
  await assert.rejects(p1, (err) => err.code === RPC_ERRORS.deadlineExceeded);

  assert.equal(stoppedTunnels.length, 1, "last waiter abort must call stopPortForward");
  assert.equal(stoppedTunnels[0].sender, sender);
  assert.equal(transport.pendingDials.size, 0, "pendingDials must be cleared immediately");
  assert.equal(inflightStops.size, 0, "hung startPortForward must be torn down");

  // A subsequent retry must dial fresh and succeed instead of hitchhiking.
  const res2 = await transport.exec(createBaseExecArgs({ command: "retry" }));
  assert.equal(res2.stdout, "ok:retry");
  assert.equal(dialCount, 2, "retry must start a new startPortForward dial");

  // Completing normally must NOT stop the live pooled tunnel.
  assert.equal(stoppedTunnels.length, 1);
  assert.equal(transport.connections.size, 1);

  transport.shutdown();
});

test("non-last waiter cancel keeps shared dial alive for remaining waiter, while cancelling all stops tunnel", async () => {
  let dialCount = 0;
  let stopCount = 0;
  let finishDial = null;
  let dialEntered = false;

  const portForwardingBridge = {
    startPortForward(_event, opts, hooks) {
      dialCount += 1;
      dialEntered = true;
      return new Promise((resolve) => {
        finishDial = async (cancelled = false) => {
          if (cancelled) {
            resolve({ tunnelId: opts.tunnelId, success: false, cancelled: true });
            return;
          }
          const conn = createFakeConn();
          await hooks.bindChannels({
            conn,
            tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
            chainConnections: [],
          });
          resolve({ success: true });
        };
      });
    },
    async stopPortForward() {
      stopCount += 1;
      finishDial?.(true);
      return { success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async (_conn, command) => ({ stdout: `ok:${command}`, stderr: "", code: 0 }),
    measurePing: async () => 7,
    getSender: () => ({ id: 1 }),
  });

  const abortA = new AbortController();
  const pA = transport.exec(createBaseExecArgs({ command: "a", signal: abortA.signal }));
  const pB = transport.exec(createBaseExecArgs({ command: "b" }));

  while (!dialEntered) await new Promise((r) => setTimeout(r, 5));
  assert.equal(dialCount, 1);

  abortA.abort();
  await assert.rejects(pA, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopCount, 0, "aborting one of two waiters must not stop shared tunnel");
  assert.equal(transport.pendingDials.size, 1);

  await finishDial(false);
  const resB = await pB;
  assert.equal(resB.stdout, "ok:b");
  assert.equal(dialCount, 1);
  assert.equal(stopCount, 0);

  // Now verify that cancelling ALL waiters (A then B) on a fresh host tears down the dial.
  dialEntered = false;
  const abortC = new AbortController();
  const abortD = new AbortController();
  const pC = transport.exec(createBaseExecArgs({ hostId: "host-2", command: "c", signal: abortC.signal }));
  const pD = transport.exec(createBaseExecArgs({ hostId: "host-2", command: "d", signal: abortD.signal }));

  while (!dialEntered) await new Promise((r) => setTimeout(r, 5));
  assert.equal(dialCount, 2);

  abortC.abort();
  await assert.rejects(pC, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopCount, 0);

  abortD.abort();
  await assert.rejects(pD, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopCount, 1, "cancelling the final remaining waiter must stop the tunnel");
  assert.equal(transport.pendingDials.size, 0);

  transport.shutdown();
});

test("releaseRuntime and releasePlugin stop in-flight dial tunnels", async () => {
  const stopped = [];
  let entered = 0;

  const portForwardingBridge = {
    startPortForward(_event, opts) {
      entered += 1;
      return new Promise(() => {
        // intentionally never resolves on its own
        void opts;
      });
    },
    async stopPortForward(_event, { tunnelId }) {
      stopped.push(tunnelId);
      return { success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async () => ({ stdout: "", stderr: "", code: 0 }),
    measurePing: async () => 5,
    getSender: () => ({ id: 1 }),
  });

  const p1 = transport.exec(createBaseExecArgs({ runtimeId: "rt-1", hostId: "host-1" }));
  while (entered < 1) await new Promise((r) => setTimeout(r, 5));
  transport.releaseRuntime("rt-1");
  await assert.rejects(p1, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopped.length, 1);
  assert.equal(transport.pendingDials.size, 0);

  const p2 = transport.exec(createBaseExecArgs({ runtimeId: "rt-2", pluginId: "p-2", hostId: "host-2" }));
  while (entered < 2) await new Promise((r) => setTimeout(r, 5));
  transport.releasePlugin("p-2");
  await assert.rejects(p2, (err) => err.code === RPC_ERRORS.permissionDenied);
  assert.equal(stopped.length, 2);
  assert.equal(transport.pendingDials.size, 0);

  transport.shutdown();
});

test("passes tightened SSH dial timeouts and maps connect timeout / envelope expiry to deadlineExceeded", async () => {
  assert.equal(DEFAULT_PLUGIN_SSH_TCP_CONNECT_TIMEOUT_MS, 8_000);
  assert.equal(DEFAULT_PLUGIN_SSH_AUTH_READY_TIMEOUT_MS, 8_000);
  assert.ok(DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS >= 15_000 && DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS <= 20_000);

  const seenOpts = [];
  let now = 1_000;
  let bridgeBehavior = "timeout-error";
  let stopCount = 0;
  const hungStops = new Map();

  const portForwardingBridge = {
    async startPortForward(_event, opts) {
      seenOpts.push(opts);
      if (bridgeBehavior === "timeout-error") {
        throw new Error("Connection timeout to 10.0.0.10");
      }
      // Simulate an open hung socket handle that is torn down by stopPortForward.
      return new Promise((resolve) => {
        const socketHandle = setTimeout(() => {}, 10_000);
        hungStops.set(opts.tunnelId, () => {
          clearTimeout(socketHandle);
          resolve({ tunnelId: opts.tunnelId, success: false, cancelled: true });
        });
      });
    },
    async stopPortForward(_event, { tunnelId }) {
      stopCount += 1;
      const cancel = hungStops.get(tunnelId);
      if (cancel) {
        hungStops.delete(tunnelId);
        cancel();
      }
      return { success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async () => ({ stdout: "ok", stderr: "", code: 0 }),
    measurePing: async () => 5,
    clock: () => now,
    getSender: () => ({ id: 1 }),
  });

  // 1) Default connect budgets passed to startPortForward + timeout error mapping.
  await assert.rejects(
    transport.exec(createBaseExecArgs()),
    (err) => err instanceof PluginRpcError
      && err.code === RPC_ERRORS.deadlineExceeded
      && err.message === "SSH connection timed out",
  );
  assert.equal(seenOpts.length, 1);
  assert.equal(seenOpts[0].sshTcpConnectTimeoutMs, DEFAULT_PLUGIN_SSH_TCP_CONNECT_TIMEOUT_MS);
  assert.equal(seenOpts[0].sshAuthReadyTimeoutMs, DEFAULT_PLUGIN_SSH_AUTH_READY_TIMEOUT_MS);
  assert.ok(seenOpts[0].sshTcpConnectTimeoutMs < 30_000);
  assert.ok(seenOpts[0].sshAuthReadyTimeoutMs < 30_000);

  // 2) Slow prepareConnection shrinks remaining stage budgets (clamped >= 1000ms).
  await assert.rejects(
    transport.exec(createBaseExecArgs({
      prepareConnection: async (hostId) => {
        now += DEFAULT_PLUGIN_SSH_DIAL_ENVELOPE_MS - 3_500;
        return defaultPrepareConnection(hostId);
      },
    })),
    (err) => err.code === RPC_ERRORS.deadlineExceeded && err.message === "SSH connection timed out",
  );
  assert.equal(seenOpts.length, 2);
  assert.equal(seenOpts[1].sshTcpConnectTimeoutMs, 3_500);
  assert.equal(seenOpts[1].sshAuthReadyTimeoutMs, 3_500);

  transport.shutdown();

  // 3) Connect envelope actively aborts a hung dial before 30s and tears down the tunnel.
  bridgeBehavior = "hang";
  stopCount = 0;
  const envelopeTransport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async () => ({ stdout: "ok", stderr: "", code: 0 }),
    measurePing: async () => 5,
    sshDialEnvelopeMs: 40,
    getSender: () => ({ id: 1 }),
  });

  const startedAt = Date.now();
  await assert.rejects(
    envelopeTransport.exec(createBaseExecArgs()),
    (err) => err instanceof PluginRpcError
      && err.code === RPC_ERRORS.deadlineExceeded
      && err.message === "SSH connection timed out",
  );
  const elapsed = Date.now() - startedAt;
  assert.ok(elapsed < 2_000, `envelope abort should be fast, took ${elapsed}ms`);
  assert.equal(stopCount, 1, "envelope abort must stop the in-flight tunnel");
  assert.equal(envelopeTransport.pendingDials.size, 0);

  envelopeTransport.shutdown();
});

test("health check reuses healthy sockets and re-dials half-open or closed sockets", async () => {
  let dialCount = 0;
  let stopCount = 0;
  let currentConn = null;

  const portForwardingBridge = {
    async startPortForward(_event, opts, hooks) {
      dialCount += 1;
      currentConn = createFakeConn();
      await hooks.bindChannels({
        conn: currentConn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      });
      return { success: true };
    },
    async stopPortForward() {
      stopCount += 1;
      return { success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async () => ({ stdout: "ok", stderr: "", code: 0 }),
    measurePing: async () => 3,
    getSender: () => ({ id: 1 }),
  });

  // Healthy socket is reused across consecutive execs.
  await transport.exec(createBaseExecArgs());
  await transport.exec(createBaseExecArgs());
  assert.equal(dialCount, 1);
  assert.equal(stopCount, 0);

  const unhealthyMutations = [
    ["writableEnded", (sock) => { sock.writableEnded = true; }],
    ["readableEnded", (sock) => { sock.readableEnded = true; }],
    ["destroyed", (sock) => { sock.destroyed = true; }],
    ["writableFinished", (sock) => { sock.writableFinished = true; }],
    ["writable=false", (sock) => { sock.writable = false; }],
    ["readyState=closed", (sock) => { sock.readyState = "closed"; }],
    ["readyState=readOnly", (sock) => { sock.readyState = "readOnly"; }],
  ];

  let expectedDials = 1;
  let expectedStops = 0;
  for (const [label, mutate] of unhealthyMutations) {
    mutate(currentConn._sock);
    await transport.exec(createBaseExecArgs());
    expectedDials += 1;
    expectedStops += 1;
    assert.equal(dialCount, expectedDials, `expected redial when socket has ${label}`);
    assert.equal(stopCount, expectedStops, `expected eviction when socket has ${label}`);
  }

  // Omitting _sock completely remains healthy (backward-compatible with minimal fakes).
  delete currentConn._sock;
  await transport.exec(createBaseExecArgs());
  assert.equal(dialCount, expectedDials, "missing _sock must still reuse pooled entry");

  transport.shutdown();
});

test("evicts pooled entry on SSH_EXEC_OPEN_TIMEOUT and RPC deadline abort, but keeps it on user cancel", async () => {
  let dialCount = 0;
  let stopCount = 0;
  let execHandler = async () => ({ stdout: "ok", stderr: "", code: 0 });

  const portForwardingBridge = {
    async startPortForward(_event, opts, hooks) {
      dialCount += 1;
      const conn = createFakeConn();
      await hooks.bindChannels({
        conn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      });
      return { success: true };
    },
    async stopPortForward() {
      stopCount += 1;
      return { success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: (conn, cmd, opts) => execHandler(conn, cmd, opts),
    measurePing: async () => 4,
    getSender: () => ({ id: 1 }),
  });

  // Prime the pool.
  await transport.exec(createBaseExecArgs());
  assert.equal(dialCount, 1);
  assert.equal(stopCount, 0);

  // 1) User cancel (RPC_ERRORS.cancelled) of a healthy running exec must NOT evict.
  execHandler = (_conn, _cmd, opts) => new Promise((_resolve, reject) => {
    opts.signal.addEventListener("abort", () => reject(opts.signal.reason || new Error("aborted")), { once: true });
  });
  const userAbort = new AbortController();
  const userCancelPromise = transport.exec(createBaseExecArgs({ signal: userAbort.signal }));
  setTimeout(() => userAbort.abort(new PluginRpcError(RPC_ERRORS.cancelled, "User cancelled")), 10);
  await assert.rejects(userCancelPromise, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopCount, 0, "user cancel of healthy exec must not evict pooled entry");

  execHandler = async () => ({ stdout: "reused", stderr: "", code: 0 });
  const reused = await transport.exec(createBaseExecArgs());
  assert.equal(reused.stdout, "reused");
  assert.equal(dialCount, 1, "pooled connection must be reused after healthy user cancel");

  // 2) SSH_EXEC_OPEN_TIMEOUT must evict so next exec dials fresh.
  execHandler = async () => {
    const err = new Error("SSH exec channel open timed out after 10000 ms");
    err.code = "SSH_EXEC_OPEN_TIMEOUT";
    throw err;
  };
  await assert.rejects(
    transport.exec(createBaseExecArgs()),
    (err) => err.code === RPC_ERRORS.deadlineExceeded,
  );
  assert.equal(stopCount, 1, "SSH_EXEC_OPEN_TIMEOUT must evict pooled entry");

  execHandler = async () => ({ stdout: "fresh-after-open-timeout", stderr: "", code: 0 });
  const afterOpenTimeout = await transport.exec(createBaseExecArgs());
  assert.equal(afterOpenTimeout.stdout, "fresh-after-open-timeout");
  assert.equal(dialCount, 2, "next exec after SSH_EXEC_OPEN_TIMEOUT must re-dial");

  // 3) RPC deadline abort after connection acquisition must evict so next exec dials fresh.
  execHandler = (_conn, _cmd, opts) => new Promise((_resolve, reject) => {
    opts.signal.addEventListener("abort", () => reject(opts.signal.reason || new Error("aborted")), { once: true });
  });
  const deadlineAbort = new AbortController();
  const deadlinePromise = transport.exec(createBaseExecArgs({ signal: deadlineAbort.signal }));
  setTimeout(() => {
    deadlineAbort.abort(new PluginRpcError(RPC_ERRORS.deadlineExceeded, "Plugin request deadline exceeded"));
  }, 10);
  await assert.rejects(deadlinePromise, (err) => err.code === RPC_ERRORS.deadlineExceeded);
  assert.equal(stopCount, 2, "RPC deadline abort must evict pooled entry");

  execHandler = async () => ({ stdout: "fresh-after-deadline", stderr: "", code: 0 });
  const afterDeadline = await transport.exec(createBaseExecArgs());
  assert.equal(afterDeadline.stdout, "fresh-after-deadline");
  assert.equal(dialCount, 3, "next exec after RPC deadline abort must re-dial");

  transport.shutdown();
});

test("premature stop before startPortForward registers retries after registration, cancels hung dial, and allows fresh retry", async () => {
  const sender = { id: 7 };
  let dialCount = 0;
  let firstTunnelId = null;
  const stopCalls = [];
  const registeredTunnels = new Map();

  let resolveDialAtGate;
  const dialAtGate = new Promise((resolve) => { resolveDialAtGate = resolve; });
  let releaseRegistrationGate;
  const registrationGate = new Promise((resolve) => { releaseRegistrationGate = resolve; });
  let resolveFirstDialCancelled;
  const firstDialCancelled = new Promise((resolve) => { resolveFirstDialCancelled = resolve; });

  const portForwardingBridge = {
    async startPortForward(_event, opts, hooks) {
      dialCount += 1;
      if (dialCount === 1) {
        firstTunnelId = opts.tunnelId;
        resolveDialAtGate();
        // Simulate preemption/delay before portForwardingTunnels.set(tunnelId, ...).
        await registrationGate;
        // Now register the tunnel and hang until stopPortForward cancels it.
        return new Promise((resolve) => {
          registeredTunnels.set(opts.tunnelId, () => {
            resolveFirstDialCancelled();
            resolve({ tunnelId: opts.tunnelId, success: false, cancelled: true });
          });
        });
      }
      const conn = createFakeConn();
      registeredTunnels.set(opts.tunnelId, () => {});
      await hooks.bindChannels({
        conn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      });
      return { success: true };
    },
    async stopPortForward(event, { tunnelId }) {
      const cancel = registeredTunnels.get(tunnelId);
      stopCalls.push({ sender: event?.sender, tunnelId, found: Boolean(cancel) });
      if (!cancel) {
        return { tunnelId, success: false, error: "Tunnel not found" };
      }
      registeredTunnels.delete(tunnelId);
      cancel();
      return { tunnelId, success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async (_conn, command) => ({ stdout: `ok:${command}`, stderr: "", code: 0 }),
    measurePing: async () => 5,
    getSender: () => sender,
  });

  const abort1 = new AbortController();
  const p1 = transport.exec(createBaseExecArgs({ command: "first", signal: abort1.signal }));

  await dialAtGate;
  assert.ok(firstTunnelId, "tunnelId must be assigned before gate");
  assert.equal(registeredTunnels.size, 0, "tunnel must not be registered yet");
  assert.equal(transport.pendingDials.size, 1);

  // Last waiter aborts BEFORE startPortForward registers the tunnel.
  abort1.abort(new PluginRpcError(RPC_ERRORS.deadlineExceeded, "Plugin request deadline exceeded"));
  await assert.rejects(p1, (err) => err.code === RPC_ERRORS.deadlineExceeded);
  assert.equal(transport.pendingDials.size, 0, "pendingDials must be cleared immediately");
  assert.ok(stopCalls.length >= 1, "initial stop attempt must have fired");
  assert.equal(stopCalls[0].tunnelId, firstTunnelId);
  assert.equal(stopCalls[0].sender, sender);
  assert.equal(stopCalls[0].found, false, "initial stop before registration must report Tunnel not found");

  // Allow startPortForward to register and begin the hung handshake.
  releaseRegistrationGate();

  // Wait for the retry stop to cancel the newly registered hung dial.
  await Promise.race([
    firstDialCancelled,
    new Promise((_, reject) => setTimeout(() => reject(new Error("Hung dial was not cancelled after registration")), 2_000)),
  ]);

  // Give settlement microtasks / any stale timer a moment to confirm no double-close.
  await new Promise((r) => setTimeout(r, 40));

  const confirmedStopsForFirst = stopCalls.filter((c) => c.tunnelId === firstTunnelId && c.found);
  assert.equal(confirmedStopsForFirst.length, 1, "stopPortForward must succeed once after registration without double-closing");
  assert.equal(registeredTunnels.size, 0, "no zombie tunnel may remain registered");
  assert.equal(transport.pendingDials.size, 0);

  // A later retry must start a fresh dial and succeed without being stopped.
  const res2 = await transport.exec(createBaseExecArgs({ command: "retry" }));
  assert.equal(res2.stdout, "ok:retry");
  assert.equal(dialCount, 2, "retry must start a fresh dial");
  assert.equal(transport.connections.size, 1);
  assert.equal(registeredTunnels.size, 1, "live retry tunnel must remain active");

  transport.shutdown();
});

test("post-return abort stops tunnel after early Tunnel not found on both success and throw", async () => {
  const stopCalls = [];
  const registeredTunnels = new Map();
  let dialCount = 0;

  let resolveGateReached;
  let gateReached;
  let releaseGate;
  let gate;
  let resolveRegistered;
  let registered;
  let mode = "succeed";

  const resetGate = () => {
    gateReached = new Promise((resolve) => { resolveGateReached = resolve; });
    gate = new Promise((resolve) => { releaseGate = resolve; });
    registered = new Promise((resolve) => { resolveRegistered = resolve; });
  };

  const portForwardingBridge = {
    async startPortForward(_event, opts, hooks) {
      dialCount += 1;
      if (mode === "succeed" || mode === "throw") {
        resolveGateReached(opts.tunnelId);
        await gate;
        registeredTunnels.set(opts.tunnelId, () => {});
        resolveRegistered();
        if (mode === "throw") {
          throw new Error("late dial failure");
        }
        const conn = createFakeConn();
        await hooks.bindChannels({
          conn,
          tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
          chainConnections: [],
        });
        return { success: true };
      }
      const conn = createFakeConn();
      registeredTunnels.set(opts.tunnelId, () => {});
      await hooks.bindChannels({
        conn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      });
      return { success: true };
    },
    async stopPortForward(_event, { tunnelId }) {
      const found = registeredTunnels.has(tunnelId);
      stopCalls.push({ tunnelId, found });
      if (!found) {
        return { tunnelId, success: false, error: "Tunnel not found" };
      }
      registeredTunnels.delete(tunnelId);
      return { tunnelId, success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async (_conn, command) => ({ stdout: `ok:${command}`, stderr: "", code: 0 }),
    measurePing: async () => 3,
    getSender: () => ({ id: 2 }),
  });

  // 1) startPortForward resolves { success: true } immediately after an early Tunnel not found.
  resetGate();
  mode = "succeed";
  const abort1 = new AbortController();
  const p1 = transport.exec(createBaseExecArgs({ hostId: "host-a", signal: abort1.signal }));
  const tunnelId1 = await gateReached;
  abort1.abort(new PluginRpcError(RPC_ERRORS.cancelled, "cancelled"));
  await assert.rejects(p1, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopCalls.filter((c) => c.tunnelId === tunnelId1 && !c.found).length, 1);
  releaseGate();
  await registered;

  for (let i = 0; i < 50 && registeredTunnels.has(tunnelId1); i += 1) {
    await new Promise((r) => setTimeout(r, 5));
  }
  assert.equal(registeredTunnels.has(tunnelId1), false, "post-return abort must stop tunnel that succeeded after early not-found");
  assert.equal(stopCalls.filter((c) => c.tunnelId === tunnelId1 && c.found).length, 1);
  assert.equal(transport.connections.size, 0);
  assert.equal(transport.pendingDials.size, 0);

  // 2) startPortForward throws after an early Tunnel not found.
  resetGate();
  mode = "throw";
  const abort2 = new AbortController();
  const p2 = transport.exec(createBaseExecArgs({ hostId: "host-b", signal: abort2.signal }));
  const tunnelId2 = await gateReached;
  abort2.abort(new PluginRpcError(RPC_ERRORS.cancelled, "cancelled"));
  await assert.rejects(p2, (err) => err.code === RPC_ERRORS.cancelled);
  assert.equal(stopCalls.filter((c) => c.tunnelId === tunnelId2 && !c.found).length, 1);
  releaseGate();
  await registered;

  for (let i = 0; i < 50 && registeredTunnels.has(tunnelId2); i += 1) {
    await new Promise((r) => setTimeout(r, 5));
  }
  assert.equal(registeredTunnels.has(tunnelId2), false, "post-throw abort must stop tunnel after early not-found");
  assert.equal(stopCalls.filter((c) => c.tunnelId === tunnelId2 && c.found).length, 1);
  assert.equal(transport.pendingDials.size, 0);

  // 3) Later retry succeeds fresh.
  mode = "normal";
  const res = await transport.exec(createBaseExecArgs({ hostId: "host-a", command: "after-cleanup" }));
  assert.equal(res.stdout, "ok:after-cleanup");
  assert.equal(dialCount, 3);
  assert.equal(transport.connections.size, 1);

  transport.shutdown();
});

test("PluginHostSshExecTransport dials with reuseTransport: false and reconnects cleanly after idle eviction", async () => {
  const observedReuseFlags = [];
  let dialCount = 0;

  const portForwardingBridge = {
    async startPortForward(_event, opts, hooks) {
      dialCount += 1;
      observedReuseFlags.push(opts.reuseTransport);
      const conn = createFakeConn();
      await hooks.bindChannels({
        conn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      });
      return { success: true };
    },
    async stopPortForward(_event, { tunnelId }) {
      return { tunnelId, success: true };
    },
  };

  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async (_conn, command) => ({ stdout: `ok:${command}`, stderr: "", code: 0 }),
    measurePing: async () => 4,
    getSender: () => ({ id: 3 }),
    idleTtlMs: 25,
  });

  const first = await transport.exec(createBaseExecArgs({ command: "poll-1" }));
  assert.equal(first.stdout, "ok:poll-1");
  assert.equal(dialCount, 1);

  // Wait for idle eviction to tear down the pooled connection.
  for (let i = 0; i < 40 && transport.connections.size > 0; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  assert.equal(transport.connections.size, 0, "idle entry should be evicted");

  const second = await transport.exec(createBaseExecArgs({ command: "poll-2" }));
  assert.equal(second.stdout, "ok:poll-2");
  assert.equal(dialCount, 2);
  assert.deepEqual(observedReuseFlags, [false, false]);

  transport.shutdown();
});

test("SSH_EXEC_OPEN_PENDING evicts the wedged pooled connection so the next retry dials fresh", async () => {
  let dialCount = 0;
  let execCalls = 0;
  const portForwardingBridge = {
    async startPortForward(_event, opts, hooks) {
      dialCount += 1;
      const conn = createFakeConn();
      await hooks.bindChannels({
        conn,
        tunnelState: { status: "connecting", tunnelId: opts.tunnelId },
        chainConnections: [],
      });
      return { success: true };
    },
    async stopPortForward(_event, { tunnelId }) {
      return { tunnelId, success: true };
    },
  };
  const transport = new PluginHostSshExecTransport({
    portForwardingBridge,
    execCommand: async (_conn, command) => {
      execCalls += 1;
      if (execCalls === 1) {
        const err = new Error("SSH exec channel open still pending on this connection");
        err.code = "SSH_EXEC_OPEN_PENDING";
        throw err;
      }
      return { stdout: `ok:${command}`, stderr: "", code: 0 };
    },
    measurePing: async () => 2,
    getSender: () => ({ id: 4 }),
  });

  await assert.rejects(
    transport.exec(createBaseExecArgs({ command: "stuck" })),
    (err) => err.code === RPC_ERRORS.unavailable,
  );
  assert.equal(transport.connections.size, 0, "wedged connection must be evicted on SSH_EXEC_OPEN_PENDING");

  const recovered = await transport.exec(createBaseExecArgs({ command: "recovered" }));
  assert.equal(recovered.stdout, "ok:recovered");
  assert.equal(dialCount, 2, "next retry must dial a fresh SSH connection");

  transport.shutdown();
});
