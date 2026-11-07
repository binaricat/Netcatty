"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { PluginSqliteFixtureService, FEATURE, FILE_FEATURE, WAL_FEATURE, SAVED_FEATURE, RESOURCE, FILE_RESOURCE } = require("./sqliteFixtureService.cjs");
const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
const fs = require("node:fs");
const { setTimeout: delay } = require("node:timers/promises");
function fixture(t, options = {}) {
  let source = options.source ?? "first"; let revoke; const grants = []; const prompts = [];
  const identity = { pluginId: "com.netcatty.database-test", pluginVersion: "0.1.0", runtimeId: "runtime-one", runtimeKind: "browser", sourceOwner: `owner-${source}`, sourceId: source, securityPrincipal: "test-principal", manifest: { features: { optional: [FEATURE, FILE_FEATURE, SAVED_FEATURE, ...(options.wal ? [WAL_FEATURE] : [])] } } };
  const service = new PluginSqliteFixtureService({ portProbes: options.portProbes, tunnelTests: options.tunnelTests, connectionStore: options.connectionStore, secretStore: options.secretStore, getDatabaseHosts: options.getDatabaseHosts, enabled: options.enabled ?? true,
    database: { getActivePlugin: () => ({ enabled: true, source: { id: source } }), getRetainedPluginSource: () => ({ id: source }), privateOwner: () => `owner-${source}`, publicPluginId: () => identity.pluginId },
    runtimeSupervisor: { getRuntimeIdentity: () => identity },
    permissionEngine: { onDidRevoke: (fn) => { revoke = fn; return { dispose() {} }; }, authorize: async (c, d) => { grants.push(d); await options.authorize?.(c, d); d.validateBeforeGrant(); } },
    getInteractionWindow: options.getInteractionWindow,
    dialog: { showOpenDialog: options.choose, showMessageBox: async (p) => { prompts.push(p); return options.review ? options.review(p) : { response: 1 }; } },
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

// M2 files are generated only inside the fixed evidence gate. Never user databases.
const { DatabaseSync } = require("node:sqlite");
const { randomUUID } = require("node:crypto");
const { FIXTURE_DIRECTORY, MULTITABLE_FIXTURE_DIRECTORY } = require("./sqliteFileIdentity.cjs");
function disposableFile(t, directory = FIXTURE_DIRECTORY, sql = "CREATE TABLE notes(id INTEGER PRIMARY KEY, title TEXT, status TEXT); INSERT INTO notes VALUES(1,'File fixture','open');") {
  fs.mkdirSync(directory, { recursive: true });
  const file = `${directory}/test-${randomUUID()}.sqlite`;
  const db = new DatabaseSync(file);
  db.exec(sql); db.close();
  t.after(() => { for (const suffix of ["", "-wal", "-shm", "-journal", ".old"]) fs.rmSync(file + suffix, { force: true }); });
  return file;
}
const chooseFile = (file) => async () => ({ canceled: false, filePaths: [file] });
const fileRequest = (opened) => ({ handleId: opened.handleId, revision: opened.revision });
function fileQuery(f, opened, sql = "SELECT title FROM notes WHERE id = ?", extra = {}) {
  return f.call("query", { ...fileRequest(opened), sql, parameters: [1], mode: "read", ...extra });
}
test("Linux chooser returns opaque revision; real file read/close stays read-only and memory remains usable", linuxOnly, async (t) => {
  const file = disposableFile(t); const before = fs.readFileSync(file); let dialog;
  const f = fixture(t, { choose: async (options) => { dialog = options; return chooseFile(file)(); } });
  const opened = await f.call("openSqliteFile");
  assert.deepEqual(Object.keys(opened).sort(), ["engine", "fixture", "handleId", "label", "readOnly", "revision"]);
  assert.equal(opened.readOnly, true); assert.equal(JSON.stringify(opened).includes(file), false);
  assert.deepEqual(dialog.properties, ["openFile"]); assert.equal(dialog.defaultPath, FIXTURE_DIRECTORY);
  assert.deepEqual((await fileQuery(f, opened)).rows, [["File fixture"]]);
  assert.equal((await f.call("readSchema", fileRequest(opened))).tables[0].name, "notes");
  await assert.rejects(fileQuery(f, opened, "DELETE FROM notes", { parameters: [], mode: "write" }), /read-only/);
  for (const sql of ["DELETE FROM notes", "PRAGMA query_only=OFF", "ATTACH ':memory:' AS escape", "SELECT * FROM sqlite_master", "SELECT load_extension('no')"]) {
    await assert.rejects(fileQuery(f, opened, sql, { parameters: [] }), /rejected|failed/);
  }
  assert.equal(f.prompts.length, 0); assert.ok(f.grants.every((g) => g.resources[0] === FILE_RESOURCE));
  const child = f.service.sessions.get(opened.handleId).worker; const exited = observeExit(child);
  await f.call("close", fileRequest(opened)); await assertReaped(t, child, exited, Date.now());
  await assert.rejects(fileQuery(f, opened), /Unknown/);
  assert.deepEqual(fs.readFileSync(file), before);
  for (const suffix of ["-wal", "-shm", "-journal"]) assert.equal(fs.existsSync(file + suffix), false);
  const memory = await open(f); assert.equal((await query(f, memory, "SELECT count(*) FROM notes")).rows[0][0], "3");
});
test("Linux chooser cancellation, feature gate, injected path and dialog failure leave no session", linuxOnly, async (t) => {
  let count = 0;
  const f = fixture(t, { choose: async () => { count++; return { canceled: true, filePaths: [] }; } });
  assert.equal(await f.call("openSqliteFile"), null); assert.equal(f.grants.length, 0); assert.equal(f.service.sessions.size, 0);
  await assert.rejects(f.call("openSqliteFile", { path: `${FIXTURE_DIRECTORY}/invented.db` }), /contract/); assert.equal(count, 1);
  f.identity.manifest.features.optional = [FEATURE]; await assert.rejects(f.call("openSqliteFile"), /unavailable/); assert.equal(count, 1);
  const g = fixture(t, { choose: async () => { throw new Error("Dialog unavailable"); } });
  await assert.rejects(g.call("openSqliteFile"), /Dialog unavailable/); assert.equal(g.service.sessions.size, 0);
});
test("Linux chooser revalidates source and permission revocation after native dialog", linuxOnly, async (t) => {
  const file = disposableFile(t);
  for (const change of ["swap", "revoke"]) {
    let resume; const f = fixture(t, { choose: () => new Promise((r) => { resume = r; }) });
    const pending = f.call("openSqliteFile"); while (!resume) await new Promise(setImmediate);
    f[change](); resume({ canceled: false, filePaths: [file] });
    await assert.rejects(pending, /binding|policy changed/); assert.equal(f.service.sessions.size, 0);
  }
});
test("Linux chooser rejects symlinks, hardlinks, outside paths, wrong extensions and dangling sidecars", linuxOnly, async (t) => {
  const file = disposableFile(t); const other = disposableFile(t);
  fs.unlinkSync(other); fs.symlinkSync(file, other);
  const f = fixture(t, { choose: chooseFile(other) }); await assert.rejects(f.call("openSqliteFile"), /regular disposable/);
  fs.unlinkSync(other); fs.linkSync(file, other);
  await assert.rejects(f.call("openSqliteFile"), /regular disposable/); fs.unlinkSync(other);
  fs.symlinkSync("/nonexistent-disposable-target", file + "-shm");
  const g = fixture(t, { choose: chooseFile(file) }); await assert.rejects(g.call("openSqliteFile"), /regular disposable/);
  for (const invalid of ["/workspace/agent-tools/database/m2-chooser/outside.db", file + ".txt"]) {
    const h = fixture(t, { choose: chooseFile(invalid) }); await assert.rejects(h.call("openSqliteFile"), /regular disposable/);
  }
  assert.equal(f.service.sessions.size + g.service.sessions.size, 0);
});
test("Linux chooser rejects a replacement or symlink swapped during approval", linuxOnly, async (t) => {
  for (const link of [false, true]) {
    const file = disposableFile(t); const replacement = disposableFile(t);
    const f = fixture(t, { choose: chooseFile(file), authorize: () => {
      fs.renameSync(file, file + ".old");
      if (link) fs.symlinkSync(replacement, file); else fs.copyFileSync(replacement, file);
    } });
    await assert.rejects(f.call("openSqliteFile"), /stale/); assert.equal(f.service.sessions.size, 0);
  }
});
test("Linux worker independently rejects a swap after host preflight and reaps failed open", linuxOnly, async (t) => {
  const file = disposableFile(t); const f = fixture(t, { choose: chooseFile(file) });
  const run = f.service.run.bind(f.service); let child; let exited;
  f.service.run = (session, ...args) => {
    child = session.worker; exited = observeExit(child);
    const send = child.send.bind(child);
    child.send = (message) => { fs.renameSync(file, file + ".old"); fs.copyFileSync(file + ".old", file); return send(message); };
    return run(session, ...args);
  };
  await assert.rejects(f.call("openSqliteFile"), /stale/);
  await assertReaped(t, child, exited, Date.now()); assert.equal(f.service.sessions.size, 0);
});
test("Linux file revisions and owners reject stale callers; changed/deleted files invalidate sessions", linuxOnly, async (t) => {
  for (const change of ["replace", "delete", "content"]) {
    const file = disposableFile(t); const f = fixture(t, { choose: chooseFile(file) }); const opened = await f.call("openSqliteFile");
    for (const revision of [undefined, "wrong"]) await assert.rejects(f.call("readSchema", { handleId: opened.handleId, ...(revision ? { revision } : {}) }), /revision/);
    const owner = f.service.sessions.get(opened.handleId).owner;
    assert.throws(() => f.service.get(opened.handleId, { ...owner, runtimeId: "foreign" }, opened.revision), /Unknown/);
    if (change === "content") { const db = new DatabaseSync(file); db.exec("UPDATE notes SET title='changed'"); db.close(); }
    else { fs.renameSync(file, file + ".old"); if (change === "replace") fs.copyFileSync(file + ".old", file); }
    await assert.rejects(fileQuery(f, opened), /stale/); assert.equal(f.service.sessions.size, 0);
    await assert.rejects(fileQuery(f, opened), /Unknown/);
  }
});
test("Linux WAL/SHM and rollback journal are explicitly gated, including sidecars appearing after open", linuxOnly, async (t) => {
  const file = disposableFile(t); const writer = new DatabaseSync(file);
  writer.exec("PRAGMA journal_mode=WAL; INSERT INTO notes VALUES(2,'WAL fixture','open')");
  assert.ok(fs.existsSync(file + "-wal")); assert.ok(fs.existsSync(file + "-shm"));
  const f = fixture(t, { choose: chooseFile(file) });
  try { await assert.rejects(f.call("openSqliteFile"), /regular disposable/); } finally { writer.close(); }
  // Checkpointed WAL-header files also remain gated: SQLite could create sidecars.
  await assert.rejects(f.call("openSqliteFile"), /regular disposable/);
  const rollback = disposableFile(t); const g = fixture(t, { choose: chooseFile(rollback) });
  const opened = await g.call("openSqliteFile"); fs.writeFileSync(rollback + "-journal", "disposable sentinel");
  await assert.rejects(fileQuery(g, opened), /stale/); assert.equal(g.service.sessions.size, 0);
});
test("Linux exclusive lock fails promptly and a fresh read succeeds after unlock", linuxOnly, async (t) => {
  const file = disposableFile(t);
  // Locks must belong to another process: closing any fd for the same inode in
  // this test process would release its POSIX locks during host identity checks.
  const { spawn } = require("node:child_process");
  const writer = spawn(process.execPath, ["-e", `
    const db = new (require("node:sqlite").DatabaseSync)(process.argv[1]);
    db.exec("BEGIN EXCLUSIVE"); process.send("locked");
    process.once("message", () => { db.exec("ROLLBACK"); db.close(); process.exit(0); });
  `, file], { stdio: ["ignore", "ignore", "ignore", "ipc"] });
  t.after(() => { if (writer.exitCode === null) writer.kill("SIGKILL"); });
  const writerExit = observeExit(writer);
  await new Promise((resolve, reject) => { writer.once("message", resolve); writer.once("error", reject); writer.once("exit", () => reject(new Error("Lock holder exited early"))); });
  const f = fixture(t, { choose: chooseFile(file) }); const started = Date.now();
  try { await assert.rejects(f.call("openSqliteFile"), /stale|unavailable/); }
  finally { writer.send("release"); await writerExit; }
  const elapsed = Date.now() - started; assert.ok(elapsed >= 80 && elapsed < 2000, `busy timeout: ${elapsed} ms`);
  t.diagnostic(JSON.stringify({ busyOpenMs: elapsed })); assert.equal(f.service.sessions.size, 0);
  const opened = await f.call("openSqliteFile"); assert.deepEqual((await fileQuery(f, opened)).rows, [["File fixture"]]);
  await f.call("close", fileRequest(opened));
});

// M3 persistence tests use disposable app state and synthetic credentials only.
const { DatabaseConnectionStore } = require("./databaseConnectionStore.cjs");
const path = require("node:path");
const os = require("node:os");
function savedStore(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "database-saved-test-"));
  t.after(() => fs.rmSync(root, { force: true, recursive: true }));
  const file = path.join(root, "database-connections.json");
  return { root, file, connectionStore: new DatabaseConnectionStore(file) };
}
const connectionMeta = { name: "Synthetic connection", color: "blue" };
const commerceSql = `
  CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
  CREATE TABLE products(id INTEGER PRIMARY KEY, price INTEGER NOT NULL);
  CREATE TABLE orders(id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL, status TEXT NOT NULL);
  CREATE TABLE order_items(order_id INTEGER, product_id INTEGER, quantity INTEGER NOT NULL, PRIMARY KEY(order_id,product_id)) WITHOUT ROWID;
  INSERT INTO customers VALUES(1,'Synthetic customer',NULL);
  INSERT INTO products VALUES(1,25),(2,10);
  INSERT INTO orders VALUES(1,1,'paid'),(2,1,'pending');
  INSERT INTO order_items VALUES(1,1,2),(1,2,1),(2,2,3);
  CREATE VIEW order_totals AS SELECT o.id, c.name, o.status, sum(i.quantity*p.price) AS total
    FROM orders o JOIN customers c ON c.id=o.customer_id JOIN order_items i ON i.order_id=o.id
    JOIN products p ON p.id=i.product_id GROUP BY o.id,c.name,o.status;
`;
test("M3b multi-table schema, readonly structure, bound joins/views and saved reopen preserve identity", linuxOnly, async (t) => {
  const file = disposableFile(t, MULTITABLE_FIXTURE_DIRECTORY, commerceSql); const before = fs.readFileSync(file);
  const f = fixture(t, { ...savedStore(t), choose: chooseFile(file) });
  const opened = await f.call("openSqliteFile");
  const schema = await f.call("readSchema", fileRequest(opened));
  assert.deepEqual(schema.tables.map((x) => [x.name, x.kind]), [["customers", "table"], ["order_items", "table"], ["order_totals", "view"], ["orders", "table"], ["products", "table"]]);
  assert.deepEqual(schema.tables[0].columns, [
    { name: "id", type: "INTEGER", primaryKey: true, nullable: false },
    { name: "name", type: "TEXT", primaryKey: false, nullable: false },
    { name: "email", type: "TEXT", primaryKey: false, nullable: true },
  ]);
  assert.ok(schema.tables[1].columns.slice(0, 2).every((c) => c.primaryKey && !c.nullable));
  assert.ok(schema.tables[2].columns.every((c) => c.nullable === undefined));
  const sql = "SELECT name,total FROM order_totals WHERE status=?";
  assert.deepEqual((await fileQuery(f, opened, sql, { parameters: ["paid"] })).rows, [["Synthetic customer", "60"]]);
  for (const statement of ["DELETE FROM customers", "UPDATE products SET price=0", "DROP TABLE orders", "PRAGMA table_info(customers)", "SELECT * FROM sqlite_schema", "SELECT * FROM pragma_table_list", "SELECT load_extension('x')", "ATTACH ':memory:' AS other"]) {
    await assert.rejects(fileQuery(f, opened, statement, { parameters: [] }), /rejected|failed/);
  }
  await assert.rejects(fileQuery(f, opened, "DELETE FROM customers", { parameters: [], mode: "write" }), /read-only/);
  for (const revision of [undefined, "wrong"]) await assert.rejects(f.call("readSchema", { handleId: opened.handleId, ...(revision ? { revision } : {}) }), /revision/);
  assert.equal(f.prompts.length, 0);
  const saved = await f.call("saveConnection", { ...fileRequest(opened), meta: connectionMeta });
  await f.call("close", fileRequest(opened));
  const reopened = await f.call("openSavedConnection", { id: saved.id });
  assert.notEqual(reopened.revision, opened.revision);
  assert.deepEqual(await f.call("readSchema", fileRequest(reopened)), schema);
  const child = f.service.sessions.get(reopened.handleId).worker; const exited = observeExit(child);
  await f.call("close", fileRequest(reopened)); await assertReaped(t, child, exited, Date.now());
  assert.deepEqual(fs.readFileSync(file), before);
  for (const suffix of ["-wal", "-shm", "-journal"]) assert.equal(fs.existsSync(file + suffix), false);
  fs.renameSync(file, file + ".old"); fs.copyFileSync(file + ".old", file);
  await assert.rejects(f.call("openSavedConnection", { id: saved.id }), /target changed/);
});
test("M3b directory uses the same link, sidecar, approval and worker identity gates", linuxOnly, async (t) => {
  for (const mutation of ["symlink", "hardlink", "sidecar", "approval", "worker", "after-open"]) {
    const file = disposableFile(t, MULTITABLE_FIXTURE_DIRECTORY, commerceSql);
    if (mutation === "symlink" || mutation === "hardlink") {
      fs.renameSync(file, file + ".old");
      fs[mutation === "symlink" ? "symlinkSync" : "linkSync"](file + ".old", file);
    }
    if (mutation === "sidecar") fs.writeFileSync(file + "-journal", "synthetic");
    const replace = () => { fs.renameSync(file, file + ".old"); fs.copyFileSync(file + ".old", file); };
    const f = fixture(t, { choose: chooseFile(file), ...(mutation === "approval" ? { authorize: replace } : {}) });
    if (mutation === "worker") {
      const run = f.service.run.bind(f.service);
      f.service.run = (...args) => { replace(); return run(...args); };
    }
    if (mutation === "after-open") {
      const opened = await f.call("openSqliteFile"); replace();
      await assert.rejects(f.call("readSchema", fileRequest(opened)), /stale/);
    } else await assert.rejects(f.call("openSqliteFile"), /regular disposable|stale/);
    assert.equal(f.service.sessions.size, 0);
  }
  for (const file of [MULTITABLE_FIXTURE_DIRECTORY + "-other/test.sqlite", MULTITABLE_FIXTURE_DIRECTORY + "/nested/test.sqlite"]) {
    const f = fixture(t, { choose: chooseFile(file) }); await assert.rejects(f.call("openSqliteFile"), /regular disposable/);
  }
});
test("M2 directory remains notes-only even with additional tables", linuxOnly, async (t) => {
  const file = disposableFile(t, FIXTURE_DIRECTORY, commerceSql + "CREATE TABLE notes(id INTEGER PRIMARY KEY);");
  const f = fixture(t, { choose: chooseFile(file) }); const opened = await f.call("openSqliteFile");
  assert.deepEqual((await f.call("readSchema", fileRequest(opened))).tables.map((x) => x.name), ["notes"]);
  await assert.rejects(fileQuery(f, opened, "SELECT * FROM customers", { parameters: [] }), /rejected|failed/);
});
test("M3b nullable metadata respects SQLite rowid, ordinary PK, strict and WITHOUT ROWID semantics", linuxOnly, async (t) => {
  const file = disposableFile(t, MULTITABLE_FIXTURE_DIRECTORY, `
    CREATE TABLE ordinary(id TEXT PRIMARY KEY, value TEXT);
    CREATE TABLE descending(id INTEGER PRIMARY KEY DESC);
    CREATE TABLE strict_pk(id TEXT PRIMARY KEY) STRICT;
    CREATE TABLE no_rowid(id TEXT PRIMARY KEY) WITHOUT ROWID;
  `);
  const f = fixture(t, { choose: chooseFile(file) }); const opened = await f.call("openSqliteFile");
  const schema = await f.call("readSchema", fileRequest(opened));
  assert.deepEqual(schema.tables.map((x) => [x.name, x.columns[0].nullable]), [["descending", true], ["no_rowid", false], ["ordinary", true], ["strict_pk", false]]);
});
test("M3b discovery rejects oversized schemas and virtual/generated objects", linuxOnly, async (t) => {
  for (const sql of [
    Array.from({ length: 33 }, (_, i) => `CREATE TABLE t${i}(id);`).join(""),
    `CREATE TABLE wide(${Array.from({ length: 33 }, (_, i) => `c${i}`).join(",")});`,
    "CREATE VIRTUAL TABLE search USING fts5(body);",
    "CREATE TABLE generated(id, doubled AS (id*2));",
  ]) {
    const file = disposableFile(t, MULTITABLE_FIXTURE_DIRECTORY, sql);
    const f = fixture(t, { choose: chooseFile(file) }); await assert.rejects(f.call("openSqliteFile"), /stale|unavailable/);
    assert.equal(f.service.sessions.size, 0);
  }
});
test("M3b views cannot bypass system-table or function authorization", linuxOnly, async (t) => {
  const file = disposableFile(t, MULTITABLE_FIXTURE_DIRECTORY, commerceSql + `
    CREATE VIEW system_view AS SELECT name FROM sqlite_schema;
    CREATE VIEW unsafe_view AS SELECT randomblob(10) AS value FROM customers;
  `);
  const f = fixture(t, { choose: chooseFile(file) }); const opened = await f.call("openSqliteFile");
  for (const view of ["system_view", "unsafe_view"]) await assert.rejects(fileQuery(f, opened, `SELECT * FROM ${view}`, { parameters: [] }), /rejected|failed/);
  assert.deepEqual((await fileQuery(f, opened, "SELECT total FROM order_totals WHERE status=?", { parameters: ["paid"] })).rows, [["60"]]);
});
test("saved memory metadata survives host service restart; reopen resets data and reauthorizes", async (t) => {
  const store = savedStore(t); const f = fixture(t, store); const handleId = await open(f);
  await query(f, handleId, "DELETE FROM notes", { mode: "write" });
  const meta = await f.call("saveConnection", { handleId, meta: connectionMeta });
  assert.deepEqual(await f.call("listSavedConnections"), [meta]);
  assert.equal(meta.targetKind, "memory"); assert.equal(meta.readOnly, false);
  f.service.shutdown();
  const g = fixture(t, { connectionStore: new DatabaseConnectionStore(store.file) });
  assert.deepEqual(await g.call("listSavedConnections"), [meta]);
  const reopened = await g.call("openSavedConnection", { id: meta.id });
  assert.notEqual(reopened.handleId, handleId);
  assert.equal((await query(g, reopened.handleId, "SELECT count(*) FROM notes")).rows[0][0], "3");
  assert.ok(g.grants.some((grant) => grant.resources[0] === RESOURCE));
  await g.call("close", { handleId: reopened.handleId });
  await g.call("deleteConnection", { id: meta.id });
  assert.deepEqual(await g.call("listSavedConnections"), []);
  await assert.rejects(g.call("openSavedConnection", { id: meta.id }), /not found/);
});
test("saved files persist host identity only; fresh handles and unchanged bytes on reopen", linuxOnly, async (t) => {
  const store = savedStore(t); const file = disposableFile(t); const before = fs.readFileSync(file);
  const f = fixture(t, { ...store, choose: chooseFile(file) }); const opened = await f.call("openSqliteFile");
  const meta = await f.call("saveConnection", { ...fileRequest(opened), meta: connectionMeta });
  assert.equal(meta.targetKind, "file"); assert.equal(meta.readOnly, true);
  assert.equal(JSON.stringify(meta).includes(file), false);
  f.service.shutdown(); const g = fixture(t, { connectionStore: new DatabaseConnectionStore(store.file) });
  const reopened = await g.call("openSavedConnection", { id: meta.id });
  assert.notEqual(reopened.revision, opened.revision);
  assert.deepEqual((await fileQuery(g, reopened)).rows, [["File fixture"]]);
  await assert.rejects(fileQuery(g, reopened, "DELETE FROM notes", { parameters: [], mode: "write" }), /read-only/);
  assert.deepEqual(fs.readFileSync(file), before);
  for (const suffix of ["-wal", "-shm", "-journal"]) assert.equal(fs.existsSync(file + suffix), false);
});
test("saved file replacement, changed content, missing targets and missing feature fail closed", linuxOnly, async (t) => {
  for (const change of ["replace", "modify", "delete", "feature"]) {
    const store = savedStore(t); const file = disposableFile(t);
    const f = fixture(t, { ...store, choose: chooseFile(file) }); const opened = await f.call("openSqliteFile");
    const meta = await f.call("saveConnection", { ...fileRequest(opened), meta: connectionMeta });
    await f.call("close", fileRequest(opened));
    if (change === "replace") { fs.renameSync(file, file + ".old"); fs.copyFileSync(file + ".old", file); }
    if (change === "modify") { const db = new DatabaseSync(file); db.exec("UPDATE notes SET title='Changed fixture'"); db.close(); }
    if (change === "delete") fs.unlinkSync(file);
    if (change === "feature") f.identity.manifest.features.optional = [FEATURE, SAVED_FEATURE];
    await assert.rejects(f.call("openSavedConnection", { id: meta.id }), /changed|unavailable/);
    assert.equal(f.service.sessions.size, 0);
  }
});
test("save requires bound handle and exact file revision; raw paths and secret refs cannot be supplied", linuxOnly, async (t) => {
  const file = disposableFile(t); const store = savedStore(t); const f = fixture(t, { ...store, choose: chooseFile(file) });
  const s = await f.call("openSqliteFile");
  await assert.rejects(f.call("saveConnection", { handleId: s.handleId, meta: connectionMeta }), /revision/);
  for (const extra of [{ path: file }, { secretRef: "forged" }, { meta: { ...connectionMeta, password: "synthetic-only" } }]) {
    await assert.rejects(f.call("saveConnection", { ...fileRequest(s), meta: connectionMeta, ...extra }), /contract/);
  }
  await f.call("close", fileRequest(s));
  await assert.rejects(f.call("saveConnection", { ...fileRequest(s), meta: connectionMeta }), /Unknown/);
  assert.deepEqual(await f.call("listSavedConnections"), []);
});
test("saved connections are isolated by source owner and runtime identity", async (t) => {
  const store = savedStore(t); const f = fixture(t, store); const id = await open(f);
  const meta = await f.call("saveConnection", { handleId: id, meta: connectionMeta });
  f.swap();
  await assert.rejects(f.call("listSavedConnections"), /binding/);
  const g = fixture(t, { ...store, source: "second" });
  assert.deepEqual(await g.call("listSavedConnections"), []);
  await assert.rejects(g.call("openSavedConnection", { id: meta.id }), /not found/);
  await assert.rejects(g.call("deleteConnection", { id: meta.id }), /not found/);
  await assert.rejects(g.call("saveConnection", { handleId: id, meta: connectionMeta }), /Unknown/);
});
test("permission revocation during save and metadata disclosure publishes nothing", async (t) => {
  const store = savedStore(t); let revokeOnStorage = false; let f;
  f = fixture(t, { ...store, authorize: (_c, d) => { if (revokeOnStorage && d.permission === "storage") f.revoke(); }, getDatabaseHosts: async () => { f.revoke(); return { ok: true, hosts: [] }; } });
  const id = await open(f); revokeOnStorage = true;
  await assert.rejects(f.call("saveConnection", { handleId: id, meta: connectionMeta }), /policy changed/);
  assert.deepEqual(store.connectionStore.list("owner-first"), []);
  await assert.rejects(f.call("listHostsForDatabase"), /policy changed/);
});
test("two synthetic SSH hosts are stripped to metadata; binding is revalidated and never opens SSH", async (t) => {
  const store = savedStore(t); let hosts = [1, 2].map((n) => ({ id: `synthetic-host-${n}`, label: `Fixture host ${n}`, hostname: `fixture-${n}.invalid`, username: "synthetic", port: 22, protocol: "ssh", password: "SYNTHETIC-REDACT-ME", privateKey: "SYNTHETIC-PRIVATE", connectScriptIds: ["never-run"] }));
  let reads = 0; const f = fixture(t, { ...store, getDatabaseHosts: async () => { reads++; return { ok: true, hosts }; } });
  const list = await f.call("listHostsForDatabase");
  assert.equal(list.length, 2); assert.equal(list[0].capability, "metadata-only"); assert.equal(list[0].tunnelAvailable, false);
  assert.doesNotMatch(JSON.stringify(list), /SYNTHETIC-REDACT|PRIVATE|never-run|password|privateKey/);
  assert.ok(f.grants.some((g) => g.permission === "vault.metadata"));
  const id = await open(f);
  for (const host of list) {
    const meta = await f.call("saveConnection", { handleId: id, meta: { ...connectionMeta, hostId: host.hostId } });
    assert.equal(meta.hostLabel, host.label);
    const opened = await f.call("openSavedConnection", { id: meta.id });
    assert.equal((await query(f, opened.handleId, "SELECT count(*) FROM notes")).rows[0][0], "3");
    await f.call("close", { handleId: opened.handleId });
  }
  assert.equal(reads, 3); hosts = [];
  await assert.rejects(f.call("saveConnection", { handleId: id, meta: { ...connectionMeta, hostId: list[0].hostId } }), /no longer/);
});
test("synthetic password persists as OS-encrypted secretRef only; delete cleans it up", async (t) => {
  const { PluginDatabase } = require("./database.cjs"); const { PluginSecretStore } = require("./secretStore.cjs");
  const crypto = require("node:crypto"); const store = savedStore(t);
  const db = new PluginDatabase(path.join(store.root, "plugin-secrets.sqlite")); t.after(() => db.close());
  const key = crypto.randomBytes(32); const iv = crypto.randomBytes(12);
  const safeStorage = { isEncryptionAvailable: () => true, getSelectedStorageBackend: () => "mock-test-keyring", decryptString: () => { throw new Error("must never decrypt"); }, encryptString: (value) => { const c = crypto.createCipheriv("aes-256-gcm", key, iv); return Buffer.concat([c.update(value), c.final(), c.getAuthTag()]); } };
  const secretStore = new PluginSecretStore({ database: db, safeStorage }); const f = fixture(t, { ...store, secretStore });
  const handleId = await open(f); const sentinel = "SYNTHETIC-M3-NOT-A-REAL-PASSWORD";
  const meta = await f.call("saveConnection", { handleId, meta: connectionMeta, secret: { kind: "password", value: sentinel } });
  assert.equal(typeof meta.secretRef, "string");
  const visible = JSON.stringify([meta, await f.call("listSavedConnections"), await f.call("openSavedConnection", { id: meta.id })]);
  assert.equal(visible.includes(sentinel), false); assert.equal(fs.readFileSync(store.file, "utf8").includes(sentinel), false);
  const record = db.getSecretByRef(f.identity.pluginId, meta.secretRef); assert.ok(record); assert.equal(record.ciphertext.includes(Buffer.from(sentinel)), false);
  assert.ok(f.grants.some((g) => g.permission === "secrets"));
  await f.call("deleteConnection", { id: meta.id }); assert.equal(db.getSecretByRef(f.identity.pluginId, meta.secretRef), null);
});
test("unavailable keychain and failed metadata commit publish no saved credential", async (t) => {
  const store = savedStore(t); let deleted = 0;
  const f = fixture(t, { ...store, secretStore: { set: () => { throw new Error("SYNTHETIC-MUST-NOT-ECHO"); } } });
  const id = await open(f);
  await assert.rejects(f.call("saveConnection", { handleId: id, meta: connectionMeta, secret: { kind: "password", value: "synthetic" } }), (e) => /Secure credential/.test(e.message) && !e.message.includes("MUST-NOT"));
  f.service.secretStore = { set: () => ({ id: "opaque-synthetic-ref" }), delete: () => { deleted++; } };
  f.service.connectionStore = { add: () => { throw new Error("storage failed"); } };
  await assert.rejects(f.call("saveConnection", { handleId: id, meta: connectionMeta, secret: { kind: "password", value: "synthetic" } }), /storage failed/);
  assert.equal(deleted, 1); assert.deepEqual(store.connectionStore.list("owner-first"), []);
});
test("saved feature and storage permission are required; malformed persistent state fails closed", async (t) => {
  const store = savedStore(t); const f = fixture(t, store);
  f.identity.manifest.features.optional = [FEATURE]; await assert.rejects(f.call("listSavedConnections"), /unavailable/);
  f.identity.manifest.features.optional.push(SAVED_FEATURE);
  const g = fixture(t, { ...store, authorize: (_c, d) => { if (d.permission === "storage") throw new Error("storage denied"); } });
  const id = await open(g); await assert.rejects(g.call("saveConnection", { handleId: id, meta: connectionMeta }), /denied/);
  fs.writeFileSync(store.file, '{"version":2,"connections":[]}'); await assert.rejects(f.call("listSavedConnections"), /storage is unavailable/);
});
test("delete during reopen approval and stale file during save approval cannot gain authority", linuxOnly, async (t) => {
  const store = savedStore(t); const file = disposableFile(t); let duringApproval;
  const f = fixture(t, { ...store, choose: chooseFile(file), authorize: () => duringApproval?.() });
  const opened = await f.call("openSqliteFile");
  const meta = await f.call("saveConnection", { ...fileRequest(opened), meta: connectionMeta });
  await f.call("close", fileRequest(opened));
  duringApproval = () => store.connectionStore.delete("owner-first", meta.id);
  await assert.rejects(f.call("openSavedConnection", { id: meta.id }), /not found/);
  duringApproval = null;
  const next = await f.call("openSqliteFile");
  duringApproval = () => { if (fs.existsSync(file)) fs.unlinkSync(file); };
  await assert.rejects(f.call("saveConnection", { ...fileRequest(next), meta: connectionMeta }), /stale|unavailable/);
  assert.equal(f.service.sessions.size, 0);
});

test("metadata permission denial never reads the vault adapter", async (t) => {
  let reads = 0;
  const f = fixture(t, { ...savedStore(t), getDatabaseHosts: async () => { reads++; return { ok: true, hosts: [] }; },
    authorize: (_c, d) => { if (d.permission === "vault.metadata") throw new Error("metadata denied"); } });
  await assert.rejects(f.call("listHostsForDatabase"), /metadata denied/); assert.equal(reads, 0);
  const handleId = await open(f);
  await assert.rejects(f.call("saveConnection", { handleId, meta: { ...connectionMeta, hostId: "synthetic" } }), /metadata denied/);
  assert.equal(reads, 0); assert.deepEqual(await f.call("listSavedConnections"), []);
});
test("metadata store enforces count and byte limits without replacing valid state", (t) => {
  const { connectionStore, file } = savedStore(t);
  for (let n = 0; n < 100; n++) connectionStore.add({ owner: "owner-first", meta: { ...connectionMeta, id: `saved-${n}`, engine: "sqlite", targetKind: "memory", readOnly: false } });
  const before = fs.readFileSync(file);
  assert.throws(() => connectionStore.add({ owner: "owner-first", meta: { ...connectionMeta, id: "over-limit", engine: "sqlite", targetKind: "memory", readOnly: false } }), /limit reached/);
  assert.throws(() => connectionStore.write([{ padding: "x".repeat(2 * 1024 * 1024) }]), /storage limit/);
  assert.deepEqual(fs.readFileSync(file), before); assert.equal(fs.statSync(file).mode & 0o777, 0o600);
});


test("Linux chooser waits for its host parent focus without granting early or stealing focus", linuxOnly, async (t) => {
  const { EventEmitter } = require("node:events");
  const parent = new EventEmitter(); let focused = false;
  parent.isFocused = () => focused; parent.isDestroyed = () => false;
  const file = disposableFile(t); let selected = false;
  const f = fixture(t, { getInteractionWindow: () => parent, choose: async (owner, options) => {
    assert.equal(owner, parent); assert.deepEqual(options.properties, ["openFile"]);
    selected = true; return chooseFile(file)();
  } });
  const pending = f.call("openSqliteFile");
  while (!selected || !parent.listenerCount("focus")) await new Promise(setImmediate);
  assert.equal(f.grants.length, 0); assert.equal(f.service.sessions.size, 0);
  focused = true; parent.emit("focus");
  const opened = await pending;
  assert.equal(opened.readOnly, true); assert.equal(f.grants.length, 1);
  assert.equal(parent.listenerCount("focus"), 0); assert.equal(parent.listenerCount("closed"), 0);
});

test("Linux chooser focus wait fails closed on window close, abort or policy revocation", linuxOnly, async (t) => {
  const { EventEmitter } = require("node:events");
  const file = disposableFile(t);
  for (const change of ["closed", "abort", "revoke"]) {
    const parent = new EventEmitter(); let focused = false;
    parent.isFocused = () => focused; parent.isDestroyed = () => false;
    const f = fixture(t, { getInteractionWindow: () => parent, choose: chooseFile(file) });
    const controller = new AbortController();
    const pending = f.call("openSqliteFile", {}, controller.signal);
    while (!parent.listenerCount("focus")) await new Promise(setImmediate);
    if (change === "closed") parent.emit("closed");
    if (change === "abort") controller.abort();
    if (change === "revoke") { f.revoke(); focused = true; parent.emit("focus"); }
    await assert.rejects(pending, /focused app window|policy changed|abort/i);
    assert.equal(f.service.sessions.size, 0);
    assert.equal(parent.listenerCount("focus"), 0); assert.equal(parent.listenerCount("closed"), 0);
  }
});

test("tunnel routes independently gate, reject forged fields, and never grant ordinary hosts transport", async (t) => {
  const { DatabaseTunnelTestService, TUNNEL_TEST_FEATURE } = require("./databaseTunnelTest.cjs");
  const tunnelTests = new DatabaseTunnelTestService({ secretStore: {
    getReference: () => ({ id: "opaque-fixture-reference-0001", kind: "secret", key: "fixture" }),
    resolve: () => "disposable-unit-test-only",
  } });
  const f = fixture(t, { tunnelTests, connectionStore: {}, getDatabaseHosts: async () => ({ ok: true, hosts: [{ id: "ordinary", hostname: "metadata.invalid", password: "must-not-cross-boundary" }] }) });
  const meta = tunnelTests.metadata(); const request = { hostId: meta.hostId, revision: meta.tunnelTest.revision, testId: "probe-one" };
  await assert.rejects(f.call("testTunnel", request), /unavailable/);
  assert.equal((await f.call("listHostsForDatabase")).length, 1);
  f.identity.manifest.features.optional.push(TUNNEL_TEST_FEATURE);
  const hosts = await f.call("listHostsForDatabase");
  assert.equal(hosts.length, 2); assert.equal(hosts[0].tunnelTest, undefined);
  assert.ok(hosts.every((h) => h.tunnelAvailable === false && h.capability === "metadata-only"));
  assert.equal(JSON.stringify(hosts).includes("must-not-cross-boundary"), false);
  assert.equal(f.service.sessions.size, 0); assert.equal(tunnelTests.pending.size, 0);
  for (const extra of [{ destination: "remote.invalid" }, { password: "forged" }, { secretRef: "foreign-ref" }, { runtimeId: "other" }]) {
    await assert.rejects(f.call("testTunnel", { ...request, ...extra }), /contract/);
  }
  const result = await f.call("testTunnel", request);
  assert.equal(result.code, "SYNTHETIC_OK"); assert.equal(result.connected, false); assert.equal(result.closed, true);
  assert.equal(result.handleId, undefined); assert.equal(f.service.sessions.size, 0);
  assert.ok(f.grants.some((g) => g.permission === "secrets"));
  assert.ok(f.grants.some((g) => g.resources.includes("database-tunnel:synthetic-loopback")));
  await f.call("cancelTunnelTest", { testId: "cancel-before-start" });
  assert.equal((await f.call("testTunnel", { ...request, testId: "cancel-before-start" })).code, "CANCELLED");
});
test("tunnel route revocation during permission and source replacement cannot resolve fixture secrets", async (t) => {
  const { DatabaseTunnelTestService, TUNNEL_TEST_FEATURE } = require("./databaseTunnelTest.cjs");
  for (const change of ["revoke", "source"]) {
    let resumed; let resolutions = 0;
    const tunnelTests = new DatabaseTunnelTestService({ secretStore: { getReference: () => { resolutions++; throw new Error(); } } });
    const f = fixture(t, { tunnelTests, authorize: () => new Promise((r) => { resumed = r; }) });
    f.identity.manifest.features.optional.push(TUNNEL_TEST_FEATURE);
    const meta = tunnelTests.metadata(); const p = f.call("testTunnel", { hostId: meta.hostId, revision: meta.tunnelTest.revision, testId: `probe-${change}` });
    while (!resumed) await new Promise(setImmediate);
    if (change === "revoke") f.revoke(); else f.swap();
    resumed();
    await p.catch((e) => assert.match(e.message, /policy changed|source binding/));
    assert.equal(resolutions, 0); assert.equal(tunnelTests.pending.size, 0);
  }
});

test("port probe routes require negotiation/auth, reject destinations, and preserve ordinary metadata", async (t) => {
  const { DatabaseHostPortProbeService, PORT_PROBE_FEATURE, PORT_PROBE_RESOURCE } = require("./databaseHostPortProbe.cjs");
  const calls = []; let denied = false;
  const portProbes = new DatabaseHostPortProbeService({ tcpProbe: async (p) => { calls.push(p); return { status: "open" }; } });
  const f = fixture(t, { portProbes, connectionStore: {}, getDatabaseHosts: async () => ({ ok: true, hosts: [{ id: "ordinary", hostname: "127.0.0.1", password: "private-fixture-value" }] }), authorize: async (_, d) => { if (denied && d.permission === "vault.metadata") throw new Error("Denied metadata"); } });
  let request = { hostId: "ordinary", revision: "unknown", probeId: "one" };
  await assert.rejects(f.call("probeHostDatabasePorts", request), /unavailable/);
  assert.equal((await f.call("listHostsForDatabase"))[0].portProbe, undefined);
  f.identity.manifest.features.optional.push(PORT_PROBE_FEATURE);
  const [host] = await f.call("listHostsForDatabase");
  assert.equal(host.capability, "metadata-only"); assert.equal(host.tunnelAvailable, false); assert.equal(host.tunnelTest, undefined);
  assert.equal(host.password, undefined); assert.equal(calls.length, 0); assert.equal(f.service.sessions.size, 0);
  request = { ...request, revision: host.portProbe.revision };
  for (const extra of [{ hostname: "external.invalid" }, { destination: "external.invalid" }, { port: 22 }, { ports: [22] }, { secretRef: "foreign" }]) await assert.rejects(f.call("probeHostDatabasePorts", { ...request, ...extra }), /contract/);
  const r = await f.call("probeHostDatabasePorts", request);
  assert.equal(r.code, "PROBE_OK"); assert.equal(r.connected, false); assert.equal(r.synthetic, false); assert.equal(f.service.sessions.size, 0);
  assert.deepEqual(calls.map((c) => c.port), [5432, 3306, 1433, 27017, 6379]);
  assert.ok(f.grants.some((g) => g.permission === "database.query.read" && g.resources.includes(PORT_PROBE_RESOURCE)));
  denied = true; const count = calls.length;
  assert.equal((await f.call("probeHostDatabasePorts", { ...request, probeId: "denied" })).code, "UNAVAILABLE"); assert.equal(calls.length, count);
  await f.call("cancelHostDatabasePorts", { probeId: "early" });
  assert.equal((await f.call("probeHostDatabasePorts", { ...request, probeId: "early" })).code, "CANCELLED");
});

test("port probe revocation and source replacement during permission cannot open sockets", async (t) => {
  const { DatabaseHostPortProbeService, PORT_PROBE_FEATURE } = require("./databaseHostPortProbe.cjs");
  for (const change of ["revoke", "swap"]) {
    let resume; let sockets = 0;
    const portProbes = new DatabaseHostPortProbeService({ tcpProbe: async () => { sockets++; return { status: "open" }; } });
    const f = fixture(t, { portProbes, authorize: () => new Promise((r) => { resume = r; }) });
    f.identity.manifest.features.optional.push(PORT_PROBE_FEATURE);
    const pending = f.call("probeHostDatabasePorts", { hostId: "ordinary", revision: "revision", probeId: change });
    while (!resume) await new Promise(setImmediate);
    f[change](); resume();
    // Route guard may reject, or the scoped operation may report unavailability.
    const r = await pending.catch(() => null);
    if (r) assert.notEqual(r.code, "PROBE_OK");
    assert.equal(sockets, 0); assert.equal(portProbes.pending.size, 0);
  }
});

// Gate C: descriptors are retained across permission and inherited by the worker.
test("Gate C permission abort, denial, revocation and shutdown release held descriptors before late approval", linuxOnly, async (t) => {
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs");
  for (const action of ["deny", "abort", "revoke", "shutdown", "releaseRuntime"]) {
    const file = disposableFile(t); let resume;
    const controller = new AbortController();
    const f = fixture(t, { choose: chooseFile(file), authorize: () => new Promise((resolve, reject) => { resume = action === "deny" ? () => reject(new Error("Denied")) : resolve; }) });
    const baseline = descriptorSnapshot();
    const pending = assert.rejects(f.call("openSqliteFile", {}, controller.signal));
    while (!resume) await new Promise(setImmediate);
    assert.equal(f.service.pendingFiles.size, 1);
    assert.ok(descriptorSnapshot().size > baseline.size);
    if (action === "abort") controller.abort();
    else if (action === "revoke") f.revoke();
    else if (action === "shutdown") f.service.shutdown();
    else if (action === "releaseRuntime") f.service.releaseRuntime(f.identity.runtimeId);
    if (action !== "deny") assert.deepEqual(descriptorSnapshot(), baseline);
    resume(); await pending;
    assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
    assert.deepEqual(descriptorSnapshot(), baseline);
  }
});

test("Gate C inherited fd and native fd bind one inode; repeated close, cancel, abort and deadline leak no fds", linuxOnly, async (t) => {
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs");
  const file = disposableFile(t); const f = fixture(t, { choose: chooseFile(file) });
  const baseline = descriptorSnapshot();
  for (const action of ["close", "cancel", "abort", "deadline", "close", "cancel"]) {
    const opened = await f.call("openSqliteFile"); const s = f.service.sessions.get(opened.handleId);
    const original = fs.fstatSync(s.held.fd, { bigint: true });
    const inherited = fs.statSync(`/proc/${s.worker.pid}/fd/4`, { bigint: true });
    assert.equal(inherited.dev, original.dev); assert.equal(inherited.ino, original.ino);
    const sameInode = fs.readdirSync(`/proc/${s.worker.pid}/fd`).filter((fd) => {
      try { const stat = fs.statSync(`/proc/${s.worker.pid}/fd/${fd}`, { bigint: true }); return stat.dev === original.dev && stat.ino === original.ino; }
      catch { return false; }
    });
    assert.equal(sameInode.length, 2, "inherited identity fd plus audited native SQLite fd");
    const exited = observeExit(s.worker); const controller = new AbortController();
    if (["abort", "deadline"].includes(action)) {
      const pending = assert.rejects(f.call("query", { ...fileRequest(opened), sql: endlessSql, parameters: [], mode: "read", timeoutMs: 50 }, controller.signal), /cancelled|deadline/);
      if (action === "abort") { await delay(10); controller.abort(); }
      await pending;
    } else await f.call(action, fileRequest(opened));
    await exited;
    assert.equal(fs.existsSync(`/proc/${s.worker.pid}`), false); assert.equal(s.held.fd, undefined);
    assert.deepEqual(descriptorSnapshot(), baseline);
  }
  t.diagnostic(JSON.stringify({ fdBaseline: baseline.size, fdFinal: descriptorSnapshot().size, cycles: 6 }));
});

test("Gate C post-approval and pre-worker races reject hardlink, delete/recreate, truncate and content rewrite", linuxOnly, async (t) => {
  for (const boundary of ["permission", "worker"]) for (const mutation of ["hardlink", "aba", "truncate", "rewrite", "dangling", "wal", "shm", "journal"]) {
    const file = disposableFile(t); const attacker = disposableFile(t);
    const mutate = () => {
      if (["wal", "shm", "journal"].includes(mutation)) fs.symlinkSync(attacker, file + "-" + mutation);
      else if (mutation === "truncate") fs.truncateSync(file, 100);
      else if (mutation === "rewrite") { const bytes = fs.readFileSync(file); bytes[bytes.length - 1] ^= 1; fs.writeFileSync(file, bytes); }
      else {
        fs.unlinkSync(file);
        if (mutation === "aba") fs.copyFileSync(attacker, file);
        else if (mutation === "hardlink") fs.linkSync(attacker, file);
        else fs.symlinkSync(attacker + ".missing", file);
      }
    };
    const f = fixture(t, { choose: chooseFile(file), ...(boundary === "permission" ? { authorize: mutate } : {}) });
    if (boundary === "worker") {
      const run = f.service.run.bind(f.service);
      f.service.run = (s, ...args) => {
        const send = s.worker.send.bind(s.worker);
        s.worker.send = (message) => { mutate(); return send(message); };
        return run(s, ...args);
      };
    }
    await assert.rejects(f.call("openSqliteFile"), /stale|unavailable/);
    assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
  }
});

test("Gate C saved legacy identity reopens with a fingerprint and persists compatible metadata", linuxOnly, async (t) => {
  const file = disposableFile(t); const store = savedStore(t); const f = fixture(t, { ...store, choose: chooseFile(file) });
  const opened = await f.call("openSqliteFile"); const saved = await f.call("saveConnection", { ...fileRequest(opened), meta: connectionMeta });
  await f.call("close", fileRequest(opened));
  const entries = store.connectionStore.read(); assert.match(entries[0].target.sha256, /^[a-f0-9]{64}$/);
  delete entries[0].target.sha256; store.connectionStore.write(entries);
  const reopened = await f.call("openSavedConnection", { id: saved.id });
  assert.match(f.service.sessions.get(reopened.handleId).target.sha256, /^[a-f0-9]{64}$/);
  await f.call("saveConnection", { ...fileRequest(reopened), meta: connectionMeta });
  assert.match(store.connectionStore.read()[1].target.sha256, /^[a-f0-9]{64}$/);
});

function walCorpus(t, commerce = false) {
  const { randomUUID } = require("node:crypto");
  const directory = commerce ? "/workspace/agent-tools/database/m3b-multitable/fixtures" : "/workspace/agent-tools/database/m2-chooser/fixtures";
  const source = `${directory}/gate-c-corpus-wal-${commerce ? "commerce" : "notes"}.sqlite`;
  const file = `${directory}/gate-e-service-${randomUUID()}.sqlite`;
  if (fs.existsSync(source)) {
    for (const suffix of ["", "-wal", "-shm"]) fs.copyFileSync(source + suffix, file + suffix);
  } else {
    // Portable reproduction of the Gate C corpus when evidence is not installed.
    fs.mkdirSync(directory, { recursive: true });
    const build = file + ".source"; const db = new (require("node:sqlite").DatabaseSync)(build);
    try {
      db.exec(commerce ? "CREATE TABLE customers(id INTEGER PRIMARY KEY,name TEXT); INSERT INTO customers VALUES(1,'Synthetic gate C customer'); CREATE TABLE orders(id INTEGER PRIMARY KEY,customer_id INTEGER); INSERT INTO orders VALUES(1,1);" : "CREATE TABLE notes(id INTEGER PRIMARY KEY,title TEXT); INSERT INTO notes VALUES(1,'Synthetic gate C note');");
      db.exec("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;");
      db.exec(commerce ? "INSERT INTO orders VALUES(2,1);" : "INSERT INTO notes VALUES(2,'Uncheckpointed gate C note');");
      for (const suffix of ["", "-wal", "-shm"]) fs.copyFileSync(build + suffix, file + suffix);
    } finally { db.close(); fs.rmSync(build); }
  }
  t.after(() => { for (const suffix of ["", "-wal", "-shm", "-wal.old"]) fs.rmSync(file + suffix, { force: true }); });
  return file;
}
test("opt-in prepared notes and commerce WAL rows use audited snapshots; source bytes and SHM stay untouched", linuxOnly, async (t) => {
  for (const commerce of [false, true]) {
    const file = walCorpus(t, commerce); const before = ["", "-wal", "-shm"].map((s) => fs.readFileSync(file + s));
    const f = fixture(t, { wal: true, choose: async () => ({ filePaths: [file] }) });
    const opened = await f.call("openSqliteFile"); assert.equal(opened.readOnly, true);
    const s = f.service.sessions.get(opened.handleId); const snapshotPath = s.snapshot.target.path;
    const result = await query(f, opened.handleId, commerce ? "SELECT id FROM orders ORDER BY id" : "SELECT title FROM notes ORDER BY id", { revision: opened.revision });
    assert.deepEqual(result.rows, commerce ? [["1"], ["2"]] : [["Synthetic gate C note"], ["Uncheckpointed gate C note"]]);
    await assert.rejects(query(f, opened.handleId, "DELETE FROM notes", { revision: opened.revision, mode: "write" }), /read-only/);
    for (const [index, suffix] of ["", "-wal", "-shm"].entries()) assert.deepEqual(fs.readFileSync(file + suffix), before[index]);
    assert.ok(!fs.existsSync(snapshotPath + "-shm"));
    const exited = observeExit(s.worker); await f.call("close", { handleId: opened.handleId, revision: opened.revision }); await exited;
    assert.equal(fs.existsSync(snapshotPath), false); assert.equal(s.held.fd, undefined); assert.equal(s.snapshot.fd, undefined);
  }
});

test("WAL permission and post-open sidecar races invalidate handles without publishing rows", linuxOnly, async (t) => {
  for (const atApproval of [true, false]) {
    const file = walCorpus(t);
    const mutate = () => { const bytes = fs.readFileSync(file + "-wal"); fs.renameSync(file + "-wal", file + "-wal.old"); fs.writeFileSync(file + "-wal", bytes); };
    const f = fixture(t, { wal: true, choose: async () => ({ filePaths: [file] }), authorize: () => { if (atApproval) mutate(); } });
    if (atApproval) await assert.rejects(f.call("openSqliteFile"), /stale|unavailable/);
    else {
      const opened = await f.call("openSqliteFile"); const s = f.service.sessions.get(opened.handleId); const exited = observeExit(s.worker);
      mutate(); await assert.rejects(query(f, opened.handleId, "SELECT * FROM notes", { revision: opened.revision }), /stale|unavailable/);
      await exited; assert.equal(fs.existsSync(s.snapshot.target.path), false);
    }
    assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
  }
});

test("WAL close/cancel cycles release all held descriptors and derived fixtures", linuxOnly, async (t) => {
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs");
  const file = walCorpus(t); const f = fixture(t, { wal: true, choose: async () => ({ filePaths: [file] }) });
  // Warm the fork runtime before checking stable descriptor counts.
  const warm = await f.call("openSqliteFile"); const warmSession = f.service.sessions.get(warm.handleId); const warmExit = observeExit(warmSession.worker);
  await f.call("close", { handleId: warm.handleId, revision: warm.revision }); await warmExit;
  const baseline = descriptorSnapshot().size;
  for (let i = 0; i < 6; i++) {
    const opened = await f.call("openSqliteFile"); const s = f.service.sessions.get(opened.handleId); const exited = observeExit(s.worker);
    const rejected = i % 2 ? assert.rejects(query(f, opened.handleId, endlessSql, { revision: opened.revision }), /closed/) : undefined;
    if (rejected) await delay(20);
    await f.call(i % 2 ? "cancel" : "close", { handleId: opened.handleId, revision: opened.revision }); await rejected; await exited;
    assert.equal(fs.existsSync(s.snapshot.target.path), false);
  }
  assert.equal(descriptorSnapshot().size, baseline); t.diagnostic(JSON.stringify({ walFdBaseline: baseline, walFdFinal: descriptorSnapshot().size, cycles: 6 }));
});

test("WAL saved identities persist sidecar hashes and reject changed WAL on reopen", linuxOnly, async (t) => {
  const { DatabaseConnectionStore } = require("./databaseConnectionStore.cjs");
  const file = walCorpus(t); const storeFile = file + ".connections.json";
  t.after(() => fs.rmSync(storeFile, { force: true }));
  const store = new DatabaseConnectionStore(storeFile);
  const f = fixture(t, { wal: true, connectionStore: store, choose: async () => ({ filePaths: [file] }) });
  const opened = await f.call("openSqliteFile");
  const saved = await f.call("saveConnection", { handleId: opened.handleId, revision: opened.revision, meta: { name: "WAL snapshot", color: "default" } });
  const close = async (session) => { const s = f.service.sessions.get(session.handleId); const exited = observeExit(s.worker); await f.call("close", { handleId: session.handleId, revision: session.revision }); await exited; };
  await close(opened);
  assert.match(store.read()[0].target.sidecars.wal.sha256, /^[a-f0-9]{64}$/);
  const reopened = await f.call("openSavedConnection", { id: saved.id });
  assert.equal((await query(f, reopened.handleId, "SELECT count(*) FROM notes", { revision: reopened.revision })).rows[0][0], "2");
  await close(reopened);
  const bytes = fs.readFileSync(file + "-wal"); bytes[bytes.length - 1] ^= 1; fs.writeFileSync(file + "-wal", bytes);
  await assert.rejects(f.call("openSavedConnection", { id: saved.id }), /changed/);
  assert.equal(f.service.sessions.size, 0);
});

test("worker rejects source sidecar substitution after host preflight", linuxOnly, async (t) => {
  const file = walCorpus(t); const f = fixture(t, { wal: true, choose: async () => ({ filePaths: [file] }) });
  const opened = await f.call("openSqliteFile"); const s = f.service.sessions.get(opened.handleId); const exited = observeExit(s.worker);
  const send = s.worker.send.bind(s.worker);
  s.worker.send = (message) => {
    fs.renameSync(file + "-wal", file + "-wal.old"); fs.copyFileSync(file + "-wal.old", file + "-wal");
    return send(message);
  };
  await assert.rejects(query(f, opened.handleId, "SELECT * FROM notes", { revision: opened.revision }), /stale|unavailable/);
  await exited; assert.equal(fs.existsSync(s.snapshot.target.path), false);
});

// Gate F uses a real separate-process writer, with command acknowledgements as
// barriers. There is no product writer RPC, refresh command or new admitted root.
async function concurrentWriter(t, target) {
  const { fork } = require("node:child_process");
  const child = fork(require.resolve("../../scripts/sqlite-wal-concurrent-fixture.cjs"), [], {
    execArgv: [], env: { ELECTRON_RUN_AS_NODE: "1", NODE_NO_WARNINGS: "1" }, stdio: ["ignore", "ignore", "ignore", "ipc"],
  });
  const pending = new Map(); let ownedFile; let progress;
  child.on("message", (message) => {
    if (message.event === "writer-progress") progress = message.result;
    pending.get(message.id)?.(message);
  });
  const waitProgress = (predicate) => new Promise((resolve, reject) => {
    const finish = (error, value) => { clearTimeout(timer); child.removeListener("message", changed); error ? reject(error) : resolve(value); };
    const changed = () => { if (progress && predicate(progress)) finish(null, progress); };
    const timer = setTimeout(() => finish(new Error("Autonomous writer progress deadline")), 5000);
    child.on("message", changed); changed();
  });
  const call = (operation, fields = {}) => new Promise((resolve, reject) => {
    const id = randomUUID();
    const timer = setTimeout(() => { pending.delete(id); reject(new Error("Fixture writer deadline")); }, 5000);
    pending.set(id, (message) => { clearTimeout(timer); pending.delete(id); resolve(message); });
    child.send({ id, operation, ...fields });
  });
  t.after(async () => {
    if (child.exitCode === null && child.signalCode === null) { const exited = observeExit(child); child.kill("SIGKILL"); await exited; }
    if (ownedFile) for (const suffix of ["", "-wal", "-shm", "-journal", "-wal.old", "-shm.old"]) fs.rmSync(ownedFile + suffix, { force: true });
  });
  const ready = await call(target ? "attach" : "create", target ? { target } : {});
  assert.equal(ready.error, undefined); assert.notEqual(ready.result.pid, process.pid);
  if (!target) ownedFile = ready.result.file;
  return { child, file: ready.result.file, call, waitProgress, async ok(operation, fields) { const message = await call(operation, fields); assert.equal(message.error, undefined); return message.result; } };
}
async function closedConcurrentSession(f, opened, action) {
  const s = f.service.sessions.get(opened.handleId); const exited = observeExit(s.worker);
  await action(); await exited;
  assert.equal(f.service.sessions.has(opened.handleId), false);
  assert.equal(s.held.fd, undefined); assert.equal(s.snapshot.fd, undefined);
  assert.equal(fs.existsSync(s.snapshot.target.path), false);
}
const concurrentRows = (f, opened) => query(f, opened.handleId, "SELECT id FROM notes ORDER BY id", { revision: opened.revision });

test("Gate F separate writer commits with reader open: invalidate then explicitly reselect new committed rows without fd leaks", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  // Warm fork/worker bookkeeping before counting host descriptors.
  let opened = await f.call("openSqliteFile");
  await closedConcurrentSession(f, opened, () => f.call("close", fileRequest(opened)));
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot().size;
  for (let count = 2; count < 8; count++) {
    opened = await f.call("openSqliteFile");
    const before = await concurrentRows(f, opened);
    assert.deepEqual(before.rows, Array.from({ length: count }, (_, i) => [String(i + 1)]));
    assert.deepEqual((await concurrentRows(f, opened)).rows, before.rows);
    assert.equal((await writer.ok("commit")).count, count + 1);
    await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
    await assert.rejects(concurrentRows(f, opened), /Unknown database session/);
  }
  opened = await f.call("openSqliteFile");
  assert.equal((await concurrentRows(f, opened)).rows.length, 8);
  await closedConcurrentSession(f, opened, () => f.call("close", fileRequest(opened)));
  assert.equal(descriptorSnapshot().size, baseline);
  t.diagnostic(JSON.stringify({ concurrentCommits: 6, reselectedRowCount: 8, fdBaseline: baseline, fdFinal: descriptorSnapshot().size }));
});

for (const boundary of ["worker-preflight", "native-query", "publication"]) test(`Gate F commit at ${boundary} suppresses the in-flight result`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  const opened = await f.call("openSqliteFile"); const s = f.service.sessions.get(opened.handleId);
  const send = s.worker.send.bind(s.worker);
  if (boundary === "worker-preflight") s.worker.send = (message) => {
    writer.ok("commit").then(() => send(message), s.pending.reject);
  };
  if (boundary === "publication") s.worker.send = (message) => {
    const { resolve, reject } = s.pending;
    s.pending.resolve = (result) => { writer.ok("commit").then(() => resolve(result), reject); };
    return send(message);
  };
  await closedConcurrentSession(f, opened, async () => {
    if (boundary === "native-query") {
      const baseline = processUsage(s.worker);
      const rejected = assert.rejects(query(f, opened.handleId,
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<2000000) SELECT sum(x) FROM n",
        { revision: opened.revision }), /stale|unavailable/);
      await waitForCpu(s.worker, baseline);
      assert.ok(s.pending, "writer commits while native query is outstanding");
      await writer.ok("commit"); await rejected;
    } else await assert.rejects(concurrentRows(f, opened), /stale|unavailable/);
  });
});

for (const suffix of ["-wal", "-shm"]) test(`Gate F hostile ${suffix} replacement during a held write transaction fails closed`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  await writer.ok("begin");
  const opened = await f.call("openSqliteFile"); const s = f.service.sessions.get(opened.handleId);
  // Capture after BEGIN (which can itself change SHM), then isolate the
  // hostile substitution while that source write transaction remains held.
  const { assertFileIdentity } = require("./sqliteFileIdentity.cjs"); assertFileIdentity(s.target, s.held);
  const send = s.worker.send.bind(s.worker);
  s.worker.send = (message) => {
    fs.renameSync(writer.file + suffix, writer.file + suffix + ".old");
    fs.copyFileSync(writer.file + suffix + ".old", writer.file + suffix);
    return send(message);
  };
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  // Never let the native writer close/checkpoint attacker-controlled names.
  const exited = observeExit(writer.child); writer.child.kill("SIGKILL"); await exited;
});

test("Gate F SQLITE_BUSY belongs to source writer contention; held snapshot fds neither bypass nor block writer locks", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const contender = await concurrentWriter(t, writer.file);
  await writer.ok("begin");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); const opened = await f.call("openSqliteFile");
  const { assertFileIdentity } = require("./sqliteFileIdentity.cjs"); const s = f.service.sessions.get(opened.handleId);
  const timings = [];
  for (let i = 0; i < 3; i++) {
    for (let j = 0; j < 100; j++) assertFileIdentity(s.target, s.held);
    const busy = await contender.call("commit"); assert.equal(busy.error?.errcode, 5, "SQLITE_BUSY");
    assert.ok(busy.elapsedMs >= 50 && busy.elapsedMs < 2000); timings.push(busy.elapsedMs);
    assert.equal((await concurrentRows(f, opened)).rows.length, 2);
  }
  await writer.ok("rollback"); assert.equal((await contender.ok("commit")).count, 3);
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  t.diagnostic(JSON.stringify({ sourceWriterBusyMs: timings, commitAfterUnlock: true }));
});

for (const mode of ["PASSIVE", "FULL", "RESTART", "TRUNCATE"]) test(`Gate F ${mode} checkpoint changes invalidate; no checkpoint reader compatibility claim`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  const opened = await f.call("openSqliteFile"); assert.equal((await concurrentRows(f, opened)).rows.length, 2);
  const status = await writer.ok("checkpoint", { mode }); assert.equal(status.busy, 0);
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  if (mode === "TRUNCATE") await assert.rejects(f.call("openSqliteFile"), /supported journal|WAL|snapshot/i);
  t.diagnostic(JSON.stringify({ checkpoint: mode, status, oldHandleInvalidated: true }));
});

test("Gate F marker alone never enables WAL admission without Gate E", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { choose: chooseFile(writer.file) });
  f.identity.manifest.features.optional.push(require("./sqliteFixtureService.cjs").WAL_CONCURRENT_FEATURE);
  await assert.rejects(f.call("openSqliteFile"), /stable supported journal/);
  assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
});


test("Gate F BEGIN IMMEDIATE can change SHM before any commit and invalidates conservatively", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  const opened = await f.call("openSqliteFile");
  const before = fs.readFileSync(writer.file + "-shm");
  await writer.ok("begin");
  assert.notDeepEqual(fs.readFileSync(writer.file + "-shm"), before);
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  await writer.ok("rollback");
});

// Gate G deliberately uses E's unchanged strict parser and identity boundaries.
const sourceDigests = (file) => ["", "-wal", "-shm"].map((suffix) => require("node:crypto").createHash("sha256").update(fs.readFileSync(file + suffix)).digest("hex"));
for (const mode of ["PASSIVE", "FULL", "RESTART"]) test(`Gate G fresh admission after ${mode} reads exact committed rows; old session still invalidates`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  for (let i = 0; i < 4; i++) await writer.ok("commit");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  const old = await f.call("openSqliteFile");
  const expected = [["1", "Before WAL"], ["2", "Initial committed WAL"], ...Array.from({ length: 4 }, (_, i) => [String(i + 3), "Concurrent fixture commit"])];
  const rows = (opened) => query(f, opened.handleId, "SELECT id,title FROM notes ORDER BY id", { revision: opened.revision });
  assert.deepEqual((await rows(old)).rows, expected);
  const status = await writer.ok("checkpoint", { mode });
  assert.equal(status.busy, 0); assert.equal(status.log, 5); assert.equal(status.checkpointed, status.log);
  await closedConcurrentSession(f, old, () => assert.rejects(rows(old), /stale|unavailable/));
  const digests = sourceDigests(writer.file);
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot().size;
  for (let i = 0; i < 3; i++) {
    const fresh = await f.call("openSqliteFile");
    const schema = await f.call("readSchema", fileRequest(fresh));
    assert.deepEqual(schema.tables.map((table) => table.name), ["notes"]);
    assert.deepEqual(schema.tables[0].columns.map((column) => column.name), ["id", "title"]);
    assert.deepEqual((await rows(fresh)).rows, expected);
    assert.deepEqual(sourceDigests(writer.file), digests, "reader leaves all source bytes unchanged");
    await closedConcurrentSession(f, fresh, () => f.call("close", fileRequest(fresh)));
  }
  assert.equal(descriptorSnapshot().size, baseline);
  t.diagnostic(JSON.stringify({ checkpoint: mode, status, freshRows: expected.length, fdBaseline: baseline, fdFinal: descriptorSnapshot().size, sourceUnchanged: true }));
});

// Recover only a disposable COPY with native SQLite as the oracle. The product
// must reject the original and must never repair its source main/WAL/SHM.
function nativeRecoveryOracle(t, file, expectedCount) {
  const copy = file + ".oracle.sqlite";
  t.after(() => { for (const suffix of ["", "-wal", "-shm", "-journal"]) fs.rmSync(copy + suffix, { force: true }); });
  for (const suffix of ["", "-wal"]) fs.copyFileSync(file + suffix, copy + suffix);
  const { DatabaseSync } = require("node:sqlite"); const db = new DatabaseSync(copy);
  try {
    assert.deepEqual(db.prepare("PRAGMA integrity_check").all().map((r) => r.integrity_check), ["ok"]);
    assert.deepEqual(db.prepare("SELECT id FROM notes ORDER BY id").all().map((r) => r.id), Array.from({ length: expectedCount }, (_, i) => i + 1));
  } finally { db.close(); }
}
async function rejectRecoveryFixture(t, writer, expectedCount) {
  const before = sourceDigests(writer.file);
  nativeRecoveryOracle(t, writer.file, expectedCount);
  const { descriptorSnapshot, FIXTURE_DIRECTORY } = require("./sqliteFileIdentity.cjs");
  const baseline = descriptorSnapshot().size;
  const snapshots = () => fs.readdirSync(FIXTURE_DIRECTORY).filter((name) => name.startsWith("gate-e-snapshot-")).sort();
  const images = snapshots(); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  for (let i = 0; i < 3; i++) {
    await assert.rejects(f.call("openSqliteFile"), /WAL|snapshot|supported journal/i);
    assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
    assert.deepEqual(snapshots(), images); assert.equal(descriptorSnapshot().size, baseline);
    assert.deepEqual(sourceDigests(writer.file), before);
  }
  t.diagnostic(JSON.stringify({ nativeCopyRecoveredRows: expectedCount, productRejected: true, sourceUnchanged: true, fdBaseline: baseline, fdFinal: descriptorSnapshot().size }));
}
for (const partial of [false, true]) test(`Gate G SIGKILL with ${partial ? "partial" : "complete uncommitted"} spilled WAL tail rejects without publishing or repair`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); await writer.ok("commit");
  const prefix = fs.readFileSync(writer.file + "-wal");
  const spilled = await writer.ok("spill-uncommitted"); assert.ok(spilled.walBytes > prefix.length + 4120);
  const exited = observeExit(writer.child); writer.child.kill("SIGKILL"); await exited;
  const bytes = fs.readFileSync(writer.file + "-wal");
  assert.deepEqual(bytes.subarray(0, prefix.length), prefix);
  const pageSize = bytes.readUInt32BE(8); const frameSize = pageSize + 24;
  assert.equal((bytes.length - 32) % frameSize, 0);
  assert.equal(bytes.readUInt32BE(bytes.length - frameSize + 4), 0, "real last frame is uncommitted");
  if (partial) fs.truncateSync(writer.file + "-wal", bytes.length - 17);
  await rejectRecoveryFixture(t, writer, 3);
  t.diagnostic(JSON.stringify({ sigkill: true, partial, committedPrefixBytes: prefix.length, spilledBytes: bytes.length, pageSize }));
});

test("Gate G restart followed by shorter WAL epoch rejects stale physical tail even though native copy recovers", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  for (let i = 0; i < 4; i++) await writer.ok("commit");
  const old = fs.readFileSync(writer.file + "-wal");
  assert.equal((await writer.ok("checkpoint", { mode: "RESTART" })).busy, 0);
  assert.equal((await writer.ok("commit")).count, 7);
  const exited = observeExit(writer.child); writer.child.kill("SIGKILL"); await exited;
  const reset = fs.readFileSync(writer.file + "-wal");
  assert.equal(reset.length, old.length); assert.notDeepEqual(reset.subarray(16, 24), old.subarray(16, 24));
  assert.deepEqual(reset.subarray(32 + 4120), old.subarray(32 + 4120), "physical stale frames retained");
  await rejectRecoveryFixture(t, writer, 7);
});

test("Gate G TRUNCATE rejects empty WAL; a later complete committed WAL permits fresh selection", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  const old = await f.call("openSqliteFile");
  assert.deepEqual(await writer.ok("checkpoint", { mode: "TRUNCATE" }), { busy: 0, log: 0, checkpointed: 0 });
  await closedConcurrentSession(f, old, () => assert.rejects(concurrentRows(f, old), /stale|unavailable/));
  assert.equal(fs.statSync(writer.file + "-wal").size, 0);
  await rejectRecoveryFixture(t, writer, 2);
  await writer.ok("commit"); const fresh = await f.call("openSqliteFile");
  assert.deepEqual((await concurrentRows(f, fresh)).rows, [["1"], ["2"], ["3"]]);
  await closedConcurrentSession(f, fresh, () => f.call("close", fileRequest(fresh)));
});

for (const mode of ["PASSIVE", "FULL", "RESTART", "TRUNCATE"]) test(`Gate G ${mode} checkpoint respects an independent writer lock`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const contender = await concurrentWriter(t, writer.file);
  await writer.ok("begin");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); const opened = await f.call("openSqliteFile");
  const status = await contender.ok("checkpoint", { mode });
  assert.equal(status.busy, mode === "PASSIVE" ? 0 : 1);
  assert.equal(status.log, 1); assert.equal(status.checkpointed, 1);
  // Even a busy checkpoint may backfill pages, invalidating the old identity.
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  await writer.ok("rollback"); assert.equal((await contender.ok("checkpoint", { mode })).busy, 0);
  t.diagnostic(JSON.stringify({ checkpoint: mode, heldWriteTransaction: true, status, checkpointAfterRollback: true }));
});

test("Gate G marker alone cannot enable WAL without E or authorize a plugin path", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); await writer.ok("checkpoint", { mode: "FULL" });
  const f = fixture(t, { choose: chooseFile(writer.file) });
  f.identity.manifest.features.optional.push(require("./sqliteFixtureService.cjs").WAL_CHECKPOINT_FEATURE);
  await assert.rejects(f.call("openSqliteFile"), /stable supported journal/);
  await assert.rejects(f.call("openSqliteFile", { path: writer.file }), /contract/);
  assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
});

// Gate H pauses only the cooperating autonomous writer. Admission and reads
// retain every C/E/F/G fence; there is no product pause or refresh operation.
test("Gate H autonomous writer resumes across three verified pause/capture windows", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); let chooserCalls = 0;
  const f = fixture(t, { wal: true, choose: async () => { chooserCalls++; return { canceled: false, filePaths: [writer.file] }; } });
  const warm = await f.call("openSqliteFile");
  await closedConcurrentSession(f, warm, () => f.call("close", fileRequest(warm)));
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot().size;
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 64 });
  let last = 0; let previous = warm; const windows = [];
  for (let i = 0; i < 3; i++) {
    await writer.waitProgress((s) => s.commits >= last + 2);
    const paused = await writer.ok("pause-continuous"); const started = Date.now();
    assert.equal(paused.running, false); assert.equal(paused.error, undefined);
    assert.ok(paused.commits > last); assert.equal(writer.child.exitCode, null);
    const hashes = sourceDigests(writer.file);
    const fresh = await f.call("openSqliteFile");
    assert.notEqual(fresh.handleId, previous.handleId); assert.notEqual(fresh.revision, previous.revision);
    const schema = await f.call("readSchema", fileRequest(fresh));
    assert.deepEqual(schema.tables.map((table) => table.name), ["notes"]);
    assert.deepEqual(schema.tables[0].columns.map((column) => column.name), ["id", "title"]);
    const expected = [["1", "Before WAL"], ["2", "Initial committed WAL"], ...Array.from({ length: paused.commits }, (_, j) => [String(j + 3), "Autonomous fixture commit"])];
    const result = await query(f, fresh.handleId, "SELECT id,title FROM notes ORDER BY id", { revision: fresh.revision });
    assert.deepEqual(result.rows, expected); assert.equal(result.truncated, false);
    assert.deepEqual((await writer.ok("continuous-status")), paused);
    assert.deepEqual(sourceDigests(writer.file), hashes);
    windows.push({ rows: paused.count, pauseThroughPublicationMs: Date.now() - started });
    last = paused.commits;
    await writer.ok("resume-continuous"); await writer.waitProgress((s) => s.commits >= last + 2);
    await closedConcurrentSession(f, fresh, () => assert.rejects(concurrentRows(f, fresh), /stale|unavailable/));
    await assert.rejects(concurrentRows(f, fresh), /Unknown database session/);
    // Earlier returned data is historical; no old handle publishes new data.
    assert.deepEqual(result.rows, expected); previous = fresh;
    assert.equal(descriptorSnapshot().size, baseline);
  }
  const final = await writer.ok("pause-continuous");
  assert.ok(final.commits > last); assert.equal(chooserCalls, 4);
  t.diagnostic(JSON.stringify({ windows, autonomousCommits: final.commits, chooserCalls, sameWriterPid: writer.child.pid, fdBaseline: baseline, fdFinal: descriptorSnapshot().size }));
});

test("Gate H autonomous commits during pending admission publish no session and release fds", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot().size;
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file), authorize: async () => {
    await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 16 });
    await writer.waitProgress((s) => s.commits >= 3);
  } });
  await assert.rejects(f.call("openSqliteFile"), /stale|unavailable/);
  assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
  assert.equal(descriptorSnapshot().size, baseline);
  assert.ok((await writer.ok("pause-continuous")).commits >= 3);
});

test("Gate H resuming before result publication suppresses the captured rows", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 32 });
  await writer.waitProgress((s) => s.commits >= 2); const paused = await writer.ok("pause-continuous");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); const opened = await f.call("openSqliteFile");
  const s = f.service.sessions.get(opened.handleId); const send = s.worker.send.bind(s.worker);
  s.worker.send = (message) => {
    const { resolve, reject } = s.pending;
    s.pending.resolve = (result) => {
      writer.ok("resume-continuous").then(() => writer.waitProgress((p) => p.commits >= paused.commits + 2)).then(() => resolve(result), reject);
    };
    return send(message);
  };
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  await writer.ok("pause-continuous");
});

for (const mode of ["PASSIVE", "FULL", "RESTART", "TRUNCATE"]) test(`Gate H ${mode} inside a writer pause still invalidates the captured session`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 16 });
  await writer.waitProgress((s) => s.commits >= 3); await writer.ok("pause-continuous");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); const opened = await f.call("openSqliteFile");
  assert.equal((await writer.ok("checkpoint", { mode })).busy, 0);
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
});

test("Gate H pausing one writer does not coordinate another writer or preserve a reader", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const contender = await concurrentWriter(t, writer.file);
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 16 });
  await writer.waitProgress((s) => s.commits >= 2); const paused = await writer.ok("pause-continuous");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); const opened = await f.call("openSqliteFile");
  assert.equal((await contender.ok("commit")).count, paused.count + 1);
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
});

test("Gate H autonomous SQLITE_BUSY stops without retry; explicit restart after rollback commits", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const contender = await concurrentWriter(t, writer.file);
  await contender.ok("begin");
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 3 });
  const busy = await writer.waitProgress((s) => Boolean(s.error));
  assert.equal(busy.error.errcode, 5); assert.equal(busy.commits, 0); assert.equal(busy.running, false);
  await delay(120); assert.deepEqual(await writer.ok("continuous-status"), busy);
  assert.ok((await writer.call("resume-continuous")).error);
  await contender.ok("rollback");
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 3 });
  const done = await writer.waitProgress((s) => s.commits === 3);
  assert.equal(done.remaining, 0); assert.equal(done.count, 5); assert.equal(done.running, false);
  t.diagnostic(JSON.stringify({ busyCode: busy.error.errcode, automaticRetries: 0, explicitRestartCommits: done.commits }));
});

test("Gate H autonomous harness validates bounds and stops at its commit budget", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  for (const fields of [{ intervalMs: 0, totalCommits: 3 }, { intervalMs: 501, totalCommits: 3 }, { intervalMs: 20, totalCommits: 129 }, { intervalMs: 20, totalCommits: -1 }, { intervalMs: 20, totalCommits: 1.5 }]) {
    assert.ok((await writer.call("start-continuous", fields)).error);
  }
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 3 });
  const done = await writer.waitProgress((s) => s.remaining === 0);
  assert.equal(done.commits, 3); assert.equal(done.running, false);
  await delay(80); assert.deepEqual(await writer.ok("continuous-status"), done);
});

test("Gate H cancel after a pause capture releases fds while the writer resumes", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  const warm = await f.call("openSqliteFile"); await closedConcurrentSession(f, warm, () => f.call("close", fileRequest(warm)));
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot().size;
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 16 });
  await writer.waitProgress((s) => s.commits >= 2); const paused = await writer.ok("pause-continuous");
  const opened = await f.call("openSqliteFile"); await writer.ok("resume-continuous");
  await closedConcurrentSession(f, opened, () => f.call("cancel", fileRequest(opened)));
  await writer.waitProgress((s) => s.commits > paused.commits); await writer.ok("pause-continuous");
  assert.equal(descriptorSnapshot().size, baseline);
});

test("Gate H marker alone cannot admit WAL or accept a plugin path", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { choose: chooseFile(writer.file) });
  f.identity.manifest.features.optional.push(require("./sqliteFixtureService.cjs").WAL_CAPTURE_FEATURE);
  await assert.rejects(f.call("openSqliteFile"), /stable supported journal/);
  await assert.rejects(f.call("openSqliteFile", { path: writer.file }), /contract/);
  assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
});

for (const suffix of ["-wal", "-shm"]) test(`Gate H hostile ${suffix} replacement inside pause window still rejects`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 16 });
  await writer.waitProgress((s) => s.commits >= 2); await writer.ok("pause-continuous");
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); const opened = await f.call("openSqliteFile");
  fs.renameSync(writer.file + suffix, writer.file + suffix + ".old");
  fs.copyFileSync(writer.file + suffix + ".old", writer.file + suffix);
  await closedConcurrentSession(f, opened, () => assert.rejects(concurrentRows(f, opened), /stale|unavailable/));
  // Writer is killed without native cleanup; it never resumes on hostile names.
});

test("Gate H fresh selection after autonomous writes still rejects a partial WAL tail", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t);
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 16 });
  await writer.waitProgress((s) => s.commits >= 2); await writer.ok("pause-continuous");
  const exit = observeExit(writer.child); writer.child.kill("SIGKILL"); await exit;
  fs.truncateSync(writer.file + "-wal", fs.statSync(writer.file + "-wal").size - 17);
  const hashes = sourceDigests(writer.file);
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot().size;
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file) });
  await assert.rejects(f.call("openSqliteFile"), /WAL|snapshot|supported journal/i);
  assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
  assert.deepEqual(sourceDigests(writer.file), hashes); assert.equal(descriptorSnapshot().size, baseline);
});

// Fixed corpus through the same chooser/permission/worker route as good files.
test("Gate I fixed malformed corpus rejects before publication without source, worker or fd leaks", linuxOnly, async (t) => {
  const { buildMalformedCorpus } = require("../../scripts/sqlite-malformed-fixture.cjs");
  const { descriptorSnapshot, FIXTURE_DIRECTORY } = require("./sqliteFileIdentity.cjs");
  const { RPC_ERRORS, PluginRpcError } = require("./rpcRouter.cjs");
  const corpus = buildMalformedCorpus(); t.after(corpus.cleanup);
  const images = () => fs.readdirSync(FIXTURE_DIRECTORY).filter((name) => name.startsWith("gate-e-snapshot-")).sort();
  let chosen; const f = fixture(t, { wal: true, choose: () => ({ filePaths: [chosen] }) });
  // Warm Node/Electron's lazy child-process handles before checking exact fds.
  const warm = await open(f); const warmChild = f.service.sessions.get(warm).worker;
  const warmClosed = new Promise((resolve) => warmChild.once("close", resolve));
  await f.call("close", { handleId: warm }); await warmClosed;
  const baseline = descriptorSnapshot(); const initialImages = images();
  for (const entry of corpus.entries) await t.test(entry.name, async () => {
    chosen = entry.file;
    const before = entry.files.map(({ path: file }) => fs.readFileSync(file));
    const children = []; const closings = [];
    const run = f.service.run;
    f.service.run = (session, ...args) => {
      if (!children.includes(session.worker)) {
        children.push(session.worker);
        closings.push(new Promise((resolve) => session.worker.once("close", resolve)));
      }
      return run.call(f.service, session, ...args);
    };
    try {
      if (entry.expected === "accept") {
        const opened = await f.call("openSqliteFile");
        assert.deepEqual((await query(f, opened.handleId, "SELECT id FROM notes ORDER BY id", { revision: opened.revision })).rows,
          Array.from({ length: entry.name === "good" ? 40 : 41 }, (_, i) => [String(i + 1)]));
        await f.call(entry.name === "good" ? "close" : "cancel", fileRequest(opened));
      } else {
        await assert.rejects(f.call("openSqliteFile"), (error) => {
          assert.ok(error instanceof PluginRpcError);
          assert.equal(error.code, RPC_ERRORS[entry.expected]);
          assert.ok(["Select a regular disposable SQLite fixture with a stable supported journal and no links", "SQLite target is stale or unavailable", "Stable committed WAL fixture required"].includes(error.message));
          return true;
        });
      }
      // Assert product cleanup BEFORE fallback test cleanup can hide a leak.
      assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
      let timer;
      try { await Promise.race([Promise.all(closings), new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("Worker close deadline")), 2000); })]); }
      finally { clearTimeout(timer); }
    } finally { f.service.run = run; f.service.closeAll(); await Promise.all(closings); }
    assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
    for (const child of children) {
      assert.ok(child.killed); assert.equal(fs.existsSync(`/proc/${child.pid}`), false);
    }
    assert.deepEqual(images(), initialImages);
    assert.deepEqual(descriptorSnapshot(), baseline);
    entry.files.forEach(({ path: file }, i) => assert.deepEqual(fs.readFileSync(file), before[i]));
    t.diagnostic(JSON.stringify({ case: entry.name, expected: entry.expected, workersReaped: children.length, fdBaseline: baseline.size, fdFinal: descriptorSnapshot().size, sourceUnchanged: true }));
  });
});

test("Gate I marker cannot enable WAL, file admission or plugin paths alone", linuxOnly, async (t) => {
  const file = walCorpus(t); const f = fixture(t, { choose: chooseFile(file) });
  f.identity.manifest.features.optional.push(require("./sqliteFixtureService.cjs").MALFORMED_FEATURE);
  await assert.rejects(f.call("openSqliteFile"), (error) => error.code === require("./rpcRouter.cjs").RPC_ERRORS.permissionDenied);
  await assert.rejects(f.call("openSqliteFile", { path: file }), /contract/);
  f.identity.manifest.features.optional = [FEATURE, require("./sqliteFixtureService.cjs").MALFORMED_FEATURE];
  await assert.rejects(f.call("openSqliteFile"), (error) => error.code === require("./rpcRouter.cjs").RPC_ERRORS.unsupported);
  assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
});

// Gate J explicitly renews only append-only WAL sidecars, never normal reads.
const refreshFeatures = () => {
  const m = require("./sqliteFixtureService.cjs");
  return [m.FD_FEATURE, m.WAL_CONCURRENT_FEATURE, m.WAL_CHECKPOINT_FEATURE, m.WAL_CAPTURE_FEATURE, m.MALFORMED_FEATURE, m.WAL_REFRESH_FEATURE];
};
function enableRefresh(f) { f.identity.manifest.features.optional.push(...refreshFeatures()); }
function watchRefreshWorkers(f) {
  const children = []; const run = f.service.run.bind(f.service);
  f.service.run = (...args) => {
    const s = args[0];
    if (!children.some((entry) => entry.child === s.worker)) {
      children.push({ child: s.worker, closed: new Promise((resolve) => s.worker.once("close", resolve)), snapshot: s.snapshot });
    }
    return run(...args);
  };
  return async () => {
    assert.equal(f.service.sessions.size, 0); assert.equal(f.service.pendingFiles.size, 0);
    await Promise.race([Promise.all(children.map((entry) => entry.closed)), delay(2000).then(() => { throw new Error("Refresh worker cleanup deadline"); })]);
    for (const { child, snapshot } of children) {
      assert.equal(fs.existsSync(`/proc/${child.pid}`), false);
      assert.equal(snapshot.fd, undefined); assert.equal(fs.existsSync(snapshot.target.path), false);
    }
  };
}
test("Gate J one chooser, same handle, new revisions and exact committed IDs across explicit paused refreshes", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); let chooserCalls = 0;
  const f = fixture(t, { wal: true, choose: async () => { chooserCalls++; return { filePaths: [writer.file] }; } }); enableRefresh(f);
  const warm = await f.call("openSqliteFile"); await closedConcurrentSession(f, warm, () => f.call("close", fileRequest(warm))); chooserCalls = 0;
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot();
  const clean = watchRefreshWorkers(f); let opened = await f.call("openSqliteFile"); const handle = opened.handleId; const revisions = [opened.revision]; const windows = [];
  let lastCommits = 0;
  await writer.ok("start-continuous", { intervalMs: 20, totalCommits: 32 });
  for (let i = 0; i < 3; i++) {
    if (i) await writer.ok("resume-continuous");
    await writer.waitProgress((s) => s.commits >= lastCommits + 2 && s.running); const paused = await writer.ok("pause-continuous");
    const hashes = sourceDigests(writer.file); const old = opened; lastCommits = paused.commits;
    opened = await f.call("refreshSqliteFile", fileRequest(old));
    assert.equal(opened.handleId, handle); assert.ok(!revisions.includes(opened.revision)); revisions.push(opened.revision);
    await assert.rejects(concurrentRows(f, old), /Stale database revision/);
    assert.deepEqual((await concurrentRows(f, opened)).rows, Array.from({ length: paused.count }, (_, n) => [String(n + 1)]));
    assert.deepEqual(sourceDigests(writer.file), hashes); windows.push(paused.count);
    assert.equal(f.service.sessions.size, 1);
    // Old worker exit listeners must not remove the newly swapped same handle.
    await delay(20); assert.equal(f.service.sessions.size, 1);
  }
  assert.equal(chooserCalls, 1);
  await writer.ok("commit"); await assert.rejects(concurrentRows(f, opened), /stale|unavailable/);
  await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /Unknown/);
  await clean(); assert.deepEqual(descriptorSnapshot(), baseline);
  t.diagnostic(JSON.stringify({ chooserCalls, sameHandle: true, distinctRevisions: revisions.length, exactRows: windows, fdBaseline: baseline.size, fdFinal: descriptorSnapshot().size }));
});

for (const stage of ["permission", "worker-send", "worker-result", "final-auth"]) test(`Gate J source commit during refresh ${stage} suppresses revision and reaps both generations`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); let armed = false;
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file), authorize: async () => { if (armed && stage === "permission") await writer.ok("commit"); } }); enableRefresh(f);
  const warm = await f.call("openSqliteFile"); await closedConcurrentSession(f, warm, () => f.call("close", fileRequest(warm)));
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot(); const clean = watchRefreshWorkers(f);
  const opened = await f.call("openSqliteFile"); await writer.ok("commit"); armed = true;
  const run = f.service.run.bind(f.service);
  f.service.run = async (s, op, request, context) => {
    if (s.handleId !== opened.handleId && stage === "worker-send") await writer.ok("commit");
    if (s.handleId !== opened.handleId && stage === "worker-result") {
      const send = s.worker.send.bind(s.worker);
      s.worker.send = (message) => { const { resolve, reject } = s.pending; s.pending.resolve = (value) => writer.ok("commit").then(() => resolve(value), reject); return send(message); };
    }
    return run(s, op, request, context);
  };
  if (stage === "final-auth") {
    const auth = f.service.authenticate.bind(f.service); let candidate;
    f.service.authenticate = async (context) => {
      await auth(context);
      candidate ??= [...f.service.sessions.values()].find((s) => s.handleId !== opened.handleId);
      if (candidate && !candidate.pending && armed) { armed = false; await writer.ok("commit"); }
    };
  }
  await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /stale|changed|unavailable/i);
  await clean(); assert.deepEqual(descriptorSnapshot(), baseline);
});

for (const attack of ["main-replace", "wal-replace", "shm-replace", "wal-link", "wal-symlink", "wal-prefix", "partial-tail", "PASSIVE", "FULL", "RESTART", "TRUNCATE"]) test(`Gate J refresh rejects ${attack} without rebasing main identity or WAL prefix`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); enableRefresh(f);
  const clean = watchRefreshWorkers(f); const opened = await f.call("openSqliteFile");
  if (["PASSIVE", "FULL", "RESTART", "TRUNCATE"].includes(attack)) await writer.ok("checkpoint", { mode: attack });
  else if (attack.endsWith("replace")) {
    const file = writer.file + (attack.startsWith("main") ? "" : attack.startsWith("wal") ? "-wal" : "-shm");
    fs.renameSync(file, file + ".old"); fs.copyFileSync(file + ".old", file);
    t.after(() => fs.rmSync(file + ".old", { force: true }));
  } else if (attack === "wal-link") {
    fs.linkSync(writer.file + "-wal", writer.file + "-wal.old");
  } else if (attack === "wal-symlink") {
    fs.renameSync(writer.file + "-wal", writer.file + "-wal.old"); fs.symlinkSync(writer.file + "-wal.old", writer.file + "-wal");
  } else if (attack === "wal-prefix") {
    const fd = fs.openSync(writer.file + "-wal", "r+"); fs.writeSync(fd, Buffer.from([0]), 0, 1, 16); fs.closeSync(fd);
  } else fs.appendFileSync(writer.file + "-wal", Buffer.from([1, 2, 3]));
  await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /refresh|WAL/i); await clean();
});

for (const action of ["close", "cancel", "abort", "revoke", "runtime-release", "source-swap"]) test(`Gate J ${action} during refresh permission wait closes the old session and candidate descriptors`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); let armed = false; let resume;
  const f = fixture(t, { connectionStore: {}, wal: true, choose: chooseFile(writer.file), authorize: () => armed ? new Promise((r) => { resume = r; }) : undefined }); enableRefresh(f);
  const warm = await f.call("openSqliteFile"); await closedConcurrentSession(f, warm, () => f.call("close", fileRequest(warm)));
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot(); const clean = watchRefreshWorkers(f);
  const opened = await f.call("openSqliteFile"); await writer.ok("commit"); armed = true;
  const controller = new AbortController(); const p = f.call("refreshSqliteFile", fileRequest(opened), controller.signal);
  const rejected = assert.rejects(p); while (!resume) await delay(1);
  for (const method of ["refreshSqliteFile", "readSchema", "query", "saveConnection"]) {
    await assert.rejects(f.call(method, { ...fileRequest(opened), ...(method === "query" ? { sql: "SELECT 1", parameters: [], mode: "read" } : {}), ...(method === "saveConnection" ? { meta: { name: "race", color: "default" } } : {}) }), /refresh is active/);
  }
  if (["close", "cancel"].includes(action)) await f.call(action, fileRequest(opened));
  else if (action === "abort") controller.abort();
  else if (action === "revoke") f.revoke();
  else if (action === "runtime-release") f.service.releaseRuntime(f.identity.runtimeId);
  else f.swap();
  if (action !== "source-swap") assert.equal(f.service.sessions.size, 0, "cancel/revoke releases ownership before permission resolves");
  resume(); await rejected; await clean(); assert.deepEqual(descriptorSnapshot(), baseline);
});

test("Gate J requires every feature, refuses memory/rollback, plugin paths and stale revisions", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); enableRefresh(f);
  const opened = await f.call("openSqliteFile");
  for (const feature of [FILE_FEATURE, WAL_FEATURE, ...refreshFeatures()]) {
    const saved = f.identity.manifest.features.optional; f.identity.manifest.features.optional = saved.filter((x) => x !== feature);
    await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /unavailable/); f.identity.manifest.features.optional = saved;
  }
  await assert.rejects(f.call("refreshSqliteFile", { ...fileRequest(opened), path: writer.file }), /contract/);
  await assert.rejects(f.call("refreshSqliteFile", { ...fileRequest(opened), revision: "wrong" }), /revision/);
  const memory = await f.call("openFixture"); await assert.rejects(f.call("refreshSqliteFile", { handleId: memory.handleId }), /Only open WAL/);
  await f.call("close", { handleId: memory.handleId }); await closedConcurrentSession(f, opened, () => f.call("cancel", fileRequest(opened)));
});

for (const action of ["cancel", "abort", "revoke", "runtime-release"]) test(`Gate J ${action} while replacement worker is pending reaps both snapshots`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); enableRefresh(f);
  const warm = await f.call("openSqliteFile"); await closedConcurrentSession(f, warm, () => f.call("close", fileRequest(warm)));
  const { descriptorSnapshot } = require("./sqliteFileIdentity.cjs"); const baseline = descriptorSnapshot(); const clean = watchRefreshWorkers(f);
  const opened = await f.call("openSqliteFile"); await writer.ok("commit");
  let ready; const candidateReady = new Promise((resolve) => { ready = resolve; }); const run = f.service.run.bind(f.service);
  f.service.run = (s, op, request, context) => {
    if (s.handleId !== opened.handleId) {
      const send = s.worker.send.bind(s.worker);
      s.worker.send = (message) => { s.pending.resolve = () => { ready(); }; return send(message); };
    }
    return run(s, op, request, context);
  };
  const controller = new AbortController(); const pending = f.call("refreshSqliteFile", fileRequest(opened), controller.signal); const rejected = assert.rejects(pending);
  await candidateReady;
  if (action === "cancel") await f.call("cancel", fileRequest(opened));
  else if (action === "abort") controller.abort();
  else if (action === "revoke") f.revoke();
  else f.service.releaseRuntime(f.identity.runtimeId);
  await rejected; await clean(); assert.deepEqual(descriptorSnapshot(), baseline);
});

test("Gate J rollback session cannot refresh and a pending query excludes refresh", linuxOnly, async (t) => {
  const file = disposableFile(t); const f = fixture(t, { wal: true, choose: chooseFile(file) }); enableRefresh(f);
  const opened = await f.call("openSqliteFile"); await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /Only open WAL/);
  await f.call("close", fileRequest(opened));
  const writer = await concurrentWriter(t); const g = fixture(t, { wal: true, choose: chooseFile(writer.file) }); enableRefresh(g);
  const wal = await g.call("openSqliteFile"); const pending = query(g, wal.handleId, endlessSql, { revision: wal.revision, timeoutMs: 100 }); const rejected = assert.rejects(pending, /deadline/);
  await delay(20); await assert.rejects(g.call("refreshSqliteFile", fileRequest(wal)), /operation is already active/); await rejected;
});

for (const suffix of ["", "-wal", "-shm"]) test(`Gate J restored-name ABA during refresh permission rejects ${suffix || "main"}`, linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); let armed = false;
  const f = fixture(t, { wal: true, choose: chooseFile(writer.file), authorize: async () => {
    if (!armed) return;
    const file = writer.file + suffix; fs.renameSync(file, file + ".old"); fs.copyFileSync(file + ".old", file); fs.unlinkSync(file); fs.renameSync(file + ".old", file);
  } }); enableRefresh(f);
  const clean = watchRefreshWorkers(f); const opened = await f.call("openSqliteFile"); await writer.ok("commit"); armed = true;
  await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /changed/); await clean();
});

test("Gate J replacement worker consumes the existing two-worker runtime budget", linuxOnly, async (t) => {
  const writer = await concurrentWriter(t); const f = fixture(t, { wal: true, choose: chooseFile(writer.file) }); enableRefresh(f);
  const clean = watchRefreshWorkers(f); const opened = await f.call("openSqliteFile");
  // Track only WAL children in the cleanup helper; memory has no derived image.
  const run = f.service.run; f.service.run = PluginSqliteFixtureService.prototype.run.bind(f.service);
  const memory = await f.call("openFixture"); f.service.run = run;
  const child = f.service.sessions.get(memory.handleId).worker; const closed = new Promise((resolve) => child.once("close", resolve));
  await writer.ok("commit"); await assert.rejects(f.call("refreshSqliteFile", fileRequest(opened)), /Two database sessions/);
  assert.equal(f.service.sessions.size, 1); await f.call("close", { handleId: memory.handleId }); await closed; await clean();
});
