"use strict";
const net = require("node:net");
const { createHash } = require("node:crypto");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");
const PORT_PROBE_FEATURE = "database.host-port-probe.v1";
const PORT_PROBE_RESOURCE = "database-host:common-ports";
const COMMON_DATABASE_PORTS = Object.freeze([
  [5432, "PostgreSQL"], [3306, "MySQL / MariaDB"], [1433, "Microsoft SQL Server"],
  [27017, "MongoDB"], [6379, "Redis"],
].map(([port, serviceLabel]) => Object.freeze({ port, serviceLabel })));
// Only sanitized metadata is hashed. No credential material enters this service.
const hostRevision = (host) => createHash("sha256").update(JSON.stringify([
  host.hostId, host.hostname, host.port, host.username, host.label,
])).digest("hex");
class ProbeError extends Error {
  constructor(code) { super("Host port probe failed"); this.code = code; }
}
function probeTcp({ hostname, port, signal, timeoutMs }) {
  return new Promise((resolve, reject) => {
    const started = performance.now(); const socket = new net.Socket(); let settled = false; let timer;
    const finish = (status, error) => {
      if (settled) return; settled = true;
      clearTimeout(timer); signal.removeEventListener("abort", abort); socket.destroy();
      if (error) reject(error); else resolve({ status, latencyMs: Math.round(performance.now() - started) });
    };
    const abort = () => finish(undefined, new ProbeError("CANCELLED"));
    socket.once("connect", () => finish("open"));
    socket.once("error", (error) => {
      if (error.code === "ECONNREFUSED") finish("closed");
      else if (error.code === "ETIMEDOUT") finish("timeout");
      else finish(undefined, new ProbeError("UNAVAILABLE"));
    });
    signal.addEventListener("abort", abort, { once: true });
    if (signal.aborted) { abort(); return; }
    // A wall timer also bounds DNS lookup, unlike the socket inactivity timer.
    timer = setTimeout(() => finish("timeout"), timeoutMs);
    try { socket.connect({ host: hostname, port }); } catch { finish(undefined, new ProbeError("UNAVAILABLE")); }
  });
}
class DatabaseHostPortProbeService {
  constructor({ tcpProbe = probeTcp, portTimeoutMs = 1200, timeoutMs = 7000 } = {}) {
    this.tcpProbe = tcpProbe; this.portTimeoutMs = portTimeoutMs; this.timeoutMs = timeoutMs;
    this.pending = new Map(); this.completed = new Map(); this.closed = false;
  }
  metadata(host) { return { ...host, portProbe: { revision: hostRevision(host) } }; }
  key(context, id) { return JSON.stringify([context.pluginId, context.runtimeId, context.sourceOwner, context.sourceId, context.securityPrincipal, id]); }
  prune() { for (const [key, value] of this.completed) if (value.expires <= Date.now()) this.completed.delete(key); }
  remember(key, code) {
    this.prune();
    if (!this.completed.has(key) && this.completed.size >= 256) throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Port probe replay budget reached");
    this.completed.set(key, { code, expires: Date.now() + 120_000 });
  }
  cancel({ probeId }, context) {
    const key = this.key(context, probeId);
    this.pending.get(key)?.controller.abort(); this.remember(key, "CANCELLED"); return null;
  }
  async probe(request, context, { authorize, readHosts, assertActive }) {
    let hostname;
    const result = (code, ports = []) => ({ hostId: request.hostId, ...(hostname ? { hostname } : {}), synthetic: false, connected: false, ports, code });
    this.prune(); const key = this.key(context, request.probeId);
    if (this.completed.get(key)?.code === "CANCELLED") return result("CANCELLED");
    if (this.closed) return result("UNAVAILABLE");
    if (this.pending.has(key) || this.completed.has(key)) throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Port probe ID already used");
    if (this.pending.size >= 8 || [...this.pending.values()].filter((p) => p.context.runtimeId === context.runtimeId).length >= 2 || this.completed.size >= 248) {
      throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Port probe budget reached");
    }
    const controller = new AbortController(); const scoped = { ...context, signal: controller.signal };
    let abortCode = "CANCELLED"; let selected = false; let onAbort;
    const check = () => controller.signal.throwIfAborted();
    const current = async () => {
      check(); await assertActive(scoped); check();
      const hosts = await readHosts(scoped); check();
      const host = hosts.find((h) => h.hostId === request.hostId);
      if (!host) throw new ProbeError(selected ? "STALE_HOST" : "UNKNOWN_HOST");
      if (hostRevision(host) !== request.revision) throw new ProbeError("STALE_HOST");
      selected = true; hostname = host.hostname;
      return host;
    };
    this.remember(key, "running"); this.pending.set(key, { context, controller });
    const abort = () => controller.abort();
    context.signal?.addEventListener("abort", abort, { once: true });
    const timer = setTimeout(() => { abortCode = "DEADLINE_EXCEEDED"; controller.abort(); }, this.timeoutMs);
    const aborted = new Promise((resolve) => {
      onAbort = () => resolve(result(abortCode)); controller.signal.addEventListener("abort", onAbort, { once: true });
    });
    if (context.signal?.aborted) abort();
    const run = async () => {
      try {
        check(); await authorize(scoped); check(); await current();
        const ports = new Array(COMMON_DATABASE_PORTS.length); let next = 0;
        const worker = async () => {
          while (next < COMMON_DATABASE_PORTS.length) {
            check(); const index = next++; const spec = COMMON_DATABASE_PORTS[index];
            const host = await current(); check();
            const value = await this.tcpProbe({ hostname: host.hostname, port: spec.port, signal: controller.signal, timeoutMs: this.portTimeoutMs });
            check(); ports[index] = { ...spec, ...value };
          }
        };
        await Promise.all([worker(), worker()]); await current(); check();
        return result("PROBE_OK", ports);
      } catch (error) {
        return result(controller.signal.aborted ? abortCode : error instanceof ProbeError ? error.code : "UNAVAILABLE");
      }
    };
    try { return await Promise.race([run(), aborted]); }
    finally {
      clearTimeout(timer); context.signal?.removeEventListener("abort", abort);
      controller.signal.removeEventListener("abort", onAbort);
      // Also destroy the sibling worker's socket if one worker failed.
      controller.abort(); this.pending.delete(key); this.remember(key, "finished");
    }
  }
  abortWhere(predicate) { for (const p of this.pending.values()) if (predicate(p.context)) p.controller.abort(); }
  releaseRuntime(runtimeId) { this.abortWhere((c) => c.runtimeId === runtimeId); }
  revoke(pluginId) { this.abortWhere((c) => c.pluginId === pluginId); }
  closeAll() { this.abortWhere(() => true); }
  shutdown() { this.closed = true; this.closeAll(); }
}
module.exports = { DatabaseHostPortProbeService, PORT_PROBE_FEATURE, PORT_PROBE_RESOURCE, COMMON_DATABASE_PORTS, hostRevision, probeTcp };
