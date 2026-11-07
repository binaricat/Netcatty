"use strict";
// Test-only fixed Gate I corpus. No product writes or arbitrary output roots.
const fs = require("node:fs");
const path = require("node:path");
const { randomUUID, createHash } = require("node:crypto");
const { DatabaseSync } = require("node:sqlite");
const { FIXTURE_DIRECTORY } = require("../electron/plugins/sqliteFileIdentity.cjs");
function rechecksum(wal) {
  // Test construction only: make structural damage checksum-valid, so E's WAL
  // checksum guard alone cannot masquerade as a database integrity check.
  let a = 0; let b = 0;
  const word = wal.readUInt32BE(0) === 0x377f0682 ? (i) => wal.readUInt32LE(i) : (i) => wal.readUInt32BE(i);
  const sum = (start, end) => { for (let i = start; i < end; i += 8) { a = (a + word(i) + b) >>> 0; b = (b + word(i + 4) + a) >>> 0; } };
  sum(0, 24); wal.writeUInt32BE(a, 24); wal.writeUInt32BE(b, 28);
  const size = wal.readUInt32BE(8);
  for (let i = 32; i < wal.length; i += size + 24) {
    sum(i, i + 8); sum(i + 24, i + 24 + size);
    wal.writeUInt32BE(a, i + 16); wal.writeUInt32BE(b, i + 20);
  }
}
function buildMalformedCorpus() {
  fs.mkdirSync(FIXTURE_DIRECTORY, { recursive: true });
  const prefix = path.join(FIXTURE_DIRECTORY, `gate-i-${randomUUID()}`);
  const owned = []; const entries = [];
  const write = (file, bytes) => { fs.writeFileSync(file, bytes, { flag: "wx", mode: 0o600 }); owned.push(file); };
  const cleanup = () => { for (const file of owned) fs.rmSync(file, { force: true }); };
  const add = (name, main, wal, expected, mutation) => {
    const file = `${prefix}-${name}.sqlite`; write(file, main);
    if (wal) write(file + "-wal", wal);
    entries.push({ name, file, expected, mutation, files: [file, ...(wal ? [file + "-wal"] : [])].map((p) => ({ path: p, bytes: fs.statSync(p).size, sha256: createHash("sha256").update(fs.readFileSync(p)).digest("hex") })) });
  };
  const seed = prefix + "-seed.sqlite"; write(seed, Buffer.alloc(0));
  let db;
  try {
    db = new DatabaseSync(seed);
    db.exec("PRAGMA page_size=1024; CREATE TABLE notes(id INTEGER PRIMARY KEY,title TEXT NOT NULL,status TEXT NOT NULL);");
    const insert = db.prepare("INSERT INTO notes VALUES(?,?,?)");
    for (let id = 1; id <= 40; id++) insert.run(id, `Gate I synthetic note ${id}: ` + "x".repeat(96), "open");
    const root = db.prepare("SELECT rootpage FROM sqlite_schema WHERE name='notes'").get().rootpage;
    db.close(); db = undefined;
    const good = fs.readFileSync(seed);
    add("good", good, null, "accept", "Unmodified 40-row notes control, page size 1024");
    add("zero-length", Buffer.alloc(0), null, "permissionDenied", "Empty file");
    add("non-sqlite", Buffer.alloc(512, 0x78), null, "permissionDenied", "512 ASCII x bytes");
    const wrong = Buffer.from(good); wrong[0] = 0x58;
    add("wrong-magic", wrong, null, "permissionDenied", "Main byte 0 changed to X");
    add("truncated-header", good.subarray(0, 64), null, "permissionDenied", "Only first 64 main bytes retained");
    add("truncated-db", good.subarray(0, good.length - 1024), null, "failedPrecondition", "Final main page removed; original page count retained");
    const rootOffset = (Number(root) - 1) * 1024;
    if (good[rootOffset] !== 5) throw new Error("Expected interior notes root");
    const cell = good.readUInt16BE(rootOffset + 12);
    const leaf = good.readUInt32BE(rootOffset + cell);
    const damaged = Buffer.from(good); damaged[(leaf - 1) * 1024] = 0;
    add("corrupt-data-page", damaged, null, "failedPrecondition", `Leaf page ${leaf} type byte at ${(leaf - 1) * 1024} changed to zero; schema/root untouched`);
    const freelist = Buffer.from(good); freelist.writeUInt32BE(1, 36);
    add("freelist-count", freelist, null, "failedPrecondition", "Header freelist count at byte 36 set to 1 with no trunk (integrity diagnostics, not necessarily a native exception)");
    db = new DatabaseSync(seed); db.exec("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; INSERT INTO notes VALUES(41,'Gate I committed WAL note','done');");
    const main = fs.readFileSync(seed); const wal = fs.readFileSync(seed + "-wal");
    add("good-wal", main, wal, "accept", "Complete committed 41-row WAL control; optional SHM absent");
    add("truncated-wal-header", main, wal.subarray(0, 16), "permissionDenied", "Only first 16 WAL bytes retained");
    add("partial-wal-frame", main, wal.subarray(0, wal.length - 17), "failedPrecondition", "Final 17 WAL bytes removed");
    const corruptWal = Buffer.from(wal); let offset;
    for (let i = 32; i < wal.length; i += 1048) if (wal.readUInt32BE(i) !== 1 && wal[i + 24] === 13) { offset = i + 24; break; }
    if (offset === undefined) throw new Error("Expected WAL leaf frame");
    corruptWal[offset] = 0; rechecksum(corruptWal);
    add("corrupt-wal-page", main, corruptWal, "failedPrecondition", `WAL leaf type byte at ${offset} changed to zero, all WAL checksums recomputed`);
    db.close(); db = undefined;
    fs.unlinkSync(seed); owned.splice(owned.indexOf(seed), 1);
    return { entries, cleanup };
  } catch (error) { db?.close(); cleanup(); throw error; }
}
module.exports = { buildMalformedCorpus };
if (require.main === module) {
  const corpus = buildMalformedCorpus();
  // Caller saves this bounded synthetic inventory as evidence; no secrets/data.
  process.stdout.write(JSON.stringify({ version: 1, root: FIXTURE_DIRECTORY, entries: corpus.entries }, null, 2) + "\n");
}
