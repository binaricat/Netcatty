const assert = require("node:assert/strict");
const test = require("node:test");
const { createSftpHandlerApi } = require("./mcpServerBridge/sftpHandlers.cjs");

const params = { sessionId: "ssh", localPath: "/local/sample", remotePath: "/remote/sample" };
const reset = () => new Error("read ECONNRESET");

function fixture(worker, hooks = {}) {
  const events = [];
  const calls = { open: 0, start: 0, close: 0 };
  let cancel;
  let generation = 1;
  const sessions = new Map(worker ? [] : [["ssh", { hostId: "host" }]]);
  const open = async (payload) => {
    calls.open++;
    await hooks.open?.(calls.open, payload);
    return { sftpId: "handle" };
  };
  const start = async () => { calls.start++; return hooks.start?.(); };
  const close = async () => { calls.close++; };
  const api = createSftpHandlerApi({
    sessions,
    terminalWorkerManager: worker ? {
      getSessionWebContentsId: () => 7,
      getPluginSessionBinding: () => ({ epoch: "worker", generation }),
      request: (channel, payload) => ({
        "netcatty:sftp:openForSession": open,
        "netcatty:sftp:close": close,
        "netcatty:transfer:start": start,
      })[channel](payload),
    } : null,
    sftpBridge: { openSftpForSession: (_event, payload) => open(payload), closeSftp: close },
    transferBridge: { startTransfer: start },
    registerSftpOp: (_chat, _session, fn) => { cancel = fn; return () => {}; },
    createTransferId: () => String(events.length),
    reportTransferEvent: ({ type }) => events.push(type),
    commandTimeoutMs: hooks.timeoutMs ?? 1000,
  });
  return {
    api, events, calls, cancel: () => cancel(),
    replace: () => { generation++; if (!worker) sessions.set("ssh", { hostId: "host" }); },
  };
}

for (const worker of [true, false]) {
  const route = worker ? "worker" : "main";
  for (const method of ["handleSftpUpload", "handleSftpDownload"]) {
    test(`${route} ${method} retries one reset before dispatch under the same task`, async () => {
      const f = fixture(worker, {
        open(n, payload) {
          if (n === 1) {
            assert.equal(payload.reuseExactSessionOnly, undefined);
            throw worker ? reset() : Object.assign(new Error("reset"), { code: "ECONNRESET" });
          }
          assert.equal(payload.reuseExactSessionOnly, true);
          assert.ok(payload.timeoutMs > 0 && payload.timeoutMs <= 1000);
        },
      });
      assert.equal((await f.api[method](params)).ok, true);
      assert.deepEqual(f.calls, { open: 2, start: 1, close: 1 });
      assert.deepEqual(f.events, ["queued", "completed"]);
    });

    test(`${route} ${method} rejects overlapping duplicates and releases after completion`, async () => {
      const gate = Promise.withResolvers();
      const f = fixture(worker, { start: () => gate.promise });
      const first = f.api[method](params);
      const duplicate = f.api[method](params);
      gate.resolve();
      await first;
      await assert.rejects(duplicate, /already in progress/);
      assert.deepEqual(f.events, ["queued", "completed"]);
      await f.api[method](params);
      assert.equal(f.calls.start, 2);
    });
  }

  test(`${route} closes the retried handle without dispatch if the session changed while opening`, async () => {
    const f = fixture(worker, {
      open(n) {
        if (n === 1) throw reset();
        if (n === 2) f.replace();
      },
    });
    await assert.rejects(f.api.handleSftpUpload(params), /Session changed/);
    assert.deepEqual(f.calls, { open: 2, start: 0, close: 1 });
    assert.deepEqual(f.events, ["queued", "failed"]);
    assert.equal((await f.api.handleSftpUpload(params)).ok, true);
  });

  test(`${route} does not retry policy failures or replay a dispatched transfer`, async () => {
    const f = fixture(worker, {
      open(n) { if (n === 1) throw new Error("Permission denied"); },
      start() { throw reset(); },
    });
    await assert.rejects(f.api.handleSftpUpload(params), /Permission denied/);
    await assert.rejects(f.api.handleSftpUpload(params), /ECONNRESET/);
    assert.deepEqual(f.calls, { open: 2, start: 1, close: 1 });
  });

  for (const change of ["cancel", "replace", "policy", "repeat"]) {
    test(`${route} open reset respects ${change}`, async () => {
      let allowed = true;
      const f = fixture(worker, {
        async open() {
          if (change === "cancel") await f.cancel();
          if (change === "replace") f.replace();
          if (change === "policy") allowed = false;
          throw reset();
        },
      });
      const pending = f.api.handleSftpUpload(params, {
        beforeExecute() { if (!allowed) throw new Error("Policy changed"); },
      });
      await assert.rejects(pending, change === "policy" ? /Policy changed/ : /Cancelled|ECONNRESET/);
      assert.equal(f.calls.open, change === "repeat" ? 2 : 1);
      assert.equal(f.calls.start, 0);
    });
  }
}

test("the same paths on independent sessions or in opposite directions can overlap", async () => {
  const f = fixture(true);
  await Promise.all([
    f.api.handleSftpUpload(params),
    f.api.handleSftpUpload({ ...params, sessionId: "other" }),
    f.api.handleSftpDownload(params),
  ]);
  assert.equal(f.calls.start, 3);
});

test("a duplicate after the session disappears does not create a failed task", async () => {
  const gate = Promise.withResolvers();
  const started = Promise.withResolvers();
  const f = fixture(true, {
    open(n) { if (n > 1) throw new Error("Session not found"); },
    start() { started.resolve(); return gate.promise; },
  });
  const first = f.api.handleSftpDownload(params);
  await started.promise;
  await assert.rejects(f.api.handleSftpDownload(params), /already in progress/);
  gate.resolve();
  await first;
  assert.deepEqual(f.events, ["queued", "completed"]);
  await assert.rejects(f.api.handleSftpDownload(params), /Session not found/);
  assert.equal(f.calls.open, 2);
});

test("a worker wait timeout does not release an active writer", async () => {
  const gate = Promise.withResolvers();
  const f = fixture(true, { start: () => gate.promise, timeoutMs: 25 });
  await assert.rejects(f.api.handleSftpDownload(params), /timed out/);
  const duplicate = f.api.handleSftpDownload(params);
  gate.resolve();
  await assert.rejects(duplicate, /already in progress/);
  await new Promise((resolve) => setImmediate(resolve));
  await f.api.handleSftpDownload(params);
  assert.equal(f.calls.start, 2);
});
