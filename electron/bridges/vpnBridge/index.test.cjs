"use strict";

const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const test = require("node:test");
const { registerHandlers, registerWorkerHandlers } = require("./index.cjs");

test("VPN subscriptions clear statuses on worker exit and receive the new pool snapshot", async () => {
  const updates = [];
  const sender = Object.assign(new EventEmitter(), {
    id: 42,
    send(channel, payload) {
      assert.equal(channel, "netcatty:vpn:status");
      updates.push(payload);
    },
  });
  let workerHandlers;
  let onStarted;
  let onExit;
  const workerManager = {
    isRunning: () => Boolean(workerHandlers),
    onWorkerStarted: (callback) => { onStarted = callback; },
    onWorkerExit: (callback) => { onExit = callback; },
    async request(channel, payload, { webContentsId }) {
      assert.equal(webContentsId, sender.id);
      return workerHandlers.get(channel)({ sender }, payload);
    },
  };

  const mainHandlers = new Map();
  registerHandlers({ handle: mainHandlers.set.bind(mainHandlers) }, { terminalWorkerManager: workerManager });
  const subscribe = mainHandlers.get("netcatty:vpn:subscribe");
  assert.deepEqual(await subscribe({ sender }), []);
  assert.deepEqual(updates, [[]]);

  const startWorker = (statuses) => {
    workerHandlers = new Map();
    const pool = Object.assign(new EventEmitter(), { listStatuses: () => statuses });
    registerWorkerHandlers({ handle: workerHandlers.set.bind(workerHandlers) }, pool);
    onStarted();
    return pool;
  };

  const connected = { profileId: "work", state: "connected", activeSessions: 1 };
  const pool = startWorker([connected]);
  const updated = { ...connected, activeSessions: 2 };
  pool.emit("status", updated);
  assert.deepEqual(updates.slice(-2), [[connected], updated]);

  workerHandlers = null;
  onExit();
  assert.deepEqual(updates.at(-1), []);
  assert.equal(await mainHandlers.get("netcatty:vpn:disconnect")({ sender }, { profileId: "work" }), null);

  startWorker([]);
  assert.deepEqual(updates, [[], [connected], updated, [], []]);
});
