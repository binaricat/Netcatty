"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { createHash, randomUUID } = require("node:crypto");
const { MAX_FILE_BYTES, assertFileIdentity, holdFileIdentity, closeFileIdentity } = require("./sqliteFileIdentity.cjs");
const reject = () => { throw new Error("Stable committed WAL fixture required"); };
const magic = "53514c69746520666f726d6174203300";
// Deliberately narrow WAL reader: no recovery, tail salvage, reset-tail skipping
// or writer coordination. Format: https://sqlite.org/fileformat2.html#walformat
function committedWalImage(main, wal) {
  if (main.length < 100 || main.length > MAX_FILE_BYTES || wal.length < 32 || wal.length > MAX_FILE_BYTES
    || main.subarray(0, 16).toString("hex") !== magic || main[18] !== 2 || main[19] !== 2) reject();
  const pageSize = main.readUInt16BE(16) === 1 ? 65536 : main.readUInt16BE(16);
  const marker = wal.readUInt32BE(0);
  if (![0x377f0682, 0x377f0683].includes(marker) || wal.readUInt32BE(4) !== 3007000
    || pageSize < 512 || pageSize > 65536 || (pageSize & (pageSize - 1)) !== 0
    || wal.readUInt32BE(8) !== pageSize || main.length % pageSize
    || (wal.length - 32) % (pageSize + 24) || wal.length === 32) reject();
  let a = 0; let b = 0;
  const word = marker === 0x377f0682 ? (offset) => wal.readUInt32LE(offset) : (offset) => wal.readUInt32BE(offset);
  const checksum = (start, end) => {
    for (let offset = start; offset < end; offset += 8) {
      a = (a + word(offset) + b) >>> 0; b = (b + word(offset + 4) + a) >>> 0;
    }
  };
  checksum(0, 24);
  if (a !== wal.readUInt32BE(24) || b !== wal.readUInt32BE(28)) reject();
  const pages = new Map(); let committedSize = 0; let basePages = main.length / pageSize;
  for (let offset = 32; offset < wal.length; offset += pageSize + 24) {
    const page = wal.readUInt32BE(offset); const size = wal.readUInt32BE(offset + 4);
    if (!page || page * pageSize > MAX_FILE_BYTES || size * pageSize > MAX_FILE_BYTES
      || !wal.subarray(offset + 8, offset + 16).equals(wal.subarray(16, 24))) reject();
    checksum(offset, offset + 8); checksum(offset + 24, offset + 24 + pageSize);
    if (a !== wal.readUInt32BE(offset + 16) || b !== wal.readUInt32BE(offset + 20)) reject();
    pages.set(page, offset + 24);
    committedSize = size; // Final frame MUST commit; no uncommitted tail salvage.
    if (size) {
      basePages = Math.min(basePages, size);
      for (const p of pages.keys()) if (p > size) pages.delete(p);
    }
  }
  if (!committedSize) reject();
  const image = Buffer.alloc(committedSize * pageSize);
  main.copy(image, 0, 0, Math.min(basePages * pageSize, image.length));
  for (let page = 1; page <= committedSize; page++) {
    const offset = pages.get(page);
    if (offset !== undefined) wal.copy(image, (page - 1) * pageSize, offset, offset + pageSize);
    else if (page > basePages) reject();
  }
  if (image.subarray(0, 16).toString("hex") !== magic || image.readUInt16BE(16) !== main.readUInt16BE(16)
    || image[18] !== 2 || image[19] !== 2 || image.readUInt32BE(28) !== committedSize
    || image.readUInt32BE(24) !== image.readUInt32BE(92)) reject();
  image[18] = 1; image[19] = 1;
  return image;
}
function readVerified(fd, target) {
  const bytes = Buffer.alloc(Number(target.size));
  for (let offset = 0; offset < bytes.length;) {
    const count = fs.readSync(fd, bytes, offset, bytes.length - offset, offset);
    if (!count) reject(); offset += count;
  }
  if (createHash("sha256").update(bytes).digest("hex") !== target.sha256) reject();
  return bytes;
}
function createWalSnapshot(source) {
  assertFileIdentity(source.target, source);
  const main = readVerified(source.fd, source.target);
  const wal = readVerified(source.sidecars.wal.fd, source.target.sidecars.wal);
  const image = committedWalImage(main, wal);
  assertFileIdentity(source.target, source);
  // An owned derived fixture, never a plugin-controlled output or user path.
  const file = path.join(path.dirname(source.target.path), `gate-e-snapshot-${randomUUID()}.sqlite`);
  const directoryFd = source.directories?.at(-1)?.fd;
  if (directoryFd === undefined) reject();
  const anchoredPath = `/proc/self/fd/${directoryFd}/${path.basename(file)}`;
  let fd; let held; let created = false;
  try {
    fd = fs.openSync(anchoredPath, fs.constants.O_CREAT | fs.constants.O_EXCL | fs.constants.O_WRONLY | fs.constants.O_NOFOLLOW, 0o600);
    created = true; fs.writeFileSync(fd, image); fs.closeSync(fd); fd = undefined;
    held = holdFileIdentity(file);
    if (held.target.sha256 !== createHash("sha256").update(image).digest("hex")) reject();
    assertFileIdentity(source.target, source);
    return held;
  } catch (error) {
    if (fd !== undefined) fs.closeSync(fd);
    closeFileIdentity(held);
    if (created) { try { fs.unlinkSync(anchoredPath); } catch (cleanupError) { if (cleanupError.code !== "ENOENT") throw cleanupError; } }
    throw error;
  }
}
function removeWalSnapshot(snapshot) {
  if (!snapshot) return;
  // Retain the directory fd until unlink: never resolve mutable ancestors and
  // never follow a substituted final symlink or recursively remove paths.
  let removed = true;
  try { fs.unlinkSync(snapshot.anchoredPath); }
  catch (error) { removed = error.code === "ENOENT"; }
  finally { closeFileIdentity(snapshot); }
  return removed; // A hostile directory/permission replacement must not crash the host.
}
module.exports = { committedWalImage, createWalSnapshot, removeWalSnapshot };
