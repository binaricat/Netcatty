"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { randomBytes, randomUUID } = require("node:crypto");
const { DatabaseTunnelTestService, SyntheticTunnelAdapter, TunnelFixtureError } = require("./databaseTunnelTest.cjs");
const { PluginSecretStore } = require("./secretStore.cjs");
const tick = () => new Promise(setImmediate);
function fixture(t, options = {}) {
  const records = new Map(); let resolutions = 0; let writes = 0;
  // In-memory encryption stand-in for unit tests only; real safeStorage has its own suite.
  const mask = randomBytes(32);
  const crypt = (bytes) => Buffer.from(bytes).map((byte, index) => byte ^ mask[index % mask.length]);
  const store = new PluginSecretStore({ database: {
    privateOwner: (id) => id,
    getSecretByKey: (id, key) => records.get(`${id}:${key}`),
    getSecretByRef: (id, ref) => [...records.values()].find((r) => r.pluginId === id && r.secretRef === ref),
    upsertSecret: (r) => { writes++; records.set(`${r.pluginId}:${r.key}`, r); },
  }, safeStorage: { isEncryptionAvailable: () => true, getSelectedStorageBackend: () => "test-encrypted",
    encryptString: (s) => crypt(Buffer.from(s)), decryptString: (b) => { resolutions++; return crypt(b).toString(); } } });
  const adapter = options.adapter ?? new SyntheticTunnelAdapter({ delayMs: 0, outcome: options.outcome });
  const service = new DatabaseTunnelTestService({ secretStore: store, adapter, timeoutMs: options.timeoutMs ?? 1000 });
  const context = { pluginId: "fixture.plugin", runtimeId: "runtime-one", sourceOwner: "owner-one", sourceId: "source-one", securityPrincipal: "principal-one", signal: new AbortController().signal };
  const request = () => ({ hostId: service.metadata().hostId, revision: service.metadata().tunnelTest.revision, testId: randomUUID() });
  const callbacks = { authorize: async () => {}, assertActive: async () => {} };
  t.after(() => service.shutdown());
  return { service, adapter, context, request, callbacks, records, writes: () => writes, resolutions: () => resolutions,
    run: (r = request(), c = context, hooks = callbacks) => service.test(r, c, hooks) };
}
test("metadata selection cannot connect, allocate a resource or resolve secrets", (t) => {
  const f = fixture(t); const meta = f.service.metadata();
  assert.equal(meta.capability, "metadata-only"); assert.equal(meta.tunnelAvailable, false);
  assert.equal(meta.tunnelTest.kind, "synthetic"); assert.equal(f.adapter.active, 0);
  assert.equal(f.writes(), 0); assert.equal(f.resolutions(), 0); assert.equal(f.service.pending.size, 0);
});
test("recorded success closes and reconnects with the same opaque SecretStore ref only", async (t) => {
  const f = fixture(t); const first = await f.run(); const second = await f.run();
  assert.equal(first.status, "synthetic-passed"); assert.equal(first.connected, false);
  assert.equal(first.closed, true); assert.equal(first.synthetic, true);
  assert.equal(first.secretRef, second.secretRef); assert.ok(first.secretRef.length >= 16);
  assert.equal(f.writes(), 1); assert.equal(f.resolutions(), 2); assert.equal(f.adapter.active, 0);
  assert.deepEqual(Object.keys(first).sort(), ["closed", "code", "connected", "secretRef", "status", "synthetic"]);
  assert.equal(f.service.pending.size, 0);
});
for (const code of ["AUTH_FAILED", "UNKNOWN_HOST_KEY", "HOST_KEY_MISMATCH"]) test(`${code} is stable, closed, and never returns a handle or plaintext`, async (t) => {
  const f = fixture(t, { outcome: code }); const r = await f.run();
  assert.deepEqual(r, { status: "failed", code, synthetic: true, connected: false, closed: true });
  assert.equal(f.adapter.active, 0); assert.equal(f.service.pending.size, 0);
});
test("arbitrary adapter and secret errors are discarded, including credential bytes", async (t) => {
  let sensitive;
  const f = fixture(t, { adapter: { open: async ({ credential }) => { sensitive = credential; throw new Error(credential); } } });
  const r = await f.run(); assert.equal(r.code, "UNAVAILABLE"); assert.ok(sensitive);
  assert.equal(JSON.stringify(r).includes(sensitive), false);
  f.service.secretStore.resolve = () => { throw new Error(sensitive); };
  assert.deepEqual(await f.run(), r);
});
test("unknown host and stale selection fail before credential resolution", async (t) => {
  const f = fixture(t);
  assert.equal((await f.run({ ...f.request(), hostId: "user-host" })).code, "UNKNOWN_HOST");
  assert.equal((await f.run({ ...f.request(), revision: randomUUID() })).code, "STALE_HOST");
  const stale = await f.run(f.request(), f.context, { ...f.callbacks, authorize: async () => { f.service.revision = randomUUID(); } });
  assert.equal(stale.code, "STALE_HOST"); assert.equal(f.resolutions(), 0);
});
test("abort during authorization prevents credential resolution after a late prompt", async (t) => {
  const f = fixture(t); const abort = new AbortController(); let finish;
  const p = f.run(f.request(), { ...f.context, signal: abort.signal }, { ...f.callbacks, authorize: () => new Promise((r) => { finish = r; }) });
  abort.abort(); assert.equal((await p).code, "CANCELLED"); finish(); await tick();
  assert.equal(f.resolutions(), 0); assert.equal(f.service.pending.size, 0);
});
test("cancel during adapter auth closes a late resource exactly once", async (t) => {
  let finish; let closed = 0;
  const f = fixture(t, { adapter: { open: () => new Promise((r) => { finish = r; }) } });
  const request = f.request(); const p = f.run(request);
  while (!finish) await tick();
  f.service.cancel(request, f.context); f.service.cancel(request, f.context);
  assert.equal((await p).code, "CANCELLED"); assert.equal(f.service.pending.size, 0);
  finish({ close: () => closed++ }); await tick(); assert.equal(closed, 1);
  f.service.cancel(request, f.context); assert.equal(closed, 1);
});
test("cancel overtaking start is remembered and scoped to authenticated identity", async (t) => {
  const f = fixture(t); const r = f.request(); f.service.cancel(r, f.context);
  assert.equal((await f.run(r)).code, "CANCELLED"); assert.equal(f.resolutions(), 0);
  assert.equal((await f.run(r, { ...f.context, runtimeId: "runtime-two" })).code, "SYNTHETIC_OK");
  assert.equal((await f.run(r, { ...f.context, sourceOwner: "owner-two", pluginId: "other.plugin" })).code, "SYNTHETIC_OK");
});
test("revision change or runtime invalidation after adapter open cleans up", async (t) => {
  for (const mode of ["revision", "identity"]) {
    const f = fixture(t); let calls = 0;
    const r = await f.run(f.request(), f.context, { ...f.callbacks, assertActive: async () => {
      if (++calls === 2) { if (mode === "revision") f.service.revision = randomUUID(); else throw new Error("Runtime retired"); }
    } });
    assert.equal(r.code, mode === "revision" ? "STALE_HOST" : "UNAVAILABLE"); assert.equal(f.adapter.active, 0);
  }
});
test("abort at post-open validation closes an already acquired resource", async (t) => {
  const f = fixture(t); let calls = 0; let finish; const r = f.request();
  const p = f.run(r, f.context, { ...f.callbacks, assertActive: async () => { if (++calls === 2) await new Promise((resolve) => { finish = resolve; }); } });
  while (!finish) await tick(); assert.equal(f.adapter.active, 1);
  f.service.cancel(r, f.context); assert.equal((await p).code, "CANCELLED"); assert.equal(f.adapter.active, 0);
  finish(); await tick(); assert.equal(f.adapter.active, 0);
});
for (const method of ["releaseRuntime", "revoke", "closeAll", "shutdown"]) test(`${method} aborts pending auth and cleanup remains idempotent`, async (t) => {
  const f = fixture(t, { adapter: new SyntheticTunnelAdapter({ delayMs: 500 }) }); const p = f.run(); await tick();
  f.service[method](method === "revoke" ? f.context.pluginId : f.context.runtimeId);
  assert.equal((await p).code, "CANCELLED"); assert.equal(f.adapter.active, 0); assert.equal(f.service.pending.size, 0);
  f.service[method](method === "revoke" ? f.context.pluginId : f.context.runtimeId);
});
test("deadline bounds adapter auth and repeated test IDs cannot reopen", async (t) => {
  const f = fixture(t, { adapter: new SyntheticTunnelAdapter({ delayMs: 100 }), timeoutMs: 5 }); const r = f.request();
  assert.equal((await f.run(r)).code, "DEADLINE_EXCEEDED"); assert.equal(f.adapter.active, 0);
  await assert.rejects(f.run(r), /already used/);
});
test("untrusted diagnostic-like fixture codes cannot cross the result boundary", async (t) => {
  const f = fixture(t, { adapter: { open() { throw new TunnelFixtureError("not-allowlisted"); } } });
  assert.equal((await f.run()).code, "UNAVAILABLE");
});

test("adapter cleanup errors never expose bytes or claim successful cleanup", async (t) => {
  let sensitive;
  const f = fixture(t, { adapter: { async open({ credential }) {
    sensitive = credential;
    return { close() { throw new Error(credential); } };
  } } });
  const r = await f.run();
  assert.deepEqual(r, { status: "failed", code: "UNAVAILABLE", synthetic: true, connected: false, closed: false });
  assert.equal(JSON.stringify(r).includes(sensitive), false); assert.equal(f.service.pending.size, 0);
});
test("pending resource budgets reject excess work and remain usable after cancellation", async (t) => {
  const f = fixture(t, { adapter: new SyntheticTunnelAdapter({ delayMs: 100 }) });
  const one = f.request(); const two = f.request(); const p1 = f.run(one); const p2 = f.run(two);
  await assert.rejects(f.run(), /budget/);
  f.service.cancel(one, f.context); f.service.cancel(two, f.context);
  assert.equal((await p1).code, "CANCELLED"); assert.equal((await p2).code, "CANCELLED");
  assert.equal((await f.run()).code, "SYNTHETIC_OK"); assert.equal(f.adapter.active, 0);
});
