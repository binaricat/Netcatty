"use strict";
// Trusted host worker. Only host-selected fixture targets; no plugin paths or code.
const { bindingCount } = require("./sqliteFixtureSql.cjs");
const parentPort = { on: (event, listener) => process.on(event, listener), postMessage: (message) => process.send(message) };
process.on("disconnect", () => process.exit(0));
const { DatabaseSync, constants: C } = require("node:sqlite");
const { assertFileIdentity, descriptorSnapshot, bindSqliteDescriptor, assertSqliteDescriptor, MULTITABLE_FIXTURE_DIRECTORY } = require("./sqliteFileIdentity.cjs");
const path = require("node:path");
let db; let schema; let target; let nativeFd; let snapshotTarget;
const snapshotHeld = { fd: 5 };
const held = { fd: 4 };
function checkTarget() {
  if (!target) return;
  assertFileIdentity(target, held);
  if (snapshotTarget) assertFileIdentity(snapshotTarget, snapshotHeld);
  if (nativeFd !== undefined) assertSqliteDescriptor(snapshotTarget ?? target, nativeFd);
}
let mode = "read";
const safeFunctions = new Set(["count", "sum", "avg", "min", "max", "length", "lower", "upper", "substr", "substring", "coalesce", "ifnull", "nullif", "abs", "round", "typeof"]);
function initialize(selectedTarget, selectedSnapshot) {
  target = selectedTarget; snapshotTarget = selectedSnapshot;
  if (target?.sidecars) {
    if (!snapshotTarget) throw new Error("Verified WAL snapshot required");
    held.sidecars = { wal: { fd: 6 }, ...(target.sidecars.shm ? { shm: { fd: 7 } } : {}) };
  }
  checkTarget();
  const before = target ? descriptorSnapshot() : null;
  db = new DatabaseSync(target ? (snapshotTarget ? "/proc/self/fd/5" : "/proc/self/fd/4") : ":memory:", { allowExtension: false, readOnly: Boolean(target), timeout: 100 });
  if (target) nativeFd = bindSqliteDescriptor(snapshotTarget ?? target, snapshotTarget ? snapshotHeld : held, before);
  db.enableDefensive(true);
  if (target) {
    checkTarget();
    db.exec("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;");
    // Schema enumeration alone can admit damaged data pages. Check the held
    // rollback image (or E's verified WAL-derived image) before any publication.
    // Limit diagnostics to one; never send native text to the plugin. Native
    // work stays inside the service's existing kill/cancel deadline.
    if (db.prepare("PRAGMA main.integrity_check(1)").get()?.integrity_check !== "ok") {
      throw new Error("SQLite fixture integrity unavailable");
    }
    checkTarget();
  } else {
    db.exec("CREATE TABLE notes(id INTEGER PRIMARY KEY CHECK(id BETWEEN 1 AND 1000), title TEXT NOT NULL CHECK(length(title)<=2048), status TEXT NOT NULL CHECK(length(status)<=128)); INSERT INTO notes VALUES(1,'Synthetic launch checklist','open'),(2,'Disposable fixture review','done'),(3,'Parameter binding example','open');");
  }
  // Only the new fixed disposable directory admits multi-table schemas. M2 and
  // memory keep their notes-only surface. Never authorize sqlite_* or shadows.
  const multi = target && path.dirname(target.path) === MULTITABLE_FIXTURE_DIRECTORY;
  const objects = db.prepare("PRAGMA table_list").all().filter((t) => t.schema === "main"
    && (multi ? !t.name.toLowerCase().startsWith("sqlite_") : t.name === "notes"))
    .sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
  if (!objects.length || objects.length > 32 || objects.some((t) => !["table", ...(multi ? ["view"] : [])].includes(t.type)
    || t.name.length > 64 || t.ncol > 32)) throw new Error("Fixture schema unavailable");
  const quote = (name) => '"' + name.replaceAll('"', '""') + '"';
  schema = { tables: objects.map((t) => {
    const columns = db.prepare(`PRAGMA main.table_xinfo(${quote(t.name)})`).all();
    if (columns.some((c) => c.hidden || c.name.length > 128 || c.type.length > 64)) throw new Error("Fixture columns unavailable");
    // INTEGER PRIMARY KEY aliases rowid unless SQLite created a PK index (e.g.
    // PRIMARY KEY DESC). Ordinary rowid tables can otherwise have nullable PKs.
    const rowidPk = t.type === "table" && !t.wr && columns.filter((c) => c.pk).length === 1
      && !db.prepare(`PRAGMA main.index_list(${quote(t.name)})`).all().some((i) => i.origin === "pk");
    return { name: t.name, kind: t.type, columns: columns.map((c) => ({
      name: c.name, type: c.type || "ANY", primaryKey: c.pk > 0,
      ...(t.type === "table" ? { nullable: !(c.notnull || c.pk && (t.wr || t.strict || rowidPk && c.type.toUpperCase() === "INTEGER")) } : {}),
    })) };
  }) };
  if (Buffer.byteLength(JSON.stringify(schema)) > 96 * 1024) throw new Error("Schema budget exceeded");
  const readable = new Set(objects.map((t) => t.name));
  db.setAuthorizer((action, arg1, arg2, database) => {
    if (action === C.SQLITE_SELECT || action === C.SQLITE_RECURSIVE) return C.SQLITE_OK;
    if (action === C.SQLITE_READ && (database === "main" || database === null) && readable.has(arg1)) return C.SQLITE_OK;
    if (action === C.SQLITE_FUNCTION && safeFunctions.has(String(arg2).toLowerCase())) return C.SQLITE_OK;
    if (!target && mode === "write" && database === "main" && arg1 === "notes" && [C.SQLITE_INSERT, C.SQLITE_UPDATE, C.SQLITE_DELETE].includes(action)) return C.SQLITE_OK;
    return C.SQLITE_DENY;
  });
  checkTarget();
}
function scalar(value) {
  if (typeof value === "bigint") return value.toString();
  if (value instanceof Uint8Array) return `[BLOB ${value.byteLength} bytes: preview unavailable]`;
  if (typeof value === "string") return value.slice(0, 2048);
  if (typeof value === "number" && !Number.isFinite(value)) return String(value);
  return value;
}
parentPort.on("message", ({ id, operation, request }) => {
  const started = Date.now(); let statement; let fatal = !db;
  try {
    if (!db) initialize(request.target, request.snapshotTarget);
    fatal = true;
    checkTarget();
    fatal = false;
    if (target && request.mode === "write") throw new Error("File writes unavailable");
    if (operation === "schema") { parentPort.postMessage({ id, result: schema }); return; }
    if (bindingCount(request.sql) !== request.parameters.length) throw new Error("Binding count mismatch");
    mode = request.mode;
    statement = db.prepare(request.sql);
    // prepare() otherwise silently ignores trailing statements. No scripts here.
    if (request.sql.slice(statement.sourceSQL.length).trim()) throw new Error("Multiple statements are unavailable");
    statement.setReadBigInts(true);
    statement.setReturnArrays(true);
    const columns = statement.columns().map((c) => c.name.slice(0, 128));
    if (columns.length > 32) throw new Error("Column budget exceeded");
    const parameters = request.parameters.map((v) => typeof v === "boolean" ? Number(v) : v);
    const rows = []; let truncated = false; let changes = 0; let bytes = 0;
    if (columns.length) {
      // Writes with RETURNING are intentionally unavailable: stopping iteration
      // would otherwise obscure statement completion and affected-row semantics.
      if (mode === "write") throw new Error("Write RETURNING is unavailable");
      for (const values of statement.iterate(...parameters)) {
        const row = values.map(scalar); const size = Buffer.byteLength(JSON.stringify(row));
        if (rows.length >= (request.maxRows ?? 100) || bytes + size > 96 * 1024) { truncated = true; break; }
        if (values.some((v) => typeof v === "string" && v.length > 2048)) truncated = true;
        rows.push(row); bytes += size;
      }
    } else {
      if (mode !== "write") throw new Error("Read requires a result statement");
      changes = Number(statement.run(...parameters).changes);
    }
    fatal = true;
    checkTarget();
    fatal = false;
    parentPort.postMessage({ id, result: { columns, rows, changes, truncated, elapsedMs: Date.now() - started } });
  } catch {
    if (target) { try { checkTarget(); } catch { fatal = true; } }
    // SQL diagnostics may contain input/values. Keep this public error bounded
    // and content-free; the editor retains the user's statement locally.
    parentPort.postMessage({ id, fatal, error: "Statement rejected or failed: check SQL, bindings and fixture-only restrictions" });
  } finally { statement?.close?.(); mode = "read"; }
});
parentPort.postMessage({ ready: true });
