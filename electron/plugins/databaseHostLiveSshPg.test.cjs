"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { randomUUID, randomBytes, createCipheriv, createDecipheriv } = require("node:crypto");
const { EventEmitter } = require("node:events");
const { DatabaseHostLiveSshPgService, LIVE_FEATURE } = require("./databaseHostLiveSshPg.cjs");
const { LiveSshPgAdapter, loadFixtureCredentials } = require("./databaseLiveSshPgAdapter.cjs");
const { PluginSqliteFixtureService, FEATURE, SAVED_FEATURE } = require("./sqliteFixtureService.cjs");
const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
const { PluginSecretStore } = require("./secretStore.cjs");
const tick = () => new Promise(setImmediate);
function fixture(t, options = {}) {
  const records = new Map(); const encryptionKey = randomBytes(32); let loads = 0; let writes = 0;
  // Explicit Node test backend: real authenticated encryption, NOT native safeStorage qualification.
  const secretStore = new PluginSecretStore({ database: {
    privateOwner: (id) => id, getSecretByKey: (id, key) => records.get(`${id}:${key}`),
    getSecretByRef: (id, ref) => [...records.values()].find((r) => r.pluginId === id && r.secretRef === ref),
    upsertSecret: (r) => { writes++; records.set(`${r.pluginId}:${r.key}`, r); },
  }, safeStorage: { isEncryptionAvailable: () => true, getSelectedStorageBackend: () => "test-aes-gcm",
    encryptString: (s) => { const iv = randomBytes(12); const c = createCipheriv("aes-256-gcm", encryptionKey, iv); const data = Buffer.concat([c.update(s), c.final()]); return Buffer.concat([iv, c.getAuthTag(), data]); },
    decryptString: (b) => { const d = createDecipheriv("aes-256-gcm", encryptionKey, b.subarray(0, 12)); d.setAuthTag(b.subarray(12, 28)); return Buffer.concat([d.update(b.subarray(28)), d.final()]).toString(); },
  } });
  let active = 0;
  const adapter = options.adapter ?? { async open({ beforeDial, signal }) {
    await beforeDial(); signal.throwIfAborted(); active++; let closed = false; let onClose;
    return { close() { if (!closed) { closed = true; active--; onClose?.(); } }, isAlive: () => !closed, onClose: (fn) => { onClose = fn; } };
  } };
  const live = new DatabaseHostLiveSshPgService({ secretStore, adapter, loadCredentials: () => { loads++; return options.real ? loadFixtureCredentials() : { privateKey: "unit-key", password: "unit-password" }; }, ...options });
  const identity = { pluginId: "com.netcatty.live-test", pluginVersion: "0.1.0", runtimeId: "runtime-one", runtimeKind: "browser", sourceOwner: "owner-one", sourceId: "source-one", securityPrincipal: "principal", manifest: { features: { optional: [FEATURE, SAVED_FEATURE, LIVE_FEATURE] } } };
  let revoke; let lock; let locked = false; let source = "source-one";
  const service = new PluginSqliteFixtureService({ enabled: true, liveSshPg: live, connectionStore: {},
    getDatabaseHosts: async () => ({ ok: true, hosts: [{ id: "ordinary", hostname: "127.0.0.1", port: 2222, username: "smoketest", password: "never-on-wire" }] }),
    database: { getActivePlugin: () => ({ enabled: true, source: { id: source } }), getRetainedPluginSource: () => ({ id: source }), privateOwner: () => identity.sourceOwner, publicPluginId: () => identity.pluginId },
    runtimeSupervisor: { getRuntimeIdentity: () => identity },
    permissionEngine: { onDidRevoke: (fn) => { revoke = fn; return { dispose() {} }; }, authorize: async (c, d) => { await options.authorize?.(c, d); d.validateBeforeGrant(); } },
    isLocked: () => locked, subscribeLock: (fn) => { lock = fn; },
  });
  const registry = new PluginHostRpcRegistry(); service.register(registry);
  const routes = registry.createRoutes({ ...identity, assertCurrent() {} });
  const call = (name, p = {}) => routes.requestHandlers[`database.${name}`](p, { signal: new AbortController().signal });
  const request = () => ({ hostId: live.metadata().hostId, revision: live.metadata().liveSshPg.revision, openId: randomUUID() });
  t.after(() => service.shutdown());
  return { live, service, adapter, secretStore, identity, request, call, records, active: () => active, loads: () => loads, writes: () => writes,
    open: (r = request()) => call("openHostLiveSshPgFixture", r), cancel: (r) => call("cancelHostLiveSshPgFixture", { openId: r.openId }),
    close: (r) => call("closeHostLiveSshPgSession", { sessionId: r.sessionId }), revoke: () => revoke({ pluginId: identity.pluginId }), lock: () => { locked = true; lock(true); }, swap: () => { source = "source-two"; } };
}
test("metadata-only selection, feature gates, no credential loading, strict wire allowlist", async (t) => {
  const f = fixture(t); const hosts = await f.call("listHostsForDatabase");
  assert.equal(hosts.length, 2); assert.equal(hosts[0].liveSshPg, undefined); assert.equal(hosts[0].tunnelAvailable, false);
  assert.equal(hosts[1].capability, "metadata-only"); assert.equal(hosts[1].tunnelAvailable, false); assert.equal(f.loads(), 0);
  for (const field of ["hostname", "destination", "port", "username", "privateKey", "password", "sql", "pin", "secretRef"]) await assert.rejects(f.open({ ...f.request(), [field]: "forged" }), /contract/);
  f.identity.manifest.features.optional.pop(); await assert.rejects(f.open(), /unavailable/);
  assert.equal((await f.call("listHostsForDatabase")).length, 1); assert.equal(f.loads(), 0);
});
test("open returns proof-bound closeable resource and host-only opaque credentials reused", async (t) => {
  const f = fixture(t); const a = await f.open(); assert.equal(a.code, "LIVE_OK"); assert.equal(a.connected, true); assert.equal(a.fixture, true);
  assert.equal(a.proof.value, 1); assert.equal(f.active(), 1); assert.equal(f.live.sessions.size, 1);
  assert.equal(JSON.stringify(a).includes("unit-"), false);
  assert.equal(f.secretStore.getReference(f.identity.pluginId, "ssh"), undefined);
  assert.throws(() => f.secretStore.resolve(f.identity.pluginId, { kind: "secret", id: a.secretRef, key: "ssh" }), /not found/);
  assert.deepEqual(await f.close(a), { fixture: true, connected: false, closed: true }); await f.close(a);
  const b = await f.open(); assert.equal(a.secretRef, b.secretRef); assert.equal(a.pgSecretRef, b.pgSecretRef);
  assert.equal(f.loads(), 1); assert.equal(f.writes(), 2); await f.close(b); assert.equal(f.active(), 0);
});
test("unknown/stale hosts and metadata revision change after prompt fail before loading", async (t) => {
  const f = fixture(t); assert.equal((await f.open({ ...f.request(), hostId: "ordinary" })).code, "UNKNOWN_HOST");
  assert.equal((await f.open({ ...f.request(), revision: "stale" })).code, "STALE_HOST"); assert.equal(f.loads(), 0);
  const g = fixture(t, { authorize: async () => { const metadata = g.live.metadata(); g.live.metadata = () => ({ ...metadata, liveSshPg: { kind: "fixture", revision: "changed" } }); } });
  assert.equal((await g.open()).code, "STALE_HOST"); assert.equal(g.loads(), 0);
});
test("post-proof metadata/source changes withhold resource and close it", async (t) => {
  for (const change of ["revision", "source"]) {
    const f = fixture(t); const open = f.adapter.open.bind(f.adapter);
    f.adapter.open = async (p) => { const resource = await open(p); if (change === "source") f.swap(); else { const meta = f.live.metadata(); f.live.metadata = () => ({ ...meta, liveSshPg: { kind: "fixture", revision: "changed" } }); } return resource; };
    const result = await f.open(); assert.equal(result.code, change === "revision" ? "STALE_HOST" : "UNAVAILABLE"); assert.equal(result.sessionId, undefined); assert.equal(f.active(), 0);
  }
});
test("cancel while prompting, cancel before dispatch and late auth cannot publish success", async (t) => {
  let resume; const f = fixture(t, { authorize: () => new Promise((r) => { resume = r; }) }); const r = f.request(); const p = f.open(r);
  while (!resume) await tick(); await f.cancel(r); assert.equal((await p).code, "CANCELLED"); resume(); await tick(); assert.equal(f.loads(), 0);
  const early = f.request(); await f.cancel(early); assert.equal((await f.open(early)).code, "CANCELLED");
  let finish; let closed = 0; const g = fixture(t, { adapter: { open: () => new Promise((r) => { finish = r; }) } }); const req = g.request(); const pending = g.open(req);
  while (!finish) await tick(); await g.cancel(req); assert.equal((await pending).code, "CANCELLED");
  finish({ close: () => closed++, isAlive: () => true }); await tick(); assert.equal(closed, 1); assert.equal(g.live.sessions.size, 0);
});
for (const mode of ["cancel", "releaseRuntime", "revoke", "lock", "shutdown", "ttl"]) test(`${mode} cleans a proven session`, async (t) => {
  const f = fixture(t, { sessionMs: mode === "ttl" ? 10 : 30000 }); const r = f.request(); const result = await f.open(r); assert.equal(result.code, "LIVE_OK");
  if (mode === "cancel") await f.cancel(r); else if (mode === "releaseRuntime") f.service.releaseRuntime(f.identity.runtimeId);
  else if (mode === "shutdown") f.service.shutdown(); else if (mode === "ttl") await new Promise((r) => setTimeout(r, 30)); else f[mode]();
  await tick();
  assert.equal(f.active(), 0); assert.equal(f.live.sessions.size, 0);
});
test("session isolation and budgets include retained resources", async (t) => {
  const f = fixture(t); const a = await f.open(); const b = await f.open(); await assert.rejects(f.open(), /budget/);
  await assert.rejects(() => f.live.close({ sessionId: a.sessionId }, { ...f.identity, runtimeId: "other" }), /Unknown/);
  f.live.cancel({ openId: "not-owned" }, { ...f.identity, runtimeId: "other" }); assert.equal(f.active(), 2);
  await f.close(a); await f.close(b); assert.equal(f.active(), 0);
});
test("safeStorage unavailable fails closed, no plaintext fallback", async (t) => {
  const f = fixture(t); f.secretStore.safeStorage = null; assert.equal((await f.open()).code, "UNAVAILABLE"); assert.equal(f.active(), 0);
});
test("adapter cancel during SSH auth destroys client, late ready cannot advance", async () => {
  const ssh = new EventEmitter(); let destroyed = 0; ssh.connect = () => {}; ssh.destroy = () => { destroyed++; };
  const adapter = new LiveSshPgAdapter({ createClient: () => ssh }); const abort = new AbortController();
  const p = adapter.open({ privateKey: "unit-key", password: "unit-password", signal: abort.signal, beforeDial: async () => {} });
  await tick(); abort.abort(); await assert.rejects(p, (e) => e.code === "CANCELLED"); ssh.emit("ready"); assert.equal(destroyed, 1); assert.equal(adapter.active, 0);
});
test("deadline during auth destroys resources", async (t) => {
  let destroyed = 0; const ssh = new EventEmitter(); ssh.connect = () => {}; ssh.destroy = () => { destroyed++; };
  const f = fixture(t, { timeoutMs: 15, adapter: new LiveSshPgAdapter({ createClient: () => ssh }) });
  assert.equal((await f.open()).code, "DEADLINE_EXCEEDED"); await tick(); assert.equal(destroyed, 1); assert.equal(f.live.pending.size, 0);
});
const real = process.env.NETCATTY_TEST_LIVE_SSH_PG === "1";
test("LIVE host API: pinned SSH -> PostgreSQL SELECT 1 -> explicit closed cleanup", { skip: !real }, async (t) => {
  const adapter = new LiveSshPgAdapter(); const f = fixture(t, { real: true, adapter });
  const hosts = await f.call("listHostsForDatabase"); const host = hosts.find((h) => h.liveSshPg);
  const r = await f.open({ hostId: host.hostId, revision: host.liveSshPg.revision, openId: randomUUID() });
  assert.equal(r.code, "LIVE_OK"); assert.deepEqual(r.proof, { query: "SELECT 1", value: 1, pinnedHostKey: true }); assert.equal(adapter.active, 1);
  await f.close(r); await tick(); assert.equal(adapter.active, 0); assert.equal(f.live.sessions.size, 0); assert.equal(f.live.pending.size, 0);
  const again = await f.open(); assert.equal(again.code, "LIVE_OK"); assert.equal(again.secretRef, r.secretRef); await f.close(again);
});
for (const [pin, code] of [["wrong-pin", "HOST_KEY_MISMATCH"], ["", "UNKNOWN_HOST_KEY"]]) test(`LIVE host API: ${code}, no session`, { skip: !real }, async (t) => {
  const adapter = new LiveSshPgAdapter({ pin }); const f = fixture(t, { real: true, adapter }); const r = await f.open();
  assert.equal(r.code, code); assert.equal(r.connected, false); assert.equal(r.sessionId, undefined); assert.equal(adapter.active, 0);
});
test("LIVE host API: wrong SSH credential fails authentication", { skip: !real }, async (t) => {
  const { generateKeyPairSync } = require("node:crypto");
  const badKey = generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey.export({ format: "pem", type: "pkcs1" });
  const adapter = new LiveSshPgAdapter(); const f = fixture(t, { real: true, adapter, loadCredentials: () => ({ ...loadFixtureCredentials(), privateKey: badKey.toString() }) });
  const r = await f.open(); assert.equal(r.code, "AUTH_FAILED"); assert.equal(r.sessionId, undefined); assert.equal(adapter.active, 0);
});
test("LIVE cancel mid-query kills client and destroys forward, suppresses late proof", { skip: !real }, async (t) => {
  const { spawn } = require("node:child_process"); let child; let blocked = false;
  // Real psql/auth/forward/query; delay delivery of the actual fixed-query proof.
  const adapter = new LiveSshPgAdapter({ spawnClient: (...args) => {
    child = spawn(...args); const on = child.stdout.on.bind(child.stdout);
    child.stdout.on = (event, callback) => event === "data" ? on(event, () => { blocked = true; }) : on(event, callback);
    return child;
  } });
  const f = fixture(t, { real: true, adapter }); const req = f.request(); const p = f.open(req);
  while (!blocked) await tick(); await f.cancel(req); assert.equal((await p).code, "CANCELLED");
  await new Promise((resolve) => child.exitCode !== null || child.signalCode !== null ? resolve() : child.once("exit", resolve));
  assert.equal(child.killed, true); assert.equal(adapter.active, 0); assert.equal(f.live.sessions.size, 0);
});


test("LIVE repeated API opens and awaited closes leave no child processes or socket fds", { skip: !real }, async (t) => {
  const fs = require("node:fs");
  const children = () => fs.readFileSync(`/proc/self/task/${process.pid}/children`, "utf8").trim();
  const sockets = () => fs.readdirSync("/proc/self/fd").filter((fd) => { try { return fs.readlinkSync(`/proc/self/fd/${fd}`).startsWith("socket:"); } catch { return false; } }).length;
  await tick(); const beforeChildren = children(); const beforeSockets = sockets();
  const f = fixture(t, { real: true, adapter: new LiveSshPgAdapter() });
  for (let i = 0; i < 3; i++) { const r = await f.open(); assert.equal(r.code, "LIVE_OK"); await f.close(r); }
  await tick(); assert.equal(children(), beforeChildren); assert.equal(sockets(), beforeSockets);
});


test("concurrent close and cancel-close wait for the same resource cleanup", async (t) => {
  const f = fixture(t); const req = f.request(); const result = await f.open(req);
  const s = f.live.sessions.get(result.sessionId); const original = s.resource.close; let finish;
  s.resource.close = () => { original(); return new Promise((resolve) => { finish = resolve; }); };
  await f.cancel(req); let first = false; let second = false;
  const a = f.close(result).then(() => { first = true; }); const b = f.close(result).then(() => { second = true; });
  await tick(); assert.equal(first, false); assert.equal(second, false); assert.equal(f.live.sessions.size, 1);
  finish(); await Promise.all([a, b]); assert.equal(f.live.sessions.size, 0);
});
