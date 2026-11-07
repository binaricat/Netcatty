"use strict";
// Test-only writer protocol. Never loaded by the host or shipped as a capability.
// Only generated Gate F files in the existing M2 fixture directory are writable.
const fs = require("node:fs");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { DatabaseSync } = require("node:sqlite");
const { FIXTURE_DIRECTORY, holdFileIdentity, closeFileIdentity } = require("../electron/plugins/sqliteFileIdentity.cjs");
let db; let file;
process.on("disconnect", () => process.exit(0));
process.on("message", ({ id, operation, target, mode }) => {
  const started = Date.now();
  try {
    let result;
    if (operation === "create" || operation === "attach") {
      if (db) throw new Error("Already initialized");
      if (operation === "create") {
        fs.mkdirSync(FIXTURE_DIRECTORY, { recursive: true });
        file = path.join(FIXTURE_DIRECTORY, `gate-f-writer-${randomUUID()}.sqlite`);
        fs.closeSync(fs.openSync(file, "wx", 0o600));
      } else {
        if (path.dirname(target) !== FIXTURE_DIRECTORY || !/^gate-f-writer-[a-f0-9-]{36}\.sqlite$/.test(path.basename(target))) throw new Error("Not an owned fixture");
        const held = holdFileIdentity(target, { allowWal: true });
        closeFileIdentity(held); file = target;
      }
      db = new DatabaseSync(file, { timeout: 100 });
      if (operation === "create") db.exec("CREATE TABLE notes(id INTEGER PRIMARY KEY, title TEXT); INSERT INTO notes VALUES(1,'Before WAL'); PRAGMA journal_mode=WAL;");
      db.exec("PRAGMA wal_autocheckpoint=0;");
      if (operation === "create") db.exec("INSERT INTO notes VALUES(2,'Initial committed WAL');");
      result = { file, pid: process.pid };
    } else {
      if (!db) throw new Error("Not initialized");
      if (operation === "commit") {
        db.exec("INSERT INTO notes(title) VALUES('Concurrent fixture commit');");
        result = { count: db.prepare("SELECT count(*) AS n FROM notes").get().n };
      } else if (operation === "begin") { db.exec("BEGIN IMMEDIATE;"); result = { locked: true }; }
      else if (operation === "spill-uncommitted") {
        // Bounded crash corpus: cache spill writes real frames without a commit.
        // The parent SIGKILLs this process after the acknowledgement.
        db.exec("PRAGMA cache_size=8; PRAGMA cache_spill=ON; BEGIN IMMEDIATE;");
        const insert = db.prepare("INSERT INTO notes(title) VALUES(?)");
        for (let i = 0; i < 128; i++) insert.run("Uncommitted fixture " + "x".repeat(4000));
        result = { uncommittedRows: 128, walBytes: fs.statSync(file + "-wal").size };
      }
      else if (operation === "rollback") { db.exec("ROLLBACK;"); result = { locked: false }; }
      else if (operation === "checkpoint" && ["PASSIVE", "FULL", "RESTART", "TRUNCATE"].includes(mode)) result = db.prepare(`PRAGMA wal_checkpoint(${mode})`).get();
      else throw new Error("Unknown fixture operation");
    }
    process.send({ id, result, elapsedMs: Date.now() - started });
  } catch (error) {
    process.send({ id, error: { code: error.code, errcode: error.errcode }, elapsedMs: Date.now() - started });
  }
});
