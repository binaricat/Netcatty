"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { PluginSqliteFixtureService, FEATURE, RESOURCE } = require("./sqliteFixtureService.cjs");
const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
function fixture(t, options = {}) {
  let source = "first"; let revoke; const grants = []; const prompts = [];
  const identity = { pluginId: "com.netcatty.database-test", pluginVersion: "0.1.0", runtimeId: "runtime-one", runtimeKind: "browser", sourceOwner: "owner-first", sourceId: "first", securityPrincipal: "test-principal", manifest: { features: { optional: [FEATURE] } } };
  const service = new PluginSqliteFixtureService({ enabled: options.enabled ?? true,
    database: { getActivePlugin: () => ({ enabled: true, source: { id: source } }), getRetainedPluginSource: () => ({ id: source }), privateOwner: () => `owner-${source}`, publicPluginId: () => identity.pluginId },
    runtimeSupervisor: { getRuntimeIdentity: () => identity },
    permissionEngine: { onDidRevoke: (fn) => { revoke = fn; return { dispose() {} }; }, authorize: async (c, d) => { grants.push(d); await options.authorize?.(c, d); d.validateBeforeGrant(); } },
    dialog: { showMessageBox: async (p) => { prompts.push(p); return options.review ? options.review(p) : { response: 1 }; } },
  });
  const registry = new PluginHostRpcRegistry(); service.register(registry);
  const routes = registry.createRoutes({ ...identity, assertCurrent() {} });
  const call = (method, params = {}, signal = new AbortController().signal) => routes.requestHandlers[`database.${method}`](params, { signal });
  t.after(() => service.shutdown());
  return { service, call, grants, prompts, identity, swap: () => { source = "second"; }, revoke: () => revoke({ pluginId: identity.pluginId }) };
}
async function open(f) { return (await f.call("openFixture")).handleId; }
function query(f, handleId, sql, extra = {}) { return f.call("query", { handleId, sql, parameters: [], mode: "read", ...extra }); }
test("feature disabled and unknown wire fields fail closed", async (t) => {
  const f = fixture(t, { enabled: false }); await assert.rejects(f.call("openFixture"), /unavailable/);
  const g = fixture(t); await assert.rejects(g.call("openFixture", { path: "/tmp/not-allowed" }), /contract/);
  g.identity.manifest.features.optional = []; await assert.rejects(g.call("openFixture"), /negotiated/);
});
test("real SQLite schema, bound reads, row/string budgets and separate reviewed writes", async (t) => {
  const f = fixture(t); const handleId = await open(f);
  const schema = await f.call("readSchema", { handleId }); assert.equal(schema.tables[0].columns[0].primaryKey, true);
  const rows = await query(f, handleId, "SELECT title FROM notes WHERE id = ?", { parameters: [2] });
  assert.deepEqual(rows.rows, [["Disposable fixture review"]]);
  assert.equal((await query(f, handleId, "SELECT * FROM notes", { maxRows: 1 })).truncated, true);
  await query(f, handleId, "UPDATE notes SET title = ? WHERE id = ?", { mode: "write", parameters: ["synthetic updated", 2] });
  assert.equal((await query(f, handleId, "SELECT title FROM notes WHERE id=2")).rows[0][0], "synthetic updated");
  assert.equal(f.prompts.length, 1); assert.match(f.prompts[0].detail, /synthetic updated/);
  assert.ok(f.grants.some((g) => g.permission === "database.query.write"));
  assert.ok(f.grants.every((g) => g.resources[0] === RESOURCE));
});
test("SQLite authorizer blocks writes in read mode, escapes, PRAGMA and trailing statements", async (t) => {
  const f = fixture(t); const id = await open(f);
  for (const sql of ["DELETE FROM notes", "WITH ids AS (SELECT 1) DELETE FROM notes WHERE id IN ids", "PRAGMA user_version", "ATTACH ':memory:' AS other", "SELECT load_extension('anything')", "SELECT randomblob(1000000000)", "SELECT * FROM sqlite_master", "SELECT 1; DELETE FROM notes", "CREATE TABLE escaped(x)", "VACUUM INTO '/tmp/escaped.db'", "SELECT * FROM pragma_table_info('notes')"]) {
    await assert.rejects(query(f, id, sql), /rejected|failed/);
  }
  assert.equal((await query(f, id, "SELECT count(*) FROM notes")).rows[0][0], "3");
});
test("denied exact-write review cannot mutate even when generic write policy allows", async (t) => {
  const f = fixture(t, { review: async () => ({ response: 0 }) }); const id = await open(f);
  await assert.rejects(query(f, id, "DELETE FROM notes", { mode: "write" }), /not approved/);
  assert.equal((await query(f, id, "SELECT count(*) FROM notes")).rows[0][0], "3");
});
test("source swap while authorizing publishes no handle", async (t) => {
  let resume; const f = fixture(t, { authorize: () => new Promise((r) => { resume = r; }) });
  const p = open(f); while (!resume) await new Promise(setImmediate); f.swap(); resume();
  await assert.rejects(p, /binding/); assert.equal(f.service.sessions.size, 0);
});
test("revocation during exact review discards fixture and blocks late execution", async (t) => {
  let resume; const f = fixture(t, { review: () => new Promise((r) => { resume = r; }) }); const id = await open(f);
  const p = query(f, id, "DELETE FROM notes", { mode: "write" }); while (!resume) await new Promise(setImmediate);
  f.revoke(); resume({ response: 1 }); await assert.rejects(p, /policy changed/); assert.equal(f.service.sessions.size, 0);
});
test("deadline, cancellation and runtime cleanup terminate actual worker operations", async (t) => {
  const f = fixture(t); const sql = "WITH RECURSIVE nums(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM nums) SELECT sum(x) FROM nums";
  let id = await open(f); await assert.rejects(query(f, id, sql, { timeoutMs: 50 }), /deadline/); assert.equal(f.service.sessions.size, 0);
  id = await open(f); const pending = query(f, id, sql); await new Promise((r) => setTimeout(r, 20));
  await f.call("cancel", { handleId: id }); await assert.rejects(pending, /closed/);
  id = await open(f); f.service.releaseRuntime(f.identity.runtimeId); await assert.rejects(query(f, id, "SELECT 1"), /Unknown/);
});
test("foreign handles, invalid bindings and concurrent operations are rejected", async (t) => {
  const f = fixture(t); const id = await open(f);
  await assert.rejects(query(f, "foreign", "SELECT 1"), /Unknown/);
  await assert.rejects(query(f, id, "SELECT ?", { parameters: ["x".repeat(2049)] }), /contract/);
  await assert.rejects(query(f, id, "SELECT ?", { parameters: [] }), /failed/);
  const p = query(f, id, "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n) SELECT sum(x) FROM n", { timeoutMs: 50 });
  await new Promise((r) => setTimeout(r, 10)); await assert.rejects(query(f, id, "SELECT 1"), /active/); await assert.rejects(p, /deadline/);
});
test("review binds an immutable SQL/parameter snapshot, closes the owned process", async (t) => {
  let resume; const f = fixture(t, { review: () => new Promise((r) => { resume = r; }) }); const id = await open(f);
  const request = { handleId: id, mode: "write", sql: "UPDATE notes SET title=? WHERE id=?", parameters: ["reviewed value", 1] };
  const p = f.call("query", request); while (!resume) await new Promise(setImmediate);
  request.sql = "DELETE FROM notes"; request.parameters[0] = "changed after review";
  resume({ response: 1 }); await p;
  assert.equal((await query(f, id, "SELECT title FROM notes WHERE id=1")).rows[0][0], "reviewed value");
  const child = f.service.sessions.get(id).worker;
  const exited = new Promise((resolve) => child.once("exit", resolve));
  await f.call("close", { handleId: id }); await exited;
  assert.equal(f.service.sessions.size, 0); assert.ok(child.killed);
});
test("real owner-aware permission engine defaults database access to Ask and Deny overrides Allow", async (t) => {
  const { PluginDatabase } = require("./database.cjs");
  const { PluginPermissionEngine } = require("./permissionEngine.cjs");
  const fs = require("node:fs"); const os = require("node:os"); const path = require("node:path");
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-database-policy-test-"));
  const database = new PluginDatabase(path.join(root, "policy.sqlite")); let decisions = 0;
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const engine = new PluginPermissionEngine({ database, requestDecision: async (r) => { decisions++; return { requestId: r.requestId, decision: "deny" }; } });
  t.after(() => { engine.shutdown(); database.close(); });
  const manifest = { id: "com.netcatty.policy-test", version: "0.1.0", publisher: "netcatty", permissions: { optional: [{ permission: "database.query.read", resources: [RESOURCE] }, { permission: "database.query.write", resources: [RESOURCE] }] } };
  const context = { pluginId: manifest.id, pluginVersion: manifest.version, runtimeId: "test", manifest };
  const descriptor = { permission: "database.query.read", resources: [RESOURCE] };
  assert.equal(engine.getMode(context, descriptor.permission), "ask");
  assert.equal(engine.getMode(context, "database.query.write"), "ask");
  await assert.rejects(engine.authorize(context, descriptor), /not approved|denied/); assert.equal(decisions, 1);
  engine.setMode({ id: manifest.id, manifest }, descriptor.permission, "allow"); await engine.authorize(context, descriptor);
  engine.setMode({ id: manifest.id, manifest }, descriptor.permission, "deny"); await assert.rejects(engine.authorize(context, descriptor), /disabled/);
  await assert.rejects(engine.authorize({ ...context, manifest: { ...manifest, permissions: {} } }, descriptor), /declare/);
});
