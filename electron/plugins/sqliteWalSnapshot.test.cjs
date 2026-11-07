"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { randomUUID, createHash } = require("node:crypto");
const { DatabaseSync } = require("node:sqlite");
const { spawn } = require("node:child_process");
const { FIXTURE_DIRECTORY, MAX_FILE_BYTES, holdFileIdentity, closeFileIdentity, assertFileIdentity, descriptorSnapshot } = require("./sqliteFileIdentity.cjs");
const { committedWalImage, createWalSnapshot, removeWalSnapshot } = require("./sqliteWalSnapshot.cjs");
const linux = { skip: process.platform !== "linux" };
function fixture(t, pageSize = 4096) {
  fs.mkdirSync(FIXTURE_DIRECTORY, { recursive: true });
  const file = `${FIXTURE_DIRECTORY}/gate-e-test-${randomUUID()}.sqlite`;
  const source = file + ".source";
  const db = new DatabaseSync(source);
  db.exec(`PRAGMA page_size=${pageSize}; CREATE TABLE notes(id INTEGER PRIMARY KEY,title TEXT); INSERT INTO notes VALUES(1,'main'); PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; INSERT INTO notes VALUES(2,'committed WAL'); UPDATE notes SET title='latest WAL' WHERE id=1;`);
  for (const suffix of ["", "-wal", "-shm"]) fs.copyFileSync(source + suffix, file + suffix);
  db.close(); fs.rmSync(source);
  t.after(() => { for (const suffix of ["", "-wal", "-shm", "-journal", ".old", "-wal.old", "-shm.old"]) fs.rmSync(file + suffix, { force: true }); });
  return file;
}
function hold(t, file) { const held = holdFileIdentity(file, { allowWal: true }); t.after(() => closeFileIdentity(held)); return held; }
const sha = (file) => createHash("sha256").update(fs.readFileSync(file)).digest("hex");

test("committed WAL snapshots read latest rows across page sizes without source SHM changes", linux, (t) => {
  for (const size of [512, 4096, 65536]) {
    const file = fixture(t, size); const before = ["", "-wal", "-shm"].map((s) => sha(file + s));
    const held = hold(t, file); const snapshot = createWalSnapshot(held);
    try {
      const db = new DatabaseSync(`/proc/self/fd/${snapshot.fd}`, { readOnly: true });
      try { assert.deepEqual(db.prepare("SELECT title FROM notes ORDER BY id").all().map((r) => r.title), ["latest WAL", "committed WAL"]); }
      finally { db.close(); }
      assertFileIdentity(held.target, held);
      assert.deepEqual(["", "-wal", "-shm"].map((s) => sha(file + s)), before);
      assert.ok(!fs.existsSync(snapshot.target.path + "-shm"));
    } finally { removeWalSnapshot(snapshot); }
  }
});

test("WAL parser rejects damaged checksums, salts, format, partial frames and uncommitted tail", linux, (t) => {
  const file = fixture(t); const main = fs.readFileSync(file); const wal = fs.readFileSync(file + "-wal");
  for (const offset of [0, 4, 8, 16, 24, 32, 36, 40, 48, 56, wal.length - 1]) {
    const corrupt = Buffer.from(wal); corrupt[offset] ^= 1;
    assert.throws(() => committedWalImage(main, corrupt), /Stable committed/);
  }
  for (const length of [0, 31, 32, 33, wal.length - 1]) assert.throws(() => committedWalImage(main, wal.subarray(0, length)));
  assert.throws(() => committedWalImage(main, Buffer.alloc(MAX_FILE_BYTES + 1)));
  const invalidMain = Buffer.from(main); invalidMain[18] = 1; assert.throws(() => committedWalImage(invalidMain, wal));
  // Recompute valid checksums after structural changes, testing beyond bitrot.
  const resign = (bytes) => {
    let a = 0; let b = 0;
    const sum = (start, end) => { for (let i = start; i < end; i += 8) { a = (a + bytes.readUInt32LE(i) + b) >>> 0; b = (b + bytes.readUInt32LE(i + 4) + a) >>> 0; } };
    sum(0, 24); bytes.writeUInt32BE(a, 24); bytes.writeUInt32BE(b, 28);
    for (let i = 32; i < bytes.length; i += 4120) { sum(i, i + 8); sum(i + 24, i + 4120); bytes.writeUInt32BE(a, i + 16); bytes.writeUInt32BE(b, i + 20); }
    return bytes;
  };
  for (const [offset, value] of [[wal.length - 4120 + 4, 0], [32, 0], [32, 1000000], [36, 1000000]]) {
    const bytes = Buffer.from(wal); bytes.writeUInt32BE(value, offset); resign(bytes);
    assert.throws(() => committedWalImage(main, bytes), /Stable committed/);
  }
});

test("both sidecars reject symlinks, external links, hardlinks, rename, delete/recreate, ABA and rewrite", linux, (t) => {
  const baseline = descriptorSnapshot();
  for (const suffix of ["-wal", "-shm"]) for (const attack of ["symlink", "dangling", "external", "hardlink", "rename", "recreate", "aba", "rewrite"]) {
    const file = fixture(t); const other = fixture(t); const held = hold(t, file);
    const original = fs.readFileSync(file + suffix);
    if (attack === "rewrite") { const changed = Buffer.from(original); changed[changed.length - 1] ^= 1; fs.writeFileSync(file + suffix, changed); }
    else {
      fs.renameSync(file + suffix, file + suffix + ".old");
      if (attack === "symlink") fs.symlinkSync(other + suffix, file + suffix);
      if (attack === "dangling") fs.symlinkSync(other + ".missing", file + suffix);
      if (attack === "external") fs.symlinkSync("/etc/passwd", file + suffix);
      if (attack === "hardlink") fs.linkSync(other + suffix, file + suffix);
      if (["rename", "recreate", "aba"].includes(attack)) fs.writeFileSync(file + suffix, original);
      if (attack === "aba") { fs.unlinkSync(file + suffix); fs.renameSync(file + suffix + ".old", file + suffix); }
    }
    assert.throws(() => assertFileIdentity(held.target, held), undefined, `${suffix} ${attack}`);
    assert.throws(() => createWalSnapshot(held));
    if (["symlink", "dangling", "external", "hardlink"].includes(attack)) assert.throws(() => holdFileIdentity(file, { allowWal: true }));
    closeFileIdentity(held);
  }
  assert.deepEqual(descriptorSnapshot(), baseline);
});

test("optional SHM absence is bound; journal and WAL absence reject; source main races remain rejected", linux, (t) => {
  const file = fixture(t); fs.unlinkSync(file + "-shm"); const held = hold(t, file);
  const snapshot = createWalSnapshot(held); removeWalSnapshot(snapshot);
  fs.writeFileSync(file + "-shm", Buffer.alloc(32)); assert.throws(() => assertFileIdentity(held.target, held));
  fs.unlinkSync(file + "-shm"); fs.symlinkSync("/not-present", file + "-journal");
  assert.throws(() => holdFileIdentity(file, { allowWal: true })); fs.unlinkSync(file + "-journal");
  fs.unlinkSync(file + "-wal"); assert.throws(() => holdFileIdentity(file, { allowWal: true }));
  const bytes = fs.readFileSync(file); bytes[100] ^= 1; fs.writeFileSync(file, bytes);
  assert.throws(() => assertFileIdentity(held.target, held));
});

test("held WAL identities fail closed during separate-process hostile sidecar replacement", linux, async (t) => {
  const file = fixture(t); const held = hold(t, file);
  const child = spawn(process.execPath, ["-e", `
    const fs=require('node:fs');const file=process.argv[1];let rounds=0;
    const wal=fs.readFileSync(file+'-wal');
    function race(){fs.rmSync(file+'-wal',{force:true});fs.symlinkSync('/etc/passwd',file+'-wal');
      fs.rmSync(file+'-wal',{force:true});fs.writeFileSync(file+'-wal',wal);
      if(++rounds===1)process.send('ready');setImmediate(race);}
    race();
  `, file], { env: { ELECTRON_RUN_AS_NODE: "1" }, stdio: ["ignore", "ignore", "ignore", "ipc"] });
  t.after(() => child.kill("SIGKILL"));
  await new Promise((resolve, reject) => { child.once("message", resolve); child.once("error", reject); });
  for (let i = 0; i < 100; i++) assert.throws(() => createWalSnapshot(held));
  const exited = new Promise((resolve) => child.once("exit", resolve)); child.kill("SIGKILL"); await exited;
});

test("actual WAL worker audits the snapshot inode before schema, including native-open ABA", linux, async (t) => {
  const file = fixture(t); const held = hold(t, file); const snapshot = createWalSnapshot(held);
  t.after(() => removeWalSnapshot(snapshot));
  const attackerSource = hold(t, fixture(t)); const attacker = createWalSnapshot(attackerSource);
  t.after(() => removeWalSnapshot(attacker));
  const child = spawn(process.execPath, ["-e", `
    const sqlite=require('node:sqlite');const Native=sqlite.DatabaseSync;
    sqlite.DatabaseSync=class extends Native {
      constructor(file,options){if(file!=='/proc/self/fd/5')throw new Error('Expected snapshot fd');super(process.argv[1],options);}
      prepare(...args){process.send({unexpectedStatement:true});return super.prepare(...args);}
      exec(...args){process.send({unexpectedStatement:true});return super.exec(...args);}
    };require(process.argv[2]);
  `, attacker.target.path, require.resolve("./sqliteFixtureWorker.cjs")], {
    env: { ELECTRON_RUN_AS_NODE: "1", NODE_NO_WARNINGS: "1" },
    stdio: ["ignore", "ignore", "ignore", "ipc", held.fd, snapshot.fd, held.sidecars.wal.fd, held.sidecars.shm.fd],
  });
  t.after(() => child.kill("SIGKILL"));
  const next = () => new Promise((resolve, reject) => { child.once("message", resolve); child.once("error", reject); });
  assert.deepEqual(await next(), { ready: true }); const response = next();
  child.send({ id: "wal-aba", operation: "schema", request: { target: held.target, snapshotTarget: snapshot.target } });
  const result = await response; assert.equal(result.fatal, true); assert.equal(result.result, undefined); assert.equal(result.unexpectedStatement, undefined);
  assertFileIdentity(held.target, held); assertFileIdentity(snapshot.target, snapshot);
  const exited = new Promise((resolve) => child.once("exit", resolve)); child.kill("SIGKILL"); await exited;
});

test("derived fixture creation and cleanup use held directory aliases, including failed admission", linux, (t) => {
  const file = fixture(t); const held = hold(t, file);
  const originalOpen = fs.openSync; const originalUnlink = fs.unlinkSync;
  const created = []; const removed = [];
  let failAdmission = false;
  fs.openSync = (name, flags, ...args) => {
    if (typeof name === "string" && name.includes("gate-e-snapshot-")) {
      assert.match(name, /^\/proc\/self\/fd\/\d+\/gate-e-snapshot-/);
      if (flags & fs.constants.O_CREAT) { created.push(name); assert.ok(flags & fs.constants.O_EXCL); }
      else if (failAdmission) throw new Error("Synthetic ancestor replacement after creation");
    }
    return originalOpen(name, flags, ...args);
  };
  fs.unlinkSync = (name) => {
    if (name.includes("gate-e-snapshot-")) { assert.match(name, /^\/proc\/self\/fd\/\d+\/gate-e-snapshot-/); removed.push(name); }
    return originalUnlink(name);
  };
  try {
    const snapshot = createWalSnapshot(held); const file = snapshot.target.path;
    removeWalSnapshot(snapshot); assert.equal(fs.existsSync(file), false);
    failAdmission = true; assert.throws(() => createWalSnapshot(held), /Synthetic ancestor/);
    assert.equal(created.length, 2); assert.equal(removed.length, 2);
    assert.ok(created.every((name) => !fs.existsSync(name)));
  } finally { fs.openSync = originalOpen; fs.unlinkSync = originalUnlink; }
});

test("hostile derived output replacement cannot crash cleanup or retain descriptors", linux, (t) => {
  const held = hold(t, fixture(t)); const before = descriptorSnapshot();
  const snapshot = createWalSnapshot(held); const file = snapshot.target.path;
  fs.unlinkSync(snapshot.anchoredPath); fs.mkdirSync(snapshot.anchoredPath);
  try { assert.equal(removeWalSnapshot(snapshot), false); assert.deepEqual(descriptorSnapshot(), before); }
  finally { fs.rmdirSync(file); }
});

test("admission ages captured timestamps before immediate same-inode main/WAL/SHM rename-restore ABA", linux, (t) => {
  // No delay in the attack: this reproduced E's same-tick ctime false negative.
  // The product admission fence, not test timing, separates capture from attack.
  for (const suffix of ["", "-wal", "-shm"]) for (let attempt = 0; attempt < 12; attempt++) {
    const file = fixture(t); const held = hold(t, file);
    const expected = suffix ? held.target.sidecars[suffix.slice(1)] : held.target;
    assert.ok(BigInt(Date.now()) * 1000000n - BigInt(expected.ctime) >= 49000000n);
    const before = fs.readFileSync(file + suffix); const renamed = file + suffix + ".old";
    fs.renameSync(file + suffix, renamed);
    fs.writeFileSync(file + suffix, before);
    fs.unlinkSync(file + suffix); fs.renameSync(renamed, file + suffix);
    assert.equal(String(fs.statSync(file + suffix, { bigint: true }).ino), expected.ino);
    assert.deepEqual(fs.readFileSync(file + suffix), before);
    assert.throws(() => assertFileIdentity(held.target, held));
    assert.throws(() => createWalSnapshot(held));
    closeFileIdentity(held);
  }
  t.diagnostic(JSON.stringify({ immediateRestoredNameAttempts: 36, allRejected: true }));
});

test("admission rejects unsupported future capture clocks and closes every held fd", linux, (t) => {
  const file = fixture(t); const baseline = descriptorSnapshot();
  const now = Date.now;
  try {
    Date.now = () => now() - 1000;
    assert.throws(() => holdFileIdentity(file, { allowWal: true }), /timestamp/);
  } finally { Date.now = now; }
  assert.deepEqual(descriptorSnapshot(), baseline);
});
