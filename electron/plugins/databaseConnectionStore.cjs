"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { createDefinitionValidator } = require("./contractValidator.cjs");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");
const fail = () => new PluginRpcError(RPC_ERRORS.failedPrecondition, "Saved connection storage is unavailable");

// Host-owned metadata only. Credentials live separately in PluginSecretStore.
class DatabaseConnectionStore {
  constructor(file) { this.file = file; this.validMeta = createDefinitionValidator("DatabaseSavedConnection"); }
  read() {
    try {
      if (!fs.existsSync(this.file)) return [];
      if (fs.statSync(this.file).size > 2 * 1024 * 1024) throw fail();
      const data = JSON.parse(fs.readFileSync(this.file, "utf8"));
      if (data.version !== 1 || !Array.isArray(data.connections) || data.connections.length > 1000) throw fail();
      for (const entry of data.connections) {
        if (typeof entry.owner !== "string" || !this.validMeta(entry.meta)
          || Object.keys(entry).some((key) => !["owner", "meta", "target"].includes(key))
          || (entry.meta.targetKind === "file") !== Boolean(entry.target)) throw fail();
        if (entry.target) {
          const { sidecars, ...main } = entry.target;
          if (!["ctime,dev,ino,mtime,path,size", "ctime,dev,ino,mtime,path,sha256,size"].includes(Object.keys(main).sort().join())
            || Object.values(main).some((value) => typeof value !== "string" || value.length > 4096)
            || (main.sha256 !== undefined && !/^[a-f0-9]{64}$/.test(main.sha256))) throw fail();
          if (sidecars !== undefined) {
            if (!sidecars || Object.keys(sidecars).sort().join() !== "shm,wal" || !main.sha256) throw fail();
            for (const name of ["wal", "shm"]) {
              const item = sidecars[name];
              if (name === "shm" && item === null) continue;
              if (!item || Object.keys(item).sort().join() !== "ctime,dev,ino,mtime,sha256,size"
                || Object.values(item).some((value) => typeof value !== "string" || value.length > 128)
                || !/^[a-f0-9]{64}$/.test(item.sha256)) throw fail();
            }
          }
        }
      }
      if (new Set(data.connections.map((e) => e.meta.id)).size !== data.connections.length) throw fail();
      return data.connections;
    } catch { throw fail(); }
  }
  list(owner) { return this.read().filter((entry) => entry.owner === owner).map((entry) => entry.meta); }
  get(owner, id) {
    const entry = this.read().find((entry) => entry.owner === owner && entry.meta.id === id);
    if (!entry) throw new PluginRpcError(RPC_ERRORS.notFound, "Saved connection was not found");
    return entry;
  }
  add(entry) {
    const entries = this.read();
    if (entries.length >= 1000 || entries.filter((e) => e.owner === entry.owner).length >= 100) {
      throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Saved connection limit reached");
    }
    this.write([...entries, entry]);
  }
  delete(owner, id) { this.write(this.read().filter((entry) => entry.owner !== owner || entry.meta.id !== id)); }
  write(connections) {
    const serialized = JSON.stringify({ version: 1, connections });
    if (Buffer.byteLength(serialized) > 2 * 1024 * 1024) throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Saved connection storage limit reached");
    const temporary = `${this.file}.tmp`; let fd; let created = false; let committed = false;
    try {
      fs.mkdirSync(path.dirname(this.file), { recursive: true, mode: 0o700 });
      fd = fs.openSync(temporary, "wx", 0o600); created = true;
      fs.writeFileSync(fd, serialized); fs.fsyncSync(fd);
      fs.closeSync(fd); fd = undefined;
      fs.renameSync(temporary, this.file); committed = true;
    } catch { throw fail(); }
    finally {
      if (fd !== undefined) { try { fs.closeSync(fd); } catch {} }
      if (created && !committed) { try { fs.unlinkSync(temporary); } catch {} }
    }
  }
}
module.exports = { DatabaseConnectionStore };
