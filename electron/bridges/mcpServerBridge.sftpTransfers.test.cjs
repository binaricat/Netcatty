"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { createSftpHandlerApi } = require("./mcpServerBridge/sftpHandlers.cjs");

const params = { sessionId: "ssh", chatSessionId: "chat", localPath: "/local/file", remotePath: "/remote/file" };
const reset = () => new Error("read ECONNRESET");

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

function createHarness({ worker = false, managed = false, timeoutMs = 1000 } = {}) {
  const operations = new Set();
  const h = {
    worker, opens: [], writes: [], closes: [], events: [], ids: 0,
    sessions: new Map(worker ? [] : [[params.sessionId, {}]]),
    identity: { epoch: "worker-1", generation: 1 }, available: true,
    onOpen: async () => ({ sftpId: "handle" }),
    onWrite: async () => ({ bytesTransferred: 12 }),
  };
  const open = (payload) => {
    h.opens.push(payload);
    return h.onOpen(payload);
  };
  const write = (payload) => {
    h.writes.push(payload);
    return h.onWrite(payload);
  };
  const close = (payload) => { h.closes.push(payload); return Promise.resolve(); };
  h.manager = {
    hasOpenSession: () => h.available,
    getSessionWebContentsId: () => 7,
    getPluginSessionBinding: () => h.available ? { ...h.identity } : null,
    request: async (channel, payload) => {
      if (channel === "netcatty:sftp:openForSession") return open(payload);
      if (channel === "netcatty:sftp:close") return close(payload);
      return write(payload);
    },
  };
  h.api = createSftpHandlerApi({
    sessions: h.sessions,
    get terminalWorkerManager() { return worker ? h.manager : null; },
    sftpBridge: {
      openSftpForSession: (_event, payload) => open(payload),
      closeSftp: (_event, payload) => close(payload),
      downloadSftpToLocal: (_event, payload) => write(payload),
      uploadLocalToSftp: (_event, payload) => write(payload),
      writeSftp: (_event, payload) => write(payload),
    },
    transferBridge: managed ? {
      startTransfer: (_event, payload) => write(payload),
      runAdmittedTransfer: async (_event, _payload, _progress, run) => {
        await h.admission;
        return run();
      },
    } : null,
    commandTimeoutMs: timeoutMs,
    createTransferId: () => `transfer-${++h.ids}`,
    reportTransferEvent: (event) => h.events.push(event),
    registerSftpOp: (_chat, _session, cancel) => {
      operations.add(cancel);
      return () => operations.delete(cancel);
    },
  });
  h.cancel = () => Promise.all([...operations].map((cancel) => cancel()));
  h.eventTypes = () => h.events.map(({ type, transferId }) => [type, transferId]);
  return h;
}

for (const worker of [false, true]) {
  const backend = worker ? "worker" : "main";
  for (const method of ["handleSftpDownload", "handleSftpUpload"]) {
    for (const managed of [false, true]) {
      test(`${backend} ${method} deduplicates during open and dispatch (${managed ? "Transfer Center" : "fallback"})`, async () => {
        const h = createHarness({ worker, managed });
        const opening = deferred();
        const writing = deferred();
        const dispatched = deferred();
        h.onOpen = () => opening.promise;
        h.onWrite = () => { dispatched.resolve(); return writing.promise; };
        const first = h.api[method](params);
        const expected = {
          ok: false, code: "TRANSFER_IN_PROGRESS", inProgress: true, transferId: "transfer-1",
          error: "Transfer already in progress (transferId: transfer-1)",
        };
        assert.deepEqual(await h.api[method](params), expected);
        assert.equal(h.ids, 1);
        assert.deepEqual(h.eventTypes(), [["queued", "transfer-1"]]);
        opening.resolve({ sftpId: "handle" });
        await dispatched.promise;
        assert.deepEqual(await h.api[method]({ ...params, chatSessionId: "another-chat" }), expected);
        assert.equal(h.opens.length, 1);
        assert.equal(h.writes.length, 1);
        writing.resolve({ bytesTransferred: 12 });
        assert.equal((await first).ok, true);
        assert.deepEqual(h.eventTypes(), [["queued", "transfer-1"], ["completed", "transfer-1"]]);
        assert.equal(h.closes.length, 1);
        assert.equal((await h.api[method](params)).transferId, "transfer-2");
        assert.equal(h.opens.length, 2);
      });
    }

    test(`${backend} ${method} deduplicates while waiting for transfer admission`, async () => {
      const h = createHarness({ worker, managed: true });
      const admission = deferred();
      h.admission = admission.promise;
      const first = h.api[method](params);
      assert.equal((await h.api[method](params)).transferId, "transfer-1");
      assert.equal(h.opens.length, 0);
      assert.deepEqual(h.eventTypes(), [["queued", "transfer-1"]]);
      admission.resolve();
      await first;
      assert.equal(h.opens.length, 1);
      assert.equal(h.writes.length, 1);
    });

    for (const outcome of ["error", "cancelled", "cancel-open"]) {
      test(`${backend} ${method} releases its active entry after ${outcome}`, async () => {
        const h = createHarness({ worker });
        if (outcome === "cancel-open") {
          const opening = deferred();
          h.onOpen = () => opening.promise;
          const first = h.api[method](params);
          const rejected = assert.rejects(first, /Cancelled/);
          const cancelled = h.cancel();
          opening.resolve({ sftpId: "handle" });
          await cancelled;
          await rejected;
        } else {
          h.onWrite = async () => {
            if (outcome === "error") throw reset();
            return { cancelled: true, error: "Transfer cancelled" };
          };
          if (outcome === "error") await assert.rejects(h.api[method](params), /ECONNRESET/);
          else assert.equal((await h.api[method](params)).cancelled, true);
        }
        assert.equal(h.opens.length, 1);
        assert.equal(h.writes.length, outcome === "cancel-open" ? 0 : 1);
        h.onOpen = async () => ({ sftpId: "fresh-handle" });
        h.onWrite = async () => ({});
        assert.equal((await h.api[method](params)).transferId, "transfer-2");
        assert.equal(h.opens.length, 2);
      });
    }
  }

  test(`${backend} transfer identities include session, direction, and both exact paths`, async () => {
    const h = createHarness({ worker });
    h.sessions.set("other-session", {});
    const writing = deferred();
    h.onWrite = () => writing.promise;
    const requests = [
      h.api.handleSftpDownload(params),
      h.api.handleSftpUpload(params),
      h.api.handleSftpDownload({ ...params, sessionId: "other-session" }),
      h.api.handleSftpDownload({ ...params, localPath: "/local/other" }),
      h.api.handleSftpDownload({ ...params, remotePath: "/remote/other" }),
      h.api.handleSftpDownload({ ...params, localPath: "a:b", remotePath: "c" }),
      h.api.handleSftpDownload({ ...params, localPath: "a", remotePath: "b:c" }),
    ];
    writing.resolve({});
    const results = await Promise.all(requests);
    assert.equal(new Set(results.map((result) => result.transferId)).size, requests.length);
    assert.ok(results.every((result) => result.ok));
    assert.equal(h.opens.length, requests.length);
    assert.equal(h.writes.length, requests.length);
  });

  for (const codeOnly of [false, true]) {
    test(`${backend} retries initial open once for reset ${codeOnly ? "code" : "message"}`, async () => {
      const h = createHarness({ worker });
      h.onOpen = async () => {
        if (h.opens.length === 1) throw codeOnly ? Object.assign(new Error("connection reset"), { code: "ECONNRESET" }) : reset();
        return { sftpId: "retry-handle" };
      };
      let guards = 0;
      assert.equal((await h.api.handleSftpUpload(params, { beforeExecute: () => guards++ })).ok, true);
      assert.equal(h.opens.length, 2);
      assert.equal(h.writes.length, 1);
      assert.equal(h.closes.length, 1);
      assert.equal(guards, 3);
      assert.deepEqual(h.eventTypes(), [["queued", "transfer-1"], ["completed", "transfer-1"]]);
    });
  }

  for (const change of ["changed", "disappeared", "unverifiable"]) {
    test(`${backend} does not retry reset when session is ${change}`, async () => {
      const h = createHarness({ worker });
      if (change === "unverifiable") {
        if (worker) delete h.manager.getPluginSessionBinding;
        else h.sessions.clear();
      }
      h.onOpen = async () => {
        if (change === "changed") {
          if (worker) h.identity.generation++;
          else h.sessions.set(params.sessionId, {});
        } else if (change === "disappeared") {
          if (worker) h.available = false;
          else h.sessions.delete(params.sessionId);
        }
        throw reset();
      };
      await assert.rejects(h.api.handleSftpUpload(params), /ECONNRESET/);
      assert.equal(h.opens.length, 1);
      assert.equal(h.writes.length, 0);
    });
  }

  for (const message of ["Session not found", "Permission denied", "Authentication failed", "Cancelled", "SFTP open timed out", "EPIPE"]) {
    test(`${backend} does not retry non-reset open error: ${message}`, async () => {
      const h = createHarness({ worker });
      h.onOpen = async () => { throw new Error(message); };
      await assert.rejects(h.api.handleSftpUpload(params), { message });
      assert.equal(h.opens.length, 1);
      assert.equal(h.writes.length, 0);
      h.onOpen = async () => ({ sftpId: "fresh-handle" });
      assert.equal((await h.api.handleSftpUpload(params)).ok, true);
    });
  }

  test(`${backend} never attempts a third open`, async () => {
    const h = createHarness({ worker });
    h.onOpen = async () => { throw reset(); };
    await assert.rejects(h.api.handleSftpUpload(params), /ECONNRESET/);
    assert.equal(h.opens.length, 2);
    assert.equal(h.writes.length, 0);
  });

  test(`${backend} never replays a dispatched write that resets`, async () => {
    const h = createHarness({ worker });
    h.onWrite = async () => { throw reset(); };
    await assert.rejects(h.api.handleSftpWrite({ ...params, path: "/file", content: "data" }), /ECONNRESET/);
    assert.equal(h.opens.length, 1);
    assert.equal(h.writes.length, 1);
    assert.equal(h.closes.length, 1);
  });

  test(`${backend} rechecks beforeExecute and cancellation before retry`, async () => {
    for (const cancel of [false, true]) {
      const h = createHarness({ worker });
      h.onOpen = async () => {
        if (cancel) void h.cancel();
        throw reset();
      };
      let guards = 0;
      await assert.rejects(h.api.handleSftpUpload(params, {
        beforeExecute: () => {
          if (++guards === 2 && !cancel) throw new Error("Scope revoked");
        },
      }), cancel ? /Cancelled/ : /Scope revoked/);
      assert.equal(h.opens.length, 1);
      assert.equal(h.writes.length, 0);
    }
  });

  test(`${backend} retry and dispatch use the remaining original timeout budget`, async (t) => {
    let now = 1000;
    t.mock.method(Date, "now", () => now);
    const h = createHarness({ worker, timeoutMs: 100 });
    h.onOpen = async (payload) => {
      if (h.opens.length === 1) {
        assert.equal(payload.timeoutMs, 100);
        now += 30;
        throw reset();
      }
      assert.equal(payload.timeoutMs, 70);
      now += 20;
      return { sftpId: "retry-handle" };
    };
    await h.api.handleSftpUpload(params);
    assert.equal(h.opens.length, 2);
    assert.equal(h.writes[0].timeoutMs, 50);
  });

  test(`${backend} does not retry after its original deadline`, async (t) => {
    let now = 1000;
    t.mock.method(Date, "now", () => now);
    const h = createHarness({ worker, timeoutMs: 100 });
    h.onOpen = async () => { now += 100; throw reset(); };
    await assert.rejects(h.api.handleSftpUpload(params), /timed out/);
    assert.equal(h.opens.length, 1);
    assert.equal(h.writes.length, 0);
    h.onOpen = async () => ({ sftpId: "fresh-handle" });
    assert.equal((await h.api.handleSftpUpload(params)).ok, true);
  });

  test(`${backend} permits one reset retry with timeout disabled`, async () => {
    const h = createHarness({ worker, timeoutMs: 0 });
    h.onOpen = async () => {
      if (h.opens.length === 1) throw reset();
      return { sftpId: "retry-handle" };
    };
    assert.equal((await h.api.handleSftpUpload(params)).ok, true);
    assert.deepEqual(h.opens.map((payload) => payload.timeoutMs), [0, 0]);
  });
}

for (const worker of [false, true]) {
  const backend = worker ? "worker" : "main";

  test(`${backend} bounds a stalled retry by the original deadline and closes a late handle`, async (t) => {
    t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
    const h = createHarness({ worker, timeoutMs: 100 });
    const retrying = deferred();
    const lateOpen = deferred();
    h.onOpen = () => {
      if (h.opens.length === 1) {
        t.mock.timers.tick(30);
        return Promise.reject(reset());
      }
      retrying.resolve();
      return lateOpen.promise;
    };
    const first = h.api.handleSftpUpload(params);
    const rejected = assert.rejects(first, /timed out/);
    await retrying.promise;
    assert.equal(h.opens[1].timeoutMs, 70);
    t.mock.timers.tick(70);
    await rejected;
    assert.equal(Date.now(), 1100);
    assert.equal(h.writes.length, 0);
    lateOpen.resolve({ sftpId: "late-retry-handle" });
    await new Promise(setImmediate);
    assert.equal(h.closes.length, 1);
    assert.equal(h.closes[0].sftpId, "late-retry-handle");
    h.onOpen = async () => ({ sftpId: "fresh-handle" });
    assert.equal((await h.api.handleSftpUpload(params)).transferId, "transfer-2");
  });

  test(`${backend} does not dispatch if the session changes during the retry`, async () => {
    const h = createHarness({ worker });
    h.onOpen = async () => {
      if (h.opens.length === 1) throw reset();
      if (worker) h.identity.generation++;
      else h.sessions.set(params.sessionId, {});
      return { sftpId: "stale-handle" };
    };
    await assert.rejects(h.api.handleSftpUpload(params), /Session changed/);
    assert.equal(h.opens.length, 2);
    assert.equal(h.writes.length, 0);
    assert.equal(h.closes.length, 1);
  });

  test(`${backend} rechecks identity after the retry execution guard`, async () => {
    const h = createHarness({ worker });
    h.onOpen = async () => { throw reset(); };
    let guards = 0;
    await assert.rejects(h.api.handleSftpUpload(params, {
      beforeExecute: () => {
        if (++guards !== 2) return;
        if (worker) h.identity.generation++;
        else h.sessions.set(params.sessionId, {});
      },
    }), /ECONNRESET/);
    assert.equal(h.opens.length, 1);
    assert.equal(h.writes.length, 0);
  });
}

for (const change of ["epoch", "manager", "main-session"]) {
  test(`worker does not retry reset after changing ${change}`, async () => {
    const h = createHarness({ worker: true });
    h.onOpen = async () => {
      if (change === "epoch") h.identity.epoch = "worker-2";
      else if (change === "manager") h.manager = { ...h.manager };
      else h.sessions.set(params.sessionId, {});
      throw reset();
    };
    await assert.rejects(h.api.handleSftpUpload(params), /ECONNRESET/);
    assert.equal(h.opens.length, 1);
    assert.equal(h.writes.length, 0);
  });
}

for (const direction of ["download", "upload"]) {
  test(`MCP sftp_${direction} reports the existing transfer id without claiming completion`, async () => {
    const { registerMcpTools } = require("../capabilities/codegen/mcpToolRegistry.cjs");
    const { listMcpTools } = require("../capabilities/codegen/toolSurfaces.cjs");
    const { buildBuiltinRpcHandlerRegistry } = require("./mcpServerBridge/builtinRpcHandlers.cjs");
    const h = createHarness();
    const registry = buildBuiltinRpcHandlerRegistry({
      [`sftp.${direction}`]: h.api[direction === "download" ? "handleSftpDownload" : "handleSftpUpload"],
    });
    let invoke;
    registerMcpTools({ tool: (_name, _description, _shape, handler) => { invoke = handler; } }, {
      rpcCall: (method, args) => registry.get(method)(args),
      scopeParams: {},
      guardWriteOperation: () => null,
      catalogDescription: (_name, description) => description,
    }, listMcpTools().filter((tool) => tool.mcpTool === `sftp_${direction}`));
    const writing = deferred();
    const entered = deferred();
    h.onWrite = () => { entered.resolve(); return writing.promise; };
    const first = invoke(params);
    await entered.promise;
    const duplicate = await invoke(params);
    assert.equal(duplicate.isError, true);
    assert.match(duplicate.content[0].text, /already in progress.*transfer-1/);
    assert.equal(h.opens.length, 1);
    assert.equal(h.writes.length, 1);
    writing.resolve({});
    assert.equal(JSON.parse((await first).content[0].text).ok, true);
  });
}
