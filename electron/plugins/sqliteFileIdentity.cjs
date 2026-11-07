"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { createHash } = require("node:crypto");
// Deliberately fixed evidence-only gate, never a plugin or environment parameter.
const FIXTURE_DIRECTORY = "/workspace/agent-tools/database/m2-chooser/fixtures";
const MULTITABLE_FIXTURE_DIRECTORY = "/workspace/agent-tools/database/m3b-multitable/fixtures";
const MAX_FILE_BYTES = 32 * 1024 * 1024;
const keys = ["dev", "ino", "size", "mtime", "ctime"];
function identity(stat) {
  if (!stat.isFile() || stat.nlink !== 1n || stat.size < 100n || stat.size > BigInt(MAX_FILE_BYTES)) throw new Error("Unavailable SQLite fixture target");
  return { dev: String(stat.dev), ino: String(stat.ino), size: String(stat.size), mtime: String(stat.mtimeNs), ctime: String(stat.ctimeNs) };
}
function assertStat(target, stat) {
  const current = identity(stat);
  if (keys.some((key) => current[key] !== target[key])) throw new Error("SQLite fixture identity changed");
}
function fingerprint(fd, size) {
  const hash = createHash("sha256"); const buffer = Buffer.alloc(64 * 1024);
  for (let offset = 0; offset < size;) {
    const length = Math.min(buffer.length, size - offset);
    const count = fs.readSync(fd, buffer, 0, length, offset);
    if (!count) throw new Error("SQLite fixture identity changed");
    hash.update(buffer.subarray(0, count)); offset += count;
  }
  return hash.digest("hex");
}
function validatePath(file) {
  if (process.platform !== "linux" || typeof file !== "string" || path.normalize(file) !== file
    || ![FIXTURE_DIRECTORY, MULTITABLE_FIXTURE_DIRECTORY].includes(path.dirname(file)) || !/\.(sqlite|db)$/.test(file)) {
    throw new Error("Unavailable SQLite fixture target");
  }
}
function assertRollback(fd, file) {
  const header = Buffer.alloc(20);
  if (fs.readSync(fd, header, 0, header.length, 0) !== 20 || header.subarray(0, 16).toString("hex") !== "53514c69746520666f726d6174203300"
    || header[18] !== 1 || header[19] !== 1) throw new Error("Only rollback-mode SQLite fixtures are available");
  for (const suffix of ["-wal", "-shm", "-journal"]) {
    try { fs.lstatSync(file + suffix); }
    catch (error) { if (error.code === "ENOENT") continue; throw error; }
    throw new Error("SQLite sidecars are unavailable in this slice");
  }
}
// Own descriptors separately from serializable/saved identity. In particular,
// never open/close the main inode merely to revalidate: POSIX locks are per pid.
function holdFileIdentity(file) {
  validatePath(file);
  const directories = []; let fd;
  try {
    let current = "";
    for (const component of ["", ...path.dirname(file).split("/").filter(Boolean)]) {
      current = component ? `${current}/${component}` : "/";
      if (current.startsWith("//")) current = current.slice(1);
      const parent = directories.at(-1);
      const dirFd = fs.openSync(parent ? `/proc/self/fd/${parent.fd}/${component}` : "/",
        fs.constants.O_RDONLY | fs.constants.O_DIRECTORY | fs.constants.O_NOFOLLOW);
      const stat = fs.fstatSync(dirFd, { bigint: true });
      directories.push({ fd: dirFd, path: current, dev: stat.dev, ino: stat.ino });
    }
    const anchoredPath = `/proc/self/fd/${directories.at(-1).fd}/${path.basename(file)}`;
    fd = fs.openSync(anchoredPath, fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW | fs.constants.O_NONBLOCK);
    const held = { fd, directories, anchoredPath, target: { path: file, ...identity(fs.fstatSync(fd, { bigint: true })) } };
    held.target.sha256 = fingerprint(fd, Number(held.target.size));
    assertFileIdentity(held.target, held);
    return held;
  } catch (error) { closeFileIdentity({ fd, directories }); throw error; }
}
function closeFileIdentity(held) {
  if (!held) return;
  if (held.fd !== undefined) { fs.closeSync(held.fd); held.fd = undefined; }
  for (const directory of held.directories ?? []) fs.closeSync(directory.fd);
  held.directories = [];
}
function assertFileIdentity(target, held) {
  validatePath(target.path);
  if (!held || held.fd === undefined) throw new Error("Held SQLite descriptor required");
  for (const directory of held.directories ?? []) {
    const current = fs.lstatSync(directory.path, { bigint: true });
    if (!current.isDirectory() || current.dev !== directory.dev || current.ino !== directory.ino) throw new Error("SQLite fixture directory changed");
  }
  // The worker inherits only the main descriptor. realpath/lstat do not open
  // another regular-file fd and catch noncanonical or moved ancestors there.
  if (fs.realpathSync(target.path) !== target.path) throw new Error("SQLite fixture identity changed");
  assertStat(target, fs.lstatSync(target.path, { bigint: true }));
  assertStat(target, fs.fstatSync(held.fd, { bigint: true }));
  assertRollback(held.fd, held.anchoredPath ?? target.path);
  if (target.sha256 && fingerprint(held.fd, Number(target.size)) !== target.sha256) throw new Error("SQLite fixture content changed");
  assertStat(target, fs.fstatSync(held.fd, { bigint: true }));
}
function descriptorSnapshot() {
  return new Set(fs.readdirSync("/proc/self/fd").map(Number).filter((fd) => {
    try { fs.fstatSync(fd); return true; }
    catch (error) { if (error.code === "EBADF") return false; throw error; }
  }));
}
function bindSqliteDescriptor(target, held, before) {
  // SQLite's unix VFS canonicalizes /proc/self/fd/N. Audit the native reopen,
  // not just its reported filename. This worker runs one DatabaseSync only.
  const opened = [];
  for (const fd of descriptorSnapshot()) {
    if (before.has(fd)) continue;
    let stat;
    try { stat = fs.fstatSync(fd, { bigint: true }); }
    catch (error) { if (error.code === "EBADF") continue; throw error; } // readdir fd
    if (stat.isFile()) { assertStat(target, stat); opened.push(fd); }
  }
  if (opened.length !== 1) throw new Error("SQLite native descriptor binding unavailable");
  assertFileIdentity(target, held);
  return opened[0];
}
function assertSqliteDescriptor(target, fd) { assertStat(target, fs.fstatSync(fd, { bigint: true })); }
module.exports = { FIXTURE_DIRECTORY, MULTITABLE_FIXTURE_DIRECTORY, MAX_FILE_BYTES,
  holdFileIdentity, closeFileIdentity, assertFileIdentity, descriptorSnapshot, bindSqliteDescriptor, assertSqliteDescriptor };
