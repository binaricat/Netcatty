"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { randomUUID } = require("node:crypto");
const { DatabaseHostPortProbeService, COMMON_DATABASE_PORTS, probeTcp } = require("./databaseHostPortProbe.cjs");
const tick = () => new Promise(setImmediate);
function fixture(t, options = {}) {
  const calls = []; let active = 0; let peak = 0;
  const service = new DatabaseHostPortProbeService({ tcpProbe: async (p) => {
    calls.push({ hostname: p.hostname, port: p.port }); active++; peak = Math.max(peak, active);
    try { await tick(); return { status: p.port === 5432 ? "open" : "closed", latencyMs: 1 }; } finally { active--; }
  }, ...options });
  let hosts = [{ hostId: "saved", hostname: "127.0.0.1", label: "Saved loopback", port: 2222, username: "smoketest", capability: "metadata-only", tunnelAvailable: false }];
  const context = { pluginId: "fixture.plugin", runtimeId: "runtime", sourceOwner: "owner", sourceId: "source", securityPrincipal: "principal", signal: new AbortController().signal };
  const request = () => ({ hostId: "saved", revision: service.metadata(hosts[0]).portProbe.revision, probeId: randomUUID() });
  const hooks = { authorize: async () => {}, readHosts: async () => hosts, assertActive: async () => {} };
  t.after(() => service.shutdown());
  return { service, calls, peak: () => peak, context, request, hooks, setHosts: (value) => { hosts = value; },
    run: (r = request(), c = context, h = hooks) => service.probe(r, c, h) };
}
test("ordinary metadata selection opens nothing; probe uses exactly the host-owned five ports", async (t) => {
  const f = fixture(t); const r = f.request(); assert.equal(f.calls.length, 0);
  const value = await f.run(r);
  assert.equal(value.code, "PROBE_OK"); assert.equal(value.connected, false); assert.equal(value.synthetic, false);
  assert.deepEqual(f.calls.map((c) => c.port), [5432, 3306, 1433, 27017, 6379]);
  assert.ok(f.calls.every((c) => c.hostname === "127.0.0.1")); assert.equal(f.peak(), 2);
  assert.equal(value.ports[0].status, "open"); assert.equal(value.handleId, undefined);
  assert.equal(f.service.pending.size, 0);
});
test("prepared PostgreSQL TCP fixture: 5432 open, other common database ports closed", { skip: process.env.NETCATTY_TEST_PREPARED_DB_PROBE !== "1" }, async (t) => {
  const f = fixture(t, { tcpProbe: probeTcp }); const r = await f.run();
  assert.equal(r.code, "PROBE_OK"); assert.equal(r.connected, false);
  assert.deepEqual(r.ports.map(({ port, status }) => ({ port, status })), COMMON_DATABASE_PORTS.map(({ port }) => ({ port, status: port === 5432 ? "open" : "closed" })));
  assert.ok(r.ports.every((p) => Number.isInteger(p.latencyMs)));
});
test("unknown ID and stale revision fail before any socket", async (t) => {
  const f = fixture(t);
  assert.equal((await f.run({ ...f.request(), hostId: "forged" })).code, "UNKNOWN_HOST");
  assert.equal((await f.run({ ...f.request(), revision: "stale" })).code, "STALE_HOST");
  assert.equal(f.calls.length, 0);
});
test("hostname replacement during authorization and deletion during probe fail closed", async (t) => {
  const f = fixture(t); const r = f.request();
  assert.equal((await f.run(r, f.context, { ...f.hooks, authorize: async () => { f.setHosts([{ hostId: "saved", hostname: "forged.invalid" }]); } })).code, "STALE_HOST");
  assert.equal(f.calls.length, 0);
  const g = fixture(t, { tcpProbe: async () => { g.setHosts([]); return { status: "open" }; } });
  const result = await g.run(); assert.equal(result.code, "STALE_HOST"); assert.deepEqual(result.ports, []);
});
test("permission failure neither reads host data nor leaks diagnostics", async (t) => {
  const f = fixture(t); let reads = 0;
  const r = await f.run(f.request(), f.context, { ...f.hooks, authorize: async () => { throw new Error("private diagnostic"); }, readHosts: async () => { reads++; return []; } });
  assert.equal(r.code, "UNAVAILABLE"); assert.equal(r.hostname, undefined); assert.equal(reads, 0); assert.equal(f.calls.length, 0);
  assert.equal(JSON.stringify(r).includes("private diagnostic"), false);
});
test("cancel before start, repeated cancel and cross-runtime IDs are isolated", async (t) => {
  const f = fixture(t); const r = f.request(); f.service.cancel(r, f.context); f.service.cancel(r, f.context);
  assert.equal((await f.run(r)).code, "CANCELLED"); assert.equal(f.calls.length, 0);
  assert.equal((await f.run(r, { ...f.context, runtimeId: "other" })).code, "PROBE_OK");
});
test("cancel during authorization suppresses late prompts and sockets", async (t) => {
  const f = fixture(t); let finish; const r = f.request();
  const pending = f.run(r, f.context, { ...f.hooks, authorize: () => new Promise((resolve) => { finish = resolve; }) });
  f.service.cancel(r, f.context); assert.equal((await pending).code, "CANCELLED");
  finish(); await tick(); assert.equal(f.calls.length, 0); assert.equal(f.service.pending.size, 0);
});
for (const method of ["cancel", "releaseRuntime", "revoke", "closeAll", "shutdown", "deadline"]) test(`${method} aborts all socket work and prevents subsequent probes`, async (t) => {
  let started = 0; let stopped = 0;
  const f = fixture(t, { timeoutMs: method === "deadline" ? 30 : 1000, tcpProbe: ({ signal }) => new Promise((resolve) => {
    started++; signal.addEventListener("abort", () => { stopped++; resolve({ status: "open" }); }, { once: true });
  }) });
  const r = f.request(); const pending = f.run(r); while (started < 2) await tick();
  if (method === "cancel") f.service.cancel(r, f.context);
  else if (method !== "deadline") f.service[method](method === "revoke" ? f.context.pluginId : f.context.runtimeId);
  assert.equal((await pending).code, method === "deadline" ? "DEADLINE_EXCEEDED" : "CANCELLED");
  await tick(); assert.equal(started, 2); assert.equal(stopped, 2); assert.equal(f.service.pending.size, 0);
});
test("timeouts remain timeouts; network failures are never called closed", async (t) => {
  const f = fixture(t, { tcpProbe: async () => ({ status: "timeout", latencyMs: 1200 }) });
  assert.ok((await f.run()).ports.every((p) => p.status === "timeout"));
  f.service.tcpProbe = async () => { throw new Error("DNS unavailable"); };
  const r = await f.run(); assert.equal(r.code, "UNAVAILABLE"); assert.deepEqual(r.ports, []);
});
test("operation/replay budgets reject excess requests and cancel frees pending capacity", async (t) => {
  const f = fixture(t); const wait = { ...f.hooks, authorize: () => new Promise(() => {}) };
  const a = f.request(); const b = f.request(); const p = f.run(a, f.context, wait); const q = f.run(b, f.context, wait);
  await assert.rejects(f.run(), /budget/); f.service.cancel(a, f.context); f.service.cancel(b, f.context);
  await Promise.all([p, q]); await assert.rejects(f.run(a), /already used/);
  assert.equal((await f.run()).code, "PROBE_OK");
});
