"use strict";
const { randomUUID, createHash } = require("node:crypto");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");
const { hostRevision } = require("./databaseHostPortProbe.cjs");
const { LiveSshPgAdapter, LiveFixtureError, loadFixtureCredentials } = require("./databaseLiveSshPgAdapter.cjs");
const LIVE_FEATURE = "database.host-live-ssh-pg.fixture.v1";
const LIVE_RESOURCE = "database-host:live-ssh-pg-fixture";
const HOST_ID = "netcatty:live-ssh-pg-fixture";
const failure = (code) => ({ code, fixture: true, synthetic: false, connected: false });
const sameOwner = (a, b) => ["pluginId", "runtimeId", "sourceOwner", "sourceId", "securityPrincipal"].every((key) => a[key] === b[key]);
class DatabaseHostLiveSshPgService {
  constructor({ secretStore, adapter = new LiveSshPgAdapter(), loadCredentials = loadFixtureCredentials, timeoutMs = 15000, sessionMs = 30000 }) {
    Object.assign(this, { secretStore, adapter, loadCredentials, timeoutMs, sessionMs });
    this.pending = new Map(); this.completed = new Map(); this.sessions = new Map(); this.closed = false;
  }
  metadata() {
    const host = { hostId: HOST_ID, label: "Live SSH to PostgreSQL (loopback fixture only)", hostname: "127.0.0.1", port: 2222, username: "smoketest", capability: "metadata-only", tunnelAvailable: false };
    return { ...host, liveSshPg: { kind: "fixture", revision: hostRevision(host) } };
  }
  key(c, id) { return JSON.stringify([c.pluginId, c.runtimeId, c.sourceOwner, c.sourceId, c.securityPrincipal, id]); }
  prune() { for (const [key, entry] of this.completed) if (entry.expires <= Date.now()) this.completed.delete(key); }
  remember(key, code) {
    this.prune();
    if (!this.completed.has(key) && this.completed.size >= 256) throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Live fixture replay budget reached");
    this.completed.set(key, { code, expires: Date.now() + 120000 });
  }
  cancel({ openId }, context) {
    const key = this.key(context, openId); this.pending.get(key)?.controller.abort();
    for (const s of this.sessions.values()) if (s.key === key) void this.dispose(s).catch(() => {});
    this.remember(key, "CANCELLED"); return null;
  }
  dispose(s) {
    if (s.closing) return s.closing;
    clearTimeout(s.timer);
    const { promise, resolve, reject } = Promise.withResolvers(); s.closing = promise;
    try { Promise.resolve(s.resource.close()).then(resolve, () => reject(new PluginRpcError(RPC_ERRORS.unavailable, "Live fixture cleanup failed"))); }
    catch { reject(new PluginRpcError(RPC_ERRORS.unavailable, "Live fixture cleanup failed")); }
    // Keep the owner-bound resource visible during cleanup. Concurrent close or
    // cancel/close races must await the same acknowledgement, not report early.
    void promise.finally(() => this.sessions.delete(s.id)).catch(() => {});
    return promise;
  }
  async close({ sessionId }, context) {
    const s = this.sessions.get(sessionId);
    if (s && !sameOwner(s.context, context)) throw new PluginRpcError(RPC_ERRORS.permissionDenied, "Unknown live fixture session");
    if (s) await this.dispose(s);
    return { fixture: true, connected: false, closed: true };
  }
  async open(request, context, { authorize, assertActive }) {
    this.prune(); const key = this.key(context, request.openId);
    if (this.completed.get(key)?.code === "CANCELLED") return failure("CANCELLED");
    if (this.closed) return failure("UNAVAILABLE");
    if (this.pending.has(key) || this.completed.has(key)) throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Live fixture open ID already used");
    const resources = [...this.pending.values(), ...this.sessions.values()];
    if (resources.length >= 8 || resources.filter((p) => p.context.runtimeId === context.runtimeId).length >= 2 || this.completed.size >= 248) throw new PluginRpcError(RPC_ERRORS.resourceExhausted, "Live fixture budget reached");
    const controller = new AbortController(); const scoped = { ...context, signal: controller.signal };
    let abortCode = "CANCELLED"; let resource; let session; let retained = false;
    const close = () => session ? this.dispose(session) : resource?.close();
    const abort = () => controller.abort(); context.signal?.addEventListener("abort", abort, { once: true });
    const timer = setTimeout(() => { abortCode = "DEADLINE_EXCEEDED"; abort(); }, this.timeoutMs);
    this.remember(key, "running"); this.pending.set(key, { controller, context });
    const current = () => {
      controller.signal.throwIfAborted(); const meta = this.metadata();
      if (request.hostId !== meta.hostId) throw new LiveFixtureError("UNKNOWN_HOST");
      if (request.revision !== meta.liveSshPg.revision) throw new LiveFixtureError("STALE_HOST");
    };
    const check = async () => { current(); await assertActive(scoped); current(); };
    let onAbort;
    const cancelled = new Promise((resolve) => {
      onAbort = () => { Promise.resolve(close()).then(() => resolve(failure(abortCode)), () => resolve(failure("UNAVAILABLE"))); };
      controller.signal.addEventListener("abort", onAbort, { once: true });
    });
    if (context.signal?.aborted) abort();
    const run = async () => {
      try {
        current(); await authorize(scoped); await check();
        // A host-only source namespace prevents plugin secrets.set from replacing
        // fixture credentials, even if it guesses the key or sees the opaque ID.
        const owner = `source:${createHash("sha256").update(`host-live-fixture:${context.sourceOwner}`).digest("hex")}:${context.pluginId}`;
        let sshRef = this.secretStore.getReference(owner, "ssh"); let pgRef = this.secretStore.getReference(owner, "pg");
        if (!sshRef || !pgRef) {
          let credentials = this.loadCredentials();
          try {
            if (!sshRef) sshRef = this.secretStore.set(owner, "ssh", credentials.privateKey);
            if (!pgRef) pgRef = this.secretStore.set(owner, "pg", credentials.password);
          } finally { credentials = undefined; }
        }
        resource = await this.adapter.open({ privateKey: this.secretStore.resolve(owner, sshRef), password: this.secretStore.resolve(owner, pgRef), signal: controller.signal, beforeDial: check });
        await check();
        if (!resource?.isAlive()) throw new LiveFixtureError("UNAVAILABLE");
        const id = randomUUID(); const expiresAt = Date.now() + this.sessionMs;
        session = { id, key, context, resource, timer: setTimeout(() => { void this.dispose(session).catch(() => {}); }, this.sessionMs) };
        session.timer.unref(); this.sessions.set(id, session);
        resource.onClose(() => { void this.dispose(session).catch(() => {}); });
        current(); if (!resource.isAlive()) throw new LiveFixtureError("UNAVAILABLE");
        retained = true;
        return { code: "LIVE_OK", fixture: true, synthetic: false, connected: true, sessionId: id, expiresAt,
          proof: { query: "SELECT 1", value: 1, pinnedHostKey: true }, secretRef: sshRef.id, pgSecretRef: pgRef.id };
      } catch (error) {
        const codes = ["AUTH_FAILED", "UNKNOWN_HOST_KEY", "HOST_KEY_MISMATCH", "UNKNOWN_HOST", "STALE_HOST"];
        return failure(controller.signal.aborted ? abortCode : error instanceof LiveFixtureError && codes.includes(error.code) ? error.code : "UNAVAILABLE");
      } finally { if (!retained || controller.signal.aborted) await close(); }
    };
    try { return await Promise.race([run(), cancelled]); }
    finally { clearTimeout(timer); context.signal?.removeEventListener("abort", abort); controller.signal.removeEventListener("abort", onAbort); this.pending.delete(key); this.remember(key, controller.signal.aborted ? abortCode : "finished"); }
  }
  abortWhere(predicate) {
    for (const p of this.pending.values()) if (predicate(p.context)) p.controller.abort();
    for (const s of this.sessions.values()) if (predicate(s.context)) void this.dispose(s).catch(() => {});
  }
  releaseRuntime(id) { this.abortWhere((c) => c.runtimeId === id); }
  revoke(id) { this.abortWhere((c) => c.pluginId === id); }
  closeAll() { this.abortWhere(() => true); }
  shutdown() { this.closed = true; this.closeAll(); }
}
module.exports = { DatabaseHostLiveSshPgService, LIVE_FEATURE, LIVE_RESOURCE, HOST_ID };
