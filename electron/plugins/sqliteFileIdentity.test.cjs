"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { randomUUID } = require("node:crypto");
const { spawn } = require("node:child_process");
const { DatabaseSync } = require("node:sqlite");
const { FIXTURE_DIRECTORY, MAX_FILE_BYTES, holdFileIdentity, closeFileIdentity, assertFileIdentity,
  descriptorSnapshot, bindSqliteDescriptor, assertSqliteDescriptor } = require("./sqliteFileIdentity.cjs");
const linux = { skip: process.platform !== "linux" };
function fixture(t) {
  fs.mkdirSync(FIXTURE_DIRECTORY, { recursive: true });
  const file = `${FIXTURE_DIRECTORY}/gate-c-${randomUUID()}.sqlite`;
  const db = new DatabaseSync(file);
  db.exec("CREATE TABLE notes(id INTEGER PRIMARY KEY,title TEXT); INSERT INTO notes VALUES(1,'original');"); db.close();
  t.after(() => { for (const suffix of ["", ".old", "-wal", "-shm", "-journal"]) fs.rmSync(file + suffix, { force: true }); });
  return file;
}
function hold(t, file) { const held = holdFileIdentity(file); t.after(() => closeFileIdentity(held)); return held; }

test("held fd survives namespace replacement; symlink, hardlink, rename, ABA, rewrite and dangling links fail closed", linux, (t) => {
  for (const mutation of ["symlink", "hardlink", "rename", "aba", "rewrite", "truncate", "dangling"]) {
    const file = fixture(t); const attacker = fixture(t); const held = hold(t, file);
    const inode = fs.fstatSync(held.fd, { bigint: true }).ino;
    if (mutation === "rewrite") {
      const bytes = fs.readFileSync(file); bytes[bytes.length - 1] ^= 1;
      fs.writeFileSync(file, bytes);
    } else if (mutation === "truncate") fs.truncateSync(file, 100);
    else {
      if (mutation === "aba") fs.unlinkSync(file); else fs.renameSync(file, file + ".old");
      if (["rename", "aba"].includes(mutation)) fs.copyFileSync(attacker, file);
      else if (mutation === "hardlink") fs.linkSync(attacker, file);
      else fs.symlinkSync(mutation === "dangling" ? attacker + ".missing" : attacker, file);
    }
    assert.equal(fs.fstatSync(held.fd, { bigint: true }).ino, inode);
    assert.throws(() => assertFileIdentity(held.target, held), undefined, mutation);
    closeFileIdentity(held);
  }
});

test("native SQLite descriptor audit rejects substituted open even when every pathname check passes", linux, (t) => {
  const file = fixture(t); const attacker = fixture(t); const held = hold(t, file);
  const before = descriptorSnapshot();
  // Model the VFS canonicalization/open interval: the native open landed on a
  // different inode, but the namespace was restored before the postflight.
  const wrong = new DatabaseSync(attacker, { readOnly: true });
  try {
    assertFileIdentity(held.target, held);
    assert.throws(() => bindSqliteDescriptor(held.target, held, before), /identity changed/);
  } finally { wrong.close(); }
  const next = descriptorSnapshot();
  const db = new DatabaseSync(`/proc/self/fd/${held.fd}`, { readOnly: true });
  try {
    const fd = bindSqliteDescriptor(held.target, held, next);
    assert.notEqual(fd, held.fd);
    assertSqliteDescriptor(held.target, fd);
    assert.deepEqual(db.prepare("SELECT title FROM notes").all().map((r) => r.title), ["original"]);
  } finally { db.close(); }
});

test("identity validation does not open/close the main inode or release a retained SQLite shared lock", linux, async (t) => {
  const file = fixture(t); const held = hold(t, file);
  const before = descriptorSnapshot();
  const db = new DatabaseSync(`/proc/self/fd/${held.fd}`, { readOnly: true });
  const fd = bindSqliteDescriptor(held.target, held, before);
  db.exec("BEGIN"); db.prepare("SELECT * FROM notes").all();
  const baseline = descriptorSnapshot();
  for (let i = 0; i < 100; i++) { assertFileIdentity(held.target, held); assertSqliteDescriptor(held.target, fd); }
  assert.deepEqual(descriptorSnapshot(), baseline);
  const writer = spawn(process.execPath, ["-e", `
    const db = new (require('node:sqlite').DatabaseSync)(process.argv[1], {timeout:100});
    process.on('message', () => {
      const start=Date.now();
      try { db.exec('BEGIN EXCLUSIVE; ROLLBACK'); process.send({locked:false,ms:Date.now()-start}); }
      catch { process.send({locked:true,ms:Date.now()-start}); }
    }); process.send('ready');
  `, file], { stdio: ["ignore", "ignore", "ignore", "ipc"] });
  t.after(() => { writer.kill("SIGKILL"); });
  const message = () => new Promise((resolve, reject) => { writer.once("message", resolve); writer.once("error", reject); });
  try {
    await message();
    for (let i = 0; i < 3; i++) {
      const result = message(); writer.send("probe"); const busy = await result;
      assert.equal(busy.locked, true); assert.ok(busy.ms >= 80 && busy.ms < 1500);
      assertFileIdentity(held.target, held);
    }
    db.exec("ROLLBACK");
    const result = message(); writer.send("probe"); assert.equal((await result).locked, false);
  } finally {
    db.close();
    const exited = new Promise((resolve) => writer.once("exit", resolve)); writer.kill("SIGKILL"); await exited;
  }
});

test("WAL headers and symlink sidecars reject without descriptor leaks; fixture size is bounded", linux, (t) => {
  const file = fixture(t); const baseline = descriptorSnapshot();
  for (const suffix of ["-wal", "-shm", "-journal"]) {
    fs.symlinkSync(`${FIXTURE_DIRECTORY}/missing-sidecar`, file + suffix);
    for (let i = 0; i < 20; i++) assert.throws(() => holdFileIdentity(file), /sidecars/);
    fs.unlinkSync(file + suffix);
  }
  const writer = new DatabaseSync(file); writer.exec("PRAGMA journal_mode=WAL; INSERT INTO notes VALUES(2,'wal');");
  for (let i = 0; i < 20; i++) assert.throws(() => holdFileIdentity(file), /rollback-mode/);
  writer.close();
  assert.throws(() => holdFileIdentity(file), /rollback-mode/);
  assert.deepEqual(descriptorSnapshot(), baseline);
  const large = fixture(t); fs.truncateSync(large, MAX_FILE_BYTES + 1);
  assert.throws(() => holdFileIdentity(large), /Unavailable/);
});

test("prepared WAL main rejects throughout concurrent sidecar replacement, including links outside the allowlist", linux, async (t) => {
  const source = fixture(t); const file = fixture(t);
  const writer = new DatabaseSync(source);
  writer.exec("PRAGMA journal_mode=WAL; INSERT INTO notes VALUES(2,'uncheckpointed');");
  for (const suffix of ["", "-wal", "-shm"]) fs.copyFileSync(source + suffix, file + suffix);
  writer.close();
  const baseline = descriptorSnapshot();
  const child = spawn(process.execPath, ["-e", `
    const fs=require('node:fs'); const file=process.argv[1]; let rounds=0; let stop=false;
    const bytes=fs.readFileSync(file+'-wal');
    function race(){
      for(const suffix of ['-wal','-shm','-journal']){
        fs.rmSync(file+suffix,{force:true}); fs.symlinkSync('/workspace/agent-tools/database/gate-c-wal-toctou/outside-sidecar',file+suffix);
        fs.rmSync(file+suffix,{force:true}); fs.writeFileSync(file+suffix,bytes);
      }
      if(++rounds===1)process.send('ready');
      if(stop){process.send({rounds});process.exit(0);}else setImmediate(race);
    }
    process.on('message',()=>{stop=true;});race();
  `, file], { stdio: ["ignore", "ignore", "ignore", "ipc"] });
  t.after(() => { if (child.exitCode === null) child.kill("SIGKILL"); });
  const message = () => new Promise((resolve, reject) => { child.once("message", resolve); child.once("error", reject); });
  await message();
  for (let i = 0; i < 100; i++) assert.throws(() => holdFileIdentity(file), /rollback-mode/);
  const result = message(); const exited = new Promise((resolve) => child.once("exit", resolve)); child.send("stop");
  const { rounds } = await result; await exited; assert.ok(rounds > 1);
  assert.deepEqual(descriptorSnapshot(), baseline);
  assert.throws(() => holdFileIdentity("/workspace/agent-tools/database/gate-c-wal-toctou/outside.sqlite"), /Unavailable/);
  t.diagnostic(JSON.stringify({ walRejects: 100, concurrentSidecarReplacementRounds: rounds }));
});

test("actual worker rejects a substituted native open before any schema/data statement", linux, async (t) => {
  const file = fixture(t); const attacker = fixture(t); const held = hold(t, file);
  const worker = require.resolve("./sqliteFixtureWorker.cjs");
  const child = spawn(process.execPath, ["-e", `
    const sqlite=require('node:sqlite'); const Native=sqlite.DatabaseSync;
    sqlite.DatabaseSync=class extends Native {
      constructor(file,options){
        if(file!=='/proc/self/fd/4')throw new Error('Expected inherited fd alias');
        super(process.argv[1],options);
      }
      prepare(...args){process.send({unexpectedStatement:true});return super.prepare(...args);}
      exec(...args){process.send({unexpectedStatement:true});return super.exec(...args);}
    };
    require(process.argv[2]);
  `, attacker, worker], { env: { ELECTRON_RUN_AS_NODE: "1", NODE_NO_WARNINGS: "1" }, stdio: ["ignore", "ignore", "ignore", "ipc", held.fd] });
  t.after(() => { if (child.exitCode === null) child.kill("SIGKILL"); });
  const message = () => new Promise((resolve, reject) => { child.once("message", resolve); child.once("error", reject); });
  assert.deepEqual(await message(), { ready: true });
  const response = message(); child.send({ id: "gate-c-native-substitution", operation: "schema", request: { target: held.target } });
  const result = await response;
  assert.equal(result.fatal, true); assert.equal(result.result, undefined); assert.equal(result.unexpectedStatement, undefined);
  assertFileIdentity(held.target, held); // pathname-only pre/post checks both pass
  const exited = new Promise((resolve) => child.once("exit", resolve)); child.kill("SIGKILL"); await exited;
});
