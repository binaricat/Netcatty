"use strict";
// Trusted host worker. Only host-selected fixture targets; no plugin paths or code.
const { bindingCount } = require("./sqliteFixtureSql.cjs");
const parentPort = { on: (event, listener) => process.on(event, listener), postMessage: (message) => process.send(message) };
process.on("disconnect", () => process.exit(0));
const { DatabaseSync, constants: C } = require("node:sqlite");
const { assertFileIdentity } = require("./sqliteFileIdentity.cjs");
let db; let schema; let target; let mode = "read";
const safeFunctions = new Set(["count", "sum", "avg", "min", "max", "length", "lower", "upper", "substr", "substring", "coalesce", "ifnull", "nullif", "abs", "round", "typeof"]);
function initialize(selectedTarget) {
  target = selectedTarget;
  if (target) assertFileIdentity(target);
  db = new DatabaseSync(target ? target.path : ":memory:", { allowExtension: false, readOnly: Boolean(target), timeout: 100 });
  db.enableDefensive(true);
  if (target) {
    assertFileIdentity(target);
    db.exec("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;");
    const table = db.prepare("PRAGMA table_list('notes')").all().find((t) => t.schema === "main" && t.name === "notes");
    if (!table || table.type !== "table") throw new Error("Ordinary notes table required");
  } else {
    db.exec("CREATE TABLE notes(id INTEGER PRIMARY KEY CHECK(id BETWEEN 1 AND 1000), title TEXT NOT NULL CHECK(length(title)<=2048), status TEXT NOT NULL CHECK(length(status)<=128)); INSERT INTO notes VALUES(1,'Synthetic launch checklist','open'),(2,'Disposable fixture review','done'),(3,'Parameter binding example','open');");
  }
  schema = { tables: [{ name: "notes", columns: db.prepare("PRAGMA table_info(notes)").all().map((c) => ({ name: c.name, type: c.type || "ANY", primaryKey: c.pk > 0 })) }] };
  db.setAuthorizer((action, arg1, arg2, database) => {
    if (action === C.SQLITE_SELECT || action === C.SQLITE_RECURSIVE) return C.SQLITE_OK;
    if (action === C.SQLITE_READ && (database === "main" || database === null) && arg1 === "notes") return C.SQLITE_OK;
    if (action === C.SQLITE_FUNCTION && safeFunctions.has(String(arg2).toLowerCase())) return C.SQLITE_OK;
    if (!target && mode === "write" && database === "main" && arg1 === "notes" && [C.SQLITE_INSERT, C.SQLITE_UPDATE, C.SQLITE_DELETE].includes(action)) return C.SQLITE_OK;
    return C.SQLITE_DENY;
  });
  if (target) assertFileIdentity(target);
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
    if (!db) initialize(request.target);
    fatal = true;
    if (target) assertFileIdentity(target);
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
    if (target) assertFileIdentity(target);
    fatal = false;
    parentPort.postMessage({ id, result: { columns, rows, changes, truncated, elapsedMs: Date.now() - started } });
  } catch {
    // SQL diagnostics may contain input/values. Keep this public error bounded
    // and content-free; the editor retains the user's statement locally.
    parentPort.postMessage({ id, fatal, error: "Statement rejected or failed: check SQL, bindings and fixture-only restrictions" });
  } finally { statement?.close?.(); mode = "read"; }
});
parentPort.postMessage({ ready: true });
