"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { PluginSqliteFixtureService, FEATURE, RESOURCE } = require("./sqliteFixtureService.cjs");
const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
const fs = require("node:fs");
const { setTimeout: delay } = require("node:timers/promises");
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

const endlessSql = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n) SELECT sum(x) FROM n";
const linuxOnly = { skip: process.platform !== "linux", timeout: 15000 };
function processUsage(child) {
  // /proc stat fields 14/15 are user/system ticks; comm can contain spaces.
  const stat = fs.readFileSync(`/proc/${child.pid}/stat`, "utf8");
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  const status = fs.readFileSync(`/proc/${child.pid}/status`, "utf8");
  return { ticks: Number(fields[11]) + Number(fields[12]), rssKiB: Number(status.match(/VmRSS:\s+(\d+)/)?.[1] ?? 0) };
}
async function waitForCpu(child, baseline) {
  const until = Date.now() + 2000;
  while (Date.now() < until) {
    const usage = processUsage(child);
    if (usage.ticks >= baseline.ticks + 3) return usage;
    await delay(10);
  }
  assert.fail("SQLite child did not consume CPU before cancellation");
}
function observeExit(child) {
  return new Promise((resolve) => child.once("exit", (code, signal) => resolve({ code, signal })));
}
async function assertReaped(t, child, exited, started) {
  const exit = await exited;
  assert.deepEqual(exit, { code: null, signal: "SIGKILL" });
  assert.equal(fs.existsSync(`/proc/${child.pid}`), false, "worker must be reaped, not a zombie");
  assert.throws(() => process.kill(child.pid, 0), { code: "ESRCH" });
  t.diagnostic(JSON.stringify({ pid: child.pid, ...exit, reaped: true, elapsedMs: Date.now() - started }));
}
async function assertFresh(f, oldId) {
  assert.equal(f.service.sessions.size, 0);
  await assert.rejects(query(f, oldId, "SELECT 1"), /Unknown/);
  const fresh = await open(f);
  assert.equal((await query(f, fresh, "SELECT count(*) FROM notes")).rows[0][0], "3");
  await f.call("close", { handleId: fresh });
}

test("Linux default deadline kills a CPU-active SQLite process and reaps it", linuxOnly, async (t) => {
  const f = fixture(t); const id = await open(f); const session = f.service.sessions.get(id);
  const child = session.worker; const baseline = processUsage(child); const exited = observeExit(child); const started = Date.now();
  const rejected = assert.rejects(query(f, id, endlessSql), /deadline/);
  t.diagnostic(JSON.stringify({ baseline, active: await waitForCpu(child, baseline) }));
  await rejected;
  assert.ok(Date.now() - started >= 2900, "exercise the actual default 3-second deadline");
  await assertReaped(t, child, exited, started);
  assert.ok(Date.now() - started < 6000, "deadline must stop native execution promptly");
  assert.equal(session.pending, null);
  assert.equal(session.reviewing, false);
  await assertFresh(f, id);
});

test("Linux explicit cancel and RPC abort kill active native queries, reap and discard writes", linuxOnly, async (t) => {
  const f = fixture(t);
  for (const kind of ["cancel", "abort"]) {
    const id = await open(f);
    await query(f, id, "DELETE FROM notes WHERE id=1", { mode: "write" });
    const session = f.service.sessions.get(id); const child = session.worker; const baseline = processUsage(child);
    const exited = observeExit(child); const controller = new AbortController();
    const rejected = assert.rejects(f.call("query", { handleId: id, sql: endlessSql, parameters: [], mode: "read" }, controller.signal), /closed|cancelled/);
    t.diagnostic(JSON.stringify({ kind, baseline, active: await waitForCpu(child, baseline) }));
    const started = Date.now();
    if (kind === "cancel") await f.call("cancel", { handleId: id }); else controller.abort();
    await rejected; await assertReaped(t, child, exited, started);
    assert.ok(Date.now() - started < 2000);
    assert.equal(session.pending, null); assert.equal(session.reviewing, false);
    await assertFresh(f, id);
  }
});

test("Linux malformed-query/cancel race settles once and leaves no process or session", linuxOnly, async (t) => {
  const f = fixture(t);
  for (let attempt = 0; attempt < 3; attempt++) {
    const id = await open(f); const session = f.service.sessions.get(id); const child = session.worker;
    const exited = observeExit(child); const started = Date.now();
    const rejected = assert.rejects(query(f, id, "SELECT " + "(".repeat(4000)), /closed|rejected|failed/);
    // Wait for the IPC send, not a synthetic worker or mocked SQL delay. SQLite
    // may reject this malformed input before cancel reaches the host.
    while (!session.pending && Date.now() - started < 1000) await Promise.resolve();
    assert.ok(session.pending);
    await f.call("cancel", { handleId: id }); await rejected;
    await assertReaped(t, child, exited, started);
    assert.equal(session.pending, null); assert.equal(session.reviewing, false);
    await assertFresh(f, id);
  }
});

test("oversized SQL, bindings and total requests reject before worker dispatch without state loss", async (t) => {
  const f = fixture(t); const id = await open(f); const session = f.service.sessions.get(id);
  const sent = []; const send = session.worker.send.bind(session.worker);
  session.worker.send = (...args) => { sent.push(args[0]); return send(...args); };
  const cases = [
    { sql: "SELECT 1 --" + "x".repeat(8192) },
    { sql: "SELECT 1 --" + "\u4e2d".repeat(2800) },
    { sql: "SELECT ?", parameters: ["x".repeat(2049)] },
    { sql: "SELECT 1", parameters: Array(33).fill(1) },
    { sql: "SELECT 1", parameters: Array(8).fill("x".repeat(2048)) },
  ];
  for (const request of cases) {
    const before = sent.length;
    await assert.rejects(query(f, id, request.sql, request), /contract|exceeds/);
    assert.equal(sent.length, before, "invalid request must not reach the process");
    assert.equal(session.pending, null); assert.ok(!session.reviewing);
    assert.equal((await query(f, id, "SELECT count(*) FROM notes")).rows[0][0], "3");
  }
  const prefix = "SELECT 1 --";
  assert.deepEqual((await query(f, id, prefix + "x".repeat(8192 - prefix.length))).rows, [["1"]]);
});

test("malformed SQL and oversized result columns reject; previews stay bounded and reusable", async (t) => {
  const f = fixture(t); const id = await open(f); const session = f.service.sessions.get(id);
  for (const sql of ["SELECT FROM notes", "SELECT " + "(".repeat(4000), "SELECT " + Array(33).fill("1").join(",")]) {
    await assert.rejects(query(f, id, sql), /rejected|failed/);
    assert.equal(session.pending, null); assert.equal(session.reviewing, false);
    assert.equal((await query(f, id, "SELECT count(*) FROM notes")).rows[0][0], "3");
  }
  const manyRows = await query(f, id, "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<200) SELECT x FROM n");
  assert.equal(manyRows.rows.length, 100); assert.equal(manyRows.truncated, true);
  const wideSql = "WITH RECURSIVE n(x,txt) AS (SELECT 1,? UNION ALL SELECT x+1,txt FROM n WHERE x<20) SELECT " + Array(32).fill("txt").join(",") + " FROM n";
  for (const text of ["x".repeat(2048), "\u4e2d".repeat(2048)]) {
    const result = await query(f, id, wideSql, { parameters: [text] });
    assert.equal(result.truncated, true);
    assert.equal(result.rows.length, text[0] === "x" ? 1 : 0);
    assert.ok(Buffer.byteLength(JSON.stringify(result.rows)) <= 96 * 1024);
  }
  const longCell = await query(f, id, "SELECT ? || ? AS value", { parameters: ["x".repeat(2048), "y".repeat(2048)] });
  assert.equal(longCell.truncated, true); assert.equal(longCell.rows[0][0].length, 2048);
  assert.equal(session.pending, null); assert.equal(session.reviewing, false);
  assert.equal((await query(f, id, "SELECT count(*) FROM notes")).rows[0][0], "3");
});
