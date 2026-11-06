"use strict";
const fs = require("node:fs");
const path = require("node:path");
// Deliberately fixed evidence-only gate, never a plugin or environment parameter.
const FIXTURE_DIRECTORY = "/workspace/agent-tools/database/m2-chooser/fixtures";
const MULTITABLE_FIXTURE_DIRECTORY = "/workspace/agent-tools/database/m3b-multitable/fixtures";
function fileIdentity(file) {
  if (process.platform !== "linux" || typeof file !== "string"
    || ![FIXTURE_DIRECTORY, MULTITABLE_FIXTURE_DIRECTORY].includes(path.dirname(file)) || !/\.(sqlite|db)$/.test(file)
    || fs.realpathSync(path.dirname(file)) !== path.dirname(file)
    || fs.realpathSync(file) !== file) throw new Error("Unavailable SQLite fixture target");
  const stat = fs.lstatSync(file, { bigint: true });
  if (!stat.isFile() || stat.nlink !== 1n) throw new Error("Unavailable SQLite fixture target");
  const fd = fs.openSync(file, fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW | fs.constants.O_NONBLOCK);
  try {
    const opened = fs.fstatSync(fd, { bigint: true });
    if (opened.dev !== stat.dev || opened.ino !== stat.ino || opened.ctimeNs !== stat.ctimeNs) throw new Error("SQLite fixture identity changed");
    const header = Buffer.alloc(20);
    if (fs.readSync(fd, header, 0, header.length, 0) !== 20 || header.subarray(0, 16).toString("hex") !== "53514c69746520666f726d6174203300"
      || header[18] !== 1 || header[19] !== 1) throw new Error("Only rollback-mode SQLite fixtures are available");
  } finally { fs.closeSync(fd); }
  for (const suffix of ["-wal", "-shm", "-journal"]) {
    try { fs.lstatSync(file + suffix); }
    catch (error) { if (error.code === "ENOENT") continue; throw error; }
    throw new Error("SQLite sidecars are unavailable in this slice");
  }
  return { path: file, dev: String(stat.dev), ino: String(stat.ino), size: String(stat.size), mtime: String(stat.mtimeNs), ctime: String(stat.ctimeNs) };
}
function assertFileIdentity(target) {
  const current = fileIdentity(target.path);
  if (Object.keys(current).some((key) => current[key] !== target[key])) throw new Error("SQLite fixture identity changed");
}
module.exports = { FIXTURE_DIRECTORY, MULTITABLE_FIXTURE_DIRECTORY, fileIdentity, assertFileIdentity };
